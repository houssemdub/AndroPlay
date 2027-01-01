//! Input dispatching backends, ADB shell transport, and continuous WASD/joystick trackers.

mod adb;
mod trackers;
mod types;

pub use adb::{
    pc_key_to_android_keycode, AdbInputDispatcher, MultiTargetDispatcher,
    PersistentAdbShellDispatcher,
};
pub use trackers::{ContinuousJoystickTracker, WasdStateTracker, Win32SendInputHelper};
pub use types::{InputCommand, InputDispatcher, InputError, MotionAction};

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use super::adb::*;
    use super::*;

    #[derive(Default)]
    struct RecordingDispatcher {
        commands: Mutex<Vec<InputCommand>>,
    }

    impl InputDispatcher for RecordingDispatcher {
        fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError> {
            self.commands.lock().unwrap().push(cmd.clone());
            Ok(())
        }
    }

    #[test]
    fn motion_px_formats_adb_args_and_command_line() {
        let dispatcher = AdbInputDispatcher::new(Some("127.0.0.1:5555".into())).with_dry_run(true);

        let down = InputCommand::MotionPx(MotionAction::Down, 500, 780);
        assert_eq!(
            dispatcher.format_adb_args(&down).as_deref(),
            Some(
                [
                    "-s",
                    "127.0.0.1:5555",
                    "shell",
                    "input",
                    "motionevent",
                    "DOWN",
                    "500",
                    "780",
                ]
                .map(String::from)
                .as_slice()
            )
        );
        assert_eq!(
            dispatcher.format_command_line(&down).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input motionevent DOWN 500 780")
        );

        let mv = InputCommand::MotionPx(MotionAction::Move, 500, 660);
        assert_eq!(
            dispatcher.format_command_line(&mv).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input motionevent MOVE 500 660")
        );

        let up = InputCommand::MotionPx(MotionAction::Up, 585, 695);
        assert_eq!(
            dispatcher.format_command_line(&up).as_deref(),
            Some("adb -s 127.0.0.1:5555 shell input motionevent UP 585 695")
        );

        let persistent =
            PersistentAdbShellDispatcher::new("adb", "127.0.0.1:5555").with_dry_run(true);
        persistent.dispatch(&down).expect("dry-run persistent down");
        persistent.dispatch(&mv).expect("dry-run persistent move");
        persistent.dispatch(&up).expect("dry-run persistent up");
    }

    #[test]
    fn enqueue_input_command_coalesces_moves_and_preserves_up_events() {
        let mut queue = VecDeque::new();

        // Consecutive Move events coalesce in place.
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent MOVE 10 10\n".to_string(),
                coalesceable: true,
            },
            4,
        );
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent MOVE 20 20\n".to_string(),
                coalesceable: true,
            },
            4,
        );
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].line, "input motionevent MOVE 20 20\n");

        // Fill up to capacity with a Down and Tap, then verify Up evicts Move rather than dropping Up.
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent DOWN 20 20\n".to_string(),
                coalesceable: false,
            },
            3,
        );
        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input tap 50 50\n".to_string(),
                coalesceable: false,
            },
            3,
        );
        assert_eq!(queue.len(), 3);

        enqueue_input_command(
            &mut queue,
            QueuedInput {
                line: "input motionevent UP 20 20\n".to_string(),
                coalesceable: false,
            },
            3,
        );
        assert_eq!(queue.len(), 3);
        assert!(queue.iter().any(|q| q.line.contains("UP 20 20")));
        assert!(!queue.iter().any(|q| q.line.contains("MOVE 20 20")));
    }

    #[test]
    fn pc_key_to_android_keycode_maps_common_keys() {
        assert_eq!(pc_key_to_android_keycode("Space"), "KEYCODE_SPACE");
        assert_eq!(pc_key_to_android_keycode("w"), "KEYCODE_W");
        assert_eq!(pc_key_to_android_keycode("1"), "KEYCODE_1");
        assert_eq!(pc_key_to_android_keycode("Escape"), "KEYCODE_ESCAPE");
        assert_eq!(pc_key_to_android_keycode("KEYCODE_HOME"), "KEYCODE_HOME");
    }

    #[test]
    fn continuous_joystick_tracker_emits_down_move_up_sequence() {
        let mut tracker = ContinuousJoystickTracker::new();
        let center = (500, 780);

        // Idle -> idle emits nothing.
        assert!(tracker.update(center, None).is_empty());
        assert_eq!(tracker.active_touch(), None);

        // Idle -> non-zero emits Down(center) then Move(target).
        assert_eq!(
            tracker.update(center, Some((500, 660))),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 500, 780),
                InputCommand::MotionPx(MotionAction::Move, 500, 660),
            ]
        );
        assert_eq!(tracker.active_touch(), Some((500, 660)));

        // Same target while held emits nothing.
        assert!(tracker.update(center, Some((500, 660))).is_empty());

        // Direction change while held emits Move(new_target).
        assert_eq!(
            tracker.update(center, Some((585, 695))),
            vec![InputCommand::MotionPx(MotionAction::Move, 585, 695)]
        );
        assert_eq!(tracker.active_touch(), Some((585, 695)));

        // Return to zero emits Up(last_target) and clears active_touch.
        assert_eq!(
            tracker.update(center, None),
            vec![InputCommand::MotionPx(MotionAction::Up, 585, 695)]
        );
        assert_eq!(tracker.active_touch(), None);
    }

    #[test]
    fn multi_target_dispatcher_fans_out_to_all_targets() {
        let t1 = Arc::new(RecordingDispatcher::default());
        let t2 = Arc::new(RecordingDispatcher::default());
        let multi = MultiTargetDispatcher::new(vec![t1.clone(), t2.clone()]);

        let tap = InputCommand::TapPx(100, 200);
        let motion = InputCommand::MotionPx(MotionAction::Down, 500, 780);
        multi.dispatch(&tap).expect("fan-out tap");
        multi.dispatch(&motion).expect("fan-out motion");

        let expected = vec![tap, motion];
        assert_eq!(*t1.commands.lock().unwrap(), expected);
        assert_eq!(*t2.commands.lock().unwrap(), expected);
    }

    #[test]
    fn evdev_probe_parses_writable_multitouch_device_and_formats_type_b() {
        let sample_writable = "\
Physical size: 1080x1920
add device 1: /dev/input/event2
  name: \"qwerty2_touch\"
  events:
    ABS (0003): ABS_MT_SLOT           : value 0, min 0, max 9, fuzz 0, flat 0, resolution 0
                ABS_MT_POSITION_X     : value 0, min 0, max 32767, fuzz 0, flat 0, resolution 0
                ABS_MT_POSITION_Y     : value 0, min 0, max 32767, fuzz 0, flat 0, resolution 0
WRITABLE:/dev/input/event2
";
        let dev = parse_evdev_probe_output(sample_writable)
            .expect("should parse writable multitouch device");
        assert_eq!(dev.path, "/dev/input/event2");
        assert_eq!(dev.screen_width, 1080);
        assert_eq!(dev.screen_height, 1920);

        let down_line = dev.format_motionevent_line(MotionAction::Down, 540, 960);
        assert!(down_line.contains("sendevent /dev/input/event2 3 47 0"));
        assert!(down_line.contains("sendevent /dev/input/event2 3 57 1"));
        assert!(down_line.contains("sendevent /dev/input/event2 1 330 1"));
        assert!(down_line.ends_with("sendevent /dev/input/event2 0 0 0\n"));

        let up_line = dev.format_motionevent_line(MotionAction::Up, 540, 960);
        assert!(up_line.contains("sendevent /dev/input/event2 3 57 -1"));
        assert!(up_line.contains("sendevent /dev/input/event2 1 330 0"));

        // Non-writable device (standard non-root AVD) must fall back to None.
        let sample_unprivileged = "\
Physical size: 1080x1920
add device 1: /dev/input/event2
  name: \"qwerty2_touch\"
  events:
    ABS (0003): ABS_MT_POSITION_X     : value 0, min 0, max 32767, fuzz 0, flat 0, resolution 0
                ABS_MT_POSITION_Y     : value 0, min 0, max 32767, fuzz 0, flat 0, resolution 0
";
        assert_eq!(parse_evdev_probe_output(sample_unprivileged), None);
    }

    #[test]
    fn emulator_console_port_and_touch_formatting_work_for_playstore_avds() {
        assert_eq!(parse_emulator_console_port("emulator-5554"), Some(5554));
        assert_eq!(parse_emulator_console_port("emulator-5556"), Some(5556));
        assert_eq!(parse_emulator_console_port("127.0.0.1:58526"), None);
        assert_eq!(parse_emulator_console_port("emulator-80"), None);

        assert_eq!(parse_tap_line("input tap 540 960\n"), Some((540, 960)));
        assert_eq!(parse_tap_line("input keyevent KEYCODE_SPACE\n"), None);

        let down = format_emu_console_touch_line(MotionAction::Down, 540, 960, 1080, 1920);
        assert!(down.starts_with("event send EV_ABS:ABS_MT_SLOT:0 EV_ABS:ABS_MT_TRACKING_ID:1 "));
        assert!(down.contains("EV_ABS:ABS_MT_POSITION_X:16383"));
        assert!(down.contains("EV_ABS:ABS_MT_POSITION_Y:16383"));
        assert!(down.contains("EV_KEY:BTN_TOUCH:1"));
        assert!(down.ends_with("EV_SYN:SYN_REPORT:0\r\n"));

        let up = format_emu_console_touch_line(MotionAction::Up, 540, 960, 1080, 1920);
        assert!(up.contains("EV_ABS:ABS_MT_TRACKING_ID:-1"));
        assert!(up.contains("EV_KEY:BTN_TOUCH:0"));
    }
}
