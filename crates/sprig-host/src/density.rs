//! The density of the screen the window is on: measured from the screen's own report of its size where the system
//! gives one (a monitor's EDID on Windows and Linux, the display's size on macOS), guessed where it doesn't.

use std::sync::Mutex;

use sprig_document::ScreenDensity;
use winit::monitor::MonitorHandle;
use winit::window::Window;

/// A screen's size in millimeters, if it says.
type Mm = Option<(f32, f32)>;

/// The size of each screen asked about, by its name: asked once, as a window moves about.
static SIZES: Mutex<Vec<(String, Mm)>> = Mutex::new(Vec::new());

/// The density of the screen `window` is on: measured if the screen says how big it is, else a guess of CSS's
/// inch (what the scale a system picks aims at).
pub(crate) fn of_window(window: &Window) -> ScreenDensity {
    let scale = window.scale_factor() as f32;
    window
        .current_monitor()
        .and_then(|m| {
            let size = m.size();
            ScreenDensity::of_size((size.width, size.height), size_mm(&m)?, scale)
        })
        .unwrap_or_else(|| ScreenDensity::guessed(ScreenDensity::CSS_INCH))
}

/// How big `monitor` is on the glass, in millimeters, if the system says.
fn size_mm(monitor: &MonitorHandle) -> Mm {
    let name = monitor.name().unwrap_or_default();
    let mut sizes = SIZES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, mm)) = sizes.iter().find(|(n, _)| *n == name) {
        return *mm;
    }
    let mm = os::size_mm(monitor, &name);
    sizes.push((name, mm));
    mm
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod os {
    use windows_sys::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
    use winit::monitor::MonitorHandle;

    /// Asks for the monitor's device interface (`\\?\DISPLAY#<model>#<instance>#{...}`) rather than its name.
    const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// The monitor's EDID, under its device's key in the registry, and its size from that.
    pub(super) fn size_mm(_: &MonitorHandle, name: &str) -> Option<(f32, f32)> {
        let device = wide(name);
        // SAFETY: DISPLAY_DEVICEW is plain data, for which all zeros is a value.
        let mut dd: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        // SAFETY: `device` is NUL-terminated and outlives the call, and `dd` is a DISPLAY_DEVICEW with its size set.
        let found = unsafe { EnumDisplayDevicesW(device.as_ptr(), 0, &mut dd, EDD_GET_DEVICE_INTERFACE_NAME) };
        if found == 0 {
            return None;
        }
        let id = &dd.DeviceID[..dd.DeviceID.iter().position(|&c| c == 0).unwrap_or(dd.DeviceID.len())];
        let id = String::from_utf16_lossy(id);
        let mut parts = id.split('#');
        let (_, model, instance) = (parts.next()?, parts.next()?, parts.next()?);
        let key = wide(&format!(
            r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{instance}\Device Parameters"
        ));
        let value = wide("EDID");
        let mut edid = vec![0u8; 1024];
        let mut len = edid.len() as u32;
        // SAFETY: the key and value names are NUL-terminated, and `edid` has `len` bytes for the value.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_BINARY,
                std::ptr::null_mut(),
                edid.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if status != 0 {
            return None;
        }
        edid.truncate(len as usize);
        sprig_document::edid_size_mm(&edid)
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod os {
    use winit::monitor::MonitorHandle;
    use winit::platform::macos::MonitorHandleExtMacOS;

    #[repr(C)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        /// The display's size in millimeters, or zeros when it doesn't say.
        fn CGDisplayScreenSize(display: u32) -> CGSize;
    }

    pub(super) fn size_mm(monitor: &MonitorHandle, _: &str) -> Option<(f32, f32)> {
        // SAFETY: takes any display id (an unknown one gives zeros) and touches no memory of ours.
        let s = unsafe { CGDisplayScreenSize(monitor.native_id()) };
        (s.width > 0.0 && s.height > 0.0).then_some((s.width as f32, s.height as f32))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod os {
    use std::path::PathBuf;

    use winit::monitor::MonitorHandle;

    /// The EDID of the connected screen whose connector has the monitor's name (`DP-1`; `HDMI-A-1` for X's
    /// `HDMI-1`), or of the only one connected: read from the kernel's DRM devices.
    pub(super) fn size_mm(_: &MonitorHandle, name: &str) -> Option<(f32, f32)> {
        let connected: Vec<(String, PathBuf)> = std::fs::read_dir("/sys/class/drm")
            .ok()?
            .flatten()
            .filter_map(|e| {
                let file = e.file_name().into_string().ok()?;
                // card0-DP-1: a connector of card 0.
                let (card, connector) = file.split_once('-')?;
                if !card.starts_with("card") {
                    return None;
                }
                let status = std::fs::read_to_string(e.path().join("status")).ok()?;
                (status.trim() == "connected").then(|| (connector.to_owned(), e.path().join("edid")))
            })
            .collect();
        let same = |c: &str| c == name || c.replacen("HDMI-A-", "HDMI-", 1) == name;
        let path = match connected.iter().find(|(c, _)| same(c)) {
            Some((_, p)) => p,
            None if connected.len() == 1 => &connected[0].1,
            None => return None,
        };
        sprig_document::edid_size_mm(&std::fs::read(path).ok()?)
    }
}

#[cfg(not(any(windows, unix)))]
mod os {
    use winit::monitor::MonitorHandle;

    pub(super) fn size_mm(_: &MonitorHandle, _: &str) -> Option<(f32, f32)> {
        None
    }
}
