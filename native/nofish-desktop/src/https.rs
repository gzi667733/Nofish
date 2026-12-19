//! 天气和更新共用 Windows 代理与 HTTPS 会话管理。
use super::*;
use std::ffi::c_void;
use windows_sys::Win32::Networking::WinHttp::*;
pub(crate) struct Http(pub(crate) *mut c_void);
impl Http {
    pub(crate) fn open(ptr: *mut c_void) -> Option<Self> {
        if ptr.is_null() { None } else { Some(Self(ptr)) }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

pub(crate) fn get(host: &str, path: &str, agent: &[u16]) -> Option<(Http, Http, Http)> {
    unsafe {
        // 遵循 Windows 当前用户的代理设置。
        let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        let explicit =
            WinHttpGetIEProxyConfigForCurrentUser(&mut config) != 0 && !config.lpszProxy.is_null();
        let session = if explicit {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NAMED_PROXY,
                config.lpszProxy,
                config.lpszProxyBypass,
                0,
            )
        } else {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            )
        };
        for field in [
            config.lpszProxy,
            config.lpszProxyBypass,
            config.lpszAutoConfigUrl,
        ] {
            if !field.is_null() {
                GlobalFree(field.cast());
            }
        }
        let session = Http::open(session)?;
        WinHttpSetTimeouts(session.0, 4000, 5000, 5000, 9000);
        let conn = Http::open(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0))?;
        let req = Http::open(WinHttpOpenRequest(
            conn.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        Some((req, conn, session))
    }
}
