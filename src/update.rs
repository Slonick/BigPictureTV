use std::os::windows::io::AsRawHandle;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForMultipleObjects, EVENT_MODIFY_STATE,
};

use crate::program_file::{self, Failure};
use crate::sys::{http, signature};
use crate::version::{self, Latest, Release};
use crate::{app, log, tray};

const HOST: &str = "api.github.com";
const LATEST_RELEASE: &str = "/repos/Slonick/BigPictureTV/releases/latest";
const DOWNLOADS: &str = "https://github.com/Slonick/BigPictureTV/releases/download/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release),
    CheckFailed,
    /// GitHub accepts no more requests for now.
    Limited,
    InstallFailed(Release),
    /// The signature is wrong.
    NotGenuine(Release),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
/// Until then the last answer is good enough.
static NEXT_CHECK: Mutex<Option<Instant>> = Mutex::new(None);

pub fn state() -> State {
    STATE.lock().unwrap().clone()
}

fn set_state(state: State) {
    *STATE.lock().unwrap() = state;
    tray::post(tray::WM_UPDATE_CHANGED, 0);
}

pub fn check() {
    let next_check = NEXT_CHECK.lock().unwrap();
    if next_check.is_some_and(|time| Instant::now() < time) {
        return;
    }
    let before = {
        let mut state = STATE.lock().unwrap();
        if matches!(*state, State::Checking | State::Downloading(_)) {
            return;
        }
        std::mem::replace(&mut *state, State::Checking)
    };
    tray::post(tray::WM_UPDATE_CHANGED, 0);
    std::thread::spawn(move || {
        let (status, body, limit_reset) = http::get(HOST, LATEST_RELEASE, 4 * 1024 * 1024)
            .map_or((0, Vec::new(), None), |answer| (answer.status, answer.body, answer.limit_reset));
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        let pause = Duration::from_secs(version::pause(status, limit_reset, now));
        *NEXT_CHECK.lock().unwrap() = Some(Instant::now() + pause);

        let state = match version::latest(status, &String::from_utf8_lossy(&body), limit_reset, DOWNLOADS) {
            Latest::Release(release) if version::is_newer(&release.version, version::CURRENT) => State::Available(release),
            Latest::Release(_) | Latest::NotReady => State::UpToDate,
            Latest::Limited => State::Limited,
            Latest::Unknown => State::CheckFailed,
        };
        if state != before {
            match &state {
                State::Available(release) => log::info(&format!("Version {} is available", release.version)),
                State::Limited => log::warn("GitHub accepts no more update checks for now"),
                State::CheckFailed => log::warn(&format!("Could not check for updates (status {status})")),
                _ => {}
            }
        }
        set_state(state);
    });
}

pub fn check_daily() {
    std::thread::spawn(|| loop {
        check();
        std::thread::sleep(Duration::from_secs(24 * 60 * 60));
    });
}

fn download(url: &str, limit: usize) -> Option<Vec<u8>> {
    let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
    let answer = http::get(host, &format!("/{path}"), limit)?;
    (answer.status == http::OK).then_some(answer.body)
}

const STARTED: PCWSTR = w!("Local\\BigPictureTV.Started");
const START_TIMEOUT_MS: u32 = 60_000;

/// Hands the session over to the new version and waits until it says that it
/// has started.
fn starts(exe: &std::path::Path) -> bool {
    let Ok(started) = (unsafe { CreateEventW(None, true, false, STARTED) }) else { return false };
    app::hand_over();
    let Ok(mut new_version) = std::process::Command::new(exe).arg(app::UPDATED).spawn() else { return false };
    let process = HANDLE(new_version.as_raw_handle());
    let result = unsafe { WaitForMultipleObjects(&[started, process], false, START_TIMEOUT_MS) };
    unsafe {
        let _ = CloseHandle(started);
    }
    if result == WAIT_OBJECT_0 {
        return true;
    }
    log::error("The new version did not start, going back to this one");
    let _ = new_version.kill();
    let _ = new_version.wait();
    false
}

/// Tells the previous version, which is waiting in [`starts`].
pub fn report_start() {
    unsafe {
        if let Ok(started) = OpenEventW(EVENT_MODIFY_STATE, false, STARTED) {
            let _ = SetEvent(started);
            let _ = CloseHandle(started);
        }
    }
}

fn download_and_install(release: Release) {
    let downloads = (download(&release.download_url, 200 * 1024 * 1024), download(&release.signature_url, 64 * 1024));
    let ((Some(data), Some(signature)), Ok(exe)) = (downloads, std::env::current_exe()) else {
        return set_state(State::InstallFailed(release));
    };
    if app::is_exiting() {
        return;
    }
    let is_genuine = |data: &[u8]| signature::is_genuine(&release.version, data, &signature);
    match program_file::install(&exe, &data, is_genuine, || starts(&exe)) {
        Ok(()) => {
            log::info(&format!("Updated to version {}", release.version));
            std::process::exit(0);
        }
        Err(Failure::NotGenuine) => {
            log::warn("The signature of the update is wrong");
            set_state(State::NotGenuine(release));
        }
        Err(Failure::File(error)) => {
            log::warn(&format!("Could not replace the program file: {error}"));
            set_state(State::InstallFailed(release));
        }
        // This process has given up the session already, so a fresh one takes
        // it back.
        Err(Failure::DidNotStart) => {
            let _ = std::process::Command::new(program_file::working_file(&exe)).arg(app::UPDATE_FAILED).spawn();
            std::process::exit(1);
        }
    }
}

pub fn install() {
    let release = {
        let mut state = STATE.lock().unwrap();
        let release = match &*state {
            State::Available(release) | State::InstallFailed(release) | State::NotGenuine(release) => release.clone(),
            _ => return,
        };
        *state = State::Downloading(release.clone());
        release
    };
    tray::post(tray::WM_UPDATE_CHANGED, 0);
    std::thread::spawn(move || download_and_install(release));
}

/// Deletes the previous version. Only called when this one has started.
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        let old = program_file::old_file(&exe);
        if old.exists() {
            std::thread::spawn(move || {
                // The previous version can still be shutting down.
                for _ in 0..20 {
                    if std::fs::remove_file(&old).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            });
        }
    }
}
