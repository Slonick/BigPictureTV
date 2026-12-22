pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MINUTE: u64 = 60;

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
    pub signature_url: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Latest {
    Release(Release),
    /// There is no release yet, or GitHub is still building its files.
    NotReady,
    /// GitHub accepts no more requests from this address for now.
    Limited,
    Unknown,
}

/// Reads GitHub's answer about the latest release. The downloads must point at
/// this project's releases.
pub fn latest(status: u32, json: &str, limit_reset: Option<u64>, downloads_prefix: &str) -> Latest {
    match status {
        200 => {}
        404 => return Latest::NotReady,
        403 | 429 if limit_reset.is_some() => return Latest::Limited,
        _ => return Latest::Unknown,
    }
    let Some(tag) = string_values(json, "tag_name").into_iter().next().filter(|tag| parse(tag).is_some()) else {
        return Latest::Unknown;
    };
    let downloads: Vec<String> = string_values(json, "browser_download_url")
        .into_iter()
        .filter(|url| url.starts_with(downloads_prefix))
        .collect();
    let ending = |ending: &str| downloads.iter().find(|url| url.to_lowercase().ends_with(ending)).cloned();
    match (ending(".exe"), ending(".exe.sig")) {
        (Some(download_url), Some(signature_url)) => Latest::Release(Release {
            version: tag.trim_start_matches(['v', 'V']).to_string(),
            download_url,
            signature_url,
        }),
        _ => Latest::NotReady,
    }
}

/// How many seconds the answer to a check stays good enough. GitHub allows 60
/// requests an hour and says when it starts counting anew.
pub fn pause(status: u32, limit_reset: Option<u64>, now: u64) -> u64 {
    match (status, limit_reset) {
        (0, _) => 0,
        (403 | 429, Some(reset)) => reset.saturating_sub(now).clamp(MINUTE, 60 * MINUTE),
        _ => 2 * MINUTE,
    }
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

    fn signed() -> String {
        SAMPLE.replace("notes.txt\"}", &format!("notes.txt\"}}, {{\"browser_download_url\": \"{PREFIX}v2.1.0/BigPictureTV.exe.sig\"}}"))
    }

    #[test]
    fn reads_a_release() {
        let release = Release {
            version: "2.1.0".into(),
            download_url: format!("{PREFIX}v2.1.0/BigPictureTV.exe"),
            signature_url: format!("{PREFIX}v2.1.0/BigPictureTV.exe.sig"),
        };
        assert_eq!(latest(200, &signed(), Some(1), PREFIX), Latest::Release(release));
    }

    #[test]
    fn waits_for_the_files_of_a_release() {
        assert_eq!(latest(404, "", None, PREFIX), Latest::NotReady);
        assert_eq!(latest(200, r#"{"tag_name":"v2.1.0","assets":[]}"#, None, PREFIX), Latest::NotReady);
        assert_eq!(latest(200, SAMPLE, None, PREFIX), Latest::NotReady);
        let elsewhere = signed().replace("https://github.com/Slonick/", "https://example.com/");
        assert_eq!(latest(200, &elsewhere, None, PREFIX), Latest::NotReady);
    }

    #[test]
    fn refuses_odd_answers() {
        assert_eq!(latest(200, "{}", None, PREFIX), Latest::Unknown);
        assert_eq!(latest(200, r#"{"tag_name":"nightly"}"#, None, PREFIX), Latest::Unknown);
        assert_eq!(latest(0, "", None, PREFIX), Latest::Unknown);
        assert_eq!(latest(500, &signed(), Some(1), PREFIX), Latest::Unknown);
    }

    #[test]
    fn respects_the_limit_of_github() {
        assert_eq!(latest(403, "", Some(1), PREFIX), Latest::Limited);
        assert_eq!(latest(429, "", Some(1), PREFIX), Latest::Limited);
        // A proxy or a firewall can refuse too.
        assert_eq!(latest(403, "", None, PREFIX), Latest::Unknown);

        assert_eq!(pause(403, Some(5000), 4000), 1000);
        assert_eq!(pause(429, Some(5000), 4000), 1000);
        // The clock of the PC can be wrong.
        assert_eq!(pause(403, Some(5000), 6000), 60);
        assert_eq!(pause(403, Some(50_000), 4000), 3600);
    }

    #[test]
    fn repeated_checks_reuse_the_answer() {
        assert_eq!(pause(200, Some(5000), 4000), 120);
        assert_eq!(pause(403, None, 4000), 120);
        // Without a connection the next try costs nothing.
        assert_eq!(pause(0, None, 4000), 0);
    }

    #[test]
    fn json_strings() {
        assert_eq!(string_values(r#"{"a":"x\"y\\z\u0041"}"#, "a"), ["x\"y\\zA"]);
        assert_eq!(string_values(r#"{"a":1,"a" : "two"}"#, "a"), ["two"]);
        assert!(string_values(r#"{"a":"unterminated"#, "a").is_empty());
    }
}
