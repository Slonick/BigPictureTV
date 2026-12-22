use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetForegroundWindow, GetWindowRect, SetCursorPos, WindowFromPoint, GA_ROOT,
};

use crate::engine::WindowId;
use crate::hotkey::{self, vk, Hotkey};

pub const UNASSIGNED_KEY: u16 = 0xE8;

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn key_input(code: u16, down: bool) -> INPUT {
    // Overlays such as RTSS only trust the hardware scan code, so the key is
    // sent by scan code rather than by virtual-key code.
    let scan = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC) } as u16;
    let mut flags = KEYEVENTF_SCANCODE;
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    if hotkey::is_extended(code) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// The shortcut that returns to the desktop can still be held down. Its keys
/// would become a part of the combination.
fn wait_for_released_modifiers() {
    let held = || {
        [vk::CONTROL, vk::MENU, vk::SHIFT, vk::LWIN, vk::RWIN]
            .iter()
            .any(|key| unsafe { GetAsyncKeyState(i32::from(*key)) } < 0)
    };
    let started = Instant::now();
    while held() && started.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Presses a key that does nothing. Without another key in between, Windows
/// opens the Start menu when the Windows key is released.
pub fn hide_windows_key() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(UNASSIGNED_KEY), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    send(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)]);
}

pub fn send_hotkey(text: &str) -> bool {
    let Some(Hotkey { modifiers, key }) = Hotkey::parse(text) else {
        crate::log::warn(&format!("Cannot send the hotkey \"{text}\""));
        return false;
    };
    wait_for_released_modifiers();
    for &modifier in &modifiers {
        send(&[key_input(modifier, true)]);
    }
    send(&[key_input(key, true)]);
    send(&[key_input(key, false)]);
    for &modifier in modifiers.iter().rev() {
        send(&[key_input(modifier, false)]);
    }
    crate::log::info(&format!("Sent hotkey {text}"));
    true
}

/// Clicks the middle of a window. Anything on top of it would get the click
/// instead, so nothing happens unless the window itself is there.
pub fn click_window(id: WindowId) -> bool {
    let window = HWND(id as *mut _);
    unsafe {
        let mut area = RECT::default();
        if GetForegroundWindow() != window || GetWindowRect(window, &mut area).is_err() {
            return false;
        }
        let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
        if GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) != window || SetCursorPos(x, y).is_err() {
            return false;
        }
    }
    let click = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    send(&[click(MOUSEEVENTF_LEFTDOWN), click(MOUSEEVENTF_LEFTUP)]);
    true
}

pub fn is_down(code: u16) -> bool {
    unsafe { GetKeyState(i32::from(code)) < 0 }
}
