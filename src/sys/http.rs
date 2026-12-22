use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

use super::{from_wide, wide};

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub const OK: u32 = 200;

pub struct Answer {
    pub status: u32,
    /// Only read when the status is [`OK`].
    pub body: Vec<u8>,
    /// When GitHub starts counting requests anew, in seconds since 1970.
    pub limit_reset: Option<u64>,
}

unsafe fn number_header(request: &Handle, name: PCWSTR) -> Option<u64> {
    let mut text = [0u16; 32];
    let mut size = std::mem::size_of_val(&text) as u32;
    let buffer = Some(text.as_mut_ptr() as *mut c_void);
    WinHttpQueryHeaders(request.0, WINHTTP_QUERY_CUSTOM, name, buffer, &mut size, std::ptr::null_mut()).ok()?;
    from_wide(&text).parse().ok()
}

/// `None` when there is no answer, or when it is longer than `limit`.
pub fn get(host: &str, path: &str, limit: usize) -> Option<Answer> {
    unsafe {
        let session = Handle(WinHttpOpen(
            w!("BigPictureTV"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);

        let host = wide(host);
        let connection = Handle(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0));
        if connection.0.is_null() {
            return None;
        }
        let path = wide(path);
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return None;
        }
        let headers: Vec<u16> = "Accept: application/vnd.github+json, application/octet-stream\r\n".encode_utf16().collect();
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;

        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        )
        .ok()?;
        let mut answer =
            Answer { status, body: Vec::new(), limit_reset: number_header(&request, w!("x-ratelimit-reset")) };
        if status != OK {
            return Some(answer);
        }

        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read).ok()?;
            if read == 0 {
                return Some(answer);
            }
            answer.body.extend_from_slice(&chunk[..read as usize]);
            if answer.body.len() > limit {
                return None;
            }
        }
    }
}
