use std::path::Path;

use super::*;
use crate::xaml::{self, markup};

const SOURCES: &[(&str, &str)] = &[
    ("src/app.rs", include_str!("../app.rs")),
    ("src/mqtt.rs", include_str!("../mqtt.rs")),
    ("src/tray.rs", include_str!("../tray.rs")),
    ("src/ui/display_rows.rs", include_str!("../ui/display_rows.rs")),
    ("src/ui/hotkeys.rs", include_str!("../ui/hotkeys.rs")),
    ("src/ui/mod.rs", include_str!("../ui/mod.rs")),
    ("src/ui/pages.rs", include_str!("../ui/pages.rs")),
    ("src/xaml/mod.rs", include_str!("../xaml/mod.rs")),
];

const TEMPLATE_HEADER: &str = r#"# Written by the test `the_template_is_up_to_date`. Do not edit.
msgid ""
msgstr ""
"Project-Id-Version: BigPictureTV\n"
"MIME-Version: 1.0\n"
"Content-Type: text/plain; charset=UTF-8\n"
"Content-Transfer-Encoding: 8bit\n"
"#;

#[derive(Default)]
struct Message {
    context: Option<String>,
    english: String,
    comment: String,
    files: Vec<String>,
}

impl Message {
    fn key(&self) -> String {
        match &self.context {
            Some(context) => key_in(context, &self.english),
            None => self.english.clone(),
        }
    }
}

/// Reads a string literal at the start of `code` and returns the rest.
fn literal(code: &str) -> Option<(String, &str)> {
    let code = code.strip_prefix('"')?;
    let mut text = String::new();
    let mut characters = code.char_indices();
    while let Some((position, character)) = characters.next() {
        match character {
            '"' => return Some((text, &code[position + 1..])),
            '\\' => text.extend(characters.next().map(|(_, escaped)| escaped)),
            other => text.push(other),
        }
    }
    None
}

/// The `// TRANSLATORS:` note right above the line where `before` ends.
fn note_above(before: &str) -> String {
    let mut lines: Vec<&str> = before
        .lines()
        .rev()
        .skip(usize::from(!before.ends_with('\n')))
        .map_while(|line| line.trim().strip_prefix("// "))
        .collect();
    lines.reverse();
    lines.join(" ").strip_prefix("TRANSLATORS: ").unwrap_or_default().to_string()
}

/// The `<!-- TRANSLATORS: … -->` note right above a tag.
fn comment_above(before: &str) -> String {
    let comment = before.trim_end().strip_suffix("-->").and_then(|before| before.rsplit_once("<!--"));
    let note = comment.and_then(|(_, comment)| comment.trim().strip_prefix("TRANSLATORS: "));
    note.unwrap_or_default().to_string()
}

fn add(messages: &mut Vec<Message>, context: Option<String>, english: String, comment: String, file: &str) {
    let index = messages.iter().position(|known| known.english == english && known.context == context);
    let index = index.unwrap_or_else(|| {
        messages.push(Message { context, english, ..Message::default() });
        messages.len() - 1
    });
    let message = &mut messages[index];
    if !message.files.iter().any(|known| known == file) {
        message.files.push(file.to_string());
    }
    if message.comment.is_empty() {
        message.comment = comment;
    }
}

fn messages() -> Vec<Message> {
    let mut messages: Vec<Message> = Vec::new();
    for (file, source) in SOURCES {
        let source = source.split("#[cfg(test)]").next().unwrap();
        for (position, _) in source.match_indices("tr") {
            let before = &source[..position];
            if before.ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let (arguments, with_context) = match (source[position..].strip_prefix("tr("), source[position..].strip_prefix("tr_in(")) {
                (Some(arguments), _) => (arguments, false),
                (_, Some(arguments)) => (arguments, true),
                _ => continue,
            };
            let expect = "needs literals, otherwise the text is missing in messages.pot";
            let (first, rest) = literal(arguments).unwrap_or_else(|| panic!("tr() in {file} {expect}"));
            let (context, english) = if with_context {
                let second = rest.strip_prefix(", ").and_then(literal);
                (Some(first), second.unwrap_or_else(|| panic!("tr_in() in {file} {expect}")).0)
            } else {
                (None, first)
            };
            add(&mut messages, context, english, note_above(before), file);
        }
    }
    for (name, text) in xaml::FILES {
        for (position, _) in text.match_indices('<') {
            let Some((tag, _)) = markup::Tag::read(&text[position..]) else { continue };
            for (_, value) in &tag.attributes {
                if let Some((context, english)) = markup::marked(value) {
                    let note = comment_above(&text[..position]);
                    add(&mut messages, context.map(String::from), english, note, &format!("src/xaml/{name}.xaml"));
                }
            }
        }
    }
    messages
}

fn template() -> String {
    let quote = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let mut out = TEMPLATE_HEADER.to_string();
    for message in messages() {
        out.push('\n');
        if !message.comment.is_empty() {
            out.push_str(&format!("#. {}\n", message.comment));
        }
        out.push_str(&format!("#: {}\n", message.files.join(" ")));
        if let Some(context) = &message.context {
            out.push_str(&format!("msgctxt {}\n", quote(context)));
        }
        out.push_str(&format!("msgid {}\nmsgstr \"\"\n", quote(&message.english)));
    }
    out
}

/// The `{names}` in a text, sorted.
fn placeholders(text: &str) -> Vec<&str> {
    let mut names: Vec<&str> =
        text.split('{').skip(1).map(|rest| rest.split_once('}').expect("a closing brace").0).collect();
    names.sort_unstable();
    names
}

#[test]
fn the_template_is_up_to_date() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales/messages.pot");
    let expected = template();
    let found = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    if found != expected {
        std::fs::write(&path, expected).unwrap();
        panic!("messages.pot was out of date. It is updated now: translate the new texts and commit it");
    }
}

#[test]
fn every_language_is_complete() {
    let messages = messages();
    assert!(messages.len() > 100);
    let mut problems = Vec::new();
    for language in &LANGUAGES[1..] {
        let entries = parse_po(language.po);
        let code = language.code;
        for (index, entry) in entries.iter().enumerate() {
            if entries[..index].iter().any(|other| other.key == entry.key) {
                problems.push(format!("{code}: listed twice: {}", entry.key));
            }
            if !messages.iter().any(|message| message.key() == entry.key) {
                problems.push(format!("{code}: not used by the app: {}", entry.key));
            }
            if placeholders(&entry.key) != placeholders(&entry.text) {
                problems.push(format!("{code}: placeholders differ: {}", entry.key));
            }
            if entry.text.trim() != entry.text {
                problems.push(format!("{code}: spaces around: {}", entry.key));
            }
        }
        for message in &messages {
            if !entries.iter().any(|entry| entry.key == message.key()) {
                problems.push(format!("{code}: not translated: {}", message.key()));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn looks_up_texts_and_contexts() {
    let ukrainian = choose("uk", "");
    assert_eq!(lookup(ukrainian, "Settings"), Some("Налаштування"));
    assert_eq!(lookup(ukrainian, &key_in("page", "Audio")), Some("Звук"));
    assert_eq!(lookup(ukrainian, "Audio"), None);
    assert_eq!(lookup(ENGLISH, "Settings"), None);
}

#[test]
fn chooses_the_language() {
    let chosen = |code, locale| LANGUAGES[choose(code, locale)].code;
    assert_eq!(chosen("", "uk-UA"), "uk");
    assert_eq!(chosen("de", "uk-UA"), "de");
    assert_eq!(chosen("en", "uk-UA"), "en");
    assert_eq!(chosen("klingon", "uk-UA"), "uk");
    for (locale, code) in [
        ("en-GB", "en"), ("zh-CN", "zh-Hans"), ("zh-TW", "zh-Hant"), ("zh-Hant-HK", "zh-Hant"), ("es-MX", "es"),
        ("es-ES", "es"), ("pt-PT", "pt-BR"), ("ja-JP", "ja"), ("ko-KR", "ko"), ("sv-SE", "en"), ("xx", "en"), ("", "en"),
    ] {
        assert_eq!(chosen("", locale), code, "{locale}");
    }
}

#[test]
fn reads_po_files() {
    let source = r#"
msgid ""
msgstr "Language: uk\n"

#: src/app.rs
#| msgid "Old text"
msgid "Say \"hi\""
msgstr ""
"Line one\n"
"C:\\new\tend"

msgctxt "menu"
msgid ""
"Open"
msgstr "Menu open"

#, fuzzy
msgid "Unsure"
msgstr "Guess"

#, fuzzy
msgctxt "menu"
msgid "Unsure"
msgstr "Guess"

msgid "Sure"
msgstr "Certain"

msgid "Untranslated"
msgstr ""

#~ msgid "Removed"
#~ msgstr "Gone"
"#;
    let entry = |key: &str, text: &str| Entry { key: key.into(), text: text.into() };
    let entries = parse_po(source);
    assert_eq!(
        entries,
        [entry("Say \"hi\"", "Line one\nC:\\new\tend"), entry("menu\u{4}Open", "Menu open"), entry("Sure", "Certain")]
    );
    assert_eq!(parse_po(&source.replace('\n', "\r\n")), entries);
}
