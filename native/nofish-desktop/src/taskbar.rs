//! The helper owns the visibility changes. Its private stdin closes on normal
//! shutdown and when the desktop process dies, even if no Rust destructors run.
use super::*;
use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
};
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
};

const SESSION: &str = "--taskbar-session";
const HELLO: &[u8; 8] = b"NF-bars1";

#[derive(Default)]
pub(super) struct Guard {
    child: Option<Child>,
    // If the helper itself is terminated, the desktop can restore the bars.
    initial: Vec<(HWND, u32)>,
}
impl Guard {
    fn start(&mut self, exe: &std::path::Path) -> io::Result<()> {
        let mut child = Command::new(exe)
            .arg(SESSION)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let writer = child
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::other("未建立任务栏恢复通道"))?;
        let shell = pid(unsafe { GetShellWindow() });
        self.initial = shell_bars(shell)
            .into_iter()
            .filter(|&h| unsafe { IsWindowVisible(h) != 0 })
            .map(|h| (h, shell))
            .collect();
        writer.write_all(HELLO)?;
        self.child = Some(child);
        Ok(())
    }
    fn restore_initial(&mut self) {
        let current = shell_bars(pid(unsafe { GetShellWindow() }));
        for (hwnd, owner) in self.initial.drain(..) {
            if current.contains(&hwnd)
                && pid(hwnd) == owner
                && unsafe { IsWindowVisible(hwnd) == 0 }
            {
                unsafe {
                    ShowWindowAsync(hwnd, SW_SHOWNA);
                }
            }
        }
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            use std::time::{Duration, Instant};
            let deadline = Instant::now() + Duration::from_millis(1500);
            let clean = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status.success(),
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(15))
                    }
                    _ => break false,
                }
            };
            if clean {
                self.initial.clear();
            } else {
                self.restore_initial();
            }
        }
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Desk {
    pub(super) fn sync_taskbar(&mut self) {
        if self.isolated || self.data.dock()["disableTaskbar"] != true {
            self.taskbar.stop();
        } else if self.taskbar.child.is_none()
            && let Err(e) = std::env::current_exe().and_then(|exe| self.taskbar.start(&exe))
        {
            self.taskbar_failed(&e.to_string());
        }
    }
    pub(super) fn check_taskbar(&mut self) {
        if let Some(child) = self.taskbar.child.as_mut()
            && matches!(child.try_wait(), Ok(Some(_)))
        {
            self.taskbar.child = None;
            self.taskbar.restore_initial();
            self.taskbar_failed("任务栏恢复进程已退出");
        }
    }
    fn taskbar_failed(&mut self, error: &str) {
        let _ = self.data.edit("settings.json", |v| {
            v["dock"]["disableTaskbar"] = false.into()
        });
        self.options.note = format!("停用系统任务栏失败，{error}");
        if self.page == Settings {
            self.redraw();
        }
    }
}

fn pid(hwnd: HWND) -> u32 {
    let mut id = 0;
    if !hwnd.is_null() {
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut id);
        }
    }
    id
}
fn shell_bars(shell: u32) -> Vec<HWND> {
    let mut bars = Vec::new();
    if shell == 0 {
        return bars;
    }
    for class in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
        let name = wide(class);
        let mut hwnd = null_mut();
        loop {
            hwnd = unsafe { FindWindowExW(null_mut(), hwnd, name.as_ptr(), null()) };
            if hwnd.is_null() {
                break;
            }
            if pid(hwnd) == shell {
                bars.push(hwnd);
            }
        }
    }
    bars
}

// An out-of-context event is delivered on this helper's message-loop thread.
// Cope with the shell showing its bars again without watching the pointer.
unsafe extern "system" fn on_show(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_WINDOW && child == 0 && !hwnd.is_null() {
        let mut class = [0u16; 48];
        let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        let name = &class[..len.max(0) as usize];
        if name.iter().copied().eq("Shell_TrayWnd".encode_utf16())
            || name
                .iter()
                .copied()
                .eq("Shell_SecondaryTrayWnd".encode_utf16())
        {
            PostThreadMessageW(GetCurrentThreadId(), WM_APP, 0, 0);
        }
    }
}
#[derive(Default)]
struct Bars {
    shell: u32,
    hook: HWINEVENTHOOK,
    owned: Vec<HWND>,
}
impl Bars {
    fn unhook(&mut self) {
        if !self.hook.is_null() {
            unsafe {
                UnhookWinEvent(self.hook);
            }
            self.hook = null_mut();
        }
    }
    fn update(&mut self) {
        unsafe {
            let shell = pid(GetShellWindow());
            if shell == 0 {
                return;
            }
            if self.shell != shell {
                self.unhook();
                self.owned.clear();
                self.shell = shell;
                self.hook = SetWinEventHook(
                    EVENT_OBJECT_SHOW,
                    EVENT_OBJECT_SHOW,
                    null_mut(),
                    Some(on_show),
                    shell,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
            }
            let bars = shell_bars(shell);
            self.owned.retain(|hwnd| bars.contains(hwnd));
            for hwnd in bars {
                // Reapply SW_HIDE even for a known bar if Explorer brings it back.
                if IsWindowVisible(hwnd) != 0
                    && ShowWindowAsync(hwnd, SW_HIDE) != 0
                    && !self.owned.contains(&hwnd)
                {
                    self.owned.push(hwnd);
                }
            }
        }
    }
}
impl Drop for Bars {
    fn drop(&mut self) {
        self.unhook();
        // Restore only still-existing Explorer windows hidden by this session.
        for hwnd in shell_bars(self.shell) {
            if self.owned.contains(&hwnd) {
                unsafe {
                    ShowWindowAsync(hwnd, SW_SHOWNA);
                }
            }
        }
    }
}

pub(super) fn run_if_helper() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some(OsStr::new(SESSION)) {
        return false;
    }
    let mut hello = [0; 8];
    if io::stdin().read_exact(&mut hello).is_err() || &hello != HELLO {
        return true;
    }
    unsafe {
        let mut msg = MSG::default();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        let id = GetCurrentThreadId();
        // Only the parent holds the pipe's writer. No registration or service.
        let Ok(_reader) = std::thread::Builder::new()
            .name("taskbar-lifetime".into())
            .spawn(move || {
                let _ = io::stdin().read_exact(&mut [0u8; 1]);
                PostThreadMessageW(id, WM_QUIT, 0, 0);
            })
        else {
            return true;
        };
        let timer = SetTimer(null_mut(), 0, 1000, None);
        let mut bars = Bars::default();
        bars.update();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_TIMER || msg.message == WM_APP {
                bars.update();
            } else {
                DispatchMessageW(&msg);
            }
        }
        KillTimer(null_mut(), timer);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    // Run explicitly with the built binary, never as part of isolated unit tests.
    #[test]
    #[ignore = "temporarily hides the Windows taskbars on the interactive desktop"]
    fn session_restores_visible_taskbars() {
        let path = std::env::current_exe()
            .unwrap()
            .ancestors()
            .find(|p| p.ends_with("release") || p.ends_with("debug"))
            .expect("cargo target directory")
            .join("Nofish.exe");
        let mut guard = Guard::default();
        let visible: Vec<_> = shell_bars(pid(unsafe { GetShellWindow() }))
            .into_iter()
            .filter(|&hwnd| unsafe { IsWindowVisible(hwnd) != 0 })
            .collect();
        assert!(!visible.is_empty());
        guard.start(&path).unwrap();
        let all_visible = |expected| {
            (0..60).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(40));
                visible
                    .iter()
                    .all(|&h| (unsafe { IsWindowVisible(h) } != 0) == expected)
            })
        };
        assert!(all_visible(false));
        guard.stop();
        assert!(all_visible(true));
        // Simulate losing the parent without calling Guard::stop.
        guard.start(&path).unwrap();
        assert!(all_visible(false));
        let mut child = guard.child.take().unwrap();
        drop(child.stdin.take());
        assert!(all_visible(true));
        assert!(child.wait().unwrap().success());
    }
}
