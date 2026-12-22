//! Game mode itself: what happens when the game window opens and closes.
//!
//! Everything here runs on one background thread, because switching displays
//! and audio blocks for a while.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub use crate::session::{AudioRole, Item};
use crate::session::{Phase, Session};
use crate::settings::{GameDisplay, GameWindow, Settings};
use crate::{log, titles};

/// A window of another program. Only the handle's value is kept, so it can
/// travel between threads.
pub type WindowId = isize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HdrStatus {
    Unsupported,
    Off,
    On,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    /// Plays through the HDMI or DisplayPort cable of a display.
    pub on_display: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplaySwitch {
    Done,
    /// The displays are on, but not in the resolution or refresh rate the user
    /// chose.
    ModeRefused,
    /// A display is not connected or shows no picture yet.
    Waiting,
}

/// Everything game mode does to the computer. Tests replace it with a fake.
/// Changes return whether they worked.
pub trait System {
    /// Reports new playback devices for as long as it is kept alive.
    type AudioWatcher;

    fn init_thread(&self);
    fn sleep(&self, duration: Duration);

    fn steam_language(&self) -> Option<String>;
    fn user_locale(&self) -> String;

    fn find_window(&self, matches: &dyn Fn(WindowId, &str) -> bool) -> Option<WindowId>;
    fn window_exists(&self, id: WindowId) -> bool;
    /// File name of the program that owns the window.
    fn window_program(&self, id: WindowId) -> Option<String>;
    fn move_to_primary(&self, id: WindowId);
    /// Clicks the middle of Steam's window, unless something else is there.
    fn click_steam_window(&self, id: WindowId) -> bool;
    fn close_big_picture(&self);

    fn sunshine_is_streaming(&self) -> bool;

    fn discord_running(&self) -> bool;
    fn close_discord(&self) -> bool;
    fn start_discord(&self) -> bool;

    fn night_light_enabled(&self) -> bool;
    fn set_night_light(&self, enabled: bool) -> bool;

    fn power_plan(&self) -> Option<u128>;
    fn set_power_plan(&self, plan: u128) -> bool;

    fn pause_media(&self);
    fn send_hotkey(&self, hotkey: &str) -> bool;

    fn playback_devices(&self) -> Vec<AudioDevice>;
    fn default_playback_device(&self, role: AudioRole) -> Option<String>;
    fn set_default_playback_device(&self, id: &str, roles: &[AudioRole]) -> bool;
    fn watch_playback_devices(&self, on_active: Box<dyn Fn() + Send + Sync>) -> Option<Self::AudioWatcher>;

    /// The active layout in a form that can be stored, `None` when unknown.
    fn display_layout(&self) -> Option<Vec<u8>>;
    fn switch_displays(&self, displays: &[GameDisplay]) -> DisplaySwitch;
    fn restore_displays(&self, layout: &[u8]) -> bool;
    fn extend_displays(&self);
    /// The name a display gives itself, such as "LG TV SSCR2".
    fn display_name(&self, device_path: &str) -> Option<String>;

    /// Device paths and HDR of the displays that are on.
    fn hdr_displays(&self) -> Vec<(String, HdrStatus)>;
    fn set_hdr(&self, device_path: &str, enabled: bool) -> bool;
}

pub const HIGH_PERFORMANCE_PLAN: u128 = 0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c;
const PLAYNITE_FULLSCREEN: &str = "Playnite.FullscreenApp.exe";

/// How long after the displays were switched a new audio device can still
/// belong to the TV.
const TV_AUDIO_TIMEOUT: Duration = Duration::from_secs(45);
/// How often the displays are tried again while one of them is dark: often at
/// first, when it is probably waking up.
const DISPLAYS_EVERY: Duration = Duration::from_secs(1);
const DISPLAYS_OFTEN_FOR: Duration = Duration::from_secs(60);
const DISPLAYS_EVERY_LATER: Duration = Duration::from_secs(5);
/// Steam needs a moment to notice that Big Picture is on another display.
const STEAM_NOTICES_DISPLAYS: Duration = Duration::from_secs(2);
/// Steam can open the window of Big Picture once more while it is closing.
const REOPENS_WITHIN: Duration = Duration::from_secs(3);
const RESTORE_EVERY: Duration = Duration::from_secs(10);
const RESTORE_ATTEMPTS: u32 = 6;

pub enum Command {
    WindowActivated(WindowId, String),
    /// Switches to the other mode.
    Toggle,
    StartGameMode,
    ReturnToDesktop,
    AudioDeviceAppeared,
    /// Return to the desktop and stop, for leaving the app.
    Exit,
    /// Stop without touching anything, so that another version continues.
    HandOver,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    ModeChanged(bool),
    /// Game mode started, but the displays were left as they are.
    DisplaysKept,
    /// Whether a display of game mode is still dark. It is tried again for as
    /// long as game mode lasts.
    DisplaysWaiting(bool),
    /// Windows refused the chosen resolution or refresh rate.
    ModeRefused,
    /// What is still being restored after the previous run was interrupted.
    /// Empty when that is finished.
    Restoring(Vec<Item>),
    Stopped,
}

static GAME_MODE: AtomicBool = AtomicBool::new(false);

pub fn in_game_mode() -> bool {
    GAME_MODE.load(Ordering::Relaxed)
}

pub struct Engine {
    commands: Sender<Command>,
}

impl Engine {
    /// `settings` returns the current settings, `on_event` is told what
    /// happens. Both are called from the engine's thread. The journal of the
    /// session is kept in `folder`.
    pub fn start<S: System + Send + 'static>(
        system: S,
        folder: &Path,
        settings: impl Fn() -> Settings + Send + 'static,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> Engine {
        let (commands, receiver) = mpsc::channel();
        let audio_events = commands.clone();
        let journal = journal(folder);
        std::thread::Builder::new()
            .name("engine".into())
            .spawn(move || {
                system.init_thread();
                let mut worker = Worker::new(system, journal, Box::new(settings), Box::new(on_event), audio_events);
                worker.recover();
                while !worker.stopped {
                    match receiver.recv_timeout(Duration::from_millis(500)) {
                        Ok(command) => worker.handle(command),
                        Err(RecvTimeoutError::Timeout) => worker.tick(),
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .expect("engine thread");
        Engine { commands }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

fn journal(folder: &Path) -> PathBuf {
    folder.join("restore.ini")
}

/// Whether the previous run stopped while playing, for example for an update.
pub fn was_playing(folder: &Path) -> bool {
    Session::load(&journal(folder)).is_some_and(|session| session.phase == Phase::Playing)
}

struct DisplaysWait {
    since: Instant,
    next: Instant,
}

struct Worker<S: System> {
    system: S,
    journal: PathBuf,
    settings: Box<dyn Fn() -> Settings>,
    on_event: Box<dyn Fn(Event)>,
    audio_events: Sender<Command>,
    game_mode: bool,
    stopped: bool,
    /// The game window. Game mode ends when it closes. `None` when game mode
    /// was started by hand.
    tracked: Option<WindowId>,
    /// The game window that was open when the user returned to the desktop. It
    /// does not start game mode again until it was closed.
    dismissed: Option<WindowId>,
    /// When that window was first seen to be gone.
    dismissed_gone: Option<Instant>,
    /// The window that started game mode, until everything is applied.
    started_by: Option<WindowId>,
    displays_switched: bool,
    displays_wait: Option<DisplaysWait>,
    session: Session,
    /// The device chosen for the last game.
    played_on: Option<String>,
    devices_before: Vec<String>,
    /// Waits for the audio device of the TV until the given time, which is
    /// unknown before the displays are switched.
    tv_audio: Option<(S::AudioWatcher, Option<Instant>)>,
    /// The session comes from a run that was interrupted.
    interrupted: bool,
    attempts: u32,
    retry_at: Option<Instant>,
}

impl<S: System> Worker<S> {
    fn new(
        system: S,
        journal: PathBuf,
        settings: Box<dyn Fn() -> Settings>,
        on_event: Box<dyn Fn(Event)>,
        audio_events: Sender<Command>,
    ) -> Self {
        Self {
            system,
            journal,
            settings,
            on_event,
            audio_events,
            game_mode: false,
            stopped: false,
            tracked: None,
            dismissed: None,
            dismissed_gone: None,
            started_by: None,
            displays_switched: false,
            displays_wait: None,
            session: Session::default(),
            played_on: None,
            devices_before: Vec::new(),
            tv_audio: None,
            interrupted: false,
            attempts: 0,
            retry_at: None,
        }
    }

    fn save_session(&self) -> bool {
        self.session
            .save(&self.journal)
            .inspect_err(|error| log::warn(&format!("Could not save the session: {error}")))
            .is_ok()
    }

    fn is_game_window(&self, settings: &Settings, id: WindowId, title: &str) -> bool {
        match settings.game_window {
            GameWindow::SteamBigPicture => {
                let language = self.system.steam_language();
                titles::has_words(title, titles::big_picture_title(language.as_deref(), &self.system.user_locale()))
            }
            GameWindow::Playnite => {
                self.system.window_program(id).is_some_and(|program| program.eq_ignore_ascii_case(PLAYNITE_FULLSCREEN))
            }
            GameWindow::Custom => titles::contains(title, &settings.custom_window_title),
        }
    }

    fn find_game_window(&self) -> Option<WindowId> {
        let settings = (self.settings)();
        self.system.find_window(&|id, title| self.is_game_window(&settings, id, title))
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::WindowActivated(id, title) => self.window_activated(id, &title),
            Command::Toggle if self.game_mode => self.return_by_user(),
            Command::Toggle | Command::StartGameMode => {
                if !self.game_mode {
                    self.enter(None);
                }
            }
            Command::ReturnToDesktop => {
                if self.game_mode {
                    self.return_by_user();
                }
            }
            Command::AudioDeviceAppeared => self.use_tv_audio(),
            Command::Exit => {
                if self.game_mode {
                    self.leave();
                } else if self.retry_at.is_some() {
                    self.restore();
                }
                self.stop();
            }
            Command::HandOver => {
                if self.game_mode || self.dismissed.is_some() {
                    self.session.handed_over = true;
                    self.session.dismissed = self.dismissed;
                    self.save_session();
                }
                self.stop();
            }
        }
    }

    fn stop(&mut self) {
        self.tv_audio = None;
        self.stopped = true;
        (self.on_event)(Event::Stopped);
    }

    fn window_activated(&mut self, id: WindowId, title: &str) {
        let settings = (self.settings)();
        // The window can be gone by the time its activation is handled.
        if !self.is_game_window(&settings, id, title) || !self.system.window_exists(id) {
            return;
        }
        if let Some(dismissed) = self.dismissed {
            if dismissed != id {
                log::info(&format!("Staying on desktop: window {id:#x} \"{title}\" replaces {dismissed:#x}"));
                self.dismiss(id);
            }
            return;
        }
        if self.game_mode {
            // Game mode was started by hand and the game arrived later.
            if self.tracked.is_none() {
                self.follow(Some(id));
            }
            return;
        }
        if settings.stay_on_desktop_while_streaming && self.system.sunshine_is_streaming() {
            log::info("The game window opened during a Sunshine stream, staying on desktop");
            return;
        }
        self.enter(Some(id));
    }

    fn follow(&mut self, window: Option<WindowId>) {
        self.tracked = window;
        self.session.by_hand = window.is_none();
        self.save_session();
    }

    /// Looks after everything that happens on its own.
    fn tick(&mut self) {
        if self.tracked.is_some_and(|id| !self.system.window_exists(id)) {
            // The game can have been opened again while the displays switched.
            if let Some(window) = self.find_game_window() {
                self.follow(Some(window));
            } else {
                log::info("The game window closed");
                self.leave();
            }
        }
        if self.dismissed.is_some_and(|id| !self.system.window_exists(id)) {
            if let Some(window) = self.find_game_window() {
                self.dismiss(window);
            } else if self.dismissed_gone.get_or_insert_with(Instant::now).elapsed() >= REOPENS_WITHIN {
                log::info("The game window the user left is closed");
                self.dismissed = None;
            }
        }
        if self.displays_wait.as_ref().is_some_and(|wait| Instant::now() >= wait.next) {
            self.retry_displays();
        }
        if self.tv_audio.as_ref().is_some_and(|(_, until)| until.is_some_and(|until| Instant::now() >= until)) {
            log::info("The display brought no audio device");
            self.tv_audio = None;
        }
        if self.retry_at.is_some_and(|time| Instant::now() >= time) {
            self.restore();
        }
    }

    fn set_mode(&mut self, game_mode: bool) {
        self.game_mode = game_mode;
        GAME_MODE.store(game_mode, Ordering::Relaxed);
        (self.on_event)(Event::ModeChanged(game_mode));
    }

    fn enter(&mut self, window: Option<WindowId>) {
        log::info("Starting game mode");
        let settings = (self.settings)();
        self.dismiss(None);
        self.forget_outdated_audio();
        self.finish_recovery();
        // What an earlier session could not restore yet stays in the journal:
        // the values from before that session are the ones to go back to.
        self.session.phase = Phase::Entering;
        self.session.handed_over = false;
        self.follow(window.or_else(|| self.find_game_window()));
        self.started_by = window;
        self.displays_switched = false;
        self.set_mode(true);

        self.prepare(&settings);
        if self.switch_displays(&settings) {
            self.finish(&settings);
        } else {
            log::warn("A game display shows no picture yet. Trying again for as long as game mode lasts");
            let now = Instant::now();
            self.displays_wait = Some(DisplaysWait { since: now, next: now + DISPLAYS_EVERY });
            (self.on_event)(Event::DisplaysWaiting(true));
        }
    }

    /// What does not need the displays of game mode.
    fn prepare(&mut self, settings: &Settings) {
        if settings.close_discord && self.system.discord_running() {
            self.session.discord = true;
            self.save_session();
            if self.system.close_discord() {
                log::info("Discord was closed");
            } else {
                log::warn("Discord did not close");
                self.session.discord = false;
                self.save_session();
            }
        }
        if settings.night_light_off && self.system.night_light_enabled() {
            self.session.night_light = true;
            self.save_session();
            self.system.set_night_light(false);
        }
        if settings.performance_power_plan {
            if self.session.power_plan.is_none() {
                self.session.power_plan = self.system.power_plan();
                self.save_session();
            }
            if self.session.power_plan.is_some() {
                self.system.set_power_plan(HIGH_PERFORMANCE_PLAN);
            }
        }
        if settings.pause_media {
            self.system.pause_media();
        }
        if settings.switch_audio {
            self.remember_audio(settings);
        }

        self.tv_audio = None;
        if settings.switch_audio && settings.game_audio_device.is_empty() {
            // The TV's audio device only exists while the TV is an active
            // display, so it shows up some time after the switch.
            self.devices_before = self.system.playback_devices().into_iter().map(|device| device.id).collect();
            let events = self.audio_events.clone();
            let watcher = self.system.watch_playback_devices(Box::new(move || {
                let _ = events.send(Command::AudioDeviceAppeared);
            }));
            self.tv_audio = watcher.map(|watcher| (watcher, None));
        }
    }

    /// False when a display is still dark and the switch has to be repeated.
    fn switch_displays(&mut self, settings: &Settings) -> bool {
        if !settings.switch_displays || settings.game_displays.is_empty() {
            return true;
        }
        if self.session.displays.is_none() {
            self.session.displays = self.system.display_layout();
            if self.session.displays.is_none() || !self.save_session() {
                log::warn("The display layout could not be saved, so the displays stay as they are");
                self.session.displays = None;
                (self.on_event)(Event::DisplaysKept);
                return true;
            }
        }
        match self.system.switch_displays(&settings.game_displays) {
            DisplaySwitch::Waiting => return false,
            DisplaySwitch::ModeRefused => (self.on_event)(Event::ModeRefused),
            DisplaySwitch::Done => {}
        }
        self.displays_switched = true;
        true
    }

    fn retry_displays(&mut self) {
        let settings = (self.settings)();
        if self.switch_displays(&settings) {
            self.stop_waiting_for_displays();
            self.finish(&settings);
        } else if let Some(wait) = &mut self.displays_wait {
            let now = Instant::now();
            let often = DISPLAYS_OFTEN_FOR.checked_sub(now - wait.since).is_some();
            wait.next = now + if often { DISPLAYS_EVERY } else { DISPLAYS_EVERY_LATER };
        }
    }

    fn stop_waiting_for_displays(&mut self) {
        if self.displays_wait.take().is_some() {
            (self.on_event)(Event::DisplaysWaiting(false));
        }
    }

    /// What follows once the displays of game mode are on.
    fn finish(&mut self, settings: &Settings) {
        let started_by = self.started_by.take();
        let moved = started_by.filter(|_| self.displays_switched);
        if let Some((_, until)) = &mut self.tv_audio {
            *until = Some(Instant::now() + TV_AUDIO_TIMEOUT);
        }
        if let Some(id) = moved {
            self.system.move_to_primary(id);
        }
        if settings.hdr {
            self.turn_on_hdr(if self.displays_switched { &settings.game_displays } else { &[] });
        }
        if settings.switch_audio && !settings.game_audio_device.is_empty() {
            self.play_on(&settings.game_audio_device);
        } else {
            self.use_tv_audio();
        }

        self.send_hotkeys(&settings.game_hotkeys, settings);

        if let Some(id) = moved {
            // Once more: a program that was busy during the switch can have
            // put its window back on the old main display.
            self.system.sleep(Duration::from_millis(1500));
            self.system.move_to_primary(id);
        }
        if let Some(id) = started_by {
            if settings.skip_intro && settings.game_window == GameWindow::SteamBigPicture {
                self.system.click_steam_window(id);
            }
        }
        self.session.phase = Phase::Playing;
        self.save_session();
        log::info("Game mode is on");
    }

    /// Turns HDR on for `displays`, or for all when there are none.
    fn turn_on_hdr(&mut self, displays: &[GameDisplay]) {
        let is_used = |path: &str| {
            displays.is_empty() || displays.iter().any(|display| display.device_path.eq_ignore_ascii_case(path))
        };
        let mut found = Vec::new();
        for attempt in 0..10 {
            // A display that was just turned on needs a moment before it
            // reports what it can do.
            if attempt > 0 {
                self.system.sleep(Duration::from_millis(300));
            }
            found = self.system.hdr_displays();
            found.retain(|(path, _)| is_used(path));
            if !found.is_empty() && found.iter().all(|(_, status)| *status != HdrStatus::Unsupported) {
                break;
            }
        }
        for (path, _) in found.into_iter().filter(|(_, status)| *status == HdrStatus::Off) {
            if !self.session.hdr.contains(&path) {
                self.session.hdr.push(path.clone());
                self.save_session();
            }
            if !self.system.set_hdr(&path, true) {
                log::warn("Could not turn on HDR on a display");
            }
        }
    }

    /// Nothing tries any more to restore what is left of an earlier session.
    /// When the user chose another device since then, that is the one to go
    /// back to.
    fn forget_outdated_audio(&mut self) {
        if self.retry_at.is_none() {
            let (system, played_on) = (&self.system, &self.played_on);
            self.session.audio.retain(|(role, _)| system.default_playback_device(*role) == *played_on);
        }
    }

    fn remember_audio(&mut self, settings: &Settings) {
        for role in AudioRole::ALL {
            if self.session.audio.iter().any(|(known, _)| *known == role) {
                continue;
            }
            let device = match settings.desktop_audio_device.as_str() {
                "" => self.system.default_playback_device(role),
                chosen => Some(chosen.to_string()),
            };
            self.session.audio.extend(device.map(|device| (role, device)));
        }
        self.save_session();
    }

    /// Only touches the roles that can be put back later.
    fn play_on(&mut self, device: &str) {
        self.played_on = Some(device.to_string());
        let roles: Vec<AudioRole> = self.session.audio.iter().map(|(role, _)| *role).collect();
        if !roles.is_empty() && !self.system.set_default_playback_device(device, &roles) {
            log::warn("Could not change the default audio device");
        }
    }

    /// Switches to the audio device of the TV if it is there already.
    fn use_tv_audio(&mut self) {
        if !self.tv_audio.as_ref().is_some_and(|(_, until)| until.is_some()) {
            return;
        }
        let settings = (self.settings)();
        let names: Vec<String> = settings
            .game_displays
            .iter()
            .filter_map(|display| self.system.display_name(&display.device_path))
            .map(|name| name.to_lowercase())
            .filter(|name| !name.is_empty())
            .collect();
        let mut devices = self.system.playback_devices();
        devices.retain(|device| device.on_display);
        let has_name = |device: &&AudioDevice| names.iter().any(|name| device.name.to_lowercase().contains(name));
        let is_new = |device: &&AudioDevice| !self.devices_before.contains(&device.id);
        let Some(device) = devices.iter().find(has_name).or_else(|| devices.iter().find(is_new)) else { return };
        log::info(&format!("Playing on {}", device.name));
        self.tv_audio = None;
        self.play_on(&device.id);
    }

    fn dismiss(&mut self, window: impl Into<Option<WindowId>>) {
        self.dismissed = window.into();
        self.dismissed_gone = None;
    }

    /// The user wants the desktop although the game window can still be open.
    fn return_by_user(&mut self) {
        self.dismiss(self.tracked.filter(|id| self.system.window_exists(*id)).or_else(|| self.find_game_window()));
        self.leave();
        // Steam sizes its normal window for the display on which Big Picture
        // closes. Closed on the TV, the window is too large for the desktop
        // and cannot be made smaller.
        let is_steam = (self.settings)().game_window == GameWindow::SteamBigPicture;
        if is_steam && self.dismissed.is_some() && self.session.displays.is_none() {
            self.system.sleep(STEAM_NOTICES_DISPLAYS);
            self.system.close_big_picture();
        }
    }

    fn leave(&mut self) {
        log::info("Returning to desktop");
        let settings = (self.settings)();
        // The hotkeys of the desktop only undo those of a finished start.
        let finished = self.session.phase == Phase::Playing;
        self.tracked = None;
        self.started_by = None;
        self.tv_audio = None;
        self.stop_waiting_for_displays();
        self.attempts = 0;
        self.session.phase = Phase::Leaving;
        self.save_session();
        self.set_mode(false);
        self.restore();
        if finished {
            self.send_hotkeys(&settings.desktop_hotkeys, &settings);
        }
        log::info("Desktop mode is on");
    }

    /// Restores what is pending. What does not work now is tried again later.
    fn restore(&mut self) {
        self.attempts += 1;
        for item in self.session.pending() {
            self.restore_item(item);
            self.save_session();
        }
        let left = self.session.pending();
        self.retry_at = None;
        if left.is_empty() {
            self.forget_session();
        } else if self.attempts < RESTORE_ATTEMPTS {
            log::warn(&format!("Could not restore {left:?} yet"));
            self.retry_at = Some(Instant::now() + RESTORE_EVERY);
        } else if self.interrupted {
            log::warn(&format!("Giving up on {left:?}"));
            self.forget_session();
        } else {
            log::warn(&format!("Could not restore {left:?}. The next start tries again"));
        }
        if self.interrupted {
            (self.on_event)(Event::Restoring(self.session.pending()));
            self.interrupted = self.retry_at.is_some();
        }
    }

    fn forget_session(&mut self) {
        self.session = Session::default();
        let _ = std::fs::remove_file(&self.journal);
    }

    /// Removes the item from the session when it is back to how it was. The
    /// current state is checked first: an interrupted run may have restored it
    /// without noting that down.
    fn restore_item(&mut self, item: Item) {
        let system = &self.system;
        match item {
            Item::Discord => {
                self.session.discord = !(system.discord_running() || system.start_discord());
                if !self.session.discord {
                    log::info("Discord is running again");
                }
            }
            Item::NightLight => {
                self.session.night_light = !(system.night_light_enabled() || system.set_night_light(true));
            }
            Item::PowerPlan => {
                self.session.power_plan = self
                    .session
                    .power_plan
                    .filter(|plan| system.power_plan() != Some(*plan) && !system.set_power_plan(*plan));
            }
            Item::Hdr => {
                let displays = system.hdr_displays();
                self.session
                    .hdr
                    .retain(|path| !displays.contains(&(path.clone(), HdrStatus::Off)) && !system.set_hdr(path, false));
            }
            Item::Displays => {
                let Some(layout) = &self.session.displays else { return };
                if system.display_layout().as_ref() == Some(layout) || system.restore_displays(layout) {
                    self.session.displays = None;
                } else if self.attempts == 1 {
                    log::warn("Could not restore the saved displays, turning all of them on");
                    system.extend_displays();
                }
            }
            Item::Audio => {
                let mut audio = std::mem::take(&mut self.session.audio);
                audio.retain(|(role, device)| system.default_playback_device(*role).as_ref() != Some(device));
                let mut left = Vec::new();
                while let Some((_, device)) = audio.first().cloned() {
                    let (same, others): (Vec<_>, Vec<_>) = audio.into_iter().partition(|(_, other)| *other == device);
                    let roles: Vec<AudioRole> = same.iter().map(|(role, _)| *role).collect();
                    if !system.set_default_playback_device(&device, &roles) {
                        left.extend(same);
                    }
                    audio = others;
                }
                self.session.audio = left;
            }
        }
    }

    /// Continues or cleans up what the previous run left behind.
    fn recover(&mut self) {
        let Some(session) = Session::load(&self.journal) else { return };
        self.session = session;
        self.dismissed = self.session.dismissed.take();
        let window = self.find_game_window();
        let continues = self.session.handed_over && self.session.by_hand;
        if self.session.phase == Phase::Playing && (window.is_some() || continues) {
            log::info("Continuing the previous session");
            self.session.handed_over = false;
            self.follow(window);
            self.set_mode(true);
            return;
        }
        if self.session.pending().is_empty() {
            self.forget_session();
            return;
        }
        log::info("The previous run was interrupted, restoring the desktop");
        self.session.phase = Phase::Leaving;
        self.interrupted = true;
        self.set_mode(false);
        (self.on_event)(Event::Restoring(self.session.pending()));
        self.restore();
    }

    fn finish_recovery(&mut self) {
        self.retry_at = None;
        if std::mem::take(&mut self.interrupted) {
            (self.on_event)(Event::Restoring(Vec::new()));
        }
    }

    fn send_hotkeys(&self, hotkeys: &[String], settings: &Settings) {
        // Windows would report the app's own shortcut back to it.
        for hotkey in hotkeys.iter().filter(|hotkey| **hotkey != settings.return_shortcut) {
            if !self.system.send_hotkey(hotkey) {
                log::warn(&format!("Could not send the hotkey {hotkey}"));
            }
            self.system.sleep(Duration::from_millis(100));
        }
    }
}
