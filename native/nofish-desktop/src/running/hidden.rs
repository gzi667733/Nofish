//! 窗口是否进了托盘要结合切换经过和当前进程的活动图标判断。
use super::*;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

type Key = (usize, u32);
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Route {
    Pending,
    Tray,
    Manual,
}
#[derive(Default)]
pub(super) struct Tracker {
    routes: HashMap<Key, Route>,
    probe: Option<Request<HashSet<u32>>>,
    checking: Vec<Key>,
    click: Option<(Key, Instant)>,
    restore: Option<(Key, Instant)>,
}
fn classify(restoring: bool, has_tray: bool, other_frame: bool) -> Route {
    // 同一进程有别的活动主窗时，无法把托盘图标准确归到这个窗口。
    if has_tray && !restoring && !other_frame {
        Route::Tray
    } else {
        Route::Manual
    }
}
impl Tracker {
    pub(super) fn switching(&mut self, w: &Target) {
        self.click = None;
        let h = w.hwnd as HWND;
        if unsafe { IsWindowVisible(h) != 0 && IsIconic(h) != 0 } {
            self.restore = Some(((w.hwnd, w.pid), Instant::now()))
        }
    }
    pub(super) fn filter(&mut self, targets: &mut Vec<Target>) {
        let hidden = |key: &Key| {
            targets
                .iter()
                .any(|w| w.hidden_minimized && (w.hwnd, w.pid) == *key)
        };
        // 还原已经成功后，新发生的隐藏应当重新分类。
        if let Some(((h, pid), start)) = self.restore
            && (start.elapsed() >= Duration::from_millis(1600)
                || targets.iter().any(|w| {
                    w.hwnd == h
                        && w.pid == pid
                        && !w.hidden_minimized
                        && unsafe { IsIconic(h as HWND) == 0 }
                }))
        {
            self.restore = None;
        }
        self.routes.retain(|key, _| hidden(key));
        self.checking.retain(hidden);
        for w in targets.iter().filter(|w| w.hidden_minimized) {
            let key = (w.hwnd, w.pid);
            self.routes.entry(key).or_insert_with(|| {
                diagnostics::switches::discovered(w.hwnd as HWND, w.pid);
                if self
                    .restore
                    .is_some_and(|(k, t)| k == key && t.elapsed() < Duration::from_millis(1600))
                {
                    diagnostics::switches::mark(w.hwnd as HWND, "hidden-during-restore");
                    Route::Manual
                } else {
                    Route::Pending
                }
            });
        }
        if let Some(reply) = Request::poll(&mut self.probe) {
            for (h, pid) in self.checking.drain(..) {
                let Some(route) = self.routes.get_mut(&(h, pid)) else {
                    continue;
                };
                let other = targets.iter().any(|t| t.pid == pid && t.hwnd != h);
                *route = classify(false, reply.as_ref().is_ok_and(|p| p.contains(&pid)), other);
                diagnostics::switches::classification(
                    h as HWND,
                    pid,
                    match (*route, reply.is_err()) {
                        (Route::Tray, _) => "live-tray",
                        (_, true) => "tray-check-failed",
                        _ if other => "other-frame",
                        _ => "no-tray-proof",
                    },
                );
            }
        }
        if self.probe.is_none() {
            self.checking = self
                .routes
                .iter()
                .filter_map(|(k, v)| (*v == Route::Pending).then_some(*k))
                .collect();
            if !self.checking.is_empty() {
                let pids = self.checking.iter().map(|k| k.1).collect();
                self.probe = Request::start(
                    if cfg!(test) { null_mut() } else { handle(BAR) },
                    TRAY_CHECKED,
                    "hidden-window-tray",
                    Some(Duration::from_secs(3)),
                    move |_| tray_source::live_owners(&pids),
                )
                .ok();
                if self.probe.is_none() {
                    for k in self.checking.drain(..) {
                        self.routes.insert(k, Route::Manual);
                    }
                }
            }
        }
        targets.retain(|t| self.routes.get(&(t.hwnd, t.pid)) != Some(&Route::Tray));
    }
    pub(super) fn defer_click(&mut self, w: &Target) -> bool {
        let k = (w.hwnd, w.pid);
        if self.routes.get(&k) == Some(&Route::Manual) {
            return false;
        }
        self.click = Some((k, Instant::now()));
        true
    }
    fn finish_click(&mut self) -> Option<(Key, Route)> {
        let (key, start) = self.click.take()?;
        if start.elapsed() > Duration::from_secs(2) {
            return None;
        }
        let route = *self.routes.get(&key)?;
        if route == Route::Pending {
            self.click = Some((key, start));
            return None;
        }
        Some((key, route))
    }
}
impl Desk {
    pub(crate) fn tray_checked(&mut self) {
        if self.console.tasks.refresh() {
            self.redraw_bar();
            if self.console.side_area.is_some() {
                self.draw_cards();
            }
        }
        let Some(((h, pid), route)) = self.console.tasks.hidden.finish_click() else {
            return;
        };
        let h = h as HWND;
        unsafe {
            let mut owner = 0;
            if GetWindowThreadProcessId(h, &mut owner) == 0
                || owner != pid
                || IsWindowVisible(h) != 0
                || IsIconic(h) == 0
            {
                return;
            }
        }
        if route == Route::Tray {
            if self.page == Closed {
                self.show(Tray);
            }
        } else {
            diagnostics::switches::mark(h, "manual-restore");
            visibility::restore_hidden(h, pid);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_needs_positive_evidence_and_no_restore_or_sibling() {
        assert_eq!(classify(false, true, false), Route::Tray);
        assert_eq!(classify(false, false, false), Route::Manual);
        assert_eq!(classify(true, true, false), Route::Manual);
        assert_eq!(classify(false, true, true), Route::Manual);
    }

    #[test]
    fn tray_verdict_expires_on_show_and_does_not_override_a_restore() {
        let key = (123, 42);
        let candidate = Target {
            hwnd: key.0,
            pid: key.1,
            title: "test".into(),
            hidden_minimized: true,
        };
        let mut tracker = Tracker::default();
        tracker.routes.insert(key, Route::Pending);
        tracker.checking.push(key);
        tracker.probe = Some(
            Request::start(null_mut(), 0, "mock-tray", None, move |_| {
                HashSet::from([key.1])
            })
            .unwrap(),
        );
        let mut targets = vec![candidate.clone()];
        let start = Instant::now();
        while tracker.probe.is_some() {
            tracker.filter(&mut targets);
            assert!(start.elapsed() < Duration::from_secs(2));
            std::thread::yield_now();
        }
        assert!(targets.is_empty());
        assert_eq!(tracker.routes.get(&key), Some(&Route::Tray));
        tracker.filter(&mut vec![Target {
            hidden_minimized: false,
            ..candidate.clone()
        }]);
        assert!(tracker.routes.is_empty());
        tracker.restore = Some((key, Instant::now()));
        let mut targets = vec![candidate];
        tracker.filter(&mut targets);
        assert_eq!(targets.len(), 1);
        assert_eq!(tracker.routes.get(&key), Some(&Route::Manual));
        assert!(!tracker.defer_click(&targets[0]));
    }
    #[test]
    fn a_stale_click_never_restores_a_reused_window() {
        let mut t = Tracker {
            click: Some(((77, 10), Instant::now())),
            ..Default::default()
        };
        t.routes.insert((77, 11), Route::Manual);
        assert!(t.finish_click().is_none());
        t.click = Some(((77, 11), Instant::now() - Duration::from_secs(3)));
        assert!(t.finish_click().is_none());
    }
}
