//! The shortcut that returns to the desktop from anywhere in Windows. All
//! functions belong to the interface thread.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetWindowThreadProcessId, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK,
    KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use crate::hotkey::{self, vk, Hotkey};
use crate::sys::input;
use crate::{log, tray};

const ID: i32 = 1;

thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
}

/// Replaces the shortcut; an empty text removes it. False when another app
/// uses the combination.
pub fn set(window: HWND, text: &str) -> bool {
    unsafe {
        let _ = UnregisterHotKey(Some(window), ID);
    }
    if text.is_empty() {
        return true;
    }
    let Some(Hotkey { modifiers, key }) = Hotkey::parse(text) else { return false };
    let flags = modifiers.iter().fold(MOD_NOREPEAT, |flags, modifier| {
        let flag = match *modifier {
            vk::CONTROL => MOD_CONTROL,
            vk::MENU => MOD_ALT,
            vk::SHIFT => MOD_SHIFT,
            vk::LWIN => MOD_WIN,
            _ => HOT_KEY_MODIFIERS(0),
        };
        HOT_KEY_MODIFIERS(flags.0 | flag.0)
    });
    let result = unsafe { RegisterHotKey(Some(window), ID, flags, u32::from(key)) };
    if let Err(error) = &result {
        log::warn(&format!("Could not register the shortcut {text}: {error}"));
    }
    result.is_ok()
}

fn is_modifier(key: u16) -> bool {
    matches!(key, vk::SHIFT | vk::CONTROL | vk::MENU | vk::LWIN | vk::RWIN | 0xA0..=0xA5)
}

fn own_window_is_active() -> bool {
    let mut process = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
        process == GetCurrentProcessId()
    }
}

/// Whether Ctrl, Alt, Shift and Win are held down.
fn held_modifiers() -> [bool; 4] {
    [[vk::CONTROL; 2], [vk::MENU; 2], [vk::SHIFT; 2], [vk::LWIN, vk::RWIN]]
        .map(|codes| codes.iter().any(|code| unsafe { GetAsyncKeyState(i32::from(*code)) } < 0))
}

unsafe extern "system" fn key_pressed(code: i32, message: WPARAM, param: LPARAM) -> LRESULT {
    if code >= 0 && matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) && own_window_is_active() {
        let key = (*(param.0 as *const KBDLLHOOKSTRUCT)).vkCode as u16;
        if !is_modifier(key) && key != input::UNASSIGNED_KEY {
            tray::post(tray::WM_KEY_RECORDED, hotkey::pack(key, held_modifiers()));
            input::hide_windows_key();
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, message, param)
}

/// While recording, keys are read before Windows hands them to other apps.
/// Otherwise a combination that another app uses would never arrive here.
pub fn record(enabled: bool) {
    if let Some(hook) = HOOK.take() {
        unsafe {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
    if enabled {
        let hook = unsafe {
            GetModuleHandleW(None)
                .and_then(|module| SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_pressed), Some(module.into()), 0))
        };
        match hook {
            Ok(hook) => HOOK.set(Some(hook)),
            Err(error) => log::warn(&format!("Could not listen for keys: {error}")),
        }
    }
}
