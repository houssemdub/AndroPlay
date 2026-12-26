//! Input profiles, coordinate scaling, WASD joystick tracking, and dispatchers
//! for AndroPlay.

pub mod dispatcher;
pub mod engine;
pub mod profile;

pub use dispatcher::{
    AdbInputDispatcher, InputCommand, InputDispatcher, InputError, WasdStateTracker,
    Win32SendInputHelper,
};
pub use engine::KeymapperEngine;
pub use profile::{
    archero2_default_profile, GameInputProfile, KeyBindNode, MacroSequence, MacroStep, NormPos,
    ProfileError,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_1_SQRT_2;

    #[test]
    fn norm_pos_scales_across_resolutions() {
        let center = NormPos::new(0.5, 0.78);
        assert_eq!(center.to_pixels(1080, 1920), (540, 1498));
        assert_eq!(center.to_pixels(720, 1280), (360, 998));

        let origin = NormPos::new(0.0, 0.0);
        assert_eq!(origin.to_pixels(1080, 1920), (0, 0));

        let corner = NormPos::new(1.0, 1.0);
        assert_eq!(corner.to_pixels(1080, 1920), (1080, 1920));
    }

    #[test]
    fn norm_pos_clamps_out_of_bounds_values() {
        let clamped = NormPos::new(-0.25, 1.75);
        assert_eq!(clamped, NormPos::new(0.0, 1.0));
        assert!(clamped.is_valid());

        let raw = NormPos { x: 1.5, y: -0.5 };
        assert!(!raw.is_valid());
        assert_eq!(raw.to_pixels(1000, 2000), (1000, 0));
    }

    #[test]
    fn archero2_default_profile_roundtrips_toml_and_json() {
        let profile = archero2_default_profile();
        assert_eq!(profile.package_name, "com.xq.archeroii");
        assert!(profile.orientation_portrait);
        assert!(!profile.nodes.is_empty());

        let toml_str = profile.to_toml().expect("TOML serialization");
        let from_toml = GameInputProfile::from_toml(&toml_str).expect("TOML deserialization");
        assert_eq!(profile, from_toml);

        let json_str = profile.to_json().expect("JSON serialization");
        let from_json = GameInputProfile::from_json(&json_str).expect("JSON deserialization");
        assert_eq!(profile, from_json);
    }

    #[test]
    fn archero2_default_profile_has_expected_wasd_joystick() {
        let profile = archero2_default_profile();
        let tracker = profile
            .nodes
            .iter()
            .find_map(WasdStateTracker::from_node)
            .expect("Archero 2 profile should include a WasdJoystick node");

        assert_eq!(tracker.center, NormPos::new(0.5, 0.78));
        assert_eq!(tracker.up_key, "W");
        assert_eq!(tracker.down_key, "S");
        assert_eq!(tracker.left_key, "A");
        assert_eq!(tracker.right_key, "D");
    }

    #[test]
    fn wasd_tracker_normalizes_eight_directions() {
        let center = NormPos::new(0.5, 0.78);
        let radius = 0.12;
        let mut tracker = WasdStateTracker::new("W", "S", "A", "D", center, radius);

        assert!(!tracker.is_active());
        assert_eq!(tracker.target_norm(), None);
        assert_eq!(tracker.target_pixels(1080, 1920), None);

        // Cardinal: Up (W)
        assert!(tracker.handle_key("w", true));
        assert!(tracker.is_active());
        let up = tracker.target_norm().unwrap();
        assert!((up.x - 0.5).abs() < 1e-6);
        assert!((up.y - (0.78 - 0.12)).abs() < 1e-6);

        // Diagonal: Up + Right (W + D) -> normalized by 1/sqrt(2)
        assert!(tracker.handle_key("D", true));
        let (dx, dy) = tracker.direction_vector().unwrap();
        assert!((dx - FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((dy + FRAC_1_SQRT_2).abs() < 1e-6);

        let diag = tracker.target_norm().unwrap();
        let dist = ((diag.x - center.x).powi(2) + (diag.y - center.y).powi(2)).sqrt();
        assert!((dist - radius).abs() < 1e-5);

        let px = tracker.target_pixels(1000, 1000).unwrap();
        assert_eq!(
            px,
            (
                ((0.5 + FRAC_1_SQRT_2 * 0.12) * 1000.0).round() as u32,
                ((0.78 - FRAC_1_SQRT_2 * 0.12) * 1000.0).round() as u32,
            )
        );

        // Opposing keys cancel out: W + S + D -> Right only
        assert!(tracker.handle_key("S", true));
        let (dx, dy) = tracker.direction_vector().unwrap();
        assert!((dx - 1.0).abs() < 1e-6);
        assert!(dy.abs() < 1e-6);

        // Unrelated key does not match
        assert!(!tracker.handle_key("Space", true));

        // Reset returns to neutral
        tracker.reset();
        assert!(!tracker.is_active());
        assert_eq!(tracker.target_norm(), None);
    }

    #[test]
    fn adb_dispatcher_formats_commands_and_dry_run_succeeds() {
        let dispatcher = AdbInputDispatcher::new(Some("127.0.0.1:5555".into())).with_dry_run(true);

        let tap = InputCommand::TapPx(540, 1498);
        assert_eq!(
            dispatcher.format_command_line(&tap).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input tap 540 1498")
        );
        dispatcher.dispatch(&tap).expect("dry-run tap");

        let swipe = InputCommand::SwipePx(540, 1498, 540, 1152, 80);
        assert_eq!(
            dispatcher.format_command_line(&swipe).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input swipe 540 1498 540 1152 80")
        );
        dispatcher.dispatch(&swipe).expect("dry-run swipe");

        let key_up = InputCommand::KeyEvent("KEYCODE_BACK".into(), false);
        assert_eq!(dispatcher.format_command_line(&key_up), None);
        dispatcher.dispatch(&key_up).expect("dry-run key-up");
    }

    #[test]
    fn win32_key_mapping_covers_common_keys() {
        assert_eq!(Win32SendInputHelper::key_name_to_vk("w"), Some(b'W' as u16));
        assert_eq!(Win32SendInputHelper::key_name_to_vk("1"), Some(b'1' as u16));
        assert!(Win32SendInputHelper::key_name_to_vk("Space").is_some());
        assert!(Win32SendInputHelper::key_name_to_vk("Escape").is_some());
        assert!(Win32SendInputHelper::key_name_to_vk("F12").is_some());
        assert_eq!(Win32SendInputHelper::key_name_to_vk("NotAKey"), None);
    }
}
