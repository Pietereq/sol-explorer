//! Updates from GitHub Releases: which release is newest and which file installs it.
//! The network part lives in the app (it runs `curl.exe`); this is the pure logic.

use serde::Deserialize;
use std::cmp::Ordering;

/// Where releases are published (`owner/repo` on GitHub). Release builds get it from
/// the `EK_REPO` variable the GitHub workflow sets; local builds don't check for updates.
pub const REPO: &str = match option_env!("EK_REPO") {
    Some(r) => r,
    None => "Pietereq/sol-explorer",
};

/// This build knows where to look for updates.
pub fn has_repo() -> bool {
    !REPO.starts_with("OWNER/")
}

pub fn latest_release_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// "1.2.3", "v1.2" (patch 0); anything after '-' or '+' is ignored.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        let core = s.split(['-', '+']).next()?;
        let mut it = core.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next().map_or(Some(0), |x| x.parse().ok())?;
        let patch = it.next().map_or(Some(0), |x| x.parse().ok())?;
        if it.next().is_some() {
            return None;
        }
        Some(Version { major, minor, patch })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// The installer to download (`…-setup.exe`).
    pub installer_url: String,
    pub installer_name: String,
    pub size: u64,
    /// Release page, for "what's new".
    pub page_url: String,
    pub notes: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// The release in GitHub's "latest release" answer, if it is a usable one.
pub fn parse_latest(json: &str) -> Option<Release> {
    let r: GhRelease = serde_json::from_str(json).ok()?;
    if r.draft || r.prerelease {
        return None;
    }
    let version = Version::parse(&r.tag_name)?;
    let asset = r.assets.into_iter().find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))?;
    Some(Release {
        version,
        installer_url: asset.browser_download_url,
        installer_name: asset.name,
        size: asset.size,
        page_url: r.html_url,
        notes: r.body.unwrap_or_default(),
    })
}

/// The release, when it is newer than the running version.
pub fn newer_than(current: &str, latest: Option<Release>) -> Option<Release> {
    let cur = Version::parse(current)?;
    latest.filter(|r| r.version.cmp(&cur) == Ordering::Greater)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "tag_name": "v0.3.1",
        "html_url": "https://github.com/o/kometa/releases/tag/v0.3.1",
        "body": "Nowości",
        "draft": false,
        "prerelease": false,
        "assets": [
            {"name": "eksplorator.exe", "browser_download_url": "https://x/eksplorator.exe", "size": 10},
            {"name": "Eksplorator-0.3.1-setup.exe", "browser_download_url": "https://x/setup.exe", "size": 9000000}
        ]
    }"#;

    #[test]
    fn versions_parse_and_order() {
        assert_eq!(Version::parse("v1.2.3"), Some(Version { major: 1, minor: 2, patch: 3 }));
        assert_eq!(Version::parse("0.10"), Some(Version { major: 0, minor: 10, patch: 0 }));
        assert_eq!(Version::parse("2.0.0-beta.1"), Some(Version { major: 2, minor: 0, patch: 0 }));
        assert_eq!(Version::parse("abc"), None);
        assert!(Version::parse("0.10.0") > Version::parse("0.9.9"), "numbers, not text");
        assert_eq!(Version::parse("1.2.3").unwrap().to_string(), "1.2.3");
    }

    #[test]
    fn picks_the_setup_file() {
        let r = parse_latest(SAMPLE).unwrap();
        assert_eq!(r.version.to_string(), "0.3.1");
        assert_eq!(r.installer_url, "https://x/setup.exe");
        assert_eq!(r.installer_name, "Eksplorator-0.3.1-setup.exe");
        assert_eq!(r.size, 9000000);
        assert_eq!(r.notes, "Nowości");
    }

    #[test]
    fn unusable_answers_give_nothing() {
        assert!(parse_latest("{\"message\": \"Not Found\"}").is_none());
        assert!(parse_latest("not json").is_none());
        assert!(parse_latest(&SAMPLE.replace("\"prerelease\": false", "\"prerelease\": true")).is_none());
        assert!(parse_latest(&SAMPLE.replace("-setup.exe", ".zip")).is_none(), "no installer, nothing to install");
    }

    #[test]
    fn only_newer_releases_count() {
        assert!(newer_than("0.3.0", parse_latest(SAMPLE)).is_some());
        assert!(newer_than("0.3.1", parse_latest(SAMPLE)).is_none());
        assert!(newer_than("1.0.0", parse_latest(SAMPLE)).is_none());
        assert!(newer_than("0.3.0", None).is_none());
    }
}
