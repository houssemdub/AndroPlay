//! Integration tests for the `androplay_ui` library target.

use androplay_ui::state::{clamp_ui_scale, next_rotation_step, LogFilter};

#[test]
fn ui_lib_exposes_state_helpers() {
    assert_eq!(clamp_ui_scale(0.5), 0.80);
    assert_eq!(clamp_ui_scale(2.0), 1.5);
    assert_eq!(next_rotation_step(3), 0);
    assert!(LogFilter::Errors.matches("Failed to launch"));
}
