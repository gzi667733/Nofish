//! 按请求坐标复用预报。界面可用本地数据切换到下一时段，无需同时访问气象服务。
use super::*;
use http::{Body, Response};
use serde_json::Map;
use std::{
    fs::File,
    io::{Read, Write},
    sync::Mutex,
};

const CACHE: &str = "weather-met.json";
pub(super) const INTERVAL: i64 = 3 * 3600;
const DAY: i64 = 24 * 3600;
const MAX_FORECASTS: usize = 8;

fn deadline(entry: &Value) -> i64 {
    // 旧版已有的缓存也要遵守最短间隔。服务方给出更晚的时间时，以它为准。
    let checked = entry["checked"].as_i64().unwrap_or(-INTERVAL);
    entry["expires"]
        .as_i64()
        .unwrap_or(0)
        .max(checked.saturating_add(INTERVAL))
}

fn load(root: &Path) -> Map<String, Value> {
    let mut doc: Value = File::open(root.join(CACHE))
        .ok()
        .and_then(|file| {
            serde_json::from_reader(std::io::BufReader::new(file.take(8 * 1024 * 1024))).ok()
        })
        .unwrap_or_default();
    if let Some(key) = doc["key"].as_str().map(str::to_owned) {
        // 兼容 0.1.0 的单城市格式，下一次联网更新时再写入新格式。
        return Map::from_iter([(key, doc)]);
    }
    match doc.get_mut("locations").map(Value::take) {
        Some(Value::Object(entries)) => entries,
        _ => Map::new(),
    }
}

pub(super) fn fetch(root: &Path, name: &str) -> Result<Report, &'static str> {
    fetch_at(root, name, now(), http::download)
}

pub(super) fn fetch_at(
    root: &Path,
    name: &str,
    at: i64,
    request: impl FnOnce(&str, &str) -> Option<Response>,
) -> Result<Report, &'static str> {
    let city = city::lookup(name).ok_or("本地城市表未找到，请试试城市名或拼音")?;
    let key = format!("lat={:.2}&lon={:.2}", city.lat, city.lon);
    // 城市切换可能留下尚未结束的查询。仅在后台串行更新，写入失败时临时保留在内存。
    type Pending = (std::path::PathBuf, Map<String, Value>);
    static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let mut entries = match pending.as_mut() {
        Some((path, entries)) if path == root => std::mem::take(entries),
        _ => load(root),
    };
    let mut cache = entries.remove(&key).unwrap_or_default();
    let old_deadline = deadline(&cache);
    let result = resolve(&city, name, &mut cache, at, |modified| {
        request(
            &format!("/weatherapi/locationforecast/2.0/complete?{key}"),
            modified,
        )
    });
    if deadline(&cache) != old_deadline || pending.is_some() {
        entries.retain(|_, old| deadline(old) > at);
        // 只保留最近几个地点的完整预报。淘汰正文时保留尚未到期的请求限制。
        let mut recent: Vec<_> = entries
            .values_mut()
            .filter(|e| e["forecast"].is_object())
            .collect();
        recent.sort_unstable_by_key(|e| std::cmp::Reverse(e["checked"].as_i64()));
        for old in recent.into_iter().skip(MAX_FORECASTS - 1) {
            *old = serde_json::json!({"expires":deadline(old)});
        }
        entries.insert(key, cache);
        let mut doc = Value::Object(Map::new());
        doc["locations"] = Value::Object(entries);
        let saved = atomic_write(root, CACHE, |file| {
            let mut writer = std::io::BufWriter::new(file);
            serde_json::to_writer(&mut writer, &doc)?;
            writer.flush()
        });
        *pending = match (saved, doc["locations"].take()) {
            (Err(_), Value::Object(entries)) => Some((root.to_path_buf(), entries)),
            _ => None,
        };
    }
    result
}

pub(super) fn resolve(
    city: &city::City,
    name: &str,
    cache: &mut Value,
    at: i64,
    request: impl FnOnce(&str) -> Option<Response>,
) -> Result<Report, &'static str> {
    let valid_until = deadline(cache);
    let saved = cache["checked"].as_i64().unwrap_or(0);
    let display = |data: &Value, checked: i64, expires: i64, cached: bool| {
        let forecast = forecast::parse(data, city, name, at)?;
        let (t, _) = city::Calendar::new(city.zone)?.local(checked)?;
        let updated = format!("{}/{} {:02}:{:02}", t.wMonth, t.wDay, t.wHour, t.wMinute);
        Some(Report {
            forecast,
            updated,
            cached,
            next: if expires > at {
                expires.min(at + 3600)
            } else {
                at + 300
            },
        })
    };
    if valid_until > at {
        let stale = cache["failed"].as_bool().unwrap_or(false);
        if !stale || (0..DAY).contains(&at.saturating_sub(saved)) {
            return display(&cache["forecast"], saved, valid_until, stale)
                .ok_or("暂无可用预报，请稍后重试");
        }
        return Err("暂无可用预报，请稍后重试");
    }
    let validator = if cache["forecast"].is_object() {
        cache["modified"].as_str().unwrap_or_default()
    } else {
        ""
    };
    if let Some(response) = request(validator) {
        let expires = response.expires.max(at + INTERVAL);
        let data = match response.body {
            Body::Forecast(ref value) => Some(value),
            Body::NotModified => cache.get("forecast"),
            Body::Unavailable => None,
        };
        if let Some(data) = data
            && let Some(report) = display(data, at, expires, false)
        {
            *cache = serde_json::json!({"forecast":data,"expires":expires,"modified":response.modified,"checked":at});
            return Ok(report);
        }
        // 失败只延长联网等待时间，不得把旧预报标为刚刚更新。
        if !cache.is_object() {
            *cache = Value::Object(Map::new());
        }
        cache["expires"] = expires.into();
        cache["failed"] = true.into();
    }
    // 过期后只用最近一天内、仍有当前时段数据的预报。
    if (0..DAY).contains(&at.saturating_sub(saved))
        && let Some(report) = display(&cache["forecast"], saved, deadline(cache), true)
    {
        return Ok(report);
    }
    Err("暂时无法获取天气，请稍后重试")
}
