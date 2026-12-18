//! Explorer can disappear before its tray and appbar services are ready.
use super::*;
use std::sync::OnceLock;

pub(super) fn broadcast() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) })
}
fn owner() -> u32 {
    let mut pid = 0;
    unsafe {
        let h = FindWindowW(windows_sys::core::w!("Shell_TrayWnd"), null());
        if !h.is_null() {
            GetWindowThreadProcessId(h, &mut pid);
        }
    }
    pid
}
#[derive(Default)]
pub(super) struct Explorer {
    pid: u32,
    icon: bool,
    retry: u32,
    delay: u32,
}
impl Explorer {
    pub fn new() -> Self {
        Self {
            pid: owner(),
            ..Default::default()
        }
    }
    fn due(&mut self, pid: u32, restart: bool) -> Option<bool> {
        let reset = restart || self.pid != pid;
        self.pid = pid;
        if reset {
            self.icon = false;
            self.retry = 0;
            self.delay = 0;
        }
        if pid == 0 {
            return None;
        }
        if self.delay != 0 {
            self.delay -= 1;
            return None;
        }
        Some(reset)
    }
    fn failed(&mut self, pending: u64) {
        if self.retry == 0 {
            diagnostics::event("shell-retry", pending);
        }
        self.delay = (1 << self.retry.min(4)) - 1;
        self.retry = self.retry.saturating_add(1);
    }
    pub fn sync(&mut self, d: &mut Desk, icon: HICON, restart: bool) {
        if d.isolated {
            return;
        }
        let Some(reset) = self.due(owner(), restart) else {
            return;
        };
        if reset {
            // A broadcast may also mean a DPI refresh in the same Explorer.
            // Remove old reservations before registering the same HWND again.
            d.reset_reservations();
            d.tray_shell_focus = null_mut();
            d.tray_menu = false;
            if d.page == Tray {
                d.reload_tray();
            }
            d.reflow(false);
        }
        if !self.icon {
            self.icon = rt::notify(d.main as _, icon as _, TRAY, true);
        }
        if reset || !d.shell_listening() {
            d.watch_shell();
        }
        if !reset {
            if d.console.side_area.is_some() && !d.console.side_registered {
                d.sync_cards();
            }
            if d.console.strip.is_some() && !d.console.registered {
                d.position_strip();
            }
        }
        // A single bit mask identifies the failed registration without recording window data.
        let pending = u64::from(!self.icon)
            | (u64::from(d.console.side_area.is_some() && !d.console.side_registered) << 1)
            | (u64::from(d.console.strip.is_some() && !d.console.registered) << 2)
            | (u64::from(!d.shell_listening()) << 3);
        if pending != 0 {
            self.failed(pending);
        } else {
            if self.retry != 0 {
                diagnostics::event("shell-recovered", self.retry.into());
            }
            self.retry = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_shell_recovers_even_without_a_broadcast() {
        let mut ex = Explorer::default();
        assert_eq!(ex.due(10, false), Some(true));
        ex.icon = true;
        assert_eq!(ex.due(10, false), Some(false));
        assert!(ex.icon);
        assert_eq!(ex.due(0, true), None);
        assert!(!ex.icon);
        assert_eq!(ex.due(12, false), Some(true));
        ex.failed(1);
        ex.failed(1);
        assert_eq!(ex.due(12, false), None);
        assert_eq!(ex.due(12, false), Some(false));
        assert_eq!(ex.due(12, true), Some(true));
    }
}
