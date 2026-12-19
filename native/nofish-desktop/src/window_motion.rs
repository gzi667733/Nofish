//! Spatial pop and crystal glide for a Console window switch. One temporary DWM
//! thumbnail, no screen copies and no style changes to the source window.
use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows_sys::Win32::Graphics::{
    Dwm::*,
    Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow},
};

const APPEAR: f32 = 0.220;
const DISAPPEAR: f32 = 0.180;
const PREVIEW_HOLD: f32 = 0.32;
const SWITCH_TIMEOUT: f32 = 0.25;
const REDRAW_GRACE: f32 = 0.072;
const CROSSFADE: f32 = 0.064;

// 最小化标志清除时，桌面合成器可能还在放大真实窗口。
// 此时两层内容的尺寸不同，保持预览完全不透明，到时直接移交，不做交叉淡化。
const RESTORE_COVER: f32 = 0.200;

fn handoff_alpha(elapsed: f32, from_minimized: bool) -> Option<u8> {
    if from_minimized {
        // 窗口位置已稳定、合成器已提交，都不代表应用已经画好第一帧。
        return (elapsed < RESTORE_COVER).then_some(255);
    }
    let t = ((elapsed - REDRAW_GRACE) / CROSSFADE).clamp(0., 1.);
    (t < 1.).then(|| (255. * (1. - t * t * (3. - 2. * t))).round() as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Pop,
    Glide,
}
impl Style {
    pub(super) fn selected(data: &Data) -> Self {
        match data.settings["appearance"]["windowAnimationStyle"].as_str() {
            Some("glide") => Self::Glide,
            _ => Self::Pop,
        }
    }
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Pop => "pop",
            Self::Glide => "glide",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Effect {
    style: Style,
    toward_top: bool,
}

// Use a single fixed host for the entire motion. Only the thumbnail's
// destination and opacity change. No per-frame window move or pixel copy.
#[derive(Clone, Copy, Default)]
struct Layout {
    width: i32,
    height: i32,
    travel: i32,
}
impl Layout {
    fn new(area: R, effect: Effect) -> Self {
        let distance = (area.h as f32 * 0.18).round() as i32;
        let travel = match effect.style {
            Style::Pop => 0,
            Style::Glide if effect.toward_top => -distance,
            Style::Glide => distance,
        };
        Self {
            width: area.w,
            height: area.h,
            travel,
        }
    }
    fn host(self, area: R) -> R {
        r(
            area.x,
            area.y + self.travel.min(0),
            area.w,
            area.h + self.travel.abs(),
        )
    }
    fn sample(self, openness: f32) -> (RECT, u8) {
        // Ease out as the window lands, ease in when it leaves.
        let away = (1. - openness.clamp(0., 1.)).powi(2);
        let (dx, dy) = if self.travel == 0 {
            (
                (0.04 * self.width as f32 * away).round() as i32,
                (0.04 * self.height as f32 * away).round() as i32,
            )
        } else {
            (0, 0)
        };
        let offset = (self.travel as f32 * away).round() as i32 - self.travel.min(0);
        let rect = RECT {
            left: dx,
            top: offset + dy,
            right: self.width - dx,
            bottom: offset + self.height - dy,
        };
        (rect, (255. * (1. - away)).round() as u8)
    }
}

#[derive(Clone, Copy)]
enum Phase {
    Appear {
        hwnd: HWND,
        pid: u32,
        previous: HWND,
    },
    Minimizing(HWND),
    Disappear(f32),
    Handoff {
        hwnd: HWND,
        pid: u32,
        requested: f32,
        recovery_sent: bool,
    },
    Blend {
        hwnd: HWND,
        restored: f32,
    },
    Preview(R),
}

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut p = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    (unsafe { GetWindowPlacement(hwnd, &mut p) } != 0).then_some(p)
}

// Keep the original workspace coordinates intact. SW_RESTORE on its own
// can restore a previously maximized app to its smaller normal rectangle.
fn place(hwnd: HWND, pid: u32, minimize: bool) -> bool {
    #[cfg(feature = "window-probe")]
    let call = diagnostics::probe::Call::start(hwnd, pid);
    let Some(mut p) = placement(hwnd) else {
        #[cfg(feature = "window-probe")]
        call.failed_read(unsafe { GetLastError() });
        return false;
    };
    #[cfg(feature = "window-probe")]
    let original = p;
    p.flags &= !WPF_ASYNCWINDOWPLACEMENT;
    p.showCmd = if minimize {
        if unsafe { IsZoomed(hwnd) } != 0 {
            p.flags |= WPF_RESTORETOMAXIMIZED;
        }
        SW_MINIMIZE
    } else if p.flags & WPF_RESTORETOMAXIMIZED != 0 {
        SW_SHOWMAXIMIZED
    } else {
        SW_SHOWNORMAL
    } as u32;
    #[cfg(feature = "window-probe")]
    let before = {
        call.prepare(&original, &p);
        call.before()
    };
    #[cfg(feature = "window-probe")]
    let enter = diagnostics::probe::stamp();
    let ok = unsafe { SetWindowPlacement(hwnd, &p) != 0 };
    let error = if ok { 0 } else { unsafe { GetLastError() } };
    #[cfg(feature = "window-probe")]
    call.finish(before, enter, diagnostics::probe::stamp(), ok, error);
    diagnostics::switches::placement_result(hwnd, pid, p.showCmd, p.flags, error);
    ok
}

// 一次只向外部程序发送一个同步布局请求，避免卡住界面线程。
static BUSY: AtomicBool = AtomicBool::new(false);

fn suppress_transitions(hwnd: HWND, disabled: bool) -> bool {
    let value = i32::from(disabled);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            std::ptr::from_ref(&value).cast(),
            size_of::<i32>() as u32,
        ) >= 0
    }
}

// Edge 等 Chromium 窗口可能在布局操作后再执行一次系统缩放。
// 只在切换期间处理目标窗口，不写系统设置，不接管其他程序的动画偏好。
struct ChromiumSwitch {
    hwnd: HWND,
    pid: u32,
}
impl ChromiumSwitch {
    fn begin(hwnd: HWND, pid: u32) -> Option<Self> {
        let mut class = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
        if len <= 0
            || !String::from_utf16_lossy(&class[..len as usize]).starts_with("Chrome_WidgetWin_")
        {
            return None;
        }
        // 部分 Windows 版本仅支持设置此属性。可读且已禁用时保留原值。
        let mut previous = 0i32;
        let readable = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                std::ptr::from_mut(&mut previous).cast(),
                size_of::<i32>() as u32,
            ) >= 0
        };
        if (readable && previous != 0) || !suppress_transitions(hwnd, true) {
            return None;
        }
        Some(Self { hwnd, pid })
    }
}
impl Drop for ChromiumSwitch {
    fn drop(&mut self) {
        let mut owner = 0;
        if unsafe { GetWindowThreadProcessId(self.hwnd, &mut owner) } != 0 && owner == self.pid {
            suppress_transitions(self.hwnd, false);
        }
    }
}

// 返回值表示是否继续绘制本次过渡。走系统兼容路径时要同时停掉缩略图动画。
pub(super) fn switch(hwnd: HWND, pid: u32, minimize: bool, fx: Option<&mut Transition>) -> bool {
    if !minimize && unsafe { IsIconic(hwnd) } == 0 {
        running::Tasks::apply(hwnd, false);
        return fx.is_some_and(|f| !f.from_minimized);
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        #[cfg(feature = "window-probe")]
        diagnostics::probe::note(
            hwnd,
            pid,
            "native-busy",
            format_args!("minimize={minimize}"),
        );
        running::Tasks::apply(hwnd, minimize);
        return false;
    }
    let handle = hwnd as usize;
    let fallback = fx.map(|f| Arc::clone(&f.native_fallback));
    let covered = fallback.is_some();
    let worker = std::thread::Builder::new()
        .name("window-switch".into())
        .spawn(move || unsafe {
            let h = handle as HWND;
            let mut owner = 0;
            if GetWindowThreadProcessId(h, &mut owner) != 0
                && owner == pid
                && IsWindowVisible(h) != 0
            {
                let chrome = ChromiumSwitch::begin(h, pid);
                if covered || chrome.is_some() {
                    DwmFlush();
                }
                #[cfg(feature = "window-probe")]
                diagnostics::probe::note(
                    h,
                    pid,
                    "placement-request",
                    format_args!(
                        "minimize={minimize} covered={covered} chrome={}",
                        chrome.is_some()
                    ),
                );
                diagnostics::switches::mark(h, "placement-request");
                let placed = place(h, pid, minimize);
                if placed {
                    diagnostics::switches::mark(h, "placement-ok");
                    if !minimize && GetForegroundWindow() != h {
                        let _focused = SetForegroundWindow(h);
                        #[cfg(feature = "window-probe")]
                        diagnostics::probe::focus(h, pid, _focused != 0);
                    }
                } else {
                    diagnostics::switches::mark(h, "placement-failed");
                    if let Some(flag) = fallback {
                        flag.store(true, Ordering::Release);
                    }
                    running::Tasks::apply(h, minimize);
                }
                // 先提交真实窗口的状态，再释放临时的系统过渡限制。
                if chrome.is_some() {
                    DwmFlush();
                }
            }
            BUSY.store(false, Ordering::Release);
        });
    if worker.is_err() {
        BUSY.store(false, Ordering::Release);
        running::Tasks::apply(hwnd, minimize);
        return false;
    }
    covered
}

fn frame(hwnd: HWND, size: SIZE) -> Option<R> {
    unsafe {
        if IsIconic(hwnd) == 0 {
            let mut rect = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                std::ptr::from_mut(&mut rect).cast(),
                size_of::<RECT>() as u32,
            ) < 0
            {
                return None;
            }
            return Some(r(
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            ));
        }
        let p = placement(hwnd)?;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL), &mut info) == 0 {
            return None;
        }
        let work = info.rcWork;
        if p.flags & WPF_RESTORETOMAXIMIZED != 0 {
            return Some(r(
                work.left,
                work.top,
                work.right - work.left,
                work.bottom - work.top,
            ));
        }
        // Normal placement is in workspace coordinates. DWM leaves the
        // invisible resize borders out of the thumbnail.
        let rect = p.rcNormalPosition;
        let (dx, dy) = if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0 {
            (
                work.left - info.rcMonitor.left,
                work.top - info.rcMonitor.top,
            )
        } else {
            (0, 0)
        };
        let inset = ((rect.right - rect.left - size.cx) / 2).max(0);
        let top = (rect.bottom - rect.top - size.cy - inset).max(0);
        Some(r(
            rect.left + dx + inset,
            rect.top + dy + top,
            size.cx,
            size.cy,
        ))
    }
}

pub(super) struct Transition {
    pub started: Instant,
    host: HWND,
    token: isize,
    phase: Phase,
    layout: Layout,
    from_minimized: bool,
    native_fallback: Arc<AtomicBool>,
}
impl Drop for Transition {
    fn drop(&mut self) {
        unsafe {
            if self.token != 0 {
                DwmUnregisterThumbnail(self.token);
            }
            DestroyWindow(self.host);
        }
    }
}
impl Transition {
    pub(super) fn for_window(hwnd: HWND, pid: u32, minimize: bool, effect: Effect) -> Option<Self> {
        if BUSY.load(Ordering::Acquire) {
            return None;
        }
        let phase = if minimize {
            Phase::Minimizing(hwnd)
        } else {
            Phase::Appear {
                hwnd,
                pid,
                previous: unsafe { GetForegroundWindow() },
            }
        };
        let fx = Self::begin(hwnd, phase, effect)?;
        diagnostics::switches::mark(hwnd, effect.style.key());
        // 收起时不能冻结，否则部分系统会锁住整段动画的矩形和透明度。
        Some(fx)
    }
    fn begin(source: HWND, phase: Phase, effect: Effect) -> Option<Self> {
        unsafe {
            // Only the compositor draws into this click-through host.
            let host = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST,
                windows_sys::core::w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if host.is_null() {
                return None;
            }
            suppress_transitions(host, true);
            let mut fx = Self {
                native_fallback: Arc::new(AtomicBool::new(false)),
                started: Instant::now(),
                host,
                token: 0,
                phase,
                layout: Layout::default(),
                from_minimized: matches!(phase, Phase::Appear { .. }) && IsIconic(source) != 0,
            };
            let mut size = SIZE::default();
            if DwmRegisterThumbnail(host, source, &mut fx.token) < 0
                || DwmQueryThumbnailSourceSize(fx.token, &mut size) < 0
                || size.cx < 32
                || size.cy < 32
            {
                return None;
            }
            let area = match phase {
                Phase::Preview(rect) => rect,
                _ => frame(source, size)?,
            };
            fx.layout = Layout::new(area, effect);
            let area = fx.layout.host(area);
            if area.w <= 0
                || area.h <= 0
                || SetWindowPos(
                    host,
                    HWND_TOPMOST,
                    area.x,
                    area.y,
                    area.w,
                    area.h,
                    SWP_NOACTIVATE,
                ) == 0
            {
                return None;
            }
            if !fx.draw(if matches!(phase, Phase::Minimizing(_)) {
                1.
            } else {
                0.
            }) {
                return None;
            }
            ShowWindow(host, SW_SHOWNOACTIVATE);
            fx.started = Instant::now();
            Some(fx)
        }
    }
    fn hold_restore_frame(&self) {
        debug_assert!(self.from_minimized && matches!(self.phase, Phase::Appear { .. }));
        // 还原结束时画面已完全不透明，不再移动。保持这一帧，避免同步显示
        // Chromium 重建表面时短暂的空白。此提示非公开接口，失败时沿用普通预览。
        const DWM_TNP_FREEZE: u32 = 0x100000;
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_FREEZE,
            ..Default::default()
        };
        unsafe {
            DwmUpdateThumbnailProperties(self.token, &props);
        }
    }
    fn draw(&self, openness: f32) -> bool {
        let (rc, opacity) = self.layout.sample(openness);
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: rc,
            fVisible: 1,
            opacity,
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(self.token, &props) >= 0 }
    }
    fn advance(&mut self, t: f32) -> bool {
        if self.native_fallback.load(Ordering::Acquire) {
            return false;
        }
        match self.phase {
            Phase::Minimizing(hwnd) => unsafe {
                if IsWindowVisible(hwnd) == 0 {
                    return false;
                }
                // Start moving only once the original is out of the way.
                if IsIconic(hwnd) != 0 {
                    self.phase = Phase::Disappear(t);
                    return true;
                }
                t < SWITCH_TIMEOUT
            },
            Phase::Disappear(start) => {
                let progress = (t - start) / DISAPPEAR;
                progress < 1. && self.draw(1. - progress)
            }
            Phase::Handoff {
                hwnd,
                pid,
                requested,
                recovery_sent,
            } => unsafe {
                if IsWindowVisible(hwnd) == 0 {
                    let mut owner = 0;
                    if IsIconic(hwnd) == 0
                        || GetWindowThreadProcessId(hwnd, &mut owner) == 0
                        || owner != pid
                        || t - requested >= SWITCH_TIMEOUT
                    {
                        return false;
                    }
                    // 补发还原请求后继续覆盖，避免真实窗口尚未出现就露出桌面。
                    if !recovery_sent {
                        diagnostics::switches::mark(hwnd, "handoff-hidden");
                        // 复现时保留原始结果，等用户下一次明确点击再尝试手动找回。
                        if !launch::PYCHARM_FIX
                            && sound::process_path(pid)
                                .is_some_and(|p| launch::pycharm_exe(std::path::Path::new(&p)))
                        {
                            diagnostics::switches::mark(hwnd, "probe-no-recovery");
                            return false;
                        }
                        running::visibility::restore_hidden(hwnd, pid);
                        self.phase = Phase::Handoff {
                            hwnd,
                            pid,
                            requested,
                            recovery_sent: true,
                        };
                    }
                    return true;
                }
                if IsIconic(hwnd) != 0 {
                    return t - requested < SWITCH_TIMEOUT;
                }
                diagnostics::switches::mark(hwnd, "handoff-visible");
                self.phase = Phase::Blend { hwnd, restored: t };
                true
            },
            Phase::Blend { hwnd, restored } => unsafe {
                if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                    diagnostics::switches::mark(hwnd, "blend-interrupted");
                    return false;
                }
                let Some(opacity) = handoff_alpha(t - restored, self.from_minimized) else {
                    return false;
                };
                if opacity == 255 {
                    return true;
                }
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_OPACITY,
                    opacity,
                    ..Default::default()
                };
                DwmUpdateThumbnailProperties(self.token, &props) >= 0
            },
            Phase::Preview(_) => {
                let end = APPEAR + PREVIEW_HOLD + DISAPPEAR;
                t < end && self.draw((t / APPEAR).min((end - t) / DISAPPEAR))
            }
            Phase::Appear {
                hwnd,
                pid,
                previous,
            } => unsafe {
                // Do not steal focus back after a second click or Alt+Tab.
                let current = GetForegroundWindow();
                let mut owner = 0;
                // During a foreground handoff Windows may initially report no
                // foreground window. Bind to the first real focus, then reject
                // any subsequent switch instead of cancelling on that first frame.
                if previous.is_null() && !current.is_null() {
                    self.phase = Phase::Appear {
                        hwnd,
                        pid,
                        previous: current,
                    };
                }
                if !previous.is_null() && !current.is_null() && current != previous {
                    diagnostics::switches::mark(hwnd, "cancel-focus");
                    return false;
                }
                if GetWindowThreadProcessId(hwnd, &mut owner) == 0 || owner != pid {
                    return false;
                }
                if IsWindowVisible(hwnd) == 0 {
                    // 尚未下发还原命令，不能将应用自行隐藏认作还原失败。
                    diagnostics::switches::mark(hwnd, "hidden-before-request");
                    return false;
                }
                if t < APPEAR && self.draw(t / APPEAR) {
                    return true;
                }
                let covered = self.draw(1.);
                if covered && self.from_minimized {
                    self.hold_restore_frame();
                }
                diagnostics::switches::mark(hwnd, "handoff-request");
                if !switch(hwnd, pid, false, covered.then_some(self)) {
                    return false;
                }
                self.phase = Phase::Handoff {
                    hwnd,
                    pid,
                    requested: t,
                    recovery_sent: false,
                };
                covered
            },
        }
    }
}

impl Desk {
    pub(super) fn window_animation_enabled(&self) -> bool {
        settings::enabled(&self.data.settings, "appearance", "windowAnimation")
    }
    fn selected_effect(&self) -> Effect {
        Effect {
            style: Style::selected(&self.data),
            toward_top: self.bar.y + self.bar.h / 2 < self.work.y + self.work.h / 2,
        }
    }
    pub(super) fn window_effect(&self) -> Option<Effect> {
        self.window_animation_enabled()
            .then(|| self.selected_effect())
    }
    pub(super) fn preview_window_animation(&mut self) {
        self.window_fade = None;
        let effect = self.selected_effect();
        if !self.window_animation_enabled() {
            self.options.note = "仅预览。打开「窗口动画」后，切换应用时生效。".into();
            self.redraw();
        }
        let scale = self.panel_scale();
        let px = |n: f64| (n * scale).round() as i32;
        let area = r(
            self.panel.x + px(546.),
            self.panel.y + px(273.),
            px(246.),
            px(164.),
        );
        self.window_fade = Transition::begin(self.pop, Phase::Preview(area), effect);
        if self.window_fade.is_none() {
            self.options.note = "当前桌面无法预览窗口动画".into();
            self.redraw();
        }
    }
    pub(super) fn advance_window_fade(&mut self) {
        if let Some(fx) = &mut self.window_fade
            && !fx.advance(fx.started.elapsed().as_secs_f32())
        {
            self.window_fade = None;
        }
    }
}

#[test]
fn restore_has_no_frame_with_two_blended_window_sizes() {
    for hz in [30, 60, 90, 120, 144, 165, 240] {
        let mut handed_off = false;
        for frame in 0..hz {
            let elapsed = frame as f32 / hz as f32;
            match handoff_alpha(elapsed, true) {
                Some(255) => assert!(!handed_off),
                None => {
                    assert!(elapsed >= 0.18);
                    handed_off = true;
                }
                _ => panic!("还原过程中不应出现半透明交接帧"),
            }
        }
        assert!(handed_off);
    }
    assert_eq!(handoff_alpha(0.113, true), Some(255));
    assert_eq!(handoff_alpha(RESTORE_COVER, true), None);
}

#[test]
fn restore_cover_survives_early_compositor_acknowledgement() {
    for t in [REDRAW_GRACE, 0.102, 0.117, RESTORE_COVER - 0.001] {
        assert_eq!(handoff_alpha(t, true), Some(255));
    }
    assert_eq!(handoff_alpha(RESTORE_COVER, true), None);
}

#[test]
fn cover_stays_opaque_through_redraw_then_fades_once() {
    assert_eq!(handoff_alpha(0., false), Some(255));
    assert_eq!(handoff_alpha(REDRAW_GRACE, false), Some(255));
    let mut last = 255;
    for frame in 1..=24 {
        let alpha = handoff_alpha(REDRAW_GRACE + CROSSFADE * frame as f32 / 25., false).unwrap();
        assert!(alpha < last);
        last = alpha;
    }
    assert!(last < 3);
    assert_eq!(handoff_alpha(REDRAW_GRACE + CROSSFADE + 0.001, false), None);
}

#[test]
fn both_styles_land_at_the_exact_window_bounds() {
    let area = r(-1527, 46, 1001, 703);
    for style in [Style::Pop, Style::Glide] {
        for toward_top in [false, true] {
            let layout = Layout::new(area, Effect { style, toward_top });
            let host = layout.host(area);
            let mut last = 0;
            for i in 0..=100 {
                let (dest, alpha) = layout.sample(i as f32 / 100.);
                assert!(alpha >= last);
                last = alpha;
                assert!(
                    dest.left >= 0
                        && dest.top >= 0
                        && dest.right <= host.w
                        && dest.bottom <= host.h
                );
                if style == Style::Pop {
                    assert_eq!(dest.left + dest.right, area.w);
                    assert_eq!(dest.top + dest.bottom, area.h);
                    if i == 0 {
                        assert_eq!(dest.right - dest.left, 921);
                    }
                } else {
                    assert_eq!(dest.right - dest.left, area.w);
                    assert_eq!(dest.bottom - dest.top, area.h);
                    if i == 0 {
                        assert_eq!(
                            dest.top + host.y - area.y,
                            if toward_top { -127 } else { 127 }
                        );
                    }
                }
                if i == 0 {
                    assert_eq!(alpha, 0);
                }
                if i == 100 {
                    assert_eq!(alpha, 255);
                    assert_eq!(
                        r(
                            host.x + dest.left,
                            host.y + dest.top,
                            dest.right - dest.left,
                            dest.bottom - dest.top
                        ),
                        area
                    );
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) fn check(d: &mut Desk, source: HWND) {
    unsafe {
        d.select(Settings);
        d.redraw();
        ShowWindow(d.pop, SW_SHOWNOACTIVATE);
        let original = GetForegroundWindow();
        for style in [Style::Pop, Style::Glide] {
            d.data.settings["appearance"]["windowAnimationStyle"] = style.key().into();
            let enabled = style == Style::Pop;
            d.data.settings["appearance"]["windowAnimation"] = enabled.into();
            d.pref(settings::Op::PreviewWindow);
            assert_eq!(d.window_effect().is_some(), enabled);
            let preview = d.window_fade.as_mut().unwrap();
            assert_eq!(preview.layout.travel != 0, style == Style::Glide);
            assert!(preview.advance(0.05));
            assert!(preview.advance(APPEAR + PREVIEW_HOLD / 2.));
            assert!(preview.advance(APPEAR + PREVIEW_HOLD + 0.06));
            assert!(!preview.advance(1.));
            assert_eq!(original, GetForegroundWindow());
        }
        d.data.settings["appearance"]["windowAnimation"] = true.into();
        d.data.settings["appearance"]["windowAnimationStyle"] = "pop".into();
        d.show(Closed);
        assert!(d.window_fade.is_none());
        let cycles = if std::env::var_os("NF_WINDOW_FX_CHECK").is_some() {
            100
        } else {
            1
        };
        let mut expected = RECT::default();
        assert!(
            DwmGetWindowAttribute(
                source,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                std::ptr::from_mut(&mut expected).cast(),
                size_of::<RECT>() as u32
            ) >= 0
        );
        for n in 1..=cycles {
            for style in [Style::Pop, Style::Glide] {
                for minimize in [false, true] {
                    let mut fx = Transition::for_window(
                        source,
                        windows_sys::Win32::System::Threading::GetCurrentProcessId(),
                        minimize,
                        Effect {
                            style,
                            toward_top: false,
                        },
                    )
                    .unwrap();
                    // This loop exercises drawing without minimizing the test source.
                    if minimize {
                        assert!(matches!(fx.phase, Phase::Minimizing(_)));
                        assert!(fx.advance(0.010));
                        assert!(!fx.advance(SWITCH_TIMEOUT + 0.01));
                        fx.phase = Phase::Disappear(0.);
                    }
                    let h = fx.host;
                    for i in 1..=10 {
                        assert!(fx.advance(i as f32 * 0.016));
                        let mut actual = RECT::default();
                        assert_ne!(GetWindowRect(h, &mut actual), 0);
                        assert_eq!(
                            (actual.left, actual.top, actual.right, actual.bottom),
                            (
                                expected.left,
                                expected.top,
                                expected.right,
                                expected.bottom + fx.layout.travel
                            )
                        );
                    }
                    drop(fx);
                    assert_eq!(IsWindow(h), 0);
                }
            }
            if matches!(n, 10 | 50 | 100) {
                println!(
                    "pop + glide cycles {n} [private KiB, handles, GDI, USER] {:?}",
                    diagnostics::counters()
                );
            }
        }
    }
}
