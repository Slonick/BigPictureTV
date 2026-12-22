//! Listing playback devices and choosing the default one.
//!
//! Windows has no public call for changing the default device. Like every
//! other audio switcher, this uses the undocumented `IPolicyConfig` interface
//! that the Sound control panel itself relies on.

// The interface below keeps the method names that Windows uses.
#![allow(non_snake_case)]

use std::ffi::c_void;
use std::time::Duration;

use windows::core::{implement, interface, IUnknown, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator,
    DigitalAudioDisplayDevice, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};

use super::wide;
use crate::engine::{AudioDevice, AudioRole};

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    fn GetDeviceFormat(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
    fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(&self, device: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
    fn GetProcessingPeriod(&self, device: PCWSTR, default: i32, default_period: *mut i64, minimum: *mut i64) -> HRESULT;
    fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
    fn GetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    fn SetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    fn GetPropertyValue(&self, device: PCWSTR, store: i32, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
    fn SetPropertyValue(&self, device: PCWSTR, store: i32, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
    fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
    fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
}

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub fn init_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn enumerator() -> Option<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
}

fn device_id(device: &IMMDevice) -> Option<String> {
    unsafe {
        let id = device.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as *const c_void));
        text
    }
}

fn device_name(device: &IMMDevice) -> Option<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let name = value.to_string();
        (!name.is_empty()).then_some(name)
    }
}

fn is_on_display(device: &IMMDevice) -> bool {
    let form_factor = unsafe {
        device
            .OpenPropertyStore(STGM_READ)
            .and_then(|store| store.GetValue(&PKEY_AudioEndpoint_FormFactor))
            .and_then(|value| u32::try_from(&value))
    };
    form_factor.is_ok_and(|form_factor| form_factor == DigitalAudioDisplayDevice.0 as u32)
}

pub fn list() -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    let Some(enumerator) = enumerator() else { return devices };
    unsafe {
        let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return devices };
        for index in 0..collection.GetCount().unwrap_or(0) {
            let Ok(device) = collection.Item(index) else { continue };
            let Some(id) = device_id(&device) else { continue };
            let name = device_name(&device).unwrap_or_else(|| id.clone());
            devices.push(AudioDevice { id, name, on_display: is_on_display(&device) });
        }
    }
    devices
}

fn windows_role(role: AudioRole) -> ERole {
    match role {
        AudioRole::Console => eConsole,
        AudioRole::Multimedia => eMultimedia,
        AudioRole::Communications => eCommunications,
    }
}

pub fn default_id(role: AudioRole) -> Option<String> {
    let enumerator = enumerator()?;
    unsafe { device_id(&enumerator.GetDefaultAudioEndpoint(eRender, windows_role(role)).ok()?) }
}

fn set_default_once(id: &str, roles: &[AudioRole]) -> bool {
    unsafe {
        let Ok(policy) = CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) else {
            return false;
        };
        let id = wide(id);
        let mut ok = true;
        for role in roles {
            ok &= policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), windows_role(*role)).is_ok();
        }
        ok
    }
}

/// Makes `id` the default playback device. A device that has just appeared,
/// such as a TV that is still waking up, can refuse at first, so this keeps
/// trying for a few seconds.
pub fn set_default(id: &str, roles: &[AudioRole]) -> bool {
    for attempt in 0..10 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(500));
        }
        if list().iter().any(|device| device.id == id) && set_default_once(id, roles) {
            return true;
        }
    }
    false
}

#[implement(IMMNotificationClient)]
struct Listener {
    on_active: Box<dyn Fn() + Send + Sync>,
}

impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        if state == DEVICE_STATE_ACTIVE {
            (self.on_active)();
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        (self.on_active)();
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Reports devices that become available for as long as it is kept alive.
pub struct Watcher {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Watcher {
    /// `on_active` is called from a system thread.
    pub fn start(on_active: impl Fn() + Send + Sync + 'static) -> Option<Watcher> {
        let enumerator = enumerator()?;
        let client: IMMNotificationClient = Listener { on_active: Box::new(on_active) }.into();
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client).ok()? };
        Some(Watcher { enumerator, client })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        unsafe {
            let _ = self.enumerator.UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}
