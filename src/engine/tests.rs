use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard};

use super::*;
use crate::test_folder::TestFolder;

const GAME: WindowId = 7;
const GAME_TITLE: &str = "Steam Big Picture mode";
const LAYOUT: &[u8] = b"desktop layout";
const DESK_PLAN: u128 = 0xBA1A;

/// The parts of a computer that game mode changes.
#[derive(Clone, Debug, PartialEq)]
struct Computer {
    discord: bool,
    night_light: bool,
    power_plan: Option<u128>,
    layout: Vec<u8>,
    hdr: Vec<(&'static str, HdrStatus)>,
    /// The default device of each role.
    audio: Vec<(AudioRole, String)>,
}

struct State {
    computer: Computer,
    calls: Vec<String>,
    /// The program "crashes" at the call with this number, before or after
    /// the call has an effect.
    crash_at: Option<usize>,
    crash_after_effect: bool,
    windows: Vec<(WindowId, &'static str)>,
    program: &'static str,
    streaming: bool,
    devices: Vec<AudioDevice>,
    device_that_comes_with_the_tv: Option<AudioDevice>,
    layout_is_known: bool,
    tv_is_dark: bool,
    mode_is_refused: bool,
    /// Calls that do not work, by their first word.
    broken: Vec<&'static str>,
    hdr_is_ready_after: u32,
}

#[derive(Clone)]
struct FakeSystem(Arc<Mutex<State>>);

struct FakeWatcher(FakeSystem);

impl Drop for FakeWatcher {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.0.state().calls.push("stop watching devices".into());
        }
    }
}

fn device(id: &str, name: &str, on_display: bool) -> AudioDevice {
    AudioDevice { id: id.into(), name: name.into(), on_display }
}

fn all_roles_on(device: &str) -> Vec<(AudioRole, String)> {
    AudioRole::ALL.map(|role| (role, device.to_string())).into()
}

impl FakeSystem {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(State {
            computer: Computer {
                discord: true,
                night_light: true,
                power_plan: Some(DESK_PLAN),
                layout: LAYOUT.into(),
                hdr: vec![("Monitor", HdrStatus::On), ("TV", HdrStatus::Off)],
                audio: vec![
                    (AudioRole::Console, "speakers".into()),
                    (AudioRole::Multimedia, "speakers".into()),
                    (AudioRole::Communications, "headset".into()),
                ],
            },
            calls: Vec::new(),
            crash_at: None,
            crash_after_effect: false,
            windows: vec![(GAME, GAME_TITLE)],
            program: "steamwebhelper.exe",
            streaming: false,
            devices: vec![device("speakers", "Speakers", false), device("headset", "Headset", false)],
            device_that_comes_with_the_tv: None,
            layout_is_known: true,
            tv_is_dark: false,
            mode_is_refused: false,
            broken: Vec::new(),
            hdr_is_ready_after: 0,
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn computer(&self) -> Computer {
        self.state().computer.clone()
    }

    fn take_calls(&self) -> Vec<String> {
        std::mem::take(&mut self.state().calls)
    }

    /// Records the call and carries it out, unless it is broken or the
    /// program crashes.
    fn act(&self, call: impl Into<String>, effect: impl FnOnce(&mut Computer)) -> bool {
        let call = call.into();
        let mut state = self.state();
        let crashes = state.crash_at == Some(state.calls.len());
        let works = !state.broken.iter().any(|broken| call.starts_with(broken));
        if works && (!crashes || state.crash_after_effect) {
            effect(&mut state.computer);
        }
        state.calls.push(call);
        drop(state);
        if crashes {
            resume_unwind(Box::new("crash"));
        }
        works
    }
}

impl System for FakeSystem {
    type AudioWatcher = FakeWatcher;

    fn init_thread(&self) {}

    fn sleep(&self, duration: Duration) {
        self.act(format!("sleep {}", duration.as_millis()), |_| {});
    }

    fn steam_language(&self) -> Option<String> {
        None
    }

    fn user_locale(&self) -> String {
        "en-US".into()
    }

    fn find_window(&self, matches: &dyn Fn(WindowId, &str) -> bool) -> Option<WindowId> {
        let windows = self.state().windows.clone();
        windows.into_iter().find(|(id, title)| matches(*id, title)).map(|(id, _)| id)
    }

    fn window_exists(&self, id: WindowId) -> bool {
        self.state().windows.iter().any(|(window, _)| *window == id)
    }

    fn window_program(&self, _: WindowId) -> Option<String> {
        Some(self.state().program.into())
    }

    fn move_to_primary(&self, id: WindowId) {
        self.act(format!("move window {id}"), |_| {});
    }

    fn click_steam_window(&self, id: WindowId) -> bool {
        self.act(format!("click window {id}"), |_| {})
    }

    fn close_big_picture(&self) {
        self.act("close Big Picture", |_| {});
    }

    fn sunshine_is_streaming(&self) -> bool {
        self.state().streaming
    }

    fn discord_running(&self) -> bool {
        self.computer().discord
    }

    fn close_discord(&self) -> bool {
        self.act("close discord", |computer| computer.discord = false)
    }

    fn start_discord(&self) -> bool {
        self.act("start discord", |computer| {
            assert!(!computer.discord, "Discord started twice");
            computer.discord = true;
        })
    }

    fn night_light_enabled(&self) -> bool {
        self.computer().night_light
    }

    fn set_night_light(&self, enabled: bool) -> bool {
        self.act(format!("night light {enabled}"), |computer| computer.night_light = enabled)
    }

    fn power_plan(&self) -> Option<u128> {
        self.computer().power_plan
    }

    fn set_power_plan(&self, plan: u128) -> bool {
        self.act(format!("power plan {plan:x}"), |computer| computer.power_plan = Some(plan))
    }

    fn pause_media(&self) {
        self.act("pause media", |_| {});
    }

    fn send_hotkey(&self, hotkey: &str) -> bool {
        self.act(format!("hotkey {hotkey}"), |_| {})
    }

    fn playback_devices(&self) -> Vec<AudioDevice> {
        self.state().devices.clone()
    }

    fn default_playback_device(&self, role: AudioRole) -> Option<String> {
        self.computer().audio.into_iter().find(|(known, _)| *known == role).map(|(_, device)| device)
    }

    fn set_default_playback_device(&self, id: &str, roles: &[AudioRole]) -> bool {
        let exists = self.state().devices.iter().any(|device| device.id == id);
        self.act(format!("play {roles:?} on {id}"), |computer| {
            for (role, device) in &mut computer.audio {
                if exists && roles.contains(role) {
                    *device = id.into();
                }
            }
        }) && exists
    }

    fn watch_playback_devices(&self, _: Box<dyn Fn() + Send + Sync>) -> Option<FakeWatcher> {
        self.act("watch devices", |_| {});
        Some(FakeWatcher(self.clone()))
    }

    fn display_layout(&self) -> Option<Vec<u8>> {
        let state = self.state();
        state.layout_is_known.then(|| state.computer.layout.clone())
    }

    fn switch_displays(&self, displays: &[GameDisplay]) -> DisplaySwitch {
        let names: Vec<&str> = displays.iter().map(|display| display.device_path.as_str()).collect();
        let names = names.join(", ");
        if self.state().tv_is_dark {
            self.act(format!("dark {names}"), |_| {});
            return DisplaySwitch::Waiting;
        }
        let device = self.state().device_that_comes_with_the_tv.take();
        self.state().devices.extend(device);
        self.act(format!("show on {names}"), |computer| computer.layout = names.clone().into());
        if self.state().mode_is_refused {
            DisplaySwitch::ModeRefused
        } else {
            DisplaySwitch::Done
        }
    }

    fn restore_displays(&self, layout: &[u8]) -> bool {
        self.act(format!("restore {}", String::from_utf8_lossy(layout)), |computer| computer.layout = layout.into())
    }

    fn extend_displays(&self) {
        self.act("extend displays", |computer| computer.layout = b"all displays".into());
    }

    fn display_name(&self, device_path: &str) -> Option<String> {
        (device_path == "TV").then(|| "LG TV".into())
    }

    fn hdr_displays(&self) -> Vec<(String, HdrStatus)> {
        let mut state = self.state();
        let ready = state.hdr_is_ready_after == 0;
        state.hdr_is_ready_after = state.hdr_is_ready_after.saturating_sub(1);
        let status = |status| if ready { status } else { HdrStatus::Unsupported };
        state.computer.hdr.iter().map(|(display, hdr)| (display.to_string(), status(*hdr))).collect()
    }

    fn set_hdr(&self, device_path: &str, enabled: bool) -> bool {
        self.act(format!("hdr {device_path} {enabled}"), |computer| {
            for (display, status) in &mut computer.hdr {
                if *display == device_path {
                    *status = if enabled { HdrStatus::On } else { HdrStatus::Off };
                }
            }
        })
    }
}

struct Fixture {
    system: FakeSystem,
    worker: Worker<FakeSystem>,
    settings: Arc<Mutex<Settings>>,
    events: Arc<Mutex<Vec<Event>>>,
    folder: Arc<TestFolder>,
}

impl Fixture {
    fn new(settings: Settings) -> Self {
        Self::on(FakeSystem::new(), settings, Arc::new(TestFolder::new()))
    }

    fn on(system: FakeSystem, settings: Settings, folder: Arc<TestFolder>) -> Self {
        let settings = Arc::new(Mutex::new(settings));
        let events = Arc::new(Mutex::new(Vec::new()));
        let (current, reported) = (settings.clone(), events.clone());
        let worker = Worker::new(
            system.clone(),
            journal(folder.path()),
            Box::new(move || current.lock().unwrap().clone()),
            Box::new(move |event| reported.lock().unwrap().push(event)),
            mpsc::channel().0,
        );
        Self { system, worker, settings, events, folder }
    }

    /// The same computer after the program was started again.
    fn restarted(&self) -> Self {
        self.system.take_calls();
        let settings = self.settings.lock().unwrap().clone();
        let mut fixture = Self::on(self.system.clone(), settings, self.folder.clone());
        fixture.worker.recover();
        fixture
    }

    fn open_game(&mut self) {
        self.worker.handle(Command::WindowActivated(GAME, GAME_TITLE.into()));
    }

    fn close_game(&mut self) {
        self.system.state().windows.clear();
        self.worker.tick();
    }

    /// Lets the time pass in which a closed window can come back.
    fn forget_dismissed(&mut self) {
        self.worker.dismissed_gone = Instant::now().checked_sub(REOPENS_WITHIN);
        self.worker.tick();
        assert_eq!(self.worker.dismissed, None);
    }

    /// Lets the time until the next attempt pass.
    fn retry(&mut self) {
        assert!(self.worker.retry_at.is_some_and(|time| time > Instant::now()));
        self.worker.retry_at = Some(Instant::now());
        self.worker.tick();
    }

    /// Lets the time until the displays are tried again pass.
    fn retry_displays(&mut self) {
        self.worker.displays_wait.as_mut().expect("a display is awaited").next = Instant::now();
        self.worker.tick();
    }

    fn device_appears(&mut self, device: AudioDevice) {
        self.system.state().devices.push(device);
        self.worker.handle(Command::AudioDeviceAppeared);
    }

    fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut self.events.lock().unwrap())
    }

    fn modes(&self) -> Vec<bool> {
        let is_mode = |event: &Event| if let Event::ModeChanged(mode) = event { Some(*mode) } else { None };
        self.events.lock().unwrap().iter().filter_map(is_mode).collect()
    }

    fn has_journal(&self) -> bool {
        self.worker.journal.exists()
    }
}

/// Settings that leave the computer alone.
fn nothing() -> Settings {
    Settings { switch_audio: false, switch_displays: false, ..Settings::default() }
}

fn everything() -> Settings {
    Settings {
        switch_audio: true,
        game_audio_device: "receiver".into(),
        switch_displays: true,
        game_displays: tv(),
        hdr: true,
        night_light_off: true,
        performance_power_plan: true,
        pause_media: true,
        close_discord: true,
        skip_intro: true,
        game_hotkeys: vec!["Ctrl+F1".into()],
        desktop_hotkeys: vec!["Ctrl+F2".into()],
        ..Settings::default()
    }
}

fn tv() -> Vec<GameDisplay> {
    vec![GameDisplay { device_path: "TV".into(), width: 0, height: 0, refresh_rate: 0 }]
}

fn full_fixture() -> Fixture {
    let fixture = Fixture::new(everything());
    fixture.system.state().devices.push(device("receiver", "Receiver", false));
    fixture
}

#[test]
fn follows_the_game_window() {
    let mut fixture = Fixture::new(nothing());
    fixture.worker.handle(Command::WindowActivated(1, "Notepad".into()));
    assert!(fixture.modes().is_empty());

    fixture.open_game();
    fixture.open_game();
    fixture.worker.tick();
    assert_eq!(fixture.modes(), [true]);
    assert!(was_playing(fixture.folder.path()));

    fixture.close_game();
    fixture.worker.tick();
    assert_eq!(fixture.modes(), [true, false]);
    assert!(!was_playing(fixture.folder.path()));
    assert!(fixture.system.take_calls().is_empty());
}

#[test]
fn follows_other_programs() {
    let custom = |title: &str| Settings {
        game_window: GameWindow::Custom,
        custom_window_title: title.into(),
        ..nothing()
    };
    let mut fixture = Fixture::new(custom("  My launch "));
    fixture.open_game();
    assert!(fixture.modes().is_empty());
    fixture.worker.handle(Command::WindowActivated(GAME, "My Launcher 2.0".into()));
    assert_eq!(fixture.modes(), [true]);

    let mut fixture = Fixture::new(custom("  "));
    fixture.worker.handle(Command::WindowActivated(GAME, "Anything".into()));
    assert!(fixture.modes().is_empty());
}

#[test]
fn follows_playnite_only_in_fullscreen() {
    let mut fixture = Fixture::new(Settings { game_window: GameWindow::Playnite, ..nothing() });
    fixture.system.state().program = "Playnite.DesktopApp.exe";
    fixture.worker.handle(Command::WindowActivated(GAME, "Playnite".into()));
    assert!(fixture.modes().is_empty());
    fixture.system.state().program = "Playnite.FullscreenApp.exe";
    fixture.worker.handle(Command::WindowActivated(GAME, "Playnite".into()));
    assert_eq!(fixture.modes(), [true]);
}

#[test]
fn switches_by_hand() {
    let mut fixture = Fixture::new(nothing());
    fixture.system.state().windows.clear();
    fixture.worker.handle(Command::Toggle);
    fixture.worker.tick();
    assert_eq!(fixture.modes(), [true], "no window is followed");
    fixture.worker.handle(Command::StartGameMode);
    assert_eq!(fixture.modes(), [true]);
    fixture.worker.handle(Command::Toggle);
    fixture.worker.handle(Command::StartGameMode);
    fixture.worker.handle(Command::ReturnToDesktop);
    fixture.worker.handle(Command::ReturnToDesktop);
    assert_eq!(fixture.modes(), [true, false, true, false]);
}

#[test]
fn closes_big_picture_on_the_desktop_displays() {
    let on_displays = || Settings { switch_displays: true, game_displays: tv(), ..nothing() };
    let after_return = |settings, broken| {
        let mut fixture = Fixture::new(settings);
        fixture.system.state().program = PLAYNITE_FULLSCREEN;
        fixture.worker.handle(Command::StartGameMode);
        fixture.system.state().broken = broken;
        fixture.system.take_calls();
        fixture.worker.handle(Command::ReturnToDesktop);
        fixture.system.take_calls()
    };
    let calls = after_return(on_displays(), vec![]);
    assert!(calls[0].starts_with("restore "), "{calls:?}");
    assert_eq!(calls[1..], ["sleep 2000", "close Big Picture"]);

    let not_restored = after_return(on_displays(), vec!["restore", "extend"]);
    assert!(!not_restored.contains(&"close Big Picture".to_string()), "{not_restored:?}");
    let playnite = Settings { game_window: GameWindow::Playnite, ..nothing() };
    assert!(after_return(playnite, vec![]).is_empty());
    let mut by_hand = Fixture::new(nothing());
    by_hand.system.state().windows.clear();
    by_hand.worker.handle(Command::StartGameMode);
    by_hand.worker.handle(Command::ReturnToDesktop);
    assert!(by_hand.system.take_calls().is_empty(), "there is nothing to close");

    let mut fixture = Fixture::new(nothing());
    fixture.open_game();
    fixture.close_game();
    assert!(fixture.system.take_calls().is_empty(), "the user closed it");
}

#[test]
fn follows_a_game_that_opens_after_switching_by_hand() {
    let mut fixture = Fixture::new(nothing());
    fixture.system.state().windows.clear();
    fixture.worker.handle(Command::Toggle);
    assert!(fixture.worker.session.by_hand);
    fixture.system.state().windows = vec![(GAME, GAME_TITLE)];
    fixture.open_game();
    fixture.worker.handle(Command::WindowActivated(8, GAME_TITLE.into()));
    assert_eq!(fixture.worker.tracked, Some(GAME));
    assert!(!fixture.worker.session.by_hand);
    fixture.close_game();
    assert_eq!(fixture.modes(), [true, false]);
}

#[test]
fn follows_a_game_that_was_open_when_switching_by_hand() {
    let mut fixture = Fixture::new(nothing());
    fixture.open_game();
    fixture.worker.handle(Command::ReturnToDesktop);
    fixture.worker.handle(Command::StartGameMode);
    fixture.close_game();
    assert_eq!(fixture.modes(), [true, false, true, false]);
}

#[test]
fn follows_a_game_that_was_opened_again() {
    let mut fixture = Fixture::new(nothing());
    fixture.open_game();
    fixture.system.state().windows = vec![(8, GAME_TITLE)];
    fixture.worker.tick();
    assert_eq!(fixture.modes(), [true]);
    assert_eq!(fixture.worker.tracked, Some(8));
    fixture.close_game();
    assert_eq!(fixture.modes(), [true, false]);
}

#[test]
fn a_game_the_user_left_waits_until_it_is_opened_again() {
    for by_hand in [false, true] {
        let mut fixture = Fixture::new(nothing());
        if by_hand {
            fixture.worker.handle(Command::Toggle);
        } else {
            fixture.open_game();
        }
        fixture.worker.handle(Command::ReturnToDesktop);
        fixture.open_game();
        fixture.worker.tick();
        fixture.open_game();
        assert_eq!(fixture.modes(), [true, false], "by hand: {by_hand}");

        fixture.close_game();
        fixture.forget_dismissed();
        fixture.system.state().windows = vec![(GAME, GAME_TITLE)];
        fixture.open_game();
        assert_eq!(fixture.modes(), [true, false, true]);
    }
}

#[test]
fn a_window_that_steam_opens_while_closing_does_not_start_game_mode() {
    let mut fixture = Fixture::new(nothing());
    let show = |fixture: &mut Fixture, windows| {
        fixture.system.state().windows = windows;
        fixture.worker.tick();
    };
    let activate = |fixture: &mut Fixture, id| fixture.worker.handle(Command::WindowActivated(id, GAME_TITLE.into()));
    fixture.open_game();
    fixture.worker.handle(Command::ReturnToDesktop);

    // Replaced before anybody noticed that the first one is gone.
    fixture.system.state().windows = vec![(8, GAME_TITLE)];
    activate(&mut fixture, 8);
    assert_eq!(fixture.worker.dismissed, Some(8));
    show(&mut fixture, vec![(9, GAME_TITLE)]);
    assert_eq!(fixture.worker.dismissed, Some(9));

    // Opened a moment after the first one was gone.
    show(&mut fixture, vec![]);
    fixture.worker.tick();
    assert_eq!(fixture.worker.dismissed, Some(9));
    fixture.system.state().windows = vec![(10, GAME_TITLE)];
    activate(&mut fixture, 10);
    assert_eq!(fixture.worker.dismissed, Some(10));
    assert_eq!(fixture.worker.dismissed_gone, None);

    // The message about a window can come after the window is gone.
    show(&mut fixture, vec![]);
    fixture.forget_dismissed();
    activate(&mut fixture, 10);
    assert_eq!(fixture.modes(), [true, false]);

    // Game mode by hand starts afresh.
    fixture.worker.dismissed = Some(10);
    fixture.worker.handle(Command::StartGameMode);
    assert_eq!(fixture.worker.dismissed, None);
}

#[test]
fn returning_leaves_the_window_that_is_open_now() {
    let mut fixture = Fixture::new(nothing());
    fixture.open_game();
    fixture.system.state().windows = vec![(8, GAME_TITLE)];
    fixture.worker.handle(Command::ReturnToDesktop);
    assert_eq!(fixture.worker.dismissed, Some(8));
}

#[test]
fn can_stay_on_desktop_while_streaming() {
    let settings = Settings { stay_on_desktop_while_streaming: true, ..nothing() };
    let mut fixture = Fixture::new(settings);
    fixture.system.state().streaming = true;
    fixture.open_game();
    assert!(fixture.modes().is_empty());
    fixture.system.state().streaming = false;
    fixture.open_game();
    assert_eq!(fixture.modes(), [true]);

    let mut fixture = Fixture::new(nothing());
    fixture.system.state().streaming = true;
    fixture.open_game();
    assert_eq!(fixture.modes(), [true]);
}

#[test]
fn applies_everything_and_undoes_it() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    fixture.open_game();
    assert_eq!(
        fixture.system.take_calls(),
        [
            "close discord",
            "night light false",
            "power plan 8c5e7fdae8bf4a969a85a6e23a8c635c",
            "pause media",
            "show on TV",
            "move window 7",
            "hdr TV true",
            "play [Console, Multimedia, Communications] on receiver",
            "hotkey Ctrl+F1",
            "sleep 100",
            "sleep 1500",
            "move window 7",
            "click window 7",
        ]
    );
    fixture.close_game();
    assert_eq!(
        fixture.system.take_calls(),
        [
            "start discord",
            "night light true",
            "power plan ba1a",
            "hdr TV false",
            "restore desktop layout",
            "play [Console, Multimedia] on speakers",
            "play [Communications] on headset",
            "hotkey Ctrl+F2",
            "sleep 100",
        ]
    );
    assert_eq!(fixture.system.computer(), before);
    assert_eq!(fixture.take_events(), [Event::ModeChanged(true), Event::ModeChanged(false)]);
    assert!(!fixture.has_journal());
}

/// Runs until the program crashes at the given call. False when it never does.
fn crashes(fixture: &mut Fixture, at: usize, after_effect: bool, run: impl FnOnce(&mut Fixture)) -> bool {
    {
        let mut state = fixture.system.state();
        state.calls.clear();
        state.crash_at = Some(at);
        state.crash_after_effect = after_effect;
    }
    let crashed = catch_unwind(AssertUnwindSafe(|| run(fixture))).is_err();
    fixture.system.state().crash_at = None;
    crashed
}

#[test]
fn comes_back_from_a_crash_at_any_step() {
    let mut crashes_seen = 0;
    for after_effect in [false, true] {
        for at in 0.. {
            let mut fixture = full_fixture();
            let before = fixture.system.computer();
            let play = |fixture: &mut Fixture| {
                fixture.open_game();
                fixture.close_game();
            };
            if !crashes(&mut fixture, at, after_effect, play) {
                break;
            }
            crashes_seen += 1;
            fixture.system.state().windows.clear();

            let restarted = fixture.restarted();
            let step = format!("step {at}, after its effect: {after_effect}");
            assert_eq!(restarted.system.computer(), before, "{step}");
            assert!(!restarted.has_journal(), "{step}");
            assert!(!restarted.worker.game_mode);

            let again = restarted.restarted();
            assert!(again.system.take_calls().is_empty(), "{step}");
            assert!(again.take_events().is_empty(), "{step}");
        }
    }
    assert!(crashes_seen > 30);
}

#[test]
fn comes_back_from_a_crash_while_restoring_after_a_crash() {
    for at in 0.. {
        let mut fixture = full_fixture();
        let before = fixture.system.computer();
        fixture.open_game();
        fixture.system.state().windows.clear();
        let settings = fixture.settings.lock().unwrap().clone();
        let mut second = Fixture::on(fixture.system.clone(), settings, fixture.folder.clone());
        let crashed = crashes(&mut second, at, at % 2 == 0, |fixture| fixture.worker.recover());
        assert_eq!(second.restarted().system.computer(), before, "step {at}");
        if !crashed {
            assert!(at > 5);
            break;
        }
    }
}

#[test]
fn leaves_alone_what_was_already_so() {
    let mut fixture = Fixture::new(Settings {
        hdr: true,
        night_light_off: true,
        close_discord: true,
        switch_displays: true,
        game_displays: Vec::new(),
        ..nothing()
    });
    {
        let mut state = fixture.system.state();
        state.computer.discord = false;
        state.computer.night_light = false;
        state.computer.hdr = vec![("Monitor", HdrStatus::On), ("Old", HdrStatus::On)];
    }
    fixture.open_game();
    fixture.close_game();
    assert!(fixture.system.take_calls().is_empty());
}

#[test]
fn leaves_alone_what_is_not_chosen() {
    let mut fixture = Fixture::new(Settings { game_displays: tv(), ..nothing() });
    fixture.open_game();
    fixture.close_game();
    assert!(fixture.system.take_calls().is_empty());
}

#[test]
fn does_not_change_what_cannot_be_read() {
    let mut fixture = Fixture::new(Settings {
        performance_power_plan: true,
        game_audio_device: "receiver".into(),
        ..Settings::default()
    });
    {
        let mut state = fixture.system.state();
        state.computer.power_plan = None;
        state.computer.audio.retain(|(role, _)| *role == AudioRole::Communications);
        state.devices.push(device("receiver", "Receiver", false));
    }
    fixture.open_game();
    assert_eq!(fixture.system.take_calls(), ["play [Communications] on receiver"]);
}

#[test]
fn hdr_follows_each_display() {
    let mut fixture = Fixture::new(Settings { hdr: true, ..nothing() });
    fixture.system.state().computer.hdr = vec![("Monitor", HdrStatus::Off), ("TV", HdrStatus::Off)];
    fixture.open_game();
    assert_eq!(fixture.system.take_calls(), ["hdr Monitor true", "hdr TV true"], "all displays stay in use");
    fixture.system.state().computer.hdr[0].1 = HdrStatus::Off;
    fixture.close_game();
    assert_eq!(fixture.system.take_calls(), ["hdr TV false"], "the other one is off already");

    let mut fixture = Fixture::new(Settings { hdr: true, switch_displays: true, game_displays: tv(), ..nothing() });
    fixture.system.state().computer.hdr[0].1 = HdrStatus::Off;
    fixture.system.state().broken = vec!["hdr"];
    fixture.open_game();
    assert_eq!(fixture.system.take_calls()[..3], ["show on TV", "move window 7", "hdr TV true"]);
    assert_eq!(fixture.worker.session.hdr, ["TV"]);
}

#[test]
fn waits_for_a_display_to_report_hdr() {
    let settings = Settings { hdr: true, ..nothing() };
    let mut fixture = Fixture::new(settings.clone());
    fixture.system.state().hdr_is_ready_after = 2;
    fixture.open_game();
    assert_eq!(fixture.system.take_calls(), ["sleep 300", "sleep 300", "hdr TV true"]);

    for displays in [vec![], vec![("Old", HdrStatus::Unsupported)]] {
        let mut fixture = Fixture::new(settings.clone());
        fixture.system.state().computer.hdr = displays;
        fixture.open_game();
        assert_eq!(fixture.system.take_calls(), ["sleep 300"; 9]);
    }
}

#[test]
fn keeps_the_displays_when_the_layout_cannot_be_saved() {
    let settings = Settings { game_audio_device: "receiver".into(), ..everything() };
    for layout_is_known in [false, true] {
        let mut fixture = Fixture::new(settings.clone());
        let before = fixture.system.computer();
        fixture.system.state().devices.push(device("receiver", "Receiver", false));
        fixture.system.state().layout_is_known = layout_is_known;
        if layout_is_known {
            fixture.worker.journal = fixture.folder.path().join("missing").join("restore.ini");
        }
        fixture.open_game();
        let calls = fixture.system.take_calls();
        assert!(!calls.iter().any(|call| call.starts_with("show")), "{calls:?}");
        assert!(calls.contains(&"play [Console, Multimedia, Communications] on receiver".to_string()));
        assert!(!calls.contains(&"move window 7".to_string()));
        assert_eq!(fixture.take_events(), [Event::ModeChanged(true), Event::DisplaysKept]);
        fixture.close_game();
        assert_eq!(fixture.system.computer(), before);
    }
}

#[test]
fn turns_on_all_displays_until_the_layout_can_be_restored() {
    let mut fixture = Fixture::new(Settings { switch_displays: true, game_displays: tv(), ..nothing() });
    fixture.system.state().broken = vec!["restore"];
    fixture.open_game();
    fixture.close_game();
    assert_eq!(
        fixture.system.take_calls(),
        ["show on TV", "move window 7", "sleep 1500", "move window 7", "restore desktop layout", "extend displays"]
    );
    fixture.worker.tick();
    assert!(fixture.system.take_calls().is_empty(), "not yet");
    fixture.retry();
    assert_eq!(fixture.system.take_calls(), ["restore desktop layout"]);
    fixture.system.state().broken.clear();
    fixture.retry();
    assert_eq!(fixture.system.computer().layout, LAYOUT);
    assert!(!fixture.has_journal());
    assert_eq!(fixture.worker.retry_at, None);
}

#[test]
fn a_dark_display_is_tried_again_while_the_game_is_open() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    fixture.system.state().tv_is_dark = true;
    fixture.open_game();
    let calls = fixture.system.take_calls();
    assert_eq!(calls.last().unwrap(), "dark TV", "nothing that needs the TV: {calls:?}");
    assert_eq!(fixture.take_events(), [Event::ModeChanged(true), Event::DisplaysWaiting(true)]);
    assert_eq!(fixture.worker.session.phase, Phase::Entering);

    fixture.worker.tick();
    assert!(fixture.system.take_calls().is_empty(), "not yet");
    fixture.retry_displays();
    fixture.retry_displays();
    assert_eq!(fixture.system.take_calls(), ["dark TV", "dark TV"]);
    assert!(fixture.take_events().is_empty());

    fixture.system.state().tv_is_dark = false;
    fixture.retry_displays();
    assert_eq!(
        fixture.system.take_calls(),
        [
            "show on TV",
            "move window 7",
            "hdr TV true",
            "play [Console, Multimedia, Communications] on receiver",
            "hotkey Ctrl+F1",
            "sleep 100",
            "sleep 1500",
            "move window 7",
            "click window 7",
        ]
    );
    assert_eq!(fixture.take_events(), [Event::DisplaysWaiting(false)]);
    assert!(was_playing(fixture.folder.path()));
    fixture.worker.tick();
    assert!(fixture.system.take_calls().is_empty(), "once is enough");
    fixture.close_game();
    assert_eq!(fixture.system.computer(), before);
}

#[test]
fn a_display_that_stays_dark_is_tried_less_often() {
    let mut fixture = Fixture::new(Settings { switch_displays: true, game_displays: tv(), ..nothing() });
    fixture.system.state().tv_is_dark = true;
    fixture.open_game();
    let pause = |fixture: &Fixture| fixture.worker.displays_wait.as_ref().unwrap().next - Instant::now();
    assert!(pause(&fixture) <= DISPLAYS_EVERY);
    fixture.retry_displays();
    assert!(pause(&fixture) <= DISPLAYS_EVERY && pause(&fixture) > DISPLAYS_EVERY / 2);
    let long_ago = Instant::now().checked_sub(DISPLAYS_OFTEN_FOR).expect("the computer runs longer than a minute");
    fixture.worker.displays_wait.as_mut().unwrap().since = long_ago;
    fixture.retry_displays();
    assert!(pause(&fixture) <= DISPLAYS_EVERY_LATER && pause(&fixture) > DISPLAYS_EVERY_LATER / 2);
}

#[test]
fn waiting_for_a_display_ends_when_the_game_closes() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    fixture.system.state().tv_is_dark = true;
    fixture.open_game();
    fixture.system.take_calls();
    fixture.take_events();
    fixture.close_game();
    assert_eq!(fixture.system.computer(), before);
    let calls = fixture.system.take_calls();
    assert!(!calls.iter().any(|call| call.starts_with("hotkey")), "{calls:?}");
    assert_eq!(fixture.take_events(), [Event::DisplaysWaiting(false), Event::ModeChanged(false)]);
    fixture.worker.tick();
    assert!(fixture.system.take_calls().is_empty());
}

#[test]
fn a_refused_mode_is_reported() {
    let mut fixture = Fixture::new(Settings { switch_displays: true, game_displays: tv(), ..nothing() });
    fixture.system.state().mode_is_refused = true;
    fixture.open_game();
    assert_eq!(fixture.take_events(), [Event::ModeChanged(true), Event::ModeRefused]);
    assert!(was_playing(fixture.folder.path()));
}

#[test]
fn the_audio_device_is_awaited_from_the_moment_the_tv_is_on() {
    let mut fixture = Fixture::new(Settings { switch_displays: true, game_displays: tv(), ..Settings::default() });
    fixture.system.state().tv_is_dark = true;
    fixture.worker.handle(Command::Toggle);
    assert!(fixture.worker.tv_audio.as_ref().unwrap().1.is_none());
    fixture.device_appears(device("tv", "LG TV", true));
    assert_eq!(fixture.system.take_calls(), ["watch devices", "dark TV"], "the picture comes first");
    fixture.system.state().tv_is_dark = false;
    fixture.retry_displays();
    let on_tv = "play [Console, Multimedia, Communications] on tv";
    assert_eq!(fixture.system.take_calls(), ["show on TV", "stop watching devices", on_tv]);
}

#[test]
fn a_new_game_keeps_what_the_last_one_could_not_restore() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    let broken = vec!["start", "night light true", "power plan ba1a", "hdr TV false", "restore", "play"];
    fixture.open_game();
    fixture.system.state().broken = broken;
    fixture.close_game();
    assert_ne!(fixture.system.computer(), before);
    fixture.system.state().windows = vec![(GAME, GAME_TITLE)];
    fixture.open_game();
    assert_eq!(fixture.worker.retry_at, None, "nothing is restored during the game");
    fixture.system.state().broken.clear();
    fixture.close_game();
    assert_eq!(fixture.system.computer(), before);
}

#[test]
fn stops_trying_after_a_while() {
    let mut fixture = Fixture::new(Settings { night_light_off: true, ..nothing() });
    fixture.open_game();
    fixture.system.state().broken = vec!["night light"];
    fixture.close_game();
    for _ in 1..RESTORE_ATTEMPTS {
        fixture.retry();
    }
    assert_eq!(fixture.worker.retry_at, None);
    assert!(fixture.has_journal(), "the next start tries again");

    let mut second = fixture.restarted();
    let restoring = Event::Restoring(vec![Item::NightLight]);
    assert_eq!(second.take_events(), [Event::ModeChanged(false), restoring.clone(), restoring.clone()]);
    for _ in 2..RESTORE_ATTEMPTS {
        second.retry();
        assert_eq!(second.take_events(), std::slice::from_ref(&restoring));
    }
    second.retry();
    assert_eq!(second.take_events(), [Event::Restoring(vec![])]);
    assert_eq!(second.worker.retry_at, None);
    assert!(!second.has_journal());
}

#[test]
fn a_new_game_ends_the_message_about_restoring() {
    let mut fixture = Fixture::new(Settings { night_light_off: true, ..nothing() });
    fixture.open_game();
    fixture.system.state().windows.clear();
    fixture.system.state().broken = vec!["night light"];
    let mut second = fixture.restarted();
    second.take_events();
    second.system.state().windows = vec![(GAME, GAME_TITLE)];
    second.open_game();
    assert_eq!(second.take_events(), [Event::Restoring(vec![]), Event::ModeChanged(true)]);
    second.worker.handle(Command::Toggle);
    assert_eq!(second.take_events(), [Event::ModeChanged(false)]);
}

#[test]
fn uses_the_audio_device_of_the_tv() {
    let settings = Settings { switch_displays: true, game_displays: tv(), ..Settings::default() };
    let tv_audio = device("tv", "LG TV (NVIDIA High Definition Audio)", true);
    let on_tv = "play [Console, Multimedia, Communications] on tv";
    let start = |change: &dyn Fn(&mut State)| {
        let mut fixture = Fixture::new(settings.clone());
        change(&mut fixture.system.state());
        fixture.worker.handle(Command::Toggle);
        fixture
    };

    let fixture = start(&|state| state.device_that_comes_with_the_tv = Some(tv_audio.clone()));
    assert_eq!(fixture.system.take_calls(), ["watch devices", "show on TV", "stop watching devices", on_tv]);

    let fixture = start(&|state| {
        state.devices.push(device("monitor", "Monitor (Audio)", true));
        state.devices.push(tv_audio.clone());
    });
    assert!(fixture.system.take_calls().contains(&on_tv.to_string()), "it was on before");

    let mut fixture = start(&|state| state.devices.push(device("monitor", "Monitor (Audio)", true)));
    assert_eq!(fixture.system.take_calls(), ["watch devices", "show on TV"]);
    fixture.device_appears(device("earbuds", "Earbuds", false));
    assert!(fixture.system.take_calls().is_empty(), "not the audio of a display");
    fixture.device_appears(device("tv", "Digital Output", true));
    assert_eq!(fixture.system.take_calls(), ["stop watching devices", on_tv], "new, although without the name");
    fixture.device_appears(device("other", "LG TV", true));
    assert!(fixture.system.take_calls().is_empty());
}

#[test]
fn a_device_that_appears_much_later_is_not_the_tv() {
    let mut fixture = Fixture::new(Settings { switch_displays: true, game_displays: tv(), ..Settings::default() });
    fixture.worker.handle(Command::Toggle);
    fixture.worker.tick();
    let (_, until) = fixture.worker.tv_audio.as_mut().unwrap();
    assert!(until.unwrap() > Instant::now() + TV_AUDIO_TIMEOUT / 2);
    *until = Some(Instant::now());
    fixture.system.take_calls();
    fixture.worker.tick();
    fixture.device_appears(device("tv", "LG TV", true));
    assert_eq!(fixture.system.take_calls(), ["stop watching devices"]);
}

#[test]
fn audio_settings_changed_during_the_game_do_not_matter() {
    for desktop_device in ["", "receiver"] {
        let mut fixture = full_fixture();
        let before = fixture.system.computer();
        fixture.open_game();
        *fixture.settings.lock().unwrap() =
            Settings { switch_audio: false, desktop_audio_device: desktop_device.into(), ..everything() };
        fixture.close_game();
        assert_eq!(fixture.system.computer().audio, before.audio);
    }
}

#[test]
fn returns_to_the_chosen_desktop_device() {
    let settings = Settings { desktop_audio_device: "headset".into(), ..Settings::default() };
    let mut fixture = Fixture::new(settings);
    fixture.worker.handle(Command::Toggle);
    fixture.worker.handle(Command::Toggle);
    assert_eq!(fixture.system.computer().audio, all_roles_on("headset"));
}

#[test]
fn waits_for_a_desktop_device_that_is_unplugged() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    fixture.open_game();
    fixture.system.state().devices.retain(|device| device.id != "headset");
    fixture.close_game();
    assert_eq!(fixture.worker.session.audio, [(AudioRole::Communications, "headset".to_string())]);
    fixture.system.state().devices.push(device("headset", "Headset", false));
    fixture.retry();
    assert_eq!(fixture.system.computer(), before);
}

/// A game that ended while the desktop device was unplugged for good.
fn stuck_on_the_receiver() -> Fixture {
    let mut fixture = full_fixture();
    fixture.open_game();
    fixture.system.state().devices.retain(|device| device.id == "receiver");
    fixture.close_game();
    for _ in 1..RESTORE_ATTEMPTS {
        fixture.retry();
    }
    assert_eq!(fixture.system.computer().audio, all_roles_on("receiver"));
    fixture.system.state().windows = vec![(GAME, GAME_TITLE)];
    fixture
}

#[test]
fn a_device_chosen_since_the_last_game_replaces_the_old_one() {
    let mut fixture = stuck_on_the_receiver();
    fixture.system.state().devices.push(device("new", "New speakers", false));
    fixture.system.state().computer.audio = all_roles_on("new");
    fixture.open_game();
    fixture.close_game();
    assert_eq!(fixture.system.computer().audio, all_roles_on("new"));
}

#[test]
fn the_old_device_is_kept_while_nothing_else_was_chosen() {
    let mut fixture = stuck_on_the_receiver();
    fixture.open_game();
    fixture.system.state().devices.push(device("speakers", "Speakers", false));
    fixture.system.state().devices.push(device("headset", "Headset", false));
    fixture.close_game();
    assert_eq!(fixture.system.computer(), FakeSystem::new().computer());
}

#[test]
fn clicks_only_in_a_steam_window_that_opened() {
    let settings = Settings { skip_intro: true, ..nothing() };
    let mut fixture = Fixture::new(settings.clone());
    fixture.worker.handle(Command::Toggle);
    assert!(fixture.system.take_calls().is_empty());

    let custom = Settings { game_window: GameWindow::Custom, custom_window_title: "Steam".into(), ..settings.clone() };
    let mut fixture = Fixture::new(custom);
    fixture.open_game();
    assert_eq!(fixture.modes(), [true]);
    assert!(fixture.system.take_calls().is_empty());

    let mut fixture = Fixture::new(settings);
    fixture.open_game();
    assert_eq!(fixture.system.take_calls(), ["click window 7"]);
}

#[test]
fn logs_what_happens_to_discord() {
    let mut fixture = Fixture::new(Settings { close_discord: true, ..nothing() });
    let about_discord = || -> Vec<String> {
        log::tests::take_lines().into_iter().filter(|line| line.contains("Discord")).collect()
    };
    fixture.worker.handle(Command::StartGameMode);
    assert_eq!(about_discord(), ["info Discord was closed"]);
    fixture.system.state().broken = vec!["start discord"];
    fixture.worker.handle(Command::ReturnToDesktop);
    assert!(!about_discord().contains(&"info Discord is running again".to_string()));
    fixture.system.state().broken.clear();
    fixture.worker.restore();
    assert_eq!(about_discord(), ["info Discord is running again"]);
}

#[test]
fn does_not_reopen_discord_that_stayed_open() {
    let mut fixture = Fixture::new(Settings { close_discord: true, ..nothing() });
    fixture.system.state().broken = vec!["close discord"];
    fixture.open_game();
    fixture.system.state().computer.discord = false;
    fixture.close_game();
    assert_eq!(fixture.system.take_calls(), ["close discord"]);
}

#[test]
fn does_not_press_its_own_shortcut() {
    let mut fixture = Fixture::new(Settings {
        game_hotkeys: vec!["Ctrl+F1".into(), "Ctrl+F12".into()],
        return_shortcut: "Ctrl+F12".into(),
        ..nothing()
    });
    fixture.open_game();
    assert_eq!(fixture.system.take_calls(), ["hotkey Ctrl+F1", "sleep 100"]);
}

#[test]
fn logs_what_did_not_work() {
    let mut fixture = full_fixture();
    fixture.system.state().broken = vec!["hotkey", "hdr", "play"];
    log::tests::take_lines();
    fixture.open_game();
    let warnings: Vec<String> =
        log::tests::take_lines().into_iter().filter(|line| line.starts_with("warn")).collect();
    assert_eq!(
        warnings,
        [
            "warn Could not turn on HDR on a display",
            "warn Could not change the default audio device",
            "warn Could not send the hotkey Ctrl+F1",
        ]
    );
}

#[test]
fn leaving_the_app_restores_the_desktop() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    fixture.open_game();
    fixture.worker.handle(Command::Exit);
    assert_eq!(fixture.system.computer(), before);
    assert_eq!(fixture.take_events(), [Event::ModeChanged(true), Event::ModeChanged(false), Event::Stopped]);
    assert!(fixture.worker.stopped);
    assert!(!fixture.has_journal());

    let mut fixture = Fixture::new(nothing());
    fixture.worker.handle(Command::Exit);
    assert_eq!(fixture.take_events(), [Event::Stopped]);
}

#[test]
fn leaving_the_app_tries_once_more() {
    let mut fixture = Fixture::new(Settings { night_light_off: true, ..nothing() });
    fixture.open_game();
    fixture.system.state().broken = vec!["night light"];
    fixture.close_game();
    fixture.system.state().broken.clear();
    fixture.worker.handle(Command::Exit);
    assert!(fixture.system.computer().night_light);
}

#[test]
fn an_update_continues_the_session() {
    for by_hand in [false, true] {
        let mut fixture = full_fixture();
        let before = fixture.system.computer();
        if by_hand {
            fixture.system.state().windows.clear();
            fixture.worker.handle(Command::Toggle);
        } else {
            fixture.open_game();
        }
        fixture.system.take_calls();
        fixture.worker.handle(Command::HandOver);
        assert!(fixture.worker.stopped);
        assert_eq!(fixture.take_events().last(), Some(&Event::Stopped));

        let mut updated = fixture.restarted();
        assert_eq!(updated.take_events(), [Event::ModeChanged(true)]);
        assert!(updated.system.take_calls().is_empty());
        if by_hand {
            assert!(!updated.worker.session.handed_over);
            updated.worker.handle(Command::Toggle);
        } else {
            updated.close_game();
        }
        assert_eq!(updated.system.computer(), before);
    }
}

#[test]
fn an_update_remembers_the_game_the_user_left() {
    let mut fixture = Fixture::new(nothing());
    fixture.open_game();
    fixture.worker.handle(Command::ReturnToDesktop);
    fixture.worker.handle(Command::HandOver);
    let mut updated = fixture.restarted();
    assert!(!updated.has_journal());
    updated.open_game();
    assert!(updated.take_events().is_empty());
}

#[test]
fn an_update_on_the_desktop_leaves_no_journal() {
    let mut fixture = Fixture::new(nothing());
    fixture.worker.handle(Command::HandOver);
    assert!(!fixture.has_journal());
}

#[test]
fn stays_in_game_mode_when_the_game_survived_a_crash() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    fixture.open_game();
    let mut fixture = fixture.restarted();
    assert_eq!(fixture.modes(), [true]);
    assert!(fixture.system.take_calls().is_empty());
    fixture.close_game();
    assert_eq!(fixture.system.computer(), before);
}

#[test]
fn a_trial_that_crashed_ends_on_the_desktop() {
    let mut fixture = full_fixture();
    let before = fixture.system.computer();
    fixture.system.state().windows.clear();
    fixture.worker.handle(Command::Toggle);
    let fixture = fixture.restarted();
    assert_eq!(fixture.modes(), [false]);
    assert_eq!(fixture.system.computer(), before);
}

#[test]
fn restores_what_a_damaged_journal_still_says() {
    let fixture = Fixture::new(nothing());
    fixture.system.state().computer.night_light = false;
    std::fs::write(&fixture.worker.journal, "phase = playing\nnight_light = true\ndisplays = 5\naudio = con").unwrap();
    fixture.system.state().windows.clear();
    let restarted = fixture.restarted();
    assert_eq!(restarted.system.take_calls(), ["night light true"]);
    assert!(!restarted.has_journal());
}

#[test]
fn runs_on_its_own_thread() {
    let system = FakeSystem::new();
    let folder = TestFolder::new();
    let (reports, events) = mpsc::channel();
    let engine = Engine::start(system.clone(), folder.path(), nothing, move |event| {
        let _ = reports.send((event, in_game_mode()));
    });
    let next = || events.recv_timeout(Duration::from_secs(10)).unwrap();

    engine.send(Command::WindowActivated(GAME, GAME_TITLE.into()));
    assert_eq!(next(), (Event::ModeChanged(true), true));
    system.state().windows.clear();
    assert_eq!(next(), (Event::ModeChanged(false), false));
    engine.send(Command::Exit);
    assert_eq!(next(), (Event::Stopped, false));
    assert!(events.recv_timeout(Duration::from_secs(10)).is_err(), "the thread is gone");
}
