//! The journal of a gaming session: what was changed and how it was before. It
//! is written before each change, so that a crash or a power cut at any moment
//! leaves enough to bring the desktop back.

use std::path::Path;

use crate::files::{self, from_hex, to_hex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    Entering,
    Playing,
    #[default]
    Leaving,
}

/// What Windows uses a playback device for. Each role has its own default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioRole {
    Console,
    Multimedia,
    Communications,
}

impl AudioRole {
    pub const ALL: [AudioRole; 3] = [AudioRole::Console, AudioRole::Multimedia, AudioRole::Communications];

    fn name(self) -> &'static str {
        match self {
            AudioRole::Console => "console",
            AudioRole::Multimedia => "multimedia",
            AudioRole::Communications => "communications",
        }
    }
}

/// A part of the desktop that still has to be restored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Discord,
    NightLight,
    PowerPlan,
    Hdr,
    Displays,
    Audio,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub phase: Phase,
    /// Started without a game window.
    pub by_hand: bool,
    /// An update is taking place and the new version continues the session.
    pub handed_over: bool,
    /// A game window that the user left open, only for a handed over session.
    pub dismissed: Option<isize>,
    pub discord: bool,
    pub night_light: bool,
    pub power_plan: Option<u128>,
    /// Device paths of the displays on which HDR was off.
    pub hdr: Vec<String>,
    pub displays: Option<Vec<u8>>,
    /// The device each role goes back to.
    pub audio: Vec<(AudioRole, String)>,
}

impl Session {
    /// What is left to restore, in the order in which it is done.
    pub fn pending(&self) -> Vec<Item> {
        [
            (Item::Discord, self.discord),
            (Item::NightLight, self.night_light),
            (Item::PowerPlan, self.power_plan.is_some()),
            // Has to come before the displays: HDR can only be changed on a
            // display that is still on.
            (Item::Hdr, !self.hdr.is_empty()),
            (Item::Displays, self.displays.is_some()),
            (Item::Audio, !self.audio.is_empty()),
        ]
        .into_iter()
        .filter_map(|(item, pending)| pending.then_some(item))
        .collect()
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        files::write(file, self.to_text().as_bytes())
    }

    pub fn load(file: &Path) -> Option<Session> {
        std::fs::read(file).ok().map(|bytes| Session::from_text(&String::from_utf8_lossy(&bytes)))
    }

    fn to_text(&self) -> String {
        let phase = match self.phase {
            Phase::Entering => "entering",
            Phase::Playing => "playing",
            Phase::Leaving => "leaving",
        };
        let mut lines = vec![
            format!("phase = {phase}"),
            format!("by_hand = {}", self.by_hand),
            format!("handed_over = {}", self.handed_over),
            format!("discord = {}", self.discord),
            format!("night_light = {}", self.night_light),
        ];
        lines.extend(self.dismissed.map(|window| format!("dismissed = {window}")));
        lines.extend(self.power_plan.map(|plan| format!("power_plan = {plan:032x}")));
        lines.extend(self.hdr.iter().map(|display| format!("hdr = {display}")));
        lines.extend(self.displays.iter().map(|layout| format!("displays = {}", to_hex(layout))));
        lines.extend(self.audio.iter().map(|(role, device)| format!("audio = {}|{device}", role.name())));
        lines.join("\n") + "\n"
    }

    /// Lines that make no sense are skipped, so that a damaged file still
    /// restores what can be read.
    fn from_text(text: &str) -> Session {
        let mut session = Session::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "phase" => {
                    session.phase = match value {
                        "entering" => Phase::Entering,
                        "playing" => Phase::Playing,
                        _ => Phase::Leaving,
                    }
                }
                "by_hand" => session.by_hand = value == "true",
                "handed_over" => session.handed_over = value == "true",
                "dismissed" => session.dismissed = value.parse().ok(),
                "discord" => session.discord = value == "true",
                "night_light" => session.night_light = value == "true",
                "power_plan" => session.power_plan = u128::from_str_radix(value, 16).ok(),
                "hdr" if !value.is_empty() => session.hdr.push(value.into()),
                "displays" => session.displays = from_hex(value),
                "audio" => {
                    let Some((name, device)) = value.split_once('|') else { continue };
                    if let Some(role) = AudioRole::ALL.into_iter().find(|role| role.name() == name) {
                        session.audio.push((role, device.into()));
                    }
                }
                _ => {}
            }
        }
        session
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    fn full() -> Session {
        Session {
            phase: Phase::Playing,
            by_hand: true,
            handed_over: true,
            dismissed: Some(-7),
            discord: true,
            night_light: true,
            power_plan: Some(0xBA1A),
            hdr: vec![r"\\?\DISPLAY#GSM5B09#5&2f8a&0&UID4352#{guid}".into(), "TV".into()],
            displays: Some(vec![0, 1, 255]),
            audio: vec![(AudioRole::Console, "{0.0.0}.{a}".into()), (AudioRole::Communications, "headset".into())],
        }
    }

    #[test]
    fn survives_a_restart() {
        let folder = TestFolder::new();
        let file = folder.path().join("restore.ini");
        assert_eq!(Session::load(&file), None);
        for session in [full(), Session { phase: Phase::Entering, ..Session::default() }, Session::default()] {
            session.save(&file).unwrap();
            assert_eq!(Session::load(&file), Some(session));
        }
    }

    #[test]
    fn reads_what_is_left_of_a_damaged_file() {
        let text = "nonsense\nphase = dancing\npower_plan = xyz\nhdr =\ndisplays = 0\n\
                    audio = drums|speakers\naudio = console\ndiscord = true\naudio = multimedia|speakers\n\u{0}";
        let expected =
            Session { discord: true, audio: vec![(AudioRole::Multimedia, "speakers".into())], ..Session::default() };
        assert_eq!(Session::from_text(text), expected);
    }

    #[test]
    fn lists_what_is_pending() {
        assert_eq!(Session::default().pending(), []);
        assert_eq!(
            full().pending(),
            [Item::Discord, Item::NightLight, Item::PowerPlan, Item::Hdr, Item::Displays, Item::Audio]
        );
    }
}
