//! The Hotkeys page.

use std::cell::{Cell, RefCell};

use windows::core::{Interface, Result, HSTRING};

use super::{boxed, find, handle_event, load, on_click, root_element, visible};
use crate::hotkey::{self, vk, Hotkey};
use crate::l10n::{tr, tr_in};
use crate::settings::Settings;
use crate::sys::input;
use crate::winui::Microsoft::UI::Xaml::Controls::Primitives::ButtonBase;
use crate::winui::Microsoft::UI::Xaml::Controls::{Button, InfoBar, StackPanel};
use crate::winui::Microsoft::UI::Xaml::{FrameworkElement, UIElement};
use crate::{app, shortcut, tray, xaml};

/// What is waiting for a key combination.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Recording {
    Shortcut,
    Game,
    Desktop,
}

thread_local! {
    static RECORDING: Cell<Option<Recording>> = const { Cell::new(None) };
    /// The combination that was refused because another app uses it.
    static TAKEN: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn reset() {
    set_recording(None);
}

pub fn connect() -> Result<()> {
    on_click("SetShortcut", || record(Recording::Shortcut))?;
    on_click("AddGameHotkey", || record(Recording::Game))?;
    on_click("AddDesktopHotkey", || record(Recording::Desktop))?;
    root_element()?
        .PreviewKeyDown(|_, arguments| {
            handle_event(|| {
                let Some(recording) = RECORDING.get() else { return Ok(()) };
                let arguments = arguments.ok()?;
                arguments.SetHandled(true)?;
                if recording == Recording::Shortcut {
                    return Ok(()); // arrives in `shortcut_recorded`
                }
                let key = arguments.Key()?.0 as u16;
                let down = |codes: &[u16]| codes.iter().any(|code| input::is_down(*code));
                let combination = hotkey::format(
                    down(&[vk::CONTROL]),
                    down(&[vk::MENU]),
                    down(&[vk::SHIFT]),
                    down(&[vk::LWIN, vk::RWIN]),
                    key,
                );
                key_recorded(recording, key, combination)
            })
        })?
        .into_token();
    Ok(())
}

fn list_of(settings: &mut Settings, recording: Recording) -> Option<&mut Vec<String>> {
    match recording {
        Recording::Shortcut => None,
        Recording::Game => Some(&mut settings.game_hotkeys),
        Recording::Desktop => Some(&mut settings.desktop_hotkeys),
    }
}

pub fn refresh() -> Result<()> {
    refresh_shortcut()?;
    let mut settings = app::settings();
    let groups = [
        (Recording::Game, "GameHotkeysDescription", "GameHotkeysRows", "AddGameHotkey"),
        (Recording::Desktop, "DesktopHotkeysDescription", "DesktopHotkeysRows", "AddDesktopHotkey"),
    ];
    for (kind, none, rows, button) in groups {
        let children = find::<StackPanel>(rows)?.Children()?;
        children.Clear()?;
        let hotkeys = list_of(&mut settings, kind).cloned().unwrap_or_default();
        find::<UIElement>(none)?.SetVisibility(visible(hotkeys.is_empty()))?;
        for text in hotkeys {
            let row: FrameworkElement = load(&xaml::hotkey_row())?;
            show_keys(&row, &text)?;
            on_remove(&row, move |settings| {
                if let Some(list) = list_of(settings, kind) {
                    list.retain(|hotkey| *hotkey != text);
                }
            })?;
            children.Append(&row.cast::<UIElement>()?)?;
        }
        let label = if RECORDING.get() == Some(kind) { tr("Press a shortcut or Esc to cancel") } else { tr_in("hotkey", "Add") };
        find::<Button>(button)?.SetContent(&boxed(label)?)?;
    }
    Ok(())
}

fn show_keys(row: &FrameworkElement, hotkey: &str) -> Result<()> {
    let keys = row.FindName(&HSTRING::from("Keys"))?.cast::<StackPanel>()?.Children()?;
    for key in hotkey::parts(hotkey) {
        keys.Append(&load::<UIElement>(&xaml::key(&key))?)?;
    }
    Ok(())
}

fn on_remove(row: &FrameworkElement, remove: impl Fn(&mut Settings) + Send + Sync + 'static) -> Result<()> {
    row.FindName(&HSTRING::from("Remove"))?
        .cast::<ButtonBase>()?
        .Click(move |_, _| {
            app::change_settings(&remove);
            handle_event(refresh)
        })?
        .into_token();
    Ok(())
}

fn refresh_shortcut() -> Result<()> {
    let shortcut = app::settings().return_shortcut;
    let children = find::<StackPanel>("Shortcut")?.Children()?;
    children.Clear()?;
    if !shortcut.is_empty() {
        let row: FrameworkElement = load(&xaml::shortcut_keys())?;
        show_keys(&row, &shortcut)?;
        on_remove(&row, |settings| settings.return_shortcut.clear())?;
        children.Append(&row.cast::<UIElement>()?)?;
    }
    let button: Button = find("SetShortcut")?;
    let recording = RECORDING.get() == Some(Recording::Shortcut);
    button.SetContent(&boxed(if recording { tr("Press a shortcut or Esc to cancel") } else { tr("Set shortcut") })?)?;
    button.SetVisibility(visible(shortcut.is_empty()))?;

    let error: InfoBar = find("ShortcutError")?;
    let taken = TAKEN.with_borrow(Clone::clone);
    if let Some(keys) = &taken {
        let text = tr("Another app uses {keys}. Choose a different shortcut.").replace("{keys}", keys);
        error.SetMessage(&HSTRING::from(text))?;
    }
    error.SetIsOpen(taken.is_some())
}

pub fn shortcut_taken(shortcut: Option<String>) {
    TAKEN.set(shortcut);
}

fn set_recording(recording: Option<Recording>) {
    RECORDING.set(recording);
    shortcut::record(recording == Some(Recording::Shortcut));
}

fn record(recording: Recording) -> Result<()> {
    TAKEN.set(None);
    set_recording(if RECORDING.get() == Some(recording) { None } else { Some(recording) });
    refresh()
}

pub fn recording_cancelled() -> Result<()> {
    if RECORDING.get().is_some() {
        set_recording(None);
        refresh()?;
    }
    Ok(())
}

pub fn shortcut_recorded(value: usize) -> Result<()> {
    if RECORDING.get() != Some(Recording::Shortcut) {
        return Ok(());
    }
    let (key, combination) = hotkey::unpack(value);
    key_recorded(Recording::Shortcut, key, combination)
}

fn key_recorded(recording: Recording, key: u16, combination: Option<String>) -> Result<()> {
    if key == vk::ESCAPE {
        return recording_cancelled();
    }
    let Some(combination) = combination else { return Ok(()) };
    if recording == Recording::Shortcut {
        if !Hotkey::parse(&combination).is_some_and(|hotkey| hotkey.can_be_global()) {
            return Ok(());
        }
        if tray::set_shortcut(&combination) {
            app::change_settings(|settings| settings.return_shortcut = combination);
        } else {
            TAKEN.set(Some(combination));
        }
    } else {
        app::change_settings(|settings| {
            if let Some(list) = list_of(settings, recording).filter(|list| !list.contains(&combination)) {
                list.push(combination);
            }
        });
    }
    set_recording(None);
    refresh()
}
