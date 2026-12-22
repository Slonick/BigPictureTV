//! Makes the Windows App SDK runtime (which contains WinUI 3) available to this
//! process. The app is a plain .exe without a package, so it asks Windows for
//! the installed runtime through the Dynamic Dependency API of Windows 11.

use std::ffi::c_void;

use windows::core::{s, w, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};

const VERSIONS: &[&str] = &["2", "1.8", "1.7", "1.6"];

type TryCreatePackageDependency = unsafe extern "system" fn(
    user: *mut c_void,
    package_family_name: PCWSTR,
    min_version: u64,
    architectures: i32,
    lifetime_kind: i32,
    lifetime_artifact: PCWSTR,
    options: i32,
    dependency_id: *mut PWSTR,
) -> HRESULT;

type AddPackageDependency = unsafe extern "system" fn(
    dependency_id: PCWSTR,
    rank: i32,
    options: i32,
    context: *mut *mut c_void,
    package_full_name: *mut PWSTR,
) -> HRESULT;

pub enum Error {
    UnsupportedWindows,
    RuntimeMissing,
}

fn xaml_loads() -> bool {
    unsafe { LoadLibraryW(w!("Microsoft.UI.Xaml.dll")).is_ok() }
}

pub fn initialize() -> Result<String, Error> {
    if xaml_loads() {
        return Ok("local".into());
    }

    let (create, add) = unsafe {
        let kernelbase = GetModuleHandleW(w!("kernelbase.dll")).map_err(|_| Error::UnsupportedWindows)?;
        let create = GetProcAddress(kernelbase, s!("TryCreatePackageDependency"));
        let add = GetProcAddress(kernelbase, s!("AddPackageDependency"));
        match (create, add) {
            (Some(create), Some(add)) => (
                std::mem::transmute::<unsafe extern "system" fn() -> isize, TryCreatePackageDependency>(create),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, AddPackageDependency>(add),
            ),
            _ => return Err(Error::UnsupportedWindows),
        }
    };

    for version in VERSIONS {
        let family = HSTRING::from(format!("Microsoft.WindowsAppRuntime.{version}_8wekyb3d8bbwe"));
        let mut id = PWSTR::null();
        // Lifetime kind 0: the dependency lasts as long as this process.
        let created = unsafe {
            create(std::ptr::null_mut(), PCWSTR(family.as_ptr()), 0, 0, 0, PCWSTR::null(), 0, &mut id)
        };
        if created.is_err() || id.is_null() {
            continue;
        }
        let mut context = std::ptr::null_mut();
        let mut full_name = PWSTR::null();
        let added = unsafe { add(PCWSTR(id.0), 0, 0, &mut context, &mut full_name) };
        if added.is_ok() && xaml_loads() {
            return Ok(version.to_string());
        }
    }
    Err(Error::RuntimeMissing)
}
