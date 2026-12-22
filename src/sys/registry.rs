use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

use super::wide;
use crate::version;

fn get(root: HKEY, key: &str, name: &str, flags: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (key, name) = (wide(key), wide(name));
    let mut size = 0u32;
    unsafe {
        let probe = RegGetValueW(root, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), flags, None, None, Some(&mut size));
        if probe != ERROR_SUCCESS {
            return None;
        }
        let mut buffer = vec![0u8; size as usize];
        let read = RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            flags,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        );
        if read != ERROR_SUCCESS {
            return None;
        }
        buffer.truncate(size as usize);
        Some(buffer)
    }
}

pub fn read_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let bytes = get(root, key, name, RRF_RT_REG_SZ)?;
    let units: Vec<u16> = bytes.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    Some(super::from_wide(&units))
}

pub fn read_u32(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let bytes = get(root, key, name, RRF_RT_REG_DWORD)?;
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}

pub fn read_binary(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> {
    get(root, key, name, RRF_RT_REG_BINARY)
}

fn set(root: HKEY, key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> bool {
    let (key, name) = (wide(key), wide(name));
    unsafe {
        RegSetKeyValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind.0,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        ) == ERROR_SUCCESS
    }
}

pub fn write_string(root: HKEY, key: &str, name: &str, value: &str) -> bool {
    let bytes: Vec<u8> = wide(value).iter().flat_map(|unit| unit.to_le_bytes()).collect();
    set(root, key, name, REG_SZ, &bytes)
}

pub fn write_binary(root: HKEY, key: &str, name: &str, value: &[u8]) -> bool {
    set(root, key, name, REG_BINARY, value)
}

pub fn delete_value(root: HKEY, key: &str, name: &str) -> bool {
    let (key, name) = (wide(key), wide(name));
    unsafe { RegDeleteKeyValueW(root, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr())) == ERROR_SUCCESS }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "BigPictureTV";
/// The argument of a program that Windows started: nobody asked for its window.
pub const TRAY: &str = "--tray";

pub fn starts_with_windows() -> bool {
    read_string(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME).is_some()
}

pub fn set_start_with_windows(enabled: bool) {
    if enabled {
        if let Ok(path) = std::env::current_exe() {
            write_string(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, &format!("\"{}\" {}", path.display(), TRAY));
        }
    } else {
        delete_value(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME);
    }
}

pub fn steam_language() -> Option<String> {
    read_string(HKEY_CURRENT_USER, r"Software\Valve\Steam\steamglobal", "Language")
        .or_else(|| read_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "Language"))
        .filter(|language| !language.is_empty())
}

pub fn windows_version() -> String {
    const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let text = |name| read_string(HKEY_LOCAL_MACHINE, KEY, name).unwrap_or_default();
    let update = read_u32(HKEY_LOCAL_MACHINE, KEY, "UBR").unwrap_or_default();
    version::windows(&text("DisplayVersion"), &text("CurrentBuild"), update)
}

pub fn taskbar_is_dark() -> bool {
    read_u32(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "SystemUsesLightTheme",
    ) != Some(1)
}
