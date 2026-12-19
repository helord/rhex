//! Main window position: remembered between runs (as HxD does) and always kept on screen.
//! A window sized for a big monitor must not open with its status bar under the taskbar of a
//! small laptop screen, and a window left on a monitor that is gone must come back into view.

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The main window's handle, taken from eframe at start-up (0 when unknown)
pub fn hwnd_of(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Called before the window is first shown: puts it where it was last time (`saved`, from
/// `current`), then makes sure the whole window fits on the monitor it lands on.
pub fn restore(hwnd: isize, saved: Option<[i32; 4]>, maximized: bool) {
    if hwnd == 0 {
        return;
    }
    let h = hwnd as HWND;
    unsafe {
        if let Some([l, t, r, b]) = saved {
            let wp = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                flags: 0,
                // Not shown yet: eframe shows it after the first frame (maximized if it was)
                showCmd: SW_HIDE as u32,
                ptMinPosition: POINT { x: -1, y: -1 },
                ptMaxPosition: POINT { x: -1, y: -1 },
                rcNormalPosition: RECT { left: l, top: t, right: r, bottom: b },
            };
            // Windows moves a placement that would be entirely off screen back into view
            SetWindowPlacement(h, &wp);
        }
        if !maximized {
            fit_work_area(h);
        }
    }
}

/// Shrinks and moves the window so that all of it is inside the work area (the monitor minus
/// the taskbar) of the monitor it is on.
unsafe fn fit_work_area(h: HWND) {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut r) == 0 {
            return;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
            return;
        }
        let wa = mi.rcWork;
        let (fw, fh) = fit((r.left, r.top, r.right - r.left, r.bottom - r.top), (wa.left, wa.top, wa.right - wa.left, wa.bottom - wa.top));
        let (x, y, w, hh) = (fw.0, fw.1, fh.0, fh.1);
        if (x, y, w, hh) != (r.left, r.top, r.right - r.left, r.bottom - r.top) {
            SetWindowPos(h, std::ptr::null_mut(), x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Window rectangle (x, y, w, h) clamped into the work area (x, y, w, h): returns the new
/// position and size.
fn fit(win: (i32, i32, i32, i32), wa: (i32, i32, i32, i32)) -> ((i32, i32), (i32, i32)) {
    let w = win.2.min(wa.2).max(1);
    let h = win.3.min(wa.3).max(1);
    let x = win.0.clamp(wa.0, wa.0 + wa.2 - w);
    let y = win.1.clamp(wa.1, wa.1 + wa.3 - h);
    ((x, y), (w, h))
}

/// The window's restored rectangle and whether it is maximized, for the next run
pub fn current(hwnd: isize) -> Option<([i32; 4], bool)> {
    if hwnd == 0 {
        return None;
    }
    unsafe {
        let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
        wp.length = size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd as HWND, &mut wp) == 0 {
            return None;
        }
        let r = wp.rcNormalPosition;
        if r.right <= r.left || r.bottom <= r.top {
            return None;
        }
        // Minimized: remember how it was before (maximized or not)
        let max = if wp.showCmd == SW_SHOWMINIMIZED as u32 { wp.flags & WPF_RESTORETOMAXIMIZED != 0 } else { wp.showCmd == SW_SHOWMAXIMIZED as u32 };
        Some(([r.left, r.top, r.right, r.bottom], max))
    }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn fits_into_work_area() {
        // 1920x1080 at 150%: the work area is 1920x1032; a 1500x1086 window must shrink
        assert_eq!(fit((210, 0, 1500, 1086), (0, 0, 1920, 1032)), ((210, 0), (1500, 1032)));
        // Hanging off the right and bottom edges: moved back in
        assert_eq!(fit((1800, 900, 400, 300), (0, 0, 1920, 1032)), ((1520, 732), (400, 300)));
        // On a second monitor to the right, larger than it: fills its work area
        assert_eq!(fit((1900, -10, 3000, 2000), (1920, 0, 1280, 984)), ((1920, 0), (1280, 984)));
        // Already inside: unchanged
        assert_eq!(fit((100, 100, 800, 600), (0, 0, 1920, 1032)), ((100, 100), (800, 600)));
    }
}
