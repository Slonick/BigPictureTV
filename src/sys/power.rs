use windows::core::GUID;
use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL};
use windows::Win32::System::Power::{PowerGetActiveScheme, PowerSetActiveScheme};

pub fn active_plan() -> Option<GUID> {
    unsafe {
        let mut plan: *mut GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(None, &mut plan) != ERROR_SUCCESS || plan.is_null() {
            return None;
        }
        let value = *plan;
        let _ = LocalFree(Some(HLOCAL(plan.cast())));
        Some(value)
    }
}

pub fn set_plan(plan: &GUID) -> bool {
    let result = unsafe { PowerSetActiveScheme(None, Some(plan)) };
    if result != ERROR_SUCCESS {
        crate::log::warn(&format!("Could not change the power plan (error {})", result.0));
    }
    result == ERROR_SUCCESS
}
