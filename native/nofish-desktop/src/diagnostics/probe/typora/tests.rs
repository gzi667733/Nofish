use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};

#[test]
fn name_check_only_accepts_the_exact_filename() {
    assert!(matches(Path::new(r"C:\Apps\Typora\TYPORA.exe")));
    assert!(!matches(Path::new(r"C:\Typora.exe\helper.exe")));
    assert!(!matches(Path::new(r"C:\Apps\OtherTypora.exe")));
}

fn pump(ms: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

// 子进程只创建自己的透明窗口，即使父测试失败也会在十秒后自行退出。
#[test]
#[ignore = "仅供隔离诊断测试启动"]
fn child_fixture() {
    if std::env::var("NOFISH_PROBE_FIXTURE").as_deref() != Ok("1") {
        return;
    }
    unsafe {
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            wide("STATIC").as_ptr(),
            wide("not-for-the-log").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            20,
            20,
            360,
            240,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null_mut(),
        );
        assert!(!h.is_null());
        SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        ShowWindow(h, SW_SHOWMINNOACTIVE);
        println!("ready={}", h as usize);
        std::io::stdout().flush().unwrap();
        let started = Instant::now();
        while IsWindow(h) != 0 && started.elapsed() < Duration::from_secs(10) {
            pump(10);
        }
        pump(550);
        std::process::exit(37);
    }
}

fn start_fixture() -> (std::process::Child, HWND) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "diagnostics::probe::typora::tests::child_fixture",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("NOFISH_PROBE_FIXTURE", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let window = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find_map(|s| s.split_once("ready=")?.1.trim().parse::<usize>().ok())
        .expect("测试子窗口未就绪");
    (child, window as HWND)
}

#[test]
#[ignore = "需在单独的测试进程运行，验证跨进程布局调用与退出码"]
fn isolated_placement_and_exit() {
    let dir = std::env::temp_dir().join(format!(
        "nofish-placement-{}-{}",
        std::process::id(),
        stamp().tick
    ));
    fs::create_dir(&dir).unwrap();
    crate::diagnostics::init(&dir);
    let (mut child, h) = start_fixture();
    let pid = child.id();
    let window = h as usize;
    unsafe {
        let mut owner = 0;
        let tid = GetWindowThreadProcessId(h, &mut owner);
        assert_ne!(tid, 0);
        assert_eq!(owner, pid);
        assert!(open(pid, false).is_none());
        // 仅把本测试启动的子进程交给跟踪器，不枚举或切换任何用户窗口。
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        assert!(!handle.is_null());
        WATCHES.with_borrow_mut(|items| {
            items.push(Watch {
                pid,
                handle: OwnedHandle::from_raw_handle(handle),
                windows: vec![],
            })
        });
        assert!(observe(h, pid, true));
        let hook = SetWinEventHook(
            EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_HIDE,
            null_mut(),
            Some(crate::console_hide::changed),
            pid,
            tid,
            WINEVENT_OUTOFCONTEXT,
        );
        assert!(!hook.is_null());
        crate::diagnostics::switches::track(std::iter::once((window, pid, true)));
        for minimize in [false, true] {
            crate::diagnostics::switches::begin(
                h,
                pid,
                "console",
                if minimize { h } else { null_mut() },
            );
            crate::window_motion::switch(h, pid, minimize, None);
            pump(400);
            assert_eq!(IsIconic(h) != 0, minimize);
            assert_ne!(IsWindowVisible(h), 0);
        }
        assert_eq!(GetWindowThreadProcessId(h, &mut owner), tid);
        assert_eq!(owner, pid);
        assert_ne!(PostMessageW(h, WM_CLOSE, 0, 0), 0);
        pump(210);
        poll();
        assert!(!tracked(h, pid));
        assert!(child.try_wait().unwrap().is_none());
        assert_eq!(WATCHES.with_borrow(|items| items.len()), 1);
        assert_eq!(child.wait().unwrap().code(), Some(37));
        poll();
        poll();
        assert_eq!(WATCHES.with_borrow(|items| items.len()), 0);
        assert_ne!(UnhookWinEvent(hook), 0);
        crate::diagnostics::switches::flush(true);
        flush();
        let log = fs::read_to_string(dir.join("diagnostics/window-probe.log")).unwrap();
        let events = fs::read_to_string(dir.join("diagnostics/events.log")).unwrap();
        assert_eq!(log.matches("SetWindowPlacement-return").count(), 2, "{log}");
        for expected in [
            "enter_us=",
            "leave_us=",
            "ok=true error=0",
            "requested=[cmd=1 ",
            "requested=[cmd=6 ",
            "win-destroy",
            "event_tick=",
            "exited_utc=",
            "code=37 hex=0x00000025",
        ] {
            assert!(log.contains(expected), "{expected} 缺失\n{log}");
        }
        assert_eq!(log.matches("typora-process-exit").count(), 1);
        assert!(
            !log.contains("not-for-the-log")
                && !log.contains("terminate-request")
                && !log.contains("WM_CLOSE")
        );
        assert!(events.contains("app=Typora.exe"), "{events}");
        for line in log.lines().filter(|line| {
            line.contains("Placement-return")
                || line.contains("win-destroy")
                || line.contains("process-exit")
        }) {
            println!("{line}");
        }
        for _ in 0..CAP + 3 {
            note(h, pid, "test", format_args!(""));
        }
        flush();
        assert!(
            fs::read_to_string(dir.join("diagnostics/window-probe.log"))
                .unwrap()
                .contains("dropped=3")
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

// 不同的启动显示参数都不应影响第一次和第二次跨进程还原。
#[test]
#[ignore = "需分别用默认、隐藏、最大化启动参数运行测试程序，只操作自产生的两个隔离窗口"]
fn isolated_startup_placement() {
    let dir = std::env::temp_dir().join(format!(
        "nofish-startup-{}-{}",
        std::process::id(),
        stamp().tick
    ));
    fs::create_dir(&dir).unwrap();
    crate::diagnostics::init(&dir);
    unsafe {
        let mut startup = STARTUPINFOW::default();
        GetStartupInfoW(&mut startup);
        println!(
            "startup use_show={} show={}",
            startup.dwFlags & STARTF_USESHOWWINDOW != 0,
            startup.wShowWindow
        );
        crate::consume_startup_show();
        // 模拟 Console 启动时创建的不激活弹窗，不初始化任务栏、快捷键或设置。
        let popup = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null_mut(),
        );
        assert!(!popup.is_null());
        SetLayeredWindowAttributes(popup, 0, 0, LWA_ALPHA);
        ShowWindow(popup, SW_SHOWNOACTIVATE);
        pump(20);
        for i in 1..=2 {
            let (mut child, h) = start_fixture();
            let pid = child.id();
            let mut owner = 0;
            let tid = GetWindowThreadProcessId(h, &mut owner);
            assert_ne!(tid, 0);
            assert_eq!(owner, pid);
            assert_ne!(IsWindowVisible(h), 0);
            assert_ne!(IsIconic(h), 0);
            let hook = SetWinEventHook(
                EVENT_OBJECT_HIDE,
                EVENT_OBJECT_HIDE,
                null_mut(),
                Some(crate::console_hide::changed),
                pid,
                tid,
                WINEVENT_OUTOFCONTEXT,
            );
            assert!(!hook.is_null());
            crate::window_motion::switch(h, pid, false, None);
            pump(320);
            let mut wp = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            assert_ne!(GetWindowPlacement(h, &mut wp), 0);
            let visible = IsWindowVisible(h);
            let minimized = IsIconic(h);
            let maximized = IsZoomed(h);
            println!(
                "trial={i} pid={pid} visible={visible} minimized={minimized} maximized={maximized} cmd={}",
                wp.showCmd
            );
            assert_ne!(UnhookWinEvent(hook), 0);
            assert_eq!(GetWindowThreadProcessId(h, &mut owner), tid);
            assert_eq!(owner, pid);
            assert_ne!(PostMessageW(h, WM_CLOSE, 0, 0), 0);
            assert_eq!(child.wait().unwrap().code(), Some(37));
            assert_ne!(visible, 0, "第 {i} 次还原后仍隐藏");
            assert_eq!(
                (minimized, maximized, wp.showCmd),
                (0, 0, SW_SHOWNORMAL as u32),
                "第 {i} 次还原状态异常"
            );
        }
        DestroyWindow(popup);
    }
    flush();
    let log = fs::read_to_string(dir.join("diagnostics/window-probe.log")).unwrap();
    for line in log
        .lines()
        .filter(|s| s.contains("SetWindowPlacement-") || s.contains("win-hide"))
    {
        println!("{line}");
    }
    assert!(!log.contains("win-hide"), "{log}");
    assert_eq!(log.matches("requested=[cmd=1 ").count(), 2, "{log}");
    assert_eq!(log.matches("ok=true error=0").count(), 2, "{log}");
    fs::remove_dir_all(&dir).unwrap();
}
