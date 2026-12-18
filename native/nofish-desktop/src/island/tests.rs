use super::*;
use super::{layout::place, panel::lines};
pub(crate) fn test_panel(d: &mut Desk) {
    let open = |d: &mut Desk, slot: Slot| {
        let (area, scale, h) = d.island_geometry();
        let width = (area.w as f64 / scale).round() as i32;
        let (_, x, w) = slots(width, d.isle.show_summary())
            .into_iter()
            .find(|p| p.0 == slot)
            .unwrap();
        let xy =
            (((h as f64 * scale / 2.) as isize) << 16) | (((x + w / 2) as f64 * scale) as isize);
        assert!(d.island_event(&MSG {
            message: WM_LBUTTONUP,
            lParam: xy,
            ..Default::default()
        }));
    };
    let capture = |d: &Desk, name: &str| {
        let (_, frame) = d.island_surface().unwrap();
        if let Some(dir) = std::env::var_os("NF_PREVIEW_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            frame
                .png(&PathBuf::from(dir).join(format!("{name}.png")))
                .unwrap();
        }
    };
    let card = feed::Card {
        id: "01234567-1234-5678-90ab-0123456789ab".into(),
        title: "灵动岛界面调整".into(),
        project: "Nofish".into(),
        body: "已将收起和展开的材质分开，自动跟随系统壁纸。".into(),
        when: feed::now() - 100,
        ..Default::default()
    };
    d.isle.feed.sessions = vec![
        feed::Card {
            id: "01234567-1234-5678-90ab-0123456789ac".into(),
            title: "整理项目文件".into(),
            active: true,
            body: "正在检查图标和文件夹的显示顺序。".into(),
            when: feed::now(),
            ..Default::default()
        },
        card.clone(),
    ];
    let messages = vec![
        feed::Card {
            wechat: true,
            id: "session_item_demo".into(),
            title: "项目群".into(),
            body: "小林：下午三点开会，资料已经发到群里了。".into(),
            when: feed::now() - 20,
            ..Default::default()
        },
        card,
    ];
    let compact = d.island_geometry().0;
    capture(d, "Compact");
    d.isle.feed.unread = vec![messages[0].clone()];
    assert!(d.island_geometry().0.w > compact.w);
    assert_eq!(d.island_line().unwrap().0.w, compact.w);
    capture(d, "NewMessage");
    open(d, Preview);
    assert_eq!(d.isle.page, Some(Alerts));
    assert!(d.isle.activated.is_none());
    let movement = MSG {
        message: WM_MOUSEMOVE,
        lParam: (16 << 16) | 83,
        ..Default::default()
    };
    d.island_event(&movement);
    assert_eq!(d.isle.page, Some(Alerts));
    open(d, Preview);
    assert_eq!(d.isle.page, None);
    assert_eq!(d.isle.feed.unread, messages[..1]);
    open(d, Preview);
    d.panel_click(330, 20, 438);
    assert!(!d.isle.feed.has_unread());
    open(d, Alerts);
    assert_eq!(d.island_geometry().0, compact);
    d.island_event(&movement);
    assert_eq!(d.isle.page, None);
    d.isle.visibility.hidden = true;
    let (rect, line) = d.island_line().unwrap();
    assert!(rect.h < d.island_geometry().0.h);
    assert_eq!(rect.w, compact.w);
    let check_bounds = |d: &Desk, expected: R| {
        let mut actual = RECT::default();
        assert_ne!(unsafe { GetWindowRect(d.island, &mut actual) }, 0);
        assert_eq!(
            (
                actual.left,
                actual.top,
                actual.right - actual.left,
                actual.bottom - actual.top
            ),
            (expected.x, expected.y, expected.w, expected.h)
        );
    };
    d.redraw_island();
    assert!(d.isle.showing_line && d.isle.fold.is_none());
    check_bounds(d, rect);
    let (normal, source) = d.island_surface().unwrap();
    let mut buffer = Canvas::blank(normal, 1., &d.data)
        .freeze(&[], false)
        .unwrap();
    let (mid, alpha) = Fold::sample(normal, rect, 0.5);
    buffer.draw_fold(d.island, mid, &source, &line, alpha);
    check_bounds(d, mid);
    assert!(
        buffer
            .snapshot_pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 48)
    );
    d.redraw_island();
    check_bounds(d, rect);
    let pixels = line.snapshot_pixels();
    let pixel = |percent: i32| {
        let idx = ((rect.h * 3 / 10) * rect.w + rect.w * percent / 100) as usize;
        let [b, g, r, a] = pixels.as_chunks::<4>().0[idx];
        assert_eq!(a, 255);
        u32::from_be_bytes([0, r, g, b])
    };
    assert_eq!(pixel(50), 0);
    for (tip, mid) in [(2, 15), (98, 85)] {
        assert_eq!(pixel(tip), eye_rgb(&d.data));
        assert!(pixel(mid) > 0 && pixel(mid) < pixel(tip));
    }
    // Active sessions alone are silent. Both kinds of unread message pulse.
    assert!(d.isle.feed.sessions.iter().any(|c| c.active));
    assert!(d.isle.pulse.is_none());
    d.isle.feed.unread = vec![messages[0].clone()];
    d.redraw_island();
    let start = d.isle.pulse.as_ref().unwrap().started;
    for ms in [400, 800, 1600] {
        d.pulse_line(start + Duration::from_millis(ms));
        check_bounds(d, rect);
        let frame = &d.isle.frame.as_ref().unwrap().1;
        let shaded = frame.snapshot_pixels();
        let samples = shaded.as_chunks::<4>().0;
        let at = |p: i32| samples[((rect.h * 3 / 10) * rect.w + rect.w * p / 100) as usize];
        assert_eq!(at(50), [0, 0, 0, 255]);
        assert_eq!(at(2), at(98));
        assert!(
            samples
                .iter()
                .zip(pixels.as_chunks::<4>().0)
                .all(|(a, b)| a[3] == b[3])
        );
        match ms {
            400 => assert!(at(2)[..3].iter().any(|&v| v > 0) && shaded != pixels),
            800 => assert_eq!(at(2), [0, 0, 0, 255]),
            _ => assert_eq!(shaded, pixels),
        }
        if let Some(dir) = std::env::var_os("NF_PREVIEW_DIR") {
            frame
                .png(&PathBuf::from(dir).join(format!("Line-{ms}.png")))
                .unwrap();
        }
    }
    d.isle.feed.dismiss(|_| true);
    d.redraw_island();
    assert!(d.isle.pulse.is_none());
    d.isle.feed.unread.push(d.isle.feed.sessions[1].clone());
    d.redraw_island();
    assert!(d.isle.pulse.is_some());
    d.island_event(&movement);
    assert!(d.isle.visibility.hidden);
    d.island_event(&MSG {
        message: WM_LBUTTONDOWN,
        ..Default::default()
    });
    let saved_sessions = std::mem::take(&mut d.isle.feed.sessions);
    d.isle.feed.dismiss(|_| true);
    d.evaluate_island();
    d.isle.feed.sessions = saved_sessions;
    assert!(d.isle.visibility.hidden);
    d.island_event(&MSG {
        message: WM_LBUTTONUP,
        ..Default::default()
    });
    assert!(!d.isle.visibility.hidden && d.isle.page.is_none());
    assert!(d.isle.pulse.is_none());
    check_bounds(d, d.island_geometry().0);
    capture(d, "Summary");
    let mut reply = d.isle.feed.sessions[1].clone();
    reply.when = feed::now();
    reply.body = feed::notification_text(
        "已将眼睛和通知铃铛的间距增加 **14 px**，灵动岛总宽和右侧图标位置保持不变。\n\n新版已[重新运行](https://example.org)。",
        2400,
    );
    d.isle.feed.unread.insert(0, reply.clone());
    d.expand_with(Some(Codex), Some(reply));
    capture(d, "Reveal");
    assert!(d.isle.until.is_some());
    d.panel_click(66, 20, 438);
    assert!(d.isle.activated.is_none());
    assert_eq!(d.isle.page, Some(Alerts));
    assert!(d.isle.until.is_none() && d.isle.reveal.is_none());
    assert_eq!(d.isle.items().count(), 1);
    d.panel_click(330, 20, 438);
    open(d, Codex);
    assert_eq!(d.isle.page, Some(Codex));
    assert!(d.isle.items().next().is_none());
    capture(d, "Codex-Empty");
    let first = d.isle.feed.sessions[1].clone();
    let other = feed::Card {
        id: "other".into(),
        title: "窗口交互".into(),
        body: "已调整隐藏动画。".into(),
        ..first.clone()
    };
    d.isle.feed.unread = vec![first.clone(), other.clone()];
    d.redraw_island();
    capture(d, "Codex");
    assert_eq!(d.isle.footer(), 47 + 58 + 58);
    d.panel_click(66, 111, 438);
    assert_eq!(
        d.isle.activated.take(),
        Some((NotificationApp::Codex, other.id))
    );
    assert!(d.isle.page.is_none());
    open(d, Codex);
    assert!(d.isle.items().eq([&first]));
    d.panel_click(90, 66, 438);
    assert_eq!(
        d.isle.activated.take(),
        Some((NotificationApp::Codex, first.id))
    );
    assert!(!d.isle.feed.has_unread());
    d.isle.feed.unread = messages.clone();
    open(d, Alerts);
    assert_eq!(d.isle.page, Some(Alerts));
    assert_eq!(d.isle.items().count(), 2);
    capture(d, "Alerts");
    d.panel_click(90, 66, 438);
    assert_eq!(
        d.isle.activated.take(),
        Some((NotificationApp::WeChat, "session_item_demo".into()))
    );
    assert_eq!(d.isle.feed.unread, messages[1..]);
    open(d, Preview);
    assert_eq!(d.isle.items().count(), 1);
    d.panel_click(90, 66, 438);
    assert!(!d.isle.feed.has_unread());
    assert_eq!(
        d.isle.activated.take(),
        Some((NotificationApp::Codex, messages[1].id.clone()))
    );
    assert!(d.isle.page.is_none());
    open(d, Weather);
    assert_eq!(d.isle.page, Some(Weather));
    capture(d, "SetCity");
    d.panel_click(330, 21, 438);
    assert_eq!(d.page, Settings);
    assert_eq!(d.options.tab, TAB);
    d.show(Closed);
    open(d, Weather);
    d.isle.weather.city = "示例".into();
    d.isle.weather.now = Some(weather::Forecast {
        city: "示例城市".into(),
        trend: -5,
        temp: 12,
        code: 2,
        facts: "体感 10°    湿度 68%    风速 8 km/h".into(),
        advice: "毛衣搭配外套，出门带伞".into(),
        sun: "06:42 – 17:12".into(),
        days: (0..9)
            .map(|j| weather::Day {
                date: format!("12/{}", 13 + j),
                weekday: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][j % 7],
                code: [2, 3, 61, 71, 0, 1, 95][j % 7],
                lo: 4 - (j % 4) as i32,
                hi: 14 - (j % 5) as i32,
                rain: Some([40, 10, 70, 60, 0, 0, 75][j % 7]),
            })
            .collect(),
    });
    capture(d, "Forecast");
    d.isle.scroll(1);
    assert_eq!(d.isle.top(), 1);
    d.isle.scroll(-1);
    assert_eq!(d.isle.top(), 0);
    d.isle.scroll(40);
    assert_eq!(d.isle.top(), 2);
    open(d, Weather);
    assert_eq!(d.isle.page, None);
    let old = d.data.settings.clone();
    wallpaper::init_island(&mut d.data.settings);
    d.data.settings["appearance"]["islandGlassMaterial"] = "PureBlack".into();
    assert_eq!(wallpaper::glass(&d.data, LAYER).0, 4);
    assert_eq!(wallpaper::glass(&d.data, EXPANDED).0, 0);
    capture(d, "Black");
    d.isle.look = (4., 0.);
    capture(d, "GazeRight");
    d.isle.look = (0., 0.);
    if !d.island.is_null() {
        let isolated = d.isolated;
        d.isolated = false;
        let shell_id = d.watch_shell();
        assert!(shell_id != 0 && d.isle.feed.listening);
        assert_eq!(d.watch_shell(), shell_id);
        assert!(d.isle.feed.listening);
        unsafe {
            DeregisterShellHookWindow(d.island);
        }
        d.isolated = isolated;
    }
    let (area, mut frame) = d.island_surface().unwrap();
    let target = POINT {
        x: area.x + area.w + 999,
        y: area.y + area.h,
    };
    let before = frame.snapshot_pixels();
    assert!(frame.gaze(area, target).unwrap().0 > 0.);
    assert!(before != frame.snapshot_pixels());
    for _ in 0..20 {
        frame.gaze(area, target);
    }
    assert!(frame.gaze(area, target).is_none());
    let pix = frame.snapshot_pixels();
    assert_eq!(&pix[..4], &[0, 0, 0, 255]);
    d.data.settings = old;
    d.isle = State::default();
    d.options = settings::Options::default();
}
#[test]
fn message_pulse_fades_to_black_and_back() {
    let level = |ms| LinePulse::level(Duration::from_millis(ms));
    assert_eq!((level(0), level(800), level(1600)), (255, 0, 255));
    for t in 0..800 {
        assert!(level(t) >= level(t + 1));
        assert!(level(t + 800) <= level(t + 801));
    }
}
#[test]
fn sentence_wraps_after_punctuation() {
    let message = format!("{}，再试一次。", "好".repeat(25));
    let rows: Vec<_> = lines(&message).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1], "再试一次。");
    assert_eq!(rows.concat(), message);
}
#[test]
fn eye_drag_threshold_snap_and_limits() {
    let work = r(-200, 0, 1800, 1000);
    let g = Grab {
        cursor: POINT { x: 400, y: 30 },
        origin: r(350, 0, 700, 60),
        scale: 1.5,
        moved: None,
    };
    assert_eq!(g.position(POINT { x: 406, y: 30 }, work), None);
    assert_eq!(g.position(POINT { x: 410, y: 39 }, work), Some((0, 0)));
    assert_eq!(g.position(POINT { x: 550, y: 75 }, work), Some((100, 30)));
    assert_eq!(
        g.position(POINT { x: -2000, y: 900 }, work),
        Some((-900, 300))
    );
}
#[test]
fn fold_uses_monotonic_centered_frames() {
    let a = r(100, 20, 600, 60);
    let b = r(150, 0, 500, 15);
    let mut last = a;
    for n in 0..=20 {
        let (v, alpha) = Fold::sample(a, b, n as f32 / 20.);
        assert!(v.h <= last.h && v.w <= last.w && v.y <= last.y);
        assert_eq!(v.x + v.w / 2, 400);
        assert!((0.0..=1.0).contains(&alpha));
        last = v;
    }
    assert_eq!(last, b);
    assert_eq!(Fold::sample(b, a, 1.).0, a);
}
#[test]
fn slots_fit_every_width() {
    for w in 160..=720 {
        {
            let layout = slots(w, true);
            let compact = slots(w, false);
            assert!(compact.iter().all(|s| s.0 != Preview));
            assert!(
                compact
                    .windows(2)
                    .all(|pair| pair[0].1 + pair[0].2 <= pair[1].1)
            );
            for &(slot, x, n) in &compact {
                assert!(x >= 0 && x + n <= w, "{w} {slot:?}");
                assert_eq!(header_target(w, x + n / 2, false), Some(slot));
            }
            let mut end = 0;
            assert!(
                layout
                    .windows(2)
                    .any(|a| a[0].0 == Alerts && a[1].0 == Preview && a[1].2 >= 38)
            );
            for (slot, x, width) in layout {
                assert!(x >= end && x + width <= w, "{w} {slot:?}");
                end = x + width;
            }
        }
    }
    assert_eq!(slots(386, true).len(), 7);
    let layout = slots(466, true);
    assert_eq!(layout[0], (Eyes, 18, 34));
    assert_eq!(layout[1], (Alerts, 66, 28));
    assert_eq!(layout[3], (Time, 269, 54));
}
#[test]
fn centered_scaled_clamped_and_clear_of_console() {
    let work = r(0, 0, 2560, 1520);
    let bar = r(650, 12, 1260, 88);
    assert_eq!(
        place(work, R::default(), 1.5, 386, 40, 0, 0),
        r(990, 0, 579, 60)
    );
    assert_eq!(place(work, bar, 1.5, 216, 38, 0, 12).y, 112);
    let small = r(0, 0, 800, 540);
    assert_eq!(
        place(small, R::default(), 2., 720, 60, 900, 300),
        r(0, 420, 800, 120)
    );
    assert_eq!(place(work, bar, 1., 160, 38, -900, 0).y, 0);
}

#[test]
fn notification_line_boundaries() {
    assert_eq!(lines("").next(), None);
    let text = "A".repeat(50) + "中";
    let mut rows = lines(&text);
    assert_eq!(rows.next(), Some(&text[..50]));
    assert_eq!(rows.next(), Some("中"));
    assert_eq!(rows.next(), None);
    assert_eq!(
        lines(&"鱼".repeat(100))
            .take(3)
            .map(str::len)
            .sum::<usize>(),
        225
    );
}
