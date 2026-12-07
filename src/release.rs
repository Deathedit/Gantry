//! larp releases on GitHub.

use anyhow::Context as _;
use serde::Deserialize;

use crate::build::Build;
use crate::version::Version;

const REPO: &str = "larpcity/larp";
pub const RELEASES_PAGE: &str = "https://github.com/larpcity/larp/releases";

#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    /// The tag as published: `v1.2.3`, `v1.2.3-linux.1`.
    pub tag: String,
    /// A test build, published as a GitHub pre-release.
    pub pre_release: bool,
    /// The build its zips are for.
    pub build: Build,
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
    /// ISO 8601, so it orders as text.
    #[serde(default)]
    published_at: Option<String>,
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

/// The newest release with a package for `build`. Drafts are skipped, and
/// so are pre-releases (larp's test builds: `v1.2.3-linux.1`) unless
/// `pre_releases`. Of two with the same version, the later published wins.
pub fn fetch_latest(build: Build, pre_releases: bool) -> anyhow::Result<Release> {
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
        .filter(|r| !r.draft && (pre_releases || !r.prerelease))
        .filter_map(|r| {
            let version = if pre_releases {
                Version::parse_any(&r.tag_name)?
            } else {
                Version::parse_tag(&r.tag_name)?
            };
            let find = |kind: &str| {
                build.packages().iter().find_map(|package| {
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
            let published = r.published_at.unwrap_or_default();
            let release = Release {
                version,
                tag: r.tag_name,
                pre_release: r.prerelease,
                build,
                notes: r.body.unwrap_or_default(),
                url: r.html_url,
                update_zip,
                full_zip,
            };
            Some((release, published))
        })
        .max_by(|(a, pa), (b, pb)| a.version.cmp(&b.version).then_with(|| pa.cmp(pb)))
        .map(|(release, _)| release)
        .with_context(|| {
            let kind = if pre_releases {
                "release"
            } else {
                "stable release"
            };
            format!("no {kind} has a {} package", build.packages()[0])
        })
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
        for (build, pre) in [Build::Linux, Build::Nvidia, Build::Amd]
            .into_iter()
            .flat_map(|b| [(b, false), (b, true)])
        {
            let r = fetch_latest(build, pre).unwrap();
            println!(
                "{build:?} pre={pre}: {} ({}) update={:?} full={:?}",
                r.version,
                r.tag,
                r.update_zip.as_ref().map(|a| &a.name),
                r.full_zip.as_ref().map(|a| &a.name)
            );
            assert!(r.update_zip.is_some() || r.full_zip.is_some());
        }
    }
}
