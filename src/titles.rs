const BIG_PICTURE_TITLES: &[(&str, &str)] = &[
    ("schinese", "Steam 大屏幕模式"),
    ("tchinese", "Steam Big Picture 模式"),
    ("japanese", "Steam Big Pictureモード"),
    ("koreana", "Steam Big Picture 모드"),
    ("thai", "โหมด Big Picture บน Steam"),
    ("bulgarian", "Steam режим „Голям екран“"),
    ("czech", "Steam režim Big Picture"),
    ("danish", "Steam Big Picture-tilstand"),
    ("german", "Big-Picture-Modus"),
    ("english", "Steam Big Picture mode"),
    ("spanish", "Modo Big Picture de Steam"),
    ("latam", "Modo Big Picture de Steam"),
    ("greek", "Steam Λειτουργία Big Picture"),
    ("french", "Steam mode Big Picture"),
    ("indonesian", "Mode Big Picture Steam"),
    ("italian", "Modalità Big Picture di Steam"),
    ("hungarian", "Steam Nagy Kép mód"),
    ("dutch", "Steam Big Picture-modus"),
    ("norwegian", "Steam Big Picture-modus"),
    ("polish", "Tryb Big Picture Steam"),
    ("portuguese", "Steam Big Picture"),
    ("brazilian", "Steam Modo Big Picture"),
    ("romanian", "Steam modul Big Picture"),
    ("russian", "Режим Big Picture"),
    ("finnish", "Steamin televisiotila"),
    ("swedish", "Steams Big Picture-läge"),
    ("turkish", "Steam Geniş Ekran Modu"),
    ("vietnamese", "Chế độ Big Picture trên Steam"),
    ("ukrainian", "Steam у режимі Big Picture"),
];

pub fn steam_language_for_locale(locale: &str) -> Option<&'static str> {
    let locale = locale.to_lowercase();
    let (language, region) = match locale.split_once(['-', '_']) {
        Some((language, region)) => (language, region),
        None => (locale.as_str(), ""),
    };
    Some(match language {
        "zh" if region.contains("tw") || region.contains("hk") || region.contains("mo") || region.contains("hant") => "tchinese",
        "zh" => "schinese",
        "ja" => "japanese",
        "ko" => "koreana",
        "th" => "thai",
        "bg" => "bulgarian",
        "cs" => "czech",
        "da" => "danish",
        "de" => "german",
        "en" => "english",
        "es" if region == "es" || region.is_empty() => "spanish",
        "es" => "latam",
        "el" => "greek",
        "fr" => "french",
        "id" => "indonesian",
        "it" => "italian",
        "hu" => "hungarian",
        "nl" => "dutch",
        "nb" | "nn" | "no" => "norwegian",
        "pl" => "polish",
        "pt" if region == "br" => "brazilian",
        "pt" => "portuguese",
        "ro" => "romanian",
        "ru" => "russian",
        "fi" => "finnish",
        "sv" => "swedish",
        "tr" => "turkish",
        "vi" => "vietnamese",
        "uk" => "ukrainian",
        _ => return None,
    })
}

pub fn big_picture_title(steam_language: Option<&str>, locale: &str) -> &'static str {
    let find = |language: &str| {
        BIG_PICTURE_TITLES.iter().find(|(name, _)| *name == language).map(|(_, title)| *title)
    };
    steam_language
        .map(str::to_lowercase)
        .and_then(|language| find(&language))
        .or_else(|| steam_language_for_locale(locale).and_then(find))
        .unwrap_or("Steam Big Picture mode")
}

fn words(text: &str) -> Vec<String> {
    text.replace('\u{00A0}', " ").to_lowercase().split_whitespace().map(str::to_string).collect()
}

/// Whether `part` stands anywhere in the title, ignoring case and extra spaces.
pub fn contains(window_title: &str, part: &str) -> bool {
    let part = words(part).join(" ");
    !part.is_empty() && words(window_title).join(" ").contains(&part)
}

pub fn has_words(window_title: &str, wanted: &str) -> bool {
    let wanted = words(wanted);
    if wanted.is_empty() {
        return false;
    }
    let title = words(window_title);
    wanted.iter().all(|word| title.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_part_of_the_title() {
        assert!(contains("My Launcher 2.0", "launch"));
        assert!(contains("My\u{00A0} Launcher", "  my launcher "));
        assert!(!contains("My Launcher", "launcher my"));
        assert!(!contains("My Launcher", "  "));
    }

    #[test]
    fn matches_whole_words_in_any_order() {
        assert!(has_words("Steam Big Picture mode", "Steam Big Picture mode"));
        assert!(has_words("steam big\u{00A0}picture MODE", "Steam Big Picture mode"));
        assert!(has_words("Playnite", "Playnite"));
        assert!(has_words("Mode picture big steam extra", "Steam Big Picture mode"));
        assert!(!has_words("Steam", "Steam Big Picture mode"));
        assert!(!has_words("Playnites", "Playnite"));
        assert!(!has_words("Anything", ""));
        assert!(!has_words("Anything", "   "));
    }

    #[test]
    fn knows_the_steam_language_of_every_locale() {
        let expected = [
            ("zh-CN", "schinese"), ("zh-TW", "tchinese"), ("zh-HK", "tchinese"), ("zh-MO", "tchinese"),
            ("zh-Hant", "tchinese"), ("ja-JP", "japanese"), ("ko-KR", "koreana"), ("th-TH", "thai"),
            ("bg-BG", "bulgarian"), ("cs-CZ", "czech"), ("da-DK", "danish"), ("de-AT", "german"),
            ("en-GB", "english"), ("es-ES", "spanish"), ("es", "spanish"), ("es-MX", "latam"),
            ("el-GR", "greek"), ("fr-CA", "french"), ("id-ID", "indonesian"), ("it-IT", "italian"),
            ("hu-HU", "hungarian"), ("nl-BE", "dutch"), ("nb-NO", "norwegian"), ("nn-NO", "norwegian"),
            ("no", "norwegian"), ("pl-PL", "polish"), ("pt-BR", "brazilian"), ("pt-PT", "portuguese"),
            ("ro-RO", "romanian"), ("ru-RU", "russian"), ("fi-FI", "finnish"), ("sv-SE", "swedish"),
            ("tr-TR", "turkish"), ("vi-VN", "vietnamese"), ("uk_UA", "ukrainian"),
        ];
        for (locale, language) in expected {
            assert_eq!(steam_language_for_locale(locale), Some(language), "{locale}");
            assert!(BIG_PICTURE_TITLES.iter().any(|(name, _)| *name == language), "{language}");
        }
        assert_eq!(steam_language_for_locale("xx-XX"), None);
    }

    #[test]
    fn title_lookup() {
        assert_eq!(big_picture_title(Some("Ukrainian"), "en-US"), "Steam у режимі Big Picture");
        assert_eq!(big_picture_title(None, "uk-UA"), "Steam у режимі Big Picture");
        assert_eq!(big_picture_title(Some("klingon"), "de-DE"), "Big-Picture-Modus");
        assert_eq!(big_picture_title(None, "xx-XX"), "Steam Big Picture mode");
        assert_eq!(big_picture_title(None, "pt-BR"), "Steam Modo Big Picture");
        assert_eq!(big_picture_title(None, "zh-TW"), "Steam Big Picture 模式");
        assert_eq!(big_picture_title(None, "es-MX"), "Modo Big Picture de Steam");
    }
}
