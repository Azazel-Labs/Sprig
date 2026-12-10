//! How dense a screen is, measured from the screen's own report of its size where the system gives one: a
//! monitor's EDID on Windows and Linux, the display's size on macOS. `sprig-host` asks it about the monitor its
//! window is on; `sprig-capi` asks it about a C host's native window.

use std::sync::Mutex;

use sprig_document::ScreenDensity;

/// A screen's size in millimeters, if it says.
type Mm = Option<(f32, f32)>;

/// The size of each screen asked about, by its name: asked once, as a window moves about.
static SIZES: Mutex<Vec<(String, Mm)>> = Mutex::new(Vec::new());

/// How big the screen named `name` is on the glass, in millimeters, if the system says: on Windows, its GDI
/// device name (`\\.\DISPLAY1`); on Linux, its connector (`DP-1`, or `HDMI-1` as X names `HDMI-A-1`), or the only
/// screen connected; on macOS, its display id, in decimal. Each screen is asked about once.
pub fn size_mm(name: &str) -> Option<(f32, f32)> {
    let mut sizes = SIZES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, mm)) = sizes.iter().find(|(n, _)| *n == name) {
        return *mm;
    }
    let mm = os::size_mm(name);
    sizes.push((name.to_owned(), mm));
    mm
}

/// The density of the screen the window `handle` is mostly on, measured if the screen says how big it is: on
/// Windows, `handle` is an `HWND`. `None` when it can't be told: on other systems, for a handle that names no
/// window, or a screen that doesn't say its size.
pub fn of_native_window(handle: *mut std::ffi::c_void) -> Option<ScreenDensity> {
    os::of_native_window(handle)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod os {
    use std::ffi::c_void;

    use sprig_document::ScreenDensity;
    use windows_sys::Win32::Graphics::Gdi::{
        DISPLAY_DEVICEW, EnumDisplayDevicesW, GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MONITORINFOEXW,
        MonitorFromWindow,
    };
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

    /// Asks for the monitor's device interface (`\\?\DISPLAY#<model>#<instance>#{...}`) rather than its name.
    const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn until_nul(s: &[u16]) -> String {
        String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())])
    }

    /// The monitor's EDID, under its device's key in the registry, and its size from that.
    pub(super) fn size_mm(name: &str) -> Option<(f32, f32)> {
        let device = wide(name);
        // SAFETY: DISPLAY_DEVICEW is plain data, for which all zeros is a value.
        let mut dd: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        // SAFETY: `device` is NUL-terminated and outlives the call, and `dd` is a DISPLAY_DEVICEW with its size set.
        let found = unsafe { EnumDisplayDevicesW(device.as_ptr(), 0, &mut dd, EDD_GET_DEVICE_INTERFACE_NAME) };
        if found == 0 {
            return None;
        }
        let id = until_nul(&dd.DeviceID);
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

    /// The monitor the window is on, its pixels, and the window's scale from its DPI.
    pub(super) fn of_native_window(handle: *mut c_void) -> Option<ScreenDensity> {
        let window = handle as isize;
        // SAFETY: takes any value as a window handle; one that names no window gives null.
        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
        if monitor == 0 {
            return None;
        }
        // SAFETY: MONITORINFOEXW is plain data, for which all zeros is a value.
        let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `monitor` is a monitor the system just gave, and `info` is a MONITORINFOEXW with its size set,
        // which the call takes as a MONITORINFO it may write past.
        if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) } == 0 {
            return None;
        }
        let r = info.monitorInfo.rcMonitor;
        let size = ((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32);
        // SAFETY: takes any value as a window handle; one that names no window gives 0.
        let dpi = unsafe { GetDpiForWindow(window) };
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        ScreenDensity::of_size(size, super::size_mm(&until_nul(&info.szDevice))?, scale)
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod os {
    use std::ffi::c_void;

    use sprig_document::ScreenDensity;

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

    pub(super) fn size_mm(name: &str) -> Option<(f32, f32)> {
        let display: u32 = name.parse().ok()?;
        // SAFETY: takes any display id (an unknown one gives zeros) and touches no memory of ours.
        let s = unsafe { CGDisplayScreenSize(display) };
        (s.width > 0.0 && s.height > 0.0).then_some((s.width as f32, s.height as f32))
    }

    pub(super) fn of_native_window(_: *mut c_void) -> Option<ScreenDensity> {
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod os {
    use std::ffi::c_void;
    use std::path::PathBuf;

    use sprig_document::ScreenDensity;

    /// The EDID of the connected screen whose connector has the monitor's name (`DP-1`; `HDMI-A-1` for X's
    /// `HDMI-1`), or of the only one connected: read from the kernel's DRM devices.
    pub(super) fn size_mm(name: &str) -> Option<(f32, f32)> {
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

    pub(super) fn of_native_window(_: *mut c_void) -> Option<ScreenDensity> {
        None
    }
}

#[cfg(not(any(windows, unix)))]
mod os {
    use std::ffi::c_void;

    use sprig_document::ScreenDensity;

    pub(super) fn size_mm(_: &str) -> Option<(f32, f32)> {
        None
    }

    pub(super) fn of_native_window(_: *mut c_void) -> Option<ScreenDensity> {
        None
    }
}
