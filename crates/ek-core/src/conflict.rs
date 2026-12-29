//! Name clashes when copying or moving into a folder, the way Windows handles them:
//! a folder meeting a folder of the same name is merged, and only files that really
//! clash are asked about (replace, skip, keep both). The scan and the expansion into
//! plain operations are pure; the UI asks the questions in between.

use crate::jobs::{Op, OpKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What the user can answer for one clashing item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// The old item goes to the Recycle Bin, the new one takes its place.
    Replace,
    Skip,
    /// Both stay; the new one gets another name.
    KeepBoth,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub is_dir: bool,
}

impl Info {
    pub fn of(p: &Path) -> Option<Info> {
        let m = std::fs::symlink_metadata(p).ok()?;
        Some(Info { size: if m.is_dir() { 0 } else { m.len() }, modified: m.modified().ok(), is_dir: m.is_dir() })
    }
}

/// How the incoming item compares with the one already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Age {
    Newer,
    Older,
    Same,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub src: PathBuf,
    pub target: PathBuf,
    pub src_info: Info,
    pub target_info: Info,
}

impl Clash {
    pub fn age(&self) -> Age {
        match (self.src_info.modified, self.target_info.modified) {
            (Some(a), Some(b)) if a > b => Age::Newer,
            (Some(a), Some(b)) if a < b => Age::Older,
            (Some(_), Some(_)) => Age::Same,
            _ => Age::Unknown,
        }
    }

    /// "Only newer": replace when the incoming item is newer, else skip.
    pub fn if_newer(&self) -> Resolution {
        if self.age() == Age::Newer { Resolution::Replace } else { Resolution::Skip }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Nothing is in the way.
    Plain(PathBuf),
    /// Index into [`Plan::clashes`].
    Clash(usize),
    /// A folder meeting a folder: its items are the group with this index.
    Merge { src: PathBuf, group: usize },
}

/// Items that go into one destination folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub dest: PathBuf,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Group 0 is the destination the user chose.
    pub groups: Vec<Group>,
    pub clashes: Vec<Clash>,
    /// True when the scan stopped at its limit: the rest is copied with renaming,
    /// which never overwrites anything.
    pub truncated: bool,
    /// Folders to merge that could not be listed (completely), and why.
    pub unreadable: Vec<(PathBuf, String)>,
}

impl Plan {
    pub fn has_merges(&self) -> bool {
        self.groups.len() > 1
    }

    /// What will be left out, for the report after the operation.
    pub fn notes(&self, answers: &[Resolution]) -> Vec<String> {
        let mut out: Vec<String> = self
            .unreadable
            .iter()
            .map(|(p, why)| {
                let p = p.display();
                crate::trf!("Nie skopiowano zawartości „{p}”: {why}", "The contents of “{p}” were not copied: {why}")
            })
            .collect();
        if self.truncated {
            out.push(
                crate::tr(
                    "Bardzo dużo elementów: części nazw nie sprawdzono, powtórzone dostały numer w nazwie",
                    "Very many items: some names were not checked, repeated ones got a number in their name",
                )
                .into(),
            );
        }
        for (c, _) in self.clashes.iter().zip(answers).filter(|(_, a)| **a == Resolution::Skip) {
            let p = c.src.display();
            out.push(crate::trf!("Pominięto (już jest w folderze docelowym): „{p}”", "Skipped (already in the destination): “{p}”"));
        }
        out
    }
}

/// Look for clashes of `sources` in `dest`, descending into folders that meet
/// folders. Looks at most `limit` items; a move or copy of a folder into itself is
/// left alone (the operation reports that error).
pub fn scan(sources: &[PathBuf], dest: &Path, limit: usize) -> Plan {
    let mut plan = Plan { groups: vec![Group { dest: dest.to_path_buf(), items: Vec::new() }], ..Plan::default() };
    let mut budget = limit;
    let items = scan_into(&mut plan, sources, dest, &mut budget);
    plan.groups[0].items = items;
    plan
}

fn scan_into(plan: &mut Plan, sources: &[PathBuf], dest: &Path, budget: &mut usize) -> Vec<Item> {
    let mut items = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else { continue };
        if src.parent() == Some(dest) {
            items.push(Item::Plain(src.clone())); // already there: the operation duplicates it
            continue;
        }
        let target = dest.join(name);
        if *budget == 0 {
            plan.truncated = true;
            items.push(Item::Plain(src.clone()));
            continue;
        }
        *budget -= 1;
        let Some(target_info) = Info::of(&target) else {
            items.push(Item::Plain(src.clone()));
            continue;
        };
        let Some(src_info) = Info::of(src) else {
            items.push(Item::Plain(src.clone()));
            continue;
        };
        if src_info.is_dir && target_info.is_dir {
            if dest.starts_with(src) {
                // Into itself: the operation reports that.
                items.push(Item::Plain(src.clone()));
                continue;
            }
            let mut children: Vec<PathBuf> = Vec::new();
            let listed = std::fs::read_dir(src).and_then(|rd| {
                for e in rd {
                    children.push(e?.path());
                }
                Ok(())
            });
            if let Err(e) = listed {
                plan.unreadable.push((src.clone(), e.to_string()));
            }
            children.sort();
            let group = plan.groups.len();
            plan.groups.push(Group { dest: target.clone(), items: Vec::new() });
            let sub = scan_into(plan, &children, &target, budget);
            plan.groups[group].items = sub;
            items.push(Item::Merge { src: src.clone(), group });
        } else {
            plan.clashes.push(Clash { src: src.clone(), target, src_info, target_info });
            items.push(Item::Clash(plan.clashes.len() - 1));
        }
    }
    items
}

/// The operations that carry out `plan` once every clash has an answer
/// (`answers[i]` is for `plan.clashes[i]`): per folder one copy/move and one
/// replace; after a merged move, emptied source folders are removed.
pub fn expand(kind: &OpKind, plan: &Plan, answers: &[Resolution]) -> Vec<Op> {
    let answer = |i: usize| answers.get(i).copied().unwrap_or(Resolution::KeepBoth);
    let mut ops = Vec::new();
    let moving = matches!(kind, OpKind::Move);
    let mut emptied: Vec<(PathBuf, PathBuf)> = Vec::new(); // (source folder, destination folder)
    for g in &plan.groups {
        let (mut sources, mut replacing) = (Vec::new(), Vec::new());
        for it in &g.items {
            match it {
                Item::Plain(p) => sources.push(p.clone()),
                Item::Clash(i) => match answer(*i) {
                    Resolution::Skip => {}
                    Resolution::KeepBoth => sources.push(plan.clashes[*i].src.clone()),
                    Resolution::Replace => replacing.push(plan.clashes[*i].src.clone()),
                },
                Item::Merge { src, group } => {
                    if moving {
                        emptied.push((src.clone(), plan.groups[*group].dest.clone()));
                    }
                }
            }
        }
        if !sources.is_empty() {
            ops.push(Op { kind: kind.clone(), sources, dest: Some(g.dest.clone()) });
        }
        if !replacing.is_empty() {
            ops.push(Op { kind: OpKind::Replace { moving }, sources: replacing, dest: Some(g.dest.clone()) });
        }
    }
    // Deepest folders first, so parents are empty by the time they are tried.
    emptied.sort_by_key(|(s, _)| std::cmp::Reverse(s.components().count()));
    for (src, dest) in emptied {
        ops.push(Op { kind: OpKind::RemoveEmptyDirs, sources: vec![src], dest: Some(dest) });
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    /// src/{a.txt, b.txt, sub/{c.txt, d.txt}} and dst/{a.txt, sub/{c.txt, e.txt}, b.txt/}.
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let (s, d) = (t.path().join("src"), t.path().join("dst"));
        write(&s.join("a.txt"), "new");
        write(&s.join("n.txt"), "only here");
        write(&s.join("sub/c.txt"), "new c");
        write(&s.join("sub/d.txt"), "only in src");
        write(&d.join("a.txt"), "old!");
        write(&d.join("sub/c.txt"), "old c!");
        write(&d.join("sub/e.txt"), "only in dst");
        (t, s, d)
    }

    fn srcs(s: &Path, names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|n| s.join(n)).collect()
    }

    #[test]
    fn no_clash_means_one_plain_group() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["n.txt"]), &d, 1000);
        assert!(p.clashes.is_empty() && !p.has_merges());
        assert_eq!(p.groups, vec![Group { dest: d.clone(), items: vec![Item::Plain(s.join("n.txt"))] }]);
    }

    #[test]
    fn same_named_files_clash_with_both_infos() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["a.txt", "n.txt"]), &d, 1000);
        assert_eq!(p.clashes.len(), 1);
        let c = &p.clashes[0];
        assert_eq!((c.src.clone(), c.target.clone()), (s.join("a.txt"), d.join("a.txt")));
        assert_eq!((c.src_info.size, c.target_info.size), (3, 4));
        assert_eq!(p.groups[0].items, vec![Item::Clash(0), Item::Plain(s.join("n.txt"))]);
    }

    #[test]
    fn folders_are_merged_and_only_files_inside_clash() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["sub"]), &d, 1000);
        assert!(p.has_merges());
        assert_eq!(p.groups[0].items, vec![Item::Merge { src: s.join("sub"), group: 1 }]);
        assert_eq!(p.groups[1].dest, d.join("sub"));
        assert_eq!(p.clashes.len(), 1);
        assert_eq!(p.clashes[0].target, d.join("sub/c.txt"));
        assert_eq!(p.groups[1].items.len(), 2); // c.txt clashes, d.txt is plain
        assert!(p.groups[1].items.contains(&Item::Plain(s.join("sub/d.txt"))));
    }

    #[test]
    fn a_folder_meeting_a_file_is_a_clash_not_a_merge() {
        let (t, s, d) = fixture();
        write(&s.join("x/inner.txt"), "i");
        write(&d.join("x"), "a file called x");
        let p = scan(&srcs(&s, &["x"]), &d, 1000);
        assert!(!p.has_merges());
        assert_eq!(p.clashes.len(), 1);
        assert!(p.clashes[0].src_info.is_dir && !p.clashes[0].target_info.is_dir);
        drop(t);
    }

    #[test]
    fn an_item_already_in_the_destination_is_not_a_clash() {
        let (_t, _s, d) = fixture();
        let p = scan(&[d.join("a.txt")], &d, 1000);
        assert!(p.clashes.is_empty());
    }

    #[test]
    fn a_folder_into_itself_is_left_for_the_operation_to_refuse() {
        let (_t, s, _d) = fixture();
        fs::create_dir_all(s.join("sub/deeper")).unwrap();
        let p = scan(&srcs(&s, &["sub"]), &s.join("sub/deeper"), 1000);
        assert!(p.clashes.is_empty() && !p.has_merges());
    }

    #[test]
    fn the_scan_stops_at_its_limit() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["sub"]), &d, 1);
        assert!(p.truncated);
    }

    #[test]
    fn expand_replace_is_an_operation_of_its_own() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["a.txt", "n.txt"]), &d, 1000);
        let ops = expand(&OpKind::Copy, &p, &[Resolution::Replace]);
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0], Op { kind: OpKind::Copy, sources: srcs(&s, &["n.txt"]), dest: Some(d.clone()) });
        assert_eq!(ops[1], Op { kind: OpKind::Replace { moving: false }, sources: srcs(&s, &["a.txt"]), dest: Some(d.clone()) });
    }

    #[test]
    fn expand_skip_leaves_the_clashing_file_out() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["a.txt", "n.txt"]), &d, 1000);
        let ops = expand(&OpKind::Move, &p, &[Resolution::Skip]);
        assert_eq!(ops, vec![Op { kind: OpKind::Move, sources: srcs(&s, &["n.txt"]), dest: Some(d.clone()) }]);
        let all_skipped = scan(&srcs(&s, &["a.txt"]), &d, 1000);
        assert!(expand(&OpKind::Move, &all_skipped, &[Resolution::Skip]).is_empty());
    }

    #[test]
    fn expand_keep_both_copies_without_recycling() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["a.txt"]), &d, 1000);
        let ops = expand(&OpKind::Copy, &p, &[Resolution::KeepBoth]);
        assert_eq!(ops, vec![Op { kind: OpKind::Copy, sources: srcs(&s, &["a.txt"]), dest: Some(d.clone()) }]);
    }

    #[test]
    fn expand_a_merge_copies_into_the_existing_folder() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["sub"]), &d, 1000);
        let ops = expand(&OpKind::Copy, &p, &[Resolution::Replace]);
        assert_eq!(ops[0], Op { kind: OpKind::Copy, sources: srcs(&s, &["sub/d.txt"]), dest: Some(d.join("sub")) });
        assert_eq!(ops[1], Op { kind: OpKind::Replace { moving: false }, sources: srcs(&s, &["sub/c.txt"]), dest: Some(d.join("sub")) });
        assert_eq!(ops.len(), 2, "a copy has nothing to clean up");
    }

    #[test]
    fn expand_a_merged_move_removes_the_emptied_source_folders_last() {
        let (_t, s, d) = fixture();
        let p = scan(&srcs(&s, &["sub"]), &d, 1000);
        let ops = expand(&OpKind::Move, &p, &[Resolution::Skip]);
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0], Op { kind: OpKind::Move, sources: srcs(&s, &["sub/d.txt"]), dest: Some(d.join("sub")) });
        let last = ops.last().unwrap();
        assert_eq!(last.kind, OpKind::RemoveEmptyDirs);
        assert_eq!(last.sources, vec![s.join("sub")]);
        assert_eq!(last.dest, Some(d.join("sub")), "queued on the destination's volume");
    }

    #[test]
    fn if_newer_compares_modification_times() {
        let t0 = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000);
        let t1 = t0 + std::time::Duration::from_secs(60);
        let c = |a, b| Clash {
            src: "a".into(),
            target: "b".into(),
            src_info: Info { size: 1, modified: a, is_dir: false },
            target_info: Info { size: 1, modified: b, is_dir: false },
        };
        assert_eq!(c(Some(t1), Some(t0)).age(), Age::Newer);
        assert_eq!(c(Some(t1), Some(t0)).if_newer(), Resolution::Replace);
        assert_eq!(c(Some(t0), Some(t1)).age(), Age::Older);
        assert_eq!(c(Some(t0), Some(t1)).if_newer(), Resolution::Skip);
        assert_eq!(c(Some(t0), Some(t0)).if_newer(), Resolution::Skip);
        assert_eq!(c(None, Some(t0)).age(), Age::Unknown);
    }

    /// A folder nobody can list (Windows: access denied for the current user).
    #[cfg(windows)]
    struct Locked(PathBuf);
    #[cfg(windows)]
    impl Locked {
        fn new(p: PathBuf) -> Self {
            let who = std::env::var("USERNAME").unwrap();
            let ok = std::process::Command::new("icacls").arg(&p).args(["/deny", &format!("{who}:(RX)")]).output().unwrap();
            assert!(ok.status.success() && fs::read_dir(&p).is_err());
            Locked(p)
        }
    }
    #[cfg(windows)]
    impl Drop for Locked {
        fn drop(&mut self) {
            let who = std::env::var("USERNAME").unwrap();
            let _ = std::process::Command::new("icacls").arg(&self.0).args(["/remove:d", &who]).output();
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_folder_that_cannot_be_read_is_reported_not_silently_left_out() {
        let (_t, s, d) = fixture();
        write(&s.join("sub/tajne/v.txt"), "v");
        fs::create_dir_all(d.join("sub/tajne")).unwrap();
        let _locked = Locked::new(s.join("sub").join("tajne"));
        let p = scan(&srcs(&s, &["sub"]), &d, 1000);
        assert_eq!(p.unreadable.len(), 1, "{p:?}");
        assert!(p.unreadable[0].0.ends_with("tajne"));
        assert!(p.notes(&[Resolution::Skip]).iter().any(|n| n.contains("tajne")));
    }
}
