//! Interface language: every text is written in place in both languages, so a
//! missing translation cannot happen. Polish is the default (tests rely on it);
//! the app picks the language at start and when the setting changes.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Polish on a Polish Windows, English everywhere else.
    #[default]
    System,
    Polish,
    English,
}

impl Language {
    /// `locale` is the system's language tag, e.g. "pl-PL".
    pub fn is_english(self, locale: &str) -> bool {
        match self {
            Language::System => !locale.to_ascii_lowercase().starts_with("pl"),
            Language::Polish => false,
            Language::English => true,
        }
    }
}

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// The text in the current language.
pub fn tr(pl: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { pl }
}

/// `format!` in the current language: `trf!("Usunięto {n}", "Deleted {n}")`.
#[macro_export]
macro_rules! trf {
    ($pl:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::english() { format!($en $(, $arg)*) } else { format!($pl $(, $arg)*) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_language_decides_unless_one_is_chosen() {
        assert!(!Language::System.is_english("pl-PL"));
        assert!(Language::System.is_english("de-DE"));
        assert!(Language::English.is_english("pl-PL"));
        assert!(!Language::Polish.is_english("en-US"));
    }

    #[test]
    fn polish_unless_switched() {
        let n = 3;
        assert_eq!(tr("Kosz", "Recycle Bin"), "Kosz");
        assert_eq!(trf!("Usunięto {n}", "Deleted {n}"), "Usunięto 3");
    }
}
