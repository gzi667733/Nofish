use super::{
    city::{Calendar, City, timestamp},
    *,
};

fn symbol_code(name: &str) -> Option<i32> {
    let key = name.split('_').next()?;
    Some(match key {
        "clearsky" => 0,
        "fair" => 1,
        "partlycloudy" => 2,
        "cloudy" => 3,
        "fog" => 45,
        v if v.contains("thunder") => 95,
        v if v.contains("sleet") => 68,
        v if v.contains("snow") => 71,
        v if v.contains("rainshowers") => 80,
        "lightrain" => 61,
        "rain" => 63,
        "heavyrain" => 65,
        _ => return None,
    })
}

fn conditions(point: &Value) -> Option<i32> {
    ["next_1_hours", "next_6_hours", "next_12_hours"]
        .into_iter()
        .find_map(|span| symbol_code(point[span]["summary"]["symbol_code"].as_str()?))
}

fn num(v: &Value) -> Option<i32> {
    v.as_f64()
        .filter(|v| (-120.0..=500.).contains(v))
        .map(|v| v.round() as i32)
}

pub(super) fn parse(val: &Value, city: &City, name: &str, now: i64) -> Option<Forecast> {
    let calendar = Calendar::new(city.zone)?;
    let (today, offset) = calendar.local(now)?;
    let series = val["properties"]["timeseries"].as_array()?;
    let mut days: Vec<Day> = Vec::new();
    let mut current = None;
    let mut day_key = (0, 0, 0);
    let mut best = 24;
    let mut wind_max = 0.;
    let mut uv = 0;
    for sample in series {
        let Some(utc) = sample["time"].as_str().and_then(timestamp) else {
            continue;
        };
        let (t, _) = calendar.local(utc)?;
        let key = (t.wYear, t.wMonth, t.wDay);
        let data = &sample["data"];
        let instant = &data["instant"]["details"];
        let Some(temp) = num(&instant["air_temperature"]) else {
            continue;
        };
        let code = conditions(data);
        let wind = instant["wind_speed"].as_f64().unwrap_or(0.) * 3.6;
        if key == (today.wYear, today.wMonth, today.wDay) {
            wind_max = f64::max(wind_max, wind);
            uv = uv.max(num(&instant["ultraviolet_index_clear_sky"]).unwrap_or(0));
        }
        if let Some(code) = code
            && utc <= now + 60
            && utc >= now - 7200
        {
            current = Some((temp, code, instant, wind));
        }
        if key < (today.wYear, today.wMonth, today.wDay) {
            continue;
        }
        if key != day_key {
            let Some(code) = code else {
                continue;
            };
            day_key = key;
            let weekday =
                ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][t.wDayOfWeek as usize];
            let date = format!("{}/{}", t.wMonth, t.wDay);
            days.push(Day {
                date,
                weekday,
                code,
                lo: temp,
                hi: temp,
                rain: None,
            });
            best = 24;
        }
        let day = days.last_mut()?;
        day.lo = day.lo.min(temp);
        day.hi = day.hi.max(temp);
        // 临近正午的天气作为日图标，降水概率取当日各预报时段的最高值。
        let distance = t.wHour.abs_diff(12);
        if distance < best
            && let Some(code) = code
        {
            day.code = code;
            best = distance;
        }
        for span in ["next_1_hours", "next_6_hours", "next_12_hours"] {
            let info = &data[span]["details"];
            if let Some(p) =
                num(&info["probability_of_precipitation"]).filter(|p| (0..=100).contains(p))
            {
                day.rain = day.rain.max(Some(p));
                break;
            }
        }
    }
    let (temp, code, current, wind) = current?;
    let mut facts = vec![];
    if let Some(h) = num(&current["relative_humidity"]) {
        if let Some(dew) = current["dew_point_temperature"].as_f64() {
            let pressure = 6.105 * (17.27 * dew / (237.7 + dew)).exp();
            let feels = (temp as f64 + 0.33 * pressure - 0.7 * wind / 3.6 - 4.).round() as i32;
            if (-120..=100).contains(&feels) && (feels - temp).abs() >= 2 {
                facts.push(format!("体感约 {feels}°"));
            }
        }
        facts.push(format!("湿度 {h}%"));
    }
    if current["wind_speed"].is_number() {
        facts.push(format!("风速 {wind:.0} km/h"));
    }
    if uv >= 3 {
        facts.push(format!("晴空紫外线 {uv}"));
    }
    let facts = facts.join("   ");
    let sun = city::daylight(city, &today, offset);
    let today = days.first()?;
    let mean = |n: usize| (days[n].lo + days[n].hi) as f32 / 2.;
    let trend = if days.len() > 1 {
        (mean(1) - mean(0)).round() as i32
    } else {
        0
    };
    let mut advice = vec![match mean(0).floor() as i32 {
        28.. => "短袖短裤，注意防晒",
        23.. => "短袖或薄衬衫",
        17.. => "长袖搭配薄外套",
        11.. => "针织衫搭配外套",
        4.. => "毛衣搭配厚外套",
        -6.. => "羽绒服与围巾",
        _ => "厚羽绒服与保暖内衣",
    }];
    if today.rain.unwrap_or(0) >= 60 || matches!(code, 61..=69 | 80 | 95) {
        advice.push("带伞");
    }
    if today.hi - today.lo >= 9 {
        advice.push("早晚加衣");
    }
    if wind_max >= 30. {
        advice.push("防风");
    }
    Some(Forecast {
        city: name.into(),
        temp,
        code,
        facts,
        trend,
        advice: advice.join(" · "),
        sun,
        days,
    })
}
