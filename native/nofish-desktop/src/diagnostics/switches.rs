//! 仅保留有限的窗口状态。诊断版额外记录 PyCharm、Typora 切换，统一由健康检查线程写入。
use super::*;
use std::collections::VecDeque;

const MAX_TRACES: usize = 12;
const MAX_STEPS: usize = 20;
const SETTLE: Duration = Duration::from_millis(800);
static TRACES: Mutex<VecDeque<Trace>> = Mutex::new(VecDeque::new());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    HiddenMin,
    Hidden,
    Min,
    Front,
    Visible,
    Gone,
}
impl State {
    fn read(h: HWND, pid: u32) -> Self {
        unsafe {
            let mut owner = 0;
            if GetWindowThreadProcessId(h, &mut owner) == 0 || owner != pid {
                return Self::Gone;
            }
            match (IsWindowVisible(h) != 0, IsIconic(h) != 0) {
                (false, true) => Self::HiddenMin,
                (false, false) => Self::Hidden,
                (true, true) => Self::Min,
                (true, false) if GetForegroundWindow() == h => Self::Front,
                _ => Self::Visible,
            }
        }
    }
}

// 回调在消息线程执行。只缓存已列入切换器的顶层窗口，不收集标题或输入内容。
#[derive(Clone, Copy)]
struct Signal {
    hwnd: usize,
    pid: u32,
    tick: u32,
    stage: &'static str,
    state: State,
    event_thread: u32,
    owner_thread: u32,
}
const HISTORY: usize = 64;
thread_local! {
    static RECENT:std::cell::RefCell<VecDeque<Signal>>=const{std::cell::RefCell::new(VecDeque::new())};
    static KNOWN:std::cell::RefCell<std::collections::HashMap<usize,(u32,bool)>>=std::cell::RefCell::default();
}
fn tick() -> u32 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }
}
fn remember(signal: Signal) {
    RECENT.with_borrow_mut(|list| {
        if list.len() == HISTORY {
            list.pop_front();
        }
        list.push_back(signal)
    });
}
fn before(hwnd: usize, pid: u32, now: u32) -> Vec<Signal> {
    RECENT.with_borrow(|list| {
        let mut prior: Vec<_> = list
            .iter()
            .rev()
            .filter(|s| s.hwnd == hwnd && s.pid == pid && now.wrapping_sub(s.tick) <= 10000)
            .take(6)
            .copied()
            .collect();
        prior.reverse();
        prior
    })
}
pub(crate) fn track(windows: impl Iterator<Item = (usize, u32, bool)>) {
    if ROOT.get().is_none() {
        return;
    }
    KNOWN.with_borrow_mut(|list| {
        list.clear();
        list.extend(windows.map(|(h, pid, probe)| (h, (pid, probe))));
    });
}
pub(crate) fn win_event(h: HWND, stage: &'static str, event_thread: u32, time: u32) {
    let hwnd = h as usize;
    let Some((pid, probe)) = KNOWN.with_borrow(|list| list.get(&hwnd).copied()) else {
        return;
    };
    let mut current = 0;
    let owner_thread = unsafe { GetWindowThreadProcessId(h, &mut current) };
    if owner_thread == 0 || current != pid {
        return;
    }
    let state = State::read(h, pid);
    let signal = Signal {
        hwnd,
        pid,
        tick: time,
        stage,
        state,
        event_thread,
        owner_thread,
    };
    if let Ok(mut list) = TRACES.try_lock() {
        let active = list
            .iter()
            .rposition(|t| !t.done && t.hwnd == hwnd && t.pid == pid);
        if let Some(i) = active {
            list[i].signal(signal);
        } else if stage == "win-hide" && (state == State::HiddenMin || probe) {
            let mut trace = Trace::new(h, pid, "win-event", "observe", state);
            trace.signal(signal);
            push(&mut list, trace);
        }
    }
    remember(signal);
}
pub(crate) fn classification(h: HWND, pid: u32, stage: &'static str) {
    if ROOT.get().is_none() {
        return;
    }
    if let Ok(mut list) = TRACES.lock() {
        if let Some(t) = list
            .iter_mut()
            .rev()
            .find(|t| t.hwnd == h as usize && t.pid == pid && t.reason.is_some())
        {
            t.record(stage, State::read(h, pid));
            if stage == "live-tray" {
                t.reason = Some("tray-candidate");
            }
        } else {
            let mut t = Trace::new(h, pid, "tray-check", "observe", State::read(h, pid));
            t.record(stage, State::read(h, pid));
            if stage == "live-tray" {
                t.reason = Some("tray-candidate");
            }
            push(&mut list, t);
        }
    }
}
pub(crate) fn placement_result(h: HWND, pid: u32, cmd: u32, flags: u32, error: u32) {
    if let Ok(mut list) = TRACES.try_lock()
        && let Some(t) = list
            .iter_mut()
            .rev()
            .find(|t| t.hwnd == h as usize && t.pid == pid && !t.done)
    {
        t.placement = Some((cmd, flags, error));
    }
}

struct Trace {
    tick: u32,
    signals: Vec<Signal>,
    placement: Option<(u32, u32, u32)>,
    probe: bool,
    #[cfg(feature = "window-probe")]
    typora: bool,
    hwnd: usize,
    pid: u32,
    started: Instant,
    clock: SYSTEMTIME,
    source: &'static str,
    action: &'static str,
    steps: Vec<(u32, &'static str, State)>,
    reason: Option<&'static str>,
    done: bool,
}
impl Trace {
    fn new(h: HWND, pid: u32, source: &'static str, action: &'static str, state: State) -> Self {
        let tick = tick();
        let probe = KNOWN.with_borrow(|list| list.get(&(h as usize)) == Some(&(pid, true)));
        #[cfg(feature = "window-probe")]
        let typora = probe::typora::tracked(h, pid);
        #[cfg(feature = "window-probe")]
        let probe = probe || typora;
        let mut t = Self {
            tick,
            signals: before(h as usize, pid, tick),
            placement: None,
            probe,
            #[cfg(feature = "window-probe")]
            typora,
            hwnd: h as usize,
            pid,
            started: Instant::now(),
            clock: view::clock(),
            source,
            action,
            steps: Vec::with_capacity(8),
            reason: None,
            done: false,
        };
        t.record("start", state);
        t
    }
    fn signal(&mut self, event: Signal) {
        if self.signals.len() >= 12 {
            // 保留触发前的时间线、首次隐藏及最近几条后续通知。
            let i = self
                .signals
                .iter()
                .position(|s| s.stage == "win-hide")
                .unwrap_or(0);
            self.signals.remove(if i == 6 { 7 } else { 6 });
        }
        self.signals.push(event);
        self.record(event.stage, event.state);
    }
    fn record(&mut self, stage: &'static str, state: State) {
        if state == State::HiddenMin && self.reason != Some("tray-candidate") {
            self.reason = Some("hidden-minimized");
        }
        if stage == "cancel-focus" || stage == "superseded" {
            self.done = true;
        }
        if stage == "settled" {
            self.done = true;
            if self.reason.is_none() && self.action == "restore" && state == State::Min {
                self.reason = Some(
                    if self
                        .steps
                        .iter()
                        .any(|s| matches!(s.2, State::Front | State::Visible))
                    {
                        "minimized-again"
                    } else {
                        "still-minimized"
                    },
                );
            }
        }
        // 事件过多时保留初始操作和最近状态，避免单个异常无限增长。
        if self.steps.len() == MAX_STEPS {
            self.steps.remove(1);
        }
        self.steps
            .push((self.started.elapsed().as_millis() as u32, stage, state));
    }
    fn line(&self, exe: &str) -> String {
        use std::fmt::Write;
        let app: String = Path::new(exe)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .chars()
            .take(64)
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut s = format!(
            "{} app={} pid={} hwnd={:x} source={} action={} start={:02}:{:02}:{:02}.{:03}",
            self.reason.unwrap_or(if self.probe {
                if exe.eq_ignore_ascii_case("Typora.exe") {
                    "typora-observe"
                } else {
                    "pycharm-observe"
                }
            } else {
                "unknown"
            }),
            app,
            self.pid,
            self.hwnd,
            self.source,
            self.action,
            self.clock.wHour,
            self.clock.wMinute,
            self.clock.wSecond,
            self.clock.wMilliseconds
        );
        if let Some((cmd, flags, error)) = self.placement {
            let _ = write!(s, " showCmd={cmd} flags={flags:x} placement_error={error}");
        }
        for signal in &self.signals {
            // 原始事件的时间与回调接收时刻可能不同。线程号只表示通知来源，不能认定为发起隐藏的调用者。
            let delta = signal.tick.wrapping_sub(self.tick) as i32;
            let _ = write!(
                s,
                " event={delta:+}ms/{}/{:?}/tid={}/owner={}",
                signal.stage, signal.state, signal.event_thread, signal.owner_thread
            );
        }
        for (ms, stage, state) in &self.steps {
            let _ = write!(s, " +{ms}ms/{stage}/{state:?}");
        }
        s
    }
}

fn push(list: &mut VecDeque<Trace>, trace: Trace) {
    if list.len() == MAX_TRACES {
        let slot = list.iter().position(|t| t.reason.is_none()).unwrap_or(0);
        list.remove(slot);
    }
    list.push_back(trace);
}

pub(crate) fn requested_close(h: HWND, pid: u32) {
    if ROOT.get().is_none() {
        return;
    }
    begin_action(h, pid, "menu", "close", State::read(h, pid));
}

pub(crate) fn begin(h: HWND, pid: u32, source: &'static str, foreground: HWND) {
    if ROOT.get().is_none() {
        return;
    }
    let state = State::read(h, pid);
    let action = match state {
        State::Min | State::HiddenMin => "restore",
        State::Front | State::Visible if h == foreground => "minimize",
        State::Front | State::Visible => "activate",
        _ => return,
    };
    begin_action(h, pid, source, action, state);
}
fn begin_action(h: HWND, pid: u32, source: &'static str, action: &'static str, state: State) {
    #[cfg(feature = "window-probe")]
    probe::note(
        h,
        pid,
        "action",
        format_args!("source={source} action={action} initial={state:?}"),
    );
    if let Ok(mut list) = TRACES.lock() {
        if let Some(t) = list.iter_mut().find(|t| !t.done && t.hwnd == h as usize) {
            t.record("superseded", state);
        }
        push(&mut list, Trace::new(h, pid, source, action, state));
        remember(Signal {
            hwnd: h as usize,
            pid,
            tick: tick(),
            stage: source,
            state,
            event_thread: 0,
            owner_thread: 0,
        });
    }
}

// 没有近期切换记录时也保留首次检测结果。仅凭扫描无法确定隐藏原因。
pub(crate) fn discovered(h: HWND, pid: u32) {
    if ROOT.get().is_none() {
        return;
    }
    if let Ok(mut list) = TRACES.lock() {
        if let Some(t) = list
            .iter_mut()
            .find(|t| !t.done && t.hwnd == h as usize && t.pid == pid)
        {
            t.record("scan", State::HiddenMin);
        } else {
            push(
                &mut list,
                Trace::new(h, pid, "scan", "observe", State::HiddenMin),
            );
        }
    }
}

pub(crate) fn mark(h: HWND, stage: &'static str) {
    if let Ok(mut list) = TRACES.try_lock()
        && let Some(t) = list.iter_mut().find(|t| !t.done && t.hwnd == h as usize)
    {
        t.record(stage, State::read(h, t.pid));
    }
}

pub(crate) fn settle() {
    if let Ok(mut list) = TRACES.try_lock() {
        for t in list
            .iter_mut()
            .filter(|t| !t.done && t.started.elapsed() >= SETTLE)
        {
            t.record("settled", State::read(t.hwnd as HWND, t.pid));
        }
        list.retain(|t| !t.done || t.reason.is_some() || t.probe);
    }
}

pub(super) fn flush(exiting: bool) {
    loop {
        let trace = {
            let Ok(mut list) = TRACES.lock() else { return };
            let Some(pos) = list
                .iter()
                .position(|t| (t.done || exiting) && (t.reason.is_some() || t.probe))
            else {
                return;
            };
            list.remove(pos).unwrap()
        };
        #[cfg(feature = "window-probe")]
        let app = if trace.typora {
            Some("Typora.exe".to_owned())
        } else if trace.probe {
            Some("pycharm64.exe".to_owned())
        } else {
            sound::process_path(trace.pid)
        };
        #[cfg(not(feature = "window-probe"))]
        let app = sound::process_path(trace.pid);
        if let Some(dir) = ROOT.get()
            && let Ok(_lock) = LOCK.lock()
        {
            let _ = append(
                dir,
                match trace.reason {
                    None => "window-probe",
                    Some("tray-candidate") => "window-tray",
                    _ => "window-anomaly",
                },
                trace.line(app.as_deref().unwrap_or("unknown")),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt() -> Trace {
        Trace::new(null_mut(), 7, "console", "restore", State::Min)
    }

    #[test]
    fn event_history_is_bounded_and_separates_pid_reuse() {
        let mk = |pid, time| Signal {
            hwnd: 19,
            pid,
            tick: time,
            stage: "win-min-start",
            state: State::Min,
            event_thread: 33,
            owner_thread: 44,
        };
        RECENT.with_borrow_mut(|q| q.clear());
        remember(mk(2, 5));
        remember(mk(1, 11000));
        assert!(before(19, 2, 12000).is_empty());
        for i in 0..99 {
            remember(mk(2, 12000 + i));
        }
        assert_eq!(before(19, 2, 12100).len(), 6);
        assert_eq!(RECENT.with_borrow(|q| q.len()), HISTORY);
        let mut t = attempt();
        t.tick = 1;
        t.placement = Some((1, 2, 5));
        t.signal(mk(2, u32::MAX - 3));
        let line = t.line("pycharm64.exe");
        assert!(line.contains("event=-5ms/win-min-start/Min/tid=33/owner=44"));
        assert!(line.contains("placement_error=5"));
        RECENT.with_borrow_mut(|q| q.clear());
    }

    #[test]
    #[ignore = "使用独立的透明测试窗口、真实 WinEvent 通知和临时日志目录"]
    fn isolated_hidden_history() {
        use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
        let dir = std::env::temp_dir().join(format!(
            "nofish-window-probe-{}-{}",
            std::process::id(),
            tick()
        ));
        fs::create_dir(&dir).unwrap();
        crate::diagnostics::init(&dir);
        unsafe {
            let pid = GetCurrentProcessId();
            let h = CreateWindowExW(
                WS_EX_LAYERED,
                wide("STATIC").as_ptr(),
                wide("not-for-the-log").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                20,
                20,
                380,
                210,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null_mut(),
            );
            assert!(!h.is_null());
            SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
            track(std::iter::once((h as usize, pid, true)));
            let hook = SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_HIDE,
                null_mut(),
                Some(crate::console_hide::changed),
                pid,
                GetCurrentThreadId(),
                WINEVENT_OUTOFCONTEXT,
            );
            assert!(!hook.is_null());
            let pump = || {
                let start = Instant::now();
                while start.elapsed() < Duration::from_millis(140) {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(Duration::from_millis(3));
                }
            };
            ShowWindow(h, SW_SHOWMINNOACTIVE);
            pump();
            // 没有 Console 操作时，先隐藏、后扫描，日志应保留原始隐藏事件和前一次显示。
            ShowWindow(h, SW_HIDE);
            pump();
            assert_eq!(State::read(h, pid), State::HiddenMin);
            discovered(h, pid);
            classification(h, pid, "live-tray");
            flush(true);
            let file = dir.join("diagnostics/events.log");
            let data = fs::read_to_string(&file).unwrap();
            assert!(
                data.contains("window-tray tray-candidate")
                    && data.contains("source=win-event")
                    && data.contains("win-hide/HiddenMin")
                    && data.contains("win-show/"),
                "{data}"
            );
            assert!(!data.contains("not-for-the-log"));
            ShowWindow(h, SW_SHOWMINNOACTIVE);
            pump();
            begin(h, pid, "console", null_mut());
            mark(h, "placement-request");
            ShowWindow(h, SW_HIDE);
            pump();
            assert_eq!(State::read(h, pid), State::HiddenMin);
            mark(h, "probe-no-recovery");
            flush(true);
            let data = fs::read_to_string(&file).unwrap();
            assert!(
                data.contains("source=console action=restore")
                    && data.contains("probe-no-recovery/HiddenMin")
            );
            assert!(!data.contains("/recover-queued"));
            println!(
                "isolated: {} traces, before/after and tray verdict verified",
                data.lines().count()
            );
            assert_ne!(UnhookWinEvent(hook), 0);
            DestroyWindow(h);
            track(std::iter::empty());
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn normal_restore_tray_and_cancel_are_silent() {
        for state in [State::Visible, State::Front, State::Hidden, State::Gone] {
            let mut t = attempt();
            t.record("settled", state);
            assert!(t.done && t.reason.is_none());
        }
        for stage in ["cancel-focus", "superseded"] {
            let mut t = attempt();
            t.record(stage, State::Min);
            assert!(t.done && t.reason.is_none());
        }
        let mut t = Trace::new(null_mut(), 8, "card", "minimize", State::Front);
        t.record("settled", State::Min);
        assert!(t.reason.is_none());
    }

    #[test]
    fn reports_restore_reversal_and_stuck_minimize_separately() {
        let mut stuck = attempt();
        stuck.record("settled", State::Min);
        assert_eq!(stuck.reason, Some("still-minimized"));
        let mut reversed = attempt();
        reversed.record("win-front", State::Front);
        reversed.record("settled", State::Min);
        assert_eq!(reversed.reason, Some("minimized-again"));
    }

    #[test]
    fn hidden_transition_survives_recovery_and_rotation() {
        let mut t = attempt();
        t.record("handoff-request", State::Min);
        t.record("placement-ok", State::HiddenMin);
        t.record("recover-queued", State::HiddenMin);
        t.record("settled", State::Front);
        assert_eq!(t.reason, Some("hidden-minimized"));
        let line = t.line(r"C:\private\editor.exe");
        assert!(line.contains("app=editor.exe pid=7"));
        assert!(!line.contains("private"));
        assert!(line.contains("source=console action=restore"));
        assert!(line.contains("placement-ok/HiddenMin") && line.contains("settled/Front"));
        assert!(!t.line("a\nb\r.exe").contains(['\r', '\n']));
        let mut queue = VecDeque::new();
        push(&mut queue, t);
        for _ in 0..MAX_TRACES * 2 {
            push(&mut queue, attempt());
        }
        assert_eq!(queue.len(), MAX_TRACES);
        assert_eq!(queue[0].reason, Some("hidden-minimized"));
        let mut t = attempt();
        for _ in 0..100 {
            t.record("win-front", State::Front);
        }
        assert_eq!(t.steps.len(), MAX_STEPS);
        assert_eq!(t.steps[0].1, "start");
    }
}
