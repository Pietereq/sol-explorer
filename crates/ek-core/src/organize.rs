//! "Posprzątaj folder": loose files go into subfolders by type (Downloads tidy-up).
//! Folders, shortcuts, unfinished downloads and unknown types stay where they are.

use crate::{Entry, EntryKind};
use std::path::{Path, PathBuf};

const KINDS: &[((&str, &str), &[&str])] = &[
    (("Obrazy", "Pictures"), &["jpg", "jpeg", "png", "gif", "bmp", "webp", "svg", "heic", "avif", "tif", "tiff", "ico", "psd"]),
    (("Wideo", "Videos"), &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v", "flv"]),
    (("Muzyka", "Music"), &["mp3", "wav", "flac", "ogg", "m4a", "aac", "wma", "opus"]),
    (("Dokumenty", "Documents"), &["pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "epub"]),
    (("Archiwa", "Archives"), &["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "zst", "tgz", "iso"]),
    (("Instalatory", "Installers"), &["exe", "msi", "msix", "appx", "apk"]),
];

/// The subfolder a file of this extension belongs in.
pub fn folder_for(ext: &str) -> Option<&'static str> {
    KINDS.iter().find(|(_, exts)| exts.contains(&ext)).map(|((pl, en), _)| crate::tr(pl, en))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub file: PathBuf,
    pub folder: &'static str,
}

pub fn plan(entries: &[Entry]) -> Vec<Move> {
    entries
        .iter()
        .filter(|e| e.kind == EntryKind::File && !e.hidden && !e.system)
        .filter_map(|e| Some(Move { file: e.path.to_path_buf(), folder: folder_for(&e.ext)? }))
        .collect()
}

/// Carry the plan out inside `dir`. A taken name gets "(2)": nothing is replaced.
/// Returns (old, new) of every moved file and the errors.
pub fn apply(dir: &Path, plan: &[Move]) -> (Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let (mut done, mut errors) = (Vec::new(), Vec::new());
    for m in plan {
        let Some(name) = m.file.file_name() else { continue };
        let into = dir.join(m.folder);
        let result = std::fs::create_dir_all(&into).map_err(|e| e.to_string()).and_then(|()| {
            let target = into.join(crate::unique_name(&into, &name.to_string_lossy()));
            crate::jobs::move_any(&m.file, &target).map(|()| target)
        });
        match result {
            Ok(target) => done.push((m.file.clone(), target)),
            Err(e) => errors.push(crate::trf!("Nie przeniesiono „{}”: {e}", "Not moved “{}”: {e}", name.to_string_lossy())),
        }
    }
    (done, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_known_files_and_keeps_the_rest() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a.JPG", "b.pdf", "c.crdownload", "d.lnk", "e"] {
            std::fs::write(d.path().join(f), f).unwrap();
        }
        std::fs::create_dir(d.path().join("Obrazy")).unwrap();
        std::fs::write(d.path().join("Obrazy/a.JPG"), "stare").unwrap();
        let entries: Vec<Entry> =
            std::fs::read_dir(d.path()).unwrap().filter_map(|e| crate::virt::entry_for(&e.unwrap().path())).collect();
        let mut p = plan(&entries);
        p.sort_by(|a, b| a.file.cmp(&b.file));
        assert_eq!(p.iter().map(|m| m.folder).collect::<Vec<_>>(), ["Obrazy", "Dokumenty"]);
        let (done, errors) = apply(d.path(), &p);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(done.len(), 2);
        assert_eq!(std::fs::read_to_string(d.path().join("Obrazy/a.JPG")).unwrap(), "stare");
        assert_eq!(std::fs::read_to_string(d.path().join("Obrazy/a (2).JPG")).unwrap(), "a.JPG");
        assert!(d.path().join("c.crdownload").exists() && d.path().join("d.lnk").exists());
    }
}
