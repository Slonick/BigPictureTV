use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::l10n::tr;
use crate::sys::{registry, wide};
use crate::{engine, shortcut, ui};

pub const CLASS_NAME: PCWSTR = w!("BigPictureTV.Messages");

const WM_TRAY: u32 = WM_APP + 1;
/// Another copy of the app was started: show the settings.
pub const WM_SHOW_SETTINGS: u32 = WM_APP + 2;
pub const WM_MODE_CHANGED: u32 = WM_APP + 3;
pub const WM_MQTT_CHANGED: u32 = WM_APP + 4;
pub const WM_UPDATE_CHANGED: u32 = WM_APP + 5;
pub const WM_EXIT: u32 = WM_APP + 6;
pub const WM_AUDIO_CHANGED: u32 = WM_APP + 7;
pub const WM_LANGUAGE_CHANGED: u32 = WM_APP + 8;
pub const WM_NOTICES_CHANGED: u32 = WM_APP + 9;
pub const WM_KEY_RECORDED: u32 = WM_APP + 10;
pub const WM_HAND_OVER: u32 = WM_APP + 11;

const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;

const ID_TOGGLE: usize = 1;
const ID_SETTINGS: usize = 2;
const ID_EXIT: usize = 3;

const SMOKE_TEST_TIMER: usize = 1;
const DISPLAYS_TIMER: usize = 2;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

fn window() -> HWND {
    HWND(WINDOW.load(Ordering::Relaxed) as *mut _)
}

/// See [`shortcut::set`].
pub fn set_shortcut(text: &str) -> bool {
    shortcut::set(window(), text)
}

/// Sends a message to the interface thread. Safe to call from any thread.
pub fn post(message: u32, value: usize) {
    let window = window();
    if !window.0.is_null() {
        unsafe {
            let _ = PostMessageW(Some(window), message, WPARAM(value), LPARAM(0));
        }
    }
}

fn icon_from_ico(ico: &[u8], size: i32) -> Option<HICON> {
    let count = u16::from_le_bytes([*ico.get(4)?, *ico.get(5)?]) as usize;
    let mut best: Option<(i32, &[u8])> = None;
    for index in 0..count {
        let entry = ico.get(6 + index * 16..6 + index * 16 + 16)?;
        let width = if entry[0] == 0 { 256 } else { entry[0] as i32 };
        let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        let image = ico.get(offset..offset + length)?;
        let better = match best {
            None => true,
            Some((best_width, _)) => {
                if best_width >= size {
                    width >= size && width < best_width
                } else {
                    width > best_width
                }
            }
        };
        if better {
            best = Some((width, image));
        }
    }
    let (_, image) = best?;
    unsafe { CreateIconFromResourceEx(image, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR).ok() }
}

fn icon() -> HICON {
    let ico: &[u8] = if registry::taskbar_is_dark() {
        include_bytes!("../assets/tray_light.ico")
    } else {
        include_bytes!("../assets/tray_dark.ico")
    };
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
    icon_from_ico(ico, size).unwrap_or_default()
}

fn status_text() -> &'static str {
    if engine::in_game_mode() {
        tr("Game mode")
    } else {
        tr("Desktop mode")
    }
}

fn copy_text(target: &mut [u16], text: &str) {
    let text: Vec<u16> = text.encode_utf16().take(target.len() - 1).collect();
    target[..text.len()].copy_from_slice(&text);
    target[text.len()] = 0;
}

fn icon_data() -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window(),
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon(),
        ..Default::default()
    };
    copy_text(&mut data.szTip, &format!("BigPictureTV – {}", status_text()));
    data
}

fn add_icon() {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &icon_data());
    }
}

fn refresh() {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &icon_data());
    }
}

pub fn notify(title: &str, text: &str) {
    let mut data = icon_data();
    data.uFlags |= NIF_INFO;
    data.dwInfoFlags = NIIF_INFO;
    copy_text(&mut data.szInfoTitle, title);
    copy_text(&mut data.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

pub fn start_smoke_test_timer(milliseconds: u32) {
    unsafe {
        SetTimer(Some(window()), SMOKE_TEST_TIMER, milliseconds, None);
    }
}

pub fn remove() {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data());
    }
}

/// Lets the menu follow the dark theme. Windows has no documented way to do
/// that for classic menus; these two functions are what the system's own
/// programs use, and nothing breaks when they are missing.
fn follow_system_theme() {
    unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        // SetPreferredAppMode(AllowDark) and FlushMenuThemes, exported by number.
        if let Some(set_mode) = GetProcAddress(uxtheme, windows::core::PCSTR(135 as *const u8)) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            set_mode(1);
        }
        if let Some(flush) = GetProcAddress(uxtheme, windows::core::PCSTR(136 as *const u8)) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

fn show_menu(window: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let status = wide(status_text());
        let toggle = wide(if engine::in_game_mode() { tr("Return to desktop") } else { tr("Start game mode") });
        let settings = wide(tr("Settings"));
        let exit = wide(if engine::in_game_mode() { tr("Exit and return to desktop") } else { tr("Exit") });
        let _ = AppendMenuW(menu, MF_STRING | MF_DISABLED, 0, PCWSTR(status.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_TOGGLE, PCWSTR(toggle.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, PCWSTR(settings.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, PCWSTR(exit.as_ptr()));

        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        // Without this the menu does not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            cursor.x,
            cursor.y,
            None,
            window,
            None,
        );
        let _ = DestroyMenu(menu);
        match chosen.0 as usize {
            ID_TOGGLE => crate::app::toggle_game_mode(),
            ID_SETTINGS => ui::show_settings(),
            ID_EXIT => crate::app::exit(),
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TRAY => match lparam.0 as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => ui::show_settings(),
            NIN_BALLOONUSERCLICK => ui::show_about(),
            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(window),
            _ => {}
        },
        WM_SHOW_SETTINGS => ui::show_settings(),
        WM_MODE_CHANGED => {
            refresh();
            ui::mode_changed();
        }
        WM_MQTT_CHANGED => ui::mqtt_changed(),
        WM_UPDATE_CHANGED => crate::app::update_changed(),
        WM_AUDIO_CHANGED => ui::audio_changed(),
        WM_LANGUAGE_CHANGED => {
            refresh();
            ui::language_changed();
        }
        WM_NOTICES_CHANGED => ui::notices_changed(),
        WM_KEY_RECORDED => ui::key_recorded(wparam.0),
        WM_HOTKEY => crate::app::return_to_desktop(),
        WM_HAND_OVER => crate::app::give_up_session(),
        WM_EXIT => crate::app::quit(),
        WM_TIMER => {
            let _ = KillTimer(Some(window), wparam.0);
            match wparam.0 {
                DISPLAYS_TIMER => crate::app::refresh_displays(),
                _ => crate::app::smoke_test_passed(),
            }
        }
        WM_SETTINGCHANGE => {
            follow_system_theme();
            refresh();
        }
        // Several of these arrive while the displays are being switched.
        WM_DISPLAYCHANGE => {
            SetTimer(Some(window), DISPLAYS_TIMER, 1000, None);
        }
        _ if message == TASKBAR_CREATED.load(Ordering::Relaxed) && message != 0 => add_icon(),
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    LRESULT(0)
}

pub fn create(with_icon: bool) {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&class);
        // A top-level window, not a message-only one: it has to receive the
        // broadcasts about theme and display changes.
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            w!("BigPictureTV"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        );
        let Ok(window) = window else {
            crate::log::error("Could not create the message window");
            return;
        };
        WINDOW.store(window.0 as isize, Ordering::Relaxed);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        follow_system_theme();
        if with_icon {
            add_icon();
        }
    }
}
