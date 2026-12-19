//! 操作只针对右键时选中的窗口组。菜单打开期间窗口可能关闭，执行前重新核对归属。
use super::*;
use windows_sys::Win32::System::Threading::{
    IsProcessCritical, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess,
};

fn same_window(win: &Target) -> bool {
    let mut pid = 0;
    let h = win.hwnd as HWND;
    unsafe {
        win.pid != 0
            && win.pid != GetCurrentProcessId()
            && GetWindowThreadProcessId(h, &mut pid) != 0
            && pid == win.pid
            && h != GetShellWindow()
            && h != GetDesktopWindow()
            && IsWindowVisible(h) != 0
    }
}

fn close_window(win: &Target) -> bool {
    if !same_window(win) {
        return true;
    }
    let h = win.hwnd as HWND;
    diagnostics::switches::requested_close(h, win.pid);
    let queued = unsafe { PostMessageW(h, WM_CLOSE, 0, 0) != 0 };
    #[cfg(feature = "window-probe")]
    diagnostics::probe::note(h, win.pid, "WM_CLOSE", format_args!("queued={queued}"));
    diagnostics::switches::mark(
        h,
        if queued {
            "wm-close-posted"
        } else {
            "wm-close-rejected"
        },
    );
    queued
}

fn can_exit(path: &str) -> bool {
    let path = std::path::Path::new(path);
    path.is_absolute()
        && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            let n = n.to_ascii_lowercase();
            n.ends_with(".exe")
                && !matches!(
                    n.as_str(),
                    "explorer.exe"
                        | "applicationframehost.exe"
                        | "shellexperiencehost.exe"
                        | "startmenuexperiencehost.exe"
                        | "sihost.exe"
                        | "dwm.exe"
                        | "svchost.exe"
                        | "dllhost.exe"
                        | "conhost.exe"
                        | "taskhostw.exe"
                        | "winlogon.exe"
                        | "csrss.exe"
                        | "rundll32.exe"
                )
        })
}

// 不按文件名结束进程，也不扩大到同名进程、服务或系统宿主。
fn exit_owner(win: &Target, path: &str) -> bool {
    if !can_exit(path) || !same_window(win) {
        return false;
    }
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            0,
            win.pid,
        );
        if handle.is_null() {
            return false;
        }
        let mut buf = vec![0u16; 32768];
        let mut n = buf.len() as u32;
        let mut critical = 1;
        let ok = IsProcessCritical(handle, &mut critical) != 0
            && critical == 0
            && QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut n) != 0
            && String::from_utf16_lossy(&buf[..n as usize]).eq_ignore_ascii_case(path)
            && same_window(win)
            && {
                #[cfg(feature = "window-probe")]
                diagnostics::probe::note(
                    win.hwnd as HWND,
                    win.pid,
                    "terminate-request",
                    format_args!("code=1"),
                );
                let ended = TerminateProcess(handle, 1) != 0;
                #[cfg(feature = "window-probe")]
                diagnostics::probe::note(
                    win.hwnd as HWND,
                    win.pid,
                    "terminate-result",
                    format_args!("ok={ended}"),
                );
                ended
            };
        CloseHandle(handle);
        ok
    }
}

impl Desk {
    pub(crate) fn running_context(&mut self, index: usize, overflow: bool) {
        let font = typography::selected(&self.data);
        let tasks = &self.console.tasks;
        let index = if overflow {
            let Some(rest) = tasks.groups.get(index..) else {
                return;
            };
            let entries: Vec<_> = rest.iter().map(|g| g.app.title.as_str()).collect();
            if entries.is_empty() {
                return;
            }
            let choice = menu(font, self.main, &entries);
            if choice <= 0 {
                return;
            }
            index + choice as usize - 1
        } else {
            index
        };
        let Some(group) = tasks.groups.get(index) else {
            return;
        };
        let mut choices = vec!["关闭窗口", "关闭所有窗口"];
        if can_exit(&group.app.target) {
            choices.push("彻底退出应用…");
        }
        let mut failed = false;
        match menu(font, self.main, &choices) {
            1 => {
                let Some(win) = tasks.pick(font, self.main, index, false) else {
                    return;
                };
                failed = !close_window(win);
            }
            2 => {
                for win in &group.windows {
                    failed |= !close_window(win);
                }
            }
            3 if can_exit(&group.app.target) => {
                let prompt = format!(
                    "强制结束「{}」的窗口及其所属进程？\n\n未保存的内容可能丢失。要保留保存提示，请取消后选择“关闭所有窗口”。",
                    group.app.title
                );
                if unsafe {
                    MessageBoxW(
                        self.main,
                        wide(prompt).as_ptr(),
                        wide("彻底退出应用").as_ptr(),
                        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                    )
                } != IDYES
                {
                    return;
                }
                let mut seen = std::collections::HashSet::new();
                for win in &group.windows {
                    if same_window(win) && seen.insert(win.pid) {
                        failed |= !exit_owner(win, &group.app.target);
                    }
                }
            }
            _ => return,
        }
        if failed {
            message(
                self.main,
                "部分窗口未能关闭，请在应用内退出或检查运行权限。",
            );
        }
        if self.refresh_tasks() {
            self.redraw_bar();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protect_shell_and_unresolved_hosts() {
        for path in [
            r"C:\Windows\EXPLORER.EXE",
            r"C:\Windows\System32\ApplicationFrameHost.exe",
            "pid:1",
            "",
            "app.exe",
        ] {
            assert!(!can_exit(path));
        }
        assert!(can_exit(r"D:\软件\Typora.exe"));
        let stale = Target {
            hwnd: 0,
            pid: 1234,
            title: String::new(),
            hidden_minimized: false,
        };
        assert!(!same_window(&stale));
        assert!(close_window(&stale));
        assert!(!exit_owner(&stale, r"D:\软件\Typora.exe"));
    }
}
