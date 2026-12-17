//! Smooth transitions (menus, dialogs, panels, page and folder changes), all behind
//! `Layout::animations` (`Tokens::animations`): when it is off every helper returns the
//! element untouched, so nothing animates and nothing schedules extra frames.
//!
//! GPUI has no transforms for divs, so "scale-in" is approximated by a short slide plus fade,
//! and hover colors switch instantly (GPUI's `hover` styles have no transitions).
use crate::theme::Tokens;
use gpui::{Animation, AnimationExt, AnyElement, ElementId, IntoElement};
use std::hash::{Hash, Hasher};
use std::time::Duration;

/// Context menu fade + drop-in.
pub const MENU: Duration = Duration::from_millis(120);
/// Confirmation dialog.
pub const DIALOG: Duration = Duration::from_millis(160);
/// Settings page / section change.
pub const PAGE: Duration = Duration::from_millis(180);
/// Jobs panel slide-in from the bottom.
pub const PANEL: Duration = Duration::from_millis(200);
/// Warning toast slide-down.
pub const TOAST: Duration = Duration::from_millis(180);
/// File list fade on folder / tab change.
pub const CONTENT: Duration = Duration::from_millis(100);
/// Selected row highlight fade-in.
pub const SELECTION: Duration = Duration::from_millis(90);

/// Fast start, gentle stop.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Distance still to travel at progress `d` (0..1) of a slide that starts `dist` px away.
pub fn remaining(d: f32, dist: f32) -> f32 {
    dist * (1.0 - d.clamp(0.0, 1.0))
}

/// Opacity of a fade that starts at `from` (so content is never fully invisible on frame 1).
pub fn fade(d: f32, from: f32) -> f32 {
    from + (1.0 - from) * d.clamp(0.0, 1.0)
}

/// Stable 64-bit key for an animation id (a path, a position…): a new key restarts the animation.
pub fn key(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Id for an animation named `name`, restarted whenever `k` changes.
pub fn id(name: &'static str, k: u64) -> ElementId {
    ElementId::NamedInteger(name.into(), k)
}

/// Runs `f(el, progress)` once over `dur` with ease-out, or returns `el` as is when animations
/// are off. `f` at progress 1.0 must leave the element looking like the plain one.
pub fn enter<E: IntoElement + 'static>(
    el: E,
    id: ElementId,
    t: &Tokens,
    dur: Duration,
    f: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if !t.animations {
        return el.into_any_element();
    }
    el.with_animation(id, Animation::new(dur).with_easing(ease_out_cubic), f).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_hits_the_ends_and_decelerates() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
        assert_eq!(ease_out_cubic(-1.0), 0.0);
        // ease-out: more than halfway after half the time
        assert!(ease_out_cubic(0.5) > 0.8);
        let mut prev = 0.0;
        for i in 1..=10 {
            let v = ease_out_cubic(i as f32 / 10.0);
            assert!(v > prev);
            prev = v;
        }
    }

    #[test]
    fn slide_and_fade_end_at_rest() {
        assert_eq!(remaining(0.0, 8.0), 8.0);
        assert_eq!(remaining(1.0, 8.0), 0.0);
        assert_eq!(remaining(0.5, -10.0), -5.0);
        assert_eq!(fade(0.0, 0.3), 0.3);
        assert_eq!(fade(1.0, 0.3), 1.0);
        assert!((fade(0.5, 0.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn keys_change_with_their_input() {
        assert_eq!(key(("a", 1)), key(("a", 1)));
        assert_ne!(key(("a", 1)), key(("a", 2)));
        assert_ne!(id("menu", 1), id("menu", 2));
    }

    #[test]
    fn durations_stay_snappy() {
        for d in [MENU, DIALOG, PAGE, PANEL, TOAST, CONTENT, SELECTION] {
            assert!(d <= Duration::from_millis(220), "{d:?}");
        }
        assert!(SELECTION <= CONTENT && CONTENT <= MENU);
    }
}
