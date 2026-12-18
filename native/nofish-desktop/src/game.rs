//! A separate invocation of the same executable owns the tray while the desktop
//! is stopped. No UI runtime, hooks, status timer or renderer in that process.
use super::*;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::{Duration, Instant},
};

pub(super) const CLASS: &str = "NofishGameTray";
const HELPER: &str = "--game-tray";
const RESUME: &str = "--resume-desktop";
const MENU: u32 = WAKE + 1;
const WAIT_DESKTOP: usize = 203;
const READY: u32 = WM_APP + 230;
const COMMIT: u32 = READY + 1;
const WAKE: u32 = READY + 2;
const START_TIMER: usize = 201;
const RETRY_ICON: usize = 202;
const HOTKEY: i32 = 1;
const DEFAULT_KEY: u32 = ((MOD_CONTROL | MOD_ALT) << 16) | b'G' as u32;

pub(super) fn shortcut(data: &Data) -> u32 {
    data.dock()["gameRestoreKey"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v == 0 || valid(*v))
        .unwrap_or(DEFAULT_KEY)
}
fn valid(key: u32) -> bool {
    let m = key >> 16;
    m & !(MOD_CONTROL | MOD_ALT | MOD_SHIFT) == 0
        && m & (MOD_CONTROL | MOD_ALT) != 0
        && m.count_ones() >= 2
        && matches!(key as u16, 48..=57|65..=90|VK_F1..=VK_F11)
}
pub(super) fn caption(key: u32) -> String {
    if key == 0 {
        return "未设置".into();
    }
    let mut label = String::new();
    for (flag, name) in [
        (MOD_CONTROL, "Ctrl+"),
        (MOD_ALT, "Alt+"),
        (MOD_SHIFT, "Shift+"),
    ] {
        if key >> 16 & flag != 0 {
            label.push_str(name);
        }
    }
    let vk = key as u16;
    if vk >= VK_F1 {
        label.push_str(&format!("F{}", vk - VK_F1 + 1));
    } else {
        label.push(vk as u8 as char);
    }
    label
}
pub(super) fn capture(vk: u16) -> Option<u32> {
    if matches!(vk, VK_DELETE | VK_BACK) {
        return Some(0);
    }
    let mut m = 0;
    for (k, flag) in [
        (VK_CONTROL, MOD_CONTROL),
        (VK_MENU, MOD_ALT),
        (VK_SHIFT, MOD_SHIFT),
    ] {
        if unsafe { GetKeyState(k as i32) } < 0 {
            m |= flag;
        }
    }
    let key = (m << 16) | vk as u32;
    valid(key).then_some(key)
}
pub(super) fn available(h: HWND, key: u32) -> bool {
    if key == 0 {
        return true;
    }
    unsafe {
        if !register(h, key) {
            return false;
        }
        UnregisterHotKey(h, HOTKEY);
    }
    true
}
unsafe fn register(h: HWND, key: u32) -> bool {
    RegisterHotKey(h, HOTKEY, (key >> 16) | MOD_NOREPEAT, key & 0xffff) != 0
}

fn pid(h: HWND) -> u32 {
    let mut id = 0;
    if !h.is_null() {
        unsafe {
            GetWindowThreadProcessId(h, &mut id);
        }
    }
    id
}
fn post(h: HWND, msg: u32, w: usize) -> bool {
    !h.is_null() && unsafe { PostMessageW(h, msg, w, 0) != 0 }
}
// The two processes alternate as parents. Prevent handles inherited from
// Explorer, shell extensions or GUI libraries from accumulating with each cycle.
pub(super) struct Pending {
    child: OwnedHandle,
    id: u32,
    started: Instant,
}
impl Pending {
    fn launch(flag: &str, root: &std::path::Path, extra: &str) -> io::Result<Self> {
        use windows_sys::Win32::System::Threading::{
            CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW,
        };
        let exe = wide(std::env::current_exe()?);
        // Only fixed flags and decimal numbers precede the one variable argument.
        let mut cmd: Vec<u16> =
            format!("Nofish.exe {flag} {} {extra} --data \"", std::process::id())
                .encode_utf16()
                .collect();
        cmd.extend(root.as_os_str().encode_wide());
        let trailing = cmd.iter().rev().take_while(|&&c| c == b'\\' as u16).count();
        cmd.extend(std::iter::repeat_n(b'\\' as u16, trailing));
        cmd.extend([b'"' as u16, 0]);
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        unsafe {
            if CreateProcessW(
                exe.as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &startup,
                &mut info,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            CloseHandle(info.hThread);
            Ok(Self {
                child: OwnedHandle::from_raw_handle(info.hProcess),
                id: info.dwProcessId,
                started: Instant::now(),
            })
        }
    }
    fn matches(&self, from: usize, class: &str) -> bool {
        self.id as usize == from && pid(handle(class)) == self.id
    }
    fn failed(&self) -> bool {
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        unsafe {
            WaitForSingleObject(self.child.as_raw_handle(), 0) != WAIT_TIMEOUT
                || self.started.elapsed() > Duration::from_secs(15)
        }
    }
}

impl Desk {
    pub(super) fn enter_game(&mut self) {
        if self.isolated || self.game.is_some() {
            return;
        }
        if self.files.busy() {
            message(self.pop, "文件操作结束后再开启游戏模式。");
            return;
        }
        let key = shortcut(&self.data);
        if !available(self.main, key) {
            message(
                self.pop,
                "恢复快捷键已被占用，请在「设置 → Console」更换或清除快捷键。",
            );
            return;
        }
        match Pending::launch(HELPER, &self.data.root, &key.to_string()) {
            Ok(p) => {
                self.game = Some(p);
                self.redraw();
            }
            Err(e) => message(self.pop, &format!("无法启动游戏模式。{e}")),
        }
    }
    // Keep the desktop and its tray alive until the new tray is usable.
    pub(super) fn game_handoff(&mut self, msg: &MSG) -> bool {
        let Some(p) = self.game.as_ref() else {
            return false;
        };
        if msg.message == READY && p.matches(msg.wParam, CLASS) {
            if !self.files.busy() && post(handle(CLASS), COMMIT, 0) {
                self.game = None;
                return true;
            }
            post(handle(CLASS), EXIT, 0);
        } else if msg.message != WM_TIMER || msg.wParam != STATUS_TIMER || !p.failed() {
            return false;
        }
        self.game = None;
        self.redraw();
        message(
            self.main,
            "游戏托盘未就绪，已保留 Nofish。请检查快捷键或稍后重试。",
        );
        false
    }
}

pub(super) fn start_guard() -> io::Result<Option<OwnedHandle>> {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    unsafe {
        let name = wide(r"Local\NofishDesktopSession");
        let guard = CreateMutexW(null(), 0, name.as_ptr());
        if guard.is_null() {
            return Err(io::Error::last_os_error());
        }
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let guard = OwnedHandle::from_raw_handle(guard);
        Ok((!exists).then_some(guard))
    }
}
pub(super) fn exit_tray() {
    post(handle(CLASS), EXIT, 0);
}
pub(super) fn desktop_ready() {
    post(handle(CLASS), READY, std::process::id() as usize);
}

// Shell callbacks can arrive directly at the window procedure, including
// inside a nested menu loop. Convert both sent and posted input to one wake.
pub(super) unsafe extern "system" fn tray_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    use windows_sys::Win32::UI::Shell::NIN_SELECT;
    const KEY_SELECT: u32 = NIN_SELECT + 1;
    let action = match m {
        TRAY => match l as u32 & 0xffff {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | KEY_SELECT => WAKE,
            WM_RBUTTONUP | WM_CONTEXTMENU => MENU,
            _ => return 0,
        },
        WM_HOTKEY if w == HOTKEY as usize => WAKE,
        WM_CLOSE => EXIT,
        n if n >= 0xc000 && n == explorer::broadcast() => SHELL_RESTART,
        _ => return DefWindowProcW(h, m, w, l),
    };
    post(h, action, 0);
    0
}
fn owner_matches(h: HWND) -> bool {
    let id = pid(h);
    id != 0
        && std::env::args_os()
            .nth(2)
            .and_then(|n| n.to_str()?.parse().ok())
            == Some(id)
}
pub(super) fn run_if_helper() -> bool {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).map(|v| v.as_os_str()) != Some(OsStr::new(HELPER)) {
        return false;
    }
    let owner = handle(BAR);
    if args.len() != 6 || args[4] != "--data" || !owner_matches(owner) || !handle(CLASS).is_null() {
        return true;
    }
    let Some(key) = args[3].to_str().and_then(|v| v.parse::<u32>().ok()) else {
        return true;
    };
    if key != 0 && !valid(key) {
        return true;
    }
    unsafe {
        let Ok(h) = window(CLASS) else { return true };
        let icon = LoadIconW(GetModuleHandleW(null()), std::ptr::without_provenance(1));
        let notify = || rt::notify(h as _, icon as _, TRAY, true);
        if (key == 0 || register(h, key)) && notify() {
            if SetTimer(h, START_TIMER, 16000, None) != 0
                && post(owner, READY, std::process::id() as usize)
            {
                tray_loop(h, PathBuf::from(&args[5]), notify);
            }
            rt::notify(h as _, icon as _, TRAY, false);
        }
        if key != 0 {
            UnregisterHotKey(h, HOTKEY);
        }
        DestroyWindow(h);
    }
    true
}
unsafe fn tray_loop(h: HWND, root: PathBuf, notify: impl Fn() -> bool) {
    let mut live = false;
    let mut requested = None;
    let mut waking: Option<Pending> = None;
    let mut msg = MSG::default();
    let mut retries = 0;
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        if msg.hwnd != h {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            continue;
        }
        match msg.message {
            EXIT => break,
            COMMIT if !live => {
                KillTimer(h, START_TIMER);
                live = true;
                if requested.is_none() {
                    continue;
                }
            }
            SHELL_RESTART => {
                retries = 0;
                if !notify() {
                    SetTimer(h, RETRY_ICON, 1000, None);
                }
                continue;
            }
            WM_TIMER if msg.wParam == RETRY_ICON => {
                retries += 1;
                if notify() || retries >= 8 {
                    KillTimer(h, RETRY_ICON);
                }
                continue;
            }
            WM_TIMER if msg.wParam == START_TIMER => {
                if !live {
                    break;
                }
                if waking.as_ref().is_some_and(Pending::failed) {
                    KillTimer(h, START_TIMER);
                    waking = None;
                    message(h, "Nofish 未能完成启动，托盘已保留，可再次点击恢复。");
                }
                continue;
            }
            READY if msg.wParam != 0 && pid(handle(BAR)) as usize == msg.wParam => break,
            MENU if live => {
                match canvas::game_menu(h, &["退出游戏模式，恢复 Nofish", "退出 Nofish"])
                {
                    1 => {}
                    2 if waking.is_none() => break,
                    _ => continue,
                }
            }
            WAKE => {}
            WM_TIMER if msg.wParam == WAIT_DESKTOP && requested.is_some() => {}
            _ => {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            }
        }
        if waking.is_some() {
            continue;
        }
        // The tray is ready a little before the old desktop has released
        // its AppBars and taskbar guard. Keep the first click through shutdown.
        let since = requested.get_or_insert_with(Instant::now);
        if !live {
            continue;
        }
        if !handle(BAR).is_null() {
            if since.elapsed() < Duration::from_secs(8) && SetTimer(h, WAIT_DESKTOP, 100, None) != 0
            {
                continue;
            }
            KillTimer(h, WAIT_DESKTOP);
            requested = None;
            message(h, "桌面进程仍在退出，请稍后重新打开 Nofish。");
            continue;
        }
        KillTimer(h, WAIT_DESKTOP);
        requested = None;
        if SetTimer(h, START_TIMER, 500, None) == 0 {
            message(h, "系统计时器不可用，请稍后重试。");
            continue;
        }
        match Pending::launch(RESUME, &root, "--autostart") {
            Ok(p) => {
                waking = Some(p);
            }
            Err(e) => {
                KillTimer(h, START_TIMER);
                message(h, &format!("无法恢复 Nofish。{e}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_tray_callbacks_reach_the_wake_queue() {
        // Message-only fixture: never interact with the user's tray or keys.
        unsafe {
            let class = wide("NofishGameCallbackTest");
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                lpfnWndProc: Some(tray_proc),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let h = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                instance,
                null(),
            );
            assert!(!h.is_null());
            let mut msg = MSG::default();
            for (kind, w, l, expected) in [
                (TRAY, 1, WM_LBUTTONUP, WAKE),
                (TRAY, 1, WM_RBUTTONUP, MENU),
                (TRAY, 0, 0x10401, WAKE),
                (WM_HOTKEY, HOTKEY as usize, 0, WAKE),
                (TRAY, 1, WM_CONTEXTMENU, MENU),
            ] {
                SendMessageW(h, kind, w, l as isize);
                assert_ne!(PeekMessageW(&mut msg, h, WAKE, MENU, PM_REMOVE), 0);
                assert_eq!(msg.message, expected);
            }
            PostMessageW(h, TRAY, 1, WM_LBUTTONUP as isize);
            assert_ne!(PeekMessageW(&mut msg, h, TRAY, TRAY, PM_REMOVE), 0);
            DispatchMessageW(&msg);
            assert_ne!(PeekMessageW(&mut msg, h, WAKE, WAKE, PM_REMOVE), 0);
            DestroyWindow(h);
            UnregisterClassW(class.as_ptr(), instance);
        }
    }
    #[test]
    fn busy_shortcut_is_not_claimed() {
        let key = ((MOD_CONTROL | MOD_SHIFT | MOD_ALT) << 16) | VK_F11 as u32;
        unsafe {
            if RegisterHotKey(null_mut(), 1901, key >> 16, key & 0xffff) != 0 {
                let busy = !available(null_mut(), key);
                UnregisterHotKey(null_mut(), 1901);
                assert!(busy);
                assert!(available(null_mut(), key));
            }
        }
    }
    #[test]
    fn wake_shortcut_requires_a_chord() {
        assert_eq!(caption(DEFAULT_KEY), "Ctrl+Alt+G");
        assert!(valid(DEFAULT_KEY));
        assert!(!valid(b'G' as u32));
        assert!(!valid((MOD_CONTROL << 16) | b'G' as u32));
        assert_eq!(capture(VK_DELETE), Some(0));
        assert!(!valid((DEFAULT_KEY & 0xffff0000) | VK_F12 as u32));
    }
}
