use std::cell::RefCell;

use windows::core::{Ref, Result, HSTRING};
use windows::Foundation::PropertyValue;
use windows_future::{AsyncOperationCompletedHandler, AsyncStatus, IAsyncOperation};

use super::{boxed, display_rows, find, handle_change, handle_event, hotkeys, on_click, sender, visible, while_loading};
use crate::app::Notices;
use crate::engine::AudioDevice;
use crate::l10n::{tr, tr_in, LANGUAGES};
use crate::settings::{GameWindow, Settings};
use crate::sys::{audio, process, registry, shell};
use crate::update::{self, State as UpdateState};
use crate::winui::Microsoft::UI::Xaml::Controls::{
    Button, ComboBox, ContentDialog, ContentDialogButton, ContentDialogResult, Control, FontIcon, InfoBar, NumberBox,
    PasswordBox, TextBlock, TextBox, ToggleSwitch,
};
use crate::winui::Microsoft::UI::Xaml::UIElement;
use crate::{app, engine, mqtt, report, xaml};

const TLS_HELP: &str = "https://github.com/home-assistant/addons/blob/master/mosquitto/DOCS.md#option-certfile";

fn changed(apply: impl FnOnce(&mut Settings)) -> Result<()> {
    app::change_settings(apply);
    sync()
}

fn on_toggle(name: &str, apply: fn(&mut Settings, bool)) -> Result<()> {
    find::<ToggleSwitch>(name)?
        .Toggled(move |control, _| {
            handle_change(|| {
                let on = sender::<ToggleSwitch>(&control)?.IsOn()?;
                changed(|settings| apply(settings, on))
            })
        })?
        .into_token();
    Ok(())
}

/// Commands without encryption have to be allowed first.
fn on_toggle_with_consent(name: &str, apply: fn(&mut Settings, bool)) -> Result<()> {
    find::<ToggleSwitch>(name)?
        .Toggled(move |control, _| {
            handle_change(|| {
                let on = sender::<ToggleSwitch>(&control)?.IsOn()?;
                let mut after = app::settings();
                apply(&mut after, on);
                if !after.mqtt_commands || after.mqtt_tls {
                    return changed(|settings| apply(settings, on));
                }
                ask(
                    tr("Allow commands without encryption?"),
                    tr("Someone on your network could read the broker password and turn game mode on or off on this PC."),
                    tr("Allow"),
                    move |allowed| {
                        if allowed {
                            app::change_settings(|settings| apply(settings, on));
                        }
                        show_toggles()?;
                        sync()
                    },
                )
            })
        })?
        .into_token();
    Ok(())
}

fn on_text(name: &str, apply: fn(&mut Settings, String)) -> Result<()> {
    find::<TextBox>(name)?
        .TextChanged(move |control, _| {
            handle_change(|| {
                let text = sender::<TextBox>(&control)?.Text()?.to_string_lossy();
                changed(|settings| apply(settings, text))
            })
        })?
        .into_token();
    Ok(())
}

fn on_selection(name: &str, action: fn(i32) -> Result<()>) -> Result<()> {
    find::<ComboBox>(name)?
        .SelectionChanged(move |control, _| {
            handle_change(|| match sender::<ComboBox>(&control)?.SelectedIndex()? {
                // Nothing is selected for a moment while a list is filled.
                index if index < 0 => Ok(()),
                index => action(index),
            })
        })?
        .into_token();
    Ok(())
}

pub fn connect() -> Result<()> {
    on_click("ToggleMode", || {
        app::toggle_game_mode();
        Ok(())
    })?;
    on_selection("GameWindow", |index| changed(|settings| settings.game_window = GameWindow::from_index(index)))?;
    on_text("CustomTitle", |settings, text| settings.custom_window_title = text)?;
    on_toggle("SkipIntro", |settings, on| settings.skip_intro = on)?;
    on_toggle("StayOnDesktop", |settings, on| settings.stay_on_desktop_while_streaming = on)?;
    find::<ToggleSwitch>("StartWithWindows")?
        .Toggled(|control, _| {
            handle_change(|| {
                registry::set_start_with_windows(sender::<ToggleSwitch>(&control)?.IsOn()?);
                Ok(())
            })
        })?
        .into_token();
    on_selection("AppLanguage", |index| {
        let language = usize::try_from(index - 1).ok().and_then(|index| LANGUAGES.get(index));
        let code = language.map(|language| language.code).unwrap_or_default();
        changed(|settings| settings.language = code.into())
    })?;
    on_click("UpdateButton", || {
        match update::state() {
            UpdateState::Available(_) | UpdateState::InstallFailed(_) | UpdateState::NotGenuine(_) => update::install(),
            _ => update::check(),
        }
        Ok(())
    })?;
    on_click("ResetButton", confirm_reset)?;
    on_click("ReportButton", || {
        shell::open(&report::url(&registry::windows_version(), &app::settings(), &app::displays()));
        Ok(())
    })?;

    on_toggle("SwitchAudio", |settings, on| settings.switch_audio = on)?;
    on_selection("GameAudio", |index| {
        let id = audio_id(index);
        changed(|settings| settings.game_audio_device = id)
    })?;
    on_selection("DesktopAudio", |index| {
        let id = audio_id(index);
        changed(|settings| settings.desktop_audio_device = id)
    })?;

    on_toggle("SwitchDisplays", |settings, on| settings.switch_displays = on)?;

    on_toggle("Hdr", |settings, on| settings.hdr = on)?;
    on_toggle("NightLight", |settings, on| settings.night_light_off = on)?;
    on_toggle("PowerPlan", |settings, on| settings.performance_power_plan = on)?;
    on_toggle("PauseMedia", |settings, on| settings.pause_media = on)?;
    on_toggle("CloseDiscord", |settings, on| settings.close_discord = on)?;

    hotkeys::connect()?;

    on_toggle("MqttEnabled", |settings, on| settings.mqtt_enabled = on)?;
    on_toggle_with_consent("MqttTls", |settings, on| settings.mqtt_tls = on)?;
    on_toggle_with_consent("MqttCommands", |settings, on| settings.mqtt_commands = on)?;
    on_click("TlsHelp", || {
        shell::open(TLS_HELP);
        Ok(())
    })?;
    on_text("MqttHost", |settings, text| settings.mqtt_host = text)?;
    on_text("MqttUser", |settings, text| settings.mqtt_username = text)?;
    on_text("MqttEntity", |settings, text| settings.mqtt_entity_name = text)?;
    on_text("MqttBaseTopic", |settings, text| settings.mqtt_base_topic = text)?;
    on_text("MqttDiscovery", |settings, text| settings.mqtt_discovery_prefix = text)?;
    find::<PasswordBox>("MqttPassword")?
        .PasswordChanged(|control, _| {
            handle_change(|| {
                let password = sender::<PasswordBox>(&control)?.Password()?.to_string_lossy();
                changed(|settings| settings.mqtt_password = password)
            })
        })?
        .into_token();
    find::<NumberBox>("MqttPort")?
        .ValueChanged(|control, _| {
            handle_change(|| {
                // An empty box is not a number and means the usual port.
                let value = control.ok()?.Value()?;
                let port = (1.0..=65535.0).contains(&value).then_some(value as u16);
                changed(|settings| settings.mqtt_port = port)
            })
        })?
        .into_token();
    on_click("MqttTest", || {
        app::test_mqtt();
        Ok(())
    })?;
    Ok(())
}

pub fn refresh_all() -> Result<()> {
    let settings = app::settings();
    while_loading(|| {
        find::<ComboBox>("GameWindow")?.SetSelectedIndex(settings.game_window.index())?;
        find::<TextBox>("CustomTitle")?.SetText(&HSTRING::from(&settings.custom_window_title))?;
        show_toggles()?;
        let texts = [
            ("MqttHost", &settings.mqtt_host),
            ("MqttUser", &settings.mqtt_username),
            ("MqttEntity", &settings.mqtt_entity_name),
            ("MqttBaseTopic", &settings.mqtt_base_topic),
            ("MqttDiscovery", &settings.mqtt_discovery_prefix),
        ];
        for (name, text) in texts {
            find::<TextBox>(name)?.SetText(&HSTRING::from(text))?;
        }
        find::<PasswordBox>("MqttPassword")?.SetPassword(&HSTRING::from(&settings.mqtt_password))?;

        let discord = process::discord_installed();
        find::<Control>("CloseDiscord")?.SetIsEnabled(discord)?;
        let discord_text = if discord { tr("If BigPictureTV closes Discord, it reopens it when you return to the desktop.") } else { tr("Discord is not installed") };
        find::<TextBlock>("DiscordDescription")?.SetText(&HSTRING::from(discord_text))?;
        fill_languages(&settings.language)
    })?;
    refresh_audio()?;
    display_rows::refresh()?;
    hotkeys::refresh()?;
    refresh_update()?;
    refresh_notices()?;
    sync()
}

fn show_toggles() -> Result<()> {
    let settings = app::settings();
    while_loading(|| {
        let toggles = [
            ("SkipIntro", settings.skip_intro),
            ("StayOnDesktop", settings.stay_on_desktop_while_streaming),
            ("StartWithWindows", registry::starts_with_windows()),
            ("SwitchAudio", settings.switch_audio),
            ("SwitchDisplays", settings.switch_displays),
            ("Hdr", settings.hdr),
            ("NightLight", settings.night_light_off),
            ("PowerPlan", settings.performance_power_plan),
            ("PauseMedia", settings.pause_media),
            ("CloseDiscord", settings.close_discord),
            ("MqttEnabled", settings.mqtt_enabled),
            ("MqttTls", settings.mqtt_tls),
            ("MqttCommands", settings.mqtt_commands),
        ];
        for (name, on) in toggles {
            find::<ToggleSwitch>(name)?.SetIsOn(on)?;
        }
        Ok(())
    })
}

fn fill_languages(chosen: &str) -> Result<()> {
    let list: ComboBox = find("AppLanguage")?;
    let items = list.Items()?;
    items.Clear()?;
    items.Append(&boxed(tr("Use Windows language"))?)?;
    for language in LANGUAGES {
        items.Append(&boxed(language.name)?)?;
    }
    let index = LANGUAGES.iter().position(|language| language.code == chosen).map(|index| index + 1).unwrap_or(0);
    list.SetSelectedIndex(index as i32)
}

fn sync() -> Result<()> {
    let settings = app::settings();
    find::<UIElement>("CustomTitle")?.SetVisibility(visible(settings.game_window == GameWindow::Custom))?;
    find::<Control>("SkipIntro")?.SetIsEnabled(settings.game_window == GameWindow::SteamBigPicture)?;
    for name in ["GameAudio", "DesktopAudio"] {
        find::<Control>(name)?.SetIsEnabled(settings.switch_audio)?;
    }
    for name in ["MqttHost", "MqttPort", "MqttTls", "MqttUser", "MqttPassword", "MqttEntity", "MqttBaseTopic", "MqttDiscovery", "MqttCommands"] {
        find::<Control>(name)?.SetIsEnabled(settings.mqtt_enabled)?;
    }
    while_loading(|| {
        // Follows the encryption until the user enters a port.
        let port = PropertyValue::CreateDouble(f64::from(settings.mqtt_port()))?;
        find::<NumberBox>("MqttPort")?.SetValue(&NumberBox::ValueProperty()?, &port)
    })?;
    refresh_mqtt_status()?;
    refresh_status()
}

pub fn refresh_status() -> Result<()> {
    let settings = app::settings();
    let game_mode = engine::in_game_mode();
    let (title, text, button, glyph) = if game_mode {
        (
            tr("Game mode"),
            tr("Your game settings are active.").to_string(),
            tr("Return to desktop"),
            "\u{E7FC}",
        )
    } else {
        let window = settings.custom_title().unwrap_or("Steam Big Picture").trim();
        let text = if window.is_empty() {
            tr("Game mode starts when you open the selected window.").to_string()
        } else {
            // TRANSLATORS: {window} is the name of a program, for example "Playnite".
            tr("Game mode starts when you open {window}.").replace("{window}", window)
        };
        (tr("Desktop mode"), text, tr("Try game mode"), "\u{E7F4}")
    };
    find::<TextBlock>("StatusHeader")?.SetText(&HSTRING::from(title))?;
    find::<TextBlock>("StatusDescription")?.SetText(&HSTRING::from(text))?;
    find::<FontIcon>("StatusIcon")?.SetGlyph(&HSTRING::from(glyph))?;
    find::<Button>("ToggleMode")?.SetContent(&boxed(button)?)?;
    Ok(())
}

thread_local! {
    /// The notices that were opened. Closed ones stay closed until something
    /// new happens.
    static SHOWN: RefCell<Notices> = const { RefCell::new(Notices::NONE) };
}

pub fn refresh_notices() -> Result<()> {
    let notices = app::notices();
    let shown = SHOWN.replace(notices.clone());
    let bars = [
        ("WaitingNotice", notices.displays_waiting, shown.displays_waiting),
        ("DisplaysNotice", notices.displays_kept, shown.displays_kept),
        ("ModeNotice", notices.mode_refused, shown.mode_refused),
        ("RestoringNotice", !notices.restoring.is_empty(), !shown.restoring.is_empty()),
    ];
    for (name, open, was_open) in bars {
        if open != was_open {
            find::<InfoBar>(name)?.SetIsOpen(open)?;
        }
    }
    if notices.restoring != shown.restoring {
        // TRANSLATORS: {items} is a list such as "audio output and Night Light".
        let text = tr("The previous session ended unexpectedly. Restoring: {items}.")
            .replace("{items}", &xaml::item_list(&notices.restoring));
        find::<InfoBar>("RestoringNotice")?.SetMessage(&HSTRING::from(text))?;
    }
    Ok(())
}

pub fn refresh_mqtt_status() -> Result<()> {
    let status = app::mqtt_status();
    let settings = app::settings();
    let can_test = settings.mqtt_enabled && !settings.mqtt_host.trim().is_empty() && status != mqtt::Status::Connecting;
    find::<Control>("MqttTest")?.SetIsEnabled(can_test)?;
    find::<UIElement>("MqttConnected")?.SetVisibility(visible(status == mqtt::Status::Connected))?;
    let mut text = match status {
        mqtt::Status::Disabled => tr_in("MQTT", "Turned off").to_string(),
        mqtt::Status::NoBroker => tr("Enter the MQTT broker address to connect.").to_string(),
        mqtt::Status::Connecting => tr("Connecting…").to_string(),
        mqtt::Status::Connected => tr("Connected").to_string(),
        mqtt::Status::Error(reason) => tr("Connection failed: {reason}").replace("{reason}", &reason.text(tr)),
    };
    if !app::password_kept() {
        text.push('\n');
        text.push_str(tr("Windows could not encrypt the password. You’ll need to enter it again the next time you start BigPictureTV."));
    }
    find::<TextBlock>("MqttStatus")?.SetText(&HSTRING::from(text))
}

pub fn refresh_update() -> Result<()> {
    find::<TextBlock>("AppVersion")?.SetText(&HSTRING::from(xaml::version_text()))?;
    let state = update::state();
    let text = match &state {
        UpdateState::Idle => tr("BigPictureTV checks for updates daily.").to_string(),
        UpdateState::Checking => tr("Checking for updates…").to_string(),
        UpdateState::UpToDate => tr("You have the latest version.").to_string(),
        UpdateState::Available(release) => tr("Version {version} is available").replace("{version}", &release.version),
        UpdateState::Downloading(release) => tr("Downloading version {version}…").replace("{version}", &release.version),
        UpdateState::CheckFailed => tr("Could not check for updates").to_string(),
        UpdateState::Limited => tr("Too many update checks. GitHub will allow the next one within an hour.").to_string(),
        UpdateState::InstallFailed(_) => tr("Could not install the update").to_string(),
        UpdateState::NotGenuine(release) => {
            tr("Could not verify the signature of update {new}. Your current version is still installed.")
                .replace("{new}", &release.version)
        }
    };
    let button = match &state {
        UpdateState::Available(_) | UpdateState::Downloading(_) => tr("Install update"),
        UpdateState::InstallFailed(_) | UpdateState::NotGenuine(_) => tr("Try again"),
        _ => tr("Check for updates"),
    };
    let busy = matches!(state, UpdateState::Checking | UpdateState::Downloading(_));
    find::<TextBlock>("UpdateDescription")?.SetText(&HSTRING::from(text))?;
    let control: Button = find("UpdateButton")?;
    control.SetContent(&boxed(button)?)?;
    control.SetIsEnabled(!busy)?;
    Ok(())
}

fn confirm_reset() -> Result<()> {
    ask(
        tr("Reset all settings?"),
        tr("This will replace your settings in every section with the defaults. You can’t undo this change."),
        tr("Reset"),
        |agreed| {
            if agreed {
                app::change_settings(|settings| *settings = Settings::default());
            }
            refresh_all()
        },
    )
}

/// Shows a question. Cancel is the default answer.
fn ask(title: &str, text: &str, agree: &str, answered: impl Fn(bool) -> Result<()> + Send + Sync + 'static) -> Result<()> {
    let dialog = ContentDialog::new()?;
    dialog.SetXamlRoot(&super::root_element()?.XamlRoot()?)?;
    dialog.SetTitle(&boxed(title)?)?;
    dialog.SetContent(&boxed(text)?)?;
    dialog.SetPrimaryButtonText(&HSTRING::from(agree))?;
    dialog.SetCloseButtonText(&HSTRING::from(tr("Cancel")))?;
    dialog.SetDefaultButton(ContentDialogButton::Close)?;
    dialog.ShowAsync()?.SetCompleted(&AsyncOperationCompletedHandler::new(
        move |operation: Ref<IAsyncOperation<ContentDialogResult>>, status| {
            if status == AsyncStatus::Completed {
                let agreed = operation.ok()?.GetResults()? == ContentDialogResult::Primary;
                handle_event(|| answered(agreed));
            }
            Ok(())
        },
    ))
}

thread_local! {
    /// The devices behind the items of the audio lists, after the first item.
    static AUDIO_DEVICES: RefCell<Vec<AudioDevice>> = const { RefCell::new(Vec::new()) };
}

/// Forgets the controls and what they showed, because the window is filled
/// anew or because the program ends.
pub fn reset() {
    hotkeys::reset();
    display_rows::reset();
    SHOWN.set(Notices::NONE);
    AUDIO_DEVICES.take();
}

fn audio_id(index: i32) -> String {
    if index <= 0 {
        return String::new();
    }
    AUDIO_DEVICES.with_borrow(|devices| devices.get(index as usize - 1).map(|device| device.id.clone()).unwrap_or_default())
}

pub fn refresh_audio() -> Result<()> {
    while_loading(fill_audio)
}

fn fill_audio() -> Result<()> {
    let settings = app::settings();
    let mut devices = audio::list();
    // A chosen device that is unplugged right now stays in the list.
    for id in [&settings.game_audio_device, &settings.desktop_audio_device] {
        if !id.is_empty() && !devices.iter().any(|device| &device.id == id) {
            devices.push(AudioDevice { id: id.clone(), name: tr("Disconnected device").to_string(), on_display: false });
        }
    }
    if !devices.is_empty() && AUDIO_DEVICES.with_borrow(|shown| *shown == devices) {
        return select_audio(&settings, &devices);
    }
    let lists = [
        ("GameAudio", tr("Automatic (TV via HDMI)")),
        ("DesktopAudio", tr("Previous audio devices")),
    ];
    for (name, first) in lists {
        let items = find::<ComboBox>(name)?.Items()?;
        items.Clear()?;
        items.Append(&boxed(first)?)?;
        for device in &devices {
            items.Append(&boxed(&device.name)?)?;
        }
    }
    select_audio(&settings, &devices)?;
    AUDIO_DEVICES.set(devices);
    Ok(())
}

fn select_audio(settings: &Settings, devices: &[AudioDevice]) -> Result<()> {
    let chosen = [("GameAudio", &settings.game_audio_device), ("DesktopAudio", &settings.desktop_audio_device)];
    for (name, id) in chosen {
        let index = devices.iter().position(|device| &device.id == id).map_or(0, |index| index + 1);
        find::<ComboBox>(name)?.SetSelectedIndex(index as i32)?;
    }
    Ok(())
}
