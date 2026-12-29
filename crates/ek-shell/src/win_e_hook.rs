//! Low-level keyboard hook that takes Win+E while Eksplorator runs.
//!
//! Newer Windows 11 builds send Win+E straight to File Explorer and never read
//! the registry entry `default_app` writes, so the key has to be caught before
//! Explorer sees it. What happens to each key is decided by [`WinEFilter`];
//! this module only wires it to Windows. Typed text is never stored: the hook
//! looks at the Windows keys and E only and passes everything else on at once.

/// Start the hook on its own thread. `on_open` runs on that thread for every
/// Win+E and must return quickly (post to the UI and return).
pub fn start(on_open: impl Fn() + Send + 'static) -> Result<(), String> {
    set_active(true);
    #[cfg(windows)]
    {
        if imp::started() {
            return Ok(());
        }
        imp::start(Box::new(on_open))
    }
    #[cfg(not(windows))]
    {
        let _ = on_open;
        Err(crate::unsupported().into())
    }
}

static ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn taking Win+E on or off without removing the hook (off: every key passes).
pub fn set_active(on: bool) {
    ACTIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(windows)]
mod imp {
    use crate::win_e_filter::{Key, Verdict, WinEFilter, VK_E, VK_MASK};
    use std::sync::{Mutex, OnceLock};
    use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HC_ACTION,
        KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN, WM_TIMER,
    };

    struct State {
        filter: WinEFilter,
        on_open: Box<dyn Fn() + Send>,
    }

    static STATE: OnceLock<Mutex<State>> = OnceLock::new();

    /// How often the hook is installed again: Windows silently drops a hook that
    /// once answered too slowly, and a fresh one also goes first in line.
    const REFRESH_MS: u32 = 120_000;

    pub fn started() -> bool {
        STATE.get().is_some()
    }

    pub fn start(on_open: Box<dyn Fn() + Send>) -> Result<(), String> {
        STATE
            .set(Mutex::new(State { filter: WinEFilter::default(), on_open }))
            .map_err(|_| "Win+E: hak już działa".to_string())?;
        std::thread::Builder::new()
            .name("ek-win-e".into())
            .spawn(|| unsafe { run() })
            .map(|_| ())
            .map_err(|e| format!("Win+E: nie można uruchomić wątku: {e}"))
    }

    unsafe fn run() {
        let hmod = unsafe { GetModuleHandleW(None) }.ok().map(|m| HINSTANCE(m.0));
        let mut hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0) }.ok();
        if hook.is_none() {
            ek_core::log::write("Win+E: the keyboard hook could not be installed");
        }
        unsafe { SetTimer(None, 0, REFRESH_MS, None) };
        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            if msg.message == WM_TIMER {
                // New hook first, then drop the old one, so no key slips between them.
                if let Ok(new) = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0) } {
                    if let Some(old) = hook.replace(new) {
                        let _ = unsafe { UnhookWindowsHookEx(old) };
                    }
                }
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn held(vk: VIRTUAL_KEY) -> bool {
        (unsafe { GetAsyncKeyState(vk.0 as i32) }) < 0
    }

    /// Sends an unassigned key so releasing the Windows key does not open Start.
    fn send_mask() {
        let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: VIRTUAL_KEY(VK_MASK as u16), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
            },
        };
        let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 && super::ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let msg = wparam.0 as u32;
            let key = Key {
                vk: kb.vkCode,
                down: msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN,
                injected: kb.flags.contains(LLKHF_INJECTED),
                other_mods: kb.vkCode == VK_E && (held(VK_SHIFT) || held(VK_CONTROL) || held(VK_MENU)),
            };
            // Never wait here: a slow answer gets the hook removed by Windows.
            if let Some(Ok(mut st)) = STATE.get().map(|m| m.try_lock()) {
                match st.filter.on_key(key) {
                    Verdict::Pass => {}
                    Verdict::Swallow => return LRESULT(1),
                    Verdict::Open => {
                        (st.on_open)();
                        return LRESULT(1);
                    }
                    Verdict::MaskThenPass => send_mask(),
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}
