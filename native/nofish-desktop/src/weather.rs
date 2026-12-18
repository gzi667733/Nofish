//! 城市在本地匹配，网络请求只使用城市中心坐标。
use super::*;
use serde_json::Value;
use std::{
    ffi::c_void,
    path::Path,
    thread::JoinHandle,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
mod cache;
mod city;
mod forecast;
mod http;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

struct Report {
    forecast: Forecast,
    cached: bool,
    updated: String,
    next: i64,
}
#[derive(Default)]
pub struct Weather {
    pub now: Option<Forecast>,
    pub city: String,
    pub error: Option<&'static str>,
    pub updated: String,
    job: Option<JoinHandle<Result<Report, &'static str>>>,
    next: i64,
    last: Option<Instant>,
}
pub struct Forecast {
    pub city: String,
    pub temp: i32,
    pub code: i32,
    pub facts: String,
    pub trend: i32,
    pub advice: String,
    pub sun: String,
    pub days: Vec<Day>,
}
pub struct Day {
    pub date: String,
    pub weekday: &'static str,
    pub code: i32,
    pub lo: i32,
    pub hi: i32,
    pub rain: Option<i32>,
}
pub fn condition(code: i32) -> &'static str {
    match code {
        0 => "晴",
        1 => "晴间多云",
        2 => "多云",
        3 => "阴",
        45 | 48 => "雾",
        71..=77 | 85 | 86 => "雪",
        95..=99 => "雷雨",
        51..=57 => "毛毛雨",
        61 => "小雨",
        63 => "中雨",
        65 => "大雨",
        68 => "雨夹雪",
        66 | 67 => "冻雨",
        80..=82 => "阵雨",
        _ => "未知",
    }
}
pub fn symbol(c: &Canvas, b: R, code: i32, size: i32) {
    c.weather_icon(b, code, size, false);
}

impl Weather {
    pub fn refresh(&mut self, root: &Path, city: &str, force: bool) {
        if city != self.city {
            *self = Self {
                city: city.into(),
                ..Default::default()
            };
        }
        if city.is_empty()
            || self.job.is_some()
            || (!force && now() < self.next)
            || self.last.is_some_and(|t| t.elapsed().as_secs() < 5)
        {
            return;
        }

        self.last = Some(Instant::now());
        let city = city.to_owned();
        let dir = root.to_owned();
        self.job = std::thread::Builder::new()
            .spawn(move || cache::fetch(&dir, &city))
            .ok();
        if self.job.is_none() {
            self.error = Some("无法启动天气查询");
            self.next = now() + 300;
        }
    }
    pub fn poll(&mut self) -> bool {
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return false;
        }
        match self
            .job
            .take()
            .unwrap()
            .join()
            .unwrap_or(Err("天气服务异常"))
        {
            Ok(v) => {
                self.now = Some(v.forecast);
                self.updated = v.updated;
                self.next = v.next;

                self.error = v.cached.then_some("刷新失败");
            }
            Err(msg) => {
                self.now = None;
                self.error = Some(msg);
                self.next = now() + 300;
            }
        }
        true
    }
    pub fn loading(&self) -> bool {
        self.job.is_some()
    }
}
#[cfg(test)]
mod tests;
