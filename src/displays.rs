//! Remembers every display the app has seen, so that a TV can be set up while
//! it is off and Windows does not know about it.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::edid::Mode;
use crate::files;
use crate::settings::{GameDisplay, Settings};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Display {
    pub device_path: String,
    /// Empty when the display does not say.
    pub name: String,
    /// "HDMI", "DisplayPort" and so on. Empty when unknown.
    pub connection: String,
    /// The place in the numbering of Windows' display settings, from 1.
    /// Windows only numbers displays that are on.
    pub number: Option<u32>,
    pub connected: bool,
    pub active: bool,
    pub modes: Vec<Mode>,
}

/// Without repetitions and modes that are too small for a desktop. The largest
/// and fastest come first.
fn sorted(mut modes: Vec<Mode>) -> Vec<Mode> {
    modes.retain(|&(width, height, rate)| width >= 640 && height >= 480 && rate >= 24);
    modes.sort_unstable_by_key(|&(width, height, rate)| {
        std::cmp::Reverse((u64::from(width) * u64::from(height), width, rate))
    });
    modes.dedup();
    modes
}

/// What can be chosen for a display. The chosen mode stays in the list even
/// when the display does not offer it now.
pub fn modes(display: &Display, chosen: Option<&GameDisplay>) -> Vec<Mode> {
    let chosen = chosen.filter(|chosen| chosen.has_mode());
    let mut modes = display.modes.clone();
    modes.extend(chosen.map(|chosen| (chosen.width, chosen.height, chosen.refresh_rate)));
    sorted(modes)
}

pub fn resolutions(modes: &[Mode]) -> Vec<(u32, u32)> {
    let mut resolutions: Vec<(u32, u32)> = modes.iter().map(|mode| (mode.0, mode.1)).collect();
    resolutions.dedup();
    resolutions
}

pub fn rates(modes: &[Mode], resolution: (u32, u32)) -> Vec<u32> {
    modes.iter().filter(|mode| (mode.0, mode.1) == resolution).map(|mode| mode.2).collect()
}

fn is_same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

pub fn chosen<'a>(settings: &'a Settings, device_path: &str) -> Option<&'a GameDisplay> {
    settings.game_displays.iter().find(|display| is_same(&display.device_path, device_path))
}

pub fn choose(settings: &mut Settings, device_path: &str, on: bool) {
    if !on {
        settings.game_displays.retain(|display| !is_same(&display.device_path, device_path));
    } else if chosen(settings, device_path).is_none() {
        let device_path = device_path.to_string();
        settings.game_displays.push(GameDisplay { device_path, width: 0, height: 0, refresh_rate: 0 });
    }
}

/// `None` keeps what Windows uses. The refresh rate stays when the display has
/// it in the new resolution, and becomes the highest one otherwise.
pub fn choose_resolution(settings: &mut Settings, device_path: &str, resolution: Option<(u32, u32)>, modes: &[Mode]) {
    let found = settings.game_displays.iter_mut().find(|display| is_same(&display.device_path, device_path));
    let Some(display) = found else { return };
    let (width, height) = resolution.unwrap_or_default();
    let rates = rates(modes, (width, height));
    display.width = width;
    display.height = height;
    if !rates.contains(&display.refresh_rate) {
        display.refresh_rate = rates.into_iter().max().unwrap_or_default();
    }
}

pub fn choose_rate(settings: &mut Settings, device_path: &str, rate: u32) {
    let found = settings.game_displays.iter_mut().find(|display| is_same(&display.device_path, device_path));
    if let Some(display) = found {
        display.refresh_rate = rate;
    }
}

const SECTION: &str = "[display]";

fn to_text(displays: &[Display]) -> String {
    let mut text = String::new();
    for display in displays {
        let modes: Vec<String> =
            display.modes.iter().map(|(width, height, rate)| format!("{width}x{height}@{rate}")).collect();
        let _ = write!(
            text,
            "{SECTION}\npath = {}\nname = {}\nconnection = {}\nnumber = {}\nmodes = {}\n\n",
            display.device_path,
            display.name,
            display.connection,
            display.number.unwrap_or_default(),
            modes.join(",")
        );
    }
    text
}

fn parse_mode(text: &str) -> Option<Mode> {
    let (size, rate) = text.split_once('@')?;
    let (width, height) = size.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?, rate.parse().ok()?))
}

fn from_text(text: &str) -> Vec<Display> {
    let mut displays: Vec<Display> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line == SECTION {
            displays.push(Display::default());
            continue;
        }
        let (Some((key, value)), Some(display)) = (line.split_once('='), displays.last_mut()) else { continue };
        let value = value.trim();
        match key.trim() {
            "path" => display.device_path = value.into(),
            "name" => display.name = value.into(),
            "connection" => display.connection = value.into(),
            "number" => display.number = value.parse().ok().filter(|number| *number > 0),
            "modes" => display.modes = sorted(value.split(',').filter_map(parse_mode).collect()),
            _ => {}
        }
    }
    displays.retain(|display| !display.device_path.is_empty());
    displays
}

pub struct Catalog {
    file: PathBuf,
    saved: String,
    displays: Vec<Display>,
}

impl Catalog {
    pub fn open(file: PathBuf) -> Self {
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        Self { file, displays: from_text(&saved), saved }
    }

    fn position(&self, device_path: &str) -> Option<usize> {
        self.displays.iter().position(|display| is_same(&display.device_path, device_path))
    }

    pub fn knows(&self, device_path: &str) -> bool {
        self.position(device_path).is_some()
    }

    /// Adds a display that the settings name but that was never seen.
    pub fn add(&mut self, display: Display) {
        if !self.knows(&display.device_path) {
            self.displays.push(Display { modes: sorted(display.modes), ..display });
        }
    }

    /// Takes in what is connected now. Returns all displays ordered by their
    /// numbers, the ones that are not connected included.
    pub fn update(&mut self, connected: &[Display]) -> &[Display] {
        for display in &mut self.displays {
            display.connected = false;
            display.active = false;
        }
        for seen in connected {
            let Some(index) = self.position(&seen.device_path) else {
                self.displays.push(Display { number: None, modes: sorted(seen.modes.clone()), ..seen.clone() });
                continue;
            };
            let known = &mut self.displays[index];
            let mut modes = seen.modes.clone();
            if !seen.active {
                // Windows can leave modes out for a display that is off.
                modes.extend(&known.modes);
            }
            *known = Display {
                device_path: known.device_path.clone(),
                number: known.number,
                modes: sorted(modes),
                ..seen.clone()
            };
        }
        self.renumber(connected);
        self.displays.sort_by_key(|display| display.number.unwrap_or(u32::MAX));
        self.save();
        &self.displays
    }

    /// Windows counts only the displays that are on, so a TV that is on alone
    /// is number 1. The numbers are therefore taken over only while every
    /// display that has one is on. Otherwise a new display goes to the end.
    fn renumber(&mut self, connected: &[Display]) {
        let complete = self.displays.iter().all(|display| display.number.is_none() || display.active);
        let mut last = self.displays.iter().filter_map(|display| display.number).max().unwrap_or_default();
        let mut numbered: Vec<&Display> = connected.iter().filter(|seen| seen.number.is_some()).collect();
        numbered.sort_by_key(|seen| seen.number);
        for seen in numbered {
            let Some(index) = self.position(&seen.device_path) else { continue };
            let known = &mut self.displays[index];
            if complete {
                known.number = seen.number;
            } else if known.number.is_none() {
                last += 1;
                known.number = Some(last);
            }
        }
    }

    fn save(&mut self) {
        let text = to_text(&self.displays);
        if text != self.saved {
            match files::write(&self.file, text.as_bytes()) {
                Ok(()) => self.saved = text,
                Err(error) => crate::log::warn(&format!("Could not save the displays: {error}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    const TV_MODES: [Mode; 3] = [(3840, 2160, 120), (3840, 2160, 60), (1920, 1080, 120)];

    /// Number 0 stands for a display that is connected but off.
    fn seen(path: &str, number: u32) -> Display {
        Display {
            device_path: path.into(),
            name: format!("Name of {path}"),
            connection: "HDMI".into(),
            number: (number > 0).then_some(number),
            connected: true,
            active: number > 0,
            modes: TV_MODES.into(),
        }
    }

    fn paths(displays: &[Display]) -> Vec<&str> {
        displays.iter().map(|display| display.device_path.as_str()).collect()
    }

    fn catalog(folder: &TestFolder) -> Catalog {
        Catalog::open(folder.path().join("displays.ini"))
    }

    #[test]
    fn a_tv_that_is_off_keeps_its_place_and_modes() {
        let folder = TestFolder::new();
        let mut first = catalog(&folder);
        let mut tv = seen("tv", 3);
        tv.modes.reverse();
        let displays = first.update(&[tv, seen("left", 1), seen("right", 2)]);
        assert_eq!(displays, [seen("left", 1), seen("right", 2), seen("tv", 3)]);

        let mut restarted = catalog(&folder);
        let displays = restarted.update(&[seen("right", 2), seen("left", 1)]);
        let tv = Display { connected: false, active: false, ..seen("tv", 3) };
        assert_eq!(displays, [seen("left", 1), seen("right", 2), tv]);
    }

    #[test]
    fn a_tv_that_is_on_alone_does_not_become_the_first() {
        let folder = TestFolder::new();
        let mut catalog = catalog(&folder);
        catalog.update(&[seen("left", 1), seen("right", 2), seen("tv", 3)]);
        assert_eq!(paths(catalog.update(&[seen("tv", 1), seen("left", 0), seen("right", 0)])), ["left", "right", "tv"]);
    }

    #[test]
    fn a_new_tv_goes_last_and_then_follows_windows() {
        let folder = TestFolder::new();
        let mut catalog = catalog(&folder);
        catalog.update(&[seen("left", 1), seen("right", 2)]);
        let displays = catalog.update(&[seen("tv", 1), seen("left", 0), seen("right", 0)]);
        assert_eq!(displays.last().unwrap().number, Some(3));
        assert_eq!(paths(displays), ["left", "right", "tv"]);
        assert_eq!(paths(catalog.update(&[seen("tv", 1), seen("left", 2), seen("right", 3)])), ["tv", "left", "right"]);
    }

    #[test]
    fn a_display_that_is_off_keeps_the_modes_from_before() {
        let folder = TestFolder::new();
        let mut catalog = catalog(&folder);
        catalog.update(&[seen("tv", 1)]);
        let off = Display { modes: vec![(1920, 1080, 60)], ..seen("TV", 0) };
        let displays = catalog.update(&[off]);
        assert_eq!(paths(displays), ["tv"]);
        assert_eq!(displays[0].modes, [(3840, 2160, 120), (3840, 2160, 60), (1920, 1080, 120), (1920, 1080, 60)]);
        let on = Display { modes: vec![(1920, 1080, 60)], ..seen("tv", 1) };
        assert_eq!(catalog.update(&[on])[0].modes, [(1920, 1080, 60)], "Windows knows best while it is on");
    }

    #[test]
    fn a_chosen_display_that_was_never_seen_is_listed_too() {
        let folder = TestFolder::new();
        let mut catalog = catalog(&folder);
        assert!(!catalog.knows("tv"));
        let modes = vec![(1920, 1080, 60), (320, 200, 60), (3840, 2160, 120)];
        catalog.add(Display { device_path: "tv".into(), modes, ..Display::default() });
        catalog.add(Display { device_path: "TV".into(), ..Display::default() });
        assert!(catalog.knows("TV"));
        let displays = catalog.update(&[seen("left", 1)]);
        assert_eq!(paths(displays), ["left", "tv"]);
        assert_eq!(displays[1].modes, [(3840, 2160, 120), (1920, 1080, 60)]);
    }

    #[test]
    fn reads_a_damaged_file_as_far_as_possible() {
        let folder = TestFolder::new();
        let text = "path=x\n[display]\nname=no path\n[display]\npath=tv\nmodes=1x,3840x2160@120,@,320x200@60\nnumber=0\n";
        std::fs::write(folder.path().join("displays.ini"), text).unwrap();
        let mut catalog = catalog(&folder);
        let tv = Display { device_path: "tv".into(), modes: vec![(3840, 2160, 120)], ..Display::default() };
        assert_eq!(catalog.update(&[]), [tv]);
    }

    #[test]
    fn writes_only_what_changed() {
        let folder = TestFolder::new();
        let file = folder.path().join("displays.ini");
        let mut catalog = catalog(&folder);
        catalog.update(&[seen("tv", 1)]);
        std::fs::remove_file(&file).unwrap();
        catalog.update(&[seen("tv", 1)]);
        assert!(!file.exists());

        catalog.file = folder.path().join("missing/displays.ini");
        crate::log::tests::take_lines();
        catalog.update(&[]);
        catalog.update(&[seen("tv", 1), seen("left", 2)]);
        assert_eq!(crate::log::tests::take_lines().len(), 1);
    }

    #[test]
    fn small_and_slow_modes_are_left_out() {
        let modes = vec![(640, 480, 24), (639, 480, 60), (640, 479, 60), (1920, 1080, 23), (1080, 1920, 60), (1920, 1080, 60)];
        assert_eq!(sorted(modes), [(1920, 1080, 60), (1080, 1920, 60), (640, 480, 24)]);
        let area_counts = vec![(3440, 1440, 60), (2560, 2048, 60)];
        assert_eq!(sorted(area_counts), [(2560, 2048, 60), (3440, 1440, 60)]);
    }

    #[test]
    fn a_resolution_takes_the_highest_refresh_rate() {
        assert_eq!(resolutions(&TV_MODES), [(3840, 2160), (1920, 1080)]);
        assert_eq!(rates(&TV_MODES, (3840, 2160)), [120, 60]);

        let mut settings = Settings::default();
        let mode = |settings: &Settings| {
            let display = chosen(settings, "TV").unwrap();
            (display.width, display.height, display.refresh_rate)
        };
        choose_resolution(&mut settings, "tv", Some((3840, 2160)), &TV_MODES);
        choose_rate(&mut settings, "tv", 60);
        assert!(settings.game_displays.is_empty(), "it is not chosen");

        choose(&mut settings, "other", true);
        choose(&mut settings, "tv", true);
        choose(&mut settings, "TV", true);
        assert_eq!(settings.game_displays.len(), 2);
        choose_resolution(&mut settings, "tv", Some((3840, 2160)), &TV_MODES);
        assert_eq!(mode(&settings), (3840, 2160, 120));
        choose_rate(&mut settings, "tv", 60);
        choose_resolution(&mut settings, "tv", Some((3840, 2160)), &TV_MODES);
        assert_eq!(mode(&settings), (3840, 2160, 60), "the rate stays when it is possible");
        choose_resolution(&mut settings, "tv", Some((1920, 1080)), &TV_MODES);
        assert_eq!(mode(&settings), (1920, 1080, 120));
        let other = Display { modes: vec![(800, 600, 60)], ..Display::default() };
        assert_eq!(modes(&other, chosen(&settings, "tv")), [(1920, 1080, 120), (800, 600, 60)]);
        choose_resolution(&mut settings, "tv", None, &TV_MODES);
        assert_eq!(modes(&other, chosen(&settings, "tv")), [(800, 600, 60)]);
        assert_eq!(mode(&settings), (0, 0, 0));
        choose(&mut settings, "TV", false);
        assert_eq!(settings.game_displays.len(), 1);
        assert!(chosen(&settings, "tv").is_none());
    }
}
