use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Networking::WinHttp::*;

const REPO: &str = "gzi667733/Nofish";
const ASSET_LIMIT: u64 = 128 * 1024 * 1024;
const NETWORK: &str = "无法连接 GitHub，请检查网络后重试";
const INVALID: &str = "发布信息不完整或校验值异常，已停止更新";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Release {
    pub version: String,
    pub size: u64,
    pub digest: String,
}
pub(super) fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut result = [0; 3];
    for x in &mut result {
        let value = parts.next()?;
        *x = value.parse().ok()?;
        if x.to_string() != value {
            return None;
        }
    }
    parts.next().is_none().then_some(result)
}
fn parse(v: &Value, current: &str) -> Result<Option<Release>, &'static str> {
    if v["draft"] != false || v["prerelease"] != false {
        return Ok(None);
    }
    let tag = v["tag_name"]
        .as_str()
        .and_then(|s| s.strip_prefix('v'))
        .ok_or(INVALID)?;
    if version(tag).ok_or(INVALID)? <= version(current).ok_or(INVALID)? {
        return Ok(None);
    }
    let file = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|f| f["name"] == "Nofish.exe"))
        .ok_or(INVALID)?;
    let size = file["size"]
        .as_u64()
        .filter(|n| (1..=ASSET_LIMIT).contains(n))
        .ok_or(INVALID)?;
    let digest = file["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(INVALID)?;
    if file["browser_download_url"]
        != format!("https://github.com/{REPO}/releases/download/v{tag}/Nofish.exe")
        || file["state"] != "uploaded"
    {
        return Err(INVALID);
    }
    Ok(Some(Release {
        version: tag.to_owned(),
        size,
        digest: digest.to_ascii_lowercase(),
    }))
}

fn fetch(
    host: &str,
    path: &str,
    limit: u64,
    stop: &AtomicBool,
    mut chunk: impl FnMut(&[u8]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let agent = wide(concat!("Nofish/", env!("CARGO_PKG_VERSION")));
    let (req, _conn, _session) = https::get(host, path, &agent).ok_or(NETWORK)?;
    unsafe {
        let headers = wide("Accept-Encoding: identity\r\nCache-Control: no-cache\r\n");
        if WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            (headers.len() - 1) as u32,
            null(),
            0,
            0,
            0,
        ) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err(NETWORK);
        }
        let mut code = 0u32;
        let mut len = 4;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut code as *mut u32).cast(),
            &mut len,
            null_mut(),
        ) == 0
            || code != 200
        {
            return Err(if matches!(code, 403 | 429) {
                "GitHub 暂时限制访问，请稍后重试"
            } else {
                NETWORK
            });
        }
        let mut buf = [0u8; 65536];
        let mut total = 0;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err("已取消下载");
            }
            let mut n = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) == 0 {
                return Err(NETWORK);
            }
            if n == 0 {
                return Ok(());
            }
            total += u64::from(n);
            if total > limit {
                return Err(INVALID);
            }
            chunk(&buf[..n as usize])?;
        }
    }
}
pub(super) fn latest(stop: &AtomicBool, current: &str) -> Result<Option<Release>, &'static str> {
    let mut bytes = Vec::new();
    fetch(
        "api.github.com",
        &format!("/repos/{REPO}/releases/latest"),
        512 * 1024,
        stop,
        |b| {
            bytes.extend_from_slice(b);
            Ok(())
        },
    )?;
    parse(
        &serde_json::from_slice(&bytes).map_err(|_| INVALID)?,
        current,
    )
}
pub(super) fn download(
    release: &Release,
    stop: &AtomicBool,
    chunk: impl FnMut(&[u8]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    fetch(
        "github.com",
        &format!("/{REPO}/releases/download/v{}/Nofish.exe", release.version),
        release.size,
        stop,
        chunk,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_newer_official_assets_only() {
        let mut v = json!({"draft":false,"prerelease":false,"tag_name":"v0.2.10","assets":[{"state":"uploaded","name":"Nofish.exe","size":123,"digest":format!("sha256:{}","c".repeat(64)),"browser_download_url":"https://github.com/gzi667733/Nofish/releases/download/v0.2.10/Nofish.exe"}]});
        assert!(parse(&v, "0.2.9").unwrap().is_some());
        assert!(parse(&v, "0.2.10").unwrap().is_none());
        assert!(parse(&v, "1.0.0").unwrap().is_none());
        for key in ["prerelease", "draft"] {
            v[key] = json!(true);
            assert!(parse(&v, "0.2.9").unwrap().is_none());
            v[key] = json!(false)
        }
        for (key, bad) in [
            ("size", json!(ASSET_LIMIT + 1)),
            ("digest", json!(null)),
            (
                "browser_download_url",
                json!("https://example.com/Nofish.exe"),
            ),
        ] {
            let mut invalid = v.clone();
            invalid["assets"][0][key] = bad;
            assert!(parse(&invalid, "0.2.9").is_err());
        }
        for tag in ["v1.0.3-beta", "v2.3.4/..", "v2.1", "v01.2.3"] {
            v["tag_name"] = json!(tag);
            assert!(parse(&v, "0.2.9").is_err())
        }
    }
    #[test]
    #[ignore = "通过 GitHub 实测下载与校验，不安装"]
    fn github_download() {
        let stop = AtomicBool::new(false);
        let r = latest(&stop, "0.0.0").unwrap().unwrap();
        let progress = std::sync::atomic::AtomicU64::new(0);
        let stage = super::super::install::prepare(&r, &stop, &progress).unwrap();
        assert_eq!(progress.load(Ordering::Relaxed), r.size);
        drop(stage);
        println!("Verified {} ({} bytes)", r.version, r.size);
    }
}
