//! The title's sounds as its audio decoder (`apu`) gives them out, kept for
//! the test copy while the police want the player: each sound (an
//! activated or reset decoder stream, up to its end) gets a fingerprint of
//! its first packet, the same each time the title plays that sound from its
//! start, and its first seconds are kept, one channel at 24 kHz.
//!
//! Test D18: the police's whoop as they see the player, in the game's own
//! sound around each chase start (`chase-start-*.wav`), is the sound the
//! owner wants on the Steam Controller (2026), and at the moment the game
//! plays it. The game keeps its sounds in `audio.rpf` (28.5 GB, its table of
//! contents encrypted), but plays each one through the decoder larp
//! provides, as a sound of its own before any mixing; so the whoop is
//! looked for there: a sound found here by its fingerprint can be told the
//! moment the game starts it, and played as the game decodes it.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

/// Samples kept of each sound, at [`RATE`]: 2 s.
const KEPT: usize = RATE as usize * 2;
/// The kept samples' rate: the decoder's 48 kHz halved.
pub const RATE: u32 = 24_000;
/// A sound still playing this long is reported anyway (a loop, a stream).
const LONG_FRAMES: u64 = 48_000 * 5;
/// The most sounds whose samples are kept.
const MOST: usize = 400;

/// A sound the title played, as [`take`] gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub fingerprint: u64,
    pub channels: usize,
    /// When its first samples came out of the decoder.
    pub began: SystemTime,
    /// Its length so far, in seconds (at least [`LONG_FRAMES`]'s if `long`).
    pub seconds: f32,
    pub long: bool,
    /// Its first samples (one channel at [`RATE`]), the first time a sound
    /// of this fingerprint is reported only.
    pub samples: Option<Vec<i16>>,
}

/// A sound being decoded.
#[derive(Debug)]
struct Live {
    fingerprint: Option<u64>,
    channels: usize,
    began: SystemTime,
    frames: u64,
    samples: Vec<i16>,
    /// A sample waiting for its pair (the rate is halved by averaging).
    odd: Option<f32>,
    reported: bool,
}

#[derive(Debug, Default)]
struct Tap {
    live: HashMap<(usize, u32), Live>,
    kept: HashSet<u64>,
    done: Vec<Sound>,
}

static ARMED: AtomicBool = AtomicBool::new(false);
/// Whether any sound is being followed: the decoder's quick way out.
static FOLLOWING: AtomicBool = AtomicBool::new(false);
static TAP: Mutex<Option<Tap>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Tap) -> T) -> T {
    let mut tap = TAP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let tap = tap.get_or_insert_with(Tap::default);
    let out = f(tap);
    FOLLOWING.store(!tap.live.is_empty(), Ordering::Release);
    out
}

/// Sounds that start from now on are kept (`on`), or none more.
pub fn arm(on: bool) {
    ARMED.store(on, Ordering::Release);
}

/// The decoder's stream `stream` of `connection` was activated or reset:
/// its next samples begin a sound.
pub fn started(connection: usize, stream: u32, channels: usize) {
    if !ARMED.load(Ordering::Acquire) && !FOLLOWING.load(Ordering::Acquire) {
        return;
    }
    with(|tap| {
        tap.finish((connection, stream));
        if ARMED.load(Ordering::Acquire) {
            tap.live.insert((connection, stream), Live::new(channels));
        }
    });
}

/// The stream was deactivated: its sound ended.
pub fn ended(connection: usize, stream: u32) {
    if FOLLOWING.load(Ordering::Acquire) {
        with(|tap| tap.finish((connection, stream)));
    }
}

/// The stream's packet `packet` came out as `frames` (interleaved,
/// `channels` of them, 48 kHz).
pub fn decoded(connection: usize, stream: u32, packet: &[u8], frames: &[f32], channels: usize) {
    if FOLLOWING.load(Ordering::Acquire) {
        with(|tap| {
            if let Some(live) = tap.live.get_mut(&(connection, stream)) {
                live.add(packet, frames, channels);
            }
        });
    }
}

/// The sounds that ended (or have played for a while) since the last call.
pub fn take() -> Vec<Sound> {
    with(|tap| {
        let long: Vec<(usize, u32)> = tap
            .live
            .iter()
            .filter(|(_, live)| !live.reported && live.frames >= LONG_FRAMES)
            .map(|(&key, _)| key)
            .collect();
        for key in long {
            if let Some(mut live) = tap.live.remove(&key) {
                if let Some(sound) = tap.report(&mut live) {
                    tap.done.push(sound);
                }
                tap.live.insert(key, live);
            }
        }
        std::mem::take(&mut tap.done)
    })
}

/// FNV-1a over `bytes`.
pub fn fingerprint(bytes: &[u8], channels: usize) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ channels as u64;
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl Live {
    fn new(channels: usize) -> Self {
        Self {
            fingerprint: None,
            channels: channels.max(1),
            began: SystemTime::now(),
            frames: 0,
            samples: Vec::new(),
            odd: None,
            reported: false,
        }
    }

    fn add(&mut self, packet: &[u8], frames: &[f32], channels: usize) {
        let channels = channels.max(1);
        if self.fingerprint.is_none() {
            self.fingerprint = Some(fingerprint(packet, channels));
            self.began = SystemTime::now();
            self.channels = channels;
        }
        let count = frames.len() / channels;
        self.frames = self.frames.saturating_add(count as u64);
        for frame in frames.chunks_exact(channels) {
            if self.samples.len() >= KEPT {
                break;
            }
            let mono = frame.iter().sum::<f32>() / channels as f32;
            match self.odd.take() {
                None => self.odd = Some(mono),
                Some(first) => {
                    let sample = (0.5 * (first + mono)).clamp(-1.0, 1.0) * 32767.0;
                    self.samples.push(sample.round() as i16);
                }
            }
        }
    }
}

impl Tap {
    /// The sound on `key` ended, if one was followed there.
    fn finish(&mut self, key: (usize, u32)) {
        if let Some(mut live) = self.live.remove(&key)
            && let Some(sound) = self.report(&mut live)
        {
            self.done.push(sound);
        }
    }

    /// `live` as reported once (none before its first samples).
    fn report(&mut self, live: &mut Live) -> Option<Sound> {
        let fingerprint = live.fingerprint?;
        if live.reported {
            return None;
        }
        live.reported = true;
        let first = self.kept.len() < MOST && self.kept.insert(fingerprint);
        Some(Sound {
            fingerprint,
            channels: live.channels,
            began: live.began,
            seconds: live.frames as f32 / 48_000.0,
            long: live.frames >= LONG_FRAMES,
            samples: first.then(|| live.samples.clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tap is process-wide: one test drives it all.
    #[test]
    fn sounds_are_kept_by_fingerprint_while_armed() {
        let (connection, other) = (0x1000, 0x2000);
        // Not armed: nothing followed.
        started(connection, 1, 2);
        decoded(connection, 1, &[1, 2, 3], &[0.5; 960], 2);
        ended(connection, 1);
        assert!(take().is_empty());
        arm(true);
        // A stereo sound of 0.1 s: one channel at 24 kHz, its first time
        // with its samples.
        started(connection, 1, 2);
        let tone: Vec<f32> = (0..9600).map(|i| if i % 2 == 0 { 0.5 } else { 0.25 }).collect();
        decoded(connection, 1, &[9, 9, 9], &tone, 2);
        // The same sound again on another stream and connection, while the
        // first plays: no samples the second time.
        started(other, 7, 2);
        decoded(other, 7, &[9, 9, 9], &tone, 2);
        ended(connection, 1);
        ended(other, 7);
        let sounds = take();
        assert_eq!(sounds.len(), 2);
        assert_eq!(sounds[0].fingerprint, fingerprint(&[9, 9, 9], 2));
        assert!((sounds[0].seconds - 0.1).abs() < 1e-4);
        let samples = sounds[0].samples.as_ref().expect("its first time");
        assert_eq!(samples.len(), 2400, "0.1 s at 24 kHz");
        assert_eq!(samples[0], (0.375f32 * 32767.0).round() as i16, "the channels averaged");
        assert_eq!(sounds[1].fingerprint, sounds[0].fingerprint);
        assert!(sounds[1].samples.is_none(), "kept once");
        // A reset starts a new sound on the same stream; a long one is
        // reported while it plays, once.
        started(connection, 2, 1);
        decoded(connection, 2, &[1], &[0.1; 48_000], 1);
        started(connection, 2, 1);
        decoded(connection, 2, &[2], &vec![0.1; LONG_FRAMES as usize], 1);
        let sounds = take();
        assert_eq!(sounds.len(), 2);
        assert!((sounds[0].seconds - 1.0).abs() < 1e-4 && !sounds[0].long);
        assert!(sounds[1].long);
        assert_eq!(sounds[1].samples.as_ref().map(Vec::len), Some(KEPT), "two seconds kept");
        decoded(connection, 2, &[2], &[0.1; 480], 1);
        ended(connection, 2);
        assert!(take().is_empty(), "reported already");
        // Disarmed: a sound still playing is followed to its end, a new one
        // is not.
        started(connection, 3, 1);
        decoded(connection, 3, &[3], &[0.1; 480], 1);
        arm(false);
        started(connection, 4, 1);
        decoded(connection, 4, &[4], &[0.1; 480], 1);
        ended(connection, 3);
        ended(connection, 4);
        let sounds = take();
        assert_eq!(sounds.len(), 1);
        assert_eq!(sounds[0].fingerprint, fingerprint(&[3], 1));
    }
}
