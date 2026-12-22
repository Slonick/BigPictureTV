use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::files;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameWindow {
    SteamBigPicture,
    Playnite,
    Custom,
}

impl GameWindow {
    pub fn as_str(self) -> &'static str {
        match self {
            GameWindow::SteamBigPicture => "steam",
            GameWindow::Playnite => "playnite",
            GameWindow::Custom => "custom",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "playnite" => GameWindow::Playnite,
            "custom" => GameWindow::Custom,
            _ => GameWindow::SteamBigPicture,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            GameWindow::SteamBigPicture => 0,
            GameWindow::Playnite => 1,
            GameWindow::Custom => 2,
        }
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            1 => GameWindow::Playnite,
            2 => GameWindow::Custom,
            _ => GameWindow::SteamBigPicture,
        }
    }
}

/// A display that stays on in game mode. A zero width, height or refresh rate
/// means "keep what Windows uses".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameDisplay {
    pub device_path: String,
    pub width: u32,
    pub height: u32,
    pub refresh_rate: u32,
}

impl GameDisplay {
    pub fn has_mode(&self) -> bool {
        self.width > 0 && self.height > 0 && self.refresh_rate > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Code from [`crate::l10n::LANGUAGES`]. Empty means the language of Windows.
    pub language: String,

    pub game_window: GameWindow,
    pub custom_window_title: String,
    pub skip_intro: bool,
    pub stay_on_desktop_while_streaming: bool,

    pub switch_audio: bool,
    /// Empty means "Automatic": the device that appears together with the TV.
    pub game_audio_device: String,
    pub desktop_audio_device: String,

    pub switch_displays: bool,
    /// The first entry becomes the main display in game mode.
    pub game_displays: Vec<GameDisplay>,

    pub hdr: bool,
    pub night_light_off: bool,
    pub performance_power_plan: bool,
    pub pause_media: bool,
    pub close_discord: bool,

    pub game_hotkeys: Vec<String>,
    pub desktop_hotkeys: Vec<String>,
    /// Works everywhere in Windows. Empty means none.
    pub return_shortcut: String,

    pub mqtt_enabled: bool,
    pub mqtt_host: String,
    /// `None` means the usual port, which depends on `mqtt_tls`.
    pub mqtt_port: Option<u16>,
    pub mqtt_tls: bool,
    pub mqtt_username: String,
    pub mqtt_password: String,
    pub mqtt_entity_name: String,
    pub mqtt_base_topic: String,
    pub mqtt_discovery_prefix: String,
    pub mqtt_commands: bool,
}

pub const DEFAULT_ENTITY_NAME: &str = "Big Picture Mode";
pub const DEFAULT_BASE_TOPIC: &str = "bigpicturetv";
pub const DEFAULT_DISCOVERY_PREFIX: &str = "homeassistant";

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: String::new(),
            game_window: GameWindow::SteamBigPicture,
            custom_window_title: String::new(),
            skip_intro: false,
            stay_on_desktop_while_streaming: false,
            switch_audio: true,
            game_audio_device: String::new(),
            desktop_audio_device: String::new(),
            switch_displays: true,
            game_displays: Vec::new(),
            hdr: false,
            night_light_off: false,
            performance_power_plan: false,
            pause_media: false,
            close_discord: false,
            game_hotkeys: Vec::new(),
            desktop_hotkeys: Vec::new(),
            return_shortcut: String::new(),
            mqtt_enabled: false,
            mqtt_host: String::new(),
            mqtt_port: None,
            mqtt_tls: false,
            mqtt_username: String::new(),
            mqtt_password: String::new(),
            mqtt_entity_name: DEFAULT_ENTITY_NAME.into(),
            mqtt_base_topic: DEFAULT_BASE_TOPIC.into(),
            mqtt_discovery_prefix: DEFAULT_DISCOVERY_PREFIX.into(),
            mqtt_commands: false,
        }
    }
}

impl Settings {
    pub fn custom_title(&self) -> Option<&str> {
        match self.game_window {
            GameWindow::SteamBigPicture => None,
            GameWindow::Playnite => Some("Playnite"),
            GameWindow::Custom => Some(self.custom_window_title.as_str()),
        }
    }

    pub fn mqtt_port(&self) -> u16 {
        self.mqtt_port.unwrap_or(if self.mqtt_tls { 8883 } else { 1883 })
    }

    /// `password` is the already protected form of the MQTT password.
    pub fn to_text(&self, password: &str) -> String {
        let mut out = String::new();
        let mut put = |key: &str, value: &dyn std::fmt::Display| {
            let _ = writeln!(out, "{key} = {value}");
        };
        put("language", &self.language);
        put("game_window", &self.game_window.as_str());
        put("custom_window_title", &self.custom_window_title);
        put("skip_intro", &self.skip_intro);
        put("stay_on_desktop_while_streaming", &self.stay_on_desktop_while_streaming);
        put("switch_audio", &self.switch_audio);
        put("game_audio_device", &self.game_audio_device);
        put("desktop_audio_device", &self.desktop_audio_device);
        put("switch_displays", &self.switch_displays);
        for display in &self.game_displays {
            put(
                "game_display",
                &format_args!(
                    "{}|{}|{}|{}",
                    display.device_path, display.width, display.height, display.refresh_rate
                ),
            );
        }
        put("hdr", &self.hdr);
        put("night_light_off", &self.night_light_off);
        put("performance_power_plan", &self.performance_power_plan);
        put("pause_media", &self.pause_media);
        put("close_discord", &self.close_discord);
        for hotkey in &self.game_hotkeys {
            put("game_hotkey", hotkey);
        }
        for hotkey in &self.desktop_hotkeys {
            put("desktop_hotkey", hotkey);
        }
        put("return_shortcut", &self.return_shortcut);
        put("mqtt_enabled", &self.mqtt_enabled);
        put("mqtt_host", &self.mqtt_host);
        if let Some(port) = self.mqtt_port {
            put("mqtt_port", &port);
        }
        put("mqtt_tls", &self.mqtt_tls);
        put("mqtt_username", &self.mqtt_username);
        put("mqtt_password", &password);
        put("mqtt_entity_name", &self.mqtt_entity_name);
        put("mqtt_base_topic", &self.mqtt_base_topic);
        put("mqtt_discovery_prefix", &self.mqtt_discovery_prefix);
        put("mqtt_commands", &self.mqtt_commands);
        out
    }

    pub fn from_text(text: &str) -> (Self, String) {
        let mut s = Settings::default();
        let mut password = String::new();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            let flag = value == "true";
            match key {
                "language" => s.language = value.into(),
                "game_window" => s.game_window = GameWindow::parse(value),
                "custom_window_title" => s.custom_window_title = value.into(),
                "skip_intro" => s.skip_intro = flag,
                "stay_on_desktop_while_streaming" => s.stay_on_desktop_while_streaming = flag,
                "switch_audio" => s.switch_audio = flag,
                "game_audio_device" => s.game_audio_device = value.into(),
                "desktop_audio_device" => s.desktop_audio_device = value.into(),
                "switch_displays" => s.switch_displays = flag,
                "game_display" => {
                    let mut parts = value.split('|');
                    let device_path = parts.next().unwrap_or_default().to_string();
                    let mut number = || parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
                    if !device_path.is_empty() {
                        s.game_displays.push(GameDisplay {
                            device_path,
                            width: number(),
                            height: number(),
                            refresh_rate: number(),
                        });
                    }
                }
                "hdr" => s.hdr = flag,
                "night_light_off" => s.night_light_off = flag,
                "performance_power_plan" => s.performance_power_plan = flag,
                "pause_media" => s.pause_media = flag,
                "close_discord" => s.close_discord = flag,
                "game_hotkey" if !value.is_empty() => s.game_hotkeys.push(value.into()),
                "desktop_hotkey" if !value.is_empty() => s.desktop_hotkeys.push(value.into()),
                "return_shortcut" => s.return_shortcut = value.into(),
                "mqtt_enabled" => s.mqtt_enabled = flag,
                "mqtt_host" => s.mqtt_host = value.into(),
                "mqtt_port" => s.mqtt_port = value.parse().ok(),
                "mqtt_tls" => s.mqtt_tls = flag,
                "mqtt_username" => s.mqtt_username = value.into(),
                "mqtt_password" => password = value.into(),
                "mqtt_entity_name" => s.mqtt_entity_name = value.into(),
                "mqtt_base_topic" => s.mqtt_base_topic = value.into(),
                "mqtt_discovery_prefix" => s.mqtt_discovery_prefix = value.into(),
                "mqtt_commands" => s.mqtt_commands = flag,
                _ => {}
            }
        }
        (s, password)
    }
}

/// The app is portable: everything it writes stays next to the program file.
pub fn program_folder() -> PathBuf {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from)).unwrap_or_default()
}

/// The settings in memory and in the file.
pub struct Store {
    file: PathBuf,
    current: Mutex<Settings>,
    /// Held from a change until it is written, so that an older state never
    /// overwrites a newer one.
    writing: Mutex<()>,
    password_kept: AtomicBool,
    encrypt: fn(&[u8]) -> Option<Vec<u8>>,
}

impl Store {
    pub fn open(file: PathBuf, encrypt: fn(&[u8]) -> Option<Vec<u8>>, decrypt: fn(&[u8]) -> Option<Vec<u8>>) -> Self {
        let mut settings = Settings::default();
        if let Ok(text) = std::fs::read_to_string(&file) {
            let password;
            (settings, password) = Settings::from_text(&text);
            settings.mqtt_password = unprotect(&password, decrypt).unwrap_or_default();
        }
        Store {
            file,
            current: Mutex::new(settings),
            writing: Mutex::new(()),
            password_kept: AtomicBool::new(true),
            encrypt,
        }
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap().clone()
    }

    /// Returns the settings before and after, or `None` when nothing changed.
    pub fn change(&self, change: impl FnOnce(&mut Settings)) -> Option<(Settings, Settings)> {
        let _writing = self.writing.lock().unwrap();
        let (before, after) = {
            let mut settings = self.current.lock().unwrap();
            let before = settings.clone();
            change(&mut settings);
            (before, settings.clone())
        };
        if before == after {
            return None;
        }
        self.save(&after);
        Some((before, after))
    }

    /// False when the MQTT password is only known until the app closes.
    pub fn password_kept(&self) -> bool {
        self.password_kept.load(Ordering::Relaxed)
    }

    fn save(&self, settings: &Settings) {
        let password = protect(&settings.mqtt_password, self.encrypt);
        if password.is_none() {
            crate::log::error("Windows could not encrypt the MQTT password, so it is not saved");
        }
        self.password_kept.store(password.is_some(), Ordering::Relaxed);
        if let Err(error) = files::write(&self.file, settings.to_text(&password.unwrap_or_default()).as_bytes()) {
            crate::log::error(&format!("Could not save settings: {error}"));
        }
    }
}

const PROTECTED: &str = "dpapi:";

fn protect(password: &str, encrypt: fn(&[u8]) -> Option<Vec<u8>>) -> Option<String> {
    if password.is_empty() {
        return Some(String::new());
    }
    Some(format!("{PROTECTED}{}", files::to_hex(&encrypt(password.as_bytes())?)))
}

fn unprotect(stored: &str, decrypt: fn(&[u8]) -> Option<Vec<u8>>) -> Option<String> {
    let bytes = decrypt(&files::from_hex(stored.strip_prefix(PROTECTED)?)?)?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    #[test]
    fn round_trip() {
        let settings = Settings {
            game_window: GameWindow::Custom,
            custom_window_title: "My launcher = fun".into(),
            switch_audio: false,
            game_displays: vec![
                GameDisplay {
                    device_path: r"\\?\DISPLAY#GSM5B09#5&2f8a&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}".into(),
                    width: 3840,
                    height: 2160,
                    refresh_rate: 120,
                },
                GameDisplay { device_path: "second".into(), width: 0, height: 0, refresh_rate: 0 },
            ],
            game_hotkeys: vec!["Ctrl+Alt+F9".into(), "Win+Shift+G".into()],
            desktop_hotkeys: vec!["Ctrl+Alt+F10".into()],
            mqtt_enabled: true,
            mqtt_host: "192.168.1.10".into(),
            mqtt_port: Some(8883),
            ..Settings::default()
        };

        let text = settings.to_text("dpapi:00ff");
        let (parsed, password) = Settings::from_text(&text);
        assert_eq!(parsed, settings);
        assert_eq!(password, "dpapi:00ff");
    }

    #[test]
    fn every_switch_and_text_is_saved() {
        let settings = Settings {
            language: "uk".into(),
            game_window: GameWindow::Playnite,
            custom_window_title: "title".into(),
            skip_intro: true,
            stay_on_desktop_while_streaming: true,
            switch_audio: false,
            game_audio_device: "game".into(),
            desktop_audio_device: "desktop".into(),
            switch_displays: false,
            game_displays: Vec::new(),
            hdr: true,
            night_light_off: true,
            performance_power_plan: true,
            pause_media: true,
            close_discord: true,
            game_hotkeys: Vec::new(),
            desktop_hotkeys: Vec::new(),
            return_shortcut: "Ctrl+Alt+F12".into(),
            mqtt_enabled: true,
            mqtt_host: "host".into(),
            mqtt_port: Some(1),
            mqtt_tls: true,
            mqtt_username: "user".into(),
            mqtt_password: "secret".into(),
            mqtt_entity_name: "entity".into(),
            mqtt_base_topic: "base".into(),
            mqtt_discovery_prefix: "prefix".into(),
            mqtt_commands: true,
        };
        assert!(program_folder().is_absolute());
        let folder = TestFolder::new();
        let store = open(&folder);
        assert_eq!(store.get(), Settings::default());
        let (before, after) = store.change(|current| *current = settings.clone()).unwrap();
        assert_eq!((before, &after), (Settings::default(), &settings));
        assert_eq!(store.change(|_| {}), None);
        assert!(store.password_kept());
        assert_eq!(open(&folder).get(), settings);
        assert!(!text(&folder).contains("secret"));
    }

    fn reversed(bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.iter().rev().copied().collect())
    }

    fn open(folder: &TestFolder) -> Store {
        Store::open(folder.path().join("settings.ini"), reversed, reversed)
    }

    fn text(folder: &TestFolder) -> String {
        std::fs::read_to_string(folder.path().join("settings.ini")).unwrap()
    }

    #[test]
    fn a_password_that_cannot_be_encrypted_is_not_written() {
        let folder = TestFolder::new();
        let store = Store::open(folder.path().join("settings.ini"), |_| None, reversed);
        store.change(|settings| settings.mqtt_password = "secret".into());
        assert_eq!(store.get().mqtt_password, "secret");
        assert!(!store.password_kept());
        assert!(text(&folder).contains("mqtt_password = \n"));
        store.change(|settings| settings.mqtt_password.clear());
        assert!(store.password_kept());
    }

    #[test]
    fn changes_from_two_threads_are_both_saved() {
        let folder = TestFolder::new();
        let store = open(&folder);
        std::thread::scope(|scope| {
            scope.spawn(|| (1..=50).for_each(|port| drop(store.change(|settings| settings.mqtt_port = Some(port)))));
            scope.spawn(|| (1..=50).for_each(|n| drop(store.change(|settings| settings.mqtt_host = n.to_string()))));
        });
        let saved = open(&folder).get();
        assert_eq!((saved.mqtt_port, saved.mqtt_host.as_str()), (Some(50), "50"));
        assert_eq!(saved, store.get());
    }

    #[test]
    fn the_usual_port_follows_the_encryption() {
        let mut settings = Settings::default();
        assert_eq!(settings.mqtt_port(), 1883);
        settings.mqtt_tls = true;
        assert_eq!(settings.mqtt_port(), 8883);
        settings.mqtt_tls = false;
        settings.mqtt_port = Some(8883);
        assert_eq!(settings.mqtt_port(), 8883);
    }

    #[test]
    fn game_window_choices() {
        for (index, window) in [GameWindow::SteamBigPicture, GameWindow::Playnite, GameWindow::Custom].into_iter().enumerate() {
            assert_eq!(window.index(), index as i32);
            assert_eq!(GameWindow::from_index(index as i32), window);
            assert_eq!(GameWindow::parse(window.as_str()), window);
        }
        let with = |game_window| Settings { game_window, custom_window_title: "Mine".into(), ..Settings::default() };
        assert_eq!(with(GameWindow::SteamBigPicture).custom_title(), None);
        assert_eq!(with(GameWindow::Playnite).custom_title(), Some("Playnite"));
        assert_eq!(with(GameWindow::Custom).custom_title(), Some("Mine"));
    }

    #[test]
    fn a_mode_needs_all_three_numbers() {
        let has_mode = |width, height, refresh_rate| {
            GameDisplay { device_path: String::new(), width, height, refresh_rate }.has_mode()
        };
        assert!(has_mode(1920, 1080, 60));
        assert!(!has_mode(0, 1080, 60));
        assert!(!has_mode(1920, 0, 60));
        assert!(!has_mode(1920, 1080, 0));
    }

    #[test]
    fn unknown_and_broken_lines_are_ignored() {
        let (settings, _) = Settings::from_text("nonsense\nmqtt_port = abc\nfuture_key = 1\nhdr = true\n");
        assert_eq!(settings.mqtt_port, None);
        assert!(settings.hdr);
        let (settings, _) = Settings::from_text("game_hotkey =\ndesktop_hotkey =\ngame_display = |1|2|3\n");
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn passwords_need_the_right_form() {
        assert_eq!(unprotect("dpapi:6261", reversed).as_deref(), Some("ab"));
        assert_eq!(unprotect("6261", reversed), None);
        assert_eq!(unprotect("dpapi:zz", reversed), None);
        assert_eq!(unprotect("dpapi:6261", |_| None), None);
    }
}
