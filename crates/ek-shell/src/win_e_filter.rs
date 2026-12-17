//! Decides, key by key, what a low-level keyboard hook does with Win+E.
//!
//! Newer Windows 11 builds hand Win+E straight to File Explorer without
//! reading the registry, so while Eksplorator runs it takes the keystroke first.
//! This is the pure part; `win_e_hook` feeds it real key events.

pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_E: u32 = 0x45;
/// Unassigned virtual key sent before the Windows key goes up, so the Start
/// menu does not open after a swallowed Win+E.
pub const VK_MASK: u32 = 0xE8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub vk: u32,
    pub down: bool,
    /// Synthesised by some program. Win+E counts either way (remappers send it
    /// injected); our own mask key is a different key, so it never loops back.
    pub injected: bool,
    /// Shift, Ctrl or Alt held.
    pub other_mods: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Let the key through untouched.
    Pass,
    /// Eat the key.
    Swallow,
    /// Eat the key and open Eksplorator.
    Open,
    /// Send the mask key, then let this (Windows key up) through.
    MaskThenPass,
}

#[derive(Debug, Default)]
pub struct WinEFilter {
    win_down: bool,
    e_eaten: bool,
    took_one: bool,
}

impl WinEFilter {
    pub fn on_key(&mut self, k: Key) -> Verdict {
        match k.vk {
            VK_LWIN | VK_RWIN if k.down => {
                self.win_down = true;
                Verdict::Pass
            }
            VK_LWIN | VK_RWIN => {
                self.win_down = false;
                if std::mem::take(&mut self.took_one) { Verdict::MaskThenPass } else { Verdict::Pass }
            }
            VK_E if k.down => {
                if self.e_eaten {
                    Verdict::Swallow // auto-repeat of a taken press
                } else if self.win_down && !k.other_mods {
                    self.e_eaten = true;
                    self.took_one = true;
                    Verdict::Open
                } else {
                    Verdict::Pass
                }
            }
            VK_E => {
                if std::mem::take(&mut self.e_eaten) { Verdict::Swallow } else { Verdict::Pass }
            }
            _ => Verdict::Pass,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: u32, down: bool) -> Key {
        Key { vk, down, injected: false, other_mods: false }
    }

    #[test]
    fn win_e_is_taken_and_the_start_menu_masked() {
        let mut f = WinEFilter::default();
        assert_eq!(f.on_key(key(VK_LWIN, true)), Verdict::Pass);
        assert_eq!(f.on_key(key(VK_E, true)), Verdict::Open);
        assert_eq!(f.on_key(key(VK_E, false)), Verdict::Swallow, "the matching key-up is eaten too");
        assert_eq!(f.on_key(key(VK_LWIN, false)), Verdict::MaskThenPass);
    }

    #[test]
    fn auto_repeat_while_held_opens_only_once() {
        let mut f = WinEFilter::default();
        f.on_key(key(VK_RWIN, true));
        assert_eq!(f.on_key(key(VK_E, true)), Verdict::Open);
        assert_eq!(f.on_key(key(VK_E, true)), Verdict::Swallow);
        assert_eq!(f.on_key(key(VK_E, false)), Verdict::Swallow);
        // A second press while Win is still held opens again.
        assert_eq!(f.on_key(key(VK_E, true)), Verdict::Open);
    }

    #[test]
    fn plain_e_and_plain_win_are_untouched() {
        let mut f = WinEFilter::default();
        assert_eq!(f.on_key(key(VK_E, true)), Verdict::Pass);
        assert_eq!(f.on_key(key(VK_E, false)), Verdict::Pass);
        assert_eq!(f.on_key(key(VK_LWIN, true)), Verdict::Pass);
        assert_eq!(f.on_key(key(VK_LWIN, false)), Verdict::Pass, "Win alone still opens Start");
    }

    #[test]
    fn modified_combos_pass() {
        let mut f = WinEFilter::default();
        f.on_key(key(VK_LWIN, true));
        let shift_e = Key { other_mods: true, ..key(VK_E, true) };
        assert_eq!(f.on_key(shift_e), Verdict::Pass, "Win+Shift+E belongs to someone else");
        assert_eq!(f.on_key(key(VK_LWIN, false)), Verdict::Pass, "nothing was taken, Start stays as Windows decides");
    }

    #[test]
    fn injected_win_e_counts_too() {
        // Remappers (AutoHotkey, accessibility tools) send Win+E as injected input.
        let mut f = WinEFilter::default();
        let inj = |vk, down| Key { injected: true, ..key(vk, down) };
        assert_eq!(f.on_key(inj(VK_LWIN, true)), Verdict::Pass);
        assert_eq!(f.on_key(inj(VK_E, true)), Verdict::Open);
        assert_eq!(f.on_key(inj(VK_E, false)), Verdict::Swallow);
        assert_eq!(f.on_key(inj(VK_LWIN, false)), Verdict::MaskThenPass);
        // Our own mask key is a different key and always passes.
        assert_eq!(f.on_key(inj(VK_MASK, true)), Verdict::Pass);
    }

    #[test]
    fn e_released_after_win_is_still_eaten() {
        let mut f = WinEFilter::default();
        f.on_key(key(VK_LWIN, true));
        f.on_key(key(VK_E, true));
        assert_eq!(f.on_key(key(VK_LWIN, false)), Verdict::MaskThenPass);
        assert_eq!(f.on_key(key(VK_E, false)), Verdict::Swallow);
        assert_eq!(f.on_key(key(VK_E, true)), Verdict::Pass, "next plain E types normally");
    }
}
