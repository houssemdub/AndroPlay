//! Windows XInput gamepad polling, radial deadzone math, and button decoding.

use crate::profile::GamepadButton;

/// Synthetic bitmask bit for Left Trigger (`bLeftTrigger > threshold`), using
/// an unused bit in XInput's `wButtons`.
pub const GAMEPAD_MASK_LT: u16 = 0x0400;
/// Synthetic bitmask bit for Right Trigger (`bRightTrigger > threshold`), using
/// an unused bit in XInput's `wButtons`.
pub const GAMEPAD_MASK_RT: u16 = 0x0800;

/// XInput trigger activation threshold (`XINPUT_GAMEPAD_TRIGGER_THRESHOLD`).
#[cfg(windows)]
const TRIGGER_THRESHOLD: u8 = 30;

/// Snapshot of a single XInput controller's state after deadzone normalization.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GamepadSnapshot {
    /// Controller slot index (`0..4`).
    pub slot: u32,
    /// `true` if a controller is currently connected in this slot.
    pub connected: bool,
    /// Bitmask of currently pressed buttons (XInput `wButtons` plus [`GAMEPAD_MASK_LT`]/[`GAMEPAD_MASK_RT`]).
    pub buttons_mask: u16,
    /// Left thumbstick X axis in `-1.0..=1.0` after radial deadzone.
    pub left_x: f32,
    /// Left thumbstick Y axis in `-1.0..=1.0` after radial deadzone (`+1.0` = up).
    pub left_y: f32,
    /// Right thumbstick X axis in `-1.0..=1.0` after radial deadzone.
    pub right_x: f32,
    /// Right thumbstick Y axis in `-1.0..=1.0` after radial deadzone (`+1.0` = up).
    pub right_y: f32,
    /// Normalized left trigger value in `0.0..=1.0`.
    pub left_trigger: f32,
    /// Normalized right trigger value in `0.0..=1.0`.
    pub right_trigger: f32,
}

/// Applies a radial deadzone to `(x, y)`, smoothly rescaling magnitudes in
/// `deadzone..=1.0` to `0.0..=1.0` and clamping the output magnitude to `1.0`.
pub fn apply_radial_deadzone(x: f32, y: f32, deadzone: f32) -> (f32, f32) {
    if !x.is_finite() || !y.is_finite() {
        return (0.0, 0.0);
    }
    let dz = if deadzone.is_finite() {
        deadzone.clamp(0.0, 0.99)
    } else {
        0.0
    };

    let mag = (x * x + y * y).sqrt();
    if mag <= dz || mag == 0.0 {
        return (0.0, 0.0);
    }

    let clamped_mag = mag.min(1.0);
    let rescaled = ((clamped_mag - dz) / (1.0 - dz)).clamp(0.0, 1.0);
    ((x / mag) * rescaled, (y / mag) * rescaled)
}

/// Returns the bitmask bit corresponding to `btn` in [`GamepadSnapshot::buttons_mask`].
pub fn button_bitmask(btn: GamepadButton) -> u16 {
    match btn {
        GamepadButton::DPadUp => 0x0001,
        GamepadButton::DPadDown => 0x0002,
        GamepadButton::DPadLeft => 0x0004,
        GamepadButton::DPadRight => 0x0008,
        GamepadButton::Start => 0x0010,
        GamepadButton::Back => 0x0020,
        GamepadButton::LeftThumb => 0x0040,
        GamepadButton::RightThumb => 0x0080,
        GamepadButton::LB => 0x0100,
        GamepadButton::RB => 0x0200,
        GamepadButton::LT => GAMEPAD_MASK_LT,
        GamepadButton::RT => GAMEPAD_MASK_RT,
        GamepadButton::A => 0x1000,
        GamepadButton::B => 0x2000,
        GamepadButton::X => 0x4000,
        GamepadButton::Y => 0x8000,
    }
}

/// Returns `true` if `btn` is pressed in `mask`.
pub fn is_button_pressed(mask: u16, btn: GamepadButton) -> bool {
    (mask & button_bitmask(btn)) != 0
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
        for dll in [b"xinput1_4.dll\0".as_ptr(), b"xinput9_1_0.dll\0".as_ptr()] {
            // SAFETY: `dll` is a static NUL-terminated ASCII string.
            let module = unsafe { LoadLibraryA(dll) };
            if !module.is_null() {
                // SAFETY: `XInputGetState` is a static NUL-terminated ASCII symbol name.
                if let Some(proc_addr) =
                    unsafe { GetProcAddress(module, b"XInputGetState\0".as_ptr()) }
                {
                    // SAFETY: `XInputGetState` has signature `extern "system" fn(u32, *mut XINPUT_STATE) -> u32`.
                    let func: XInputGetStateFn = unsafe { std::mem::transmute(proc_addr) };
                    return Some(func);
                }
            }
        }
        None
    })
}

/// Polls a single XInput controller `slot` (`0..4`) and applies `deadzone` to
/// both thumbsticks.
#[cfg(windows)]
pub fn poll_xinput_slot(slot: u32, deadzone: f32) -> GamepadSnapshot {
    use windows_sys::Win32::UI::Input::XboxController::XINPUT_STATE;

    let mut snap = GamepadSnapshot {
        slot,
        ..Default::default()
    };
    if slot >= 4 {
        return snap;
    }

    let Some(xinput_get_state) = resolve_xinput_get_state() else {
        return snap;
    };

    let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
    // SAFETY: `state` is valid and properly aligned for `XINPUT_STATE`.
    let status = unsafe { xinput_get_state(slot, &mut state) };
    if status != 0 {
        return snap;
    }

    let gp = state.Gamepad;
    let raw_lx = (gp.sThumbLX as f32 / 32767.0).clamp(-1.0, 1.0);
    let raw_ly = (gp.sThumbLY as f32 / 32767.0).clamp(-1.0, 1.0);
    let raw_rx = (gp.sThumbRX as f32 / 32767.0).clamp(-1.0, 1.0);
    let raw_ry = (gp.sThumbRY as f32 / 32767.0).clamp(-1.0, 1.0);

    let (left_x, left_y) = apply_radial_deadzone(raw_lx, raw_ly, deadzone);
    let (right_x, right_y) = apply_radial_deadzone(raw_rx, raw_ry, deadzone);

    let mut mask = gp.wButtons & !(GAMEPAD_MASK_LT | GAMEPAD_MASK_RT);
    if gp.bLeftTrigger > TRIGGER_THRESHOLD {
        mask |= GAMEPAD_MASK_LT;
    }
    if gp.bRightTrigger > TRIGGER_THRESHOLD {
        mask |= GAMEPAD_MASK_RT;
    }

    snap.connected = true;
    snap.buttons_mask = mask;
    snap.left_x = left_x;
    snap.left_y = left_y;
    snap.right_x = right_x;
    snap.right_y = right_y;
    snap.left_trigger = gp.bLeftTrigger as f32 / 255.0;
    snap.right_trigger = gp.bRightTrigger as f32 / 255.0;
    snap
}

/// Non-Windows stub for [`poll_xinput_slot`]; always returns a disconnected snapshot.
#[cfg(not(windows))]
pub fn poll_xinput_slot(slot: u32, _deadzone: f32) -> GamepadSnapshot {
    GamepadSnapshot {
        slot,
        ..Default::default()
    }
}

/// Polls all four XInput controller slots (`0..4`) with the given `deadzone`.
pub fn poll_all_xinput(deadzone: f32) -> Vec<GamepadSnapshot> {
    (0..4)
        .map(|slot| poll_xinput_slot(slot, deadzone))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_deadzone_zeroes_inputs_inside_deadzone() {
        assert_eq!(apply_radial_deadzone(0.0, 0.0, 0.15), (0.0, 0.0));
        assert_eq!(apply_radial_deadzone(0.10, 0.10, 0.15), (0.0, 0.0));
        assert_eq!(apply_radial_deadzone(-0.15, 0.0, 0.15), (0.0, 0.0));
        assert_eq!(apply_radial_deadzone(f32::NAN, 0.5, 0.15), (0.0, 0.0));
    }

    #[test]
    fn radial_deadzone_full_tilt_produces_unit_vector() {
        let (x, y) = apply_radial_deadzone(1.0, 0.0, 0.2);
        assert!((x - 1.0).abs() < 1e-6);
        assert!(y.abs() < 1e-6);

        let (x, y) = apply_radial_deadzone(0.0, -1.0, 0.2);
        assert!(x.abs() < 1e-6);
        assert!((y + 1.0).abs() < 1e-6);

        // Midpoint between deadzone (0.2) and 1.0 is 0.6 -> rescales to 0.5
        let (x, y) = apply_radial_deadzone(0.6, 0.0, 0.2);
        assert!((x - 0.5).abs() < 1e-6);
        assert!(y.abs() < 1e-6);
    }

    #[test]
    fn radial_deadzone_clamps_diagonal_to_unit_circle() {
        let (x, y) = apply_radial_deadzone(1.0, 1.0, 0.15);
        let mag = (x * x + y * y).sqrt();
        assert!((mag - 1.0).abs() < 1e-6);
        assert!((x - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((y - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn is_button_pressed_decodes_all_buttons() {
        for &btn in &GamepadButton::ALL {
            let mask = button_bitmask(btn);
            assert!(is_button_pressed(mask, btn));
            for &other in &GamepadButton::ALL {
                if other != btn {
                    assert!(!is_button_pressed(mask, other));
                }
            }
        }
        assert!(!is_button_pressed(0, GamepadButton::A));
    }
}
