//! Rubber-band ("marquee") selection: drag a rectangle over empty space to
//! select every item it touches, like Windows Explorer.
//!
//! Coordinates are window pixels. The press point is stored in *content*
//! space (window y + scroll offset), so the rectangle stays attached to the
//! content when the list scrolls during the drag.

use indexmap::IndexSet;
use std::path::Path;
use std::sync::Arc;

/// Pixels the pointer must travel before a press becomes a marquee.
pub const DRAG_THRESHOLD: f32 = 4.0;

/// Axis-aligned rectangle, normalised so `x0 <= x1` and `y0 <= y1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    /// Rectangle spanning two corner points, in any order.
    pub fn span(a: (f32, f32), b: (f32, f32)) -> Rect {
        Rect { x0: a.0.min(b.0), y0: a.1.min(b.1), x1: a.0.max(b.0), y1: a.1.max(b.1) }
    }
    /// Rectangle from origin and size.
    pub fn from_origin_size(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::span((x, y), (x + w, y + h))
    }
    /// True when the two rectangles overlap (touching edges do not count).
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
}

/// One drag in progress.
#[derive(Debug, Clone)]
pub struct Marquee {
    anchor_x: f32,
    anchor_content_y: f32,
    /// Selection when the drag started (empty unless Ctrl was held).
    base: IndexSet<Arc<Path>>,
    /// Ctrl-drag flips items against `base`; plain drag adds to it.
    toggle: bool,
    hits: IndexSet<Arc<Path>>,
    started: bool,
    on_item: bool,
}

impl Marquee {
    pub fn new(press: (f32, f32), scroll_y: f32, base: Vec<Arc<Path>>, toggle: bool) -> Marquee {
        Marquee {
            anchor_x: press.0,
            anchor_content_y: press.1 + scroll_y,
            base: base.into_iter().collect(),
            toggle,
            hits: IndexSet::new(),
            started: false,
            on_item: false,
        }
    }

    /// Current rectangle in window coordinates for pointer `cursor` and the
    /// list's current scroll offset (pixels scrolled down from the top).
    pub fn rect(&self, cursor: (f32, f32), scroll_y: f32) -> Rect {
        Rect::span((self.anchor_x, self.anchor_content_y - scroll_y), cursor)
    }

    /// Becomes true (and stays true) once the pointer travelled past
    /// [`DRAG_THRESHOLD`]; before that the press is a plain click.
    pub fn track(&mut self, cursor: (f32, f32), scroll_y: f32) -> bool {
        if !self.started {
            let r = self.rect(cursor, scroll_y);
            self.started = (r.x1 - r.x0) + (r.y1 - r.y0) >= DRAG_THRESHOLD;
        }
        self.started
    }

    pub fn started(&self) -> bool {
        self.started
    }

    /// The press landed on an item (its own click handler selects it).
    pub fn set_on_item(&mut self, on_item: bool) {
        self.on_item = on_item;
    }

    /// What releasing the button does when the pointer never moved far enough
    /// to draw a rectangle: a plain click on empty space clears the selection.
    pub fn release_clears(&self) -> bool {
        !self.started && !self.on_item && self.base.is_empty()
    }

    /// Re-test the items currently on screen against `rect`. Items that are
    /// not on screen keep their previous hit state, so scrolling them away
    /// mid-drag does not drop them.
    pub fn update<'a>(&mut self, rect: &Rect, on_screen: impl IntoIterator<Item = (&'a Arc<Path>, Rect)>) -> bool {
        let mut changed = false;
        for (path, bounds) in on_screen {
            changed |= if rect.intersects(&bounds) { self.hits.insert(path.clone()) } else { self.hits.shift_remove(path) };
        }
        changed
    }

    /// The selection the drag currently produces, in a stable order.
    pub fn selection(&self) -> Vec<Arc<Path>> {
        let kept = self.base.iter().filter(|p| !(self.toggle && self.hits.contains(*p)));
        let added = self.hits.iter().filter(|p| !self.base.contains(*p));
        kept.chain(added).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Arc<Path> {
        Arc::from(Path::new(s))
    }

    #[test]
    fn span_normalises_corners() {
        let r = Rect::span((10.0, 50.0), (2.0, 5.0));
        assert_eq!(r, Rect { x0: 2.0, y0: 5.0, x1: 10.0, y1: 50.0 });
    }

    #[test]
    fn intersection_excludes_touching_edges() {
        let a = Rect::from_origin_size(0.0, 0.0, 10.0, 10.0);
        assert!(a.intersects(&Rect::from_origin_size(5.0, 5.0, 10.0, 10.0)));
        assert!(!a.intersects(&Rect::from_origin_size(10.0, 0.0, 5.0, 5.0)));
        assert!(!a.intersects(&Rect::from_origin_size(0.0, 20.0, 5.0, 5.0)));
        // A thin rectangle inside counts.
        assert!(a.intersects(&Rect::from_origin_size(3.0, 3.0, 1.0, 1.0)));
    }

    #[test]
    fn release_without_drag_clears_only_for_plain_clicks_on_empty_space() {
        let empty = Marquee::new((0.0, 0.0), 0.0, vec![], false);
        assert!(empty.release_clears());
        let mut on_item = Marquee::new((0.0, 0.0), 0.0, vec![], false);
        on_item.set_on_item(true);
        assert!(!on_item.release_clears(), "the item's click selects it; clearing would race it");
        let ctrl = Marquee::new((0.0, 0.0), 0.0, vec![p("/a")], true);
        assert!(!ctrl.release_clears(), "ctrl keeps the selection");
        let mut dragged = Marquee::new((0.0, 0.0), 0.0, vec![], false);
        dragged.track((50.0, 50.0), 0.0);
        assert!(!dragged.release_clears(), "a drag already set the selection");
    }

    #[test]
    fn small_moves_are_still_a_click() {
        let mut m = Marquee::new((100.0, 100.0), 0.0, vec![], false);
        assert!(!m.track((102.0, 101.0), 0.0));
        assert!(m.track((110.0, 100.0), 0.0));
        assert!(m.track((100.0, 100.0), 0.0), "once started it stays started");
    }

    #[test]
    fn scrolling_keeps_the_press_point_on_the_content() {
        let m = Marquee::new((50.0, 200.0), 0.0, vec![], false);
        // List scrolled down 120px: the press point moved up on screen.
        let r = m.rect((80.0, 300.0), 120.0);
        assert_eq!(r, Rect { x0: 50.0, y0: 80.0, x1: 80.0, y1: 300.0 });
        // Scrolling the other way past the cursor flips the rectangle.
        let r = Marquee::new((50.0, 200.0), 300.0, vec![], false).rect((80.0, 150.0), 0.0);
        assert_eq!(r, Rect { x0: 50.0, y0: 150.0, x1: 80.0, y1: 500.0 });
    }

    #[test]
    fn plain_drag_selects_what_the_rectangle_touches() {
        let (a, b, c) = (p("/a"), p("/b"), p("/c"));
        let mut m = Marquee::new((0.0, 0.0), 0.0, vec![], false);
        let items = [
            (&a, Rect::from_origin_size(0.0, 0.0, 100.0, 20.0)),
            (&b, Rect::from_origin_size(0.0, 20.0, 100.0, 20.0)),
            (&c, Rect::from_origin_size(0.0, 40.0, 100.0, 20.0)),
        ];
        assert!(m.update(&Rect::span((5.0, 5.0), (50.0, 30.0)), items));
        assert_eq!(m.selection(), vec![a.clone(), b.clone()]);
        // Shrinking the rectangle drops items that are still on screen.
        assert!(m.update(&Rect::span((5.0, 5.0), (50.0, 10.0)), items));
        assert_eq!(m.selection(), vec![a.clone()]);
        // No change reports false.
        assert!(!m.update(&Rect::span((5.0, 5.0), (50.0, 10.0)), items));
    }

    #[test]
    fn items_scrolled_off_screen_keep_their_state() {
        let (a, b) = (p("/a"), p("/b"));
        let mut m = Marquee::new((0.0, 0.0), 0.0, vec![], false);
        m.update(&Rect::span((0.0, 0.0), (10.0, 50.0)), [(&a, Rect::from_origin_size(0.0, 0.0, 10.0, 10.0))]);
        // `a` is no longer rendered; only `b` is tested.
        m.update(&Rect::span((0.0, 0.0), (10.0, 50.0)), [(&b, Rect::from_origin_size(0.0, 20.0, 10.0, 10.0))]);
        assert_eq!(m.selection(), vec![a, b]);
    }

    #[test]
    fn plain_drag_adds_to_base_and_ctrl_drag_toggles_it() {
        let (a, b) = (p("/a"), p("/b"));
        let items = [(&a, Rect::from_origin_size(0.0, 0.0, 10.0, 10.0)), (&b, Rect::from_origin_size(0.0, 20.0, 10.0, 10.0))];
        let all = Rect::span((0.0, 0.0), (10.0, 40.0));

        let mut add = Marquee::new((0.0, 0.0), 0.0, vec![a.clone()], false);
        add.update(&all, items);
        assert_eq!(add.selection(), vec![a.clone(), b.clone()]);

        let mut flip = Marquee::new((0.0, 0.0), 0.0, vec![a.clone()], true);
        flip.update(&all, items);
        assert_eq!(flip.selection(), vec![b.clone()], "ctrl-drag over a selected item deselects it");
        flip.update(&Rect::span((0.0, 14.0), (1.0, 16.0)), items);
        assert_eq!(flip.selection(), vec![a.clone()], "leaving the item restores it");
    }
}
