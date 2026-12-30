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
}
