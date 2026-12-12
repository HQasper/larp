//! Host pads through SDL3's gamepad API: XInput's pads, and those XInput
//! does not see, the DualShock 4 and the DualSense over USB and Bluetooth.
//! `SDL3.dll` is loaded at run time from the folder `LARP_SDL_PATH` names,
//! else from beside the executable; without it, or when SDL's gamepads do
//! not start, the pads come from XInput (`super::host`). The keyboard is
//! read as with XInput (`host::keys`).
//!
//! One thread owns SDL. It starts it, then every [`TICK`] updates the pads,
//! opens those that came and closes those that went, writes each slot's
//! state into a snapshot, and applies the motor speeds the title asked for.
//! [`Sdl::pad`] reads the snapshot and never calls SDL. Pads take the lowest
//! free slot in the order SDL lists them (the order they connected); a slot
//! is free again when its pad goes. A pad beyond the slots gets one when
//! one is free.
//!
//! SDL has no packet number: the thread counts the changes of each pad's
//! state it sees, and that count stands in for XInput's in the counters and
//! the edge lines ([`super::Packets`]): it rises by more than one between
//! two polls when the pad changed more than once between them.
//!
//! SDL's video subsystem is not started, so SDL makes no window to show;
//! its joystick code makes message-only windows, which no enumeration of
//! windows lists.
//!
//! A Steam Controller (2026) (SDL's `steam_triton` driver, SDL 3.4) gives
//! more than an Xbox pad: its grip buttons and gyro, and from SDL 3.4.10
//! its trackpads, their clicks, Grip Sense and the sticks' touch (as extra
//! buttons; SDL 3.6 moves the touches to its capacitive-sense API, used
//! when the DLL has it). Those go through `super::steamcontroller`; its
//! left trackpad click is not the View button another pad's touchpad is.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, SyncSender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use larp_core::steampad::{self, Family};

use super::ps5_trigger::Trigger;
use super::pcm::{self, PhoneStream};
use super::steamcontroller::{
    self, Extras, HapticRumble, HapticStats, LightLog, Lights, Mapper, PhoneBuzz, PhoneMode,
    PhoneSound, PoliceLights, Reader, Shade, SteadyEase, TriggerFeel, Whoop,
};
use super::tones::{self, PhoneVoice, Recorder, TonePort};
use crate::modules::soundtap;
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADS, Packets, PadState, RIGHT,
    RIGHT_SHOULDER, RIGHT_STICK, Rumbler, Source, UP, VIEW, X, Y, devices, haptics, host, lock,
    playstation, police, steaminput,
};

/// The thread's period. XInput is read at each poll (`super::POLL`, 8 ms);
/// a snapshot is at most this much older than SDL's state when a poll
/// reads it.
const TICK: Duration = Duration::from_millis(1);
/// How long the hub's start waits for SDL to start before it gives up on it.
const START_WAIT: Duration = Duration::from_secs(10);
/// SDL runs a rumble for a duration; the title, as XInput, sets a speed
/// that holds until the next. A speed is sent for this long and sent again
/// after [`RUMBLE_RESEND`] (SDL then only moves its end), so it holds until
/// the title changes it, and ends by itself should this thread stop.
const RUMBLE_HOLD_MS: u32 = 2000;
const RUMBLE_RESEND: Duration = Duration::from_secs(1);
/// A Steam Controller (2026)'s grips follow the title's haptic sounds: a new
/// speed goes out at most this often (SDL sends each as a report of its own)
/// and only when one grip's moved by at least [`RUMBLE_STEP`].
const RUMBLE_FOLLOW: Duration = Duration::from_millis(10);
const RUMBLE_STEP: u16 = 1024;
/// How often `play.log` says how far apart the haptic sounds and the grips
/// were (when anything sounded or rumbled).
const HAPTIC_REPORT: Duration = Duration::from_secs(30);
/// A chase starting again this soon after one ended gets no second whoop.
const WHOOP_AGAIN: Duration = Duration::from_secs(4);
/// The game's own sounds are kept (`soundtap`) this long after the police
/// flasher was last on: through the red pulse between chases, so a whoop as
/// they see the player again is kept too.
const TAP_AFTER: Duration = Duration::from_secs(30);
/// After a report the controller's light did not take, the next try.
const LIGHT_RETRY: Duration = Duration::from_millis(30);
/// Tries of a light report at once, 2 ms apart.
const LIGHT_TRIES: u32 = 3;

/// The device paths of the Steam Controllers (2026) whose light larp may
/// set, whether larp's colour is on now, and whether the light was given
/// back for good ([`lights_back`]).
static LIGHT_PATHS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LIGHT_ON: AtomicBool = AtomicBool::new(false);
static LIGHTS_CLOSED: AtomicBool = AtomicBool::new(false);

/// Sends a light report to `gamepad` through SDL, trying [`LIGHT_TRIES`]
/// times: over the Puck, with the phone's stream going, a feature report
/// is now and then not taken at once (SDL's driver for the 2015
/// controller tries its reports again too).
fn send_light(
    send: unsafe extern "C" fn(Gamepad, *const c_void, c_int) -> bool,
    gamepad: Gamepad,
    report: &[u8; 64],
) -> bool {
    for attempt in 0..LIGHT_TRIES {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        // SAFETY: an open gamepad and the report's 64 bytes.
        if unsafe { send(gamepad, report.as_ptr().cast(), report.len() as c_int) } {
            return true;
        }
    }
    false
}

/// When larp closes: gives each Steam Controller (2026)'s light back to it
/// (setting 37 off) if larp's colour is on, through a handle of larp's own
/// (SDL's thread is not asked: it may be gone), and keeps SDL's thread
/// from setting it again. Test D16 left the light blue after the game.
pub(super) fn lights_back() {
    LIGHTS_CLOSED.store(true, Ordering::Release);
    if !LIGHT_ON.swap(false, Ordering::AcqRel) {
        return;
    }
    let paths = LIGHT_PATHS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let report = steamcontroller::light_override_report(false);
    for path in paths {
        let sent = (0..5).any(|attempt| {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            tones::send_feature(&path, &report).is_ok()
        });
        tracing::info!(
            sent,
            "host pads: Steam Controller (2026): its own light again, as larp closes"
        );
    }
}
/// How many phone sounds `play.log` names one by one; later ones are only
/// counted in the 30-s line.
const PHONE_LOGS: u32 = 40;
/// Tone writes failing in a row before the phone's sounds go back to the speakers
/// (and the grips buzz while it rings instead).
const TONE_FAILS: u32 = 10;
/// A trigger at least this far down (of 32767) counts as down in the edge
/// lines: half way, as XInput's 128 of 255.
#[cfg(test)]
const TRIGGER_DOWN: i16 = 16384;

const SDL_INIT_GAMEPAD: u32 = 0x2000;

/// `SDL_GamepadButton` by position (south: Xbox A, PlayStation cross), and
/// our bit for it. Touchpad click (20) maps to `VIEW` alongside Back (4),
/// matching native PlayStation HID (`super::playstation`). Not given to the
/// title: guide, paddles, misc.
const BUTTONS: [(c_int, u32); 15] = [
    (0, A), // south
    (1, B), // east
    (2, X), // west
    (3, Y), // north
    (4, VIEW),
    (6, MENU), // start
    (7, LEFT_STICK),
    (8, RIGHT_STICK),
    (9, LEFT_SHOULDER),
    (10, RIGHT_SHOULDER),
    (11, UP),
    (12, DOWN),
    (13, LEFT),
    (14, RIGHT),
    (20, VIEW), // touchpad click
];
/// [`BUTTONS`] for a Steam Controller (2026): its left trackpad's click,
/// which SDL names the touchpad button, is the trackpad's
/// (`super::steamcontroller`), not View.
const STEAM_BUTTONS: [(c_int, u32); 14] = {
    let mut table = [(0, 0); 14];
    let mut at = 0;
    while at < 14 {
        table[at] = BUTTONS[at];
        at += 1;
    }
    table
};
const _: () = assert!(BUTTONS[14].0 == TOUCHPAD);

/// The Steam Controller (2026)'s own `SDL_GamepadButton`s (SDL 3.4.10 to
/// 3.5; SDL 3.4.0 to 3.4.8 name its grips only): grips R4, L4, R5, L5, the
/// left and right trackpad clicks, then the left and right sticks' touch
/// and the left and right grips' touch (Grip Sense).
const RIGHT_PADDLE1: c_int = 16;
const LEFT_PADDLE1: c_int = 17;
const RIGHT_PADDLE2: c_int = 18;
const LEFT_PADDLE2: c_int = 19;
const TOUCHPAD: c_int = 20;
const MISC2: c_int = 21;
const MISC3: c_int = 22;
const MISC4: c_int = 23;
const MISC5: c_int = 24;
const MISC6: c_int = 25;
/// The SDL version from which the touches are those buttons.
const TOUCH_BUTTONS_SINCE: c_int = 3_004_010;
/// `SDL_SensorType`'s gyroscope.
const SDL_SENSOR_GYRO: c_int = 2;
/// `SDL_GamepadCapSenseType` (SDL 3.6): left stick, right stick, left
/// grip, right grip.
const CAPSENSE: [c_int; 4] = [0, 1, 2, 3];

/// `SDL_GamepadAxis`: left x and y, right x and y, left and right trigger.
const AXES: usize = 6;

/// SDL's hints for a process that is not SDL's app, set before it starts
/// (`SDL_hints.h`).
const HINTS: [(&CStr, &CStr); 3] = [
    // SDL would set the system timer to 1 ms for the process: the title's
    // timing would then differ with SDL3.dll there or not.
    (c"SDL_TIMER_RESOLUTION", c"0"),
    // SDL would turn SIGINT and SIGTERM into a quit event nobody here reads
    // (documented for POSIX; set wherever).
    (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
    // The pads are read whatever window has focus, as XInput reads them;
    // focus is the layer's to judge (the keyboard's).
    (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"),
];

/// SDL's list of devices to leave alone, which Steam sets for a game it starts.
const IGNORE_DEVICES: &CStr = c"SDL_GAMECONTROLLER_IGNORE_DEVICES";
/// SDL's Steam Controller drivers (on unless set off).
const HIDAPI_STEAM: &CStr = c"SDL_JOYSTICK_HIDAPI_STEAM";
/// `SDL_HINT_OVERRIDE`: beats the environment variable of the same name.
const SDL_HINT_OVERRIDE: c_int = 2;

type Gamepad = *mut c_void;
type Export = unsafe extern "system" fn() -> isize;

/// The SDL functions used, with their signatures from SDL 3.4's headers.
macro_rules! api {
    ($($field:ident: $name:literal => $ty:ty,)*) => {
        struct Api {
            $($field: $ty,)*
        }

        impl Api {
            fn bind(find: impl Fn(&CStr) -> Result<Export, String>) -> Result<Api, String> {
                Ok(Api {
                    $($field: {
                        let f = find($name)?;
                        // SAFETY: SDL's export of that name, of that signature.
                        unsafe { std::mem::transmute::<Export, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

api! {
    get_version: c"SDL_GetVersion" => unsafe extern "C" fn() -> c_int,
    set_main_ready: c"SDL_SetMainReady" => unsafe extern "C" fn(),
    set_hint: c"SDL_SetHint" => unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    set_hint_with_priority: c"SDL_SetHintWithPriority" => unsafe extern "C" fn(*const c_char, *const c_char, c_int) -> bool,
    get_hint: c"SDL_GetHint" => unsafe extern "C" fn(*const c_char) -> *const c_char,
    init: c"SDL_Init" => unsafe extern "C" fn(u32) -> bool,
    quit: c"SDL_Quit" => unsafe extern "C" fn(),
    get_error: c"SDL_GetError" => unsafe extern "C" fn() -> *const c_char,
    free: c"SDL_free" => unsafe extern "C" fn(*mut c_void),
    set_joystick_events_enabled: c"SDL_SetJoystickEventsEnabled" => unsafe extern "C" fn(bool),
    set_gamepad_events_enabled: c"SDL_SetGamepadEventsEnabled" => unsafe extern "C" fn(bool),
    update_gamepads: c"SDL_UpdateGamepads" => unsafe extern "C" fn(),
    get_gamepads: c"SDL_GetGamepads" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    open_gamepad: c"SDL_OpenGamepad" => unsafe extern "C" fn(u32) -> Gamepad,
    close_gamepad: c"SDL_CloseGamepad" => unsafe extern "C" fn(Gamepad),
    gamepad_connected: c"SDL_GamepadConnected" => unsafe extern "C" fn(Gamepad) -> bool,
    get_gamepad_name: c"SDL_GetGamepadName" => unsafe extern "C" fn(Gamepad) -> *const c_char,
    get_gamepad_button: c"SDL_GetGamepadButton" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    get_gamepad_axis: c"SDL_GetGamepadAxis" => unsafe extern "C" fn(Gamepad, c_int) -> i16,
    rumble_gamepad: c"SDL_RumbleGamepad" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
    get_gamepad_vendor: c"SDL_GetGamepadVendor" => unsafe extern "C" fn(Gamepad) -> u16,
    get_gamepad_product: c"SDL_GetGamepadProduct" => unsafe extern "C" fn(Gamepad) -> u16,
    get_gamepad_vendor_for_id: c"SDL_GetGamepadVendorForID" => unsafe extern "C" fn(u32) -> u16,
    get_gamepad_product_for_id: c"SDL_GetGamepadProductForID" => unsafe extern "C" fn(u32) -> u16,
    gamepad_has_sensor: c"SDL_GamepadHasSensor" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    set_gamepad_sensor_enabled: c"SDL_SetGamepadSensorEnabled" => unsafe extern "C" fn(Gamepad, c_int, bool) -> bool,
    get_gamepad_sensor_data: c"SDL_GetGamepadSensorData" => unsafe extern "C" fn(Gamepad, c_int, *mut f32, c_int) -> bool,
    get_num_gamepad_touchpads: c"SDL_GetNumGamepadTouchpads" => unsafe extern "C" fn(Gamepad) -> c_int,
    get_gamepad_touchpad_finger: c"SDL_GetGamepadTouchpadFinger" => unsafe extern "C" fn(Gamepad, c_int, c_int, *mut bool, *mut f32, *mut f32, *mut f32) -> bool,
}

/// SDL functions newer than SDL 3.4: `None` in a DLL without them.
#[derive(Default)]
struct Newer {
    /// `SDL_GamepadHasCapSense`, `SDL_GetGamepadCapSense` (SDL 3.6).
    cap_sense: Option<(
        unsafe extern "C" fn(Gamepad, c_int) -> bool,
        unsafe extern "C" fn(Gamepad, c_int) -> bool,
    )>,
    /// `SDL_GetGamepadSteamHandle` (SDL 3.2): not 0 for a pad Steam Input
    /// emulates (SDL reads its handle from Steam's `SteamVirtualGamepadInfo`).
    steam_handle: Option<unsafe extern "C" fn(Gamepad) -> u64>,
    /// `SDL_GetGamepadPath` (SDL 3.2): the pad's device path, where a Steam
    /// Controller (2026)'s phone tones are written ([`TonePort`]); without
    /// it, the grips buzz instead.
    gamepad_path: Option<unsafe extern "C" fn(Gamepad) -> *const c_char>,
    /// `SDL_SendGamepadEffect` (SDL 3.2): a Steam Controller (2026) takes a
    /// 64-byte feature report through it, which sets its light's colour
    /// ([`steamcontroller::light_colour_report`]).
    send_effect: Option<unsafe extern "C" fn(Gamepad, *const c_void, c_int) -> bool>,
}

impl Api {
    /// `SDL3.dll` from `LARP_SDL_PATH`'s folder or the executable's, and its
    /// path.
    fn load() -> Result<(Api, Newer, PathBuf), String> {
        let path = dll_path()?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!(
                "SDL3.dll not loaded from {} ({}; LARP_SDL_PATH names its folder)",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let api = Api::bind(|name| {
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .ok_or_else(|| format!("{} has no {}", path.display(), name.to_string_lossy()))
        })?;
        // SAFETY: as above; each is SDL's export of that name, of that signature.
        let find = |name: &CStr| unsafe { GetProcAddress(module, name.as_ptr().cast()) };
        let newer = Newer {
            cap_sense: find(c"SDL_GamepadHasCapSense").zip(find(c"SDL_GetGamepadCapSense")).map(|(has, get)| {
                // SAFETY: SDL 3.6's exports of these names, of these signatures.
                unsafe {
                    (
                        std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad, c_int) -> bool>(has),
                        std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad, c_int) -> bool>(get),
                    )
                }
            }),
            steam_handle: find(c"SDL_GetGamepadSteamHandle").map(|f| {
                // SAFETY: SDL's export of this name, of this signature.
                unsafe { std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad) -> u64>(f) }
            }),
            gamepad_path: find(c"SDL_GetGamepadPath").map(|f| {
                // SAFETY: SDL's export of this name, of this signature.
                unsafe { std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad) -> *const c_char>(f) }
            }),
            send_effect: find(c"SDL_SendGamepadEffect").map(|f| {
                // SAFETY: SDL's export of this name, of this signature.
                unsafe {
                    std::mem::transmute::<
                        Export,
                        unsafe extern "C" fn(Gamepad, *const c_void, c_int) -> bool,
                    >(f)
                }
            }),
        };
        Ok((api, newer, path))
    }

    /// SDL's message for the last error on this thread.
    fn error(&self) -> String {
        // SAFETY: SDL's own string, valid until its next call on this thread.
        unsafe { text((self.get_error)()) }
    }

    /// The pads SDL lists now, in the order they connected; `None` when SDL
    /// fails to say.
    fn gamepads(&self) -> Option<Vec<u32>> {
        let mut count = 0;
        // SAFETY: room for the count.
        let list = unsafe { (self.get_gamepads)(&mut count) };
        if list.is_null() {
            return None;
        }
        // SAFETY: SDL's array of `count` ids, freed with SDL_free.
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        // SAFETY: as above.
        unsafe { (self.free)(list.cast()) };
        Some(ids)
    }
}

/// Where `SDL3.dll` is looked for: `LARP_SDL_PATH`'s folder, else the
/// executable's.
fn dll_path() -> Result<PathBuf, String> {
    let folder = match std::env::var_os("LARP_SDL_PATH").filter(|p| !p.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => std::env::current_exe()
            .map_err(|e| format!("no SDL3.dll: the executable's folder is not known ({e})"))?
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default(),
    };
    Ok(folder.join("SDL3.dll"))
}

/// Whether there is an `SDL3.dll` to load (it is not loaded here).
pub(super) fn dll_present() -> bool {
    dll_path().is_ok_and(|path| path.is_file())
}

/// A C string of SDL's, or "" for none.
///
/// # Safety
/// `s` is null or a terminated string.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        // SAFETY: the caller's.
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

/// When Steam starts a game, it names the devices it reads for the game in
/// SDL's ignore list, the Steam Controller (2026) among them, and SDL then
/// sees only Steam's emulated pad for it. For larp to read the controller
/// itself (`steam_reader = larp`), it comes off that list (an override, as
/// Steam's list is an environment variable, which beats a normal hint), and
/// Steam's emulated pad for it is left out ([`place`]). Steam may also have
/// SDL's Steam Controller drivers off; they go back on.
///
/// # Safety
/// On the thread that calls SDL, before `SDL_Init`.
unsafe fn unhide_steam_controller(api: &Api) {
    // SAFETY: the caller's; a terminated name.
    let list = unsafe { text((api.get_hint)(IGNORE_DEVICES.as_ptr())) };
    match steampad::ignore_list_without_steam_controller_2026(&list).and_then(|kept| Some((CString::new(kept.clone()).ok()?, kept))) {
        Some((value, kept)) => {
            // SAFETY: as above; a terminated value.
            let set = unsafe { (api.set_hint_with_priority)(IGNORE_DEVICES.as_ptr(), value.as_ptr(), SDL_HINT_OVERRIDE) };
            tracing::info!(
                steams = %list,
                now = %kept,
                set,
                "host pads: started by Steam: the Steam Controller (2026) is taken off SDL's ignore list, for larp to \
                 read it itself (steam_reader = larp)"
            );
        }
        None => tracing::info!(
            steams = %list,
            "host pads: started by Steam: SDL's ignore list does not name the Steam Controller (2026)"
        ),
    }
    // SAFETY: as above.
    let drivers = unsafe { text((api.get_hint)(HIDAPI_STEAM.as_ptr())) };
    if matches!(drivers.trim(), "0" | "false") {
        // SAFETY: as above.
        let set = unsafe { (api.set_hint_with_priority)(HIDAPI_STEAM.as_ptr(), c"1".as_ptr(), SDL_HINT_OVERRIDE) };
        tracing::info!(set, "host pads: started by Steam: SDL's Steam Controller drivers back on (Steam had them off)");
    }
}

/// Where a pad SDL just opened goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    /// A free slot.
    Slot(usize),
    /// The slot of Steam's emulated pad for the Steam Controller (2026),
    /// which the controller itself takes over.
    Replace(usize),
    /// Not used: Steam's emulated pad for a Steam Controller (2026) larp
    /// reads itself.
    LeaveOut,
    /// No slot free.
    Full,
}

/// Where a pad goes: `open` holds, per slot, the family of the pad there and
/// whether it is Steam's emulated one; `new` the same for the pad. With
/// `larp_reads` the Steam Controller (2026) itself wins over Steam's emulated
/// pad for it: it takes that pad's slot (so the title keeps its pad where it
/// was), and an emulated one coming after it is left out.
fn place(open: &[Option<(Family, bool)>; PADS], new: (Family, bool), larp_reads: bool) -> Placement {
    const IT: Family = Family::SteamController2026;
    if larp_reads && new.0 == IT {
        let (family, emulated) = new;
        if emulated && open.iter().flatten().any(|&(f, e)| f == family && !e) {
            return Placement::LeaveOut;
        }
        if !emulated && let Some(slot) = open.iter().position(|pad| *pad == Some((IT, true))) {
            return Placement::Replace(slot);
        }
    }
    open.iter().position(Option::is_none).map_or(Placement::Full, Placement::Slot)
}

/// A slot's pad as the poll reads it.
#[derive(Clone, Copy)]
struct Snapshot {
    state: PadState,
    /// What is down, in [`Packets`]' layout.
    down: u32,
    /// The changes of the slot's state the thread has seen.
    changes: u32,
    /// What kind of pad it is (by its USB ids).
    family: Family,
}

/// Between the thread and the source.
struct Shared {
    pads: Mutex<[Option<Snapshot>; PADS]>,
    /// The motor speeds the title asked for last per slot (low, high) that
    /// the thread has not sent yet.
    rumble: Mutex<[Option<(u16, u16)>; PADS]>,
}

/// The source: SDL's pads, the keyboard as with XInput.
pub(super) struct Sdl {
    shared: Arc<Shared>,
    packets: Packets,
}

impl Source for Sdl {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        let Some(pad) = lock(&self.shared.pads)[slot] else {
            self.packets.gone(slot);
            devices::set_family(slot, None);
            return None;
        };
        devices::set_family(slot, Some(pad.family));
        self.packets.read(slot, pad.changes, pad.down, &pad.state);
        Some(pad.state)
    }

    fn keys(&mut self) -> Vec<KeyState> {
        host::keys()
    }

    /// Leaves the speeds for the thread, which owns SDL.
    fn rumbler(&self) -> Rumbler {
        let shared = self.shared.clone();
        Box::new(move |slot, low, high| lock(&shared.rumble)[slot] = Some((low, high)))
    }
}

/// Starts SDL on a thread of its own and, once its gamepads run and the pads
/// there are open, the source over them; why not, when it does not start.
pub(super) fn start() -> Result<Box<dyn Source>, String> {
    let shared = Arc::new(Shared {
        pads: Mutex::new([None; PADS]),
        rumble: Mutex::new([None; PADS]),
    });
    // Unbuffered: a thread that starts after the wait gave up finds no one
    // to tell, and stops SDL.
    let (ready, started) = std::sync::mpsc::sync_channel(0);
    let theirs = shared.clone();
    std::thread::spawn(move || {
        larp_tracy::thread_name("gameinput: sdl");
        run(ready, &theirs);
    });
    match started.recv_timeout(START_WAIT) {
        Ok(Ok(what)) => {
            tracing::info!("host pads: from {what}");
            Ok(Box::new(Sdl {
                shared,
                packets: Packets::default(),
            }))
        }
        Ok(Err(why)) => Err(why),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "SDL's gamepads did not start within {} s",
            START_WAIT.as_secs()
        )),
        Err(RecvTimeoutError::Disconnected) => Err("SDL's thread ended before SDL started".into()),
    }
}

/// SDL loaded, its hints set and its gamepads started.
fn sdl(larp_reads: bool) -> Result<(Api, Newer, String), String> {
    let (api, newer, path) = Api::load()?;
    // SAFETY: SDL's functions, called on the one thread that calls SDL, with
    // terminated strings.
    unsafe {
        // SDL_Init refuses a process whose entry point is not SDL's without it.
        (api.set_main_ready)();
        for (name, value) in HINTS {
            (api.set_hint)(name.as_ptr(), value.as_ptr());
        }
        if larp_reads && steaminput::started_by_steam() {
            unhide_steam_controller(&api);
        }
        if !(api.init)(SDL_INIT_GAMEPAD) {
            let why = api.error();
            (api.quit)();
            return Err(format!("SDL's gamepads did not start: {why}"));
        }
        // Nothing reads SDL's events here: the state is read from the pads.
        (api.set_joystick_events_enabled)(false);
        (api.set_gamepad_events_enabled)(false);
    }
    // SAFETY: as above.
    let version = unsafe { (api.get_version)() };
    let what = format!(
        "SDL {}.{}.{} ({})",
        version / 1_000_000,
        version / 1000 % 1000,
        version % 1000,
        path.display()
    );
    Ok((api, newer, what))
}

/// A pad SDL opened, in a slot.
struct Pad {
    id: u32,
    gamepad: Gamepad,
    name: String,
    family: Family,
    /// Steam Input's emulated pad (SDL knows its Steam handle).
    emulated: bool,
    /// What the Steam Controller (2026) gives besides, for one.
    steam: Option<Steam>,
    /// The state last written to the snapshot.
    state: PadState,
    /// The motor speeds the title asked for last.
    asked: (u16, u16),
    /// The speeds being held (for a Steam Controller (2026), its grips'),
    /// and when they were last sent; none while the pad is still.
    rumble: Option<((u16, u16), Instant)>,
}

impl Pad {
    /// Whether larp sets this pad's light: a Steam Controller (2026) larp
    /// reads, of a firmware build whose light it knows.
    fn light(&self) -> bool {
        !self.emulated && self.steam.as_ref().is_some_and(|steam| steam.light)
    }
}

/// Whether `speeds` go out now, the pad holding `held` (sent when): when the
/// title asked for speeds this tick (`asked`, as XInput does each time), when
/// they stop, when a grip that follows the haptic sounds moved far enough
/// or stopped or started (and the last went out long enough ago), and again
/// after [`RUMBLE_RESEND`] so SDL holds them.
fn rumble_due(
    held: Option<((u16, u16), Instant)>,
    speeds: (u16, u16),
    asked: bool,
    now: Instant,
) -> bool {
    let Some((last, sent)) = held else {
        return asked || speeds != (0, 0);
    };
    let since = now.saturating_duration_since(sent);
    let moved = |was: u16, is: u16| was.abs_diff(is) >= RUMBLE_STEP || (was == 0) != (is == 0);
    asked
        || speeds == (0, 0)
        || ((moved(last.0, speeds.0) || moved(last.1, speeds.1)) && since >= RUMBLE_FOLLOW)
        || since >= RUMBLE_RESEND
}

/// How SDL says whether a grip or a stick is touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Touches {
    /// Its capacitive-sense API (SDL 3.6).
    CapSense,
    /// Buttons MISC3 to MISC6 (SDL 3.4.10 to 3.5).
    Buttons,
    /// Not at all (SDL 3.4.0 to 3.4.8).
    None,
}

/// A Steam Controller (2026) SDL reads.
struct Steam {
    mapper: Mapper,
    /// Its grips' rumble from the title's haptic sounds.
    haptic: HapticRumble,
    /// Its grips' feel of the title's trigger effects, and when it was last
    /// worked out.
    triggers: TriggerFeel,
    felt: Instant,
    /// The grips' steady rumble eased (`steam_rumble_steady`).
    steady: SteadyEase,
    gyro: bool,
    /// Whether its firmware is a build whose light larp sets
    /// ([`steamcontroller::LIGHT_FIRMWARE`]).
    light: bool,
    touchpads: c_int,
    touches: Touches,
    /// When it was last read.
    read: Instant,
}

impl Steam {
    /// Turns on what SDL can give of `gamepad` and says what that is.
    fn open(api: &Api, newer: &Newer, version: c_int, gamepad: Gamepad, slot: usize) -> Steam {
        // SAFETY: an open gamepad and SDL's sensor number.
        let gyro = unsafe {
            (api.gamepad_has_sensor)(gamepad, SDL_SENSOR_GYRO)
                && (api.set_gamepad_sensor_enabled)(gamepad, SDL_SENSOR_GYRO, true)
        };
        // SAFETY: an open gamepad.
        let touchpads = unsafe { (api.get_num_gamepad_touchpads)(gamepad) };
        let touches = match newer.cap_sense {
            // SAFETY: an open gamepad and SDL's capacitive-sense number.
            Some((has, _)) if unsafe { has(gamepad, CAPSENSE[2]) } => Touches::CapSense,
            Some(_) => Touches::None,
            None if version >= TOUCH_BUTTONS_SINCE => Touches::Buttons,
            None => Touches::None,
        };
        tracing::info!(
            slot,
            gyro,
            touchpads,
            ?touches,
            "host pads: Steam Controller (2026): its grips, trackpads and gyro are read (controls.ini steam_*)"
        );
        if steaminput::started_by_steam() {
            tracing::info!(
                "host pads: started by Steam: larp reads the controller itself (steam_reader = larp); Steam's layout for \
                 the game should send no keys or mouse moves (a plain gamepad layout), or the game gets them too"
            );
        } else if steaminput::steam_running() {
            tracing::warn!(
                "host pads: the Steam client is running and did not start this game: while its Desktop Layout \
                 is on, Steam also turns this controller's input into keys and mouse moves, which the game then \
                 reads twice (start the game from Steam, or quit Steam, or blank the Desktop Layout)"
            );
        }
        if touches == Touches::None {
            tracing::info!(
                "host pads: this SDL3.dll does not say when the grips or sticks are touched (SDL 3.4.10 or newer does): \
                 steam_gyro = grip or stick turns the gyro on while aiming (left trigger)"
            );
        }
        Steam {
            mapper: Mapper::default(),
            haptic: HapticRumble::default(),
            triggers: TriggerFeel::default(),
            felt: Instant::now(),
            steady: SteadyEase::default(),
            light: false,
            gyro,
            touchpads,
            touches,
            read: Instant::now(),
        }
    }

    /// The controller's extra controls now.
    fn extras(&self, api: &Api, newer: &Newer, gamepad: Gamepad) -> Extras {
        // SAFETY: an open gamepad and SDL's button numbers.
        let button = |button| unsafe { (api.get_gamepad_button)(gamepad, button) };
        let finger = |touchpad: c_int| -> Option<[f32; 2]> {
            if touchpad >= self.touchpads {
                return None;
            }
            let (mut down, mut x, mut y, mut pressure) = (false, 0.0, 0.0, 0.0);
            // SAFETY: an open gamepad, a touchpad it has, room for the answers.
            let read = unsafe {
                (api.get_gamepad_touchpad_finger)(gamepad, touchpad, 0, &mut down, &mut x, &mut y, &mut pressure)
            };
            (read && down).then_some([x, y])
        };
        let gyro = self.gyro.then(|| {
            let mut values = [0f32; 3];
            // SAFETY: an open gamepad, its gyro on, room for three values.
            let read = unsafe { (api.get_gamepad_sensor_data)(gamepad, SDL_SENSOR_GYRO, values.as_mut_ptr(), 3) };
            read.then_some(values)
        });
        let (stick_touch, grip_sense) = match (self.touches, newer.cap_sense) {
            (Touches::CapSense, Some((_, get))) => {
                // SAFETY: an open gamepad and SDL's capacitive-sense numbers.
                let touched = |kind| unsafe { get(gamepad, kind) };
                (Some([touched(CAPSENSE[0]), touched(CAPSENSE[1])]), Some([touched(CAPSENSE[2]), touched(CAPSENSE[3])]))
            }
            (Touches::Buttons, _) => (Some([button(MISC3), button(MISC4)]), Some([button(MISC5), button(MISC6)])),
            _ => (None, None),
        };
        Extras {
            grips: [button(LEFT_PADDLE1), button(RIGHT_PADDLE1), button(LEFT_PADDLE2), button(RIGHT_PADDLE2)],
            left_click: button(TOUCHPAD),
            right_click: button(MISC2),
            left_touch: finger(0),
            right_touch: finger(1),
            gyro: gyro.flatten(),
            grip_sense,
            stick_touch,
            in_vehicle: crate::vehicle::seat() != crate::vehicle::Seat::None,
            r2_notch: steamcontroller::resistance_start(playstation::steam_effects()[1]),
        }
    }
}

/// A pad's state as SDL gives it: our button bits, the axes.
#[derive(Clone, Copy, Default, PartialEq)]
struct Raw {
    buttons: u32,
    axes: [i16; AXES],
}

#[cfg(test)]
fn buttons_from(pressed: impl FnMut(c_int) -> bool) -> u32 {
    buttons_in(&BUTTONS, pressed)
}

fn buttons_in(table: &[(c_int, u32)], mut pressed: impl FnMut(c_int) -> bool) -> u32 {
    table
        .iter()
        .filter(|&&(button, _)| pressed(button))
        .fold(0, |all, (_, bit)| all | bit)
}

/// What is down in `state`, in [`Packets`]' layout: XInput's button bits,
/// the triggers past half way above them.
fn down_of(state: &PadState) -> u32 {
    u32::from(host::xinput_buttons(state.buttons))
        | u32::from(state.left_trigger >= 0.5) << 16
        | u32::from(state.right_trigger >= 0.5) << 17
}

impl Raw {
    /// The pad's buttons as `table` maps them, and its axes.
    fn read(api: &Api, gamepad: Gamepad, table: &[(c_int, u32)]) -> Raw {
        // SAFETY: an open gamepad and SDL's button and axis numbers.
        unsafe {
            Raw {
                buttons: buttons_in(table, |button| (api.get_gamepad_button)(gamepad, button)),
                axes: std::array::from_fn(|axis| (api.get_gamepad_axis)(gamepad, axis as c_int)),
            }
        }
    }

    /// Raw values, no dead zone, as XInput's (`host::convert`): sticks -1
    /// to 1 with up positive (SDL's y is positive down), triggers 0 to 1.
    fn state(&self) -> PadState {
        let [
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
        ] = self.axes.map(f32::from);
        let stick = |v: f32| (v / 32767.0).clamp(-1.0, 1.0);
        let trigger = |v: f32| (v / 32767.0).clamp(0.0, 1.0);
        PadState {
            buttons: self.buttons,
            left_trigger: trigger(left_trigger),
            right_trigger: trigger(right_trigger),
            left_x: stick(left_x),
            left_y: stick(-left_y),
            right_x: stick(right_x),
            right_y: stick(-right_y),
        }
    }

    /// What is down, in [`Packets`]' layout: XInput's button bits, the
    /// triggers past half way above them.
    #[cfg(test)]
    fn down(&self) -> u32 {
        u32::from(host::xinput_buttons(self.buttons))
            | u32::from(self.axes[4] >= TRIGGER_DOWN) << 16
            | u32::from(self.axes[5] >= TRIGGER_DOWN) << 17
    }
}

/// What the thread keeps across ticks.
struct Thread<'a> {
    api: Api,
    newer: Newer,
    /// SDL's version, as `SDL_GetVersion` gives it.
    version: c_int,
    /// The Steam Controller (2026) settings of `controls.ini`.
    steam_config: steamcontroller::Config,
    shared: &'a Shared,
    pads: [Option<Pad>; PADS],
    /// Per slot, the changes of its state seen, a pad coming counting as
    /// one: it only rises, whichever pad is in the slot.
    changes: [u32; PADS],
    /// Pads SDL did not open, not tried again while it lists them.
    refused: Vec<u32>,
    /// Whether larp reads a Steam Controller (2026) itself rather than
    /// Steam's emulated pad for it (`steam_reader`).
    larp_reads: bool,
    /// Steam's emulated pads left out while larp reads the controller
    /// itself, not opened again while SDL lists them (until it goes).
    left_out: Vec<u32>,
    /// SDL refused a rumble (said once).
    rumble_refused: bool,
    /// The title's haptic sounds for a Steam Controller (2026)'s grips:
    /// whether they are noted, when they were last taken, and whether they
    /// have reached the grips (said once).
    haptics_on: bool,
    haptics_taken: Instant,
    haptics_heard: bool,
    /// For `play.log`: the sounds and the grips since `stats_since`.
    haptic_stats: HapticStats,
    stats_since: Instant,
    /// Whether the title's trigger effects are taken for a Steam Controller
    /// (2026)'s grips, and whether a trigger has reached them (said once).
    triggers_on: bool,
    triggers_felt: bool,
    /// Whether the phone's sounds buzz a Steam Controller (2026)'s grips, the
    /// buzz, when it was last worked out, and the phone sounds named in
    /// `play.log` so far.
    phone_on: bool,
    phone: PhoneBuzz,
    phone_read: Instant,
    phone_logged: u32,
    /// The Steam Controller (2026) playing the phone's sounds as tones
    /// (`steam_phone_sound = tones`), or as sound (`audio`), when one does.
    phone_tones: Option<PhoneTones>,
    phone_audio: Option<PhoneAudio>,
    /// The title's police lights ([`PoliceLights`]) since `started`, its
    /// light bar's colours for `play.log`, the siren whoop playing and when
    /// it started, when the last chase ended, and the folder for the game's
    /// sound at chase starts (`LARP_PHONE_RECORD`'s) and how many are there.
    police: PoliceLights,
    started: Instant,
    light_log: LightLog,
    whoop: Option<(Whoop, Instant)>,
    chase_ended: Option<Instant>,
    tape_folder: Option<PathBuf>,
    tapes: u32,
    /// The game's own sounds (`soundtap`), kept while the player is wanted
    /// and for [`TAP_AFTER`] after: when the player was last, the list of
    /// them (`sounds.csv` beside the phone's recording) and how many were
    /// written down.
    wanted_at: Option<Instant>,
    sounds_csv: Option<std::io::BufWriter<std::fs::File>>,
    sounds_kept: u32,
    /// The controller's light ([`Thread::flush_light`]): the colour the
    /// police lights want on it (none: its own), the colour it shows and
    /// whether larp's colour is on (as the controller last took them), when
    /// to try again after a failed report and how many failed in a row,
    /// whether larp has set it at all, and whether SDL cannot (said once).
    led_want: Option<Shade>,
    led: Option<Shade>,
    led_override: bool,
    led_retry: Instant,
    led_fails: u32,
    led_used: bool,
    led_refused: bool,
}

/// A Steam Controller (2026) playing the phone's sounds as sound: the
/// stream's thread ([`PhoneStream`]).
struct PhoneAudio {
    slot: usize,
    stream: PhoneStream,
}

/// The phone's tones for the Steam Controller (2026) in `slot`, writing the
/// phone's sounds and the tones down where `LARP_PHONE_RECORD` says (a
/// `.wav` path; the tones go beside it as `.csv`).
fn phone_voice(slot: usize) -> PhoneVoice {
    let mut voice = PhoneVoice::new(haptics::PHONE_RATE);
    let Some(path) = std::env::var_os("LARP_PHONE_RECORD").filter(|path| !path.is_empty()) else {
        return voice;
    };
    let path = PathBuf::from(path);
    match Recorder::create(&path, haptics::PHONE_RATE) {
        Ok(recorder) => {
            voice.record(recorder);
            tracing::info!(
                slot,
                path = %path.display(),
                "host pads: Steam Controller (2026) phone: the phone's sounds and their tones are written down \
                 (LARP_PHONE_RECORD; the tones beside it as .csv, three minutes at most)"
            );
        }
        Err(e) => tracing::warn!(
            slot,
            path = %path.display(),
            error = %e,
            "host pads: Steam Controller (2026) phone: the phone's sounds cannot be written down (LARP_PHONE_RECORD)"
        ),
    }
    voice
}

/// A Steam Controller (2026) playing the phone's sounds ([`PhoneVoice`]).
struct PhoneTones {
    slot: usize,
    port: TonePort,
    voice: PhoneVoice,
    /// The `Pad` group's samples taken, not yet cut into pieces.
    audio: Vec<f32>,
    /// When the tones were last worked out.
    read: Instant,
    /// Writes failed in a row, and whether a tone went out (said once).
    failed: u32,
    played: bool,
}

/// The thread that owns SDL: starts it, tells `ready` how it went, then
/// ticks for as long as the process runs.
fn run(ready: SyncSender<Result<String, String>>, shared: &Shared) {
    let steam_config = steamcontroller::config();
    let larp_reads = steam_config.reader == Reader::Larp;
    let (api, newer, what) = match sdl(larp_reads) {
        Ok(started) => started,
        Err(why) => {
            let _ = ready.send(Err(why));
            return;
        }
    };
    // SAFETY: SDL's call, on its thread.
    let version = unsafe { (api.get_version)() };
    let mut thread = Thread {
        api,
        newer,
        version,
        steam_config,
        shared,
        pads: [const { None }; PADS],
        changes: [0; PADS],
        refused: Vec::new(),
        larp_reads,
        left_out: Vec::new(),
        rumble_refused: false,
        haptics_on: false,
        haptics_taken: Instant::now(),
        haptics_heard: false,
        haptic_stats: HapticStats::default(),
        stats_since: Instant::now(),
        triggers_on: false,
        triggers_felt: false,
        phone_on: false,
        phone: PhoneBuzz::default(),
        phone_read: Instant::now(),
        phone_logged: 0,
        phone_tones: None,
        phone_audio: None,
        police: PoliceLights::default(),
        started: Instant::now(),
        light_log: LightLog::default(),
        whoop: None,
        chase_ended: None,
        tape_folder: std::env::var_os("LARP_PHONE_RECORD")
            .filter(|path| !path.is_empty())
            .and_then(|path| PathBuf::from(path).parent().map(PathBuf::from)),
        tapes: 0,
        wanted_at: None,
        sounds_csv: None,
        sounds_kept: 0,
        led_want: None,
        led: None,
        led_override: false,
        led_retry: Instant::now(),
        led_fails: 0,
        led_used: false,
        led_refused: false,
    };
    // The first poll sees the pads there are.
    thread.tick();
    if ready.send(Ok(what)).is_err() {
        thread.stop();
        return;
    }
    loop {
        std::thread::sleep(TICK);
        thread.tick();
    }
}

impl Thread<'_> {
    fn tick(&mut self) {
        pump();
        // SAFETY: SDL's call, on its thread.
        unsafe { (self.api.update_gamepads)() };
        self.plug();
        self.read();
        self.rumble();
    }

    /// Closes the pads that went, opens those that came.
    fn plug(&mut self) {
        let Some(listed) = self.api.gamepads() else {
            return;
        };
        for slot in 0..PADS {
            let Some(pad) = &self.pads[slot] else {
                continue;
            };
            // SAFETY: an open gamepad.
            if listed.contains(&pad.id) && unsafe { (self.api.gamepad_connected)(pad.gamepad) } {
                continue;
            }
            tracing::info!(slot, family = pad.family.name(), "host pads: disconnected: {}", pad.name);
            if pad.family == Family::SteamController2026 && !pad.emulated {
                // Steam's emulated pad may stand in again.
                self.left_out.clear();
            }
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
            self.pads[slot] = None;
            lock(&self.shared.pads)[slot] = None;
            if self.phone_tones.as_ref().is_some_and(|tones| tones.slot == slot)
                || self.phone_audio.as_ref().is_some_and(|audio| audio.slot == slot)
            {
                self.stop_tones("its controller disconnected");
            }
            if self.pads.iter().flatten().all(|pad| pad.steam.is_none()) {
                if self.haptics_on {
                    self.haptics_on = false;
                    haptics::measure_peaks(false);
                }
                if self.triggers_on {
                    self.triggers_on = false;
                    playstation::steam_controller_effects(false);
                }
                self.phone_on = false;
                self.phone = PhoneBuzz::default();
            }
        }
        self.refused.retain(|id| listed.contains(id));
        self.left_out.retain(|id| listed.contains(id));
        for id in listed {
            if self.refused.contains(&id)
                || self.left_out.contains(&id)
                || self.pads.iter().flatten().any(|p| p.id == id)
            {
                continue;
            }
            if self.pads.iter().all(Option::is_some) {
                // Full: only the Steam Controller (2026) itself may come in,
                // in the slot of Steam's emulated pad for it.
                // SAFETY: an id SDL listed.
                let ids = unsafe {
                    ((self.api.get_gamepad_vendor_for_id)(id), (self.api.get_gamepad_product_for_id)(id))
                };
                let replaceable = self.larp_reads
                    && steampad::family(ids.0, ids.1) == Family::SteamController2026
                    && self.pads.iter().flatten().any(|p| p.family == Family::SteamController2026 && p.emulated);
                if !replaceable {
                    return;
                }
            }
            // SAFETY: an id SDL listed.
            let gamepad = unsafe { (self.api.open_gamepad)(id) };
            if gamepad.is_null() {
                tracing::warn!(
                    id,
                    "host pads: SDL did not open a pad, it is left out: {}",
                    self.api.error()
                );
                self.refused.push(id);
                continue;
            }
            // SAFETY: an open gamepad; its name or null, its ids.
            let (name, vendor, product) = unsafe {
                (
                    text((self.api.get_gamepad_name)(gamepad)),
                    (self.api.get_gamepad_vendor)(gamepad),
                    (self.api.get_gamepad_product)(gamepad),
                )
            };
            let family = steampad::family(vendor, product);
            // SAFETY: an open gamepad.
            let emulated = self.newer.steam_handle.is_some_and(|handle| unsafe { handle(gamepad) } != 0);
            let open = std::array::from_fn(|slot| self.pads[slot].as_ref().map(|p| (p.family, p.emulated)));
            let placement = place(&open, (family, emulated), self.larp_reads);
            let slot = match placement {
                Placement::Slot(slot) => slot,
                Placement::Replace(slot) => {
                    if let Some(old) = self.pads[slot].take() {
                        tracing::info!(
                            slot,
                            "host pads: Steam's emulated pad for the Steam Controller (2026) is left out: larp reads \
                             the controller itself (steam_reader = larp)"
                        );
                        // SAFETY: an open gamepad, closed once.
                        unsafe { (self.api.close_gamepad)(old.gamepad) };
                        self.left_out.push(old.id);
                    }
                    slot
                }
                Placement::LeaveOut | Placement::Full => {
                    if placement == Placement::LeaveOut {
                        tracing::info!(
                            "host pads: Steam's emulated pad for the Steam Controller (2026) is left out: larp reads \
                             the controller itself (steam_reader = larp)"
                        );
                        self.left_out.push(id);
                    }
                    // SAFETY: an open gamepad, closed once.
                    unsafe { (self.api.close_gamepad)(gamepad) };
                    continue;
                }
            };
            tracing::info!(
                slot,
                ids = format_args!("{vendor:04x}:{product:04x}"),
                family = family.name(),
                emulated,
                "host pads: connected: {name}"
            );
            let steam = match (family, emulated) {
                (Family::SteamController2026, false) => {
                    let mut steam =
                        Steam::open(&self.api, &self.newer, self.version, gamepad, slot);
                    steam.light = self.light_firmware(slot, gamepad);
                    self.hear_haptics(slot);
                    self.feel_triggers(slot);
                    self.feel_phone(slot, gamepad);
                    Some(steam)
                }
                (Family::SteamController2026, true) => {
                    if self.larp_reads {
                        tracing::info!(
                            slot,
                            "host pads: Steam Controller (2026) through Steam Input for now: SDL does not see the \
                             controller itself (yet); until it does, its rear buttons, trackpads and gyro do what the \
                             Steam Input layout makes of them"
                        );
                    } else {
                        tracing::info!(
                            slot,
                            "host pads: Steam Controller (2026) through Steam Input (steam_reader = steam): an \
                             emulated Xbox pad, its rear buttons, trackpads and gyro do what the Steam Input layout \
                             makes of them (larp's other steam_* settings do not apply)"
                        );
                    }
                    None
                }
                _ => None,
            };
            let mut pad = Pad {
                id,
                gamepad,
                name,
                family,
                emulated,
                steam,
                state: PadState::default(),
                asked: (0, 0),
                rumble: None,
            };
            let (state, _) = read_pad(&self.api, &self.newer, &self.steam_config, &mut pad);
            pad.state = state;
            let reconnected = pad.light() && self.led_used;
            self.pads[slot] = Some(pad);
            if reconnected {
                self.light_back(slot);
            }
            self.changes[slot] = self.changes[slot].wrapping_add(1);
            lock(&self.shared.pads)[slot] = Some(Snapshot {
                state,
                down: down_of(&state),
                changes: self.changes[slot],
                family,
            });
        }
    }

    /// The open pads' states into the snapshot.
    fn read(&mut self) {
        let mut changed = [None; PADS];
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let (state, turn) = read_pad(&self.api, &self.newer, &self.steam_config, pad);
            if turn.heading != 0.0 || turn.pitch != 0.0 {
                crate::mousehook::add_turn(turn.heading, turn.pitch);
            }
            if state != pad.state {
                pad.state = state;
                self.changes[slot] = self.changes[slot].wrapping_add(1);
                changed[slot] = Some(Snapshot {
                    state,
                    down: down_of(&state),
                    changes: self.changes[slot],
                    family: pad.family,
                });
            }
        }
        if changed.iter().any(Option::is_some) {
            let mut snapshot = lock(&self.shared.pads);
            for (slot, pad) in changed.into_iter().enumerate() {
                if pad.is_some() {
                    snapshot[slot] = pad;
                }
            }
        }
    }

    /// Starts noting the title's haptic sounds for the Steam Controller
    /// (2026) in `slot`, when `steam_rumble_source` wants them, and says how.
    fn hear_haptics(&mut self, slot: usize) {
        if !self.steam_config.wants_haptics() {
            tracing::info!(
                slot,
                "host pads: Steam Controller (2026) rumble: the game's rumble (steam_rumble_source = game)"
            );
            return;
        }
        if haptics::measure_peaks(true) {
            self.haptics_on = true;
            tracing::info!(
                slot,
                source = ?self.steam_config.rumble_source,
                "host pads: Steam Controller (2026) rumble: the game's haptic sounds too, each grip its own side \
                 (steam_rumble_source)"
            );
        } else {
            haptics::measure_peaks(false);
            tracing::warn!(
                slot,
                "host pads: Steam Controller (2026) rumble: the game's haptic sounds cannot be heard (no mixer hook: \
                 LARP_DS_HAPTICS=0, LARP_DUALSENSE=0 or another build); the grips get the game's rumble alone"
            );
        }
    }

    /// Starts taking the title's trigger effects for the Steam Controller
    /// (2026) in `slot`, when `steam_trigger_feel` or `steam_trigger_hold`
    /// wants them, and says how.
    fn feel_triggers(&mut self, slot: usize) {
        if self.triggers_on || !self.steam_config.wants_triggers() {
            return;
        }
        self.triggers_on = true;
        if playstation::steam_controller_effects(true) {
            tracing::info!(
                slot,
                feel = self.steam_config.trigger_feel,
                hold = self.steam_config.trigger_hold,
                "host pads: Steam Controller (2026) triggers: the game's trigger effects (the PS5's adaptive \
                 triggers) and trigger rumble in the grips, each trigger its own grip (steam_trigger_feel, \
                 steam_trigger_hold)"
            );
        } else {
            tracing::info!(
                slot,
                "host pads: Steam Controller (2026) triggers: the game's trigger effects cannot be taken (no \
                 trigger hook: LARP_DS_TRIGGERS=0, LARP_DUALSENSE=0 or another build); the grips get the game's \
                 trigger rumble alone"
            );
        }
    }

    /// Plays the phone's sounds on the Steam Controller (2026) in `slot`
    /// (`gamepad`) as `steam_phone` says: as tones, instead of on the speakers; or
    /// on the speakers, the grips buzzing while it rings; and says how.
    fn feel_phone(&mut self, slot: usize, gamepad: Gamepad) {
        let config = self.steam_config;
        if self.phone_on || config.phone == PhoneMode::Off || config.phone_volume <= 0.0 {
            return;
        }
        if haptics::take_phone_sound().is_none() {
            tracing::info!(
                slot,
                "host pads: Steam Controller (2026) phone: the phone's sounds cannot be told apart (no route \
                 hook: LARP_DS_HAPTICS=0, LARP_DUALSENSE=0 or another build); they stay on the speakers, no buzz"
            );
            return;
        }
        self.phone_on = true;
        self.phone_read = Instant::now();
        if config.phone.tones() {
            let speakers = config.phone == PhoneMode::Both;
            match self.open_tones(gamepad) {
                Ok((port, path)) if haptics::steam_phone(true, speakers) => {
                    if config.phone_sound == PhoneSound::Audio {
                        if port.output_length() >= pcm::REPORT_BYTES {
                            self.stream_phone(slot, gamepad, port, &path, speakers);
                            if self.phone_audio.is_some() {
                                return;
                            }
                            haptics::steam_phone(false, false);
                            // The buzz, below.
                            tracing::info!(
                                slot,
                                volume = config.phone_volume,
                                "host pads: Steam Controller (2026) phone: the grips buzz while the phone rings (the \
                                 sounds stay on the speakers) (steam_phone, steam_phone_volume)"
                            );
                            return;
                        }
                        tracing::info!(
                            slot,
                            length = port.output_length(),
                            "host pads: Steam Controller (2026) phone: no stream, the device's output reports are too \
                             short; tones instead"
                        );
                    }
                    tracing::info!(
                        slot,
                        volume = config.phone_volume,
                        speakers,
                        path = %path,
                        "host pads: Steam Controller (2026) phone: the controller plays the phone's sounds (route 6, \
                         a DualSense's speaker's on the PS5) as tones in its haptics, and with speakers=true they \
                         stay on the speakers too (steam_phone, steam_phone_volume)"
                    );
                    self.phone_tones = Some(PhoneTones {
                        slot,
                        port,
                        voice: phone_voice(slot),
                        audio: Vec::new(),
                        read: Instant::now(),
                        failed: 0,
                        played: false,
                    });
                    return;
                }
                Ok(_) => {
                    haptics::steam_phone(false, false);
                    tracing::info!(
                        slot,
                        "host pads: Steam Controller (2026) phone: no tones, the phone's sounds cannot be sent to \
                         the controller (no route hook)"
                    );
                }
                Err(why) => {
                    tracing::info!(slot, "host pads: Steam Controller (2026) phone: no tones, {why}");
                }
            }
        }
        tracing::info!(
            slot,
            volume = config.phone_volume,
            "host pads: Steam Controller (2026) phone: the grips buzz while the phone rings (the sounds the PS5 \
             plays on a DualSense's speaker, route 6; they stay on the speakers) (steam_phone, steam_phone_volume)"
        );
    }

    /// Starts streaming the phone's sounds to the Steam Controller (2026) in
    /// `slot` (`gamepad`, its device open as `port` at `path`), in the format
    /// its connection takes ([`pcm::Format::for_product`]) at the rate
    /// `steam_phone_rate` asks for, written down
    /// where `LARP_PHONE_RECORD` says; says how. `phone_audio` stays empty if
    /// its thread does not start.
    fn stream_phone(
        &mut self,
        slot: usize,
        gamepad: Gamepad,
        port: TonePort,
        path: &str,
        speakers: bool,
    ) {
        let volume = self.steam_config.phone_volume;
        // SAFETY: an open gamepad.
        let product = unsafe { (self.api.get_gamepad_product)(gamepad) };
        let format = pcm::Format::for_product(product).at(self.steam_config.phone_rate);
        let record = std::env::var_os("LARP_PHONE_RECORD")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        match PhoneStream::start(port, format, volume, record, slot) {
            Ok(stream) => {
                tracing::info!(
                    slot,
                    volume,
                    speakers,
                    product = format_args!("{product:#06x}"),
                    format = format.name(),
                    path = %path,
                    "host pads: Steam Controller (2026) phone: the controller plays the phone's sounds (route 6, a \
                     DualSense's speaker's on the PS5) as sound in its haptics (a PCM stream), and with speakers=true \
                     they stay on the speakers too (steam_phone, steam_phone_sound, steam_phone_volume, \
                     steam_phone_rate)"
                );
                self.phone_audio = Some(PhoneAudio { slot, stream });
            }
            Err(e) => tracing::warn!(
                slot,
                error = %e,
                "host pads: Steam Controller (2026) phone: no stream, its thread did not start"
            ),
        }
    }

    /// `gamepad`'s device opened for tones ([`TonePort`]), and its path.
    fn open_tones(&self, gamepad: Gamepad) -> Result<(TonePort, String), String> {
        let path_of = self.newer.gamepad_path.ok_or("SDL has no SDL_GetGamepadPath")?;
        // SAFETY: an open gamepad; SDL's string or null, read at once.
        let path = unsafe { text(path_of(gamepad)) };
        if path.is_empty() {
            return Err(format!("SDL gives no device path for the controller ({})", self.api.error()));
        }
        match TonePort::open(&path) {
            Ok(port) => Ok((port, path)),
            Err(why) => Err(format!("the controller's device cannot take tones: {why} ({path})")),
        }
    }

    /// Plays the phone's sounds as tones, when a Steam Controller (2026)
    /// does ([`PhoneVoice`]), and stops after [`TONE_FAILS`] failed writes
    /// in a row.
    fn play_tones(&mut self, now: Instant) {
        if let Some(audio) = &mut self.phone_audio {
            if let Some(why) = audio.stream.ended() {
                let slot = audio.slot;
                self.phone_audio = None;
                haptics::steam_phone(false, false);
                tracing::info!(
                    slot,
                    "host pads: Steam Controller (2026) phone: no more stream, {why}; the phone's sounds are on the \
                     speakers again, and the grips buzz while it rings"
                );
            }
            return;
        }
        let Some(tones) = &mut self.phone_tones else {
            return;
        };
        haptics::take_phone_audio(&mut tones.audio);
        tones.voice.push(&tones.audio, self.steam_config.phone_volume);
        tones.audio.clear();
        let since = std::mem::replace(&mut tones.read, now);
        let Some(tone) = tones.voice.next(now.saturating_duration_since(since).as_secs_f32()) else {
            return;
        };
        if tones.port.tone(tone.gain_db, tone.hz, tones::VOICE_HOLD_MS) {
            tones.failed = 0;
            self.haptic_stats.note_tone(tone.gain_db);
            if !tones.played {
                tones.played = true;
                tracing::info!(
                    slot = tones.slot,
                    hz = tone.hz,
                    gain_db = tone.gain_db,
                    "host pads: the phone's first tone went to the Steam Controller (2026)"
                );
            }
        } else {
            tones.failed += 1;
            if tones.failed >= TONE_FAILS {
                self.stop_tones("its device took no tone 10 times in a row");
            }
        }
    }

    /// Stops the phone's tones (`why`): its sounds go back to the speakers, and
    /// the grips buzz while it rings instead.
    fn stop_tones(&mut self, why: &str) {
        if let Some(audio) = self.phone_audio.take() {
            audio.stream.stop();
            haptics::steam_phone(false, false);
            tracing::info!(
                slot = audio.slot,
                "host pads: Steam Controller (2026) phone: no more stream, {why}; the phone's sounds are on the speakers \
                 again"
            );
        }
        if let Some(tones) = self.phone_tones.take() {
            haptics::steam_phone(false, false);
            tracing::info!(
                slot = tones.slot,
                "host pads: Steam Controller (2026) phone: no more tones, {why}; the phone's sounds are on the speakers \
                 again"
            );
        }
    }

    /// The phone's buzz now (0 to 1; 0 while the controller plays the
    /// phone's tones), noting and naming a phone sound that ended
    /// ([`PhoneBuzz`]).
    fn phone_buzz(&mut self, now: Instant) -> f32 {
        if !self.phone_on {
            return 0.0;
        }
        let seen = haptics::take_phone_sound().unwrap_or(false);
        let since = std::mem::replace(&mut self.phone_read, now);
        let dt = now.saturating_duration_since(since).as_secs_f32();
        let (buzz, ended) = self.phone.update(seen, dt);
        let tones = self.phone_tones.is_some() || self.phone_audio.is_some();
        if let Some(seconds) = ended {
            self.haptic_stats.note_phone(seconds);
            if self.phone_logged < PHONE_LOGS {
                self.phone_logged += 1;
                tracing::info!(
                    seconds,
                    buzzed = !tones && seconds >= steamcontroller::PHONE_START,
                    tones,
                    "host pads: a phone sound (route 6, the PS5's pad speaker) ended"
                );
            }
        }
        if tones { 0.0 } else { buzz }
    }

    /// Sends the speeds the title asked for, and again those held (a request
    /// for an empty slot is dropped, as XInput's fails); 0, 0 stops. A Steam
    /// Controller (2026) gets them spread over both grips and at the
    /// strength `controls.ini` asks for ([`steamcontroller::Config::rumble`]),
    /// and, as `steam_rumble_source` says, each grip the title's haptic
    /// sounds of its side ([`steamcontroller::Config::grip_rumble`]), and
    /// each grip its trigger's effects ([`TriggerFeel`]) and the phone's buzz
    /// ([`PhoneBuzz`]).
    fn rumble(&mut self) {
        let asked = std::mem::take(&mut *lock(&self.shared.rumble));
        let now = Instant::now();
        let (peaks, dt) = if self.haptics_on {
            let (peaks, frames) = haptics::take_peaks();
            if !self.haptics_heard && (peaks[0] > 0.0 || peaks[1] > 0.0) {
                self.haptics_heard = true;
                tracing::info!(
                    left = peaks[0],
                    right = peaks[1],
                    frames,
                    "host pads: the game's haptic sounds reach the Steam Controller (2026)'s grips"
                );
            }
            let dt = now.saturating_duration_since(self.haptics_taken).as_secs_f32();
            self.haptics_taken = now;
            self.haptic_stats.note_peaks(peaks);
            (peaks, dt)
        } else {
            ([0.0; 2], 0.0)
        };
        let effects =
            if self.triggers_on { playstation::steam_effects() } else { [Trigger::Off; 2] };
        let feel_on = self.steam_config.trigger_feel > 0.0;
        let driving = crate::vehicle::seat() != crate::vehicle::Seat::None;
        self.play_tones(now);
        self.police(now, driving);
        let buzz = self.phone_buzz(now);
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            if let Some(speeds) = asked[slot] {
                pad.asked = speeds;
            }
            let (low, high) = match &mut pad.steam {
                Some(steam) => {
                    let haptic =
                        if self.haptics_on { steam.haptic.update(peaks, dt) } else { [0.0; 2] };
                    let levels = if feel_on { super::trigger_levels(slot) } else { [0.0; 2] };
                    let since = std::mem::replace(&mut steam.felt, now);
                    let felt = now.saturating_duration_since(since).as_secs_f32();
                    let pulls = [pad.state.left_trigger, pad.state.right_trigger];
                    self.haptic_stats.note_motors(levels, driving);
                    let (triggers, clicks) =
                        steam.triggers.update(effects, pulls, levels, driving, felt);
                    if !self.triggers_felt && feel_on && triggers != [0.0; 2] {
                        self.triggers_felt = true;
                        tracing::info!(
                            slot,
                            left = triggers[0],
                            right = triggers[1],
                            effects = ?effects,
                            "host pads: the game's triggers reach the Steam Controller (2026)'s grips"
                        );
                    }
                    let game = self.steam_config.vehicle(pad.asked, driving);
                    // In a vehicle, balanced by `steam_vehicle_balance`.
                    let config = self.steam_config.balanced_for(driving);
                    let mixed = config.grips(game, haptic, triggers, buzz, self.haptics_on);
                    let grips = steam.steady.update(mixed, self.steam_config.rumble_steady, felt);
                    if self.haptics_on {
                        self.haptic_stats.note_grips(grips);
                    }
                    self.haptic_stats.note_clicks(clicks);
                    self.haptic_stats.note_game(pad.asked);
                    self.haptic_stats.note_steady(mixed, grips);
                    grips
                }
                None => pad.asked,
            };
            if !rumble_due(pad.rumble, (low, high), asked[slot].is_some(), now) {
                continue;
            }
            let stop = (low, high) == (0, 0);
            // SAFETY: an open gamepad.
            let sent = unsafe {
                (self.api.rumble_gamepad)(
                    pad.gamepad,
                    low,
                    high,
                    if stop { 0 } else { RUMBLE_HOLD_MS },
                )
            };
            if !sent && !self.rumble_refused {
                self.rumble_refused = true;
                tracing::warn!(
                    slot,
                    "host pads: SDL refused a rumble, the pad stays still: {}",
                    self.api.error()
                );
            }
            pad.rumble = (!stop).then_some(((low, high), now));
        }
        let reporting = self.haptics_on || self.triggers_on || self.phone_on;
        if reporting && now.saturating_duration_since(self.stats_since) >= HAPTIC_REPORT {
            self.stats_since = now;
            if let Some(seen) = self.haptic_stats.take() {
                tracing::info!("host pads: haptic sounds, last 30 s: {seen}");
            }
            if let Some(seen) = self.light_log.take() {
                tracing::info!("host pads: the game's light bar, last 30 s: {seen}");
            }
            let (frames, peak) = haptics::take_radio_stats();
            if frames > 0 {
                tracing::info!(
                    frames,
                    loudest_dbfs = format_args!("{:.1}", 20.0 * peak.max(1e-6).log10()),
                    "host pads: police radio to the Steam Controller (2026), last 30 s"
                );
            }
        }
    }

    /// The police, for a Steam Controller (2026): its light red and blue in
    /// a chase (`steam_police_light`), a siren whoop on it as one starts
    /// (`steam_police_siren`), and the scanner's radio on it in one as
    /// `steam_police_radio` says. A chase is the title's own where its light
    /// bar flasher is read (`police`), else found from the light bar's pace.
    fn police(&mut self, now: Instant, driving: bool) {
        if !self.pads.iter().flatten().any(|pad| pad.steam.is_some()) {
            return;
        }
        let config = self.steam_config;
        let colour = playstation::title_lightbar();
        let since = now.saturating_duration_since(self.started).as_secs_f64();
        self.light_log.note(since, colour);
        let game = police::chase(now);
        let lights = match game {
            Some(chase) => self.police.follow(since, colour, chase.on, chase.starts),
            None => self.police.update(since, colour),
        };
        // The radio only in a chase (test D17: "only when I am wanted with
        // the red and blue light").
        let radio = self.phone_audio.is_some()
            && config.police_radio.wants(driving)
            && self.police.chasing();
        haptics::police_radio(radio, config.police_volume);
        haptics::chase_tape(self.tape_folder.is_some() && self.phone_audio.is_some());
        if game.is_some_and(|chase| chase.wanted) {
            self.wanted_at = Some(now);
        }
        soundtap::arm(
            self.tape_folder.is_some()
                && self.wanted_at.is_some_and(|at| now.saturating_duration_since(at) < TAP_AFTER),
        );
        // A chase that starts again within WHOOP_AGAIN of the last one's end
        // (a hitch of the game, most likely) gets no second whoop.
        let again =
            self.chase_ended.is_some_and(|at| now.saturating_duration_since(at) < WHOOP_AGAIN);
        let siren = config.police_siren
            && config.police_volume > 0.0
            && self.phone_audio.is_some()
            && !again;
        let by = if game.is_some() { "the game's flasher" } else { "the light bar's pace" };
        match lights {
            Lights::Start(_) => {
                tracing::info!(
                    by,
                    switch_s = format_args!("{:.2}", self.police.period().unwrap_or(0.0)),
                    siren,
                    light = config.police_light,
                    "host pads: police lights: a chase started"
                );
                if siren {
                    self.whoop = Some((Whoop::new(haptics::PHONE_RATE), now));
                }
                haptics::mark_chase_start();
            }
            Lights::End => {
                self.chase_ended = Some(now);
                tracing::info!(
                    by,
                    switch_s = format_args!("{:.2}", self.police.period().unwrap_or(0.0)),
                    "host pads: police lights: the chase ended"
                );
            }
            Lights::Same | Lights::Switch(_) => {}
        }
        if config.police_light {
            match lights {
                Lights::Start(shade) | Lights::Switch(shade) if shade != Shade::Other => {
                    self.led_want = Some(shade);
                }
                // Its own light again at once (test D17: after the chase it
                // took "a little while" to be white again).
                Lights::End => self.led_want = None,
                _ => {}
            }
        }
        self.flush_light(now);
        self.write_tapes();
        self.write_sounds();
        let mut ended = false;
        if let Some((whoop, since)) = &mut self.whoop {
            let rate = f64::from(haptics::PHONE_RATE);
            let due = (now.saturating_duration_since(*since).as_secs_f64() * rate) as usize;
            let mut samples = Vec::new();
            let count = due.saturating_sub(whoop.made());
            ended = !whoop.fill(count, config.police_volume, &mut samples);
            haptics::add_police_audio(&samples);
        }
        if ended {
            self.whoop = None;
        }
    }

    /// Writes the game's own sounds that ended down (`soundtap`): a line each
    /// in `sounds.csv` (when it began, Unix seconds; its fingerprint;
    /// channels; seconds; whether it played on past 5 s; its file), and the
    /// first 2 s of each short one (under 3 s) the first time, one channel at
    /// 24 kHz, as `sounds/<fingerprint>.wav`.
    fn write_sounds(&mut self) {
        let Some(folder) = &self.tape_folder else {
            return;
        };
        let sounds = soundtap::take();
        if sounds.is_empty() {
            return;
        }
        if self.sounds_csv.is_none() {
            let created = std::fs::create_dir_all(folder.join("sounds"))
                .and_then(|()| std::fs::File::create(folder.join("sounds.csv")));
            match created {
                Ok(file) => {
                    let mut csv = std::io::BufWriter::new(file);
                    let header = b"began_unix_s,fingerprint,channels,seconds,long,file\r\n";
                    let _ = csv.write_all(header);
                    self.sounds_csv = Some(csv);
                    tracing::info!(
                        folder = %folder.display(),
                        "host pads: police lights: the game's own sounds while the player is \
                         wanted are written down (sounds.csv, sounds\\)"
                    );
                }
                Err(e) => {
                    tracing::warn!(error = %e, "host pads: the game's sounds cannot be written");
                    self.tape_folder = None;
                    return;
                }
            }
        }
        let Some(csv) = &mut self.sounds_csv else {
            return;
        };
        for sound in sounds {
            let began = sound
                .began
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |since| since.as_secs_f64());
            let name = format!("{:016x}", sound.fingerprint);
            let mut file = String::new();
            if let Some(samples) = sound.samples.filter(|_| !sound.long && sound.seconds < 3.0) {
                let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
                let mut bytes = tones::wav_header(soundtap::RATE, data.len() as u32).to_vec();
                bytes.extend_from_slice(&data);
                file = format!("sounds\\{name}.wav");
                let path = folder.join("sounds").join(format!("{name}.wav"));
                if std::fs::write(path, bytes).is_ok() {
                    self.sounds_kept += 1;
                } else {
                    file.clear();
                }
            }
            let _ = write!(
                csv,
                "{began:.3},{name},{},{:.3},{},{file}\r\n",
                sound.channels,
                sound.seconds,
                u8::from(sound.long)
            );
        }
        let _ = csv.flush();
    }

    /// Writes the game's sound kept around chase starts beside the phone's
    /// recording, as `chase-start-1.wav` and on ([`haptics::take_chase_tapes`]).
    fn write_tapes(&mut self) {
        let Some(folder) = &self.tape_folder else {
            return;
        };
        for samples in haptics::take_chase_tapes() {
            self.tapes += 1;
            let path = folder.join(format!("chase-start-{}.wav", self.tapes));
            let data: Vec<u8> = samples
                .iter()
                .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
                .collect();
            let mut bytes = tones::wav_header(haptics::PHONE_RATE, data.len() as u32).to_vec();
            bytes.extend_from_slice(&data);
            match std::fs::write(&path, bytes) {
                Ok(()) => tracing::info!(
                    path = %path.display(),
                    start_s = haptics::TAPE_LEAD_S,
                    "host pads: police lights: the game's own sound around the chase's start \
                     written down (its main mix; the start at start_s)"
                ),
                Err(e) => tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "host pads: police lights: the game's sound around the chase's start could not \
                     be written"
                ),
            }
        }
    }

    /// Whether the Steam Controller (2026) in `slot` has a firmware build whose
    /// light larp sets ([`steamcontroller::LIGHT_FIRMWARE`]), read from its
    /// attributes when it connects (with `steam_police_light` on).
    fn light_firmware(&self, slot: usize, gamepad: Gamepad) -> bool {
        if !self.steam_config.police_light {
            return false;
        }
        let Some(path_of) = self.newer.gamepad_path else {
            tracing::info!(
                slot,
                "host pads: Steam Controller (2026): SDL has no SDL_GetGamepadPath, so its \
                 firmware cannot be asked for; its light is left alone"
            );
            return false;
        };
        // SAFETY: an open gamepad; SDL's string or null, read at once.
        let path = unsafe { text(path_of(gamepad)) };
        let answer = tones::ask_feature(&path, &steamcontroller::ATTRIBUTES_REQUEST);
        let build = answer.as_deref().map(|answer| {
            steamcontroller::parse_attributes(answer)
                .and_then(|attributes| steamcontroller::firmware_build(&attributes))
        });
        match build {
            Ok(Some(build)) if steamcontroller::LIGHT_FIRMWARE.contains(&build) => {
                let mut paths =
                    LIGHT_PATHS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !paths.contains(&path) {
                    paths.push(path.clone());
                }
                tracing::info!(
                    slot,
                    build = format_args!("{build:08X}"),
                    "host pads: Steam Controller (2026): a firmware build larp knows; its light \
                     can show the police lights"
                );
                true
            }
            Ok(Some(build)) => {
                tracing::info!(
                    slot,
                    build = format_args!("{build:08X}"),
                    "host pads: Steam Controller (2026): a firmware build larp does not know; its \
                     light is left alone (its light commands may differ)"
                );
                false
            }
            Ok(None) => {
                tracing::warn!(
                    slot,
                    "host pads: Steam Controller (2026): its attributes name no firmware build; \
                     its light is left alone"
                );
                false
            }
            Err(why) => {
                tracing::warn!(
                    slot,
                    path = %path,
                    "host pads: Steam Controller (2026): its firmware could not be asked for \
                     ({why}); its light is left alone"
                );
                false
            }
        }
    }

    /// A Steam Controller (2026) connected after larp set the light: it may
    /// have gone mid-chase and kept larp's colour, so it gets its own light
    /// back; a chase going on sets it again at its next switch.
    fn light_back(&mut self, slot: usize) {
        let Some(send) = self.newer.send_effect else {
            return;
        };
        let Some(pad) = self.pads[slot].as_ref().filter(|pad| pad.light()) else {
            return;
        };
        let sent = send_light(send, pad.gamepad, &steamcontroller::light_override_report(false));
        tracing::info!(slot, sent, "host pads: Steam Controller (2026): its own light again");
        self.led = None;
        self.led_override = false;
    }

    /// Brings the light of each Steam Controller (2026) larp reads and may
    /// light ([`Pad::light`]) to what the police lights want
    /// (`led_want`): larp's colour on (setting 37) and red or blue, or its
    /// own light again. A report the controller does not take (in test D16
    /// one failed 40 s into a chase with the phone's stream going, "a
    /// device attached to the system is not functioning", and larp gave up
    /// on the light, leaving it blue after the game) is tried again a few
    /// times at once and then every [`LIGHT_RETRY`], for as long as it
    /// takes.
    fn flush_light(&mut self, now: Instant) {
        let want = self.led_want;
        if self.led_refused
            || now < self.led_retry
            || (self.led == want && self.led_override == want.is_some())
            || LIGHTS_CLOSED.load(Ordering::Acquire)
        {
            return;
        }
        let Some(send) = self.newer.send_effect else {
            self.led_refused = true;
            tracing::warn!(
                "host pads: Steam Controller (2026): SDL has no SDL_SendGamepadEffect; its light stays \
                 as it is"
            );
            return;
        };
        let mut reports = Vec::with_capacity(2);
        match want {
            Some(shade) => {
                if !self.led_override {
                    reports.push(steamcontroller::light_override_report(true));
                }
                let brightness = self.steam_config.led_brightness;
                reports.extend(steamcontroller::light_colour_report(shade, brightness));
            }
            None => reports.push(steamcontroller::light_override_report(false)),
        }
        for (slot, pad) in self.pads.iter().enumerate() {
            let Some(pad) = pad.as_ref().filter(|pad| pad.light()) else {
                continue;
            };
            for report in &reports {
                if send_light(send, pad.gamepad, report) {
                    continue;
                }
                self.led_fails += 1;
                self.led_retry = now + LIGHT_RETRY;
                if self.led_fails == 1 || self.led_fails.is_multiple_of(100) {
                    tracing::warn!(
                        slot,
                        fails = self.led_fails,
                        "host pads: Steam Controller (2026): its light did not take a report ({}); \
                         trying again every 30 ms",
                        self.api.error()
                    );
                }
                return;
            }
            if !self.led_used {
                tracing::info!(
                    slot,
                    "host pads: Steam Controller (2026): its light shows the police lights"
                );
            }
        }
        if self.led_fails > 0 {
            tracing::info!(
                fails = self.led_fails,
                "host pads: Steam Controller (2026): its light took the report again"
            );
            self.led_fails = 0;
        }
        self.led_used = true;
        self.led = want;
        self.led_override = want.is_some();
        LIGHT_ON.store(self.led_override, Ordering::Release);
    }

    /// Closes the pads and stops SDL.
    fn stop(&mut self) {
        if let Some(audio) = self.phone_audio.take() {
            audio.stream.stop();
        }
        // The controller's own light again.
        self.led_want = None;
        self.led_retry = Instant::now();
        self.flush_light(Instant::now());
        for pad in self.pads.iter_mut().filter_map(Option::take) {
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
        }
        // SAFETY: SDL's call, on the thread that started it.
        unsafe { (self.api.quit)() };
    }
}

/// A pad's state now, with a Steam Controller (2026)'s extra controls
/// pressed as `config` binds them, and the camera turn they give.
fn read_pad(api: &Api, newer: &Newer, config: &steamcontroller::Config, pad: &mut Pad) -> (PadState, steamcontroller::Turn) {
    let table: &[(c_int, u32)] = if pad.steam.is_some() { &STEAM_BUTTONS } else { &BUTTONS };
    let mut state = Raw::read(api, pad.gamepad, table).state();
    let Some(steam) = pad.steam.as_mut() else {
        return (state, steamcontroller::Turn::default());
    };
    let extras = steam.extras(api, newer, pad.gamepad);
    let now = Instant::now();
    let dt = now.duration_since(std::mem::replace(&mut steam.read, now)).as_secs_f32();
    let turn = steam.mapper.map(config, &extras, &mut state, dt);
    (state, turn)
}

/// The messages of this thread's windows: any window SDL made on it gets
/// them here, as an app's event loop would give them.
fn pump() {
    // SAFETY: room for a message; a message taken is handed on as is.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touchpad_click_and_back_both_map_to_view() {
        const SDL_GAMEPAD_BUTTON_BACK: c_int = 4;
        const SDL_GAMEPAD_BUTTON_TOUCHPAD: c_int = 20;

        assert_eq!(buttons_from(|b| b == SDL_GAMEPAD_BUTTON_TOUCHPAD), VIEW);
        assert_eq!(buttons_from(|b| b == SDL_GAMEPAD_BUTTON_BACK), VIEW);
        assert_eq!(
            buttons_from(|b| b == SDL_GAMEPAD_BUTTON_TOUCHPAD || b == SDL_GAMEPAD_BUTTON_BACK),
            VIEW
        );

        let raw = Raw {
            buttons: buttons_from(|b| b == SDL_GAMEPAD_BUTTON_TOUCHPAD),
            axes: [0; AXES],
        };
        assert_eq!(raw.state().buttons, VIEW);
        // XINPUT_GAMEPAD_BACK (0x0020) is reflected in edge-line `down()`.
        assert_eq!(raw.down(), 0x0020);
    }

    #[test]
    fn a_steam_controllers_left_trackpad_click_is_not_view() {
        // SDL names the Steam Controller (2026)'s left trackpad click the touchpad button.
        assert_eq!(buttons_in(&STEAM_BUTTONS, |b| b == TOUCHPAD), 0);
        assert_eq!(buttons_in(&STEAM_BUTTONS, |b| b == 4), VIEW);
        // Everything else maps as for any pad.
        assert_eq!(
            buttons_in(&STEAM_BUTTONS, |b| b != TOUCHPAD),
            buttons_from(|b| b != TOUCHPAD)
        );
        // Its grips, right trackpad click and touches leak no bits either.
        assert_eq!(buttons_in(&STEAM_BUTTONS, |b| (16..=25).contains(&b)), 0);
    }

    #[test]
    fn down_follows_the_state_with_triggers_past_half_way() {
        let state = PadState {
            buttons: A | VIEW,
            left_trigger: 0.5,
            right_trigger: 0.49,
            ..Default::default()
        };
        assert_eq!(down_of(&state), 0x1000 | 0x0020 | 1 << 16);
        let raw = Raw {
            buttons: A,
            axes: [0, 0, 0, 0, TRIGGER_DOWN, TRIGGER_DOWN - 1],
        };
        assert_eq!(down_of(&raw.state()), raw.down());
    }

    #[test]
    fn unmapped_sdl_buttons_do_not_leak_bits() {
        // Guide (5), Misc1 (15), Paddles (16..=19), Misc2+ (21..=25).
        assert_eq!(buttons_from(|b| matches!(b, 5 | 15..=19 | 21..=25)), 0);
        assert_eq!(buttons_from(|b| b == 0 || b == 6 || b == 20), A | MENU | VIEW);
    }

    #[test]
    fn rumble_goes_out_when_asked_or_when_the_grips_follow_a_sound_far_enough() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        // Still: the title's asking goes out, a stop too (as XInput); a
        // haptic sound starting goes out at once; silence does not.
        assert!(rumble_due(None, (0, 0), true, t0));
        assert!(rumble_due(None, (0, 2_000), false, t0));
        assert!(!rumble_due(None, (0, 0), false, t0));
        let held = Some(((10_000, 20_000), t0));
        // The title asks: out, whatever it asks and however soon.
        assert!(rumble_due(held, (10_000, 20_000), true, ms(1)));
        // A stop: out at once.
        assert!(rumble_due(held, (0, 0), false, ms(1)));
        // Following a sound: a small move waits for the next resend ...
        assert!(!rumble_due(held, (10_500, 20_000), false, ms(50)));
        assert!(rumble_due(held, (10_500, 20_000), false, ms(1_000)));
        // ... a big one goes out, but not twice within RUMBLE_FOLLOW ...
        assert!(!rumble_due(held, (30_000, 20_000), false, ms(5)));
        assert!(rumble_due(held, (30_000, 20_000), false, ms(10)));
        // ... and one grip stopping or starting goes out however small.
        assert!(rumble_due(held, (0, 20_000), false, ms(10)));
        let one = Some(((0, 20_000), t0));
        assert!(rumble_due(one, (300, 20_000), false, ms(10)));
        assert!(!rumble_due(one, (0, 20_300), false, ms(10)));
    }

    #[test]
    fn the_steam_controller_itself_wins_over_steams_emulated_pad_for_it() {
        const SC: Family = Family::SteamController2026;
        let none = [None; PADS];
        // Steam's emulated pad first (SDL listed it before the controller):
        // it stands in, then the controller takes over its slot.
        assert_eq!(place(&none, (SC, true), true), Placement::Slot(0));
        let emulated_in_0 = [Some((SC, true)), None, None, None];
        assert_eq!(place(&emulated_in_0, (SC, false), true), Placement::Replace(0));
        // The controller first: Steam's emulated pad is left out.
        let real_in_0 = [Some((SC, false)), None, None, None];
        assert_eq!(place(&real_in_0, (SC, true), true), Placement::LeaveOut);
        // steam_reader = steam: both are pads as any other.
        assert_eq!(place(&emulated_in_0, (SC, false), false), Placement::Slot(1));
        assert_eq!(place(&real_in_0, (SC, true), false), Placement::Slot(1));
        // Other pads, and Steam's emulated pads for them, take free slots.
        assert_eq!(place(&real_in_0, (Family::Xbox, true), true), Placement::Slot(1));
        let full = [Some((Family::Xbox, false)); PADS];
        assert_eq!(place(&full, (Family::PlayStation, false), true), Placement::Full);
        // Full, but the controller replaces Steam's emulated pad for it.
        let mut full_with_emulated = full;
        full_with_emulated[2] = Some((SC, true));
        assert_eq!(place(&full_with_emulated, (SC, false), true), Placement::Replace(2));
    }
}
