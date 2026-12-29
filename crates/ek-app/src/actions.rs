//! GPUI actions generated from `ek_core::settings::Action` and bound from the user's keymap.
use ek_core::settings::{Action as A, Keymap};
use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, actions};
use std::rc::Rc;

actions!(
    ek,
    [
        Copy, Cut, Paste, Delete, DeletePermanent, Rename, NewFolder, NewTab, CloseTab, NextTab,
        PrevTab, Back, Forward, Up, Refresh, FocusPath, FocusFilter, SelectAll, ToggleHidden,
        OpenSettings, ComputeSizes, ReopenTab, DuplicateTab, ToggleDualPane, CopyToOther, MoveToOther, GlobalSearch, Undo, Redo, CopyPath, OpenTerminal, DiskMap,
        // fixed (not user-rebindable) list navigation
        MoveUp, MoveDown, ExtendUp, ExtendDown, PageUp, PageDown, First, Last, OpenSelected,
        ClearSelection,
    ]
);

// View zoom (Ctrl+=/−/0, like Explorer) and left/right in wrapped views; fixed keys.
actions!(ek, [ZoomIn, ZoomOut, ZoomReset, MoveLeft, MoveRight]);

// Space = quick look (list only, so typing a space in a text box is untouched).
actions!(ek, [QuickLook]);

// Tab / Shift+Tab walk through buttons, boxes and the list.
actions!(ek, [FocusNext, FocusPrev]);

pub const CONTEXT: &str = "Workspace";
pub const LIST_CONTEXT: &str = "FileList";

fn action(a: A) -> Box<dyn Action> {
    match a {
        A::Copy => Box::new(Copy),
        A::Cut => Box::new(Cut),
        A::Paste => Box::new(Paste),
        A::Delete => Box::new(Delete),
        A::DeletePermanent => Box::new(DeletePermanent),
        A::Rename => Box::new(Rename),
        A::NewFolder => Box::new(NewFolder),
        A::NewTab => Box::new(NewTab),
        A::CloseTab => Box::new(CloseTab),
        A::NextTab => Box::new(NextTab),
        A::PrevTab => Box::new(PrevTab),
        A::Back => Box::new(Back),
        A::Forward => Box::new(Forward),
        A::Up => Box::new(Up),
        A::Refresh => Box::new(Refresh),
        A::FocusPath => Box::new(FocusPath),
        A::FocusFilter => Box::new(FocusFilter),
        A::SelectAll => Box::new(SelectAll),
        A::ToggleHidden => Box::new(ToggleHidden),
        A::OpenSettings => Box::new(OpenSettings),
        A::ComputeSizes => Box::new(ComputeSizes),
        A::ReopenTab => Box::new(ReopenTab),
        A::DuplicateTab => Box::new(DuplicateTab),
        A::ToggleDualPane => Box::new(ToggleDualPane),
        A::CopyToOther => Box::new(CopyToOther),
        A::MoveToOther => Box::new(MoveToOther),
        A::GlobalSearch => Box::new(GlobalSearch),
        A::Undo => Box::new(Undo),
        A::Redo => Box::new(Redo),
        A::CopyPath => Box::new(CopyPath),
        A::OpenTerminal => Box::new(OpenTerminal),
        A::DiskMap => Box::new(DiskMap),
    }
}

/// (Re)binds every key. Text-input bindings are re-added so they keep priority inside inputs.
pub fn bind(keymap: &Keymap, cx: &mut App) {
    cx.clear_key_bindings();
    crate::text_input::bind_keys(cx);
    let l = Some(LIST_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", MoveUp, l),
        KeyBinding::new("down", MoveDown, l),
        KeyBinding::new("shift-up", ExtendUp, l),
        KeyBinding::new("shift-down", ExtendDown, l),
        KeyBinding::new("pageup", PageUp, l),
        KeyBinding::new("pagedown", PageDown, l),
        KeyBinding::new("home", First, l),
        KeyBinding::new("end", Last, l),
        KeyBinding::new("enter", OpenSelected, l),
        KeyBinding::new("escape", ClearSelection, l),
        KeyBinding::new("left", MoveLeft, l),
        KeyBinding::new("right", MoveRight, l),
        KeyBinding::new("space", QuickLook, l),
    ]);
    let w = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, w),
        KeyBinding::new("shift-tab", FocusPrev, w),
        KeyBinding::new("ctrl-=", ZoomIn, w),
        KeyBinding::new("ctrl-+", ZoomIn, w),
        KeyBinding::new("ctrl-shift-=", ZoomIn, w),
        KeyBinding::new("ctrl--", ZoomOut, w),
        KeyBinding::new("ctrl-0", ZoomReset, w),
    ]);
    let ctx = KeyBindingContextPredicate::parse(CONTEXT).ok().map(Rc::new);
    let mut bindings = Vec::new();
    for (key, a) in &keymap.0 {
        // A key the user mistyped in settings.toml is skipped, never a crash.
        if let Ok(b) = KeyBinding::load(key, action(*a), ctx.clone(), false, None, cx) {
            bindings.push(b);
        }
    }
    cx.bind_keys(bindings);
}
