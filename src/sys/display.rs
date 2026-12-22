use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID, POINTL};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use super::{from_wide, registry};
use crate::displays::Display;
use crate::edid;
use crate::engine::DisplaySwitch;
use crate::log;
use crate::settings::GameDisplay;

const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// A display that is switched on from outside may need a moment to be noticed.
/// The caller tries again, so the wait stays short.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// A display that is still dark by then does better with a new attempt than
/// with more patience.
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(3);
/// Windows drops a display from the layout when the link breaks and does not
/// put it back by itself.
const DROPPED_AFTER: Duration = Duration::from_secs(1);
/// TVs often drop and raise the HDMI link again while waking up, so a display
/// only counts as ready once it has stayed active for this long.
const STABLE_ACTIVE: Duration = Duration::from_secs(1);

const INVALID_MODE_INDEX: u32 = 0xFFFF_FFFF;
const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;
const DISPLAY_FLAG_INTERLACED: u32 = 2;

/// Adapter id plus a source or target id.
type Key = (u64, u32);

fn key(adapter: LUID, id: u32) -> Key {
    (((adapter.HighPart as u32 as u64) << 32) | u64::from(adapter.LowPart), id)
}

fn target_key(path: &DISPLAYCONFIG_PATH_INFO) -> Key {
    key(path.targetInfo.adapterId, path.targetInfo.id)
}

fn source_key(path: &DISPLAYCONFIG_PATH_INFO) -> Key {
    key(path.sourceInfo.adapterId, path.sourceInfo.id)
}

fn source_index(path: &DISPLAYCONFIG_PATH_INFO) -> usize {
    unsafe { path.sourceInfo.Anonymous.modeInfoIdx as usize }
}

fn target_index(path: &DISPLAYCONFIG_PATH_INFO) -> usize {
    unsafe { path.targetInfo.Anonymous.modeInfoIdx as usize }
}

fn is_source(mode: &DISPLAYCONFIG_MODE_INFO) -> bool {
    mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
}

#[derive(Clone, Default)]
pub struct Layout {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

const LAYOUT_MAGIC: &[u8; 8] = b"BPTVLAY1";

impl Layout {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    fn query(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Layout {
        // The number of paths can change between the two calls, so retry.
        for _ in 0..3 {
            let (mut path_count, mut mode_count) = (0u32, 0u32);
            unsafe {
                if GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) != ERROR_SUCCESS {
                    break;
                }
                let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
                let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
                let result = QueryDisplayConfig(
                    flags,
                    &mut path_count,
                    paths.as_mut_ptr(),
                    &mut mode_count,
                    modes.as_mut_ptr(),
                    None,
                );
                if result == ERROR_SUCCESS {
                    paths.truncate(path_count as usize);
                    modes.truncate(mode_count as usize);
                    return Layout { paths, modes };
                }
            }
        }
        log::warn("Could not read the display configuration");
        Layout::default()
    }

    pub fn current() -> Layout {
        Layout::query(QDC_ONLY_ACTIVE_PATHS)
    }

    fn apply(&self, save: bool) -> bool {
        let mut flags = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
        if save {
            flags |= SDC_SAVE_TO_DATABASE;
        }
        let result = unsafe { SetDisplayConfig(Some(&self.paths), Some(&self.modes), flags) };
        if result != 0 {
            log::warn(&format!(
                "Applying a layout with {} display(s) failed with error {result}",
                self.paths.len()
            ));
        }
        result == 0
    }

    fn only_targets(&self, targets: &BTreeSet<Key>) -> Layout {
        let mut result = Layout::default();
        let mut copied: BTreeMap<usize, u32> = BTreeMap::new(); // cloned displays share a source mode
        for path in &self.paths {
            if !targets.contains(&target_key(path)) {
                continue;
            }
            let mut path = *path;
            let mut copy = |index: usize, result: &mut Layout| -> u32 {
                if index >= self.modes.len() {
                    return INVALID_MODE_INDEX;
                }
                *copied.entry(index).or_insert_with(|| {
                    result.modes.push(self.modes[index]);
                    (result.modes.len() - 1) as u32
                })
            };
            path.sourceInfo.Anonymous.modeInfoIdx = copy(source_index(&path), &mut result);
            path.targetInfo.Anonymous.modeInfoIdx = copy(target_index(&path), &mut result);
            result.paths.push(path);
        }
        result.move_first_source_to_origin();
        result
    }

    /// Windows rejects a layout without a display at (0, 0).
    fn move_first_source_to_origin(&mut self) {
        let positions: Vec<POINTL> = self
            .modes
            .iter()
            .filter(|mode| is_source(mode))
            .map(|mode| unsafe { mode.Anonymous.sourceMode.position })
            .collect();
        if positions.is_empty() || positions.iter().any(|p| p.x == 0 && p.y == 0) {
            return;
        }
        self.shift_sources(positions[0].x, positions[0].y);
    }

    fn shift_sources(&mut self, dx: i32, dy: i32) {
        for mode in self.modes.iter_mut().filter(|mode| is_source(mode)) {
            unsafe {
                mode.Anonymous.sourceMode.position.x -= dx;
                mode.Anonymous.sourceMode.position.y -= dy;
            }
        }
    }

    fn primary_target(&self) -> Option<Key> {
        self.paths
            .iter()
            .find(|path| {
                self.modes.get(source_index(path)).is_some_and(|mode| unsafe {
                    let position = mode.Anonymous.sourceMode.position;
                    position.x == 0 && position.y == 0
                })
            })
            .or(self.paths.first())
            .map(target_key)
    }

    fn append(&mut self, all_paths: &[DISPLAYCONFIG_PATH_INFO], target: Key) -> bool {
        let used_sources: BTreeSet<Key> = self.paths.iter().map(source_key).collect();
        let right_edge = self
            .paths
            .iter()
            .filter_map(|path| self.modes.get(source_index(path)))
            .map(|mode| unsafe {
                mode.Anonymous.sourceMode.position.x + mode.Anonymous.sourceMode.width as i32
            })
            .max()
            .unwrap_or(0)
            .max(0);

        for path in all_paths {
            if target_key(path) != target || used_sources.contains(&source_key(path)) {
                continue;
            }
            let Some(preferred) = preferred_mode(path) else {
                log::warn(&format!("Could not read the preferred mode of display {}", target.1));
                return false;
            };

            let mut source = DISPLAYCONFIG_MODE_INFO {
                infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
                ..Default::default()
            };
            source.Anonymous.sourceMode = DISPLAYCONFIG_SOURCE_MODE {
                width: preferred.width,
                height: preferred.height,
                pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                position: POINTL { x: right_edge, y: 0 },
            };

            let mut target_mode = DISPLAYCONFIG_MODE_INFO {
                infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
                ..Default::default()
            };
            target_mode.Anonymous.targetMode = preferred.targetMode;

            let mut path = *path;
            path.flags = DISPLAYCONFIG_PATH_ACTIVE;
            path.sourceInfo.Anonymous.modeInfoIdx = self.modes.len() as u32;
            self.modes.push(source);
            path.targetInfo.Anonymous.modeInfoIdx = self.modes.len() as u32;
            self.modes.push(target_mode);
            self.paths.push(path);
            return true;
        }
        log::warn(&format!("No free output for display {}", target.1));
        false
    }

    /// Turns on more displays without saving the result as the user's layout.
    fn extended_with(&self, all_paths: &[DISPLAYCONFIG_PATH_INFO], targets: &BTreeSet<Key>) -> bool {
        let mut layout = self.clone();
        targets.iter().all(|target| layout.append(all_paths, *target)) && layout.apply(false)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        fn raw<T>(items: &[T]) -> &[u8] {
            // Plain C structures without pointers.
            unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), std::mem::size_of_val(items)) }
        }
        let mut bytes = LAYOUT_MAGIC.to_vec();
        bytes.extend((self.paths.len() as u32).to_le_bytes());
        bytes.extend((self.modes.len() as u32).to_le_bytes());
        bytes.extend(raw(&self.paths));
        bytes.extend(raw(&self.modes));
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Layout> {
        fn items<T: Copy>(bytes: &[u8], count: usize) -> Option<(Vec<T>, &[u8])> {
            let size = count.checked_mul(std::mem::size_of::<T>())?;
            if bytes.len() < size {
                return None;
            }
            let items = (0..count)
                .map(|i| unsafe { bytes.as_ptr().add(i * std::mem::size_of::<T>()).cast::<T>().read_unaligned() })
                .collect();
            Some((items, &bytes[size..]))
        }
        let rest = bytes.strip_prefix(LAYOUT_MAGIC.as_slice())?;
        if rest.len() < 8 {
            return None;
        }
        let path_count = u32::from_le_bytes(rest[0..4].try_into().ok()?) as usize;
        let mode_count = u32::from_le_bytes(rest[4..8].try_into().ok()?) as usize;
        if path_count == 0 || path_count > 64 || mode_count > 128 {
            return None;
        }
        let (paths, rest) = items::<DISPLAYCONFIG_PATH_INFO>(&rest[8..], path_count)?;
        let (modes, rest) = items::<DISPLAYCONFIG_MODE_INFO>(rest, mode_count)?;
        rest.is_empty().then_some(Layout { paths, modes })
    }
}

fn target_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<DISPLAYCONFIG_TARGET_DEVICE_NAME> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    name.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    name.header.adapterId = path.targetInfo.adapterId;
    name.header.id = path.targetInfo.id;
    (unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } == 0).then_some(name)
}

fn preferred_mode(path: &DISPLAYCONFIG_PATH_INFO) -> Option<DISPLAYCONFIG_TARGET_PREFERRED_MODE> {
    let mut mode = DISPLAYCONFIG_TARGET_PREFERRED_MODE::default();
    mode.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE;
    mode.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_PREFERRED_MODE>() as u32;
    mode.header.adapterId = path.targetInfo.adapterId;
    mode.header.id = path.targetInfo.id;
    (unsafe { DisplayConfigGetDeviceInfo(&mut mode.header) } == 0).then_some(mode)
}

fn device_path(path: &DISPLAYCONFIG_PATH_INFO) -> String {
    target_name(path).map(|name| from_wide(&name.monitorDevicePath)).unwrap_or_default()
}

/// Device path, adapter and target id of every display that is on.
pub fn active_targets() -> Vec<(String, LUID, u32)> {
    let paths = Layout::current().paths;
    paths.iter().map(|path| (device_path(path), path.targetInfo.adapterId, path.targetInfo.id)).collect()
}

/// The name the display gives itself, empty when it has none.
pub fn name(monitor_path: &str) -> Option<String> {
    let paths = Layout::query(QDC_ALL_PATHS).paths;
    paths
        .iter()
        .filter_map(target_name)
        .find(|name| from_wide(&name.monitorDevicePath).eq_ignore_ascii_case(monitor_path))
        .map(|name| from_wide(&name.monitorFriendlyDeviceName))
}

fn connection_name(technology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> &'static str {
    match technology {
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => "HDMI",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL => "DisplayPort",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL => "USB-C",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => "DVI",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 => "VGA",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST => "Miracast",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS => "Built-in",
        _ => "",
    }
}

const UNKNOWN_NAME: &str = "Generic Monitor";

fn or_unknown(name: String) -> String {
    if name.is_empty() { UNKNOWN_NAME.into() } else { name }
}

/// The displays that Windows knows about now.
pub fn connected() -> Vec<Display> {
    // Windows numbers the displays that are on in the order of this list.
    let active = Layout::current().paths;
    let numbered = active.iter().zip(1..).map(|(path, number)| (path, Some(number)));
    let all = Layout::query(QDC_ALL_PATHS).paths;
    let mut displays: Vec<Display> = Vec::new();
    for (path, number) in numbered.chain(all.iter().map(|path| (path, None))) {
        if !path.targetInfo.targetAvailable.as_bool() {
            continue;
        }
        let Some(name) = target_name(path) else { continue };
        let device_path = from_wide(&name.monitorDevicePath);
        if device_path.is_empty() || displays.iter().any(|known| known.device_path.eq_ignore_ascii_case(&device_path)) {
            continue;
        }
        displays.push(Display {
            name: or_unknown(from_wide(&name.monitorFriendlyDeviceName)),
            connection: connection_name(name.outputTechnology).into(),
            number,
            connected: true,
            active: number.is_some(),
            modes: supported_modes(path, &device_path),
            device_path,
        });
    }
    displays
}

/// What Windows still knows about a display that was connected once.
pub fn remembered(device_path: &str) -> Display {
    let edid = read_edid(device_path);
    Display {
        device_path: device_path.into(),
        name: or_unknown(edid::name(&edid)),
        modes: edid::modes(&edid),
        ..Display::default()
    }
}

/// The name Windows' older display functions use, such as `\\.\DISPLAY1`.
fn gdi_name(monitor_path: &str) -> Option<Vec<u16>> {
    unsafe {
        let mut adapter = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        let mut adapter_index = 0;
        while EnumDisplayDevicesW(PCWSTR::null(), adapter_index, &mut adapter, 0).as_bool() {
            adapter_index += 1;
            if adapter.StateFlags.contains(DISPLAY_DEVICE_MIRRORING_DRIVER) {
                continue;
            }
            let mut monitor =
                DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let mut monitor_index = 0;
            while EnumDisplayDevicesW(
                PCWSTR(adapter.DeviceName.as_ptr()),
                monitor_index,
                &mut monitor,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
            .as_bool()
            {
                monitor_index += 1;
                if from_wide(&monitor.DeviceID).eq_ignore_ascii_case(monitor_path) {
                    let mut name = adapter.DeviceName.to_vec();
                    name.push(0);
                    return Some(name);
                }
            }
        }
    }
    None
}

fn read_edid(monitor_path: &str) -> Vec<u8> {
    // \\?\DISPLAY#GSM5B09#5&2f8a&0&UID4352#{guid}
    let trimmed = monitor_path.trim_start_matches(r"\\?\");
    let parts: Vec<&str> = trimmed.split('#').filter(|part| !part.is_empty()).collect();
    if parts.len() < 3 {
        return Vec::new();
    }
    let key = format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{}\{}\Device Parameters", parts[1], parts[2]);
    registry::read_binary(HKEY_LOCAL_MACHINE, &key, "EDID").unwrap_or_default()
}

fn rounded_refresh(frequency: DISPLAYCONFIG_RATIONAL) -> u32 {
    if frequency.Denominator == 0 {
        return 0;
    }
    (frequency.Numerator + frequency.Denominator / 2) / frequency.Denominator
}

fn supported_modes(path: &DISPLAYCONFIG_PATH_INFO, monitor_path: &str) -> Vec<edid::Mode> {
    // The EDID fills in what Windows leaves out for displays that are off.
    let mut modes = edid::modes(&read_edid(monitor_path));

    if let Some(name) = gdi_name(monitor_path) {
        let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        let mut index = 0;
        while unsafe {
            EnumDisplaySettingsExW(PCWSTR(name.as_ptr()), ENUM_DISPLAY_SETTINGS_MODE(index), &mut mode, ENUM_DISPLAY_SETTINGS_FLAGS(0))
        }
        .as_bool()
        {
            index += 1;
            let interlaced = unsafe { mode.Anonymous2.dmDisplayFlags } & DISPLAY_FLAG_INTERLACED != 0;
            if mode.dmBitsPerPel == 32 && !interlaced {
                modes.push((mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency));
            }
        }
    }

    if let Some(preferred) = preferred_mode(path) {
        let refresh = rounded_refresh(preferred.targetMode.targetVideoSignalInfo.vSyncFreq);
        modes.push((preferred.width, preferred.height, if refresh == 0 { 60 } else { refresh }));
    }
    modes
}

fn usable_targets(active: &Layout, wanted: &BTreeSet<Key>) -> BTreeSet<Key> {
    active
        .paths
        .iter()
        .filter(|path| path.targetInfo.targetAvailable.as_bool())
        .map(target_key)
        .filter(|key| wanted.contains(key))
        .collect()
}

fn wait_for_connected(expected: usize, is_wanted: impl Fn(&DISPLAYCONFIG_PATH_INFO) -> bool) -> BTreeSet<Key> {
    let started = Instant::now();
    loop {
        let connected: BTreeSet<Key> = Layout::query(QDC_ALL_PATHS)
            .paths
            .iter()
            .filter(|path| path.targetInfo.targetAvailable.as_bool() && is_wanted(path))
            .map(target_key)
            .collect();
        if connected.len() >= expected {
            return connected;
        }
        if started.elapsed() > CONNECT_TIMEOUT {
            log::warn(&format!("Only {} of {expected} requested displays are connected", connected.len()));
            return connected;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_active(wanted: &BTreeSet<Key>, stable_for: Duration) -> BTreeSet<Key> {
    let started = Instant::now();
    let mut last_in_layout = started;
    let mut stable_since: Option<Instant> = None;
    loop {
        let layout = Layout::current();
        let in_layout: BTreeSet<Key> = layout.paths.iter().map(target_key).collect();
        let active = usable_targets(&layout, wanted);
        let waited = started.elapsed();
        if in_layout.is_superset(wanted) {
            last_in_layout = Instant::now();
        }
        if active.len() == wanted.len() {
            if stable_since.get_or_insert_with(Instant::now).elapsed() >= stable_for {
                log::info(&format!("The displays are on after {} ms", waited.as_millis()));
                return active;
            }
        } else {
            stable_since = None;
            let dropped = last_in_layout.elapsed() >= DROPPED_AFTER;
            if dropped || waited >= ACTIVATION_TIMEOUT {
                log::warn(&format!(
                    "{} of {} displays are on after {} ms, {}",
                    active.len(),
                    wanted.len(),
                    waited.as_millis(),
                    if dropped { "Windows dropped the rest" } else { "the rest has no signal" }
                ));
                return active;
            }
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// Turns the wanted displays on next to whatever is on now, so there is never
/// a moment without a working screen.
fn activate_alongside_current(wanted: &BTreeSet<Key>) -> BTreeSet<Key> {
    let current = Layout::current();
    let already_active = usable_targets(&current, wanted);
    let missing: BTreeSet<Key> = wanted.difference(&already_active).copied().collect();
    if missing.is_empty() {
        return already_active;
    }
    // A display can be in the layout without a signal. It is added anew,
    // because Windows takes each display only once.
    let others: BTreeSet<Key> = current.paths.iter().map(target_key).filter(|key| !missing.contains(key)).collect();
    let current = current.only_targets(&others);

    let all_paths = Layout::query(QDC_ALL_PATHS).paths;
    if current.extended_with(&all_paths, &missing) {
        return wait_for_active(wanted, STABLE_ACTIVE);
    }
    if current.is_empty() {
        return already_active;
    }

    // The graphics card may be unable to drive every display at once. Keep
    // only what is needed.
    let mut kept = already_active.clone();
    if kept.is_empty() {
        kept.extend(current.primary_target());
    }
    let reduced = current.only_targets(&kept);
    if reduced.extended_with(&all_paths, &missing) {
        return wait_for_active(wanted, STABLE_ACTIVE);
    }
    for target in &missing {
        if reduced.extended_with(&all_paths, &BTreeSet::from([*target])) {
            let mut expected = already_active.clone();
            expected.insert(*target);
            return wait_for_active(&expected, STABLE_ACTIVE);
        }
    }

    log::warn("Could not turn on the requested displays next to the current ones");
    already_active
}

/// Leaves only `targets` on. The first one becomes the main display.
fn set_only(targets: &[GameDisplay], previously_active: &BTreeSet<Key>) -> DisplaySwitch {
    let all = Layout::query(QDC_ALL_PATHS);
    let mut layout = Layout::default();
    let mut matched = vec![false; targets.len()];
    let mut sources: Vec<(usize, bool)> = Vec::new(); // source mode index, newly turned on
    let mut primary_source: Option<usize> = None;

    for path in &all.paths {
        if path.flags & DISPLAYCONFIG_PATH_ACTIVE == 0 {
            continue;
        }
        let (source, target) = (source_index(path), target_index(path));
        if source >= all.modes.len() || target >= all.modes.len() {
            continue;
        }
        let device = device_path(path);
        let Some(index) = targets
            .iter()
            .enumerate()
            .position(|(i, t)| !matched[i] && t.device_path.eq_ignore_ascii_case(&device))
        else {
            continue;
        };
        matched[index] = true;

        // The modes are kept as they are. A custom resolution is applied
        // afterwards, which lets Windows work out the signal timing.
        let mut path = *path;
        path.flags = DISPLAYCONFIG_PATH_ACTIVE;
        let source_slot = layout.modes.len();
        path.sourceInfo.Anonymous.modeInfoIdx = source_slot as u32;
        layout.modes.push(all.modes[source]);
        path.targetInfo.Anonymous.modeInfoIdx = layout.modes.len() as u32;
        layout.modes.push(all.modes[target]);

        sources.push((source_slot, !previously_active.contains(&target_key(&path))));
        if index == 0 {
            primary_source = Some(source_slot);
        }
        layout.paths.push(path);
    }

    if layout.paths.is_empty() {
        log::warn("None of the requested displays is on");
        return DisplaySwitch::Waiting;
    }
    for (target, matched) in targets.iter().zip(&matched) {
        if !matched {
            log::warn(&format!("A requested display is not on: {}", target.device_path));
        }
    }

    unsafe {
        let mut next_x = sources
            .iter()
            .filter(|(_, new)| !new)
            .map(|(slot, _)| {
                let mode = layout.modes[*slot].Anonymous.sourceMode;
                mode.position.x + mode.width as i32
            })
            .max()
            .unwrap_or(0);
        for (slot, _) in sources.iter().filter(|(_, new)| *new) {
            let mode = &mut layout.modes[*slot].Anonymous.sourceMode;
            mode.position = POINTL { x: next_x, y: 0 };
            next_x += mode.width as i32;
        }

        let primary = primary_source.unwrap_or(sources[0].0);
        let origin = layout.modes[primary].Anonymous.sourceMode.position;
        if origin.x != 0 || origin.y != 0 {
            for (slot, _) in &sources {
                let mode = &mut layout.modes[*slot].Anonymous.sourceMode;
                mode.position.x -= origin.x;
                mode.position.y -= origin.y;
            }
        }
    }

    if !layout.apply(true) {
        DisplaySwitch::Waiting
    } else if apply_custom_modes(targets) {
        DisplaySwitch::Done
    } else {
        DisplaySwitch::ModeRefused
    }
}

/// False when Windows refused one of the modes.
fn apply_custom_modes(targets: &[GameDisplay]) -> bool {
    let mut any = false;
    let mut accepted = true;
    for target in targets.iter().filter(|target| target.has_mode()) {
        let Some(name) = gdi_name(&target.device_path) else {
            log::warn(&format!("Custom resolution skipped, display not found: {}", target.device_path));
            continue;
        };
        let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        unsafe {
            if !EnumDisplaySettingsExW(PCWSTR(name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode, ENUM_DISPLAY_SETTINGS_FLAGS(0)).as_bool() {
                continue;
            }
            mode.dmPelsWidth = target.width;
            mode.dmPelsHeight = target.height;
            mode.dmDisplayFrequency = target.refresh_rate;
            mode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
            let result = ChangeDisplaySettingsExW(
                PCWSTR(name.as_ptr()),
                Some(&mode),
                None,
                CDS_UPDATEREGISTRY | CDS_NORESET,
                None,
            );
            if result == DISP_CHANGE_SUCCESSFUL {
                any = true;
                log::info(&format!(
                    "Resolution {}x{} at {} Hz set for {}",
                    target.width, target.height, target.refresh_rate, target.device_path
                ));
            } else {
                accepted = false;
                log::warn(&format!(
                    "Windows refused {}x{} at {} Hz for {} (error {})",
                    target.width, target.height, target.refresh_rate, target.device_path, result.0
                ));
            }
        }
    }
    if any {
        unsafe {
            ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None);
        }
    }
    accepted
}

pub fn switch_to(targets: &[GameDisplay]) -> DisplaySwitch {
    let wanted_paths: Vec<String> = targets.iter().map(|t| t.device_path.to_lowercase()).collect();
    let connected = wait_for_connected(wanted_paths.len(), |path| {
        wanted_paths.contains(&device_path(path).to_lowercase())
    });
    if connected.is_empty() {
        return DisplaySwitch::Waiting;
    }

    let previously_active = usable_targets(&Layout::current(), &connected);
    let active = activate_alongside_current(&connected);
    if active.is_empty() {
        return DisplaySwitch::Waiting;
    }
    if active.len() < connected.len() {
        // Turning off the other displays may free the graphics card for the rest.
        if set_only(targets, &previously_active) == DisplaySwitch::Waiting
            || activate_alongside_current(&connected).len() < connected.len()
        {
            return DisplaySwitch::Waiting;
        }
    }
    set_only(targets, &previously_active)
}

pub fn restore(layout: &Layout) -> bool {
    if layout.is_empty() {
        return false;
    }
    // Adapter ids change when Windows restarts. Displays that Windows no longer
    // knows under the saved id are not worth waiting for.
    let known: BTreeSet<Key> = Layout::query(QDC_ALL_PATHS).paths.iter().map(target_key).collect();
    let wanted: BTreeSet<Key> = layout.paths.iter().map(target_key).filter(|k| known.contains(k)).collect();
    if wanted.is_empty() {
        log::warn("The saved displays are unknown to Windows now. Turning on all displays instead");
        return extend_all();
    }

    let connected = wait_for_connected(wanted.len(), |path| wanted.contains(&target_key(path)));
    let saved = layout.only_targets(&connected);
    if connected.len() == wanted.len()
        && saved.apply(true)
        && wait_for_active(&connected, Duration::ZERO).len() == connected.len()
    {
        return true;
    }
    if activate_alongside_current(&connected).is_empty() {
        log::warn("None of the saved displays turned on. Keeping the current ones");
        return false;
    }
    saved.apply(true)
}

pub fn extend_all() -> bool {
    unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) == 0 }
}
