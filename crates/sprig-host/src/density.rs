//! The density of the screen the window is on: measured from the screen's own report of its size where the system
//! gives one (`sprig-screen` asks it), guessed where it doesn't.

use sprig_document::ScreenDensity;
use winit::monitor::MonitorHandle;
use winit::window::Window;

/// The density of the screen `window` is on: measured if the screen says how big it is, else a guess of CSS's
/// inch (what the scale a system picks aims at).
pub(crate) fn of_window(window: &Window) -> ScreenDensity {
    let scale = window.scale_factor() as f32;
    window
        .current_monitor()
        .and_then(|m| {
            let size = m.size();
            ScreenDensity::of_size((size.width, size.height), sprig_screen::size_mm(&name(&m))?, scale)
        })
        .unwrap_or_else(|| ScreenDensity::guessed(ScreenDensity::CSS_INCH))
}

/// The name `sprig-screen` knows `monitor` by: its display id on macOS, its name elsewhere.
#[cfg(target_os = "macos")]
fn name(monitor: &MonitorHandle) -> String {
    use winit::platform::macos::MonitorHandleExtMacOS;
    monitor.native_id().to_string()
}

/// The name `sprig-screen` knows `monitor` by: its display id on macOS, its name elsewhere.
#[cfg(not(target_os = "macos"))]
fn name(monitor: &MonitorHandle) -> String {
    monitor.name().unwrap_or_default()
}
