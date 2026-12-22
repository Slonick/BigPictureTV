use std::sync::OnceLock;

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Globalization::{GetUserDefaultLocaleName, GetUserDefaultUILanguage, LCIDToLocaleName};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowPlacement, GetWindowTextW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, SetForegroundWindow, SetWindowPos,
    ShowWindow, EVENT_SYSTEM_FOREGROUND, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SW_MAXIMIZE, SW_RESTORE, SW_SHOWMAXIMIZED,
    WINDOWPLACEMENT, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

use super::{from_wide, process};
use crate::engine::WindowId;

fn hwnd(id: WindowId) -> HWND {
    HWND(id as *mut _)
}

pub fn title(id: WindowId) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd(id), &mut buffer) };
    from_wide(&buffer[..length.max(0) as usize])
}

pub fn exists(id: WindowId) -> bool {
    unsafe { IsWindow(Some(hwnd(id))).as_bool() }
}

/// File name of the program that owns the window.
pub fn program(id: WindowId) -> Option<String> {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd(id), Some(&mut process)) };
    process::name(process)
}

static ON_FOREGROUND: OnceLock<Box<dyn Fn(WindowId, String) + Send + Sync>> = OnceLock::new();

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if window.0.is_null() {
        return;
    }
    if let Some(callback) = ON_FOREGROUND.get() {
        let id = window.0 as WindowId;
        callback(id, title(id));
    }
}

/// Calls `callback` with every window that comes to the front. Must be called
/// once, from a thread that runs a message loop; the callback runs there too.
pub fn watch_foreground(callback: impl Fn(WindowId, String) + Send + Sync + 'static) {
    if ON_FOREGROUND.set(Box::new(callback)).is_err() {
        return;
    }
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
    }
}

struct Search<'a> {
    matches: &'a dyn Fn(WindowId, &str) -> bool,
    found: Option<WindowId>,
}

unsafe extern "system" fn visit(window: HWND, param: LPARAM) -> BOOL {
    let search = &mut *(param.0 as *mut Search);
    let id = window.0 as WindowId;
    if IsWindowVisible(window).as_bool() && (search.matches)(id, &title(id)) {
        search.found = Some(id);
        return BOOL(0);
    }
    BOOL(1)
}

pub fn find(matches: &dyn Fn(WindowId, &str) -> bool) -> Option<WindowId> {
    let mut search = Search { matches, found: None };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    search.found
}

pub fn move_to_primary(id: WindowId) {
    let window = hwnd(id);
    unsafe {
        if !IsWindow(Some(window)).as_bool() {
            return;
        }
        let primary = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(primary, &mut info).as_bool() {
            return;
        }
        let mut placement = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(window, &mut placement);
        let was_maximized = placement.showCmd == SW_SHOWMAXIMIZED.0 as u32;

        // Always move, even when Windows already reports the window on the
        // primary display: right after a display switch that report can be
        // ahead of where the program is really drawing.
        if was_maximized {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let RECT { left, top, right, bottom } = info.rcMonitor;
        let _ = SetWindowPos(
            window,
            None,
            left,
            top,
            right - left,
            bottom - top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        if was_maximized {
            let _ = ShowWindow(window, SW_MAXIMIZE);
        }
        let _ = SetForegroundWindow(window);
    }
}

/// The language of the Windows interface. The locale can differ: it is about
/// formats of dates and numbers.
pub fn ui_locale() -> String {
    let mut buffer = [0u16; 85];
    unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut buffer), 0) };
    from_wide(&buffer)
}

pub fn user_locale() -> String {
    let mut buffer = [0u16; 85];
    unsafe { GetUserDefaultLocaleName(&mut buffer) };
    from_wide(&buffer)
}
