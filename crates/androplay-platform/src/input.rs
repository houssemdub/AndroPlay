//! Keyboard and XInput FFI: virtual-key lookup, synthesized key events, and controller polling.

/// Maps a human-readable key name (e.g. `"W"`, `"Space"`, `"F1"`) to a Win32 virtual-key code.
///
/// Pure lookup (no FFI); available on every platform.
pub fn key_name_to_vk(key: &str) -> Option<u16> {
    let trimmed = key.trim();
    if trimmed.len() == 1 {
        let ch = trimmed.chars().next()?.to_ascii_uppercase();
        if ch.is_ascii_alphanumeric() {
            return Some(ch as u16);
        }
    }
    // Values from winuser.h (`VK_*`).
    let vk: u16 = match trimmed.to_ascii_lowercase().as_str() {
        "space" => 0x20,
        "esc" | "escape" => 0x1B,
        "enter" | "return" => 0x0D,
        "shift" | "lshift" | "rshift" => 0x10,
        "ctrl" | "control" | "lctrl" | "rctrl" => 0x11,
        "alt" | "lalt" | "ralt" => 0x12,
        "tab" => 0x09,
        "backspace" | "back" => 0x08,
        "delete" | "del" => 0x2E,
        "up" | "arrowup" => 0x26,
        "down" | "arrowdown" => 0x28,
        "left" | "arrowleft" => 0x25,
        "right" | "arrowright" => 0x27,
        f if f.starts_with('f') => match f[1..].parse::<u16>() {
            Ok(n @ 1..=12) => 0x6F + n,
            _ => return None,
        },
        _ => return None,
    };
    Some(vk)
}

/// Queries whether the Win32 virtual-key `vk` is currently held down.
#[cfg(windows)]
pub fn is_vk_down(vk: u16) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: `GetAsyncKeyState` is thread-safe and takes any `i32` virtual-key code.
    let state = unsafe { GetAsyncKeyState(vk as i32) };
    (state as u16 & 0x8000) != 0
}

/// Non-Windows stub for key polling; always returns `false`.
#[cfg(not(windows))]
pub fn is_vk_down(_vk: u16) -> bool {
    false
}

/// Synthesizes a keyboard event for virtual key `vk`; returns `true` if the OS accepted it.
#[cfg(windows)]
pub fn send_vk(vk: u16, pressed: bool) -> bool {
    use std::mem::size_of;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    };

    let flags = if pressed { 0 } else { KEYEVENTF_KEYUP };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    // SAFETY: `input` is a valid, stack-allocated `INPUT` struct of size `size_of::<INPUT>()`.
    let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
    sent == 1
}

/// Non-Windows stub: never sends anything.
#[cfg(not(windows))]
pub fn send_vk(_vk: u16, _pressed: bool) -> bool {
    false
}

/// Reads plain Unicode text (`CF_UNICODETEXT`) from the Windows host clipboard.
#[cfg(windows)]
pub fn read_clipboard_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    const CF_UNICODETEXT: u32 = 13;

    // SAFETY: Standard Win32 clipboard read; `CloseClipboard` and `GlobalUnlock` are always paired.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let result = if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                None
            } else {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                GlobalUnlock(handle);
                Some(text)
            }
        } else {
            None
        };
        CloseClipboard();
        result
    }
}

/// Non-Windows stub for host clipboard text reading.
#[cfg(not(windows))]
pub fn read_clipboard_text() -> Option<String> {
    None
}

/// Returns the monotonically increasing Windows clipboard sequence number (increments on every
/// host clipboard change), or `0` on non-Windows platforms.
#[cfg(windows)]
pub fn clipboard_sequence_number() -> u32 {
    use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
    // SAFETY: `GetClipboardSequenceNumber` takes no pointers and is thread-safe.
    unsafe { GetClipboardSequenceNumber() }
}

/// Non-Windows stub for clipboard sequence number.
#[cfg(not(windows))]
pub fn clipboard_sequence_number() -> u32 {
    0
}

/// Runs a Win32 `WH_KEYBOARD_LL` low-level keyboard hook that fires `on_trigger(force_paste)`
/// whenever `Ctrl+V` (`force_paste = false`) or `Ctrl+Alt+V` (`force_paste = true`) is pressed
/// while `target_pid` (or any of its descendants) owns the foreground window.
///
/// Runs on the calling thread until `alive` becomes `false`, then unhooks cleanly.
/// Installing this hook after QEMU spawns ensures Windows invokes it before QEMU's SDL hook,
/// avoiding missed fast taps and SDL keyboard-grab interference.
#[cfg(windows)]
pub fn run_paste_hotkey_hook<F>(
    target_pid: u32,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    on_trigger: F,
) where
    F: Fn(bool) + 'static,
{
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW,
        SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG,
        PM_REMOVE, QS_ALLINPUT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    const VK_CONTROL: u32 = 0x11;
    const VK_LCONTROL: u32 = 0xA2;
    const VK_RCONTROL: u32 = 0xA3;
    const VK_MENU: u32 = 0x12;
    const VK_LMENU: u32 = 0xA4;
    const VK_RMENU: u32 = 0xA5;
    const VK_V: u32 = 0x56;

    struct HookState {
        target_pid: u32,
        ctrl_down: bool,
        alt_down: bool,
        v_down: bool,
        callback: Box<dyn Fn(bool)>,
    }

    thread_local! {
        static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn ll_keyboard_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 && lparam != 0 {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            let vk = kb.vkCode;
            let msg = wparam as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

            HOOK_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        match vk {
                            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => {
                                if is_down {
                                    state.ctrl_down = true;
                                } else if is_up {
                                    state.ctrl_down = false;
                                }
                            }
                            VK_MENU | VK_LMENU | VK_RMENU => {
                                if is_down {
                                    state.alt_down = true;
                                } else if is_up {
                                    state.alt_down = false;
                                }
                            }
                            VK_V => {
                                if is_down && !state.v_down && state.ctrl_down {
                                    state.v_down = true;
                                    let focused = crate::hardware::foreground_window_pid()
                                        .is_some_and(|fg| {
                                            fg == state.target_pid
                                                || crate::hardware::find_descendant_pids(
                                                    state.target_pid,
                                                )
                                                .contains(&fg)
                                        });
                                    if focused {
                                        (state.callback)(state.alt_down);
                                    }
                                } else if is_up {
                                    state.v_down = false;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            });
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    HOOK_STATE.with(|cell| {
        *cell.borrow_mut() = Some(HookState {
            target_pid,
            ctrl_down: false,
            alt_down: false,
            v_down: false,
            callback: Box::new(on_trigger),
        });
    });

    // SAFETY: `ll_keyboard_proc` is a valid extern "system" hook proc; thread pumps messages below.
    let hook: HHOOK = unsafe {
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), std::ptr::null_mut(), 0)
    };
    if !hook.is_null() {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while alive.load(Ordering::Acquire) {
            unsafe {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 100, QS_ALLINPUT);
            }
        }
        unsafe {
            UnhookWindowsHookEx(hook);
        }
    }

    HOOK_STATE.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

/// Non-Windows stub for `run_paste_hotkey_hook`.
#[cfg(not(windows))]
pub fn run_paste_hotkey_hook<F>(
    _target_pid: u32,
    _alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    _on_trigger: F,
) where
    F: Fn(bool) + 'static,
{
}

/// Raw XInput gamepad state for one controller slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XInputRaw {
    /// `wButtons` bitmask.
    pub buttons: u16,
    /// Left trigger (0..=255).
    pub left_trigger: u8,
    /// Right trigger (0..=255).
    pub right_trigger: u8,
    /// Left thumbstick X.
    pub thumb_lx: i16,
    /// Left thumbstick Y.
    pub thumb_ly: i16,
    /// Right thumbstick X.
    pub thumb_rx: i16,
    /// Right thumbstick Y.
    pub thumb_ry: i16,
}

#[cfg(windows)]
fn resolve_xinput_get_state() -> Option<
    unsafe extern "system" fn(
        u32,
        *mut windows_sys::Win32::UI::Input::XboxController::XINPUT_STATE,
    ) -> u32,
> {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows_sys::Win32::UI::Input::XboxController::XINPUT_STATE;

    type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
    static XINPUT_FN: OnceLock<Option<XInputGetStateFn>> = OnceLock::new();

    *XINPUT_FN.get_or_init(|| {
        for dll in [
            c"xinput1_4.dll".as_ptr().cast(),
            c"xinput9_1_0.dll".as_ptr().cast(),
        ] {
            // SAFETY: `dll` is a static NUL-terminated ASCII string.
            let module = unsafe { LoadLibraryA(dll) };
            if !module.is_null() {
                // SAFETY: `XInputGetState` is a static NUL-terminated ASCII symbol name.
                if let Some(proc_addr) =
                    unsafe { GetProcAddress(module, c"XInputGetState".as_ptr().cast()) }
                {
                    // SAFETY: `XInputGetState` has signature
                    // `extern "system" fn(u32, *mut XINPUT_STATE) -> u32`.
                    let func: XInputGetStateFn = unsafe { std::mem::transmute(proc_addr) };
                    return Some(func);
                }
            }
        }
        None
    })
}

/// Polls XInput controller `slot` (`0..4`); `None` when absent, disconnected, or out of range.
#[cfg(windows)]
pub fn xinput_get_state(slot: u32) -> Option<XInputRaw> {
    use windows_sys::Win32::UI::Input::XboxController::XINPUT_STATE;

    if slot >= 4 {
        return None;
    }
    let get_state = resolve_xinput_get_state()?;
    // SAFETY: `XINPUT_STATE` is plain old data for which all-zero is a valid value.
    let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
    // SAFETY: `state` is valid and properly aligned for `XINPUT_STATE`.
    let status = unsafe { get_state(slot, &mut state) };
    if status != 0 {
        return None;
    }
    let gp = state.Gamepad;
    Some(XInputRaw {
        buttons: gp.wButtons,
        left_trigger: gp.bLeftTrigger,
        right_trigger: gp.bRightTrigger,
        thumb_lx: gp.sThumbLX,
        thumb_ly: gp.sThumbLY,
        thumb_rx: gp.sThumbRX,
        thumb_ry: gp.sThumbRY,
    })
}

/// Non-Windows stub: no controllers.
#[cfg(not(windows))]
pub fn xinput_get_state(_slot: u32) -> Option<XInputRaw> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_map_to_virtual_keys() {
        assert_eq!(key_name_to_vk("w"), Some(b'W' as u16));
        assert_eq!(key_name_to_vk("Space"), Some(0x20));
        assert_eq!(key_name_to_vk("F1"), Some(0x70));
        assert_eq!(key_name_to_vk("f12"), Some(0x7B));
        assert_eq!(key_name_to_vk("f13"), None);
        assert_eq!(key_name_to_vk("fn"), None);
        assert_eq!(key_name_to_vk("nope"), None);
    }

    #[test]
    fn out_of_range_slot_is_none() {
        assert_eq!(xinput_get_state(9), None);
    }

    #[test]
    fn read_clipboard_text_does_not_panic() {
        let val = read_clipboard_text();
        eprintln!("read_clipboard_text() => {val:?}");
    }
}
