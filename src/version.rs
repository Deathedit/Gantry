//! larp release versions: `v1.1.11`. Tags with a suffix (`v1.2.3-linux.1`)
//! are test builds, published as pre-releases: [`Version::parse_tag`] refuses
//! them, [`Version::parse_any`] reads their revision.

use std::fmt;

/// Major, minor, patch, and a test build's revision: `v1.2.3-amd.2` is
/// (1, 2, 3, 2), above `v1.2.3-amd.1`; a release and `v1.2.3-amd` have 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32, pub u32);

impl Version {
    /// Parses `v1.2.3` (or `1.2.3`). Anything else, suffixes included, is `None`.
    pub fn parse_tag(s: &str) -> Option<Self> {
        let (major, minor, patch) = numbers(s)?;
        Some(Self(major, minor, patch, 0))
    }

    /// Also a test build's tag: `v1.2.3-linux.1` (revision 1), `v1.2.3-amd`
    /// (0), or larp's `v1.1.12.2` for `v1.1.12-amd.2`.
    pub fn parse_any(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some(v) = Self::parse_tag(s) {
            return Some(v);
        }
        if let Some((nums, suffix)) = s.split_once('-') {
            let (major, minor, patch) = numbers(nums)?;
            let rev = match suffix.rsplit_once('.') {
                Some((_, n)) => n.parse().ok()?,
                None => 0,
            };
            return Some(Self(major, minor, patch, rev));
        }
        let (nums, rev) = s.rsplit_once('.')?;
        let (major, minor, patch) = numbers(nums)?;
        Some(Self(major, minor, patch, rev.parse().ok()?))
    }

    /// The first whitespace-separated word of `text` that is a version, a
    /// test build's included. For BUILD.txt's first line.
    pub fn find_in(text: &str) -> Option<Self> {
        text.split_whitespace().find_map(Self::parse_any)
    }
}

/// `v1.2.3` → (1, 2, 3).
fn numbers(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim();
    let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
    let mut parts = s.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

impl fmt::Display for Version {
    /// `v1.2.3`; a test build's revision as larp writes it: `v1.2.3.1`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}.{}.{}", self.0, self.1, self.2)?;
        if self.3 > 0 {
            write!(f, ".{}", self.3)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_tags_only() {
        assert_eq!(Version::parse_tag("v1.1.11"), Some(Version(1, 1, 11, 0)));
        assert_eq!(Version::parse_tag("1.2.3"), Some(Version(1, 2, 3, 0)));
        assert_eq!(Version::parse_tag("v1.1.8-amd"), None);
        assert_eq!(Version::parse_tag("v1.1"), None);
    }

    #[test]
    fn parses_test_build_tags() {
        assert_eq!(Version::parse_any("v1.2.3"), Some(Version(1, 2, 3, 0)));
        assert_eq!(
            Version::parse_any("v1.2.3-linux.1"),
            Some(Version(1, 2, 3, 1))
        );
        assert_eq!(Version::parse_any("v1.2.3-amd"), Some(Version(1, 2, 3, 0)));
        assert_eq!(Version::parse_any("v1.1.12.2"), Some(Version(1, 1, 12, 2)));
        assert_eq!(Version::parse_any("v1.2-amd"), None);
        assert_eq!(Version::parse_any("LARP"), None);
        assert_eq!(Version(1, 2, 3, 1).to_string(), "v1.2.3.1");
        assert_eq!(Version(1, 2, 3, 0).to_string(), "v1.2.3");
    }

    #[test]
    fn finds_version_in_build_txt() {
        let line = "LARP v1.1.11 - Linux / SteamOS / Proton [Stable]";
        assert_eq!(Version::find_in(line), Some(Version(1, 1, 11, 0)));
        let amd = "LARP v1.1.12-amd.2 - Windows (AMD Radeon) [Pre-release Test]";
        assert_eq!(Version::find_in(amd), Some(Version(1, 1, 12, 2)));
        let linux = "LARP v1.2.3-linux.1 - Linux/Proton [Test] (UPDATE)";
        assert_eq!(Version::find_in(linux), Some(Version(1, 2, 3, 1)));
    }

    #[test]
    fn orders_numerically() {
        assert!(Version(1, 1, 10, 0) > Version(1, 1, 9, 0));
        assert!(Version(1, 2, 3, 2) > Version(1, 2, 3, 1));
        assert!(Version(1, 2, 4, 0) > Version(1, 2, 3, 2));
    }
}
