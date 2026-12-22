//! The app is a single portable file, so an update is a swap: write the new
//! file next to the running one, rename the running one out of the way and
//! move the new one in. The old file stays until the new version has started.

use std::path::{Path, PathBuf};
use std::time::Duration;

const SMALLEST_PROGRAM: usize = 100 * 1024;

#[derive(Debug)]
pub enum Failure {
    /// Not a program, or not signed by this project.
    NotGenuine,
    File(std::io::Error),
    /// The new version did not start. The old file is back in its place, or
    /// under its other name if that did not work.
    DidNotStart,
}

pub fn old_file(exe: &Path) -> PathBuf {
    exe.with_extension("exe.old")
}

/// Replaces the running program and keeps the new version only if it starts.
pub fn install(
    exe: &Path,
    data: &[u8],
    is_genuine: impl FnOnce(&[u8]) -> bool,
    starts: impl FnOnce() -> bool,
) -> Result<(), Failure> {
    if data.len() < SMALLEST_PROGRAM || !data.starts_with(b"MZ") || !is_genuine(data) {
        return Err(Failure::NotGenuine);
    }
    replace(exe, data).map_err(Failure::File)?;
    if starts() {
        return Ok(());
    }
    for _ in 0..10 {
        // The new file can be gone, or still be in use by a virus scanner.
        let _ = std::fs::remove_file(exe);
        if std::fs::rename(old_file(exe), exe).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(Failure::DidNotStart)
}

/// Where the working version is after an update that did not start.
pub fn working_file(exe: &Path) -> PathBuf {
    let old = old_file(exe);
    if old.exists() { old } else { exe.to_path_buf() }
}

fn replace(exe: &Path, data: &[u8]) -> std::io::Result<()> {
    let new = exe.with_extension("exe.new");
    let old = old_file(exe);
    std::fs::write(&new, data)?;
    let _ = std::fs::remove_file(&old);
    // A running program cannot be overwritten, but it can be renamed.
    std::fs::rename(exe, &old)?;
    std::fs::rename(&new, exe).inspect_err(|_| {
        let _ = std::fs::rename(&old, exe);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    fn program(length: usize) -> Vec<u8> {
        let mut data = vec![0; length];
        data[..2].copy_from_slice(b"MZ");
        data
    }

    fn installed() -> (TestFolder, PathBuf) {
        let folder = TestFolder::new();
        let exe = folder.path().join("BigPictureTV.exe");
        std::fs::write(&exe, "current").unwrap();
        std::fs::write(old_file(&exe), "left over").unwrap();
        (folder, exe)
    }

    #[test]
    fn keeps_the_old_file_after_an_update() {
        let (folder, exe) = installed();
        let new = program(102_400);
        install(&exe, &new, |data| data == new, || std::fs::read(&exe).unwrap() == new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), new);
        assert_eq!(std::fs::read(folder.path().join("BigPictureTV.exe.old")).unwrap(), b"current");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }

    #[test]
    fn refuses_what_is_not_genuine() {
        let (_folder, exe) = installed();
        let not_started = || panic!("must not be started");
        for (data, signed) in [
            (program(SMALLEST_PROGRAM), false),
            (program(102_399), true),
            (vec![0; SMALLEST_PROGRAM], true),
        ] {
            assert!(matches!(install(&exe, &data, |_| signed, not_started), Err(Failure::NotGenuine)));
            assert_eq!(std::fs::read(&exe).unwrap(), b"current");
        }
    }

    #[test]
    fn goes_back_when_the_new_version_does_not_start() {
        for quarantined in [false, true] {
            let (folder, exe) = installed();
            let starts = || {
                if quarantined {
                    std::fs::remove_file(&exe).unwrap();
                }
                false
            };
            let result = install(&exe, &program(SMALLEST_PROGRAM), |_| true, starts);
            assert!(matches!(result, Err(Failure::DidNotStart)));
            assert_eq!(std::fs::read(&exe).unwrap(), b"current");
            assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
            assert_eq!(working_file(&exe), exe);
        }
    }

    #[test]
    fn the_old_file_still_works_when_its_place_is_blocked() {
        let (_folder, exe) = installed();
        let starts = || {
            std::fs::remove_file(&exe).unwrap();
            std::fs::create_dir(&exe).unwrap();
            false
        };
        let result = install(&exe, &program(SMALLEST_PROGRAM), |_| true, starts);
        assert!(matches!(result, Err(Failure::DidNotStart)));
        assert_eq!(std::fs::read(working_file(&exe)).unwrap(), b"current");
    }

    #[test]
    fn reports_a_missing_program() {
        let folder = TestFolder::new();
        let exe = folder.path().join("BigPictureTV.exe");
        let result = install(&exe, &program(SMALLEST_PROGRAM), |_| true, || true);
        assert!(matches!(result, Err(Failure::File(_))));
    }
}
