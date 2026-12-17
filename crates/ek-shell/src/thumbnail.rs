//! Thumbnails of photos and videos for the icon views.
//!
//! Windows: the shell's own thumbnails (`IShellItemImageFactory::GetImage` with
//! `SIIGBF_THUMBNAILONLY`, so the Windows thumbnail cache and codecs/handlers are used —
//! photos, videos, PDFs with a handler), falling back to `SIIGBF_RESIZETOFIT`.
//! Elsewhere: common image formats decoded with the `image` crate; `None` for the rest.
use crate::icons::IconImage;
use std::path::Path;

/// Extensions worth asking for a thumbnail (images and videos).
pub fn has_thumbnail(ext: &str) -> bool {
    const IMAGES: [&str; 14] = ["jpg", "jpeg", "jfif", "png", "gif", "bmp", "webp", "tif", "tiff", "heic", "heif", "avif", "ico", "jxl"];
    const VIDEOS: [&str; 14] = ["mp4", "m4v", "mkv", "mov", "avi", "wmv", "webm", "mpg", "mpeg", "3gp", "flv", "ts", "m2ts", "mts"];
    let e = ext.to_ascii_lowercase();
    IMAGES.contains(&e.as_str()) || VIDEOS.contains(&e.as_str())
}

/// Thumbnail of `path` that fits in `size_px` × `size_px`, aspect ratio kept
/// (BGRA, straight alpha). Reads the file: call from a worker thread —
/// on Windows preferably via `run_on_image_thread` (STA).
pub fn thumbnail_for(path: &Path, size_px: u32) -> Option<IconImage> {
    let size_px = size_px.clamp(16, 1024);
    #[cfg(windows)]
    {
        win::thumbnail(path, size_px)
    }
    #[cfg(not(windows))]
    {
        decode(path, size_px)
    }
}

#[cfg(not(windows))]
fn decode(path: &Path, size_px: u32) -> Option<IconImage> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "jfif" | "gif" | "bmp" | "webp") {
        return None;
    }
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let small = if img.width() > size_px || img.height() > size_px { img.thumbnail(size_px, size_px) } else { img };
    let mut buf = small.to_rgba8();
    for p in buf.chunks_exact_mut(4) {
        p.swap(0, 2); // RGBA → BGRA
    }
    let (width, height) = buf.dimensions();
    Some(IconImage { width, height, bgra: buf.into_raw() })
}

/// Size that fits (w, h) into a `max` square, keeping the aspect ratio; never upscales.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fit_size(w: u32, h: u32, max: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (0, 0);
    }
    if w <= max && h <= max {
        return (w, h);
    }
    if w >= h {
        (max, ((h as u64 * max as u64 + w as u64 / 2) / w as u64).max(1) as u32)
    } else {
        (((w as u64 * max as u64 + h as u64 / 2) / h as u64).max(1) as u32, max)
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::icons::{normalize_alpha, resize_bgra, win as iw};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY};

    pub(super) fn thumbnail(path: &Path, size_px: u32) -> Option<IconImage> {
        crate::util::ensure_com(true);
        let w = crate::util::wide_shell(path);
        let f: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }.ok()?;
        let size = SIZE { cx: size_px as i32, cy: size_px as i32 };
        let hbm = unsafe { f.GetImage(size, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK) }
            .or_else(|_| unsafe { f.GetImage(size, SIIGBF_RESIZETOFIT) })
            .ok()?;
        let (bw, bh, mut px) = iw::hbitmap_to_bgra(hbm)?;
        normalize_alpha(&mut px);
        let (dw, dh) = fit_size(bw, bh, size_px);
        let px = if (dw, dh) == (bw, bh) { px } else { resize_bgra(&px, bw, bh, dw, dh) };
        Some(IconImage { width: dw, height: dh, bgra: px })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_extensions() {
        assert!(has_thumbnail("jpg") && has_thumbnail("PNG") && has_thumbnail("mp4") && has_thumbnail("mkv"));
        assert!(!has_thumbnail("txt") && !has_thumbnail("exe") && !has_thumbnail(""));
    }

    #[test]
    fn fit_keeps_aspect_and_never_upscales() {
        assert_eq!(fit_size(1920, 1080, 256), (256, 144));
        assert_eq!(fit_size(1080, 1920, 256), (144, 256));
        assert_eq!(fit_size(100, 50, 256), (100, 50));
        assert_eq!(fit_size(5000, 1, 256), (256, 1));
        assert_eq!(fit_size(0, 10, 256), (0, 0));
    }

    #[test]
    #[cfg(not(windows))]
    fn decodes_png_downscaled_as_bgra() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        let img = image::RgbaImage::from_pixel(400, 200, image::Rgba([10, 20, 30, 255]));
        img.save(&p).unwrap();
        let t = thumbnail_for(&p, 100).unwrap();
        assert_eq!((t.width, t.height), (100, 50));
        assert_eq!(&t.bgra[..4], &[30, 20, 10, 255]);
        assert!(thumbnail_for(&dir.path().join("missing.png"), 100).is_none());
        std::fs::write(dir.path().join("v.mp4"), b"not a video").unwrap();
        assert!(thumbnail_for(&dir.path().join("v.mp4"), 100).is_none());
    }
}
