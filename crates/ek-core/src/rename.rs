//! Batch rename: build new names from a template, find/replace and case rules,
//! check them, and order the renames so swaps (a↔b) cannot collide.

use crate::names::validate_name;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaseMode {
    #[default]
    Keep,
    Lower,
    Upper,
    /// First letter of every word upper case.
    Title,
}

impl CaseMode {
    pub const ALL: [CaseMode; 4] = [CaseMode::Keep, CaseMode::Lower, CaseMode::Upper, CaseMode::Title];
    pub fn label(self) -> &'static str {
        match self {
            CaseMode::Keep => crate::tr("Bez zmian", "Unchanged"),
            CaseMode::Lower => crate::tr("małe litery", "lower case"),
            CaseMode::Upper => crate::tr("WIELKIE LITERY", "UPPER CASE"),
            CaseMode::Title => crate::tr("Jak W Tytule", "Title Case"),
        }
    }
}

/// How to build each new name. The extension is kept unless `include_ext`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameRule {
    /// Empty = the old name. Tokens: `{name}` old name, `{n}` counter,
    /// `{date}` modification date (YYYY-MM-DD), `{ext}` extension without dot.
    pub template: String,
    pub find: String,
    pub replace: String,
    pub case_sensitive: bool,
    pub case: CaseMode,
    pub start: u32,
    /// Minimum digits of `{n}` (zero padded).
    pub digits: usize,
    /// Apply rules to the extension too (otherwise it is kept as is).
    pub include_ext: bool,
}

impl Default for RenameRule {
    fn default() -> Self {
        RenameRule {
            template: String::new(),
            find: String::new(),
            replace: String::new(),
            case_sensitive: false,
            case: CaseMode::Keep,
            start: 1,
            digits: 1,
            include_ext: false,
        }
    }
}

/// One file to rename.
#[derive(Clone, Debug)]
pub struct RenameItem {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub is_dir: bool,
}

/// The planned new name of one item, or why it can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub from: PathBuf,
    pub new_name: Result<String, String>,
}

impl Planned {
    pub fn changes(&self) -> bool {
        matches!(&self.new_name, Ok(n) if self.from.file_name().is_some_and(|f| f != n.as_str()))
    }
}

/// New names for `items` (in this order). `others` are names already in the
/// folder that are not being renamed (a new name may not take one).
pub fn plan(items: &[RenameItem], rule: &RenameRule, others: &HashSet<String>, utc_offset_secs: i32) -> Vec<Planned> {
    let others: HashSet<String> = others.iter().map(|o| o.to_lowercase()).collect();
    let mut out: Vec<Planned> = items
        .iter()
        .enumerate()
        .map(|(i, it)| Planned { from: it.path.clone(), new_name: new_name(it, i, rule, utc_offset_secs) })
        .collect();
    // Two items may not end with the same name (Windows names ignore case).
    let mut count = std::collections::HashMap::<String, usize>::new();
    for p in &out {
        if let Ok(n) = &p.new_name {
            *count.entry(n.to_lowercase()).or_default() += 1;
        }
    }
    for p in &mut out {
        let Ok(n) = &p.new_name else { continue };
        let lower = n.to_lowercase();
        if count[&lower] > 1 {
            p.new_name = Err(crate::tr("Ta nazwa powtarza się", "This name is repeated").into());
        } else if others.contains(&lower) {
            p.new_name = Err(crate::tr("Plik o tej nazwie już istnieje", "A file with this name already exists").into());
        }
    }
    out
}

fn split_ext(name: &str, is_dir: bool) -> (&str, Option<&str>) {
    match name.rfind('.') {
        Some(i) if i > 0 && !is_dir => (&name[..i], Some(&name[i + 1..])),
        _ => (name, None),
    }
}

fn new_name(it: &RenameItem, i: usize, rule: &RenameRule, utc_offset_secs: i32) -> Result<String, String> {
    let old = it.path.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or(crate::tr("Brak nazwy", "No name"))?;
    let (stem, ext) = split_ext(&old, it.is_dir);
    let base = if rule.template.is_empty() {
        stem.to_string()
    } else {
        let n = rule.start as usize + i;
        let date = it.modified.map(|m| {
            let (y, mo, d) = crate::group::civil(crate::group::local_day(m, utc_offset_secs));
            format!("{y:04}-{mo:02}-{d:02}")
        });
        rule.template
            .replace("{name}", stem)
            .replace("{n}", &format!("{n:0width$}", width = rule.digits.max(1)))
            .replace("{date}", date.as_deref().unwrap_or(""))
            .replace("{ext}", ext.unwrap_or(""))
    };
    let transform = |s: &str| {
        let s = if rule.find.is_empty() { s.to_string() } else { replace_all(s, &rule.find, &rule.replace, rule.case_sensitive) };
        apply_case(&s, rule.case)
    };
    let name = match ext {
        Some(e) if rule.include_ext => transform(&format!("{base}.{e}")),
        Some(e) => format!("{}.{e}", transform(&base)),
        None => transform(&base),
    };
    let name = name.trim().to_string();
    validate_name(&name).map_err(|e| e.to_string())?;
    Ok(name)
}

/// Replace every occurrence of `needle` (optionally ignoring case).
fn replace_all(hay: &str, needle: &str, with: &str, case_sensitive: bool) -> String {
    if case_sensitive {
        return hay.replace(needle, with);
    }
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let h: Vec<char> = hay.chars().collect();
    let n: Vec<char> = needle.chars().map(fold).collect();
    let mut out = String::with_capacity(hay.len());
    let mut i = 0;
    while i < h.len() {
        if i + n.len() <= h.len() && h[i..i + n.len()].iter().map(|&c| fold(c)).eq(n.iter().copied()) {
            out.push_str(with);
            i += n.len();
        } else {
            out.push(h[i]);
            i += 1;
        }
    }
    out
}

fn apply_case(s: &str, mode: CaseMode) -> String {
    match mode {
        CaseMode::Keep => s.to_string(),
        CaseMode::Lower => s.to_lowercase(),
        CaseMode::Upper => s.to_uppercase(),
        CaseMode::Title => {
            let mut out = String::with_capacity(s.len());
            let mut start = true;
            for c in s.chars() {
                if start {
                    out.extend(c.to_uppercase());
                } else {
                    out.extend(c.to_lowercase());
                }
                start = c.is_whitespace() || c == '_' || c == '-';
            }
            out
        }
    }
}

/// Renames to perform, in order: `(from, to)`. Where a new name is still held by
/// another item of the batch, that item first moves to a temporary name.
pub fn steps(planned: &[Planned]) -> Vec<(PathBuf, PathBuf)> {
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    // (current path, final path) of every item that changes.
    let mut pending: Vec<(PathBuf, PathBuf)> = planned
        .iter()
        .filter(|p| p.changes())
        .filter_map(|p| Some((p.from.clone(), p.from.parent()?.join(p.new_name.as_ref().ok()?))))
        .collect();
    let mut out = Vec::new();
    let mut temp = 0usize;
    while !pending.is_empty() {
        // A step is safe when no other pending item still sits on its target.
        let free = pending.iter().position(|(from, to)| {
            pending.iter().all(|(other, _)| other == from || key(other) != key(to))
        });
        match free {
            Some(i) => out.push(pending.remove(i)),
            None => {
                // Cycle (a→b, b→a): park the first one under a temporary name.
                let (from, to) = pending[0].clone();
                let parked = from.with_file_name(format!(".ek-rename-{temp}.tmp"));
                temp += 1;
                out.push((from, parked.clone()));
                pending[0] = (parked, to);
            }
        }
    }
    out
}

/// Rename without ever replacing another item (`std::fs::rename` replaces files).
fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    // A change of letter case only "finds" the item itself on Windows.
    let same_item = cfg!(windows) && low(from) == low(to);
    if !same_item && std::fs::symlink_metadata(to).is_ok() {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, crate::tr("element o nowej nazwie już istnieje", "an item with the new name already exists")));
    }
    std::fs::rename(from, to)
}

/// Perform [`steps`] all or nothing: after the first failure the renames already
/// done are reverted. `Err` holds the messages to show.
pub fn run_steps(steps: &[(PathBuf, PathBuf)]) -> Result<(), Vec<String>> {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for (i, (from, to)) in steps.iter().enumerate() {
        let Err(e) = rename_no_replace(from, to) else { continue };
        let mut errors = vec![crate::trf!("Nie można zmienić nazwy „{}”: {e}. Żadnej nazwy nie zmieniono.", "Cannot rename “{}”: {e}. No name was changed.", name(from))];
        for (from, to) in steps[..i].iter().rev() {
            if let Err(e) = rename_no_replace(to, from) {
                errors.push(crate::trf!("Nie można przywrócić nazwy „{}” (teraz „{}”): {e}", "Cannot restore the name “{}” (now “{}”): {e}", name(from), name(to)));
            }
        }
        return Err(errors);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<RenameItem> {
        names.iter().map(|n| RenameItem { path: PathBuf::from("/d").join(n), modified: None, is_dir: false }).collect()
    }

    fn names(p: &[Planned]) -> Vec<String> {
        p.iter().map(|x| x.new_name.clone().unwrap_or_else(|e| format!("ERR:{e}"))).collect()
    }

    #[test]
    fn template_with_counter_keeps_extensions() {
        let rule = RenameRule { template: "Wakacje {n}".into(), digits: 2, ..Default::default() };
        let p = plan(&items(&["IMG_1.jpg", "IMG_2.JPG", "film.mp4"]), &rule, &HashSet::new(), 0);
        assert_eq!(names(&p), ["Wakacje 01.jpg", "Wakacje 02.JPG", "Wakacje 03.mp4"]);
    }

    #[test]
    fn name_and_date_tokens() {
        let mut it = items(&["a.txt"]);
        // 2026-12-17 10:00 UTC
        it[0].modified = Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_797_501_600));
        let rule = RenameRule { template: "{date} {name}".into(), ..Default::default() };
        assert_eq!(names(&plan(&it, &rule, &HashSet::new(), 3600)), ["2026-12-17 a.txt"]);
        let rule = RenameRule { template: "{name}_{ext}".into(), ..Default::default() };
        assert_eq!(names(&plan(&it, &rule, &HashSet::new(), 0)), ["a_txt.txt"]);
    }

    #[test]
    fn find_replace_is_case_insensitive_by_default() {
        let rule = RenameRule { find: "img".into(), replace: "Foto".into(), ..Default::default() };
        let p = plan(&items(&["IMG_1.jpg", "my img.png", "x.img"]), &rule, &HashSet::new(), 0);
        assert_eq!(names(&p), ["Foto_1.jpg", "my Foto.png", "x.img"], "extension untouched");
        let strict = RenameRule { case_sensitive: true, ..rule };
        assert_eq!(names(&plan(&items(&["IMG_1.jpg"]), &strict, &HashSet::new(), 0)), ["IMG_1.jpg"]);
    }

    #[test]
    fn case_modes() {
        let p = |c| names(&plan(&items(&["mój PLIK nowy.TXT"]), &RenameRule { case: c, ..Default::default() }, &HashSet::new(), 0));
        assert_eq!(p(CaseMode::Lower), ["mój plik nowy.TXT"]);
        assert_eq!(p(CaseMode::Upper), ["MÓJ PLIK NOWY.TXT"]);
        assert_eq!(p(CaseMode::Title), ["Mój Plik Nowy.TXT"]);
        let with_ext = names(&plan(&items(&["A.TXT"]), &RenameRule { case: CaseMode::Lower, include_ext: true, ..Default::default() }, &HashSet::new(), 0));
        assert_eq!(with_ext, ["a.txt"]);
    }

    #[test]
    fn duplicates_existing_names_and_invalid_names_are_errors() {
        let rule = RenameRule { template: "same".into(), ..Default::default() };
        let p = plan(&items(&["a.txt", "b.txt"]), &rule, &HashSet::new(), 0);
        assert!(p[0].new_name.is_err() && p[1].new_name.is_err(), "{p:?}");
        let others: HashSet<String> = ["Taken.txt".to_string()].into();
        let p = plan(&items(&["a.txt"]), &RenameRule { template: "taken".into(), ..Default::default() }, &others, 0);
        assert!(p[0].new_name.is_err(), "case-insensitive clash with a file not in the batch");
        let p = plan(&items(&["a.txt"]), &RenameRule { template: "bad?name".into(), ..Default::default() }, &HashSet::new(), 0);
        assert!(p[0].new_name.is_err());
    }

    #[test]
    fn folders_have_no_extension() {
        let mut it = items(&["my.folder"]);
        it[0].is_dir = true;
        let p = plan(&it, &RenameRule { template: "X {n}".into(), ..Default::default() }, &HashSet::new(), 0);
        assert_eq!(names(&p), ["X 1"]);
    }

    #[test]
    fn swap_goes_through_a_temporary_name() {
        let rule = RenameRule { template: String::new(), ..Default::default() };
        let mut p = plan(&items(&["a.txt", "b.txt"]), &rule, &HashSet::new(), 0);
        p[0].new_name = Ok("b.txt".into());
        p[1].new_name = Ok("a.txt".into());
        let s = steps(&p);
        // Simulate on a set of names: no step may land on a name still in use.
        let mut live: HashSet<PathBuf> = [PathBuf::from("/d/a.txt"), PathBuf::from("/d/b.txt")].into();
        for (from, to) in &s {
            assert!(live.remove(from), "{from:?} exists");
            assert!(live.insert(to.clone()), "{to:?} free");
        }
        assert_eq!(live, [PathBuf::from("/d/a.txt"), PathBuf::from("/d/b.txt")].into());
        assert_eq!(s.len(), 3);
    }

    #[test]
    fn a_failed_step_replaces_nothing_and_reverts_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        for n in ["a", "b", "obcy"] {
            std::fs::write(p(n), n).unwrap();
        }
        let steps = [(p("a"), p("a2")), (p("b"), p("obcy"))];
        assert!(run_steps(&steps).is_err());
        for n in ["a", "b", "obcy"] {
            assert_eq!(std::fs::read_to_string(p(n)).unwrap(), n);
        }
        assert!(!p("a2").exists());
    }

    #[test]
    fn unchanged_and_failed_items_are_skipped() {
        let p = vec![
            Planned { from: "/d/a".into(), new_name: Ok("a".into()) },
            Planned { from: "/d/b".into(), new_name: Err("x".into()) },
            Planned { from: "/d/c".into(), new_name: Ok("d".into()) },
        ];
        assert_eq!(steps(&p), vec![(PathBuf::from("/d/c"), PathBuf::from("/d/d"))]);
        assert!(!p[0].changes() && p[2].changes());
    }
}
