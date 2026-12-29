//! Windows integration layer of Eksplorator: shell file operations
//! (`IFileOperation`), drives, icons, the file clipboard, OLE drag & drop,
//! the Windows context menu, opening files and directory watching.
//!
//! Every Windows body is `#[cfg(windows)]`. On other systems each public
//! function has a stub (unsupported error / empty result) so the workspace
//! builds and tests on Linux; `ShellBackend` falls back to `StdBackend` and
//! `watch` to 1 s polling there.
//!
//! Threading: functions marked "UI thread" must run on the window's thread,
//! which must have called `OleInitialize` (GPUI's Windows platform does).
//! Functions that can touch the disk or network (`drives`, `drive_kind`,
//! `icon_for` on a cache miss, `open`) belong on a background thread; icons and
//! thumbnails go to `run_on_image_thread` (COM STA workers on Windows).

mod util;

pub mod clipboard;
pub mod default_app;
pub mod dialog_bridge;
pub mod context_menu;
pub mod dragdrop;
pub mod drives;
pub mod fileop;
pub mod icons;
pub mod instance;
pub mod open;
pub mod locks;
pub mod pool;
pub mod shortcuts;
pub mod pick;
pub mod thumbnail;
pub mod update;
pub mod win_e_filter;
pub mod win_e_hook;
pub mod watch;

pub use clipboard::{clipboard_clear_cut, clipboard_get_files, clipboard_sequence, clipboard_set_files};
pub use context_menu::{show_shell_menu, try_show_shell_menu};
pub use dragdrop::{default_drop_effect, register_drop_target, start_drag, DragKeys, DragOver, DropEffect, DropResult, OnDrop, OnHover};
pub use drives::{drive_kind, drives, system_drive, Drive};
pub use fileop::{recycle, ShellBackend};
pub use default_app::{integration_status, set_open_folders, set_win_e, IntegrationStatus};
pub use icons::{icon_for, icon_is_per_file, IconImage};
pub use pool::run_on_image_thread;
pub use shortcuts::{create_shortcut, ShortcutPlace};
pub use thumbnail::{has_thumbnail, thumbnail_for};
pub use open::{open, reveal_properties, try_open, try_reveal_properties};
pub use watch::{TreeChange, watch, watch_tree};

/// Error returned by stubs on systems other than Windows.
pub fn unsupported() -> &'static str {
    ek_core::tr("Ta funkcja działa tylko w systemie Windows", "This feature works only on Windows")
}

/// The user's language as a tag such as "pl-PL".
pub fn locale() -> String {
    #[cfg(windows)]
    {
        let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
        if n > 1 {
            return String::from_utf16_lossy(&buf[..n as usize - 1]);
        }
    }
    std::env::var("LANG").unwrap_or_default()
}
