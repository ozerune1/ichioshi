//! Controllers' input (gilrs, on a thread of its own): buttons pressed;
//! the d-pad and left stick as ways to go, again and again while held; the
//! right stick as scrolling; and which kind of controller was used last
//! (`crate::controller`), for the buttons' names. What each does:
//! gui/controller.rs.

use std::time::{Duration, Instant};

use super::nav::Dir;
use crate::controller::Family;

/// A button, by where it is: `South` is the bottom one of the four on the
/// right (an Xbox's A, a PlayStation's ✕, a Nintendo's B), whatever it's
/// called.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    South,
    East,
    West,
    North,
    /// The bumpers (LB, L1, L) and triggers (LT, L2, ZL).
    L1,
    R1,
    L2,
    R2,
    /// The right menu button (Menu, Options, +) and the left (View,
    /// Create, −).
    Start,
    Select,
    /// The sticks, pressed in.
    L3,
    R3,
}

/// What a controller did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Press(Button),
    /// The d-pad or left stick pushed (and again while held).
    Move(Dir),
    /// The right stick held over: scroll by this much (points).
    Scroll(f32, f32),
    /// The controller used from now on is of this kind.
    Family(Family),
}

/// A controller's button or d-pad direction, held or let go; a stick's
/// axis moved (-1 to 1; up is positive).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Raw {
    Down(Key),
    Up(Key),
    Axis(Stick, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Button(Button),
    Pad(Dir),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stick {
    LeftX,
    LeftY,
    RightX,
    RightY,
}

/// A way held goes again after this, then every `REPEAT`.
const FIRST_REPEAT: Duration = Duration::from_millis(380);
const REPEAT: Duration = Duration::from_millis(90);
/// The left stick counts as pushed past this, and let go under `STICK_OFF`.
const STICK_ON: f32 = 0.55;
const STICK_OFF: f32 = 0.35;
/// The right stick scrolls past this, up to `SCROLL_SPEED` points a second
/// (pushed all the way), a step every `SCROLL_EVERY`.
const SCROLL_DEAD: f32 = 0.2;
const SCROLL_SPEED: f32 = 1600.0;
const SCROLL_EVERY: Duration = Duration::from_millis(33);

/// Turns a controller's raw events into [`Input`]s: repeats for ways held,
/// the left stick as a d-pad, the right as scrolling.
#[derive(Debug)]
pub(super) struct Reader {
    /// The d-pad's ways held, the latest last.
    pad: Vec<Dir>,
    /// The left stick's way, and its position.
    stick: Option<Dir>,
    left: (f32, f32),
    right: (f32, f32),
    /// The way repeating, and when it next goes.
    repeat: Option<(Dir, Instant)>,
    scrolled: Instant,
}

impl Reader {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            pad: Vec::new(),
            stick: None,
            left: (0.0, 0.0),
            right: (0.0, 0.0),
            repeat: None,
            scrolled: now,
        }
    }

    pub(super) fn raw(&mut self, raw: Raw, now: Instant) -> Vec<Input> {
        match raw {
            Raw::Down(Key::Button(b)) => vec![Input::Press(b)],
            Raw::Up(Key::Button(_)) => Vec::new(),
            Raw::Down(Key::Pad(d)) => {
                self.pad.retain(|p| *p != d);
                self.pad.push(d);
                self.went(d, now)
            }
            Raw::Up(Key::Pad(d)) => {
                self.pad.retain(|p| *p != d);
                self.let_go(d, now);
                Vec::new()
            }
            Raw::Axis(Stick::LeftX, v) => {
                self.left.0 = v;
                self.left_stick(now)
            }
            Raw::Axis(Stick::LeftY, v) => {
                self.left.1 = v;
                self.left_stick(now)
            }
            Raw::Axis(Stick::RightX, v) => {
                self.right.0 = v;
                Vec::new()
            }
            Raw::Axis(Stick::RightY, v) => {
                self.right.1 = v;
                Vec::new()
            }
        }
    }

    /// Gone `d` (now, and again while it's held).
    fn went(&mut self, d: Dir, now: Instant) -> Vec<Input> {
        self.repeat = Some((d, now + FIRST_REPEAT));
        vec![Input::Move(d)]
    }

    /// `d` let go: what else is held repeats (after a while), if anything.
    fn let_go(&mut self, d: Dir, now: Instant) {
        if self.repeat.is_some_and(|(r, _)| r == d) {
            self.repeat = self
                .pad
                .last()
                .copied()
                .or(self.stick)
                .map(|h| (h, now + FIRST_REPEAT));
        }
    }

    /// The left stick as a d-pad: its way, the stronger of its two axes,
    /// once it's well over; held until it's well back.
    fn left_stick(&mut self, now: Instant) -> Vec<Input> {
        let (x, y) = self.left;
        let along = |d: Dir| match d {
            Dir::Left => -x,
            Dir::Right => x,
            Dir::Up => y,
            Dir::Down => -y,
        };
        let strongest = (x.abs().max(y.abs()) >= STICK_ON).then(|| {
            if x.abs() > y.abs() {
                if x > 0.0 { Dir::Right } else { Dir::Left }
            } else if y > 0.0 {
                Dir::Up
            } else {
                Dir::Down
            }
        });
        // (Turned from one way to another without letting go: the other.)
        let now_way = match (self.stick, strongest) {
            (Some(d), Some(s)) if s != d && along(s) > along(d) => Some(s),
            (Some(d), _) if along(d) >= STICK_OFF => Some(d),
            (_, s) => s,
        };
        if now_way == self.stick {
            return Vec::new();
        }
        let before = std::mem::replace(&mut self.stick, now_way);
        if let Some(b) = before {
            self.let_go(b, now);
        }
        match now_way {
            Some(d) => self.went(d, now),
            None => Vec::new(),
        }
    }

    /// What's due: a way held, repeated; the right stick's scrolling.
    pub(super) fn tick(&mut self, now: Instant) -> Vec<Input> {
        let mut out = Vec::new();
        if let Some((d, at)) = self.repeat
            && now >= at
        {
            out.push(Input::Move(d));
            self.repeat = Some((d, now + REPEAT));
        }
        let speed = |v: f32| {
            let m = ((v.abs() - SCROLL_DEAD) / (1.0 - SCROLL_DEAD)).clamp(0.0, 1.0);
            v.signum() * m * m * SCROLL_SPEED
        };
        let (x, y) = self.right;
        if x.abs() <= SCROLL_DEAD && y.abs() <= SCROLL_DEAD {
            self.scrolled = now;
        } else if now.duration_since(self.scrolled) >= SCROLL_EVERY {
            let dt = now
                .duration_since(self.scrolled)
                .min(Duration::from_millis(100))
                .as_secs_f32();
            self.scrolled = now;
            // (Pushed up, the page goes up: back towards its start.)
            out.push(Input::Scroll(speed(x) * dt, -speed(y) * dt));
        }
        out
    }
}

/// A trigger that's an axis (a controller gilrs has no layout for:
/// `crate::controller::Unmapped`): held once it's three quarters of the
/// way in, let go back under two thirds, as gilrs does with the triggers
/// it knows.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct AxisTrigger {
    held: bool,
}

impl AxisTrigger {
    /// The axis at `v` (-1 let go, 1 all the way in): pressed now
    /// (Some(true)), let go now (Some(false)), or neither.
    pub(super) fn moved(&mut self, v: f32) -> Option<bool> {
        let travel = (v + 1.0) / 2.0;
        if !self.held && travel >= 0.75 {
            self.held = true;
            Some(true)
        } else if self.held && travel <= 0.65 {
            self.held = false;
            Some(false)
        } else {
            None
        }
    }
}

/// Controllers' input as messages (nothing where gilrs can't read them).
pub(super) fn subscription() -> iced::Subscription<super::Message> {
    #[cfg(not(target_os = "android"))]
    {
        iced::Subscription::run(listen)
    }
    #[cfg(target_os = "android")]
    {
        iced::Subscription::none()
    }
}

#[cfg(not(target_os = "android"))]
fn listen() -> impl iced::futures::Stream<Item = super::Message> {
    use iced::futures::StreamExt;
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    let started = std::thread::Builder::new()
        .name("controllers".into())
        .spawn(move || gilrs_thread::run(tx));
    if let Err(e) = started {
        tracing::warn!("couldn't read controllers: {e}");
    }
    rx.map(super::Message::Pad)
}

#[cfg(not(target_os = "android"))]
mod gilrs_thread {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use gilrs::{EventType, GamepadId, MappingSource};
    use iced::futures::channel::mpsc::UnboundedSender;

    use super::super::nav::Dir;
    use super::{AxisTrigger, Button, Input, Key, Raw, Reader, Stick};
    use crate::controller::{self, Family, TriggerAxes, Unmapped};

    /// The same press from two controllers this close together is one
    /// press, seen twice (Steam's virtual controller and the real one).
    const TWICE: Duration = Duration::from_millis(60);

    /// Linux's codes for the brake and gas axes, as gilrs packs them (its
    /// kind, EV_ABS, over the code): an Xbox controller's LT and RT over
    /// Bluetooth.
    const ABS_BRAKE: u32 = (0x03 << 16) | 0x0a;
    const ABS_GAS: u32 = (0x03 << 16) | 0x09;

    /// A controller being read: its kind; how it's read where gilrs has no
    /// layout for it (Linux); its triggers, when they're axes.
    struct Pad {
        family: Family,
        unmapped: Option<Unmapped>,
        lt: AxisTrigger,
        rt: AxisTrigger,
    }

    pub(super) fn run(tx: UnboundedSender<Input>) {
        let mut gilrs = match gilrs::GilrsBuilder::new()
            .with_force_feedback(false)
            .build()
        {
            Ok(g) => g,
            Err(gilrs::Error::NotImplemented(_)) => {
                tracing::info!("controllers can't be read on this system");
                return;
            }
            Err(e) => {
                tracing::warn!("couldn't read controllers: {e}");
                return;
            }
        };
        let env = |name: &str| std::env::var(name).ok();
        let ignore = env("SDL_GAMECONTROLLER_IGNORE_DEVICES")
            .map(|l| controller::sdl_devices(&l))
            .unwrap_or_default();
        let only =
            env("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT").map(|l| controller::sdl_devices(&l));
        let on_deck = controller::on_steam_deck();
        // Each controller (None: one to leave alone).
        let mut kinds: HashMap<GamepadId, Option<Pad>> = HashMap::new();
        let mut reader = Reader::new(Instant::now());
        let mut last: Option<(GamepadId, Family)> = None;
        let mut last_press: Option<(Key, GamepadId, Instant)> = None;
        let send = |i: Input| tx.unbounded_send(i).is_ok();
        loop {
            if tx.is_closed() {
                return;
            }
            let event = gilrs.next_event_blocking(Some(Duration::from_millis(16)));
            let now = Instant::now();
            if let Some(ev) = event {
                let id = ev.id;
                if matches!(ev.event, EventType::Connected | EventType::Disconnected) {
                    kinds.remove(&id);
                    if let Some(pad) = gilrs.connected_gamepad(id) {
                        tracing::info!(
                            "controller {}: {} ({:04x?}:{:04x?})",
                            if matches!(ev.event, EventType::Connected) {
                                "connected"
                            } else {
                                "gone"
                            },
                            pad.os_name(),
                            pad.vendor_id(),
                            pad.product_id()
                        );
                    }
                    continue;
                }
                let pad = kinds.entry(id).or_insert_with(|| {
                    let pad = gilrs.connected_gamepad(id)?;
                    let (v, p) = (pad.vendor_id(), pad.product_id());
                    if controller::ignored(v, p, &ignore, only.as_deref()) {
                        return None;
                    }
                    let info = std::env::var_os("SteamVirtualGamepadInfo")
                        .and_then(|path| std::fs::read_to_string(path).ok());
                    let kind = controller::family(v, p, pad.os_name(), info.as_deref(), on_deck);
                    let unmapped = unmapped(&pad);
                    tracing::info!(
                        "controller \"{}\": {}{}",
                        pad.os_name(),
                        kind.name(),
                        match unmapped {
                            Some(u) => format!(", not in gilrs's list: read as {u:?}"),
                            None => String::new(),
                        }
                    );
                    Some(Pad {
                        family: kind,
                        unmapped,
                        lt: AxisTrigger::default(),
                        rt: AxisTrigger::default(),
                    })
                });
                let Some(pad) = pad else { continue };
                let kind = pad.family;
                if let Some(raw) = raw(ev.event, pad) {
                    if let Raw::Down(key) = raw {
                        let twice = last_press.is_some_and(|(k, other, at)| {
                            k == key && other != id && now - at < TWICE
                        });
                        if twice {
                            continue;
                        }
                        last_press = Some((key, id, now));
                        if last != Some((id, kind)) {
                            last = Some((id, kind));
                            if !send(Input::Family(kind)) {
                                return;
                            }
                        }
                    }
                    for i in reader.raw(raw, now) {
                        if !send(i) {
                            return;
                        }
                    }
                }
            }
            for i in reader.tick(now) {
                if !send(i) {
                    return;
                }
            }
        }
    }

    /// How a controller gilrs has no layout for is read (on Linux; None:
    /// gilrs's layout, or another system's, where its guess is right).
    fn unmapped(pad: &gilrs::Gamepad<'_>) -> Option<Unmapped> {
        use gilrs::{Axis, Button as B};
        if !cfg!(target_os = "linux") || pad.mapping_source() == MappingSource::SdlMappings {
            return None;
        }
        let both =
            |a: Option<gilrs::ev::Code>, b: Option<gilrs::ev::Code>| a.is_some() && b.is_some();
        Some(Unmapped::of(
            controller::xbox_codes(pad.vendor_id(), pad.product_id(), pad.os_name()),
            pad.button_code(B::LeftTrigger2).is_some()
                || pad.button_code(B::RightTrigger2).is_some(),
            both(
                pad.axis_code(Axis::RightStickX),
                pad.axis_code(Axis::RightStickY),
            ),
            both(pad.axis_code(Axis::LeftZ), pad.axis_code(Axis::RightZ)),
        ))
    }

    /// A gilrs event as a [`Raw`] one (None: one that doesn't matter here,
    /// as the guide button, the system's), the controller read as it is
    /// (`Pad::unmapped`).
    fn raw(event: EventType, pad: &mut Pad) -> Option<Raw> {
        use gilrs::{Axis, Button as B};
        let u = pad.unmapped.unwrap_or_default();
        let key = |b: B| {
            Some(match b {
                B::South => Key::Button(Button::South),
                B::East => Key::Button(Button::East),
                B::West if u.swap_xy => Key::Button(Button::North),
                B::North if u.swap_xy => Key::Button(Button::West),
                B::West => Key::Button(Button::West),
                B::North => Key::Button(Button::North),
                B::LeftTrigger => Key::Button(Button::L1),
                B::RightTrigger => Key::Button(Button::R1),
                B::LeftTrigger2 => Key::Button(Button::L2),
                B::RightTrigger2 => Key::Button(Button::R2),
                B::Start => Key::Button(Button::Start),
                B::Select => Key::Button(Button::Select),
                B::LeftThumb => Key::Button(Button::L3),
                B::RightThumb => Key::Button(Button::R3),
                B::DPadUp => Key::Pad(Dir::Up),
                B::DPadDown => Key::Pad(Dir::Down),
                B::DPadLeft => Key::Pad(Dir::Left),
                B::DPadRight => Key::Pad(Dir::Right),
                _ => return None,
            })
        };
        match event {
            EventType::ButtonPressed(b, _) => key(b).map(Raw::Down),
            EventType::ButtonReleased(b, _) => key(b).map(Raw::Up),
            EventType::AxisChanged(axis, v, code) => {
                // (A trigger that's an axis: pressed, let go.)
                let trigger = match (u.triggers, axis) {
                    (Some(TriggerAxes::Z), Axis::LeftZ) => Some(Button::L2),
                    (Some(TriggerAxes::Z), Axis::RightZ) => Some(Button::R2),
                    (Some(TriggerAxes::BrakeGas), Axis::Unknown) => match code.into_u32() {
                        ABS_BRAKE => Some(Button::L2),
                        ABS_GAS => Some(Button::R2),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(b) = trigger {
                    let t = if b == Button::L2 {
                        &mut pad.lt
                    } else {
                        &mut pad.rt
                    };
                    return t.moved(v).map(|pressed| {
                        if pressed {
                            Raw::Down(Key::Button(b))
                        } else {
                            Raw::Up(Key::Button(b))
                        }
                    });
                }
                let (stick, v) = match axis {
                    Axis::LeftStickX => (Stick::LeftX, v),
                    Axis::LeftStickY => (Stick::LeftY, v),
                    Axis::RightStickX => (Stick::RightX, v),
                    Axis::RightStickY => (Stick::RightY, v),
                    // (Z and RZ as the right stick: RZ down is positive,
                    // up is here, as gilrs has the sticks.)
                    Axis::LeftZ if u.right_stick_z => (Stick::RightX, v),
                    Axis::RightZ if u.right_stick_z => (Stick::RightY, -v),
                    _ => return None,
                };
                Some(Raw::Axis(stick, v))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(start: Instant, n: u64) -> Instant {
        start + Duration::from_millis(n)
    }

    #[test]
    fn a_held_way_repeats_until_let_go() {
        let t0 = Instant::now();
        let mut r = Reader::new(t0);
        assert_eq!(
            r.raw(Raw::Down(Key::Pad(Dir::Down)), t0),
            vec![Input::Move(Dir::Down)]
        );
        // Not yet...
        assert!(r.tick(ms(t0, 200)).is_empty());
        // ...then again, and on at the quicker pace.
        assert_eq!(r.tick(ms(t0, 400)), vec![Input::Move(Dir::Down)]);
        assert!(r.tick(ms(t0, 450)).is_empty());
        assert_eq!(r.tick(ms(t0, 495)), vec![Input::Move(Dir::Down)]);
        r.raw(Raw::Up(Key::Pad(Dir::Down)), ms(t0, 500));
        assert!(r.tick(ms(t0, 2000)).is_empty());
        // Buttons don't repeat.
        assert_eq!(
            r.raw(Raw::Down(Key::Button(Button::South)), t0),
            vec![Input::Press(Button::South)]
        );
        assert!(r.raw(Raw::Up(Key::Button(Button::South)), t0).is_empty());
        assert!(r.tick(ms(t0, 5000)).is_empty());
    }

    #[test]
    fn the_left_stick_is_a_dpad() {
        let t0 = Instant::now();
        let mut r = Reader::new(t0);
        // A nudge isn't a push.
        assert!(r.raw(Raw::Axis(Stick::LeftX, 0.3), t0).is_empty());
        assert_eq!(
            r.raw(Raw::Axis(Stick::LeftX, 0.8), t0),
            vec![Input::Move(Dir::Right)]
        );
        // Easing off a little keeps it held (no second move)...
        assert!(r.raw(Raw::Axis(Stick::LeftX, 0.45), t0).is_empty());
        assert_eq!(r.tick(ms(t0, 400)), vec![Input::Move(Dir::Right)]);
        // ...back near the middle lets go.
        assert!(r.raw(Raw::Axis(Stick::LeftX, 0.1), ms(t0, 410)).is_empty());
        assert!(r.tick(ms(t0, 1000)).is_empty());
        // Up is positive; the stronger axis wins.
        r.raw(Raw::Axis(Stick::LeftX, 0.6), t0);
        assert_eq!(
            r.raw(Raw::Axis(Stick::LeftY, -0.9), t0),
            vec![Input::Move(Dir::Down)]
        );
        r.raw(Raw::Axis(Stick::LeftX, 0.0), t0);
        r.raw(Raw::Axis(Stick::LeftY, 0.0), t0);
        assert_eq!(
            r.raw(Raw::Axis(Stick::LeftY, 0.7), t0),
            vec![Input::Move(Dir::Up)]
        );
    }

    /// A trigger that's an axis: pressed three quarters in, once; let go
    /// back under two thirds; pressed again.
    #[test]
    fn a_trigger_read_from_its_axis() {
        let mut t = AxisTrigger::default();
        assert_eq!(t.moved(-1.0), None);
        assert_eq!(t.moved(0.2), None);
        assert_eq!(t.moved(0.6), Some(true));
        assert_eq!(t.moved(1.0), None);
        // Eased off a little: still held.
        assert_eq!(t.moved(0.4), None);
        assert_eq!(t.moved(0.2), Some(false));
        assert_eq!(t.moved(-1.0), None);
        assert_eq!(t.moved(1.0), Some(true));
    }

    #[test]
    fn the_right_stick_scrolls() {
        let t0 = Instant::now();
        let mut r = Reader::new(t0);
        r.raw(Raw::Axis(Stick::RightY, -1.0), t0);
        // Pushed down all the way: down at full speed, a step at a time.
        let steps = r.tick(ms(t0, 50));
        let Some(Input::Scroll(x, y)) = steps.first().copied() else {
            panic!("{steps:?}")
        };
        assert_eq!(x, 0.0);
        assert!((y - SCROLL_SPEED * 0.05).abs() < 1.0, "{y}");
        assert!(r.tick(ms(t0, 60)).is_empty());
        // Back in the middle: still.
        r.raw(Raw::Axis(Stick::RightY, 0.05), ms(t0, 70));
        assert!(r.tick(ms(t0, 200)).is_empty());
    }
}
