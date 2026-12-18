//! ZIP and 7z archives browsed like folders: listing (folders implied by paths are
//! added), the children of one folder inside, and extracting chosen items safely
//! (names that would escape the target folder are skipped).

use crate::CancelToken;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct ArcItem {
    /// Inside path, '/'-separated, without a trailing '/'.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl ArcItem {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Zip,
    SevenZ,
}

fn format_of(p: &Path) -> Option<Format> {
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "zip" => Some(Format::Zip),
        "7z" => Some(Format::SevenZ),
        _ => None,
    }
}

/// Opened like a folder (double click).
pub fn is_archive(p: &Path) -> bool {
    format_of(p).is_some()
}

/// Normalised inside path, or `None` for names that would leave the archive's folder.
fn clean(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Every item, with the folders that only appear inside paths added. ZIP stores local
/// time without a zone: `local_offset_secs` (local minus UTC) turns it into real time.
pub fn list(file: &Path, local_offset_secs: i32) -> io::Result<Vec<ArcItem>> {
    let raw = match format_of(file) {
        Some(Format::Zip) => list_zip(file, local_offset_secs)?,
        Some(Format::SevenZ) => list_7z(file)?,
        None => return Err(io::Error::other("To nie jest obsługiwane archiwum")),
    };
    let mut all: BTreeMap<String, ArcItem> = BTreeMap::new();
    for it in raw {
        // Every parent folder exists, even without its own entry.
        let mut acc = String::new();
        let parts: Vec<&str> = it.path.split('/').collect();
        for part in &parts[..parts.len() - 1] {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            all.entry(acc.clone()).or_insert_with(|| ArcItem { path: acc.clone(), is_dir: true, size: 0, modified: None });
        }
        all.insert(it.path.clone(), it);
    }
    Ok(all.into_values().collect())
}

/// Seconds since the Unix epoch of a civil date (proleptic Gregorian).
fn unix_secs(y: i64, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + (hh * 3600 + mm * 60 + ss) as i64
}

fn list_zip(file: &Path, local_offset_secs: i32) -> io::Result<Vec<ArcItem>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(file)?).map_err(io::Error::other)?;
    let mut out = Vec::with_capacity(z.len());
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(io::Error::other)?;
        let Some(path) = f.name().ok().and_then(|n| clean(&n)) else { continue };
        let modified = f.last_modified().and_then(|t| {
            let s = unix_secs(t.year() as i64, t.month() as u32, t.day() as u32, t.hour() as u32, t.minute() as u32, t.second() as u32)
                - local_offset_secs as i64;
            (s > 0).then(|| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s as u64))
        });
        out.push(ArcItem { path, is_dir: f.is_dir(), size: f.size(), modified });
    }
    Ok(out)
}

fn list_7z(file: &Path) -> io::Result<Vec<ArcItem>> {
    let r = sevenz_rust2::ArchiveReader::open(file, sevenz_rust2::Password::empty()).map_err(io::Error::other)?;
    Ok(r.archive()
        .files
        .iter()
        .filter_map(|e| {
            let path = clean(e.name())?;
            let modified = e.has_last_modified_date.then(|| SystemTime::from(e.last_modified_date()));
            Some(ArcItem { path, is_dir: e.is_directory(), size: e.size(), modified })
        })
        .collect())
}

/// Direct children of `inner` ("" = the archive's top level).
pub fn children<'a>(items: &'a [ArcItem], inner: &str) -> Vec<&'a ArcItem> {
    items
        .iter()
        .filter(|i| match i.path.rsplit_once('/') {
            Some((parent, _)) => parent == inner,
            None => inner.is_empty(),
        })
        .collect()
}

/// Where an inside path goes under `dest`, given the requested item it belongs to.
fn target_for(name: &str, requested: &[String], dest: &Path) -> Option<PathBuf> {
    let r = requested.iter().find(|r| name == r.as_str() || name.starts_with(&format!("{r}/")))?;
    let base = r.rsplit_once('/').map_or(0, |(p, _)| p.len() + 1);
    Some(dest.join(&name[base..]))
}

/// Extract the given inside paths (folders with everything in them) into `dest`,
/// keeping each item's own name at the top. Returns the top-level paths written.
pub fn extract(file: &Path, inners: &[String], dest: &Path, cancel: &CancelToken) -> io::Result<Vec<PathBuf>> {
    let tops: Vec<PathBuf> = inners.iter().filter_map(|r| target_for(r, inners, dest)).collect();
    let write = |name: &str, is_dir: bool, data: &mut dyn io::Read| -> io::Result<()> {
        let Some(t) = target_for(name, inners, dest) else { return Ok(()) };
        if is_dir {
            return std::fs::create_dir_all(&t);
        }
        if let Some(p) = t.parent() {
            std::fs::create_dir_all(p)?;
        }
        io::copy(data, &mut std::fs::File::create(&t)?)?;
        Ok(())
    };
    match format_of(file) {
        Some(Format::Zip) => {
            let mut z = zip::ZipArchive::new(std::fs::File::open(file)?).map_err(io::Error::other)?;
            for i in 0..z.len() {
                if cancel.is_cancelled() {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "Anulowano"));
                }
                let mut f = z.by_index(i).map_err(io::Error::other)?;
                let Some(name) = f.name().ok().and_then(|n| clean(&n)) else { continue };
                let is_dir = f.is_dir();
                write(&name, is_dir, &mut f)?;
            }
        }
        Some(Format::SevenZ) => {
            let mut r = sevenz_rust2::ArchiveReader::open(file, sevenz_rust2::Password::empty()).map_err(io::Error::other)?;
            let mut failed: Option<io::Error> = None;
            r.for_each_entries(|e, data| {
                if cancel.is_cancelled() {
                    failed = Some(io::Error::new(io::ErrorKind::Interrupted, "Anulowano"));
                    return Ok(false);
                }
                if let Some(name) = clean(e.name()) {
                    if let Err(err) = write(&name, e.is_directory(), data) {
                        failed = Some(err);
                        return Ok(false);
                    }
                }
                Ok(true)
            })
            .map_err(io::Error::other)?;
            if let Some(e) = failed {
                return Err(e);
            }
        }
        None => return Err(io::Error::other("To nie jest obsługiwane archiwum")),
    }
    // Folders without entries of their own (only implied by paths).
    for t in &tops {
        if !t.exists() {
            std::fs::create_dir_all(t)?;
        }
    }
    Ok(tops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(dir: &Path) -> PathBuf {
        let f = dir.join("pack.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
        let opt = zip::write::SimpleFileOptions::default();
        for (name, data) in [("readme.txt", "hej"), ("docs/a.txt", "aaaa"), ("docs/img/b.png", "bb"), ("../evil.txt", "x")] {
            w.start_file(name, opt).unwrap();
            w.write_all(data.as_bytes()).unwrap();
        }
        w.add_directory("empty/", opt).unwrap();
        w.finish().unwrap();
        f
    }

    #[test]
    fn lists_with_implied_folders_and_without_escapes() {
        let d = tempfile::tempdir().unwrap();
        let items = list(&make_zip(d.path()), 0).unwrap();
        let mut paths: Vec<(&str, bool)> = items.iter().map(|i| (i.path.as_str(), i.is_dir)).collect();
        paths.sort();
        assert_eq!(
            paths,
            [("docs", true), ("docs/a.txt", false), ("docs/img", true), ("docs/img/b.png", false), ("empty", true), ("readme.txt", false)]
        );
        let a = items.iter().find(|i| i.path == "docs/a.txt").unwrap();
        assert_eq!(a.size, 4);
        assert!(a.modified.is_some());
        let shifted = list(&make_zip(d.path()), 3600).unwrap();
        let b = shifted.iter().find(|i| i.path == "docs/a.txt").unwrap();
        assert_eq!(a.modified.unwrap().duration_since(b.modified.unwrap()).unwrap().as_secs(), 3600, "local time one hour ahead of UTC");
    }

    #[test]
    fn children_of_a_folder() {
        let d = tempfile::tempdir().unwrap();
        let items = list(&make_zip(d.path()), 0).unwrap();
        let mut top: Vec<&str> = children(&items, "").iter().map(|i| i.name()).collect();
        top.sort();
        assert_eq!(top, ["docs", "empty", "readme.txt"]);
        let mut docs: Vec<&str> = children(&items, "docs").iter().map(|i| i.name()).collect();
        docs.sort();
        assert_eq!(docs, ["a.txt", "img"]);
    }

    #[test]
    fn extracts_files_and_whole_folders() {
        let d = tempfile::tempdir().unwrap();
        let zip = make_zip(d.path());
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let written = extract(&zip, &["docs".into(), "readme.txt".into()], &out, &CancelToken::new()).unwrap();
        assert_eq!(written.len(), 2);
        assert_eq!(std::fs::read_to_string(out.join("readme.txt")).unwrap(), "hej");
        assert_eq!(std::fs::read_to_string(out.join("docs/img/b.png")).unwrap(), "bb");
        assert!(!d.path().join("evil.txt").exists());
        // From inside a folder: the item keeps only its own name.
        let out2 = d.path().join("out2");
        std::fs::create_dir(&out2).unwrap();
        extract(&zip, &["docs/img".into()], &out2, &CancelToken::new()).unwrap();
        assert!(out2.join("img/b.png").exists());
    }

    #[test]
    fn seven_zip_lists_and_extracts() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        std::fs::create_dir_all(src.join("docs")).unwrap();
        std::fs::write(src.join("docs/a.txt"), "aaaa").unwrap();
        std::fs::write(src.join("top.txt"), "t").unwrap();
        let f = d.path().join("pack.7z");
        sevenz_rust2::compress_to_path(&src, &f).unwrap();
        let items = list(&f, 0).unwrap();
        let mut paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
        paths.sort();
        assert_eq!(paths, ["docs", "docs/a.txt", "top.txt"]);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        extract(&f, &["docs".into()], &out, &CancelToken::new()).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("docs/a.txt")).unwrap(), "aaaa");
        assert!(!out.join("top.txt").exists());
    }

    #[test]
    fn knows_archive_types() {
        assert!(is_archive(Path::new("a.ZIP")));
        assert!(is_archive(Path::new("a.7z")));
        assert!(!is_archive(Path::new("a.rar")));
        assert_eq!(clean("a\\\\b/../c"), None);
        assert_eq!(clean("./a//b/"), Some("a/b".into()));
    }
}
