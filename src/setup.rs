//! First-time setup after a fresh install, and the d3dcompiler_47.dll fix.
//!
//! larp's setup.sh installs d3dcompiler_47.dll with winetricks, which gives
//! Microsoft's 2013 build (6.3.9600). That build cannot compile shader model
//! 5.1, so larp's own shaders fail and ray tracing stays off. Microsoft ships
//! newer builds with Edge WebView, CEF and many launchers, and Steam prefixes
//! usually hold one: [`find_d3dcompiler`] looks for the newest x64 copy.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, bail};

/// `bash linux/setup.sh` without the winetricks step (handled by
/// [`install_d3dcompiler`]) and with larp's bundled DLSS DLLs.
/// LARP_NO_NIX_AUTO: release zips have no flake.nix to re-run under.
pub fn first_time(larp_dir: &Path) -> anyhow::Result<()> {
    let linux = larp_dir.join("linux");
    let out = Command::new("bash")
        .arg(linux.join("setup.sh"))
        .arg("--skip-d3dcompiler")
        .arg("--dlss-dir")
        .arg(larp_dir.join("bin/dlss"))
        .current_dir(&linux)
        .env("LARP_NO_NIX_AUTO", "1")
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .output()
        .context("running setup.sh")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("setup.sh failed: {}", last_lines(&err, 3));
    }
    Ok(())
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join(" ")
}

/// A Windows file version, `10.0.28000.2270`.
pub type FileVersion = (u32, u32, u32, u32);

pub fn version_string(v: FileVersion) -> String {
    format!("{}.{}.{}.{}", v.0, v.1, v.2, v.3)
}

/// The `FileVersion` of a PE file's version resource, if it is an x64 DLL.
pub fn x64_file_version(path: &Path) -> Option<FileVersion> {
    let data = std::fs::read(path).ok()?;
    let pe = u32::from_le_bytes(data.get(0x3c..0x40)?.try_into().ok()?) as usize;
    let machine = u16::from_le_bytes(data.get(pe + 4..pe + 6)?.try_into().ok()?);
    if machine != 0x8664 {
        return None;
    }
    let key: Vec<u8> = "FileVersion"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let at = data.windows(key.len()).position(|w| w == key)? + key.len();
    // Skip the key's NUL padding, then read UTF-16 up to the next NUL.
    let (pairs, _) = data[at..].as_chunks::<2>();
    let units: Vec<u16> = pairs
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .skip_while(|u| *u == 0)
        .take_while(|u| *u != 0)
        .take(64)
        .collect();
    let text = String::from_utf16_lossy(&units);
    let mut parts = text.split_whitespace().next()?.split('.');
    let mut next = || parts.next()?.parse().ok();
    Some((next()?, next()?, next()?, next()?))
}

/// Usable for larp: Windows 10 SDK builds and later (major 10).
pub fn is_modern(v: FileVersion) -> bool {
    v.0 >= 10
}

/// The newest x64 d3dcompiler_47.dll from Windows 10+ in the Steam
/// libraries' game folders and Proton prefixes.
pub fn find_d3dcompiler(home: &Path) -> Option<(PathBuf, FileVersion)> {
    let mut roots = Vec::new();
    for lib in crate::proton::steam_libraries(home) {
        roots.push(lib.join("steamapps/compatdata"));
        roots.push(lib.join("steamapps/common"));
    }
    let mut best: Option<(PathBuf, FileVersion)> = None;
    for root in roots {
        walk(&root, 11, &mut |path| {
            if let Some(v) = x64_file_version(path).filter(|v| is_modern(*v))
                && best.as_ref().is_none_or(|(_, b)| v > *b)
            {
                best = Some((path.to_path_buf(), v));
            }
        });
    }
    best
}

fn walk(dir: &Path, depth: u32, found: &mut dyn FnMut(&Path)) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, depth - 1, found);
        } else if kind.is_file()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("d3dcompiler_47.dll")
        {
            found(&path);
        }
    }
}

/// Copies `src` into the prefix's system32 (keeping the old file as
/// `d3dcompiler_47.dll.old`) and makes Wine prefer it over its builtin.
/// `prefix` is larp's WINEPREFIX (the umu folder holding `pfx/`).
pub fn install_d3dcompiler(src: &Path, prefix: &Path, proton: &Path) -> anyhow::Result<()> {
    let pfx = prefix.join("pfx");
    let system32 = pfx.join("drive_c/windows/system32");
    if !system32.is_dir() {
        bail!("the Wine prefix is not set up yet ({})", system32.display());
    }
    let dest = system32.join("d3dcompiler_47.dll");
    let old = system32.join("d3dcompiler_47.dll.old");
    if dest.exists() && !old.exists() {
        std::fs::rename(&dest, &old).context("keeping the old d3dcompiler_47.dll")?;
    }
    std::fs::copy(src, &dest).context("copying d3dcompiler_47.dll")?;

    let user_reg = std::fs::read_to_string(pfx.join("user.reg")).unwrap_or_default();
    if !user_reg.contains("\"*d3dcompiler_47\"=\"native\"") {
        let status = Command::new("umu-run")
            .args([
                "reg",
                "add",
                r"HKCU\Software\Wine\DllOverrides",
                "/v",
                "*d3dcompiler_47",
                "/d",
                "native",
                "/f",
            ])
            .env("WINEPREFIX", prefix)
            .env("GAMEID", "umu-default")
            .env("PROTONPATH", proton)
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("running umu-run to set the DLL override")?;
        if !status.success() {
            bail!("umu-run could not set the d3dcompiler_47 override");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -- --ignored --nocapture`: searches this PC's Steam libraries.
    #[test]
    #[ignore = "scans the real Steam libraries"]
    fn finds_a_modern_d3dcompiler() {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap();
        let found = find_d3dcompiler(&home);
        if let Some((path, v)) = &found {
            println!("{} {}", version_string(*v), path.display());
        }
        assert!(found.is_some_and(|(_, v)| is_modern(v)));
    }
}
