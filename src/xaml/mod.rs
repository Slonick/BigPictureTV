//! The look of the window. It lives in the `.xaml` files of this folder, which
//! become part of the program.

pub mod markup;

use crate::l10n::{self, tr, tr_in, LANGUAGES};
use crate::session::Item;
use crate::version;

/// Every file of this folder, by its name.
macro_rules! files {
    ($($name:literal),* $(,)?) => {
        pub const FILES: &[(&str, &str)] = &[$(($name, include_str!(concat!($name, ".xaml")))),*];
    };
}

files![
    "Styles",
    "MainWindow",
    "GeneralPage",
    "AudioPage",
    "DisplayPage",
    "ActionsPage",
    "HotkeysPage",
    "HomeAssistantPage",
    "AboutPage",
    "SettingsCard",
    "SettingsRow",
    "DisplayRow",
    "HotkeyRow",
    "ShortcutKeys",
    "Key",
];

/// Also the names of the icons and the tags in the menu.
pub const PAGES: [&str; 7] = ["General", "Audio", "Display", "Actions", "Hotkeys", "HomeAssistant", "About"];

fn file(name: &str) -> Option<&'static str> {
    FILES.iter().find(|(known, _)| *known == name).map(|(_, markup)| *markup)
}

fn prepared(name: &str, values: &[(&str, &str)]) -> String {
    markup::prepare(file(name).unwrap_or_default(), values, file)
}

pub fn styles() -> String {
    prepared("Styles", &[])
}

pub fn window() -> String {
    prepared("MainWindow", &[("Language", LANGUAGES[l10n::current()].code)])
}

pub fn display_row(name: &str) -> String {
    prepared("DisplayRow", &[("Name", name)])
}

pub fn hotkey_row() -> String {
    prepared("HotkeyRow", &[])
}

/// The combination on the right side of its card.
pub fn shortcut_keys() -> String {
    prepared("ShortcutKeys", &[])
}

pub fn key(name: &str) -> String {
    prepared("Key", &[("Name", name)])
}

/// What is still being restored, as a list in a sentence.
pub fn item_list(items: &[Item]) -> String {
    let names: Vec<&str> = items
        .iter()
        .map(|item| match item {
            Item::Discord => "Discord",
            Item::NightLight => tr_in("restoring", "Night Light"),
            Item::PowerPlan => tr_in("restoring", "power plan"),
            Item::Hdr => "HDR",
            Item::Displays => tr_in("restoring", "displays"),
            Item::Audio => tr_in("restoring", "audio output"),
        })
        .collect();
    let mut list = String::new();
    for (index, name) in names.iter().enumerate() {
        let joined = match index {
            0 => "{next}",
            // TRANSLATORS: Joins the last part of a list, such as "displays, HDR" and "audio output".
            _ if index + 1 == names.len() => tr("{items} and {next}"),
            // TRANSLATORS: Joins the parts of a list before the last one, such as "displays" and "HDR".
            _ => tr("{items}, {next}"),
        };
        list = joined.replace("{next}", name).replace("{items}", &list);
    }
    list
}

pub fn version_text() -> String {
    tr("Version {version}").replace("{version}", version::CURRENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(markup: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut open: Vec<&str> = Vec::new();
        // How many elements each open tag holds so far.
        let mut children: Vec<u32> = Vec::new();
        let mut rest = markup;
        while let Some(start) = rest.find('<') {
            let text = &rest[..start];
            assert!(!text.contains('>'), "stray '>' in {text:?}");
            let end = start + rest[start..].find('>').expect("unclosed tag");
            let tag = &rest[start + 1..end];
            rest = &rest[end + 1..];
            if let Some(name) = tag.strip_prefix('/') {
                assert_eq!(open.pop(), Some(name), "closing tag does not match");
                children.pop();
                continue;
            }
            let (tag, self_closing) = match tag.strip_suffix('/') {
                Some(tag) => (tag, true),
                None => (tag, false),
            };
            let (name, mut attributes) = tag.split_once(' ').unwrap_or((tag, ""));
            assert!(!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '.' || c == ':'), "bad tag {name:?}");
            // These controls hold one element. A second one only fails when the
            // window opens. Tags with a dot set a property and do not count.
            if let (Some(parent), false) = (open.last(), name.contains('.')) {
                let count = children.last_mut().expect("one count per open tag");
                *count += 1;
                let single = ["Border", "ScrollViewer", "Button", "Expander", "NavigationView"].contains(parent);
                assert!(!single || *count == 1, "<{parent}> holds one element, <{name}> is a second one");
            }
            let mut seen = Vec::new();
            loop {
                attributes = attributes.trim_start();
                if attributes.is_empty() {
                    break;
                }
                let (key, after) = attributes.split_once("=\"").expect("attribute without a quoted value");
                let (value, after) = after.split_once('"').expect("unclosed attribute value");
                assert!(!key.contains(' ') && !key.is_empty(), "bad attribute {key:?} in <{name}>");
                assert!(!seen.contains(&key), "attribute {key} twice in <{name}>");
                assert!(!value.contains('<'), "'<' in the value of {key}");
                seen.push(key);
                if key == "x:Name" {
                    names.push(value.to_string());
                }
                attributes = after;
            }
            if !self_closing {
                open.push(name);
                children.push(0);
            }
        }
        assert!(open.is_empty(), "tags left open: {open:?}");
        assert!(rest.trim().is_empty());
        names
    }

    #[test]
    fn markup_is_well_formed_in_every_language() {
        for (index, language) in LANGUAGES.iter().enumerate() {
            l10n::set(index);
            check_markup();
            assert!(window().contains(&format!("Language=\"{}\"", language.code)));
        }
        l10n::set(l10n::choose("uk", ""));
        assert!(window().contains("Text=\"Мова\""));
        assert!(window().contains("Content=\"Звук\""));
        l10n::set(l10n::choose("en", ""));
        assert_eq!(item_list(&[Item::Discord, Item::Hdr, Item::Displays]), "Discord, HDR and displays");
    }

    fn check_markup() {
        let window = names(&window());
        for (index, name) in window.iter().enumerate() {
            assert!(!window[..index].contains(name), "{name} is used twice");
        }
        for page in PAGES {
            for part in ["Page", "Nav", "Icon"] {
                assert!(window.contains(&format!("{part}{page}")), "{part}{page}");
            }
        }
        names(&styles());
        names(&display_row("TV <4K> & \"more\""));
        names(&hotkey_row());
        names(&shortcut_keys());
        names(&key("<"));
    }

    #[test]
    fn every_part_is_found_and_filled() {
        for markup in [styles(), window(), display_row("TV"), hotkey_row(), shortcut_keys(), key("F9")] {
            for left in ["local:", "TemplateBinding", "\"tr:", "\"tr(", "ContentPresenter", "<!--", "x:Load"] {
                assert!(!markup.contains(left), "{left} is left in {markup}");
            }
        }
        for (name, markup) in FILES {
            for piece in markup.split("<local:").skip(1) {
                let part = piece.split(|c: char| !c.is_alphanumeric()).next().unwrap();
                assert!(file(part).is_some(), "{name} uses {part}, which has no file");
            }
        }
    }

    #[test]
    fn code_only_asks_for_controls_that_exist() {
        let mut known = names(&window());
        known.extend(names(&display_row("")));
        known.extend(names(&hotkey_row()));
        known.extend(names(&shortcut_keys()));
        known.extend(["Playnite", "BigPictureTV", "General", "Add"].map(String::from));

        for source in [
            include_str!("../ui/mod.rs"),
            include_str!("../ui/pages.rs"),
            include_str!("../ui/display_rows.rs"),
            include_str!("../ui/hotkeys.rs"),
            include_str!("../ui/icons.rs"),
        ] {
            let pieces: Vec<&str> = source.split('"').collect();
            for (before, literal) in pieces.iter().step_by(2).zip(pieces.iter().skip(1).step_by(2)) {
                let is_name = !before.ends_with("tr(")
                    && literal.len() > 2
                    && literal.starts_with(|c: char| c.is_ascii_uppercase())
                    && literal.chars().all(|c| c.is_ascii_alphanumeric())
                    && literal.chars().any(|c| c.is_ascii_lowercase());
                if is_name {
                    assert!(known.contains(&literal.to_string()), "no control called {literal}");
                }
            }
        }
    }

    #[test]
    fn rows_show_their_content() {
        assert!(styles().contains("x:Key=\"RowStyle\""));
        for row in [hotkey_row(), shortcut_keys()] {
            assert_eq!(names(&row), ["Keys", "Remove"]);
        }
        assert!(key("Ctrl").contains("Text=\"Ctrl\""));
        assert!(display_row("My <TV>").contains("Text=\"My &lt;TV&gt;\""));
        assert!(version_text().contains(version::CURRENT));
    }

    #[test]
    fn lists_read_like_a_sentence() {
        assert_eq!(item_list(&[]), "");
        assert_eq!(item_list(&[Item::Hdr]), "HDR");
        let two = item_list(&[Item::Hdr, Item::Discord]);
        assert!(two.starts_with("HDR") && two.ends_with("Discord") && two.len() > "HDRDiscord".len());
        let all = [Item::Discord, Item::NightLight, Item::PowerPlan, Item::Hdr, Item::Displays, Item::Audio];
        for item in all {
            assert!(!item_list(&[item]).is_empty());
            assert!(item_list(&all).contains(&item_list(&[item])));
        }
    }
}
