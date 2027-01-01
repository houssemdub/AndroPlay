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
