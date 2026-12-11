//! DualSense haptics (`LARP_DS_HAPTICS`, default on when a PlayStation
//! controller is detected; `0` disables): the PS5 build's haptic sounds,
//! played on the controller's actuators. Ported from lobomfz/VIctory-xmem#273
//! (`crates/victory-loader/src/haptics.rs`, f9b5585), Windows only.
//!
//! Sounds meant for the pad's actuators carry effect route 7, which both
//! builds' mixers send to the `PadHaptics` mix group. A mix group is one of
//! the title's software submixes: per channel, a buffer of 256 floats each
//! mixer frame (pointers at group+0x670, channel count at group+0x7d0). The
//! PS5 build hands that stereo submix to its pad's haptics port; the Xbox
//! build makes the same group but gives it no output (no sends, nothing at
//! group+0x7b0), so it reaches no speaker.
//!
//! A hook in front of the mixer's per-group output step (`0x144e59960`, run
//! on the title's mixer thread once per frame for each live group) copies
//! that group's two channels into a ring; a thread of ours plays the ring on
//! channels 3 and 4 (the actuators) of the controller's 4-channel USB audio
//! endpoint, "Speakers (DualSense Wireless Controller)", through WASAPI in
//! shared mode. When the group has nothing to play the title skips it, and
//! the endpoint plays silence.
//!
//! The pad's speaker is a different route. The PS5 build makes a second,
//! mono group named `Pad` right after `PadHaptics` and sends effect route 6
//! to it (its route switch: 6 -> `Pad`, 7 -> `PadHaptics`); that group is
//! what its pad speaker plays: the phone's ring and dial tones and the like.
//! The Xbox build makes no `Pad` group, and its route switch
//! (`0x144de7250`) returns group 0, the main mix, for route 6; before it
//! is even asked, the voice path (`0x144de6730`) rewrites route 6 to 2
//! because the manager says it has no pad speaker. So those sounds play on
//! the TV. To get the PS5's behaviour we make the same mono
//! group (by the title's own group constructor, right after `PadHaptics`,
//! as the PS5 build does), keep route 6 in the voice path instead of the
//! rewrite to 2, let route 6 take the voice path's ordinary send (its own
//! branch there makes none), point route 6 of the switch's jump table at it,
//! and play its frames on channels 1 and 2. Route 6 goes to `Pad` only while
//! the controller's endpoint is playing; otherwise (no USB pad, haptics off,
//! `LARP_DS_SPEAKER=0`) it returns 0 as the Xbox build does, and those sounds
//! stay on the TV. `LARP_DS_SPEAKER_GAIN_DB` sets the speaker's gain (default
//! 0 dB).
//!
//! The stub that keeps route 6 also marks, each time it runs, that a sound
//! for the pad speaker is playing ([`take_phone_sound`]), wherever it goes: a
//! Steam Controller (2026), which has no speaker, buzzes its grips while the
//! phone rings, the sound staying on the TV. Or, as its haptics can play
//! tones, the `Pad` group plays on it ([`steam_phone`]): route 6 goes to
//! `Pad` while it does, and the hook keeps the group's frames, mixed to one
//! channel, for SDL's thread ([`take_phone_audio`]), which turns them into
//! tones (`tones::PhoneVoice`). The group is heard on the TV too unless the
//! controller alone is to play it: the hook adds each of its frames to the
//! main mix (group 0, where the Xbox build sends route 6, as its route 2),
//! in front of the main mix's own output step ([`Echo`]).
//!
//! Gain: the title's audio settings give haptics +14 dB on PC with a PS5
//! controller (`Haptics_PC_With_PS5_Controller_Gain`, our case: Windows
//! audio to the controller) and +20 dB on the PS5 (`Haptics_PS5_Gain`); the
//! Xbox build applies neither. The default is +8 dB: in play the group peaks
//! around -5 dBFS, so +14 clips the loudest events, and +8 felt right on a
//! wired pad. `LARP_HAPTICS_GAIN_DB` overrides it. `LARP_HAPTICS_LOG=1`
//! logs the groups' state once, the levels and frame counts every few
//! seconds, and the start, level and end of each sound on the pad speaker:
//! 500-ms windows whose peak is at or above `LARP_HAPTICS_LEVEL_DB`
//! (default -60 dBFS) are one event; two quiet windows end it.
//!
//! The police scanner's radio has two mono groups of its own, `ScannerFE`
//! and `ScannerPos`, which the Xbox build makes and sends on to the speakers.
//! While a Steam Controller (2026) plays the `Pad` group and
//! `steam_police_radio` asks for it (by default while the player is in a
//! vehicle), the hook also keeps those groups' frames for it, mixed with the
//! `Pad` group's ([`police_radio`]); the radio stays on the speakers. larp's
//! own siren whoop joins them the same way ([`add_police_audio`]).
//!
//! A Steam Controller (2026) gets the same sounds as rumble (its grips take
//! only a speed each through SDL): while one is read and
//! `steam_rumble_source` is not `game`, the hook also notes each side's
//! loudest sample ([`take_peaks`]), and SDL's thread turns those into the
//! left and right grips' speeds (`steamcontroller::HapticRumble`).

#[cfg(windows)]
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// The mixer's per-group output step (title offset) and its first 17 bytes
/// (`push rsi; push rdi; push rbx; sub rsp, 0xa0; mov rsi, [rcx+0x7b0]`, all
/// position independent).
const OUTPUT_STEP: usize = 0x4e5_9960;
const OUTPUT_PROLOGUE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xa0, 0x00, 0x00, 0x00, 0x48, 0x8b, 0xb1, 0xb0, 0x07, 0x00,
    0x00,
];
/// The mix group manager (a pointer, title offset) and the `PadHaptics`
/// group's index (u16, a field of the audio engine object at 0x14aa31d00).
const MANAGER: usize = 0xa92_4088;
const PAD_HAPTICS_ID: usize = 0xaa3_6944;
/// In the manager: group count (u32) and the groups (pointer).
const GROUP_COUNT: usize = 0x14;
const GROUPS: usize = 0x18;
const GROUP_SIZE: usize = 0x820;
/// In a group: channel buffer pointers, channel count, output object,
/// output (send) count.
const GROUP_BUFFERS: usize = 0x670;
const GROUP_CHANNELS: usize = 0x7d0;
const GROUP_OUTPUT: usize = 0x7b0;
const GROUP_SENDS: usize = 0x7cc;
/// In the manager: how many groups its array has room for (u32, 132).
const GROUP_CAPACITY: usize = 0x10;
/// In the manager: the groups the mixer runs without an output (pointers)
/// and their count (i32), which `register_group` appends to.
const REGISTERED: usize = 0x1240;
const REGISTERED_COUNT: usize = 0x12d0;
const REGISTERED_MAX: i32 = ((REGISTERED_COUNT - REGISTERED) / 8) as i32;

/// The pad speaker's group (see the module header).
///
/// `PadHaptics`'s maker ends in a tail call to `register_group(manager,
/// group)`: `jmp 0x1458fbaa0` at this offset, which we point at our own
/// maker of the `Pad` group.
const PAD_HAPTICS_TAIL: usize = 0x5cb_302b;
const PAD_HAPTICS_TAIL_BYTES: [u8; 5] = [0xe9, 0x70, 0x8a, 0xc4, 0xff];
/// `register_group(manager, group)` and its first instructions.
const REGISTER_GROUP: usize = 0x58f_baa0;
const REGISTER_GROUP_PROLOGUE: [u8; 7] = [0x48, 0x63, 0x81, 0xd0, 0x12, 0x00, 0x00];
/// `create_group(manager, name, channels, u8 1, u8 0, i32 -1) -> group` and
/// its first instructions; `PadHaptics` is made with 2 channels, the PS5's
/// `Pad` with 1.
const CREATE_GROUP: usize = 0x180_e380;
const CREATE_GROUP_PROLOGUE: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38,
];
/// The route switch's jump table (i32 offsets from the table, for routes 2
/// to 14) and the two entries we check: route 6's, the switch's `ret` with
/// group 0, and route 7's, `PadHaptics`.
const ROUTE_TABLE: usize = 0x674_f470;
const ROUTE_FIRST: usize = 2;
const ROUTE_SPEAKER: usize = 6;
const ROUTE_HAPTICS: usize = 7;
const ROUTE_NONE_TARGET: usize = 0x4de_7317;
const ROUTE_HAPTICS_TARGET: usize = 0x4de_7344;
/// Before the lookup, the voice path (`0x144de6730`) rewrites route 6 to 2
/// unless the manager's `has pad speaker` (vtable +0x30) says yes, which on
/// the Xbox build it never does: `mov edi, 2` at this offset, then a jump
/// back to the lookup. We point it at a stub that loads the route from
/// [`route_six_slot`]: 6 while the pad speaker plays, else 2 as before.
const ROUTE_REWRITE: usize = 0x4de_69cf;
const ROUTE_REWRITE_BYTES: [u8; 10] = [0xbf, 0x02, 0x00, 0x00, 0x00, 0xe9, 0xdf, 0xfd, 0xff, 0xff];
/// Where the rewrite's jump goes on.
const ROUTE_REWRITE_NEXT: usize = 0x4de_67b8;
/// After the lookup, the voice path sends route 6 to a branch of its own
/// (`cmp ebp, 6; je 0x144de6fbc` here) that makes no send unless the voice
/// has a flag (`+0x5cc` & 0x10), where the PS5 build sends it like any other
/// route. Route 6 only gets this far while the pad speaker plays (otherwise
/// the rewrite above has made it 2), so the `je` becomes a 6-byte `nop`.
const ROUTE6_BRANCH: usize = 0x4de_6bc0;
const ROUTE6_BRANCH_BYTES: [u8; 6] = [0x0f, 0x84, 0xf6, 0x03, 0x00, 0x00];
const NOP6: [u8; 6] = [0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00];
/// The `Pad` group's channels.
const PAD_CHANNELS: u32 = 2;

/// The police scanner's groups, `ScannerFE` and `ScannerPos` (each mono):
/// where their indices are kept (u16 fields beside `PadHaptics`'s), and the
/// title's stores of them right after making each (`mov [rip+..], ax`),
/// checked before the groups are read.
const SCANNERS: [(usize, usize, [u8; 7]); 2] = [
    (0xaa3_692e, 0x5cb_29cb, [0x66, 0x89, 0x05, 0x5c, 0x3f, 0xd8, 0x04]),
    (0xaa3_6930, 0x5cb_288f, [0x66, 0x89, 0x05, 0x9a, 0x40, 0xd8, 0x04]),
];

/// Samples per channel in a mixer frame.
const FRAME: usize = 256;
/// The mixer's and the controller's rate.
const RATE: u32 = 48_000;
/// Ring capacity in stereo frames (~85 ms); older audio is dropped beyond it.
const RING: usize = 4096;
/// Most frames kept waiting for the player (~43 ms).
const BACKLOG: usize = 2048;
const DEFAULT_GAIN_DB: f32 = 8.0;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static PLAYER_STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static LIVE_DISABLED: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
static LOG: AtomicBool = AtomicBool::new(false);
static DESCRIBED: AtomicBool = AtomicBool::new(false);
/// Linear gain, as f32 bits.
static GAIN: AtomicU32 = AtomicU32::new(0);
/// Whether the hook notes the group's peaks, for a Steam Controller (2026).
static MEASURE: AtomicBool = AtomicBool::new(false);
static PEAKS: Peaks = Peaks::new();

/// The loudest sample of each side of the `PadHaptics` group since they were
/// last taken. Kept as f32 bits: a non-negative f32's bits order as the
/// number does, so the mixer thread can raise them with `fetch_max` and the
/// reader take them with `swap`, neither waiting on the other.
struct Peaks {
    left: AtomicU32,
    right: AtomicU32,
    /// Frames noted, for the log.
    frames: AtomicU32,
}

impl Peaks {
    const fn new() -> Self {
        Self {
            left: AtomicU32::new(0),
            right: AtomicU32::new(0),
            frames: AtomicU32::new(0),
        }
    }

    fn note(&self, left: &[f32], right: &[f32]) {
        // `max` passes over NaN; an infinite sample counts as none.
        let loudest = |samples: &[f32]| {
            samples.iter().map(|s| s.abs()).filter(|s| s.is_finite()).fold(0.0f32, f32::max)
        };
        self.left.fetch_max(loudest(left).to_bits(), Ordering::Relaxed);
        self.right.fetch_max(loudest(right).to_bits(), Ordering::Relaxed);
        self.frames.fetch_add(1, Ordering::Relaxed);
    }

    fn take(&self) -> [f32; 2] {
        [
            f32::from_bits(self.left.swap(0, Ordering::Relaxed)),
            f32::from_bits(self.right.swap(0, Ordering::Relaxed)),
        ]
    }
}

/// Turns noting the `PadHaptics` group's peaks on or off (on while a Steam
/// Controller (2026) wants its rumble from them); whether they can come at
/// all, that is whether the mixer hook is in.
pub(super) fn measure_peaks(on: bool) -> bool {
    MEASURE.store(on, Ordering::Release);
    if !on {
        PEAKS.take();
    }
    HOOKED.load(Ordering::Acquire)
}

/// Each side's loudest sample (0 to 1, more when the title clips) since the
/// last call, 0 when the title played nothing; and the frames noted so far.
pub(super) fn take_peaks() -> ([f32; 2], u32) {
    (PEAKS.take(), PEAKS.frames.load(Ordering::Relaxed))
}

/// Whether channels 1 and 2 (the pad's speaker) play the `Pad` group.
static SPEAKER: AtomicBool = AtomicBool::new(true);
/// Whether the controller's endpoint is playing: route 6 goes to `Pad` only
/// then.
static PLAYING: AtomicBool = AtomicBool::new(false);
/// The `Pad` group we made (0: none yet), its index, and the manager it
/// belongs to.
static PAD_GROUP: AtomicUsize = AtomicUsize::new(0);
static PAD_ID: AtomicU32 = AtomicU32::new(0);
static PAD_MANAGER: AtomicUsize = AtomicUsize::new(0);
static PAD_DESCRIBED: AtomicBool = AtomicBool::new(false);
/// Route 6 lookups sent to `Pad`, for the log.
static ROUTED: AtomicU32 = AtomicU32::new(0);
/// The u32 in our page the route rewrite's stub loads (0: not hooked).
static ROUTE_SLOT: AtomicUsize = AtomicUsize::new(0);
/// The u32 in our page the route rewrite's stub sets to 1 each time a voice
/// with route 6 (a sound for the pad speaker) is updated (0: not hooked).
static PHONE_SLOT: AtomicUsize = AtomicUsize::new(0);
/// Whether a Steam Controller (2026) plays the `Pad` group, and the sounds
/// for it, one channel, not yet taken (at most [`PHONE_AUDIO_MAX`]): the
/// group's, the police radio's and larp's siren whoop ([`PhoneMix`]).
static STEAM_PHONE: AtomicBool = AtomicBool::new(false);
static PHONE_AUDIO: Mutex<PhoneMix> = Mutex::new(PhoneMix::new());
/// Half a second of samples: what is older is dropped.
const PHONE_AUDIO_MAX: usize = RATE as usize / 2;
/// Whether the police scanner's groups play on the controller too, at what
/// gain (f32 bits), whether their indices' stores are the expected code,
/// whether each group's first frame was described, and their frames and
/// loudest sample (f32 bits) since the log last took them.
static RADIO: AtomicBool = AtomicBool::new(false);
static RADIO_GAIN: AtomicU32 = AtomicU32::new(0);
static SCANNERS_KNOWN: AtomicBool = AtomicBool::new(false);
static RADIO_DESCRIBED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
static RADIO_FRAMES: AtomicU32 = AtomicU32::new(0);
static RADIO_PEAK: AtomicU32 = AtomicU32::new(0);
/// The radio's level on the controller before `steam_police_volume`: 9 dB
/// under its own (test D16: at its own level, with the stream's 19 dB, the
/// stream sat at the limiter in 158 of 194 half-seconds, and sounded a
/// little rough).
const RADIO_LEVEL: f32 = 0.355;
/// How loud the game itself plays the radio ([`RadioHeard`]).
static HEARD: Mutex<RadioHeard> = Mutex::new(RadioHeard::new());

/// Frames of the radio kept to look for in the main mix: the main mix may
/// be stepped before or after the scanner's groups in a frame, and what
/// the game makes of a positional group may come a frame or more later;
/// the oldest is for comparison, a frame the radio's later ones are not.
const HEARD_FRAMES: usize = 8;
const HEARD_LAGS: usize = 4;
const HEARD_UNRELATED: usize = HEARD_FRAMES - 1;
/// Mixer frames (256 samples at 48 kHz) in a second, about.
const HEARD_SECOND: u32 = 188;
/// The most seconds kept for the log.
const HEARD_KEPT: usize = 30;

/// How loud the game plays the police radio, for the log: the radio's
/// frames (the scanner's groups, mono, at their own level) looked for in
/// the main mix's (group 0's) at its output step. Per second: the radio's
/// gain in the mix, `sqrt(sum over frames and channels of <mix, radio>^2 /
/// sum of <radio, radio>^2)`, at the best of [`HEARD_LAGS`] frame lags,
/// that lag, less what an unrelated radio frame gives (chance alone), and
/// that. `ScannerPos` is positional: its group has the radio at one
/// level wherever the police car is, and the game makes it quieter by
/// distance after it; test D16 had the controller play it when it was not
/// heard in the game.
struct RadioHeard {
    /// The radio added since the main mix's last step.
    pending: [f32; FRAME],
    frames: [[f32; FRAME]; HEARD_FRAMES],
    energy: [f64; HEARD_FRAMES],
    newest: usize,
    /// Sums for the second so far, per lag and for the unrelated frame.
    num: [f64; HEARD_LAGS + 1],
    den: [f64; HEARD_LAGS + 1],
    steps: u32,
    /// The seconds with radio: best gain (dB), its lag, unrelated (dB).
    seconds: Vec<(f32, u8, f32)>,
}

impl RadioHeard {
    const fn new() -> Self {
        Self {
            pending: [0.0; FRAME],
            frames: [[0.0; FRAME]; HEARD_FRAMES],
            energy: [0.0; HEARD_FRAMES],
            newest: 0,
            num: [0.0; HEARD_LAGS + 1],
            den: [0.0; HEARD_LAGS + 1],
            steps: 0,
            seconds: Vec::new(),
        }
    }

    /// Adds a frame of the radio (one channel) to the one being gathered.
    fn note(&mut self, mono: &[f32]) {
        for (pending, sample) in self.pending.iter_mut().zip(mono) {
            *pending += sample;
        }
    }

    /// At the main mix's output step: its channels' frames.
    fn step(&mut self, channels: &[&[f32]]) {
        self.newest = (self.newest + 1) % HEARD_FRAMES;
        self.frames[self.newest] = std::mem::replace(&mut self.pending, [0.0; FRAME]);
        self.energy[self.newest] =
            self.frames[self.newest].iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        for lag in 0..=HEARD_LAGS {
            let back = if lag == HEARD_LAGS { HEARD_UNRELATED } else { lag };
            let at = (self.newest + HEARD_FRAMES - back) % HEARD_FRAMES;
            let energy = self.energy[at];
            if energy < 1e-9 {
                continue;
            }
            let radio = &self.frames[at];
            let projected: f64 = channels
                .iter()
                .map(|channel| {
                    let dot: f64 =
                        channel.iter().zip(radio).map(|(&m, &r)| f64::from(m) * f64::from(r)).sum();
                    dot * dot
                })
                .sum();
            self.num[lag] += projected;
            self.den[lag] += energy * energy;
        }
        self.steps += 1;
        if self.steps < HEARD_SECOND {
            return;
        }
        // Power ratios; the unrelated frame's is what the rest of the mix
        // gives by chance, taken off the best lag's.
        let ratio = |lag: usize| (self.den[lag] > 0.0).then(|| self.num[lag] / self.den[lag]);
        let db = |ratio: f64| (10.0 * ratio.max(1e-12).log10()) as f32;
        let best = (0..HEARD_LAGS)
            .filter_map(|lag| ratio(lag).map(|r| (r, lag)))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((r, lag)) = best
            && self.seconds.len() < HEARD_KEPT
        {
            let chance = ratio(HEARD_LAGS).unwrap_or(0.0);
            self.seconds.push((db(r - chance), lag as u8, db(chance)));
        }
        self.steps = 0;
        self.num = [0.0; HEARD_LAGS + 1];
        self.den = [0.0; HEARD_LAGS + 1];
    }

    fn clear(&mut self) {
        *self = Self::new();
    }
}

/// The sources of [`PhoneMix`]: the `Pad` group, the scanner's two groups,
/// and larp's own sounds.
const FROM_PAD: usize = 0;
const FROM_SCANNER: [usize; 2] = [1, 2];
const FROM_LARP: usize = 3;

/// The sounds a Steam Controller (2026) plays, one channel, oldest first.
/// The mixer steps each group on its own and skips a silent one, so each
/// source adds its samples after its own last ones (`at`), on top of what
/// the others added there: sources heard at once are mixed, not queued one
/// after the other. Taking them all starts every source afresh at the
/// front.
struct PhoneMix {
    samples: Vec<f32>,
    at: [usize; 4],
}

impl PhoneMix {
    const fn new() -> Self {
        Self { samples: Vec::new(), at: [0; 4] }
    }

    fn add(&mut self, source: usize, samples: &[f32]) {
        let start = self.at[source].min(self.samples.len());
        let end = start + samples.len();
        if self.samples.len() < end {
            self.samples.resize(end, 0.0);
        }
        for (mixed, sample) in self.samples[start..end].iter_mut().zip(samples) {
            *mixed += sample;
        }
        self.at[source] = end;
        if self.samples.len() > PHONE_AUDIO_MAX {
            let extra = self.samples.len() - PHONE_AUDIO_MAX;
            self.samples.drain(..extra);
            for at in &mut self.at {
                *at = at.saturating_sub(extra);
            }
        }
    }

    fn take(&mut self, out: &mut Vec<f32>) {
        out.append(&mut self.samples);
        self.at = [0; 4];
    }

    fn clear(&mut self) {
        self.samples.clear();
        self.at = [0; 4];
    }
}
/// Whether the `Pad` group is heard on the TV too while a Steam Controller
/// (2026) plays it, the main mix (group 0 of its manager; 0: none yet),
/// the group's frames not yet added there, and whether the main mix's
/// first frame with them was described.
static PHONE_SPEAKERS: AtomicBool = AtomicBool::new(false);
static MAIN_GROUP: AtomicUsize = AtomicUsize::new(0);
static ECHO: Mutex<Echo> = Mutex::new(Echo::new());
static MAIN_DESCRIBED: AtomicBool = AtomicBool::new(false);
/// The `Pad` group's frames kept for the main mix: the mixer may step the
/// main mix before or after the `Pad` group in a frame, so one may wait a
/// frame; past this many the oldest is dropped.
const ECHO_FRAMES: usize = 4;

/// The `Pad` group's stereo frames on their way to the main mix, oldest
/// first.
struct Echo {
    frames: [[f32; 2 * FRAME]; ECHO_FRAMES],
    first: usize,
    count: usize,
}

impl Echo {
    const fn new() -> Self {
        Self { frames: [[0.0; 2 * FRAME]; ECHO_FRAMES], first: 0, count: 0 }
    }

    /// Keeps a frame (left, then right), dropping the oldest when full.
    fn push(&mut self, left: &[f32], right: &[f32]) {
        if self.count == ECHO_FRAMES {
            self.first = (self.first + 1) % ECHO_FRAMES;
            self.count -= 1;
        }
        let frame = &mut self.frames[(self.first + self.count) % ECHO_FRAMES];
        frame[..FRAME].copy_from_slice(&left[..FRAME]);
        frame[FRAME..].copy_from_slice(&right[..FRAME]);
        self.count += 1;
    }

    /// The oldest frame kept, taken.
    fn pop(&mut self) -> Option<[f32; 2 * FRAME]> {
        if self.count == 0 {
            return None;
        }
        let frame = self.frames[self.first];
        self.first = (self.first + 1) % ECHO_FRAMES;
        self.count -= 1;
        Some(frame)
    }

    fn clear(&mut self) {
        self.count = 0;
    }
}

/// Sends route 6 to the `Pad` group for a Steam Controller (2026) (`on`),
/// the group heard on the TV too when `speakers` says so ([`Echo`]), or
/// back to the TV alone; whether the group's sounds can reach the
/// controller at all, that is whether the route stub is in (the group
/// itself is made when the title sets its audio up; until then route 6
/// stays on the TV).
pub(super) fn steam_phone(on: bool, speakers: bool) -> bool {
    PHONE_SPEAKERS.store(on && speakers, Ordering::Release);
    STEAM_PHONE.store(on, Ordering::Release);
    if !on {
        PHONE_AUDIO.lock().unwrap_or_else(|e| e.into_inner()).clear();
        RADIO.store(false, Ordering::Release);
        HEARD.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    if !(on && speakers) {
        ECHO.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    refresh_route_six();
    HOOKED.load(Ordering::Acquire) && ROUTE_SLOT.load(Ordering::Acquire) != 0
}

/// The sounds for the controller (one channel, [`RATE`] a second) since the
/// last call, appended to `out`.
pub(super) fn take_phone_audio(out: &mut Vec<f32>) {
    PHONE_AUDIO.lock().unwrap_or_else(|e| e.into_inner()).take(out);
}

/// Whether the police scanner's groups play on the controller too (only
/// while it plays the `Pad` group, [`steam_phone`]), at `volume` times their
/// own level; false when their indices' stores were not the expected code.
pub(super) fn police_radio(on: bool, volume: f32) -> bool {
    RADIO_GAIN.store(volume.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    let known = SCANNERS_KNOWN.load(Ordering::Acquire);
    RADIO.store(on && known && STEAM_PHONE.load(Ordering::Acquire), Ordering::Release);
    known
}

/// The police radio's frames taken for the controller and its loudest
/// sample since the last call.
pub(super) fn take_radio_stats() -> (u32, f32) {
    let frames = RADIO_FRAMES.swap(0, Ordering::Relaxed);
    (frames, f32::from_bits(RADIO_PEAK.swap(0, Ordering::Relaxed)))
}

/// How loud the game played the radio, per second with radio since the
/// last call ([`RadioHeard`]): the gain in the main mix (dB), its lag in
/// frames, and the same against an unrelated frame.
pub(super) fn take_radio_heard() -> Vec<(f32, u8, f32)> {
    std::mem::take(&mut HEARD.lock().unwrap_or_else(|e| e.into_inner()).seconds)
}

/// Adds larp's own sound (one channel, [`RATE`] a second, made as time
/// goes) to what the controller plays, while it plays the `Pad` group.
pub(super) fn add_police_audio(samples: &[f32]) {
    if STEAM_PHONE.load(Ordering::Acquire) {
        PHONE_AUDIO.lock().unwrap_or_else(|e| e.into_inner()).add(FROM_LARP, samples);
    }
}

/// The `Pad` group's sample rate.
pub(super) const PHONE_RATE: u32 = RATE;

/// Notes a frame of the `Pad` group for a Steam Controller (2026), mixed to
/// one channel.
fn note_phone_audio(left: &[f32], right: &[f32]) {
    note_mono(FROM_PAD, left, right, 1.0);
}

/// Adds a frame to [`PHONE_AUDIO`] from `source`, mixed to one channel, at
/// `gain`.
fn note_mono(source: usize, left: &[f32], right: &[f32], gain: f32) {
    let mut mono = [0.0f32; FRAME];
    for ((mono, l), r) in mono.iter_mut().zip(left).zip(right) {
        *mono = 0.5 * (l + r) * gain;
    }
    let count = left.len().min(right.len()).min(FRAME);
    PHONE_AUDIO.lock().unwrap_or_else(|e| e.into_inner()).add(source, &mono[..count]);
}

/// Whether a sound for the pad speaker (route 6: the phone's ring and the
/// like) played since the last call; none when the route stub is not in.
pub(super) fn take_phone_sound() -> Option<bool> {
    let slot = PHONE_SLOT.load(Ordering::Acquire);
    // SAFETY: an aligned u32 in our own page, alive for the process; the
    // title's mixer only stores 1 in it.
    (slot != 0).then(|| unsafe { (*(slot as *const AtomicU32)).swap(0, Ordering::Relaxed) != 0 })
}

/// The route rewrite's stub, at `at`: marks `seen` (`mov dword [rip+..], 1`),
/// loads the route from `slot` into edi (`mov edi, [rip+..]`), and jumps on to
/// `next` (`jmp [rip+0]; dq next`). None when `seen` or `slot` is out of
/// rel32 reach. No flags change: the code it stands for was a `mov`.
fn rewrite_stub(at: usize, seen: usize, slot: usize, next: usize) -> Option<[u8; 30]> {
    let rel = |end: usize, to: usize| i32::try_from(to as i64 - end as i64).ok();
    let mut stub = [0u8; 30];
    stub[..2].copy_from_slice(&[0xc7, 0x05]);
    stub[2..6].copy_from_slice(&rel(at + 10, seen)?.to_le_bytes());
    stub[6..10].copy_from_slice(&1u32.to_le_bytes());
    stub[10..12].copy_from_slice(&[0x8b, 0x3d]);
    stub[12..16].copy_from_slice(&rel(at + 16, slot)?.to_le_bytes());
    stub[16..18].copy_from_slice(&[0xff, 0x25]);
    stub[22..].copy_from_slice(&(next as u64).to_le_bytes());
    Some(stub)
}
/// Speaker gain, as f32 bits (linear; 0x3f80_0000 is 1.0).
static SPK_GAIN: AtomicU32 = AtomicU32::new(0x3f80_0000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HapticsSetting {
    Off,
    Auto,
    ForceOn,
}

fn parse_haptics_setting(raw: Option<&str>) -> HapticsSetting {
    let Some(val) = raw.map(str::trim) else {
        return HapticsSetting::Auto;
    };
    if val.is_empty() {
        return HapticsSetting::Auto;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return HapticsSetting::Off;
    }
    if val == "1"
        || val.eq_ignore_ascii_case("on")
        || val.eq_ignore_ascii_case("true")
        || val.eq_ignore_ascii_case("yes")
    {
        return HapticsSetting::ForceOn;
    }
    HapticsSetting::Auto
}

/// Stereo frames from the mixer to the player.
struct Ring {
    data: Box<[[f32; 2]]>,
    start: usize,
    len: usize,
    /// For the log: mixer frames seen, frames dropped, peak before gain.
    frames: u64,
    dropped: u64,
    peak: f32,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            data: vec![[0.0; 2]; capacity].into_boxed_slice(),
            start: 0,
            len: 0,
            frames: 0,
            dropped: 0,
            peak: 0.0,
        }
    }

    fn push(&mut self, left: &[f32], right: &[f32]) {
        let cap = self.data.len();
        for (&l, &r) in left.iter().zip(right) {
            if self.len == cap {
                self.start = (self.start + 1) % cap;
                self.len -= 1;
                self.dropped += 1;
            }
            self.data[(self.start + self.len) % cap] = [l, r];
            self.len += 1;
            self.peak = self.peak.max(l.abs()).max(r.abs());
        }
        self.frames += 1;
    }

    /// Takes up to `out.len()` frames; returns how many.
    fn pop_into(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.data.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.data[(self.start + i) % cap];
        }
        self.start = (self.start + n) % cap;
        self.len -= n;
        n
    }

    /// Drops the oldest frames beyond `max`, so latency stays bounded when
    /// the mixer runs a little faster than the controller.
    fn trim(&mut self, max: usize) {
        if self.len > max {
            let extra = self.len - max;
            self.start = (self.start + extra) % self.data.len();
            self.len = max;
            self.dropped += extra as u64;
        }
    }

    fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }
}

static RING_STATE: Mutex<Option<Ring>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Ring>> {
    RING_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The `Pad` group's frames (its one channel on both sides), for the speaker.
static SPEAKER_RING: Mutex<Option<Ring>> = Mutex::new(None);

fn lock_speaker() -> std::sync::MutexGuard<'static, Option<Ring>> {
    SPEAKER_RING.lock().unwrap_or_else(|e| e.into_inner())
}

fn clear_rings() {
    if let Some(ring) = lock().as_mut() {
        ring.clear();
    }
    if let Some(ring) = lock_speaker().as_mut() {
        ring.clear();
    }
}

/// Fills `out`, an interleaved buffer of `channels` channels: `haptics`
/// (stereo, before gain) on channels 3 and 4 (the actuators) at `gain`,
/// `speaker` on channels 1 and 2 (the pad's speaker, or a headset plugged
/// into it) at `speaker_gain`. Frames past the end of either are silence, as
/// is every other channel.
fn interleave(
    haptics: &[[f32; 2]],
    speaker: &[[f32; 2]],
    gain: f32,
    speaker_gain: f32,
    channels: usize,
    out: &mut [f32],
) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (i, o) in out.chunks_exact_mut(channels).enumerate() {
        if let Some(frame) = speaker.get(i) {
            o[0] = (frame[0] * speaker_gain).clamp(-1.0, 1.0);
            o[1] = (frame[1] * speaker_gain).clamp(-1.0, 1.0);
        }
        if let Some(frame) = haptics.get(i) {
            o[2] = (frame[0] * gain).clamp(-1.0, 1.0);
            o[3] = (frame[1] * gain).clamp(-1.0, 1.0);
        }
    }
}

fn gain_from_env() -> f32 {
    let db = std::env::var("LARP_HAPTICS_GAIN_DB")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite())
        .unwrap_or(DEFAULT_GAIN_DB);
    10f32.powf(db / 20.0)
}

/// Linear gain for the pad's speaker channels. Default unity: the submix
/// already peaks near -5 dBFS, so the actuator default (+8 dB) would clip the
/// loudest events on the speaker.
fn speaker_gain_from_env() -> f32 {
    let db = std::env::var("LARP_DS_SPEAKER_GAIN_DB")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite())
        .unwrap_or(0.0);
    10f32.powf(db / 20.0)
}

/// The `PadHaptics` group, once the title has made it.
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn pad_haptics_group(base: usize) -> Option<usize> {
    // SAFETY: as the caller's.
    unsafe { group_at(base, PAD_HAPTICS_ID) }
}

/// The group whose index the title keeps at `index` (a u16 of the image),
/// once it has made it.
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn group_at(base: usize, index: usize) -> Option<usize> {
    // SAFETY: globals of the mapped image; the manager and its groups are the
    // title's, alive while its mixer runs.
    unsafe {
        let manager = std::ptr::read_volatile((base + MANAGER) as *const usize);
        if manager == 0 {
            return None;
        }
        let id = std::ptr::read_volatile((base + index) as *const u16);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        (id != 0xffff && u32::from(id) < count && groups != 0)
            .then(|| groups + usize::from(id) * GROUP_SIZE)
    }
}

/// In front of the mixer's per-group output step.
unsafe extern "system" fn output_step(group: usize) -> usize {
    if ACTIVE.load(Ordering::Relaxed)
        || MEASURE.load(Ordering::Relaxed)
        || STEAM_PHONE.load(Ordering::Relaxed)
    {
        let base = IMAGE.load(Ordering::Relaxed);
        // SAFETY: the title's group, on its mixer thread, after the frame's mix and effects.
        unsafe {
            if pad_haptics_group(base) == Some(group) {
                take(
                    group,
                    &RING_STATE,
                    Some(&PEAKS),
                    false,
                    &DESCRIBED,
                    "haptics: first PadHaptics frame",
                );
            } else if group != 0 && PAD_GROUP.load(Ordering::Relaxed) == group {
                take(
                    group,
                    &SPEAKER_RING,
                    None,
                    true,
                    &PAD_DESCRIBED,
                    "haptics: first Pad (speaker) frame",
                );
            } else if let Some(which) = scanner(base, group) {
                take_radio(group, which);
            } else if group != 0 && MAIN_GROUP.load(Ordering::Relaxed) == group {
                if RADIO.load(Ordering::Relaxed) {
                    look_for_radio(group);
                }
                if PHONE_SPEAKERS.load(Ordering::Relaxed) {
                    add_echo(group);
                }
            }
        }
    }
    let original = TRAMPOLINE.load(Ordering::Relaxed);
    // SAFETY: our trampoline executes the displaced prologue and jumps back.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(original)(group)
    }
}

/// Copies the group's frame into `ring` (a one-channel group on both sides)
/// while a DualSense plays it, notes its loudest samples in `peaks`, if
/// given, while a Steam Controller (2026) wants them ([`measure_peaks`]),
/// and, for the `Pad` group (`phone`), keeps its samples while a Steam
/// Controller plays them ([`steam_phone`]).
///
/// # Safety
/// `group` is one of the title's groups, during its output step.
unsafe fn take(
    group: usize,
    ring: &Mutex<Option<Ring>>,
    peaks: Option<&Peaks>,
    phone: bool,
    described: &AtomicBool,
    what: &str,
) {
    // SAFETY: fields of the title's group; its buffers hold FRAME floats each.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        if LOG.load(Ordering::Relaxed) && !described.swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels,
                output = format_args!(
                    "{:#x}",
                    std::ptr::read_volatile((group + GROUP_OUTPUT) as *const usize)
                ),
                sends = std::ptr::read_volatile((group + GROUP_SENDS) as *const u32),
                "{what}"
            );
        }
        if channels == 0 {
            return;
        }
        let left = *buffers;
        let right = if channels >= 2 { *buffers.add(1) } else { left };
        if left.is_null() || right.is_null() {
            return;
        }
        let left = std::slice::from_raw_parts(left, FRAME);
        let right = std::slice::from_raw_parts(right, FRAME);
        if let Some(peaks) = peaks
            && MEASURE.load(Ordering::Relaxed)
        {
            peaks.note(left, right);
        }
        if phone && STEAM_PHONE.load(Ordering::Relaxed) {
            note_phone_audio(left, right);
            if PHONE_SPEAKERS.load(Ordering::Relaxed) {
                ECHO.lock().unwrap_or_else(|e| e.into_inner()).push(left, right);
            }
        }
        if ACTIVE.load(Ordering::Relaxed)
            && let Some(ring) = ring.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        {
            ring.push(left, right);
        }
    }
}

/// Which of the police scanner's groups `group` is (0 `ScannerFE`, 1
/// `ScannerPos`), while the controller wants them ([`police_radio`]).
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn scanner(base: usize, group: usize) -> Option<usize> {
    if group == 0 || !RADIO.load(Ordering::Relaxed) {
        return None;
    }
    // SAFETY: as the caller's; the indices' stores were checked.
    SCANNERS.iter().position(|&(index, ..)| unsafe { group_at(base, index) } == Some(group))
}

/// Keeps a frame of the police scanner's group `which` for the controller,
/// mixed with the `Pad` group's ([`PhoneMix`]); the group goes on to the
/// speakers as before.
///
/// # Safety
/// `group` is one of the title's groups, during its output step.
unsafe fn take_radio(group: usize, which: usize) {
    // SAFETY: fields of the title's group; its buffers hold FRAME floats each.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        if !RADIO_DESCRIBED[which].swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels,
                sends = std::ptr::read_volatile((group + GROUP_SENDS) as *const u32),
                "haptics: first police radio frame (scanner group {}) for the Steam Controller \
                 (2026)",
                ["ScannerFE", "ScannerPos"][which]
            );
        }
        if channels == 0 {
            return;
        }
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        let left = *buffers;
        let right = if channels >= 2 { *buffers.add(1) } else { left };
        if left.is_null() || right.is_null() {
            return;
        }
        let left = std::slice::from_raw_parts(left, FRAME);
        let right = std::slice::from_raw_parts(right, FRAME);
        let gain = f32::from_bits(RADIO_GAIN.load(Ordering::Relaxed)) * RADIO_LEVEL;
        let peak = left.iter().chain(right).fold(0.0f32, |peak, s| peak.max(s.abs()));
        RADIO_PEAK.fetch_max((peak * gain).to_bits(), Ordering::Relaxed);
        RADIO_FRAMES.fetch_add(1, Ordering::Relaxed);
        note_mono(FROM_SCANNER[which], left, right, gain);
        let mut mono = [0.0f32; FRAME];
        for ((mono, l), r) in mono.iter_mut().zip(left).zip(right) {
            *mono = 0.5 * (l + r);
        }
        HEARD.lock().unwrap_or_else(|e| e.into_inner()).note(&mono);
    }
}

/// Looks for the radio in the main mix `group`'s frame, before anything of
/// ours is added to it ([`RadioHeard`]).
///
/// # Safety
/// `group` is the title's main mix, during its output step.
unsafe fn look_for_radio(group: usize) {
    // SAFETY: fields of the title's group; its buffers hold FRAME floats each.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        let channels = channels.min(16);
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        let mut frames: [&[f32]; 16] = [&[]; 16];
        let mut count = 0;
        for channel in 0..channels {
            let buffer = *buffers.add(channel);
            if !buffer.is_null() {
                frames[count] = std::slice::from_raw_parts(buffer, FRAME);
                count += 1;
            }
        }
        HEARD.lock().unwrap_or_else(|e| e.into_inner()).step(&frames[..count]);
    }
}

/// Whether the title's stores of the police scanner's group indices are
/// the expected code: then its indices are where [`SCANNERS`] says.
///
/// # Safety
/// The image of `size` bytes at `base` is mapped.
unsafe fn scanners_known(base: usize, size: usize) -> bool {
    SCANNERS.iter().all(|&(_, store, bytes)| {
        // SAFETY: inside the mapped image (checked first).
        let at = (base + store) as *const u8;
        store + bytes.len() <= size && unsafe { std::slice::from_raw_parts(at, bytes.len()) } == bytes
    })
}

/// Adds the oldest `Pad` frame kept ([`Echo`]) to the main mix `group`'s
/// first two channels (its front left and right; one channel takes both
/// halves), in front of its output step: the phone heard on the TV too.
///
/// # Safety
/// `group` is the title's main mix, during its output step.
unsafe fn add_echo(group: usize) {
    let Some(frame) = ECHO.lock().unwrap_or_else(|e| e.into_inner()).pop() else {
        return;
    };
    // SAFETY: fields of the title's group; its buffers hold FRAME floats
    // each, which the output step reads after us.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        if !MAIN_DESCRIBED.swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels,
                "haptics: the Pad group (the phone) is heard on the TV too: added to the main mix"
            );
        }
        if channels == 0 {
            return;
        }
        let buffers = (group + GROUP_BUFFERS) as *const *mut f32;
        let left = *buffers;
        let right = if channels >= 2 { *buffers.add(1) } else { left };
        if left.is_null() || right.is_null() {
            return;
        }
        let left = std::slice::from_raw_parts_mut(left, FRAME);
        if channels == 1 {
            for (at, sample) in left.iter_mut().enumerate() {
                *sample += 0.5 * (frame[at] + frame[FRAME + at]);
            }
            return;
        }
        let right = std::slice::from_raw_parts_mut(right, FRAME);
        for at in 0..FRAME {
            left[at] += frame[at];
            right[at] += frame[FRAME + at];
        }
    }
}

/// Where `PadHaptics`'s maker tail-calls `register_group(manager, group)`:
/// does that, then makes the `Pad` group as the PS5 build does (once per
/// manager; only when the manager has room for it).
///
/// # Safety
/// Called by the title's audio set-up in place of `register_group`.
unsafe extern "system" fn after_pad_haptics(manager: usize, group: usize) -> usize {
    let base = IMAGE.load(Ordering::Relaxed);
    // SAFETY: the title's function, with the arguments it was going to get.
    let result = unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize) -> usize>(
            base + REGISTER_GROUP,
        )(manager, group)
    };
    // SAFETY: the title's manager, during its audio set-up.
    unsafe { make_pad_group(base, manager) };
    result
}

/// Makes the `Pad` group and registers it like `PadHaptics`. Stereo, as
/// `PadHaptics` is, though the PS5's is mono: the Xbox build's mixer may not
/// feed a mono group, and the pad speaker is mono either way.
///
/// # Safety
/// `manager` is the title's mix group manager, during its audio set-up.
unsafe fn make_pad_group(base: usize, manager: usize) {
    if manager == 0 || PAD_MANAGER.swap(manager, Ordering::AcqRel) == manager {
        return;
    }
    // SAFETY: fields of the title's manager.
    unsafe {
        let capacity = std::ptr::read_volatile((manager + GROUP_CAPACITY) as *const u32);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let registered = std::ptr::read_volatile((manager + REGISTERED_COUNT) as *const i32);
        if count >= capacity || !(0..REGISTERED_MAX).contains(&registered) {
            tracing::warn!(
                count,
                capacity,
                registered,
                "haptics: no room for the Pad group; the pad speaker's sounds stay on the TV"
            );
            return;
        }
        let create = std::mem::transmute::<
            usize,
            unsafe extern "system" fn(usize, *const u8, u32, u8, u8, i32) -> usize,
        >(base + CREATE_GROUP);
        let group = create(manager, c"Pad".as_ptr().cast(), PAD_CHANNELS, 1, 0, -1);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        if group == 0
            || groups == 0
            || group < groups
            || !(group - groups).is_multiple_of(GROUP_SIZE)
        {
            tracing::warn!("haptics: the title did not make the Pad group");
            return;
        }
        let register = std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize) -> usize>(
            base + REGISTER_GROUP,
        );
        register(manager, group);
        let id = ((group - groups) / GROUP_SIZE) as u32;
        PAD_ID.store(id, Ordering::Relaxed);
        // Group 0, the main mix: route 2's group, and route 6's on the Xbox
        // build (the route switch's entries for both return 0).
        MAIN_GROUP.store(groups, Ordering::Release);
        PAD_GROUP.store(group, Ordering::Release);
        refresh_route_six();
        tracing::info!(
            id,
            group = format_args!("{group:#x}"),
            "haptics: made the Pad group (route 6, the pad speaker's sounds)"
        );
    }
}

/// Whether the pad speaker plays the `Pad` group now.
pub(super) fn speaker_live() -> bool {
    ACTIVE.load(Ordering::Relaxed)
        && PLAYING.load(Ordering::Relaxed)
        && SPEAKER.load(Ordering::Relaxed)
        && PAD_GROUP.load(Ordering::Acquire) != 0
}

/// Whether the `Pad` group is played now: by a DualSense's speaker, or by
/// a Steam Controller (2026)'s haptics.
fn pad_group_live() -> bool {
    speaker_live()
        || (STEAM_PHONE.load(Ordering::Relaxed) && PAD_GROUP.load(Ordering::Acquire) != 0)
}

/// The route the voice path keeps for route 6: 6 while the `Pad` group is
/// played, else 2, the Xbox build's own rewrite.
fn route_six() -> u32 {
    if pad_group_live() { 6 } else { 2 }
}

/// Puts [`route_six`] where the rewrite's stub reads it. Called whenever
/// what it depends on may have changed.
fn refresh_route_six() {
    let slot = ROUTE_SLOT.load(Ordering::Acquire);
    if slot != 0 {
        // SAFETY: an aligned u32 in our own page, alive for the process; the
        // title's mixer only reads it.
        unsafe { (*(slot as *const AtomicU32)).store(route_six(), Ordering::Relaxed) };
    }
}

/// Route 6 of the title's route switch, in place of its `return 0`: the
/// `Pad` group while the controller plays it, else 0 as before. Reached by
/// the switch's `jmp` with the caller's return address on the stack, so it
/// returns to the caller as the switch would.
extern "system" fn speaker_route(_engine: usize, _route: u32, _flag: u32) -> i32 {
    if pad_group_live() {
        ROUTED.fetch_add(1, Ordering::Relaxed);
        PAD_ID.load(Ordering::Relaxed) as i32
    } else {
        0
    }
}

/// Starts the WASAPI player thread and enables ring capture once (at startup
/// when a PlayStation pad is present or `LARP_DS_HAPTICS=1`, or later when a
/// PlayStation pad connects after launch).
#[cfg(windows)]
fn start_player() {
    if STOPPING.load(Ordering::Acquire) || PLAYER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    *lock() = Some(Ring::new(RING));
    *lock_speaker() = Some(Ring::new(RING));
    ACTIVE.store(true, Ordering::Release);
    if let Err(e) = std::thread::Builder::new()
        .name("larp-haptics".into())
        .spawn(player::run)
    {
        ACTIVE.store(false, Ordering::Release);
        PLAYER_STARTED.store(false, Ordering::Release);
        tracing::warn!(error = %e, "haptics: the player thread did not start");
        return;
    }
    tracing::info!(
        gain_db = format_args!(
            "{:.1}",
            20.0 * f32::from_bits(GAIN.load(Ordering::Relaxed)).log10()
        ),
        speaker = SPEAKER.load(Ordering::Relaxed),
        log = LOG.load(Ordering::Relaxed),
        "haptics: PadHaptics goes to the DualSense's actuators, the Pad group (route 6) to its speaker (LARP_DS_HAPTICS, LARP_DS_SPEAKER, LARP_HAPTICS_GAIN_DB, LARP_DS_SPEAKER_GAIN_DB, LARP_HAPTICS_LOG)"
    );
}

#[cfg(windows)]
static WAKE_SEQ: Mutex<u64> = Mutex::new(0);
#[cfg(windows)]
static WAKE: Condvar = Condvar::new();

#[cfg(windows)]
fn wake_seq() -> u64 {
    *WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(windows)]
fn wake_player() {
    let mut seq = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *seq = seq.wrapping_add(1);
    WAKE.notify_all();
}

#[cfg(windows)]
fn wait_for_retry(since_seq: u64, timeout: std::time::Duration) {
    let guard = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = WAKE.wait_timeout_while(guard, timeout, |seq| {
        *seq == since_seq && !STOPPING.load(Ordering::Acquire)
    });
}

/// Called by [`super::playstation`] when a PlayStation pad connects after
/// launch so USB PadHaptics starts automatically even if the pad was asleep or
/// unplugged at startup, and wakes an already-running player thread immediately
/// on USB replug instead of waiting out the 3-second retry sleep.
#[cfg(windows)]
pub(super) fn on_playstation_connected() {
    if HOOKED.load(Ordering::Acquire)
        && !STOPPING.load(Ordering::Acquire)
        && !LIVE_DISABLED.load(Ordering::Acquire)
    {
        start_player();
        wake_player();
    }
}

/// Updates the USB actuator gain live in dB (clamped to `-24..=24` dB).
pub(super) fn set_gain_db(db: f32) {
    if !db.is_finite() {
        return;
    }
    let linear = 10f32.powf(db.clamp(-24.0, 24.0) / 20.0);
    GAIN.store(linear.to_bits(), Ordering::Relaxed);
}

/// Whether the PadHaptics mixer hook is installed (so live toggling is available).
#[cfg(windows)]
pub(super) fn is_hooked() -> bool {
    HOOKED.load(Ordering::Acquire)
}

/// Applies a live USB PadHaptics mode (`"0"`, `"1"`, or `"auto"`) from the F10
/// menu. Returns `true` if applied immediately, or `false` if the mixer hook
/// was disabled at startup (requires restart).
#[cfg(windows)]
pub(super) fn set_live_mode(mode: &str) -> bool {
    if !HOOKED.load(Ordering::Acquire) || STOPPING.load(Ordering::Acquire) {
        return false;
    }
    match parse_haptics_setting(Some(mode)) {
        HapticsSetting::Off => {
            LIVE_DISABLED.store(true, Ordering::Release);
            ACTIVE.store(false, Ordering::Release);
            clear_rings();
        }
        HapticsSetting::ForceOn => {
            LIVE_DISABLED.store(false, Ordering::Release);
            if PLAYER_STARTED.load(Ordering::Acquire) {
                ACTIVE.store(true, Ordering::Release);
            } else {
                start_player();
            }
        }
        HapticsSetting::Auto => {
            LIVE_DISABLED.store(false, Ordering::Release);
            if super::playstation::present() {
                if PLAYER_STARTED.load(Ordering::Acquire) {
                    ACTIVE.store(true, Ordering::Release);
                } else {
                    start_player();
                }
            } else {
                ACTIVE.store(false, Ordering::Release);
                clear_rings();
            }
        }
    }
    refresh_route_six();
    true
}

/// Stops ring capture and signals the WASAPI player thread to stop on exit.
/// Safe and idempotent when called repeatedly or when haptics was never started.
#[cfg(windows)]
pub(super) fn stop() {
    STOPPING.store(true, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    MEASURE.store(false, Ordering::Release);
    refresh_route_six();
    clear_rings();
    wake_player();
}

#[cfg(all(windows, test))]
pub(super) fn player_started_for_test() -> bool {
    PLAYER_STARTED.load(Ordering::Acquire)
}

#[cfg(all(windows, test))]
pub(super) fn reset_for_test() {
    STOPPING.store(false, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    LIVE_DISABLED.store(false, Ordering::Release);
}

/// Puts the hook in front of the mixer's output step and starts the player
/// when enabled (on by default when a PlayStation controller is detected or
/// connects later; `LARP_DS_HAPTICS=0` disables it).
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and nothing of it runs yet.
#[cfg(windows)]
pub(super) unsafe fn apply_asked(base: usize, size: usize) {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
    };
    let setting = parse_haptics_setting(std::env::var("LARP_DS_HAPTICS").ok().as_deref());
    match setting {
        HapticsSetting::Off => {
            tracing::debug!("haptics: disabled by LARP_DS_HAPTICS=0");
            return;
        }
        HapticsSetting::Auto if super::playstation::mode() == super::playstation::Mode::Off => {
            tracing::debug!("haptics: skipped because LARP_DUALSENSE=0");
            return;
        }
        HapticsSetting::Auto | HapticsSetting::ForceOn => {}
    }
    LOG.store(
        super::playstation::env_flag("LARP_HAPTICS_LOG"),
        Ordering::Relaxed,
    );
    if OUTPUT_STEP + OUTPUT_PROLOGUE.len() > size {
        return;
    }
    let at = base + OUTPUT_STEP;
    // SAFETY: inside the mapped image (checked above); nothing runs yet.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, OUTPUT_PROLOGUE.len()) };
    if found != OUTPUT_PROLOGUE {
        tracing::warn!(
            "haptics: not hooked, the mixer's output step is not the expected code (another build?)"
        );
        return;
    }
    let jump = |to: usize| -> [u8; 14] {
        let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        j[6..].copy_from_slice(&(to as u64).to_le_bytes());
        j
    };
    // SAFETY: a fresh page of our own for the trampoline.
    let trampoline = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            64,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        )
    }
    .cast::<u8>();
    if trampoline.is_null() {
        return;
    }
    // SAFETY: our page: the displaced prologue, then a jump back after it.
    unsafe {
        std::ptr::copy_nonoverlapping(OUTPUT_PROLOGUE.as_ptr(), trampoline, OUTPUT_PROLOGUE.len());
        let back = jump(at + OUTPUT_PROLOGUE.len());
        std::ptr::copy_nonoverlapping(
            back.as_ptr(),
            trampoline.add(OUTPUT_PROLOGUE.len()),
            back.len(),
        );
    }
    GAIN.store(gain_from_env().to_bits(), Ordering::Relaxed);
    let speaker = parse_haptics_setting(std::env::var("LARP_DS_SPEAKER").ok().as_deref());
    SPEAKER.store(speaker != HapticsSetting::Off, Ordering::Relaxed);
    SPK_GAIN.store(speaker_gain_from_env().to_bits(), Ordering::Relaxed);
    TRAMPOLINE.store(trampoline as usize, Ordering::Relaxed);
    IMAGE.store(base, Ordering::Relaxed);
    let mut patch = [0x90u8; OUTPUT_PROLOGUE.len()];
    patch[..14].copy_from_slice(&jump(
        output_step as unsafe extern "system" fn(usize) -> usize as usize,
    ));
    let mut old = 0;
    // SAFETY: the title's function head (checked above), made writable for the write and put back.
    unsafe {
        if VirtualProtect(
            at as *const _,
            patch.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            tracing::warn!("haptics: not hooked, the mixer's code would not become writable");
            return;
        }
        std::ptr::copy_nonoverlapping(patch.as_ptr(), at as *mut u8, patch.len());
        VirtualProtect(at as *const _, patch.len(), old, &mut old);
    }
    // SAFETY: as above: the mapped image, before the title runs.
    if !unsafe { hook_pad_speaker(base, size) } {
        tracing::warn!(
            "haptics: the pad speaker is not hooked (another build?); its sounds stay on the TV"
        );
    }
    // SAFETY: as above.
    let scanners = unsafe { scanners_known(base, size) };
    SCANNERS_KNOWN.store(scanners, Ordering::Release);
    if !scanners {
        tracing::warn!(
            "haptics: the police scanner's groups are not where this build keeps them (another build?); \
             the police radio stays on the speakers alone"
        );
    }
    HOOKED.store(true, Ordering::Release);
    if setting == HapticsSetting::ForceOn || super::playstation::present() {
        start_player();
    } else {
        tracing::info!(
            "haptics: mixer hook ready in standby (will start automatically when a PlayStation pad connects, \
             or feed a Steam Controller (2026)'s grips; LARP_DS_HAPTICS=0 disables)"
        );
    }
}

/// A page of ours within a rel32 reach of the image (below it), for code the
/// image jumps to with 32-bit displacements.
///
/// # Safety
/// `base` is the mapped image's base.
#[cfg(windows)]
unsafe fn alloc_near(base: usize) -> *mut u8 {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };
    const GRANULE: usize = 0x1_0000;
    const REACH: usize = 0x6000_0000;
    let mut at = (base & !(GRANULE - 1)).saturating_sub(GRANULE);
    let lowest = base.saturating_sub(REACH).max(GRANULE);
    while at >= lowest {
        // SAFETY: asks for a fresh page at a free address; fails when taken.
        let page = unsafe {
            VirtualAlloc(
                at as *const _,
                0x1000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
        };
        if !page.is_null() {
            return page.cast();
        }
        at -= GRANULE;
    }
    std::ptr::null_mut()
}

/// Writes `bytes` over the image's (code or read-only data) at `at`.
///
/// # Safety
/// `at..at + bytes.len()` is inside the mapped image and nothing runs it yet.
#[cfg(windows)]
unsafe fn write_image(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    let mut old = 0;
    // SAFETY: per the contract; protection put back after the write.
    unsafe {
        if VirtualProtect(
            at as *const _,
            bytes.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as *const _, bytes.len(), old, &mut old);
    }
    true
}

/// Sends route 6 to the `Pad` group (see the module header): points
/// `PadHaptics`'s tail call at [`after_pad_haptics`] and route 6's jump table
/// entry at [`speaker_route`], through jumps in a page near the image. Every
/// site is checked first; nothing is written unless all match.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and nothing of it runs yet.
#[cfg(windows)]
unsafe fn hook_pad_speaker(base: usize, size: usize) -> bool {
    let entry = |route: usize| ROUTE_TABLE + (route - ROUTE_FIRST) * 4;
    let in_image = |at: usize, len: usize| at + len <= size;
    if !in_image(PAD_HAPTICS_TAIL, 5)
        || !in_image(ROUTE_REWRITE, ROUTE_REWRITE_BYTES.len())
        || !in_image(ROUTE6_BRANCH, ROUTE6_BRANCH_BYTES.len())
        || !in_image(REGISTER_GROUP, REGISTER_GROUP_PROLOGUE.len())
        || !in_image(CREATE_GROUP, CREATE_GROUP_PROLOGUE.len())
        || !in_image(entry(ROUTE_HAPTICS), 4)
    {
        return false;
    }
    // SAFETY: inside the mapped image (checked above).
    let bytes = |at: usize, len: usize| unsafe {
        std::slice::from_raw_parts((base + at) as *const u8, len)
    };
    // SAFETY: as above.
    let table =
        |route: usize| unsafe { std::ptr::read_unaligned((base + entry(route)) as *const i32) };
    let points_at = |route: usize, target: usize| {
        (ROUTE_TABLE as i64 + i64::from(table(route))) == target as i64
    };
    if bytes(PAD_HAPTICS_TAIL, 5) != PAD_HAPTICS_TAIL_BYTES
        || bytes(ROUTE_REWRITE, ROUTE_REWRITE_BYTES.len()) != ROUTE_REWRITE_BYTES
        || bytes(ROUTE6_BRANCH, ROUTE6_BRANCH_BYTES.len()) != ROUTE6_BRANCH_BYTES
        || bytes(REGISTER_GROUP, REGISTER_GROUP_PROLOGUE.len()) != REGISTER_GROUP_PROLOGUE
        || bytes(CREATE_GROUP, CREATE_GROUP_PROLOGUE.len()) != CREATE_GROUP_PROLOGUE
        || !points_at(ROUTE_SPEAKER, ROUTE_NONE_TARGET)
        || !points_at(ROUTE_HAPTICS, ROUTE_HAPTICS_TARGET)
    {
        return false;
    }
    // SAFETY: the image's base.
    let page = unsafe { alloc_near(base) };
    if page.is_null() {
        return false;
    }
    let page = page as usize;
    // Two absolute jumps (`jmp [rip+0]; dq target`), 16 bytes apart; then
    // the rewrite's stub ([`rewrite_stub`], 30 bytes), the u32 it loads and
    // the u32 it marks.
    let tail_stub = page;
    let route_stub = page + 16;
    let rewrite_at = page + 32;
    let slot = page + 64;
    let seen = page + 68;
    let jump = |to: usize| -> [u8; 14] {
        let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        j[6..].copy_from_slice(&(to as u64).to_le_bytes());
        j
    };
    let rel = |from: usize, to: usize| i32::try_from(to as i64 - from as i64).ok();
    let (Some(tail_rel), Some(route_rel), Some(rewrite_rel), Some(stub)) = (
        rel(base + PAD_HAPTICS_TAIL + 5, tail_stub),
        rel(base + ROUTE_TABLE, route_stub),
        rel(base + ROUTE_REWRITE + 5, rewrite_at),
        rewrite_stub(rewrite_at, seen, slot, base + ROUTE_REWRITE_NEXT),
    ) else {
        return false;
    };
    // SAFETY: our page, sized for both jumps.
    unsafe {
        let after =
            jump(after_pad_haptics as unsafe extern "system" fn(usize, usize) -> usize as usize);
        std::ptr::copy_nonoverlapping(after.as_ptr(), tail_stub as *mut u8, after.len());
        let route = jump(speaker_route as extern "system" fn(usize, u32, u32) -> i32 as usize);
        std::ptr::copy_nonoverlapping(route.as_ptr(), route_stub as *mut u8, route.len());
        std::ptr::copy_nonoverlapping(stub.as_ptr(), rewrite_at as *mut u8, stub.len());
        (*(slot as *const AtomicU32)).store(2, Ordering::Relaxed);
        (*(seen as *const AtomicU32)).store(0, Ordering::Relaxed);
    }
    ROUTE_SLOT.store(slot, Ordering::Release);
    PHONE_SLOT.store(seen, Ordering::Release);
    let mut tail = [0xe9, 0, 0, 0, 0];
    tail[1..].copy_from_slice(&tail_rel.to_le_bytes());
    // SAFETY: sites checked above, in the mapped image, before the title runs.
    let mut rewrite = [0xe9, 0, 0, 0, 0];
    rewrite[1..].copy_from_slice(&rewrite_rel.to_le_bytes());
    // SAFETY: as above.
    unsafe {
        write_image(base + PAD_HAPTICS_TAIL, &tail)
            && write_image(base + entry(ROUTE_SPEAKER), &route_rel.to_le_bytes())
            && write_image(base + ROUTE6_BRANCH, &NOP6)
            && write_image(base + ROUTE_REWRITE, &rewrite)
    }
}

/// Plays the ring on the controller's audio endpoint.
#[cfg(windows)]
mod player {
    use super::{
        BACKLOG, GAIN, LOG, PLAYING, RATE, ROUTED, SPEAKER, SPK_GAIN, STOPPING, clear_rings,
        interleave, lock, lock_speaker,
    };
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IAudioRenderClient, IMMDevice,
        IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        STGM_READ,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::core::GUID;

    /// `PKEY_Device_FriendlyName`.
    const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    /// Buffer asked of WASAPI and how full we keep it (100 ns units / frames).
    const BUFFER_HNS: i64 = 400_000;
    const TARGET_FRAMES: u32 = RATE / 1000 * 25;
    /// `WAVE_FORMAT_IEEE_FLOAT` and `WAVE_FORMAT_EXTENSIBLE`.
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;
    /// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
    const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    pub fn run() {
        // SAFETY: COM on this thread of ours.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            tracing::warn!(error = %e, "haptics: no COM; not played");
            return;
        }
        let mut announced = false;
        while !STOPPING.load(Ordering::Acquire) {
            let before_probe = super::wake_seq();
            // SAFETY: COM calls with parameters built here.
            match unsafe { find() } {
                Ok(Some((device, name))) => {
                    announced = false;
                    // SAFETY: as above.
                    if let Err(e) = unsafe { play(&device, &name) } {
                        if !STOPPING.load(Ordering::Acquire) {
                            tracing::warn!(error = %e, "haptics: playback stopped; looking for the controller again");
                        }
                    }
                }
                Ok(None) if !announced => {
                    tracing::warn!(
                        "haptics: no 4-channel DualSense audio endpoint (connect it by USB); looking again every few seconds"
                    );
                    announced = true;
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e, "haptics: could not list audio endpoints"),
            }
            clear_rings();
            if STOPPING.load(Ordering::Acquire) {
                break;
            }
            super::wait_for_retry(before_probe, Duration::from_secs(3));
        }
    }

    /// Whether an endpoint name is the controller's.
    pub(super) fn is_dualsense(name: &str) -> bool {
        name.contains("DualSense") || name.contains("Wireless Controller")
    }

    /// Picks the first matching DualSense candidate whose probed channel count
    /// is 4, skipping non-DualSense endpoints and any candidate whose probe
    /// fails (e.g. a stale or asleep Bluetooth "Wireless Controller" endpoint).
    pub(super) fn select_endpoint<D, E, I, F>(
        candidates: I,
        mut probe_channels: F,
    ) -> Option<(D, String)>
    where
        I: IntoIterator<Item = (D, String)>,
        F: FnMut(&D, &str) -> Result<u16, E>,
        E: std::fmt::Display,
    {
        for (device, name) in candidates {
            if !is_dualsense(&name) {
                continue;
            }
            match probe_channels(&device, &name) {
                Ok(4) => return Some((device, name)),
                Ok(channels) => {
                    tracing::debug!(
                        name,
                        channels,
                        "haptics: skipping non-4-channel controller endpoint"
                    );
                }
                Err(error) => {
                    tracing::debug!(name, %error, "haptics: skipping unavailable controller endpoint");
                }
            }
        }
        None
    }

    /// The controller's endpoint: a render endpoint by its name, with 4 channels.
    unsafe fn find() -> windows::core::Result<Option<(IMMDevice, String)>> {
        // SAFETY: COM calls with parameters built here; the property and the
        // mix format are read, then freed.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let count = list.GetCount()?;
            let mut candidates = Vec::with_capacity(count as usize);
            for i in 0..count {
                let Ok(device) = list.Item(i) else {
                    continue;
                };
                let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
                    continue;
                };
                let Ok(mut value) = store.GetValue(&FRIENDLY_NAME) else {
                    continue;
                };
                let inner = &value.Anonymous.Anonymous;
                let name = if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                    inner.Anonymous.pwszVal.to_string().unwrap_or_default()
                } else {
                    String::new()
                };
                let _ = PropVariantClear(&mut value);
                candidates.push((device, name));
            }
            Ok(select_endpoint(candidates, |device, _| {
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = client.GetMixFormat()?;
                if format.is_null() {
                    return Ok(0);
                }
                let channels = (*format).nChannels;
                CoTaskMemFree(Some(format as *const _));
                Ok::<u16, windows::core::Error>(channels)
            }))
        }
    }

    unsafe fn play(device: &IMMDevice, name: &str) -> windows::core::Result<()> {
        // SAFETY: COM calls with parameters built here; the render buffer is
        // written only between `GetBuffer` and `ReleaseBuffer`.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            if format.is_null() {
                tracing::warn!(
                    name,
                    "haptics: controller returned null mix format; retrying"
                );
                return Ok(());
            }
            let f = *format;
            let float = f.wFormatTag == FLOAT_TAG
                || (f.wFormatTag == EXTENSIBLE_TAG && f.cbSize >= 22 && {
                    // WAVEFORMATEXTENSIBLE: SubFormat after the 18-byte header and 6 more bytes.
                    let sub = (format as *const u8)
                        .add(24)
                        .cast::<GUID>()
                        .read_unaligned();
                    sub == FLOAT_SUBTYPE
                });
            let channels = usize::from(f.nChannels);
            let rate = f.nSamplesPerSec;
            let bits = f.wBitsPerSample;
            let result =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            result?;
            if !(float && bits == 32 || !float && bits == 16) {
                tracing::warn!(
                    bits,
                    float,
                    "haptics: the controller's mix format is not 32-bit float or 16-bit; not played"
                );
                return Ok(());
            }
            if rate != RATE {
                tracing::warn!(
                    rate,
                    "haptics: the controller's rate is not 48 kHz; haptics will play off pitch"
                );
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            /// Route 6 goes back to the TV when playback ends, however it ends.
            struct Playing;
            impl Drop for Playing {
                fn drop(&mut self) {
                    PLAYING.store(false, Ordering::Release);
                    super::refresh_route_six();
                }
            }
            PLAYING.store(true, Ordering::Release);
            super::refresh_route_six();
            let _playing = Playing;
            tracing::info!(
                name,
                channels,
                rate,
                bits,
                buffer = size,
                speaker = SPEAKER.load(Ordering::Relaxed),
                "haptics: playing on the controller: PadHaptics on channels 3 and 4, the Pad group (speaker) on 1 and 2"
            );
            let target = TARGET_FRAMES.min(size);
            let mut frames = vec![[0f32; 2]; size as usize];
            let mut spoken = vec![[0f32; 2]; size as usize];
            let mut mixed = vec![0f32; size as usize * channels];
            let mut logged = Instant::now();
            let (mut played, mut starved) = (0u64, 0u64);
            // Event edges for LARP_HAPTICS_LOG: the submix split into events,
            // so the log says which in-game moments drive the pad speaker.
            let level_db = std::env::var("LARP_HAPTICS_LEVEL_DB")
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .unwrap_or(-60.0);
            let level_thresh = 10f32.powf(level_db / 20.0);
            let mut edge_logged = Instant::now();
            let mut win_peak = 0f32;
            let mut event = false;
            let mut event_since = Instant::now();
            let mut quiet = 0u32;
            while !STOPPING.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(3));
                // Live toggles (F10) change who gets route 6.
                super::refresh_route_six();
                if STOPPING.load(Ordering::Acquire) {
                    break;
                }
                let padding = client.GetCurrentPadding()?;
                if padding >= target {
                    continue;
                }
                let want = (target - padding) as usize;
                let reset =
                    LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5);
                // Each ring on its own: a group the title skips (nothing to
                // play) leaves its ring empty, and its channels play silence.
                let take = |ring: &mut Option<super::Ring>, out: &mut [[f32; 2]]| {
                    let ring = ring.as_mut()?;
                    ring.trim(BACKLOG);
                    let got = ring.pop_into(out);
                    let stats = (ring.frames, ring.dropped, ring.peak);
                    if reset {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                    Some((got, stats))
                };
                let Some((got_haptics, stats)) = take(&mut lock(), &mut frames[..want]) else {
                    return Ok(());
                };
                let (got_speaker, speaker_stats) =
                    take(&mut lock_speaker(), &mut spoken[..want]).unwrap_or((0, (0, 0, 0.0)));
                let got = got_haptics.max(got_speaker);
                if LOG.load(Ordering::Relaxed) {
                    if got_speaker > 0 {
                        let mut peak = 0f32;
                        for &[l, r] in &spoken[..got_speaker] {
                            peak = peak.max(l.abs()).max(r.abs());
                        }
                        win_peak = win_peak.max(peak);
                    }
                    if edge_logged.elapsed() >= Duration::from_millis(500) {
                        let secs = edge_logged.elapsed().as_secs_f32();
                        let peak = std::mem::replace(&mut win_peak, 0f32);
                        edge_logged = Instant::now();
                        if peak >= level_thresh {
                            let peak_db = 20.0 * peak.log10();
                            if !event {
                                event = true;
                                event_since = Instant::now();
                                tracing::info!(peak_db, "haptics: pad speaker sound started");
                            }
                            quiet = 0;
                            tracing::info!(peak_db, window_s = secs, "haptics: pad speaker level");
                        } else if event {
                            quiet += 1;
                            if quiet >= 2 {
                                tracing::info!(
                                    duration_s = event_since.elapsed().as_secs_f32(),
                                    "haptics: pad speaker sound ended"
                                );
                                event = false;
                                quiet = 0;
                            }
                        }
                    }
                }
                // Nothing to play: let the endpoint run dry (it plays silence)
                // rather than add latency ahead of the next haptic sound.
                if got > 0 {
                    let data = render.GetBuffer(got as u32)?;
                    let gain = f32::from_bits(GAIN.load(Ordering::Relaxed));
                    let speaker = if SPEAKER.load(Ordering::Relaxed) {
                        f32::from_bits(SPK_GAIN.load(Ordering::Relaxed))
                    } else {
                        0.0
                    };
                    let out = &mut mixed[..got * channels];
                    interleave(
                        &frames[..got_haptics],
                        &spoken[..got_speaker],
                        gain,
                        speaker,
                        channels,
                        out,
                    );
                    if float {
                        std::ptr::copy_nonoverlapping(out.as_ptr(), data.cast::<f32>(), out.len());
                    } else {
                        let data = std::slice::from_raw_parts_mut(data.cast::<i16>(), out.len());
                        for (d, &s) in data.iter_mut().zip(out.iter()) {
                            *d = (s * 32767.0) as i16;
                        }
                    }
                    render.ReleaseBuffer(got as u32, 0)?;
                    played += got as u64;
                } else if padding == 0 {
                    starved += 1;
                }
                if LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5) {
                    let secs = logged.elapsed().as_secs_f32();
                    tracing::info!(
                        mixer_frames_per_s = stats.0 as f32 / secs,
                        dropped = stats.1,
                        peak_db = 20.0 * stats.2.max(1e-9).log10(),
                        speaker_frames_per_s = speaker_stats.0 as f32 / secs,
                        speaker_peak_db = 20.0 * speaker_stats.2.max(1e-9).log10(),
                        route6_lookups = ROUTED.swap(0, Ordering::Relaxed),
                        played_per_s = played as f32 / secs,
                        starved,
                        "haptics: levels"
                    );
                    logged = Instant::now();
                    played = 0;
                    starved = 0;
                }
            }
            let _ = client.Stop();
            Ok(())
        }
    }
}

/// Hooks the mixer when `LARP_DS_HAPTICS` is on (default on when a PlayStation
/// controller is detected; `0` disables), once, in the main image.
#[cfg(windows)]
pub(super) fn install() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    // SAFETY: called while the HLE modules are set up, before the title runs.
    unsafe { apply_asked(base, crate::runtime::image_size(base)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_keep_each_sides_loudest_sample_until_taken() {
        let peaks = Peaks::new();
        assert_eq!(peaks.take(), [0.0, 0.0], "nothing played");
        peaks.note(&[0.1, -0.4, 0.2], &[0.05, 0.0, -0.01]);
        peaks.note(&[0.3, f32::NAN, 0.0], &[f32::INFINITY, -0.2, 0.1]);
        assert_eq!(peaks.take(), [0.4, 0.2], "the louder frame's, sign and non-numbers aside");
        assert_eq!(peaks.take(), [0.0, 0.0], "taken: silence until the next frame");
        peaks.note(&[0.0; 4], &[0.7; 4]);
        assert_eq!(peaks.take(), [0.0, 0.7], "one side alone stays on its side");
        assert_eq!(peaks.frames.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn ring_keeps_order_and_drops_oldest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
        r.push(&[4.0, 5.0], &[-4.0, -5.0]);
        assert_eq!(r.dropped, 1);
        assert_eq!(r.frames, 2);
        assert_eq!(r.peak, 5.0);
        let mut out = [[0.0; 2]; 8];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(
            out[..4],
            [[2.0, -2.0], [3.0, -3.0], [4.0, -4.0], [5.0, -5.0]]
        );
        assert_eq!(r.pop_into(&mut out), 0);
        r.push(&[1.0, 2.0, 3.0], &[0.0; 3]);
        r.trim(1);
        assert_eq!(r.pop_into(&mut out), 1);
        assert_eq!(out[0], [3.0, 0.0]);
    }

    #[test]
    fn interleaves_on_channels_3_and_4() {
        let mut out = [9.0f32; 8];
        interleave(&[[0.1, -0.2], [0.5, 0.9]], &[], 2.0, 1.0, 4, &mut out);
        assert_eq!(out, [0.0, 0.0, 0.2, -0.4, 0.0, 0.0, 1.0, 1.0]);
        // Fewer than 4 channels: nothing is played.
        let mut out = [9.0f32; 4];
        interleave(
            &[[0.1, 0.2], [0.3, 0.4]],
            &[[0.1, 0.2]],
            1.0,
            1.0,
            2,
            &mut out,
        );
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn speaker_plays_its_own_group_on_channels_1_and_2() {
        // The speaker's frames, not the haptics', go to channels 1 and 2.
        let mut out = [9.0f32; 8];
        interleave(
            &[[0.1, -0.2], [0.5, 0.9]],
            &[[0.25, 0.25]],
            1.0,
            2.0,
            4,
            &mut out,
        );
        assert_eq!(out, [0.5, 0.5, 0.1, -0.2, 0.0, 0.0, 0.5, 0.9]);
        // Speaker only: the actuators stay still.
        let mut out = [9.0f32; 8];
        interleave(&[], &[[0.3, 0.3], [-0.6, -0.6]], 8.0, 1.0, 4, &mut out);
        assert_eq!(out, [0.3, 0.3, 0.0, 0.0, -0.6, -0.6, 0.0, 0.0]);
        // A zero speaker gain keeps the speaker silent.
        let mut out = [9.0f32; 4];
        interleave(&[], &[[0.3, 0.3]], 1.0, 0.0, 4, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn the_route_stub_marks_a_phone_sound_and_loads_the_route() {
        let at = 0x7ff0_0000_0020;
        let stub = rewrite_stub(at, at + 36, at + 32, 0x14de_67b8).expect("in reach");
        // mov dword [rip+26], 1: the mark, 36 bytes on from the stub's start.
        assert_eq!(stub[..2], [0xc7, 0x05]);
        assert_eq!(i32::from_le_bytes(stub[2..6].try_into().unwrap()), 26);
        assert_eq!(u32::from_le_bytes(stub[6..10].try_into().unwrap()), 1);
        // mov edi, [rip+16]: the route, 32 bytes on.
        assert_eq!(stub[10..12], [0x8b, 0x3d]);
        assert_eq!(i32::from_le_bytes(stub[12..16].try_into().unwrap()), 16);
        // jmp [rip+0]; dq next.
        assert_eq!(stub[16..22], [0xff, 0x25, 0, 0, 0, 0]);
        assert_eq!(u64::from_le_bytes(stub[22..].try_into().unwrap()), 0x14de_67b8);
        // It ends before the route's u32 (page + 64, the stub at page + 32).
        assert!(32 + stub.len() <= 64);
        assert_eq!(rewrite_stub(at, at + (1 << 33), at + 32, 0), None, "out of reach");
    }

    #[test]
    fn the_echo_hands_the_pad_frames_on_oldest_first_and_drops_the_oldest_when_full() {
        let mut echo = Echo::new();
        assert_eq!(echo.pop(), None);
        let frame = |n: f32| ([n; FRAME], [-n; FRAME]);
        for n in 1..=5 {
            let (left, right) = frame(n as f32);
            echo.push(&left, &right);
        }
        let first = echo.pop().expect("four kept");
        let ends = (first[0], first[FRAME - 1], first[FRAME], first[2 * FRAME - 1]);
        assert_eq!(ends, (2.0, 2.0, -2.0, -2.0), "the first dropped; left, then right");
        for n in 3..=5 {
            assert_eq!(echo.pop().map(|f| f[0]), Some(n as f32));
        }
        assert_eq!(echo.pop(), None);
        let (left, right) = frame(7.0);
        echo.push(&left, &right);
        echo.clear();
        assert_eq!(echo.pop(), None, "cleared");
    }

    #[test]
    fn the_controllers_sounds_heard_at_once_are_mixed_not_queued() {
        let mut mix = PhoneMix::new();
        mix.add(FROM_PAD, &[1.0; 4]);
        mix.add(FROM_SCANNER[0], &[0.5; 6]);
        mix.add(FROM_PAD, &[1.0; 4]);
        let mut out = Vec::new();
        mix.take(&mut out);
        assert_eq!(out, [1.5, 1.5, 1.5, 1.5, 1.5, 1.5, 1.0, 1.0], "side by side, not queued");
        // After a take every source starts at the front again.
        mix.add(FROM_LARP, &[0.25; 2]);
        mix.add(FROM_SCANNER[1], &[0.25; 3]);
        out.clear();
        mix.take(&mut out);
        assert_eq!(out, [0.5, 0.5, 0.25]);
        // At most half a second: the oldest goes, and each source's place with it.
        mix.add(FROM_PAD, &vec![0.1; PHONE_AUDIO_MAX + 10]);
        mix.add(FROM_SCANNER[0], &[1.0; 4]);
        out.clear();
        mix.take(&mut out);
        assert_eq!(out.len(), PHONE_AUDIO_MAX);
        assert_eq!(out[..4], [1.1; 4], "the scanner's place moved back with the cut");
        mix.add(FROM_PAD, &[1.0; 4]);
        mix.clear();
        out.clear();
        mix.take(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn the_radio_is_found_in_the_mix_at_its_lag_and_level() {
        let mut heard = RadioHeard::new();
        // A noise-like radio; the mix has it a frame later at a quarter
        // (-12 dB) on two channels' worth (left 0.2, right 0.15: 0.25 in
        // all), over an unrelated sound as loud as the radio itself.
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        };
        let mut previous = [0.0f32; FRAME];
        for _ in 0..HEARD_SECOND {
            let radio: Vec<f32> = (0..FRAME).map(|_| noise()).collect();
            let other: Vec<f32> = (0..FRAME).map(|_| noise()).collect();
            // The two scanner groups' frames add up.
            heard.note(&radio.iter().map(|s| 0.5 * s).collect::<Vec<_>>());
            heard.note(&radio.iter().map(|s| 0.5 * s).collect::<Vec<_>>());
            let left: Vec<f32> = (0..FRAME).map(|i| 0.2 * previous[i] + other[i]).collect();
            let right: Vec<f32> = (0..FRAME).map(|i| 0.15 * previous[i] - other[i]).collect();
            heard.step(&[&left, &right]);
            previous.copy_from_slice(&radio);
        }
        let seconds = std::mem::take(&mut heard.seconds);
        assert_eq!(seconds.len(), 1);
        let (db, lag, unrelated) = seconds[0];
        assert_eq!(lag, 1, "a frame later");
        assert!((db - 20.0 * 0.25f32.log10()).abs() < 1.0, "about -12 dB: {db}");
        assert!(unrelated < db - 6.0, "chance alone well under it: {unrelated}");
        // No radio: once its last frames are out of reach, no second kept.
        for _ in 0..HEARD_SECOND {
            heard.step(&[&[0.5; FRAME]]);
        }
        heard.seconds.clear();
        for _ in 0..HEARD_SECOND {
            heard.step(&[&[0.5; FRAME]]);
        }
        assert!(heard.seconds.is_empty());
    }

    #[test]
    fn the_scanner_indices_are_where_the_titles_stores_put_them() {
        for (index, store, bytes) in SCANNERS {
            assert_eq!(bytes[..3], [0x66, 0x89, 0x05], "mov [rip+disp32], ax");
            let disp = i32::from_le_bytes(bytes[3..].try_into().unwrap());
            assert_eq!((store as i64 + 7 + i64::from(disp)) as usize, index);
        }
        // Beside PadHaptics's, as the audio engine object keeps them.
        assert!(SCANNERS.iter().all(|&(index, ..)| PAD_HAPTICS_ID - index < 0x20));
    }

    #[test]
    fn the_police_radio_plays_only_while_the_controller_plays_and_the_stores_are_known() {
        SCANNERS_KNOWN.store(false, Ordering::Release);
        STEAM_PHONE.store(true, Ordering::Release);
        assert!(!police_radio(true, 1.0));
        assert!(!RADIO.load(Ordering::Acquire), "unknown stores");
        SCANNERS_KNOWN.store(true, Ordering::Release);
        assert!(police_radio(true, 3.0));
        assert!(RADIO.load(Ordering::Acquire));
        assert_eq!(f32::from_bits(RADIO_GAIN.load(Ordering::Relaxed)), 2.0, "at most twice");
        assert!(police_radio(false, 1.0) && !RADIO.load(Ordering::Acquire));
        STEAM_PHONE.store(false, Ordering::Release);
        police_radio(true, 1.0);
        assert!(!RADIO.load(Ordering::Acquire), "the controller plays nothing");
        SCANNERS_KNOWN.store(false, Ordering::Release);
    }

    #[test]
    fn route_table_entries_are_the_build_s() {
        // Route 6's entry is the fifth (the table starts at route 2), route
        // 7's the sixth; the register list holds 18 groups.
        assert_eq!(ROUTE_TABLE + (ROUTE_SPEAKER - ROUTE_FIRST) * 4, 0x674_f480);
        assert_eq!(ROUTE_TABLE + (ROUTE_HAPTICS - ROUTE_FIRST) * 4, 0x674_f484);
        assert_eq!(REGISTERED_MAX, 18);
        // The tail call's rel32 lands on register_group.
        let rel = i32::from_le_bytes(PAD_HAPTICS_TAIL_BYTES[1..].try_into().unwrap());
        assert_eq!(
            (PAD_HAPTICS_TAIL as i64 + 5 + i64::from(rel)) as usize,
            REGISTER_GROUP
        );
        // The rewrite's jump (after `mov edi, 2`) goes on to the lookup.
        let rel = i32::from_le_bytes(ROUTE_REWRITE_BYTES[6..].try_into().unwrap());
        assert_eq!(
            (ROUTE_REWRITE as i64 + 10 + i64::from(rel)) as usize,
            ROUTE_REWRITE_NEXT
        );
        // The route 6 branch is a `je` (rel32) to its own block, 0x144de6fbc.
        let rel = i32::from_le_bytes(ROUTE6_BRANCH_BYTES[2..].try_into().unwrap());
        assert_eq!(
            (ROUTE6_BRANCH as i64 + 6 + i64::from(rel)) as usize,
            0x4de_6fbc
        );
        assert_eq!(NOP6.len(), ROUTE6_BRANCH_BYTES.len());
    }

    #[test]
    fn route_six_stays_on_the_tv_unless_the_speaker_plays() {
        PAD_GROUP.store(0, Ordering::Release);
        PLAYING.store(true, Ordering::Release);
        ACTIVE.store(true, Ordering::Release);
        assert_eq!(speaker_route(0, 6, 0), 0, "no Pad group yet");
        PAD_GROUP.store(0x1000, Ordering::Release);
        PAD_ID.store(23, Ordering::Relaxed);
        assert_eq!(speaker_route(0, 6, 0), 23);
        assert_eq!(route_six(), 6, "the voice path keeps route 6");
        PLAYING.store(false, Ordering::Release);
        assert_eq!(speaker_route(0, 6, 0), 0, "no endpoint playing");
        assert_eq!(route_six(), 2, "the Xbox build's own rewrite");
        PLAYING.store(true, Ordering::Release);
        SPEAKER.store(false, Ordering::Relaxed);
        assert_eq!(speaker_route(0, 6, 0), 0, "LARP_DS_SPEAKER=0");
        SPEAKER.store(true, Ordering::Relaxed);
        ACTIVE.store(false, Ordering::Release);
        assert_eq!(speaker_route(0, 6, 0), 0, "haptics off");
        PAD_GROUP.store(0, Ordering::Release);
        PLAYING.store(false, Ordering::Release);
    }

    #[cfg(windows)]
    #[test]
    fn endpoint_names() {
        assert!(player::is_dualsense(
            "Speakers (DualSense Wireless Controller)"
        ));
        assert!(player::is_dualsense("Speakers (Wireless Controller)"));
        assert!(!player::is_dualsense("Speakers (Realtek(R) Audio)"));
    }

    #[cfg(windows)]
    #[test]
    fn endpoint_selection_skips_failing_and_stereo_endpoints_to_reach_usb_4ch() {
        let candidates = vec![
            (0u32, "Speakers (Realtek(R) Audio)".to_owned()),
            (1u32, "Speakers (Wireless Controller)".to_owned()),
            (2u32, "Headset (Wireless Controller)".to_owned()),
            (3u32, "Speakers (DualSense Wireless Controller)".to_owned()),
        ];
        let picked = player::select_endpoint(candidates, |&id, _| match id {
            1 => Err("AUDCLNT_E_DEVICE_INVALIDATED"),
            2 => Ok(2),
            3 => Ok(4),
            other => panic!("non-DualSense endpoint {other} should not be probed"),
        });
        assert_eq!(
            picked,
            Some((3u32, "Speakers (DualSense Wireless Controller)".to_owned()))
        );

        // When every matching candidate fails or is non-4-channel, returns None cleanly.
        let none = player::select_endpoint(
            vec![
                (10u32, "Speakers (Wireless Controller)".to_owned()),
                (11u32, "Headset (DualSense Wireless Controller)".to_owned()),
            ],
            |&id, _| if id == 10 { Err("unavailable") } else { Ok(2) },
        );
        assert_eq!(none, None);
    }

    #[cfg(windows)]
    #[test]
    fn wake_player_interrupts_reconnect_wait_promptly() {
        use std::time::{Duration, Instant};

        let seq = wake_seq();
        let waker = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            wake_player();
        });
        let started = Instant::now();
        wait_for_retry(seq, Duration::from_secs(3));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "retry wait should wake promptly on USB reconnect or shutdown"
        );
        waker.join().unwrap();
    }

    #[test]
    fn haptics_env_parser_trims_whitespace() {
        assert_eq!(parse_haptics_setting(None), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("   ")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("0")), HapticsSetting::Off);
        // Windows cmd `set LARP_DS_HAPTICS=0 && ...` leaves a trailing space.
        assert_eq!(parse_haptics_setting(Some("0 ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some(" off ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("FALSE")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("1")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some("1 ")), HapticsSetting::ForceOn);
        assert_eq!(
            parse_haptics_setting(Some(" true ")),
            HapticsSetting::ForceOn
        );
    }

    #[test]
    fn live_gain_updates_linear_scale_and_clamps() {
        set_gain_db(0.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - 1.0).abs() < 1e-5);
        set_gain_db(6.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - 1.995_262).abs() < 1e-4);
        set_gain_db(100.0);
        let max_scale = 10f32.powf(24.0 / 20.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - max_scale).abs() < 1e-4);
        set_gain_db(-100.0);
        let min_scale = 10f32.powf(-24.0 / 20.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - min_scale).abs() < 1e-5);
        set_gain_db(f32::NAN);
        set_gain_db(f32::INFINITY);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - min_scale).abs() < 1e-5);
    }
}
