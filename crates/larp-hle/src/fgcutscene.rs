//! Frame generation held off in cutscenes: the settings' option
//! `frame_generation_cutscenes` (`LARP_FG_CUTSCENES`).
//!
//! While the title's camera is not its gameplay camera
//! ([`crate::vehicle::camera`]: a cutscene or another scripted shot, and
//! with [`Mode::AlsoCinematic`] the cinematic camera too), frame generation
//! takes 0 in place of the count the player asked for
//! (`larp_gpu::dlssfg::set_hold_source`); the `frame_generation` option
//! keeps its value. It is held off at the first frame such a camera
//! renders, and given back once the gameplay camera has rendered for
//! [`RELEASE`] without a break, so that a blend back to play or a short cut
//! does not switch it on and off.
//!
//! Game build 1.0.2.1 only: on another build the camera is never known,
//! and nothing is held off.

use std::sync::LazyLock;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::vehicle::{self, Camera};

/// How long the gameplay camera renders before frame generation is given
/// back.
pub const RELEASE: Duration = Duration::from_millis(500);

/// What the option asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Frame generation as the player set it, whatever the camera.
    Never = 0,
    /// Held off in cutscenes and other scripted shots.
    Cutscenes = 1,
    /// Also under the title's cinematic camera.
    AlsoCinematic = 2,
}

impl Mode {
    /// The option's value (0, 1, 2); anything else is [`Mode::Never`].
    pub fn of(value: f64) -> Mode {
        if value == 1.0 {
            Mode::Cutscenes
        } else if value == 2.0 {
            Mode::AlsoCinematic
        } else {
            Mode::Never
        }
    }

    fn from_u8(v: u8) -> Mode {
        match v {
            1 => Mode::Cutscenes,
            2 => Mode::AlsoCinematic,
            _ => Mode::Never,
        }
    }

    /// Whether `camera` holds frame generation off under this mode.
    fn holds(self, camera: Camera) -> bool {
        match (self, camera) {
            (Mode::Never, _) | (_, Camera::Gameplay) => false,
            (Mode::Cutscenes, Camera::Cinematic) => false,
            (Mode::Cutscenes | Mode::AlsoCinematic, Camera::Scripted) | (Mode::AlsoCinematic, Camera::Cinematic) => {
                true
            }
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(Mode::Never as u8);
static HELD: AtomicBool = AtomicBool::new(false);
/// When the gameplay camera last began to render without a break, in
/// microseconds since [`START`] plus one (0: it does not render now).
static PLAY_SINCE: AtomicU64 = AtomicU64::new(0);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now_us() -> u64 {
    START.elapsed().as_micros() as u64 + 1
}

/// The option's value (`crate::settings`), from any thread at any time.
pub fn set(mode: Mode) {
    MODE.store(mode as u8, Ordering::Release);
    if mode != Mode::Never {
        static REGISTERED: OnceLock<()> = OnceLock::new();
        REGISTERED.get_or_init(|| larp_gpu::dlssfg::set_hold_source(hold));
        tracing::info!(?mode, "frame generation: held off while the title's camera is not its gameplay camera");
    }
}

fn mode() -> Mode {
    Mode::from_u8(MODE.load(Ordering::Acquire))
}

/// Whether frame generation is held off now: `larp_gpu::dlssfg`'s hold
/// source, called at each look at what was asked for.
fn hold() -> bool {
    let mode = mode();
    if mode == Mode::Never {
        HELD.store(false, Ordering::Relaxed);
        PLAY_SINCE.store(0, Ordering::Relaxed);
        return false;
    }
    let (held, since) = step(
        mode,
        vehicle::camera(),
        HELD.load(Ordering::Relaxed),
        PLAY_SINCE.load(Ordering::Relaxed),
        now_us(),
    );
    PLAY_SINCE.store(since, Ordering::Relaxed);
    if HELD.swap(held, Ordering::Relaxed) != held {
        if held {
            tracing::info!("frame generation: held off (cutscene or scripted camera)");
        } else {
            tracing::info!("frame generation: given back (gameplay camera)");
        }
    }
    held
}

/// One look: whether frame generation is held off after it, and when the
/// gameplay camera began to render (0: it does not), from the same before
/// and the time now (microseconds, above 0).
fn step(mode: Mode, camera: Camera, held: bool, play_since: u64, now: u64) -> (bool, u64) {
    if mode.holds(camera) {
        return (true, 0);
    }
    if !held {
        return (false, 0);
    }
    // Held, and the camera is play's again: give it back after RELEASE.
    let since = if play_since == 0 { now } else { play_since };
    let release = RELEASE.as_micros() as u64;
    if now.saturating_sub(since) >= release { (false, 0) } else { (true, since) }
}

/// For the settings menu: whether frame generation is held off now.
pub fn status() -> String {
    if mode() == Mode::Never {
        return String::new();
    }
    if HELD.load(Ordering::Relaxed) {
        larp_core::i18n::lookup("status.fg_cutscene_holding")
            .unwrap_or("Frame generation is held off now.")
            .to_owned()
    } else {
        larp_core::i18n::lookup("status.fg_cutscene_waiting")
            .unwrap_or("Frame generation runs; held off at the next cutscene.")
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000;

    #[test]
    fn the_option_values_name_the_modes() {
        assert_eq!(Mode::of(0.0), Mode::Never);
        assert_eq!(Mode::of(1.0), Mode::Cutscenes);
        assert_eq!(Mode::of(2.0), Mode::AlsoCinematic);
        assert_eq!(Mode::of(7.0), Mode::Never);
    }

    #[test]
    fn which_cameras_hold_under_each_mode() {
        for camera in [Camera::Gameplay, Camera::Cinematic, Camera::Scripted] {
            assert!(!Mode::Never.holds(camera));
        }
        assert!(!Mode::Cutscenes.holds(Camera::Gameplay));
        assert!(!Mode::Cutscenes.holds(Camera::Cinematic));
        assert!(Mode::Cutscenes.holds(Camera::Scripted));
        assert!(!Mode::AlsoCinematic.holds(Camera::Gameplay));
        assert!(Mode::AlsoCinematic.holds(Camera::Cinematic));
        assert!(Mode::AlsoCinematic.holds(Camera::Scripted));
    }

    #[test]
    fn held_at_once_and_given_back_after_the_release_time() {
        let m = Mode::Cutscenes;
        // Play: nothing held.
        assert_eq!(step(m, Camera::Gameplay, false, 0, 10 * MS), (false, 0));
        // A cutscene's first frame holds it off.
        let (held, since) = step(m, Camera::Scripted, false, 0, 20 * MS);
        assert!(held);
        // Back to play: still held until RELEASE has passed.
        let (held, since) = step(m, Camera::Gameplay, held, since, 1_000 * MS);
        assert_eq!((held, since), (true, 1_000 * MS));
        let (held, since) = step(m, Camera::Gameplay, held, since, 1_000 * MS + 499 * MS);
        assert!(held);
        let (held, since) = step(m, Camera::Gameplay, held, since, 1_000 * MS + 500 * MS);
        assert_eq!((held, since), (false, 0));
    }

    #[test]
    fn a_short_cut_back_to_play_does_not_give_it_back() {
        let m = Mode::Cutscenes;
        let (held, since) = step(m, Camera::Scripted, false, 0, 10 * MS);
        let (held, since) = step(m, Camera::Gameplay, held, since, 100 * MS);
        assert!(held);
        // The cutscene again before RELEASE: the wait starts over.
        let (held, since) = step(m, Camera::Scripted, held, since, 300 * MS);
        assert_eq!((held, since), (true, 0));
        let (held, since) = step(m, Camera::Gameplay, held, since, 400 * MS);
        let (held, _) = step(m, Camera::Gameplay, held, since, 850 * MS);
        assert!(held, "only 450 ms of play since the cutscene's last frame");
    }

    #[test]
    fn the_cinematic_camera_holds_only_when_asked() {
        assert_eq!(step(Mode::Cutscenes, Camera::Cinematic, false, 0, MS), (false, 0));
        assert_eq!(step(Mode::AlsoCinematic, Camera::Cinematic, false, 0, MS), (true, 0));
    }
}
