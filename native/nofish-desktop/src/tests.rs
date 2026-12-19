use super::*;
use serde_json::json;
use std::fs;
struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("nofish-native-test-{}-{name}", std::process::id()));
        fs::create_dir(&p).unwrap();
        for (file, content) in [
            ("apps.json", json!({"items":[]})),
            (
                "settings.json",
                json!({"dock":{"folders":[{"style":"Development","items":[]},{"style":"Files","directories":[]}]},"launcher":{"rows":1,"columns":2},"keep":{"future":123}}),
            ),
            ("dock-layout.json", json!({"pinnedItemIds":[]})),
            (
                "launcher-layout.json",
                json!({"pages":[],"schemaVersion":2}),
            ),
        ] {
            fs::write(p.join(file), content.to_string()).unwrap();
        }
        Self(p)
    }
    fn load(&self) -> Data {
        Data::load(self.0.clone()).unwrap()
    }
    fn file(&self, name: &str) -> String {
        let p = self.0.join(name);
        fs::write(&p, "original").unwrap();
        p.to_string_lossy().into()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn launcher_pages_and_pin_are_independent() {
    let f = Fixture::new("launcher");
    let mut d = f.load();
    let paths = [f.file("一.txt"), f.file("二.txt"), f.file("三.txt")];
    d.add(None, &paths, false).unwrap();
    d.add(None, &paths, false).unwrap();
    d.add(None, &paths[2..], true).unwrap();
    assert_eq!(list(&d.layout["pages"]).len(), 2);
    let third = d.launcher()[2].clone();
    d.rearrange(None, &third, Some(0), false).unwrap();
    assert_eq!(f.load().launcher()[0].target, third.target);
    d.rearrange(None, &third, None, false).unwrap();
    let reload = f.load();
    assert_eq!(reload.launcher().len(), 2);
    assert_eq!(reload.pinned()[0].id, third.id);
    assert_eq!(fs::read_to_string(&third.target).unwrap(), "original");
}
#[test]
fn release_only_the_last_reference_and_keep_the_file() {
    let f = Fixture::new("references");
    let mut d = f.load();
    let paths = [f.file("keep.exe")];
    d.add(None, &paths, false).unwrap();
    d.add(None, &paths, true).unwrap();
    let app = d.launcher().remove(0);
    d.edit("settings.json", |s| {
        s["dock"]["folders"][0]["items"] = json!([{"source":app.id}])
    })
    .unwrap();
    d.rearrange(None, &app, None, false).unwrap();
    d.rearrange(None, &app, None, true).unwrap();
    assert_eq!(f.load().folder(0)[0].target, paths[0]);
    d.rearrange(Some(0), &app, None, false).unwrap();
    assert!(list(&f.load().apps["items"]).is_empty());
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), "original");
}
#[test]
fn retain_entry_when_another_instance_pins_it() {
    let f = Fixture::new("external-pin");
    let mut d = f.load();
    let paths = [f.file("shared.exe")];
    d.add(None, &paths, false).unwrap();
    let app = d.launcher().remove(0);
    f.load().add(None, &paths, true).unwrap();
    d.rearrange(None, &app, None, false).unwrap();
    assert_eq!(f.load().pinned()[0].id, app.id);
}
#[test]
fn folder_drag_deduplicates_and_preserves_files() {
    let f = Fixture::new("folder");
    let mut d = f.load();
    let paths = [f.file("x.txt"), f.file("y.txt")];
    d.add(Some(0), &paths, false).unwrap();
    d.add(Some(0), &paths, false).unwrap();
    assert_eq!(d.folder(0).len(), 2);
    let second = d.folder(0)[1].clone();
    d.rearrange(Some(0), &second, Some(0), false).unwrap();
    assert_eq!(f.load().folder(0)[0].target, paths[1]);
    d.rearrange(Some(0), &second, None, false).unwrap();
    assert_eq!(d.folder(0).len(), 1);
    assert_eq!(fs::read_to_string(&second.target).unwrap(), "original");
    assert_eq!(f.load().settings["keep"]["future"], 123);
}
#[test]
fn multiple_directory_mappings_only() {
    let f = Fixture::new("mapping");
    let mut d = f.load();
    let p = f.0.join("sub");
    fs::create_dir(&p).unwrap();
    d.add(
        Some(1),
        &[
            f.file("demo.txt"),
            p.to_string_lossy().into(),
            f.0.to_string_lossy().into(),
        ],
        false,
    )
    .unwrap();
    assert_eq!(d.folder(1).len(), 2);
    d.rearrange(Some(1), &d.folder(1)[0], None, false).unwrap();
    assert!(p.is_dir());
    assert_eq!(f.load().folder(1).len(), 1);
}
#[test]
fn stale_edit_rejected() {
    let f = Fixture::new("conflict");
    let mut d = f.load();
    let mut external = f.load();
    external
        .edit("settings.json", |v| v["new"] = json!(1))
        .unwrap();
    assert!(d.edit("settings.json", |v| v["new"] = json!(2)).is_err());
    assert_eq!(f.load().settings["new"], 1);
}
#[test]
fn search_chinese_pinyin_and_clear() {
    let f = Fixture::new("search");
    let mut d = f.load();
    d.add(None, &[f.file("开发工具.exe")], false).unwrap();
    d.catalog = SearchApp::index(vec![App::path("调试工具.exe"), App::path("开发记录.pdf")]);
    assert!(d.search("记录").is_empty());
    for q in ["开发", "kaifa", "kfgj", "KF"] {
        assert_eq!(d.search(q)[0].title, "开发工具");
    }
    assert_eq!(d.search("调试")[0].title, "调试工具");
    assert_eq!(d.search("").len(), 1);
}
#[test]
fn restore_only_the_damaged_document() {
    let f = Fixture::new("restore");
    let mut d = f.load();
    d.add(None, &[f.file("keep.exe")], false).unwrap();
    d.edit("settings.json", |v| v["new"] = json!(true)).unwrap();
    fs::write(f.0.join("settings.json"), "broken").unwrap();
    fs::write(f.0.join("apps.json"), r#"{"items":"broken"}"#).unwrap();
    fs::remove_file(f.0.join("launcher-layout.json")).unwrap();
    let restored = f.load();
    assert_eq!(restored.settings, d.settings);
    assert_eq!(restored.launcher().len(), 1);
    assert_eq!(restored.apps, d.apps);
    assert_eq!(restored.layout, d.layout);
    assert_eq!(
        fs::read_dir(f.0.join("recovery"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "corrupt"))
            .count(),
        2
    );
    let p = f.0.join("settings.json");
    fs::write(&p, "incomplete").unwrap();
    d.edit("settings.json", |v| v["after"] = json!(2)).unwrap();
    assert_eq!(f.load().settings["new"], true);
    assert_eq!(f.load().settings["after"], 2);
    fs::write(&p, "bad").unwrap();
    fs::write(f.0.join("recovery/settings.json"), "bad").unwrap();
    fs::write(
        f.0.join("settings.json.bak"),
        r#"{"dock":{},"legacy":true}"#,
    )
    .unwrap();
    assert_eq!(f.load().settings["legacy"], true);
    fs::write(&p, "bad").unwrap();
    fs::write(f.0.join("recovery/settings.json"), "bad").unwrap();
    fs::write(f.0.join("settings.json.bak"), "bad").unwrap();
    assert_eq!(f.load().folders().len(), 4);
    fs::remove_file(&p).unwrap();
    fs::create_dir(&p).unwrap();
    assert!(Data::load(f.0.clone()).is_err());
    assert!(p.is_dir());
}

#[test]
fn desktop_messages_are_distinct() {
    let mut ids = [
        SHOW,
        HIDE,
        EXIT,
        TOGGLE,
        TRAY,
        RESIZE,
        SHOW_SETTINGS,
        FRAME,
        CONTROL_READY,
        ADMIN_FAILED,
        APPBAR_CALLBACK,
        APPBAR_REPOSITION,
        FILES_DONE,
        OPEN_FAILED,
        LIST_DONE,
        TRAY_DONE,
        SEARCH_DONE,
        SEARCH_INSTALLED,
        AUDIO_CHANGED,
        SHELL_RESTART,
        CAPTURE_LOST,
        MENU_CLOSED,
        QUICK_DONE,
        TRAY_CHECKED,
    ];
    ids.sort_unstable();
    assert!(ids.windows(2).all(|pair| pair[0] != pair[1]));
}

#[test]
fn game_shortcut_can_be_cancelled_or_cleared() {
    let f = Fixture::new("game-key");
    let _graphics = UiRuntime::start().unwrap();
    let mut d = Desk::new(f.load(), true);
    d.page = Settings;
    d.options.tab = 1;
    let original = d.data.settings.clone();
    assert_eq!(game::caption(game::shortcut(&d.data)), "Ctrl+Alt+G");
    d.pref(settings::Op::WakeKey);
    d.record_wake_key(VK_ESCAPE);
    assert!(!d.options.recording_key);
    assert_eq!(original, d.data.settings);
    d.pref(settings::Op::WakeKey);
    d.record_wake_key(VK_DELETE);
    assert_eq!(game::shortcut(&f.load()), 0);
    assert!(!d.options.recording_key);
}

#[test]
fn floating_console_keeps_its_offset_with_a_reserved_taskbar() {
    let f = Fixture::new("reserved-console");
    let _graphics = UiRuntime::start().unwrap();
    let mut d = Desk::new(f.load(), true);
    for (dpi, height) in [(1.0, 44), (1.5, 66), (2.0, 88)] {
        d.scale = dpi;
        d.work = r(240, 0, 2320, 1600);
        d.console = Default::default();
        d.render_bar();
        let original = d.bar;
        d.work.h -= height;
        let strip = r(0, d.work.h, 2560, height);
        d.console.strip = Some(strip);
        d.console.registered = true;
        d.render_bar();
        assert_eq!(d.bar, original);
        d.console.taskbar = true;
        d.render_bar();
        assert_eq!(d.bar, strip);
        d.console.taskbar = false;
        d.render_bar();
        assert_eq!(d.bar, original);
        assert_eq!(d.work.h, 1600 - height);
        assert_eq!(d.console.strip, Some(strip));
        d.console.registered = false;
        assert_eq!(d.console.floating_work(d.work), d.work);
    }
}

#[test]
fn restore_only_fits_the_original_window_once() {
    let f = Fixture::new("restore-once");
    let _graphics = UiRuntime::start().unwrap();
    let mut d = Desk::new(f.load(), true);
    let app = (1usize as HWND, 123);
    let other = (2usize as HWND, 456);
    // 模拟已有新窗口等待定位，避免在单元测试里注册系统定时器。
    d.console.openings.push(other);
    d.console.last_covering = Some(app);
    d.track_restore(Some(app.0 as usize));
    assert_eq!(d.console.last_covering, Some(app));
    assert_eq!(d.console.openings, [other]);
    d.track_restore(None);
    assert_eq!(d.console.openings.pop(), Some(app));
    d.track_restore(None);
    assert_eq!(d.console.openings, [other]);
}

#[test]
fn new_window_limits_follow_both_surfaces_and_dpi() {
    let f = Fixture::new("opening-space");
    let _graphics = UiRuntime::start().unwrap();
    let mut d = Desk::new(f.load(), true);
    d.work = r(240, 0, 2320, 1600);
    let work = RECT {
        left: 240,
        top: 0,
        right: 2560,
        bottom: 1600,
    };
    for (dpi, height, y, size, offset, top, bottom) in [
        (1.5, 40, 0, 0.7, -23, 69, 1469),
        (1.5, 60, 20, 1.0, -40, 129, 1423),
        (1.0, 26, 10, 1.0, -10, 42, 1512),
    ] {
        d.scale = dpi;
        d.data.settings["island"] = json!({"height":height, "top":y});
        d.data.settings["dock"]["sizeScale"] = size.into();
        d.data.settings["dock"]["offsetY"] = offset.into();
        d.render_bar();
        assert_eq!(d.opening_space(work), Some(r(240, top, 2320, bottom - top)));
    }
    d.data.settings["island"]["enabled"] = false.into();
    assert_eq!(d.opening_space(work).unwrap().y, 0);
}

#[test]
fn console_performance_precedes_controls_in_both_layouts() {
    let f = Fixture::new("console-status-order");
    let _graphics = UiRuntime::start().unwrap();
    for taskbar in [false, true] {
        let mut d = Desk::new(f.load(), true);
        d.work = r(0, 0, 2560, 1600);
        d.scale = 1.5;
        d.net = 2;
        d.perf = (100, 100);
        d.volume = 100;
        d.data.settings["dock"]["showStatusBar"] = true.into();
        running::demo(&mut d);
        if !taskbar {
            d.console.taskbar = false;
            d.console.strip = None;
        }
        for battery in [(-1, false), (76, true)] {
            d.battery = battery;
            for perf in [false, true] {
                d.data.settings["dock"]["statusBarSecondaryItems"] = if perf {
                    json!(["performance"])
                } else {
                    json!([])
                };
                let mut layout = None;
                for clickable in [true, false] {
                    d.data.settings["dock"]["openTaskManagerOnClick"] = clickable.into();
                    let c = d.render_bar();
                    let hit = |action| {
                        d.bar_hits
                            .iter()
                            .find(|(_, a)| *a == action)
                            .map(|(b, _)| *b)
                    };
                    let center = hit(Go(Center)).unwrap();
                    let tray = hit(Go(Tray)).unwrap();
                    let clock = hit(Go(Calendar)).unwrap();
                    assert_eq!(hit(Perf).is_some(), perf && clickable);
                    if let Some(b) = hit(Perf) {
                        assert_eq!(b.x + b.w, center.x);
                        assert!(b.x >= c.width - c.status_width);
                    }
                    assert_eq!(center.x + center.w, tray.x);
                    assert_eq!(tray.x + tray.w, clock.x);
                    assert_eq!(clock.x + clock.w, c.width - 12);
                    let current = (center, tray, clock, c.status_width);
                    assert_eq!(*layout.get_or_insert(current), current);
                }
            }
        }
    }
}

#[test]
fn console_hover_stays_connected_over_transparent_icons_and_gaps() {
    let f = Fixture::new("console-hit-band");
    let _graphics = UiRuntime::start().unwrap();
    for scale in [1., 1.5, 2.] {
        for placement in ["BottomCenter", "TopCenter", "Taskbar"] {
            let mut d = Desk::new(f.load(), true);
            d.work = r(0, 0, 2560, 1600);
            d.scale = scale;
            running::demo(&mut d);
            if placement != "Taskbar" {
                d.console.taskbar = false;
                d.console.strip = None;
            }
            d.data.settings["dock"]["placement"] = placement.into();
            d.data.settings["dock"]["offsetY"] = 0.into();
            d.data.settings["appearance"] =
                json!({"dockGlassMaterial":"PlainGlass","dockGlassTransparency":1.0});
            // 只在内存中绘制，测试窗口不参与桌面交互。
            d.console.hidden = true;
            let mut frame = d.build_frame(true).unwrap();
            frame.paint(&mut d, 0., true);
            let idle = frame.snapshot_pixels();
            let width = d.bar.w as usize;
            let height = idle.len() / 4 / width;
            let extra = height - d.bar.h as usize;
            let top = if placement == "TopCenter" { 0 } else { extra };
            let slots = d
                .bar_hits
                .iter()
                .take_while(|(_, a)| motion::magnifiable(*a))
                .collect::<Vec<_>>();
            let first = slots[0].0;
            let last = slots.last().unwrap().0;
            let px = |n: i32| (n as f64 * scale).round() as usize;
            let start = px(first.x);
            let end = px(last.x + last.w);
            let alpha = |bits: &[u8], x: usize, y: usize| bits[(y * width + x) * 4 + 3];
            let mid = top + d.bar.h as usize / 2;
            let extra_y = if top == 0 { d.bar.h as usize } else { top - 1 };
            assert!(extra > 0);
            for x in start..end {
                assert_ne!(alpha(&idle, x, mid), 0, "{placement} {scale} x={x}");
                assert_eq!(alpha(&idle, x, extra_y), 0);
            }
            assert_eq!(alpha(&idle, 0, mid), 0);
            let (slot, act) = *slots[1];
            let x = slot.x as f64 + slot.w as f64 / 2.;
            d.hover(true, act, x);
            d.frame(0.5);
            frame.paint(&mut d, 0., true);
            let up = frame.snapshot_pixels();
            let center = (x * scale) as usize;
            for p in center - 4..center + 4 {
                assert_ne!(
                    alpha(&up, p, extra_y),
                    0,
                    "{placement} {scale} raised x={p}"
                );
            }
            assert_eq!(alpha(&up, width - 1, extra_y), 0);
            d.hover(true, Blank, -1.);
            d.frame(0.5);
            frame.paint(&mut d, 0., true);
            assert!(idle == frame.snapshot_pixels());
        }
    }
}

#[test]
fn console_sweep_crosses_separators_without_restarting_zoom() {
    let f = Fixture::new("console-sweep");
    let _graphics = UiRuntime::start().unwrap();
    let mut baseline = Vec::new();
    for material in ["PlainGlass", "FrostedGlass", "AndroidLiquidGlass"] {
        let mut d = Desk::new(f.load(), true);
        d.scale = 1.5;
        d.work = r(0, 0, 2560, 1600);
        running::demo(&mut d);
        d.console.hidden = true;
        d.data.settings["appearance"] = json!({
            "dockGlassMaterial": material,
            "dockGlassTransparency": if material == "PlainGlass" {1.0} else {0.3}
        });
        let mut frame = d.build_frame(true).unwrap();
        frame.paint(&mut d, 0., true);
        let slots: Vec<_> = d
            .bar_hits
            .iter()
            .copied()
            .take_while(|(_, a)| motion::magnifiable(*a))
            .collect();
        let start = slots.first().unwrap().0.x;
        let last = slots.last().unwrap().0;
        let width = d.bar.w as usize;
        let y = frame.snapshot_pixels().len() / (width * 4) - d.bar.h as usize / 2;
        let mut trace = Vec::new();
        for x in (start + 1..last.x + last.w).step_by(3) {
            let px = (x as f64 * d.bar_scale).round() as usize;
            let pixels = frame.snapshot_pixels();
            assert!(pixels[(y * width + px) * 4 + 3] > 0, "{material} x={x}");
            let action = slots
                .iter()
                .find(|(b, _)| x >= b.x && x < b.x + b.w)
                .map_or(Blank, |&(_, a)| a);
            d.hover(true, action, x as f64);
            d.frame(1. / 120.);
            frame.paint(&mut d, 1. / 120., false);
            trace.push(d.motion.scale(3));
        }
        // 在应用分隔线后的首个运行图标上，单向横扫应当只有一个峰值。
        let peak = trace
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap()
            .0;
        assert!(trace[peak] > 1.4);
        assert!(trace[..=peak].windows(2).all(|v| v[0] <= v[1]));
        assert!(trace[peak..].windows(2).all(|v| v[0] >= v[1]));
        if baseline.is_empty() {
            baseline = trace;
        } else {
            assert_eq!(trace, baseline);
        }
    }
}

#[test]
fn menu_dismissal_clears_zoom_without_another_mouse_move() {
    let f = Fixture::new("dismiss-hover");
    let mut d = Desk::new(f.load(), true);
    unsafe {
        // 隐藏测试窗口，确保鼠标在窗口外，模拟离开消息被菜单循环取走。
        d.main = window("NofishHoverTestBar").unwrap();
        d.console.hidden = true;
        d.bar_hits.push((r(0, 0, 44, 44), Running(0)));
        d.hover(true, Running(0), 22.);
        d.frame(0.6);
        assert!(d.motion.scale(0) > 1.5);
        SendMessageW(d.main, WM_EXITMENULOOP, 1, 0);
        let mut msg = MSG::default();
        assert_ne!(
            PeekMessageW(&mut msg, d.main, MENU_CLOSED, MENU_CLOSED, PM_REMOVE),
            0
        );
        assert!(d.event(&msg));
        assert_eq!(d.motion.bar, Blank);
        d.frame(0.6);
        assert_eq!(d.motion.scale(0), 1.);
        DestroyWindow(d.main);
    }
}

#[test]
fn native_drop_hits_and_clear() {
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::Win32::UI::Shell::DROPFILES;
    let f = Fixture::new("hit");
    let first = f.file("first.txt");
    let second = f.file("second.txt");
    unsafe {
        let _graphics = UiRuntime::start().expect("GDI+ initialization");
        {
            let mut d = Desk::new(f.load(), true);
            d.main = window(BAR).unwrap();
            d.pop = window(POP).unwrap();
            outside::check_registration(d.pop);
            console_hide::check_window_events(d.main);
            controls::check_idle_worker(&mut d);
            let broadcast = explorer::broadcast();
            assert_ne!(broadcast, 0);
            SendMessageW(d.main, broadcast, 0, 0);
            let mut recovery = MSG::default();
            assert_ne!(
                PeekMessageW(
                    &mut recovery,
                    d.main,
                    SHELL_RESTART,
                    SHELL_RESTART,
                    PM_REMOVE
                ),
                0
            );
            assert_eq!(recovery.hwnd, d.main);
            // Work areas can have a negative origin, a reserved left edge,
            // different DPI, or lose a display during a drag.
            let secondary = display::Display {
                bounds: r(-1920, -240, 1920, 1080),
                work: r(-1800, -240, 1800, 1010),
                scale: 1.25,
            };
            d.popup_display = Some(secondary);
            d.select(Launcher);
            drop(d.render());
            assert_eq!(d.panel_scale(), 1.25);
            assert_eq!(d.panel.x + d.panel.w / 2, -900);
            d.select(Settings);
            d.options.center = Some((-1500, -50));
            drop(d.render());
            assert_eq!(d.panel.x, -1800);
            assert_eq!(d.panel.y, -240);
            let primary = d.work;
            let scale = d.scale;
            d.popup_display = None;
            d.scale = 2.;
            d.work = r(0, 0, 1024, 720);
            drop(d.render());
            assert_eq!(d.panel.x, 0);
            assert_eq!(d.panel.y, 0);
            assert!(d.panel.right() <= 1024 && d.panel.bottom() <= 720);
            d.options.center = None;
            d.work = primary;
            d.scale = scale;
            d.select(Closed);
            if std::env::var_os("NF_CHECK_ENDPOINT").is_some() {
                volume::check_live(d.main);
            }
            // The isolated desk has no running tasks or dynamic performance
            // readout. A stable tick must not allocate even the first frame.
            let tick = MSG {
                hwnd: d.main,
                message: WM_TIMER,
                wParam: STATUS_TIMER,
                ..Default::default()
            };
            for _ in 0..2 {
                d.last = 1;
                d.bar_frame = None;
                d.event(&tick);
                if d.bar_frame.is_none() {
                    break;
                } // A minute boundary may update once.
            }
            assert!(d.bar_frame.is_none());
            d.date = (0, 0, 0);
            d.event(&tick);
            assert!(d.bar_frame.is_some());
            d.redraw_bar();
            d.island = window(island::CLASS).unwrap();
            island::test_panel(&mut d);
            running::check_layout(&mut d);
            motion::check_bar_transition(&mut d);
            tray_recovery::check_exit(&mut d);
            let saved = d.data.settings.clone();
            d.select(Center);
            d.redraw();
            assert!(d.hits.iter().any(|(_, act)| *act == GameMode));
            d.click(GameMode, 0);
            // Isolated renders must never start a second process or change the desktop.
            assert!(d.game.is_none());
            assert_eq!(d.data.settings, saved);
            d.select(Closed);
            d.redraw_bar();
            DestroyWindow(d.island);
            d.island = null_mut();
            d.select(Settings);
            d.redraw();
            // Inactive preferences stay visible. Moving the layered window
            // must survive a re-render and must not change the saved layout.
            let old_panel = d.panel;
            let point = |x: i32, y: i32| ((y as isize) << 16) | x as isize;
            let mut drag = MSG {
                hwnd: d.pop,
                message: WM_LBUTTONDOWN,
                lParam: point(30, 24),
                ..Default::default()
            };
            assert!(d.event(&drag));
            assert!(d.options.grab.is_some());
            drag.message = WM_MOUSEMOVE;
            drag.wParam = 1;
            drag.lParam = point(112, 71);
            assert!(d.event(&drag));
            let moved = d.work.fit(
                (old_panel.x + 82).into(),
                (old_panel.y + 47).into(),
                old_panel.w,
                old_panel.h,
            );
            assert_eq!(d.panel, moved);
            drag.message = WM_LBUTTONUP;
            drag.wParam = 0;
            drag.lParam = point(30, 24);
            assert!(d.event(&drag));
            assert!(d.options.grab.is_none());
            for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                drag.message = m;
                assert!(d.event(&drag));
                assert_eq!(d.page, Settings);
                assert_eq!(d.panel, moved);
            }
            drag.message = WM_TIMER;
            drag.wParam = DISMISS_TIMER;
            assert!(d.event(&drag));
            assert_eq!(d.page, Settings);
            d.redraw();
            assert_eq!(d.panel, moved);
            let mut bounds = RECT::default();
            assert_ne!(GetWindowRect(d.pop, &mut bounds), 0);
            assert_eq!((bounds.left, bounds.top), (moved.x, moved.y));
            let click = |d: &mut Desk, a: Action| {
                let b = d
                    .hits
                    .iter()
                    .find(|(_, k)| *k == a)
                    .unwrap_or_else(|| panic!("Missing hit target {a:?} on tab {}", d.options.tab))
                    .0;
                let scale = d.panel_scale();
                let xy = (((b.y + b.h / 2) as f64 * scale) as isize) << 16
                    | ((b.x + b.w / 2) as f64 * scale) as isize;
                for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                    assert!(d.event(&MSG {
                        hwnd: d.pop,
                        message,
                        lParam: xy,
                        ..Default::default()
                    }));
                }
            };
            use settings::{Op::*, Range::*};
            use window_motion::Style;
            for tab in 0..settings::TABS.len() {
                click(&mut d, Pref(Tab(tab)));
                assert_eq!(d.options.tab, tab);
                for (idx, &(b, action)) in d.hits.iter().enumerate() {
                    assert!(
                        b.x >= 0
                            && b.y >= 0
                            && b.right() <= settings::SIZE.0.into()
                            && b.bottom() <= settings::SIZE.1.into(),
                        "out of bounds: {action:?}"
                    );
                    for &(other, target) in &d.hits[..idx] {
                        assert!(
                            b.right() <= other.x.into()
                                || other.right() <= b.x.into()
                                || b.bottom() <= other.y.into()
                                || other.bottom() <= b.y.into(),
                            "overlap on tab {tab}: {action:?} and {target:?}"
                        );
                    }
                }
            }
            click(&mut d, Pref(Tab(settings::ABOUT)));
            click(&mut d, Pref(Privacy));
            assert!(d.options.privacy);
            {
                click(&mut d, Pref(Tab(settings::SPONSOR)));
                assert_eq!(d.options.tab, settings::SPONSOR);
                assert!(!d.options.privacy);
                assert!(
                    d.hits.iter().all(|(_, action)| matches!(
                        action,
                        Pref(Tab(_)) | Go(Closed) | Go(FontList) | Quit
                    )),
                    "只读页面不应触发额外操作"
                );
                click(&mut d, Pref(Tab(settings::ABOUT)));
                click(&mut d, Pref(Privacy));
            }
            click(&mut d, Pref(Privacy));
            assert!(!d.options.privacy);
            click(&mut d, Pref(Tab(0)));
            assert_eq!(Style::selected(&d.data), Style::Pop);
            for style in [Style::Glide, Style::Pop] {
                click(&mut d, Pref(WindowStyle(style)));
                assert_eq!(Style::selected(&f.load()), style);
                assert!(d.window_animation_enabled());
            }
            let windows = Pref(Toggle("appearance", "windowAnimation"));
            assert!(d.window_animation_enabled());
            click(&mut d, windows);
            assert_eq!(f.load().settings["appearance"]["windowAnimation"], false);
            assert!(d.window_effect().is_none());
            click(&mut d, Pref(WindowStyle(Style::Glide)));
            assert_eq!(Style::selected(&f.load()), Style::Glide);
            assert!(d.window_effect().is_none());
            click(&mut d, windows);
            assert!(d.window_animation_enabled());
            assert!(d.enhanced());
            let mut bar = RECT::default();
            assert_ne!(GetWindowRect(d.main, &mut bar), 0);
            let pad = d.bar.y - bar.top;
            assert!(pad > 0);
            let launcher_slot = d.bar_hits[0].0;
            let x = ((launcher_slot.x + launcher_slot.w / 2) as f64 * d.bar_scale) as i32;
            // 用实际图标中心和放大预留区定位，覆盖不同缩放比例下的悬停与移出。
            let mut hover = MSG {
                hwnd: d.main,
                message: WM_MOUSEMOVE,
                lParam: point(x, pad + d.bar.h / 2),
                ..Default::default()
            };
            let idle = d.bar_frame.as_ref().unwrap().snapshot_pixels();
            assert!(d.event(&hover));
            assert_eq!(d.motion.bar, Go(Launcher));
            d.frame(0.6);
            d.present(true, 0., true);
            assert!(d.motion.scale(0) > 1.55);
            let lifted = d.bar_frame.as_ref().unwrap();
            assert_eq!(lifted.bar_hit(x as f64, pad - 1).0, Some(Go(Launcher)));
            assert!(
                lifted.snapshot_pixels()[..(pad * d.bar.w * 4) as usize]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|px| px[3] > 0)
            );
            hover.message = windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
            assert!(d.event(&hover));
            d.frame(0.6);
            assert_eq!(d.motion.scale(0), 1.);
            hover.message = WM_MOUSEMOVE;
            d.present(true, 0., true);
            assert!(idle == d.bar_frame.as_ref().unwrap().snapshot_pixels());
            // The hit area of status controls stays on the original glass.
            let (clock, _) = d.bar_hits.iter().find(|(_, a)| *a == Go(Calendar)).unwrap();
            hover.lParam = point(
                ((clock.x + clock.w / 2) as f64 * d.bar_scale) as i32,
                pad + d.bar.h / 2,
            );
            d.event(&hover);
            assert_eq!(d.motion.bar, Go(Calendar));
            click(&mut d, Pref(Slide(Opacity(0))));
            assert!((wallpaper::glass(&f.load(), 0).1 - 0.5).abs() < 0.02);
            click(&mut d, Pref(Material(1, 1)));
            assert_eq!(wallpaper::glass(&f.load(), 1).0, 2);
            assert_eq!(wallpaper::glass(&f.load(), island::LAYER), (0, 0.2));
            let (area, initial) = d.island_surface().unwrap();
            let before = initial.snapshot_pixels();
            if area.y == 0 {
                assert!(before[3] > 0);
                assert_eq!(before[before.len() - 1], 0);
            }
            click(&mut d, Pref(Material(island::LAYER, 2)));
            assert!(before != d.island_surface().unwrap().1.snapshot_pixels());
            click(&mut d, Pref(Step(Opacity(island::LAYER), 1)));
            click(&mut d, Pref(Material(island::LAYER, 1)));
            assert_eq!(wallpaper::glass(&f.load(), island::LAYER), (2, 0.21));
            click(&mut d, Pref(Tab(island::TAB)));
            click(&mut d, Pref(HideSettings));
            assert!(d.options.hide_settings);
            for key in [
                "hideFullscreen",
                "hideMaximized",
                "hideIdle",
                "keepWorking",
                "keepUnread",
            ] {
                click(&mut d, Pref(Toggle("island", key)));
                assert_eq!(f.load().settings["island"][key], false);
                click(&mut d, Pref(Toggle("island", key)));
                assert_eq!(f.load().settings["island"][key], true);
            }
            click(&mut d, Pref(Step(IdleSeconds, 1)));
            assert_eq!(f.load().settings["island"]["idleSeconds"], 31);
            click(&mut d, Pref(HideSettings));
            assert!(!d.options.hide_settings);
            click(&mut d, Pref(Toggle("island", "followEyes")));
            assert_eq!(f.load().settings["island"]["followEyes"], false);
            click(&mut d, Pref(Toggle("island", "followEyes")));
            click(&mut d, Pref(EyeColor(0x39c6fa)));
            assert_eq!(island::eye_rgb(&f.load()), 0x39c6fa);
            click(&mut d, Pref(Step(EyeBrightness, -1)));
            assert_eq!(d.options.value(&f.load().settings, EyeBrightness), 99);
            click(&mut d, Pref(Toggle("island", "enabled")));
            assert_eq!(f.load().settings["island"]["enabled"], false);
            click(&mut d, Pref(Toggle("island", "enabled")));
            click(&mut d, Pref(EditCity));
            d.pref_input('州' as usize);
            let start = d
                .panel_frame
                .as_ref()
                .unwrap()
                .input
                .as_ref()
                .unwrap()
                .stops[0];
            d.click(Search, start);
            d.pref_input('杭' as usize);
            d.click(Blank, 0);
            assert_eq!(d.page, Settings);
            assert!(d.panel_frame.as_ref().unwrap().input.is_some());
            d.pref_input(13);
            assert_eq!(f.load().settings["island"]["weatherCity"], "杭州");
            click(&mut d, Pref(ClearCity));
            assert_eq!(f.load().settings["island"]["weatherCity"], "");
            click(&mut d, Pref(Step(CompactWidth, -1)));
            click(&mut d, Pref(Step(IslandWidth, 1)));
            assert_eq!(
                f.load().settings["island"]["compactWidth"].as_f64(),
                Some(319.)
            );
            click(&mut d, Pref(Step(IslandRound, -1)));
            let saved = f.load();
            assert_eq!(saved.settings["island"]["enabled"], true);
            assert_eq!(saved.settings["island"]["width"].as_f64(), Some(467.));
            assert_eq!(saved.settings["island"]["roundness"].as_f64(), Some(0.99));
            click(&mut d, Pref(ResetIsland));
            assert_eq!(
                f.load().settings["island"]["compactWidth"].as_f64(),
                Some(320.)
            );
            assert_eq!(f.load().settings["island"]["width"].as_f64(), Some(466.));
            click(&mut d, Pref(Tab(0)));
            if std::env::var_os("NOFISH_TEST_WALLPAPER").is_some() {
                click(&mut d, Pref(Step(Opacity(2), 1)));
                let stored = f.load();
                assert_eq!(wallpaper::glass(&stored, island::LAYER), (2, 0.21));
                for (kind, area) in [
                    (0, r(85, 170, 460, 78)),
                    (1, r(77, 60, 680, 410)),
                    (2, r(145, 201, 365, 271)),
                ] {
                    let capture = |d: &Desk| {
                        Canvas::new(area, 1.5, &d.data, kind, 25.)
                            .freeze(&[], false)
                            .unwrap()
                            .snapshot_pixels()
                    };
                    let pixels = capture(&d);
                    assert!(!d.data.wallpaper.borrow().unavailable());
                    assert!(capture(&d) == pixels, "缓存命中后图层 {kind} 发生变化");
                    d.data.wallpaper.take();
                    assert!(capture(&d) == pixels, "重新加载后图层 {kind} 发生变化");
                }
                let mut reloaded = Desk::new(stored, true);
                // Compare rendering with identical live readings if the minute rolled over.
                reloaded.island_time = d.island_time;
                reloaded.battery = d.battery;
                assert!(
                    d.island_surface().unwrap().1.snapshot_pixels()
                        == reloaded.island_surface().unwrap().1.snapshot_pixels()
                );
            }
            assert_eq!(d.panel, moved);
            click(&mut d, Pref(Tab(1)));
            for expected in [false, true] {
                click(&mut d, Pref(Toggle("dock", "taskbarMode")));
                assert_eq!(f.load().dock()["taskbarMode"], expected);
            }
            assert_ne!(f.load().dock()["leftAppBar"], true);
            assert_ne!(f.load().dock()["taskbarWithCards"], true);
            for expected in [true, false] {
                click(&mut d, Pref(Toggle("dock", "leftAppBar")));
                let reloaded = f.load();
                assert_eq!(reloaded.dock()["leftAppBar"], expected);
                if expected {
                    click(&mut d, Pref(Toggle("dock", "taskbarWithCards")));
                }
                assert_eq!(f.load().dock()["taskbarWithCards"], true);
                assert_eq!(reloaded.dock()["taskbarMode"], true);
            }
            click(&mut d, Pref(Toggle("dock", "taskbarWithCards")));
            assert_eq!(f.load().dock()["taskbarWithCards"], false);
            assert_ne!(d.data.dock()["disableTaskbar"], true);
            for enabled in [true, false] {
                click(&mut d, Pref(Toggle("dock", "disableTaskbar")));
                assert_eq!(f.load().dock()["disableTaskbar"], enabled);
            }
            click(&mut d, Pref(Position(1)));
            assert_eq!(f.load().dock()["placement"], "BottomCenter");
            click(&mut d, Pref(Tab(2)));
            click(&mut d, Pref(Step(LauncherIcon, 1)));
            assert_eq!(f.load().settings["launcher"]["iconSize"], 57);
            click(&mut d, Pref(Tab(3)));
            click(&mut d, Pref(New(2)));
            click(&mut d, Pref(Variant(2)));
            click(&mut d, Pref(EditName));
            d.pref_input('甲' as usize);
            click(&mut d, Pref(SaveName));
            let loaded = f.load();
            assert_eq!(loaded.folders()[2]["name"], "调试甲");
            assert_eq!(loaded.folders()[2]["iconVariant"], "Solid");
            click(&mut d, Pref(Tab(4)));
            click(&mut d, Pref(Performance));
            let perf_hit = |d: &Desk| d.bar_hits.iter().find(|(_, a)| *a == Perf).map(|(b, _)| *b);
            let area = perf_hit(&d).expect("默认可以点击 CPU 和内存");
            for on in [false, true] {
                click(&mut d, Pref(Toggle("dock", "openTaskManagerOnClick")));
                let saved = f.load();
                assert_eq!(saved.dock()["openTaskManagerOnClick"], on);
                assert!(saved.shows_performance());
                assert_eq!(perf_hit(&d), on.then_some(area));
                assert!(
                    d.bar_hits
                        .iter()
                        .any(|(b, a)| *a == Go(Center) && b.x == area.x + area.w)
                );
            }
            click(&mut d, Pref(Gradient(1)));
            assert_eq!(
                f.load().dock()["statusBarSecondaryItems"],
                json!(["performance"])
            );
            assert_eq!(f.load().settings["keep"]["future"], 123);
            click(&mut d, Go(FontList));
            assert_eq!(d.page, FontList);
            d.select(FontList);
            let _ = d.render();
            let button = d.hits.iter().find(|(_, a)| *a == ChooseFont(1)).unwrap().0;
            let mut select = MSG {
                hwnd: d.pop,
                message: WM_LBUTTONDOWN,
                lParam: ((((button.y + 10) as f64 * d.scale) as isize) << 16) | 50,
                ..Default::default()
            };
            d.event(&select);
            select.message = WM_LBUTTONUP;
            d.event(&select);
            assert_eq!(
                f.load().settings["appearance"]["interfaceFont"],
                "Microsoft YaHei UI"
            );
            d.select(Folder(0));
            let mut units = wide(&first);
            units.extend(wide(&second));
            units.push(0);
            let offset = size_of::<DROPFILES>();
            let handle = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, offset + units.len() * 2);
            assert!(!handle.is_null());
            let bytes = GlobalLock(handle);
            assert!(!bytes.is_null());
            bytes.cast::<DROPFILES>().write_unaligned(DROPFILES {
                pFiles: offset as u32,
                fWide: 1,
                ..Default::default()
            });
            std::ptr::copy_nonoverlapping(
                units.as_ptr(),
                bytes.cast::<u8>().add(offset).cast::<u16>(),
                units.len(),
            );
            GlobalUnlock(handle);
            let mut msg = MSG {
                hwnd: d.pop,
                message: WM_DROPFILES,
                wParam: handle as _,
                ..Default::default()
            };
            assert!(d.event(&msg));
            assert_eq!(d.items.len(), 2);
            let xy = |i| {
                let b = d.hits.iter().find(|(_, a)| *a == Item(i)).unwrap().0;
                (((b.y + b.h / 2) as f64 * d.scale) as isize) << 16
                    | (((b.x + b.w / 2) as f64 * d.scale) as isize)
            };
            let (start, end) = (xy(0), xy(1));
            let base = d.panel_frame.as_ref().unwrap().snapshot_pixels();
            d.motion.popup = Item(0);
            d.present(false, 0.016, false);
            assert_ne!(base, d.panel_frame.as_ref().unwrap().snapshot_pixels());
            d.motion.popup = Item(1);
            d.present(false, 0.016, false);
            d.motion.popup = Blank;
            for _ in 0..40 {
                if !d.present(false, 0.016, false) {
                    break;
                }
            }
            assert_eq!(base, d.panel_frame.as_ref().unwrap().snapshot_pixels());
            msg.wParam = 0;
            msg.message = WM_LBUTTONDOWN;
            msg.lParam = start;
            d.event(&msg);
            msg.message = WM_LBUTTONUP;
            msg.lParam = end;
            d.event(&msg);
            assert_eq!(f.load().folder(0)[0].target, second);
            for folder in [0, 1] {
                d.select(Folder(folder));
                d.items = (0..100).map(|_| App::path(&first)).collect();
                d.redraw();
                assert_eq!(d.scroll.offset, 0);
                assert!(d.scroll.thumb().is_some());
                assert!(!d.hits.iter().any(|(_, a)| matches!(a, Prev | Next)));
                let head = d.panel_frame.as_ref().unwrap().snapshot_pixels();
                msg.message = WM_MOUSEWHEEL;
                msg.wParam = (-30i16 as u16 as usize) << 16;
                d.event(&msg);
                assert!(d.scroll.offset > 0);
                assert_eq!(d.index, 0);
                assert!(
                    d.hits
                        .iter()
                        .all(|(b, a)| !matches!(a, Item(_)) || b.y >= 80)
                );
                let after = d.panel_frame.as_ref().unwrap().snapshot_pixels();
                let header = d.panel.w as usize * 4 * (75. * d.panel_scale()) as usize;
                assert!(head[..header] == after[..header]);
                let thumb = d.scroll.thumb().unwrap();
                let scale = d.panel_scale();
                msg.lParam = point(
                    ((thumb.x + 2) as f64 * scale) as i32,
                    ((thumb.y + 2) as f64 * scale) as i32,
                );
                msg.message = WM_LBUTTONDOWN;
                msg.wParam = 1;
                d.event(&msg);
                assert!(d.scroll.grab.is_some());
                msg.message = WM_MOUSEMOVE;
                msg.lParam = point(0, d.panel.h);
                d.event(&msg);
                msg.message = WM_LBUTTONUP;
                msg.wParam = 0;
                d.event(&msg);
                assert_eq!(d.page, Folder(folder));
                assert!(d.hits.iter().any(|(_, a)| *a == Item(99)));
                msg.message = WM_KEYDOWN;
                msg.wParam = VK_HOME as usize;
                d.event(&msg);
                assert_eq!(d.scroll.offset, 0);
                d.items.truncate(1);
                d.redraw();
                assert!(d.scroll.thumb().is_none() && d.scroll.glass.is_empty());
            }
            // The file panel stays open when switching to the desktop. Its
            // window position is independent of the preferences window.
            let mapped = f.0.join("文件测试");
            fs::create_dir(&mapped).unwrap();
            fs::write(mapped.join("甲.txt"), "a").unwrap();
            fs::write(mapped.join("乙.txt"), "b").unwrap();
            d.select(Folder(1));
            d.drop_into_files(1, Blank, vec![mapped.to_string_lossy().into_owned()]);
            assert_eq!(d.items.len(), 1);
            let settings_center = d.options.center;
            let old = d.panel;
            msg.lParam = point(20, 30);
            msg.wParam = 1;
            msg.message = WM_LBUTTONDOWN;
            d.event(&msg);
            assert!(d.options.grab.is_some());
            msg.lParam = point(48, 51);
            msg.message = WM_MOUSEMOVE;
            d.event(&msg);
            msg.wParam = 0;
            msg.message = WM_LBUTTONUP;
            d.event(&msg);
            let moved = d.panel;
            assert_eq!(
                moved,
                d.work
                    .fit((old.x + 28).into(), (old.y + 21).into(), old.w, old.h)
            );
            assert_eq!(d.options.center, settings_center);
            d.click(Blank, 0);
            msg.message = WM_TIMER;
            msg.wParam = DISMISS_TIMER;
            d.event(&msg);
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_DOWN, d.island);
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_UP, d.island);
            assert_eq!(d.page, Folder(1));
            d.click(Item(0), 0);
            assert_eq!(d.path.last(), Some(&mapped));
            d.await_listing();
            assert_eq!(d.items.len(), 2);
            assert_eq!(d.panel, moved);
            d.event(&msg);
            assert_eq!(d.page, Folder(1));
            let original = d.items[1].title.clone();
            let row = |i| {
                let b = d.hits.iter().find(|(_, a)| *a == Item(i)).unwrap().0;
                point(
                    (64. * d.scale) as i32,
                    ((b.y + b.h / 2) as f64 * d.scale) as i32,
                )
            };
            let (a, b) = (row(1), row(0));
            msg.lParam = a;
            msg.message = WM_LBUTTONDOWN;
            msg.wParam = 1;
            d.event(&msg);
            msg.lParam = b;
            msg.message = WM_LBUTTONUP;
            msg.wParam = 0;
            d.event(&msg);
            assert_eq!(d.items[0].title, original);
            d.click(Back, 0);
            d.click(Item(0), 0);
            d.await_listing();
            assert_eq!(d.items[0].title, original);
            assert_eq!(fs::read_to_string(mapped.join("甲.txt")).unwrap(), "a");
            assert_eq!(fs::read_to_string(mapped.join("乙.txt")).unwrap(), "b");
            files::check_updates(&mut d, &mapped);
            d.data.add(None, &[first, second], false).unwrap();
            d.data.catalog = SearchApp::index(vec![App::path("first.exe")]);
            d.select(Launcher);
            d.redraw();
            let frame = d.panel_frame.as_mut().unwrap();
            assert!(frame.input.as_ref().unwrap().visible);
            let lit = frame.snapshot_pixels();
            frame.caret(false);
            assert!(lit != frame.snapshot_pixels());
            frame.caret(true);
            assert!(lit == frame.snapshot_pixels());
            d.click(Search, 78);
            d.query_char('文' as usize);
            assert!(d.text_key(VK_HOME));
            d.query_char('中' as usize);
            assert_eq!(d.query, "中文");
            assert!(d.text_key(VK_DELETE));
            assert_eq!(d.query, "中");
            d.click(Clear, 0);
            msg.message = WM_CHAR;
            msg.wParam = 'f' as usize;
            d.event(&msg);
            assert_eq!(d.items.len(), 1);
            assert!(!d.reusable);
            msg.wParam = 0;
            msg.lParam = 0;
            msg.message = WM_LBUTTONDOWN;
            d.event(&msg);
            msg.message = WM_LBUTTONUP;
            d.event(&msg);
            assert_eq!(d.page, Launcher);
            assert_eq!(d.query, "f");
            msg.message = WM_TIMER;
            msg.wParam = DISMISS_TIMER;
            d.event(&msg);
            assert_eq!(d.page, Launcher);
            assert_eq!(d.query, "f");
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_DOWN, d.pop);
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_UP, d.pop);
            assert_eq!(d.page, Launcher);
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_DOWN, d.island);
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_UP, d.island);
            assert_eq!(d.page, Closed);
            assert!(d.panel_frame.is_none());
            assert!(d.query.is_empty());
            assert_eq!(d.data.catalog.len(), 1);

            // Empty targets are rejected before ShellExecute, so this test never
            // opens a real application. Exercise both Enter and the icon hit area.
            d.select(Launcher);
            d.query_char('f' as usize);
            assert_eq!(d.query, "f");
            d.items[0].target.clear();
            msg.message = WM_KEYDOWN;
            msg.wParam = VK_RETURN as usize;
            d.event(&msg);
            assert_eq!(d.page, Closed);
            assert!(d.query.is_empty());
            assert!(d.panel_frame.is_none());

            d.select(Folder(0));
            msg.message = WM_TIMER;
            msg.wParam = DISMISS_TIMER;
            d.click(Blank, 0);
            d.event(&msg);
            assert_eq!(d.page, Folder(0));
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_DOWN, d.island);
            d.popup_mouse(RI_MOUSE_LEFT_BUTTON_UP, d.island);
            assert_eq!(d.page, Closed);
            for page in [Launcher, Folder(0)] {
                d.select(page);
                d.redraw();
                let b = d.hits.iter().find(|(_, a)| *a == Item(0)).unwrap().0;
                d.items[0].target.clear();
                msg.lParam = point(
                    ((b.x + b.w / 2) as f64 * d.panel_scale()) as i32,
                    ((b.y + b.h / 2) as f64 * d.panel_scale()) as i32,
                );
                msg.wParam = 1;
                msg.message = WM_LBUTTONDOWN;
                d.event(&msg);
                assert_eq!(d.page, page);
                assert_eq!(d.pressed, Item(0));
                msg.wParam = 0;
                msg.message = WM_LBUTTONUP;
                d.event(&msg);
                assert_eq!(d.page, Closed);
                assert!(d.panel_frame.is_none());
            }
            d.select(Launcher);
            d.check_session();
            d.select(Launcher);
            assert_eq!(d.items.len(), 2);
            DestroyWindow(d.pop);
            DestroyWindow(d.main);
        }
    }
}

#[test]
#[ignore = "interactive desktop with Windows 11 notification icons"]
fn tray_recovers_after_empty_reads() {
    let f = Fixture::new("tray-recovery");
    unsafe {
        let _graphics = UiRuntime::start().expect("GDI+ initialization");
        {
            let original = GetForegroundWindow();
            let mut d = Desk::new(f.load(), true);
            d.main = window("NofishTrayTestBar").unwrap();
            d.pop = window("NofishTrayTestPopup").unwrap();
            d.redraw_bar();
            d.page = Tray;
            d.isolated = false;
            d.tray_load.simulated_misses = 3;
            d.retry_tray();
            assert!(d.apps.is_empty() && d.tray_load.pending());
            d.redraw();
            ShowWindow(d.pop, SW_SHOW);
            SetForegroundWindow(d.pop);
            let mut msg = MSG::default();
            let start = std::time::Instant::now();
            let mut seen = false;
            let overflow = || handle("TopLevelWindowForOverflowXamlIsland");
            let mut prev = null_mut();
            println!(
                "bar={:?} popup={:?} host={:?}",
                handle("Shell_TrayWnd"),
                d.pop,
                overflow()
            );
            while start.elapsed().as_millis() < 2100 {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.hwnd == d.pop && d.event(&msg) {
                        continue;
                    }
                    DispatchMessageW(&msg);
                }
                seen |= IsWindowVisible(overflow()) != 0;
                if prev != GetForegroundWindow() {
                    prev = GetForegroundWindow();
                    println!(
                        "t={} fg={prev:?} pending={}",
                        start.elapsed().as_millis(),
                        d.tray_load.pending()
                    );
                    if prev != d.pop {
                        SetTimer(d.pop, DISMISS_TIMER, 100, None);
                    }
                }
                if !d.tray_load.pending() && start.elapsed().as_millis() > 650 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            let count = d.apps.len();
            let buttons = d
                .hits
                .iter()
                .filter(|(_, a)| matches!(a, TrayApp(_)))
                .count();
            let foreground = GetForegroundWindow() == d.pop;
            let native = IsWindowVisible(overflow()) != 0;
            println!(
                "items={count} buttons={buttons} primed={seen} native_visible={native} own_focus={foreground}"
            );
            let stopped = !d.tray_load.pending();
            let visible = IsWindowVisible(d.pop) != 0 && d.page == Tray;
            let focus_handled = foreground
                || (!d.tray_shell_focus.is_null() && d.tray_shell_focus == GetForegroundWindow());
            println!("console_visible={visible} focus_handled={focus_handled} stopped={stopped}");
            d.select(Closed);
            assert!(d.apps.is_empty() && !d.tray_load.pending());
            if focus_handled && !original.is_null() {
                SetForegroundWindow(original);
            }
            DestroyWindow(d.pop);
            DestroyWindow(d.main);
            assert!(
                count > 0
                    && buttons == count.min(25)
                    && stopped
                    && !native
                    && !seen
                    && visible
                    && focus_handled
            );
        }
    }
}

#[test]
fn batch_index_invalidation_and_conflict() {
    let f = Fixture::new("index-batch");
    let mut d = f.load();
    assert!(d.search("app").is_empty());
    let mut batch: Vec<_> = (0..31).map(|n| f.file(&format!("app{n}.exe"))).collect();
    batch.push(batch[0].to_uppercase());
    d.add(None, &batch, false).unwrap();
    assert_eq!(d.search("app").len(), 31);
    assert_eq!(list(&d.layout["pages"]).len(), 16);
    d.add(None, &batch, true).unwrap();
    assert_eq!(f.load().pinned().len(), 31);
    let app = d.search("app0").remove(0);
    d.rearrange(None, &app, None, false).unwrap();
    assert!(d.search("app0").is_empty());
    let mut stale = f.load();
    d.add(None, &[f.file("new.exe")], true).unwrap();
    assert!(stale.add(None, &[f.file("conflict.exe")], true).is_err());
    assert_eq!(f.load().apps, d.apps);
}

#[test]
#[ignore = "isolated GDI and COM resource stress"]
fn resource_soak() {
    let f = Fixture::new("soak");
    unsafe {
        let _graphics = UiRuntime::start().expect("GDI+ initialization");
        {
            let mut d = Desk::new(f.load(), true);
            d.main = window("NofishSoakBar").unwrap();
            d.pop = window("NofishSoakPopup").unwrap();
            d.data
                .add(None, &[system_exe("notepad.exe")], false)
                .unwrap();
            let pump = || {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
            };
            for stage in ["hooks", "audio", "render"] {
                let mut baseline = [0u64; 4];
                let runs = if stage == "render" { 4800 } else { 1200 };
                // System workers can warm up for minutes. If handles are still
                // growing, repeat the same workload in this process (no reset).
                // Keep the first memory/GDI/USER baselines across both passes.
                let mut repeat = false;
                for i in 1..=runs * 2 {
                    match stage {
                        "hooks" => {
                            d.outside.listen(d.pop, true);
                            d.outside.listen(d.pop, false);
                            drop(console_hide::WindowEvents::start(d.main));
                        }
                        "audio" => {
                            d.sample_volume(None);
                            d.audio = Default::default();
                        }
                        _ => {
                            d.scale = [1., 1.25, 1.5][i % 3];
                            d.work = r(-1280, 0, 1280, 840);
                            for page in [Launcher, Folder(0), Center, Settings, Calendar, Closed] {
                                d.select(page);
                                let mut frame = d.build_frame(page == Closed).unwrap();
                                frame.paint(&mut d, 0., true);
                            }
                            drop(d.island_surface());
                        }
                    }
                    pump();
                    if stage == "render" {
                        d.select(Center);
                        d.control_reply();
                        d.select(Closed);
                    }
                    if i % 240 == 0 || i == runs / 4 || i == 120 {
                        let now = diagnostics::counters().unwrap();
                        println!("{stage} cycles {i} {now:?}");
                        if i == runs / 4 {
                            baseline = now;
                        }
                        if i == runs && stage == "render" && now[1] > baseline[1] + 12 {
                            println!(
                                "handle growth {:?} -> {:?}, measuring another {runs} cycles",
                                baseline, now
                            );
                            baseline[1] = now[1];
                            repeat = true;
                            continue;
                        }
                        if (i == runs && !repeat) || i == 2 * runs {
                            // Allow Windows to retire transient worker threads after saturation.
                            let mut now = now;
                            if stage == "render" && now[1] > baseline[1] + 12 {
                                for _ in 0..14 {
                                    std::thread::sleep(std::time::Duration::from_secs(5));
                                    pump();
                                    now = diagnostics::counters().unwrap();
                                    println!("after idle {now:?}");
                                    if now[1] <= baseline[1] + 12 {
                                        break;
                                    }
                                }
                            }
                            for j in 0..4 {
                                assert!(
                                    now[j] <= baseline[j] + [16384, 12, 4, 4][j],
                                    "{stage} baseline {baseline:?} end {now:?}"
                                );
                            }
                            break;
                        }
                    }
                }
            }
            DestroyWindow(d.pop);
            DestroyWindow(d.main);
        }
    }
}

#[test]
#[ignore = "requires interactive Windows desktop and compositor"]
fn switch_test_window() {
    let f = Fixture::new("window-switch");
    unsafe {
        let _graphics = UiRuntime::start().unwrap();
        let mut d = Desk::new(f.load(), true);
        d.main = window("NofishWindowTestBar").unwrap();
        d.pop = window("NofishWindowTestPopup").unwrap();
        running::check_switch_window(&mut d);
        DestroyWindow(d.pop);
        DestroyWindow(d.main);
    }
}
