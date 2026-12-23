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
}

/// One thing the user did (it may have run as several jobs: same `group`).
#[derive(Clone, Debug)]
pub struct Entry {
    pub group: u64,
    pub label: String,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Default)]
pub struct Stack(Vec<Entry>);

/// How many actions can be undone.
const LIMIT: usize = 50;

impl Stack {
    pub fn push(&mut self, group: u64, label: &str, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        match self.0.iter_mut().find(|e| e.group == group) {
            Some(e) => e.steps.extend(steps),
            None => self.0.push(Entry { group, label: label.to_string(), steps }),
        }
        if self.0.len() > LIMIT {
            self.0.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<Entry> {
        self.0.pop()
    }

    pub fn peek_label(&self) -> Option<&str> {
        self.0.last().map(|e| e.label.as_str())
    }
}

/// Steps that reverse an operation which produced `results` (source, where it
/// ended up). Permanent deletion has none.
pub fn steps_for(kind: &OpKind, results: &[(PathBuf, PathBuf)]) -> Vec<Step> {
    match kind {
        OpKind::Copy | OpKind::NewFolder { .. } => results.iter().map(|(_, new)| Step::Recycle(new.clone())).collect(),
        // A recycled item's "new place" is its file inside the Recycle Bin.
        OpKind::Move | OpKind::Rename { .. } | OpKind::Recycle => {
            results.iter().map(|(old, new)| Step::Move { now: new.clone(), before: old.clone() }).collect()
        }
        OpKind::DeletePermanent | OpKind::RemoveEmptyDirs => Vec::new(),
    }
}

/// Move `now` back to `before` without replacing anything.
fn move_back(now: &Path, before: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(now).is_err() {
        return Err(format!("Nie można cofnąć: nie ma już „{}”", now.display()));
    }
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    // A rename that only changed letter case finds "itself" at the old name.
    let case_only = cfg!(windows) && lower(now) == lower(before);
    if !case_only && std::fs::symlink_metadata(before).is_ok() {
        return Err(format!("Nie można cofnąć: „{}” już istnieje", before.display()));
    }
    if let Some(dir) = before.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Nie można odtworzyć folderu „{}”: {e}", dir.display()))?;
    }
    crate::jobs::move_any(now, before)?;
    forget_recycled(now);
    Ok(())
}

/// A file taken out of the Recycle Bin (`$R…`) leaves its `$I…` record behind.
fn forget_recycled(p: &Path) {
    let in_bin = p.to_string_lossy().to_lowercase().contains("$recycle.bin");
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(rest) = name.strip_prefix("$R").filter(|_| in_bin) {
        let _ = std::fs::remove_file(p.with_file_name(format!("$I{rest}")));
    }
}

/// Undo one entry, newest step first. `recycle` puts paths into the Recycle Bin.
/// Returns what was moved (so tags can follow) and what went wrong.
pub fn run(steps: &[Step], recycle: &mut dyn FnMut(Vec<PathBuf>) -> Result<(), String>) -> (Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let (mut moved, mut errors, mut bin) = (Vec::new(), Vec::new(), Vec::new());
    let mut flush = |bin: &mut Vec<PathBuf>, errors: &mut Vec<String>| {
        bin.retain(|p: &PathBuf| std::fs::symlink_metadata(p).is_ok());
        if !bin.is_empty() {
            errors.extend(recycle(std::mem::take(bin)).err());
        }
    };
    for s in steps.iter().rev() {
        match s {
            Step::Recycle(p) => bin.push(p.clone()),
            Step::RemoveIfEmpty(p) => {
                flush(&mut bin, &mut errors);
                // Plain remove_dir refuses a folder that still has anything in it.
                let _ = std::fs::remove_dir(p);
            }
            Step::Move { now, before } => {
                // The new copy must be gone before the replaced item comes back.
                flush(&mut bin, &mut errors);
                match move_back(now, before) {
                    Ok(()) => moved.push((now.clone(), before.clone())),
                    Err(e) => errors.push(e),
                }
            }
        }
    }
    flush(&mut bin, &mut errors);
    (moved, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CancelToken, FileOpBackend, Op, StdBackend};

    fn run_op(op: Op) -> Vec<Step> {
        crate::jobs::take_results();
        StdBackend.run(&op, &CancelToken::new(), &mut |_, _| {}).unwrap();
        steps_for(&op.kind, &crate::jobs::take_results())
    }

    fn remove(paths: Vec<PathBuf>) -> Result<(), String> {
        for p in paths {
            if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    #[test]
    fn move_copy_and_rename_are_reversed() {
        let d = tempfile::tempdir().unwrap();
        let (a, out) = (d.path().join("a.txt"), d.path().join("out"));
        std::fs::write(&a, "a").unwrap();
        std::fs::create_dir(&out).unwrap();

        let copy = run_op(Op { kind: OpKind::Copy, sources: vec![a.clone()], dest: Some(out.clone()) });
        assert_eq!(copy, [Step::Recycle(out.join("a.txt"))]);
        run(&copy, &mut remove);
        assert!(a.exists() && !out.join("a.txt").exists());

        let mv = run_op(Op { kind: OpKind::Move, sources: vec![a.clone()], dest: Some(out.clone()) });
        assert!(run(&mv, &mut remove).1.is_empty());
        assert!(a.exists() && !out.join("a.txt").exists());

        let ren = run_op(Op { kind: OpKind::Rename { new_name: "b.txt".into() }, sources: vec![a.clone()], dest: None });
        assert!(run(&ren, &mut remove).1.is_empty());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a");
    }

    #[test]
    fn undo_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (d.path().join("old"), d.path().join("new"));
        std::fs::write(&old, "someone else's").unwrap();
        std::fs::write(&new, "moved").unwrap();
        let (moved, errors) = run(&[Step::Move { now: new.clone(), before: old.clone() }], &mut remove);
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
        assert_eq!(s.pop().unwrap().steps.len(), 2);
        assert!(s.pop().is_none());
    }
}
