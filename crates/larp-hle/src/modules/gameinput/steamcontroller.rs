//! The Steam Controller (2026)'s controls beyond an Xbox pad's, for a
//! controller read through SDL3 (`super::sdl`): the four grip buttons (L4,
//! R4, L5, R5), the two trackpads, the gyro, and, where SDL exposes them
//! (SDL 3.4.10 and newer), Grip Sense and the sticks' touch; and its rumble
//! ([`Config::rumble`]).
//!
//! The title knows a gamepad's buttons, triggers and sticks only. The grip
//! buttons and the trackpad clicks press the pad controls `controls.ini`
//! binds them to; the right trackpad and the gyro turn the camera directly
//! (`crate::mousehook::add_turn`), as a mouse does, with no stick, dead zone
//! or acceleration in between. Everything here is configurable
//! (`steam_*` in `controls.ini`, read once at start; [`Config::from_ini`]).
//!
//! A controller Steam Input emulates as an Xbox pad (a game Steam starts)
//! has none of this here: Steam maps those controls itself.

use std::collections::HashMap;

use super::ps5_trigger::Trigger as Effect;
use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

/// Pad controls a grip button or a trackpad click presses: button bits and
/// either trigger, fully.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Binding {
    pub buttons: u32,
    pub left_trigger: bool,
    pub right_trigger: bool,
}

impl Binding {
    const NONE: Self = Self {
        buttons: 0,
        left_trigger: false,
        right_trigger: false,
    };

    const fn buttons(buttons: u32) -> Self {
        Self {
            buttons,
            left_trigger: false,
            right_trigger: false,
        }
    }

    /// A binding as `controls.ini` writes it: pad control names joined by
    /// `+` (`a`, `ls+rs`, `rt`), or `none`. `None` when a name is unknown.
    pub(super) fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        if matches!(text.as_str(), "" | "none" | "off" | "0") {
            return Some(Self::NONE);
        }
        let mut binding = Self::NONE;
        for name in text.split('+').map(str::trim) {
            match name {
                "a" => binding.buttons |= A,
                "b" => binding.buttons |= B,
                "x" => binding.buttons |= X,
                "y" => binding.buttons |= Y,
                "lb" | "l1" => binding.buttons |= LEFT_SHOULDER,
                "rb" | "r1" => binding.buttons |= RIGHT_SHOULDER,
                "ls" | "l3" => binding.buttons |= LEFT_STICK,
                "rs" | "r3" => binding.buttons |= RIGHT_STICK,
                "view" | "back" | "select" => binding.buttons |= VIEW,
                "menu" | "start" => binding.buttons |= MENU,
                "up" | "dpad_up" => binding.buttons |= UP,
                "down" | "dpad_down" => binding.buttons |= DOWN,
                "left" | "dpad_left" => binding.buttons |= LEFT,
                "right" | "dpad_right" => binding.buttons |= RIGHT,
                "lt" | "l2" => binding.left_trigger = true,
                "rt" | "r2" => binding.right_trigger = true,
                _ => return None,
            }
        }
        Some(binding)
    }

    fn apply(self, state: &mut PadState) {
        state.buttons |= self.buttons;
        if self.left_trigger {
            state.left_trigger = 1.0;
        }
        if self.right_trigger {
            state.right_trigger = 1.0;
        }
    }
}

/// What the left trackpad does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LeftPad {
    /// A click presses the d-pad direction under the thumb.
    Dpad,
    /// A click presses `steam_left_pad_click`; touch does nothing.
    Click,
    Off,
}

/// What the right trackpad does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RightPad {
    /// Touch turns the camera as a mouse would; a click presses
    /// `steam_right_pad_click`.
    Camera,
    /// A click presses `steam_right_pad_click`; touch does nothing.
    Click,
    Off,
}

/// When the gyro turns the camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gyro {
    /// While a hand holds a grip (Grip Sense). Without Grip Sense from SDL,
    /// as [`Gyro::Aim`].
    Grip,
    /// While the right thumb touches the right stick. Without stick touch
    /// from SDL, as [`Gyro::Aim`].
    Stick,
    /// While the left trigger (aim) is past half way.
    Aim,
    Always,
    Off,
}

/// Who reads the controller when Steam started the game: Steam then always
/// runs its own controllers through Steam Input (turning Steam Input off for
/// the game does not change that) and hands the game an emulated Xbox pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reader {
    /// larp reads the controller itself through SDL, as without Steam, and
    /// leaves Steam's emulated pad for it out (it falls back to that pad
    /// while SDL does not see the controller).
    Larp,
    /// Steam's emulated pad, as the Steam Input layout makes it.
    Steam,
}

/// What the grips rumble with (`steam_rumble_source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RumbleSource {
    /// The title's rumble: its two motors' speeds, spread over the grips as
    /// `steam_rumble_mix` says.
    Game,
    /// The title's haptic sounds (the ones a DualSense plays on its
    /// actuators): each grip follows its own side, so a sound on the left is
    /// felt in the left hand.
    Haptics,
    /// Per grip, the stronger of the two: the title's rumble where it is
    /// strong, the haptic sounds' side where they are.
    Both,
}

/// What a Steam Controller (2026) does with the phone's sounds
/// (`steam_phone`): the sounds the PS5 build plays on a DualSense's speaker
/// (route 6: the phone's ring, its apps' sounds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PhoneMode {
    /// The controller plays them as tones in its haptics
    /// (`tones::PhoneVoice`), and they stay on the speakers too (test D11:
    /// the owner wants both); when the controller cannot, as [`Self::Buzz`].
    Both,
    /// The controller alone plays them, as tones, as a DualSense's speaker
    /// does on the PS5; when it cannot, as [`Self::Buzz`].
    Controller,
    /// They stay on the speakers, and the grips buzz while one plays as long
    /// as a ring does ([`PhoneBuzz`]).
    Buzz,
    /// They stay on the speakers.
    Off,
}

impl PhoneMode {
    /// Whether the controller plays the phone's sounds (as sound or tones).
    pub(super) fn tones(self) -> bool {
        matches!(self, Self::Both | Self::Controller)
    }
}

/// How a Steam Controller (2026) plays the phone's sounds
/// (`steam_phone_sound`), when it does ([`PhoneMode::tones`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PhoneSound {
    /// As they are: a stream of samples to its haptics (`pcm`). Test D12
    /// (tones): the ring's tune still came with "wrong tones".
    Audio,
    /// As tones at the pitch of the note playing (`tones::PhoneVoice`),
    /// as in tests D10 to D12.
    Tones,
}

/// The rate the phone's stream goes at over the Puck or Bluetooth
/// (`steam_phone_rate`); wired it is 16-bit at 8 kHz either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PhoneRate {
    /// As the connection takes it: 8 kHz over the Puck, 4 kHz over
    /// Bluetooth.
    Auto,
    /// 8 kHz: the sound up to 2.9 kHz.
    Full,
    /// 4 kHz: half the reports (steam-controller-live-haptics calls it
    /// clean on a busy radio), the sound up to 1.45 kHz.
    Half,
}

/// When the police scanner's radio (the title's `ScannerFE` and
/// `ScannerPos` mix groups) plays on a Steam Controller (2026) too, in the
/// phone's stream (`steam_police_radio`); it stays on the speakers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PoliceRadio {
    /// While the player is in a vehicle: the radio heard while driving.
    Driving,
    Always,
    Off,
}

impl PoliceRadio {
    /// Whether the radio plays on the controller now, in a chase (only then:
    /// test D17).
    pub(super) fn wants(self, driving: bool) -> bool {
        match self {
            Self::Driving => driving,
            Self::Always => true,
            Self::Off => false,
        }
    }
}

/// A light bar colour as the police lights go: red, blue (the PS5 build's
/// own colour, `[0, 0, 0x40]`, is blue too), or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shade {
    Red,
    Blue,
    Other,
}

impl Shade {
    /// `rgb`'s shade: red or blue when that one is at least a quarter on and
    /// over twice each of the others.
    pub(super) fn of(rgb: Option<[u8; 3]>) -> Self {
        let Some([red, green, blue]) = rgb.map(|rgb| rgb.map(u16::from)) else {
            return Self::Other;
        };
        if red >= 0x40 && red > 2 * green.max(blue) {
            Self::Red
        } else if blue >= 0x40 && blue > 2 * green.max(red) {
            Self::Blue
        } else {
            Self::Other
        }
    }
}

/// The title's police lights on its light bar (the effects the PS5 build
/// sends its light bar, which larp reads on every pad). In test D16 they
/// switched between red and blue at two paces: about once a second from
/// when the player was wanted, while the minimap was only red and the
/// police had not seen the player, and every 0.714 s (42 times in 30 s,
/// window after window) once they had and chased the player, the minimap
/// red and blue; between chases the light bar pulsed red. With the title's
/// flasher read where it runs (`police`), a chase is what it says
/// ([`PoliceLights::follow`]); on another build, from the pace
/// ([`PoliceLights::update`]): a switch [`CHASE_MIN_S`] to [`CHASE_SWITCH_S`]
/// after the one before starts a chase; a slower or quicker switch, none for
/// [`CHASE_QUIET_S`], or a colour that is neither ends it.
#[derive(Debug, Default)]
pub(super) struct PoliceLights {
    shade: Option<Shade>,
    /// When the last switch between red and blue was, and the time from the
    /// one before it.
    switched: Option<f64>,
    interval: Option<f64>,
    chasing: bool,
    /// The title's chases started, as last seen ([`PoliceLights::follow`]).
    starts: u32,
}

/// What the police lights did ([`PoliceLights::update`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lights {
    Same,
    /// A chase started, on this shade.
    Start(Shade),
    /// They switched to this shade during a chase.
    Switch(Shade),
    End,
}

/// The chase's pace is 0.714 s a switch, the police only alerted about
/// 0.86 to 1.02 s (test D16); a frame (17 ms) either way keeps them apart.
pub(super) const CHASE_SWITCH_S: f64 = 0.78;
/// A switch quicker than this is not the chase's pace: test D17 had one
/// 0.06 s after the last while the player was only wanted (it started a
/// chase and its whoop), and one 0.09 to 0.13 s after the last as each chase
/// ended (the light bar going to its red pulse).
pub(super) const CHASE_MIN_S: f64 = 0.5;
/// No switch for this long: not the chase's pace any more.
pub(super) const CHASE_QUIET_S: f64 = 1.0;

/// Whether `shade` after `last` is a switch between red and blue.
fn switch(last: Option<Shade>, shade: Shade) -> bool {
    matches!((last, shade), (Some(Shade::Red), Shade::Blue) | (Some(Shade::Blue), Shade::Red))
}

impl PoliceLights {
    /// The light bar's colour at `now` (seconds).
    pub(super) fn update(&mut self, now: f64, rgb: Option<[u8; 3]>) -> Lights {
        let shade = Shade::of(rgb);
        let last = self.shade.replace(shade);
        if switch(last, shade) {
            self.interval = self.switched.replace(now).map(|at| now - at);
            let fast = self
                .interval
                .is_some_and(|interval| (CHASE_MIN_S..=CHASE_SWITCH_S).contains(&interval));
            return match (self.chasing, fast) {
                (true, true) => Lights::Switch(shade),
                (false, true) => {
                    self.chasing = true;
                    Lights::Start(shade)
                }
                (true, false) => {
                    self.chasing = false;
                    Lights::End
                }
                (false, false) => Lights::Same,
            };
        }
        let quiet = self.switched.is_none_or(|at| now - at > CHASE_QUIET_S);
        if self.chasing && (shade == Shade::Other || quiet) {
            self.chasing = false;
            return Lights::End;
        }
        Lights::Same
    }

    /// The light bar's colour at `now` (seconds) and the title's own chase
    /// (`police::chase`: on, and how many have started): a chase starts and
    /// ends when the title's flasher says so; on again without a new start
    /// (the title paused) it is not a new one, but its light is set again.
    pub(super) fn follow(
        &mut self,
        now: f64,
        rgb: Option<[u8; 3]>,
        chase: bool,
        starts: u32,
    ) -> Lights {
        let shade = Shade::of(rgb);
        let last = self.shade.replace(shade);
        let switched = switch(last, shade);
        if switched {
            self.interval = self.switched.replace(now).map(|at| now - at);
        }
        let new = std::mem::replace(&mut self.starts, starts) != starts;
        match (self.chasing, chase) {
            (false, true) => {
                self.chasing = true;
                if new { Lights::Start(shade) } else { Lights::Switch(shade) }
            }
            (true, false) => {
                self.chasing = false;
                Lights::End
            }
            (true, true) if switched => Lights::Switch(shade),
            _ => Lights::Same,
        }
    }

    /// Whether a chase is on.
    pub(super) fn chasing(&self) -> bool {
        self.chasing
    }

    /// The time between the last two switches, in seconds.
    pub(super) fn period(&self) -> Option<f64> {
        self.interval
    }
}

/// The controller's light is red, green, blue and white. Its firmware
/// (build 69FE17FF, read on 2026-12-11; the command table there gives 0x87,
/// 0x89 and 0x8E as SDL does) sets its colour with command 0xC5: four
/// bytes, red, green, blue and white, each 0 to 100 (%). The light shows
/// that colour, in place of its own patterns, while setting 37 is not 0.
/// Both live in its RAM only: switched off and on again, it has its own
/// light. A script sent these to the owner's controller (over the Puck,
/// with the game closed): red, blue, red and blue every 0.25 s, then its
/// own light again, all seen.
const LIGHT_COLOUR: u8 = 0xc5;
const LIGHT_OVERRIDE: u8 = 37;

/// The controller's attributes are asked for with `ID_GET_ATTRIBUTES_VALUES`
/// (0x83, nothing after it), sent as a feature report; the answer is read
/// back as one (SDL's driver for the Steam Controller of 2015 does the same,
/// reading up to ten times until the answer is 0x83's): the length, then 5
/// bytes each, a tag and a u32. Tag 4 is the firmware's build time.
pub(super) const ATTRIBUTES_REQUEST: [u8; 3] = [1, 0x83, 0];
const ATTRIBUTE_FIRMWARE_BUILD: u8 = 4;

/// The firmware builds whose light larp sets ([`light_colour_report`]):
/// 6AE90BC5 (2026-11-02), the owner's controller's on 2026-12-11, where the
/// script's red, blue and its own light again were seen; 69FE17FF
/// (2026-05-08), the image whose code was read. Another build's light is
/// left alone: its commands may mean something else.
pub(super) const LIGHT_FIRMWARE: [u32; 2] = [0x6ae9_0bc5, 0x69fe_17ff];

/// The attributes in the answer to [`ATTRIBUTES_REQUEST`] (tag, value), or
/// none when it is not that answer.
pub(super) fn parse_attributes(answer: &[u8]) -> Option<Vec<(u8, u32)>> {
    if answer.get(..2)? != [1, 0x83] {
        return None;
    }
    let body = answer.get(3..3 + usize::from(*answer.get(2)?))?;
    let attribute = |at: &[u8]| (at[0], u32::from_le_bytes([at[1], at[2], at[3], at[4]]));
    Some(body.chunks_exact(5).map(attribute).collect())
}

/// The firmware's build time among `attributes`.
pub(super) fn firmware_build(attributes: &[(u8, u32)]) -> Option<u32> {
    attributes.iter().find(|&&(tag, _)| tag == ATTRIBUTE_FIRMWARE_BUILD).map(|&(_, value)| value)
}

/// A 64-byte feature report (report 1) for the controller, as SDL's own
/// driver for it sends one (its settings, for lizard mode) and as
/// `SDL_SendGamepadEffect` hands it on: the command, the payload's length,
/// the payload.
fn feature_report(command: u8, payload: &[u8]) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 1;
    report[1] = command;
    report[2] = payload.len() as u8;
    report[3..3 + payload.len()].copy_from_slice(payload);
    report
}

/// The controller's light shows larp's colour (`on`) or its own again:
/// setting 37 set (`ID_SET_SETTINGS_VALUES`, 0x87: the setting's number,
/// its value as an i16).
pub(super) fn light_override_report(on: bool) -> [u8; 64] {
    feature_report(0x87, &[LIGHT_OVERRIDE, u8::from(on), 0])
}

/// The controller's light at the police lights' `shade` (red or blue; none
/// for any other), at `brightness` (0 to 100 %).
pub(super) fn light_colour_report(shade: Shade, brightness: u8) -> Option<[u8; 64]> {
    let level = brightness.min(100);
    let rgbw = match shade {
        Shade::Red => [level, 0, 0, 0],
        Shade::Blue => [0, 0, level, 0],
        Shade::Other => return None,
    };
    Some(feature_report(LIGHT_COLOUR, &rgbw))
}

/// A police siren's quick whoop, made by larp (the title mixes its sirens
/// with the rest of the world's sounds, so its own cannot be taken apart):
/// two quick rises from 450 to 1,350 Hz with short falls after them, 0.7 s
/// in all, at [`WHOOP_LEVEL`]. One plays on the controller as a chase
/// starts.
#[derive(Debug)]
pub(super) struct Whoop {
    rate: f64,
    made: usize,
    phase: f64,
}

/// Each part of a whoop: its length (s), and its pitch from and to (Hz).
const WHOOP_PARTS: [(f64, f64, f64); 4] =
    [(0.22, 450.0, 1350.0), (0.13, 1350.0, 800.0), (0.22, 450.0, 1350.0), (0.13, 1350.0, 450.0)];
/// The whoop's peak (about -34 dBFS before the stream's 19 dB; -26 was a
/// little too loud in test D16, -30 still in D17).
pub(super) const WHOOP_LEVEL: f32 = 0.02;
/// The fade in and out at each part's ends (s).
const WHOOP_FADE: f64 = 0.01;

impl Whoop {
    pub(super) fn new(rate: u32) -> Self {
        Self { rate: f64::from(rate), made: 0, phase: 0.0 }
    }

    /// Its samples made so far.
    pub(super) fn made(&self) -> usize {
        self.made
    }

    /// Its length in samples.
    pub(super) fn length(&self) -> usize {
        WHOOP_PARTS.iter().map(|&(seconds, ..)| (seconds * self.rate).round() as usize).sum()
    }

    /// Appends up to `count` more of its samples, at `volume`, to `out`;
    /// false once it has ended.
    pub(super) fn fill(&mut self, count: usize, volume: f32, out: &mut Vec<f32>) -> bool {
        let level = f64::from(WHOOP_LEVEL * volume.clamp(0.0, 2.0));
        for _ in 0..count {
            let mut at = self.made;
            let mut part = None;
            for &(seconds, from, to) in &WHOOP_PARTS {
                let length = (seconds * self.rate).round() as usize;
                if at < length {
                    part = Some((at as f64 / length as f64, seconds, from, to));
                    break;
                }
                at -= length;
            }
            let Some((through, seconds, from, to)) = part else {
                return false;
            };
            let edge = (through.min(1.0 - through) * seconds / WHOOP_FADE).min(1.0);
            self.phase = (self.phase + (from + (to - from) * through) / self.rate).fract();
            out.push((level * edge * (std::f64::consts::TAU * self.phase).sin()) as f32);
            self.made += 1;
        }
        self.made < self.length()
    }
}

/// The title's light bar colours for `play.log`: how often it changed, the
/// colours it showed and the times between its switches between red and
/// blue (in hundredths of a second) since the last report.
#[derive(Debug, Default)]
pub(super) struct LightLog {
    last: Option<[u8; 3]>,
    changes: u32,
    colours: Vec<[u8; 3]>,
    shade: Option<Shade>,
    switched: Option<f64>,
    intervals: Vec<u16>,
}

/// The most switch times one report lists.
const LIGHT_LOG_INTERVALS: usize = 64;

impl LightLog {
    /// The light bar's colour at `now` (seconds).
    pub(super) fn note(&mut self, now: f64, rgb: Option<[u8; 3]>) {
        if rgb == self.last {
            return;
        }
        self.last = rgb;
        let shade = Shade::of(rgb);
        if switch(self.shade.replace(shade), shade)
            && let Some(at) = self.switched.replace(now)
            && self.intervals.len() < LIGHT_LOG_INTERVALS
        {
            self.intervals.push(((now - at) * 100.0).round().clamp(0.0, 9_999.0) as u16);
        }
        let Some(rgb) = rgb else {
            return;
        };
        self.changes += 1;
        if self.colours.len() < 8 && !self.colours.contains(&rgb) {
            self.colours.push(rgb);
        }
    }

    /// The changes since the last call, when there were any.
    pub(super) fn take(&mut self) -> Option<String> {
        if self.changes == 0 {
            return None;
        }
        let colours: Vec<String> =
            self.colours.iter().map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")).collect();
        let mut seen = format!("{} changes, colours {}", self.changes, colours.join(" "));
        if !self.intervals.is_empty() {
            let intervals: Vec<String> = self
                .intervals
                .iter()
                .map(|&hundredths| format!("{}.{:02}", hundredths / 100, hundredths % 100))
                .collect();
            seen += &format!("; red/blue switches apart (s): {}", intervals.join(" "));
        }
        self.changes = 0;
        self.colours.clear();
        self.intervals.clear();
        Some(seen)
    }
}

/// What the title's haptic sounds and the grips did, for `play.log`: whether
/// the sounds are panned between left and right at all, and whether the
/// grips were.
#[derive(Debug, Default)]
pub(super) struct HapticStats {
    /// Readings with a sound past the floor, and of those, the ones with
    /// one side at least twice the other.
    sounding: u32,
    one_sided: u32,
    sum: [f32; 2],
    max: [f32; 2],
    /// Readings with the grips rumbling, and of those, the ones with one
    /// grip a quarter of full or more above the other.
    rumbling: u32,
    apart: u32,
    /// Each grip's speed (0 to 1) summed over the readings with the grips
    /// rumbling: whether one is sent more than the other.
    grip_sum: [f32; 2],
    /// Trigger clicks begun.
    clicks: u32,
    /// Readings with a trigger motor running, and each side's highest level.
    motors: u32,
    motor_max: [f32; 2],
    /// Readings in a vehicle.
    driving: u32,
    /// Phone sounds that ended, and the longest of them (seconds).
    phone: u32,
    longest_phone: f32,
    /// The phone's tones played, and the loudest's gain (dB).
    tones: u32,
    loudest_tone: Option<i8>,
    /// Readings with the title's rumble, and its heavy and light motors'
    /// speeds (0 to 1) summed over them and at their highest.
    game: u32,
    game_sum: [f32; 2],
    game_max: [f32; 2],
    /// Readings with the grips rumbling, and the stronger grip's speed (0
    /// to 1) summed over them, before and after the steady rumble is eased
    /// ([`SteadyEase`]).
    steady: u32,
    before_sum: f32,
    after_sum: f32,
}

impl HapticStats {
    /// Each side's loudest sample of a reading.
    pub(super) fn note_peaks(&mut self, peaks: [f32; 2]) {
        let peaks = peaks.map(|p| if p.is_finite() { p.abs() } else { 0.0 });
        let (low, high) = (peaks[0].min(peaks[1]), peaks[0].max(peaks[1]));
        if high <= HAPTIC_FLOOR {
            return;
        }
        self.sounding += 1;
        if high >= 2.0 * low {
            self.one_sided += 1;
        }
        for side in 0..2 {
            self.sum[side] += peaks[side];
            self.max[side] = self.max[side].max(peaks[side]);
        }
    }

    /// The grips' speeds of a reading.
    pub(super) fn note_grips(&mut self, speeds: (u16, u16)) {
        if speeds == (0, 0) {
            return;
        }
        self.rumbling += 1;
        if speeds.0.abs_diff(speeds.1) >= 16_384 {
            self.apart += 1;
        }
        let full = f32::from(u16::MAX);
        self.grip_sum[0] += f32::from(speeds.0) / full;
        self.grip_sum[1] += f32::from(speeds.1) / full;
    }

    /// Trigger clicks begun in a reading.
    pub(super) fn note_clicks(&mut self, clicks: u32) {
        self.clicks += clicks;
    }

    /// The title's trigger motor levels (0 to 1) of a reading, and whether
    /// the player was in a vehicle.
    pub(super) fn note_motors(&mut self, levels: [f32; 2], driving: bool) {
        let levels = levels.map(|l| if l.is_finite() { l.clamp(0.0, 1.0) } else { 0.0 });
        if levels[0] > HAPTIC_FLOOR || levels[1] > HAPTIC_FLOOR {
            self.motors += 1;
            self.motor_max = [self.motor_max[0].max(levels[0]), self.motor_max[1].max(levels[1])];
        }
        self.driving += u32::from(driving);
    }

    /// A phone sound that played `seconds` and ended.
    pub(super) fn note_phone(&mut self, seconds: f32) {
        self.phone += 1;
        self.longest_phone = self.longest_phone.max(seconds);
    }

    /// The title's heavy and light motor speeds of a reading.
    pub(super) fn note_game(&mut self, (heavy, light): (u16, u16)) {
        if (heavy, light) == (0, 0) {
            return;
        }
        self.game += 1;
        let full = f32::from(u16::MAX);
        for (side, speed) in [heavy, light].into_iter().enumerate() {
            let speed = f32::from(speed) / full;
            self.game_sum[side] += speed;
            self.game_max[side] = self.game_max[side].max(speed);
        }
    }

    /// The grips' speeds of a reading before and after the steady rumble
    /// was eased.
    pub(super) fn note_steady(&mut self, before: (u16, u16), after: (u16, u16)) {
        if before == (0, 0) {
            return;
        }
        let full = f32::from(u16::MAX);
        self.steady += 1;
        self.before_sum += f32::from(before.0.max(before.1)) / full;
        self.after_sum += f32::from(after.0.max(after.1)) / full;
    }

    /// A phone tone played at `gain_db`.
    pub(super) fn note_tone(&mut self, gain_db: i8) {
        self.tones += 1;
        self.loudest_tone = Some(self.loudest_tone.map_or(gain_db, |loudest| loudest.max(gain_db)));
    }

    /// What was noted, said in a line, and a fresh start; none when nothing
    /// sounded or rumbled.
    pub(super) fn take(&mut self) -> Option<String> {
        let seen = std::mem::take(self);
        if seen.sounding == 0
            && seen.rumbling == 0
            && seen.clicks == 0
            && seen.motors == 0
            && seen.phone == 0
            && seen.tones == 0
            && seen.game == 0
        {
            return None;
        }
        let percent = |part: u32, of: u32| {
            if of == 0 { 0.0 } else { 100.0 * part as f32 / of as f32 }
        };
        let mean_of = |sum: f32, of: u32| if of == 0 { 0.0 } else { sum / of as f32 };
        let mean = |side: usize| mean_of(seen.sum[side], seen.sounding);
        Some(format!(
            "{} readings with sound, one side at least twice the other in {:.0} % of them; \
             left mean {:.3} max {:.3}, right mean {:.3} max {:.3}; \
             {} readings with the grips rumbling (left grip mean {:.2}, right {:.2}), one grip a \
             quarter of full above the other in {:.0} % of them; \
             {} trigger clicks; trigger motors in {} readings, left max {:.2}, right max {:.2}; \
             {} readings in a vehicle; {} phone sounds, the longest {:.1} s; {} phone tones{}; \
             the game's rumble in {} readings, heavy mean {:.2} max {:.2}, light mean {:.2} max {:.2}; \
             the stronger grip at {:.0} % on average while rumbling, {:.0} % with the steady rumble eased",
            seen.sounding,
            percent(seen.one_sided, seen.sounding),
            mean(0),
            seen.max[0],
            mean(1),
            seen.max[1],
            seen.rumbling,
            mean_of(seen.grip_sum[0], seen.rumbling),
            mean_of(seen.grip_sum[1], seen.rumbling),
            percent(seen.apart, seen.rumbling),
            seen.clicks,
            seen.motors,
            seen.motor_max[0],
            seen.motor_max[1],
            seen.driving,
            seen.phone,
            seen.longest_phone,
            seen.tones,
            seen.loudest_tone.map(|gain| format!(", the loudest at {gain} dB")).unwrap_or_default(),
            seen.game,
            mean_of(seen.game_sum[0], seen.game),
            seen.game_max[0],
            mean_of(seen.game_sum[1], seen.game),
            seen.game_max[1],
            100.0 * mean_of(seen.before_sum, seen.steady),
            100.0 * mean_of(seen.after_sum, seen.steady),
        ))
    }
}

/// The `steam_*` settings of `controls.ini`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Config {
    /// L4, R4, L5, R5.
    pub grips: [Binding; 4],
    pub left_pad: LeftPad,
    pub left_pad_click: Binding,
    pub right_pad: RightPad,
    pub right_pad_click: Binding,
    pub gyro: Gyro,
    /// Turn per turn of the controller (1: the camera turns as far as the
    /// controller does).
    pub gyro_sensitivity: f32,
    /// Times [`PAD_RADIANS`] per trackpad width.
    pub trackpad_sensitivity: f32,
    /// The right trackpad's turn while aiming (on foot), times its usual
    /// turn. The title already turns the camera less while aiming, as its
    /// view narrows; below 1 makes aiming finer still.
    pub trackpad_aim_sensitivity: f32,
    /// How far, as a share of the trackpad's width, the thumb may wobble on
    /// the right trackpad before the camera follows: a resting thumb is never
    /// quite still, and the pad reads every wobble.
    pub trackpad_deadzone: f32,
    pub invert_y: bool,
    /// The rumble's strength, times the title's (0 to 2).
    pub rumble_strength: f32,
    /// How much of each grip's rumble goes to the other grip as well: 0 as
    /// the title sends it (its heavy motor in the left grip, its light one in
    /// the right), 1 the same in both grips.
    pub rumble_mix: f32,
    /// Moves all of the grips' rumble toward one grip, for grips that feel
    /// unequal: the left's speed times 1 - balance, the right's times
    /// 1 + balance (-0.5 to 0.5; below 0 toward the left).
    pub rumble_balance: f32,
    pub rumble_source: RumbleSource,
    /// The haptic sounds' rumble, times its usual (0 to 4), before
    /// `rumble_strength`: how strongly they come through next to the
    /// title's rumble.
    pub haptics_strength: f32,
    /// How far apart the grips are when a haptic sound is louder on one
    /// side: the quieter grip gets the louder's speed times (quieter side /
    /// louder side) to this power. 1 as the title pans the sound, 0 the same
    /// in both grips, 2 (default) the quieter side clearly weaker.
    pub haptics_width: f32,
    /// How much of a steady rumble the grips keep (0 to 1; 1 all of it):
    /// each grip's speed less the rest of its floor ([`SteadyEase`]), so a
    /// car's rumble on the road is softer while a hit on top keeps all it
    /// adds.
    pub rumble_steady: f32,
    /// The title's rumble in a vehicle, times its usual (0 to 2), before the
    /// rest: test D11 found driving on the road still a little too strong.
    pub vehicle_rumble: f32,
    /// `rumble_balance` in a vehicle (-1 to 1; -1 all of the rumble in the
    /// left grip, twice as strong, and none in the right): test D15 found
    /// everything balanced at -0.3 but driving, which still felt stronger on
    /// the right; at -1 (test D16) the right grip was missed, at -0.6 (the
    /// left 1.6 times, the right 0.4 times; test D17) the right felt the
    /// stronger again, though the log had the left grip at about four times
    /// the right's speed: the controller's right grip is felt far more for its
    /// speed. At -0.85 (the left 1.85 times, the right 0.15; test D18) still
    /// a little stronger on the right, so the default is -0.93 (the left 1.93
    /// times, the right 0.07).
    pub vehicle_balance: f32,
    /// The title's trigger effects (the PS5 build's adaptive triggers) and
    /// its trigger motor levels in the grips, times their usual (0 to 2; 0
    /// off): a click where an effect's resistance begins or gives way, its
    /// vibration, each in its own trigger's grip.
    pub trigger_feel: f32,
    /// In a vehicle, R2 between this far below and above where the title's
    /// R2 effect's resistance begins (the PS5's throttle notch) counts as
    /// right there, so a steady pull holds a steady pace (0 to 0.15 of the
    /// pull; 0 off).
    pub trigger_hold: f32,
    pub phone: PhoneMode,
    pub phone_sound: PhoneSound,
    pub phone_rate: PhoneRate,
    pub police_radio: PoliceRadio,
    /// The police radio's and the siren whoop's level on the controller,
    /// times their usual (0 to 2; 0 off).
    pub police_volume: f32,
    /// Whether the controller's light shows the title's police lights, red
    /// and blue ([`PoliceLights`], [`light_colour_report`]), and whether a
    /// siren whoop ([`Whoop`]) plays on it when they start.
    pub police_light: bool,
    pub police_siren: bool,
    /// How bright the light's red and blue are (0 to 100 %).
    pub led_brightness: u8,
    /// The phone's sound's level on the controller (as sound or tones), or
    /// the grips' buzz while it rings, times its usual (0 to 2; 0 off).
    pub phone_volume: f32,
    pub reader: Reader,
}

/// A haptic sound peak at which a grip rumbles at full speed: about -6 dBFS
/// (the title's loudest haptic events peak around -5 dBFS, see `haptics`).
const HAPTIC_FULL: f32 = 0.5;
/// A side quieter than this (-40 dBFS) leaves its grip still, so faint
/// textures do not keep the grips humming.
const HAPTIC_FLOOR: f32 = 0.01;
/// How long a side's level holds after the peak that set it: the title
/// mixes a frame every 5.3 ms, so a steady sound holds a steady speed rather
/// than a flutter between its frames.
const HAPTIC_HOLD: f32 = 0.012;
/// How fast a grip's haptic rumble fades once its sound stops, after the
/// hold: to about a third in this many seconds. A motor cannot show a click
/// of a few milliseconds; held this long it is felt as a tap.
const HAPTIC_RELEASE: f32 = 0.05;

/// The title's haptic sounds as the grips' rumble: each side's level, which
/// follows the sound's peaks up at once, holds, and fades after them.
#[derive(Debug, Default)]
pub(super) struct HapticRumble {
    level: [f32; 2],
    /// Seconds since a peak last set each side's level.
    quiet: [f32; 2],
}

impl HapticRumble {
    /// Takes each side's loudest sample since the last call, `dt` seconds
    /// ago, and gives each grip's speed before the strengths: 0 to 1, more
    /// past full (kept, so [`Config::grip_rumble`] still sees which side is
    /// louder when both are past full).
    pub(super) fn update(&mut self, peaks: [f32; 2], dt: f32) -> [f32; 2] {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let mut speeds = [0.0; 2];
        for side in 0..2 {
            let (level, quiet) = (&mut self.level[side], &mut self.quiet[side]);
            *quiet += dt;
            let fading = dt.min(*quiet - HAPTIC_HOLD);
            if fading > 0.0 {
                *level *= (-fading / HAPTIC_RELEASE).exp();
            }
            let peak = peaks[side];
            if peak.is_finite() && peak > 0.0 && peak >= *level {
                *level = peak;
                *quiet = 0.0;
            }
            speeds[side] = ((*level - HAPTIC_FLOOR) / (HAPTIC_FULL - HAPTIC_FLOOR)).max(0.0);
        }
        speeds
    }
}

/// How fast a grip's floor (the steady part of its rumble) follows its
/// speed up: to about two thirds in this many seconds. A hit, a shot or a
/// crash is over before much of it counts as steady; a car's rumble held
/// for a second is steady.
const STEADY_RISE: f32 = 0.6;

/// Eases the steady part of the grips' rumble (`steam_rumble_steady`):
/// each grip's speed less a share of its floor, which drops at once with
/// the speed and follows it up over [`STEADY_RISE`]. A rumble held at one
/// speed is felt at `keep` times it; a hit on top of it keeps all it adds.
/// Test D9: with the trigger motors out of the grips in vehicles, driving
/// on the road still rumbled a little too strongly, hits felt fine; the
/// game's own rumble ran nearly all the time while driving.
#[derive(Debug, Default)]
pub(super) struct SteadyEase {
    floor: [f32; 2],
}

impl SteadyEase {
    /// Takes the grips' speeds `dt` seconds after the last call and gives
    /// them with `keep` (0 to 1) of their floor.
    pub(super) fn update(&mut self, speeds: (u16, u16), keep: f32, dt: f32) -> (u16, u16) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let keep = if keep.is_finite() { keep.clamp(0.0, 1.0) } else { 1.0 };
        let full = f32::from(u16::MAX);
        let rise = 1.0 - (-dt / STEADY_RISE).exp();
        let mut ease = |side: usize, speed: u16| {
            let speed = f32::from(speed) / full;
            let floor = &mut self.floor[side];
            if speed <= *floor {
                *floor = speed;
            } else {
                *floor += (speed - *floor) * rise;
            }
            ((speed - (1.0 - keep) * *floor).clamp(0.0, 1.0) * full).round() as u16
        };
        (ease(0, speeds.0), ease(1, speeds.1))
    }
}

/// How far the camera turns for a thumb moved across the whole right
/// trackpad at `steam_trackpad_sensitivity = 1`: about 115 degrees.
pub(super) const PAD_RADIANS: f32 = 2.0;

impl Default for Config {
    /// GTA VI's Default controller scheme (larp's docs): A jump, B crouch,
    /// L3 sprint, L3 + R3 focus. The upper grips take sprint and jump and the
    /// lower ones focus and crouch, so they work with a thumb on the camera.
    ///
    /// From the first test with the controller (2026-12-07): the gyro aims
    /// only while aiming, as Grip Sense says "touched" as soon as a finger is
    /// on a grip, which kept the gyro on whenever the controller was held;
    /// and the rumble is spread over both grips and softened, as the title's
    /// light motor alone (most of its rumble) buzzed in the right grip only.
    /// From the second test: the right trackpad turns 1.5 times as far while
    /// aiming. From the fourth (larp reading the controller in a game Steam
    /// started): the trackpad felt fast, no slower while aiming than not (the
    /// 1.5 undid the title's narrower view), and a resting thumb shook the
    /// camera; so it turns only once the thumb has moved 1 % of the pad's
    /// width. From the fifth: the camera stays still under a resting thumb,
    /// but 0.6 and 0.7 times that while aiming felt no different from not
    /// aiming (the title's own slower turn while aiming seems to go with its
    /// narrower view, so on screen the speed looks about the same): 0.5, and
    /// 0.4 times that while aiming. From test D4 (the haptic sounds' sides
    /// felt): the right grip felt stronger, most of all while just driving:
    /// the title's rumble there is mostly its light motor, which a mix of 0.8
    /// gave the right grip 60 % of, and its motors are not left and right
    /// anyway. The rumble now goes the same to both grips (mix 1), and left
    /// and right come from the haptic sounds alone. From test D5: with the
    /// same speed sent to both grips (the haptic sounds a touch louder on the
    /// left, if anything), the left grip still felt a little weaker. SDL's
    /// Steam Deck driver gives the left side's rumble 2 dB more gain than the
    /// right for the same speeds; its Steam Controller (2026) driver gives
    /// both 0, and SDL 3.4 lets no one else set it. A balance of -0.1 (the
    /// left 1.1 times, the right 0.9 times, about 1.7 dB apart) does much
    /// the same; tests D13 and D14 still felt the right grip stronger, so
    /// -0.3 (1.3 and 0.7 times, 5.4 dB apart).
    fn default() -> Self {
        Self {
            grips: [
                Binding::buttons(LEFT_STICK),               // L4: sprint
                Binding::buttons(A),                        // R4: jump
                Binding::buttons(LEFT_STICK | RIGHT_STICK), // L5: focus
                Binding::buttons(B),                        // R5: crouch
            ],
            left_pad: LeftPad::Dpad,
            left_pad_click: Binding::NONE,
            right_pad: RightPad::Camera,
            right_pad_click: Binding::buttons(RIGHT_STICK),
            gyro: Gyro::Aim,
            gyro_sensitivity: 1.0,
            trackpad_sensitivity: 0.5,
            trackpad_aim_sensitivity: 0.4,
            trackpad_deadzone: 0.01,
            invert_y: false,
            rumble_strength: 0.7,
            rumble_mix: 1.0,
            rumble_balance: -0.3,
            rumble_source: RumbleSource::Both,
            haptics_strength: 1.0,
            haptics_width: 2.0,
            rumble_steady: 0.7,
            vehicle_rumble: 0.9,
            vehicle_balance: -0.93,
            trigger_feel: 1.0,
            trigger_hold: 0.05,
            phone: PhoneMode::Both,
            phone_sound: PhoneSound::Audio,
            phone_rate: PhoneRate::Auto,
            police_radio: PoliceRadio::Driving,
            police_volume: 1.0,
            police_light: true,
            police_siren: true,
            led_brightness: 100,
            phone_volume: 1.0,
            reader: Reader::Larp,
        }
    }
}

impl Config {
    /// The settings in `ini` (`controls.ini`'s keys, as `mouse::parse_ini_text`
    /// reads them), each missing or unreadable one at its default; the
    /// unreadable ones are named in the returned list.
    pub(super) fn from_ini(ini: &HashMap<String, String>) -> (Self, Vec<String>) {
        let mut config = Self::default();
        let mut refused = Vec::new();
        let mut take = |key: &str, set: &mut dyn FnMut(&str) -> bool| {
            if let Some(value) = ini.get(key)
                && !set(value)
            {
                refused.push(format!("{key} = {value}"));
            }
        };
        for (at, key) in ["steam_l4", "steam_r4", "steam_l5", "steam_r5"].into_iter().enumerate() {
            take(key, &mut |v| Binding::parse(v).map(|b| config.grips[at] = b).is_some());
        }
        take("steam_left_pad", &mut |v| {
            let mode = match v.trim().to_ascii_lowercase().as_str() {
                "dpad" => LeftPad::Dpad,
                "click" => LeftPad::Click,
                "off" | "none" | "0" => LeftPad::Off,
                _ => return false,
            };
            config.left_pad = mode;
            true
        });
        take("steam_left_pad_click", &mut |v| Binding::parse(v).map(|b| config.left_pad_click = b).is_some());
        take("steam_right_pad", &mut |v| {
            let mode = match v.trim().to_ascii_lowercase().as_str() {
                "camera" | "mouse" => RightPad::Camera,
                "click" => RightPad::Click,
                "off" | "none" | "0" => RightPad::Off,
                _ => return false,
            };
            config.right_pad = mode;
            true
        });
        take("steam_right_pad_click", &mut |v| Binding::parse(v).map(|b| config.right_pad_click = b).is_some());
        take("steam_gyro", &mut |v| {
            let mode = match v.trim().to_ascii_lowercase().as_str() {
                "grip" | "gripsense" | "grip_sense" => Gyro::Grip,
                "stick" | "stick_touch" => Gyro::Stick,
                "aim" => Gyro::Aim,
                "always" | "on" | "1" => Gyro::Always,
                "off" | "none" | "0" => Gyro::Off,
                _ => return false,
            };
            config.gyro = mode;
            true
        });
        let number = |v: &str, range: std::ops::RangeInclusive<f32>, at: &mut f32| {
            v.trim().parse::<f32>().ok().filter(|n| n.is_finite() && range.contains(n)).map(|n| *at = n).is_some()
        };
        take("steam_gyro_sensitivity", &mut |v| number(v, 0.05..=10.0, &mut config.gyro_sensitivity));
        take("steam_trackpad_sensitivity", &mut |v| number(v, 0.05..=10.0, &mut config.trackpad_sensitivity));
        take("steam_trackpad_aim_sensitivity", &mut |v| {
            number(v, 0.1..=5.0, &mut config.trackpad_aim_sensitivity)
        });
        take("steam_trackpad_deadzone", &mut |v| number(v, 0.0..=0.1, &mut config.trackpad_deadzone));
        take("steam_rumble_strength", &mut |v| number(v, 0.0..=2.0, &mut config.rumble_strength));
        take("steam_rumble_mix", &mut |v| number(v, 0.0..=1.0, &mut config.rumble_mix));
        take("steam_rumble_balance", &mut |v| number(v, -0.5..=0.5, &mut config.rumble_balance));
        take("steam_haptics_strength", &mut |v| number(v, 0.0..=4.0, &mut config.haptics_strength));
        take("steam_haptics_width", &mut |v| number(v, 0.0..=4.0, &mut config.haptics_width));
        take("steam_rumble_steady", &mut |v| number(v, 0.0..=1.0, &mut config.rumble_steady));
        take("steam_vehicle_rumble", &mut |v| number(v, 0.0..=2.0, &mut config.vehicle_rumble));
        take("steam_vehicle_balance", &mut |v| number(v, -1.0..=1.0, &mut config.vehicle_balance));
        take("steam_police_radio", &mut |v| {
            config.police_radio = match v.trim().to_ascii_lowercase().as_str() {
                "driving" | "vehicle" | "car" => PoliceRadio::Driving,
                "always" | "on" | "1" => PoliceRadio::Always,
                "off" | "0" | "none" => PoliceRadio::Off,
                _ => return false,
            };
            true
        });
        take("steam_police_volume", &mut |v| number(v, 0.0..=2.0, &mut config.police_volume));
        let on_off = |v: &str, at: &mut bool| {
            *at = match v.trim().to_ascii_lowercase().as_str() {
                "on" | "1" | "true" | "yes" => true,
                "off" | "0" | "false" | "no" | "none" => false,
                _ => return false,
            };
            true
        };
        take("steam_police_light", &mut |v| on_off(v, &mut config.police_light));
        take("steam_police_siren", &mut |v| on_off(v, &mut config.police_siren));
        take("steam_led_brightness", &mut |v| {
            let brightness = v.trim().parse::<u8>().ok().filter(|n| *n <= 100);
            brightness.map(|n| config.led_brightness = n).is_some()
        });
        take("steam_trigger_feel", &mut |v| number(v, 0.0..=2.0, &mut config.trigger_feel));
        take("steam_trigger_hold", &mut |v| number(v, 0.0..=0.15, &mut config.trigger_hold));
        take("steam_phone_volume", &mut |v| number(v, 0.0..=2.0, &mut config.phone_volume));
        take("steam_phone", &mut |v| {
            config.phone = match v.trim().to_ascii_lowercase().as_str() {
                "both" | "tones" | "tone" => PhoneMode::Both,
                "controller" | "tones_only" | "controller_only" => PhoneMode::Controller,
                "buzz" | "vibrate" | "rumble" => PhoneMode::Buzz,
                "off" | "none" | "0" | "tv" => PhoneMode::Off,
                _ => return false,
            };
            true
        });
        take("steam_phone_sound", &mut |v| {
            config.phone_sound = match v.trim().to_ascii_lowercase().as_str() {
                "audio" | "sound" | "pcm" | "voice" | "stream" => PhoneSound::Audio,
                "tones" | "tone" => PhoneSound::Tones,
                _ => return false,
            };
            true
        });
        take("steam_phone_rate", &mut |v| {
            config.phone_rate = match v.trim().to_ascii_lowercase().as_str() {
                "auto" => PhoneRate::Auto,
                "8000" | "8" | "8k" | "8khz" => PhoneRate::Full,
                "4000" | "4" | "4k" | "4khz" => PhoneRate::Half,
                _ => return false,
            };
            true
        });
        take("steam_rumble_source", &mut |v| {
            config.rumble_source = match v.trim().to_ascii_lowercase().as_str() {
                "game" | "rumble" => RumbleSource::Game,
                "haptics" | "haptic" | "sound" => RumbleSource::Haptics,
                "both" => RumbleSource::Both,
                _ => return false,
            };
            true
        });
        take("steam_reader", &mut |v| {
            config.reader = match v.trim().to_ascii_lowercase().as_str() {
                "larp" => Reader::Larp,
                "steam" | "steam_input" => Reader::Steam,
                _ => return false,
            };
            true
        });
        take("steam_invert_y", &mut |v| match v.trim() {
            "1" | "true" | "on" => {
                config.invert_y = true;
                true
            }
            "0" | "false" | "off" => {
                config.invert_y = false;
                true
            }
            _ => false,
        });
        (config, refused)
    }

    /// Whether anything here turns the camera.
    pub(super) fn turns_camera(&self) -> bool {
        self.gyro != Gyro::Off || self.right_pad == RightPad::Camera
    }

    /// The left and right grips' rumble for the title's heavy (`low`) and
    /// light (`high`) motor speeds: each grip keeps `1 - mix / 2` of its own
    /// motor and takes `mix / 2` of the other's, then both are scaled by the
    /// strength. Nothing is made of silence.
    pub(super) fn rumble(&self, low: u16, high: u16) -> (u16, u16) {
        let share = self.rumble_mix.clamp(0.0, 1.0) / 2.0;
        let strength = self.rumble_strength.clamp(0.0, 2.0);
        let (low, high) = (f32::from(low), f32::from(high));
        let side = |own: f32, other: f32| {
            let speed = (own * (1.0 - share) + other * share) * strength;
            // Rounded, and full past full (a strength above 1).
            speed.round().clamp(0.0, f32::from(u16::MAX)) as u16
        };
        (side(low, high), side(high, low))
    }

    /// The left and right grips' speeds for the title's rumble `game` (its
    /// heavy and light motors' speeds) and its haptic sounds `haptic` (each
    /// side's speed from [`HapticRumble`]), as `rumble_source` says.
    ///
    /// The haptic sound's louder side sets its louder grip; the quieter grip
    /// gets that speed times the sides' ratio to the power `haptics_width`,
    /// so a sound panned to one side is felt there. The title's rumble, near
    /// the same in both grips, would cover that: while a sound is panned,
    /// its quieter side's rumble is cut the same way, as far as the sound
    /// outweighs the rumble. Each grip then takes the stronger of the sound
    /// and the rumble, not their sum, so a jolt both carry is not felt twice
    /// as hard. A sound the same on both sides leaves the rumble as it is.
    pub(super) fn grip_rumble(&self, game: (u16, u16), haptic: [f32; 2]) -> (u16, u16) {
        let game = match self.rumble_source {
            RumbleSource::Haptics => (0, 0),
            RumbleSource::Game | RumbleSource::Both => self.rumble(game.0, game.1),
        };
        if self.rumble_source == RumbleSource::Game {
            return self.balance(game);
        }
        let haptics = self.haptics_strength.clamp(0.0, 4.0);
        let [left, right] =
            haptic.map(|h| if h.is_finite() { (h * haptics).max(0.0) } else { 0.0 });
        let loud = left.max(right);
        if loud <= 0.0 {
            return self.balance(game);
        }
        let full = f32::from(u16::MAX);
        // The quieter side's share of the louder's speed.
        let share = (left.min(right) / loud).powf(self.haptics_width.clamp(0.0, 4.0));
        let louder = loud.min(1.0) * self.rumble_strength.clamp(0.0, 2.0) * full;
        let quieter = louder * share;
        // How much of the rumble's quieter side stays: all of it for a sound
        // the same on both sides or far weaker than the rumble.
        let (rumble_left, rumble_right) = (f32::from(game.0), f32::from(game.1));
        let pull = (louder / rumble_left.max(rumble_right)).min(1.0);
        let keep = 1.0 - pull * (1.0 - share);
        let ((sound_left, sound_right), (rumble_left, rumble_right)) = if left >= right {
            ((louder, quieter), (rumble_left, rumble_right * keep))
        } else {
            ((quieter, louder), (rumble_left * keep, rumble_right))
        };
        let speed = |speed: f32| speed.round().clamp(0.0, full) as u16;
        self.balance((speed(rumble_left.max(sound_left)), speed(rumble_right.max(sound_right))))
    }

    /// These settings as the grips take them now: in a vehicle (`driving`),
    /// the rumble balanced by `vehicle_balance`.
    pub(super) fn balanced_for(&self, driving: bool) -> Self {
        if driving { Self { rumble_balance: self.vehicle_balance, ..*self } } else { *self }
    }

    /// The title's motor speeds as the grips take them: in a vehicle
    /// (`driving`), times `vehicle_rumble`.
    pub(super) fn vehicle(&self, (low, high): (u16, u16), driving: bool) -> (u16, u16) {
        if !driving {
            return (low, high);
        }
        let times = self.vehicle_rumble.clamp(0.0, 2.0);
        let speed = |s: u16| (f32::from(s) * times).round().clamp(0.0, f32::from(u16::MAX)) as u16;
        (speed(low), speed(high))
    }

    /// The title's rumble alone in the grips ([`Self::rumble`]), balanced.
    pub(super) fn game_rumble(&self, low: u16, high: u16) -> (u16, u16) {
        self.balance(self.rumble(low, high))
    }

    /// The grips' speeds: the title's rumble and, when `sounds` (the haptic
    /// sounds can be heard), its haptic sounds ([`Self::grip_rumble`]), and
    /// in each grip the strongest of that, its trigger's feel `triggers`
    /// ([`TriggerFeel`], 0 to 1) at `trigger_feel`, and the phone's buzz
    /// `phone` ([`PhoneBuzz`], 0 to 1) at `phone_volume`, each at
    /// `rumble_strength`.
    pub(super) fn grips(
        &self,
        game: (u16, u16),
        haptic: [f32; 2],
        triggers: [f32; 2],
        phone: f32,
        sounds: bool,
    ) -> (u16, u16) {
        let rumble = if sounds {
            self.grip_rumble(game, haptic)
        } else {
            self.game_rumble(game.0, game.1)
        };
        let strength = self.rumble_strength.clamp(0.0, 2.0);
        let full = f32::from(u16::MAX);
        let speed = |t: f32, times: f32| {
            if t.is_finite() {
                ((t.clamp(0.0, 1.0) * times * strength).min(1.0) * full).round() as u16
            } else {
                0
            }
        };
        let feel = self.trigger_feel.clamp(0.0, 2.0);
        let buzz = speed(phone, self.phone_volume.clamp(0.0, 2.0));
        let (left, right) =
            self.balance((speed(triggers[0], feel).max(buzz), speed(triggers[1], feel).max(buzz)));
        (rumble.0.max(left), rumble.1.max(right))
    }

    /// Whether the grips want the title's trigger effects.
    pub(super) fn wants_triggers(&self) -> bool {
        self.trigger_feel > 0.0 || self.trigger_hold > 0.0
    }

    /// The grips' speeds (left, right) moved toward one grip as
    /// `rumble_balance` says (-1 to 1, `vehicle_balance`'s range); past full
    /// stays full.
    fn balance(&self, (left, right): (u16, u16)) -> (u16, u16) {
        let balance = self.rumble_balance.clamp(-1.0, 1.0);
        if balance == 0.0 {
            return (left, right);
        }
        let side = |speed: u16, by: f32| {
            (f32::from(speed) * by).round().clamp(0.0, f32::from(u16::MAX)) as u16
        };
        (side(left, 1.0 - balance), side(right, 1.0 + balance))
    }

    /// Whether the grips want the title's haptic sounds.
    pub(super) fn wants_haptics(&self) -> bool {
        self.rumble_source != RumbleSource::Game
    }
}

/// The `steam_*` settings of `controls.ini`, read once.
pub(super) fn config() -> Config {
    static CONFIG: std::sync::OnceLock<Config> = std::sync::OnceLock::new();
    *CONFIG.get_or_init(|| {
        let path = super::mouse::controls_path();
        let text = std::fs::read(&path).map(|bytes| super::mouse::decode_controls(&bytes)).unwrap_or_default();
        let (config, refused) = Config::from_ini(&super::mouse::parse_ini_text(&text));
        for setting in refused {
            tracing::warn!("controls.ini: a Steam Controller setting is not understood, its default is kept: {setting}");
        }
        tracing::info!(?config, "controls.ini: Steam Controller (2026) settings");
        config
    })
}

/// What a Steam Controller (2026) gives besides an Xbox pad's controls, in
/// one read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Extras {
    /// L4, R4, L5, R5.
    pub grips: [bool; 4],
    pub left_click: bool,
    pub right_click: bool,
    /// Where a thumb touches each trackpad, 0 to 1 across, y down.
    pub left_touch: Option<[f32; 2]>,
    pub right_touch: Option<[f32; 2]>,
    /// Angular speed in radians a second, SDL's axes: x pitch (front up
    /// positive), y yaw (turning left positive), z roll. `None` without one.
    pub gyro: Option<[f32; 3]>,
    /// Grip Sense, left and right hand; `None` when SDL does not say.
    pub grip_sense: Option<[bool; 2]>,
    /// The sticks' touch, left and right; `None` when SDL does not say.
    pub stick_touch: Option<[bool; 2]>,
    /// Whether the player sits in a vehicle, where the left trigger brakes
    /// instead of aiming (`crate::vehicle::seat`; on foot when unknown).
    pub in_vehicle: bool,
    /// Where the title's R2 effect's resistance begins (0 to 1 of the pull),
    /// while it has one ([`resistance_start`]).
    pub r2_notch: Option<f32>,
}

/// A camera turn in radians: heading (left positive, as the title's
/// heading), pitch (up positive).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Turn {
    pub heading: f32,
    pub pitch: f32,
}

/// The gyro's bias (its reading at rest), learnt while the controller is
/// held still, as gyro aiming does: without it a still controller turns the
/// camera slowly on its own.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct GyroBias {
    bias: [f32; 3],
    /// A short average of the readings, to tell stillness from motion.
    recent: Option<[f32; 3]>,
    /// For how long the readings have stayed near their short average.
    still_for: f32,
    learnt: bool,
}

/// Readings within this of their short average (radians a second, about
/// 1.7 degrees a second) are the controller at rest.
const STILL_SPREAD: f32 = 0.03;
/// And a controller at rest turns slower than this (about 6 degrees a second).
const STILL_SPEED: f32 = 0.1;
/// Rest for this long (seconds) before the bias is learnt from it.
const STILL_TIME: f32 = 0.5;
/// How fast the short average and the bias follow the readings (seconds).
const RECENT_TAU: f32 = 0.1;
const BIAS_TAU: f32 = 1.0;
/// Speeds below this (after the bias) are scaled down towards nothing, so
/// that a hand's tremor and the sensor's noise do not shake the view, while
/// slow aiming still moves it (radians a second, about 0.6 degrees a second).
const TIGHTEN: f32 = 0.01;

impl GyroBias {
    /// `raw` with the bias taken off and the smallest speeds tightened, the
    /// bias learnt from `raw` when the controller is still; `dt` seconds
    /// since the last reading.
    pub(super) fn correct(&mut self, raw: [f32; 3], dt: f32) -> [f32; 3] {
        let dt = dt.clamp(0.0, 0.05);
        let recent = self.recent.get_or_insert(raw);
        let k = dt / (RECENT_TAU + dt);
        for axis in 0..3 {
            recent[axis] += (raw[axis] - recent[axis]) * k;
        }
        let near = (0..3).all(|axis| (raw[axis] - recent[axis]).abs() < STILL_SPREAD);
        let slow = raw.iter().all(|v| v.abs() < STILL_SPEED);
        self.still_for = if near && slow { self.still_for + dt } else { 0.0 };
        if self.still_for >= STILL_TIME {
            let k = if self.learnt { dt / (BIAS_TAU + dt) } else { 1.0 };
            for axis in 0..3 {
                self.bias[axis] += (recent[axis] - self.bias[axis]) * k;
            }
            self.learnt = true;
        }
        let mut out = [0.0; 3];
        for axis in 0..3 {
            let v = raw[axis] - self.bias[axis];
            out[axis] = if v.abs() < TIGHTEN { v * v.abs() / TIGHTEN } else { v };
        }
        out
    }
}

/// A Steam Controller's state between reads.
#[derive(Debug, Default)]
pub(super) struct Mapper {
    bias: GyroBias,
    /// While a thumb is on the right trackpad: the point the camera has
    /// followed it to, never further than the dead zone from the thumb.
    right_anchor: Option<[f32; 2]>,
}

/// `anchor` dragged towards `thumb` until it is no further than `radius`
/// from it, as a loose joint: a thumb wobbling within `radius` of where it
/// rests moves nothing, and a thumb that moves on moves it all the way after
/// the first `radius`.
fn follow(anchor: [f32; 2], thumb: [f32; 2], radius: f32) -> [f32; 2] {
    let (dx, dy) = (thumb[0] - anchor[0], thumb[1] - anchor[1]);
    let distance = dx.hypot(dy);
    if distance <= radius {
        return anchor;
    }
    let slack = radius / distance;
    [thumb[0] - dx * slack, thumb[1] - dy * slack]
}

/// A trackpad click under the thumb at `touch` as a d-pad direction: the
/// side of the pad's middle the thumb is furthest towards; none at the very
/// middle.
pub(super) fn dpad_at(touch: Option<[f32; 2]>) -> u32 {
    let Some([x, y]) = touch else {
        return 0;
    };
    let (dx, dy) = (x - 0.5, y - 0.5);
    if dx.hypot(dy) < 0.1 {
        0
    } else if dx.abs() > dy.abs() {
        if dx > 0.0 { RIGHT } else { LEFT }
    } else if dy > 0.0 {
        DOWN
    } else {
        UP
    }
}

impl Mapper {
    /// Presses the controls `config` binds to `extras` on `state` and gives
    /// the camera turn of this read, `dt` seconds after the last.
    pub(super) fn map(&mut self, config: &Config, extras: &Extras, state: &mut PadState, dt: f32) -> Turn {
        for (held, binding) in extras.grips.into_iter().zip(config.grips) {
            if held {
                binding.apply(state);
            }
        }
        match config.left_pad {
            LeftPad::Dpad if extras.left_click => state.buttons |= dpad_at(extras.left_touch),
            LeftPad::Click if extras.left_click => config.left_pad_click.apply(state),
            _ => {}
        }
        if config.right_pad != RightPad::Off && extras.right_click {
            config.right_pad_click.apply(state);
        }
        let invert = if config.invert_y { -1.0 } else { 1.0 };
        let mut turn = Turn::default();
        // The right trackpad: the thumb's motion since the last read, as a
        // mouse, less its wobble within the dead zone.
        let touch = (config.right_pad == RightPad::Camera).then_some(extras.right_touch).flatten();
        self.right_anchor = match (touch, self.right_anchor) {
            (Some(thumb), Some(anchor)) => {
                let [x, y] = follow(anchor, thumb, config.trackpad_deadzone);
                let aim = if aiming(extras, state) { config.trackpad_aim_sensitivity } else { 1.0 };
                let scale = PAD_RADIANS * config.trackpad_sensitivity * aim;
                // Thumb right: turn right (heading down); thumb up (y down): look up.
                turn.heading -= (x - anchor[0]) * scale;
                turn.pitch -= (y - anchor[1]) * scale * invert;
                Some([x, y])
            }
            // The first touch only sets the start; a lift forgets it.
            _ => touch,
        };
        if let Some(raw) = extras.gyro {
            let [pitch, yaw, _roll] = self.bias.correct(raw, dt);
            if gyro_on(config.gyro, extras, state) {
                let scale = config.gyro_sensitivity * dt.clamp(0.0, 0.05);
                turn.heading += yaw * scale;
                turn.pitch += pitch * scale * invert;
            }
        }
        // In a vehicle, R2 near the notch is held right at it.
        if let Some(notch) = extras.r2_notch
            && extras.in_vehicle
            && config.trigger_hold > 0.0
            && (state.right_trigger - notch).abs() <= config.trigger_hold
        {
            state.right_trigger = notch;
        }
        turn
    }
}

/// How long a trigger click is held in the grip: a motor cannot show less.
const CLICK_TIME: f32 = 0.04;
/// A trigger past this little has a finger on it: a trigger's vibration is
/// felt only then, as on a DualSense.
const FINGER_ON: f32 = 0.05;
/// A trigger effect's vibration in the grip, times its amplitude's share:
/// the DualSense's trigger motors are small.
const TRIGGER_BUZZ: f32 = 0.5;
/// The title's trigger motor levels (Xbox impulse triggers) in the grips,
/// on foot only: the grips' motors are far stronger than a trigger's, and in
/// a vehicle the haptic sounds and the rumble already carry the road (test
/// D7: at 0.7 and in vehicles too, driving on the road and through bushes
/// rumbled too strongly).
const TRIGGER_MOTOR: f32 = 0.35;

/// A phone sound counts as still playing this long after it was last seen.
const PHONE_HOLD: f32 = 0.15;
/// A phone sound plays this long before the grips buzz: the phone's short
/// clicks and beeps do not.
pub(super) const PHONE_START: f32 = 0.3;
/// The buzz while a phone sound plays: on this long, then off this long.
const BUZZ_ON: f32 = 0.6;
const BUZZ_OFF: f32 = 0.4;
/// The buzz's speed (0 to 1), before the strengths.
const BUZZ_SPEED: f32 = 0.6;
/// No buzz once a phone sound has played this long: a ring goes to the
/// voicemail before, and a call's voices may take the same route.
const PHONE_LONGEST: f32 = 20.0;

/// The grips' buzz while the phone rings: the title's sounds for the pad
/// speaker (route 6), which a Steam Controller (2026) has none of, felt as a
/// phone on vibrate, the sound staying on the speakers.
#[derive(Debug, Default)]
pub(super) struct PhoneBuzz {
    /// Seconds since the phone sound began (0 while there is none).
    clock: f32,
    /// When the current phone sound began and was last seen.
    playing: Option<(f32, f32)>,
}

impl PhoneBuzz {
    /// Takes whether a phone sound played since the last read, `dt` seconds
    /// ago, and gives the buzz's speed (0 to 1, before the strengths) and,
    /// when a phone sound ended, how long it played.
    pub(super) fn update(&mut self, seen: bool, dt: f32) -> (f32, Option<f32>) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.clock += dt;
        let mut ended = None;
        self.playing = match (self.playing, seen) {
            (None, false) => {
                self.clock = 0.0;
                None
            }
            (None, true) => {
                self.clock = 0.0;
                Some((0.0, 0.0))
            }
            (Some((began, _)), true) => Some((began, self.clock)),
            (Some((began, last)), false) if self.clock - last > PHONE_HOLD => {
                ended = Some(last - began);
                None
            }
            (playing, false) => playing,
        };
        let speed = match self.playing {
            // Up to when it was last seen: a beep ended does not grow into a
            // ring while it is held.
            Some((began, last)) => {
                let length = last - began;
                let phase = (length - PHONE_START).rem_euclid(BUZZ_ON + BUZZ_OFF);
                if (PHONE_START..PHONE_LONGEST).contains(&length) && phase < BUZZ_ON {
                    BUZZ_SPEED
                } else {
                    0.0
                }
            }
            None => 0.0,
        };
        (speed, ended)
    }
}

/// The zone (0 to 9) of a trigger pulled `pull` (0 to 1), as the effects
/// count their positions.
fn zone(pull: f32) -> usize {
    ((pull.clamp(0.0, 1.0) * 10.0) as usize).min(9)
}

/// Where `effect`'s resistance begins (0 to 1 of the pull); none for an
/// effect without one or with it from the very start.
pub(super) fn resistance_start(effect: Effect) -> Option<f32> {
    let at = match effect {
        Effect::Feedback { position, strength } if strength > 0 => position,
        Effect::Weapon { start, .. } | Effect::Slope { start, .. } => start,
        Effect::MultiFeedback(zones) => zones.iter().position(|&z| z > 0)? as u8,
        _ => return None,
    };
    (at > 0 && at < 10).then(|| f32::from(at) / 10.0)
}

/// The click a trigger moved from `from` to `to` under `effect` gives (its
/// speed, 0 to 1): where a resistance begins (either way), and a stronger
/// one where a weapon's gives way (pulled through); none otherwise.
fn click(effect: Effect, from: f32, to: f32) -> Option<f32> {
    let crossed = |at: u8| (from < f32::from(at) / 10.0) != (to < f32::from(at) / 10.0);
    let share = |strength: u8| f32::from(strength.min(8)) / 8.0;
    let tick = |strength: u8| 0.3 + 0.5 * share(strength);
    let snap = |strength: u8| 0.6 + 0.4 * share(strength);
    match effect {
        Effect::Weapon { start, end, strength } => {
            if from < to && crossed(end) {
                Some(snap(strength))
            } else {
                (start > 0 && crossed(start)).then(|| tick(strength))
            }
        }
        Effect::Feedback { position, strength } => {
            (position > 0 && strength > 0 && crossed(position)).then(|| tick(strength))
        }
        Effect::Slope { start, start_strength, end_strength, .. } => {
            (start > 0 && crossed(start)).then(|| tick(start_strength.max(end_strength)))
        }
        Effect::MultiFeedback(zones) => {
            let (was, is) = (zone(from), zone(to));
            let passed = if was < is { was + 1..=is } else { is..=was.checked_sub(1)? };
            let strongest = passed.map(|z| zones[z]).max()?;
            (strongest > zones[was]).then(|| tick(strongest))
        }
        _ => None,
    }
}

/// The vibration (0 to 1) `effect` gives a trigger pulled `pull`, with a
/// finger on it.
fn buzz(effect: Effect, pull: f32) -> f32 {
    if pull < FINGER_ON {
        return 0.0;
    }
    let amplitude = match effect {
        Effect::Vibration { position, amplitude, .. } if pull >= f32::from(position) / 10.0 => {
            amplitude
        }
        Effect::MultiVibration { amplitudes, .. } => amplitudes[zone(pull)],
        _ => 0,
    };
    f32::from(amplitude.min(8)) / 8.0 * TRIGGER_BUZZ
}

/// The title's trigger effects and trigger motor levels as each trigger's
/// grip feels them.
#[derive(Debug, Default)]
pub(super) struct TriggerFeel {
    /// Each trigger's pull at the last read.
    last: [Option<f32>; 2],
    /// Each grip's click: seconds left, and its speed.
    clicks: [(f32, f32); 2],
}

impl TriggerFeel {
    /// Takes L2's and R2's effects, their pulls (0 to 1) and the title's
    /// trigger motor levels this read (left out while `driving`), `dt`
    /// seconds after the last, and gives each grip's speed (0 to 1) before
    /// the strengths, and how many clicks began.
    pub(super) fn update(
        &mut self,
        effects: [Effect; 2],
        pulls: [f32; 2],
        levels: [f32; 2],
        driving: bool,
        dt: f32,
    ) -> ([f32; 2], u32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let mut speeds = [0.0; 2];
        let mut began = 0;
        for side in 0..2 {
            let pull = if pulls[side].is_finite() { pulls[side].clamp(0.0, 1.0) } else { 0.0 };
            let (left, speed) = &mut self.clicks[side];
            *left -= dt;
            if let Some(from) = self.last[side].replace(pull)
                && let Some(strength) = click(effects[side], from, pull)
            {
                (*left, *speed) = (CLICK_TIME, strength);
                began += 1;
            }
            let clicking = if *left > 0.0 { *speed } else { 0.0 };
            let level = if levels[side].is_finite() && !driving {
                levels[side].clamp(0.0, 1.0)
            } else {
                0.0
            };
            speeds[side] = clicking.max(buzz(effects[side], pull)).max(level * TRIGGER_MOTOR);
        }
        (speeds, began)
    }
}

/// Whether the player aims: the left trigger past half way, on foot (in a
/// vehicle it brakes). `state` with the bindings applied.
fn aiming(extras: &Extras, state: &PadState) -> bool {
    !extras.in_vehicle && state.left_trigger > 0.5
}

/// Whether the gyro turns the camera now (`state` with the bindings applied).
fn gyro_on(mode: Gyro, extras: &Extras, state: &PadState) -> bool {
    let aiming = aiming(extras, state);
    match mode {
        Gyro::Grip => extras.grip_sense.map_or(aiming, |[left, right]| left || right),
        Gyro::Stick => extras.stick_touch.map_or(aiming, |[_, right]| right),
        Gyro::Aim => aiming,
        Gyro::Always => true,
        Gyro::Off => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ini(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn bindings_name_pad_controls_alone_or_together() {
        assert_eq!(Binding::parse("a"), Some(Binding::buttons(A)));
        assert_eq!(Binding::parse(" LS + RS "), Some(Binding::buttons(LEFT_STICK | RIGHT_STICK)));
        assert_eq!(Binding::parse("l1+r1"), Some(Binding::buttons(LEFT_SHOULDER | RIGHT_SHOULDER)));
        assert_eq!(Binding::parse("dpad_up"), Some(Binding::buttons(UP)));
        assert_eq!(Binding::parse("view"), Some(Binding::buttons(VIEW)));
        let triggers = Binding::parse("lt+r2").unwrap();
        assert!(triggers.left_trigger && triggers.right_trigger && triggers.buttons == 0);
        assert_eq!(Binding::parse("none"), Some(Binding::NONE));
        assert_eq!(Binding::parse(""), Some(Binding::NONE));
        assert_eq!(Binding::parse("a+jump"), None);
        assert_eq!(Binding::parse("sprint"), None);
    }

    #[test]
    fn the_defaults_follow_the_games_default_scheme() {
        let (config, refused) = Config::from_ini(&HashMap::new());
        assert!(refused.is_empty());
        assert_eq!(config, Config::default());
        assert_eq!(config.grips[0].buttons, LEFT_STICK, "L4 sprints (L3)");
        assert_eq!(config.grips[1].buttons, A, "R4 jumps (A)");
        assert_eq!(config.grips[2].buttons, LEFT_STICK | RIGHT_STICK, "L5 focuses (L3 + R3)");
        assert_eq!(config.grips[3].buttons, B, "R5 crouches (B)");
        assert_eq!(config.gyro, Gyro::Aim, "the gyro aims while aiming only");
        assert_eq!(config.reader, Reader::Larp, "larp reads the controller, Steam started or not");
        assert_eq!(config.rumble_source, RumbleSource::Both);
        assert_eq!(config.rumble_balance, -0.3, "the left grip stronger (tests D13, D14)");
        assert_eq!(config.vehicle_balance, -0.93, "left strong in a vehicle (tests D15-D18)");
        assert_eq!(config.police_radio, PoliceRadio::Driving, "the police radio while driving");
        assert_eq!((config.police_volume, config.led_brightness), (1.0, 100));
        assert!(config.police_light && config.police_siren);
        assert_eq!(config.rumble_steady, 0.7, "a steady rumble eased");
        assert_eq!(config.rumble_strength, 0.7, "test D11: a little less");
        assert_eq!(config.vehicle_rumble, 0.9, "and in a vehicle less still");
        assert_eq!(config.vehicle((10_000, 60_000), false), (10_000, 60_000));
        assert_eq!(config.vehicle((10_000, 60_000), true), (9_000, 54_000));
        assert_eq!((config.trigger_feel, config.trigger_hold), (1.0, 0.05));
        assert_eq!(
            (config.phone, config.phone_volume),
            (PhoneMode::Both, 1.0),
            "the controller plays the phone's sounds, and the speakers too"
        );
        assert_eq!(config.phone_sound, PhoneSound::Audio, "as sound, not tones");
        assert_eq!(config.phone_rate, PhoneRate::Auto, "the rate by the connection");
        assert!(config.wants_triggers());
        assert!(config.turns_camera());
    }

    #[test]
    fn the_ini_sets_each_setting_and_names_what_it_cannot_read() {
        let (config, refused) = Config::from_ini(&ini(&[
            ("steam_l4", "x"),
            ("steam_r4", "rt"),
            ("steam_l5", "jump"),
            ("steam_left_pad", "click"),
            ("steam_left_pad_click", "view"),
            ("steam_right_pad", "off"),
            ("steam_gyro", "aim"),
            ("steam_gyro_sensitivity", "2.5"),
            ("steam_trackpad_sensitivity", "99"),
            ("steam_trackpad_aim_sensitivity", "2"),
            ("steam_trackpad_deadzone", "0.03"),
            ("steam_invert_y", "1"),
            ("steam_rumble_strength", "0.5"),
            ("steam_rumble_mix", "1.5"),
            ("steam_rumble_balance", "-0.4"),
            ("steam_reader", "steam_input"),
            ("steam_rumble_source", "Haptics"),
            ("steam_haptics_strength", "1.5"),
            ("steam_haptics_width", "3"),
            ("steam_rumble_steady", "0.5"),
            ("steam_vehicle_rumble", "1.2"),
            ("steam_vehicle_balance", "-0.8"),
            ("steam_police_radio", "Always"),
            ("steam_police_volume", "0.5"),
            ("steam_police_light", "off"),
            ("steam_police_siren", "Off"),
            ("steam_led_brightness", "40"),
            ("steam_trigger_feel", "0.5"),
            ("steam_trigger_hold", "0.2"),
            ("steam_phone_volume", "1.5"),
            ("steam_phone", "Buzz"),
        ]));
        assert_eq!(config.grips[0], Binding::buttons(X));
        assert!(config.grips[1].right_trigger);
        assert_eq!(config.grips[2], Config::default().grips[2], "unknown name keeps the default");
        assert_eq!(config.left_pad, LeftPad::Click);
        assert_eq!(config.left_pad_click, Binding::buttons(VIEW));
        assert_eq!(config.right_pad, RightPad::Off);
        assert_eq!(config.gyro, Gyro::Aim);
        assert_eq!(config.gyro_sensitivity, 2.5);
        assert_eq!(config.trackpad_sensitivity, 0.5, "out of range keeps the default");
        assert_eq!(config.trackpad_aim_sensitivity, 2.0);
        assert_eq!(config.trackpad_deadzone, 0.03);
        assert!(config.invert_y);
        assert_eq!(config.rumble_strength, 0.5);
        assert_eq!(config.rumble_mix, 1.0, "out of range keeps the default");
        assert_eq!(config.rumble_balance, -0.4);
        assert_eq!(config.reader, Reader::Steam);
        assert_eq!(config.rumble_source, RumbleSource::Haptics);
        assert_eq!(config.haptics_strength, 1.5);
        assert_eq!(config.haptics_width, 3.0);
        assert_eq!(config.rumble_steady, 0.5);
        assert_eq!(config.vehicle_rumble, 1.2);
        assert_eq!((config.vehicle_balance, config.police_radio), (-0.8, PoliceRadio::Always));
        assert_eq!((config.police_volume, config.led_brightness), (0.5, 40));
        assert!(!config.police_light && !config.police_siren);
        assert_eq!(config.trigger_feel, 0.5);
        assert_eq!(config.trigger_hold, 0.05, "out of range keeps the default");
        assert_eq!((config.phone, config.phone_volume), (PhoneMode::Buzz, 1.5));
        assert_eq!(
            refused,
            [
                "steam_l5 = jump",
                "steam_trackpad_sensitivity = 99",
                "steam_rumble_mix = 1.5",
                "steam_trigger_hold = 0.2"
            ]
        );
        let (off, _) = Config::from_ini(&ini(&[("steam_gyro", "off"), ("steam_right_pad", "click")]));
        assert!(!off.turns_camera());
        let (phone, refused) = Config::from_ini(&ini(&[("steam_phone", "loud"), ("steam_phone_volume", "3")]));
        assert_eq!((phone.phone, phone.phone_volume), (PhoneMode::Both, 1.0), "unread: the defaults");
        assert_eq!(refused.len(), 2);
        let (tv, _) = Config::from_ini(&ini(&[("steam_phone", "off")]));
        assert_eq!(tv.phone, PhoneMode::Off);
        assert!(!tv.phone.tones() && !PhoneMode::Buzz.tones());
        let (tones, refused) = Config::from_ini(&ini(&[("steam_phone_sound", "Tones")]));
        assert_eq!((tones.phone_sound, refused.len()), (PhoneSound::Tones, 0));
        let (sound, refused) = Config::from_ini(&ini(&[("steam_phone_sound", "midi")]));
        let read = (sound.phone_sound, refused.len());
        assert_eq!(read, (PhoneSound::Audio, 1), "unread: the default");
        let rates = [("4000", PhoneRate::Half), ("8k", PhoneRate::Full), ("Auto", PhoneRate::Auto)];
        for (value, rate) in rates {
            let (config, refused) = Config::from_ini(&ini(&[("steam_phone_rate", value)]));
            assert_eq!((config.phone_rate, refused.len()), (rate, 0), "{value}");
        }
        let (fast, refused) = Config::from_ini(&ini(&[("steam_phone_rate", "16000")]));
        assert_eq!((fast.phone_rate, refused.len()), (PhoneRate::Auto, 1), "unread: the default");
        let (alone, _) = Config::from_ini(&ini(&[("steam_phone", "Controller")]));
        assert_eq!(alone.phone, PhoneMode::Controller);
        assert!(alone.phone.tones() && PhoneMode::Both.tones());
    }

    #[test]
    fn grip_buttons_press_their_bindings_and_nothing_else() {
        let config = Config::default();
        let mut mapper = Mapper::default();
        let mut state = PadState {
            buttons: X,
            left_x: 0.3,
            ..Default::default()
        };
        let extras = Extras {
            grips: [true, false, false, true],
            ..Default::default()
        };
        let turn = mapper.map(&config, &extras, &mut state, 0.001);
        assert_eq!(state.buttons, X | LEFT_STICK | B);
        assert_eq!(state.left_x, 0.3, "the sticks are left alone");
        assert_eq!(turn, Turn::default());
        // A trigger binding pulls it fully.
        let mut config = Config::default();
        config.grips[1] = Binding::parse("lt").unwrap();
        let mut state = PadState::default();
        let extras = Extras {
            grips: [false, true, false, false],
            ..Default::default()
        };
        mapper.map(&config, &extras, &mut state, 0.001);
        assert_eq!((state.left_trigger, state.buttons), (1.0, 0));
    }

    #[test]
    fn the_left_trackpad_clicks_the_dpad_direction_under_the_thumb() {
        assert_eq!(dpad_at(Some([0.5, 0.05])), UP);
        assert_eq!(dpad_at(Some([0.5, 0.95])), DOWN);
        assert_eq!(dpad_at(Some([0.1, 0.45])), LEFT);
        assert_eq!(dpad_at(Some([0.9, 0.6])), RIGHT);
        assert_eq!(dpad_at(Some([0.52, 0.5])), 0, "the very middle presses nothing");
        assert_eq!(dpad_at(None), 0);
        let mut mapper = Mapper::default();
        let mut state = PadState::default();
        let touching = Extras {
            left_touch: Some([0.5, 0.1]),
            ..Default::default()
        };
        // Touch alone presses nothing; the click does.
        mapper.map(&Config::default(), &touching, &mut state, 0.001);
        assert_eq!(state.buttons, 0);
        mapper.map(&Config::default(), &Extras { left_click: true, ..touching }, &mut state, 0.001);
        assert_eq!(state.buttons, UP);
        // The right trackpad's click is R3.
        let mut state = PadState::default();
        mapper.map(&Config::default(), &Extras { right_click: true, ..Default::default() }, &mut state, 0.001);
        assert_eq!(state.buttons, RIGHT_STICK);
    }

    #[test]
    fn the_right_trackpad_turns_the_camera_by_the_thumbs_motion() {
        let config = Config {
            trackpad_sensitivity: 1.0,
            trackpad_deadzone: 0.0,
            ..Config::default()
        };
        let mut mapper = Mapper::default();
        let at = |x, y| Extras {
            right_touch: Some([x, y]),
            ..Default::default()
        };
        // The first touch only sets the start.
        assert_eq!(mapper.map(&config, &at(0.5, 0.5), &mut PadState::default(), 0.001), Turn::default());
        // A quarter of the pad right and up: turn right, look up.
        let turn = mapper.map(&config, &at(0.75, 0.25), &mut PadState::default(), 0.001);
        assert!((turn.heading + 0.25 * PAD_RADIANS).abs() < 1e-6, "{turn:?}");
        assert!((turn.pitch - 0.25 * PAD_RADIANS).abs() < 1e-6, "{turn:?}");
        // Lifted, then touched elsewhere: no jump.
        mapper.map(&config, &Extras::default(), &mut PadState::default(), 0.001);
        assert_eq!(mapper.map(&config, &at(0.1, 0.9), &mut PadState::default(), 0.001), Turn::default());
        // Inverted looks down instead.
        let inverted = Config { invert_y: true, ..config };
        let turn = mapper.map(&inverted, &at(0.1, 0.8), &mut PadState::default(), 0.001);
        assert!(turn.pitch < 0.0 && turn.heading == 0.0, "{turn:?}");
    }

    #[test]
    fn grip_sense_turns_the_gyro_on_and_off() {
        let config = Config {
            gyro: Gyro::Grip,
            ..Config::default()
        };
        // Ten degrees a second of yaw (left) and five of pitch (up), for 10 ms.
        let gyro = Some([5f32.to_radians(), 10f32.to_radians(), 0.0]);
        let held = Extras {
            gyro,
            grip_sense: Some([false, true]),
            ..Default::default()
        };
        let mut mapper = Mapper::default();
        let turn = mapper.map(&config, &held, &mut PadState::default(), 0.01);
        assert!((turn.heading - 0.1f32.to_radians()).abs() < 1e-6, "{turn:?}");
        assert!((turn.pitch - 0.05f32.to_radians()).abs() < 1e-6, "{turn:?}");
        // Released: no turn.
        let released = Extras {
            grip_sense: Some([false, false]),
            ..held
        };
        assert_eq!(mapper.map(&config, &released, &mut PadState::default(), 0.01), Turn::default());
        // Without Grip Sense from SDL the gyro turns while aiming (left trigger).
        let unknown = Extras { grip_sense: None, ..held };
        assert_eq!(mapper.map(&config, &unknown, &mut PadState::default(), 0.01), Turn::default());
        let aiming = &mut PadState {
            left_trigger: 0.8,
            ..Default::default()
        };
        assert!(mapper.map(&config, &unknown, aiming, 0.01).heading > 0.0);
        // Twice the sensitivity, twice the turn; off, none.
        let double = Config {
            gyro_sensitivity: 2.0,
            ..config
        };
        let turn = mapper.map(&double, &held, &mut PadState::default(), 0.01);
        assert!((turn.heading - 0.2f32.to_radians()).abs() < 1e-6, "{turn:?}");
        let off = Config { gyro: Gyro::Off, ..config };
        assert_eq!(mapper.map(&off, &held, &mut PadState::default(), 0.01), Turn::default());
        // The stick-touch mode follows the right thumb on the right stick.
        let stick = Config { gyro: Gyro::Stick, ..config };
        let touching = Extras {
            stick_touch: Some([false, true]),
            ..held
        };
        assert!(mapper.map(&stick, &touching, &mut PadState::default(), 0.01).heading > 0.0);
    }

    #[test]
    fn a_still_controllers_bias_is_learnt_and_taken_off() {
        let mut bias = GyroBias::default();
        // At rest the sensor reads 0.02 rad/s of yaw: before the bias is
        // learnt, that much comes through.
        let rest = [0.0, 0.02, -0.01];
        assert!((bias.correct(rest, 0.004)[1] - 0.02).abs() < 1e-6);
        // Held still for more than half a second: learnt.
        for _ in 0..200 {
            bias.correct(rest, 0.004);
        }
        let out = bias.correct(rest, 0.004);
        assert!(out.iter().all(|v| v.abs() < 1e-4), "{out:?}");
        // A real turn comes through, less the bias.
        let out = bias.correct([0.0, 1.02, -0.01], 0.004);
        assert!((out[1] - 1.0).abs() < 1e-4, "{out:?}");
        // Motion is not learnt as bias.
        for step in 0..500 {
            bias.correct([0.0, if step % 2 == 0 { 1.5 } else { -1.5 }, 0.0], 0.004);
        }
        let out = bias.correct(rest, 0.004);
        assert!(out.iter().all(|v| v.abs() < 1e-3), "{out:?}");
    }

    #[test]
    fn the_smallest_speeds_are_tightened_not_cut() {
        let mut bias = GyroBias {
            learnt: true,
            ..Default::default()
        };
        let half = bias.correct([TIGHTEN / 2.0, 0.0, 0.0], 0.004)[0];
        assert!(half > 0.0 && half < TIGHTEN / 2.0, "{half}");
        let full = bias.correct([TIGHTEN * 3.0, 0.0, 0.0], 0.004)[0];
        assert!((full - TIGHTEN * 3.0).abs() < 1e-6);
    }

    #[test]
    fn by_default_the_gyro_aims_only_while_aiming_even_with_both_grips_held() {
        let config = Config::default();
        let held = Extras {
            gyro: Some([0.0, 10f32.to_radians(), 0.0]),
            grip_sense: Some([true, true]),
            stick_touch: Some([false, true]),
            ..Default::default()
        };
        let mut mapper = Mapper::default();
        assert_eq!(mapper.map(&config, &held, &mut PadState::default(), 0.01), Turn::default());
        let half = &mut PadState {
            left_trigger: 0.5,
            ..Default::default()
        };
        assert_eq!(mapper.map(&config, &held, half, 0.01), Turn::default(), "half way is not aiming yet");
        let aiming = &mut PadState {
            left_trigger: 0.9,
            ..Default::default()
        };
        assert!(mapper.map(&config, &held, aiming, 0.01).heading > 0.0);
    }

    #[test]
    fn the_rumble_is_spread_over_both_grips_and_softened() {
        const FULL: u16 = u16::MAX;
        let config = Config { rumble_strength: 0.8, ..Config::default() };
        // The light motor alone (most of the title's rumble): the same in
        // both grips, softer than the title sends it (left and right come
        // from the haptic sounds, not the title's two motors).
        let (left, right) = config.rumble(0, FULL);
        assert_eq!((left, right), (26_214, 26_214));
        // In the grips, toward the left by default (rumble_balance -0.3:
        // 1.3 and 0.7 times).
        assert_eq!(config.game_rumble(0, FULL), (34_078, 18_350));
        // Both motors full: both grips at the strength.
        assert_eq!(config.rumble(FULL, FULL), (52_428, 52_428));
        // Silence stays silence.
        assert_eq!(config.rumble(0, 0), (0, 0));
        // Mix 0, strength 1: as the title sends it.
        let as_sent = Config {
            rumble_mix: 0.0,
            rumble_strength: 1.0,
            ..config
        };
        assert_eq!(as_sent.rumble(1_000, 40_000), (1_000, 40_000));
        // Mix 1: the same in both grips.
        let even = Config {
            rumble_mix: 1.0,
            rumble_strength: 1.0,
            ..config
        };
        assert_eq!(even.rumble(0, 40_000), (20_000, 20_000));
        // Strength 2 doubles, and stops at full; strength 0 is off.
        let double = Config {
            rumble_strength: 2.0,
            ..as_sent
        };
        assert_eq!(double.rumble(10_000, FULL), (20_000, FULL));
        let off = Config {
            rumble_strength: 0.0,
            ..config
        };
        assert_eq!(off.rumble(FULL, FULL), (0, 0));
    }

    #[test]
    fn a_haptic_sound_rumbles_its_own_side_and_fades_after_it() {
        let mut haptic = HapticRumble::default();
        // A loud sound on the left only: the left grip at full, the right still.
        assert_eq!(haptic.update([0.5, 0.0], 0.001), [1.0, 0.0]);
        // Gone: the left holds a moment, then fades over tens of milliseconds.
        assert_eq!(haptic.update([0.0, 0.0], 0.010)[0], 1.0, "held between the title's frames");
        let later = haptic.update([0.0, 0.0], 0.040)[0];
        assert!(later > 0.2 && later < 0.5, "{later}");
        let gone = haptic.update([0.0, 0.0], 0.200)[0];
        assert_eq!(gone, 0.0, "still once below the floor");
        // A faint texture leaves both grips still; a middling one on the right half way.
        assert_eq!(haptic.update([0.005, 0.009], 0.001), [0.0, 0.0]);
        let mut haptic = HapticRumble::default();
        let half = haptic.update([0.0, 0.255], 0.001);
        assert!(half[0] == 0.0 && (half[1] - 0.5).abs() < 1e-3, "{half:?}");
        // A louder peak raises the level at once, past full kept past full
        // (the grips stop at full); a broken sample counts as silence.
        let past = haptic.update([0.9, f32::NAN], 0.001)[0];
        assert!((past - 0.89 / 0.49).abs() < 1e-4, "{past}");
        assert_eq!(HapticRumble::default().update([f32::INFINITY, f32::NAN], 0.001), [0.0, 0.0]);
    }

    #[test]
    fn a_steady_haptic_sound_holds_a_steady_speed_between_the_titles_frames() {
        // The title mixes a frame each 5.3 ms; SDL's thread reads each 1 ms
        // and finds a peak only after a frame.
        let mut haptic = HapticRumble::default();
        let mut speeds = Vec::new();
        for tick in 0..100u32 {
            let frame = tick * 1000 / 5333 != (tick + 1) * 1000 / 5333;
            let peak = if frame { 0.3 } else { 0.0 };
            speeds.push(haptic.update([peak, peak], 0.001)[0]);
        }
        let steady = &speeds[10..];
        let (low, high) = steady.iter().fold((f32::MAX, 0f32), |(l, h), &s| (l.min(s), h.max(s)));
        assert!(high - low < 1e-6 && low > 0.5, "{low} .. {high}");
    }

    #[test]
    fn the_grips_rumble_with_the_stronger_of_the_games_rumble_and_its_haptic_sounds() {
        const FULL: u16 = u16::MAX;
        let both = Config {
            rumble_strength: 1.0,
            rumble_mix: 0.0,
            rumble_balance: 0.0,
            ..Config::default()
        };
        assert_eq!(both.rumble_source, RumbleSource::Both);
        assert_eq!(both.haptics_width, 2.0);
        // No haptic sound: the title's rumble as before.
        assert_eq!(both.grip_rumble((10_000, 20_000), [0.0, 0.0]), both.rumble(10_000, 20_000));
        // A sound the same on both sides: each grip the stronger of it and
        // the rumble, the rumble left as it is.
        assert_eq!(both.grip_rumble((10_000, 40_000), [0.5, 0.5]), (32_768, 40_000));
        // A rumble stronger than the sound wins: not added, so not felt twice.
        assert_eq!(both.grip_rumble((FULL, FULL), [0.5, 0.5]), (FULL, FULL));
        // The strength scales the sounds too.
        let soft = Config {
            rumble_strength: 0.5,
            ..both
        };
        assert_eq!(soft.grip_rumble((0, 0), [1.0, 1.0]), (32_768, 32_768));
        // haptics: the title's rumble left out; game: the sounds left out.
        let haptics = Config {
            rumble_source: RumbleSource::Haptics,
            ..both
        };
        assert_eq!(haptics.grip_rumble((FULL, FULL), [0.0, 0.25]), (0, 16_384));
        assert!(haptics.wants_haptics());
        let game = Config {
            rumble_source: RumbleSource::Game,
            ..both
        };
        assert_eq!(game.grip_rumble((10_000, 20_000), [1.0, 0.0]), (10_000, 20_000));
        assert!(!game.wants_haptics());
    }

    #[test]
    fn the_balance_moves_all_of_the_rumble_toward_one_grip() {
        const FULL: u16 = u16::MAX;
        let even = Config {
            rumble_strength: 1.0,
            rumble_balance: 0.0,
            ..Config::default()
        };
        assert_eq!(even.rumble_mix, 1.0);
        // Toward the left: the left grip stronger, the right weaker, past
        // full stays full; the same for the title's rumble and the sounds.
        let left = Config {
            rumble_balance: -0.2,
            ..even
        };
        assert_eq!(left.game_rumble(20_000, 20_000), (24_000, 16_000));
        assert_eq!(left.game_rumble(FULL, FULL), (FULL, 52_428));
        assert_eq!(left.grip_rumble((0, 0), [0.5, 0.5]), (39_322, 26_214));
        let only_game = Config {
            rumble_source: RumbleSource::Game,
            ..left
        };
        assert_eq!(only_game.grip_rumble((20_000, 20_000), [1.0, 1.0]), (24_000, 16_000));
        // Toward the right.
        let right = Config {
            rumble_balance: 0.5,
            ..even
        };
        assert_eq!(right.game_rumble(20_000, 20_000), (10_000, 30_000));
    }

    #[test]
    fn a_haptic_sound_panned_to_one_side_is_felt_on_that_side() {
        const FULL: u16 = u16::MAX;
        let sounds = Config {
            rumble_source: RumbleSource::Haptics,
            rumble_strength: 1.0,
            rumble_balance: 0.0,
            ..Config::default()
        };
        // Left twice the right: the right grip at a quarter (width 2), at a
        // half as the title pans it (width 1), the same as the left (width 0).
        assert_eq!(sounds.grip_rumble((0, 0), [0.5, 0.25]), (32_768, 8_192));
        let as_panned = Config { haptics_width: 1.0, ..sounds };
        assert_eq!(as_panned.grip_rumble((0, 0), [0.5, 0.25]), (32_768, 16_384));
        let even = Config { haptics_width: 0.0, ..sounds };
        assert_eq!(even.grip_rumble((0, 0), [0.5, 0.25]), (32_768, 32_768));
        // Both sides past full still differ: the louder at full, the other less.
        let (left, right) = sounds.grip_rumble((0, 0), [1.8, 1.2]);
        assert_eq!(left, FULL);
        assert!(right.abs_diff(29_127) <= 1, "{right}");
        // The haptic strength scales the sounds alone.
        let loud = Config { haptics_strength: 2.0, ..sounds };
        assert_eq!(loud.grip_rumble((0, 0), [0.5, 0.25]), (FULL, 16_384));
        assert_eq!(loud.rumble(10_000, 20_000), sounds.rumble(10_000, 20_000));
    }

    #[test]
    fn a_panned_haptic_sound_pulls_the_games_rumble_to_its_side() {
        const FULL: u16 = u16::MAX;
        let both = Config {
            rumble_strength: 1.0,
            rumble_mix: 0.0,
            rumble_balance: 0.0,
            ..Config::default()
        };
        // A sound on the left alone, stronger than the rumble: the rumble's
        // right side goes, the left grip follows the sound.
        assert_eq!(both.grip_rumble((10_000, 20_000), [0.5, 0.0]), (32_768, 0));
        // A sound on the right a quarter as strong as a full rumble: the
        // rumble's left side keeps three quarters.
        assert_eq!(both.grip_rumble((FULL, FULL), [0.0, 0.25]), (49_151, FULL));
        // Left twice the right, as strong as the rumble: the rumble's right
        // side down to the sound's right (a quarter of the left).
        assert_eq!(both.grip_rumble((32_768, 32_768), [0.5, 0.25]), (32_768, 8_192));
    }

    #[test]
    fn the_log_says_how_far_the_sounds_and_the_grips_were_apart() {
        let mut stats = HapticStats::default();
        assert_eq!(stats.take(), None, "nothing sounded or rumbled");
        stats.note_peaks([0.0, 0.0]);
        stats.note_peaks([0.005, 0.002]);
        stats.note_grips((0, 0));
        assert_eq!(stats.take(), None, "below the floor and still grips count as nothing");
        stats.note_peaks([0.4, 0.4]);
        stats.note_peaks([0.4, 0.1]);
        stats.note_peaks([0.1, 0.3]);
        stats.note_peaks([0.3, 0.2]);
        stats.note_grips((30_000, 30_000));
        stats.note_grips((30_000, 10_000));
        let line = stats.take().expect("something sounded");
        assert!(
            line.starts_with("4 readings with sound, one side at least twice the other in 50 % of them;"),
            "{line}"
        );
        assert!(line.contains("left mean 0.300 max 0.400, right mean 0.250 max 0.400;"), "{line}");
        assert!(
            line.contains(
                "2 readings with the grips rumbling (left grip mean 0.46, right 0.31), one grip a \
                 quarter of full above the other in 50 % of them; 0 trigger clicks;"
            ),
            "{line}"
        );
        let none =
            "trigger motors in 0 readings, left max 0.00, right max 0.00; 0 readings in a vehicle";
        assert!(line.contains(none), "{line}");
        assert_eq!(stats.take(), None, "taken: a fresh start");
        stats.note_clicks(2);
        stats.note_clicks(1);
        let line = stats.take().expect("the triggers clicked");
        assert!(line.contains("; 3 trigger clicks;"), "{line}");
        stats.note_motors([0.0, 0.004], true);
        stats.note_motors([0.25, 0.75], true);
        stats.note_motors([0.5, f32::NAN], false);
        let line = stats.take().expect("the trigger motors ran");
        assert!(
            line.contains(
                "trigger motors in 2 readings, left max 0.50, right max 0.75; 2 readings in a vehicle; \
                 0 phone sounds, the longest 0.0 s; 0 phone tones;"
            ),
            "{line}"
        );
        stats.note_phone(0.2);
        stats.note_phone(4.25);
        let line = stats.take().expect("the phone rang");
        assert!(line.contains("; 2 phone sounds, the longest 4.2 s; 0 phone tones;"), "{line}");
        stats.note_tone(-12);
        stats.note_tone(-3);
        stats.note_tone(-20);
        let line = stats.take().expect("the phone played tones");
        assert!(line.contains("; 3 phone tones, the loudest at -3 dB;"), "{line}");
        stats.note_game((0, 0));
        stats.note_game((u16::MAX, 0));
        stats.note_game((0, 32_768));
        stats.note_steady((0, 0), (0, 0));
        stats.note_steady((32_768, 0), (16_384, 0));
        stats.note_steady((0, u16::MAX), (0, u16::MAX));
        let line = stats.take().expect("the game rumbled");
        assert!(
            line.ends_with(
                "; the game's rumble in 2 readings, heavy mean 0.50 max 1.00, light mean 0.25 max 0.50; \
                 the stronger grip at 75 % on average while rumbling, 63 % with the steady rumble eased"
            ),
            "{line}"
        );
    }

    #[test]
    fn a_steady_rumble_is_eased_and_a_hit_on_top_keeps_what_it_adds() {
        let mut ease = SteadyEase::default();
        let full = f32::from(u16::MAX);
        let speed = |s: f32| (s * full).round() as u16;
        let first = ease.update((speed(0.5), 0), 0.7, 0.001);
        assert!(first.0 > speed(0.49), "a rise is not steady yet: {first:?}");
        let mut held = first;
        for _ in 0..3000 {
            held = ease.update((speed(0.5), 0), 0.7, 0.001);
        }
        assert!(held.0.abs_diff(speed(0.35)) < 200, "held for 3 s: 0.7 of it, {held:?}");
        let mut hit = held;
        for _ in 0..100 {
            hit = ease.update((speed(1.0), 0), 0.7, 0.001);
        }
        let floor = 0.5 + 0.5 * (1.0 - (-0.1f32 / STEADY_RISE).exp());
        assert!(hit.0.abs_diff(speed(1.0 - 0.3 * floor)) < 200, "a 0.1 s hit: {hit:?}");
        assert!(hit.0 > speed(0.8), "the hit keeps most of its strength: {hit:?}");
        assert_eq!(ease.update((0, 0), 0.7, 0.001), (0, 0), "stopped");
        let after = ease.update((speed(0.5), 0), 0.7, 0.001);
        assert!(after.0 > speed(0.49), "the floor dropped with the speed: {after:?}");
        let mut off = SteadyEase::default();
        for _ in 0..3000 {
            held = off.update((speed(0.5), speed(0.25)), 1.0, 0.001);
        }
        assert_eq!(held, (speed(0.5), speed(0.25)), "keep 1: as it is");
    }

    #[test]
    fn the_right_trackpad_turns_less_while_aiming_on_foot_only() {
        let config = Config::default();
        let touch = |x: f32| Extras {
            right_touch: Some([x, 0.5]),
            ..Default::default()
        };
        let swipe = |extras_at: &dyn Fn(f32) -> Extras, state: &mut PadState| {
            let mut mapper = Mapper::default();
            mapper.map(&config, &extras_at(0.5), state, 0.01);
            mapper.map(&config, &extras_at(0.6), state, 0.01).heading
        };
        // A tenth of the pad, less the dead zone, at 0.5 of PAD_RADIANS.
        let free = swipe(&touch, &mut PadState::default());
        assert!((free + 0.09 * 0.5 * PAD_RADIANS).abs() < 1e-5, "{free}");
        let aiming = || PadState {
            left_trigger: 0.9,
            ..Default::default()
        };
        let aimed = swipe(&touch, &mut aiming());
        assert!((aimed - free * 0.4).abs() < 1e-5, "{aimed} vs {free}");
        assert!(aimed.abs() < free.abs(), "{aimed} vs {free}");
        // In a vehicle the left trigger brakes: no aiming speed.
        let driving = |x: f32| Extras {
            in_vehicle: true,
            ..touch(x)
        };
        let braking = swipe(&driving, &mut aiming());
        assert!((braking - free).abs() < 1e-6, "{braking} vs {free}");
    }

    #[test]
    fn a_resting_thumb_on_the_right_trackpad_does_not_move_the_camera() {
        let config = Config {
            trackpad_sensitivity: 1.0,
            ..Config::default()
        };
        assert_eq!(config.trackpad_deadzone, 0.01);
        let mut mapper = Mapper::default();
        let mut at = |x: f32, y: f32| {
            let extras = Extras {
                right_touch: Some([x, y]),
                ..Default::default()
            };
            mapper.map(&config, &extras, &mut PadState::default(), 0.001)
        };
        at(0.5, 0.5);
        // A thumb resting on the pad: wobble of up to just under 1 % of its
        // width in any direction, read after read.
        for [dx, dy] in [[0.004, -0.003], [-0.007, 0.007], [0.0095, 0.0], [0.0, -0.0099], [-0.002, 0.006]] {
            assert_eq!(at(0.5 + dx, 0.5 + dy), Turn::default(), "wobble {dx} {dy}");
        }
        // Moved on a tenth of the pad: the camera follows all but the first 1 %.
        let turn = at(0.6, 0.5);
        assert!((turn.heading + 0.09 * PAD_RADIANS).abs() < 1e-5, "{turn:?}");
        assert!(turn.pitch.abs() < 1e-6, "{turn:?}");
        // Then all of it, while the thumb keeps going.
        let turn = at(0.7, 0.5);
        assert!((turn.heading + 0.1 * PAD_RADIANS).abs() < 1e-5, "{turn:?}");
        // Turning back within the dead zone: still.
        assert_eq!(at(0.695, 0.5), Turn::default());
        // No dead zone: every wobble turns the camera.
        let mut mapper = Mapper::default();
        let exact = Config { trackpad_deadzone: 0.0, ..config };
        let mut at = |x: f32| {
            let extras = Extras {
                right_touch: Some([x, 0.5]),
                ..Default::default()
            };
            mapper.map(&exact, &extras, &mut PadState::default(), 0.001)
        };
        at(0.5);
        assert!((at(0.504).heading + 0.004 * PAD_RADIANS).abs() < 1e-6);
    }

    #[test]
    fn braking_in_a_vehicle_does_not_turn_the_gyro_on() {
        let config = Config::default();
        let driving = Extras {
            gyro: Some([0.0, 10f32.to_radians(), 0.0]),
            in_vehicle: true,
            ..Default::default()
        };
        let braking = &mut PadState {
            left_trigger: 1.0,
            ..Default::default()
        };
        assert_eq!(Mapper::default().map(&config, &driving, braking, 0.01), Turn::default());
    }

    /// Whether each grip's speed is `want`'s, to a float's rounding, and
    /// `clicks` clicks began.
    fn felt(got: ([f32; 2], u32), want: [f32; 2], clicks: u32) -> bool {
        let near = |side: usize| (got.0[side] - want[side]).abs() < 1e-5;
        near(0) && near(1) && got.1 == clicks
    }

    #[test]
    fn a_weapon_trigger_ticks_where_its_resistance_begins_and_snaps_where_it_gives_way() {
        let weapon = [Effect::Off, Effect::Weapon { start: 2, end: 5, strength: 8 }];
        let mut feel = TriggerFeel::default();
        let mut r2 = |pull: f32, dt: f32| feel.update(weapon, [0.0, pull], [0.0; 2], false, dt);
        assert!(felt(r2(0.0, 0.01), [0.0, 0.0], 0), "the first read crosses nothing");
        assert!(felt(r2(0.3, 0.01), [0.0, 0.8], 1), "into the resistance: a tick");
        assert!(felt(r2(0.3, 0.01), [0.0, 0.8], 0), "a click lasts");
        assert!(felt(r2(0.35, 0.05), [0.0, 0.0], 0), "and ends");
        assert!(felt(r2(0.6, 0.01), [0.0, 1.0], 1), "through: it gives way, a snap");
        assert!(felt(r2(0.4, 0.05), [0.0, 0.0], 0), "back over the break: nothing");
        assert!(felt(r2(0.1, 0.05), [0.0, 0.8], 1), "out of the resistance: a tick");
        let soft = [Effect::Weapon { start: 2, end: 5, strength: 1 }, Effect::Off];
        let mut feel = TriggerFeel::default();
        let mut l2 = |pull: f32| feel.update(soft, [pull, 0.0], [0.0; 2], false, 0.01);
        l2(0.0);
        assert!(felt(l2(0.9), [0.65, 0.0], 1), "a weak one, softer");
    }

    #[test]
    fn a_resistance_ticks_where_it_begins_either_way_and_a_bump_where_it_is_stronger() {
        let feedback = [Effect::Feedback { position: 7, strength: 6 }; 2];
        let mut feel = TriggerFeel::default();
        let mut l2 = |pull: f32, dt: f32| feel.update(feedback, [pull, 0.0], [0.0; 2], false, dt);
        l2(0.5, 0.01);
        assert!(felt(l2(0.75, 0.01), [0.675, 0.0], 1));
        assert!(felt(l2(0.9, 0.05), [0.0, 0.0], 0));
        assert!(felt(l2(0.6, 0.05), [0.675, 0.0], 1), "and on the way out");
        let from_start = [Effect::Feedback { position: 0, strength: 8 }; 2];
        let pulled = feel.update(from_start, [0.9, 0.5], [0.0; 2], false, 0.05);
        assert!(felt(pulled, [0.0, 0.0], 0), "a resistance from the start: nothing to cross");
        let mut bump = [0; 10];
        bump[7] = 6;
        let notch = [Effect::Off, Effect::MultiFeedback(bump)];
        let mut feel = TriggerFeel::default();
        let mut r2 = |pull: f32, dt: f32| feel.update(notch, [0.0, pull], [0.0; 2], false, dt);
        r2(0.5, 0.01);
        assert!(felt(r2(0.75, 0.01), [0.0, 0.675], 1), "onto the bump");
        assert!(felt(r2(0.85, 0.05), [0.0, 0.0], 0), "off it, further");
        assert!(felt(r2(0.75, 0.05), [0.0, 0.675], 1), "onto it, back");
        assert!(felt(r2(0.2, 0.05), [0.0, 0.0], 0), "off it, back");
        assert!(felt(r2(0.95, 0.05), [0.0, 0.675], 1), "over it at once");
    }

    #[test]
    fn a_trigger_vibrates_its_grip_with_a_finger_on_it() {
        let mut feel = TriggerFeel::default();
        let mut read = |effects, pulls| feel.update(effects, pulls, [0.0; 2], false, 0.01);
        let from_three = Effect::Vibration { position: 3, amplitude: 8, frequency: 30 };
        let vibration = [from_three, Effect::Off];
        assert!(felt(read(vibration, [0.2, 0.0]), [0.0, 0.0], 0), "before its position");
        assert!(felt(read(vibration, [0.5, 0.0]), [0.5, 0.0], 0));
        let mut amplitudes = [0, 0, 0, 0, 4, 4, 8, 8, 8, 8];
        let zones = [Effect::Off, Effect::MultiVibration { frequency: 20, amplitudes }];
        assert!(felt(read(zones, [0.0, 0.45]), [0.0, 0.25], 0));
        assert!(felt(read(zones, [0.0, 1.0]), [0.0, 0.5], 0));
        amplitudes[0] = 8;
        let rest = [Effect::Vibration { position: 0, amplitude: 8, frequency: 30 }, Effect::Off];
        let zones = [Effect::Off, Effect::MultiVibration { frequency: 20, amplitudes }];
        assert!(felt(read(rest, [0.02, 0.0]), [0.0, 0.0], 0), "no finger on it");
        assert!(felt(read(zones, [0.0, 0.03]), [0.0, 0.0], 0), "no finger on it");
    }

    #[test]
    fn the_games_trigger_motors_rumble_their_own_grips() {
        let mut feel = TriggerFeel::default();
        let off = [Effect::Off; 2];
        assert!(felt(feel.update(off, [0.0, 1.0], [0.0, 0.5], false, 0.01), [0.0, 0.175], 0));
        assert!(felt(feel.update(off, [0.0; 2], [1.0, f32::NAN], false, 0.01), [0.35, 0.0], 0));
        let vibration = [Effect::Vibration { position: 0, amplitude: 4, frequency: 30 }; 2];
        let both = feel.update(vibration, [0.5, 0.5], [1.0, 0.2], false, 0.01);
        assert!(felt(both, [0.35, 0.25], 0), "the stronger of an effect and a motor");
        let driving = feel.update(off, [0.0, 1.0], [1.0, 1.0], true, 0.01);
        assert!(felt(driving, [0.0, 0.0], 0), "in a vehicle the motors stay out of the grips");
    }

    #[test]
    fn a_resistance_starts_where_the_title_put_it() {
        assert_eq!(resistance_start(Effect::Off), None);
        assert_eq!(resistance_start(Effect::Feedback { position: 7, strength: 6 }), Some(0.7));
        assert_eq!(resistance_start(Effect::Feedback { position: 7, strength: 0 }), None);
        let from_start = Effect::Feedback { position: 0, strength: 8 };
        assert_eq!(resistance_start(from_start), None, "from the start");
        assert_eq!(resistance_start(Effect::Weapon { start: 2, end: 5, strength: 8 }), Some(0.2));
        let slope = Effect::Slope { start: 3, end: 9, start_strength: 1, end_strength: 8 };
        assert_eq!(resistance_start(slope), Some(0.3));
        let mut bump = [0; 10];
        bump[7] = 6;
        bump[8] = 2;
        assert_eq!(resistance_start(Effect::MultiFeedback(bump)), Some(0.7));
        assert_eq!(resistance_start(Effect::MultiFeedback([0; 10])), None);
        let vibration = Effect::Vibration { position: 3, amplitude: 8, frequency: 30 };
        assert_eq!(resistance_start(vibration), None);
    }

    #[test]
    fn in_a_vehicle_r2_near_the_notch_holds_at_it() {
        let config = Config::default();
        let mut mapper = Mapper::default();
        let driving = Extras {
            in_vehicle: true,
            r2_notch: Some(0.7),
            ..Default::default()
        };
        let r2 = |mapper: &mut Mapper, config: &Config, extras: &Extras, pull: f32| {
            let state = &mut PadState {
                right_trigger: pull,
                ..Default::default()
            };
            mapper.map(config, extras, state, 0.01);
            state.right_trigger
        };
        assert_eq!(r2(&mut mapper, &config, &driving, 0.67), 0.7);
        assert_eq!(r2(&mut mapper, &config, &driving, 0.73), 0.7);
        assert_eq!(r2(&mut mapper, &config, &driving, 0.6), 0.6);
        assert_eq!(r2(&mut mapper, &config, &driving, 0.8), 0.8);
        let walking = Extras { in_vehicle: false, ..driving };
        assert_eq!(r2(&mut mapper, &config, &walking, 0.67), 0.67, "on foot it is left alone");
        let no_notch = Extras { r2_notch: None, ..driving };
        assert_eq!(r2(&mut mapper, &config, &no_notch, 0.67), 0.67);
        let off = Config { trigger_hold: 0.0, ..Config::default() };
        assert_eq!(r2(&mut mapper, &off, &driving, 0.69), 0.69, "steam_trigger_hold = 0: off");
    }

    #[test]
    fn each_grip_takes_the_stronger_of_its_rumble_and_its_triggers_feel() {
        let config = Config {
            rumble_strength: 1.0,
            rumble_mix: 0.0,
            rumble_balance: 0.0,
            ..Config::default()
        };
        assert_eq!(config.grips((0, 0), [0.0; 2], [0.5, 0.0], 0.0, false), (32_768, 0));
        let game = config.game_rumble(10_000, 20_000);
        assert_eq!(
            config.grips((10_000, 20_000), [0.0; 2], [0.5, 0.25], 0.0, false),
            (game.0.max(32_768), game.1.max(16_384))
        );
        let sounds = config.grip_rumble((0, 0), [0.5, 0.0]);
        assert_eq!(
            config.grips((0, 0), [0.5, 0.0], [0.0, 0.25], 0.0, true),
            (sounds.0, sounds.1.max(16_384))
        );
        let strong = Config { trigger_feel: 2.0, ..config };
        assert_eq!(strong.grips((0, 0), [0.0; 2], [0.75, 0.25], 0.0, false), (u16::MAX, 32_768));
        let off = Config { trigger_feel: 0.0, ..config };
        assert_eq!(off.grips((0, 0), [0.0; 2], [1.0, 1.0], 0.0, false), (0, 0));
        let leaning = Config { rumble_balance: -0.2, ..config };
        let (left, right) = leaning.grips((0, 0), [0.0; 2], [0.5, 0.5], 0.0, false);
        assert!(left > right, "balanced as the rest of the rumble: {left} {right}");
        // In a vehicle, `vehicle_balance` instead (test D15: the right still
        // felt stronger while driving, all else balanced).
        let both = Config { rumble_mix: 1.0, vehicle_balance: -0.5, ..leaning };
        assert_eq!(both.balanced_for(false).game_rumble(0, 32_768), both.game_rumble(0, 32_768));
        assert_eq!(both.balanced_for(true).game_rumble(0, 32_768), (24_576, 8_192));
        let all_left = Config { vehicle_balance: -1.0, ..both };
        assert_eq!(all_left.balanced_for(true).game_rumble(0, 32_768), (32_768, 0));
        assert!(!PoliceRadio::Driving.wants(false) && PoliceRadio::Driving.wants(true));
        assert!(PoliceRadio::Always.wants(false) && !PoliceRadio::Off.wants(true));
        let neither = Config { trigger_feel: 0.0, trigger_hold: 0.0, ..config };
        assert!(!neither.wants_triggers());
        assert_eq!(config.grips((0, 0), [0.0; 2], [0.25, 0.0], 0.5, false), (32_768, 32_768));
        let loud = Config { phone_volume: 2.0, ..config };
        assert_eq!(loud.grips((0, 0), [0.0; 2], [0.0; 2], 0.75, false), (u16::MAX, u16::MAX));
        let quiet = Config { phone_volume: 0.0, ..config };
        assert_eq!(quiet.grips((0, 0), [0.0; 2], [0.0; 2], 1.0, false), (0, 0));
    }

    /// The buzz and the ended sound's length after `reads` reads `dt` apart,
    /// a phone sound seen in each as `seen` says.
    fn ring(buzz: &mut PhoneBuzz, reads: usize, dt: f32, seen: bool) -> Vec<(f32, Option<f32>)> {
        (0..reads).map(|_| buzz.update(seen, dt)).collect()
    }

    #[test]
    fn the_grips_buzz_on_and_off_while_the_phone_rings() {
        let mut buzz = PhoneBuzz::default();
        assert_eq!(buzz.update(false, 0.01), (0.0, None), "quiet");
        let start = ring(&mut buzz, 29, 0.01, true);
        assert!(start.iter().all(|&(speed, _)| speed == 0.0), "not in its first 0.3 s");
        let on = ring(&mut buzz, 60, 0.01, true);
        assert!(on[2..58].iter().all(|&(speed, _)| speed == BUZZ_SPEED), "then on 0.6 s");
        let off = ring(&mut buzz, 40, 0.01, true);
        assert!(off[2..38].iter().all(|&(speed, _)| speed == 0.0), "off 0.4 s");
        let again = ring(&mut buzz, 10, 0.01, true);
        assert!(again[2..].iter().all(|&(speed, _)| speed == BUZZ_SPEED), "and on again");
        // Unseen for less than the hold: it still plays.
        assert_eq!(ring(&mut buzz, 10, 0.01, false).last().unwrap().1, None);
        assert_eq!(buzz.update(true, 0.01).1, None);
        // Unseen for longer: it ended, after about 1.5 s.
        let quiet = ring(&mut buzz, 20, 0.01, false);
        let ended: Vec<f32> = quiet.iter().filter_map(|&(_, ended)| ended).collect();
        assert_eq!(ended.len(), 1);
        assert!((ended[0] - 1.5).abs() < 0.02, "{ended:?}");
        assert_eq!(buzz.update(false, 0.01), (0.0, None), "quiet again");
    }

    #[test]
    fn a_short_phone_beep_does_not_buzz_and_a_long_sound_stops_buzzing() {
        let mut buzz = PhoneBuzz::default();
        let beep = ring(&mut buzz, 20, 0.01, true);
        assert!(beep.iter().all(|&(speed, _)| speed == 0.0), "0.2 s: a click or a beep");
        let after = ring(&mut buzz, 20, 0.01, false);
        assert!(after.iter().all(|&(speed, _)| speed == 0.0));
        assert_eq!(after.iter().filter(|(_, ended)| ended.is_some()).count(), 1);
        let mut buzz = PhoneBuzz::default();
        ring(&mut buzz, 2_000, 0.01, true);
        let long = ring(&mut buzz, 300, 0.01, true);
        assert!(long[5..].iter().all(|&(speed, _)| speed == 0.0), "past 20 s: none");
    }

    const RED: Option<[u8; 3]> = Some([0xff, 0, 0]);
    const BLUE: Option<[u8; 3]> = Some([0, 0, 0xff]);
    const HOME: Option<[u8; 3]> = Some([0, 0, 0x40]);

    #[test]
    fn the_light_bars_shades() {
        assert_eq!(Shade::of(RED), Shade::Red);
        assert_eq!(Shade::of(BLUE), Shade::Blue);
        assert_eq!(Shade::of(HOME), Shade::Blue, "the PS5 build's own colour");
        assert_eq!(Shade::of(Some([0x94, 0x4f, 0])), Shade::Other, "amber");
        assert_eq!(Shade::of(Some([0xf3, 0x30, 0xd9])), Shade::Other, "magenta");
        assert_eq!(Shade::of(Some([0xff; 3])), Shade::Other);
        assert_eq!(Shade::of(Some([0x30, 0, 0])), Shade::Other, "too dark");
        assert_eq!(Shade::of(None), Shade::Other);
    }

    #[test]
    fn the_chase_is_the_fast_switching_not_the_slow() {
        let mut lights = PoliceLights::default();
        assert_eq!(lights.update(0.0, HOME), Lights::Same);
        // Wanted, not seen (test D16: the minimap only red): a switch about
        // every second, no chase.
        let mut at = 10.0;
        for (n, colour) in [RED, BLUE, RED, BLUE, RED].into_iter().enumerate() {
            assert_eq!(lights.update(at, colour), Lights::Same, "slow switch {n}");
            at += if n % 2 == 0 { 1.02 } else { 0.87 };
        }
        // Seen: every 0.714 s. The first switch sooner than 0.78 s after the
        // last starts the chase.
        let start = at - 1.02 + 0.714;
        assert_eq!(lights.update(start, BLUE), Lights::Start(Shade::Blue));
        assert!((lights.period().unwrap() - 0.714).abs() < 1e-6);
        assert_eq!(lights.update(start + 0.5, BLUE), Lights::Same);
        assert_eq!(lights.update(start + 0.714, RED), Lights::Switch(Shade::Red));
        assert_eq!(lights.update(start + 1.428, BLUE), Lights::Switch(Shade::Blue));
        // Back to the slow pace: the chase ends at the first slow switch.
        assert_eq!(lights.update(start + 2.428, RED), Lights::End);
        assert_eq!(lights.update(start + 3.428, BLUE), Lights::Same);
        // A new chase, ended by the red pulsing between chases (no switch
        // for a second)...
        assert_eq!(lights.update(start + 4.0, RED), Lights::Start(Shade::Red));
        assert_eq!(lights.update(start + 4.5, Some([0xa9, 0, 0])), Lights::Same);
        assert_eq!(lights.update(start + 4.9, Some([0xa4, 0, 0])), Lights::Same);
        assert_eq!(lights.update(start + 5.1, Some([0xa0, 0, 0])), Lights::End);
        // ...and one ended by a colour that is neither.
        lights.update(30.0, BLUE);
        assert_eq!(lights.update(30.7, RED), Lights::Start(Shade::Red));
        assert_eq!(lights.update(30.8, Some([0x94, 0x4f, 0])), Lights::End);
        assert_eq!(lights.update(30.9, BLUE), Lights::Same, "after another colour: not a switch");
        // Test D17: a stray quick switch while only wanted starts nothing,
        // and a quick one in a chase (the light bar to its red pulse) ends
        // it at once.
        lights.update(40.0, RED);
        assert_eq!(lights.update(40.86, BLUE), Lights::Same);
        assert_eq!(lights.update(40.92, RED), Lights::Same, "0.06 s: not a chase");
        assert_eq!(lights.update(41.63, BLUE), Lights::Start(Shade::Blue));
        assert_eq!(lights.update(42.34, RED), Lights::Switch(Shade::Red));
        assert_eq!(lights.update(43.05, BLUE), Lights::Switch(Shade::Blue));
        assert_eq!(lights.update(43.14, Some([0xfa, 0, 0])), Lights::End, "0.09 s after the last");
        assert_eq!(lights.update(43.2, Some([0xf9, 0, 0])), Lights::Same, "its red pulse");
        // The light bar's own blue, the PS5 build's default, to red: a
        // switch, but the first, so no pace yet.
        let mut fresh = PoliceLights::default();
        fresh.update(0.0, HOME);
        assert_eq!(fresh.update(0.3, RED), Lights::Same);
    }

    #[test]
    fn a_chase_follows_the_titles_own() {
        let mut lights = PoliceLights::default();
        // Wanted (the slow pace): no chase.
        assert_eq!(lights.follow(0.0, RED, false, 0), Lights::Same);
        assert_eq!(lights.follow(0.86, BLUE, false, 0), Lights::Same);
        // The title's flasher at the chase's pace: a chase at once, on the
        // light bar's colour, then each switch.
        assert_eq!(lights.follow(1.0, BLUE, true, 1), Lights::Start(Shade::Blue));
        assert!(lights.chasing());
        assert_eq!(lights.follow(1.2, BLUE, true, 1), Lights::Same);
        assert_eq!(lights.follow(1.714, RED, true, 1), Lights::Switch(Shade::Red));
        // Not updated for a while (a pause), then on again: no new start.
        assert_eq!(lights.follow(2.0, RED, false, 1), Lights::End);
        assert_eq!(lights.follow(9.0, RED, true, 1), Lights::Switch(Shade::Red));
        // Over (the minimap only red again): at once, whatever the colour.
        assert_eq!(lights.follow(10.0, BLUE, false, 1), Lights::End);
        assert!(!lights.chasing());
        // Seen again: a new start.
        assert_eq!(lights.follow(20.0, RED, true, 2), Lights::Start(Shade::Red));
    }

    #[test]
    fn the_lights_reports_are_the_ones_tried_on_the_controller() {
        // As the 2026-12-11 script sent them: [1][command][length][payload].
        let on = light_override_report(true);
        assert_eq!(on.len(), 64, "SDL sends a 64-byte report as a feature report");
        assert_eq!(on[..6], [1, 0x87, 3, 37, 1, 0]);
        assert!(on[6..].iter().all(|&byte| byte == 0));
        assert_eq!(light_override_report(false)[..6], [1, 0x87, 3, 37, 0, 0]);
        let red = light_colour_report(Shade::Red, 100).unwrap();
        assert_eq!(red[..7], [1, 0xc5, 4, 100, 0, 0, 0]);
        assert!(red[7..].iter().all(|&byte| byte == 0));
        assert_eq!(light_colour_report(Shade::Blue, 100).unwrap()[..7], [1, 0xc5, 4, 0, 0, 100, 0]);
        assert_eq!(light_colour_report(Shade::Blue, 40).unwrap()[5], 40);
        assert_eq!(light_colour_report(Shade::Red, 255).unwrap()[3], 100, "at most 100 %");
        assert_eq!(light_colour_report(Shade::Other, 100), None);
    }

    #[test]
    fn the_firmware_build_is_read_from_the_controllers_attributes() {
        assert_eq!(ATTRIBUTES_REQUEST, [1, 0x83, 0]);
        // The owner's controller's answer, read on 2026-12-11 (over the
        // Puck, MI_02 Col03; the rest of the 64 bytes were 0).
        let mut answer = [0u8; 64];
        let read = [
            0x01, 0x83, 0x1e, // the answer to 0x83, 30 bytes: six attributes
            0x01, 0x02, 0x13, 0x00, 0x00, // 1, product
            0x02, 0x00, 0x00, 0x00, 0x00, // 2, capabilities
            0x0a, 0x2e, 0xf9, 0xd2, 0x68, // 10, the bootloader's build
            0x04, 0xc5, 0x0b, 0xe9, 0x6a, // 4, the firmware's build
            0x09, 0x48, 0x00, 0x00, 0x00, // 9, the board's revision
            0x0b, 0xa0, 0x0f, 0x00, 0x00, // 11, the time between reports (µs)
        ];
        answer[..read.len()].copy_from_slice(&read);
        let attributes = parse_attributes(&answer).unwrap();
        assert_eq!(
            attributes,
            [(1, 0x1302), (2, 0), (10, 0x68d2_f92e), (4, 0x6ae9_0bc5), (9, 0x48), (11, 4000)],
            "product 1302, bootloader and firmware build times, board 72, a report every 4 ms"
        );
        assert_eq!(firmware_build(&attributes), Some(0x6ae9_0bc5));
        assert!(LIGHT_FIRMWARE.contains(&0x6ae9_0bc5), "the build the light was tried on");
        assert!(!LIGHT_FIRMWARE.contains(&0x6ae9_0bc6));
        // Not that answer, cut short, or without the build.
        assert_eq!(parse_attributes(&[1, 0x87, 3, 37, 1, 0]), None);
        assert_eq!(parse_attributes(&[0, 0x83, 0]), None);
        assert_eq!(parse_attributes(&answer[..20]), None);
        assert_eq!(parse_attributes(&[1, 0x83, 0]), Some(Vec::new()), "a slot with no controller");
        assert_eq!(firmware_build(&[(1, 0x1302)]), None);
    }

    #[test]
    fn the_whoop_rises_and_falls_for_0_7_s_and_ends() {
        let mut whoop = Whoop::new(48_000);
        assert_eq!(whoop.length(), 33_600);
        let mut samples = Vec::new();
        assert!(whoop.fill(10_000, 1.0, &mut samples));
        assert!(!whoop.fill(40_000, 1.0, &mut samples), "it ends");
        assert_eq!(samples.len(), 33_600);
        assert!(!whoop.fill(10, 1.0, &mut samples));
        assert_eq!(samples.len(), 33_600, "nothing after the end");
        let peak = samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        assert!((peak - WHOOP_LEVEL).abs() < 0.002, "{peak}");
        assert!(samples[0].abs() < 1e-3 && samples[33_599].abs() < 1e-3, "it fades in and out");
        // Its pitch: zero crossings in the first rise's last 20 ms (near
        // 1,350 Hz) against its first 20 ms after the fade (near 450 Hz).
        let crossings =
            |part: &[f32]| part.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        let low = crossings(&samples[480..1_440]);
        let high = crossings(&samples[9_600..10_560]);
        assert!((18..=24).contains(&low) && (46..=56).contains(&high), "{low} {high}");
        let mut quiet = Whoop::new(48_000);
        let mut half = Vec::new();
        quiet.fill(5_000, 0.5, &mut half);
        assert!((half[4_000] - 0.5 * samples[4_000]).abs() < 1e-6);
    }

    #[test]
    fn the_light_bar_log_counts_changes_and_names_colours() {
        let mut log = LightLog::default();
        assert_eq!(log.take(), None);
        let seen = [(0.0, HOME), (0.5, HOME), (1.0, RED), (2.02, BLUE), (2.734, RED), (3.0, None)];
        for (at, rgb) in seen {
            log.note(at, rgb);
        }
        log.note(4.0, RED);
        assert_eq!(
            log.take().as_deref(),
            Some(
                "5 changes, colours #000040 #ff0000 #0000ff; red/blue switches apart (s): 1.02 \
                 0.71"
            )
        );
        assert_eq!(log.take(), None);
        log.note(5.0, Some([0xa9, 0, 0]));
        assert_eq!(log.take().as_deref(), Some("1 changes, colours #a90000"), "no switch");
    }
}
