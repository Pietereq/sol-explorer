//! OLE drag & drop of files, out of the window (`start_drag`) and into it
//! (`register_drop_target`). Both must run on the UI thread, which must have
//! called `OleInitialize` (GPUI's Windows platform does this at start-up).
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropEffect {
    None,
    Copy,
    Move,
    Link,
}

/// Modifier keys held during a drag.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragKeys {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A drag hovering over the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DragOver {
    /// Files being dragged (from `CF_HDROP`).
    pub paths: Vec<PathBuf>,
    /// Cursor in client-area physical pixels of the registered window.
    pub pos: (i32, i32),
    pub keys: DragKeys,
}

/// Drop handler of `register_drop_target`: `(paths, effect, client pos)`.
pub type OnDrop = Box<dyn Fn(Vec<PathBuf>, DropEffect, (i32, i32))>;
/// Hover handler of `register_drop_target`; `None` = the drag left.
pub type OnHover = Box<dyn Fn(Option<&DragOver>) -> DropEffect>;

/// Outcome of `start_drag`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropResult {
    /// Dropped with this effect. For `Move` the target has already moved the
    /// files (shell targets always do the move themselves): never delete
    /// the sources.
    Dropped(DropEffect),
    /// Cancelled, dropped nowhere, or an optimised move done by the target
    /// (Explorer reports those as "none" too). Refresh via `watch`.
    Cancelled,
    Failed(String),
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const BITS_COPY: u32 = 1;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const BITS_MOVE: u32 = 2;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const BITS_LINK: u32 = 4;

#[cfg_attr(not(windows), allow(dead_code))]
impl DropEffect {
    pub(crate) fn to_bits(self) -> u32 {
        match self {
            DropEffect::None => 0,
            DropEffect::Copy => BITS_COPY,
            DropEffect::Move => BITS_MOVE,
            DropEffect::Link => BITS_LINK,
        }
    }
    /// A single effect from `DROPEFFECT` bits (move wins over copy over link).
    pub(crate) fn from_bits(bits: u32) -> Self {
        if bits & BITS_MOVE != 0 {
            DropEffect::Move
        } else if bits & BITS_COPY != 0 {
            DropEffect::Copy
        } else if bits & BITS_LINK != 0 {
            DropEffect::Link
        } else {
            DropEffect::None
        }
    }
}

/// `wanted` if the source allows it, otherwise the closest allowed effect
/// (copy, then move, then link), `None` if nothing is allowed.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn clamp_effect(wanted: DropEffect, allowed: u32) -> DropEffect {
    if wanted == DropEffect::None {
        return DropEffect::None;
    }
    if allowed & wanted.to_bits() != 0 {
        return wanted;
    }
    [DropEffect::Copy, DropEffect::Move, DropEffect::Link].into_iter().find(|e| allowed & e.to_bits() != 0).unwrap_or(DropEffect::None)
}

fn norm(p: &Path) -> String {
    crate::util::strip_verbatim(&p.to_string_lossy().replace('/', "\\")).trim_end_matches('\\').to_lowercase()
}

/// Explorer's rule for a drop of `sources` into `target_dir`: Ctrl+Shift or
/// Alt → link, Ctrl → copy, Shift → move; otherwise move within one volume
/// and copy across volumes.
/// Never allowed: dropping a folder into itself or its own subfolder; moving
/// items into the folder they are already in.
pub fn default_drop_effect(sources: &[PathBuf], target_dir: &Path, keys: DragKeys) -> DropEffect {
    if sources.is_empty() {
        return DropEffect::None;
    }
    let target = norm(target_dir);
    let into_itself = sources.iter().map(|s| norm(s)).any(|s| target == s || target.starts_with(&format!("{s}\\")));
    if into_itself {
        return DropEffect::None;
    }
    // String-based parent: works for Windows paths on every OS (tests run on Linux).
    let already_there = sources.iter().any(|s| norm(s).rsplit_once('\\').is_some_and(|(parent, _)| parent == target));
    let wanted = if (keys.ctrl && keys.shift) || keys.alt {
        DropEffect::Link
    } else if keys.ctrl {
        DropEffect::Copy
    } else if keys.shift {
        DropEffect::Move
    } else {
        let vol = ek_core::volume_key(target_dir);
        if sources.iter().all(|s| ek_core::volume_key(s) == vol) {
            DropEffect::Move
        } else {
            DropEffect::Copy
        }
    };
    if wanted == DropEffect::Move && already_there {
        DropEffect::None
    } else {
        wanted
    }
}

/// Starts an OLE drag of `paths` from window `hwnd` (UI thread; call on
/// mouse-down + movement, it returns when the drag ends). Uses the shell's
/// data object, so any app that accepts files from Explorer accepts these.
/// Non-Windows: `Failed`.
pub fn start_drag(hwnd: isize, paths: &[PathBuf]) -> DropResult {
    #[cfg(windows)]
    {
        win::start_drag(hwnd, paths)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, paths);
        DropResult::Failed(crate::unsupported().into())
    }
}

/// Makes window `hwnd` accept dropped files (UI thread, once per window).
/// `on_hover(Some(drag))` is called as a file drag enters and moves and
/// returns the effect to show (`None` = not droppable here);
/// `on_hover(None)` when it leaves or is dropped. `on_drop(paths, effect,
/// pos)` performs the drop; `effect` is what `on_hover` chose for that
/// point, clamped to what the source allows. A `Move` drop is reported to
/// the source as "none" so the source never deletes files the app is still
/// moving. Non-Windows: error.
pub fn register_drop_target(
    hwnd: isize,
    on_drop: OnDrop,
    on_hover: OnHover,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::register_drop_target(hwnd, on_drop, on_hover)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, on_drop, on_hover);
        Err(crate::unsupported().into())
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::util::{ensure_com, item_array, win_err};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;
    use windows::core::{implement, Ref, BOOL, HRESULT};
    use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT, POINTL, S_OK};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{
        IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, CF_HDROP, DROPEFFECT,
        DROPEFFECT_NONE, MK_ALT,
    };
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::{SHDoDragDrop, BHID_DataObject};

    // ---- drag out ----

    #[implement(IDropSource)]
    struct DropSource;

    impl IDropSource_Impl for DropSource_Impl {
        fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
            if fescapepressed.as_bool() {
                DRAGDROP_S_CANCEL
            } else if grfkeystate.0 & (MK_LBUTTON.0 | MK_RBUTTON.0) == 0 {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }
        fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    pub(super) fn start_drag(hwnd: isize, paths: &[PathBuf]) -> DropResult {
        ensure_com(true);
        let items = match item_array(paths) {
            Ok(i) => i,
            Err(e) => return DropResult::Failed(e),
        };
        let data: IDataObject = match unsafe { items.BindToHandler(None, &BHID_DataObject) } {
            Ok(d) => d,
            Err(e) => return DropResult::Failed(ek_core::trf!("Nie można rozpocząć przeciągania: {}", "Cannot start dragging: {}", win_err(&e))),
        };
        let source: IDropSource = DropSource.into();
        let allowed = DROPEFFECT(BITS_COPY | BITS_MOVE | BITS_LINK);
        match unsafe { SHDoDragDrop(Some(HWND(hwnd as *mut _)), &data, &source, allowed) } {
            Ok(eff) if eff.0 & (BITS_COPY | BITS_MOVE | BITS_LINK) != 0 => DropResult::Dropped(DropEffect::from_bits(eff.0)),
            Ok(_) => DropResult::Cancelled,
            Err(e) => DropResult::Failed(ek_core::trf!("Przeciąganie nie powiodło się: {}", "Dragging failed: {}", win_err(&e))),
        }
    }

    // ---- drop in ----

    struct Handlers {
        on_drop: OnDrop,
        on_hover: OnHover,
    }

    thread_local! {
        // OLE calls IDropTarget on the thread that registered it, so the
        // (non-Send) callbacks live here and the COM object only keeps an id.
        static HANDLERS: RefCell<HashMap<u64, std::rc::Rc<Handlers>>> = RefCell::new(HashMap::new());
    }
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn handlers(id: u64) -> Option<std::rc::Rc<Handlers>> {
        HANDLERS.with(|h| h.borrow().get(&id).cloned())
    }

    #[implement(IDropTarget)]
    struct DropTarget {
        id: u64,
        hwnd: isize,
        /// Files of the drag in progress (`None`: not a file drag).
        paths: Mutex<Option<Vec<PathBuf>>>,
    }

    fn keys_of(k: MODIFIERKEYS_FLAGS) -> DragKeys {
        DragKeys { ctrl: k.0 & MK_CONTROL.0 != 0, shift: k.0 & MK_SHIFT.0 != 0, alt: k.0 & MK_ALT != 0 }
    }

    fn files_of(data: &IDataObject) -> Option<Vec<PathBuf>> {
        let fmt = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        unsafe {
            let mut medium = data.GetData(&fmt).ok()?;
            let g = medium.u.hGlobal;
            let p = GlobalLock(g) as *const u8;
            let bytes = if p.is_null() { None } else { Some(std::slice::from_raw_parts(p, GlobalSize(g)).to_vec()) };
            if !p.is_null() {
                let _ = GlobalUnlock(g);
            }
            ReleaseStgMedium(&mut medium);
            let paths: Vec<PathBuf> = crate::clipboard::parse_dropfiles(&bytes?)?.iter().map(|w| crate::clipboard::wide_to_path(w)).collect();
            (!paths.is_empty()).then_some(paths)
        }
    }

    impl DropTarget_Impl {
        fn client_pos(&self, pt: &POINTL) -> (i32, i32) {
            let mut p = POINT { x: pt.x, y: pt.y };
            unsafe {
                let _ = ScreenToClient(HWND(self.hwnd as *mut _), &mut p);
            }
            (p.x, p.y)
        }

        fn paths(&self) -> Option<Vec<PathBuf>> {
            self.paths.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }

        /// Asks the app which effect applies and writes it to `pdweffect`.
        fn hover(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> DropEffect {
            let allowed = if pdweffect.is_null() { 0 } else { unsafe { (*pdweffect).0 } };
            let eff = match (self.paths(), handlers(self.id)) {
                (Some(paths), Some(h)) => {
                    let over = DragOver { paths, pos: self.client_pos(pt), keys: keys_of(keys) };
                    clamp_effect((h.on_hover)(Some(&over)), allowed)
                }
                _ => DropEffect::None,
            };
            if !pdweffect.is_null() {
                unsafe { *pdweffect = DROPEFFECT(eff.to_bits()) };
            }
            eff
        }
    }

    impl IDropTarget_Impl for DropTarget_Impl {
        fn DragEnter(&self, pdataobj: Ref<IDataObject>, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> windows::core::Result<()> {
            *self.paths.lock().unwrap_or_else(|e| e.into_inner()) = pdataobj.as_ref().and_then(files_of);
            self.hover(grfkeystate, pt, pdweffect);
            Ok(())
        }

        fn DragOver(&self, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> windows::core::Result<()> {
            self.hover(grfkeystate, pt, pdweffect);
            Ok(())
        }

        fn DragLeave(&self) -> windows::core::Result<()> {
            *self.paths.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if let Some(h) = handlers(self.id) {
                (h.on_hover)(None);
            }
            Ok(())
        }

        fn Drop(&self, pdataobj: Ref<IDataObject>, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> windows::core::Result<()> {
            if self.paths().is_none() {
                *self.paths.lock().unwrap_or_else(|e| e.into_inner()) = pdataobj.as_ref().and_then(files_of);
            }
            let eff = self.hover(grfkeystate, pt, pdweffect);
            let paths = self.paths.lock().unwrap_or_else(|e| e.into_inner()).take();
            let h = handlers(self.id);
            if let Some(h) = &h {
                (h.on_hover)(None);
            }
            if let (Some(paths), Some(h)) = (paths, h) {
                if eff != DropEffect::None {
                    (h.on_drop)(paths, eff, self.client_pos(pt));
                }
            }
            // A move is carried out by the app (asynchronously): tell the
            // source "none" so it does not delete the originals itself.
            if eff == DropEffect::Move && !pdweffect.is_null() {
                unsafe { *pdweffect = DROPEFFECT_NONE };
            }
            Ok(())
        }
    }

    pub(super) fn register_drop_target(
        hwnd: isize,
        on_drop: OnDrop,
        on_hover: OnHover,
    ) -> Result<(), String> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        HANDLERS.with(|h| h.borrow_mut().insert(id, std::rc::Rc::new(Handlers { on_drop, on_hover })));
        let target: IDropTarget = DropTarget { id, hwnd, paths: Mutex::new(None) }.into();
        match unsafe { RegisterDragDrop(HWND(hwnd as *mut _), &target) } {
            Ok(()) => Ok(()),
            Err(e) => {
                HANDLERS.with(|h| h.borrow_mut().remove(&id));
                Err(ek_core::trf!("Nie można włączyć upuszczania plików (czy wywołano OleInitialize?): {}", "Cannot turn on dropping files (was OleInitialize called?): {}", win_err(&e)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn effect_bits_round_trip() {
        for e in [DropEffect::None, DropEffect::Copy, DropEffect::Move, DropEffect::Link] {
            assert_eq!(DropEffect::from_bits(e.to_bits()), e);
        }
        assert_eq!(DropEffect::from_bits(BITS_COPY | BITS_MOVE), DropEffect::Move);
        assert_eq!(DropEffect::from_bits(BITS_COPY | BITS_LINK), DropEffect::Copy);
        assert_eq!(DropEffect::from_bits(0x8000_0000), DropEffect::None, "scroll bit alone");
    }

    #[test]
    fn clamp_to_allowed() {
        let all = BITS_COPY | BITS_MOVE | BITS_LINK;
        assert_eq!(clamp_effect(DropEffect::Move, all), DropEffect::Move);
        assert_eq!(clamp_effect(DropEffect::Move, BITS_COPY), DropEffect::Copy);
        assert_eq!(clamp_effect(DropEffect::Copy, BITS_MOVE), DropEffect::Move);
        assert_eq!(clamp_effect(DropEffect::Link, BITS_COPY | BITS_MOVE), DropEffect::Copy);
        assert_eq!(clamp_effect(DropEffect::None, all), DropEffect::None);
        assert_eq!(clamp_effect(DropEffect::Copy, 0), DropEffect::None);
    }

    #[test]
    fn explorer_default_rules() {
        let k = DragKeys::default();
        assert_eq!(default_drop_effect(&p(&[r"C:\a\x.txt"]), Path::new(r"C:\b"), k), DropEffect::Move);
        assert_eq!(default_drop_effect(&p(&[r"C:\a\x.txt"]), Path::new(r"D:\b"), k), DropEffect::Copy);
        assert_eq!(default_drop_effect(&p(&[r"C:\a", r"D:\b"]), Path::new(r"C:\c"), k), DropEffect::Copy, "mixed volumes copy");
        let ctrl = DragKeys { ctrl: true, ..k };
        let shift = DragKeys { shift: true, ..k };
        assert_eq!(default_drop_effect(&p(&[r"C:\a"]), Path::new(r"C:\b"), ctrl), DropEffect::Copy);
        assert_eq!(default_drop_effect(&p(&[r"C:\a"]), Path::new(r"D:\b"), shift), DropEffect::Move);
        assert_eq!(default_drop_effect(&p(&[r"C:\a"]), Path::new(r"D:\b"), DragKeys { ctrl: true, shift: true, alt: false }), DropEffect::Link);
        assert_eq!(default_drop_effect(&p(&[r"C:\a"]), Path::new(r"D:\b"), DragKeys { alt: true, ..k }), DropEffect::Link);
        assert_eq!(default_drop_effect(&[], Path::new(r"D:\b"), k), DropEffect::None);
    }

    #[test]
    fn dropping_into_own_folder_or_itself_is_refused() {
        let k = DragKeys::default();
        assert_eq!(default_drop_effect(&p(&[r"C:\a\x.txt"]), Path::new(r"C:\a"), k), DropEffect::None, "already there");
        assert_eq!(default_drop_effect(&p(&[r"C:\a"]), Path::new(r"C:\a\sub"), k), DropEffect::None, "folder into itself");
        let ctrl = DragKeys { ctrl: true, ..k };
        assert_eq!(default_drop_effect(&p(&[r"C:\a\x.txt"]), Path::new(r"C:\a"), ctrl), DropEffect::Copy, "Ctrl copies in place (auto-rename)");
    }

    #[test]
    #[cfg(not(windows))]
    fn stubs_compile_and_return_unsupported() {
        assert!(matches!(start_drag(0, &p(&["/tmp/x"])), DropResult::Failed(_)));
        assert!(register_drop_target(0, Box::new(|_, _, _| {}), Box::new(|_| DropEffect::None)).is_err());
    }
}
