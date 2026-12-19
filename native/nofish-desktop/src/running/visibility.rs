//! Console 和左侧卡片共用的窗口筛选与还原。只在用户主动切换时操作窗口。
use super::*;

struct Scan<'a> {
    previous: &'a [Group],
    targets: Vec<Target>,
}

pub(super) fn collect(previous: &[Group]) -> Option<Vec<Target>> {
    unsafe extern "system" fn visit(h: HWND, param: LPARAM) -> i32 {
        let scan = &mut *(param as *mut Scan<'_>);
        if let Some(target) = inspect(h, scan.previous, GetCurrentProcessId()) {
            scan.targets.push(target);
        }
        1
    }

    let mut scan = Scan {
        previous,
        targets: Vec::new(),
    };
    let ok = unsafe { EnumWindows(Some(visit), std::ptr::from_mut(&mut scan) as LPARAM) };
    (ok != 0).then_some(scan.targets)
}

fn main_frame(style: u32, ex: u32) -> bool {
    ex & WS_EX_APPWINDOW != 0
        || style & WS_CAPTION == WS_CAPTION
        || style & (WS_THICKFRAME | WS_MINIMIZEBOX) != 0
}

unsafe fn inspect(h: HWND, previous: &[Group], own_pid: u32) -> Option<Target> {
    let hidden = IsWindowVisible(h) == 0;
    // 隐藏并最小化也可能是正常退到托盘。先保留候选，异步核验后再决定。
    if (hidden && IsIconic(h) == 0) || h == GetShellWindow() || h == GetDesktopWindow() {
        return None;
    }
    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    if ex & WS_EX_NOACTIVATE != 0
        || (ex & WS_EX_APPWINDOW == 0
            && (ex & WS_EX_TOOLWINDOW != 0 || !GetWindow(h, GW_OWNER).is_null()))
    {
        return None;
    }
    let mut pid = 0;
    if GetWindowThreadProcessId(h, &mut pid) == 0
        || pid == 0
        || pid == own_pid
        || display::cloaked(h)
    {
        return None;
    }
    let prior = || {
        previous
            .iter()
            .flat_map(|g| &g.windows)
            .find(|w| w.hwnd == h as usize && w.pid == pid)
    };
    // 系统合成窗口也可能隐藏且最小化。首次发现时要求主窗口样式；
    // 已经收录过的无边框窗口则沿用原来的身份。
    if hidden
        && (IsWindowEnabled(h) == 0
            || ex & WS_EX_TOOLWINDOW != 0
            || (!main_frame(GetWindowLongW(h, GWL_STYLE) as u32, ex) && prior().is_none()))
    {
        return None;
    }
    let mut text = [0u16; 256];
    let n = GetWindowTextW(h, text.as_mut_ptr(), text.len() as i32);
    let title = if n <= 0 {
        prior()?.title.clone()
    } else {
        String::from_utf16_lossy(&text[..n as usize])
    };
    Some(Target {
        hwnd: h as usize,
        pid,
        title,
        hidden_minimized: hidden,
    })
}

pub(crate) fn restore_hidden(h: HWND, pid: u32) {
    unsafe {
        let mut owner = 0;
        if GetWindowThreadProcessId(h, &mut owner) == 0
            || owner != pid
            || IsWindowVisible(h) != 0
            || IsIconic(h) == 0
            || IsWindowEnabled(h) == 0
            || display::cloaked(h)
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) != 0
        {
            return;
        }
        // 微信自绘窗口需由客户端同步内部状态，沿用已有唤醒入口，不启动新进程。
        if wechat::chat_window(h) {
            diagnostics::switches::mark(h, "wechat-wake");
            let handle = h as usize;
            let _ = std::thread::Builder::new()
                .name("wechat-restore".into())
                .spawn(move || {
                    wechat::open_existing(Some(wechat::Source { pid, hwnd: handle }), "", "")
                });
            return;
        }
        diagnostics::switches::mark(h, "recover");
        if ShowWindowAsync(h, SW_RESTORE) == 0 {
            let posted = PostMessageW(h, WM_SYSCOMMAND, SC_RESTORE as WPARAM, 0);
            diagnostics::switches::mark(
                h,
                if posted != 0 {
                    "recover-posted"
                } else {
                    "recover-rejected"
                },
            );
        } else {
            diagnostics::switches::mark(h, "recover-queued");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_minimized_requires_a_real_frame_or_previous_task() {
        assert!(!main_frame(WS_POPUP | WS_MINIMIZE | WS_CLIPSIBLINGS, 0));
        assert!(main_frame(WS_OVERLAPPEDWINDOW | WS_MINIMIZE, 0));
        assert!(main_frame(WS_POPUP | WS_MINIMIZE, WS_EX_APPWINDOW));
    }

    #[test]
    fn hidden_minimized_is_switchable_but_tray_only_is_not() {
        unsafe {
            let h = CreateWindowExW(
                WS_EX_LAYERED,
                wide("STATIC").as_ptr(),
                wide("Console test").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                80,
                80,
                360,
                200,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!h.is_null());
            SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
            assert!(inspect(h, &[], 0).is_none());
            ShowWindow(h, SW_SHOWMINNOACTIVE);
            let target = inspect(h, &[], 0).unwrap();
            let group = Group {
                app: App::default(),
                windows: vec![target.clone()],
            };
            let prior = std::slice::from_ref(&group);
            ShowWindow(h, SW_HIDE);
            assert_ne!(IsIconic(h), 0);
            assert!(inspect(h, &[], 0).is_some());
            assert!(inspect(h, prior, GetCurrentProcessId()).is_none());
            SetWindowTextW(h, wide("").as_ptr());
            assert!(inspect(h, &[], 0).is_none());
            assert_eq!(inspect(h, prior, 0).unwrap().title, target.title);
            let pump = || {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, h, 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            };
            restore_hidden(h, 0);
            pump();
            assert_eq!(IsWindowVisible(h), 0);
            // 过期的可见入口不会强制恢复；仅新一轮识别后的手动点击可找回。
            Tasks::switch(&target, null_mut(), None);
            pump();
            assert_eq!(IsWindowVisible(h), 0);
            let target = inspect(h, prior, 0).unwrap();
            Tasks::switch(&target, null_mut(), None);
            pump();
            assert!(IsWindowVisible(h) != 0 && IsIconic(h) == 0);
            ShowWindow(h, SW_HIDE);
            assert_eq!(IsIconic(h), 0);
            assert!(inspect(h, prior, 0).is_none());
            Tasks::switch(&target, null_mut(), None);
            pump();
            assert_eq!(IsWindowVisible(h), 0);
            DestroyWindow(h);
            assert!(inspect(h, prior, 0).is_none());
        }
    }
}
