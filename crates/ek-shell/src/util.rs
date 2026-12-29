//! Small helpers shared by the Windows modules.

/// Shell namespace APIs (`ILCreateFromPathW`, `ShellExecuteExW`, …) do not
/// understand the `\\?\` verbatim prefix that `ek_core::long_path` adds, so
/// paths handed to them are converted back to their plain form.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn strip_verbatim(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.to_string()
    }
}

/// NUL-terminated UTF-16 for a shell API (verbatim prefix removed, `/` → `\`).
#[cfg(windows)]
pub(crate) fn wide_shell(p: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let w: Vec<u16> = p.as_os_str().encode_wide().map(|u| if u == b'/' as u16 { b'\\' as u16 } else { u }).collect();
    let s = String::from_utf16_lossy(&w);
    if s.starts_with(r"\\?\") && !w.contains(&0xFFFD) {
        strip_verbatim(&s).encode_utf16().chain(std::iter::once(0)).collect()
    } else {
        w.into_iter().chain(std::iter::once(0)).collect()
    }
}

/// NUL-terminated UTF-16 for a kernel API (long paths get `\\?\`).
#[cfg(windows)]
pub(crate) fn wide_kernel(p: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    ek_core::long_path(p).as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Readable text of a Windows error (system message + HRESULT).
#[cfg(windows)]
pub(crate) fn win_err(e: &windows::core::Error) -> String {
    let m = e.message();
    let m = m.trim();
    if m.is_empty() {
        ek_core::trf!("błąd 0x{:08X}", "error 0x{:08X}", e.code().0 as u32)
    } else {
        format!("{m} (0x{:08X})", e.code().0 as u32)
    }
}

/// Makes sure COM is initialised on the current thread. `sta` asks for a
/// single-threaded apartment (needed by drag & drop, menus, ShellExecute);
/// otherwise a multithreaded one (background icon extraction). A thread that
/// is already initialised (e.g. GPUI's UI thread via `OleInitialize`) is left
/// as it is. The thread stays initialised until it exits.
#[cfg(windows)]
pub(crate) fn ensure_com(sta: bool) {
    use std::cell::Cell;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED};
    thread_local! { static DONE: Cell<bool> = const { Cell::new(false) }; }
    DONE.with(|d| {
        if !d.get() {
            let mode = if sta { COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE } else { COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE };
            // S_OK / S_FALSE: ours; RPC_E_CHANGED_MODE: already initialised differently — fine either way.
            let _ = unsafe { CoInitializeEx(None, mode) };
            d.set(true);
        }
    });
}

/// One `IShellItemArray` holding all `paths` (absolute PIDLs, so items may
/// come from different folders). Fails with a Polish message naming the
/// first path that does not exist.
#[cfg(windows)]
pub(crate) fn item_array(paths: &[std::path::PathBuf]) -> Result<windows::Win32::UI::Shell::IShellItemArray, String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists};

    struct Pidls(Vec<*mut ITEMIDLIST>);
    impl Drop for Pidls {
        fn drop(&mut self) {
            for &p in &self.0 {
                unsafe { ILFree(Some(p as *const ITEMIDLIST)) };
            }
        }
    }

    if paths.is_empty() {
        return Err(ek_core::tr("Nie zaznaczono żadnych elementów", "No items are selected").into());
    }
    let mut pidls = Pidls(Vec::with_capacity(paths.len()));
    for p in paths {
        let w = wide_shell(p);
        let pidl = unsafe { ILCreateFromPathW(PCWSTR(w.as_ptr())) };
        if pidl.is_null() {
            return Err(ek_core::trf!("Nie znaleziono „{}”", "Not found: “{}”", p.display()));
        }
        pidls.0.push(pidl);
    }
    let raw: Vec<*const ITEMIDLIST> = pidls.0.iter().map(|&p| p as *const ITEMIDLIST).collect();
    unsafe { SHCreateShellItemArrayFromIDLists(&raw) }.map_err(|e| ek_core::trf!("Nie można przygotować elementów powłoki: {}", "Cannot prepare the shell items: {}", win_err(&e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_verbatim_forms() {
        assert_eq!(strip_verbatim(r"\\?\C:\a\b"), r"C:\a\b");
        assert_eq!(strip_verbatim(r"\\?\UNC\srv\share\x"), r"\\srv\share\x");
        assert_eq!(strip_verbatim(r"C:\a"), r"C:\a");
        assert_eq!(strip_verbatim(r"\\srv\share"), r"\\srv\share");
    }
}
