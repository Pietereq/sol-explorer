//! The full Windows context menu ("Więcej opcji Windows…") for files.
use std::path::PathBuf;

/// Shows the shell context menu of `paths` (all in one folder) at screen
/// position `screen_pos` (physical pixels) and runs the chosen command.
/// UI thread only; blocks until the menu closes. Errors are dropped; use
/// [`try_show_shell_menu`] to get them.
pub fn show_shell_menu(hwnd: isize, paths: &[PathBuf], screen_pos: (i32, i32)) {
    let _ = try_show_shell_menu(hwnd, paths, screen_pos);
}

/// [`show_shell_menu`] with a Polish error message. Non-Windows: error.
pub fn try_show_shell_menu(hwnd: isize, paths: &[PathBuf], screen_pos: (i32, i32)) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::show(hwnd, paths, screen_pos)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, paths, screen_pos);
        Err(crate::unsupported().into())
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::util::{ensure_com, item_array, win_err};
    use std::cell::RefCell;
    use windows::core::{Interface, PCSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{BHID_SFUIObject, IContextMenu, IContextMenu2, IContextMenu3, CMF_NORMAL, CMINVOKECOMMANDINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, CreatePopupMenu, DestroyMenu, PostMessageW, SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenuEx, GWLP_WNDPROC,
        SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR, WM_NULL, WNDPROC,
    };

    const FIRST_CMD: u32 = 1;
    const LAST_CMD: u32 = 0x7FFF;

    /// While the menu is open, the window procedure is temporarily replaced so
    /// owner-drawn / lazily filled submenus ("Wyślij do", "Otwórz za pomocą")
    /// get their messages (`IContextMenu2/3::HandleMenuMsg*`).
    struct Hook {
        old: isize,
        cm2: Option<IContextMenu2>,
        cm3: Option<IContextMenu3>,
    }
    thread_local! { static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) }; }

    unsafe extern "system" fn hook_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let state = HOOK.with(|h| h.borrow().as_ref().map(|s| (s.old, s.cm2.clone(), s.cm3.clone())));
        let Some((old, cm2, cm3)) = state else { return LRESULT(0) };
        if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
            if let Some(cm3) = &cm3 {
                let mut res = LRESULT(0);
                if unsafe { cm3.HandleMenuMsg2(msg, wp, lp, Some(&mut res as *mut LRESULT)) }.is_ok() {
                    return res;
                }
            } else if let Some(cm2) = &cm2 {
                if msg != WM_MENUCHAR && unsafe { cm2.HandleMenuMsg(msg, wp, lp) }.is_ok() {
                    return LRESULT(0);
                }
            }
        }
        // SAFETY: `old` is the window procedure we replaced (a valid WNDPROC).
        let prev: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(old) };
        unsafe { CallWindowProcW(prev, hwnd, msg, wp, lp) }
    }

    struct Menu(windows::Win32::UI::WindowsAndMessaging::HMENU);
    impl Drop for Menu {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyMenu(self.0);
            }
        }
    }

    pub(super) fn show(hwnd: isize, paths: &[PathBuf], (x, y): (i32, i32)) -> Result<(), String> {
        ensure_com(true);
        let hwnd = HWND(hwnd as *mut _);
        let items = item_array(paths)?;
        let cm: IContextMenu =
            unsafe { items.BindToHandler(None, &BHID_SFUIObject) }.map_err(|e| ek_core::trf!("Nie można pobrać menu Windows: {}", "Cannot get the Windows menu: {}", win_err(&e)))?;
        let menu = Menu(unsafe { CreatePopupMenu() }.map_err(|e| ek_core::trf!("Nie można utworzyć menu: {}", "Cannot create the menu: {}", win_err(&e)))?);
        unsafe { cm.QueryContextMenu(menu.0, 0, FIRST_CMD, LAST_CMD, CMF_NORMAL) }
            .ok()
            .map_err(|e| ek_core::trf!("Nie można zbudować menu Windows: {}", "Cannot build the Windows menu: {}", win_err(&e)))?;

        let old = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, hook_proc as *const () as usize as isize) };
        let hooked = old != 0;
        if hooked {
            HOOK.with(|h| *h.borrow_mut() = Some(Hook { old, cm2: cm.cast().ok(), cm3: cm.cast().ok() }));
        }
        let cmd = unsafe {
            let _ = SetForegroundWindow(hwnd);
            let r = TrackPopupMenuEx(menu.0, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, x, y, hwnd, None);
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            r.0
        };
        if hooked {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, old) };
            HOOK.with(|h| *h.borrow_mut() = None);
        }
        if cmd <= 0 {
            return Ok(()); // dismissed
        }
        let info = CMINVOKECOMMANDINFO {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
            hwnd,
            // MAKEINTRESOURCEA(offset): the verb is the command's offset from FIRST_CMD.
            lpVerb: PCSTR((cmd as u32 - FIRST_CMD) as usize as *const u8),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { cm.InvokeCommand(&info) }.map_err(|e| ek_core::trf!("Polecenie menu Windows nie powiodło się: {}", "The Windows menu command failed: {}", win_err(&e)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(windows))]
    fn stubs_compile_and_return_unsupported() {
        assert!(try_show_shell_menu(0, &[PathBuf::from("/tmp")], (0, 0)).is_err());
        show_shell_menu(0, &[PathBuf::from("/tmp")], (0, 0));
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "interactive: opens a menu; dismiss it with Esc"]
    fn smoke_shell_menu() {
        // Without a window the call must fail cleanly, not crash.
        let _ = try_show_shell_menu(0, &[std::env::temp_dir()], (100, 100));
    }
}
