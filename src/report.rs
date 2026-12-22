//! The web page for a new issue, with the technical details filled in. The
//! user sees them there and decides whether to send them.

use std::fmt::Write as _;

use crate::displays::{self, Display};
use crate::settings::{GameWindow, Settings};
use crate::version;

/// The fields are the ones of `.github/ISSUE_TEMPLATE/bug.yml`.
const NEW_ISSUE: &str = "https://github.com/Slonick/BigPictureTV/issues/new?template=bug.yml";

/// Windows does not reliably open longer addresses.
const LONGEST_URL: usize = 2000;

/// Issues are public. What tells about the user's network, or names a device
/// uniquely, is therefore only described.
fn settings_text(settings: &Settings, known: &[Display]) -> String {
    let mut out = String::new();
    let mut put = |key: &str, value: &dyn std::fmt::Display| {
        let _ = writeln!(out, "{key}={value}");
    };
    let filled = |text: &str| {
        if text.is_empty() {
            "empty"
        } else {
            "filled in"
        }
    };
    let device = |id: &str| if id.is_empty() { "automatic" } else { "chosen" };

    put("language", &settings.language);
    put("game_window", &settings.game_window.as_str());
    if settings.game_window == GameWindow::Custom {
        put("custom_window_title", &settings.custom_window_title);
    }
    put("skip_intro", &settings.skip_intro);
    put(
        "stay_on_desktop_while_streaming",
        &settings.stay_on_desktop_while_streaming,
    );
    put("switch_audio", &settings.switch_audio);
    put("game_audio_device", &device(&settings.game_audio_device));
    put(
        "desktop_audio_device",
        &device(&settings.desktop_audio_device),
    );
    put("switch_displays", &settings.switch_displays);
    for display in known {
        let state = match (display.connected, display.active) {
            (_, true) => "active",
            (true, false) => "off",
            (false, false) => "not connected",
        };
        let use_in_game_mode = match displays::chosen(settings, &display.device_path) {
            Some(chosen) if chosen.has_mode() => {
                format!(
                    "used at {}x{}@{}",
                    chosen.width, chosen.height, chosen.refresh_rate
                )
            }
            Some(_) => "used".into(),
            None => "not used".into(),
        };
        put(
            "display",
            &format_args!(
                "{}, {}, {state}, {use_in_game_mode}",
                display.name, display.connection
            ),
        );
    }
    put("hdr", &settings.hdr);
    put("night_light_off", &settings.night_light_off);
    put("performance_power_plan", &settings.performance_power_plan);
    put("pause_media", &settings.pause_media);
    put("close_discord", &settings.close_discord);
    put("game_hotkeys", &settings.game_hotkeys.join(", "));
    put("desktop_hotkeys", &settings.desktop_hotkeys.join(", "));
    put("return_shortcut", &settings.return_shortcut);
    put("mqtt_enabled", &settings.mqtt_enabled);
    put("mqtt_host", &filled(&settings.mqtt_host));
    put("mqtt_port", &settings.mqtt_port());
    put("mqtt_tls", &settings.mqtt_tls);
    put("mqtt_sign_in", &filled(&settings.mqtt_username));
    put("mqtt_commands", &settings.mqtt_commands);
    out
}

fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~=,:@".contains(&byte) {
            out.push(char::from(byte));
        } else if byte == b' ' {
            out.push('+');
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

pub fn url(windows: &str, settings: &Settings, known: &[Display]) -> String {
    let mut url = format!(
        "{NEW_ISSUE}&version={}&windows={}&settings=",
        encoded(version::CURRENT),
        encoded(windows)
    );
    for line in settings_text(settings, known).lines() {
        let line = encoded(line) + "%0A";
        if url.len() + line.len() > LONGEST_URL {
            break;
        }
        url += &line;
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::GameDisplay;

    fn display(path: &str, connected: bool, active: bool) -> Display {
        let (device_path, name) = (format!("path of {path}"), path.to_string());
        Display {
            device_path,
            name,
            connection: "HDMI".into(),
            connected,
            active,
            ..Display::default()
        }
    }

    fn used(path: &str, width: u32) -> GameDisplay {
        GameDisplay {
            device_path: format!("path of {path}"),
            width,
            height: 2160,
            refresh_rate: 120,
        }
    }

    #[test]
    fn nothing_private_is_reported() {
        let secret = || "secret".to_string();
        let settings = Settings {
            mqtt_host: secret(),
            mqtt_username: secret(),
            mqtt_password: secret(),
            mqtt_entity_name: secret(),
            mqtt_base_topic: secret(),
            mqtt_discovery_prefix: secret(),
            game_audio_device: secret(),
            desktop_audio_device: secret(),
            custom_window_title: secret(),
            game_displays: vec![used("tv", 3840)],
            ..Settings::default()
        };
        let known = [display("tv", true, true)];
        let text = settings_text(&settings, &known);
        assert!(
            !text.contains("secret") && !text.contains("path of"),
            "{text}"
        );
        assert!(!url("", &settings, &known).contains("secret"));
        for line in [
            "mqtt_host=filled in",
            "mqtt_sign_in=filled in",
            "game_audio_device=chosen",
        ] {
            assert!(
                text.lines().any(|known| known == line),
                "{line} is missing in {text}"
            );
        }
    }

    #[test]
    fn says_what_matters() {
        let settings = Settings {
            game_window: GameWindow::Custom,
            custom_window_title: "Kodi".into(),
            game_displays: vec![used("tv", 3840), used("projector", 0)],
            ..Settings::default()
        };
        let known = [
            display("tv", false, false),
            display("projector", true, false),
            display("desk", true, true),
        ];
        let text = settings_text(&settings, &known);
        for line in [
            "custom_window_title=Kodi",
            "display=tv, HDMI, not connected, used at 3840x2160@120",
            "display=projector, HDMI, off, used",
            "display=desk, HDMI, active, not used",
            "game_audio_device=automatic",
            "mqtt_host=empty",
            "mqtt_port=1883",
        ] {
            assert!(
                text.lines().any(|known| known == line),
                "{line} is missing in {text}"
            );
        }
    }

    #[test]
    fn stays_short_enough_for_windows() {
        let typical: Vec<Display> = ["DELL U2723QE", "LG ULTRAGEAR", "LG TV SSCR2"]
            .map(|name| display(name, true, true))
            .into();
        assert!(url(
            "Windows 11 24H2 (build 26100.2314)",
            &Settings::default(),
            &typical
        )
        .ends_with("mqtt_commands=false%0A"));

        let many = vec![display("a display with a rather long name", true, true); 40];
        let urls = (0..100).map(|length| url(&"x".repeat(length), &Settings::default(), &many));
        assert_eq!(urls.map(|url| url.len()).max(), Some(LONGEST_URL));
        assert!(url("", &Settings::default(), &many).ends_with("not+used%0A"));
    }

    #[test]
    fn fills_in_the_form() {
        let url = url("Windows 11 & more", &Settings::default(), &[]);
        assert!(url.starts_with(&format!(
            "{NEW_ISSUE}&version={}&windows=Windows+11+%26+more&settings=language=",
            version::CURRENT
        )));
        assert!(url.contains("%0Aswitch_audio=true%0A") && url.ends_with("mqtt_commands=false%0A"));
        assert_eq!(encoded("a-Z_0.~/é #"), "a-Z_0.~%2F%C3%A9+%23");

        let form = include_str!("../.github/ISSUE_TEMPLATE/bug.yml");
        for field in ["version", "windows", "settings"] {
            assert!(
                form.contains(&format!("    id: {field}\n"))
                    || form.contains(&format!("    id: {field}\r\n"))
            );
        }
    }
}
