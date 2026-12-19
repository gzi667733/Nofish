//! 只跟踪实际拥有 Typora 窗口的进程。窗口销毁时不丢弃进程句柄。
use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::System::Time::FileTimeToSystemTime;

#[cfg(test)]
mod tests;

const MAX_PROCESSES: usize = 16;
const MAX_WINDOWS: usize = 64;
struct Watch {
    pid: u32,
    handle: OwnedHandle,
    windows: Vec<(usize, u32)>,
}
thread_local! {
    static WATCHES:std::cell::RefCell<Vec<Watch>>=const{std::cell::RefCell::new(Vec::new())};
}
pub(crate) fn matches(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("Typora.exe"))
}
fn utc(time: FILETIME) -> String {
    let mut t = SYSTEMTIME::default();
    if unsafe { FileTimeToSystemTime(&time, &mut t) } == 0 {
        return "unknown".into();
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}
fn times(handle: HANDLE, exited: bool) -> String {
    let mut start = FILETIME::default();
    let mut end = FILETIME::default();
    if unsafe {
        GetProcessTimes(
            handle,
            &mut start,
            &mut end,
            &mut FILETIME::default(),
            &mut FILETIME::default(),
        )
    } == 0
    {
        return format!("times_error={}", unsafe { GetLastError() });
    }
    let mut info = format!("started_utc={}", utc(start));
    if exited {
        info.push_str(&format!(" exited_utc={}", utc(end)));
    }
    info
}

impl Watch {
    // 先确认句柄已触发再读退出码。即使退出码恰好等于 STILL_ACTIVE 也能正确记录。
    fn ended(&self) -> bool {
        let h = self.handle.as_raw_handle();
        let pid = self.pid;
        match unsafe { WaitForSingleObject(h, 0) } {
            WAIT_TIMEOUT => false,
            WAIT_OBJECT_0 => {
                let mut code = 0;
                let result = if unsafe { GetExitCodeProcess(h, &mut code) } != 0 {
                    format!("code={code} hex=0x{code:08x}")
                } else {
                    format!("exit_code_error={}", unsafe { GetLastError() })
                };
                write(
                    stamp(),
                    "typora-process-exit",
                    format_args!(
                        "pid={pid} {result} {} remaining_hwnds={}",
                        times(h, true),
                        self.windows.len()
                    ),
                );
                true
            }
            _ => {
                let error = unsafe { GetLastError() };
                write(
                    stamp(),
                    "typora-watch-lost",
                    format_args!("pid={pid} error={error}"),
                );
                true
            }
        }
    }
}
pub(crate) fn poll() {
    WATCHES.with_borrow_mut(|items| items.retain(|p| !p.ended()));
}
fn open(pid: u32, known: bool) -> Option<Watch> {
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if handle.is_null() {
        let error = unsafe { GetLastError() };
        if known {
            write(
                stamp(),
                "typora-watch-denied",
                format_args!("pid={pid} error={error}"),
            );
        }
        return None;
    }
    let owned = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut n) } == 0 {
        let error = unsafe { GetLastError() };
        if known {
            write(
                stamp(),
                "typora-image-unavailable",
                format_args!("pid={pid} error={error}"),
            );
        }
        return None;
    }
    if !matches(Path::new(&String::from_utf16_lossy(&buf[..n as usize]))) {
        return None;
    }
    Some(Watch {
        pid,
        handle: owned,
        windows: Vec::new(),
    })
}
pub(crate) fn observe(h: HWND, pid: u32, known: bool) -> bool {
    if ROOT.get().is_none() || pid == 0 {
        return false;
    }
    let mut owner = 0;
    let tid = unsafe { GetWindowThreadProcessId(h, &mut owner) };
    if tid == 0 || owner != pid {
        return false;
    }
    WATCHES.with_borrow_mut(|items| {
        if !items.iter().any(|p| p.pid == pid) {
            let Some(watch) = open(pid, known) else {
                return false;
            };
            if items.len() >= MAX_PROCESSES {
                note(h, pid, "typora-watch-limit", format_args!(""));
                return false;
            }
            note(
                h,
                pid,
                "typora-process-watch",
                format_args!("{}", times(watch.handle.as_raw_handle(), false)),
            );
            items.push(watch);
        }
        let Some(item) = items.iter_mut().find(|p| p.pid == pid) else {
            return false;
        };
        if !item.windows.iter().any(|w| w.0 == h as usize) {
            if item.windows.len() >= MAX_WINDOWS {
                item.windows.remove(0);
            }
            item.windows.push((h as usize, tid));
            note(
                h,
                pid,
                "typora-window-watch",
                format_args!("owner_tid={tid}"),
            );
        }
        true
    })
}
pub(crate) fn tracked(h: HWND, pid: u32) -> bool {
    WATCHES.with_borrow(|items| {
        items
            .iter()
            .any(|p| p.pid == pid && p.windows.iter().any(|w| w.0 == h as usize))
    })
}
pub(super) fn window_event(h: HWND, stage: &str, tid: u32) -> Option<u32> {
    // 销毁事件送达时 HWND 可能已经失效，使用先前缓存的窗口与线程配对。
    let found = WATCHES.with_borrow_mut(|items| {
        for p in items {
            if let Some(index) = p.windows.iter().position(|&(id, owner)| {
                id == h as usize && (stage != "win-destroy" || tid == 0 || owner == tid)
            }) {
                if stage == "win-destroy" {
                    p.windows.swap_remove(index);
                }
                return Some(p.pid);
            }
        }
        None
    });
    if found.is_some() || stage != "win-show" {
        return found;
    }
    // 补上两次任务栏扫描之间短暂出现的窗口，不读取标题或文档。
    unsafe {
        if GetAncestor(h, GA_ROOT) != h
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
        {
            return None;
        }
        let mut buf = [0u16; 48];
        let len = GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0
            || !buf[..len as usize]
                .iter()
                .copied()
                .eq("Chrome_WidgetWin_1".encode_utf16())
        {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        observe(h, pid, false).then_some(pid)
    }
}
