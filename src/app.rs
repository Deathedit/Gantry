//! The window: home (version, update, play, system) and settings.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{
    Align, Button, CentralPanel, Color32, Frame, Layout, Margin, Panel, ProgressBar, RichText,
    ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};

use crate::build::{self, Build};
use crate::config::{Config, Paths};
use crate::envfile::EnvFile;
use crate::icons::{self, Icon};
use crate::larp::{self, Report, WINDOWS};
use crate::proton::{self, Proton};
use crate::release::{self, Release};
use crate::setup;
use crate::theme::{
    ACCENT, BODY, CARD_RADIUS, DIVIDER, GROUND, MUTED, ON_ACCENT, RAISED, SURFACE, TEXT, WARN,
};
use crate::tray::{self, Tray};
use crate::update;
use crate::version::Version;

/// While Gantry stays open, look for a new release this often.
const AUTO_CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

const KEY_GAME: &str = "LARP_GAME_EXE";
const KEY_PROTON: &str = "PROTONPATH";

/// A change to apply after a settings section has drawn (it cannot borrow the app mutably while drawing).
type Action = Box<dyn FnOnce(&mut GantryApp)>;

enum Msg {
    Latest(Result<Release, String>),
    Stage(String, f32),
    Updated(Result<Version, String>),
    Checks(Result<Report, String>),
    SetupStage(String),
    SetupDone(Result<String, String>),
    Picked(Pick, Option<PathBuf>),
}

#[derive(Clone, Copy)]
enum Pick {
    LarpDir,
    /// A folder to install a new `Larp` folder into.
    InstallParent,
    GameExe,
}

enum UpdateState {
    Idle,
    Running { stage: String, frac: f32 },
    Failed(String),
}

/// First-time setup or the d3dcompiler fix.
enum SetupState {
    Idle,
    Running(String),
    Done(String),
    Failed(String),
}

#[derive(PartialEq)]
enum View {
    Home,
    Settings,
}

pub struct GantryApp {
    ctx: egui::Context,
    paths: Paths,
    config: Config,
    /// A problem worth showing (unreadable config, failed save…).
    notice: Option<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    installed: Option<Version>,
    /// The build in the Larp folder (Windows: NVIDIA or AMD).
    installed_build: Option<Build>,
    latest: Option<Release>,
    checking: bool,
    /// The build setting changed during a check: check again after it.
    check_again: bool,
    check_error: Option<String>,
    last_checked: Option<Instant>,
    update: UpdateState,
    just_updated: Option<Version>,

    report: Report,
    checks_loading: bool,
    setup: SetupState,
    /// The running update is a first install: run setup after it.
    fresh_install: bool,
    checks_error: Option<String>,

    /// The game: `LARP_GAME_EXE` in linux.env, or on Windows the exe in the
    /// folder game-dir.txt names.
    game_exe: Option<String>,
    /// `PROTONPATH` in linux.env (Linux only).
    proton_path: Option<String>,
    protons: Vec<Proton>,

    game: Option<Child>,
    last_run: Option<String>,

    /// Where the tray icon sends its clicks (main.rs reads them).
    tray_events: Sender<tray::Event>,
    /// The tray icon, while the window is closed for the game.
    tray: Option<Tray>,

    view: View,
    picking: bool,
    #[cfg(feature = "screenshot")]
    shot: Option<crate::screenshot::Shot>,
}

impl GantryApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: Paths,
        tray_events: Sender<tray::Event>,
    ) -> Self {
        crate::theme::install(&cc.egui_ctx);
        let (config, notice) = Config::load(&paths.config_file);
        let (tx, rx) = channel();
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            paths,
            config,
            notice,
            tx,
            rx,
            installed: None,
            installed_build: None,
            latest: None,
            checking: false,
            check_again: false,
            check_error: None,
            last_checked: None,
            update: UpdateState::Idle,
            just_updated: None,
            report: Report::default(),
            setup: SetupState::Idle,
            fresh_install: false,
            checks_loading: false,
            checks_error: None,
            game_exe: None,
            proton_path: None,
            protons: Vec::new(),
            game: None,
            last_run: None,
            tray_events,
            tray: None,
            view: View::Home,
            picking: false,
            #[cfg(feature = "screenshot")]
            shot: crate::screenshot::Shot::from_env(),
        };
        #[cfg(feature = "screenshot")]
        if app.shot.as_ref().is_some_and(|s| s.settings) {
            app.protons = proton::installed(&app.paths.home);
            app.view = View::Settings;
        }
        app.reload_env();
        app.reload_installed();
        app.refresh_checks();
        // Without larp, the release is needed to offer an install.
        if app.config.check_on_startup || app.larp_dir().is_none() {
            app.check_updates();
        }
        app
    }

    // ---- tray ----------------------------------------------------------

    /// The window was closed for the game, with the icon in the tray.
    pub fn in_tray(&self) -> bool {
        self.tray.is_some()
    }

    /// While in the tray: notes whether the game has ended. True while it runs.
    pub fn game_running(&mut self) -> bool {
        self.poll_game();
        self.game.is_some()
    }

    /// The window again, after the tray: a new window brings a new context.
    pub fn reopen(&mut self, cc: &eframe::CreationContext<'_>) {
        self.tray = None;
        self.ctx = cc.egui_ctx.clone();
        crate::theme::install(&self.ctx);
        self.reload_installed();
        self.reload_env();
        self.refresh_checks();
    }

    /// Puts the icon in the tray and closes the window; main.rs opens it again
    /// from the tray or when the game ends. Without a tray, minimizes instead.
    fn hide_to_tray(&mut self) {
        match Tray::new(self.tray_events.clone()) {
            Ok(t) => {
                self.tray = Some(t);
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => {
                self.notice = Some(format!("Could not put Gantry in the tray: {e:#}"));
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
    }

    // ---- state ---------------------------------------------------------

    /// The configured Larp folder, if it holds a larp package.
    fn larp_dir(&self) -> Option<PathBuf> {
        self.config
            .larp_dir
            .clone()
            .filter(|d| larp::is_larp_dir(d))
    }

    fn reload_installed(&mut self) {
        let dir = self.larp_dir();
        self.installed = dir.as_deref().and_then(larp::installed_version);
        self.installed_build = dir.as_deref().and_then(Build::installed);
    }

    /// Windows: the release is for the other build than the one installed
    /// (the GPU or the setting calls for it).
    fn switching_build(&self, release: &Release) -> bool {
        WINDOWS
            && self.installed.is_some()
            && self.installed_build.is_some_and(|b| b != release.build)
    }

    fn update_running(&self) -> bool {
        matches!(self.update, UpdateState::Running { .. })
    }

    fn update_available(&self) -> bool {
        match (&self.latest, self.installed) {
            (Some(r), Some(v)) => r.version > v || self.switching_build(r),
            // A chosen but empty folder: offer a fresh install.
            (Some(r), None) => self.config.larp_dir.is_some() && r.full_zip.is_some(),
            _ => false,
        }
    }

    fn spawn(&self, work: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    fn check_updates(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        let choice = self.config.windows_build;
        self.spawn(move || {
            // Windows: asks for the GPUs the first time.
            let build = build::wanted(choice);
            Msg::Latest(release::fetch_latest(build).map_err(|e| format!("{e:#}")))
        });
    }

    /// Windows: install `choice` (None: by the GPU) from now on.
    fn set_build(&mut self, choice: Option<Build>) {
        self.config.windows_build = choice;
        self.save_config();
        self.latest = None;
        if self.checking {
            self.check_again = true;
        } else {
            self.check_updates();
        }
    }

    fn refresh_checks(&mut self) {
        let Some(dir) = self.larp_dir() else {
            self.report = Report::default();
            return;
        };
        self.checks_loading = true;
        self.spawn(move || Msg::Checks(larp::system_checks(&dir).map_err(|e| format!("{e:#}"))));
    }

    fn start_update(&mut self) {
        let (Some(release), Some(larp_dir)) = (self.latest.clone(), self.config.larp_dir.clone())
        else {
            return;
        };
        if self.update_running() || self.game.is_some() {
            return;
        }
        self.update = UpdateState::Running {
            stage: "Starting".into(),
            frac: 0.0,
        };
        self.just_updated = None;
        let cache_dir = self.paths.cache_dir.clone();
        let backup_dir = self.paths.backup_dir();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let dirs = update::Dirs {
                larp_dir: &larp_dir,
                cache_dir: &cache_dir,
                backup_dir: &backup_dir,
            };
            let progress = |stage: &str, frac: f32| {
                let _ = tx.send(Msg::Stage(stage.to_owned(), frac));
                ctx.request_repaint();
            };
            let result = update::install(&release, &dirs, &progress).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Updated(result));
            ctx.request_repaint();
        });
    }

    /// A first install into `target` (FULL package), then setup.
    fn start_install(&mut self, target: PathBuf) {
        if self.update_running() {
            return;
        }
        self.config.larp_dir = Some(target);
        self.save_config();
        self.installed = None;
        self.fresh_install = true;
        self.start_update();
    }

    /// `full`: run setup.sh first (new install). Then, if the prefix lacks a
    /// Windows 10+ d3dcompiler_47.dll, find one in the Steam libraries.
    fn run_setup(&mut self, full: bool) {
        let Some(dir) = self.larp_dir() else { return };
        if matches!(self.setup, SetupState::Running(_)) {
            return;
        }
        self.setup = SetupState::Running("Starting".into());
        let home = self.paths.home.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let stage = |s: String| {
                let _ = tx.send(Msg::SetupStage(s));
                ctx.request_repaint();
            };
            let result = (|| -> anyhow::Result<String> {
                if full {
                    stage("Setting up the Proton prefix and DLSS (the first run takes a minute)".into());
                    setup::first_time(&dir)?;
                }
                let report = larp::system_checks(&dir)?;
                if !report.needs_d3dcompiler {
                    return Ok("Setup complete".into());
                }
                let (Some(prefix), Some(proton)) = (report.prefix, report.proton) else {
                    anyhow::bail!("Proton or the Wine prefix is missing (see System)");
                };
                stage("Looking for a Windows 10+ d3dcompiler_47.dll in your Steam libraries".into());
                let Some((src, version)) = setup::find_d3dcompiler(&home) else {
                    anyhow::bail!(
                        "no Windows 10+ d3dcompiler_47.dll in your Steam libraries; ray tracing stays off until one is in the prefix"
                    );
                };
                let version = setup::version_string(version);
                stage(format!("Installing d3dcompiler_47.dll {version}"));
                setup::install_d3dcompiler(&src, &prefix, &proton)?;
                Ok(format!("Installed d3dcompiler_47.dll {version} from {}", src.display()))
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::SetupDone(result));
            ctx.request_repaint();
        });
    }

    fn pick(&mut self, target: Pick) {
        if self.picking {
            return;
        }
        self.picking = true;
        self.spawn(move || {
            let picked = match target {
                Pick::LarpDir => rfd::FileDialog::new()
                    .set_title("Choose your Larp folder")
                    .pick_folder(),
                Pick::InstallParent => rfd::FileDialog::new()
                    .set_title("Install larp into… (a Larp folder is made inside)")
                    .pick_folder(),
                Pick::GameExe => rfd::FileDialog::new()
                    .set_title("Choose game_scarlett_master.exe")
                    .add_filter("Windows executable", &["exe"])
                    .pick_file(),
            };
            Msg::Picked(target, picked)
        });
    }

    fn launch(&mut self) {
        let Some(dir) = self.larp_dir() else { return };
        match larp::launch(&dir, &self.paths.run_log()) {
            Ok(child) => {
                self.game = Some(child);
                self.last_run = None;
                if self.config.tray_while_playing {
                    self.hide_to_tray();
                }
            }
            Err(e) => self.last_run = Some(format!("Could not start: {e:#}")),
        }
    }

    fn save_config(&mut self) {
        if let Err(e) = self.config.save(&self.paths.config_file) {
            self.notice = Some(format!("{e:#}"));
        }
    }

    /// Re-reads larp's own settings: linux.env, or game-dir.txt on Windows.
    fn reload_env(&mut self) {
        if WINDOWS {
            self.game_exe = self
                .larp_dir()
                .and_then(|d| larp::game_dir(&d))
                .map(|g| g.join(larp::GAME_EXE).display().to_string());
            return;
        }
        let env = match EnvFile::load(&self.paths.larp_env) {
            Ok(env) => env,
            Err(e) => {
                self.notice = Some(format!("{e:#}"));
                EnvFile::default()
            }
        };
        self.game_exe = env.get(KEY_GAME, &self.paths.home);
        self.proton_path = env.get(KEY_PROTON, &self.paths.home);
    }

    /// Sets (or comments out, for `None`) a key in linux.env. Re-reads the
    /// file first so edits made outside Gantry are kept.
    fn set_env(&mut self, key: &str, value: Option<&str>) {
        let result = EnvFile::load(&self.paths.larp_env).and_then(|mut env| {
            match value {
                Some(v) => env.set(key, v),
                None => env.unset(key),
            }
            env.save(&self.paths.larp_env)
        });
        if let Err(e) = result {
            self.notice = Some(format!("{e:#}"));
        }
        self.reload_env();
    }

    /// Windows: game-dir.txt in the Larp folder gets the chosen exe's folder.
    fn set_game_dir(&mut self, exe: &Path) {
        let Some(dir) = self.larp_dir() else {
            self.notice = Some("Choose or install the Larp folder before the game.".into());
            return;
        };
        let game = exe.parent().unwrap_or(exe);
        if let Err(e) = larp::set_game_dir(&dir, game) {
            self.notice = Some(format!("{e:#}"));
        }
        self.reload_env();
        self.refresh_checks();
    }

    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Latest(result) => {
                    self.checking = false;
                    self.last_checked = Some(Instant::now());
                    // For the build set before: drop it, ask again.
                    if std::mem::take(&mut self.check_again) {
                        self.check_updates();
                        continue;
                    }
                    match result {
                        Ok(r) => {
                            self.latest = Some(r);
                            self.check_error = None;
                        }
                        Err(e) => self.check_error = Some(e),
                    }
                }
                Msg::Stage(stage, frac) => self.update = UpdateState::Running { stage, frac },
                Msg::Updated(result) => {
                    self.reload_installed();
                    match result {
                        Ok(v) => {
                            self.just_updated = Some(v);
                            self.update = UpdateState::Idle;
                            // Windows needs no setup: no prefix, its own d3dcompiler.
                            if std::mem::take(&mut self.fresh_install) && !WINDOWS {
                                self.run_setup(true);
                            }
                        }
                        Err(e) => self.update = UpdateState::Failed(e),
                    }
                    self.reload_env();
                    self.refresh_checks();
                }
                Msg::SetupStage(stage) => self.setup = SetupState::Running(stage),
                Msg::SetupDone(result) => {
                    self.setup = match result {
                        Ok(done) => SetupState::Done(done),
                        Err(e) => SetupState::Failed(e),
                    };
                    self.refresh_checks();
                }
                Msg::Checks(result) => {
                    self.checks_loading = false;
                    match result {
                        Ok(c) => {
                            self.report = c;
                            self.checks_error = None;
                        }
                        Err(e) => self.checks_error = Some(e),
                    }
                }
                Msg::Picked(target, picked) => {
                    self.picking = false;
                    match (target, picked) {
                        (Pick::LarpDir, Some(dir)) => {
                            self.config.larp_dir = Some(dir);
                            self.save_config();
                            self.reload_installed();
                            self.reload_env();
                            self.refresh_checks();
                        }
                        (Pick::InstallParent, Some(parent)) => {
                            self.start_install(parent.join("Larp"));
                        }
                        (Pick::GameExe, Some(exe)) if WINDOWS => self.set_game_dir(&exe),
                        (Pick::GameExe, Some(exe)) => {
                            self.set_env(KEY_GAME, Some(&exe.to_string_lossy()));
                        }
                        (_, None) => {}
                    }
                }
            }
        }
    }

    fn poll_game(&mut self) {
        let Some(child) = &mut self.game else { return };
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => {
                self.last_run = Some(match status.code() {
                    Some(0) => "Last run ended normally".into(),
                    Some(code) => format!("Last run exited with code {code}"),
                    None => "Last run was stopped".into(),
                });
                self.game = None;
            }
            Err(e) => {
                self.last_run = Some(format!("Lost track of the game: {e}"));
                self.game = None;
            }
        }
    }

    // ---- layout --------------------------------------------------------

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            wordmark(ui);
            ui.label(
                RichText::new("gantry")
                    .size(22.0)
                    .family(crate::theme::display())
                    .color(TEXT),
            );
            ui.label(RichText::new("for larp").size(13.0).color(MUTED));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (icon, tip) = match self.view {
                    View::Home => (Icon::Gear, "Settings"),
                    View::Settings => (Icon::Close, "Close settings"),
                };
                if icons::icon_button(ui, icon, 44.0, true)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.view = match self.view {
                        View::Home => {
                            if !WINDOWS {
                                self.protons = proton::installed(&self.paths.home);
                            }
                            self.reload_env();
                            View::Settings
                        }
                        View::Settings => View::Home,
                    };
                }
                let proton = self
                    .report
                    .checks
                    .iter()
                    .find(|c| c.name == "Proton" && c.ok)
                    .map(|c| c.value.clone());
                if let Some(proton) = proton {
                    chip(ui, &proton);
                }
                if let Some(v) = self.installed {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(v.to_string())
                            .monospace()
                            .size(13.0)
                            .color(TEXT),
                    )
                    .on_hover_text("Installed larp version");
                }
            });
        });
    }

    fn home(&mut self, ui: &mut Ui) {
        Panel::right("side")
            .exact_size(340.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(GROUND).inner_margin(Margin {
                left: 0,
                right: 32,
                top: 32,
                bottom: 24,
            }))
            .show(ui, |ui| self.side(ui));

        CentralPanel::default()
            .frame(Frame::new().fill(GROUND).inner_margin(Margin::same(32)))
            .show(ui, |ui| {
                Panel::bottom("play")
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(Frame::new().inner_margin(Margin {
                        top: 16,
                        ..Margin::ZERO
                    }))
                    .show(ui, |ui| self.play_row(ui));
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.status(ui));
            });
    }

    fn status(&mut self, ui: &mut Ui) {
        if let Some(notice) = &self.notice {
            ui.label(RichText::new(notice).color(WARN));
            ui.add_space(8.0);
        }

        if self.larp_dir().is_none() {
            self.get_larp_card(ui);
            return;
        }

        let up_to_date =
            self.latest.is_some() && self.installed.is_some() && !self.update_available();
        let line = if self.checking {
            RichText::new("Checking for updates…").color(MUTED)
        } else if up_to_date && let Some(t) = self.last_checked {
            RichText::new(format!("Up to date · checked {}", ago(t))).color(ACCENT)
        } else if let Some(e) = &self.check_error {
            RichText::new(format!("Update check failed: {e}")).color(WARN)
        } else if let Some(t) = self.last_checked {
            RichText::new(format!("Checked {}", ago(t))).color(MUTED)
        } else {
            RichText::new("Not checked for updates yet").color(MUTED)
        };
        ui.horizontal(|ui| {
            if up_to_date && !self.checking {
                let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                icons::paint(ui.painter(), rect, Icon::Check, ACCENT);
            }
            ui.label(line.size(15.0));
        });
        ui.add_space(16.0);

        if self.update_available()
            || self.update_running()
            || matches!(self.update, UpdateState::Failed(_))
        {
            if let Some(release) = self.latest.clone() {
                self.update_card(ui, &release);
            }
        } else {
            if let Some(v) = self.just_updated {
                let build = match self.installed_build {
                    Some(b) if WINDOWS => format!(" ({} build)", b.label()),
                    _ => String::new(),
                };
                ui.label(
                    RichText::new(format!(
                        "Updated to {v}{build}. The files it replaced are in {}.",
                        self.paths.backup_dir().display()
                    ))
                    .color(ACCENT),
                );
                ui.add_space(8.0);
            }
            if let Some(release) = self
                .latest
                .as_ref()
                .filter(|r| Some(r.version) == self.installed)
            {
                card(ui, |ui| {
                    ui.label(
                        RichText::new(format!("What's in {}", release.version))
                            .size(18.0)
                            .family(crate::theme::display())
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                    notes(ui, &release.notes);
                    ui.add_space(4.0);
                    ui.hyperlink_to("Release page", &release.url);
                });
            }
        }
    }

    /// No larp yet: install the latest release, or point at an existing folder.
    fn get_larp_card(&mut self, ui: &mut Ui) {
        let default_dir = self.paths.default_install_dir();
        let target = self.config.larp_dir.clone().unwrap_or(default_dir);
        let mut pick = None;
        let mut install = false;
        let mut retry = false;
        card(ui, |ui| {
            ui.label(
                RichText::new("Get larp")
                    .size(24.0)
                    .family(crate::theme::display())
                    .color(TEXT),
            );
            ui.label(
                RichText::new(if WINDOWS {
                    "Gantry downloads the latest Windows release for your GPU (NVIDIA or AMD Radeon) from GitHub and checks it against its SHA-256. Then choose the game, and play."
                } else {
                    "Gantry downloads the latest Linux / Proton release from GitHub, checks it against its SHA-256, and sets up the Proton prefix, DLSS and d3dcompiler for you."
                })
                .color(MUTED),
            );
            if let Some(d) = &self.config.larp_dir {
                ui.label(
                    RichText::new(format!("{} has no larp in it yet.", d.display())).color(WARN),
                );
            }
            ui.add_space(8.0);

            if let UpdateState::Running { stage, frac } = &self.update {
                ui.add(ProgressBar::new(*frac).fill(ACCENT).desired_height(4.0));
                ui.label(RichText::new(stage).monospace().size(12.0).color(MUTED));
                return;
            }
            if let UpdateState::Failed(e) = &self.update {
                ui.label(RichText::new(format!("Install failed: {e}")).color(WARN));
            }
            match &self.latest {
                Some(r) => match &r.full_zip {
                    Some(full) => {
                        ui.horizontal(|ui| {
                            let button = Button::new(
                                RichText::new(format!("Install {}", r.version))
                                    .size(17.0)
                                    .family(crate::theme::display())
                                    .color(ON_ACCENT),
                            )
                            .fill(ACCENT)
                            .stroke(Stroke::NONE)
                            .corner_radius(14)
                            .min_size(vec2(0.0, 52.0));
                            install = ui.add(button).clicked();
                            let build = if WINDOWS {
                                format!("{} build · ", r.build.label())
                            } else {
                                String::new()
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{build}{} · into {}",
                                    size(full.size),
                                    target.display()
                                ))
                                .monospace()
                                .size(12.0)
                                .color(MUTED),
                            );
                        });
                    }
                    None => {
                        ui.label(
                            RichText::new(format!(
                                "{} has no FULL package for {}.",
                                r.version,
                                r.build.label()
                            ))
                            .color(WARN),
                        );
                    }
                },
                None if self.checking => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Looking up the latest release…").color(MUTED));
                    });
                }
                None => {
                    if let Some(e) = &self.check_error {
                        ui.label(RichText::new(format!("Could not reach GitHub: {e}")).color(WARN));
                    }
                    retry = ui.button("Try again").clicked();
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Install somewhere else…").clicked() {
                    pick = Some(Pick::InstallParent);
                }
                if ui.button("I already have larp…").clicked() {
                    pick = Some(Pick::LarpDir);
                }
            });
        });
        if install {
            self.start_install(target);
        }
        if retry {
            self.check_updates();
        }
        if let Some(p) = pick {
            self.pick(p);
        }
    }

    fn update_card(&mut self, ui: &mut Ui, release: &Release) {
        let fresh = self.installed.is_none();
        let switching = !fresh && self.switching_build(release);
        let asset = self
            .config
            .larp_dir
            .as_deref()
            .and_then(|d| update::pick_asset(release, d));
        let mut start = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let title = if fresh {
                        format!("Install {}", release.version)
                    } else if switching {
                        format!("Switch to the {} build", release.build.label())
                    } else {
                        format!("{} is out", release.version)
                    };
                    ui.label(
                        RichText::new(title)
                            .size(20.0)
                            .family(crate::theme::display())
                            .color(TEXT),
                    );
                    if let Some(a) = asset {
                        let kind = if a.name.contains("UPDATE") {
                            "UPDATE"
                        } else {
                            "FULL"
                        };
                        let mut line = format!("{kind} package · {}", size(a.size));
                        if switching {
                            line = format!("{} · {line}", release.version);
                        } else if WINDOWS {
                            line = format!("{} build · {line}", release.build.label());
                        }
                        ui.label(RichText::new(line).color(MUTED));
                    }
                    if switching {
                        ui.label(RichText::new(self.build_reason()).size(12.0).color(MUTED));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    match &self.update {
                        UpdateState::Running { frac, .. } => {
                            ui.label(
                                RichText::new(format!("{:.0}%", frac * 100.0))
                                    .monospace()
                                    .color(ACCENT),
                            );
                        }
                        _ => {
                            let label = if fresh {
                                "Install"
                            } else if switching {
                                "Switch now"
                            } else {
                                "Update now"
                            };
                            let button = Button::new(
                                RichText::new(label)
                                    .family(crate::theme::semibold())
                                    .color(ACCENT),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::new(1.0, ACCENT))
                            .min_size(vec2(0.0, 44.0));
                            let enabled = asset.is_some() && self.game.is_none();
                            start = ui
                                .add_enabled(enabled, button)
                                .on_disabled_hover_text("Close the game first")
                                .clicked();
                        }
                    }
                });
            });

            match &self.update {
                UpdateState::Running { stage, frac } => {
                    ui.add_space(4.0);
                    ui.add(ProgressBar::new(*frac).fill(ACCENT).desired_height(4.0));
                    ui.label(RichText::new(stage).monospace().size(12.0).color(MUTED));
                }
                UpdateState::Failed(e) => {
                    ui.label(RichText::new(format!("Update failed: {e}")).color(WARN));
                }
                UpdateState::Idle => {}
            }

            ui.add_space(6.0);
            ScrollArea::vertical()
                .id_salt("notes")
                .max_height(240.0)
                .show(ui, |ui| notes(ui, &release.notes));
            ui.add_space(4.0);
            ui.hyperlink_to("Release page", &release.url);
        });
        if start {
            self.start_update();
        }
    }

    /// Why this build: the setting, or the GPU found.
    fn build_reason(&self) -> String {
        if self.config.windows_build.is_some() {
            return "Chosen in Settings".into();
        }
        match build::gpus_if_known().and_then(build::main_gpu) {
            Some(gpu) => format!("For your {}", gpu.name),
            None => "For your GPU".into(),
        }
    }

    fn play_row(&mut self, ui: &mut Ui) {
        let running = self.game.is_some();
        let ready = self.larp_dir().is_some()
            && self.game_exe.is_some()
            && !running
            && !self.update_running();
        ui.horizontal(|ui| {
            let text = if running { "Running…" } else { "Play" };
            if icons::play_button(ui, text, ready).clicked() {
                self.launch();
            }
        });

        if self.game_exe.is_none() {
            ui.label(RichText::new("Choose the game in the Game card first.").color(WARN));
        } else if let Some(last) = self.last_run.clone() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(last).color(MUTED));
                if ui.small_button("Open log").clicked() {
                    open(&self.paths.run_log());
                }
            });
        }
    }

    fn side(&mut self, ui: &mut Ui) {
        let mut refresh = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("System")
                        .size(16.0)
                        .family(crate::theme::display())
                        .color(TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.checks_loading {
                        ui.spinner();
                    } else {
                        refresh = icons::icon_button(ui, Icon::Refresh, 28.0, false)
                            .on_hover_text(if WINDOWS {
                                "Check again"
                            } else {
                                "Run setup.sh --check again"
                            })
                            .clicked();
                    }
                });
            });
            if let Some(e) = &self.checks_error {
                ui.label(RichText::new(e).color(WARN));
            }
            if self.report.checks.is_empty() && !self.checks_loading {
                ui.label(RichText::new("Choose the Larp folder to see its status.").color(MUTED));
            }
            for check in &self.report.checks {
                let r = ui.available_rect_before_wrap();
                ui.painter()
                    .hline(r.x_range(), r.top() + 2.0, Stroke::new(1.0, DIVIDER));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    dot(ui, if check.ok { ACCENT } else { WARN });
                    ui.label(RichText::new(check.name).color(BODY));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&check.value)
                                    .monospace()
                                    .size(12.0)
                                    .color(MUTED),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&check.value);
                    });
                });
            }
        });
        if refresh {
            self.refresh_checks();
        }
        self.setup_status(ui);

        ui.add_space(16.0);
        let mut change = false;
        card(ui, |ui| {
            ui.label(
                RichText::new("Game")
                    .size(16.0)
                    .family(crate::theme::display())
                    .color(TEXT),
            );
            match &self.game_exe {
                Some(exe) => ui.label(RichText::new(exe).monospace().size(12.0).color(MUTED)),
                None => ui.label(RichText::new("Not chosen").color(WARN)),
            };
            change = ui.button("Change…").clicked();
        });
        if change {
            self.pick(Pick::GameExe);
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let enabled = !self.checking;
            if ui
                .add_enabled_ui(enabled, |ui| {
                    icons::icon_link(ui, Icon::Refresh, "Check for updates", TEXT)
                })
                .inner
                .clicked()
            {
                self.check_updates();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .checkbox(&mut self.config.check_on_startup, "On startup")
                    .changed()
                {
                    self.save_config();
                }
            });
        });
    }

    /// Setup progress, its outcome, and the button that fixes what the
    /// System card reports (a missing prefix / DLSS, an unusable d3dcompiler).
    fn setup_status(&mut self, ui: &mut Ui) {
        if WINDOWS {
            return;
        }
        let needs_setup = self
            .report
            .checks
            .iter()
            .any(|c| !c.ok && matches!(c.name, "Wine prefix" | "DLSS"));
        let needs_d3d = self.report.needs_d3dcompiler;
        let mut run: Option<bool> = None;
        match &self.setup {
            SetupState::Running(stage) => {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(stage).size(12.0).color(MUTED));
                });
                return;
            }
            SetupState::Done(msg) => {
                ui.add_space(8.0);
                ui.label(RichText::new(msg).size(12.0).color(ACCENT));
            }
            SetupState::Failed(e) => {
                ui.add_space(8.0);
                ui.label(RichText::new(e).size(12.0).color(WARN));
            }
            SetupState::Idle => {}
        }
        if self.checks_loading || self.update_running() {
            return;
        }
        if needs_setup {
            ui.add_space(8.0);
            if ui
                .button("Run setup")
                .on_hover_text("linux/setup.sh, then the d3dcompiler fix")
                .clicked()
            {
                run = Some(true);
            }
        } else if needs_d3d {
            ui.add_space(8.0);
            if ui
                .button("Fix d3dcompiler_47")
                .on_hover_text("Copy the newest Windows 10+ d3dcompiler_47.dll found in your Steam libraries into the prefix")
                .clicked()
            {
                run = Some(false);
            }
        }
        if let Some(full) = run {
            self.run_setup(full);
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.set_max_width(760.0);
        ui.label(
            RichText::new("Settings")
                .size(28.0)
                .family(crate::theme::display())
                .color(TEXT),
        );
        ui.add_space(16.0);

        let mut action: Option<Action> = None;

        section(ui, "Larp folder", |ui| {
            let text = self
                .config
                .larp_dir
                .as_ref()
                .map_or("Not chosen".to_owned(), |d| d.display().to_string());
            ui.label(RichText::new(text).monospace().color(BODY));
            ui.horizontal(|ui| {
                if ui.button("Choose…").clicked() {
                    action = Some(Box::new(|app: &mut Self| app.pick(Pick::LarpDir)));
                }
                if let Some(dir) = &self.config.larp_dir
                    && ui.button("Open").clicked()
                {
                    open(dir);
                }
            });
        });

        section(ui, "Game", |ui| {
            let text = self.game_exe.clone().unwrap_or_else(|| "Not chosen".into());
            ui.label(RichText::new(text).monospace().color(BODY));
            let saved = if WINDOWS {
                "Saved as the game's folder in game-dir.txt, in the Larp folder".to_owned()
            } else {
                format!("Saved as {KEY_GAME} in {}", self.paths.larp_env.display())
            };
            ui.label(RichText::new(saved).size(12.0).color(MUTED));
            if ui.button("Change…").clicked() {
                action = Some(Box::new(|app: &mut Self| app.pick(Pick::GameExe)));
            }
        });

        if WINDOWS {
            self.build_section(ui, &mut action);
        } else {
            self.proton_section(ui, &mut action);
        }

        section(ui, "While playing", |ui| {
            if ui
                .checkbox(
                    &mut self.config.tray_while_playing,
                    "Hide Gantry in the tray while the game runs",
                )
                .changed()
            {
                action = Some(Box::new(|app: &mut Self| app.save_config()));
            }
            ui.label(
                RichText::new(
                    "The window comes back when the game exits, or from the tray icon's menu",
                )
                .size(12.0)
                .color(MUTED),
            );
        });

        section(ui, "Updates", |ui| {
            if ui
                .checkbox(
                    &mut self.config.check_on_startup,
                    "Check for updates on startup and every 6 hours",
                )
                .changed()
            {
                action = Some(Box::new(|app: &mut Self| app.save_config()));
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Source:").color(MUTED));
                ui.hyperlink_to("gamingwithhomie/larp releases", release::RELEASES_PAGE);
            });
            ui.label(
                RichText::new(format!(
                    "Before an update, the files it replaces are saved to {}",
                    self.paths.backup_dir().display()
                ))
                .size(12.0)
                .color(MUTED),
            );
        });

        section(ui, "Files", |ui| {
            ui.horizontal(|ui| {
                if WINDOWS {
                    if let Some(dir) = self.larp_dir()
                        && ui
                            .button("Open options.ini")
                            .on_hover_text("larp's frame-rate cap and stream budget")
                            .clicked()
                    {
                        open(&dir.join("options.ini"));
                    }
                } else if ui.button("Open linux.env").clicked() {
                    open(&self.paths.larp_env);
                }
                if ui.button("Open last run log").clicked() {
                    open(&self.paths.run_log());
                }
            });
        });

        if let Some(action) = action {
            action(self);
        }
    }

    /// Windows: the NVIDIA or the AMD Radeon build, by the GPU or by choice.
    fn build_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        section(ui, "Build", |ui| {
            let current = self.config.windows_build;
            let auto = match build::gpus_if_known() {
                Some(gpus) => match build::main_gpu(gpus) {
                    Some(gpu) => format!("Auto: {} ({})", build::for_gpus(gpus).label(), gpu.name),
                    None => format!("Auto: {}", build::for_gpus(gpus).label()),
                },
                None => "Auto (by your GPU)".to_owned(),
            };
            let label = |choice: Option<Build>| match choice {
                None => auto.clone(),
                Some(Build::Amd) => "AMD Radeon (RX 6000 or newer)".to_owned(),
                Some(_) => "NVIDIA".to_owned(),
            };
            let mut picked: Option<Option<Build>> = None;
            egui::ComboBox::from_id_salt("build")
                .selected_text(label(current))
                .width(460.0)
                .show_ui(ui, |ui| {
                    for choice in [None, Some(Build::Nvidia), Some(Build::Amd)] {
                        if ui
                            .selectable_label(current == choice, label(choice))
                            .clicked()
                            && current != choice
                        {
                            picked = Some(choice);
                        }
                    }
                });
            if let Some(installed) = self.installed_build {
                ui.label(
                    RichText::new(format!("Installed: the {} build", installed.label()))
                        .monospace()
                        .size(12.0)
                        .color(BODY),
                );
            }
            ui.label(
                RichText::new(
                    "A different build is installed with its UPDATE package; the files it replaces go to the backup",
                )
                .size(12.0)
                .color(MUTED),
            );
            if let Some(choice) = picked {
                *action = Some(Box::new(move |app: &mut Self| app.set_build(choice)));
            }
        });
    }

    fn proton_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        section(ui, "Proton", |ui| {
            let current = self.proton_path.clone();
            let selected = current
                .as_deref()
                .map_or("Auto-detect (run.sh picks one)".to_owned(), |p| {
                    proton::label(Path::new(p))
                });
            let mut choice: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("proton")
                .selected_text(selected)
                .width(460.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(current.is_none(), "Auto-detect (run.sh picks one)")
                        .clicked()
                    {
                        choice = Some(None);
                    }
                    for p in &self.protons {
                        let path = p.path.to_string_lossy().into_owned();
                        let on = current.as_deref() == Some(path.as_str());
                        if ui.selectable_label(on, &p.label).clicked() {
                            choice = Some(Some(path));
                        }
                    }
                });
            ui.label(
                RichText::new(format!("Saved as {KEY_PROTON} in linux.env"))
                    .size(12.0)
                    .color(MUTED),
            );
            if let Some(choice) = choice {
                *action = Some(Box::new(move |app: &mut Self| {
                    app.set_env(KEY_PROTON, choice.as_deref());
                    app.refresh_checks();
                }));
            }
        });
    }
}

impl eframe::App for GantryApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.drain();
        self.poll_game();
        #[cfg(feature = "screenshot")]
        if self
            .shot
            .as_mut()
            .is_some_and(|s| std::mem::take(&mut s.play))
        {
            self.launch();
        }
        #[cfg(feature = "screenshot")]
        if let Some(shot) = &mut self.shot {
            shot.tick(ui.ctx());
        }
        if self.config.check_on_startup
            && !self.checking
            && self
                .last_checked
                .is_some_and(|t| t.elapsed() > AUTO_CHECK_EVERY)
        {
            self.check_updates();
        }
        let busy = self.game.is_some() || self.update_running();
        ui.ctx()
            .request_repaint_after(Duration::from_secs(if busy { 1 } else { 30 }));

        let header = Panel::top("header")
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(GROUND)
                    .inner_margin(Margin::symmetric(32, 14)),
            )
            .show(ui, |ui| self.header(ui));
        let r = header.response.rect;
        ui.painter()
            .hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, DIVIDER));

        match self.view {
            View::Home => self.home(ui),
            View::Settings => {
                CentralPanel::default()
                    .frame(Frame::new().fill(GROUND).inner_margin(Margin::same(32)))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .auto_shrink(false)
                            .show(ui, |ui| self.settings(ui));
                    });
            }
        }
    }
}

// ---- widgets -----------------------------------------------------------

/// The gantry mark: a tower with two arms, in the accent colour.
fn wordmark(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 22.0), Sense::hover());
    let o = rect.min + vec2(0.0, 1.0);
    let p = |x: f32, y: f32| pos2(o.x + x, o.y + y);
    let stroke = Stroke::new(2.2, ACCENT);
    let painter = ui.painter();
    painter.line_segment([p(2.0, 20.0), p(2.0, 2.0)], stroke);
    painter.line_segment([p(1.0, 2.0), p(16.0, 2.0)], stroke);
    painter.line_segment([p(2.0, 8.0), p(10.0, 8.0)], stroke);
    painter.line_segment([p(2.0, 14.0), p(7.0, 14.0)], stroke);
}

fn chip(ui: &mut Ui, text: &str) {
    Frame::new()
        .stroke(Stroke::new(1.0, RAISED))
        .corner_radius(255)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().size(12.0).color(MUTED));
        });
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, RAISED))
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::symmetric(22, 20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    card(ui, |ui| {
        ui.label(
            RichText::new(title)
                .size(16.0)
                .family(crate::theme::display())
                .color(TEXT),
        );
        ui.add_space(2.0);
        add(ui);
    });
    ui.add_space(12.0);
}

fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// Release notes are Markdown; this shows the readable part (headings,
/// bullets, text) and drops what only makes sense on GitHub.
fn notes(ui: &mut Ui, body: &str) {
    for line in note_lines(body) {
        match line {
            Note::Heading(h) => {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(h)
                        .size(15.0)
                        .family(crate::theme::semibold())
                        .color(TEXT),
                );
            }
            Note::Bullet(depth, text) => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_space(depth as f32 * 18.0);
                    ui.label(RichText::new("•").color(MUTED));
                    ui.add(egui::Label::new(RichText::new(text).color(BODY)).wrap());
                });
            }
            Note::Quote(text) => {
                ui.label(RichText::new(text).color(MUTED));
            }
            Note::Text(text) => {
                ui.label(RichText::new(text).color(BODY));
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Note {
    Heading(String),
    Bullet(usize, String),
    Quote(String),
    Text(String),
}

/// Headings at which the notes turn to downloading and checksums: Gantry
/// does that part itself, so the rest is left out.
const NOTES_STOP_AT: [&str; 4] = ["which file", "download", "checksum", "build metadata"];

fn note_lines(body: &str) -> Vec<Note> {
    let mut out = Vec::new();
    for (i, raw) in body.lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('|') || t.chars().all(|c| "-*_=".contains(c)) {
            continue;
        }
        let text = inline(t);
        if let Some(h) = text.strip_prefix('#') {
            let h = h.trim_start_matches('#').trim().to_owned();
            let lower = h.to_lowercase();
            if NOTES_STOP_AT.iter().any(|s| lower.contains(s)) {
                break;
            }
            // The first heading repeats the release title.
            if i > 0 || !lower.starts_with("larp") {
                out.push(Note::Heading(h));
            }
        } else if let Some(item) = text
            .strip_prefix("- ")
            .or_else(|| text.strip_prefix("* "))
            .or_else(|| numbered(&text))
        {
            let depth = (raw.len() - raw.trim_start().len()) / 2;
            out.push(Note::Bullet(depth.min(3), item.trim().to_owned()));
        } else if let Some(q) = text.strip_prefix('>') {
            let q = q.trim();
            if !q.is_empty() {
                out.push(Note::Quote(q.to_owned()));
            }
        } else {
            out.push(Note::Text(text));
        }
    }
    out
}

/// `1. text` → `text`.
fn numbered(text: &str) -> Option<&str> {
    let (n, rest) = text.split_once(". ")?;
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then_some(rest)
}

/// Strips inline Markdown: bold/italic marks, code ticks, `[text](url)` → `text`.
fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(mid) = rest[open..].find("](") else {
            break;
        };
        let Some(close) = rest[open + mid..].find(')') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..open + mid]);
        rest = &rest[open + mid + close + 1..];
    }
    out.push_str(rest);
    out.replace("**", "").replace(['`', '*'], "")
}

fn size(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

fn ago(t: Instant) -> String {
    let mins = t.elapsed().as_secs() / 60;
    match mins {
        0 => "just now".into(),
        1..=59 => format!("{mins} min ago"),
        _ => format!("{} h ago", mins / 60),
    }
}

/// Opens a file or folder with the desktop's default app.
fn open(path: &Path) {
    let program = if WINDOWS { "explorer" } else { "xdg-open" };
    let _ = Command::new(program)
        .arg(path)
        .env_remove("LD_LIBRARY_PATH")
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_keep_the_story_and_drop_github_parts() {
        let body = "## LARP v1.1.11 — Stable\n\n> **Note:** see [v1.1.8-amd](https://x/y) for AMD.\n\n---\n\n### What's New\n\n- **Big** fix (`#12`)\n  - detail\n1. first\n\n### Which File Should I Download?\n\n- FULL zip\n| a | b |";
        assert_eq!(
            note_lines(body),
            [
                Note::Quote("Note: see v1.1.8-amd for AMD.".into()),
                Note::Heading("What's New".into()),
                Note::Bullet(0, "Big fix (#12)".into()),
                Note::Bullet(1, "detail".into()),
                Note::Bullet(0, "first".into()),
            ]
        );
    }
}
