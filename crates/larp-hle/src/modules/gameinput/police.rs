//! The title's police lights where it makes them, for a Steam Controller
//! (2026): the light bar flasher of its pad effects, read in its own update,
//! so the controller knows the moment a chase starts and ends instead of
//! guessing it from the light bar's pace (tests D16 and D17: a chase found by
//! the pace came about one switch late, a stray quick switch started one, and
//! its end waited for the pace to stop).
//!
//! In the 1.0.2.1 image the PS5 build's light bar effects are nodes of a
//! graph the title runs on the Xbox build too (it sends their effects to the
//! pad, where larp reads them: `playstation::title_lightbar`). The flasher is
//! one (its vtable at `0x1465b4da0`, type hash `0x9451c547`). Its update
//! (slot 5, `0x14074aa40`; this, the effects' sink, the time in ms) shows its
//! data's first colour, then switches between its two colours every
//! `durations[index]` ms: its data at +8 (the durations at +0x10, one u32 per
//! index; the colours at +0x2c and +0x30, red, green, blue and a fourth byte),
//! the index at +0x24 (-1: off), the colour shown at +0x20, the last switch's
//! time at +0x28. A duration from 16 to 334 ms is moved to 15 or 335 ms (no
//! more than three flashes a second: [`duration`]). Its reset (slot 6,
//! `0x1456d5150`) sets the index to -1 and the time to 0. Tests D16 and D17
//! timed the light bar at 0.857 s a switch while the player was wanted (the
//! minimap only red) and 0.714 s in a chase (the minimap red and blue); which
//! index each is, and the durations, `play.log` shows.

use std::time::{Duration, Instant};

use super::steamcontroller::Shade;

/// Durations read per flasher (indices 0 to 6: the colours follow them).
const DURATIONS: usize = 7;
/// A police flasher (red and blue) switching this often or faster is a
/// chase's: 714 ms is, 857 ms (the player only wanted) is not.
pub(super) const CHASE_MS: u32 = 790;
/// A flasher the title has not updated for this long is off (it updates its
/// pad effects every frame while they run; test D18 had one go 0.3 s without
/// an update mid-chase, a hitch of the game, and the chase end then).
const STALE: Duration = Duration::from_secs(1);
/// Flashers kept, and lines written about them.
const KEPT: usize = 16;
const LOGGED: u32 = 200;

/// A flasher as the title left it after an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Flasher {
    pub(super) index: i32,
    pub(super) durations: [u32; DURATIONS],
    pub(super) colours: [u32; 2],
}

impl Flasher {
    /// Its time between switches now (ms), as the title takes it.
    pub(super) fn switch_ms(&self) -> Option<u32> {
        let index = usize::try_from(self.index).ok()?;
        self.durations.get(index).map(|&raw| duration(raw))
    }

    /// Whether it switches between red and blue.
    pub(super) fn police(&self) -> bool {
        let shade = |colour: u32| {
            let [red, green, blue, _] = colour.to_le_bytes();
            Shade::of(Some([red, green, blue]))
        };
        matches!(
            (shade(self.colours[0]), shade(self.colours[1])),
            (Shade::Red, Shade::Blue) | (Shade::Blue, Shade::Red)
        )
    }

    /// Whether it shows a chase: police colours at a chase's pace.
    pub(super) fn chase(&self) -> bool {
        self.police() && self.switch_ms().is_some_and(|ms| ms <= CHASE_MS)
    }
}

/// A duration as the title's flasher takes it: one from 16 to 334 ms goes to
/// the nearer of 15 and 335 (`0x14074ab10`).
pub(super) fn duration(raw: u32) -> u32 {
    match raw {
        16..=174 => 15,
        175..=334 => 335,
        _ => raw,
    }
}

/// What the flashers say about a chase ([`chase`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Chase {
    /// A police flasher, updated just now, at a chase's pace.
    pub(super) on: bool,
    /// A police flasher on, updated just now, at any pace: the player is
    /// wanted (its index is the wanted level less one: test D18 had its
    /// durations at 1000, 850, 700, 550, 400, 250 and 6 ms, and its index
    /// rise with the stars).
    pub(super) wanted: bool,
    /// Chases started so far: a police flasher going to a chase's pace (from
    /// off, a slower pace or its reset).
    pub(super) starts: u32,
}

/// The flashers the title updated.
#[derive(Debug, Default)]
pub(super) struct Flashers {
    seen: Vec<(usize, Flasher, Instant)>,
    starts: u32,
    logged: u32,
}

impl Flashers {
    /// The flasher at `this` after its update at `now`; a line for
    /// `play.log` when it is new or its index or colours changed.
    pub(super) fn note(&mut self, this: usize, flasher: Flasher, now: Instant) -> Option<String> {
        let at = self.seen.iter().position(|&(seen, ..)| seen == this);
        let before = at.map(|at| self.seen[at].1);
        if flasher.chase() && !before.is_some_and(|before| before.chase()) {
            self.starts = self.starts.wrapping_add(1);
        }
        match at {
            Some(at) => self.seen[at] = (this, flasher, now),
            None => {
                if self.seen.len() >= KEPT {
                    let oldest = (0..self.seen.len()).min_by_key(|&at| self.seen[at].2)?;
                    self.seen.remove(oldest);
                }
                self.seen.push((this, flasher, now));
            }
        }
        let changed = before.is_none_or(|before| {
            before.index != flasher.index || before.colours != flasher.colours
        });
        (changed && self.logged < LOGGED).then(|| {
            self.logged += 1;
            describe(this, &flasher)
        })
    }

    /// The flasher at `this` was reset (off).
    pub(super) fn reset(&mut self, this: usize) {
        if let Some(seen) = self.seen.iter_mut().find(|(seen, ..)| *seen == this) {
            seen.1.index = -1;
        }
    }

    /// The chase at `now`.
    pub(super) fn chase(&self, now: Instant) -> Chase {
        let fresh = |updated: Instant| now.saturating_duration_since(updated) < STALE;
        let on = self.seen.iter().any(|&(_, flasher, updated)| flasher.chase() && fresh(updated));
        let wanted = self.seen.iter().any(|&(_, flasher, updated)| {
            flasher.police() && flasher.index >= 0 && fresh(updated)
        });
        Chase { on, wanted, starts: self.starts }
    }
}

/// A flasher for `play.log`.
fn describe(this: usize, flasher: &Flasher) -> String {
    let colour = |colour: u32| {
        let [red, green, blue, _] = colour.to_le_bytes();
        format!("#{red:02x}{green:02x}{blue:02x}")
    };
    let durations: Vec<String> = flasher.durations.iter().map(u32::to_string).collect();
    format!(
        "flasher {this:#x}: index {} ({}), colours {} {}, durations (ms) {}{}",
        flasher.index,
        flasher.switch_ms().map_or("off".to_owned(), |ms| format!("{ms} ms a switch")),
        colour(flasher.colours[0]),
        colour(flasher.colours[1]),
        durations.join(" "),
        if flasher.chase() {
            ": a chase"
        } else if flasher.police() && flasher.index >= 0 {
            ": police, not a chase"
        } else {
            ""
        },
    )
}

#[cfg(windows)]
pub(super) use hooks::{chase, install};

#[cfg(not(windows))]
pub(super) fn chase(_now: Instant) -> Option<Chase> {
    None
}

#[cfg(windows)]
mod hooks {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    use super::{Chase, DURATIONS, Flasher, Flashers};

    /// The flasher's vtable, its update and reset slots and what they hold
    /// in the 1.0.2.1 image (relative to its base).
    const VTABLE_RVA: usize = 0x65b4da0;
    const VTABLE_FIRST_RVA: usize = 0x41c3f30;
    const UPDATE_SLOT_RVA: usize = 0x65b4dc8;
    const UPDATE_RVA: usize = 0x74aa40;
    const RESET_SLOT_RVA: usize = 0x65b4dd0;
    const RESET_RVA: usize = 0x56d5150;
    /// Its fields ([module docs](super)).
    const DATA: usize = 0x8;
    const INDEX: usize = 0x24;
    const DURATIONS_AT: usize = 0x10;
    const COLOURS_AT: usize = 0x2c;

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    static UPDATE: AtomicUsize = AtomicUsize::new(0);
    static RESET: AtomicUsize = AtomicUsize::new(0);
    static FLASHERS: Mutex<Flashers> =
        Mutex::new(Flashers { seen: Vec::new(), starts: 0, logged: 0 });

    /// The chase at `now`, or none when the flasher's update is not hooked
    /// (another build).
    pub(in super::super) fn chase(now: Instant) -> Option<Chase> {
        INSTALLED.load(Ordering::Acquire).then(|| flashers().chase(now))
    }

    fn flashers() -> std::sync::MutexGuard<'static, Flashers> {
        FLASHERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Points the flasher's update and reset at [`update_hook`] and
    /// [`reset_hook`] (each runs the title's own first), when its vtable
    /// holds this build's functions; before the title runs.
    pub(in super::super) fn install() {
        if INSTALLED.load(Ordering::Acquire) {
            return;
        }
        let Some(base) = crate::runtime::main_image() else {
            return;
        };
        let size = crate::runtime::image_size(base);
        let held = |rva: usize| {
            // SAFETY: inside the mapped image (checked first); read-only data.
            (rva + 8 <= size)
                .then(|| unsafe { std::ptr::read_volatile((base + rva) as *const usize) })
        };
        if held(VTABLE_RVA) != Some(base + VTABLE_FIRST_RVA)
            || held(UPDATE_SLOT_RVA) != Some(base + UPDATE_RVA)
            || held(RESET_SLOT_RVA) != Some(base + RESET_RVA)
        {
            tracing::info!(
                "police lights: the title's light bar flasher is not this build's; a chase is found \
                 from the light bar's pace"
            );
            return;
        }
        UPDATE.store(base + UPDATE_RVA, Ordering::Release);
        RESET.store(base + RESET_RVA, Ordering::Release);
        // SAFETY: slots of the mapped image's vtable, checked above.
        let patched = unsafe {
            patch(base + UPDATE_SLOT_RVA, update_hook as *const () as usize)
                && patch(base + RESET_SLOT_RVA, reset_hook as *const () as usize)
        };
        if !patched {
            tracing::warn!("police lights: could not hook the title's light bar flasher");
            return;
        }
        INSTALLED.store(true, Ordering::Release);
        tracing::info!(
            "police lights: reading the title's light bar flasher (its update and reset), for the \
             Steam Controller (2026)'s chase"
        );
    }

    /// Writes `value` into the vtable slot at `slot`.
    ///
    /// # Safety
    /// `slot` is a slot of a vtable in the mapped image.
    unsafe fn patch(slot: usize, value: usize) -> bool {
        use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
        let size = std::mem::size_of::<usize>();
        let mut old = 0;
        // SAFETY: the slot is inside the mapped image.
        if unsafe { VirtualProtect(slot as *const _, size, PAGE_READWRITE, &mut old) } == 0 {
            return false;
        }
        // SAFETY: writable now.
        unsafe { std::ptr::write_volatile(slot as *mut usize, value) };
        // SAFETY: the page's protection back.
        unsafe { VirtualProtect(slot as *const _, size, old, &mut old) };
        true
    }

    /// The flasher's update: the title's, then what it left noted.
    unsafe extern "system" fn update_hook(this: usize, sink: usize, now: u32, extra: usize) {
        let update = UPDATE.load(Ordering::Acquire);
        // SAFETY: the slot held this function; the title's own arguments.
        unsafe {
            std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize, u32, usize)>(
                update,
            )(this, sink, now, extra);
        }
        if this == 0 {
            return;
        }
        // SAFETY: the flasher the title just updated, and its data, which
        // that update read ([module docs](super)).
        let flasher = unsafe {
            let data = std::ptr::read_volatile((this + DATA) as *const usize);
            if data == 0 {
                return;
            }
            Flasher {
                index: std::ptr::read_volatile((this + INDEX) as *const i32),
                durations: std::ptr::read_unaligned(
                    (data + DURATIONS_AT) as *const [u32; DURATIONS],
                ),
                colours: std::ptr::read_unaligned((data + COLOURS_AT) as *const [u32; 2]),
            }
        };
        if let Some(line) = flashers().note(this, flasher, Instant::now()) {
            tracing::info!("police lights: the title's light bar {line}");
        }
    }

    /// The flasher's reset: the title's, then noted.
    unsafe extern "system" fn reset_hook(this: usize, extra: usize) {
        let reset = RESET.load(Ordering::Acquire);
        // SAFETY: the slot held this function; the title's own arguments.
        unsafe {
            std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize)>(reset)(
                this, extra,
            );
        }
        flashers().reset(this);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red, green, blue and a fourth byte, as the title keeps them.
    const RED: u32 = u32::from_le_bytes([0xff, 0, 0, 0xff]);
    const BLUE: u32 = u32::from_le_bytes([0, 0, 0xff, 0xff]);

    fn flasher(index: i32) -> Flasher {
        Flasher { index, durations: [857, 714, 0, 0, 0, 0, 0], colours: [RED, BLUE] }
    }

    #[test]
    fn durations_are_moved_as_the_title_moves_them() {
        assert_eq!(duration(15), 15);
        assert_eq!(duration(16), 15);
        assert_eq!(duration(174), 15);
        assert_eq!(duration(175), 335);
        assert_eq!(duration(334), 335);
        assert_eq!(duration(335), 335);
        assert_eq!(duration(714), 714);
    }

    #[test]
    fn a_police_flasher_at_a_chase_pace_is_a_chase() {
        assert!(flasher(0).police());
        assert_eq!(flasher(0).switch_ms(), Some(857));
        assert!(!flasher(0).chase(), "the player only wanted");
        assert!(flasher(1).chase());
        assert!(!flasher(-1).chase(), "off");
        assert!(!flasher(9).chase(), "no such duration");
        let other = Flasher { colours: [RED, RED], ..flasher(1) };
        assert!(!other.police() && !other.chase(), "not red and blue");
    }

    #[test]
    fn chases_start_when_the_pace_turns_fast_and_end_when_it_stops() {
        let mut flashers = Flashers::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert!(flashers.note(1, flasher(0), at(0)).is_some(), "a new flasher is logged");
        assert_eq!(flashers.chase(at(0)), Chase { on: false, wanted: true, starts: 0 });
        assert!(flashers.note(1, flasher(0), at(16)).is_none(), "nothing changed");
        let line = flashers.note(1, flasher(1), at(33)).expect("its index changed");
        assert!(line.contains("index 1 (714 ms a switch)") && line.ends_with(": a chase"), "{line}");
        assert_eq!(flashers.chase(at(33)), Chase { on: true, wanted: true, starts: 1 });
        flashers.note(1, flasher(1), at(50));
        assert_eq!(flashers.chase(at(50)).starts, 1, "the same chase");
        // Not updated for a while (a pause): off, and on again without a
        // new start.
        assert_eq!(flashers.chase(at(50) + STALE), Chase { on: false, wanted: false, starts: 1 });
        flashers.note(1, flasher(1), at(2000));
        assert_eq!(flashers.chase(at(2000)), Chase { on: true, wanted: true, starts: 1 });
        // Back to the slower pace: over; fast again: a second chase.
        flashers.note(1, flasher(0), at(2016));
        assert!(!flashers.chase(at(2016)).on);
        flashers.note(1, flasher(1), at(2033));
        assert_eq!(flashers.chase(at(2033)).starts, 2);
        // Reset by the title: over at once, and its next fast update starts
        // a third.
        flashers.reset(1);
        assert_eq!(flashers.chase(at(2034)), Chase { on: false, wanted: false, starts: 2 });
        flashers.note(1, flasher(1), at(2050));
        assert_eq!(flashers.chase(at(2050)), Chase { on: true, wanted: true, starts: 3 });
    }

    #[test]
    fn another_flasher_does_not_end_a_chase() {
        let mut flashers = Flashers::default();
        let now = Instant::now();
        flashers.note(1, flasher(1), now);
        let other = Flasher { colours: [RED, u32::from_le_bytes([0, 0xff, 0, 0xff])], ..flasher(0) };
        flashers.note(2, other, now);
        assert!(flashers.chase(now).on);
    }
}
