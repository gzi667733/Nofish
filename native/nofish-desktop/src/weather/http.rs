use super::*;
use std::sync::atomic::{AtomicI64, Ordering};
use windows_sys::Win32::Networking::WinHttp::*;

static RETRY_AT: AtomicI64 = AtomicI64::new(0);
const MAX_BODY: usize = 512 * 1024;

struct Http(*mut c_void);
impl Http {
    fn open(ptr: *mut c_void) -> Option<Self> {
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
fn http_date(req: &Http, header: u32) -> Option<i64> {
    let mut t = SYSTEMTIME::default();
    let mut len = size_of::<SYSTEMTIME>() as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            req.0,
            header | WINHTTP_QUERY_FLAG_SYSTEMTIME,
            null(),
            (&mut t as *mut SYSTEMTIME).cast(),
            &mut len,
            null_mut(),
        )
    };
    if ok == 0 { None } else { city::seconds(&t) }
}

pub(super) enum Body {
    Forecast(Value),
    NotModified,
    Unavailable,
}

pub(super) struct Response {
    pub(super) expires: i64,
    pub(super) modified: String,
    pub(super) body: Body,
}
pub(super) fn download(path: &str, modified: &str) -> Option<Response> {
    if now() < RETRY_AT.load(Ordering::Relaxed) {
        return None;
    }
    let host = "api.met.no";
    let contact = option_env!("NOFISH_WEATHER_CONTACT").unwrap_or("Windows desktop weather");
    let agent = wide(format!("Nofish/{} ({contact})", env!("CARGO_PKG_VERSION")));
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
        send(&req, modified)
    }
}

fn header(req: &Http, field: u32) -> Option<String> {
    let mut text = [0u16; 64];
    let mut len = size_of_val(&text) as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            req.0,
            field,
            null(),
            text.as_mut_ptr().cast(),
            &mut len,
            null_mut(),
        )
    };
    if ok == 0 {
        return (std::io::Error::last_os_error().raw_os_error()
            == Some(ERROR_WINHTTP_HEADER_NOT_FOUND as i32))
        .then(String::new);
    }
    String::from_utf16(text.get(..len as usize / 2)?).ok()
}

fn decode(encoding: &str, bytes: &[u8]) -> Option<Value> {
    use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
    use std::io::Read;
    fn unpack(reader: impl Read) -> Option<Value> {
        // 同时限制下载量和解压后的大小，防止异常响应耗尽内存。
        let mut json = Vec::new();
        reader
            .take(MAX_BODY as u64 + 1)
            .read_to_end(&mut json)
            .ok()?;
        if json.len() > MAX_BODY {
            return None;
        }
        serde_json::from_slice(&json).ok()
    }
    match encoding.trim().to_ascii_lowercase().as_str() {
        "" | "identity" => serde_json::from_slice(bytes).ok(),
        "gzip" => unpack(MultiGzDecoder::new(bytes)),
        // 部分代理省略了标准 deflate 响应的 zlib 封装。
        "deflate" => unpack(ZlibDecoder::new(bytes)).or_else(|| unpack(DeflateDecoder::new(bytes))),
        _ => None,
    }
}

fn send(req: &Http, modified: &str) -> Option<Response> {
    unsafe {
        let mut headers = String::from("Accept-Encoding: gzip, deflate\r\n");
        if modified.len() == 29 && modified.is_ascii() && !modified.contains(['\r', '\n', '\0']) {
            headers.push_str(&format!("If-Modified-Since: {modified}\r\n"));
        }
        let headers = wide(headers);
        if WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            (headers.len() - 1) as u32,
            null(),
            0,
            0,
            0,
        ) == 0
        {
            return None;
        }
        // 请求一旦发出，超时、无效内容和服务端错误也需要遵守查询间隔。
        let received = WinHttpReceiveResponse(req.0, null_mut()) != 0;
        let expires = if received {
            http_date(req, WINHTTP_QUERY_EXPIRES).unwrap_or_default()
        } else {
            0
        };
        // 以实际发送后的时间为准，避免排队和连接耗时缩短同一地点的查询间隔。
        let expires = expires.max(now() + cache::INTERVAL + 1);
        if received && let Some(response) = receive(req, modified, expires) {
            return Some(response);
        }
        Some(Response {
            expires: expires.max(RETRY_AT.load(Ordering::Relaxed)),
            modified: String::new(),
            body: Body::Unavailable,
        })
    }
}

fn receive(req: &Http, modified: &str, expires: i64) -> Option<Response> {
    unsafe {
        let mut status = 0u32;
        let mut len = 4u32;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut len,
            null_mut(),
        ) == 0
        {
            return None;
        }
        if matches!(status, 403 | 429) {
            // 限流时暂停整个客户端的查询，手动刷新也遵守等待时间。
            let mut seconds = 0u32;
            let mut len = 4;
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_RETRY_AFTER | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut seconds as *mut u32).cast(),
                &mut len,
                null_mut(),
            );
            let retry = http_date(req, WINHTTP_QUERY_RETRY_AFTER).unwrap_or_default();
            RETRY_AT.store(
                retry.max(now() + i64::from(seconds.max(3600))),
                Ordering::Relaxed,
            );
            return None;
        }
        if !matches!(status, 200 | 203 | 304) {
            return None;
        }
        if status == 304 {
            return Some(Response {
                expires,
                modified: modified.to_string(),
                body: Body::NotModified,
            });
        }
        let modified = header(req, WINHTTP_QUERY_LAST_MODIFIED)?;
        let encoding = header(req, WINHTTP_QUERY_CONTENT_ENCODING)?;
        let mut buf = [0u8; 8192];
        let mut data = Vec::new();
        loop {
            let mut n = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) == 0 {
                return None;
            }
            if n == 0 {
                return Some(Response {
                    expires,
                    modified,
                    body: Body::Forecast(decode(&encoding, &data)?),
                });
            }
            if data.len() + n as usize > MAX_BODY {
                return None;
            }
            data.extend_from_slice(&buf[..n as usize]);
        }
    }
}

#[cfg(test)]
#[path = "http_tests.rs"]
mod tests;
