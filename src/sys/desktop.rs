use std::time::Duration;

use windows::core::GUID;

use super::{audio, display, hdr, input, media, network, night_light, power, process, registry, shell, window};
use crate::engine::{AudioDevice, AudioRole, DisplaySwitch, HdrStatus, System, WindowId};
use crate::log;
use crate::settings::GameDisplay;

const STEAM: [&str; 2] = ["steamwebhelper.exe", "steam.exe"];

pub struct Desktop;

impl System for Desktop {
    type AudioWatcher = audio::Watcher;

    fn init_thread(&self) {
        audio::init_thread();
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn steam_language(&self) -> Option<String> {
        registry::steam_language()
    }

    fn user_locale(&self) -> String {
        window::user_locale()
    }

    fn find_window(&self, matches: &dyn Fn(WindowId, &str) -> bool) -> Option<WindowId> {
        window::find(matches)
    }

    fn window_exists(&self, id: WindowId) -> bool {
        window::exists(id)
    }

    fn window_program(&self, id: WindowId) -> Option<String> {
        window::program(id)
    }

    fn move_to_primary(&self, id: WindowId) {
        window::move_to_primary(id);
    }

    fn click_steam_window(&self, id: WindowId) -> bool {
        let is_steam = window::program(id).is_some_and(|program| STEAM.iter().any(|name| program.eq_ignore_ascii_case(name)));
        let clicked = is_steam && input::click_window(id);
        if !clicked {
            log::info("Left the intro alone: Steam's window is not in front");
        }
        clicked
    }

    fn close_big_picture(&self) {
        log::info("Closing Big Picture");
        shell::open("steam://close/bigpicture");
    }

    fn sunshine_is_streaming(&self) -> bool {
        network::sunshine_is_streaming()
    }

    fn discord_running(&self) -> bool {
        process::discord_running()
    }

    fn close_discord(&self) -> bool {
        process::close_discord()
    }

    fn start_discord(&self) -> bool {
        process::start_discord()
    }

    fn night_light_enabled(&self) -> bool {
        night_light::enabled()
    }

    fn set_night_light(&self, enabled: bool) -> bool {
        night_light::set(enabled)
    }

    fn power_plan(&self) -> Option<u128> {
        power::active_plan().map(|plan| plan.to_u128())
    }

    fn set_power_plan(&self, plan: u128) -> bool {
        power::set_plan(&GUID::from_u128(plan))
    }

    fn pause_media(&self) {
        media::pause();
    }

    fn send_hotkey(&self, hotkey: &str) -> bool {
        input::send_hotkey(hotkey)
    }

    fn playback_devices(&self) -> Vec<AudioDevice> {
        audio::list()
    }

    fn default_playback_device(&self, role: AudioRole) -> Option<String> {
        audio::default_id(role)
    }

    fn set_default_playback_device(&self, id: &str, roles: &[AudioRole]) -> bool {
        audio::set_default(id, roles)
    }

    fn watch_playback_devices(&self, on_active: Box<dyn Fn() + Send + Sync>) -> Option<audio::Watcher> {
        audio::Watcher::start(on_active)
    }

    fn display_layout(&self) -> Option<Vec<u8>> {
        let layout = display::Layout::current();
        (!layout.is_empty()).then(|| layout.to_bytes())
    }

    fn switch_displays(&self, displays: &[GameDisplay]) -> DisplaySwitch {
        display::switch_to(displays)
    }

    fn restore_displays(&self, layout: &[u8]) -> bool {
        display::Layout::from_bytes(layout).is_some_and(|layout| display::restore(&layout))
    }

    fn extend_displays(&self) {
        display::extend_all();
    }

    fn display_name(&self, device_path: &str) -> Option<String> {
        display::name(device_path)
    }

    fn hdr_displays(&self) -> Vec<(String, HdrStatus)> {
        hdr::displays()
    }

    fn set_hdr(&self, device_path: &str, enabled: bool) -> bool {
        hdr::set(device_path, enabled)
    }
}
