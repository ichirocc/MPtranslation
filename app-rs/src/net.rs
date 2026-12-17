//! HTTPS GET with a Range header over WinHTTP (system proxy settings and the
//! Windows certificate store, no extra TLS library). A connection that
//! receives nothing for 60 s fails and is retried by the caller.
use std::io::Read;
use std::sync::atomic::AtomicBool;

pub enum NetError {
    Cancelled,
    Failed(String),
}

pub struct Fetched {
    /// The server answered 206 to the Range request.
    pub resumed: bool,
    #[cfg(windows)]
    h: win::Handles,
}

#[cfg(windows)]
mod win {
    use windows::Win32::Networking::WinHttp::*;
    pub struct Handles {
        pub session: *mut core::ffi::c_void,
        pub connect: *mut core::ffi::c_void,
        pub request: *mut core::ffi::c_void,
    }
    // The handles are used by one thread at a time (the download worker).
    unsafe impl Send for Handles {}
    impl Drop for Handles {
        fn drop(&mut self) {
            unsafe {
                for h in [self.request, self.connect, self.session] {
                    if !h.is_null() {
                        let _ = WinHttpCloseHandle(h);
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn get(url: &str, from: u64, cancel: &AtomicBool) -> Result<Fetched, NetError> {
    use std::sync::atomic::Ordering;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;

    let mut url = url.to_string();
    for _redirect in 0..10 {
        if cancel.load(Ordering::SeqCst) {
            return Err(NetError::Cancelled);
        }
        let fail = |what: &str| {
            NetError::Failed(format!(
                "{what}: {}",
                windows::core::Error::from_thread().message()
            ))
        };
        let wurl: Vec<u16> = url.encode_utf16().collect();
        let mut host = vec![0u16; 512];
        let mut path = vec![0u16; 4096];
        let mut uc = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: windows::core::PWSTR(host.as_mut_ptr()),
            dwHostNameLength: host.len() as u32,
            lpszUrlPath: windows::core::PWSTR(path.as_mut_ptr()),
            dwUrlPathLength: path.len() as u32,
            ..Default::default()
        };
        let mut extra = vec![0u16; 4096];
        uc.lpszExtraInfo = windows::core::PWSTR(extra.as_mut_ptr());
        uc.dwExtraInfoLength = extra.len() as u32;
        unsafe { WinHttpCrackUrl(&wurl, 0, &mut uc) }
            .map_err(|e| NetError::Failed(format!("bad url: {e}")))?;
        let host_s = String::from_utf16_lossy(&host[..uc.dwHostNameLength as usize]);
        let mut path_s = String::from_utf16_lossy(&path[..uc.dwUrlPathLength as usize]);
        path_s.push_str(&String::from_utf16_lossy(
            &extra[..uc.dwExtraInfoLength as usize],
        ));

        let mut h = win::Handles {
            session: std::ptr::null_mut(),
            connect: std::ptr::null_mut(),
            request: std::ptr::null_mut(),
        };
        unsafe {
            h.session = WinHttpOpen(
                &HSTRING::from("MagiTranslator/1.0"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if h.session.is_null() {
                return Err(fail("WinHttpOpen"));
            }
            let _ = WinHttpSetTimeouts(h.session, 30_000, 30_000, 60_000, 60_000);
            h.connect = WinHttpConnect(h.session, &HSTRING::from(host_s.as_str()), uc.nPort, 0);
            if h.connect.is_null() {
                return Err(fail("WinHttpConnect"));
            }
            let flags = if uc.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            h.request = WinHttpOpenRequest(
                h.connect,
                &HSTRING::from("GET"),
                &HSTRING::from(path_s.as_str()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if h.request.is_null() {
                return Err(fail("WinHttpOpenRequest"));
            }
            // Redirects are followed here, so the Range header goes to every hop.
            let off: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            let _ = WinHttpSetOption(
                Some(h.request),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&off.to_ne_bytes()),
            );
            let headers: Vec<u16> = if from > 0 {
                format!("Range: bytes={from}-\r\n")
            } else {
                String::new()
            }
            .encode_utf16()
            .collect();
            WinHttpSendRequest(
                h.request,
                if headers.is_empty() {
                    None
                } else {
                    Some(&headers)
                },
                None,
                0,
                0,
                0,
            )
            .map_err(|e| NetError::Failed(format!("send: {}", e.message())))?;
            WinHttpReceiveResponse(h.request, std::ptr::null_mut())
                .map_err(|e| NetError::Failed(format!("receive: {}", e.message())))?;
            let mut status = 0u32;
            let mut len = 4u32;
            WinHttpQueryHeaders(
                h.request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut _),
                &mut len,
                std::ptr::null_mut(),
            )
            .map_err(|e| NetError::Failed(format!("status: {}", e.message())))?;
            if (300..400).contains(&status) {
                let mut loc = vec![0u16; 8192];
                let mut l = (loc.len() * 2) as u32;
                WinHttpQueryHeaders(
                    h.request,
                    WINHTTP_QUERY_LOCATION,
                    PCWSTR::null(),
                    Some(loc.as_mut_ptr() as *mut _),
                    &mut l,
                    std::ptr::null_mut(),
                )
                .map_err(|e| NetError::Failed(format!("redirect: {}", e.message())))?;
                let next = String::from_utf16_lossy(&loc[..(l / 2) as usize]);
                url = if next.starts_with("http") {
                    next
                } else {
                    let scheme = if uc.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS {
                        "https"
                    } else {
                        "http"
                    };
                    format!("{scheme}://{host_s}{next}")
                };
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(NetError::Failed(format!("HTTP {status}")));
            }
            return Ok(Fetched {
                resumed: from > 0 && status == 206,
                h,
            });
        }
    }
    Err(NetError::Failed("too many redirects".into()))
}

#[cfg(windows)]
impl Read for Fetched {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use windows::Win32::Networking::WinHttp::WinHttpReadData;
        let mut n = 0u32;
        unsafe {
            WinHttpReadData(
                self.h.request,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                &mut n,
            )
        }
        .map_err(std::io::Error::other)?;
        Ok(n as usize)
    }
}

#[cfg(not(windows))]
pub fn get(_url: &str, _from: u64, _cancel: &AtomicBool) -> Result<Fetched, NetError> {
    Err(NetError::Failed(
        "downloads are implemented for Windows only".into(),
    ))
}

#[cfg(not(windows))]
impl Read for Fetched {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(0)
    }
}
