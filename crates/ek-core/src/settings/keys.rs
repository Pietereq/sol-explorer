//! Keyboard shortcuts. Keystrokes use GPUI's format: `ctrl-c`, `shift-delete`, `alt-left`,
//! `ctrl-,`; a chord sequence is space-separated (`ctrl-k ctrl-s`).

use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Every user-bindable command. Serialized in snake_case (`delete_permanent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Copy,
    Cut,
    Paste,
    Delete,
    DeletePermanent,
    Rename,
    NewFolder,
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    Back,
    Forward,
    Up,
    Refresh,
    FocusPath,
    FocusFilter,
    SelectAll,
    ToggleHidden,
    OpenSettings,
    ComputeSizes,
    ReopenTab,
    DuplicateTab,
    ToggleDualPane,
    CopyToOther,
    MoveToOther,
    GlobalSearch,
    Undo,
    Redo,
    CopyPath,
    OpenTerminal,
    DiskMap,
}

impl Action {
    pub const ALL: [Action; 32] = [
        Action::Copy,
        Action::Cut,
        Action::Paste,
        Action::Delete,
        Action::DeletePermanent,
        Action::Rename,
        Action::NewFolder,
        Action::NewTab,
        Action::CloseTab,
        Action::NextTab,
        Action::PrevTab,
        Action::Back,
        Action::Forward,
        Action::Up,
        Action::Refresh,
        Action::FocusPath,
        Action::FocusFilter,
        Action::SelectAll,
        Action::ToggleHidden,
        Action::OpenSettings,
        Action::ComputeSizes,
        Action::ReopenTab,
        Action::DuplicateTab,
        Action::ToggleDualPane,
        Action::CopyToOther,
        Action::MoveToOther,
        Action::GlobalSearch,
        Action::Undo,
        Action::Redo,
        Action::CopyPath,
        Action::OpenTerminal,
        Action::DiskMap,
    ];

    /// The snake_case name used in settings.toml.
    pub fn name(self) -> &'static str {
        match self {
            Action::Copy => "copy",
            Action::Cut => "cut",
            Action::Paste => "paste",
            Action::Delete => "delete",
            Action::DeletePermanent => "delete_permanent",
            Action::Rename => "rename",
            Action::NewFolder => "new_folder",
            Action::NewTab => "new_tab",
            Action::CloseTab => "close_tab",
            Action::NextTab => "next_tab",
            Action::PrevTab => "prev_tab",
            Action::Back => "back",
            Action::Forward => "forward",
            Action::Up => "up",
            Action::Refresh => "refresh",
            Action::FocusPath => "focus_path",
            Action::FocusFilter => "focus_filter",
            Action::SelectAll => "select_all",
            Action::ToggleHidden => "toggle_hidden",
            Action::OpenSettings => "open_settings",
            Action::ComputeSizes => "compute_sizes",
            Action::ReopenTab => "reopen_tab",
            Action::DuplicateTab => "duplicate_tab",
            Action::ToggleDualPane => "toggle_dual_pane",
            Action::CopyToOther => "copy_to_other",
            Action::MoveToOther => "move_to_other",
            Action::GlobalSearch => "global_search",
            Action::Undo => "undo",
            Action::Redo => "redo",
            Action::CopyPath => "copy_path",
            Action::OpenTerminal => "open_terminal",
            Action::DiskMap => "disk_map",
        }
    }

    pub fn from_name(name: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.name() == name)
    }
}

/// `(keystroke, action)` bindings. A keystroke maps to at most one action; an action may
/// have several keystrokes (the first is shown as primary). Entries are kept grouped in
/// [`Action::ALL`] order and keystrokes are stored normalized (see [`normalize`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap(pub Vec<(String, Action)>);

impl Default for Keymap {
    /// Windows Explorer's shortcuts, plus `ctrl-,` for settings and `ctrl-shift-s` for sizes.
    fn default() -> Self {
        use Action::*;
        let pairs: [(&str, Action); 36] = [
            ("ctrl-c", Copy),
            ("ctrl-x", Cut),
            ("ctrl-v", Paste),
            ("delete", Delete),
            ("shift-delete", DeletePermanent),
            ("f2", Rename),
            ("ctrl-shift-n", NewFolder),
            ("ctrl-t", NewTab),
            ("ctrl-w", CloseTab),
            ("ctrl-tab", NextTab),
            ("ctrl-shift-tab", PrevTab),
            ("alt-left", Back),
            ("backspace", Back),
            ("alt-right", Forward),
            ("alt-up", Up),
            ("f5", Refresh),
            ("ctrl-l", FocusPath),
            ("alt-d", FocusPath),
            ("ctrl-f", FocusFilter),
            ("ctrl-e", FocusFilter),
            ("ctrl-a", SelectAll),
            ("ctrl-h", ToggleHidden),
            ("ctrl-,", OpenSettings),
            ("ctrl-shift-s", ComputeSizes),
            ("ctrl-shift-t", ReopenTab),
            ("ctrl-shift-k", DuplicateTab),
            ("ctrl-shift-d", ToggleDualPane),
            ("shift-f5", CopyToOther),
            ("shift-f6", MoveToOther),
            ("ctrl-shift-f", GlobalSearch),
            ("ctrl-z", Undo),
            ("ctrl-y", Redo),
            ("ctrl-shift-z", Redo),
            ("ctrl-shift-c", CopyPath),
            ("ctrl-shift-o", OpenTerminal),
            ("ctrl-shift-m", DiskMap),
        ];
        Keymap(pairs.iter().map(|&(k, a)| (k.to_string(), a)).collect())
    }
}

fn order(a: Action) -> usize {
    Action::ALL
        .iter()
        .position(|&x| x == a)
        .unwrap_or(usize::MAX)
}

impl Keymap {
    /// Action bound to `keys` (any spelling GPUI accepts; normalized before lookup).
    pub fn action_for(&self, keys: &str) -> Option<Action> {
        let keys = normalize(keys);
        self.0.iter().find(|(k, _)| *k == keys).map(|&(_, a)| a)
    }

    /// All keystrokes bound to `action`, primary first.
    pub fn keys_for(&self, action: Action) -> Vec<&str> {
        self.0
            .iter()
            .filter(|(_, a)| *a == action)
            .map(|(k, _)| k.as_str())
            .collect()
    }

    /// The action that would be displaced by binding `keys` (for a conflict warning).
    pub fn conflict(&self, keys: &str) -> Option<Action> {
        self.action_for(keys)
    }

    /// Adds `keys` as an extra keystroke of `action`, taking it from whatever action had it
    /// (returned). Other keystrokes of `action` stay; use [`Keymap::rebind`] to replace them.
    pub fn bind(&mut self, keys: &str, action: Action) -> Option<Action> {
        let keys = normalize(keys);
        if keys.is_empty() {
            return None;
        }
        let prev = self
            .0
            .iter()
            .position(|(k, _)| *k == keys)
            .map(|i| self.0.remove(i).1);
        let at = self
            .0
            .iter()
            .rposition(|&(_, a)| order(a) <= order(action))
            .map_or(0, |i| i + 1);
        self.0.insert(at, (keys, action));
        prev.filter(|&p| p != action)
    }

    /// Makes `keys` the only keystroke of `action`. Returns the displaced action, if any.
    pub fn rebind(&mut self, action: Action, keys: &str) -> Option<Action> {
        self.unbind(action);
        self.bind(keys, action)
    }

    /// Removes every keystroke of `action`.
    pub fn unbind(&mut self, action: Action) {
        self.0.retain(|(_, a)| *a != action);
    }
}

/// Canonical form of a GPUI keystroke string: lowercase, modifiers ordered
/// `ctrl-alt-shift-<platform>-fn`, chords separated by one space.
/// `"Shift-Ctrl-N"` → `"ctrl-shift-n"`, `"ctrl--"` stays (`-` key).
pub fn normalize(keys: &str) -> String {
    keys.split_whitespace()
        .map(normalize_one)
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_one(stroke: &str) -> String {
    let s = stroke.to_lowercase();
    let (mods, key) = if s == "-" {
        ("", "-")
    } else if let Some(m) = s.strip_suffix("--") {
        (m, "-")
    } else {
        match s.rsplit_once('-') {
            Some((m, k)) => (m, k),
            None => ("", s.as_str()),
        }
    };
    let rank = |m: &str| match m {
        "ctrl" | "control" => 0,
        "alt" | "option" => 1,
        "shift" => 2,
        "cmd" | "super" | "win" | "platform" => 3,
        "fn" => 4,
        _ => 5,
    };
    let mut parts: Vec<&str> = mods.split('-').filter(|m| !m.is_empty()).collect();
    parts.sort_by_key(|m| rank(m)); // stable: unknown modifiers keep their order
    parts.dedup();
    parts.push(key);
    parts.join("-")
}

impl Serialize for Keymap {
    /// Written as a TOML table keyed by action, every action listed (an empty list = unbound):
    /// `copy = ["ctrl-c"]`, `focus_path = ["ctrl-l", "alt-d"]`.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(Action::ALL.len()))?;
        for a in Action::ALL {
            map.serialize_entry(a.name(), &self.keys_for(a))?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Keymap {
    /// Actions listed in the file get exactly the listed keystrokes; actions missing from the
    /// file (e.g. added in a newer version) keep their default keystrokes unless the user gave
    /// those keys to something else. Unknown action names and malformed values are skipped
    /// instead of failing the whole settings file.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Keymap;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a table of action = [\"keystroke\", ...]")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> Result<Keymap, M::Error> {
                let mut listed: Vec<(Action, Vec<String>)> = Vec::new();
                while let Some((name, v)) = m.next_entry::<String, toml::Value>()? {
                    let Some(action) = Action::from_name(&name) else {
                        continue;
                    };
                    let keys = match v {
                        toml::Value::String(k) => vec![k],
                        toml::Value::Array(items) => items
                            .into_iter()
                            .filter_map(|i| i.as_str().map(str::to_string))
                            .collect(),
                        _ => continue,
                    };
                    listed.push((action, keys));
                }
                listed.sort_by_key(|(a, _)| order(*a));
                let mut km = Keymap(Vec::new());
                for (action, keys) in &listed {
                    for k in keys {
                        km.bind(k, *action);
                    }
                }
                for (k, a) in Keymap::default().0 {
                    if !listed.iter().any(|(x, _)| *x == a) && km.action_for(&k).is_none() {
                        km.bind(&k, a);
                    }
                }
                Ok(km)
            }
        }
        d.deserialize_map(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_defaults_match_explorer() {
        let k = Keymap::default();
        for (keys, action) in [
            ("ctrl-c", Action::Copy),
            ("ctrl-x", Action::Cut),
            ("ctrl-v", Action::Paste),
            ("delete", Action::Delete),
            ("shift-delete", Action::DeletePermanent),
            ("f2", Action::Rename),
            ("ctrl-shift-n", Action::NewFolder),
            ("ctrl-t", Action::NewTab),
            ("ctrl-w", Action::CloseTab),
            ("ctrl-tab", Action::NextTab),
            ("ctrl-shift-tab", Action::PrevTab),
            ("alt-left", Action::Back),
            ("alt-right", Action::Forward),
            ("alt-up", Action::Up),
            ("f5", Action::Refresh),
            ("ctrl-l", Action::FocusPath),
            ("ctrl-f", Action::FocusFilter),
            ("ctrl-a", Action::SelectAll),
            ("ctrl-h", Action::ToggleHidden),
            ("ctrl-,", Action::OpenSettings),
            ("ctrl-shift-t", Action::ReopenTab),
            ("ctrl-shift-k", Action::DuplicateTab),
            ("ctrl-shift-d", Action::ToggleDualPane),
            ("shift-f5", Action::CopyToOther),
            ("shift-f6", Action::MoveToOther),
            ("ctrl-shift-f", Action::GlobalSearch),
        ] {
            assert_eq!(k.action_for(keys), Some(action), "{keys}");
        }
        // Every action is reachable from the defaults except ComputeSizes, which has a free key.
        for a in Action::ALL {
            assert!(!k.keys_for(a).is_empty(), "{a:?} unbound");
        }
    }

    #[test]
    fn normalize_keystrokes() {
        assert_eq!(normalize("Shift-Ctrl-N"), "ctrl-shift-n");
        assert_eq!(normalize(" ctrl-, "), "ctrl-,");
        assert_eq!(normalize("ctrl--"), "ctrl--");
        assert_eq!(normalize("alt-shift-ctrl-tab"), "ctrl-alt-shift-tab");
        assert_eq!(normalize("F5"), "f5");
    }

    #[test]
    fn bind_reports_and_replaces_conflict() {
        let mut k = Keymap::default();
        assert_eq!(k.conflict("Ctrl-C"), Some(Action::Copy));
        let prev = k.bind("ctrl-c", Action::SelectAll);
        assert_eq!(prev, Some(Action::Copy));
        assert_eq!(k.action_for("ctrl-c"), Some(Action::SelectAll));
        assert_eq!(k.0.iter().filter(|(s, _)| s == "ctrl-c").count(), 1);
        k.unbind(Action::SelectAll);
        assert_eq!(k.action_for("ctrl-a"), None);
        assert_eq!(k.action_for("ctrl-c"), None);
    }

    #[test]
    fn keymap_toml_snake_case_and_tolerant() {
        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct W {
            keymap: Keymap,
        }
        let mut k = Keymap::default();
        k.rebind(Action::Copy, "ctrl-k");
        k.unbind(Action::ComputeSizes);
        let w = W { keymap: k };
        let s = toml::to_string(&w).unwrap();
        assert!(s.contains("delete_permanent = [\"shift-delete\"]"), "{s}");
        assert!(s.contains("copy = [\"ctrl-k\"]"), "{s}");
        assert!(
            s.contains("compute_sizes = []"),
            "unbinding is persisted: {s}"
        );
        assert!(
            s.contains("focus_path = [\"ctrl-l\", \"alt-d\"]"),
            "primary key first: {s}"
        );
        assert_eq!(toml::from_str::<W>(&s).unwrap(), w);

        // Partial table: listed actions replaced, unlisted keep defaults, unknown skipped.
        let w: W = toml::from_str(
            "[keymap]\ncopy = [\"Ctrl-K\"]\nlaunch_rocket = [\"ctrl-q\"]\nselect_all = []\nrename = 5\n",
        )
        .unwrap();
        let k = &w.keymap;
        assert_eq!(k.keys_for(Action::Copy), ["ctrl-k"]);
        assert_eq!(k.action_for("ctrl-c"), None);
        assert_eq!(k.action_for("ctrl-q"), None);
        assert!(k.keys_for(Action::SelectAll).is_empty());
        assert_eq!(k.keys_for(Action::Paste), ["ctrl-v"]);
        assert_eq!(
            k.keys_for(Action::Rename),
            ["f2"],
            "malformed value ignored → default"
        );

        // A user binding beats another action's default for the same key.
        let w: W = toml::from_str("[keymap]\nselect_all = [\"ctrl-c\"]\n").unwrap();
        assert_eq!(w.keymap.action_for("ctrl-c"), Some(Action::SelectAll));
        assert!(w.keymap.keys_for(Action::Copy).is_empty());
    }
}
