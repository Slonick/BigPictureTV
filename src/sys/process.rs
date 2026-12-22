use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, SendMessageTimeoutW, ENDSESSION_CLOSEAPP, SMTO_ABORTIFHUNG, WM_ENDSESSION,
    WM_QUERYENDSESSION,
};

use super::from_wide;

fn find(exe_name: &str) -> Vec<u32> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                if from_wide(&entry.szExeFile).eq_ignore_ascii_case(exe_name) {
                    found.push(entry.th32ProcessID);
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

struct Windows {
    processes: Vec<u32>,
    found: Vec<HWND>,
}

unsafe extern "system" fn collect(window: HWND, param: LPARAM) -> BOOL {
    let windows = &mut *(param.0 as *mut Windows);
    let mut process = 0;
    GetWindowThreadProcessId(window, Some(&mut process));
    if windows.processes.contains(&process) {
        windows.found.push(window);
    }
    BOOL(1)
}

/// Asks the program to quit the way Windows does before an update. The close
/// button would only hide a program that keeps running in the tray.
fn close(exe_name: &str) -> bool {
    let mut windows = Windows { processes: find(exe_name), found: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut windows as *mut Windows as isize));
        for (message, ending) in [(WM_QUERYENDSESSION, 0), (WM_ENDSESSION, 1)] {
            for window in &windows.found {
                let reason = LPARAM(ENDSESSION_CLOSEAPP as isize);
                SendMessageTimeoutW(*window, message, WPARAM(ending), reason, SMTO_ABORTIFHUNG, 2000, None);
            }
        }
    }
    let started = Instant::now();
    while started.elapsed() < CLOSE_TIMEOUT {
        if find(exe_name).is_empty() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// File name of the program with this process id.
pub fn name(id: u32) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        result.ok()?;
    }
    let path = PathBuf::from(from_wide(&buffer));
    path.file_name().map(|name| name.to_string_lossy().into_owned())
}

fn discord_updater() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Discord").join("Update.exe");
    path.exists().then_some(path)
}

pub fn discord_installed() -> bool {
    discord_updater().is_some()
}

pub fn discord_running() -> bool {
    !find("Discord.exe").is_empty()
}

pub fn close_discord() -> bool {
    close("Discord.exe")
}

pub fn start_discord() -> bool {
    let Some(updater) = discord_updater() else { return false };
    std::process::Command::new(updater)
        .args(["--processStart", "Discord.exe", "--process-start-args", "--start-minimized"])
        .spawn()
        .inspect_err(|error| crate::log::warn(&format!("Could not start Discord: {error}")))
        .is_ok()
}
