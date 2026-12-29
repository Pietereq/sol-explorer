//! System clipboard with files: `CF_HDROP` + the registered
//! "Preferred DropEffect" format (cut = `DROPEFFECT_MOVE`), the same pair
//! Explorer reads and writes, so copy/cut/paste interoperate both ways.
use std::path::PathBuf;

/// Size of the `DROPFILES` header: `pFiles: u32, pt: POINT(i32, i32), fNC: BOOL, fWide: BOOL`.
#[cfg_attr(not(windows), allow(dead_code))]
const DROPFILES_HEADER: usize = 20;
#[cfg_attr(not(windows), allow(dead_code))]
const EFFECT_COPY: u32 = 1;
#[cfg_attr(not(windows), allow(dead_code))]
const EFFECT_MOVE: u32 = 2;
#[cfg_attr(not(windows), allow(dead_code))]
const EFFECT_LINK: u32 = 4;

/// Builds the `CF_HDROP` memory block: a `DROPFILES` header followed by the
/// UTF-16 paths, each NUL-terminated, plus a final NUL.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn build_dropfiles(paths: &[Vec<u16>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DROPFILES_HEADER + paths.iter().map(|p| (p.len() + 1) * 2).sum::<usize>() + 2);
    out.extend_from_slice(&(DROPFILES_HEADER as u32).to_le_bytes()); // pFiles
    out.extend_from_slice(&0i32.to_le_bytes()); // pt.x
    out.extend_from_slice(&0i32.to_le_bytes()); // pt.y
    out.extend_from_slice(&0i32.to_le_bytes()); // fNC
    out.extend_from_slice(&1i32.to_le_bytes()); // fWide
    for p in paths {
        for &u in p.iter().take_while(|&&u| u != 0) {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// Parses a `CF_HDROP` memory block (wide or ANSI) into UTF-16 paths.
/// Returns `None` for a malformed block; an empty list is `Some(vec![])`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_dropfiles(bytes: &[u8]) -> Option<Vec<Vec<u16>>> {
    if bytes.len() < DROPFILES_HEADER {
        return None;
    }
    let rd = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let offset = rd(0) as usize;
    let wide = rd(16) != 0;
    if offset > bytes.len() {
        return None;
    }
    let body = &bytes[offset..];
    let mut out = Vec::new();
    if wide {
        let mut cur = Vec::new();
        for ch in body.chunks_exact(2) {
            let u = u16::from_le_bytes([ch[0], ch[1]]);
            if u == 0 {
                if cur.is_empty() {
                    return Some(out);
                }
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(u);
            }
        }
    } else {
        // ANSI list: decoded as Latin-1 (best effort; modern sources send wide).
        let mut cur = Vec::new();
        for &b in body {
            if b == 0 {
                if cur.is_empty() {
                    return Some(out);
                }
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(b as u16);
            }
        }
    }
    // Missing final terminator: accept what was complete.
    Some(out)
}

/// "Preferred DropEffect" payload: Explorer writes MOVE for cut and COPY|LINK for copy.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn effect_bytes(cut: bool) -> [u8; 4] {
    (if cut { EFFECT_MOVE } else { EFFECT_COPY | EFFECT_LINK }).to_le_bytes()
}

/// Reads a "Preferred DropEffect" payload: cut when it has MOVE and not COPY.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_cut(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    let v = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    v & EFFECT_MOVE != 0 && v & EFFECT_COPY == 0
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn wide_to_path(w: &[u16]) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_wide(w))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(String::from_utf16_lossy(w))
    }
}

/// Puts `paths` on the system clipboard as files; `cut` marks them for a move
/// on paste (Explorer honours this too).
pub fn clipboard_set_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::set_files(paths, cut)
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, cut);
        Err(crate::unsupported().into())
    }
}

/// The clipboard's change counter (Windows bumps it on every copy, in any program).
pub fn clipboard_sequence() -> Option<u32> {
    #[cfg(windows)]
    {
        Some(unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Files on the system clipboard and whether they were cut (not copied).
/// `None` when the clipboard holds no files or cannot be opened.
pub fn clipboard_get_files() -> Option<(Vec<PathBuf>, bool)> {
    #[cfg(windows)]
    {
        win::get_files()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Empties the clipboard if it still holds exactly these files as "cut"
/// (they have just been moved, so pasting them again could only fail).
pub fn clipboard_clear_cut(moved: &[PathBuf]) {
    #[cfg(windows)]
    {
        if clipboard_get_files().is_some_and(|(paths, cut)| cut && paths == moved) {
            win::clear();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = moved;
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::util::{wide_shell, win_err};
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
        SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_HDROP;

    /// Closes the clipboard when dropped.
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    fn open() -> Result<Open, String> {
        // Another process may hold the clipboard for a moment: retry briefly.
        let mut last = None;
        for _ in 0..10 {
            match unsafe { OpenClipboard(None) } {
                Ok(()) => return Ok(Open),
                Err(e) => last = Some(e),
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        Err(ek_core::trf!("Schowek jest zajęty przez inny program{}", "The clipboard is in use by another program{}", last.map(|e| format!(": {}", win_err(&e))).unwrap_or_default()))
    }

    fn preferred_effect_format() -> u32 {
        unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
    }

    /// Copies `bytes` into a new movable global block (ownership passes to the
    /// clipboard on a successful `SetClipboardData`).
    fn global_from(bytes: &[u8]) -> Result<HGLOBAL, String> {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| ek_core::trf!("Brak pamięci dla schowka: {}", "Not enough memory for the clipboard: {}", win_err(&e)))?;
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                let _ = GlobalFree(Some(h));
                return Err(ek_core::tr("Nie można zablokować pamięci schowka", "Cannot lock the clipboard memory").into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            // Returns FALSE (with NO_ERROR) once unlocked: not an error.
            let _ = GlobalUnlock(h);
            Ok(h)
        }
    }

    fn put(format: u32, bytes: &[u8]) -> Result<(), String> {
        let h = global_from(bytes)?;
        match unsafe { SetClipboardData(format, Some(HANDLE(h.0))) } {
            Ok(_) => Ok(()),
            Err(e) => {
                unsafe {
                    let _ = GlobalFree(Some(h));
                }
                Err(ek_core::trf!("Nie można zapisać do schowka: {}", "Cannot write to the clipboard: {}", win_err(&e)))
            }
        }
    }

    fn read(format: u32) -> Option<Vec<u8>> {
        unsafe {
            IsClipboardFormatAvailable(format).ok()?;
            let h = GetClipboardData(format).ok()?;
            let g = HGLOBAL(h.0);
            let size = GlobalSize(g);
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(p, size).to_vec();
            let _ = GlobalUnlock(g);
            Some(v)
        }
    }

    pub(super) fn set_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
        if paths.is_empty() {
            return Err(ek_core::tr("Nie zaznaczono żadnych elementów", "No items are selected").into());
        }
        let wides: Vec<Vec<u16>> = paths.iter().map(|p| wide_shell(p).into_iter().take_while(|&u| u != 0).collect()).collect();
        let drop = build_dropfiles(&wides);
        let _guard = open()?;
        unsafe { EmptyClipboard() }.map_err(|e| ek_core::trf!("Nie można wyczyścić schowka: {}", "Cannot clear the clipboard: {}", win_err(&e)))?;
        put(CF_HDROP.0 as u32, &drop)?;
        let fmt = preferred_effect_format();
        if fmt != 0 {
            put(fmt, &effect_bytes(cut))?;
        }
        Ok(())
    }

    pub(super) fn clear() {
        if let Ok(_guard) = open() {
            unsafe {
                let _ = EmptyClipboard();
            }
        }
    }

    pub(super) fn get_files() -> Option<(Vec<PathBuf>, bool)> {
        let _guard = open().ok()?;
        let bytes = read(CF_HDROP.0 as u32)?;
        let paths: Vec<PathBuf> = parse_dropfiles(&bytes)?.iter().map(|w| wide_to_path(w)).collect();
        if paths.is_empty() {
            return None;
        }
        let fmt = preferred_effect_format();
        let cut = fmt != 0 && read(fmt).is_some_and(|b| is_cut(&b));
        Some((paths, cut))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }
    fn s(v: &[u16]) -> String {
        String::from_utf16(v).unwrap()
    }

    #[test]
    fn dropfiles_layout_matches_win32() {
        let b = build_dropfiles(&[w("C:\\a"), w("D:\\żółw.txt")]);
        assert_eq!(&b[0..4], &20u32.to_le_bytes(), "pFiles points past the header");
        assert_eq!(&b[16..20], &1u32.to_le_bytes(), "fWide");
        // "C:\a" + NUL, "D:\żółw.txt" + NUL, final NUL
        assert_eq!(b.len(), 20 + (4 + 1) * 2 + (11 + 1) * 2 + 2);
        assert_eq!(&b[b.len() - 4..], &[0, 0, 0, 0]);
    }

    #[test]
    fn dropfiles_round_trip() {
        let paths = [w("C:\\Users\\ja\\plik (2).txt"), w("\\\\srv\\share\\x"), w("E:\\zażółć")];
        let parsed = parse_dropfiles(&build_dropfiles(&paths)).unwrap();
        assert_eq!(parsed.iter().map(|p| s(p)).collect::<Vec<_>>(), vec!["C:\\Users\\ja\\plik (2).txt", "\\\\srv\\share\\x", "E:\\zażółć"]);
    }

    #[test]
    fn dropfiles_empty_and_malformed() {
        assert_eq!(parse_dropfiles(&build_dropfiles(&[])).unwrap().len(), 0);
        assert!(parse_dropfiles(&[1, 2, 3]).is_none());
        let mut bad = build_dropfiles(&[w("C:\\a")]);
        bad[0] = 200; // offset beyond the block
        assert!(parse_dropfiles(&bad).is_none());
    }

    #[test]
    fn dropfiles_ansi_variant() {
        let mut b = vec![0u8; 20];
        b[0] = 20;
        b.extend_from_slice(b"C:\\x\0D:\\y\0\0");
        let parsed = parse_dropfiles(&b).unwrap();
        assert_eq!(parsed.iter().map(|p| s(p)).collect::<Vec<_>>(), vec!["C:\\x", "D:\\y"]);
    }

    #[test]
    fn preferred_effect_round_trip() {
        assert!(is_cut(&effect_bytes(true)));
        assert!(!is_cut(&effect_bytes(false)));
        assert!(!is_cut(&[]));
        assert!(is_cut(&2u32.to_le_bytes()));
        assert!(!is_cut(&3u32.to_le_bytes()), "copy|move means copy");
    }

    #[test]
    #[cfg(not(windows))]
    fn stubs_compile_and_return_unsupported() {
        assert!(clipboard_set_files(&[PathBuf::from("/tmp/x")], false).is_err());
        assert!(clipboard_get_files().is_none());
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "touches the real clipboard"]
    fn smoke_clipboard_round_trip() {
        let d = std::env::temp_dir();
        clipboard_set_files(&[d.clone()], true).unwrap();
        let (paths, cut) = clipboard_get_files().unwrap();
        assert!(cut);
        assert_eq!(paths.len(), 1);
    }
}
