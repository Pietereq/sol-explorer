//! Two panes side by side (Commander style). Each pane shows a tab; the active tab is
//! the focused pane, so everything that works on "the active tab" works in either pane.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DualPanes {
    pub left: u64,
    pub right: u64,
    /// The left pane has focus.
    pub focus_left: bool,
}

impl DualPanes {
    pub fn new(left: u64, right: u64) -> Self {
        DualPanes { left, right, focus_left: true }
    }

    /// The tab in the pane without focus, given the active tab.
    pub fn other(&self, active: u64) -> u64 {
        if active == self.left { self.right } else { self.left }
    }

    /// Another tab was activated (pane click, sidebar, Ctrl+Tab): a pane tab gets focus;
    /// any other tab replaces the tab in the focused pane.
    pub fn on_activate(&mut self, active: u64) {
        if active == self.left {
            self.focus_left = true;
        } else if active == self.right {
            self.focus_left = false;
        } else if self.focus_left {
            self.left = active;
        } else {
            self.right = active;
        }
    }

    /// A tab was closed: `false` when that ends the split view.
    pub fn keep_after_close(&self, closed: u64) -> bool {
        closed != self.left && closed != self.right
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_follows_the_active_tab() {
        let mut d = DualPanes::new(1, 2);
        assert_eq!(d.other(1), 2);
        d.on_activate(2);
        assert!(!d.focus_left);
        assert_eq!(d.other(2), 1);
        assert_eq!((d.left, d.right), (1, 2), "panes don't swap places");
    }

    #[test]
    fn another_tab_goes_into_the_focused_pane() {
        let mut d = DualPanes::new(1, 2);
        d.on_activate(2);
        d.on_activate(7);
        assert_eq!((d.left, d.right, d.focus_left), (1, 7, false));
        assert!(d.keep_after_close(2));
        assert!(!d.keep_after_close(7));
    }
}
