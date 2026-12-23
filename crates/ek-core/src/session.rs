//! The open tabs, remembered between runs (`session.toml` next to the settings).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE: &str = "session.toml";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Folder of each tab; "" is "Ten komputer".
    pub tabs: Vec<PathBuf>,
    pub active: usize,
}

impl Session {
    pub fn load(dir: &Path) -> Option<Session> {
        let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
        let s: Session = toml::from_str(&text).ok()?;
        (!s.tabs.is_empty()).then_some(s)
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        crate::settings::write_atomic(&dir.join(FILE), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_files() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Session::load(d.path()), None);
        let s = Session { tabs: vec![PathBuf::from(r"C:\zażółć"), PathBuf::new()], active: 1 };
        s.save(d.path()).unwrap();
        assert_eq!(Session::load(d.path()), Some(s));
        std::fs::write(d.path().join(FILE), "[[[").unwrap();
        assert_eq!(Session::load(d.path()), None);
    }
}
