//! Drag and drop: GPUI's own Windows drop target brings files in (ExternalPaths);
//! `ek_shell::start_drag` takes them out. Internal drags use the same OLE path.
use ek_core::{Op, OpKind};
use ek_shell::DropEffect;
use std::path::{Path, PathBuf};

/// The file operation for a drop, or `None` when there is nothing sensible to do
/// (dropping a folder onto itself / into its own subtree, or moving into the folder it is already in).
pub fn drop_op(sources: &[PathBuf], target: &Path, effect: DropEffect) -> Option<Op> {
    let kind = match effect {
        DropEffect::None => return None,
        DropEffect::Move => OpKind::Move,
        DropEffect::Copy => OpKind::Copy,
        DropEffect::Link => OpKind::Shortcut,
    };
    let sources: Vec<PathBuf> = sources
        .iter()
        .filter(|s| !target.starts_with(s)) // into itself or its own subtree
        .filter(|s| !(kind == OpKind::Move && s.parent() == Some(target)))
        .cloned()
        .collect();
    if sources.is_empty() {
        return None;
    }
    Some(Op { kind, sources, dest: Some(target.to_path_buf()) })
}

/// Start an OLE drag of `paths` out of the window (runs from the next main-loop tick,
/// so the drag's nested message loop never runs inside a GPUI event dispatch).
pub fn begin_drag_out(paths: Vec<PathBuf>, window: &gpui::Window, cx: &mut gpui::App) {
    let Some(hwnd) = crate::platform::hwnd(window) else { return };
    cx.spawn(async move |_| {
        let _ = ek_shell::start_drag(hwnd, &paths);
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn copy_and_move_into_folder() {
        let op = drop_op(&[p("/a/x.txt")], Path::new("/b"), DropEffect::Copy).unwrap();
        assert_eq!(op.kind, OpKind::Copy);
        assert_eq!(op.dest, Some(p("/b")));
        let op = drop_op(&[p("/a/x.txt")], Path::new("/b"), DropEffect::Move).unwrap();
        assert_eq!(op.kind, OpKind::Move);
    }

    #[test]
    fn no_effect_no_op() {
        assert!(drop_op(&[p("/a/x.txt")], Path::new("/b"), DropEffect::None).is_none());
        assert!(drop_op(&[], Path::new("/b"), DropEffect::Copy).is_none());
    }

    #[test]
    fn folder_into_itself_or_child_is_refused() {
        assert!(drop_op(&[p("/a/dir")], Path::new("/a/dir"), DropEffect::Move).is_none());
        assert!(drop_op(&[p("/a/dir")], Path::new("/a/dir/sub"), DropEffect::Copy).is_none());
    }

    #[test]
    fn move_to_same_parent_is_noop_but_other_items_still_move() {
        assert!(drop_op(&[p("/a/x.txt")], Path::new("/a"), DropEffect::Move).is_none());
        let op = drop_op(&[p("/a/x.txt"), p("/c/y.txt")], Path::new("/a"), DropEffect::Move).unwrap();
        assert_eq!(op.sources, vec![p("/c/y.txt")]);
    }

    #[test]
    fn alt_drag_makes_a_shortcut_even_in_the_same_folder() {
        assert_eq!(drop_op(&[p("/a/x")], Path::new("/b"), DropEffect::Link).unwrap().kind, OpKind::Shortcut);
        assert_eq!(drop_op(&[p("/a/x")], Path::new("/a"), DropEffect::Link).unwrap().sources, vec![p("/a/x")]);
    }
}
