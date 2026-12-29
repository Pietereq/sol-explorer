//! "Virtual folders": result lists (a tag, a search, duplicates, a folder comparison,
//! the inside of an archive) shown in a tab like a folder. They live in the tab's
//! history as `ek:<kind>|<arg>|<arg>` paths; `|` can't occur in Windows names.

use crate::labels::TagColor;
use crate::{Entry, EntryKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const SCHEME: &str = "ek:";

#[derive(Clone, Debug, PartialEq)]
pub enum Virtual {
    Tag(TagColor),
    /// Name search: query, folder searched ("" = all drives).
    Search(String, PathBuf),
    Duplicates(PathBuf),
    /// Compare left with right.
    Compare(PathBuf, PathBuf),
    /// Inside an archive: archive file, folder inside it ("" = root, '/'-separated).
    Archive(PathBuf, String),
}

fn tag_name(c: TagColor) -> &'static str {
    match c {
        TagColor::Red => "red",
        TagColor::Orange => "orange",
        TagColor::Yellow => "yellow",
        TagColor::Green => "green",
        TagColor::Blue => "blue",
        TagColor::Purple => "purple",
        TagColor::Gray => "gray",
    }
}

impl Virtual {
    pub fn to_path(&self) -> PathBuf {
        let s = |p: &Path| p.to_string_lossy().into_owned();
        PathBuf::from(match self {
            Virtual::Tag(c) => format!("{SCHEME}tag|{}", tag_name(*c)),
            Virtual::Search(q, dir) => format!("{SCHEME}search|{}|{}", q.replace('|', " "), s(dir)),
            Virtual::Duplicates(d) => format!("{SCHEME}dupes|{}", s(d)),
            Virtual::Compare(a, b) => format!("{SCHEME}compare|{}|{}", s(a), s(b)),
            Virtual::Archive(f, inner) => format!("{SCHEME}archive|{}|{inner}", s(f)),
        })
    }

    pub fn parse(p: &Path) -> Option<Virtual> {
        let rest = p.to_str()?.strip_prefix(SCHEME)?;
        let parts: Vec<&str> = rest.split('|').collect();
        Some(match parts.as_slice() {
            ["tag", name] => Virtual::Tag(TagColor::ALL.into_iter().find(|c| tag_name(*c) == *name)?),
            ["search", q, dir] => Virtual::Search(q.to_string(), PathBuf::from(dir)),
            ["dupes", d] => Virtual::Duplicates(PathBuf::from(d)),
            ["compare", a, b] => Virtual::Compare(PathBuf::from(a), PathBuf::from(b)),
            ["archive", f, inner] => Virtual::Archive(PathBuf::from(f), inner.to_string()),
            _ => return None,
        })
    }

    /// Short title for tabs and the path bar.
    pub fn label(&self) -> String {
        let leaf = |p: &Path| {
            let s = p.to_string_lossy();
            let s = s.trim_end_matches(['\\', '/']);
            s.rsplit(['\\', '/']).next().unwrap_or(s).to_string()
        };
        match self {
            Virtual::Tag(c) => format!("Tag: {}", c.label()),
            Virtual::Search(q, _) => crate::trf!("Szukaj: {q}", "Search: {q}"),
            Virtual::Duplicates(d) => crate::trf!("Duplikaty: {}", "Duplicates: {}", leaf(d)),
            Virtual::Compare(a, b) => crate::trf!("Porównanie: {} ↔ {}", "Comparison: {} ↔ {}", leaf(a), leaf(b)),
            Virtual::Archive(f, inner) => {
                let mut out = leaf(f);
                for part in inner.split('/').filter(|p| !p.is_empty()) {
                    out.push_str(" › ");
                    out.push_str(part);
                }
                out
            }
        }
    }
}

pub fn is_virtual(p: &Path) -> bool {
    p.to_str().is_some_and(|s| s.starts_with(SCHEME))
}

/// An entry for a real path anywhere on disk (for result lists). `None` if it's gone.
pub fn entry_for(path: &Path) -> Option<Entry> {
    let md = std::fs::symlink_metadata(crate::listing::long_path(path)).ok()?;
    let kind = if md.file_type().is_symlink() {
        EntryKind::Link
    } else if md.is_dir() {
        EntryKind::Dir
    } else {
        EntryKind::File
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
    let ext = match (kind, name.rfind('.')) {
        (EntryKind::File, Some(i)) if i > 0 => name[i + 1..].to_lowercase(),
        _ => String::new(),
    };
    #[cfg(windows)]
    let (hidden, system, readonly) = {
        use std::os::windows::fs::MetadataExt;
        let a = md.file_attributes();
        (a & 0x2 != 0, a & 0x4 != 0, a & 0x1 != 0)
    };
    #[cfg(not(windows))]
    let (hidden, system, readonly) = (name.starts_with('.'), false, md.permissions().readonly());
    Some(Entry {
        name: Arc::from(name.as_str()),
        path: Arc::from(path),
        kind,
        size: if kind == EntryKind::File { md.len() } else { 0 },
        modified: md.modified().ok(),
        hidden,
        system,
        readonly,
        denied: false,
        ext: Arc::from(ext),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_kind() {
        let all = [
            Virtual::Tag(TagColor::Purple),
            Virtual::Search("raport 2024".into(), PathBuf::from(r"C:\Users\A")),
            Virtual::Search("x".into(), PathBuf::new()),
            Virtual::Duplicates(PathBuf::from(r"D:\Zdjęcia")),
            Virtual::Compare(PathBuf::from(r"C:\a"), PathBuf::from(r"E:\kopia\a")),
            Virtual::Archive(PathBuf::from(r"C:\x\pack.zip"), "docs/img".into()),
            Virtual::Archive(PathBuf::from(r"C:\x\pack.zip"), String::new()),
        ];
        for v in all {
            let p = v.to_path();
            assert!(is_virtual(&p), "{p:?}");
            assert_eq!(Virtual::parse(&p), Some(v));
        }
        assert_eq!(Virtual::parse(Path::new(r"C:\ek\x")), None);
        assert_eq!(Virtual::parse(Path::new("ek:bogus|1")), None);
    }

    #[test]
    fn labels_read_well() {
        assert_eq!(Virtual::Tag(TagColor::Red).label(), "Tag: Czerwony");
        assert_eq!(Virtual::Search("faktura".into(), PathBuf::new()).label(), "Szukaj: faktura");
        assert_eq!(Virtual::Duplicates(PathBuf::from(r"D:\Foto")).label(), "Duplikaty: Foto");
        assert_eq!(Virtual::Compare(PathBuf::from(r"C:\a"), PathBuf::from(r"D:\b")).label(), "Porównanie: a ↔ b");
        assert_eq!(Virtual::Archive(PathBuf::from(r"C:\x\pack.zip"), "docs/img".into()).label(), "pack.zip › docs › img");
    }

    #[test]
    fn entry_for_real_files_and_missing() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("Raport.PDF");
        std::fs::write(&f, b"12345").unwrap();
        let e = entry_for(&f).unwrap();
        assert_eq!((&*e.name, e.size, &*e.ext, e.kind), ("Raport.PDF", 5, "pdf", EntryKind::File));
        assert!(entry_for(d.path()).unwrap().is_dir());
        assert!(entry_for(&d.path().join("nope")).is_none());
    }
}
