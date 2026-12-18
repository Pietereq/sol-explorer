//! File icons and thumbnails: loaded lazily on the shell's image threads (COM STA on
//! Windows), kept in bounded LRU caches; simple shapes / the type icon meanwhile.
use crate::theme::Tokens;
use ek_core::{Entry, Lru};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AnyElement, App, Global, ObjectFit, Pixels, RenderImage, div, img, prelude::*, px};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

/// Icon cache entries (per-extension keys are few; per-path keys grow with exe/lnk files seen).
const ICON_ENTRIES: usize = 1500;
/// Thumbnail cache budget in bytes of pixels.
const THUMB_BYTES: usize = 64 << 20;

type IconKey = (String, u32);
/// Path, modification time, size bucket: a changed file gets a fresh thumbnail.
type ThumbKey = (Arc<Path>, Option<SystemTime>, u32);

#[derive(Clone)]
pub struct Thumb {
    pub image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
}

enum Msg {
    Icon(IconKey, Option<ek_shell::IconImage>),
    Thumb(ThumbKey, Option<ek_shell::IconImage>),
    /// Dropped from the worker queue before it ran: may be asked for again.
    IconDropped(IconKey),
    ThumbDropped(ThumbKey),
}

struct Cache {
    icons: Lru<IconKey, Option<Arc<RenderImage>>>,
    thumbs: Lru<ThumbKey, Option<Thumb>>,
    pending_icons: HashSet<IconKey>,
    pending_thumbs: HashSet<ThumbKey>,
    tx: UnboundedSender<Msg>,
}
impl Global for Cache {}

/// Per-file icons for these (same rule as the shell side), per-extension for everything else.
pub(crate) fn cache_key(path: &Path, is_dir: bool, ext: &str) -> String {
    if is_dir {
        if path.parent().is_none() { format!("drive:{}", path.display()) } else { "<dir>".into() }
    } else if ek_shell::icon_is_per_file(ext) {
        format!("path:{}", path.display())
    } else {
        format!("ext:{ext}")
    }
}

/// Bitmap size to ask for so an icon drawn `size` logical pixels big stays sharp on high-DPI
/// screens (the shell has 16/32/48/256 px images).
pub(crate) fn icon_bucket(size_px: f32) -> u32 {
    let want = size_px * 1.5;
    [16u32, 32, 48, 96, 256].into_iter().find(|&b| b as f32 >= want).unwrap_or(256)
}

/// Thumbnail bitmap size for a box `box_px` logical pixels big at `scale`.
pub(crate) fn thumb_bucket(box_px: f32, scale: f32) -> u32 {
    let want = box_px * scale.max(1.0);
    [96u32, 128, 192, 256, 384, 512, 768, 1024].into_iter().find(|&b| b as f32 >= want).unwrap_or(1024)
}

fn to_render_image(i: ek_shell::IconImage) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(i.width, i.height, i.bgra)?; // GPUI frames are BGRA
    Some(Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(buf)])))
}

fn cache(cx: &mut App) -> &mut Cache {
    if !cx.has_global::<Cache>() {
        let (tx, mut rx) = unbounded::<Msg>();
        cx.set_global(Cache {
            icons: Lru::new(ICON_ENTRIES),
            thumbs: Lru::new(THUMB_BYTES),
            pending_icons: HashSet::new(),
            pending_thumbs: HashSet::new(),
            tx,
        });
        cx.spawn(async move |cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(m) = rx.try_recv() {
                    batch.push(m);
                }
                cx.update(|cx| {
                    let mut evicted = Vec::new();
                    let c = cx.global_mut::<Cache>();
                    for m in batch {
                        match m {
                            Msg::Icon(k, i) => {
                                c.pending_icons.remove(&k);
                                let old = c.icons.insert(k, i.and_then(to_render_image), 1);
                                evicted.extend(old.into_iter().flatten());
                            }
                            Msg::Thumb(k, i) => {
                                c.pending_thumbs.remove(&k);
                                let t = i.and_then(|i| {
                                    let (width, height) = (i.width, i.height);
                                    to_render_image(i).map(|image| Thumb { image, width, height })
                                });
                                let weight = t.as_ref().map_or(4096, |t| (t.width * t.height * 4) as usize);
                                let old = c.thumbs.insert(k, t, weight);
                                evicted.extend(old.into_iter().flatten().map(|t| t.image));
                            }
                            Msg::IconDropped(k) => {
                                c.pending_icons.remove(&k);
                            }
                            Msg::ThumbDropped(k) => {
                                c.pending_thumbs.remove(&k);
                            }
                        }
                    }
                    // Evicted images must leave the GPU atlas too, or memory only grows.
                    for image in evicted {
                        cx.drop_image(image, None);
                    }
                    cx.refresh_windows();
                });
            }
        })
        .detach();
    }
    cx.global_mut::<Cache>()
}

fn request_icon(key: IconKey, e: &Entry, cx: &mut App) {
    let c = cache(cx);
    if !c.pending_icons.insert(key.clone()) {
        return;
    }
    let tx = c.tx.clone();
    let path = e.path.to_path_buf();
    let is_dir = e.is_dir();
    ek_shell::run_on_image_thread(move |run| {
        let msg = if run { Msg::Icon(key.clone(), ek_shell::icon_for(&path, is_dir, key.1)) } else { Msg::IconDropped(key) };
        let _ = tx.unbounded_send(msg);
    });
}

/// The system icon of `e` drawn `size` big (a simple shape until it is loaded).
pub fn icon(e: &Entry, size: Pixels, t: &Tokens, cx: &mut App) -> AnyElement {
    let key = (cache_key(&e.path, e.is_dir(), &e.ext), icon_bucket(f32::from(size)));
    match cache(cx).icons.get(&key) {
        Some(Some(image)) => return img(image.clone()).size(size).flex_none().into_any_element(),
        Some(None) => {}
        None => request_icon(key, e, cx),
    }
    fallback(e, size, t)
}

/// Thumbnail of a photo/video for a `box_px` box, if the file type has one and it is
/// loaded; starts loading it otherwise (then `None`: show the type icon meanwhile).
pub fn thumbnail(e: &Entry, box_px: f32, scale: f32, cx: &mut App) -> Option<Thumb> {
    if e.is_dir() || !ek_shell::has_thumbnail(&e.ext) {
        return None;
    }
    let key: ThumbKey = (e.path.clone(), e.modified, thumb_bucket(box_px, scale));
    let c = cache(cx);
    if let Some(hit) = c.thumbs.get(&key) {
        return hit.clone();
    }
    if c.pending_thumbs.insert(key.clone()) {
        let tx = c.tx.clone();
        ek_shell::run_on_image_thread(move |run| {
            let msg = if run {
                let t = ek_shell::thumbnail_for(&key.0, key.2);
                Msg::Thumb(key, t)
            } else {
                Msg::ThumbDropped(key)
            };
            let _ = tx.unbounded_send(msg);
        });
    }
    None
}

/// Display size of a thumbnail fitted into a `box_px` square (aspect kept). Small pictures
/// are not blown up past their own pixel size at `scale`.
pub fn fit(t: &Thumb, box_px: f32, scale: f32) -> (f32, f32) {
    let (w, h) = (t.width.max(1) as f32, t.height.max(1) as f32);
    let k = (box_px / w.max(h)).min(1.0 / scale.max(0.5));
    (w * k, h * k)
}

/// A thumbnail element: rounded, with a subtle border.
pub fn thumbnail_element(th: &Thumb, box_px: f32, scale: f32, t: &Tokens) -> AnyElement {
    let (w, h) = fit(th, box_px, scale);
    img(th.image.clone())
        .w(px(w))
        .h(px(h))
        .object_fit(ObjectFit::Fill)
        .rounded(t.radius.min(px(6.)))
        .border_1()
        .border_color(t.border)
        .flex_none()
        .into_any_element()
}

fn fallback(e: &Entry, size: Pixels, t: &Tokens) -> AnyElement {
    if e.is_dir() {
        div()
            .flex_none()
            .size(size)
            .flex()
            .items_end()
            .child(div().w_full().h(size * 0.78).rounded(size * 0.15).bg(t.accent).opacity(0.85))
            .into_any_element()
    } else {
        div()
            .flex_none()
            .size(size)
            .flex()
            .justify_center()
            .child(div().w(size * 0.78).h_full().rounded(size * 0.12).border_1().border_color(t.text_muted))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_shell_rules() {
        let p = Path::new("/x/Claude.lnk");
        assert_eq!(cache_key(p, false, "lnk"), "path:/x/Claude.lnk");
        for ext in ["url", "lnk", "exe", "ico", "msc", "appref-ms", "website"] {
            assert!(cache_key(Path::new("/x/a"), false, ext).starts_with("path:"), "{ext}");
        }
        assert_eq!(cache_key(Path::new("/x/a.txt"), false, "txt"), "ext:txt");
        assert_eq!(cache_key(Path::new("/x/d"), true, ""), "<dir>");
        assert!(cache_key(Path::new("/"), true, "").starts_with("drive:"));
    }

    #[test]
    fn buckets() {
        assert_eq!(icon_bucket(16.0), 32);
        assert_eq!(icon_bucket(10.0), 16);
        assert_eq!(icon_bucket(48.0), 96);
        assert_eq!(icon_bucket(184.0), 256);
        assert_eq!(thumb_bucket(64.0, 1.0), 96);
        assert_eq!(thumb_bucket(184.0, 2.0), 384);
        assert_eq!(thumb_bucket(600.0, 1.0), 768, "quick look gets big previews");
        assert_eq!(thumb_bucket(1000.0, 2.0), 1024);
    }

    #[test]
    fn fit_keeps_aspect() {
        let image = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(image::RgbaImage::new(1, 1))]));
        let th = Thumb { image, width: 200, height: 100 };
        assert_eq!(fit(&th, 100.0, 1.0), (100.0, 50.0));
        let th = Thumb { width: 50, height: 100, ..th };
        assert_eq!(fit(&th, 100.0, 1.0), (50.0, 100.0));
        // a 50x100 picture at 2x scale is 25x50 logical: not enlarged
        assert_eq!(fit(&th, 100.0, 2.0), (25.0, 50.0));
    }
}
