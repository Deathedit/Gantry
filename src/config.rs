//! Gantry's own settings (`~/.config/gantry/config.toml`,
//! `%APPDATA%\gantry\config\config.toml` on Windows).
//!
//! Only what larp's own scripts do not know about lives here. The game path,
//! Proton and graphics defaults stay in larp's files (`linux.env` on Linux,
//! see [`crate::envfile`]; `game-dir.txt` and `options.ini` on Windows), so
//! launching from Gantry and from larp's scripts behave the same.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use crate::build::Build;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The extracted `Larp` folder (holds `bin/larp.exe`).
    pub larp_dir: Option<PathBuf>,
    pub check_on_startup: bool,
    /// Close the window into a tray icon while the game runs.
    pub tray_while_playing: bool,
    /// Windows: `"nvidia"` or `"amd"` to install that build whatever the GPU;
    /// unset picks it by the GPUs found.
    pub windows_build: Option<Build>,
    /// Also offer pre-releases: larp's test builds (`v1.2.3-linux.1`).
    pub pre_releases: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            larp_dir: None,
            check_on_startup: true,
            tray_while_playing: true,
            windows_build: None,
            pre_releases: false,
        }
    }
}

impl Config {
    /// Loads the config, or the defaults with the reason it could not be read.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(config) => (config, None),
                Err(e) => (Self::default(), Some(format!("{}: {e}", path.display()))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (Self::default(), Some(format!("{}: {e}", path.display()))),
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self)?;
        std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
    }
}

/// Where Gantry and larp keep their files.
#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    pub config_file: PathBuf,
    /// Downloads, staging, the last update's backup and the last run's log.
    pub cache_dir: PathBuf,
    /// `~/.local/share/gantry` (`%LOCALAPPDATA%\gantry\data` on Windows):
    /// holds a larp that Gantry installed.
    pub data_dir: PathBuf,
    /// larp's own settings file, read by run.sh (Linux only).
    pub larp_env: PathBuf,
}

impl Paths {
    pub fn resolve() -> Option<Self> {
        let dirs = directories::ProjectDirs::from("", "", "gantry")?;
        let base = directories::BaseDirs::new()?;
        // run.sh honours LARP_LINUX_CONFIG first, then XDG_CONFIG_HOME.
        let larp_env = std::env::var_os("LARP_LINUX_CONFIG")
            .map(PathBuf::from)
            .unwrap_or_else(|| base.config_dir().join("larp/linux.env"));
        Some(Self {
            home: base.home_dir().to_path_buf(),
            config_file: dirs.config_dir().join("config.toml"),
            cache_dir: dirs.cache_dir().to_path_buf(),
            // Local, not roaming, on Windows: the package is large.
            data_dir: dirs.data_local_dir().to_path_buf(),
            larp_env,
        })
    }

    pub fn run_log(&self) -> PathBuf {
        self.cache_dir.join("last-run.log")
    }

    /// Where a fresh install goes. Not `~/.local/share/larp` itself: that is
    /// larp's own data folder (prefix, saves, DLSS, play.log), and larp's
    /// scripts refuse to run when it is inside the package.
    pub fn default_install_dir(&self) -> PathBuf {
        self.data_dir.join("larp")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.cache_dir.join("backup")
    }
}
