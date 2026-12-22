use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

use windows::core::{implement, w, Array, Ref, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, MessageBoxW, PostMessageW, ASFW_ANY, IDYES, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO,
};

use crate::displays::{Catalog, Display};
use crate::engine::{self, Engine, Event, Item};
use crate::l10n::{self, tr};
use crate::settings::{self, Settings, Store};
use crate::sys::desktop::Desktop;
use crate::sys::{audio, display, registry, secret, shell, tls, wide, window};
use crate::update::{self, State as UpdateState};
use crate::winui::Microsoft::UI::Xaml::{
    Application, ApplicationInitializationCallback, Controls::XamlControlsResources, IApplicationOverrides,
    IApplicationOverrides_Impl, LaunchActivatedEventArgs,
    Markup::{IXamlMetadataProvider, IXamlMetadataProvider_Impl, IXamlType, XmlnsDefinition},
    XamlTypeInfo::XamlControlsXamlMetaDataProvider,
};
use crate::winui::Windows::UI::Xaml::Interop::TypeName;
use crate::winui::bootstrap;
use crate::{log, mqtt, tray, ui, xaml};

const RUNTIME_DOWNLOAD: &str = "https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads";

/// Arguments for a program that is started by an update.
pub const UPDATED: &str = "--updated";
pub const UPDATE_FAILED: &str = "--update-failed";

static SETTINGS: LazyLock<Store> = LazyLock::new(|| {
    Store::open(settings::program_folder().join("settings.ini"), secret::protect, secret::unprotect)
});
static DISPLAYS: LazyLock<Mutex<Catalog>> =
    LazyLock::new(|| Mutex::new(Catalog::open(settings::program_folder().join("displays.ini"))));
static ENGINE: OnceLock<Engine> = OnceLock::new();
static MQTT: OnceLock<mqtt::Client> = OnceLock::new();
static MQTT_STATUS: Mutex<mqtt::Status> = Mutex::new(mqtt::Status::Disabled);
static NOTICES: Mutex<Notices> = Mutex::new(Notices::NONE);
static EXITING: AtomicBool = AtomicBool::new(false);
static SINGLE_INSTANCE: AtomicIsize = AtomicIsize::new(0);
/// Told when the engine has stopped for an update. Otherwise the app exits.
static HANDED_OVER: Mutex<Option<Sender<()>>> = Mutex::new(None);
static AUDIO_WATCHER: Mutex<Option<SendWatcher>> = Mutex::new(None);

/// Messages on the General page.
#[derive(Clone)]
pub struct Notices {
    pub displays_waiting: bool,
    pub displays_kept: bool,
    pub mode_refused: bool,
    /// What is still being restored after an interrupted session.
    pub restoring: Vec<Item>,
}

impl Notices {
    pub const NONE: Self =
        Self { displays_waiting: false, displays_kept: false, mode_refused: false, restoring: Vec::new() };
}

struct SendWatcher(#[allow(dead_code)] audio::Watcher);
// The watcher is only kept alive here and never touched again.
unsafe impl Send for SendWatcher {}

pub fn settings() -> Settings {
    SETTINGS.get()
}

/// The displays that are connected and the ones that were seen before.
pub fn displays() -> Vec<Display> {
    let connected = display::connected();
    let mut catalog = DISPLAYS.lock().unwrap();
    for chosen in settings().game_displays {
        // The list of known displays can be deleted while the settings stay.
        if !catalog.knows(&chosen.device_path) {
            catalog.add(display::remembered(&chosen.device_path));
        }
    }
    catalog.update(&connected).to_vec()
}

/// Remembers new displays even while the settings are closed.
pub fn refresh_displays() {
    displays();
    ui::displays_changed();
}

pub fn password_kept() -> bool {
    SETTINGS.password_kept()
}

pub fn notices() -> Notices {
    NOTICES.lock().unwrap().clone()
}

pub fn change_notices(change: impl FnOnce(&mut Notices)) {
    change(&mut NOTICES.lock().unwrap());
    tray::post(tray::WM_NOTICES_CHANGED, 0);
}

/// Must be called on the interface thread, which the shortcut belongs to.
pub fn change_settings(change: impl FnOnce(&mut Settings)) {
    let Some((before, after)) = SETTINGS.change(change) else { return };
    if before.language != after.language {
        use_language(&after);
        tray::post(tray::WM_LANGUAGE_CHANGED, 0);
    }
    if before.return_shortcut != after.return_shortcut {
        register_shortcut(&after.return_shortcut);
    }
    let config = mqtt::Config::from_settings(&after);
    if config != mqtt::Config::from_settings(&before) {
        if let Some(client) = MQTT.get() {
            client.configure(config);
        }
    }
}

/// Shows on the Hotkeys page when another app has the combination.
fn register_shortcut(shortcut: &str) {
    let registered = tray::set_shortcut(shortcut);
    ui::shortcut_taken((!registered).then(|| shortcut.to_string()));
}

fn use_language(settings: &Settings) {
    l10n::set(l10n::choose(&settings.language, &window::ui_locale()));
}

pub fn mqtt_status() -> mqtt::Status {
    MQTT_STATUS.lock().unwrap().clone()
}

pub fn test_mqtt() {
    if let Some(client) = MQTT.get() {
        client.reconnect();
    }
}

fn command_engine(command: engine::Command) {
    if let Some(engine) = ENGINE.get() {
        engine.send(command);
    }
}

pub fn toggle_game_mode() {
    command_engine(engine::Command::Toggle);
}

pub fn return_to_desktop() {
    command_engine(engine::Command::ReturnToDesktop);
}

pub fn is_exiting() -> bool {
    EXITING.load(Ordering::Relaxed)
}

/// Returns to the desktop first. Asking a second time does not wait for that.
pub fn exit() {
    if EXITING.swap(true, Ordering::Relaxed) || ENGINE.get().is_none() {
        quit();
    } else {
        command_engine(engine::Command::Exit);
    }
}

pub fn quit() {
    if let Some(client) = MQTT.get() {
        client.stop();
    }
    tray::remove();
    ui::close();
    if let Ok(app) = Application::Current() {
        if app.Exit().is_ok() {
            return;
        }
    }
    std::process::exit(0);
}

/// Lets go of everything another version needs. Called from the update thread,
/// which waits until the engine has stopped.
pub fn hand_over() {
    let (sender, stopped) = mpsc::channel();
    *HANDED_OVER.lock().unwrap() = Some(sender);
    tray::post(tray::WM_HAND_OVER, 0);
    if stopped.recv_timeout(Duration::from_secs(60)).is_err() {
        log::warn("The engine did not stop in time");
    }
    if let Some(client) = MQTT.get() {
        client.stop();
    }
    let mutex = HANDLE(SINGLE_INSTANCE.swap(0, Ordering::Relaxed) as *mut _);
    unsafe {
        let _ = CloseHandle(mutex);
    }
}

/// The part of [`hand_over`] that belongs to the interface thread.
pub fn give_up_session() {
    tray::set_shortcut("");
    tray::remove();
    ui::hide();
    command_engine(engine::Command::HandOver);
}

fn engine_event(event: Event) {
    match event {
        Event::ModeChanged(game_mode) => {
            if game_mode {
                change_notices(|notices| (notices.displays_kept, notices.mode_refused) = (false, false));
            }
            if let Some(client) = MQTT.get() {
                client.publish_state(game_mode);
            }
            tray::post(tray::WM_MODE_CHANGED, 0);
        }
        Event::DisplaysKept => change_notices(|notices| notices.displays_kept = true),
        Event::DisplaysWaiting(waiting) => change_notices(|notices| notices.displays_waiting = waiting),
        Event::ModeRefused => change_notices(|notices| notices.mode_refused = true),
        Event::Restoring(items) => change_notices(|notices| notices.restoring = items),
        Event::Stopped => match HANDED_OVER.lock().unwrap().take() {
            Some(sender) => {
                let _ = sender.send(());
            }
            None => tray::post(tray::WM_EXIT, 0),
        },
    }
}

pub fn update_changed() {
    static ANNOUNCED: Mutex<String> = Mutex::new(String::new());
    if let UpdateState::Available(release) = update::state() {
        let mut announced = ANNOUNCED.lock().unwrap();
        if *announced != release.version {
            *announced = release.version.clone();
            let title = tr("BigPictureTV {version} is available").replace("{version}", &release.version);
            tray::notify(&title, tr("Open About to install the update."));
        }
    }
    ui::update_changed();
}

fn start_background_work() {
    let current = settings();

    let folder = settings::program_folder();
    let connector: mqtt::Connector =
        |config| if config.tls { tls::connect(config) } else { mqtt::connect_unencrypted(config) };
    let on_status = |status| {
        *MQTT_STATUS.lock().unwrap() = status;
        tray::post(tray::WM_MQTT_CHANGED, 0);
    };
    let on_command = |game_mode| {
        command_engine(if game_mode { engine::Command::StartGameMode } else { engine::Command::ReturnToDesktop });
    };
    let config = mqtt::Config::from_settings(&current);
    let _ = MQTT.set(mqtt::Client::start(config, connector, engine::was_playing(&folder), on_status, on_command));
    let _ = ENGINE.set(Engine::start(Desktop, &folder, settings, engine_event));

    window::watch_foreground(|id, title| {
        if let Some(engine) = ENGINE.get() {
            engine.send(engine::Command::WindowActivated(id, title));
        }
    });

    let watcher = audio::Watcher::start(|| tray::post(tray::WM_AUDIO_CHANGED, 0));
    *AUDIO_WATCHER.lock().unwrap() = watcher.map(SendWatcher);

    update::check_daily();
}

const SMOKE_TEST: &str = "--smoke-test";

/// Started by the pull request checks to open the settings and nothing else.
fn is_smoke_test() -> bool {
    has_argument(SMOKE_TEST)
}

pub fn smoke_test_passed() {
    log::info("Smoke test passed");
    std::process::exit(0);
}

fn has_argument(name: &str) -> bool {
    std::env::args().skip(1).any(|argument| argument == name)
}

fn launched() -> Result<()> {
    if is_smoke_test() {
        tray::create(false);
        ui::show_settings();
        ui::smoke_test()?;
        // Give the window a few seconds to lay itself out and draw.
        tray::start_smoke_test_timer(4000);
        return Ok(());
    }

    tray::create(true);
    register_shortcut(&settings().return_shortcut);
    start_background_work();
    refresh_displays();
    if has_argument(UPDATE_FAILED) {
        tray::notify(tr("Could not install the update"), &xaml::version_text());
    }

    if ![registry::TRAY, UPDATED, UPDATE_FAILED].into_iter().any(has_argument) {
        ui::show_settings();
    }
    update::report_start();
    update::clean_up();
    Ok(())
}

#[implement(IApplicationOverrides, IXamlMetadataProvider, Compose = true)]
struct XamlApp {
    provider: XamlControlsXamlMetaDataProvider,
}

impl IApplicationOverrides_Impl for XamlApp_Impl {
    fn OnLaunched(&self, _: Ref<LaunchActivatedEventArgs>) -> Result<()> {
        let resources = Application::Current()?.Resources()?;
        resources.MergedDictionaries()?.Append(&XamlControlsResources::new()?)?;

        if let Err(error) = ui::add_styles(&resources).and_then(|()| launched()) {
            log::error(&format!("Could not start: {error}"));
            fatal(&format!("{}\n\n{error}", tr("BigPictureTV could not start.")));
        }
        Ok(())
    }
}

impl IXamlMetadataProvider_Impl for XamlApp_Impl {
    fn GetXamlType(&self, kind: &TypeName) -> Result<IXamlType> {
        self.provider.GetXamlType(kind)
    }

    fn GetXamlTypeByFullName(&self, name: &HSTRING) -> Result<IXamlType> {
        self.provider.GetXamlTypeByFullName(name)
    }

    fn GetXmlnsDefinitions(&self) -> Result<Array<XmlnsDefinition>> {
        self.provider.GetXmlnsDefinitions()
    }
}

fn fatal(message: &str) -> ! {
    if is_smoke_test() || has_argument(UPDATED) {
        // After an update, the previous version is waiting and takes over again.
        log::error(message);
        std::process::exit(1);
    }
    let message = wide(message);
    unsafe {
        MessageBoxW(None, PCWSTR(message.as_ptr()), w!("BigPictureTV"), MB_OK | MB_ICONERROR);
    }
    std::process::exit(1);
}

fn claim_single_instance() -> bool {
    // Right after an update the previous version may still be closing.
    let attempts = if has_argument(UPDATED) || has_argument(UPDATE_FAILED) { 20 } else { 1 };
    for attempt in 0..attempts {
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\BigPictureTV.SingleInstance"));
            if GetLastError() != ERROR_ALREADY_EXISTS {
                SINGLE_INSTANCE.store(mutex.map(|mutex| mutex.0 as isize).unwrap_or_default(), Ordering::Relaxed);
                return true;
            }
            if let Ok(mutex) = mutex {
                let _ = CloseHandle(mutex);
            }
        }
        if attempt + 1 < attempts {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    if has_argument(registry::TRAY) {
        return false;
    }
    unsafe {
        if let Ok(other) = FindWindowW(tray::CLASS_NAME, PCWSTR::null()) {
            // Only the program started last may come to the front.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = PostMessageW(Some(other), tray::WM_SHOW_SETTINGS, Default::default(), Default::default());
        }
    }
    false
}

fn offer_runtime_download(message: &str) {
    let text = wide(&format!("{message}\n\n{}", tr("Open the download page now?")));
    unsafe {
        if MessageBoxW(None, PCWSTR(text.as_ptr()), w!("BigPictureTV"), MB_YESNO | MB_ICONWARNING) == IDYES {
            shell::open(RUNTIME_DOWNLOAD);
        }
    }
}

pub fn run() {
    log::init();
    use_language(&settings());

    if !is_smoke_test() && !claim_single_instance() {
        return;
    }

    unsafe {
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
    }
    match bootstrap::initialize() {
        Ok(version) => log::info(&format!("Windows App Runtime: {version}")),
        Err(bootstrap::Error::UnsupportedWindows) => fatal(tr("BigPictureTV needs Windows 11.")),
        Err(bootstrap::Error::RuntimeMissing) => {
            log::error("The Windows App Runtime is not installed");
            if is_smoke_test() || has_argument(UPDATED) {
                std::process::exit(1);
            }
            offer_runtime_download(tr("BigPictureTV requires the Windows App Runtime, a free component from Microsoft."));
            return;
        }
    }

    let started = Application::Start(&ApplicationInitializationCallback::new(|_| {
        let app = Application::compose(XamlApp { provider: XamlControlsXamlMetaDataProvider::new()? })?;
        app.UnhandledException(|_, arguments| {
            let Ok(arguments) = arguments.ok() else { return };
            let message = arguments.Message().unwrap_or_default();
            log::error(&format!("Unexpected error: {}", message.to_string_lossy()));
            if is_smoke_test() {
                std::process::exit(1);
            }
            // The desktop still has to be restored, so the program goes on.
            let _ = arguments.SetHandled(true);
        })?
        .into_token();
        Ok(())
    }));
    if let Err(error) = started {
        log::error(&format!("The interface could not start: {error}"));
        fatal(&format!("{}\n\n{error}", tr("BigPictureTV could not start.")));
    }
    tray::remove();
    log::info("The program has ended");
    // Not all of the runtime can be unloaded in an orderly way, so nothing else
    // runs from here on.
    std::process::exit(0);
}
