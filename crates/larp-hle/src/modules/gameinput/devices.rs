//! Which kind of pad is in each host slot, and which device the player used
//! last. With `LARP_PROMPTS=auto` the button prompts follow that device
//! (`larp_game::prompts::hook::show`): an Xbox pad the title's own
//! pictures, a PlayStation pad its symbols, the Steam Controller (2026) (and
//! the Steam Deck, which names its buttons the same way) L1/R1/L2/R2/L3/R3,
//! the keyboard and mouse key caps. A pad that goes while it was the one in
//! use hands the prompts to another pad still there, else to the keyboard,
//! so the prompts never stay on a pad that is gone.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

use larp_core::steampad::Family;
use larp_game::prompts::Style;

use super::PADS;

const NONE: u8 = 0xFF;

const fn encode(family: Option<Family>) -> u8 {
    match family {
        None => NONE,
        Some(Family::Xbox) => 0,
        Some(Family::PlayStation) => 1,
        Some(Family::SteamController2026) => 2,
        Some(Family::SteamController2015) => 3,
        Some(Family::SteamDeck) => 4,
        Some(Family::Other) => 5,
    }
}

const fn decode(code: u8) -> Option<Family> {
    match code {
        0 => Some(Family::Xbox),
        1 => Some(Family::PlayStation),
        2 => Some(Family::SteamController2026),
        3 => Some(Family::SteamController2015),
        4 => Some(Family::SteamDeck),
        5 => Some(Family::Other),
        _ => None,
    }
}

/// Per host slot, the family of the pad there, as its source last said.
static SLOT_FAMILY: [AtomicU8; PADS] = [const { AtomicU8::new(NONE) }; PADS];

/// Says what kind of pad is in `slot` (`None`: none).
pub(super) fn set_family(slot: usize, family: Option<Family>) {
    if let Some(at) = SLOT_FAMILY.get(slot) {
        let code = encode(family);
        if at.swap(code, Ordering::Relaxed) != code && family.is_some() {
            tracing::info!(slot, family = family.map_or("none", Family::name), "input: pad kind in slot");
        }
    }
}

/// The kind of pad in `slot`.
pub(super) fn family(slot: usize) -> Option<Family> {
    SLOT_FAMILY.get(slot).and_then(|at| decode(at.load(Ordering::Relaxed)))
}

/// Per host slot, the real device behind Steam Input's virtual pad there
/// (`super::steaminput`), as last asked.
static VIRTUAL_FAMILY: [AtomicU8; PADS] = [const { AtomicU8::new(NONE) }; PADS];

/// Records the real devices behind Steam Input's virtual pads.
pub(super) fn set_virtual(families: [Option<Family>; PADS]) {
    for (at, family) in VIRTUAL_FAMILY.iter().zip(families) {
        at.store(encode(family), Ordering::Relaxed);
    }
}

/// The real device behind Steam Input's virtual pad in `slot`, if one is there.
pub(super) fn virtual_family(slot: usize) -> Option<Family> {
    VIRTUAL_FAMILY.get(slot).and_then(|at| decode(at.load(Ordering::Relaxed)))
}

/// A device the player used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Used {
    Pad(usize),
    Keyboard,
}

/// The prompt style a family's buttons are named in; `None`: the title's own
/// (Xbox) pictures.
pub(super) fn style_of(family: Family) -> Option<Style> {
    match family {
        Family::PlayStation => Some(Style::PlayStation),
        // Valve names both pads' shoulders L1/R1, triggers L2/R2, stick clicks L3/R3.
        Family::SteamController2026 | Family::SteamDeck => Some(Style::SteamController),
        // The 2015 controller's are LB/RB/LT/RT, as an Xbox pad's.
        Family::Xbox | Family::SteamController2015 | Family::Other => None,
    }
}

/// The device used last and what the prompts were last asked to show.
#[derive(Debug, Default)]
pub(super) struct Follower {
    last: Option<Used>,
    /// Per slot, whether a pad was there at the last poll.
    present: [bool; PADS],
}

impl Follower {
    /// One poll's news: which slots have a pad and which of them pressed
    /// something, whether a key or mouse button was used, and whether keys
    /// drive the title (key caps are shown for the keyboard only then).
    /// The style to show now, when it changes (`Some(None)`: the title's
    /// own pictures).
    pub(super) fn poll(
        &mut self,
        present: [bool; PADS],
        pressed: [bool; PADS],
        families: [Option<Family>; PADS],
        keyboard: bool,
        keys_drive: bool,
    ) -> Option<Option<Style>> {
        let before = self.last;
        let style_of_used = |used: Option<Used>| -> Option<Option<Style>> {
            match used? {
                Used::Pad(slot) => Some(families[slot].and_then(style_of)),
                Used::Keyboard => keys_drive.then_some(Some(Style::KeyCaps)),
            }
        };
        let before_style = style_of_used(before);
        if let Some(slot) = (0..PADS).find(|&slot| pressed[slot] && present[slot]) {
            self.last = Some(Used::Pad(slot));
        } else if keyboard {
            self.last = Some(Used::Keyboard);
        } else if let Some(Used::Pad(slot)) = self.last
            && !present[slot]
        {
            // The pad in use went: another pad still there, else the keyboard.
            self.last = Some((0..PADS).find(|&s| present[s]).map_or(Used::Keyboard, Used::Pad));
        }
        self.present = present;
        let now = style_of_used(self.last);
        (now.is_some() && (now != before_style || self.last != before)).then_some(now).flatten()
    }
}

static FOLLOWER: Mutex<Follower> = Mutex::new(Follower {
    last: None,
    present: [false; PADS],
});

/// Feeds one poll to the follower and shows the style it asks for.
pub(super) fn follow(present: [bool; PADS], pressed: [bool; PADS], keyboard: bool, keys_drive: bool) {
    let families = std::array::from_fn(family);
    let wanted = FOLLOWER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .poll(present, pressed, families, keyboard, keys_drive);
    #[cfg(windows)]
    if let Some(style) = wanted
        && larp_game::prompts::hook::show(style)
    {
        tracing::info!(style = style.map_or("Xbox", Style::name), "prompts: following the device used");
    }
    #[cfg(not(windows))]
    let _ = wanted;
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO: [bool; PADS] = [false; PADS];
    const FAMILIES: [Option<Family>; PADS] =
        [Some(Family::SteamController2026), Some(Family::Xbox), Some(Family::PlayStation), None];

    fn one(slot: usize) -> [bool; PADS] {
        let mut at = NO;
        at[slot] = true;
        at
    }

    #[test]
    fn each_family_shows_its_own_names() {
        assert_eq!(style_of(Family::SteamController2026), Some(Style::SteamController));
        assert_eq!(style_of(Family::SteamDeck), Some(Style::SteamController));
        assert_eq!(style_of(Family::PlayStation), Some(Style::PlayStation));
        assert_eq!(style_of(Family::Xbox), None);
        assert_eq!(style_of(Family::SteamController2015), None);
        assert_eq!(style_of(Family::Other), None);
        for code in 0..=6u8 {
            assert_eq!(encode(decode(code)), if code == 6 { NONE } else { code });
        }
    }

    #[test]
    fn the_prompts_follow_the_device_pressed_last_and_change_only_when_it_does() {
        let mut follower = Follower::default();
        let present = [true, true, true, false];
        // Nothing used yet: nothing to change.
        assert_eq!(follower.poll(present, NO, FAMILIES, false, true), None);
        // The Steam Controller in slot 0.
        assert_eq!(follower.poll(present, one(0), FAMILIES, false, true), Some(Some(Style::SteamController)));
        // Held, or pressed again: no news.
        assert_eq!(follower.poll(present, one(0), FAMILIES, false, true), None);
        // The keyboard.
        assert_eq!(follower.poll(present, NO, FAMILIES, true, true), Some(Some(Style::KeyCaps)));
        // The Xbox pad, then the DualSense.
        assert_eq!(follower.poll(present, one(1), FAMILIES, false, true), Some(None));
        assert_eq!(follower.poll(present, one(2), FAMILIES, false, true), Some(Some(Style::PlayStation)));
        // A pad press wins over a key in the same poll.
        assert_eq!(follower.poll(present, one(0), FAMILIES, true, true), Some(Some(Style::SteamController)));
        // A press in an empty slot (a stale reading) counts for nothing.
        assert_eq!(follower.poll(present, one(3), FAMILIES, false, true), None);
    }

    #[test]
    fn keys_that_do_not_drive_the_title_do_not_bring_key_caps() {
        let mut follower = Follower::default();
        let present = [true, false, false, false];
        assert_eq!(follower.poll(present, one(0), FAMILIES, false, false), Some(Some(Style::SteamController)));
        assert_eq!(follower.poll(present, NO, FAMILIES, true, false), None);
    }

    #[test]
    fn a_pad_that_goes_while_in_use_hands_the_prompts_on_and_never_sticks() {
        let mut follower = Follower::default();
        let both = [true, true, false, false];
        assert_eq!(follower.poll(both, one(0), FAMILIES, false, true), Some(Some(Style::SteamController)));
        // The Steam Controller goes: the Xbox pad still there takes over.
        assert_eq!(follower.poll([false, true, false, false], NO, FAMILIES, false, true), Some(None));
        // It goes too: key caps.
        assert_eq!(follower.poll(NO, NO, FAMILIES, false, true), Some(Some(Style::KeyCaps)));
        // Back again: its first press brings its names back.
        assert_eq!(follower.poll(both, NO, FAMILIES, false, true), None);
        assert_eq!(follower.poll(both, one(0), FAMILIES, false, true), Some(Some(Style::SteamController)));
        // A pad that was not in use going changes nothing.
        assert_eq!(follower.poll([true, false, false, false], NO, FAMILIES, false, true), None);
    }
}
