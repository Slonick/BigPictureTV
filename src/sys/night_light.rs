use windows::Win32::System::Registry::HKEY_CURRENT_USER;

use super::registry;
use crate::night_light::{is_enabled, toggled};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const VALUE: &str = "Data";

fn read() -> Option<Vec<u8>> {
    registry::read_binary(HKEY_CURRENT_USER, KEY, VALUE)
}

pub fn enabled() -> bool {
    read().is_some_and(|data| is_enabled(&data))
}

pub fn set(enable: bool) -> bool {
    let Some(data) = read() else { return false };
    if is_enabled(&data) == enable {
        return true;
    }
    match toggled(&data) {
        Some(new) => registry::write_binary(HKEY_CURRENT_USER, KEY, VALUE, &new),
        None => {
            crate::log::warn("Night Light data has an unexpected size. Leaving it alone");
            false
        }
    }
}
