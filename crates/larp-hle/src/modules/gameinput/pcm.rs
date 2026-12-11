//! A Steam Controller (2026) playing the phone's sounds as sound. Its
//! haptics take a stream of samples (the controller's PCM reports), so the
//! phone's own sound (the ring's tune, voices, the apps' clicks) plays on
//! the controller as it is, instead of as tones guessed from it (`tones`;
//! test D12: the ring's tune came closer, but with "wrong tones coming in").
//!
//! The reports, as SteamHapticsPlayer with its TritonLib (Pixel1011,
//! Apache-2.0) and steam-controller-live-haptics (FamBoy32-dev, MIT) found
//! and use them; this is larp's own code, written from what they describe:
//! - `0x86`, PCM mode: an operation (1 off, 2 on), an actuator group (both
//!   projects use groups 2 and 5) and a format (0: 16-bit at 8 kHz; 8:
//!   8-bit µ-law at 8 kHz; 9: µ-law at 4 kHz). Each group off, 10 ms, then
//!   on, before the first samples.
//! - `0x88`, samples for both sides: how many bytes each side has (31 µ-law
//!   samples, or 15 16-bit ones in 30 bytes), the left side's, then the
//!   right's (at byte 33); one report a packet's time (31 samples at 8 kHz:
//!   3.875 ms, 258 a second).
//!
//! Over the Puck the controller takes µ-law only (16-bit is too much for
//! its radio, both projects say); wired, 16-bit; over Bluetooth µ-law at
//! 4 kHz (`steam_phone_rate` picks 8 or 4 kHz for those two). Only the
//! Puck has been tried with larp.
//!
//! Over the Puck the controller took a report every 4.0 ms at most (test
//! D13: 250 a second, 7750 samples a second), and a write waited until it
//! did. Sent every 3.875 ms, the stream fell behind, piled the sound up and
//! cut it back every 4.7 s of sound, with a splice and a short report each
//! time (the "very little crackling / popping" heard). So the stream goes
//! at the controller's pace: it measures the time a report takes and takes
//! the sound that much faster (resampled: the pitch is kept if the
//! controller plays the samples as they come, and test D14 heard it in
//! tune with the headphones), and a little faster or slower to keep about
//! 30 ms in hand. Only a long hold (150 ms in hand) is still cut, with a
//! fade. What crackle D14 still heard, while calling, was the phone's
//! ticks: most of their sound lies between 4 and 8 kHz, which the stream
//! folds back below 4 kHz; the low-pass now cuts it far more.
//!
//! [`Shaper`] turns the `Pad` group's samples (48 kHz, one channel) into
//! the stream's: a high-pass (the controller is to sound like a speaker,
//! not rumble), an anti-alias low-pass, every sixth sample (or one between
//! two, at the pace's rate), a fixed gain (the phone's sounds are quiet,
//! about -20 to -45 dBFS) and a peak limiter. [`Streamer`] keeps a little
//! of it in hand and hands out the reports at the packet rate or the
//! controller's pace, from the first sound on, until 0.3 s of quiet.
//! `PhoneStream` runs that on a thread of its own, which writes the
//! reports to the controller's HID device (`tones::TonePort`).

use std::collections::VecDeque;

use super::steamcontroller::PhoneRate;

/// The reports' ids, length and the actuator groups the samples go to.
const PCM_MODE: u8 = 0x86;
const PCM_SAMPLES: u8 = 0x88;
pub(super) const REPORT_BYTES: usize = 64;
const GROUPS: [u8; 2] = [2, 5];
/// Where the right side's samples begin in a samples report.
const RIGHT_AT: usize = 33;

/// The stream's format, as the controller's connection takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    /// 8-bit µ-law at 8 kHz: the Puck.
    Ulaw8k,
    /// 8-bit µ-law at 4 kHz: Bluetooth.
    Ulaw4k,
    /// 16-bit at 8 kHz: a cable.
    Linear8k,
}

impl Format {
    /// The format for the controller with this USB product id (`0x1302`
    /// wired, `0x1303` Bluetooth, the Puck `0x1304`).
    pub(super) fn for_product(product: u16) -> Self {
        match product {
            0x1302 => Self::Linear8k,
            0x1303 => Self::Ulaw4k,
            _ => Self::Ulaw8k,
        }
    }

    /// This format at the rate `steam_phone_rate` asks for: µ-law (the
    /// Puck, Bluetooth) at 8 or 4 kHz; a cable stays 16-bit.
    pub(super) fn at(self, rate: PhoneRate) -> Self {
        match (self, rate) {
            (Self::Linear8k, _) | (_, PhoneRate::Auto) => self,
            (_, PhoneRate::Full) => Self::Ulaw8k,
            (_, PhoneRate::Half) => Self::Ulaw4k,
        }
    }

    /// The PCM mode report's number for it.
    fn param(self) -> u8 {
        match self {
            Self::Linear8k => 0,
            Self::Ulaw8k => 8,
            Self::Ulaw4k => 9,
        }
    }

    pub(super) fn rate(self) -> u32 {
        match self {
            Self::Ulaw4k => 4000,
            Self::Ulaw8k | Self::Linear8k => 8000,
        }
    }

    /// Samples a side in one report.
    fn samples(self) -> usize {
        match self {
            Self::Linear8k => 15,
            Self::Ulaw8k | Self::Ulaw4k => 31,
        }
    }

    /// A report's time (s).
    fn period(self) -> f64 {
        self.samples() as f64 / f64::from(self.rate())
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Ulaw8k => "8-bit µ-law at 8 kHz",
            Self::Ulaw4k => "8-bit µ-law at 4 kHz",
            Self::Linear8k => "16-bit at 8 kHz",
        }
    }
}

/// The PCM mode report: `group` on in `format`, or off.
fn mode_report(on: bool, group: u8, format: Format) -> [u8; 4] {
    if on { [PCM_MODE, 2, group, format.param()] } else { [PCM_MODE, 1, group, 0] }
}

/// A sample as G.711 µ-law: sign, a 3-bit exponent and a 4-bit mantissa of
/// the magnitude plus 132, all inverted (silence is `0xff`).
fn ulaw(sample: i16) -> u8 {
    const BIAS: i32 = 0x84;
    const CLIP: i32 = 32635;
    let sign = if sample < 0 { 0x80 } else { 0 };
    let magnitude = i32::from(sample).abs().min(CLIP) + BIAS;
    // The highest bit set, of bits 7 to 14 (the bias sets bit 7 at least).
    let exponent = (31 - (magnitude as u32).leading_zeros()).saturating_sub(7).min(7);
    let mantissa = ((magnitude >> (exponent + 3)) & 0x0f) as u8;
    !(sign | (exponent as u8) << 4 | mantissa)
}

/// A samples report: `samples` (a report's worth, see [`Format::samples`];
/// missing ones are silence) on both sides.
fn samples_report(format: Format, samples: &[i16]) -> [u8; REPORT_BYTES] {
    let mut report = [0u8; REPORT_BYTES];
    report[0] = PCM_SAMPLES;
    let count = format.samples();
    match format {
        Format::Linear8k => {
            report[1] = (2 * count) as u8;
            for at in 0..count {
                let bytes = samples.get(at).copied().unwrap_or(0).to_le_bytes();
                report[2 + 2 * at..4 + 2 * at].copy_from_slice(&bytes);
                report[RIGHT_AT + 2 * at..RIGHT_AT + 2 + 2 * at].copy_from_slice(&bytes);
            }
        }
        Format::Ulaw8k | Format::Ulaw4k => {
            report[1] = count as u8;
            for at in 0..count {
                let byte = ulaw(samples.get(at).copied().unwrap_or(0));
                report[2 + at] = byte;
                report[RIGHT_AT + at] = byte;
            }
        }
    }
    report
}

/// A second-order filter (the Audio EQ Cookbook's), run in f64.
#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], x: [0.0; 2], y: [0.0; 2] }
    }

    fn low_pass(hz: f64, rate: f64, q: f64) -> Self {
        let (sin, cos) = (std::f64::consts::TAU * hz / rate).sin_cos();
        let alpha = sin / (2.0 * q);
        Self::new(
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    fn high_pass(hz: f64, rate: f64, q: f64) -> Self {
        let (sin, cos) = (std::f64::consts::TAU * hz / rate).sin_cos();
        let alpha = sin / (2.0 * q);
        Self::new(
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
        )
    }

    fn run(&mut self, x: f64) -> f64 {
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        let y = b0 * x + b1 * self.x[0] + b2 * self.x[1] - a1 * self.y[0] - a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Below this the phone's sounds are cut (Hz): test D9 felt 180 Hz more
/// than heard it, and the grips already carry the rumble.
const HIGH_PASS_HZ: f64 = 150.0;
/// The low-pass, as a share of the stream's rate (2.88 kHz at 8 kHz), as
/// the four sections of an eighth-order Butterworth. What the stream would
/// fold back below 4 kHz is down 23 dB at 4 kHz, 31 dB at 4.5 kHz (back as
/// 3.3 to 3.5 kHz) and 51 dB at 6 kHz. The sixth-order one at 3.3 kHz
/// before it let 4.5 kHz through at -16 dB: the crackle of the phone's
/// ticks while calling (test D14).
const LOW_PASS_SHARE: f64 = 0.36;
const BUTTERWORTH_Q: [f64; 4] = [0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4];
/// The gain the phone's sounds get (dB), before `steam_phone_volume`: a
/// sound at -19 dBFS comes to full scale; the limiter keeps the louder
/// ones there. 24 dB was "a very little too loud" (test D13), 22 dB still
/// "a little too loud" (test D14).
const BASE_GAIN_DB: f32 = 19.0;
/// The limiter: the loudest the stream peaks at (of full scale), and how
/// fast it lets go (its envelope falls to a tenth in about 80 ms).
const CEILING: f32 = 0.9;
const RELEASE_S: f32 = 0.035;
/// The most the sound is taken faster or slower than its rate.
const RATIO_RANGE: (f64, f64) = (0.9, 1.15);

/// The `Pad` group's samples as the stream's: filtered, every n-th sample,
/// with gain and a limiter, as 16-bit samples.
pub(super) struct Shaper {
    /// Samples in a sample out at the stream's rate; times `ratio`, which
    /// [`Streamer`] sets above 1 to take the sound faster (the controller
    /// takes the reports slower than their rate).
    step: f64,
    pub(super) ratio: f64,
    /// Samples in until the next sample out, and the last one filtered (a
    /// sample out between two in is drawn between them).
    until: f64,
    previous: f64,
    high: Biquad,
    low: [Biquad; 4],
    gain: f32,
    envelope: f32,
    release: f32,
    /// For `play.log`: the loudest sample out (of full scale), how many
    /// the limiter turned down, and how many went out.
    pub(super) loudest: f32,
    pub(super) limited: u64,
    pub(super) out: u64,
}

impl Shaper {
    /// From `rate_in` to `format`'s rate, at `volume` (times the level, 0
    /// to 2: 2 is 6 dB louder).
    pub(super) fn new(rate_in: u32, format: Format, volume: f32) -> Self {
        let rate = f64::from(rate_in);
        let low = LOW_PASS_SHARE * f64::from(format.rate());
        let gain = 10f32.powf(BASE_GAIN_DB / 20.0) * volume.clamp(0.0, 2.0);
        let out_rate = format.rate() as f32;
        Self {
            step: (rate / f64::from(format.rate())).max(1.0),
            ratio: 1.0,
            until: (rate / f64::from(format.rate())).max(1.0),
            previous: 0.0,
            high: Biquad::high_pass(HIGH_PASS_HZ, rate, std::f64::consts::FRAC_1_SQRT_2),
            low: BUTTERWORTH_Q.map(|q| Biquad::low_pass(low, rate, q)),
            gain,
            envelope: 0.0,
            release: (-1.0 / (RELEASE_S * out_rate)).exp(),
            loudest: 0.0,
            limited: 0,
            out: 0,
        }
    }

    /// Takes `samples` at the rate in, and puts the stream's samples they
    /// give on `out`.
    pub(super) fn push(&mut self, samples: &[f32], out: &mut VecDeque<i16>) {
        for &sample in samples {
            let sample = if sample.is_finite() { f64::from(sample) } else { 0.0 };
            let filtered =
                self.low.iter_mut().fold(self.high.run(sample), |x, section| section.run(x));
            let previous = std::mem::replace(&mut self.previous, filtered);
            self.until -= 1.0;
            if self.until > 0.0 {
                continue;
            }
            // Due `until` (-1 to 0) samples from this one: between it and
            // the one before.
            let value = filtered + (filtered - previous) * self.until;
            self.until += (self.step * self.ratio.clamp(RATIO_RANGE.0, RATIO_RANGE.1)).max(1.0);
            let value = value as f32 * self.gain;
            self.envelope = value.abs().max(self.envelope * self.release);
            let value = if self.envelope > CEILING {
                self.limited += 1;
                value * CEILING / self.envelope
            } else {
                value
            };
            let value = value.clamp(-1.0, 1.0);
            self.loudest = self.loudest.max(value.abs());
            self.out += 1;
            out.push_back((value * 32767.0).round() as i16);
        }
    }
}

/// What the stream keeps in hand (s): before it begins; what its pace
/// aims at; the most, past which it is cut back to [`KEEP_S`] (after the
/// thread or the controller held it up for long).
const LEAD_S: f64 = 0.024;
const AIM_S: f64 = 0.03;
const MOST_S: f64 = 0.15;
const KEEP_S: f64 = 0.04;
/// A cut fades from the sound it leaves into the sound it goes on with
/// over this (s), so it makes no click.
const SPLICE_S: f64 = 0.004;
/// Reports' time late past which the stream goes on from now: the
/// controller (or the thread) held it up. The reports missed are not sent
/// in a rush, which the controller would only hold up too.
const LATE_REPORTS: f64 = 2.0;
/// How far the measured pace and the level in hand move toward each new
/// reading, a report (about 1 s and 0.25 s at 8 kHz).
const PACE_FOLLOW: f64 = 1.0 / 256.0;
const LEVEL_FOLLOW: f64 = 1.0 / 64.0;
/// How much faster the sound is taken for the pace: the controller's time
/// a report over the reports' own, within these bounds.
const PACE_RANGE: (f64, f64) = (1.0, 1.1);
/// And for the level in hand: 2 % faster at twice [`AIM_S`], within these
/// bounds (slower only a little: a stream begins below the aim).
const LEVEL_GAIN: f64 = 0.02;
const LEVEL_RANGE: (f64, f64) = (0.995, 1.03);
/// Samples below this are quiet (-50 dBFS, after the gain); the stream
/// ends after [`QUIET_END_S`] of them and begins again at the next sound.
const QUIET: u16 = 104;
const QUIET_END_S: f64 = 0.3;

/// The stream's samples in hand, handed out as reports at the packet rate
/// or the controller's pace, whichever is slower.
pub(super) struct Streamer {
    format: Format,
    pub(super) shaper: Shaper,
    queue: VecDeque<i16>,
    /// When the next report is due (s), while streaming.
    next: Option<f64>,
    /// Quiet sent in a row (s), and the last sample sent.
    quiet: f64,
    last: i16,
    /// The controller's time a report (s), as measured while streaming
    /// (kept from one stream to the next), and the last call that made
    /// reports: when, and how many.
    pub(super) pace: f64,
    made: Option<(f64, usize)>,
    /// The samples in hand, followed.
    level: f64,
    /// For `play.log`: reports made, those short of samples (filled in,
    /// fading), times the stream was held up and went on from now, and
    /// cuts after a long hold with the samples they dropped.
    pub(super) reports: u64,
    pub(super) short: u64,
    pub(super) held: u64,
    pub(super) cuts: u64,
    pub(super) dropped: u64,
}

impl Streamer {
    pub(super) fn new(rate_in: u32, format: Format, volume: f32) -> Self {
        Self {
            format,
            shaper: Shaper::new(rate_in, format, volume),
            queue: VecDeque::new(),
            next: None,
            quiet: 0.0,
            last: 0,
            pace: format.period(),
            made: None,
            level: 0.0,
            reports: 0,
            short: 0,
            held: 0,
            cuts: 0,
            dropped: 0,
        }
    }

    fn samples_for(&self, seconds: f64) -> usize {
        (seconds * f64::from(self.format.rate())).round() as usize
    }

    /// Takes the `Pad` group's next `samples`.
    pub(super) fn feed(&mut self, samples: &[f32]) {
        self.shaper.push(samples, &mut self.queue);
        if self.next.is_none() {
            // Not streaming: the quiet before a sound is not kept.
            while self.queue.front().is_some_and(|s| s.unsigned_abs() < QUIET) {
                self.queue.pop_front();
            }
        }
        if self.queue.len() > self.samples_for(MOST_S) {
            self.cut();
        }
    }

    /// Cuts what is in hand back to [`KEEP_S`], fading from the samples
    /// that would have come next into those it goes on with.
    fn cut(&mut self) {
        let keep = self.samples_for(KEEP_S);
        let extra = self.queue.len().saturating_sub(keep);
        let fade = self.samples_for(SPLICE_S).min(keep);
        let leaving: Vec<i16> = self.queue.iter().take(fade).copied().collect();
        self.queue.drain(..extra);
        for (at, (sample, from)) in self.queue.iter_mut().zip(leaving).enumerate() {
            let into = (at + 1) as f32 / (fade + 1) as f32;
            *sample = (f32::from(*sample) * into + f32::from(from) * (1.0 - into)).round() as i16;
        }
        self.cuts += 1;
        self.dropped += extra as u64;
    }

    /// Whether a sound is in hand or streaming.
    pub(super) fn sounding(&self) -> bool {
        self.next.is_some() || self.queue.len() >= self.samples_for(LEAD_S)
    }

    /// When the next report is due (s), while streaming.
    pub(super) fn next_due(&self) -> Option<f64> {
        self.next
    }

    /// The reports due by `now` (s) onto `out`, their samples onto `sent`.
    /// A write waits while the controller has not taken the report before,
    /// so the time between calls tells its pace.
    pub(super) fn due(&mut self, now: f64, out: &mut Vec<[u8; REPORT_BYTES]>, sent: &mut Vec<i16>) {
        let count = self.format.samples();
        let period = self.format.period();
        let mut next = match self.next {
            Some(next) if now - next > LATE_REPORTS * period => {
                // Held up: go on from now. The sound in hand waits, and the
                // pace (below) takes it up.
                self.held += 1;
                now
            }
            Some(next) if next > now => return,
            Some(next) => next,
            None if self.queue.len() >= self.samples_for(LEAD_S) => {
                self.quiet = 0.0;
                self.made = None;
                self.level = self.queue.len() as f64;
                now
            }
            None => return,
        };
        // The controller's pace: the time since the last call that made
        // reports, a report it made.
        if let Some((then, made)) = self.made {
            let per = ((now - then) / made as f64).clamp(period * 0.8, period * 1.25);
            self.pace += (per - self.pace) * (PACE_FOLLOW * made as f64).min(1.0);
        }
        let mut made = 0;
        while next <= now {
            let mut samples = [0i16; 31];
            let have = self.queue.len().min(count);
            for (at, sample) in self.queue.drain(..have).enumerate() {
                samples[at] = sample;
            }
            if have < count {
                // Short: the rest fades from the last sample.
                self.short += 1;
                let mut last = if have > 0 { samples[have - 1] } else { self.last };
                for sample in &mut samples[have..count] {
                    last = (i32::from(last) * 3 / 4) as i16;
                    *sample = last;
                }
            }
            let samples = &samples[..count];
            self.last = samples[count - 1];
            if samples.iter().any(|s| s.unsigned_abs() >= QUIET) {
                self.quiet = 0.0;
            } else {
                self.quiet += period;
            }
            out.push(samples_report(self.format, samples));
            sent.extend_from_slice(samples);
            self.reports += 1;
            made += 1;
            self.level += (self.queue.len() as f64 - self.level) * LEVEL_FOLLOW;
            next += period;
            if self.quiet >= QUIET_END_S {
                self.next = None;
                self.made = None;
                self.last = 0;
                return;
            }
        }
        let aim = self.samples_for(AIM_S) as f64;
        let pace = (self.pace / period).clamp(PACE_RANGE.0, PACE_RANGE.1);
        let level =
            (1.0 + LEVEL_GAIN * (self.level - aim) / aim).clamp(LEVEL_RANGE.0, LEVEL_RANGE.1);
        self.shaper.ratio = pace * level;
        self.made = Some((now, made));
        self.next = Some(next);
    }
}

#[cfg(windows)]
pub(super) use stream::PhoneStream;

#[cfg(windows)]
mod stream {
    use std::fs::File;
    use std::io::{Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };

    use super::super::haptics;
    use super::super::tones::{TonePort, wav_header};
    use super::{Format, GROUPS, Streamer, mode_report};

    /// Writes failed in a row before the stream gives up.
    const FAILS: u32 = 10;
    /// How often `play.log` gets the stream's numbers (s), when it streamed.
    const STATS_S: f64 = 30.0;
    /// The most a recording keeps (s).
    const RECORD_S: u32 = 180;

    /// The thread streaming the phone's sounds to a Steam Controller
    /// (2026), and its stop.
    pub(in super::super) struct PhoneStream {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<String>>,
    }

    impl PhoneStream {
        /// Starts streaming the `Pad` group's sounds to `port` in `format`
        /// at `volume`, written down to `record` (a `.wav` path) if given.
        pub(in super::super) fn start(
            port: TonePort,
            format: Format,
            volume: f32,
            record: Option<PathBuf>,
            slot: usize,
        ) -> std::io::Result<Self> {
            let stop = Arc::new(AtomicBool::new(false));
            let stopping = Arc::clone(&stop);
            let thread = std::thread::Builder::new()
                .name("larp-phone-pcm".to_owned())
                .spawn(move || run(&port, format, volume, record.as_deref(), slot, &stopping))?;
            Ok(Self { stop, thread: Some(thread) })
        }

        /// Why the stream stopped by itself, once it has.
        pub(in super::super) fn ended(&mut self) -> Option<String> {
            if !self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
                return None;
            }
            let thread = self.thread.take()?;
            Some(thread.join().unwrap_or_else(|_| "its thread failed".to_owned()))
        }

        /// Stops the stream and waits for its thread, which turns the
        /// controller's PCM mode off.
        pub(in super::super) fn stop(mut self) {
            self.stop.store(true, Ordering::Release);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    impl Drop for PhoneStream {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
        }
    }

    /// The stream's samples written to a WAV file, at most [`RECORD_S`].
    struct Recording {
        file: File,
        rate: u32,
        data: u32,
        unsaved: u32,
    }

    impl Recording {
        fn create(path: &Path, rate: u32) -> std::io::Result<Self> {
            let mut file = File::create(path)?;
            file.write_all(&wav_header(rate, 0))?;
            Ok(Self { file, rate, data: 0, unsaved: 0 })
        }

        /// Appends `samples`; false once full or failed.
        fn write(&mut self, samples: &[i16]) -> bool {
            if self.data >= RECORD_S * self.rate * 2 {
                return false;
            }
            let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            if self.file.write_all(&bytes).is_err() {
                return false;
            }
            self.data += bytes.len() as u32;
            self.unsaved += bytes.len() as u32;
            // The header's sizes kept right about every half second.
            self.unsaved < self.rate || self.save()
        }

        fn save(&mut self) -> bool {
            self.unsaved = 0;
            let header = wav_header(self.rate, self.data);
            self.file.seek(SeekFrom::Start(0)).is_ok()
                && self.file.write_all(&header).is_ok()
                && self.file.seek(SeekFrom::End(0)).is_ok()
        }
    }

    impl Drop for Recording {
        fn drop(&mut self) {
            self.save();
        }
    }

    /// Turns the controller's PCM mode on in `format` (each group off,
    /// 10 ms, then on), or off; whether every report went out.
    fn set_mode(port: &TonePort, on: bool, format: Format) -> bool {
        let mut ok = true;
        if on {
            for group in GROUPS {
                ok &= port.write_report(&mode_report(false, group, format));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        for group in GROUPS {
            ok &= port.write_report(&mode_report(on, group, format));
        }
        if on {
            std::thread::sleep(Duration::from_millis(20));
        }
        ok
    }

    /// The stream's thread: takes the `Pad` group's samples and writes the
    /// reports due, until `stop` or [`FAILS`] failed writes in a row; why
    /// it ended.
    fn run(
        port: &TonePort,
        format: Format,
        volume: f32,
        record: Option<&Path>,
        slot: usize,
        stop: &AtomicBool,
    ) -> String {
        // SAFETY: plain call on this thread; failing leaves it as it is.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        let mut streamer = Streamer::new(haptics::PHONE_RATE, format, volume);
        let mut recording = record.and_then(|path| match Recording::create(path, format.rate()) {
            Ok(recording) => {
                tracing::info!(
                    slot,
                    path = %path.display(),
                    "host pads: Steam Controller (2026) phone: the stream sent to the controller is written down \
                     (LARP_PHONE_RECORD, 16-bit at the stream's rate, three minutes at most)"
                );
                Some(recording)
            }
            Err(e) => {
                tracing::warn!(
                    slot,
                    path = %path.display(),
                    error = %e,
                    "host pads: Steam Controller (2026) phone: the stream cannot be written down (LARP_PHONE_RECORD)"
                );
                None
            }
        });
        let start = Instant::now();
        let (mut audio, mut reports, mut sent) = (Vec::new(), Vec::new(), Vec::new());
        let (mut on, mut failed, mut heard) = (false, 0u32, false);
        let (mut stats_at, mut written) = (0.0, 0u64);
        let why = loop {
            if stop.load(Ordering::Acquire) {
                break "it was stopped".to_owned();
            }
            haptics::take_phone_audio(&mut audio);
            streamer.feed(&audio);
            audio.clear();
            if !on && streamer.sounding() {
                on = true;
                let ok = set_mode(port, true, format);
                tracing::info!(
                    slot,
                    format = format.name(),
                    ok,
                    "host pads: Steam Controller (2026) phone: the controller's PCM mode is on; the phone's sounds \
                     stream to its haptics"
                );
                continue;
            }
            let now = start.elapsed().as_secs_f64();
            streamer.due(now, &mut reports, &mut sent);
            for report in reports.drain(..) {
                if port.write_report(&report) {
                    failed = 0;
                    written += 1;
                } else {
                    failed += 1;
                }
            }
            if failed >= FAILS {
                break format!("its device took no report {FAILS} times in a row");
            }
            if !sent.is_empty() {
                if !heard {
                    heard = true;
                    tracing::info!(
                        slot,
                        "host pads: the phone's first sound went to the Steam Controller (2026)"
                    );
                }
                if let Some(rec) = &mut recording
                    && !rec.write(&sent)
                {
                    recording = None;
                }
                sent.clear();
            }
            if now - stats_at >= STATS_S {
                stats_at = now;
                if streamer.reports > 0 {
                    let shaper = &streamer.shaper;
                    tracing::info!(
                        slot,
                        "host pads: Steam Controller (2026) phone stream, last 30 s: {} reports ({:.1} s of sound), \
                         {} written; the controller took one every {:.3} ms (due every {:.3}), so \
                         the sound is taken {:.1} % faster; {} short of samples (the game's audio late), \
                         held up {} times, {} cuts after a long hold ({} samples); the loudest at {:.1} \
                         dBFS, {:.0} % of the samples turned down by the limiter",
                        streamer.reports,
                        streamer.reports as f64 * format.period(),
                        written,
                        streamer.pace * 1000.0,
                        format.period() * 1000.0,
                        (shaper.ratio - 1.0) * 100.0,
                        streamer.short,
                        streamer.held,
                        streamer.cuts,
                        streamer.dropped,
                        20.0 * shaper.loudest.max(1e-6).log10(),
                        100.0 * shaper.limited as f64 / shaper.out.max(1) as f64,
                    );
                }
                streamer.reports = 0;
                streamer.short = 0;
                streamer.held = 0;
                streamer.cuts = 0;
                streamer.dropped = 0;
                streamer.shaper.loudest = 0.0;
                streamer.shaper.limited = 0;
                streamer.shaper.out = 0;
                written = 0;
            }
            match streamer.next_due() {
                Some(due) => {
                    let wait = due - start.elapsed().as_secs_f64();
                    if wait > 0.0015 {
                        std::thread::sleep(Duration::from_secs_f64(wait - 0.001));
                    } else {
                        while start.elapsed().as_secs_f64() < due {
                            std::thread::yield_now();
                        }
                    }
                }
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        };
        if on {
            set_mode(port, false, format);
        }
        why
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// The G.711 µ-law decoder, to check [`ulaw`] against.
    fn ulaw_decode(byte: u8) -> i16 {
        let u = !byte;
        let exponent = (u >> 4) & 7;
        let mantissa = i32::from(u & 0x0f);
        let magnitude = (((mantissa << 3) + 0x84) << exponent) - 0x84;
        (if u & 0x80 != 0 { -magnitude } else { magnitude }) as i16
    }

    fn sine(hz: f32, peak: f32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|i| peak * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin())
            .collect()
    }

    fn peak_of(samples: &VecDeque<i16>, skip: usize) -> i16 {
        samples.iter().skip(skip).map(|s| s.saturating_abs()).max().unwrap_or(0)
    }

    #[test]
    fn mu_law_is_g711() {
        assert_eq!(ulaw(0), 0xff, "silence");
        assert_eq!(ulaw(-1), 0x7f);
        assert_eq!(ulaw(i16::MAX), 0x80, "the loudest positive");
        assert_eq!(ulaw(i16::MIN), 0x00, "the loudest negative");
        assert_eq!(ulaw(1000), 0xce);
        assert_eq!(ulaw(-1000), 0x4e);
        for sample in (-32768..=32767).step_by(97).map(|s: i32| s as i16) {
            let back = i32::from(ulaw_decode(ulaw(sample)));
            let error = (back - i32::from(sample)).abs();
            // At most half a step of the sample's segment (a 32nd of it).
            let most = i32::from(sample).unsigned_abs() as i32 / 16 + 8;
            assert!(error <= most, "{sample} came back as {back}");
        }
    }

    #[test]
    fn the_formats_follow_the_connection() {
        assert_eq!(Format::for_product(0x1304), Format::Ulaw8k, "the Puck");
        assert_eq!(Format::for_product(0x1305), Format::Ulaw8k, "a Steam Machine's own puck");
        assert_eq!(Format::for_product(0x1302), Format::Linear8k, "a cable");
        assert_eq!(Format::for_product(0x1303), Format::Ulaw4k, "Bluetooth");
        assert_eq!(Format::Ulaw8k.at(PhoneRate::Half), Format::Ulaw4k, "4 kHz over the Puck");
        assert_eq!(Format::Ulaw4k.at(PhoneRate::Full), Format::Ulaw8k, "8 kHz over Bluetooth");
        assert_eq!(Format::Linear8k.at(PhoneRate::Half), Format::Linear8k, "a cable stays 16-bit");
        assert_eq!(Format::Ulaw4k.at(PhoneRate::Auto), Format::Ulaw4k);
        assert!((Format::Ulaw8k.period() - 0.003_875).abs() < 1e-9, "31 samples at 8 kHz");
        assert!((Format::Linear8k.period() - 0.001_875).abs() < 1e-9);
        assert!((Format::Ulaw4k.period() - 0.007_75).abs() < 1e-9);
    }

    #[test]
    fn the_mode_and_samples_reports_are_laid_out_as_the_controller_reads_them() {
        assert_eq!(mode_report(true, 2, Format::Ulaw8k), [0x86, 2, 2, 8]);
        assert_eq!(mode_report(true, 5, Format::Linear8k), [0x86, 2, 5, 0]);
        assert_eq!(mode_report(false, 5, Format::Ulaw8k), [0x86, 1, 5, 0]);
        let samples: Vec<i16> = (0..31).map(|i| (i * 1000 - 15_000) as i16).collect();
        let report = samples_report(Format::Ulaw8k, &samples);
        assert_eq!(report[..2], [0x88, 31]);
        assert_eq!(report[2..33], report[33..64], "both sides alike");
        assert_eq!(report[2], ulaw(-15_000));
        assert_eq!(report[32], ulaw(15_000));
        let quiet = samples_report(Format::Ulaw8k, &[]);
        assert!(quiet[2..].iter().all(|&b| b == 0xff), "silence is 0xff, not 0");
        let linear = samples_report(Format::Linear8k, &samples[..15]);
        assert_eq!(linear[..2], [0x88, 30]);
        assert_eq!(linear[2..4], (-15_000i16).to_le_bytes());
        assert_eq!(linear[30..32], (-1_000i16).to_le_bytes(), "the 15th sample");
        assert_eq!(linear[33..35], (-15_000i16).to_le_bytes(), "the right side at 33");
        assert_eq!(linear[32], 0);
    }

    #[test]
    fn the_shaper_makes_a_sixth_of_the_samples_louder_and_limits_them() {
        let mut out = VecDeque::new();
        let mut shaper = Shaper::new(RATE, Format::Ulaw8k, 1.0);
        shaper.push(&sine(440.0, 0.01, RATE as usize), &mut out);
        assert_eq!(out.len(), 8000, "8 kHz out of 48");
        // -40 dBFS, 19 dB up: -21 dBFS.
        let peak = f32::from(peak_of(&out, 800)) / 32767.0;
        assert!((20.0 * peak.log10() + 21.0).abs() < 0.5, "{peak}");
        let mut out = VecDeque::new();
        let mut shaper = Shaper::new(RATE, Format::Ulaw8k, 1.0);
        shaper.push(&sine(440.0, 0.5, RATE as usize), &mut out);
        let peak = f32::from(peak_of(&out, 800)) / 32767.0;
        assert!(peak <= CEILING + 0.001 && peak > CEILING - 0.05, "limited to the ceiling: {peak}");
        assert!(shaper.limited > 0);
        let mut out = VecDeque::new();
        let mut quieter = Shaper::new(RATE, Format::Ulaw8k, 0.5);
        quieter.push(&sine(440.0, 0.01, RATE as usize), &mut out);
        let peak = f32::from(peak_of(&out, 800)) / 32767.0;
        assert!((20.0 * peak.log10() + 27.0).abs() < 0.5, "volume 0.5: 6 dB less, {peak}");
    }

    #[test]
    fn the_shaper_cuts_a_hum_and_what_the_stream_cannot_carry() {
        let level = |hz: f32| {
            let mut out = VecDeque::new();
            let mut shaper = Shaper::new(RATE, Format::Ulaw8k, 1.0);
            shaper.push(&sine(hz, 0.01, RATE as usize), &mut out);
            f32::from(peak_of(&out, 2000)) / 32767.0
        };
        let middle = level(1000.0);
        assert!(level(40.0) < middle / 10.0, "a hum, cut by the high-pass");
        assert!(level(6000.0) < middle / 100.0, "past 4 kHz, cut before every sixth sample");
        // Test D14: the phone's ticks while calling, 4 to 8 kHz, came back
        // at 3.3 to 3.5 kHz as crackle.
        assert!(level(4500.0) < middle / 25.0, "just past 4 kHz: {}", level(4500.0) / middle);
        assert!(level(4200.0) < middle / 10.0, "{}", level(4200.0) / middle);
        assert!(level(440.0) > middle * 0.9, "the phone's band kept");
        assert!(level(2500.0) > middle * 0.8, "the phone's band kept");
        let mut out = VecDeque::new();
        let odd = [f32::NAN, f32::INFINITY, 0.0, 0.0, 0.0, 0.0];
        Shaper::new(RATE, Format::Ulaw8k, 1.0).push(&odd, &mut out);
        assert_eq!(out, [0], "not a number: silence");
    }

    #[test]
    fn the_shaper_takes_the_sound_faster_between_samples_at_the_same_level() {
        let mut out = VecDeque::new();
        let mut shaper = Shaper::new(RATE, Format::Ulaw8k, 1.0);
        shaper.ratio = 4.0 / 3.875;
        shaper.push(&sine(440.0, 0.01, RATE as usize), &mut out);
        assert!(out.len().abs_diff(7750) <= 1, "a second in, 7750 out: {}", out.len());
        let peak = f32::from(peak_of(&out, 800)) / 32767.0;
        assert!((20.0 * peak.log10() + 21.0).abs() < 0.5, "the level kept: {peak}");
    }

    /// A streamer fed `seconds` of a 440 Hz tone at -30 dBFS.
    fn fed(seconds: f32) -> Streamer {
        let mut streamer = Streamer::new(RATE, Format::Ulaw8k, 1.0);
        streamer.feed(&sine(440.0, 0.03, (seconds * RATE as f32) as usize));
        streamer
    }

    #[test]
    fn the_stream_waits_for_a_sound_and_its_lead_then_keeps_the_pace() {
        let mut streamer = Streamer::new(RATE, Format::Ulaw8k, 1.0);
        streamer.feed(&vec![0.0; RATE as usize / 10]);
        assert!(!streamer.sounding(), "silence is not kept");
        let (mut out, mut sent) = (Vec::new(), Vec::new());
        streamer.due(0.0, &mut out, &mut sent);
        assert!(out.is_empty());
        let mut streamer = fed(0.01);
        streamer.due(0.0, &mut out, &mut sent);
        assert!(out.is_empty(), "10 ms in hand: less than the lead");
        let mut streamer = fed(0.03);
        assert!(streamer.sounding());
        streamer.due(1.0, &mut out, &mut sent);
        assert_eq!(out.len(), 1, "the first report at once");
        assert_eq!(sent.len(), 31);
        streamer.due(1.003, &mut out, &mut sent);
        assert_eq!(out.len(), 1, "the next is due at 1.003875");
        streamer.due(1.004, &mut out, &mut sent);
        assert_eq!(out.len(), 2);
        streamer.due(1.012, &mut out, &mut sent);
        assert_eq!(out.len(), 4, "two more due by 1.012");
        assert!(streamer.next_due().is_some_and(|due| (due - (1.0 + 4.0 * 0.003_875)).abs() < 1e-9));
        assert_eq!(streamer.short, 0);
    }

    #[test]
    fn a_short_report_fades_and_a_long_quiet_ends_the_stream() {
        let mut streamer = fed(0.03);
        let (mut out, mut sent) = (Vec::new(), Vec::new());
        // About 240 samples in hand and no more: 7 full reports, then a
        // short one.
        let mut now = 0.0;
        while streamer.short == 0 && now < 0.1 {
            streamer.due(now, &mut out, &mut sent);
            now += 0.004;
        }
        assert_eq!(out.len(), 8);
        assert_eq!(streamer.short, 1);
        let tail = &sent[sent.len() - 8..];
        let fading = tail.windows(2).all(|w| w[1].unsigned_abs() <= w[0].unsigned_abs());
        assert!(fading, "fading: {tail:?}");
        while now < 0.5 {
            now += 0.004;
            streamer.due(now, &mut out, &mut sent);
        }
        assert_eq!(streamer.next_due(), None, "0.3 s of quiet: the stream ended");
        let reports = out.len();
        streamer.due(1.0, &mut out, &mut sent);
        assert_eq!(out.len(), reports, "nothing more until a sound");
        streamer.feed(&sine(440.0, 0.03, 1440));
        streamer.due(1.0, &mut out, &mut sent);
        assert_eq!(out.len(), reports + 1, "the next sound begins it again");
    }

    #[test]
    fn past_150_ms_in_hand_it_is_cut_back_and_a_late_call_goes_on_from_now() {
        let mut streamer = fed(0.3);
        assert_eq!(streamer.cuts, 1, "past 150 ms in hand");
        assert!(streamer.dropped > 1900, "{}", streamer.dropped);
        assert_eq!(streamer.queue.len(), 320, "40 ms kept");
        let (mut out, mut sent) = (Vec::new(), Vec::new());
        streamer.due(0.0, &mut out, &mut sent);
        streamer.due(0.2, &mut out, &mut sent);
        assert_eq!(out.len(), 2, "200 ms late: one report, from now on");
        assert_eq!(streamer.held, 1);
        assert!(streamer.next_due().is_some_and(|due| (due - 0.203_875).abs() < 1e-9));
    }

    /// The largest step between two samples sent, over the largest sample:
    /// a 440 Hz tone at 8 kHz steps 0.36 of its peak at most; a cut without
    /// a fade can jump twice its peak.
    fn largest_step(sent: &[i16]) -> f32 {
        let peak = sent.iter().map(|s| s.unsigned_abs()).max().unwrap_or(1).max(1);
        let step = sent
            .windows(2)
            .map(|w| (i32::from(w[1]) - i32::from(w[0])).unsigned_abs())
            .max()
            .unwrap_or(0);
        step as f32 / f32::from(peak)
    }

    /// A 440 Hz tone streamed for `seconds` as the thread does it: each
    /// turn takes the game's audio so far, and a write waits until the
    /// controller has taken the report before, which takes it `device` (s;
    /// 0 at once); `hold` holds the thread up once (from, how long). The
    /// streamer, its numbers counted from `from` (s), and the samples sent
    /// from then.
    fn stream_for(
        seconds: f64,
        device: f64,
        hold: Option<(f64, f64)>,
        from: f64,
    ) -> (Streamer, Vec<i16>) {
        let tone = sine(440.0, 0.03, ((seconds + 1.0) * f64::from(RATE)) as usize);
        let mut streamer = Streamer::new(RATE, Format::Ulaw8k, 1.0);
        let (mut out, mut sent) = (Vec::new(), Vec::new());
        let (mut now, mut fed, mut free, mut hold, mut counting) = (0.0f64, 0, 0.0f64, hold, false);
        while now < seconds {
            if !counting && now >= from {
                counting = true;
                (streamer.short, streamer.held, streamer.cuts, streamer.dropped) = (0, 0, 0, 0);
                sent.clear();
            }
            if let Some((at, long)) = hold
                && now >= at
            {
                now += long;
                hold = None;
            }
            // The game's audio comes in 10 ms pieces as it plays.
            let played = (now * f64::from(RATE)) as usize / 480 * 480;
            if played > fed {
                streamer.feed(&tone[fed..played]);
                fed = played;
            }
            streamer.due(now, &mut out, &mut sent);
            for _ in out.drain(..) {
                now = now.max(free);
                free = now + device;
            }
            now = match streamer.next_due() {
                Some(due) => now.max(due) + 0.000_05,
                None => now + 0.002,
            };
        }
        (streamer, sent)
    }

    #[test]
    fn the_stream_keeps_the_controllers_pace_and_cuts_nothing() {
        // Test D13: over the Puck the controller took a report every 4.0 ms
        // at most; sent every 3.875 ms, the stream fell behind and cut the
        // sound back every 4.7 s of sound, a short report after each cut.
        let (streamer, sent) = stream_for(20.0, 0.004, None, 8.0);
        assert_eq!((streamer.short, streamer.cuts), (0, 0), "nothing short, nothing cut");
        assert!((streamer.pace - 0.004).abs() < 0.000_05, "its pace: {}", streamer.pace);
        let faster = streamer.shaper.ratio;
        assert!((faster - 4.0 / 3.875).abs() < 0.003, "the sound taken 3.2 % faster: {faster}");
        let in_hand = streamer.queue.len();
        assert!(in_hand < streamer.samples_for(0.07), "{in_hand} in hand");
        assert!(largest_step(&sent) < 0.45, "no click: {}", largest_step(&sent));
        // A controller that takes the reports at once: the sound as it is.
        let (streamer, sent) = stream_for(20.0, 0.0, None, 8.0);
        assert_eq!((streamer.short, streamer.cuts, streamer.held), (0, 0, 0));
        assert!((streamer.shaper.ratio - 1.0).abs() < 0.006, "{}", streamer.shaper.ratio);
        assert!(largest_step(&sent) < 0.45, "no click: {}", largest_step(&sent));
    }

    #[test]
    fn a_long_hold_is_cut_back_once_with_a_fade() {
        let (streamer, sent) = stream_for(6.0, 0.0, Some((3.0, 0.25)), 2.0);
        assert_eq!(streamer.cuts, 1, "held 250 ms: cut back once");
        assert_eq!(streamer.short, 0);
        assert!(largest_step(&sent) < 0.45, "faded across: {}", largest_step(&sent));
    }
}
