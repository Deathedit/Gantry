//! Installs a release into the Larp folder:
//! download → extract to staging → verify larp.exe against BUILD.txt →
//! back up the files it replaces → copy over → Linux fix-ups (Linux only).

use std::fs::{self, File};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use sha2::{Digest, Sha256};

use crate::build::Build;
use crate::larp;
use crate::release::{Asset, Release};
use crate::version::Version;

/// User files a FULL package also ships: never overwrite the user's copy.
const KEEP_IF_PRESENT: [&str; 2] = ["options.ini", "controls.ini"];

/// Emptied (into the backup) before a different build is installed over the
/// folder: the AMD build has replacement shaders the NVIDIA one lacks, and
/// they must not stay behind. Every package carries the whole folder.
const BUILD_SPECIFIC: [&str; 1] = ["bin/shader-replace"];

pub struct Dirs<'a> {
    pub larp_dir: &'a Path,
    pub cache_dir: &'a Path,
    pub backup_dir: &'a Path,
}

/// Picks the package: UPDATE over an existing install, FULL for a new folder.
pub fn pick_asset<'a>(release: &'a Release, larp_dir: &Path) -> Option<&'a Asset> {
    if larp::is_larp_dir(larp_dir) {
        release.update_zip.as_ref().or(release.full_zip.as_ref())
    } else {
        release.full_zip.as_ref()
    }
}

/// `progress(stage, fraction)` is called from this (worker) thread.
pub fn install(
    release: &Release,
    dirs: &Dirs<'_>,
    progress: &dyn Fn(&str, f32),
) -> anyhow::Result<Version> {
    let asset = pick_asset(release, dirs.larp_dir)
        .context("this release has no package for a new folder (FULL zip)")?;

    let downloads = dirs.cache_dir.join("downloads");
    let zip_path = downloads.join(&asset.name);
    download(asset, &zip_path, &|f| {
        progress(&format!("Downloading {}", asset.name), f * 0.7)
    })?;

    progress("Extracting", 0.72);
    let staging = dirs.cache_dir.join("staging");
    extract(&zip_path, &staging)?;
    let root = package_root(&staging)?;

    progress("Verifying SHA-256 against BUILD.txt", 0.86);
    verify(&root)?;

    progress(&format!("Installing into {}", dirs.larp_dir.display()), 0.9);
    let switching = Build::installed(dirs.larp_dir).is_some_and(|b| b != release.build);
    let clear: &[&str] = if switching { &BUILD_SPECIFIC } else { &[] };
    copy_over(&root, dirs.larp_dir, dirs.backup_dir, clear)?;
    linux_fixups(dirs.larp_dir)?;

    progress("Cleaning up", 0.98);
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_file(&zip_path);

    larp::installed_version(dirs.larp_dir).context("installed, but BUILD.txt has no version")
}

fn download(asset: &Asset, dest: &Path, progress: &dyn Fn(f32)) -> anyhow::Result<()> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = dest.with_extension("part");
    let resp = ureq::get(&asset.url)
        .header("User-Agent", crate::release::user_agent())
        .call()
        .with_context(|| format!("downloading {}", asset.name))?;
    let total = resp.body().content_length().unwrap_or(asset.size).max(1);
    let mut reader = resp.into_body().into_reader();
    let mut file = File::create(&part).with_context(|| format!("creating {}", part.display()))?;

    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).context("download interrupted")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        done += n as u64;
        progress((done as f32 / total as f32).min(1.0));
    }
    file.sync_all()?;
    if done != asset.size {
        bail!("download incomplete: {done} of {} bytes", asset.size);
    }
    fs::rename(&part, dest)?;
    Ok(())
}

/// Extracts into a fresh `dest`. Entries that would land outside it are refused.
fn extract(zip_path: &Path, dest: &Path) -> anyhow::Result<()> {
    if dest.exists() {
        fs::remove_dir_all(dest)?;
    }
    fs::create_dir_all(dest)?;
    let mut archive = zip::ZipArchive::new(File::open(zip_path)?).context("opening the zip")?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            bail!("the zip holds an unsafe path: {}", entry.name());
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = File::create(&out)?;
        io::copy(&mut entry, &mut file)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o755))?;
        }
    }
    Ok(())
}

/// The folder in staging that holds BUILD.txt (the zips wrap it in `Larp/`).
fn package_root(staging: &Path) -> anyhow::Result<PathBuf> {
    [staging.join("Larp"), staging.to_path_buf()]
        .into_iter()
        .find(|p| p.join("BUILD.txt").is_file() && p.join("bin/larp.exe").is_file())
        .context("the zip has no Larp/BUILD.txt and bin/larp.exe")
}

/// larp.exe must match the `larp.exe SHA-256:` line of the package's BUILD.txt.
fn verify(root: &Path) -> anyhow::Result<()> {
    let build = fs::read_to_string(root.join("BUILD.txt"))?;
    let expected = build
        .lines()
        .find_map(|l| {
            l.split_once("SHA-256:")
                .map(|(_, h)| h.trim().to_lowercase())
        })
        .context("BUILD.txt lists no SHA-256 for larp.exe")?;
    let mut hasher = Sha256::new();
    io::copy(&mut File::open(root.join("bin/larp.exe"))?, &mut hasher)?;
    let actual = format!("{:x}", hasher.finalize());
    if actual != expected {
        bail!("larp.exe does not match BUILD.txt (got {actual}, expected {expected})");
    }
    Ok(())
}

/// Copies every file of `src` into `dest`. Files it replaces are saved under
/// `backup` first (the previous backup is dropped). The folders in `clear`
/// that `src` also has are moved into `backup` first, so only `src`'s files
/// are in them afterwards.
fn copy_over(src: &Path, dest: &Path, backup: &Path, clear: &[&str]) -> anyhow::Result<()> {
    let mut files = Vec::new();
    walk(src, src, &mut files)?;
    if backup.exists() {
        fs::remove_dir_all(backup)?;
    }
    for dir in clear {
        let old = dest.join(dir);
        if !old.is_dir() || !src.join(dir).is_dir() {
            continue;
        }
        let mut old_files = Vec::new();
        walk(&old, &old, &mut old_files)?;
        for rel in old_files {
            let saved = backup.join(dir).join(&rel);
            fs::create_dir_all(saved.parent().unwrap_or(backup))?;
            fs::copy(old.join(&rel), &saved)
                .with_context(|| format!("backing up {}", old.join(&rel).display()))?;
        }
        fs::remove_dir_all(&old).with_context(|| format!("emptying {}", old.display()))?;
    }
    for rel in files {
        let target = dest.join(&rel);
        let keep = KEEP_IF_PRESENT.iter().any(|k| rel == Path::new(k));
        if target.exists() {
            if keep {
                continue;
            }
            let saved = backup.join(&rel);
            fs::create_dir_all(saved.parent().unwrap_or(backup))?;
            fs::copy(&target, &saved)
                .with_context(|| format!("backing up {}", target.display()))?;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src.join(&rel), &target)
            .with_context(|| format!("installing {}", target.display()))?;
    }
    Ok(())
}

fn walk(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(base, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}

/// Scripts executable; and common.sh only re-runs itself under
/// `nix develop` when the folder has a flake.nix (release zips do not, so on
/// NixOS that fallback fails with "flake.nix does not exist").
/// The Windows package has no `linux` folder: nothing to do.
fn linux_fixups(larp_dir: &Path) -> anyhow::Result<()> {
    let linux = larp_dir.join("linux");
    if !linux.is_dir() {
        return Ok(());
    }
    #[cfg(unix)]
    for entry in fs::read_dir(&linux)?.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "sh") {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
    }
    let common = linux.join("common.sh");
    if let Ok(text) = fs::read_to_string(&common)
        && let Some(patched) = patch_nix_reexec(&text)
    {
        fs::write(&common, patched)?;
    }
    Ok(())
}

fn patch_nix_reexec(text: &str) -> Option<String> {
    const OLD: &str = "  if ! command -v nix >/dev/null 2>&1; then\n";
    const NEW: &str =
        "  if [[ ! -f \"$repo_root/flake.nix\" ]] || ! command -v nix >/dev/null 2>&1; then\n";
    let func = text.find("larp_reexec_in_nix() {")?;
    let at = func + text[func..].find(OLD)?;
    let end = func + text[func..].find("\n}")?;
    if at > end {
        return None;
    }
    Some(format!("{}{NEW}{}", &text[..at], &text[at + OLD.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_only_the_reexec_function_once() {
        let text = "other() {\n  if ! command -v nix >/dev/null 2>&1; then\n  fi\n}\n\
                    larp_reexec_in_nix() {\n  shift 2\n  if ! command -v nix >/dev/null 2>&1; then\n    return 1\n  fi\n}\n";
        let patched = patch_nix_reexec(text).unwrap();
        assert!(patched.starts_with("other() {\n  if ! command -v nix"));
        assert!(patched.contains("flake.nix\" ]] || ! command -v nix"));
        assert_eq!(patch_nix_reexec(&patched), None);
    }

    #[test]
    fn switching_builds_replaces_the_shader_folder() {
        let tmp = std::env::temp_dir().join(format!("gantry-test-{}", std::process::id()));
        let (src, dest, backup) = (tmp.join("src"), tmp.join("dest"), tmp.join("backup"));
        let write = |path: PathBuf, text: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(dest.join("bin/shader-replace/amd-only.dxil"), "amd");
        write(dest.join("bin/shader-replace/shared.dxil"), "amd");
        write(dest.join("bin/larp.exe"), "amd");
        write(dest.join("options.ini"), "mine");
        write(src.join("bin/shader-replace/shared.dxil"), "nvidia");
        write(src.join("bin/larp.exe"), "nvidia");
        write(src.join("options.ini"), "theirs");

        copy_over(&src, &dest, &backup, &BUILD_SPECIFIC).unwrap();
        let read = |p: PathBuf| fs::read_to_string(p).unwrap();
        assert!(!dest.join("bin/shader-replace/amd-only.dxil").exists());
        assert_eq!(read(dest.join("bin/shader-replace/shared.dxil")), "nvidia");
        assert_eq!(read(dest.join("bin/larp.exe")), "nvidia");
        assert_eq!(read(dest.join("options.ini")), "mine");
        assert_eq!(read(backup.join("bin/shader-replace/amd-only.dxil")), "amd");
        assert_eq!(read(backup.join("bin/shader-replace/shared.dxil")), "amd");
        assert_eq!(read(backup.join("bin/larp.exe")), "amd");
        fs::remove_dir_all(&tmp).unwrap();
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    /// `GANTRY_TEST_INSTALL_DIR=/copy/of/Larp cargo test -- --ignored`:
    /// installs the latest release into that folder (use a copy!).
    #[test]
    #[ignore = "network; writes to GANTRY_TEST_INSTALL_DIR"]
    fn installs_latest_into_a_copy() {
        let Some(dir) = std::env::var_os("GANTRY_TEST_INSTALL_DIR") else {
            return;
        };
        #[allow(deprecated)] // ring: no post-quantum key exchange, which GitHub does not need.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let dir = PathBuf::from(dir);
        let cache = dir.with_extension("cache");
        let release = crate::release::fetch_latest(crate::build::wanted(None), false).unwrap();
        let dirs = Dirs {
            larp_dir: &dir,
            cache_dir: &cache,
            backup_dir: &cache.join("backup"),
        };
        let v = install(&release, &dirs, &|stage, f| {
            println!("{:>3.0}% {stage}", f * 100.0)
        })
        .unwrap();
        assert_eq!(v, release.version);
    }
}
