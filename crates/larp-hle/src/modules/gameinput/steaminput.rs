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

/// The environment variables Steam sets for a game it starts, Steam Input
/// on or off (their names only are read).
const STEAM_LAUNCH_VARS: [&str; 5] =
    ["SteamVirtualGamepadInfo", "SteamGameId", "SteamOverlayGameId", "SteamClientLaunch", "SteamAppId"];

/// Whether Steam started this process: a variable Steam sets for a game it
/// starts is there, or the Steam client is among this process's parents
/// (through a launcher such as `launch.ps1`). Asked once, and logged.
pub(super) fn started_by_steam() -> bool {
    static STARTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STARTED.get_or_init(|| {
        let vars: Vec<&str> = STEAM_LAUNCH_VARS
            .into_iter()
            .filter(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
            .collect();
        let steam = steam_pid();
        let parent = steam.is_some_and(|steam| parents_reach(&process_parents(), std::process::id(), steam));
        tracing::info!(?vars, steam_running = steam.is_some(), steam_is_a_parent = parent, "input: started by Steam?");
        !vars.is_empty() || parent
    })
}

/// Whether `target` is among the parents of process `from`, by the
/// `(process, parent)` pairs of `list`; a loop or a missing parent ends it.
fn parents_reach(list: &[(u32, u32)], from: u32, target: u32) -> bool {
    let mut at = from;
    for _ in 0..32 {
        let Some(&(_, parent)) = list.iter().find(|(process, _)| *process == at) else {
            return false;
        };
        if parent == target {
            return true;
        }
        if parent == 0 || parent == at {
            return false;
        }
        at = parent;
    }
    false
}

/// Every process now and its parent.
#[cfg(windows)]
fn process_parents() -> Vec<(u32, u32)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    // SAFETY: a snapshot of the process list, closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut list = Vec::new();
    // SAFETY: a plain struct, its size set before use.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: the snapshot and an entry with its size set.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while more {
        list.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    // SAFETY: the snapshot opened above, closed once.
    unsafe { CloseHandle(snapshot) };
    list
}

#[cfg(not(windows))]
fn process_parents() -> Vec<(u32, u32)> {
    Vec::new()
}

/// Whether the Steam client runs now.
pub(super) fn steam_running() -> bool {
    steam_pid().is_some()
}

/// The Steam client's process, when it runs: the one Steam records under
/// `HKCU\Software\Valve\Steam\ActiveProcess` (`pid`, 0 once it quits), if
/// still there.
#[cfg(windows)]
fn steam_pid() -> Option<u32> {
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
        return None;
    }
    // SAFETY: a query-only handle, closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut code = 0u32;
    // SAFETY: the handle just opened, room for the code.
    let alive = unsafe { GetExitCodeProcess(process, &mut code) } != 0 && code == STILL_ACTIVE as u32;
    // SAFETY: the handle opened above, closed once.
    unsafe { CloseHandle(process) };
    alive.then_some(pid)
}

#[cfg(not(windows))]
fn steam_pid() -> Option<u32> {
    None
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

    #[test]
    fn steam_is_found_among_the_parents_through_a_launcher() {
        // larp.exe (30) <- powershell.exe (20) <- steam.exe (10) <- explorer.exe (5).
        let list = [(30, 20), (20, 10), (10, 5), (5, 0), (40, 41), (41, 40)];
        assert!(parents_reach(&list, 30, 10));
        assert!(parents_reach(&list, 20, 10));
        assert!(!parents_reach(&list, 10, 30), "children are not parents");
        assert!(!parents_reach(&list, 30, 99));
        assert!(!parents_reach(&list, 40, 10), "a loop ends");
        assert!(!parents_reach(&list, 77, 10), "an unknown process has no parents");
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
