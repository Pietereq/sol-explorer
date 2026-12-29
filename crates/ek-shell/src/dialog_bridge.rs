//! Choosing files for other programs' "Open", "Save" and "Select folder" dialogs
//! with Sol Explorer.
//!
//! Windows has no supported way to swap the system file dialog for another
//! program, and the only ways around that (injecting a DLL, hooking other
//! programs) are what anti-cheat systems look for, so this does not do that.
//! Instead: with a dialog in front, the user presses Ctrl+Alt+O, Sol Explorer
//! comes up in "choose" mode, and the pick is typed into the dialog's file-name
//! box with plain window messages — what a person would do by pasting the path.
//! Nothing runs inside other programs, and nothing happens without the hotkey.

use std::path::{Path, PathBuf};

/// What goes into the dialog's file-name box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fill {
    /// One full path (a file, or a folder for a folder picker).
    Single(String),
    /// Several files of one folder: open the folder first, then give the names
    /// quoted and separated by spaces, which is how those dialogs take many files.
    SameFolder { dir: String, names: String },
}

/// Turns the chosen paths into what the dialog needs. Paths from different folders
/// cannot go into one dialog, so then only the first one is used.
pub fn plan_fill(paths: &[PathBuf]) -> Option<Fill> {
    let first = paths.first()?;
    if paths.len() == 1 {
        return Some(Fill::Single(first.to_string_lossy().into_owned()));
    }
    let dir = first.parent()?;
    if paths.iter().all(|p| p.parent() == Some(dir)) {
        let names = paths.iter().filter_map(|p| p.file_name()).map(|n| format!("\"{}\"", n.to_string_lossy())).collect::<Vec<_>>().join(" ");
        return Some(Fill::SameFolder { dir: dir.to_string_lossy().into_owned(), names });
    }
    Some(Fill::Single(first.to_string_lossy().into_owned()))
}

/// A dialog that asked to be filled in.
#[derive(Clone, Debug)]
pub struct Target {
    /// Window handle of the dialog (as an integer, so it can cross threads).
    pub hwnd: isize,
    /// Its title, shown in Sol Explorer ("Otwórz", "Zapisz jako"…).
    pub title: String,
    /// The folder the dialog shows, when it could be read.
    pub folder: Option<PathBuf>,
}

/// Window class of the standard dialog.
pub const DIALOG_CLASS: &str = "#32770";
/// Control ids of the file-name box in the common dialogs (ComboBoxEx32 in the
/// current ones, a plain Edit in the old ones).
pub const FILE_NAME_COMBO: i32 = 0x047C;
pub const FILE_NAME_EDIT: i32 = 0x0480;

/// Hotkey: Ctrl+Alt+O.
pub const HOTKEY_TEXT: &str = "Ctrl+Alt+O";

/// Starts the hotkey. `on_request` runs on the hotkey thread for each press over a
/// file dialog of another program and must return quickly.
pub fn start(on_request: impl Fn(Target) + Send + Sync + 'static) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::start(Box::new(on_request))
    }
    #[cfg(not(windows))]
    {
        let _ = on_request;
        Err(crate::unsupported().into())
    }
}

/// Types the choice into the dialog and presses its OK button.
pub fn fill(hwnd: isize, fill: &Fill) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::fill(hwnd, fill)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, fill);
        Err(crate::unsupported().into())
    }
}

/// Turns the hotkey off (it stays registered, but no longer reacts).
pub fn set_active(on: bool) {
    ACTIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

static ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[allow(dead_code)]
fn parent_dir(p: &Path) -> Option<PathBuf> {
    p.parent().map(Path::to_path_buf)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::OnceLock;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetClassNameW, GetDlgItem, GetForegroundWindow, GetMessageW, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
        SendMessageW, SetForegroundWindow, BM_CLICK, MSG, WM_HOTKEY, WM_SETTEXT,
    };

    type Callback = Box<dyn Fn(Target) + Send + Sync>;
    static CALLBACK: OnceLock<Callback> = OnceLock::new();

    pub fn start(cb: Callback) -> Result<(), String> {
        CALLBACK.set(cb).map_err(|_| "file dialog: the hook is already running".to_string())?;
        std::thread::Builder::new()
            .name("ek-dialog-bridge".into())
            .spawn(|| unsafe { run() })
            .map(|_| ())
            .map_err(|e| format!("file dialog: cannot start the thread: {e}"))
    }

    unsafe fn run() {
        // 'O' = 0x4F. Registration fails when another program owns the combination.
        if unsafe { RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x4F) }.is_err() {
            ek_core::log::write(&format!("{HOTKEY_TEXT}: the shortcut is taken by another program"));
            return;
        }
        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            if msg.message == WM_HOTKEY && ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
                if let Some(t) = unsafe { foreground_dialog() } {
                    if let Some(cb) = CALLBACK.get() {
                        cb(t);
                    }
                }
            }
        }
    }

    fn text_of(f: impl Fn(&mut [u16]) -> i32) -> String {
        let mut buf = [0u16; 256];
        let n = f(&mut buf).clamp(0, 256) as usize;
        String::from_utf16_lossy(&buf[..n])
    }

    /// The file-name edit of a standard file dialog, if `dlg` is one.
    unsafe fn name_edit(dlg: HWND) -> Option<HWND> {
        let class = text_of(|b| unsafe { GetClassNameW(dlg, b) });
        if class != DIALOG_CLASS {
            return None;
        }
        // New-style dialogs: ComboBoxEx32 > ComboBox > Edit.
        if let Ok(combo) = unsafe { GetDlgItem(Some(dlg), FILE_NAME_COMBO) } {
            if let Ok(inner) = unsafe { FindWindowExW(Some(combo), None, w!("ComboBox"), PCWSTR::null()) } {
                if let Ok(edit) = unsafe { FindWindowExW(Some(inner), None, w!("Edit"), PCWSTR::null()) } {
                    return Some(edit);
                }
            }
        }
        unsafe { GetDlgItem(Some(dlg), FILE_NAME_EDIT) }.ok()
    }

    unsafe fn foreground_dialog() -> Option<Target> {
        let dlg = unsafe { GetForegroundWindow() };
        if dlg.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(dlg, Some(&mut pid)) };
        if pid == unsafe { GetCurrentProcessId() } {
            return None; // our own window
        }
        unsafe { name_edit(dlg) }?;
        let title = text_of(|b| unsafe { GetWindowTextW(dlg, b) });
        Some(Target { hwnd: dlg.0 as isize, title, folder: None })
    }

    unsafe fn set_text(edit: HWND, s: &str) {
        let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { SendMessageW(edit, WM_SETTEXT, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize))) };
    }

    unsafe fn press_ok(dlg: HWND) {
        // IDOK = 1: "Otwórz" / "Zapisz" / "Wybierz folder".
        if let Ok(ok) = unsafe { GetDlgItem(Some(dlg), 1) } {
            unsafe { SendMessageW(ok, BM_CLICK, Some(WPARAM(0)), Some(LPARAM(0))) };
        }
    }

    pub fn fill(hwnd: isize, f: &Fill) -> Result<(), String> {
        let dlg = HWND(hwnd as *mut _);
        unsafe {
            if !IsWindow(Some(dlg)).as_bool() {
                return Err(ek_core::tr("Okno dialogowe zostało już zamknięte", "The dialog has already been closed").into());
            }
            let edit = name_edit(dlg).ok_or(ek_core::tr("To nie jest standardowe okno wyboru pliku", "This is not a standard file dialog"))?;
            let _ = SetForegroundWindow(dlg);
            match f {
                Fill::Single(path) => {
                    set_text(edit, path);
                    press_ok(dlg);
                }
                Fill::SameFolder { dir, names } => {
                    // First go to the folder, then give the names.
                    set_text(edit, dir);
                    press_ok(dlg);
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let edit = name_edit(dlg).unwrap_or(edit);
                    set_text(edit, names);
                    press_ok(dlg);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn nothing_chosen_fills_nothing() {
        assert_eq!(plan_fill(&[]), None);
    }

    #[test]
    fn one_path_is_typed_whole() {
        assert_eq!(plan_fill(&[p("/a/b/c.txt")]), Some(Fill::Single("/a/b/c.txt".into())));
    }

    #[test]
    fn several_files_of_one_folder_are_quoted_after_the_folder() {
        let f = plan_fill(&[p("/a/b/one.txt"), p("/a/b/two words.txt")]).unwrap();
        assert_eq!(f, Fill::SameFolder { dir: "/a/b".into(), names: "\"one.txt\" \"two words.txt\"".into() });
    }

    #[test]
    fn files_from_different_folders_fall_back_to_the_first() {
        let f = plan_fill(&[p("/a/one.txt"), p("/b/two.txt")]).unwrap();
        assert_eq!(f, Fill::Single("/a/one.txt".into()));
    }

    #[test]
    fn stubs_report_unsupported() {
        #[cfg(not(windows))]
        {
            assert!(fill(1, &Fill::Single("x".into())).is_err());
            assert!(start(|_| {}).is_err());
        }
    }
}
