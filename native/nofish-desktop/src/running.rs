//! Switchable desktop windows, grouped for the bottom bar and individual for cards.
pub(super) mod cards;
mod close;
mod hidden;
pub(super) mod visibility;
use super::*;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
#[derive(Clone)]
struct Target {
    hwnd: usize,
    pid: u32,
    title: String,
    hidden_minimized: bool,
}
#[derive(Clone)]
struct Group {
    app: App,
    windows: Vec<Target>,
}
#[derive(Default)]
pub(super) struct Tasks {
    groups: Vec<Group>,
    foreground: usize,
    hidden: hidden::Tracker,
}

pub(super) const STEP: i32 = 42;
pub(super) const GAP: i32 = 14;
pub(super) const END_GAP: i32 = 6;
impl Tasks {
    // Grow the floating Console by whole slots. Always leave room for
    // at least the overflow menu when the fixed controls fill the display.
    pub fn extra_width(&self, available: i32, step: i32) -> i32 {
        if self.groups.is_empty() {
            return 0;
        }
        let padding = GAP + END_GAP;
        let slots = ((available - padding) / step).max(1);
        padding + step * slots.min(self.groups.len() as i32)
    }

    // Reuse the switcher's list rather than enumerating every window per tick.
    // Recheck each handle because a task can close or minimize between refreshes.
    pub(super) fn covering_windows(&self, work: R) -> impl Iterator<Item = (usize, bool)> + '_ {
        use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};
        let screen = display::screen_for(work);
        self.groups
            .iter()
            .flat_map(|g| &g.windows)
            .filter_map(move |win| unsafe {
                let (monitor, info) = screen.as_ref()?;
                let area = info.rcWork;
                let hwnd = win.hwnd as HWND;
                let mut frame = RECT::default();
                let mut pid = 0;
                // Cheap rejection before asking DWM for the actual visible frame.
                if IsIconic(hwnd) != 0
                    || IsWindowVisible(hwnd) == 0
                    || GetWindowRect(hwnd, &mut frame) == 0
                    || frame.left > area.left + 2
                    || frame.top > area.top + 2
                    || frame.right < area.right - 2
                    || frame.bottom < area.bottom - 2
                    || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) != *monitor
                    || GetWindowThreadProcessId(hwnd, &mut pid) == 0
                    || pid != win.pid
                {
                    return None;
                }
                display::window_coverage(hwnd, info)
            })
    }

    pub(crate) fn shell_restarted(&mut self) {
        self.hidden = Default::default();
    }
    pub fn focus_changed(&self) -> bool {
        self.foreground != unsafe { GetForegroundWindow() as usize }
    }
    pub fn refresh(&mut self) -> bool {
        let previous = self.foreground;
        // 枚举失败时保留上次完整的任务列表。
        let Some(mut targets) = visibility::collect(&self.groups) else {
            return false;
        };
        self.hidden.filter(&mut targets);
        self.foreground = unsafe { GetForegroundWindow() as usize };
        // Reuse process paths and keep slots stable across foreground/Z-order changes.
        let mut groups = std::mem::take(&mut self.groups);
        let mut paths = std::collections::HashMap::new();
        for group in &mut groups {
            for (i, win) in group.windows.drain(..).enumerate() {
                paths.insert((win.pid, win.hwnd), (group.app.clone(), i));
            }
        }
        // Titles are updated for the switcher menu, but the bar only needs
        // repainting for a change of focus or window membership.
        let changed = self.foreground != previous
            || targets.len() != paths.len()
            || targets
                .iter()
                .any(|w| !paths.contains_key(&(w.pid, w.hwnd)));
        for win in targets {
            let app = paths
                .get(&(win.pid, win.hwnd))
                .map(|(app, _)| app.clone())
                .unwrap_or_else(|| {
                    sound::process_path(win.pid)
                        .map(|path| App::path(&path))
                        .unwrap_or_else(|| App {
                            title: win.title.clone(),
                            icon: format!("pid:{}", win.pid),
                            ..Default::default()
                        })
                });
            if let Some(g) = groups
                .iter_mut()
                .find(|g| g.app.icon.eq_ignore_ascii_case(&app.icon))
            {
                g.windows.push(win);
            } else {
                groups.push(Group {
                    app,
                    windows: vec![win],
                });
            }
        }
        groups.retain(|g| !g.windows.is_empty());
        for g in &mut groups {
            g.windows.sort_by_key(|win| {
                paths
                    .get(&(win.pid, win.hwnd))
                    .map_or(usize::MAX, |(_, i)| *i)
            });
        }
        if changed {
            diagnostics::switches::track(groups.iter().flat_map(|g| {
                let probe = !launch::PYCHARM_FIX
                    && launch::pycharm_exe(std::path::Path::new(&g.app.target));
                #[cfg(feature = "window-probe")]
                let typora =
                    diagnostics::probe::typora::matches(std::path::Path::new(&g.app.target));
                g.windows.iter().map(move |w| {
                    #[cfg(feature = "window-probe")]
                    let probe = probe
                        || (typora
                            && diagnostics::probe::typora::observe(w.hwnd as HWND, w.pid, true));
                    (w.hwnd, w.pid, probe)
                })
            }));
        }
        self.groups = groups;
        changed
    }
    pub fn draw(
        &self,
        c: &mut Canvas,
        images: &mut Images,
        data: &Data,
        hits: &mut Hits,
        space: std::ops::Range<i32>,
        (size, step): (i32, i32),
    ) {
        let slots = ((space.end - space.start) / step).max(0) as usize;
        for (i, group) in self.groups.iter().take(slots).enumerate() {
            let b = r(space.start + i as i32 * step, 0, step, c.height);
            if i + 1 == slots && self.groups.len() > slots {
                c.label(b, "⋯", 18, WHITE, 1, true);
                hits.push((b, MoreRunning(i)));
                break;
            }
            if group.windows.iter().any(|t| t.hwnd == self.foreground) {
                let side = (size + 10).min(step - 2).min(b.h - 4);
                c.fill(
                    r(b.x + (step - side) / 2, (b.h - side) / 2, side, side),
                    8,
                    0x30ffffff,
                );
            }
            let action = Running(i);
            c.icon(
                images,
                data,
                &group.app,
                r(b.x + (step - size) / 2, (b.h - size) / 2, size, size),
                action,
            );
            hits.push((b, action));
        }
    }
    fn pick(&self, font: &'static str, bar: HWND, index: usize, overflow: bool) -> Option<&Target> {
        let groups = self.groups.get(index..)?;
        let targets: Vec<_> = groups
            .iter()
            .take(if overflow { groups.len() } else { 1 })
            .flat_map(|g| &g.windows)
            .collect();
        let selected = if targets.len() == 1 && !overflow {
            0
        } else {
            let entries: Vec<_> = targets.iter().map(|w| w.title.as_str()).collect();
            let id = menu(font, bar, &entries);
            if id <= 0 {
                return None;
            }
            (id - 1) as usize
        };
        targets.get(selected).copied()
    }
    fn switch(
        win: &Target,
        foreground: HWND,
        effect: Option<window_motion::Effect>,
    ) -> Option<window_motion::Transition> {
        let h = win.hwnd as HWND;
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == 0 || win.pid != pid || display::cloaked(h) {
                return None;
            }
            if IsWindowVisible(h) == 0 {
                // 点击之后才隐藏的窗口尚未核验托盘归属，不能直接强制显示。
                if win.hidden_minimized {
                    diagnostics::switches::mark(h, "manual-restore");
                    visibility::restore_hidden(h, pid);
                } else {
                    diagnostics::switches::mark(h, "hidden-after-click");
                }
                return None;
            }
            let iconic = IsIconic(h) != 0;
            let minimize = h == foreground && !iconic;
            // Console 与左侧卡片共用此入口。还原时立即交给原窗口，避免先播缩略图再改真实窗口。
            if launch::PYCHARM_FIX && (iconic || minimize) && launch::pycharm_frame(h, pid) {
                let queued = launch::switch_pycharm(h, minimize);
                diagnostics::switches::mark(
                    h,
                    if queued {
                        "native-command"
                    } else {
                        "native-rejected"
                    },
                );
                return None;
            }
            let mut fade = effect
                .and_then(|style| window_motion::Transition::for_window(h, pid, minimize, style));
            // 开关只决定是否绘制动画。关闭时也使用同步布局，避免改走系统的收起动画。
            if effect.is_none() {
                diagnostics::switches::mark(h, "no-animation");
            } else if fade.is_none() {
                diagnostics::switches::mark(h, "animation-unavailable");
            }
            if (minimize || fade.is_none())
                && !window_motion::switch(h, pid, minimize, fade.as_mut())
            {
                return None;
            }
            fade
        }
    }

    pub(super) fn apply(h: HWND, minimize: bool) {
        diagnostics::switches::mark(h, "direct");
        unsafe {
            if IsWindowVisible(h) == 0 {
                diagnostics::switches::mark(h, "direct-skip-hidden");
                return;
            }
            if minimize || IsIconic(h) != 0 {
                let (show, command) = if minimize {
                    (SW_MINIMIZE, SC_MINIMIZE)
                } else {
                    (SW_RESTORE, SC_RESTORE)
                };
                if ShowWindowAsync(h, show) == 0 {
                    // Preserve the fallback for apps running at higher integrity.
                    let sent = PostMessageW(h, WM_SYSCOMMAND, command as WPARAM, 0);
                    diagnostics::switches::mark(
                        h,
                        if sent != 0 {
                            "direct-posted"
                        } else {
                            "direct-rejected"
                        },
                    );
                } else {
                    diagnostics::switches::mark(h, "direct-queued");
                }
            }
            if !minimize && SetForegroundWindow(h) == 0 {
                SwitchToThisWindow(h, 1);
            }
        }
    }
}

impl Desk {
    pub(super) fn activate_running(&mut self, index: usize, overflow: bool, foreground: HWND) {
        if let Some(win) = self
            .console
            .tasks
            .pick(typography::selected(&self.data), self.main, index, overflow)
            .cloned()
        {
            self.switch_window(&win, foreground, "console");
        }
    }

    fn switch_window(&mut self, win: &Target, foreground: HWND, source: &'static str) {
        let h = win.hwnd as HWND;
        diagnostics::switches::begin(h, win.pid, source, foreground);
        self.console.tasks.hidden.switching(win);
        // 在窗口刚刚收进托盘而任务列表尚未刷新时，不要强行显示应用的外框。
        if unsafe { IsWindowVisible(h) == 0 && IsIconic(h) != 0 }
            && self.console.tasks.hidden.defer_click(win)
        {
            diagnostics::switches::mark(h, "wait-tray-check");
            self.window_fade = None;
            self.tray_checked();
            return;
        }
        // Console and side cards share the same window transition.
        let effect = self.window_effect();
        // Start the visual transition alongside the restoring window.
        self.window_fade = None;
        self.prepare_restore(win.hwnd as HWND, win.pid);
        self.window_fade = Tasks::switch(win, foreground, effect);
    }
}

#[cfg(any(test, feature = "dev-preview"))]
pub(super) fn demo(d: &mut Desk) {
    let height = (44. * d.scale).round() as i32;
    d.console.taskbar = true;
    d.console.strip = Some(r(d.work.x, d.work.y + d.work.h - height, d.work.w, height));
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    for (i, name) in [
        r"explorer.exe",
        r"System32\cmd.exe",
        r"System32\notepad.exe",
    ]
    .iter()
    .enumerate()
    {
        d.console.tasks.groups.push(Group {
            app: App::path(&format!(r"{root}\{name}")),
            windows: vec![Target {
                hwnd: i + 1,
                pid: 0,
                title: String::new(),
                hidden_minimized: false,
            }],
        });
    }
    d.console.tasks.foreground = 2;
}

#[cfg(test)]
pub(super) fn check_layout(d: &mut Desk) {
    let original = d.data.settings.clone();
    d.data.settings["dock"]["showStatusBar"] = true.into();
    d.data.settings["dock"]["showLauncherEntry"] = true.into();
    demo(d);
    let c = d.render_bar();
    let cell = |action| d.bar_hits.iter().find(|(_, a)| *a == action).unwrap().0;
    let first = cell(Running(0));
    let last = d
        .bar_hits
        .iter()
        .take_while(|(_, a)| *a != Running(0))
        .last()
        .unwrap()
        .0;
    assert_eq!(first.x - last.x - last.w, 14);
    assert_eq!(first.w, last.w);
    assert!(cell(Go(Center)).x > first.x + first.w);
    assert_eq!(cell(Go(Tray)).right(), cell(Go(Calendar)).x as i64);
    assert_eq!(cell(Go(Calendar)).right(), (c.width - 12) as i64);
    assert_eq!(d.bar.w, d.work.w);
    assert!(d.bar_hits.iter().all(|(b, _)| b.x + b.w <= c.width));
    let g = d.console.tasks.groups[0].clone();
    let clock = cell(Go(Calendar)).x;
    let before = cell(Go(Launcher)).x;
    d.console.tasks.groups.push(g.clone());
    d.render_bar();
    let after = |action| d.bar_hits.iter().find(|(_, a)| *a == action).unwrap().0;
    assert_eq!(before, 12);
    assert_eq!(after(Go(Launcher)).x, before);
    assert_eq!(after(Go(Calendar)).x, clock);
    assert!(after(Running(3)).x + STEP <= after(Go(Center)).x);

    d.release_strip();
    let desktop = d.render_bar();
    assert!(d.bar_hits.iter().any(|(_, a)| *a == Running(0)));
    assert!(d.bar_hits.iter().all(|(b, _)| b.x + b.w <= desktop.width));
    // The floating icon size is configurable, so compare the gap to
    // the last fixed button, not the absolute x of the compact layout.
    let first_task = d
        .bar_hits
        .iter()
        .position(|(_, a)| *a == Running(0))
        .unwrap();
    let end = d.bar_hits[first_task - 1].0;
    assert_eq!(d.bar_hits[first_task].0.x - end.x - end.w, GAP);
    assert_eq!(d.bar_hits[first_task].0.w, end.w);
    assert_eq!(d.bar_hits[first_task + 3].1, Running(3));
    assert_eq!(d.console.tasks.foreground, 2);
    let small = d.bar.w;
    d.console.tasks.groups.resize(300, g);
    for strip in [None, Some(r(0, 0, d.work.w, 44))] {
        d.console.strip = strip;
        d.console.taskbar = strip.is_some();
        let canvas = d.render_bar();
        assert!(d.bar.w >= small && d.bar.w <= d.work.w);
        let overflow = d
            .bar_hits
            .iter()
            .find(|(_, a)| matches!(a, MoreRunning(_)))
            .unwrap()
            .0;
        let cell = |action| d.bar_hits.iter().find(|(_, a)| *a == action).unwrap().0;
        assert!(overflow.right() <= cell(Go(Center)).x as i64);
        assert_eq!(cell(Go(Tray)).right(), cell(Go(Calendar)).x as i64);
        assert_eq!(cell(Go(Calendar)).right(), (canvas.width - 12) as i64);
    }
    d.release_strip();
    cards::check_layout(d);
    d.data.settings = original;
    d.console = Default::default();
    d.redraw_bar();
    assert!(
        !d.bar_hits
            .iter()
            .any(|(_, a)| matches!(a, Running(_) | MoreRunning(_)))
    );
}

#[test]
fn floating_row_fits_complete_slots() {
    let mut tasks = Tasks::default();
    let gap = GAP + END_GAP;
    assert_eq!(tasks.extra_width(500, STEP), 0);
    let group = Group {
        app: App::default(),
        windows: vec![],
    };
    tasks.groups.resize(3, group);
    assert_eq!(tasks.extra_width(-10, STEP), gap + STEP);
    assert_eq!(tasks.extra_width(gap + 3 * STEP - 1, STEP), gap + 2 * STEP);
    assert_eq!(tasks.extra_width(500, STEP), gap + 3 * STEP);
}

// Opt-in because the test temporarily changes the active window.
// Exercise a real window across integrity levels only when explicitly selected.
#[test]
#[ignore = "requires NOFISH_TEST_HWND and NOFISH_TEST_PID for a visible test window"]
fn switch_external_window() {
    let hwnd: usize = std::env::var("NOFISH_TEST_HWND").unwrap().parse().unwrap();
    let pid: u32 = std::env::var("NOFISH_TEST_PID").unwrap().parse().unwrap();
    let h = hwnd as HWND;
    let mut tasks = Tasks::default();
    tasks.refresh();
    let index = tasks
        .groups
        .iter()
        .position(|group| matches!(&group.windows[..], [w] if w.hwnd==hwnd && w.pid==pid))
        .expect("one matching window");
    unsafe {
        let original = GetForegroundWindow();
        assert!(IsWindowVisible(h) != 0 && IsIconic(h) == 0);
        let wait = |minimized: bool| {
            for _ in 0..60 {
                if (IsIconic(h) != 0) == minimized && IsWindowVisible(h) != 0 {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            false
        };
        // Supply the foreground snapshot as if the user clicked the active app.
        Tasks::switch(tasks.pick(FONT, null_mut(), index, false).unwrap(), h, None);
        let minimized = wait(true);
        if minimized {
            std::thread::sleep(std::time::Duration::from_millis(250));
            Tasks::switch(
                tasks.pick(FONT, null_mut(), index, false).unwrap(),
                GetForegroundWindow(),
                None,
            );
        }
        let restored = wait(false);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let stable = IsIconic(h) == 0 && IsWindowVisible(h) != 0;
        if !original.is_null() && GetForegroundWindow() == h && original != h {
            SetForegroundWindow(original);
        }
        assert!(
            minimized && restored && stable,
            "minimized={minimized} restored={restored} stable={stable}"
        );
    }
}

#[test]
#[ignore = "needs interactive Windows desktop, creates a transparent test window"]
fn taskbar_tracks_live_background_window() {
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (_, info) = display::screen_for(r(0, 0, 1, 1)).unwrap();
        let area = info.rcWork;
        let work = r(
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
        );
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            wide("STATIC").as_ptr(),
            wide("Nofish coverage test").as_ptr(),
            WS_POPUP,
            work.x,
            work.y,
            work.w,
            work.h,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        let mut tasks = Tasks {
            groups: vec![Group {
                app: App::default(),
                windows: vec![Target {
                    hwnd: h as usize,
                    pid: GetCurrentProcessId(),
                    title: String::new(),
                    hidden_minimized: false,
                }],
            }],
            foreground: 0,
            hidden: Default::default(),
        };
        let check = |tasks: &Tasks| tasks.covering_windows(work).any(|(id, _)| id == h as usize);
        assert!(!check(&tasks));
        ShowWindow(h, SW_SHOWNOACTIVATE);
        assert!(check(&tasks));
        tasks.groups[0].windows[0].pid = 0;
        assert!(!check(&tasks));
        tasks.groups[0].windows[0].pid = GetCurrentProcessId();
        ShowWindow(h, SW_SHOWMINNOACTIVE);
        assert!(!check(&tasks));
        ShowWindow(h, SW_SHOWNOACTIVATE);
        SetWindowPos(
            h,
            null_mut(),
            work.x,
            work.y,
            360,
            220,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        assert!(!check(&tasks));
        SetWindowPos(
            h,
            null_mut(),
            work.x,
            work.y,
            work.w,
            work.h,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        assert!(check(&tasks));
        // Exercise both native restore destinations using only our transparent
        // test window, without changing any other application's placement.
        let pid = GetCurrentProcessId();
        SetWindowLongW(h, GWL_STYLE, (WS_VISIBLE | WS_OVERLAPPEDWINDOW) as i32);
        ShowWindow(h, SW_SHOWMINNOACTIVE);
        assert!(!display::restores_maximized(h, pid, work));
        ShowWindow(h, SW_SHOWMAXIMIZED);
        assert_ne!(IsZoomed(h), 0);
        assert!(!display::restores_maximized(h, pid, work));
        ShowWindow(h, SW_SHOWMINNOACTIVE);
        assert!(display::restores_maximized(h, pid, work));
        assert!(!display::restores_maximized(h, 0, work));
        assert!(!display::restores_maximized(
            h,
            pid,
            r(-100000, -100000, 100, 100)
        ));
        DestroyWindow(h);
        assert!(!display::restores_maximized(h, pid, work));
        assert!(!check(&tasks));
        SetThreadDpiAwarenessContext(old);
    }
}

#[cfg(test)]
pub(super) fn check_switch_window(d: &mut Desk) {
    unsafe {
        let original = GetForegroundWindow();
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            wide("STATIC").as_ptr(),
            wide("Nofish task switch test").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            100,
            100,
            360,
            220,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        ShowWindow(h, SW_SHOW);
        SetActiveWindow(h);
        d.console.tasks = Tasks {
            groups: vec![Group {
                app: App::default(),
                windows: vec![Target {
                    hwnd: h as usize,
                    pid: GetCurrentProcessId(),
                    title: "Test".into(),
                    hidden_minimized: false,
                }],
            }],
            foreground: 0,
            hidden: Default::default(),
        };
        d.redraw_bar();
        window_motion::check(d, h);
        let pump = |d: &mut Desk| {
            let mut msg = MSG::default();
            for _ in 0..55 {
                d.advance_motion();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        pump(d);
        assert!(d.window_fade.is_none());
        // A background test runner has its own input queue. Use its active
        // window as the caller's snapshot and verify the actual Win32 states.
        let active = GetActiveWindow() == h;
        d.activate_running(0, false, GetActiveWindow());
        assert!(d.window_fade.is_some());
        pump(d);
        assert!(d.window_fade.is_none());
        let minimized = IsIconic(h) != 0;
        d.activate_running(0, false, GetActiveWindow());
        assert!(d.window_fade.is_some());
        pump(d);
        assert!(d.window_fade.is_none());
        let restored = IsIconic(h) == 0 && GetActiveWindow() == h;
        assert!(
            restored,
            "normal restore: iconic={}, active={}, foreground={}",
            IsIconic(h),
            GetActiveWindow() == h,
            GetForegroundWindow() == h
        );
        d.data.settings["appearance"]["windowAnimationStyle"] = "glide".into();
        ShowWindow(h, SW_SHOWMAXIMIZED);
        pump(d);
        assert_ne!(IsZoomed(h), 0);
        d.activate_running(0, false, h);
        pump(d);
        assert_ne!(IsIconic(h), 0);
        d.activate_running(0, false, GetActiveWindow());
        pump(d);
        assert_ne!(IsZoomed(h), 0, "must restore maximized");
        assert!(d.window_fade.is_none());
        // Exercise the card release path for both styles on a minimized window.
        for style in ["pop", "glide"] {
            d.data.settings["appearance"]["windowAnimationStyle"] = style.into();
            d.activate_running(0, false, h);
            pump(d);
            assert_ne!(IsIconic(h), 0);
            cards::check_restore(d);
            pump(d);
            assert_ne!(IsZoomed(h), 0);
            assert!(d.window_fade.is_none());
        }
        // 关闭动效后仍须保持最大化状态，且两个方向都不创建预览层。
        d.data.settings["appearance"]["windowAnimation"] = false.into();
        for minimize in [true, false] {
            d.activate_running(0, false, if minimize { h } else { null_mut() });
            assert!(d.window_fade.is_none());
            pump(d);
            assert_eq!(IsIconic(h) != 0, minimize);
        }
        assert_ne!(IsZoomed(h), 0);
        let had_focus = GetForegroundWindow() == h;
        DestroyWindow(h);
        if had_focus && !original.is_null() {
            SetForegroundWindow(original);
        }
        assert!(
            active && minimized && restored,
            "active={active} minimized={minimized} restored={restored}"
        );
    }
}
