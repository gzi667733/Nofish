use super::*;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
struct Fixture(PathBuf);
impl Fixture {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("nofish-quick-{}-{label}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn profile(&self) -> Data {
        Data::load(self.0.join("Data")).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn system_entries_are_once_only_and_preserve_user_layout() {
    let tmp = Fixture::new("system");
    let _runtime = UiRuntime::start().unwrap();
    let mut d = tmp.profile();
    let a = d.folder(0);
    assert_eq!(a.len(), 3);
    for item in &a {
        assert!(
            Images::file_sprite(&item.target).is_some(),
            "{}",
            item.title
        );
        files::shortcut::create(item, &tmp.0).unwrap();
    }
    d.rearrange(Some(0), &a[0], None, false).unwrap();
    assert_eq!(tmp.profile().folder(0).len(), 2);
    d.edit("settings.json",|s|{
        let f=&mut s["dock"]["folders"][0];
        f["systemItemsInitialized"]=json!(null);
        f["items"]=json!([{"source":"X:\\user.exe"},{"source":"D:\\控制面板.lnk"},{"source":"D:\\回收站.lnk"}]);
    }).unwrap();
    let after = tmp.profile();
    assert_eq!(
        after
            .folder(0)
            .iter()
            .map(|a| a.title.as_str())
            .collect::<Vec<_>>(),
        ["user", "控制面板", "回收站", "此电脑"]
    );
    assert_eq!(after.folders()[3], d.folders()[3]);
    assert_eq!(after.settings, tmp.profile().settings);
}

#[test]
fn async_table_commits_to_its_original_destination() {
    let temp = Fixture::new("table-e2e");
    unsafe {
        let _graphics = UiRuntime::start().unwrap();
        let mut d = Desk::new(temp.profile(), true);
        let dir = d.data.root.join("Shortcuts/Applications");
        fs::create_dir_all(&dir).unwrap();
        let mut app = App::path(&system_exe("notepad.exe"));
        app.title = "测试入口".into();
        let link = files::shortcut::create(&app, &dir).unwrap();
        fs::write(dir.join(".nofish-ready"), b"1").unwrap();
        let mtime = link.metadata().unwrap().modified().unwrap();
        d.pop = window("NofishQuickFlow").unwrap();
        d.main = window("NofishQuickFlowMain").unwrap();
        for dest in [Launcher, Folder(2), Launcher] {
            let duplicate = dest == Launcher && !d.data.launcher().is_empty();
            d.select(dest);
            d.click(PickApp(Op::Open), 0);
            assert_eq!(d.page, Quick);
            let start = Instant::now();
            while d.picker.loading.is_some() {
                std::thread::sleep(Duration::from_millis(12));
                d.quick_reply();
                assert!(start.elapsed() < Duration::from_secs(5));
            }
            assert_eq!(d.picker.visible.len(), 1, "{}", d.picker.error);
            let expected = if duplicate {
                Some("已添加")
            } else if dest == Folder(2) {
                Some("已添加 · 启动台")
            } else {
                None
            };
            assert_eq!(d.picker.status(0).as_deref(), expected);
            d.click(PickApp(Op::Row(0)), 0);
            if duplicate {
                assert!(d.picker.chosen.is_empty());
                d.click(PickApp(Op::Back), 0);
            } else {
                d.click(PickApp(Op::Apply), 0)
            }
            assert_eq!(d.page, dest);
            assert_eq!(d.items.len(), 1);
            assert_eq!(Path::new(&d.items[0].target), link);
        }
        assert_eq!(link.metadata().unwrap().modified().unwrap(), mtime);
        assert_eq!(temp.profile().folder(2).len(), 1);
        assert_eq!(temp.profile().launcher().len(), 1);
        d.select(Folder(3));
        d.pick_app(Op::Open);
        assert_eq!(d.page, Folder(3));
        DestroyWindow(d.pop);
        DestroyWindow(d.main);
    }
}

#[test]
#[ignore = "仅读取本机软件入口，在隔离目录生成并核对真实图标，不启动软件"]
fn check_local_catalog() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _runtime = UiRuntime::start().unwrap();
    let tmp = Fixture::new("local-apps");
    let dir = tmp.0.join("Shortcuts").join("Applications");
    let config =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Nofish/Data/settings.json");
    let settings: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    let mut local = tmp.profile();
    local.settings = settings;
    local.apps =
        serde_json::from_slice(&fs::read(config.with_file_name("apps.json")).unwrap()).unwrap();
    local.layout =
        serde_json::from_slice(&fs::read(config.with_file_name("launcher-layout.json")).unwrap())
            .unwrap();
    local.pins =
        serde_json::from_slice(&fs::read(config.with_file_name("dock-layout.json")).unwrap())
            .unwrap();
    let existing = places(&local)
        .into_iter()
        .flat_map(|p| p.targets)
        .collect::<Vec<_>>();
    let first = scan::run(dir.clone(), Arc::default(), existing.clone()).unwrap();
    let second = scan::run(dir, Arc::default(), existing).unwrap();
    let titles = |o: &Output| {
        o.rows
            .iter()
            .map(|r| r.app.title.clone())
            .collect::<Vec<_>>()
    };
    println!(
        "真实程序 {} 项，含 Steam 主程序 {}，含 G-Helper {}",
        first.rows.len(),
        first.rows.iter().any(|r| r.app.title == "Steam"),
        first.rows.iter().any(|r| r.app.title == "G-Helper")
    );
    assert_eq!(titles(&first), titles(&second));
    let mut d = Desk::new(local, true);
    d.scale = 1.5;
    d.page = Quick;
    d.work = r(0, 0, 2400, 1600);
    d.picker.source = Folder(2);
    d.picker.receive(first, places(&d.data));
    println!(
        "当前分类 {} 项，其他位置 {} 项",
        d.picker.existing.len(),
        d.picker.elsewhere.len()
    );
    d.picker.filter("");
    let mut blanks = vec![];
    for page in 0..d.picker.rows.len().div_ceil(8) {
        d.index = page;
        let mut canvas = d.render();
        for (i, entry) in d.picker.rows.iter().skip(page * 8).take(8).enumerate() {
            let mut bright = 0;
            let top = (138 + i * 49) * 3 / 2;
            for y in top..top + 42 {
                for x in 125..166 {
                    let n = (y * 1260 + x) * 4;
                    if canvas.background()[n..n + 3].iter().any(|&v| v > 40) {
                        bright += 1
                    }
                }
            }
            if bright < 10 {
                blanks.push(entry.app.title.clone())
            }
        }
    }
    if std::env::var_os("NOFISH_PREVIEW_APP_TABLE").is_some() {
        unsafe {
            d.pop = window("NofishAppCheckTest").unwrap();
            SetWindowLongW(d.pop, GWL_EXSTYLE, (WS_EX_LAYERED | WS_EX_APPWINDOW) as i32);
            SetWindowTextW(d.pop, wide("Nofish 正式应用图标检查").as_ptr());
            d.show(Quick);
            let start = Instant::now();
            'preview: while start.elapsed() < Duration::from_secs(20) {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, d.pop, 0, 0, PM_REMOVE) != 0 {
                    if matches!(msg.message, HIDE | WM_LBUTTONUP | WM_KEYDOWN) {
                        break 'preview;
                    }
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            DestroyWindow(d.pop);
        }
    }
    assert!(blanks.is_empty(), "{blanks:?}");
    for bad in [
        "0install-win",
        "7.4.0.818",
        "7zFM",
        "7zG",
        "python",
        "DAREU Driver",
    ] {
        assert!(!d.picker.rows.iter().any(|r| r.app.title.starts_with(bad)));
    }
}
#[test]
fn reject_incidental_executables() {
    let steam = Path::new(r"C:\Programs\Steam\Steam.exe");
    assert_ne!(
        scan::identity(steam, "-applaunch 12345"),
        scan::identity(steam, "")
    );
    assert!(scan::eligible(
        "G-Helper",
        Path::new(r"C:\Tools\GHelper.exe"),
        ""
    ));
    for (path, title) in [
        (r"C:\Apps\Zero Install\0install-win.exe", "0install-win"),
        (r"C:\AppData\download\7.4.0.818.exe", "7.4.0.818"),
        (r"C:\Vendor\Client\1.0.85\7-Zip\7zFM.exe", "7zFM (3)"),
        (r"C:\Vendor\Client\1.0.85\7-Zip\7zG.exe", "7zG"),
        (r"C:\System\Drivers\Widget.exe", "Widget"),
        (r"C:\Apps\python312.exe", "Python"),
        (r"C:\Apps\Printer.exe", "打印机驱动"),
        (r"C:\Apps\foo.exe", "卸载 Foo"),
    ] {
        assert!(!scan::eligible(title, Path::new(path), ""), "{title}")
    }
    assert!(scan::eligible(
        "DeepL",
        Path::new(r"C:\Apps\Zero Install\0install-win.exe"),
        "run DeepL"
    ));
    assert!(scan::eligible(
        "G-Helper",
        Path::new(r"D:\G-Helper.exe"),
        ""
    ));
    assert!(!scan::eligible(
        "Foo",
        Path::new(r"D:\Foo.exe"),
        "--uninstall"
    ));
}
fn rows() -> Vec<Row> {
    [
        "记事本",
        "计算器",
        "画图",
        "控制面板",
        "任务管理器",
        "注册表编辑器",
        "写字板",
        "屏幕键盘",
        "辅助工具",
        "文件资源管理器",
        "系统信息",
        "远程桌面",
    ]
    .into_iter()
    .zip([
        "notepad", "calc", "mspaint", "control", "taskmgr", "regedit", "write", "osk", "utilman",
        "explorer", "msinfo32", "mstsc",
    ])
    .map(|(name, file)| {
        let path = PathBuf::from(system_exe(&format!("{file}.exe")));
        let mut app = App::path(&path.to_string_lossy());
        app.title = name.into();
        Row::new(app, &path)
    })
    .collect()
}
#[test]
fn filtered_multi_selection_ignores_existing_and_survives_paging() {
    let sample = rows();
    let first = sample[0].app.clone();
    let mut p = Picker::default();
    p.receive(
        Output {
            rows: sample,
            resolved: HashMap::new(),
        },
        vec![Place {
            page: Some(p.source),
            name: "启动台".into(),
            targets: vec![first.target],
        }],
    );
    p.filter("");
    p.choose(Op::Row(0));
    p.choose(Op::Row(8));
    p.filter("计算器");
    assert_eq!(p.visible, vec![1]);
    p.choose(Op::SelectAll);
    assert_eq!(p.chosen, HashSet::from([1, 8]));
    p.filter("jsq");
    assert!(p.visible.contains(&1));
    p.filter("calc.exe");
    p.choose(Op::SelectAll);
    assert_eq!(p.chosen, HashSet::from([8]));
    p.close();
    assert!(p.rows.is_empty() && p.chosen.is_empty());
}

#[test]
fn real_shortcuts_shared_and_no_second_scan() {
    let tmp = Fixture(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("nofish-link-fixture-{}", std::process::id())),
    );
    fs::create_dir(&tmp.0).unwrap();
    let _runtime = UiRuntime::start().unwrap();
    let source = tmp.0.join("apps");
    let dir = tmp.0.join("Shortcuts");
    let progress = AtomicUsize::default();
    let gui = system_exe("winver.exe");
    for name in [
        "a/Editor.exe",
        "b/Editor.exe",
        "python.exe",
        "pythonw.exe",
        "UserHelper.exe",
        "drivers/Device.exe",
        "setup.exe",
        "code/unins000.exe",
        "foo/Renderer.exe",
        "FooUpdater.exe",
        "ExampleCrashHandler.exe",
    ] {
        let dest = source.join(name);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(&gui, dest).unwrap();
    }
    fs::write(source.join("invalid.exe"), b"not an app").unwrap();
    let run = || {
        let mut sources = vec![];
        for name in [
            "a/Editor.exe",
            "b/Editor.exe",
            "python.exe",
            "drivers/Device.exe",
            "UserHelper.exe",
            "invalid.exe",
            "foo/Renderer.exe",
            "setup.exe",
            "FooUpdater.exe",
            "Later.exe",
        ] {
            let mut app = App::path(&source.join(name).to_string_lossy());
            if name == "b/Editor.exe" {
                app.title = "Editor Pro".into()
            }
            sources.push(app);
        }
        scan::collect(&dir, vec![tmp.0.clone()], sources, &progress).unwrap()
    };
    let first = run();
    assert_eq!(first.len(), 2);
    let links = first
        .iter()
        .map(|e| e.app.target.clone())
        .collect::<Vec<_>>();
    assert_ne!(links[0], links[1]);
    for row in first {
        assert_eq!(
            files::shortcut::program(&row.app.target)
                .map(|l| l.exe)
                .unwrap()
                .canonicalize()
                .unwrap(),
            Path::new(&row.path).canonicalize().unwrap()
        );
    }
    fs::copy(gui, source.join("Later.exe")).unwrap();
    progress.store(0, Ordering::Relaxed);
    let next = run();
    assert_eq!(next.len(), 2);
    assert_eq!(progress.load(Ordering::Relaxed), 0);
    let mut d = tmp.profile();
    d.add(None, &links, false).unwrap();
    d.add(Some(1), &links, false).unwrap();
    d.add(Some(1), &links, false).unwrap();
    assert_eq!(d.launcher().len(), 2);
    assert_eq!(d.folder(1).len(), 2);
    assert!(d.folder(3).is_empty());
}

#[test]
fn picker_entry_only_on_program_pages() {
    let tmp = Fixture::new("entries");
    let _runtime = UiRuntime::start().unwrap();
    let mut d = Desk::new(tmp.profile(), true);
    for page in [Launcher, Folder(0), Folder(1), Folder(2), Folder(3)] {
        d.select(page);
        d.render();
        assert_eq!(
            d.hits
                .iter()
                .filter(|(_, a)| *a == PickApp(Op::Open))
                .count(),
            usize::from(page != Folder(3))
        );
    }
}

#[test]
#[ignore = "在真实桌面检查快速添加的控件和字体，不扫描本机"]
fn show_table() {
    let tmp = Fixture::new("table");
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _runtime = UiRuntime::start().unwrap();
        let mut d = Desk::new(tmp.profile(), true);
        d.pop = window("NofishQuickTest").unwrap();
        SetWindowLongW(d.pop, GWL_EXSTYLE, (WS_EX_LAYERED | WS_EX_APPWINDOW) as i32);
        SetWindowTextW(d.pop, wide("Nofish 快速添加测试").as_ptr());
        d.picker.source = Launcher;
        d.picker.rows = rows();
        d.picker.filter("");
        d.picker.existing.insert(0);
        d.picker.elsewhere.insert(2, vec!["开发".into()]);
        d.picker
            .elsewhere
            .insert(5, vec!["电脑".into(), "调试".into()]);
        d.picker.choose(Op::Row(1));
        d.picker.choose(Op::Row(4));
        d.show(Quick);
        println!(
            "DPI {} font {}",
            GetDpiForWindow(d.pop),
            typography::selected(&d.data)
        );
        let start = Instant::now();
        'run: while start.elapsed() < Duration::from_secs(23) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, d.pop, 0, 0, PM_REMOVE) != 0 {
                if matches!(msg.message, HIDE | WM_LBUTTONUP | WM_KEYDOWN) {
                    break 'run;
                }
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(18));
        }
        DestroyWindow(d.pop);
    }
}

#[test]
fn status_follows_target_in_multiple_locations_and_after_removal() {
    let tmp = Fixture::new("location");
    let _runtime = UiRuntime::start().unwrap();
    let mut data = tmp.profile();
    let app = App::path(&system_exe("notepad.exe"));
    let original = files::shortcut::create(&app, &tmp.0)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let generated = files::shortcut::create(&app, &tmp.0)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut p = Picker {
        source: Folder(2),
        ..Default::default()
    };
    let reload = |p: &mut Picker, data: &Data| {
        let row = Row::new(App::path(&generated), Path::new(&app.target));
        let resolved = HashMap::from([(original.clone(), row.key.clone())]);
        p.receive(
            Output {
                rows: vec![row],
                resolved,
            },
            places(data),
        );
        p.filter("");
    };
    data.add(Some(1), std::slice::from_ref(&original), false)
        .unwrap();
    reload(&mut p, &data);
    assert_eq!(p.status(0).as_deref(), Some("已添加 · 开发"));
    data.add(None, std::slice::from_ref(&app.target), true)
        .unwrap();
    reload(&mut p, &data);
    assert_eq!(p.status(0).as_deref(), Some("已添加 · 2 处"));
    data.add(Some(2), std::slice::from_ref(&generated), false)
        .unwrap();
    reload(&mut p, &data);
    assert_eq!(p.status(0).as_deref(), Some("已添加"));
    p.choose(Op::SelectAll);
    assert!(p.chosen.is_empty());
    data.rearrange(Some(2), &data.folder(2)[0], None, false)
        .unwrap();
    data.rearrange(Some(1), &data.folder(1)[0], None, false)
        .unwrap();
    reload(&mut p, &data);
    assert_eq!(p.status(0).as_deref(), Some("已添加 · Console"));
    data.rearrange(None, &data.pinned()[0], None, true).unwrap();
    reload(&mut p, &data);
    assert!(p.status(0).is_none());
    p.choose(Op::SelectAll);
    assert!(p.chosen.contains(&0));
}
