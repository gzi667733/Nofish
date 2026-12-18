use super::*;
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{FileTimeToSystemTime, SystemTimeToFileTime},
};

#[derive(Debug)]
pub(super) struct City {
    pub lat: f64,
    pub lon: f64,
    pub zone: &'static str,
}

pub(super) fn lookup(name: &str) -> Option<City> {
    let name = name.trim();
    if !(2..=40).contains(&name.chars().count()) {
        return None;
    }
    let short = name
        .strip_suffix('市')
        .filter(|s| s.chars().count() >= 2)
        .unwrap_or(name);
    // 城市表已按行政级别和人口排序。逐行匹配，不常驻另一份索引。
    for line in include_str!("../../assets/cities.tsv").lines() {
        let mut cols = line.splitn(4, '\t');
        let (lat, lon, zone, names) = (cols.next()?, cols.next()?, cols.next()?, cols.next()?);
        if names
            .split('|')
            .any(|alias| alias.eq_ignore_ascii_case(short) || alias == name)
        {
            return Some(City {
                lat: lat.parse().ok()?,
                lon: lon.parse().ok()?,
                zone,
            });
        }
    }
    None
}

// 使用 Windows 自带的 ICU 按预报城市时区处理夏令时。
#[link(name = "icu")]
unsafe extern "C" {
    fn ucal_open(
        zone: *const u16,
        len: i32,
        locale: *const i8,
        kind: i32,
        status: *mut i32,
    ) -> *mut c_void;
    fn ucal_close(cal: *mut c_void);
    fn ucal_setMillis(cal: *mut c_void, value: f64, status: *mut i32);
    fn ucal_get(cal: *const c_void, field: i32, status: *mut i32) -> i32;
}
pub(super) struct Calendar(*mut c_void);
impl Drop for Calendar {
    fn drop(&mut self) {
        unsafe {
            ucal_close(self.0);
        }
    }
}
impl Calendar {
    pub fn new(zone: &str) -> Option<Self> {
        let mut err = 0;
        let cal = unsafe { ucal_open(wide(zone).as_ptr(), -1, c"en_US".as_ptr(), 1, &mut err) };
        if cal.is_null() {
            return None;
        }
        (err <= 0).then_some(Self(cal))
    }
    pub fn local(&self, utc: i64) -> Option<(SYSTEMTIME, i32)> {
        let mut err = 0;
        const ZONE_OFFSET: i32 = 15;
        const DST_OFFSET: i32 = 16;
        let offset = unsafe {
            ucal_setMillis(self.0, utc as f64 * 1000., &mut err);
            (ucal_get(self.0, ZONE_OFFSET, &mut err) + ucal_get(self.0, DST_OFFSET, &mut err))
                / 1000
        };
        if err > 0 {
            return None;
        }
        let ticks = (utc + offset as i64 + EPOCH).checked_mul(10_000_000)?;
        let ft = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut t = SYSTEMTIME::default();
        (unsafe { FileTimeToSystemTime(&ft, &mut t) } != 0).then_some((t, offset))
    }
}

const EPOCH: i64 = 11_644_473_600;
pub(super) fn seconds(t: &SYSTEMTIME) -> Option<i64> {
    let mut ft = FILETIME::default();
    if unsafe { SystemTimeToFileTime(t, &mut ft) } == 0 {
        return None;
    }
    Some(((ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64) / 10_000_000 - EPOCH)
}
pub(super) fn timestamp(s: &str) -> Option<i64> {
    if s.len() != 20 || !s.ends_with('Z') {
        return None;
    }
    let part = |a, b| s.get(a..b)?.parse().ok();
    seconds(&SYSTEMTIME {
        wYear: part(0, 4)?,
        wMonth: part(5, 7)?,
        wDay: part(8, 10)?,
        wHour: part(11, 13)?,
        wMinute: part(14, 16)?,
        wSecond: part(17, 19)?,
        ..Default::default()
    })
}

// 用城市中心坐标估算日出、日落，极昼极夜不伪造时刻。
pub(super) fn daylight(city: &City, t: &SYSTEMTIME, offset: i32) -> String {
    use std::f64::consts::TAU;
    let jan = SYSTEMTIME {
        wYear: t.wYear,
        wMonth: 1,
        wDay: 1,
        ..Default::default()
    };
    let days = (seconds(t).unwrap_or(0) - seconds(&jan).unwrap_or(0)) / 86400;
    let a = TAU * days as f64 / 365.;
    let eq = 229.18
        * (0.000075 + 0.001868 * a.cos()
            - 0.032077 * a.sin()
            - 0.014615 * (2. * a).cos()
            - 0.040849 * (2. * a).sin());
    let dec = 0.006918 - 0.399912 * a.cos() + 0.070257 * a.sin() - 0.006758 * (2. * a).cos()
        + 0.000907 * (2. * a).sin()
        - 0.002697 * (3. * a).cos()
        + 0.00148 * (3. * a).sin();
    let lat = city.lat.to_radians();
    let angle = (90.833_f64.to_radians().cos() - lat.sin() * dec.sin()) / (lat.cos() * dec.cos());
    if angle > 1. {
        return "极夜".into();
    }
    if angle < -1. {
        return "极昼".into();
    }
    let noon = 720. - 4. * city.lon - eq + offset as f64 / 60.;
    let delta = angle.acos().to_degrees() * 4.;
    let hm = |m: f64| {
        let m = (m.round() as i32).rem_euclid(1440);
        format!("{:02}:{:02}", m / 60, m % 60)
    };
    format!("{} – {}", hm(noon - delta), hm(noon + delta))
}
