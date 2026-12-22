//! Interface texts. English is written in the code and in the `.xaml` files,
//! where `tr:` marks it. Other languages are gettext files in `locales`, keyed
//! by the English text.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use crate::titles;

pub struct Language {
    /// Name of the file in `locales`, and what the settings store.
    pub code: &'static str,
    pub name: &'static str,
    /// Steam's names of the languages this one is offered for.
    steam: &'static [&'static str],
    po: &'static str,
}

macro_rules! translation {
    ($code:literal, $name:literal, $steam:expr) => {
        Language { code: $code, name: $name, steam: &$steam, po: include_str!(concat!("../locales/", $code, ".po")) }
    };
}

/// The languages with at least 0.5% in the Steam survey, most used first.
pub const LANGUAGES: &[Language] = &[
    Language { code: "en", name: "English", steam: &["english"], po: "" },
    translation!("zh-Hans", "简体中文", ["schinese"]),
    translation!("ru", "Русский", ["russian"]),
    translation!("es", "Español", ["spanish", "latam"]),
    translation!("pt-BR", "Português (Brasil)", ["brazilian", "portuguese"]),
    translation!("de", "Deutsch", ["german"]),
    translation!("fr", "Français", ["french"]),
    translation!("ja", "日本語", ["japanese"]),
    translation!("pl", "Polski", ["polish"]),
    translation!("ko", "한국어", ["koreana"]),
    translation!("tr", "Türkçe", ["turkish"]),
    translation!("zh-Hant", "繁體中文", ["tchinese"]),
    translation!("th", "ไทย", ["thai"]),
    translation!("uk", "Українська", ["ukrainian"]),
    translation!("it", "Italiano", ["italian"]),
    translation!("cs", "Čeština", ["czech"]),
];

const ENGLISH: usize = 0;

static CURRENT: AtomicUsize = AtomicUsize::new(ENGLISH);
static CATALOGS: [OnceLock<HashMap<String, String>>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];

/// Position of the language with this code, or of the one that suits the
/// Windows locale when the code is empty or unknown.
pub fn choose(code: &str, locale: &str) -> usize {
    LANGUAGES
        .iter()
        .position(|language| language.code == code)
        .or_else(|| {
            let steam = titles::steam_language_for_locale(locale)?;
            LANGUAGES.iter().position(|language| language.steam.contains(&steam))
        })
        .unwrap_or(ENGLISH)
}

pub fn set(language: usize) {
    CURRENT.store(language, Ordering::Relaxed);
}

pub fn current() -> usize {
    CURRENT.load(Ordering::Relaxed)
}

/// The text in the current language. The test that writes
/// `locales/messages.pot` finds the texts by their `tr("…")` calls, so the
/// argument has to be a literal.
pub fn tr(english: &'static str) -> &'static str {
    lookup(current(), english).unwrap_or(english)
}

/// Like [`tr`], for texts that other languages translate differently
/// depending on where they are shown.
pub fn tr_in(context: &str, english: &'static str) -> &'static str {
    lookup(current(), &key_in(context, english)).unwrap_or(english)
}

/// For texts from the `.xaml` files.
pub fn translate(context: Option<&str>, english: &str) -> String {
    let key = context.map_or_else(|| english.to_string(), |context| key_in(context, english));
    lookup(current(), &key).unwrap_or(english).to_string()
}

fn lookup(language: usize, key: &str) -> Option<&'static str> {
    let catalog = CATALOGS[language].get_or_init(|| {
        parse_po(LANGUAGES[language].po).into_iter().map(|entry| (entry.key, entry.text)).collect()
    });
    catalog.get(key).map(String::as_str)
}

/// The key gettext uses for a text with a context.
fn key_in(context: &str, english: &str) -> String {
    format!("{context}\u{4}{english}")
}

#[derive(Debug, Default, PartialEq)]
struct Entry {
    key: String,
    text: String,
}

/// Reads the finished translations: entries that are empty or marked as fuzzy
/// are left out. Plural forms are not supported because no text uses them.
fn parse_po(source: &str) -> Vec<Entry> {
    enum Field {
        Context,
        Key,
        Text,
    }
    let mut entries: Vec<(Entry, bool)> = Vec::new();
    let mut field = Field::Text;
    let mut fuzzy = false;
    for line in source.lines().map(str::trim) {
        let quoted = if let Some(flags) = line.strip_prefix("#,") {
            fuzzy = flags.contains("fuzzy");
            continue;
        } else if let Some(context) = line.strip_prefix("msgctxt ") {
            entries.push((Entry::default(), std::mem::take(&mut fuzzy)));
            field = Field::Context;
            context
        } else if let Some(key) = line.strip_prefix("msgid ") {
            match (&field, entries.last_mut()) {
                (Field::Context, Some((entry, _))) => entry.key.push('\u{4}'),
                _ => entries.push((Entry::default(), std::mem::take(&mut fuzzy))),
            }
            field = Field::Key;
            key
        } else if let Some(text) = line.strip_prefix("msgstr ") {
            field = Field::Text;
            text
        } else if line.starts_with('"') {
            line
        } else {
            continue;
        };
        let Some((entry, _)) = entries.last_mut() else { continue };
        push_unquoted(if matches!(field, Field::Text) { &mut entry.text } else { &mut entry.key }, quoted);
    }
    entries
        .into_iter()
        .filter(|(entry, fuzzy)| !fuzzy && !entry.key.is_empty() && !entry.text.is_empty())
        .map(|(entry, _)| entry)
        .collect()
}

fn push_unquoted(out: &mut String, quoted: &str) {
    let quoted = quoted.trim();
    let inner = quoted.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).unwrap_or_default();
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => match characters.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            },
            other => out.push(other),
        }
    }
}
