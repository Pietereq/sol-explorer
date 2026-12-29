//! Colour tags on files and folders (like Finder's tags), kept in `labels.toml`
//! next to the settings, so they work on any drive without touching the files.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

impl TagColor {
    pub const ALL: [TagColor; 7] =
        [TagColor::Red, TagColor::Orange, TagColor::Yellow, TagColor::Green, TagColor::Blue, TagColor::Purple, TagColor::Gray];

    pub fn label(self) -> &'static str {
        match self {
            TagColor::Red => crate::tr("Czerwony", "Red"),
            TagColor::Orange => crate::tr("Pomarańczowy", "Orange"),
            TagColor::Yellow => crate::tr("Żółty", "Yellow"),
            TagColor::Green => crate::tr("Zielony", "Green"),
            TagColor::Blue => crate::tr("Niebieski", "Blue"),
            TagColor::Purple => crate::tr("Fioletowy", "Purple"),
            TagColor::Gray => crate::tr("Szary", "Gray"),
        }
    }

    /// 0xRRGGBB, readable on light and dark themes.
    pub fn rgb(self) -> u32 {
        match self {
            TagColor::Red => 0xef4444,
            TagColor::Orange => 0xf97316,
            TagColor::Yellow => 0xeab308,
            TagColor::Green => 0x22c55e,
            TagColor::Blue => 0x3b82f6,
            TagColor::Purple => 0xa855f7,
            TagColor::Gray => 0x9ca3af,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Labels {
    /// key = lower-cased path (Windows paths ignore case).
    #[serde(default)]
    items: BTreeMap<String, Labelled>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Labelled {
    path: PathBuf,
    tags: Vec<TagColor>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

impl Labels {
    pub fn tags(&self, p: &Path) -> &[TagColor] {
        self.items.get(&key(p)).map_or(&[], |l| l.tags.as_slice())
    }
    /// Add the tag, or remove it when the item already has it.
    pub fn toggle(&mut self, p: &Path, c: TagColor) {
        let k = key(p);
        let entry = self.items.entry(k.clone()).or_insert_with(|| Labelled { path: p.to_path_buf(), tags: Vec::new() });
        if let Some(i) = entry.tags.iter().position(|&t| t == c) {
            entry.tags.remove(i);
        } else {
            entry.tags.push(c);
        }
        if entry.tags.is_empty() {
            self.items.remove(&k);
        }
    }
    pub fn clear(&mut self, p: &Path) {
        self.items.remove(&key(p));
    }
    /// Follow a rename or move (of the item and anything inside a moved folder).
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let (fk, prefix) = (key(from), format!("{}\\", key(from)));
        let hits: Vec<String> = self.items.keys().filter(|k| **k == fk || k.starts_with(&prefix)).cloned().collect();
        for k in hits {
            let Some(mut l) = self.items.remove(&k) else { continue };
            // Keep the real (cased) tail of the path; string-based so it works the
            // same for Windows paths on any host.
            let orig = l.path.to_string_lossy().replace('/', "\\");
            let tail: String = orig.chars().skip(fk.chars().count()).collect();
            let base = to.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
            l.path = PathBuf::from(format!("{base}{tail}"));
            self.items.insert(key(&l.path), l);
        }
    }
    /// Keep tags in step with a finished file operation. Returns whether anything changed.
    pub fn apply_op(&mut self, op: &crate::Op) -> bool {
        use crate::OpKind;
        // String-based split so Windows paths behave the same on every host.
        fn split(p: &Path) -> (String, String) {
            let s = p.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
            match s.rfind(['\\', '/']) {
                Some(i) => (s[..i].to_string(), s[i + 1..].to_string()),
                None => (String::new(), s),
            }
        }
        let sep = |dir: &str| if dir.contains('/') && !dir.contains('\\') { '/' } else { '\\' };
        let before = self.items.len();
        let snapshot = self.items.clone();
        for src in &op.sources {
            if !self.items.keys().any(|k| *k == key(src) || k.starts_with(&format!("{}\\", key(src)))) {
                continue;
            }
            match &op.kind {
                OpKind::Rename { new_name } => {
                    let (dir, _) = split(src);
                    self.moved(src, Path::new(&format!("{dir}{}{new_name}", sep(&dir))));
                }
                OpKind::Move | OpKind::Replace { moving: true } => {
                    let Some(dest) = &op.dest else { continue };
                    let d = dest.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
                    let (_, name) = split(src);
                    self.moved(src, Path::new(&format!("{d}{}{name}", sep(&d))));
                }
                OpKind::Recycle | OpKind::DeletePermanent => {
                    let (k, prefix) = (key(src), format!("{}\\", key(src)));
                    self.items.retain(|x, _| *x != k && !x.starts_with(&prefix));
                }
                OpKind::Copy | OpKind::NewFolder { .. } | OpKind::RemoveEmptyDirs | OpKind::Shortcut | OpKind::Replace { moving: false } => {}
            }
        }
        self.items.len() != before || self.items != snapshot
    }

    /// Every item with this tag, sorted by path.
    pub fn tagged(&self, c: TagColor) -> Vec<PathBuf> {
        self.items.values().filter(|l| l.tags.contains(&c)).map(|l| l.path.clone()).collect()
    }
    /// Tags used by at least one item, in colour order.
    pub fn used(&self) -> Vec<TagColor> {
        TagColor::ALL.into_iter().filter(|c| self.items.values().any(|l| l.tags.contains(c))).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// The tags in `file`; `None` when it is missing or does not parse.
    pub fn read(file: &Path) -> Option<Labels> {
        std::fs::read_to_string(file).ok().and_then(|s| toml::from_str(&s).ok())
    }
    /// Like [`Labels::read`], empty otherwise. A broken file is copied aside first,
    /// because the next save replaces it.
    pub fn load(file: &Path) -> Labels {
        Labels::read(file).unwrap_or_else(|| {
            if file.exists() {
                let _ = std::fs::copy(file, file.with_extension("toml.bak"));
            }
            Labels::default()
        })
    }
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        crate::settings::write_atomic(file, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_adds_and_removes_and_ignores_case() {
        let mut l = Labels::default();
        let p = Path::new(r"C:\Users\A\Projekt");
        l.toggle(p, TagColor::Red);
        l.toggle(p, TagColor::Blue);
        assert_eq!(l.tags(Path::new(r"c:\users\a\PROJEKT")), &[TagColor::Red, TagColor::Blue]);
        l.toggle(p, TagColor::Red);
        assert_eq!(l.tags(p), &[TagColor::Blue]);
        l.toggle(p, TagColor::Blue);
        assert!(l.is_empty(), "no empty entries left behind");
        assert!(l.tags(Path::new("/nothing")).is_empty());
    }

    #[test]
    fn moves_follow_items_and_folder_contents() {
        let mut l = Labels::default();
        l.toggle(Path::new(r"C:\a\dir"), TagColor::Green);
        l.toggle(Path::new(r"C:\a\dir\inner.txt"), TagColor::Red);
        l.toggle(Path::new(r"C:\a\dirty.txt"), TagColor::Gray);
        l.moved(Path::new(r"C:\a\dir"), Path::new(r"D:\b\renamed"));
        assert_eq!(l.tags(Path::new(r"D:\b\renamed")), &[TagColor::Green]);
        assert_eq!(l.tags(Path::new(r"D:\b\renamed\inner.txt")), &[TagColor::Red]);
        assert_eq!(l.tags(Path::new(r"C:\a\dirty.txt")), &[TagColor::Gray], "a sibling with the same prefix is not inside");
        assert!(l.tags(Path::new(r"C:\a\dir")).is_empty());
    }

    #[test]
    fn tagged_and_used_lists() {
        let mut l = Labels::default();
        l.toggle(Path::new(r"C:\z.txt"), TagColor::Blue);
        l.toggle(Path::new(r"C:\a.txt"), TagColor::Blue);
        l.toggle(Path::new(r"C:\a.txt"), TagColor::Red);
        assert_eq!(l.tagged(TagColor::Blue), [PathBuf::from(r"C:\a.txt"), PathBuf::from(r"C:\z.txt")]);
        assert_eq!(l.used(), [TagColor::Red, TagColor::Blue]);
    }

    #[test]
    fn file_operations_carry_tags() {
        use crate::{Op, OpKind};
        let mut l = Labels::default();
        l.toggle(Path::new(r"C:\a\x.txt"), TagColor::Red);
        l.toggle(Path::new(r"C:\a\y.txt"), TagColor::Blue);
        l.toggle(Path::new(r"C:\a\z.txt"), TagColor::Green);
        let copy = Op { kind: OpKind::Copy, sources: vec![PathBuf::from(r"C:\a\x.txt")], dest: Some(PathBuf::from(r"D:\b")) };
        assert!(!l.apply_op(&copy), "a copy leaves the original's tags alone");
        let ren = Op { kind: OpKind::Rename { new_name: "nowy.txt".into() }, sources: vec![PathBuf::from(r"C:\a\x.txt")], dest: None };
        assert!(l.apply_op(&ren));
        assert_eq!(l.tags(Path::new(r"C:\a\nowy.txt")), &[TagColor::Red]);
        let mv = Op { kind: OpKind::Move, sources: vec![PathBuf::from(r"C:\a\y.txt")], dest: Some(PathBuf::from(r"D:\b")) };
        assert!(l.apply_op(&mv));
        assert_eq!(l.tags(Path::new(r"D:\b\y.txt")), &[TagColor::Blue]);
        let del = Op { kind: OpKind::Recycle, sources: vec![PathBuf::from(r"C:\a\z.txt")], dest: None };
        assert!(l.apply_op(&del));
        assert!(l.tagged(TagColor::Green).is_empty());
    }

    #[test]
    fn saves_and_loads() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("labels.toml");
        let mut l = Labels::default();
        l.toggle(Path::new(r"C:\x"), TagColor::Purple);
        l.save(&f).unwrap();
        assert_eq!(Labels::load(&f), l);
        assert!(Labels::load(&d.path().join("missing.toml")).is_empty());
    }
}
