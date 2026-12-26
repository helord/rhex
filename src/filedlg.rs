//! Windows' own file dialogs, owned by the main window: they stay in front of it and block it,
//! so rhex never looks frozen while a dialog waits somewhere else. Windows opens them where the
//! last one was; when that is not on rhex's monitor, the dialog is moved over the main window.

use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use std::num::NonZeroIsize;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ValidateRect};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static OWNER: AtomicIsize = AtomicIsize::new(0);
/// The hook waiting for the next dialog to appear (0: none)
static HOOK: AtomicIsize = AtomicIsize::new(0);

struct Owner(NonZeroIsize);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // The main window lives until the program ends
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0))) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// Called once at start-up with the main window's handle (0 when unknown).
pub fn set_owner(hwnd: isize) {
    OWNER.store(hwnd, Ordering::Relaxed);
    if hwnd != 0 {
        unsafe { SetWindowSubclass(hwnd as HWND, Some(main_window), 1, 0) };
    }
}

/// Keeps the main window from repainting while a dialog blocks it. winit cannot paint then and
/// answers every WM_PAINT by asking for another one, so the message queue never gets empty; but
/// Windows shows a dialog's own question ("replace the existing file?") only when it is.
unsafe extern "system" fn main_window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT if IsWindowEnabled(hwnd) == 0 => {
                ValidateRect(hwnd, std::ptr::null());
                return 0;
            }
            // The dialog is closing: paint what was left out
            WM_ENABLE if wp != 0 => {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

/// A file dialog belonging to the main window. Use this instead of `rfd::FileDialog::new()`.
pub fn new() -> rfd::FileDialog {
    let d = rfd::FileDialog::new();
    match NonZeroIsize::new(OWNER.load(Ordering::Relaxed)) {
        Some(h) => {
            unhook(); // left over from a dialog that never appeared
            // Dialogs run on the calling (UI) thread, so the hook only sees that thread's windows
            let hook = unsafe { SetWindowsHookExW(WH_CALLWNDPROCRET, Some(on_message), std::ptr::null_mut(), GetCurrentThreadId()) };
            HOOK.store(hook as isize, Ordering::Relaxed);
            d.set_parent(&Owner(h))
        }
        None => d,
    }
}

fn unhook() {
    let h = HOOK.swap(0, Ordering::Relaxed);
    if h != 0 {
        unsafe { UnhookWindowsHookEx(h as HHOOK) };
    }
}

/// Sees every message a window of the UI thread has handled. The first window owned by the main
/// window that appears is the dialog. (On activation it is too early: Windows puts the dialog
/// where the last one was only after that.)
unsafe extern "system" fn on_message(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let m = &*(lp as *const CWPRETSTRUCT);
            if m.message == WM_WINDOWPOSCHANGED && (*(m.lParam as *const WINDOWPOS)).flags & SWP_SHOWWINDOW != 0 {
                let owner = OWNER.load(Ordering::Relaxed) as HWND;
                if m.hwnd != owner && GetWindow(m.hwnd, GW_OWNER) == owner {
                    unhook();
                    bring_over(m.hwnd, owner);
                }
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wp, lp)
    }
}

unsafe fn bring_over(dialog: HWND, owner: HWND) {
    unsafe {
        let (mut d, mut o): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetWindowRect(dialog, &mut d) == 0 || GetWindowRect(owner, &mut o) == 0 || GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
            return;
        }
        let rect = |r: RECT| (r.left, r.top, r.right, r.bottom);
        if let Some((x, y)) = place(rect(d), rect(o), rect(mi.rcWork)) {
            SetWindowPos(dialog, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Where to move a dialog (left, top, right, bottom) that is not entirely in the work area of the
/// owner's monitor: centred on the owner, inside the work area. None when it can stay.
fn place(d: (i32, i32, i32, i32), o: (i32, i32, i32, i32), work: (i32, i32, i32, i32)) -> Option<(i32, i32)> {
    if d.0 >= work.0 && d.1 >= work.1 && d.2 <= work.2 && d.3 <= work.3 {
        return None;
    }
    let (w, h) = (d.2 - d.0, d.3 - d.1);
    // Too big for the work area: the top left corner stays visible
    let x = ((o.0 + o.2 - w) / 2).min(work.2 - w).max(work.0);
    let y = ((o.1 + o.3 - h) / 2).min(work.3 - h).max(work.1);
    Some((x, y))
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn dialog_comes_to_the_owners_monitor() {
        let work = (0, 0, 3840, 2100);
        let owner = (0, 0, 1660, 1000);
        // Half on the monitor to the right: over the main window
        assert_eq!(place((3176, 20, 4376, 920), owner, work), Some((230, 50)));
        // Where the user left it on this monitor: stays
        assert_eq!(place((2000, 900, 3200, 1800), owner, work), None);
        // Owner in the corner: kept inside; larger than the monitor: top left corner visible
        assert_eq!(place((-100, 0, 1100, 900), (3500, 1900, 3840, 2100), work), Some((2640, 1200)));
        assert_eq!(place((5000, 0, 9000, 3000), owner, work), Some((0, 0)));
    }
}
