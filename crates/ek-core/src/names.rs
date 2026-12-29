//! File name validation (Windows rules on every OS) and collision-free names.
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    Empty,
    InvalidChar(char),
    Reserved,
    TrailingDotOrSpace,
    TooLong,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NameError::Empty => f.write_str(crate::tr("Nazwa nie może być pusta", "The name cannot be empty")),
            NameError::InvalidChar(c) if (*c as u32) < 0x20 => {
                f.write_str(crate::tr("Nazwa nie może zawierać znaków sterujących", "The name cannot contain control characters"))
            }
            NameError::InvalidChar(c) => f.write_str(&crate::trf!("Nazwa nie może zawierać znaku „{c}”", "The name cannot contain “{c}”")),
            NameError::Reserved => f.write_str(crate::tr("Ta nazwa jest zarezerwowana przez system Windows", "This name is reserved by Windows")),
            NameError::TrailingDotOrSpace => f.write_str(crate::tr("Nazwa nie może kończyć się kropką ani spacją", "The name cannot end with a dot or a space")),
            NameError::TooLong => f.write_str(&crate::trf!("Nazwa jest za długa (maks. {MAX_UTF16} znaków)", "The name is too long (at most {MAX_UTF16} characters)")),
        }
    }
}

impl std::error::Error for NameError {}

/// Longest allowed name, in UTF-16 code units (NTFS limit).
const MAX_UTF16: usize = 255;

/// Validates a single file/folder name against Windows rules, on every OS,
/// so a rename never fails half-way or creates a name Windows can't open.
pub fn validate_name(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.encode_utf16().count() > MAX_UTF16 {
        return Err(NameError::TooLong);
    }
    if let Some(c) = name.chars().find(|&c| (c as u32) < 0x20 || "<>:\"/\\|?*".contains(c)) {
        return Err(NameError::InvalidChar(c));
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(NameError::TrailingDotOrSpace);
    }
    if is_reserved(name) {
        return Err(NameError::Reserved);
    }
    Ok(())
}

/// DOS device names, with or without any extension ("nul.txt", "CON.tar.gz"),
/// case-insensitive, ignoring spaces before the first dot.
fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ').to_ascii_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        s => {
            let rest = s.strip_prefix("COM").or_else(|| s.strip_prefix("LPT"));
            matches!(rest.map(|r| { let mut c = r.chars(); (c.next(), c.next()) }),
                Some((Some('1'..='9' | '¹' | '²' | '³'), None)))
        }
    }
}

/// A name not yet taken in `dir`: `wanted` itself if free, else
/// "plik (2).txt", "plik (3).txt", … Folders are not split at a dot, and a
/// name already ending in " (n)" continues counting from n+1.
pub fn unique_name(dir: &Path, wanted: &str) -> String {
    let taken = |n: &str| std::fs::symlink_metadata(dir.join(n)).is_ok();
    if !taken(wanted) {
        return wanted.to_string();
    }
    let is_dir = std::fs::metadata(dir.join(wanted)).map(|m| m.is_dir()).unwrap_or(false);
    let (stem, ext) = match wanted.rfind('.') {
        Some(i) if i > 0 && !is_dir => wanted.split_at(i),
        _ => (wanted, ""),
    };
    let (base, mut n) = split_counter(stem).unwrap_or((stem, 2));
    loop {
        let candidate = format!("{base} ({n}){ext}");
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// "plik (4)" -> ("plik", 5)
fn split_counter(stem: &str) -> Option<(&str, u64)> {
    let inner = stem.strip_suffix(')')?;
    let open = inner.rfind(" (")?;
    let digits = &inner[open + 2..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = digits.parse().ok()?;
    Some((&inner[..open], n.checked_add(1)?.max(2)))
}

/// Sources whose name is already taken in `dest` (copy/move conflicts), as
/// `(source, existing target)`. Moving a file onto itself is not a conflict.
pub fn conflicts(sources: &[std::path::PathBuf], dest: &std::path::Path) -> Vec<(std::path::PathBuf, std::path::PathBuf)> {
    sources
        .iter()
        .filter(|s| s.parent().is_none_or(|p| path_key(p) != path_key(dest)))
        .filter_map(|s| {
            let target = dest.join(s.file_name()?);
            std::fs::symlink_metadata(&target).is_ok().then(|| (s.clone(), target))
        })
        .collect()
}

/// How the file system compares paths: Windows ignores letter case.
fn path_key(p: &Path) -> std::path::PathBuf {
    if cfg!(windows) { p.to_string_lossy().to_lowercase().into() } else { p.to_path_buf() }
}

/// "Replace" removes the existing targets first. True when that would also remove
/// something being copied or moved (e.g. `C:\a\x\x` pasted into `C:\a`).
pub fn replace_destroys_source(sources: &[std::path::PathBuf], conflicts: &[(std::path::PathBuf, std::path::PathBuf)]) -> bool {
    conflicts.iter().any(|(_, target)| {
        let target = path_key(target);
        sources.iter().any(|s| path_key(s).starts_with(&target))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn validate_rejects() {
        assert_eq!(validate_name("a<b"), Err(NameError::InvalidChar('<')));
        for c in ['>', ':', '"', '/', '\\', '|', '?', '*', '\u{1}', '\t'] {
            assert_eq!(validate_name(&format!("a{c}b")), Err(NameError::InvalidChar(c)), "{c:?}");
        }
        assert_eq!(validate_name("CON"), Err(NameError::Reserved));
        assert_eq!(validate_name("nul.txt"), Err(NameError::Reserved));
        assert_eq!(validate_name("Lpt9.tar.gz"), Err(NameError::Reserved));
        assert_eq!(validate_name("com1"), Err(NameError::Reserved));
        assert_eq!(validate_name("x."), Err(NameError::TrailingDotOrSpace));
        assert_eq!(validate_name("x "), Err(NameError::TrailingDotOrSpace));
        assert_eq!(validate_name(".."), Err(NameError::TrailingDotOrSpace));
        assert_eq!(validate_name(""), Err(NameError::Empty));
        assert_eq!(validate_name(&"a".repeat(256)), Err(NameError::TooLong));
        // 255 UTF-16 units is fine; an astral char counts as two units
        assert_eq!(validate_name(&"a".repeat(255)), Ok(()));
        assert_eq!(validate_name(&format!("{}😀", "a".repeat(254))), Err(NameError::TooLong));
    }

    #[test]
    fn validate_accepts() {
        for ok in ["plik.txt", "Nowy folder", ".gitignore", "CONSOLE", "con1", "COM10", "zażółć gęślą jaźń", "a.b.c"] {
            assert_eq!(validate_name(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn messages_are_polish() {
        assert_eq!(NameError::InvalidChar('<').to_string(), "Nazwa nie może zawierać znaku „<”");
        assert_eq!(NameError::Empty.to_string(), "Nazwa nie może być pusta");
        assert!(NameError::Reserved.to_string().contains("zarezerwowana"));
        assert!(NameError::InvalidChar('\u{7}').to_string().contains("sterujących"));
    }

    #[test]
    fn unique_name_increments() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(unique_name(d.path(), "plik.txt"), "plik.txt");
        fs::write(d.path().join("plik.txt"), b"1").unwrap();
        assert_eq!(unique_name(d.path(), "plik.txt"), "plik (2).txt");
        fs::write(d.path().join("plik (2).txt"), b"2").unwrap();
        assert_eq!(unique_name(d.path(), "plik.txt"), "plik (3).txt");
        // a name already ending in " (n)" continues counting
        assert_eq!(unique_name(d.path(), "plik (2).txt"), "plik (3).txt");
    }

    #[test]
    fn unique_name_folders_and_dotfiles() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("Nowy folder")).unwrap();
        assert_eq!(unique_name(d.path(), "Nowy folder"), "Nowy folder (2)");
        // folder names keep their dots: no extension split
        fs::create_dir(d.path().join("v1.2")).unwrap();
        assert_eq!(unique_name(d.path(), "v1.2"), "v1.2 (2)");
        fs::write(d.path().join(".gitignore"), b"").unwrap();
        assert_eq!(unique_name(d.path(), ".gitignore"), ".gitignore (2)");
    }

    #[test]
    fn replace_must_not_remove_a_source() {
        let d = tempfile::tempdir().unwrap();
        let inner = d.path().join("x").join("x");
        std::fs::create_dir_all(&inner).unwrap();
        let sources = vec![inner];
        let c = conflicts(&sources, d.path());
        assert_eq!(c.len(), 1);
        assert!(replace_destroys_source(&sources, &c));
        let other = vec![d.path().join("y").join("x")];
        assert!(!replace_destroys_source(&other, &conflicts(&other, d.path())));
    }

    #[test]
    fn conflicts_lists_taken_names_only() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        for n in ["a.txt", "b.txt"] {
            std::fs::write(src.join(n), "x").unwrap();
        }
        std::fs::write(dst.join("a.txt"), "old").unwrap();
        let sources = vec![src.join("a.txt"), src.join("b.txt")];
        assert_eq!(conflicts(&sources, &dst), vec![(src.join("a.txt"), dst.join("a.txt"))]);
        // Same folder (move onto itself) is no conflict.
        assert!(conflicts(&[dst.join("a.txt")], &dst).is_empty());
    }
}
