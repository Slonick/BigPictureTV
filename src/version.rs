pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub fn parse(text: &str) -> Option<[u32; 3]> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    // Pre-release suffixes such as "-beta.1" are not offered as updates.
    if text.contains('-') {
        return None;
    }
    let mut numbers = [0u32; 3];
    for (index, part) in text.split('.').enumerate() {
        *numbers.get_mut(index)? = part.parse().ok()?;
    }
    Some(numbers)
}

/// Windows 11 still calls itself Windows 10 in the registry; the build tells.
pub fn windows(release: &str, build: &str, update: u32) -> String {
    let name = if build.parse().is_ok_and(|build: u32| build >= 22000) { "11" } else { "10" };
    format!("Windows {name} {release} (build {build}.{update})")
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse(candidate), parse(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

fn read_json_string(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = text.chars();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?).unwrap_or('?'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
}

fn string_values(json: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let mut values = Vec::new();
    let mut rest = json;
    while let Some(position) = rest.find(&needle) {
        rest = &rest[position + needle.len()..];
        let after = rest.trim_start();
        if let Some(value) = after.strip_prefix(':').map(str::trim_start).and_then(|v| v.strip_prefix('"')) {
            values.extend(read_json_string(value));
        }
    }
    values
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub download_url: String,
    /// `None` for a release that was not signed.
    pub signature_url: Option<String>,
}

/// Picks the version and the `.exe` download out of GitHub's "latest release"
/// answer. The address must point at this project's releases.
pub fn parse_release(json: &str, downloads_prefix: &str) -> Option<Release> {
    let tag = string_values(json, "tag_name").into_iter().next()?;
    parse(&tag)?;
    let downloads: Vec<String> = string_values(json, "browser_download_url")
        .into_iter()
        .filter(|url| url.starts_with(downloads_prefix))
        .collect();
    let ending = |ending: &str| downloads.iter().find(|url| url.to_lowercase().ends_with(ending)).cloned();
    Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        download_url: ending(".exe")?,
        signature_url: ending(".exe.sig"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows() {
        assert_eq!(windows("24H2", "26100", 2314), "Windows 11 24H2 (build 26100.2314)");
        assert_eq!(windows("21H2", "22000", 1), "Windows 11 21H2 (build 22000.1)");
        assert_eq!(windows("22H2", "19045", 5011), "Windows 10 22H2 (build 19045.5011)");
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("v2.1.0", "2.0.9"));
        assert!(is_newer("2.0.10", "2.0.9"));
        assert!(is_newer("3", "2.9.9"));
        assert!(!is_newer("2.0.0", "2.0.0"));
        assert!(!is_newer("1.9", "2.0.0"));
        assert!(!is_newer("2.1.0-beta.1", "2.0.0"));
        assert!(!is_newer("latest", "2.0.0"));
        assert!(!is_newer("2.1.0.5", "2.0.0"));
        assert!(parse(CURRENT).is_some());
    }

    const SAMPLE: &str = r#"{
      "url": "https://api.github.com/repos/Slonick/BigPictureTV/releases/1",
      "tag_name": "v2.1.0",
      "name": "BigPictureTV \"2.1.0\"",
      "assets": [
        {"name": "notes.txt",
         "browser_download_url": "https://github.com/Slonick/BigPictureTV/releases/download/v2.1.0/notes.txt"},
        {"name": "BigPictureTV.exe",
         "browser_download_url" : "https://github.com/Slonick/BigPictureTV/releases/download/v2.1.0/BigPictureTV.exe"}
      ],
      "body": "Notes with \"tag_name\": \"v9.9.9\" inside"
    }"#;

    const PREFIX: &str = "https://github.com/Slonick/BigPictureTV/releases/download/";

    #[test]
    fn reads_a_release() {
        let release = parse_release(SAMPLE, PREFIX).unwrap();
        assert_eq!(release.version, "2.1.0");
        assert_eq!(
            release.download_url,
            "https://github.com/Slonick/BigPictureTV/releases/download/v2.1.0/BigPictureTV.exe"
        );
        assert_eq!(release.signature_url, None);
        let signature = format!("{PREFIX}v2.1.0/BigPictureTV.exe.sig");
        let signed = SAMPLE.replace("notes.txt\"}", &format!("notes.txt\"}}, {{\"browser_download_url\": \"{signature}\"}}"));
        let release = parse_release(&signed, PREFIX).unwrap();
        assert_eq!(release.signature_url, Some(signature));
        assert!(release.download_url.ends_with("/BigPictureTV.exe"));
    }

    #[test]
    fn refuses_odd_releases() {
        assert_eq!(parse_release("{}", PREFIX), None);
        assert_eq!(parse_release(r#"{"tag_name":"nightly"}"#, PREFIX), None);
        assert_eq!(parse_release(r#"{"tag_name":"v2.1.0","assets":[]}"#, PREFIX), None);
        let elsewhere = SAMPLE.replace("https://github.com/Slonick/", "https://example.com/");
        assert_eq!(parse_release(&elsewhere, PREFIX), None);
    }

    #[test]
    fn json_strings() {
        assert_eq!(string_values(r#"{"a":"x\"y\\z\u0041"}"#, "a"), ["x\"y\\zA"]);
        assert_eq!(string_values(r#"{"a":1,"a" : "two"}"#, "a"), ["two"]);
        assert!(string_values(r#"{"a":"unterminated"#, "a").is_empty());
    }
}
