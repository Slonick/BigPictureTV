pub mod vk {
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const RETURN: u16 = 0x0D;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12;
    pub const PAUSE: u16 = 0x13;
    pub const CAPITAL: u16 = 0x14;
    pub const ESCAPE: u16 = 0x1B;
    pub const SPACE: u16 = 0x20;
    pub const PRIOR: u16 = 0x21;
    pub const NEXT: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const SNAPSHOT: u16 = 0x2C;
    pub const INSERT: u16 = 0x2D;
    pub const DELETE: u16 = 0x2E;
    pub const LWIN: u16 = 0x5B;
    pub const RWIN: u16 = 0x5C;
    pub const APPS: u16 = 0x5D;
    pub const NUMPAD0: u16 = 0x60;
    pub const DIVIDE: u16 = 0x6F;
    pub const F1: u16 = 0x70;
    pub const F24: u16 = 0x87;
    pub const NUMLOCK: u16 = 0x90;
    pub const SCROLL: u16 = 0x91;
    pub const RMENU: u16 = 0xA5;
    pub const RCONTROL: u16 = 0xA3;
}

const NAMED_KEYS: &[(&str, u16)] = &[
    ("Esc", vk::ESCAPE),
    ("Tab", vk::TAB),
    ("Space", vk::SPACE),
    ("Enter", vk::RETURN),
    ("Backspace", vk::BACK),
    ("Delete", vk::DELETE),
    ("Insert", vk::INSERT),
    ("Home", vk::HOME),
    ("End", vk::END),
    ("PageUp", vk::PRIOR),
    ("PageDown", vk::NEXT),
    ("Up", vk::UP),
    ("Down", vk::DOWN),
    ("Left", vk::LEFT),
    ("Right", vk::RIGHT),
    ("PrintScreen", vk::SNAPSHOT),
    ("ScrollLock", vk::SCROLL),
    ("Pause", vk::PAUSE),
    ("NumLock", vk::NUMLOCK),
    ("CapsLock", vk::CAPITAL),
    (";", 0xBA),
    ("=", 0xBB),
    (",", 0xBC),
    ("-", 0xBD),
    (".", 0xBE),
    ("/", 0xBF),
    ("`", 0xC0),
    ("[", 0xDB),
    ("\\", 0xDC),
    ("]", 0xDD),
    ("'", 0xDE),
];

const ALIASES: &[(&str, &str)] = &[
    ("escape", "Esc"),
    ("return", "Enter"),
    ("del", "Delete"),
    ("ins", "Insert"),
    ("pgup", "PageUp"),
    ("pgdn", "PageDown"),
    ("prtsc", "PrintScreen"),
];

pub fn key_name(code: u16) -> Option<String> {
    match code {
        0x30..=0x39 | 0x41..=0x5A => Some(char::from(code as u8).to_string()),
        vk::F1..=vk::F24 => Some(format!("F{}", code - vk::F1 + 1)),
        vk::NUMPAD0..=0x69 => Some(format!("Num{}", code - vk::NUMPAD0)),
        _ => NAMED_KEYS.iter().find(|(_, c)| *c == code).map(|(name, _)| name.to_string()),
    }
}

fn key_code(name: &str) -> Option<u16> {
    let lower = name.to_lowercase();
    let lower = ALIASES.iter().find(|(alias, _)| *alias == lower).map(|(_, n)| n.to_lowercase()).unwrap_or(lower);
    if let Some((_, code)) = NAMED_KEYS.iter().find(|(n, _)| n.to_lowercase() == lower) {
        return Some(*code);
    }
    if let Some(number) = lower.strip_prefix("num").and_then(|n| n.parse::<u16>().ok()) {
        return (number <= 9).then_some(vk::NUMPAD0 + number);
    }
    if let Some(number) = lower.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&number).then(|| vk::F1 + number - 1);
    }
    let mut chars = lower.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase() as u16),
        _ => None,
    }
}

fn modifier_code(name: &str) -> Option<u16> {
    match name.to_lowercase().as_str() {
        "ctrl" | "control" => Some(vk::CONTROL),
        "alt" => Some(vk::MENU),
        "shift" => Some(vk::SHIFT),
        "win" | "meta" | "super" => Some(vk::LWIN),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: Vec<u16>,
    pub key: u16,
}

impl Hotkey {
    /// Whether nothing is lost when Windows keeps the combination for one app.
    /// Plain keys and Shift are needed for typing.
    pub fn can_be_global(&self) -> bool {
        self.modifiers.iter().any(|modifier| *modifier != vk::SHIFT) || (vk::F1..=vk::F24).contains(&self.key)
    }

    pub fn parse(text: &str) -> Option<Self> {
        // "Ctrl++" style combinations do not exist here: "+" is typed as "=".
        let mut tokens: Vec<&str> = text.split('+').map(str::trim).filter(|t| !t.is_empty()).collect();
        let key = key_code(tokens.pop()?)?;
        let modifiers = tokens.into_iter().filter_map(modifier_code).collect();
        Some(Self { modifiers, key })
    }
}

pub fn format(ctrl: bool, alt: bool, shift: bool, win: bool, key: u16) -> Option<String> {
    let key = key_name(key)?;
    let mut parts = Vec::new();
    for (pressed, name) in [(ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift"), (win, "Win")] {
        if pressed {
            parts.push(name.to_string());
        }
    }
    parts.push(key);
    Some(parts.join("+"))
}

/// Puts a key and the state of Ctrl, Alt, Shift and Win into the number that a
/// window message can carry.
pub fn pack(key: u16, held: [bool; 4]) -> usize {
    held.iter().rev().fold(0, |bits, held| bits * 2 + usize::from(*held)) << 16 | usize::from(key)
}

/// The packed key and, unless the app cannot send it, the combination.
pub fn unpack(value: usize) -> (u16, Option<String>) {
    let key = value as u16;
    let [ctrl, alt, shift, win] = [16, 17, 18, 19].map(|bit| value & (1 << bit) != 0);
    (key, format(ctrl, alt, shift, win, key))
}

pub fn parts(text: &str) -> Vec<String> {
    text.split('+').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

pub fn is_extended(code: u16) -> bool {
    matches!(
        code,
        vk::RCONTROL | vk::RMENU | vk::UP | vk::DOWN | vk::LEFT | vk::RIGHT | vk::INSERT
            | vk::DELETE | vk::HOME | vk::END | vk::PRIOR | vk::NEXT | vk::NUMLOCK
            | vk::SNAPSHOT | vk::LWIN | vk::RWIN | vk::APPS | vk::DIVIDE
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combinations() {
        assert_eq!(
            Hotkey::parse("Ctrl+Alt+F9"),
            Some(Hotkey { modifiers: vec![vk::CONTROL, vk::MENU], key: vk::F1 + 8 })
        );
        assert_eq!(Hotkey::parse("win + shift + g"), Some(Hotkey { modifiers: vec![vk::LWIN, vk::SHIFT], key: 0x47 }));
        assert_eq!(Hotkey::parse("F24").unwrap().key, vk::F24);
        assert_eq!(Hotkey::parse("escape").unwrap().key, vk::ESCAPE);
        assert_eq!(Hotkey::parse("Ctrl+PgDn").unwrap().key, vk::NEXT);
        assert_eq!(Hotkey::parse("Num5").unwrap().key, vk::NUMPAD0 + 5);
        assert_eq!(Hotkey::parse("Alt+7").unwrap().key, 0x37);
        assert_eq!(Hotkey::parse("Ctrl+/").unwrap().key, 0xBF);
    }

    #[test]
    fn rejects_what_it_cannot_send() {
        assert_eq!(Hotkey::parse(""), None);
        assert_eq!(Hotkey::parse("Ctrl+"), None);
        assert_eq!(Hotkey::parse("Ctrl+F25"), None);
        assert_eq!(Hotkey::parse("Ctrl+Banana"), None);
        assert_eq!(Hotkey::parse("Num12"), None);
        assert_eq!(Hotkey::parse("Ctrl+é"), None);
    }

    #[test]
    fn formats_and_round_trips() {
        assert_eq!(format(true, true, false, false, vk::F1 + 8).as_deref(), Some("Ctrl+Alt+F9"));
        assert_eq!(format(false, false, true, true, 0x47).as_deref(), Some("Shift+Win+G"));
        assert_eq!(format(true, false, false, false, vk::CONTROL), None);
        assert_eq!(format(false, false, false, false, 0xA0), None);
        for code in 0u16..256 {
            if let Some(text) = format(true, false, true, false, code) {
                let parsed = Hotkey::parse(&text).unwrap_or_else(|| panic!("cannot parse {text}"));
                assert_eq!(parsed.key, code, "{text}");
                assert_eq!(parsed.modifiers, vec![vk::CONTROL, vk::SHIFT]);
            }
        }
        assert_eq!(parts("Ctrl+Alt+F9"), ["Ctrl", "Alt", "F9"]);
        assert_eq!(key_name(vk::NUMPAD0 + 7).as_deref(), Some("Num7"));
    }

    #[test]
    fn keys_survive_a_window_message() {
        let through = |held| unpack(pack(vk::F24, held));
        assert_eq!(through([false; 4]), (vk::F24, Some("F24".into())));
        assert_eq!(through([true, false, false, false]).1.as_deref(), Some("Ctrl+F24"));
        assert_eq!(through([false, true, false, false]).1.as_deref(), Some("Alt+F24"));
        assert_eq!(through([false, false, true, true]).1.as_deref(), Some("Shift+Win+F24"));
        assert_eq!(unpack(pack(vk::CONTROL, [true; 4])), (vk::CONTROL, None));
    }

    #[test]
    fn global_shortcuts_do_not_block_typing() {
        let can_be_global = |text| Hotkey::parse(text).unwrap().can_be_global();
        assert!(can_be_global("Ctrl+Alt+D"));
        assert!(can_be_global("F8"));
        assert!(can_be_global("Shift+F24"));
        assert!(!can_be_global("D"));
        assert!(!can_be_global("Shift+D"));
    }

    #[test]
    fn marks_extended_keys() {
        assert!(is_extended(vk::LEFT));
        assert!(is_extended(vk::DIVIDE));
        assert!(!is_extended(vk::F1));
        assert!(!is_extended(vk::NUMPAD0));
    }
}
