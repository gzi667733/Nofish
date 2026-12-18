use super::*;
use serde_json::json;

#[test]
fn local_aliases_and_unknown_city() {
    let bj = city::lookup("北京市").unwrap();
    assert_eq!(city::lookup("BEIJING").unwrap().lon, bj.lon);
    assert!((bj.lat - 39.9).abs() < 0.1);
    assert!(city::lookup("不存在的测试城市").is_none());
    assert!(city::lookup("").is_none());
    assert!(city::lookup("杭州").is_some());
    assert!(city::lookup("芜湖市").is_some());
}

#[test]
fn local_days_and_dst() {
    let zone = city::Calendar::new("America/New_York").unwrap();
    let utc = |s| city::timestamp(s).unwrap();
    assert_eq!(zone.local(utc("2026-01-01T00:00:00Z")).unwrap().0.wHour, 19);
    assert_eq!(zone.local(utc("2026-07-01T00:00:00Z")).unwrap().0.wHour, 20);
    assert!(city::timestamp("2026-02-30T12:00:00Z").is_none());
    assert_eq!(
        zone.local(utc("2024-02-29T12:00:00Z"))
            .unwrap()
            .0
            .wDayOfWeek,
        4
    );
}

fn sample() -> Value {
    let point = |time: &str, t: f64, code: &str| {
        json!({"time":time,"data":{
            "instant":{"details":{"air_temperature":t,"relative_humidity":64,"wind_speed":5.0}},
            "next_6_hours":{"summary":{"symbol_code":code},"details":{"probability_of_precipitation":65}}
        }})
    };
    json!({"properties":{"timeseries":[point("2026-12-31T15:00:00Z",-1.4,"snow_night"),
        point("2026-12-31T16:00:00Z",-4.2,"clearsky_night"),
        point("2026-12-31T18:00:00Z",-2.2,"clearsky_night"),
        point("2026-12-31T21:00:00Z",0.0,"clearsky_night"),
        point("2027-01-01T04:00:00Z",7.1,"rainshowersandthunder_day")]}})
}

#[test]
fn forecast_changes_day_in_city_timezone() {
    let city = city::lookup("上海").unwrap();
    let at = city::timestamp("2026-12-31T15:10:00Z").unwrap();
    let f = forecast::parse(&sample(), &city, "上海", at).unwrap();
    assert_eq!((f.temp, f.code, f.days.len()), (-1, 71, 2));
    assert_eq!(f.days[1].date, "1/1");
    assert_eq!((f.days[1].lo, f.days[1].hi, f.days[1].code), (-4, 7, 95));
    assert!(f.facts.contains("18 km/h"));
    assert!(f.advice.contains("带伞"));
    assert!(f.sun.starts_with("06:"));
    let later = forecast::parse(&sample(), &city, "上海", at + 3600).unwrap();
    assert_eq!(later.days.len(), 1);
    assert_eq!(later.code, 0);
    assert!(forecast::parse(&Value::Null, &city, "上海", at).is_none());
}

fn forecast_response(at: i64) -> http::Response {
    http::Response {
        body: http::Body::Forecast(sample()),
        expires: at + 2500,
        modified: "Thu, 31 Dec 2026 15:00:00 GMT".into(),
    }
}

#[test]
fn expires_revalidation_and_offline_fallback() {
    let city = city::lookup("上海").unwrap();
    let at = city::timestamp("2026-12-31T15:10:00Z").unwrap();
    let mut saved = Value::Null;
    cache::resolve(&city, "上海", &mut saved, at, |_| {
        Some(forecast_response(at))
    })
    .unwrap();
    let fresh = cache::resolve(&city, "上海", &mut saved, at + 10799, |_| {
        panic!("过早请求")
    })
    .unwrap();
    assert!(!fresh.cached);
    assert_eq!(fresh.forecast.temp, -2);
    assert_eq!(fresh.next, at + 10800);
    let v = cache::resolve(&city, "上海", &mut saved, at + 10800, |m| {
        assert_eq!(m, "Thu, 31 Dec 2026 15:00:00 GMT");
        Some(http::Response {
            modified: m.into(),
            expires: at + 22000,
            body: http::Body::NotModified,
        })
    })
    .unwrap();
    assert!(!v.cached);
    assert_eq!(v.updated, "1/1 02:10");
    cache::resolve(&city, "上海", &mut saved, at + 21999, |_| {
        panic!("未到服务端有效期")
    })
    .unwrap();
    let offline = cache::resolve(&city, "上海", &mut saved, at + 22000, |_| None).unwrap();
    assert!(offline.cached);
    assert_eq!(offline.updated, "1/1 02:10");
    assert!(cache::resolve(&city, "上海", &mut saved, at + 10800 + 86401, |_| None).is_err());
}

#[test]
fn old_cache_alias_switch_and_restart_share_deadline() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("nf-weather-alias-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let at = city::timestamp("2026-12-31T15:10:00Z").unwrap();
    let city = city::lookup("上海").unwrap();
    let file = dir.join("weather-met.json");
    let old = json!({"key":format!("lat={:.2}&lon={:.2}", city.lat, city.lon),
        "checked":at,"expires":at+1250,"forecast":sample()});
    fs::write(&file, serde_json::to_vec(&old).unwrap()).unwrap();
    let no_request = |_: &str, _: &str| -> Option<http::Response> {
        panic!("缓存有效时不应访问网络")
    };
    cache::fetch_at(&dir, "上海市", at + 1500, no_request).unwrap();
    cache::fetch_at(&dir, "北京", at + 1600, |_, _| {
        Some(forecast_response(at + 1600))
    })
    .unwrap();
    cache::fetch_at(&dir, "SHANGHAI", at + 1800, no_request).unwrap();
    cache::fetch_at(&dir, "北京市", at + 3600, no_request).unwrap();
    for (n, name) in ["杭州", "芜湖", "广州", "成都", "深圳", "武汉", "南京"]
        .iter()
        .enumerate()
    {
        cache::fetch_at(&dir, name, at + 3700 + n as i64, |_, _| {
            Some(forecast_response(at))
        })
        .unwrap();
    }
    assert!(cache::fetch_at(&dir, "上海", at + 10799, no_request).is_err());
    cache::fetch_at(&dir, "上海", at + 10800, |_, m| {
        assert_eq!(m, "");
        Some(forecast_response(at + 10800))
    })
    .unwrap();
    fs::remove_file(&file).unwrap();
    fs::remove_dir(&dir).unwrap();
}

#[test]
#[ignore = "仅用卑尔根公共样例坐标验证气象接口和缓存"]
fn example_city() {
    let dir = std::env::temp_dir().join(format!("nf-weather-test-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let result = cache::fetch(&dir, "Bergen");
    if result.is_ok() {
        let again = cache::fetch(&dir, "Bergen").unwrap();
        assert_eq!(again.updated, result.as_ref().ok().unwrap().updated);
    }
    let _ = std::fs::remove_file(dir.join("weather-met.json"));
    std::fs::remove_dir(&dir).unwrap();
    let r = result.unwrap();
    println!("MET Norway days {}", r.forecast.days.len());
    assert!(r.forecast.days.len() >= 7);
}

#[test]
fn failed_reply_cannot_trigger_early_manual_retry() {
    let city = city::lookup("上海").unwrap();
    let at = city::timestamp("2026-12-31T15:10:00Z").unwrap();
    let mut value = Value::Null;
    let failure = |_: &str| {
        Some(http::Response {
            expires: at + 12000,
            modified: String::new(),
            body: http::Body::Unavailable,
        })
    };
    assert!(cache::resolve(&city, "上海", &mut value, at, failure).is_err());
    assert!(
        cache::resolve(&city, "上海", &mut value, at + 11999, |_| panic!(
            "提前重试"
        ))
        .is_err()
    );
    let fresh = cache::resolve(&city, "上海", &mut value, at + 12000, |_| {
        Some(forecast_response(at + 12000))
    })
    .unwrap();
    let stale = cache::resolve(&city, "上海", &mut value, at + 22800, failure).unwrap();
    assert!(stale.cached);
    assert_eq!(stale.updated, fresh.updated);
    let again = cache::resolve(&city, "上海", &mut value, at + 22801, |_| {
        panic!("不应重试")
    })
    .unwrap();
    assert!(again.cached);
    assert_eq!(again.updated, fresh.updated);
}

#[test]
fn failed_disk_write_keeps_deadline_until_cache_is_writable() {
    let dir = std::env::temp_dir().join(format!("nf-weather-pending-{}", std::process::id()));
    assert!(!dir.exists());
    let at = city::timestamp("2026-12-31T15:10:00Z").unwrap();
    cache::fetch_at(&dir, "上海", at, |_, _| Some(forecast_response(at))).unwrap();
    std::fs::create_dir(&dir).unwrap();
    cache::fetch_at(&dir, "上海", at + 60, |_, _| {
        panic!("不可因写入失败而重复请求")
    })
    .unwrap();
    assert!(dir.join("weather-met.json").is_file());
    cache::fetch_at(&dir, "上海", at + 120, |_, _| {
        panic!("恢复后应读取磁盘缓存")
    })
    .unwrap();
    std::fs::remove_file(dir.join("weather-met.json")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
