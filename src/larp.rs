//! The installed larp package: its version, its health and launching it.
//!
//! On Linux that goes through larp's scripts in `linux/` (`setup.sh --check`,
//! `run.sh`, settings in `linux.env`). On Windows larp has no such scripts:
//! `bin\launch.ps1` starts the game, which it finds through `game-dir.txt`.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::Context as _;

use crate::build::{self, Build};
use crate::version::Version;

/// True on Windows: no Proton, larp runs natively through `bin\launch.ps1`.
pub const WINDOWS: bool = cfg!(windows);

/// The game's executable, in the folder `game-dir.txt` names.
pub const GAME_EXE: &str = "game_scarlett_master.exe";

/// True for an extracted larp package for this platform: the Linux one has
/// `linux/run.sh`, the Windows one `bin/launch.ps1`.
pub fn is_larp_dir(dir: &Path) -> bool {
    let launcher = if WINDOWS {
        "bin/launch.ps1"
    } else {
        "linux/run.sh"
    };
    dir.join("bin/larp.exe").is_file() && dir.join(launcher).is_file()
}

/// Windows: the game's folder, from the package's `game-dir.txt` (written by
/// larp's configure.cmd, or by Gantry).
pub fn game_dir(larp_dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(larp_dir.join("game-dir.txt")).ok()?;
    let line = text.trim_start_matches('\u{feff}').lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

/// Windows: names the game's folder in `game-dir.txt`, as configure.cmd does.
/// UTF-8 with a BOM: Windows PowerShell 5 reads a file without one as ANSI,
/// which would garble a folder name outside ASCII.
pub fn set_game_dir(larp_dir: &Path, game_dir: &Path) -> anyhow::Result<()> {
    let file = larp_dir.join("game-dir.txt");
    std::fs::write(&file, format!("\u{feff}{}\r\n", game_dir.display()))
        .with_context(|| format!("writing {}", file.display()))
}

/// The version on the first line of `BUILD.txt` (`LARP v1.1.11 - ...`).
pub fn installed_version(dir: &Path) -> Option<Version> {
    let text = std::fs::read_to_string(dir.join("BUILD.txt")).ok()?;
    Version::find_in(text.lines().next()?)
}

#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub value: String,
    pub ok: bool,
}

/// What `setup.sh --check` reported.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub checks: Vec<Check>,
    /// larp's WINEPREFIX (the umu folder holding `pfx/`).
    pub prefix: Option<PathBuf>,
    /// The Proton run.sh will use.
    pub proton: Option<PathBuf>,
    /// The prefix has no usable (Windows 10+) d3dcompiler_47.dll.
    pub needs_d3dcompiler: bool,
}

/// The System card's rows: from `linux/setup.sh --check` (read-only) on Linux,
/// from the package itself on Windows.
pub fn system_checks(dir: &Path) -> anyhow::Result<Report> {
    if WINDOWS {
        return Ok(windows_checks(dir));
    }
    let out = shell_command(dir, "setup.sh")
        .arg("--check")
        .stdin(Stdio::null())
        .output()
        .context("running setup.sh --check")?;
    if !out.status.success() {
        anyhow::bail!(
            "setup.sh --check failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let report = String::from_utf8_lossy(&out.stdout);
    let field = |key: &str| {
        report.lines().find_map(|l| {
            let (k, v) = l.trim().split_once(':')?;
            (k.trim() == key).then(|| v.trim().to_owned())
        })
    };

    let mut checks = Vec::new();
    if let Some(proton) = field("proton") {
        let ok = proton != "MISSING";
        checks.push(Check {
            name: "Proton",
            value: if ok {
                crate::proton::build_name(Path::new(&proton))
            } else {
                "not found".into()
            },
            ok,
        });
    }
    if let Some(umu) = field("umu-run") {
        let ok = umu != "MISSING";
        checks.push(Check {
            name: "umu-run",
            value: if ok {
                "installed".into()
            } else {
                "not found".into()
            },
            ok,
        });
    }
    if let Some(prefix) = field("prefix init") {
        let ok = prefix == "yes";
        checks.push(Check {
            name: "Wine prefix",
            value: if ok {
                "ready".into()
            } else {
                "not set up".into()
            },
            ok,
        });
    }
    let prefix = field("wineprefix").map(PathBuf::from);
    let proton = field("proton")
        .filter(|p| p != "MISSING")
        .map(PathBuf::from);
    let mut needs_d3dcompiler = false;
    if let Some(prefix) = &prefix {
        // setup.sh calls winetricks' 2013 build "native" too; it is not usable.
        let dll = prefix.join("pfx/drive_c/windows/system32/d3dcompiler_47.dll");
        let (value, ok) = match crate::setup::x64_file_version(&dll) {
            Some(v) if crate::setup::is_modern(v) => {
                (format!("native {}.{}.{}", v.0, v.1, v.2), true)
            }
            Some(_) => ("2013 build · RT off".to_owned(), false),
            None => ("builtin · RT off".to_owned(), false),
        };
        needs_d3dcompiler = !ok;
        checks.push(Check {
            name: "d3dcompiler_47",
            value,
            ok,
        });
    }
    let dlss: Vec<bool> = ["nvngx_dlss.dll", "nvngx_dlssg.dll", "nvngx_dlssd.dll"]
        .iter()
        .filter_map(|dll| field(dll).map(|v| v.starts_with("present")))
        .collect();
    if !dlss.is_empty() {
        let present = dlss.iter().filter(|p| **p).count();
        checks.push(Check {
            name: "DLSS",
            value: format!("{present} / {} DLLs", dlss.len()),
            ok: dlss[0],
        });
    }
    let gpu = nvidia_gpu().or_else(|| field("gpu"));
    if let Some(gpu) = gpu {
        checks.push(Check {
            name: "GPU",
            ok: gpu != "unknown",
            value: gpu,
        });
    }
    Ok(Report {
        checks,
        prefix,
        proton,
        needs_d3dcompiler,
    })
}

/// Windows: the game folder, the build, its upscaler DLLs (DLSS, or FSR for
/// the AMD build) and the GPU. Proton, the prefix and d3dcompiler do not
/// apply (Windows has its own d3dcompiler).
fn windows_checks(dir: &Path) -> Report {
    let mut checks = Vec::new();
    let game = game_dir(dir);
    let game_ok = game.as_ref().is_some_and(|g| g.join(GAME_EXE).is_file());
    checks.push(Check {
        name: "Game folder",
        value: match &game {
            Some(_) if game_ok => "found".into(),
            Some(_) => "no game there".into(),
            None => "not chosen".into(),
        },
        ok: game_ok,
    });
    let installed = Build::installed(dir).unwrap_or(Build::Nvidia);
    checks.push(Check {
        name: "Build",
        value: installed.label().into(),
        ok: true,
    });
    let (name, folder, dlls) = match installed {
        Build::Amd => (
            "FSR",
            dir.join("bin/fsr"),
            [
                "amd_fidelityfx_loader_dx12.dll",
                "amd_fidelityfx_upscaler_dx12.dll",
                "amd_fidelityfx_framegeneration_dx12.dll",
            ],
        ),
        _ => (
            "DLSS",
            dir.join("bin/dlss"),
            ["nvngx_dlss.dll", "nvngx_dlssg.dll", "nvngx_dlssd.dll"],
        ),
    };
    let present = dlls.iter().filter(|d| folder.join(d).is_file()).count();
    checks.push(Check {
        name,
        value: format!("{present} / {} DLLs", dlls.len()),
        ok: folder.join(dlls[0]).is_file(),
    });
    // Also makes the GPUs known to Settings' "Auto" early on.
    let gpus = build::gpus();
    let gpu = nvidia_gpu().or_else(|| build::main_gpu(gpus).map(|g| g.name.clone()));
    if let Some(gpu) = gpu {
        checks.push(Check {
            name: "GPU",
            value: gpu,
            ok: true,
        });
    }
    Report {
        checks,
        ..Report::default()
    }
}

/// `RTX 5080 · 615.78.08` from nvidia-smi, when there is one.
fn nvidia_gpu() -> Option<String> {
    let out = hidden(Command::new("nvidia-smi"))
        .args(["--query-gpu=name,driver_version", "--format=csv,noheader"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (name, driver) = text.lines().next()?.split_once(',')?;
    let name = name
        .trim()
        .trim_start_matches("NVIDIA ")
        .trim_start_matches("GeForce ");
    Some(format!("{name} · {}", driver.trim()))
}

/// Starts the game. Linux: `linux/run.sh`, the game from `LARP_GAME_EXE` in
/// linux.env. Windows: `bin\launch.ps1` (what series-x.cmd runs), the game
/// from game-dir.txt. Everything else comes from larp's own settings (F10
/// menu, options.ini). Output goes to `log`.
pub fn launch(dir: &Path, log: &Path) -> anyhow::Result<Child> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let out = File::create(log).with_context(|| format!("creating {}", log.display()))?;
    let err = out.try_clone()?;
    let (mut cmd, what) = if WINDOWS {
        let mut cmd = hidden(Command::new("powershell"));
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(dir.join("bin").join("launch.ps1"))
            .current_dir(dir);
        (cmd, "launch.ps1")
    } else {
        (shell_command(dir, "run.sh"), "run.sh")
    };
    cmd.stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .with_context(|| format!("starting {what}"))
}

/// Windows: no console window for a console program started from Gantry
/// (a GUI app, so each one would open its own).
#[cfg_attr(not(windows), allow(unused_mut))]
pub fn hidden(mut cmd: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// `bash linux/<script>` from the linux folder, so a lost executable bit
/// does not matter. LD_LIBRARY_PATH is dropped: in the dev shell it holds
/// Gantry's GUI libraries, which Proton must not pick up.
fn shell_command(dir: &Path, script: &str) -> Command {
    let linux = dir.join("linux");
    let mut cmd = Command::new("bash");
    cmd.arg(linux.join(script))
        .current_dir(&linux)
        .env_remove("LD_LIBRARY_PATH");
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_dir_round_trips_with_a_bom() {
        let dir = std::env::temp_dir().join(format!("gantry-game-dir-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(game_dir(&dir), None);
        let game = Path::new("D:/Games/GTA VI ü");
        set_game_dir(&dir, game).unwrap();
        let raw = std::fs::read(dir.join("game-dir.txt")).unwrap();
        assert!(raw.starts_with(b"\xEF\xBB\xBF"));
        assert_eq!(game_dir(&dir).as_deref(), Some(game));
        // As configure.ps1 writes it (PowerShell 7: no BOM, CRLF).
        std::fs::write(dir.join("game-dir.txt"), "E:\\GTA6\r\n").unwrap();
        assert_eq!(game_dir(&dir), Some(PathBuf::from("E:\\GTA6")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `GANTRY_TEST_LARP_DIR=/path/to/Larp cargo test -- --ignored`
    #[test]
    #[ignore = "needs a larp install"]
    fn checks_a_real_install() {
        let Some(dir) = std::env::var_os("GANTRY_TEST_LARP_DIR") else {
            return;
        };
        let dir = Path::new(&dir);
        assert!(is_larp_dir(dir));
        println!("installed: {:?}", installed_version(dir));
        for c in system_checks(dir).unwrap().checks {
            println!("{:<16} {:<28} ok={}", c.name, c.value, c.ok);
        }
    }
}
