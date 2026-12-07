//! The window: home (version, update, play, system) and settings.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{
    Align, Button, CentralPanel, Color32, FontId, Frame, Layout, Margin, Panel, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};

use crate::art::{self, Art, Palm, Scene};

use crate::build::{self, Build};
use crate::config::{Config, Paths};
use crate::envfile::EnvFile;
use crate::icons::{self, Icon};
use crate::larp::{self, Report, WINDOWS};
use crate::proton::{self, Proton};
use crate::release::{self, Release};
use crate::setup;
use crate::theme::{
    self, BODY, CARD_RADIUS, DIVIDER, GOLD, GROUND, LINK, MUTED, OK, ON_SUNSET, PINK, RAISED,
    SURFACE, TEXT, WARN, hex,
};
use crate::tray::{self, Tray};
use crate::update;
use crate::version::Version;

/// While Gantry stays open, look for a new release this often.
const AUTO_CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How long "Updated to …" stays after an update, and how long it then
/// takes to fade out.
const UPDATED_SHOWN: Duration = Duration::from_secs(5);
const UPDATED_FADE: Duration = Duration::from_millis(800);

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
    /// The version just installed, and when: "Updated to …" fades out after
    /// [`UPDATED_SHOWN`].
    just_updated: Option<(Version, Instant)>,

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

    /// The sunset's textures (made again for each window).
    art: Art,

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
            art: Art::new(&cc.egui_ctx),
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
        self.art = Art::new(&self.ctx);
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
        let pre_releases = self.config.pre_releases;
        self.spawn(move || {
            // Windows: asks for the GPUs the first time.
            let build = build::wanted(choice);
            Msg::Latest(release::fetch_latest(build, pre_releases).map_err(|e| format!("{e:#}")))
        });
    }

    /// Windows: install `choice` (None: by the GPU) from now on.
    fn set_build(&mut self, choice: Option<Build>) {
        self.config.windows_build = choice;
        self.save_and_check_again();
    }

    /// After a setting that changes which release is wanted.
    fn save_and_check_again(&mut self) {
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
                            self.just_updated = Some((v, Instant::now()));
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
                // Only a run that went wrong is worth a line under Play.
                self.last_run = match status.code() {
                    Some(0) => None,
                    Some(code) => Some(format!("The last run exited with code {code}")),
                    None => Some("The last run was stopped".into()),
                };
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
                RichText::new("GANTRY")
                    .size(26.0)
                    .family(theme::display())
                    .color(TEXT)
                    .extra_letter_spacing(1.0),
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
                if let Some(v) = self.installed {
                    chip(ui, &format!("{v} installed")).on_hover_text("Installed larp version");
                }
                if WINDOWS {
                    if let Some(b) = self.installed_build {
                        chip(ui, &format!("{} build", b.label()));
                    }
                } else if self.installed.is_some() {
                    let proton = self
                        .proton_path
                        .as_deref()
                        .map_or("auto".to_owned(), |p| proton::label(Path::new(p)));
                    chip(ui, &format!("Proton · {proton}")).on_hover_text("Chosen in Settings");
                }
            });
        });
    }

    fn home(&mut self, ui: &mut Ui) {
        if self.larp_dir().is_none() {
            CentralPanel::default()
                .frame(Frame::new().fill(GROUND).inner_margin(Margin {
                    left: 28,
                    right: 28,
                    top: 20,
                    bottom: 28,
                }))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .auto_shrink(false)
                        .show(ui, |ui| self.get_larp(ui));
                });
            return;
        }

        Panel::right("side")
            .exact_size(340.0 + 28.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(GROUND).inner_margin(Margin {
                left: 0,
                right: 28,
                top: 20,
                bottom: 24,
            }))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.side(ui));
            });
        CentralPanel::default()
            .frame(Frame::new().fill(GROUND).inner_margin(Margin {
                left: 28,
                right: 20,
                top: 20,
                bottom: 28,
            }))
            .show(ui, |ui| self.hero(ui));
    }

    /// The sunset with "Ready when you are" and Play.
    ///
    /// Laid out as the design is: the text sits at the bottom, and the
    /// horizon runs through the heading's second line, with the sun setting
    /// behind it. The design is drawn for a hero of about 860 × 700; `k`
    /// scales it to this one.
    fn hero(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        let (w, h) = (rect.width(), rect.height());
        let k = (h / 700.0).min(w / 860.0).clamp(0.7, 1.45);

        // What shows under Play: a missing game, or a run that went wrong.
        let note = if self.game_exe.is_none() {
            Some(("Choose the game before you play.".to_owned(), false))
        } else {
            self.last_run.clone().map(|l| (l, true))
        };
        let title = 96.0 * k;
        let line = title * 0.95;
        let button = (64.0 * k).max(56.0);
        let note_h = if note.is_some() {
            let row = ui.fonts_mut(|f| f.row_height(&FontId::proportional(14.0)));
            let action = if matches!(note, Some((_, true))) {
                row + 4.0
            } else {
                ui.spacing().interact_size.y
            };
            action + 8.0 + row + 14.0
        } else {
            0.0
        };
        let bottom = 36.0 * k;
        let line2_top = rect.bottom() - bottom - note_h - button - 22.0 * k - line;
        let content_top = line2_top - line - 14.0 * k - 16.0;
        let horizon = (line2_top + 17.0 * k).clamp(rect.top() + h * 0.45, rect.bottom() - 40.0);

        let frac = |y: f32| (y - rect.top()) / h;
        let scene = Scene {
            horizon: frac(horizon),
            // 300 across, its bottom 13 below the horizon.
            sun: (0.5, frac(horizon - 137.0 * k), 300.0 * k),
            palms: vec![
                Palm {
                    foot: ((0.04 * w + 0.48 * 210.0 * k) / w, frac(horizon + 14.0 * k)),
                    height: 336.0 * k,
                    mirrored: false,
                },
                Palm {
                    foot: ((0.94 * w - 0.46 * 150.0 * k) / w, frac(horizon + 14.0 * k)),
                    height: 240.0 * k,
                    mirrored: true,
                },
            ],
        };
        self.art.paint_scene(ui.painter(), rect, 28, &scene);
        let scrim_top = (content_top - 120.0 * k).max(rect.top());
        ui.painter().add(art::scrim(
            Rect::from_min_max(pos2(rect.left(), scrim_top), rect.max),
            true,
            &[(0.0, 0.0), (0.45, 0.86), (1.0, 1.0)],
        ));

        let content = Rect::from_min_max(
            pos2(rect.left() + 40.0, rect.top() + 24.0),
            pos2(rect.right() - 40.0, rect.bottom() - bottom),
        );
        let mut play = false;
        let mut choose = false;
        let mut log = false;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(content)
                .layout(Layout::bottom_up(Align::Center)),
            |ui| {
                // Bottom up: Play and what is under it first.
                ui.spacing_mut().item_spacing.y = 0.0;
                if let Some((text, failed)) = &note {
                    if *failed {
                        log = ui.link(RichText::new("Open log").strong()).clicked();
                    } else {
                        choose = ui.button("Choose the game…").clicked();
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(text).size(14.0).color(WARN));
                    ui.add_space(14.0);
                }
                let running = self.game.is_some();
                let ready = self.game_exe.is_some() && !running && !self.update_running();
                let label = if running { "RUNNING…" } else { "PLAY" };
                play = sunset_button(
                    ui,
                    &self.art,
                    label,
                    28.0 * button / 64.0,
                    button,
                    ready,
                    true,
                )
                .clicked();
                ui.add_space(22.0 * k);
                for text in ["YOU ARE", "READY WHEN"] {
                    ui.label(
                        RichText::new(text)
                            .size(title)
                            .family(theme::display())
                            .color(TEXT)
                            .line_height(Some(line)),
                    );
                }
                ui.add_space(14.0 * k);
                let platform = if WINDOWS {
                    format!(
                        "Windows · {}",
                        self.installed_build.unwrap_or(Build::Nvidia).label()
                    )
                } else {
                    "Linux · Proton".to_owned()
                };
                let version = self
                    .installed
                    .map(|v| format!(" · larp {v}"))
                    .unwrap_or_default();
                ui.label(eyebrow(&format!("{platform}{version}")));
            },
        );
        if play {
            self.launch();
        }
        if choose {
            self.pick(Pick::GameExe);
        }
        if log {
            open(&self.paths.run_log());
        }
    }

    /// The right column: the release, the system, the update check.
    fn side(&mut self, ui: &mut Ui) {
        if let Some(notice) = &self.notice {
            ui.label(RichText::new(notice).color(WARN));
            ui.add_space(12.0);
        }
        if self.update_available()
            || self.update_running()
            || matches!(self.update, UpdateState::Failed(_))
        {
            if let Some(release) = self.latest.clone() {
                self.update_card(ui, &release);
                ui.add_space(16.0);
            }
        } else {
            if let Some((v, at)) = self.just_updated {
                let age = at.elapsed();
                if age >= UPDATED_SHOWN + UPDATED_FADE {
                    self.just_updated = None;
                } else {
                    // Fully there for UPDATED_SHOWN, then fading out.
                    let fade = age.saturating_sub(UPDATED_SHOWN).as_secs_f32()
                        / UPDATED_FADE.as_secs_f32();
                    if age < UPDATED_SHOWN {
                        ui.ctx().request_repaint_after(UPDATED_SHOWN - age);
                    } else {
                        ui.ctx().request_repaint();
                    }
                    let build = match self.installed_build {
                        Some(b) if WINDOWS => format!(" ({} build)", b.label()),
                        _ => String::new(),
                    };
                    ui.label(
                        RichText::new(format!(
                            "Updated to {v}{build}. The files it replaced are in {}.",
                            self.paths.backup_dir().display()
                        ))
                        .color(OK.gamma_multiply(1.0 - fade)),
                    );
                    ui.add_space(12.0);
                }
            }
            if let Some(release) = self
                .latest
                .clone()
                .filter(|r| Some(r.version) == self.installed)
            {
                card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        badge(ui, "UP TO DATE", OK);
                        ui.label(card_heading(&format!("What's in {}", release.version)));
                    });
                    highlights(ui, &release.notes);
                    ui.add_space(4.0);
                    ui.hyperlink_to(
                        RichText::new("Release page").size(13.0).strong(),
                        &release.url,
                    );
                });
                ui.add_space(16.0);
            }
        }
        self.system_card(ui);
        ui.add_space(12.0);
        self.check_row(ui);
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
            ui.horizontal_wrapped(|ui| {
                if switching {
                    badge(ui, "SWITCH", GOLD);
                } else if release.pre_release {
                    badge(ui, "PRE-RELEASE", theme::ORANGE);
                } else {
                    badge(ui, "NEW", GOLD);
                }
                let title = if fresh {
                    format!("Install {}", release.version)
                } else if switching {
                    format!("The {} build", release.build.label())
                } else {
                    format!("{} is out", release.version)
                };
                ui.label(card_heading(&title));
            });
            if let Some(a) = asset {
                let kind = if a.name.contains("UPDATE") {
                    "UPDATE"
                } else {
                    "FULL"
                };
                let mut line = format!("{kind} package · {} · SHA-256 checked", size(a.size));
                if switching || release.pre_release {
                    line = format!("{} · {line}", release.tag);
                } else if WINDOWS {
                    line = format!("{} build · {line}", release.build.label());
                }
                ui.label(RichText::new(line).monospace().size(12.0).color(MUTED));
            }
            if switching {
                ui.label(RichText::new(self.build_reason()).size(12.0).color(MUTED));
            }
            match &self.update {
                UpdateState::Running { stage, frac } => {
                    ui.add_space(6.0);
                    progress(ui, &self.art, *frac);
                    ui.label(RichText::new(stage).monospace().size(12.0).color(MUTED));
                }
                UpdateState::Failed(e) => {
                    ui.label(RichText::new(format!("Update failed: {e}")).color(WARN));
                }
                UpdateState::Idle => {}
            }
            highlights(ui, &release.notes);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if !self.update_running() {
                    let label = if fresh {
                        "Install"
                    } else if switching {
                        "Switch now"
                    } else {
                        "Update now"
                    };
                    let button = Button::new(
                        RichText::new(label)
                            .family(theme::semibold())
                            .size(15.0)
                            .color(TEXT),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(1.5, PINK))
                    .corner_radius(12)
                    .min_size(vec2(0.0, 44.0));
                    let enabled = asset.is_some() && self.game.is_none();
                    start = ui
                        .add_enabled(enabled, button)
                        .on_disabled_hover_text("Close the game first")
                        .clicked();
                }
                ui.hyperlink_to(
                    RichText::new("Release page").size(13.0).strong(),
                    &release.url,
                );
            });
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

    fn system_card(&mut self, ui: &mut Ui) {
        let mut refresh = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(card_title("System", TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.checks_loading {
                        ui.spinner();
                    } else {
                        refresh = icons::icon_button(ui, Icon::Refresh, 32.0, false)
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
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    dot(ui, if check.ok { OK } else { WARN });
                    ui.label(RichText::new(check.name).size(14.0).color(BODY));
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
            self.setup_status(ui);
        });
        if refresh {
            self.refresh_checks();
        }
    }

    /// "Check for updates" and what the last check found.
    fn check_row(&mut self, ui: &mut Ui) {
        let up_to_date =
            self.latest.is_some() && self.installed.is_some() && !self.update_available();
        let mut check = false;
        ui.horizontal_wrapped(|ui| {
            check = ui
                .add_enabled_ui(!self.checking, |ui| {
                    icons::icon_link(ui, Icon::Refresh, "Check for updates", TEXT, GOLD)
                })
                .inner
                .clicked();
            let (text, color) = if self.checking {
                ("· checking…".to_owned(), MUTED)
            } else if self.check_error.is_some() {
                ("· the check failed".to_owned(), WARN)
            } else if up_to_date && let Some(t) = self.last_checked {
                (format!("· up to date, checked {}", ago(t)), OK)
            } else if let Some(t) = self.last_checked {
                (format!("· checked {}", ago(t)), MUTED)
            } else {
                ("· not checked yet".to_owned(), MUTED)
            };
            ui.label(RichText::new(text).size(12.0).color(color));
        });
        if let Some(e) = &self.check_error {
            ui.label(RichText::new(e).size(12.0).color(WARN));
        }
        if check {
            self.check_updates();
        }
    }

    /// No larp yet: the first-run screen.
    fn get_larp(&mut self, ui: &mut Ui) {
        let default_dir = self.paths.default_install_dir();
        let target = self.config.larp_dir.clone().unwrap_or(default_dir);
        let mut pick = None;
        let mut install = false;
        let mut retry = false;

        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, 440.0), Sense::hover());
        let scene = Scene {
            horizon: 0.76,
            sun: ((w * 0.88 - 120.0) / w, 0.24 + 120.0 / 440.0, 240.0),
            palms: vec![Palm {
                foot: ((w * 0.97 - 170.0 + 0.52 * 170.0) / w, 0.78),
                height: 272.0,
                mirrored: true,
            }],
        };
        self.art.paint_scene(ui.painter(), rect, 28, &scene);
        let panel_w = w.min(640.0);
        ui.painter().add(art::scrim(
            Rect::from_min_size(rect.min, vec2(panel_w, rect.height())),
            false,
            &[(0.0, 0.72), (0.6, 0.42), (1.0, 0.0)],
        ));

        let content = Rect::from_min_max(
            pos2(rect.left() + 44.0, rect.top() + 40.0),
            pos2(rect.left() + panel_w - 44.0, rect.bottom() - 44.0),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(content)
                .layout(Layout::bottom_up(Align::Min)),
            |ui| {
                // Bottom up: the action first.
                ui.spacing_mut().item_spacing.y = 14.0;
                if let UpdateState::Running { .. } = &self.update {
                    sunset_button(ui, &self.art, "INSTALLING…", 24.0, 60.0, false, false);
                } else {
                    match &self.latest {
                        Some(r) => match &r.full_zip {
                            Some(full) => {
                                ui.horizontal(|ui| {
                                    let label = format!("INSTALL {}", r.version).to_uppercase();
                                    install = sunset_button(ui, &self.art, &label, 24.0, 60.0, true, false)
                                        .clicked();
                                    let build = if WINDOWS {
                                        format!("{} build · ", r.build.label())
                                    } else {
                                        String::new()
                                    };
                                    ui.label(
                                        RichText::new(format!(
                                            "{build}FULL package · {}\ninto {}",
                                            size(full.size),
                                            target.display()
                                        ))
                                        .monospace()
                                        .size(12.0)
                                        .color(BODY),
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
                                ui.label(
                                    RichText::new("Looking up the latest release…").color(BODY),
                                );
                            });
                        }
                        None => {
                            retry = ui.button("Try again").clicked();
                            if let Some(e) = &self.check_error {
                                ui.label(
                                    RichText::new(format!("Could not reach GitHub: {e}"))
                                        .color(WARN),
                                );
                            }
                        }
                    }
                }
                if let Some(d) = &self.config.larp_dir {
                    ui.label(
                        RichText::new(format!("{} has no larp in it yet.", d.display()))
                            .color(WARN),
                    );
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(if WINDOWS {
                            "Gantry downloads the latest Windows release for your GPU (NVIDIA or AMD Radeon) from GitHub and checks it against its SHA-256. Then choose the game, and play."
                        } else {
                            "Gantry downloads the latest Linux / Proton release from GitHub, checks it against its SHA-256, and sets up the Proton prefix, DLSS and d3dcompiler for you."
                        })
                        .size(16.0)
                        .color(hex(0xE4DCF5)),
                    )
                    .wrap(),
                );
                ui.label(
                    RichText::new("GET LARP")
                        .size(88.0)
                        .family(theme::display())
                        .color(TEXT),
                );
                ui.label(eyebrow("First run"));
            },
        );

        ui.add_space(20.0);
        let steps: &[(&str, &str, &str, Color32)] = if WINDOWS {
            &[
                (
                    "01",
                    "Download",
                    "The FULL zip for your GPU from larp's GitHub releases.",
                    LINK,
                ),
                (
                    "02",
                    "Verify",
                    "bin/larp.exe must match the SHA-256 in BUILD.txt.",
                    hex(0xFF8A5C),
                ),
                (
                    "03",
                    "Choose the game",
                    "Point Gantry at the game in Settings, then play.",
                    OK,
                ),
            ]
        } else {
            &[
                (
                    "01",
                    "Download",
                    "The FULL zip from larp's GitHub releases.",
                    LINK,
                ),
                (
                    "02",
                    "Verify",
                    "bin/larp.exe must match the SHA-256 in BUILD.txt.",
                    hex(0xFF8A5C),
                ),
                (
                    "03",
                    "Set up Proton",
                    "linux/setup.sh makes the prefix and installs DLSS.",
                    hex(0xFFB347),
                ),
                (
                    "04",
                    "Fix d3dcompiler",
                    "A Windows 10+ d3dcompiler_47.dll from your Steam libraries, so ray tracing works.",
                    OK,
                ),
            ]
        };
        ui.columns(steps.len(), |cols| {
            for (col, (n, title, text, color)) in cols.iter_mut().zip(steps) {
                card(col, |ui| {
                    ui.label(
                        RichText::new(*n)
                            .size(34.0)
                            .family(theme::display())
                            .color(*color),
                    );
                    ui.label(
                        RichText::new(*title)
                            .size(16.0)
                            .family(theme::bold())
                            .color(TEXT),
                    );
                    ui.add(egui::Label::new(RichText::new(*text).size(14.0).color(BODY)).wrap());
                });
            }
        });

        match &self.update {
            UpdateState::Running { stage, frac } => {
                ui.add_space(16.0);
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Installing")
                                .size(16.0)
                                .family(theme::bold())
                                .color(TEXT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", frac * 100.0))
                                    .monospace()
                                    .size(13.0)
                                    .color(GOLD),
                            );
                        });
                    });
                    progress(ui, &self.art, *frac);
                    ui.label(RichText::new(stage).monospace().size(12.0).color(MUTED));
                });
            }
            UpdateState::Failed(e) => {
                ui.add_space(16.0);
                card(ui, |ui| {
                    ui.label(RichText::new(format!("Install failed: {e}")).color(WARN));
                });
            }
            UpdateState::Idle => {}
        }

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if ui.button("Install somewhere else…").clicked() {
                pick = Some(Pick::InstallParent);
            }
            if ui
                .add(
                    Button::new("I already have larp…")
                        .fill(Color32::TRANSPARENT)
                        .min_size(vec2(0.0, 44.0)),
                )
                .clicked()
            {
                pick = Some(Pick::LarpDir);
            }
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
                ui.label(RichText::new(msg).size(12.0).color(OK));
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
        let avail = ui.available_width();
        let width = avail.min(1040.0);
        ui.horizontal(|ui| {
            ui.add_space((avail - width) / 2.0);
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    let title = ui.label(
                        RichText::new("SETTINGS")
                            .size(64.0)
                            .family(theme::display())
                            .color(TEXT),
                    );
                    // To the column's right edge, its bottom 7 above the
                    // title's baseline (Anton at 64 sits 20 above the
                    // label's bottom), as the design has it.
                    let r = title.rect;
                    let right = ui.max_rect().right();
                    if right - r.right() - 18.0 > 60.0 {
                        let bar = Rect::from_min_max(
                            pos2(r.right() + 18.0, r.bottom() - 41.0),
                            pos2(right, r.bottom() - 27.0),
                        );
                        self.art.paint_stripes(ui.painter(), bar);
                    }
                });
                ui.add_space(16.0);

                let mut action: Option<Action> = None;
                if width >= 860.0 {
                    ui.columns(2, |cols| {
                        let [left, right] = cols else { return };
                        self.larp_folder_section(left, &mut action);
                        if WINDOWS {
                            self.build_section(left, &mut action);
                        } else {
                            self.proton_section(left, &mut action);
                        }
                        self.updates_section(left, &mut action);
                        self.game_section(right, &mut action);
                        self.playing_section(right, &mut action);
                        self.files_section(right);
                    });
                } else {
                    self.larp_folder_section(ui, &mut action);
                    self.game_section(ui, &mut action);
                    if WINDOWS {
                        self.build_section(ui, &mut action);
                    } else {
                        self.proton_section(ui, &mut action);
                    }
                    self.playing_section(ui, &mut action);
                    self.updates_section(ui, &mut action);
                    self.files_section(ui);
                }
                if let Some(action) = action {
                    action(self);
                }
            });
        });
    }

    fn larp_folder_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        section(ui, "Larp folder", CORAL, |ui| {
            let text = self
                .config
                .larp_dir
                .as_ref()
                .map_or("Not chosen".to_owned(), |d| d.display().to_string());
            ui.label(RichText::new(text).monospace().size(13.0).color(BODY));
            ui.horizontal(|ui| {
                if ui.button("Choose…").clicked() {
                    *action = Some(Box::new(|app: &mut Self| app.pick(Pick::LarpDir)));
                }
                if let Some(dir) = &self.config.larp_dir
                    && ui
                        .add(Button::new("Open").fill(Color32::TRANSPARENT))
                        .clicked()
                {
                    open(dir);
                }
            });
        });
    }

    fn game_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        section(ui, "Game", CORAL, |ui| {
            let text = self.game_exe.clone().unwrap_or_else(|| "Not chosen".into());
            ui.label(RichText::new(text).monospace().size(13.0).color(BODY));
            let saved = if WINDOWS {
                "Saved as the game's folder in game-dir.txt, in the Larp folder".to_owned()
            } else {
                format!("Saved as {KEY_GAME} in {}", self.paths.larp_env.display())
            };
            ui.label(RichText::new(saved).size(12.0).color(MUTED));
            if ui.button("Change…").clicked() {
                *action = Some(Box::new(|app: &mut Self| app.pick(Pick::GameExe)));
            }
        });
    }

    fn playing_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        section(ui, "While playing", OK, |ui| {
            if ui
                .checkbox(
                    &mut self.config.tray_while_playing,
                    "Hide Gantry in the tray while the game runs",
                )
                .changed()
            {
                *action = Some(Box::new(|app: &mut Self| app.save_config()));
            }
            ui.label(
                RichText::new(
                    "The window comes back when the game exits, or from the tray icon's menu",
                )
                .size(12.0)
                .color(MUTED),
            );
        });
    }

    fn updates_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        section(ui, "Updates", GOLD, |ui| {
            if ui
                .checkbox(
                    &mut self.config.check_on_startup,
                    "Check for updates on startup and every 6 hours",
                )
                .changed()
            {
                *action = Some(Box::new(|app: &mut Self| app.save_config()));
            }
            if ui
                .checkbox(&mut self.config.pre_releases, "Offer pre-releases")
                .changed()
            {
                *action = Some(Box::new(|app: &mut Self| app.save_and_check_again()));
            }
            ui.label(
                RichText::new(format!(
                    "larp's test builds, such as v1.2.3-linux.1: newer, less tested. {}",
                    if WINDOWS {
                        "The AMD build often comes out as one first"
                    } else {
                        "The Linux build often comes out as one first"
                    }
                ))
                .size(12.0)
                .color(MUTED),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new("Source:").color(BODY));
                ui.hyperlink_to("larpcity/larp releases", release::RELEASES_PAGE);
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
    }

    fn files_section(&mut self, ui: &mut Ui) {
        section(ui, "Files", GOLD, |ui| {
            ui.horizontal_wrapped(|ui| {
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
    }

    /// Windows: the NVIDIA or the AMD Radeon build, by the GPU or by choice.
    fn build_section(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        section(ui, "Build", CORAL, |ui| {
            let current = self.config.windows_build;
            let auto = match build::gpus_if_known() {
                Some(gpus) => match build::main_gpu(gpus) {
                    Some(gpu) => {
                        format!("Auto: {} ({})", build::for_gpus(gpus).label(), gpu.name)
                    }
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
                .width(ui.available_width().min(460.0))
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
        section(ui, "Proton", CORAL, |ui| {
            let current = self.proton_path.clone();
            let selected = current
                .as_deref()
                .map_or("Auto-detect (run.sh picks one)".to_owned(), |p| {
                    proton::label(Path::new(p))
                });
            let mut choice: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt("proton")
                .selected_text(selected)
                .width(ui.available_width().min(460.0))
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

        Panel::top("header")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(GROUND).inner_margin(Margin {
                left: 28,
                right: 28,
                top: 16,
                bottom: 0,
            }))
            .show(ui, |ui| self.header(ui));

        match self.view {
            View::Home => self.home(ui),
            View::Settings => {
                CentralPanel::default()
                    .frame(Frame::new().fill(GROUND).inner_margin(Margin {
                        left: 28,
                        right: 28,
                        top: 18,
                        bottom: 36,
                    }))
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

/// Card titles of the first Settings column: a coral between pink and orange.
const CORAL: Color32 = hex(0xFF8A5C);

/// The gantry mark: a tower with two arms, gold at the top to pink below.
fn wordmark(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(22.0, 26.0), Sense::hover());
    let o = rect.min;
    let k = 22.0 / 18.0;
    let p = |x: f32, y: f32| pos2(o.x + x * k, o.y + y * k);
    let shade = |y: f32| theme::mix(GOLD, PINK, y / 22.0);
    let painter = ui.painter();
    let w = 2.4 * k;
    let n = 8;
    for i in 0..n {
        let (y0, y1) = (
            2.0 + 18.0 * i as f32 / n as f32,
            2.0 + 18.0 * (i + 1) as f32 / n as f32,
        );
        painter.line_segment([p(2.0, y0), p(2.0, y1)], Stroke::new(w, shade(y0)));
    }
    for (y, x1) in [(2.0, 16.0), (8.0, 10.0), (14.0, 7.0)] {
        painter.line_segment([p(1.0, y), p(x1, y)], Stroke::new(w, shade(y)));
    }
}

fn chip(ui: &mut Ui, text: &str) -> egui::Response {
    Frame::new()
        .stroke(Stroke::new(1.0, RAISED))
        .corner_radius(255)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().size(12.0).color(BODY));
        })
        .response
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, RAISED))
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::same(22))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Left-aligned and not justified, also inside `ui.columns`
            // (justified text spreads its letters where a path wraps).
            ui.with_layout(Layout::top_down(Align::Min), add).inner
        })
        .inner
}

/// A Settings card: a small-capitals title in `color`, then its controls.
fn section(ui: &mut Ui, title: &str, color: Color32, add: impl FnOnce(&mut Ui)) {
    card(ui, |ui| {
        ui.label(card_title(title, color));
        ui.add_space(2.0);
        add(ui);
    });
    ui.add_space(16.0);
}

/// Small capitals: card titles.
fn card_title(text: &str, color: Color32) -> RichText {
    RichText::new(text.to_uppercase())
        .size(15.0)
        .family(theme::bold())
        .color(color)
        .extra_letter_spacing(1.4)
}

/// The release card's heading, in Anton.
fn card_heading(text: &str) -> RichText {
    RichText::new(text.to_uppercase())
        .size(30.0)
        .family(theme::display())
        .color(TEXT)
        .extra_letter_spacing(0.6)
}

/// The gold line above a big heading.
fn eyebrow(text: &str) -> RichText {
    RichText::new(text.to_uppercase())
        .size(12.0)
        .family(theme::semibold())
        .color(GOLD)
        .extra_letter_spacing(2.2)
}

/// A small filled label: NEW, UP TO DATE.
fn badge(ui: &mut Ui, text: &str, fill: Color32) {
    let galley = egui::WidgetText::from(
        RichText::new(text)
            .size(11.0)
            .family(theme::bold())
            .color(ON_SUNSET)
            .extra_letter_spacing(1.5),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16.0, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 6, fill);
    ui.painter()
        .galley(rect.min + vec2(8.0, 4.0), galley, ON_SUNSET);
}

fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// The sunset-gradient button (Play, Install): an Anton label, optionally
/// after a play triangle.
fn sunset_button(
    ui: &mut Ui,
    art: &Art,
    label: &str,
    font_size: f32,
    height: f32,
    enabled: bool,
    triangle: bool,
) -> egui::Response {
    let font = FontId::new(font_size, theme::display());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), ON_SUNSET);
    // The design's triangle is 20 wide next to a 28 label, 12 before it.
    let tri = 20.0 * font_size / 28.0;
    let icon = if triangle { tri + 12.0 } else { 0.0 };
    let width = galley.size().x + icon + 80.0 * font_size / 28.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    if ui.is_rect_visible(rect) {
        let tint = if enabled {
            Color32::WHITE
        } else {
            Color32::from_gray(110)
        };
        ui.painter().add(art.sunset_rect(rect, 18, tint));
        if enabled && response.hovered() {
            let light = if response.is_pointer_button_down_on() {
                Color32::from_black_alpha(30)
            } else {
                Color32::from_white_alpha(28)
            };
            ui.painter().rect_filled(rect, 18, light);
        }
        let left = rect.center().x - (icon + galley.size().x) / 2.0;
        if triangle {
            // The design's path: M2 2 l16 9 -16 9 in a 20 × 22 box.
            let (x, y, u) = (left, rect.center().y, tri / 20.0);
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    pos2(x + 2.0 * u, y - 9.0 * u),
                    pos2(x + 18.0 * u, y),
                    pos2(x + 2.0 * u, y + 9.0 * u),
                ],
                ON_SUNSET,
                Stroke::NONE,
            ));
        }
        ui.painter().galley(
            pos2(left + icon, rect.center().y - galley.size().y / 2.0),
            galley,
            ON_SUNSET,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A thin sunset-gradient progress bar.
fn progress(ui: &mut Ui, art: &Art, frac: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 3, DIVIDER);
    let filled = Rect::from_min_size(rect.min, vec2(rect.width() * frac.clamp(0.0, 1.0), 6.0));
    if filled.width() > 0.5 {
        ui.painter().add(art.sunset_rect(filled, 3, Color32::WHITE));
    }
}

/// The card's short list: the notes' bold group titles ("**Shader
/// translation fixes**"), else their first top-level points, with the
/// notes' callout (the shader-cache warning) under them.
fn highlights(ui: &mut Ui, body: &str) {
    let (points, callout) = note_highlights(body);
    for point in points {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(2.0);
            ui.label(RichText::new("•").size(14.0).color(BODY));
            ui.add(egui::Label::new(RichText::new(point).size(14.0).color(BODY)).wrap());
        });
    }
    if let Some(c) = callout {
        ui.add(egui::Label::new(RichText::new(c).size(12.0).color(MUTED)).wrap());
    }
}

const HIGHLIGHTS: usize = 4;

/// The highlights and the shader-cache callout, from release notes written
/// either way larp has: bold group titles over their points (v1.2.1), or
/// points that open with a bold phrase (v1.2.4). Notes in a quote (larp's
/// "For:" / "Download:" box, a `[!WARNING]`) are not points.
fn note_highlights(body: &str) -> (Vec<String>, Option<String>) {
    let mut titles = Vec::new();
    let mut leads = Vec::new();
    let mut bullets = Vec::new();
    let mut callout = None;
    for raw in body.lines() {
        let t = raw.trim();
        if let Some(h) = t.strip_prefix('#') {
            let lower = h.to_lowercase();
            if NOTES_STOP_AT.iter().any(|s| lower.contains(s)) {
                break;
            }
        } else if let Some(q) = t.strip_prefix('>') {
            let q = q.trim();
            let q = q.strip_prefix("- ").unwrap_or(q);
            if callout.is_none() && q.to_lowercase().contains("shader cache") {
                callout = Some(sentences(&inline(q), 2));
            }
        } else if t.len() > 4
            && t.starts_with("**")
            && t.ends_with("**")
            && !t[2..t.len() - 2].contains("**")
        {
            titles.push(inline(t));
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "))
            && raw.len() == t.len()
        {
            if let Some(lead) = item
                .strip_prefix("**")
                .and_then(|rest| rest.split_once("**"))
                .map(|(lead, _)| inline(lead).trim_end_matches([':', '.', ' ']).to_owned())
            {
                leads.push(lead);
            }
            bullets.push(inline(item));
        }
    }
    let mut points = [titles, leads, bullets]
        .into_iter()
        .find(|p| !p.is_empty())
        .unwrap_or_default();
    points.truncate(HIGHLIGHTS);
    (points, callout)
}

/// The first `n` sentences of `text`.
fn sentences(text: &str, n: usize) -> String {
    let mut end = 0;
    for _ in 0..n {
        match text[end..].find(". ") {
            Some(i) => end += i + 1,
            None => return text.to_owned(),
        }
    }
    text[..end].to_owned()
}

/// Headings at which the notes turn from what is new to how to get it,
/// how it was tested and what is still wrong: no highlights come from there.
const NOTES_STOP_AT: [&str; 9] = [
    "which file",
    "download",
    "checksum",
    "build metadata",
    "how to update",
    "how this release",
    "known issues",
    "reporting",
    "thank you",
];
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
    fn highlights_are_the_group_titles() {
        let body = "## LARP `v1.2.0` — Shader batch\n\n> **Shader Cache Impact: FULL.** The first start recompiles.\n\n### What's new\n\n**Shader translation fixes**\n- Integer loads (#471).\n  - detail\n\n**Faster shader compilation**\n- Hashing.\n\n### Which file should I download?\n\n**Not this**";
        let (points, callout) = note_highlights(body);
        assert_eq!(
            points,
            ["Shader translation fixes", "Faster shader compilation"]
        );
        assert_eq!(
            callout.as_deref(),
            Some("Shader Cache Impact: FULL. The first start recompiles.")
        );
        // No group titles: the bold openings of the top-level points.
        let (points, callout) = note_highlights("- One\n  - nested\n- **Two.** (x)\n");
        assert_eq!(points, ["Two"]);
        assert_eq!(callout, None);
        // Neither: the points themselves.
        let (points, _) = note_highlights("- One\n  - nested\n- Two\n");
        assert_eq!(points, ["One", "Two"]);
    }

    #[test]
    fn highlights_of_test_build_notes() {
        let body = "## LarpCity `v1.2.4-linux`: Linux / Proton [Test]\n\n> - **For:** Linux with Proton.\n> - **Shader cache impact: FULL.** The first start rebuilds the cache once. If it asks Move or Copy, choose **Copy**.\n\n> [!WARNING]\n> **This is a [Test] build.**\n\n### What is new compared with `v1.2.3-linux.1`\n\n- **Now built on the NVIDIA and AMD releases.** It has:\n  - **nested** one;\n- **Shader crash fix for older Protons** (`#100`):\n\n### How this release was checked\n\n- **Not tested:** in-game.\n";
        let (points, callout) = note_highlights(body);
        assert_eq!(
            points,
            [
                "Now built on the NVIDIA and AMD releases",
                "Shader crash fix for older Protons"
            ]
        );
        assert_eq!(
            callout.as_deref(),
            Some("Shader cache impact: FULL. The first start rebuilds the cache once.")
        );
    }
}
