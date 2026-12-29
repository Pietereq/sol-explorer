//! Undo (Ctrl+Z) of file operations. Each finished operation leaves a list of
//! steps that put things back; nothing here ever overwrites or deletes for good:
//! moves refuse a taken name, and copies are removed through the Recycle Bin.

use crate::jobs::OpKind;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Move (or rename) `now` back to `before`.
    Move { now: PathBuf, before: PathBuf },
    /// Put something the operation created into the Recycle Bin.
    Recycle(PathBuf),
    /// Remove a folder the operation made, if nothing is left in it.
    RemoveIfEmpty(PathBuf),
    /// Make a folder again (redo of an operation that had made it).
    CreateDir(PathBuf),
}

/// One thing the user did (it may have run as several jobs: same `group`).
#[derive(Clone, Debug)]
pub struct Entry {
    pub group: u64,
    pub label: String,
    pub steps: Vec<Step>,
}

/// What Ctrl+Z and Ctrl+Y act on.
#[derive(Clone, Debug, Default)]
pub struct Stack {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

/// How many actions can be undone.
const LIMIT: usize = 50;

impl Stack {
    /// Something new was done: it can be undone, and what was undone before it can
    /// no longer be done again.
    pub fn push(&mut self, group: u64, label: &str, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.redo.clear();
        match self.undo.iter_mut().find(|e| e.group == group) {
            Some(e) => e.steps.extend(steps),
            None => self.undo.push(Entry { group, label: label.to_string(), steps }),
        }
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    /// The entry to run now: the last action (`redo` false) or the last undone one.
    pub fn pop(&mut self, redo: bool) -> Option<Entry> {
        if redo { self.redo.pop() } else { self.undo.pop() }
    }

    /// After [`run`]: `inverse` goes to the other side (`redo` as given to `pop`).
    pub fn done(&mut self, redo: bool, entry: Entry, inverse: Vec<Step>) {
        if !inverse.is_empty() {
            let to = if redo { &mut self.undo } else { &mut self.redo };
            to.push(Entry { steps: inverse, ..entry });
        }
    }

    pub fn peek_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }
}

/// Steps that reverse an operation which produced `results` (source, where it
/// ended up). Permanent deletion has none.
pub fn steps_for(kind: &OpKind, results: &[(PathBuf, PathBuf)]) -> Vec<Step> {
    match kind {
        OpKind::Copy | OpKind::NewFolder { .. } | OpKind::Shortcut => results.iter().map(|(_, new)| Step::Recycle(new.clone())).collect(),
        // A recycled item's "new place" is its file inside the Recycle Bin.
        OpKind::Move | OpKind::Rename { .. } | OpKind::Recycle => {
            results.iter().map(|(old, new)| Step::Move { now: new.clone(), before: old.clone() }).collect()
        }
        // A replace records its own steps.
        OpKind::DeletePermanent | OpKind::RemoveEmptyDirs | OpKind::Replace { .. } => Vec::new(),
    }
}

/// Move `now` back to `before` without replacing anything.
fn move_back(now: &Path, before: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(now).is_err() {
        return Err(crate::trf!("Nie można cofnąć: nie ma już „{}”", "Cannot undo: “{}” is gone", now.display()));
    }
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    // A rename that only changed letter case finds "itself" at the old name.
    let case_only = cfg!(windows) && lower(now) == lower(before);
    if !case_only && std::fs::symlink_metadata(before).is_ok() {
        return Err(crate::trf!("Nie można cofnąć: „{}” już istnieje", "Cannot undo: “{}” already exists", before.display()));
    }
    if let Some(dir) = before.parent() {
        std::fs::create_dir_all(dir).map_err(|e| crate::trf!("Nie można odtworzyć folderu „{}”: {e}", "Cannot recreate the folder “{}”: {e}", dir.display()))?;
    }
    crate::jobs::move_any(now, before)?;
    forget_recycled(now);
    Ok(())
}

fn in_bin(p: &Path) -> bool {
    p.to_string_lossy().to_lowercase().contains("$recycle.bin")
}

/// A file taken out of the Recycle Bin (`$R…`) leaves its `$I…` record behind.
fn forget_recycled(p: &Path) {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(rest) = name.strip_prefix("$R").filter(|_| in_bin(p)) {
        let _ = std::fs::remove_file(p.with_file_name(format!("$I{rest}")));
    }
}

/// Puts items into the Recycle Bin; returns (item, its place in the bin) pairs.
pub type Recycler<'a> = dyn FnMut(Vec<PathBuf>) -> (Vec<(PathBuf, PathBuf)>, Result<(), String>) + 'a;

#[derive(Debug, Default)]
pub struct Outcome {
    /// (from, to), so tags can follow.
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub errors: Vec<String>,
    /// Steps that take this back again (redo after undo, undo after redo).
    pub inverse: Vec<Step>,
}

/// Carry out one entry's steps, last one first.
pub fn run(steps: &[Step], recycle: &mut Recycler) -> Outcome {
    let mut out = Outcome::default();
    let mut bin: Vec<PathBuf> = Vec::new();
    let mut flush = |bin: &mut Vec<PathBuf>, out: &mut Outcome| {
        bin.retain(|p: &PathBuf| std::fs::symlink_metadata(p).is_ok());
        if !bin.is_empty() {
            let (binned, r) = recycle(std::mem::take(bin));
            out.inverse.extend(binned.into_iter().map(|(old, new)| Step::Move { now: new, before: old }));
            out.errors.extend(r.err());
        }
    };
    for s in steps.iter().rev() {
        match s {
            Step::Recycle(p) => bin.push(p.clone()),
            Step::RemoveIfEmpty(p) => {
                flush(&mut bin, &mut out);
                // Plain remove_dir refuses a folder that still has anything in it.
                if std::fs::remove_dir(p).is_ok() {
                    out.inverse.push(Step::CreateDir(p.clone()));
                }
            }
            Step::CreateDir(p) => {
                flush(&mut bin, &mut out);
                if std::fs::create_dir(p).is_ok() {
                    out.inverse.push(Step::RemoveIfEmpty(p.clone()));
                }
            }
            Step::Move { now, before } => {
                // The new copy must be gone before the replaced item comes back.
                flush(&mut bin, &mut out);
                match move_back(now, before) {
                    Ok(()) => {
                        out.moved.push((now.clone(), before.clone()));
                        out.inverse.push(if in_bin(now) {
                            Step::Recycle(before.clone())
                        } else {
                            Step::Move { now: before.clone(), before: now.clone() }
                        });
                    }
                    Err(e) => out.errors.push(e),
                }
            }
        }
    }
    flush(&mut bin, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CancelToken, FileOpBackend, Op, StdBackend};

    fn run_op(op: Op) -> Vec<Step> {
        StdBackend.run(&op, &CancelToken::new(), &mut |_, _| {}).unwrap();
        crate::jobs::take_steps(&op.kind)
    }

    /// A stand-in Recycle Bin: a folder whose name undo recognises.
    fn bin_in(dir: &Path) -> impl FnMut(Vec<PathBuf>) -> (Vec<(PathBuf, PathBuf)>, Result<(), String>) {
        let bin = dir.join("$Recycle.Bin");
        let mut n = 0;
        move |paths| {
            std::fs::create_dir_all(&bin).unwrap();
            let moved = paths
                .into_iter()
                .map(|p| {
                    n += 1;
                    let to = bin.join(format!("$R{n}"));
                    std::fs::rename(&p, &to).unwrap();
                    (p, to)
                })
                .collect();
            (moved, Ok(()))
        }
    }

    #[test]
    fn redo_repeats_what_undo_took_back() {
        let d = tempfile::tempdir().unwrap();
        let mut bin = bin_in(d.path());
        let (a, out) = (d.path().join("a.txt"), d.path().join("out"));
        std::fs::write(&a, "a").unwrap();
        std::fs::create_dir(&out).unwrap();
        let mut s = Stack::default();
        s.push(1, "Kopiowanie", run_op(Op { kind: OpKind::Copy, sources: vec![a.clone()], dest: Some(out.clone()) }));
        s.push(2, "Przenoszenie", run_op(Op { kind: OpKind::Rename { new_name: "b.txt".into() }, sources: vec![a.clone()], dest: None }));
        let mut go = |s: &mut Stack, redo: bool| {
            let e = s.pop(redo).unwrap();
            let r = run(&e.steps, &mut bin);
            assert!(r.errors.is_empty(), "{:?}", r.errors);
            s.done(redo, e, r.inverse);
        };
        go(&mut s, false);
        go(&mut s, false);
        assert!(a.exists() && !out.join("a.txt").exists());
        go(&mut s, true);
        go(&mut s, true);
        assert!(!a.exists() && d.path().join("b.txt").exists() && out.join("a.txt").exists());
        go(&mut s, false);
        go(&mut s, false);
        assert!(a.exists() && !out.join("a.txt").exists(), "and undo works again");
        s.push(3, "Nowe", vec![Step::Recycle(a.clone())]);
        assert!(s.pop(true).is_none(), "a new action ends redo");
    }

    #[test]
    fn move_copy_and_rename_are_reversed() {
        let d = tempfile::tempdir().unwrap();
        let mut remove = bin_in(d.path());
        let (a, out) = (d.path().join("a.txt"), d.path().join("out"));
        std::fs::write(&a, "a").unwrap();
        std::fs::create_dir(&out).unwrap();

        let copy = run_op(Op { kind: OpKind::Copy, sources: vec![a.clone()], dest: Some(out.clone()) });
        assert_eq!(copy, [Step::Recycle(out.join("a.txt"))]);
        run(&copy, &mut remove);
        assert!(a.exists() && !out.join("a.txt").exists());

        let mv = run_op(Op { kind: OpKind::Move, sources: vec![a.clone()], dest: Some(out.clone()) });
        assert!(run(&mv, &mut remove).errors.is_empty());
        assert!(a.exists() && !out.join("a.txt").exists());

        let ren = run_op(Op { kind: OpKind::Rename { new_name: "b.txt".into() }, sources: vec![a.clone()], dest: None });
        assert!(run(&ren, &mut remove).errors.is_empty());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a");
    }

    #[test]
    fn undo_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (d.path().join("old"), d.path().join("new"));
        std::fs::write(&old, "someone else's").unwrap();
        std::fs::write(&new, "moved").unwrap();
        let Outcome { moved, errors, .. } = run(&[Step::Move { now: new.clone(), before: old.clone() }], &mut bin_in(d.path()));
        assert!(moved.is_empty());
        assert_eq!(errors.len(), 1);
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "someone else's");
        assert!(new.exists());
    }

    #[test]
    fn jobs_of_one_action_are_undone_together() {
        let mut s = Stack::default();
        s.push(1, "Kopiowanie", vec![Step::Recycle("a".into())]);
        s.push(1, "Scalanie", vec![Step::Recycle("b".into())]);
        s.push(2, "Zmiana nazwy", vec![]);
        assert_eq!(s.peek_label(), Some("Kopiowanie"));
        assert_eq!(s.pop(false).unwrap().steps.len(), 2);
        assert!(s.pop(false).is_none());
    }
}
