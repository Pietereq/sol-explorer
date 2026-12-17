//! File and folder icons from the system image list, as BGRA pixels.
use std::path::Path;

/// Icon or thumbnail bitmap (icons are square): `width * height * 4` bytes, rows top to bottom,
/// pixels B, G, R, A with straight (not premultiplied) alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Extensions whose icon lives in the file itself (or in what it points to): cached per path.
/// `url`/`website`: site favicons; `lnk`/`appref-ms`: the target's icon (also Store/MSIX apps).
const PER_FILE: [&str; 12] = ["exe", "lnk", "ico", "url", "msc", "appref-ms", "website", "cur", "ani", "scr", "cpl", "msi"];

/// True when files with extension `ext` (lowercase, no dot) each have their own icon, so
/// icons must be cached per path rather than per extension.
pub fn icon_is_per_file(ext: &str) -> bool {
    PER_FILE.contains(&ext)
}

/// Cache key: `<dir>` for folders, `.ext` (lowercase) for ordinary files,
/// `<noext>` for files without extension, and the full lowercase path for
/// per-file icons (`icon_is_per_file`) and drive roots. The second field is true when the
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

/// Shell bitmaps come either without alpha (all zero: opaque photo thumbnails) or with
/// premultiplied alpha (icons). Turns both into straight alpha in place. Pixels whose
/// colour exceeds their alpha cannot be premultiplied, so such images are left as they are.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn normalize_alpha(px: &mut [u8]) {
    if px.chunks_exact(4).all(|p| p[3] == 0) {
        for p in px.chunks_exact_mut(4) {
            p[3] = 255;
        }
        return;
    }
    if !px.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]) {
        return;
    }
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// `src` (w × h) scaled to fit a `size` square, aspect kept, centred on transparency.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fit_square(src: &[u8], w: u32, h: u32, size: u32) -> Vec<u8> {
    if w == h {
        return resize_bgra(src, w, h, size, size);
    }
    let (dw, dh) = if w > h { (size, (h as u64 * size as u64 / w.max(1) as u64).max(1) as u32) } else { ((w as u64 * size as u64 / h.max(1) as u64).max(1) as u32, size) };
    let scaled = resize_bgra(src, w, h, dw, dh);
    let mut out = vec![0u8; (size * size * 4) as usize];
    let (ox, oy) = ((size - dw) / 2, (size - dh) / 2);
    for y in 0..dh {
        let s = (y * dw * 4) as usize;
        let d = (((y + oy) * size + ox) * 4) as usize;
        out[d..d + (dw * 4) as usize].copy_from_slice(&scaled[s..s + (dw * 4) as usize]);
    }
    out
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
/// miss for per-file icons the file is read: call from a worker thread,
/// on Windows preferably `run_on_image_thread` (COM STA, which some icon handlers need).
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
pub(crate) mod win {
    use super::*;
    use ek_core::Lru;
    use std::sync::{Mutex, OnceLock};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HBITMAP, HDC,
    };
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
    use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
        SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE,
        SHIL_SMALL,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    /// Bounded: per-path keys (every exe/lnk seen) would otherwise grow without limit.
    type Cache = Mutex<Lru<(String, u32), Option<IconImage>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    const CACHE_ENTRIES: usize = 2048;

    pub(super) fn icon_for(path: &Path, is_dir: bool, size_px: u32) -> Option<IconImage> {
        let size_px = size_px.clamp(8, 256);
        let (key, per_file) = icon_cache_key(&path.to_string_lossy(), is_dir);
        let cache = CACHE.get_or_init(|| Mutex::new(Lru::new(CACHE_ENTRIES)));
        if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&(key.clone(), size_px)) {
            return hit.clone();
        }
        let img = load(path, &key, is_dir, per_file, size_px);
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert((key, size_px), img.clone(), 1);
        img
    }

    /// The shell's own picture of an item, as Explorer shows it: resolves `.lnk` targets
    /// (also Store/MSIX apps), `.url` favicons, drive icons and overlays.
    fn factory_icon(path: &Path, size_px: u32) -> Option<IconImage> {
        let w = crate::util::wide_shell(path);
        let f: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }.ok()?;
        let size = SIZE { cx: size_px as i32, cy: size_px as i32 };
        let hbm = unsafe { f.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()?;
        let (bw, bh, mut px) = hbitmap_to_bgra(hbm)?;
        if px.chunks_exact(4).all(|p| p[3] == 0 && p[0] == 0 && p[1] == 0 && p[2] == 0) {
            return None; // blank: let SHGetFileInfo try
        }
        normalize_alpha(&mut px);
        Some(IconImage { width: size_px, height: size_px, bgra: fit_square(&px, bw, bh, size_px) })
    }

    /// Top-down BGRA copy of a bitmap handed over by the shell; the bitmap is deleted.
    pub(crate) fn hbitmap_to_bgra(hbm: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
        let bmp = Bmp(hbm);
        let (w, h) = bitmap_size(bmp.0)?;
        let dc = Dc(unsafe { CreateCompatibleDC(None) });
        if dc.0.is_invalid() {
            return None;
        }
        let px = dib_bits(dc.0, bmp.0, w, h)?;
        Some((w, h, px))
    }

    fn load(path: &Path, key: &str, is_dir: bool, per_file: bool, size_px: u32) -> Option<IconImage> {
        // STA when this is a fresh worker thread (the image pool already is one).
        crate::util::ensure_com(true);
        if per_file {
            if let Some(i) = factory_icon(path, size_px) {
                return Some(i);
            }
        }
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
        for ext in ["url", "lnk", "exe", "ico", "msc", "appref-ms", "website"] {
            assert!(icon_is_per_file(ext), "{ext}");
            assert!(icon_cache_key(&format!(r"C:\x\a.{ext}"), false).1, "{ext}");
        }
        assert!(!icon_is_per_file("txt") && !icon_is_per_file("png"));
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
    fn normalize_alpha_opaque_and_premultiplied() {
        // no alpha at all: photo thumbnail → opaque
        let mut a = vec![10, 20, 30, 0, 40, 50, 60, 0];
        normalize_alpha(&mut a);
        assert_eq!(a, vec![10, 20, 30, 255, 40, 50, 60, 255]);
        // premultiplied half-transparent white → straight white
        let mut b = vec![128, 128, 128, 128, 0, 0, 0, 0, 1, 2, 3, 255];
        normalize_alpha(&mut b);
        assert_eq!(b, vec![255, 255, 255, 128, 0, 0, 0, 0, 1, 2, 3, 255]);
        // colour above alpha: already straight, untouched
        let mut c = vec![200, 10, 10, 100];
        normalize_alpha(&mut c);
        assert_eq!(c, vec![200, 10, 10, 100]);
    }

    #[test]
    fn fit_square_pads_wide_images() {
        let src: Vec<u8> = [9u8, 9, 9, 255].repeat(4 * 2); // 4x2
        let out = fit_square(&src, 4, 2, 4);
        assert_eq!(out.len(), 4 * 4 * 4);
        let alpha: Vec<u8> = out.chunks(4).map(|p| p[3]).collect();
        // rows 0 and 3 transparent, rows 1–2 opaque
        assert_eq!(&alpha[0..4], &[0; 4]);
        assert_eq!(&alpha[4..12], &[255; 8]);
        assert_eq!(&alpha[12..16], &[0; 4]);
        assert_eq!(fit_square(&[1, 2, 3, 255], 1, 1, 2).len(), 16);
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
