//! "Which program is using this file?" via the Windows Restart Manager, and
//! closing that program when the user asks.

use std::path::{Path, PathBuf};

/// A program holding one of the files open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locker {
    pub pid: u32,
    /// What Windows calls the program (window title of the app or its exe name).
    pub name: String,
}

/// Most files looked at inside folders (Restart Manager works per file).
pub const MAX_FILES: usize = 400;

/// Files to ask about: files as they are, folders expanded (breadth first) up to `limit` files.
pub fn files_to_check(paths: &[PathBuf], limit: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = std::collections::VecDeque::new();
    for p in paths {
        if is_dir(p) {
            dirs.push_back(p.clone());
        } else if p.is_file() {
            out.push(p.clone());
        }
    }
    while let Some(d) = dirs.pop_front() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            if out.len() >= limit {
                return out;
            }
            match e.file_type() {
                Ok(t) if t.is_dir() => dirs.push_back(e.path()),
                Ok(t) if t.is_file() => out.push(e.path()),
                _ => {}
            }
        }
    }
    out.truncate(limit);
    out
}

/// Programs that have any of `paths` (or files inside them) open. Empty when
/// nothing is found or on other systems.
pub fn who_locks(paths: &[PathBuf]) -> Vec<Locker> {
    let files = files_to_check(paths, MAX_FILES);
    #[cfg(windows)]
    {
        imp::who_locks(&files)
    }
    #[cfg(not(windows))]
    {
        let _ = files;
        Vec::new()
    }
}

/// Ask the program to close (like clicking its X). Its own "save changes?" prompt can appear.
pub fn close_program(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::close_program(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Err(crate::unsupported().into())
    }
}

/// End the program at once; unsaved work in it is lost.
pub fn kill_program(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::kill_program(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Err(crate::unsupported().into())
    }
}

fn is_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

#[cfg(windows)]
mod imp {
    use super::Locker;
    use crate::util::wide_shell;
    use std::path::PathBuf;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS, HWND, LPARAM, WPARAM};
    use windows::Win32::System::RestartManager::{
        RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
    };
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE};

    pub fn who_locks(files: &[PathBuf]) -> Vec<Locker> {
        if files.is_empty() {
            return Vec::new();
        }
        let mut session = 0u32;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        if unsafe { RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) } != ERROR_SUCCESS {
            return Vec::new();
        }
        let wides: Vec<Vec<u16>> = files.iter().map(|f| wide_shell(f)).collect();
        let ptrs: Vec<PCWSTR> = wides.iter().map(|w| PCWSTR(w.as_ptr())).collect();
        let mut out = Vec::new();
        if unsafe { RmRegisterResources(session, Some(&ptrs), None, None) } == ERROR_SUCCESS {
            let mut infos: Vec<RM_PROCESS_INFO> = vec![RM_PROCESS_INFO::default(); 16];
            for _ in 0..3 {
                let (mut needed, mut count, mut reasons) = (0u32, infos.len() as u32, 0u32);
                let r = unsafe { RmGetList(session, &mut needed, &mut count, Some(infos.as_mut_ptr()), &mut reasons) };
                if r == ERROR_MORE_DATA {
                    infos = vec![RM_PROCESS_INFO::default(); needed as usize + 4];
                    continue;
                }
                if r == ERROR_SUCCESS {
                    for i in &infos[..count as usize] {
                        let len = i.strAppName.iter().position(|&c| c == 0).unwrap_or(i.strAppName.len());
                        let name = String::from_utf16_lossy(&i.strAppName[..len]);
                        let pid = i.Process.dwProcessId;
                        if !out.iter().any(|l: &Locker| l.pid == pid) {
                            out.push(Locker { pid, name });
                        }
                    }
                }
                break;
            }
        }
        unsafe {
            let _ = RmEndSession(session);
        }
        out
    }

    struct Find {
        pid: u32,
        windows: Vec<HWND>,
    }

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let find = unsafe { &mut *(lparam.0 as *mut Find) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == find.pid && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            find.windows.push(hwnd);
        }
        true.into()
    }

    pub fn close_program(pid: u32) -> Result<(), String> {
        let mut find = Find { pid, windows: Vec::new() };
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut find as *mut Find as isize)) };
        if find.windows.is_empty() {
            return Err(ek_core::tr("Ten program nie ma okna do zamknięcia — użyj „Zakończ siłą”.", "This program has no window to close: use “End process”.").into());
        }
        for w in find.windows {
            let _ = unsafe { PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        Ok(())
    }

    pub fn kill_program(pid: u32) -> Result<(), String> {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| ek_core::trf!("Nie można zakończyć programu: {}", "Cannot end the program: {}", e.message()))?;
            let r = TerminateProcess(h, 1).map_err(|e| ek_core::trf!("Nie można zakończyć programu: {}", "Cannot end the program: {}", e.message()));
            let _ = CloseHandle(h);
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_kept_and_folders_expanded_up_to_the_limit() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::write(root.join("one.txt"), "x").unwrap();
        std::fs::create_dir_all(root.join("dir/sub")).unwrap();
        for i in 0..5 {
            std::fs::write(root.join(format!("dir/f{i}.txt")), "x").unwrap();
        }
        std::fs::write(root.join("dir/sub/deep.txt"), "x").unwrap();
        let all = files_to_check(&[root.join("one.txt"), root.join("dir")], 100);
        assert_eq!(all.len(), 7);
        assert_eq!(all[0], root.join("one.txt"));
        assert!(all.contains(&root.join("dir/sub/deep.txt")));
        assert!(all.iter().all(|p| p.is_file()), "only files are registered");
        assert_eq!(files_to_check(&[root.join("dir")], 3).len(), 3);
        assert!(files_to_check(&[root.join("missing")], 10).is_empty());
    }
}
