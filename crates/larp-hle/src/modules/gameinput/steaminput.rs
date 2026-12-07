//! What Windows and Steam say about the pads behind the host slots.
//!
//! A game Steam starts gets Steam Input's emulated Xbox pads through
//! XInput; the real device behind each is named by Raw Input (Valve's
//! documented device name, read by [`larp_core::steampad::VirtualPad`]) and
//! by the `SteamVirtualGamepadInfo` file. The Raw Input device list also
//! tells whether a Steam Controller (2026) is attached at all (its USB ids),
//! for SDL to read. Nothing here opens a device or changes anything.

use larp_core::steampad::{self, Family, GamepadInfo, VirtualPad};

use super::PADS;

/// A HID device in the Raw Input device list: its name and USB ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HidDevice {
    pub name: String,
    pub vendor: u16,
    pub product: u16,
}

/// Every HID device Raw Input lists now (mice and keyboards are left out).
#[cfg(windows)]
pub(super) fn hid_devices() -> Vec<HidDevice> {
    use windows_sys::Win32::UI::Input::{
        GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RID_DEVICE_INFO,
        RIDI_DEVICEINFO, RIDI_DEVICENAME, RIM_TYPEHID,
    };
    let entry = size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0u32;
    // SAFETY: a count query.
    if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, entry) } == u32::MAX || count == 0 {
        return Vec::new();
    }
    // Room for a few devices more, should one come between the calls.
    let mut list: Vec<RAWINPUTDEVICELIST> = Vec::with_capacity(count as usize + 8);
    let mut room = count + 8;
    // SAFETY: room for `room` entries.
    let got = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut room, entry) };
    if got == u32::MAX {
        return Vec::new();
    }
    // SAFETY: the call wrote `got` entries.
    unsafe { list.set_len(got as usize) };
    list.iter()
        .filter(|device| device.dwType == RIM_TYPEHID)
        .filter_map(|device| {
            let mut info: RID_DEVICE_INFO = unsafe { std::mem::zeroed() };
            info.cbSize = size_of::<RID_DEVICE_INFO>() as u32;
            let mut size = info.cbSize;
            // SAFETY: room for the info, its size given.
            let read = unsafe {
                GetRawInputDeviceInfoW(device.hDevice, RIDI_DEVICEINFO, (&raw mut info).cast(), &mut size)
            };
            if read == u32::MAX || info.dwType != RIM_TYPEHID {
                return None;
            }
            // SAFETY: the HID member of a HID device's info.
            let hid = unsafe { info.Anonymous.hid };
            let mut name = [0u16; 512];
            let mut chars = name.len() as u32;
            // SAFETY: room for `chars` UTF-16 units.
            let read = unsafe {
                GetRawInputDeviceInfoW(device.hDevice, RIDI_DEVICENAME, name.as_mut_ptr().cast(), &mut chars)
            };
            if read == u32::MAX {
                return None;
            }
            let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            Some(HidDevice {
                name: String::from_utf16_lossy(&name[..len]),
                vendor: u16::try_from(hid.dwVendorId).unwrap_or(0),
                product: u16::try_from(hid.dwProductId).unwrap_or(0),
            })
        })
        .collect()
}

#[cfg(not(windows))]
pub(super) fn hid_devices() -> Vec<HidDevice> {
    Vec::new()
}

/// The slots of the file `SteamVirtualGamepadInfo` names, when Steam started
/// the process; empty otherwise.
pub(super) fn virtual_gamepad_info() -> Vec<GamepadInfo> {
    std::env::var_os("SteamVirtualGamepadInfo")
        .filter(|path| !path.is_empty())
        .and_then(|path| std::fs::read(path).ok())
        .map(|bytes| steampad::virtual_gamepad_info(&String::from_utf8_lossy(&bytes)))
        .unwrap_or_default()
}

/// Whether this process was started by Steam (Steam then names its virtual
/// pads in `SteamVirtualGamepadInfo`, and tells SDL to leave the real
/// devices behind them alone).
pub(super) fn started_by_steam() -> bool {
    std::env::var_os("SteamVirtualGamepadInfo").is_some_and(|path| !path.is_empty())
}

/// Whether the Steam client runs now: the process Steam records under
/// `HKCU\Software\Valve\Steam\ActiveProcess` (`pid`, 0 once it quits) is
/// still there.
#[cfg(windows)]
pub(super) fn steam_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::core::w;
    let mut pid = 0u32;
    let mut size = 4u32;
    // SAFETY: a DWORD value read into four bytes, its size given.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam\\ActiveProcess"),
            w!("pid"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut pid).cast(),
            &mut size,
        )
    };
    if status != 0 || pid == 0 {
        return false;
    }
    // SAFETY: a query-only handle, closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let mut code = 0u32;
    // SAFETY: the handle just opened, room for the code.
    let alive = unsafe { GetExitCodeProcess(process, &mut code) } != 0 && code == STILL_ACTIVE as u32;
    // SAFETY: the handle opened above, closed once.
    unsafe { CloseHandle(process) };
    alive
}

#[cfg(not(windows))]
pub(super) fn steam_running() -> bool {
    false
}

/// Per host slot, the family of the real device behind Steam Input's virtual
/// pad there: from the Raw Input names first, else from the
/// `SteamVirtualGamepadInfo` file; `None` for a slot with no virtual pad.
pub(super) fn virtual_families(devices: &[HidDevice], info: &[GamepadInfo]) -> [Option<Family>; PADS] {
    let mut families = [None; PADS];
    for slot in info {
        if let Some(family) = families.get_mut(slot.slot as usize)
            && slot.vendor != 0
        {
            *family = Some(slot.family());
        }
    }
    for pad in devices.iter().filter_map(|d| VirtualPad::from_raw_input_name(&d.name)) {
        if let Some(family) = families.get_mut(pad.index as usize) {
            *family = Some(pad.family());
        }
    }
    families
}

/// Whether a Steam Controller (2026) (or its Puck) is among `devices`.
pub(super) fn steam_controller_attached(devices: &[HidDevice]) -> bool {
    devices
        .iter()
        .any(|d| steampad::family(d.vendor, d.product) == Family::SteamController2026)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, vendor: u16, product: u16) -> HidDevice {
        HidDevice {
            name: name.into(),
            vendor,
            product,
        }
    }

    #[test]
    fn each_virtual_pad_names_the_device_in_its_xinput_slot() {
        let devices = [
            // The Puck's own HID interfaces, as this PC lists them.
            device(r"\\?\HID#VID_28DE&PID_1304&MI_02&Col01#b&10d9e5be&0&0000#{378de44c}", 0x28DE, 0x1304),
            // Steam's virtual pads (vendor 0x28DE, product 0x11FF in Raw Input).
            device(r"\\.\pipe\HID#VID_045E&PID_028E&IG_00#28DE&1304&0000000000000A01#1#777", 0x28DE, 0x11FF),
            device(r"\\.\pipe\HID#VID_045E&PID_028E&IG_00#054C&0CE6&0000000000000A02#3#777", 0x28DE, 0x11FF),
        ];
        let families = virtual_families(&devices, &[]);
        assert_eq!(families, [None, Some(Family::SteamController2026), None, Some(Family::PlayStation)]);
        assert!(steam_controller_attached(&devices));
        assert!(!steam_controller_attached(&devices[1..]));
    }

    #[test]
    fn the_info_file_fills_slots_raw_input_does_not_name() {
        let info = steampad::virtual_gamepad_info("[slot 0]\nVID=0x28de\nPID=0x1302\n[slot 2]\nVID=0x045e\nPID=0x0b12\n[slot 9]\nVID=1\n");
        let raw = [device(r"\\.\pipe\HID#VID_045E&PID_028E&IG_00#054C&09CC&1#2#1", 0x28DE, 0x11FF)];
        // Raw Input's name wins where both say something; slot 9 is beyond the host slots.
        assert_eq!(
            virtual_families(&raw, &info),
            [Some(Family::SteamController2026), None, Some(Family::PlayStation), None]
        );
    }

    /// Lists what this PC's Raw Input says (Steam Input's virtual pads appear
    /// only in a process Steam started).
    #[test]
    #[ignore = "reads this PC's devices: cargo test -p larp-hle steam_input_devices -- --ignored --nocapture"]
    fn steam_input_devices() {
        let devices = hid_devices();
        for d in &devices {
            println!("{:04x}:{:04x} {:?} {}", d.vendor, d.product, steampad::family(d.vendor, d.product), d.name);
        }
        println!("Steam Controller (2026) attached: {}", steam_controller_attached(&devices));
        println!("virtual pads: {:?}", virtual_families(&devices, &virtual_gamepad_info()));
        println!("started by Steam: {}, Steam client running: {}", started_by_steam(), steam_running());
    }
}
