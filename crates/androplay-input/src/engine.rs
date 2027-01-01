//! Live background keymapper runtime that polls host keyboard state and
//! dispatches touch/key events to an Android device via ADB.

use crate::dispatcher::{
    ContinuousJoystickTracker, InputCommand, InputDispatcher, MultiTargetDispatcher,
    PersistentAdbShellDispatcher, WasdStateTracker, Win32SendInputHelper,
};
use crate::gamepad::{is_button_pressed, poll_all_xinput, GamepadSnapshot};
use crate::profile::{
    GameInputProfile, GamepadButton, KeyBindNode, MacroSequence, MacroStep, NormPos,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::{debug, warn};

/// Live background keymapper engine that polls Win32 key states at ~60 Hz and
/// translates [`GameInputProfile`] bindings into persistent ADB shell commands.
pub struct KeymapperEngine {
    running: Arc<AtomicBool>,
    dispatched_count: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl KeymapperEngine {
    /// Starts the background keymapper polling thread for `profile` targeting a
    /// single Android device `serial` via `adb_path`.
    pub fn start(
        profile: GameInputProfile,
        adb_path: PathBuf,
        serial: String,
        screen_width: u32,
        screen_height: u32,
    ) -> anyhow::Result<Self> {
        Self::start_multi(profile, adb_path, vec![serial], screen_width, screen_height)
    }

    /// Starts the background keymapper polling thread for `profile` fanning out
    /// all commands to every target in `serials` via [`PersistentAdbShellDispatcher`]
    /// and [`MultiTargetDispatcher`].
    pub fn start_multi(
        profile: GameInputProfile,
        adb_path: PathBuf,
        serials: Vec<String>,
        screen_width: u32,
        screen_height: u32,
    ) -> anyhow::Result<Self> {
        if screen_width == 0 || screen_height == 0 {
            anyhow::bail!(
                "screen dimensions must be non-zero (got {}x{})",
                screen_width,
                screen_height
            );
        }
        if serials.is_empty() {
            anyhow::bail!("at least one target device serial must be provided");
        }

        let targets: Vec<Arc<dyn InputDispatcher + Send + Sync>> = serials
            .into_iter()
            .map(|serial| {
                Arc::new(
                    PersistentAdbShellDispatcher::new(adb_path.clone(), serial)
                        .with_screen_size(screen_width, screen_height),
                ) as Arc<dyn InputDispatcher + Send + Sync>
            })
            .collect();
        let dispatcher = MultiTargetDispatcher::new(targets);

        let mut processor = KeymapperProcessor::from_profile(&profile, screen_width, screen_height);
        let poll_hz = profile.polling_hz.clamp(30, 120);
        let poll_interval = Duration::from_nanos(1_000_000_000 / poll_hz as u64);
        let gamepad_enabled = profile.gamepad_enabled;
        let stick_deadzone = profile.stick_deadzone;

        let running = Arc::new(AtomicBool::new(true));
        let dispatched_count = Arc::new(AtomicU64::new(0));

        let running_clone = Arc::clone(&running);
        let count_clone = Arc::clone(&dispatched_count);

        let thread = thread::Builder::new()
            .name("androplay-keymapper".to_string())
            .spawn(move || {
                let _timer_guard = androplay_platform::TimerResolutionGuard::new(1).ok();
                debug!(
                    profile = %profile.name,
                    poll_hz,
                    gamepad_enabled,
                    "keymapper engine started"
                );
                let mut next_tick = std::time::Instant::now() + poll_interval;
                while running_clone.load(Ordering::Acquire) {
                    let gamepad_snap = if gamepad_enabled {
                        poll_all_xinput(stick_deadzone)
                            .into_iter()
                            .find(|snap| snap.connected)
                    } else {
                        None
                    };
                    let count = processor.poll_once_with_gamepad(
                        &is_vk_down,
                        gamepad_snap.as_ref(),
                        &dispatcher,
                        |dur| {
                            sleep_interruptible(dur, &running_clone);
                        },
                    );
                    if count > 0 {
                        count_clone.fetch_add(count, Ordering::Relaxed);
                    }
                    let now = std::time::Instant::now();
                    if let Some(remaining) = next_tick.checked_duration_since(now) {
                        thread::sleep(remaining);
                        next_tick += poll_interval;
                    } else {
                        next_tick = now + poll_interval;
                    }
                }
                let released = processor.release_active_touches(&dispatcher);
                if released > 0 {
                    count_clone.fetch_add(released, Ordering::Relaxed);
                }
                debug!("keymapper engine stopped");
            })?;

        Ok(Self {
            running,
            dispatched_count,
            thread: Some(thread),
        })
    }

    /// Signals the background polling thread to stop and waits for it to exit.
    pub fn stop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    /// Returns `true` while the background polling thread is active.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Returns the total number of [`InputCommand`]s dispatched since start.
    pub fn events_dispatched(&self) -> u64 {
        self.dispatched_count.load(Ordering::Relaxed)
    }
}

impl Drop for KeymapperEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Sleeps for `duration` in small increments so `running` can interrupt long waits.
fn sleep_interruptible(duration: Duration, running: &AtomicBool) {
    let chunk = Duration::from_millis(10);
    let mut remaining = duration;
    while !remaining.is_zero() && running.load(Ordering::Acquire) {
        let step = remaining.min(chunk);
        thread::sleep(step);
        remaining = remaining.saturating_sub(step);
    }
}

use androplay_platform::is_vk_down;

/// Compiled tap or swipe trigger bound to a Win32 virtual-key code.
#[derive(Debug, Clone)]
struct EdgeTrigger {
    vk: u16,
    command: InputCommand,
}

/// Compiled macro trigger bound to a Win32 virtual-key code.
#[derive(Debug, Clone)]
struct MacroTrigger {
    vk: u16,
    repeat_count: u32,
    steps: Vec<MacroStep>,
}

/// In-flight macro execution state machine for non-blocking `Wait` steps.
#[derive(Debug, Clone)]
struct ActiveMacro {
    steps: Vec<MacroStep>,
    repeat_remaining: u32,
    step_index: usize,
    wait_until: Option<Instant>,
}

/// Compiled WASD joystick binding with its four virtual-key codes and state tracker.
#[derive(Debug, Clone)]
struct WasdBinding {
    up_vk: u16,
    down_vk: u16,
    left_vk: u16,
    right_vk: u16,
    tracker: WasdStateTracker,
    continuous: ContinuousJoystickTracker,
}

/// Compiled aimed skill-shot binding with its trigger key and continuous touch tracker.
#[derive(Debug, Clone)]
struct SkillShotBinding {
    vk: u16,
    origin: NormPos,
    max_radius: f32,
    continuous: ContinuousJoystickTracker,
}

/// Compiled aim-pan / camera-look binding with toggle key and continuous touch tracker.
#[derive(Debug, Clone)]
struct AimPanBinding {
    vk: u16,
    sensitivity: f32,
    anchor: NormPos,
    toggled: bool,
    continuous: ContinuousJoystickTracker,
}

/// Base normalized pan radius around `anchor` when `AimPan` sensitivity is `1.0`.
const AIM_PAN_BASE_RADIUS: f32 = 0.15;

/// Stateful key-edge, gamepad, and WASD joystick processor decoupled from Win32
/// and threads for deterministic unit testing.
struct KeymapperProcessor {
    screen_width: u32,
    screen_height: u32,
    edge_triggers: Vec<EdgeTrigger>,
    macro_triggers: Vec<MacroTrigger>,
    active_macros: Vec<ActiveMacro>,
    wasd_bindings: Vec<WasdBinding>,
    skill_shots: Vec<SkillShotBinding>,
    aim_pans: Vec<AimPanBinding>,
    prev_keys: HashMap<u16, bool>,
    gamepad_enabled: bool,
    left_stick_to_wasd: bool,
    aim_sensitivity: f32,
    invert_y: bool,
    gamepad_bindings: Vec<(GamepadButton, u16)>,
    prev_gamepad_mask: u16,
}

impl KeymapperProcessor {
    /// Builds a [`KeymapperProcessor`] from a [`GameInputProfile`] and target viewport size.
    fn from_profile(profile: &GameInputProfile, screen_width: u32, screen_height: u32) -> Self {
        let mut edge_triggers = Vec::new();
        let mut macro_triggers = Vec::new();
        let mut wasd_bindings = Vec::new();
        let mut skill_shots = Vec::new();
        let mut aim_pans = Vec::new();
        let mut prev_keys = HashMap::new();
        let mut gamepad_bindings = Vec::new();

        for node in &profile.nodes {
            match node {
                KeyBindNode::Tap { key, pos, .. } => {
                    if let Some(vk) = Win32SendInputHelper::key_name_to_vk(key) {
                        let (x, y) = pos.to_pixels(screen_width, screen_height);
                        edge_triggers.push(EdgeTrigger {
                            vk,
                            command: InputCommand::TapPx(x, y),
                        });
                        prev_keys.insert(vk, false);
                    } else {
                        warn!(key = %key, "ignoring Tap binding with unknown key name");
                    }
                }
                KeyBindNode::Swipe {
                    key,
                    start,
                    end,
                    duration_ms,
                    ..
                } => {
                    if let Some(vk) = Win32SendInputHelper::key_name_to_vk(key) {
                        let (x1, y1) = start.to_pixels(screen_width, screen_height);
                        let (x2, y2) = end.to_pixels(screen_width, screen_height);
                        edge_triggers.push(EdgeTrigger {
                            vk,
                            command: InputCommand::SwipePx(x1, y1, x2, y2, *duration_ms),
                        });
                        prev_keys.insert(vk, false);
                    } else {
                        warn!(key = %key, "ignoring Swipe binding with unknown key name");
                    }
                }
                KeyBindNode::WasdJoystick {
                    up,
                    down,
                    left,
                    right,
                    ..
                } => {
                    if let (
                        Some(up_vk),
                        Some(down_vk),
                        Some(left_vk),
                        Some(right_vk),
                        Some(tracker),
                    ) = (
                        Win32SendInputHelper::key_name_to_vk(up),
                        Win32SendInputHelper::key_name_to_vk(down),
                        Win32SendInputHelper::key_name_to_vk(left),
                        Win32SendInputHelper::key_name_to_vk(right),
                        WasdStateTracker::from_node(node),
                    ) {
                        for vk in [up_vk, down_vk, left_vk, right_vk] {
                            prev_keys.insert(vk, false);
                        }
                        wasd_bindings.push(WasdBinding {
                            up_vk,
                            down_vk,
                            left_vk,
                            right_vk,
                            tracker,
                            continuous: ContinuousJoystickTracker::new(),
                        });
                    } else {
                        warn!("ignoring WasdJoystick binding with unknown directional key name");
                    }
                }
                KeyBindNode::SkillShot {
                    key,
                    origin,
                    max_radius,
                    ..
                } => {
                    if let Some(vk) = Win32SendInputHelper::key_name_to_vk(key) {
                        prev_keys.insert(vk, false);
                        skill_shots.push(SkillShotBinding {
                            vk,
                            origin: *origin,
                            max_radius: *max_radius,
                            continuous: ContinuousJoystickTracker::new(),
                        });
                    } else {
                        warn!(key = %key, "ignoring SkillShot binding with unknown key name");
                    }
                }
                KeyBindNode::AimPan {
                    toggle_key,
                    sensitivity,
                    anchor,
                } => {
                    if let Some(vk) = Win32SendInputHelper::key_name_to_vk(toggle_key) {
                        prev_keys.insert(vk, false);
                        aim_pans.push(AimPanBinding {
                            vk,
                            sensitivity: *sensitivity,
                            anchor: *anchor,
                            toggled: false,
                            continuous: ContinuousJoystickTracker::new(),
                        });
                    } else {
                        warn!(key = %toggle_key, "ignoring AimPan binding with unknown toggle key name");
                    }
                }
            }
        }

        for macro_seq in &profile.macros {
            if let Some(trigger) = compile_macro(macro_seq) {
                prev_keys.insert(trigger.vk, false);
                macro_triggers.push(trigger);
            }
        }

        for bind in &profile.gamepad_bindings {
            if let Some(vk) = Win32SendInputHelper::key_name_to_vk(&bind.target_key) {
                gamepad_bindings.push((bind.button, vk));
            } else {
                warn!(
                    button = ?bind.button,
                    target_key = %bind.target_key,
                    "ignoring GamepadBind with unknown target key name"
                );
            }
        }

        Self {
            screen_width,
            screen_height,
            edge_triggers,
            macro_triggers,
            active_macros: Vec::new(),
            wasd_bindings,
            skill_shots,
            aim_pans,
            prev_keys,
            gamepad_enabled: profile.gamepad_enabled,
            left_stick_to_wasd: profile.left_stick_to_wasd,
            aim_sensitivity: profile.aim_sensitivity,
            invert_y: profile.invert_y,
            gamepad_bindings,
            prev_gamepad_mask: 0,
        }
    }

    /// Evaluates one keyboard-only poll tick against `is_down`.
    #[cfg(test)]
    fn poll_once(
        &mut self,
        is_down: &dyn Fn(u16) -> bool,
        dispatcher: &dyn InputDispatcher,
        sleep_fn: impl Fn(Duration),
    ) -> u64 {
        self.poll_once_with_gamepad(is_down, None, dispatcher, sleep_fn)
    }

    /// Evaluates one poll tick against `is_down` and an optional [`GamepadSnapshot`],
    /// dispatches any triggered commands, and returns the number of commands dispatched.
    fn poll_once_with_gamepad(
        &mut self,
        is_down: &dyn Fn(u16) -> bool,
        gamepad: Option<&GamepadSnapshot>,
        dispatcher: &dyn InputDispatcher,
        _sleep_fn: impl Fn(Duration),
    ) -> u64 {
        let mut current_keys: HashMap<u16, bool> = HashMap::with_capacity(self.prev_keys.len());
        let mut rising_edges: HashMap<u16, bool> = HashMap::with_capacity(self.prev_keys.len());

        for (&vk, &was_down) in &self.prev_keys {
            let now_down = is_down(vk);
            current_keys.insert(vk, now_down);
            rising_edges.insert(vk, !was_down && now_down);
        }

        if self.gamepad_enabled {
            if let Some(gp) = gamepad.filter(|g| g.connected) {
                for &(button, vk) in &self.gamepad_bindings {
                    let was_btn = is_button_pressed(self.prev_gamepad_mask, button);
                    let now_btn = is_button_pressed(gp.buttons_mask, button);
                    if now_btn {
                        current_keys.insert(vk, true);
                    }
                    if !was_btn && now_btn {
                        rising_edges.insert(vk, true);
                    }
                }
                self.prev_gamepad_mask = gp.buttons_mask;
            } else {
                self.prev_gamepad_mask = 0;
            }
        }

        let mut dispatched = 0u64;

        for trigger in &self.edge_triggers {
            if rising_edges.get(&trigger.vk).copied().unwrap_or(false) {
                if let Err(err) = dispatcher.dispatch(&trigger.command) {
                    warn!(error = %err, "failed to dispatch edge trigger command");
                } else {
                    dispatched += 1;
                }
            }
        }

        for macro_trigger in &self.macro_triggers {
            if rising_edges
                .get(&macro_trigger.vk)
                .copied()
                .unwrap_or(false)
                && macro_trigger.repeat_count > 0
                && !macro_trigger.steps.is_empty()
            {
                self.active_macros.push(ActiveMacro {
                    steps: macro_trigger.steps.clone(),
                    repeat_remaining: macro_trigger.repeat_count,
                    step_index: 0,
                    wait_until: None,
                });
            }
        }

        let now = Instant::now();
        self.active_macros.retain_mut(|active| {
            let (count, completed) = advance_active_macro(
                active,
                self.screen_width,
                self.screen_height,
                dispatcher,
                now,
            );
            dispatched += count;
            !completed
        });

        let min_dim = self.screen_width.min(self.screen_height) as f32;
        let stick_active = self.gamepad_enabled
            && self.left_stick_to_wasd
            && gamepad
                .filter(|g| g.connected && (g.left_x != 0.0 || g.left_y != 0.0))
                .is_some();

        for wasd in &mut self.wasd_bindings {
            let pairs = [
                (wasd.up_vk, wasd.tracker.up_key.clone()),
                (wasd.down_vk, wasd.tracker.down_key.clone()),
                (wasd.left_vk, wasd.tracker.left_key.clone()),
                (wasd.right_vk, wasd.tracker.right_key.clone()),
            ];
            for (vk, key_name) in pairs {
                let was_down = self.prev_keys.get(&vk).copied().unwrap_or(false);
                let now_down = current_keys.get(&vk).copied().unwrap_or(false);
                if was_down != now_down {
                    wasd.tracker.handle_key(&key_name, now_down);
                }
            }

            let center = wasd
                .tracker
                .center
                .to_pixels(self.screen_width, self.screen_height);
            let dir = if stick_active {
                let gp = gamepad.expect("stick_active guarantees Some(gamepad)");
                Some((gp.left_x, -gp.left_y))
            } else {
                wasd.tracker.direction_vector()
            };
            let next_target = dir.map(|(dx, dy)| {
                let dx_px = dx * wasd.tracker.radius * min_dim;
                let dy_px = dy * wasd.tracker.radius * min_dim;
                let tx = (center.0 as f32 + dx_px)
                    .round()
                    .clamp(0.0, self.screen_width as f32) as u32;
                let ty = (center.1 as f32 + dy_px)
                    .round()
                    .clamp(0.0, self.screen_height as f32) as u32;
                (tx, ty)
            });

            for cmd in wasd.continuous.update(center, next_target) {
                if let Err(err) = dispatcher.dispatch(&cmd) {
                    warn!(error = %err, "failed to dispatch WASD joystick motion");
                } else {
                    dispatched += 1;
                }
            }
        }

        let right_stick = if self.gamepad_enabled {
            gamepad
                .filter(|g| g.connected && (g.right_x != 0.0 || g.right_y != 0.0))
                .map(|g| (g.right_x, g.right_y))
        } else {
            None
        };
        let skill_dir = right_stick
            .map(|(rx, ry)| (rx, -ry))
            .or_else(|| {
                if stick_active {
                    gamepad.map(|g| (g.left_x, -g.left_y))
                } else {
                    None
                }
            })
            .or_else(|| {
                self.wasd_bindings
                    .iter()
                    .find_map(|w| w.tracker.direction_vector())
            });

        for skill in &mut self.skill_shots {
            let now_down = current_keys.get(&skill.vk).copied().unwrap_or(false);
            let origin_px = skill
                .origin
                .to_pixels(self.screen_width, self.screen_height);
            let target = if now_down {
                let (dx, dy) = skill_dir.unwrap_or((0.0, 0.0));
                let tx = (origin_px.0 as f32 + dx * skill.max_radius * min_dim)
                    .round()
                    .clamp(0.0, self.screen_width as f32) as u32;
                let ty = (origin_px.1 as f32 + dy * skill.max_radius * min_dim)
                    .round()
                    .clamp(0.0, self.screen_height as f32) as u32;
                Some((tx, ty))
            } else {
                None
            };
            for cmd in skill.continuous.update(origin_px, target) {
                if let Err(err) = dispatcher.dispatch(&cmd) {
                    warn!(error = %err, "failed to dispatch SkillShot motion");
                } else {
                    dispatched += 1;
                }
            }
        }

        let y_sign = if self.invert_y { 1.0 } else { -1.0 };
        for aim in &mut self.aim_pans {
            if rising_edges.get(&aim.vk).copied().unwrap_or(false) {
                aim.toggled = !aim.toggled;
            }
            let anchor_px = aim.anchor.to_pixels(self.screen_width, self.screen_height);
            let target = if aim.toggled || right_stick.is_some() {
                let (rx, ry) = right_stick.unwrap_or((0.0, 0.0));
                let eff_sens = (aim.sensitivity * self.aim_sensitivity).max(0.0);
                let dx_px = rx * AIM_PAN_BASE_RADIUS * eff_sens * min_dim;
                let dy_px = ry * y_sign * AIM_PAN_BASE_RADIUS * eff_sens * min_dim;
                let tx = (anchor_px.0 as f32 + dx_px)
                    .round()
                    .clamp(0.0, self.screen_width as f32) as u32;
                let ty = (anchor_px.1 as f32 + dy_px)
                    .round()
                    .clamp(0.0, self.screen_height as f32) as u32;
                Some((tx, ty))
            } else {
                None
            };
            for cmd in aim.continuous.update(anchor_px, target) {
                if let Err(err) = dispatcher.dispatch(&cmd) {
                    warn!(error = %err, "failed to dispatch AimPan motion");
                } else {
                    dispatched += 1;
                }
            }
        }

        self.prev_keys = current_keys;
        dispatched
    }

    /// Releases any active WASD / virtual joystick touches so stopping the keymapper
    /// never leaves a virtual finger stuck down on the device.
    pub fn release_active_touches(&mut self, dispatcher: &dyn InputDispatcher) -> u64 {
        let mut dispatched = 0u64;
        for wasd in &mut self.wasd_bindings {
            for key_name in [
                wasd.tracker.up_key.clone(),
                wasd.tracker.down_key.clone(),
                wasd.tracker.left_key.clone(),
                wasd.tracker.right_key.clone(),
            ] {
                wasd.tracker.handle_key(&key_name, false);
            }
            let center = wasd
                .tracker
                .center
                .to_pixels(self.screen_width, self.screen_height);
            for cmd in wasd.continuous.update(center, None) {
                if let Err(err) = dispatcher.dispatch(&cmd) {
                    warn!(error = %err, "failed to release WASD joystick touch on stop");
                } else {
                    dispatched += 1;
                }
            }
        }
        for skill in &mut self.skill_shots {
            let origin_px = skill
                .origin
                .to_pixels(self.screen_width, self.screen_height);
            for cmd in skill.continuous.update(origin_px, None) {
                if let Err(err) = dispatcher.dispatch(&cmd) {
                    warn!(error = %err, "failed to release SkillShot touch on stop");
                } else {
                    dispatched += 1;
                }
            }
        }
        for aim in &mut self.aim_pans {
            aim.toggled = false;
            let anchor_px = aim.anchor.to_pixels(self.screen_width, self.screen_height);
            for cmd in aim.continuous.update(anchor_px, None) {
                if let Err(err) = dispatcher.dispatch(&cmd) {
                    warn!(error = %err, "failed to release AimPan touch on stop");
                } else {
                    dispatched += 1;
                }
            }
        }
        self.prev_keys.clear();
        dispatched
    }
}

fn compile_macro(macro_seq: &MacroSequence) -> Option<MacroTrigger> {
    let Some(vk) = Win32SendInputHelper::key_name_to_vk(&macro_seq.trigger_key) else {
        warn!(
            macro_name = %macro_seq.name,
            key = %macro_seq.trigger_key,
            "ignoring MacroSequence with unknown trigger key"
        );
        return None;
    };

    Some(MacroTrigger {
        vk,
        repeat_count: macro_seq.repeat_count,
        steps: macro_seq.steps.clone(),
    })
}

fn advance_active_macro(
    active: &mut ActiveMacro,
    screen_width: u32,
    screen_height: u32,
    dispatcher: &dyn InputDispatcher,
    now: Instant,
) -> (u64, bool) {
    if let Some(until) = active.wait_until {
        if now < until {
            return (0, false);
        }
        active.wait_until = None;
    }

    let mut dispatched = 0u64;
    while active.repeat_remaining > 0 {
        while active.step_index < active.steps.len() {
            let step = &active.steps[active.step_index];
            active.step_index += 1;
            match step {
                MacroStep::Tap { pos } => {
                    let (x, y) = norm_to_px(*pos, screen_width, screen_height);
                    if dispatch_logged(dispatcher, &InputCommand::TapPx(x, y)) {
                        dispatched += 1;
                    }
                }
                MacroStep::Swipe {
                    start,
                    end,
                    duration_ms,
                } => {
                    let (x1, y1) = norm_to_px(*start, screen_width, screen_height);
                    let (x2, y2) = norm_to_px(*end, screen_width, screen_height);
                    if dispatch_logged(
                        dispatcher,
                        &InputCommand::SwipePx(x1, y1, x2, y2, *duration_ms),
                    ) {
                        dispatched += 1;
                    }
                }
                MacroStep::KeyPress { key } => {
                    if dispatch_logged(dispatcher, &InputCommand::KeyEvent(key.clone(), true)) {
                        dispatched += 1;
                    }
                    // Key-up (`false`) is ignored by `adb shell input keyevent`; do not count it.
                    let _ =
                        dispatch_logged(dispatcher, &InputCommand::KeyEvent(key.clone(), false));
                }
                MacroStep::Wait { ms } => {
                    active.wait_until = Some(now + Duration::from_millis(*ms as u64));
                    return (dispatched, false);
                }
            }
        }

        active.repeat_remaining -= 1;
        if active.repeat_remaining > 0 {
            active.step_index = 0;
        }
    }

    (dispatched, true)
}

fn norm_to_px(pos: NormPos, width: u32, height: u32) -> (u32, u32) {
    pos.to_pixels(width, height)
}

fn dispatch_logged(dispatcher: &dyn InputDispatcher, cmd: &InputCommand) -> bool {
    match dispatcher.dispatch(cmd) {
        Ok(()) => true,
        Err(err) => {
            warn!(error = %err, "failed to dispatch macro command");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatcher::{InputError, MotionAction};
    use crate::profile::archero2_default_profile;
    use std::cell::RefCell;
    use std::collections::HashSet;
    use uuid::Uuid;

    #[derive(Default)]
    struct MockDispatcher {
        commands: RefCell<Vec<InputCommand>>,
    }

    impl MockDispatcher {
        fn take(&self) -> Vec<InputCommand> {
            self.commands.borrow_mut().drain(..).collect()
        }
    }

    impl InputDispatcher for MockDispatcher {
        fn dispatch(&self, cmd: &InputCommand) -> Result<(), InputError> {
            self.commands.borrow_mut().push(cmd.clone());
            Ok(())
        }
    }

    #[test]
    fn keymapper_engine_start_stop_and_drop_lifecycle() {
        let profile = archero2_default_profile();
        let mut engine = KeymapperEngine::start(
            profile,
            PathBuf::from("adb"),
            "127.0.0.1:5555".to_string(),
            1080,
            1920,
        )
        .expect("engine should start");

        assert!(engine.is_running());
        assert_eq!(engine.events_dispatched(), 0);

        engine.stop();
        assert!(!engine.is_running());

        // Calling stop again is a safe no-op.
        engine.stop();
        assert!(!engine.is_running());
    }

    #[test]
    fn keymapper_engine_rejects_zero_screen_dimensions() {
        let profile = archero2_default_profile();
        let err = KeymapperEngine::start(profile, PathBuf::from("adb"), String::new(), 0, 1920)
            .err()
            .expect("zero width should fail");
        assert!(err.to_string().contains("non-zero"));
    }

    #[test]
    fn keymapper_engine_start_multi_validates_serials_and_lifecycle() {
        let profile = archero2_default_profile();
        let err = KeymapperEngine::start_multi(
            profile.clone(),
            PathBuf::from("adb"),
            Vec::new(),
            1080,
            1920,
        )
        .err()
        .expect("empty serials should fail");
        assert!(err.to_string().contains("serial"));

        let mut engine = KeymapperEngine::start_multi(
            profile,
            PathBuf::from("adb"),
            vec!["127.0.0.1:5555".to_string(), "127.0.0.1:5557".to_string()],
            1080,
            1920,
        )
        .expect("multi-target engine should start");
        assert!(engine.is_running());
        engine.stop();
        assert!(!engine.is_running());
    }

    #[test]
    fn edge_trigger_fires_once_on_key_down_and_resets_on_release() {
        let mut profile = archero2_default_profile();
        profile.macros.push(MacroSequence {
            id: Uuid::new_v4(),
            name: "Combo".to_string(),
            trigger_key: "F1".to_string(),
            repeat_count: 2,
            steps: vec![
                MacroStep::Tap {
                    pos: NormPos::new(0.25, 0.5),
                },
                MacroStep::Wait { ms: 10 },
            ],
        });

        let mut processor = KeymapperProcessor::from_profile(&profile, 1000, 2000);
        let dispatcher = MockDispatcher::default();
        let q_vk = Win32SendInputHelper::key_name_to_vk("Q").unwrap();
        let space_vk = Win32SendInputHelper::key_name_to_vk("Space").unwrap();
        let f1_vk = Win32SendInputHelper::key_name_to_vk("F1").unwrap();

        // Tick 1: press Q (Tap) and Space (Swipe).
        let pressed: HashSet<u16> = [q_vk, space_vk].into_iter().collect();
        let count = processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {});
        assert_eq!(count, 2);
        let cmds = dispatcher.take();
        assert_eq!(
            cmds,
            vec![
                InputCommand::TapPx(840, 1520),
                InputCommand::SwipePx(500, 1560, 500, 1200, 80),
            ]
        );

        // Tick 2: keep Q and Space held — must NOT re-fire.
        let count = processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {});
        assert_eq!(count, 0);
        assert!(dispatcher.take().is_empty());

        // Tick 3: release Q, keep Space held.
        let pressed: HashSet<u16> = [space_vk].into_iter().collect();
        let count = processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {});
        assert_eq!(count, 0);

        // Tick 4: press Q again and trigger F1 macro (repeat_count = 2 -> first tap now, second after 10ms wait).
        let pressed: HashSet<u16> = [q_vk, space_vk, f1_vk].into_iter().collect();
        let count = processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {});
        assert_eq!(count, 2);
        let cmds = dispatcher.take();
        assert_eq!(
            cmds,
            vec![
                InputCommand::TapPx(840, 1520),
                InputCommand::TapPx(250, 1000),
            ]
        );

        // Tick 5: after the 10ms wait elapses, the second repeat fires.
        std::thread::sleep(Duration::from_millis(15));
        let count = processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {});
        assert_eq!(count, 1);
        assert_eq!(dispatcher.take(), vec![InputCommand::TapPx(250, 1000)]);
    }

    #[test]
    fn macro_wait_is_non_blocking_and_allows_wasd_polling_while_waiting() {
        let mut profile = archero2_default_profile();
        profile.macros.push(MacroSequence {
            id: Uuid::new_v4(),
            name: "DelayedCombo".to_string(),
            trigger_key: "F1".to_string(),
            repeat_count: 1,
            steps: vec![
                MacroStep::Tap {
                    pos: NormPos::new(0.25, 0.5),
                },
                MacroStep::Wait { ms: 60 },
                MacroStep::Tap {
                    pos: NormPos::new(0.75, 0.5),
                },
            ],
        });

        let mut processor = KeymapperProcessor::from_profile(&profile, 1000, 1000);
        let dispatcher = MockDispatcher::default();
        let f1_vk = Win32SendInputHelper::key_name_to_vk("F1").unwrap();
        let w_vk = Win32SendInputHelper::key_name_to_vk("W").unwrap();

        // Tick 1: trigger F1 macro; must return immediately without sleeping 60ms.
        let start = Instant::now();
        let count = processor.poll_once(&|vk| vk == f1_vk, &dispatcher, |_| {
            panic!("sleep_fn must not be called")
        });
        assert!(start.elapsed() < Duration::from_millis(40));
        assert_eq!(count, 1);
        assert_eq!(dispatcher.take(), vec![InputCommand::TapPx(250, 500)]);

        // Tick 2: intermediate tick before 60ms elapses; WASD polling still works.
        let count = processor.poll_once(&|vk| vk == w_vk, &dispatcher, |_| {
            panic!("sleep_fn must not be called")
        });
        assert_eq!(count, 2);
        assert_eq!(
            dispatcher.take(),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 500, 780),
                InputCommand::MotionPx(MotionAction::Move, 500, 660),
            ]
        );

        // Tick 3: once 60ms have elapsed, the post-wait step dispatches.
        std::thread::sleep(Duration::from_millis(65));
        let count = processor.poll_once(&|vk| vk == w_vk, &dispatcher, |_| {
            panic!("sleep_fn must not be called")
        });
        assert_eq!(count, 1);
        assert_eq!(dispatcher.take(), vec![InputCommand::TapPx(750, 500)]);

        // Tick 4: macro is finished; no further dispatches.
        let count = processor.poll_once(&|vk| vk == w_vk, &dispatcher, |_| {
            panic!("sleep_fn must not be called")
        });
        assert_eq!(count, 0);
        assert!(dispatcher.take().is_empty());
    }

    #[test]
    fn wasd_joystick_dispatches_on_direction_changes_without_spam() {
        let profile = archero2_default_profile();
        let mut processor = KeymapperProcessor::from_profile(&profile, 1000, 1000);
        let dispatcher = MockDispatcher::default();

        let w_vk = Win32SendInputHelper::key_name_to_vk("W").unwrap();
        let d_vk = Win32SendInputHelper::key_name_to_vk("D").unwrap();

        // Tick 1: press W -> Down at center (500, 780) then Move to up (500, 660).
        let pressed: HashSet<u16> = [w_vk].into_iter().collect();
        assert_eq!(
            processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {}),
            2
        );
        assert_eq!(
            dispatcher.take(),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 500, 780),
                InputCommand::MotionPx(MotionAction::Move, 500, 660),
            ]
        );

        // Tick 2: W still held -> no duplicate motion events.
        assert_eq!(
            processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {}),
            0
        );
        assert!(dispatcher.take().is_empty());

        // Tick 3: W + D held -> Move to diagonal.
        let pressed: HashSet<u16> = [w_vk, d_vk].into_iter().collect();
        assert_eq!(
            processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {}),
            1
        );
        let cmds = dispatcher.take();
        assert_eq!(cmds.len(), 1);
        assert!(matches!(
            cmds[0],
            InputCommand::MotionPx(MotionAction::Move, _, _)
        ));

        // Tick 4: all released -> Up at last active touch.
        let pressed: HashSet<u16> = HashSet::new();
        assert_eq!(
            processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {}),
            1
        );
        let cmds = dispatcher.take();
        assert_eq!(cmds.len(), 1);
        assert!(matches!(
            cmds[0],
            InputCommand::MotionPx(MotionAction::Up, _, _)
        ));

        // Tick 5: still neutral -> no extra Up.
        assert_eq!(
            processor.poll_once(&|vk| pressed.contains(&vk), &dispatcher, |_| {}),
            0
        );
        assert!(dispatcher.take().is_empty());
    }

    #[test]
    fn gamepad_left_stick_and_button_bindings_dispatch_without_spam() {
        use crate::gamepad::button_bitmask;

        let profile = archero2_default_profile();
        let mut processor = KeymapperProcessor::from_profile(&profile, 1000, 1000);
        let dispatcher = MockDispatcher::default();

        // Tick 1: press A (mapped to Q -> Tap(840, 760)) and push left stick up (0, 1).
        let snap1 = GamepadSnapshot {
            slot: 0,
            connected: true,
            buttons_mask: button_bitmask(GamepadButton::A),
            left_x: 0.0,
            left_y: 1.0,
            ..Default::default()
        };
        let count = processor.poll_once_with_gamepad(&|_| false, Some(&snap1), &dispatcher, |_| {});
        assert_eq!(count, 3);
        assert_eq!(
            dispatcher.take(),
            vec![
                InputCommand::TapPx(840, 760),
                InputCommand::MotionPx(MotionAction::Down, 500, 780),
                InputCommand::MotionPx(MotionAction::Move, 500, 660),
            ]
        );

        // Tick 2: same button & stick held -> no duplicate events.
        let count = processor.poll_once_with_gamepad(&|_| false, Some(&snap1), &dispatcher, |_| {});
        assert_eq!(count, 0);
        assert!(dispatcher.take().is_empty());

        // Tick 3: release A and center stick -> Up at (500, 660).
        let snap2 = GamepadSnapshot {
            slot: 0,
            connected: true,
            ..Default::default()
        };
        let count = processor.poll_once_with_gamepad(&|_| false, Some(&snap2), &dispatcher, |_| {});
        assert_eq!(count, 1);
        assert_eq!(
            dispatcher.take(),
            vec![InputCommand::MotionPx(MotionAction::Up, 500, 660)]
        );
    }

    #[test]
    fn wasd_joystick_circular_scaling_on_16_9_screen() {
        let mut profile = archero2_default_profile();
        profile.nodes = vec![KeyBindNode::WasdJoystick {
            up: "W".to_string(),
            down: "S".to_string(),
            left: "A".to_string(),
            right: "D".to_string(),
            center: NormPos::new(0.5, 0.5),
            radius: 0.10,
        }];
        let mut processor = KeymapperProcessor::from_profile(&profile, 1920, 1080);
        let dispatcher = MockDispatcher::default();

        let d_vk = Win32SendInputHelper::key_name_to_vk("D").unwrap();
        let w_vk = Win32SendInputHelper::key_name_to_vk("W").unwrap();

        // Right (D): min_dim = 1080, offset = 0.10 * 1080 = 108 px in X (not 192 px).
        let count = processor.poll_once(&|vk| vk == d_vk, &dispatcher, |_| {});
        assert_eq!(count, 2);
        assert_eq!(
            dispatcher.take(),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 960, 540),
                InputCommand::MotionPx(MotionAction::Move, 1068, 540),
            ]
        );

        // Up (W): offset = -108 px in Y.
        let count = processor.poll_once(&|vk| vk == w_vk, &dispatcher, |_| {});
        assert_eq!(count, 1);
        assert_eq!(
            dispatcher.take(),
            vec![InputCommand::MotionPx(MotionAction::Move, 960, 432)]
        );
    }

    #[test]
    fn gamepad_dpad_bindings_drive_wasd_joystick() {
        use crate::gamepad::button_bitmask;
        use crate::profile::GamepadBind;

        let mut profile = archero2_default_profile();
        profile.gamepad_bindings.push(GamepadBind {
            button: GamepadButton::DPadUp,
            target_key: "W".to_string(),
            label: "Up".to_string(),
        });
        let mut processor = KeymapperProcessor::from_profile(&profile, 1000, 1000);
        let dispatcher = MockDispatcher::default();

        let snap_down = GamepadSnapshot {
            slot: 0,
            connected: true,
            buttons_mask: button_bitmask(GamepadButton::DPadUp),
            ..Default::default()
        };
        let count =
            processor.poll_once_with_gamepad(&|_| false, Some(&snap_down), &dispatcher, |_| {});
        assert_eq!(count, 2);
        assert_eq!(
            dispatcher.take(),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 500, 780),
                InputCommand::MotionPx(MotionAction::Move, 500, 660),
            ]
        );

        // Release DPadUp -> emits Up.
        let snap_up = GamepadSnapshot {
            slot: 0,
            connected: true,
            ..Default::default()
        };
        let count =
            processor.poll_once_with_gamepad(&|_| false, Some(&snap_up), &dispatcher, |_| {});
        assert_eq!(count, 1);
        assert_eq!(
            dispatcher.take(),
            vec![InputCommand::MotionPx(MotionAction::Up, 500, 660)]
        );
    }

    #[test]
    fn skill_shot_drags_toward_right_stick_and_releases_on_key_up() {
        let mut profile = archero2_default_profile();
        profile.nodes = vec![KeyBindNode::SkillShot {
            key: "E".to_string(),
            origin: NormPos::new(0.8, 0.8),
            max_radius: 0.1,
            label: "Ultimate".to_string(),
        }];
        let mut processor = KeymapperProcessor::from_profile(&profile, 1000, 1000);
        let dispatcher = MockDispatcher::default();
        let e_vk = Win32SendInputHelper::key_name_to_vk("E").unwrap();

        let snap = GamepadSnapshot {
            slot: 0,
            connected: true,
            right_x: 1.0,
            right_y: 0.0,
            ..Default::default()
        };
        let count =
            processor.poll_once_with_gamepad(&|vk| vk == e_vk, Some(&snap), &dispatcher, |_| {});
        // SkillShot emits Down(800, 800) + Move(900, 800)
        assert_eq!(count, 2);
        assert_eq!(
            dispatcher.take(),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 800, 800),
                InputCommand::MotionPx(MotionAction::Move, 900, 800),
            ]
        );

        // Release E -> Up(900, 800)
        let count = processor.poll_once_with_gamepad(&|_| false, Some(&snap), &dispatcher, |_| {});
        assert_eq!(count, 1);
        assert_eq!(
            dispatcher.take(),
            vec![InputCommand::MotionPx(MotionAction::Up, 900, 800)]
        );
    }

    #[test]
    fn aim_pan_tracks_right_stick_with_sensitivity_and_invert_y() {
        let mut profile = crate::profile::fps_shooter_preset();
        profile.aim_sensitivity = 1.0;
        profile.invert_y = true;
        let mut processor = KeymapperProcessor::from_profile(&profile, 1000, 1000);
        let dispatcher = MockDispatcher::default();

        // Anchor is (680, 500), AIM_PAN_BASE_RADIUS = 0.15 -> 150 px at sens 1.0.
        let snap = GamepadSnapshot {
            slot: 0,
            connected: true,
            right_x: 0.0,
            right_y: 1.0,
            ..Default::default()
        };
        let count = processor.poll_once_with_gamepad(&|_| false, Some(&snap), &dispatcher, |_| {});
        assert_eq!(count, 2);
        assert_eq!(
            dispatcher.take(),
            vec![
                InputCommand::MotionPx(MotionAction::Down, 680, 500),
                InputCommand::MotionPx(MotionAction::Move, 680, 650),
            ]
        );

        // Center right stick -> Up(680, 650).
        let neutral = GamepadSnapshot {
            slot: 0,
            connected: true,
            ..Default::default()
        };
        let count =
            processor.poll_once_with_gamepad(&|_| false, Some(&neutral), &dispatcher, |_| {});
        assert_eq!(count, 1);
        assert_eq!(
            dispatcher.take(),
            vec![InputCommand::MotionPx(MotionAction::Up, 680, 650)]
        );
    }
}
