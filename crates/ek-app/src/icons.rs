//! File icons: system icons loaded lazily in the background, simple shapes meanwhile.
use crate::theme::Tokens;
use ek_core::Entry;
use gpui::{AnyElement, App, Global, Pixels, RenderImage, div, img, prelude::*};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const ICON_PX: u32 = 32;

#[derive(Default)]
struct IconCache {
    ready: HashMap<String, Option<Arc<RenderImage>>>,
    pending: HashSet<String>,
}
impl Global for IconCache {}

/// Per-file icons for these, per-extension for everything else.
fn cache_key(e: &Entry) -> String {
    if e.is_dir() {
        if e.path.parent().is_none() { format!("drive:{}", e.path.display()) } else { "<dir>".into() }
    } else if matches!(&*e.ext, "exe" | "lnk" | "ico" | "url" | "msi" | "appref-ms") {
        format!("path:{}", e.path.display())
    } else {
        format!("ext:{}", e.ext)
    }
}

fn to_render_image(i: ek_shell::IconImage) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(i.width, i.height, i.bgra)?; // GPUI frames are BGRA
    Some(Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(buf)])))
}

fn request(key: String, e: &Entry, cx: &mut App) {
    let path = e.path.to_path_buf();
    let is_dir = e.is_dir();
    let task = cx.background_spawn(async move { ek_shell::icon_for(&path, is_dir, ICON_PX) });
    cx.spawn(async move |cx| {
        let icon = task.await.and_then(to_render_image);
        cx.update(|cx| {
            let c = cx.default_global::<IconCache>();
            c.pending.remove(&key);
            c.ready.insert(key, icon);
            cx.refresh_windows();
        });
    })
    .detach();
}

pub fn icon(e: &Entry, size: Pixels, t: &Tokens, cx: &mut App) -> AnyElement {
    let key = cache_key(e);
    let cache = cx.default_global::<IconCache>();
    match cache.ready.get(&key) {
        Some(Some(image)) => return img(image.clone()).size(size).flex_none().into_any_element(),
        Some(None) => {}
        None => {
            if cache.pending.insert(key.clone()) {
                request(key, e, cx);
            }
        }
    }
    fallback(e, size, t)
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
            .w(size * 0.8)
            .h(size)
            .rounded(size * 0.12)
            .border_1()
            .border_color(t.text_muted)
            .into_any_element()
    }
}
