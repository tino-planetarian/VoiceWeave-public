//! HTTPS through Windows' own WinHTTP (system TLS and proxy settings).

use super::trace::{CloudTrace, Step, Tracker};
use super::{wide, CloudError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetStatusCallback, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS,
    WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER, WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER,
    WINHTTP_CALLBACK_STATUS_DETECTING_PROXY, WINHTTP_CALLBACK_STATUS_NAME_RESOLVED,
    WINHTTP_CALLBACK_STATUS_REQUEST_SENT, WINHTTP_CALLBACK_STATUS_RESOLVING_NAME,
    WINHTTP_CALLBACK_STATUS_SENDING_REQUEST, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_IPV6_FAST_FALLBACK, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// What WinHTTP's status callback writes to: lives in `https_traced` for as long as the
/// request handle (which it outlives).
struct Notes<'a> {
    trace: &'a Mutex<CloudTrace>,
    started: Instant,
}

/// WinHTTP calls this on the sending thread (synchronous requests). Only the points kept
/// in `SendMarks` are read; the context is not touched for any other status (such as the
/// handle closing).
unsafe extern "system" fn on_status(
    _handle: *mut core::ffi::c_void,
    context: usize,
    status: u32,
    _info: *mut core::ffi::c_void,
    _length: u32,
) {
    if context == 0
        || !matches!(
            status,
            WINHTTP_CALLBACK_STATUS_DETECTING_PROXY
                | WINHTTP_CALLBACK_STATUS_RESOLVING_NAME
                | WINHTTP_CALLBACK_STATUS_NAME_RESOLVED
                | WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER
                | WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER
                | WINHTTP_CALLBACK_STATUS_SENDING_REQUEST
                | WINHTTP_CALLBACK_STATUS_REQUEST_SENT
        )
    {
        return;
    }
    let notes = unsafe { &*(context as *const Notes) };
    let ms = notes.started.elapsed().as_millis() as u64;
    if let Ok(mut trace) = notes.trace.lock() {
        trace.marks.note(status, ms);
    }
}

/// One HTTPS request to `host`. Returns the status code and body.
pub(crate) fn https(
    host: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<(u32, Vec<u8>), CloudError> {
    https_traced(host, method, path, headers, body, timeout, None)
}

pub(super) fn https_traced(
    host: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout: Duration,
    trace: Option<&Mutex<CloudTrace>>,
) -> Result<(u32, Vec<u8>), CloudError> {
    const ERROR_WINHTTP_TIMEOUT: u32 = 12002;
    let tracker = Tracker(trace);
    let fail = || {
        let code = unsafe { GetLastError() };
        tracker.with(|trace| trace.failed(code));
        if code == ERROR_WINHTTP_TIMEOUT {
            CloudError::Timeout
        } else {
            CloudError::Unreachable
        }
    };
    let millis = timeout.as_millis().min(i32::MAX as u128) as i32;
    tracker.step(Step::Open);
    // Declared before the handles, so it is dropped after them.
    let mut notes = trace.map(|trace| Notes {
        trace,
        started: Instant::now(),
    });
    unsafe {
        let session = Handle(WinHttpOpen(
            wide("VoiceWeave").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(fail());
        }
        // Try IPv4 alongside IPv6 instead of waiting out an IPv6 address that does not
        // answer: on this PC's network Groq's IPv6 addresses never connected while IPv4 took
        // 0.02 s, and WinHTTP, trying IPv6 first now and then, waited out the whole limit
        // (2 of 15 requests, 20 s each; 2026-12-09). Browsers and curl race the two the same
        // way. Windows versions without the option keep the old behavior.
        let enable: u32 = 1;
        WinHttpSetOption(
            session.0,
            WINHTTP_OPTION_IPV6_FAST_FALLBACK,
            &enable as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        WinHttpSetTimeouts(session.0, millis, millis, millis, millis);
        let connection = Handle(WinHttpConnect(
            session.0,
            wide(host).as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ));
        if connection.0.is_null() {
            return Err(fail());
        }
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            wide(method).as_ptr(),
            wide(path).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(fail());
        }
        let header_text: String = headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect();
        let header_wide = wide(&header_text);
        let (data, length) = match body {
            Some(body) => (body.as_ptr() as *const core::ffi::c_void, body.len() as u32),
            None => (std::ptr::null(), 0),
        };
        tracker.step(Step::Send);
        let context = match notes.as_mut() {
            Some(notes) => {
                notes.started = Instant::now();
                WinHttpSetStatusCallback(
                    request.0,
                    Some(on_status),
                    WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS,
                    0,
                );
                notes as *const Notes as usize
            }
            None => 0,
        };
        if WinHttpSendRequest(
            request.0,
            header_wide.as_ptr(),
            u32::MAX, // the header text is null-terminated
            data,
            length,
            length,
            context,
        ) == 0
        {
            return Err(fail());
        }
        tracker.step(Step::Wait);
        if WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0 {
            return Err(fail());
        }
        tracker.step(Step::Read);
        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut core::ffi::c_void,
            &mut size,
            std::ptr::null_mut(),
        ) == 0
        {
            tracker.with(|trace| trace.failed(0));
            return Err(CloudError::BadResponse);
        }
        tracker.with(|trace| trace.status = Some(status));
        let mut out = Vec::new();
        loop {
            let mut available: u32 = 0;
            if WinHttpQueryDataAvailable(request.0, &mut available) == 0 {
                return Err(fail());
            }
            if available == 0 {
                break;
            }
            let start = out.len();
            out.resize(start + available as usize, 0);
            let mut read: u32 = 0;
            if WinHttpReadData(
                request.0,
                out[start..].as_mut_ptr() as *mut core::ffi::c_void,
                available,
                &mut read,
            ) == 0
            {
                return Err(fail());
            }
            out.truncate(start + read as usize);
            if out.len() > 4 * 1024 * 1024 {
                tracker.with(|trace| trace.failed(0));
                return Err(CloudError::BadResponse);
            }
        }
        tracker.with(CloudTrace::end);
        Ok((status, out))
    }
}
