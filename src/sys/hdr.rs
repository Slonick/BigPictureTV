//! Turning HDR on and off for each display.
//!
//! Follows the approach of HDRTray by Frank Richter: newer Windows versions
//! have a dedicated HDR switch, older ones only the "advanced color" one.

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::LUID;

use super::display;
use crate::engine::HdrStatus;

// Windows 11 24H2 additions, declared here so the app also builds against
// older API descriptions.
const GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
const SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);
const ADVANCED_COLOR_MODE_HDR: u32 = 2;

#[repr(C)]
#[derive(Default)]
struct AdvancedColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// Bit 4: HDR supported.
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: u32,
}

#[repr(C)]
#[derive(Default)]
struct SetHdrState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// Bit 0: enable HDR.
    value: u32,
}

fn header<T>(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: std::mem::size_of::<T>() as u32, adapterId: adapter, id }
}

fn display_status(adapter: LUID, id: u32) -> HdrStatus {
    unsafe {
        // The newer query reports real HDR even when automatic color
        // management keeps "advanced color" permanently on.
        let mut info2 = AdvancedColorInfo2 {
            header: header::<AdvancedColorInfo2>(GET_ADVANCED_COLOR_INFO_2, adapter, id),
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut info2.header) == 0 {
            if info2.value & 0x10 == 0 {
                return HdrStatus::Unsupported;
            }
            return if info2.active_color_mode == ADVANCED_COLOR_MODE_HDR { HdrStatus::On } else { HdrStatus::Off };
        }

        let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(
                DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                adapter,
                id,
            ),
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut info.header) != 0 {
            return HdrStatus::Unsupported;
        }
        let bits = info.Anonymous.value;
        if bits & 0b1 == 0 {
            HdrStatus::Unsupported
        } else if bits & 0b10 != 0 {
            HdrStatus::On
        } else {
            HdrStatus::Off
        }
    }
}

/// Device paths and HDR of the displays that are on.
pub fn displays() -> Vec<(String, HdrStatus)> {
    display::active_targets().into_iter().map(|(path, adapter, id)| (path, display_status(adapter, id))).collect()
}

pub fn set(device_path: &str, enable: bool) -> bool {
    let targets = display::active_targets();
    let Some((_, adapter, id)) = targets.into_iter().find(|(path, ..)| path.eq_ignore_ascii_case(device_path)) else {
        return false;
    };
    unsafe {
        let state = SetHdrState { header: header::<SetHdrState>(SET_HDR_STATE, adapter, id), value: u32::from(enable) };
        if DisplayConfigSetDeviceInfo(&state.header) == 0 {
            return true;
        }
        let mut color = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
            header: header::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>(
                DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
                adapter,
                id,
            ),
            ..Default::default()
        };
        color.Anonymous.value = u32::from(enable);
        DisplayConfigSetDeviceInfo(&color.header) == 0
    }
}
