//! 只保留最近几次切换的数值状态，异常时才由现有健康检查线程写入本地日志。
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

struct Trace {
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
        let mut t = Self {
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
    fn record(&mut self, stage: &'static str, state: State) {
        if state == State::HiddenMin {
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
            self.reason.unwrap_or("unknown"),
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
    if let Ok(mut list) = TRACES.lock() {
        if let Some(t) = list.iter_mut().find(|t| !t.done && t.hwnd == h as usize) {
            t.record("superseded", state);
        }
        push(&mut list, Trace::new(h, pid, source, action, state));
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
        list.retain(|t| !t.done || t.reason.is_some());
    }
}

pub(super) fn flush(exiting: bool) {
    loop {
        let trace = {
            let Ok(mut list) = TRACES.lock() else { return };
            let Some(pos) = list
                .iter()
                .position(|t| (t.done || exiting) && t.reason.is_some())
            else {
                return;
            };
            list.remove(pos).unwrap()
        };
        let app = sound::process_path(trace.pid);
        if let Some(dir) = ROOT.get()
            && let Ok(_lock) = LOCK.lock()
        {
            let _ = append(
                dir,
                "window-anomaly",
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
