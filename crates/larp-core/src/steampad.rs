//! Which kind of gamepad a pad is, for its button prompts and its extra
//! controls, above all the Steam Controller (2026).
//!
//! A pad read through SDL3 gives its USB vendor and product ids
//! ([`family`]). A pad that Steam Input shows to the process as an Xbox
//! controller (a game started from Steam) says nothing of the device behind
//! it to XInput; Steam names that device in two places, both read here:
//!
//! * The Raw Input device name of its virtual pad ([`VirtualPad::from_raw_input_name`]),
//!   documented by Valve ("Steam Input Gamepad Emulation - Best Practices",
//!   "Using RawInput For Device Detection"):
//!   `\\.\pipe\HID#VID_045E&PID_028E&IG_00#{real VID}&{real PID}&{Steam Input handle}#{gamepad index}#{process id}`.
//!   The gamepad index is the XInput slot.
//! * The file the `SteamVirtualGamepadInfo` variable names in the
//!   environment of a game Steam starts ([`virtual_gamepad_info`]): `[slot N]`
//!   sections of `key=value` lines (`name`, `VID`, `PID`, `type`, `handle`),
//!   in the form SDL reads (`SDL_steam_virtual_gamepad.c`).
//!
//! The product ids are those SDL's controller list gives Valve's devices
//! (`controller_list.h`). Nothing here reads a device.

/// Valve's USB vendor id.
pub const VALVE: u16 = 0x28DE;
/// Sony's USB vendor id.
pub const SONY: u16 = 0x054C;
/// Microsoft's USB vendor id.
pub const MICROSOFT: u16 = 0x045E;
/// The product id of Steam Input's virtual gamepad as Raw Input and
/// DirectInput list it (with [`VALVE`]).
pub const STEAM_VIRTUAL_GAMEPAD: u16 = 0x11FF;

/// The Steam Controller (2026): wired, Bluetooth, and the two wireless
/// receivers (the Steam Controller Puck is `0x1304`). SDL drives all four
/// with its `steam_triton` driver.
pub const STEAM_CONTROLLER_2026: [u16; 4] = [0x1302, 0x1303, 0x1304, 0x1305];
/// The Steam Controller (2015), its wireless receiver, and its prototypes.
pub const STEAM_CONTROLLER_2015: [u16; 7] = [0x1101, 0x1102, 0x1105, 0x1106, 0x1142, 0x1201, 0x1202];
/// The Steam Deck's built-in controller.
pub const STEAM_DECK: u16 = 0x1205;

/// The kind of a gamepad, as far as prompts and extra controls go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// An Xbox pad, or a pad that only says it is one.
    Xbox,
    /// A DualShock 4, DualSense or DualSense Edge.
    PlayStation,
    /// The Steam Controller (2026): A, B, X, Y as on an Xbox pad; L1, R1,
    /// L2, R2, L3, R3; two trackpads, four grip buttons (L4, R4, L5, R5),
    /// a gyro, Grip Sense.
    SteamController2026,
    /// The Steam Controller (2015).
    SteamController2015,
    /// The Steam Deck's built-in controller.
    SteamDeck,
    /// Anything else (a generic pad, Steam's virtual pad with no real device named).
    Other,
}

impl Family {
    /// A name for the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Xbox => "Xbox",
            Self::PlayStation => "PlayStation",
            Self::SteamController2026 => "Steam Controller (2026)",
            Self::SteamController2015 => "Steam Controller (2015)",
            Self::SteamDeck => "Steam Deck",
            Self::Other => "other",
        }
    }
}

/// The family of the device with these USB ids.
#[must_use]
pub fn family(vendor: u16, product: u16) -> Family {
    match vendor {
        VALVE if STEAM_CONTROLLER_2026.contains(&product) => Family::SteamController2026,
        VALVE if STEAM_CONTROLLER_2015.contains(&product) => Family::SteamController2015,
        VALVE if product == STEAM_DECK => Family::SteamDeck,
        SONY => Family::PlayStation,
        MICROSOFT => Family::Xbox,
        _ => Family::Other,
    }
}

/// A pad Steam Input emulates, and the real device behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualPad {
    /// The real device's USB vendor id.
    pub vendor: u16,
    /// The real device's USB product id.
    pub product: u16,
    /// Steam Input's handle of the device (`InputHandle_t`).
    pub handle: u64,
    /// Steam Input's gamepad index: the XInput slot the pad is in.
    pub index: u32,
}

impl VirtualPad {
    /// The real device's family.
    #[must_use]
    pub fn family(&self) -> Family {
        family(self.vendor, self.product)
    }

    /// The pad a Raw Input device name describes, when it is one of Steam
    /// Input's virtual pads (`\\.\pipe\HID#VID_045E&PID_028E&IG_00#...`,
    /// the format Valve documents). Read by its `#` fields rather than by
    /// fixed offsets, case ignored; `None` for any other name.
    #[must_use]
    pub fn from_raw_input_name(name: &str) -> Option<Self> {
        let name = name.trim_end_matches('\0');
        let rest = strip_prefix_ignore_case(name, r"\\.\pipe\HID#")?;
        let mut fields = rest.split('#');
        let virtual_ids = fields.next()?;
        // Steam's virtual pad says it is an Xbox 360 pad on an XInput
        // interface ("IG_").
        if !virtual_ids.to_ascii_uppercase().contains("&IG_") {
            return None;
        }
        let mut real = fields.next()?.split('&');
        let vendor = u16::from_str_radix(real.next()?, 16).ok()?;
        let product = u16::from_str_radix(real.next()?, 16).ok()?;
        let handle = u64::from_str_radix(real.next()?, 16).ok()?;
        let index = u32::from_str_radix(fields.next()?, 16).ok()?;
        Some(Self {
            vendor,
            product,
            handle,
            index,
        })
    }
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &text[prefix.len()..])
}

/// One slot of the `SteamVirtualGamepadInfo` file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GamepadInfo {
    /// The slot (the XInput slot on Windows).
    pub slot: u32,
    /// The device's name as Steam gives it.
    pub name: String,
    /// The real device's USB ids.
    pub vendor: u16,
    pub product: u16,
    /// Steam's word for the device type.
    pub kind: String,
    /// Steam Input's handle of the device.
    pub handle: u64,
}

impl GamepadInfo {
    /// The real device's family.
    #[must_use]
    pub fn family(&self) -> Family {
        family(self.vendor, self.product)
    }
}

/// A number as C's `strtoul(value, NULL, 0)` reads it: hexadecimal after
/// `0x`, octal after a leading 0, decimal otherwise; `None` when it is not one.
fn c_number(value: &str) -> Option<u64> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if value.len() > 1 && value.starts_with('0') {
        u64::from_str_radix(&value[1..], 8).ok()
    } else {
        value.parse().ok()
    }
}

/// The slots of a `SteamVirtualGamepadInfo` file, in the order given. The
/// first section of a slot counts; lines outside a section, and keys this
/// does not know, are passed over.
#[must_use]
pub fn virtual_gamepad_info(text: &str) -> Vec<GamepadInfo> {
    let mut slots: Vec<GamepadInfo> = Vec::new();
    let mut current: Option<GamepadInfo> = None;
    let finish = |info: Option<GamepadInfo>, slots: &mut Vec<GamepadInfo>| {
        if let Some(info) = info
            && !slots.iter().any(|s| s.slot == info.slot)
        {
            slots.push(info);
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(slot) = line
            .strip_prefix("[slot ")
            .and_then(|rest| rest.strip_suffix(']'))
            .and_then(|n| n.trim().parse::<u32>().ok())
        {
            finish(current.take(), &mut slots);
            current = Some(GamepadInfo {
                slot,
                ..GamepadInfo::default()
            });
            continue;
        }
        let (Some(info), Some((key, value))) = (current.as_mut(), line.split_once('=')) else {
            continue;
        };
        match key {
            "name" => info.name = value.to_owned(),
            "VID" => info.vendor = c_number(value).and_then(|v| u16::try_from(v).ok()).unwrap_or(0),
            "PID" => info.product = c_number(value).and_then(|v| u16::try_from(v).ok()).unwrap_or(0),
            "type" => info.kind = value.to_owned(),
            "handle" => info.handle = c_number(value).unwrap_or(0),
            _ => {}
        }
    }
    finish(current, &mut slots);
    slots
}

/// SDL's list of devices to leave alone (`SDL_GAMECONTROLLER_IGNORE_DEVICES`:
/// `0xVVVV/0xPPPP` entries, comma separated, numbers as C's `strtoul` reads
/// them), as Steam sets it for a game it starts, without the Steam Controller
/// (2026)'s own entries, so that SDL reads that controller itself. `None`
/// when the list names none of them, or is a file (`@path`), left as it is.
pub fn ignore_list_without_steam_controller_2026(list: &str) -> Option<String> {
    if list.trim_start().starts_with('@') {
        return None;
    }
    let is_it = |entry: &str| {
        let Some((vendor, product)) = entry.split_once('/') else {
            return false;
        };
        let ids = c_number(vendor).zip(c_number(product));
        ids.and_then(|(v, p)| Some((u16::try_from(v).ok()?, u16::try_from(p).ok()?)))
            .is_some_and(|(v, p)| family(v, p) == Family::SteamController2026)
    };
    let entries: Vec<&str> = list.split(',').map(str::trim).filter(|e| !e.is_empty()).collect();
    let kept: Vec<&str> = entries.iter().copied().filter(|e| !is_it(e)).collect();
    (kept.len() != entries.len()).then(|| kept.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steam_controller_2026_is_known_by_each_of_its_product_ids() {
        for product in [0x1302, 0x1303, 0x1304, 0x1305] {
            assert_eq!(family(VALVE, product), Family::SteamController2026, "{product:#x}");
        }
        // The 2015 controller, its receiver and the Steam Deck are not the 2026 controller.
        for product in [0x1102, 0x1142, 0x1201] {
            assert_eq!(family(VALVE, product), Family::SteamController2015, "{product:#x}");
        }
        assert_eq!(family(VALVE, 0x1205), Family::SteamDeck);
        // Steam's own virtual pad names no real device.
        assert_eq!(family(VALVE, STEAM_VIRTUAL_GAMEPAD), Family::Other);
        assert_eq!(family(SONY, 0x0CE6), Family::PlayStation);
        assert_eq!(family(MICROSOFT, 0x0B12), Family::Xbox);
        assert_eq!(family(0x057E, 0x2009), Family::Other);
        // A Valve id with another vendor is nothing of Valve's.
        assert_eq!(family(SONY, 0x1304), Family::PlayStation);
    }

    #[test]
    fn valves_documented_raw_input_name_gives_the_real_device_and_slot() {
        // Valve's example: an Xbox One pad (0x045E, 0x0B00) in gamepad index 0.
        let pad = VirtualPad::from_raw_input_name(
            r"\\.\pipe\HID#VID_045E&PID_028E&IG_00#045E&0B00&00045EB00704DAF3#0#20160",
        )
        .unwrap();
        assert_eq!(
            pad,
            VirtualPad {
                vendor: 0x045E,
                product: 0x0B00,
                handle: 0x0004_5EB0_0704_DAF3,
                index: 0,
            }
        );
        assert_eq!(pad.family(), Family::Xbox);
    }

    #[test]
    fn a_steam_controller_2026_behind_steam_input_is_found_in_its_slot() {
        let name = r"\\.\pipe\hid#vid_045e&pid_028e&ig_00#28de&1304&0000000012345678#2#4242";
        let pad = VirtualPad::from_raw_input_name(name).unwrap();
        assert_eq!((pad.vendor, pad.product, pad.index), (VALVE, 0x1304, 2));
        assert_eq!(pad.handle, 0x1234_5678);
        assert_eq!(pad.family(), Family::SteamController2026);
        // A terminating NUL from the Windows call is no part of the name.
        let with_nul = format!("{name}\0");
        assert_eq!(VirtualPad::from_raw_input_name(&with_nul), Some(pad));
    }

    #[test]
    fn other_device_names_are_not_steam_virtual_pads() {
        for name in [
            // A real HID device of the Steam Controller Puck.
            r"\\?\HID#VID_28DE&PID_1304&MI_02&Col01#b&10d9e5be&0&0000#{378de44c-56ef-11d1-bc8c-00a0c91e6bf6}",
            // A real Xbox pad's XInput interface.
            r"\\?\HID#VID_045E&PID_0B12&IG_00#a&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
            r"\\.\pipe\HID#VID_045E&PID_028E&IG_00",
            r"\\.\pipe\HID#VID_045E&PID_028E&IG_00#28DE&ZZZZ&1#0#1",
            r"\\.\pipe\HID#VID_045E&PID_028E#28DE&1304&1#0#1",
            "",
        ] {
            assert_eq!(VirtualPad::from_raw_input_name(name), None, "{name}");
        }
    }

    #[test]
    fn the_virtual_gamepad_info_file_gives_each_slots_device() {
        let text = "[slot 0]\r\nname=Steam Controller\r\nVID=0x28de\r\nPID=0x1304\r\ntype=steam\r\nhandle=0x1234\r\n\
                    [slot 1]\nVID=1118\nPID=0x0b12\nhandle=99\nunknown=1\n[slot 0]\nVID=0x054c\n";
        let slots = virtual_gamepad_info(text);
        assert_eq!(slots.len(), 2);
        assert_eq!(
            slots[0],
            GamepadInfo {
                slot: 0,
                name: "Steam Controller".into(),
                vendor: VALVE,
                product: 0x1304,
                kind: "steam".into(),
                handle: 0x1234,
            }
        );
        assert_eq!(slots[0].family(), Family::SteamController2026);
        // Decimal numbers, as C reads them, and the first section of a slot wins.
        assert_eq!((slots[1].slot, slots[1].vendor, slots[1].product, slots[1].handle), (1, MICROSOFT, 0x0B12, 99));
        assert_eq!(slots[1].family(), Family::Xbox);
        assert!(virtual_gamepad_info("VID=0x28de\nno section\n").is_empty());
        assert_eq!(c_number("010"), Some(8));
        assert_eq!(c_number("nope"), None);
    }

    #[test]
    fn steams_ignore_list_loses_only_the_steam_controller_2026() {
        let list = "0x28de/0x1302, 0x045e/0x028e,0x28DE/0x1304,0x054c/0x0ce6,0x28de/0x1102";
        assert_eq!(
            ignore_list_without_steam_controller_2026(list).as_deref(),
            Some("0x045e/0x028e,0x054c/0x0ce6,0x28de/0x1102"),
            "the Xbox and PlayStation pads and the 2015 controller stay left alone"
        );
        // Decimal ids, as strtoul reads them too.
        assert_eq!(ignore_list_without_steam_controller_2026("10462/4867").as_deref(), Some(""));
        // Nothing of it in the list, an empty list, a file: unchanged.
        assert_eq!(ignore_list_without_steam_controller_2026("0x045e/0x028e"), None);
        assert_eq!(ignore_list_without_steam_controller_2026(""), None);
        assert_eq!(ignore_list_without_steam_controller_2026("@C:/steam/ignore.txt"), None);
        assert_eq!(ignore_list_without_steam_controller_2026("junk,0x28de"), None);
    }
}
