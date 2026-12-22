#[allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    dead_code,
    unused_imports,
    clippy::all
)]
mod bindings;
pub mod bootstrap;

pub use bindings::{Microsoft, Windows};

use windows::core::{interface, IUnknown, HRESULT};
use windows::Win32::Foundation::HWND;

#[interface("eecdbf0e-bae9-4cb6-a68e-9598e1cb57bb")]
pub unsafe trait IWindowNative: IUnknown {
    pub unsafe fn window_handle(&self, hwnd: *mut HWND) -> HRESULT;
}
