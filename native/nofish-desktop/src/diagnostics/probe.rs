//! 仅本机诊断版使用。事件回调只往有界队列投递，磁盘写入复用健康检查线程。
use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::{
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    System::SystemInformation::GetTickCount,
};

pub(crate) mod typora;

const CAP: usize = 256;
const FILE_SIZE: u64 = 512 * 1024;
static QUEUE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static DROPPED: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
pub(crate) struct Stamp {
    us: u64,
    tick: u32,
}
pub(crate) fn stamp() -> Stamp {
    static START: OnceLock<Instant> = OnceLock::new();
    let us = START.get_or_init(Instant::now).elapsed().as_micros() as u64;
    Stamp {
        us,
        tick: unsafe { GetTickCount() },
    }
}
fn write(at: Stamp, tag: &'static str, details: std::fmt::Arguments<'_>) {
    if ROOT.get().is_none() {
        return;
    }
    let t = view::clock();
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} nf={} us={} tick={} {} {}\n",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        t.wMilliseconds,
        std::process::id(),
        at.us,
        at.tick,
        tag,
        details
    );
    let Ok(mut q) = QUEUE.lock() else {
        DROPPED.fetch_add(1, Ordering::Relaxed);
        return;
    };
    if q.len() == CAP {
        q.pop_front();
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
    q.push_back(line);
}
pub(super) fn flush() {
    let Some(dir) = ROOT.get() else { return };
    let Ok(_guard) = LOCK.lock() else { return };
    let Ok(mut q) = QUEUE.lock() else { return };
    if q.is_empty() && DROPPED.load(Ordering::Relaxed) == 0 {
        return;
    }
    let batch = std::mem::take(&mut *q);
    drop(q);
    let dropped = DROPPED.swap(0, Ordering::Relaxed);
    let mut lines = String::new();
    if dropped > 0 {
        use std::fmt::Write;
        let _ = writeln!(lines, "nf={} dropped={dropped}", std::process::id());
    }
    for line in &batch {
        lines.push_str(line);
    }
    if super::append_bounded(
        dir,
        "window-probe.log",
        "window-probe.previous.log",
        FILE_SIZE,
        &lines,
    )
    .is_err()
    {
        DROPPED.fetch_add(batch.len() + dropped, Ordering::Relaxed);
    }
}
pub(crate) fn note(h: HWND, pid: u32, tag: &'static str, details: std::fmt::Arguments<'_>) {
    write(
        stamp(),
        tag,
        format_args!("pid={pid} hwnd={:x} {details}", h as usize),
    );
}

// 单个切换工作线程。回调可能在 API 返回后才送达，最近调用仅用于关联，不推断调用方。
#[derive(Clone, Copy)]
struct Target {
    h: usize,
    pid: u32,
    call: u64,
}
static LAST: Mutex<Option<Target>> = Mutex::new(None);
fn recent(h: HWND, now: Stamp) -> Option<Target> {
    let last = *LAST.lock().ok()?;
    last.filter(|t| t.h == h as usize && now.us.saturating_sub(t.call) < 3_000_000)
}
fn state(h: HWND) -> String {
    unsafe {
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(h, &mut pid);
        if tid == 0 {
            return "gone".into();
        }
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let mut rect = RECT::default();
        let valid = GetWindowRect(h, &mut rect) != 0;
        format!(
            "owner={pid}/{tid} visible={} iconic={} zoomed={} enabled={} fg={:x} style={style:08x}/{ex:08x} rect={},{},{},{} valid={valid} dpi={}",
            IsWindowVisible(h),
            IsIconic(h),
            IsZoomed(h),
            IsWindowEnabled(h),
            GetForegroundWindow() as usize,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            GetDpiForWindow(h)
        )
    }
}
fn placement(p: &WINDOWPLACEMENT) -> String {
    let r = p.rcNormalPosition;
    format!(
        "cmd={} flags={:#x} min={},{} max={},{} normal={},{},{},{}",
        p.showCmd,
        p.flags,
        p.ptMinPosition.x,
        p.ptMinPosition.y,
        p.ptMaxPosition.x,
        p.ptMaxPosition.y,
        r.left,
        r.top,
        r.right,
        r.bottom
    )
}

pub(crate) struct Call {
    id: u64,
    hwnd: HWND,
    pid: u32,
}
impl Call {
    pub(crate) fn start(h: HWND, pid: u32) -> Self {
        let at = stamp();
        let id = at.us;
        if let Ok(mut last) = LAST.lock() {
            *last = Some(Target {
                h: h as usize,
                pid,
                call: id,
            });
        }
        write(
            at,
            "GetWindowPlacement",
            format_args!(
                "call={id} pid={pid} hwnd={:x} caller={} {}",
                h as usize,
                unsafe { GetCurrentThreadId() },
                state(h)
            ),
        );
        Self { id, hwnd: h, pid }
    }
    pub(crate) fn failed_read(&self, error: u32) {
        note(
            self.hwnd,
            self.pid,
            "GetWindowPlacement-failed",
            format_args!("call={} error={error}", self.id),
        );
    }
    pub(crate) fn prepare(&self, old: &WINDOWPLACEMENT, new: &WINDOWPLACEMENT) {
        let h = self.hwnd;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let valid = unsafe {
            GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) != 0
        };
        let m = info.rcMonitor;
        let w = info.rcWork;
        note(
            h,
            self.pid,
            "SetWindowPlacement-prepare",
            format_args!(
                "call={} old=[{}] requested=[{}] monitor={},{},{},{} work={},{},{},{} valid={valid}",
                self.id,
                placement(old),
                placement(new),
                m.left,
                m.top,
                m.right,
                m.bottom,
                w.left,
                w.top,
                w.right,
                w.bottom
            ),
        );
    }
    pub(crate) fn before(&self) -> String {
        state(self.hwnd)
    }
    pub(crate) fn finish(&self, before: String, enter: Stamp, leave: Stamp, ok: bool, error: u32) {
        let after = state(self.hwnd);
        // 返回后单独读回生效的布局，不能把外层函数的耗时算作系统调用耗时。
        let mut actual = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let effective = if unsafe { GetWindowPlacement(self.hwnd, &mut actual) } != 0 {
            placement(&actual)
        } else {
            format!("error={}", unsafe { GetLastError() })
        };
        write(
            leave,
            "SetWindowPlacement-return",
            format_args!(
                "call={} pid={} hwnd={:x} enter_us={} leave_us={} elapsed_us={} enter_tick={} leave_tick={} ok={ok} error={error} before=[{before}] after=[{after}] readback=[{effective}]",
                self.id,
                self.pid,
                self.hwnd as usize,
                enter.us,
                leave.us,
                leave.us.saturating_sub(enter.us),
                enter.tick,
                leave.tick
            ),
        );
    }
}
pub(crate) fn focus(h: HWND, pid: u32, ok: bool) {
    note(
        h,
        pid,
        "SetForegroundWindow-return",
        format_args!("ok={ok} {}", state(h)),
    );
}
pub(crate) fn win_event(h: HWND, stage: &'static str, tid: u32, event_tick: u32) {
    let at = stamp();
    let target = recent(h, at);
    let app = typora::window_event(h, stage, tid);
    if target.is_none() && app.is_none() {
        return;
    }
    let pid = app.or_else(|| target.map(|t| t.pid)).unwrap_or_default();
    let call = target.filter(|t| t.pid == pid).map_or(0, |t| t.call);
    let kind = if app.is_some() { "Typora" } else { "window" };
    write(
        at,
        stage,
        format_args!(
            "pid={pid} hwnd={:x} kind={kind} recent_call={call} event_tick={event_tick} callback_us={} event_tid={tid} {}",
            h as usize,
            at.us,
            state(h)
        ),
    );
}
