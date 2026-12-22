//! The list on the Display page: one row for each display.

use std::cell::RefCell;

use windows::core::{Interface, Result, HSTRING};

use super::{boxed, find, handle_change, load, sender, visible, while_loading};
use crate::displays::{self, Display};
use crate::l10n::tr;
use crate::settings::Settings;
use crate::winui::Microsoft::UI::Xaml::Controls::{CheckBox, ComboBox, StackPanel, TextBlock};
use crate::winui::Microsoft::UI::Xaml::{FrameworkElement, UIElement};
use crate::{app, xaml};

thread_local! {
    static ROWS: RefCell<Vec<DisplayRow>> = const { RefCell::new(Vec::new()) };
}

pub fn reset() {
    ROWS.take();
}

struct DisplayRow {
    display: Display,
    /// The sizes behind the items of the resolution list, after "Keep current".
    resolutions: Vec<(u32, u32)>,
    rates: Vec<u32>,
    element: FrameworkElement,
}

impl DisplayRow {
    fn new(display: Display) -> Result<Self> {
        let element: FrameworkElement = load(&xaml::display_row(&display.name))?;
        let row = Self { resolutions: Vec::new(), rates: Vec::new(), element, display };

        let check: CheckBox = row.part("Use")?;
        let path = row.display.device_path.clone();
        check.Checked(move |_, _| handle_change(|| display_ticked(&path, true)))?.into_token();
        let path = row.display.device_path.clone();
        check.Unchecked(move |_, _| handle_change(|| display_ticked(&path, false)))?.into_token();
        for (list, chosen) in [("Resolution", resolution_chosen as fn(&str, usize) -> Result<()>), ("Refresh", rate_chosen)] {
            let path = row.display.device_path.clone();
            row.part::<ComboBox>(list)?
                .SelectionChanged(move |control, _| {
                    handle_change(|| match usize::try_from(sender::<ComboBox>(&control)?.SelectedIndex()?) {
                        Ok(index) => chosen(&path, index),
                        Err(_) => Ok(()),
                    })
                })?
                .into_token();
        }
        Ok(row)
    }

    fn part<T: Interface>(&self, name: &str) -> Result<T> {
        self.element.FindName(&HSTRING::from(name))?.cast()
    }

    fn details(&self, settings: &Settings) -> String {
        let display = &self.display;
        let main = settings.game_displays.len() > 1
            && displays::chosen(settings, &display.device_path) == settings.game_displays.first();
        let mut details = vec![display.connection.as_str()];
        if !display.connected {
            details.push(tr("Not connected"));
        } else if display.active {
            details.push(tr("Active"));
        }
        if main {
            details.push(tr("Main display in game mode"));
        }
        details.retain(|detail| !detail.is_empty());
        details.join(" · ")
    }

    fn show(&mut self, settings: &Settings) -> Result<()> {
        let chosen = displays::chosen(settings, &self.display.device_path);
        self.part::<CheckBox>("Use")?.SetIsChecked(Some(chosen.is_some()))?;
        self.part::<TextBlock>("Details")?.SetText(&HSTRING::from(self.details(settings)))?;

        let mode = chosen.filter(|display| display.has_mode());
        let modes = displays::modes(&self.display, chosen);
        self.resolutions = displays::resolutions(&modes);
        let mut texts = vec![tr("Keep current").to_string()];
        texts.extend(self.resolutions.iter().map(|(width, height)| format!("{width} × {height}")));
        let size = mode.map(|mode| (mode.width, mode.height));
        let selected = self.resolutions.iter().position(|known| Some(*known) == size).map_or(0, |index| index + 1);
        fill_list(&self.part("Resolution")?, &texts, selected)?;

        self.rates = size.map(|size| displays::rates(&modes, size)).unwrap_or_default();
        let texts: Vec<String> =
            self.rates.iter().map(|rate| tr("{rate} Hz").replace("{rate}", &rate.to_string())).collect();
        let selected = self.rates.iter().position(|rate| mode.is_some_and(|mode| mode.refresh_rate == *rate));
        fill_list(&self.part("Refresh")?, &texts, selected.unwrap_or_default())?;

        self.part::<UIElement>("Refresh")?.SetVisibility(visible(!self.rates.is_empty()))?;
        self.part::<UIElement>("Mode")?.SetVisibility(visible(chosen.is_some()))?;
        let stays_off = self.display.connected && chosen.is_none() && !settings.game_displays.is_empty();
        self.part::<UIElement>("Off")?.SetVisibility(visible(stays_off))
    }
}

fn fill_list(list: &ComboBox, texts: &[String], selected: usize) -> Result<()> {
    let items = list.Items()?;
    items.Clear()?;
    for text in texts {
        items.Append(&boxed(text)?)?;
    }
    list.SetSelectedIndex(if texts.is_empty() { -1 } else { selected as i32 })
}

pub fn refresh() -> Result<()> {
    let displays = app::displays();
    let unchanged = ROWS.with_borrow(|rows| rows.iter().map(|row| &row.display).eq(&displays));
    if !unchanged {
        let children = find::<StackPanel>("DisplayRows")?.Children()?;
        children.Clear()?;
        let mut rows = Vec::new();
        for display in displays {
            let row = DisplayRow::new(display)?;
            children.Append(&row.element.cast::<UIElement>()?)?;
            rows.push(row);
        }
        ROWS.set(rows);
    }
    show()
}

fn show() -> Result<()> {
    let settings = app::settings();
    let none = ROWS.with_borrow(Vec::is_empty);
    find::<UIElement>("NoDisplays")?.SetVisibility(visible(none))?;
    while_loading(|| ROWS.with_borrow_mut(|rows| rows.iter_mut().try_for_each(|row| row.show(&settings))))
}

fn display_ticked(path: &str, on: bool) -> Result<()> {
    app::change_settings(|settings| displays::choose(settings, path, on));
    show()
}

fn with_row<T>(path: &str, read: impl FnOnce(&DisplayRow) -> T) -> Option<T> {
    ROWS.with_borrow(|rows| rows.iter().find(|row| row.display.device_path == path).map(read))
}

fn resolution_chosen(path: &str, index: usize) -> Result<()> {
    let found = with_row(path, |row| {
        let resolution = index.checked_sub(1).and_then(|index| row.resolutions.get(index).copied());
        (resolution, displays::modes(&row.display, displays::chosen(&app::settings(), path)))
    });
    if let Some((resolution, modes)) = found {
        app::change_settings(|settings| displays::choose_resolution(settings, path, resolution, &modes));
    }
    show()
}

fn rate_chosen(path: &str, index: usize) -> Result<()> {
    if let Some(rate) = with_row(path, |row| row.rates.get(index).copied()).flatten() {
        app::change_settings(|settings| displays::choose_rate(settings, path, rate));
    }
    Ok(())
}
