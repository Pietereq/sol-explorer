//! GPUI actions generated from `ek_core::settings::Action` and bound from the user's keymap.
use ek_core::settings::{Action as A, Keymap};
use gpui::{App, KeyBinding, actions};

actions!(
    ek,
    [
        Copy, Cut, Paste, Delete, DeletePermanent, Rename, NewFolder, NewTab, CloseTab, NextTab,
        PrevTab, Back, Forward, Up, Refresh, FocusPath, FocusFilter, SelectAll, ToggleHidden,
        OpenSettings, ComputeSizes,
        // fixed (not user-rebindable) list navigation
        MoveUp, MoveDown, ExtendUp, ExtendDown, PageUp, PageDown, First, Last, OpenSelected,
        ClearSelection,
    ]
);

pub const CONTEXT: &str = "Workspace";
pub const LIST_CONTEXT: &str = "FileList";

fn binding(key: &str, a: A) -> KeyBinding {
    let c = Some(CONTEXT);
    match a {
        A::Copy => KeyBinding::new(key, Copy, c),
        A::Cut => KeyBinding::new(key, Cut, c),
        A::Paste => KeyBinding::new(key, Paste, c),
        A::Delete => KeyBinding::new(key, Delete, c),
        A::DeletePermanent => KeyBinding::new(key, DeletePermanent, c),
        A::Rename => KeyBinding::new(key, Rename, c),
        A::NewFolder => KeyBinding::new(key, NewFolder, c),
        A::NewTab => KeyBinding::new(key, NewTab, c),
        A::CloseTab => KeyBinding::new(key, CloseTab, c),
        A::NextTab => KeyBinding::new(key, NextTab, c),
        A::PrevTab => KeyBinding::new(key, PrevTab, c),
        A::Back => KeyBinding::new(key, Back, c),
        A::Forward => KeyBinding::new(key, Forward, c),
        A::Up => KeyBinding::new(key, Up, c),
        A::Refresh => KeyBinding::new(key, Refresh, c),
        A::FocusPath => KeyBinding::new(key, FocusPath, c),
        A::FocusFilter => KeyBinding::new(key, FocusFilter, c),
        A::SelectAll => KeyBinding::new(key, SelectAll, c),
        A::ToggleHidden => KeyBinding::new(key, ToggleHidden, c),
        A::OpenSettings => KeyBinding::new(key, OpenSettings, c),
        A::ComputeSizes => KeyBinding::new(key, ComputeSizes, c),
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
    ]);
    let mut bindings = Vec::new();
    for (key, a) in &keymap.0 {
        // Inside text inputs, plain editing keys must win over file actions.
        bindings.push(binding(key, *a));
    }
    cx.bind_keys(bindings);
}
