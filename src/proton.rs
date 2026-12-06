//! Finds the Proton builds installed through Steam: official ones in every
//! Steam library, and custom ones (GE-Proton, CachyOS…) in compatibilitytools.d.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Proton {
    /// The folder holding the `proton` script: what PROTONPATH names.
    pub path: PathBuf,
    /// Folder name, plus the build from its `version` file when it differs
    /// (`Proton-GE Latest (GE-Proton11-16)`).
    pub label: String,
}

pub fn installed(home: &Path) -> Vec<Proton> {
    let mut candidates = Vec::new();
    for root in steam_roots(home) {
        candidates.extend(children(&root.join("compatibilitytools.d")));
    }
    for lib in steam_libraries(home) {
        candidates.extend(
            children(&lib.join("steamapps/common"))
                .into_iter()
                .filter(|p| file_name(p).starts_with("Proton")),
        );
    }

    let mut seen = HashSet::new();
    let mut found: Vec<Proton> = candidates
        .into_iter()
        .filter(|p| p.join("proton").is_file())
        .filter(|p| seen.insert(p.canonicalize().unwrap_or_else(|_| p.clone())))
        .map(|path| Proton {
            label: label(&path),
            path,
        })
        .collect();
    found.sort_by_key(|p| p.label.to_lowercase());
    found
}

fn steam_roots(home: &Path) -> Vec<PathBuf> {
    [
        home.join(".local/share/Steam"),
        home.join(".steam/root"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
    .into_iter()
    .filter(|r| r.is_dir())
    .collect()
}

/// Every Steam library: each Steam install plus the folders in its
/// libraryfolders.vdf, each listed once.
pub fn steam_libraries(home: &Path) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    steam_roots(home)
        .into_iter()
        .flat_map(|root| {
            let vdf = root.join("steamapps/libraryfolders.vdf");
            std::iter::once(root).chain(library_paths(&vdf))
        })
        .filter(|lib| lib.is_dir())
        .filter(|lib| seen.insert(lib.canonicalize().unwrap_or_else(|_| lib.clone())))
        .collect()
}

/// The build in a Proton folder's `version` file (`GE-Proton11-16`), else
/// the folder name. Short enough for a status row.
pub fn build_name(path: &Path) -> String {
    build(path).unwrap_or_else(|| file_name(path))
}

fn build(path: &Path) -> Option<String> {
    std::fs::read_to_string(path.join("version"))
        .ok()
        .and_then(|v| v.split_whitespace().nth(1).map(str::to_owned))
}

/// The build name for a Proton folder, e.g. for showing the current choice.
pub fn label(path: &Path) -> String {
    let name = file_name(path);
    let build = build(path);
    match build {
        Some(b) if b != name && !name.contains(b.as_str()) => format!("{name} ({b})"),
        _ => name,
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn children(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

/// The `"path"` entries of Steam's libraryfolders.vdf.
fn library_paths(vdf: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(vdf) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let mut quoted = line.split('"').skip(1).step_by(2);
            match (quoted.next(), quoted.next()) {
                (Some("path"), Some(p)) => Some(PathBuf::from(p.replace("\\\\", "\\"))),
                _ => None,
            }
        })
        .collect()
}
