#![cfg_attr(windows, windows_subsystem = "windows")]
// Most of the code is only used on Windows.
#![cfg_attr(not(windows), allow(dead_code))]

mod displays;
mod edid;
mod engine;
mod files;
mod hotkey;
mod l10n;
mod log;
mod mqtt;
mod night_light;
mod program_file;
mod report;
mod session;
mod settings;
mod titles;
mod version;
mod xaml;

#[cfg(test)]
mod test_folder;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod shortcut;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod winui;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("BigPictureTV only runs on Windows.");
}
