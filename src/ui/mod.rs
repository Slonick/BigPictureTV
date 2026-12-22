mod display_rows;
mod hotkeys;
mod icons;
mod pages;

pub use hotkeys::shortcut_taken;

use std::cell::{Cell, RefCell};

use windows::core::{Error, IInspectable, Interface, Ref, Result, HSTRING};
use windows::Foundation::{IReference, PropertyValue};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, LoadImageW, SendMessageW, SetForegroundWindow, ShowWindow, ICON_BIG, ICON_SMALL, IMAGE_ICON,
    LR_DEFAULTSIZE, LR_SHARED, SW_RESTORE, WM_SETICON,
};

use crate::winui::IWindowNative;
use crate::winui::Microsoft::UI::Windowing::OverlappedPresenter;
use crate::winui::Microsoft::UI::Xaml::Controls::Primitives::ButtonBase;
use crate::winui::Microsoft::UI::Xaml::Controls::{NavigationView, NavigationViewItem};
use crate::winui::Microsoft::UI::Xaml::Markup::XamlReader;
use crate::winui::Microsoft::UI::Xaml::Media::MicaBackdrop;
use crate::winui::Microsoft::UI::Xaml::{FrameworkElement, ResourceDictionary, UIElement, Visibility, Window};
use crate::winui::Windows::Graphics::SizeInt32;
use crate::{l10n, log, xaml};

struct Ui {
    window: Window,
    root: FrameworkElement,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    /// True while the code fills the controls, so that their change events
    /// are not mistaken for the user's.
    static LOADING: Cell<bool> = const { Cell::new(false) };
    /// Why the window could not be opened, for the smoke test.
    static LAST_ERROR: RefCell<Option<Error>> = const { RefCell::new(None) };
}

fn not_open() -> Error {
    Error::from(E_FAIL)
}

fn root() -> Option<FrameworkElement> {
    UI.with(|ui| ui.borrow().as_ref().map(|ui| ui.root.clone()))
}

fn root_element() -> Result<UIElement> {
    root().ok_or_else(not_open)?.cast()
}

fn loading() -> bool {
    LOADING.with(Cell::get)
}

fn while_loading(fill: impl FnOnce() -> Result<()>) -> Result<()> {
    let before = LOADING.with(|loading| loading.replace(true));
    let result = fill();
    LOADING.with(|loading| loading.set(before));
    result
}

fn find<T: Interface>(name: &str) -> Result<T> {
    let root = root().ok_or_else(not_open)?;
    root.FindName(&HSTRING::from(name))?.cast()
}

fn load<T: Interface>(markup: &str) -> Result<T> {
    XamlReader::Load(&HSTRING::from(markup))?.cast()
}

fn handle_event(action: impl FnOnce() -> Result<()>) {
    if let Err(error) = action() {
        log::error(&format!("Interface error: {error}"));
    }
}

fn handle_change(action: impl FnOnce() -> Result<()>) {
    if !loading() {
        handle_event(action);
    }
}

fn boxed(text: &str) -> Result<IInspectable> {
    PropertyValue::CreateString(&HSTRING::from(text))
}

fn visible(shown: bool) -> Visibility {
    if shown {
        Visibility::Visible
    } else {
        Visibility::Collapsed
    }
}

fn sender<T: Interface>(sender: &Ref<IInspectable>) -> Result<T> {
    sender.ok()?.cast()
}

fn on_click(name: &str, action: fn() -> Result<()>) -> Result<()> {
    find::<ButtonBase>(name)?.Click(move |_, _| handle_event(action))?.into_token();
    Ok(())
}

fn show_page(name: &str) -> Result<()> {
    for page in xaml::PAGES {
        let visibility = if page == name { Visibility::Visible } else { Visibility::Collapsed };
        find::<UIElement>(&format!("Page{page}"))?.SetVisibility(visibility)?;
    }
    hotkeys::recording_cancelled()
}

fn window_handle(window: &Window) -> Result<HWND> {
    let mut handle = HWND::default();
    unsafe { window.cast::<IWindowNative>()?.window_handle(&mut handle).ok()? };
    Ok(handle)
}

fn set_icon(handle: HWND) {
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else { return };
        // The icon that the build puts into the program file, number 1.
        let name = windows::core::PCWSTR(std::ptr::without_provenance(1));
        for (kind, size) in [(ICON_BIG, 0), (ICON_SMALL, 16)] {
            let flags = if size == 0 { LR_DEFAULTSIZE | LR_SHARED } else { LR_SHARED };
            if let Ok(icon) = LoadImageW(Some(instance.into()), name, IMAGE_ICON, size, size, flags) {
                SendMessageW(handle, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
}

/// Adds the styles that the markup uses to the standard ones.
pub fn add_styles(resources: &ResourceDictionary) -> Result<()> {
    resources.MergedDictionaries()?.Append(&load::<ResourceDictionary>(&xaml::styles())?)
}

fn create() -> Result<()> {
    let window = Window::new()?;
    window.SetTitle(&HSTRING::from("BigPictureTV"))?;
    // The translucent Windows 11 window background. Not essential.
    if let Ok(backdrop) = MicaBackdrop::new() {
        let _ = window.SetSystemBackdrop(&backdrop);
    }

    let handle = window_handle(&window)?;
    set_icon(handle);
    let dpi = unsafe { GetDpiForWindow(handle) }.max(96) as i32;
    let scaled = |size: i32| size * dpi / 96;
    let app_window = window.AppWindow()?;
    app_window.Resize(SizeInt32 { Width: scaled(1120), Height: scaled(760) })?;
    if let Ok(presenter) = app_window.Presenter()?.cast::<OverlappedPresenter>() {
        // Older versions of the runtime cannot do this.
        let _ = presenter.SetPreferredMinimumWidth(Some(scaled(640)));
        let _ = presenter.SetPreferredMinimumHeight(Some(scaled(480)));
    }
    // Closing only hides the window: the app keeps running in the tray.
    app_window
        .Closing(|sender, arguments| {
            handle_event(|| {
                arguments.ok()?.SetCancel(true)?;
                sender.ok()?.Hide()
            })
        })?
        .into_token();

    show_content(window)
}

/// Fills the window with controls in the current language.
fn show_content(window: Window) -> Result<()> {
    let root: FrameworkElement = load(&xaml::window())?;
    window.SetContent(&root.cast::<UIElement>()?)?;
    window.SetExtendsContentIntoTitleBar(true)?;
    window.SetTitleBar(&root.FindName(&HSTRING::from("TitleBar"))?.cast::<UIElement>()?)?;
    UI.with(|ui| *ui.borrow_mut() = Some(Ui { window, root }));

    let navigation: NavigationView = find("Navigation")?;
    navigation
        .SelectionChanged(|_, arguments| {
            handle_event(|| {
                let item: NavigationViewItem = arguments.ok()?.SelectedItem()?.cast()?;
                let page: HSTRING = item.Tag()?.cast::<IReference<HSTRING>>()?.Value()?;
                show_page(&page.to_string_lossy())
            })
        })?
        .into_token();
    navigation.SetSelectedItem(&find::<NavigationViewItem>("NavGeneral")?)?;
    show_page("General")?;
    icons::show()?;

    pages::reset();
    pages::connect()?;
    pages::refresh_all()
}

fn window() -> Option<Window> {
    UI.with(|ui| ui.borrow().as_ref().map(|ui| ui.window.clone()))
}

pub fn show_settings() {
    let result = (|| {
        let window = match window() {
            Some(window) => {
                pages::refresh_all()?;
                window
            }
            None => {
                if let Err(error) = create() {
                    UI.with(|ui| *ui.borrow_mut() = None);
                    return Err(error);
                }
                window().ok_or_else(not_open)?
            }
        };
        window.AppWindow()?.Show()?;
        window.Activate()?;
        let handle = window_handle(&window)?;
        unsafe {
            if IsIconic(handle).as_bool() {
                let _ = ShowWindow(handle, SW_RESTORE);
            }
            let _ = SetForegroundWindow(handle);
        }
        Ok(())
    })();
    if let Err(error) = result {
        log::error(&format!("Could not open the settings window: {error}"));
        LAST_ERROR.with(|last| *last.borrow_mut() = Some(error));
    }
}

/// The notifications are about updates, which are on this page.
pub fn show_about() {
    show_settings();
    handle_event(|| find::<NavigationView>("Navigation")?.SetSelectedItem(&find::<NavigationViewItem>("NavAbout")?));
}

fn when_open(update: fn() -> Result<()>) {
    if root().is_some() {
        handle_event(update);
    }
}

/// Lets go of all controls. They have to be gone before the interface ends.
pub fn close() {
    pages::reset();
    LAST_ERROR.take();
    UI.take();
}

pub fn hide() {
    if let Some(window) = window() {
        handle_event(|| window.AppWindow()?.Hide());
    }
}

pub fn notices_changed() {
    when_open(pages::refresh_notices);
}

/// See [`crate::shortcut::record`].
pub fn key_recorded(value: usize) {
    if root().is_some() {
        handle_event(|| hotkeys::shortcut_recorded(value));
    }
}

pub fn mode_changed() {
    when_open(pages::refresh_status);
}

pub fn mqtt_changed() {
    when_open(pages::refresh_mqtt_status);
}

pub fn update_changed() {
    when_open(pages::refresh_update);
}

pub fn audio_changed() {
    when_open(pages::refresh_audio);
}

pub fn displays_changed() {
    when_open(display_rows::refresh);
}

pub fn language_changed() {
    if let Some(window) = window() {
        handle_event(|| show_content(window));
    }
}

/// Used by the pull request checks: fails unless the window opened and every
/// page can be laid out in every language.
pub fn smoke_test() -> Result<()> {
    if let Some(error) = LAST_ERROR.with(|last| last.borrow_mut().take()) {
        return Err(error);
    }
    let window = window().ok_or_else(not_open)?;
    for language in 0..l10n::LANGUAGES.len() {
        l10n::set(language);
        show_content(window.clone())?;
        for page in xaml::PAGES {
            find::<UIElement>(&format!("Page{page}"))?.SetVisibility(Visibility::Visible)?;
        }
        root_element()?.UpdateLayout()?;
    }
    Ok(())
}
