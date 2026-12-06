//! larp release versions: `v1.1.11`. Tags with a suffix (`v1.1.8-amd`) are
//! test branches and deliberately do not parse.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// Parses `v1.2.3` (or `1.2.3`). Anything else, suffixes included, is `None`.
    pub fn parse_tag(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
        let mut parts = s.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self(major, minor, patch))
    }

    /// The first whitespace-separated word of `text` that is a version. For
    /// BUILD.txt, so a test build's suffix is dropped: `v1.1.12-amd.2` is v1.1.12.
    pub fn find_in(text: &str) -> Option<Self> {
        text.split_whitespace().find_map(|word| {
            Self::parse_tag(word).or_else(|| Self::parse_tag(word.split_once('-')?.0))
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_tags_only() {
        assert_eq!(Version::parse_tag("v1.1.11"), Some(Version(1, 1, 11)));
        assert_eq!(Version::parse_tag("1.2.3"), Some(Version(1, 2, 3)));
        assert_eq!(Version::parse_tag("v1.1.8-amd"), None);
        assert_eq!(Version::parse_tag("v1.1"), None);
    }

    #[test]
    fn finds_version_in_build_txt() {
        let line = "LARP v1.1.11 - Linux / SteamOS / Proton [Stable]";
        assert_eq!(Version::find_in(line), Some(Version(1, 1, 11)));
        let amd = "LARP v1.1.12-amd.2 - Windows (AMD Radeon) [Pre-release Test]";
        assert_eq!(Version::find_in(amd), Some(Version(1, 1, 12)));
    }

    #[test]
    fn orders_numerically() {
        assert!(Version(1, 1, 10) > Version(1, 1, 9));
    }
}
