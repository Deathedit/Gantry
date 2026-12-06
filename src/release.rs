//! larp releases on GitHub.

use anyhow::Context as _;
use serde::Deserialize;

use crate::version::Version;

const REPO: &str = "gamingwithhomie/larp";
pub const RELEASES_PAGE: &str = "https://github.com/gamingwithhomie/larp/releases";

#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    pub notes: String,
    pub url: String,
    /// Small zip to extract over an existing folder.
    pub update_zip: Option<Asset>,
    /// Whole package, for a new folder.
    pub full_zip: Option<Asset>,
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub url: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    body: Option<String>,
    html_url: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    size: u64,
    browser_download_url: String,
}

pub fn user_agent() -> String {
    format!("gantry/{}", env!("CARGO_PKG_VERSION"))
}

/// The package names for this platform, as in `larp-v1.2.0-<package>-UPDATE.zip`:
/// v1.2.0 renamed `windows-nvidia` to `windows` and `linux-proton` to `linux`.
/// A release is searched for each name in turn. `windows-amd` is a different
/// build and never matches `-windows-UPDATE.zip`.
pub const PACKAGES: &[&str] = if cfg!(windows) {
    &["windows", "windows-nvidia"]
} else {
    &["linux", "linux-proton"]
};

/// The newest stable release with a package for this platform (Linux/Proton
/// or Windows/NVIDIA). Test branches (`v1.1.8-amd`), drafts and pre-releases
/// are skipped.
pub fn fetch_latest() -> anyhow::Result<Release> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let mut resp = ureq::get(&url)
        .header("User-Agent", user_agent())
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("asking GitHub for releases")?;
    let list: Vec<GhRelease> = resp
        .body_mut()
        .read_json()
        .context("reading GitHub's release list")?;

    list.into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let version = Version::parse_tag(&r.tag_name)?;
            let find = |kind: &str| {
                PACKAGES.iter().find_map(|package| {
                    let suffix = format!("-{package}-{kind}.zip");
                    r.assets
                        .iter()
                        .find(|a| a.name.ends_with(&suffix))
                        .map(|a| Asset {
                            name: a.name.clone(),
                            size: a.size,
                            url: a.browser_download_url.clone(),
                        })
                })
            };
            let update_zip = find("UPDATE");
            let full_zip = find("FULL");
            if update_zip.is_none() && full_zip.is_none() {
                return None;
            }
            Some(Release {
                version,
                notes: r.body.unwrap_or_default(),
                url: r.html_url,
                update_zip,
                full_zip,
            })
        })
        .max_by_key(|r| r.version)
        .with_context(|| format!("no stable release has a {} package", PACKAGES[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -- --ignored`: asks the real GitHub API.
    #[test]
    #[ignore = "network"]
    fn fetches_latest_release() {
        #[allow(deprecated)] // ring: no post-quantum key exchange, which GitHub does not need.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let r = fetch_latest().unwrap();
        println!(
            "{} update={:?} full={:?}",
            r.version,
            r.update_zip.as_ref().map(|a| &a.name),
            r.full_zip.as_ref().map(|a| &a.name)
        );
        assert!(r.update_zip.is_some() || r.full_zip.is_some());
    }
}
