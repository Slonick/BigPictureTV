use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_SIZE: u64 = 1024 * 1024;

static FILE: Mutex<Option<File>> = Mutex::new(None);

pub fn init() {
    *FILE.lock().unwrap() = open(&crate::settings::program_folder().join("log.txt"));
    info(&format!("BigPictureTV {} started", crate::version::CURRENT));
}

fn open(path: &Path) -> Option<File> {
    if std::fs::metadata(path).map(|m| m.len() > MAX_SIZE).unwrap_or(false) {
        let _ = std::fs::rename(path, path.with_extension("old.txt"));
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

fn format_line(now: Duration, level: &str, message: &str) -> String {
    let seconds = now.as_secs();
    let (h, m, s) = ((seconds / 3600) % 24, (seconds / 60) % 60, seconds % 60);
    format!("{h:02}:{m:02}:{s:02}.{:03}Z [{level}] {message}\n", now.subsec_millis())
}

fn write(level: &str, message: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let line = format_line(now, level, message);
    if let Ok(mut guard) = FILE.lock() {
        if let Some(file) = guard.as_mut() {
            let _ = file.write_all(line.as_bytes());
        }
    }
    #[cfg(debug_assertions)]
    eprint!("{line}");
    #[cfg(test)]
    tests::LINES.with_borrow_mut(|lines| lines.push(format!("{level} {message}")));
}

pub fn info(message: &str) {
    write("info", message);
}

pub fn warn(message: &str) {
    write("warn", message);
}

pub fn error(message: &str) {
    write("error", message);
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::test_folder::TestFolder;

    thread_local! {
        pub static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// What the current thread logged since the last call.
    pub fn take_lines() -> Vec<String> {
        LINES.take()
    }

    #[test]
    fn lines_start_with_the_time() {
        let time = Duration::from_millis(((24 + 13) * 3600 + 5 * 60 + 9) * 1000 + 42);
        assert_eq!(format_line(time, "info", "Hello"), "13:05:09.042Z [info] Hello\n");
    }

    #[test]
    fn starts_over_when_the_file_is_too_large() {
        let folder = TestFolder::new();
        let path = folder.path().join("log.txt");
        let old = folder.path().join("log.old.txt");

        std::fs::write(&path, vec![b'x'; 1_048_576]).unwrap();
        open(&path).unwrap().write_all(b"y").unwrap();
        assert!(!old.exists());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 1_048_577);

        open(&path).unwrap();
        assert_eq!(std::fs::metadata(&old).unwrap().len(), 1_048_577);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    }

    #[test]
    fn writes_every_level_beside_the_program() {
        let path = crate::settings::program_folder().join("log.txt");
        let _ = std::fs::remove_file(&path);
        init();
        info("test information");
        warn("test warning");
        error("test error");
        let text = std::fs::read_to_string(&path).unwrap();
        for line in ["[info] BigPictureTV ", "[info] test information\n", "[warn] test warning\n", "[error] test error\n"] {
            assert!(text.contains(line), "{line} is missing");
        }
    }
}
