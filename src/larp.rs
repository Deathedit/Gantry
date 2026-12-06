//! The installed larp package: its version, its health (`setup.sh --check`)
//! and launching it (`run.sh`).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::Context as _;

use crate::version::Version;

/// True for an extracted larp Linux package.
pub fn is_larp_dir(dir: &Path) -> bool {
    dir.join("bin/larp.exe").is_file() && dir.join("linux/run.sh").is_file()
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

/// Runs `linux/setup.sh --check` (read-only) and turns its report into rows.
pub fn system_checks(dir: &Path) -> anyhow::Result<Report> {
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

/// `RTX 5080 · 615.78.08` from nvidia-smi, when there is one.
fn nvidia_gpu() -> Option<String> {
    let out = Command::new("nvidia-smi")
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

/// Starts `linux/run.sh`. The game comes from `LARP_GAME_EXE` in linux.env,
/// everything else from larp's own settings (F10 menu). Output goes to `log`.
pub fn launch(dir: &Path, log: &Path) -> anyhow::Result<Child> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let out = File::create(log).with_context(|| format!("creating {}", log.display()))?;
    let err = out.try_clone()?;
    shell_command(dir, "run.sh")
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .context("starting run.sh")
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
