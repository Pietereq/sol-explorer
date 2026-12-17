//! File and folder icons from the system image list, as BGRA pixels.
use std::path::Path;

/// Square icon bitmap: `width * height * 4` bytes, rows top to bottom,
/// pixels B, G, R, A with straight (not premultiplied) alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Extensions whose icon lives in the file itself: cached per path.
const PER_FILE: [&str; 4] = ["exe", "lnk", "ico", "url"];

/// Cache key: `<dir>` for folders, `.ext` (lowercase) for ordinary files,
/// `<noext>` for files without extension, and the full lowercase path for
/// exe/lnk/ico/url files and drive roots. The second field is true when the
/// icon must be read from the item itself (disk access), false when the key
/// alone determines it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn icon_cache_key(path: &str, is_dir: bool) -> (String, bool) {
    let norm = path.replace('/', "\\").to_lowercase();
    let b = norm.as_bytes();
    let is_root = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || (b.len() == 3 && b[2] == b'\\'));
    if is_root {
        return (format!("{}\\", &norm[..2]), true);
    }
    if is_dir {
        return ("<dir>".into(), false);
    }
    let name = norm.rsplit('\\').next().unwrap_or(&norm);
    match name.rfind('.') {
        Some(i) if i + 1 < name.len() => {
            let ext = &name[i + 1..];
            if PER_FILE.contains(&ext) {
                (norm.clone(), true)
            } else {
                (format!(".{ext}"), false)
            }
        }
        _ => ("<noext>".into(), false),
    }
}

/// Old-style icons have an all-zero alpha channel and keep transparency in
/// a separate AND mask (32-bit DIB of the mask: black = opaque). Applies the
/// mask in that case; icons with real alpha are left alone.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fix_alpha(color: &mut [u8], mask: &[u8]) {
    if color.chunks_exact(4).any(|p| p[3] != 0) {
        return;
    }
    for (c, m) in color.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
        c[3] = if m[0] == 0 && m[1] == 0 && m[2] == 0 { 255 } else { 0 };
    }
}

/// Area-weighted resampling of a straight-alpha BGRA image (colour weighted
/// by alpha so transparent pixels do not darken edges).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn resize_bgra(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    if sw == 0 || sh == 0 || src.len() < (sw * sh * 4) as usize {
        return out;
    }
    let (fx, fy) = (sw as f64 / dw as f64, sh as f64 / dh as f64);
    for dy in 0..dh {
        let (y0, y1) = (dy as f64 * fy, (dy + 1) as f64 * fy);
        for dx in 0..dw {
            let (x0, x1) = (dx as f64 * fx, (dx + 1) as f64 * fx);
            let (mut wsum, mut asum, mut csum) = (0f64, 0f64, [0f64; 3]);
            let mut sy = y0.floor() as u32;
            while (sy as f64) < y1 && sy < sh {
                let wy = y1.min(sy as f64 + 1.0) - y0.max(sy as f64);
                let mut sx = x0.floor() as u32;
                while (sx as f64) < x1 && sx < sw {
                    let w = wy * (x1.min(sx as f64 + 1.0) - x0.max(sx as f64));
                    let i = ((sy * sw + sx) * 4) as usize;
                    let a = src[i + 3] as f64;
                    wsum += w;
                    asum += w * a;
                    for k in 0..3 {
                        csum[k] += w * a * src[i + k] as f64;
                    }
                    sx += 1;
                }
                sy += 1;
            }
            let o = ((dy * dw + dx) * 4) as usize;
            if wsum > 0.0 && asum > 0.0 {
                for k in 0..3 {
                    out[o + k] = (csum[k] / asum).round().clamp(0.0, 255.0) as u8;
                }
                out[o + 3] = (asum / wsum).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Icon for `path` at `size_px` × `size_px`. Cached in memory by
/// `icon_cache_key` and size, so most calls do no system work. On a cache
/// miss for exe/lnk/ico/url the file is read: call from a background thread.
/// Non-Windows: `None`.
pub fn icon_for(path: &Path, is_dir: bool, size_px: u32) -> Option<IconImage> {
    #[cfg(windows)]
    {
        win::icon_for(path, is_dir, size_px)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, is_dir, size_px);
        None
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HBITMAP, HDC,
    };
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
    use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::{
        SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE,
        SHIL_SMALL,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    type Cache = Mutex<HashMap<(String, u32), Option<IconImage>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();

    pub(super) fn icon_for(path: &Path, is_dir: bool, size_px: u32) -> Option<IconImage> {
        let size_px = size_px.clamp(8, 256);
        let (key, per_file) = icon_cache_key(&path.to_string_lossy(), is_dir);
        let cache = CACHE.get_or_init(Default::default);
        if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&(key.clone(), size_px)) {
            return hit.clone();
        }
        let img = load(path, &key, is_dir, per_file, size_px);
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert((key, size_px), img.clone());
        img
    }

    fn load(path: &Path, key: &str, is_dir: bool, per_file: bool, size_px: u32) -> Option<IconImage> {
        crate::util::ensure_com(false);
        // Index into the system image list. Generic icons come from a fake
        // name + attributes (no disk access); per-file icons read the file.
        let name: Vec<u16> = if per_file {
            crate::util::wide_shell(path)
        } else if is_dir {
            "folder".encode_utf16().chain(std::iter::once(0)).collect()
        } else {
            let fake = match key.strip_prefix('.') {
                Some(ext) => format!("plik.{ext}"),
                None => "plik".to_string(),
            };
            fake.encode_utf16().chain(std::iter::once(0)).collect()
        };
        let attrs: FILE_FLAGS_AND_ATTRIBUTES = if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
        let mut flags = SHGFI_SYSICONINDEX;
        if !per_file {
            flags |= SHGFI_USEFILEATTRIBUTES;
        }
        let mut info = SHFILEINFOW::default();
        let r = unsafe { SHGetFileInfoW(PCWSTR(name.as_ptr()), attrs, Some(&mut info as *mut SHFILEINFOW), std::mem::size_of::<SHFILEINFOW>() as u32, flags) };
        if r == 0 {
            return None;
        }
        let list = match size_px {
            0..=16 => SHIL_SMALL,
            17..=32 => SHIL_LARGE,
            33..=48 => SHIL_EXTRALARGE,
            _ => SHIL_JUMBO,
        };
        let il: IImageList = unsafe { SHGetImageList(list as i32) }.ok()?;
        let hicon = unsafe { il.GetIcon(info.iIcon, ILD_TRANSPARENT.0) }.ok()?;
        let img = hicon_to_bgra(hicon);
        unsafe {
            let _ = DestroyIcon(hicon);
        }
        let (w, h, px) = img?;
        if w == size_px && h == size_px {
            Some(IconImage { width: w, height: h, bgra: px })
        } else {
            Some(IconImage { width: size_px, height: size_px, bgra: resize_bgra(&px, w, h, size_px, size_px) })
        }
    }

    /// Owns a GDI bitmap returned by `GetIconInfo`.
    struct Bmp(HBITMAP);
    impl Drop for Bmp {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteObject(self.0.into());
                }
            }
        }
    }
    struct Dc(HDC);
    impl Drop for Dc {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }

    fn bitmap_size(b: HBITMAP) -> Option<(u32, u32)> {
        let mut bm = BITMAP::default();
        let n = unsafe { GetObjectW(b.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut _)) };
        (n != 0 && bm.bmWidth > 0 && bm.bmHeight > 0).then_some((bm.bmWidth as u32, bm.bmHeight as u32))
    }

    /// 32-bit top-down BGRA copy of a bitmap.
    fn dib_bits(dc: HDC, b: HBITMAP, w: u32, h: u32) -> Option<Vec<u8>> {
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = unsafe { GetDIBits(dc, b, 0, h, Some(buf.as_mut_ptr() as *mut _), &mut bmi, DIB_RGB_COLORS) };
        (lines == h as i32).then_some(buf)
    }

    fn hicon_to_bgra(hicon: HICON) -> Option<(u32, u32, Vec<u8>)> {
        let mut ii = ICONINFO::default();
        unsafe { GetIconInfo(hicon, &mut ii) }.ok()?;
        let color = Bmp(ii.hbmColor);
        let mask = Bmp(ii.hbmMask);
        if color.0.is_invalid() {
            return None; // monochrome icon: not worth supporting
        }
        let (w, h) = bitmap_size(color.0)?;
        let dc = Dc(unsafe { CreateCompatibleDC(None) });
        if dc.0.is_invalid() {
            return None;
        }
        let mut px = dib_bits(dc.0, color.0, w, h)?;
        if !mask.0.is_invalid() {
            if let Some(m) = dib_bits(dc.0, mask.0, w, h) {
                fix_alpha(&mut px, &m);
            }
        }
        Some((w, h, px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys() {
        assert_eq!(icon_cache_key(r"C:\a\Raport.PDF", false), (".pdf".to_string(), false));
        assert_eq!(icon_cache_key(r"C:\a\b.tar.gz", false), (".gz".to_string(), false));
        assert_eq!(icon_cache_key(r"C:\a\Makefile", false), ("<noext>".to_string(), false));
        assert_eq!(icon_cache_key(r"C:\a\.gitignore", false), (".gitignore".to_string(), false));
        assert_eq!(icon_cache_key(r"C:\a\folder.d", true), ("<dir>".to_string(), false));
        assert_eq!(icon_cache_key(r"C:\Gry\Gra.EXE", false), (r"c:\gry\gra.exe".to_string(), true));
        assert_eq!(icon_cache_key(r"C:\x\skrót.lnk", false), (r"c:\x\skrót.lnk".to_string(), true));
        assert!(icon_cache_key(r"C:\x\a.ico", false).1);
        assert!(icon_cache_key(r"C:\x\a.url", false).1);
        assert_eq!(icon_cache_key(r"D:\", true), (r"d:\".to_string(), true), "drive roots have their own icons");
        assert_eq!(icon_cache_key(r"d:", true), (r"d:\".to_string(), true));
    }

    #[test]
    fn fix_alpha_uses_mask_only_without_alpha() {
        // two pixels, no alpha; mask: first opaque (black), second transparent (white)
        let mut c = vec![10, 20, 30, 0, 40, 50, 60, 0];
        let m = vec![0, 0, 0, 0, 255, 255, 255, 0];
        fix_alpha(&mut c, &m);
        assert_eq!(c, vec![10, 20, 30, 255, 40, 50, 60, 0]);
        // real alpha present: untouched
        let mut c = vec![10, 20, 30, 128, 40, 50, 60, 0];
        fix_alpha(&mut c, &m);
        assert_eq!(c, vec![10, 20, 30, 128, 40, 50, 60, 0]);
    }

    #[test]
    fn resize_identity_and_halving() {
        let src: Vec<u8> = (0..16u8).flat_map(|i| [i, i, i, 255]).collect(); // 4x4
        assert_eq!(resize_bgra(&src, 4, 4, 4, 4), src);
        let half = resize_bgra(&src, 4, 4, 2, 2);
        assert_eq!(half.len(), 2 * 2 * 4);
        // top-left 2x2 block: values 0,1,4,5 → average 2.5 → rounds to 3 (or 2)
        assert!((2..=3).contains(&half[0]));
        assert_eq!(half[3], 255);
    }

    #[test]
    fn resize_ignores_colour_of_transparent_pixels() {
        // 2x1: opaque red-ish, fully transparent white → 1x1 keeps the colour, half alpha
        let src = vec![0, 0, 200, 255, 255, 255, 255, 0];
        let out = resize_bgra(&src, 2, 1, 1, 1);
        assert_eq!(&out[..3], &[0, 0, 200]);
        assert!((127..=128).contains(&out[3]));
    }

    #[test]
    fn resize_upscale_keeps_size_and_colour() {
        let src = vec![1, 2, 3, 255];
        let out = resize_bgra(&src, 1, 1, 3, 3);
        assert_eq!(out.len(), 36);
        assert!(out.chunks(4).all(|p| p == [1, 2, 3, 255]));
    }

    #[test]
    #[cfg(not(windows))]
    fn stubs_compile_and_return_unsupported() {
        assert!(icon_for(Path::new("/tmp/a.txt"), false, 16).is_none());
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "needs a real Windows machine"]
    fn smoke_icons() {
        for size in [16, 32, 48, 96] {
            let i = icon_for(Path::new(r"C:\nieistniejacy\plik.txt"), false, size).unwrap();
            assert_eq!((i.width, i.height, i.bgra.len()), (size, size, (size * size * 4) as usize));
            assert!(i.bgra.chunks(4).any(|p| p[3] > 0));
        }
        assert!(icon_for(&std::env::temp_dir(), true, 16).is_some());
    }
}
