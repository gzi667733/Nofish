use super::*;
use std::cell::Cell;
use windows::{
    Win32::{System::Com::*, UI::Accessibility::*},
    core::{Interface, Result},
};
pub struct TrayButton {
    pub name: String,
    element: IUIAutomationElement,
}
impl TrayButton {
    #[cfg(test)]
    pub(super) fn same_element(&self, other: &Self) -> bool {
        unsafe {
            let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_ALL)
            else {
                return false;
            };
            ui.CompareElements(&self.element, &other.element)
                .is_ok_and(|same| same.as_bool())
        }
    }
    pub(super) fn bounds(&self) -> Option<RECT> {
        let r = unsafe { self.element.CurrentBoundingRectangle() }.ok()?;
        Some(RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    }

    pub fn invoke(&self, right: bool) -> Result<()> {
        unsafe {
            if right {
                self.element
                    .cast::<IUIAutomationElement3>()?
                    .ShowContextMenu()
            } else {
                let p: IUIAutomationInvokePattern =
                    self.element.GetCurrentPatternAs(UIA_InvokePatternId)?;
                p.Invoke()
            }
        }
    }
}
pub fn tray_buttons() -> Result<Vec<TrayButton>> {
    unsafe { tray_buttons_at(rt::tray_host()) }
}

pub(super) unsafe fn tray_buttons_at(bridge: HWND) -> Result<Vec<TrayButton>> {
    if bridge.is_null() {
        return Ok(vec![]);
    }
    let service: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL)?;
    if let Ok(limits) = service.cast::<IUIAutomation2>() {
        let _ = limits.SetConnectionTimeout(900);
        let _ = limits.SetTransactionTimeout(900);
    }
    let root = service.ElementFromHandle(windows::Win32::Foundation::HWND(bridge))?;
    let all = root.FindAll(TreeScope_Descendants, &service.CreateTrueCondition()?)?;
    let mut out = vec![];
    for i in 0..all.Length()? {
        let Ok(element) = all.GetElement(i) else {
            continue;
        };
        if element.CurrentAutomationId().unwrap_or_default() != "NotifyItemIcon"
            || element.CurrentClassName().unwrap_or_default() != "SystemTray.NormalButton"
        {
            continue;
        }
        let title = element.CurrentName().unwrap_or_default().to_string();
        let name = title.lines().next().unwrap_or("应用").trim().to_string();
        out.push(TrayButton { name, element });
    }
    Ok(out)
}
thread_local! {
 static TAP:Cell<u32>=const{Cell::new(0)};
 static KEY_HOOK:Cell<HHOOK>=const{Cell::new(null_mut())};
}
fn input(key: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}
unsafe extern "system" fn win(code: i32, m: usize, l: isize) -> isize {
    if code == 0 {
        let k = (*(l as *const KBDLLHOOKSTRUCT)).vkCode as u16;
        let side = match k {
            VK_LWIN => 1,
            VK_RWIN => 2,
            _ => 0,
        };
        let mut state = TAP.get();
        if k != 0xe8 && (state != 0 || side != 0) {
            let up = matches!(m as u32, WM_KEYUP | WM_SYSKEYUP);
            let modified = side != 0
                && !up
                && [VK_SHIFT, VK_MENU, VK_CONTROL]
                    .iter()
                    .any(|v| GetAsyncKeyState(*v as _) < 0);
            let toggle = rt::win_tap(&mut state, side, up, modified);
            TAP.set(state);
            if toggle
                && SendInput(
                    3,
                    [input(0xe8, 0), input(0xe8, 2), input(k, 3)].as_ptr(),
                    size_of::<INPUT>() as _,
                ) == 3
            {
                PostMessageW(handle(BAR), TOGGLE, 0, 0);
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, m, l)
}
pub fn hook(enabled: bool) {
    unsafe {
        let old = KEY_HOOK.replace(null_mut());
        if !old.is_null() {
            UnhookWindowsHookEx(old);
        }
        TAP.set(0);
        if enabled {
            KEY_HOOK.set(SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(win),
                GetModuleHandleW(null()),
                0,
            ));
        }
    }
}
pub fn message(h: HWND, s: &str) {
    unsafe {
        MessageBoxW(
            h,
            wide(s).as_ptr(),
            wide("Nofish").as_ptr(),
            MB_ICONINFORMATION,
        );
    }
}
pub fn execute(h: HWND, target: &str, args: &str, cwd: &str) {
    if target.is_empty() {
        return;
    }
    unsafe {
        let dir = wide(cwd);
        if ShellExecuteW(
            h,
            wide("open").as_ptr(),
            wide(target).as_ptr(),
            wide(args).as_ptr(),
            if cwd.is_empty() { null() } else { dir.as_ptr() },
            SW_SHOWNORMAL,
        ) as isize
            <= 32
        {
            message(h, "无法打开此项目，或操作已取消。");
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationApp {
    Codex,
    WeChat,
}

impl NotificationApp {
    // The packaged desktop may be hosted by ChatGPT.exe. codex.exe can also
    // be the CLI, so do not search PATH or launch the process by name.
    pub(super) const CODEX_ID: &'static str = "OpenAI.Codex_2p2nqsd0c76g0!App";

    pub fn owns(self, hwnd: HWND) -> bool {
        use windows_sys::Win32::{
            Storage::Packaging::Appx::GetApplicationUserModelId, System::Threading::*,
        };
        unsafe {
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, &mut pid) == 0 {
                return false;
            }
            if self == Self::WeChat {
                return matches!(
                    sound::process_name(pid).to_ascii_lowercase().as_str(),
                    "wechat" | "weixin"
                );
            }
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return false;
            }
            let mut id = [0u16; 132];
            let mut n = id.len() as u32;
            let result = GetApplicationUserModelId(h, &mut n, id.as_mut_ptr());
            CloseHandle(h);
            if result == ERROR_SUCCESS && n > 1 {
                return String::from_utf16_lossy(&id[..n as usize - 1])
                    .eq_ignore_ascii_case(Self::CODEX_ID);
            }
            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            String::from_utf16_lossy(&class[..len.max(0) as usize]).starts_with("Chrome_WidgetWin_")
                && sound::process_name(pid).eq_ignore_ascii_case("codex")
        }
    }
    pub(super) fn window(self) -> HWND {
        struct Search {
            app: NotificationApp,
            found: HWND,
        }
        unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
            let search = &mut *(param as *mut Search);
            if search.app == NotificationApp::WeChat {
                if wechat::chat_window(hwnd) {
                    if IsWindowVisible(hwnd) != 0 {
                        search.found = hwnd;
                        return 0;
                    }
                    search.found = hwnd;
                }
                return 1;
            }
            if IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER).is_null()
                && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)
                    == 0
                && GetWindowTextLengthW(hwnd) > 0
                && search.app.owns(hwnd)
            {
                search.found = hwnd;
                return 0;
            }
            1
        }
        let mut search = Search {
            app: self,
            found: null_mut(),
        };
        unsafe {
            EnumWindows(Some(visit), (&mut search as *mut Search) as LPARAM);
        }
        search.found
    }
    pub(super) fn matches_entry(self, name: &str) -> bool {
        match self {
            Self::WeChat => matches!(
                name.trim().to_ascii_lowercase().as_str(),
                "微信" | "wechat" | "weixin"
            ),
            Self::Codex => name.trim().eq_ignore_ascii_case("codex"),
        }
    }
    fn thread_link(id: &str) -> Option<String> {
        let valid = id.len() == 36
            && id.bytes().enumerate().all(|(n, b)| match n {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            });
        valid.then(|| format!("codex://threads/{id}"))
    }
    pub fn open_message(
        self,
        owner: HWND,
        card: feed::Card,
    ) -> Option<std::thread::JoinHandle<Option<feed::Card>>> {
        if self == Self::Codex
            && let Some(link) = Self::thread_link(&card.id)
            && unsafe {
                ShellExecuteW(
                    owner,
                    wide("open").as_ptr(),
                    wide(link).as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                ) as isize
            } > 32
        {
            return None;
        }
        if self == Self::Codex {
            let window = self.window();
            if !window.is_null() && unsafe { IsWindowVisible(window) != 0 } {
                unsafe {
                    if IsIconic(window) != 0 {
                        ShowWindowAsync(window, SW_RESTORE);
                    }
                    if SetForegroundWindow(window) == 0 && GetForegroundWindow() != window {
                        SwitchToThisWindow(window, 1);
                    }
                }
                return None;
            }
        }
        // 微信托盘和会话定位可能跨进程等待，不能在灵动岛的消息线程调用。
        let result = std::thread::Builder::new()
            .name("notification-open".into())
            .spawn(move || {
                if self == Self::WeChat {
                    if wechat::open_existing(card.source, &card.id, &card.title) {
                        return Some(card);
                    }
                    if card.source.is_some() {
                        message(null_mut(), "未能唤醒对应的微信。通知已保留，请稍后重试。");
                        return None;
                    }
                }
                let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                self.open_missing(null_mut());
                if com.is_ok() {
                    unsafe { CoUninitialize() };
                }
                None
            });
        if result.is_err() {
            message(owner, "无法启动通知跳转任务，请重试。");
        }
        result.ok()
    }

    fn open_missing(self, owner: HWND) {
        if self == Self::Codex {
            let target = format!(r"shell:AppsFolder\{}", Self::CODEX_ID);
            if unsafe {
                ShellExecuteW(
                    owner,
                    wide("open").as_ptr(),
                    wide(target).as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                ) as isize
            } > 32
            {
                return;
            }
        }
        // Running Weixin.exe again can open a new login window. If Windows
        // cannot confirm the client has exited, never launch the shortcut.
        if self == Self::WeChat && !wechat_exited(tray_source::process_names().as_ref()) {
            message(owner, "未能唤醒微信，请从系统托盘打开已登录的微信。");
            return;
        }
        if let Some(entry) = installed()
            .into_iter()
            .find(|a| self.matches_entry(&a.title))
        {
            execute(owner, &entry.target, "", "");
        } else {
            message(
                owner,
                match self {
                    Self::WeChat => "未找到微信，请确认已安装。",
                    Self::Codex => "未找到 Codex 桌面版，请确认已安装。",
                },
            );
        }
    }
}
fn wechat_exited(processes: Option<&std::collections::HashMap<u32, String>>) -> bool {
    processes.is_some_and(|names| {
        !names.is_empty()
            && !names.values().any(|exe| {
                exe.eq_ignore_ascii_case("weixin.exe") || exe.eq_ignore_ascii_case("wechat.exe")
            })
    })
}

pub(super) fn wechat_tray_name(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    ["微信", "wechat", "weixin"].iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|suffix| {
            suffix.is_empty() || suffix.starts_with([' ', '(', '（', '[', '【', ':', '：', '-'])
        })
    })
}

#[cfg(test)]
#[test]
fn wechat_tray_does_not_relaunch_an_existing_or_unknown_client() {
    use std::collections::HashMap;
    assert!(!wechat_exited(None));
    assert!(!wechat_exited(Some(&HashMap::new())));
    let mut processes = HashMap::from([(1, "explorer.exe".to_string())]);
    assert!(wechat_exited(Some(&processes)));
    for name in ["Weixin.exe", "WeChat.exe"] {
        processes.insert(2, name.to_string());
        assert!(!wechat_exited(Some(&processes)));
    }
    for label in [
        "微信",
        "微信 (2)",
        "微信（1条未读）",
        "WeChat [3]",
        "Weixin: 1",
    ] {
        assert!(wechat_tray_name(label));
    }
    for label in ["企业微信", "微信输入法", "WeChatWork", "卸载微信"] {
        assert!(!wechat_tray_name(label));
    }
}

#[cfg(test)]
#[test]
#[ignore = "read-only check of a signed-in WeChat desktop client"]
fn wechat_running_client_detection() {
    let processes = tray_source::process_names().expect("process enumeration");
    assert!(!wechat_exited(Some(&processes)));
    let hwnd = NotificationApp::WeChat.window();
    assert!(!hwnd.is_null());
    assert!(NotificationApp::WeChat.owns(hwnd));
    println!("Detected existing chat, visible={}", unsafe {
        IsWindowVisible(hwnd) != 0
    });
}

#[cfg(test)]
#[test]
fn notification_app_names_are_exact() {
    let id = "01234567-1234-5678-90ab-0123456789ab";
    assert_eq!(
        NotificationApp::thread_link(id),
        Some(format!("codex://threads/{id}"))
    );
    for invalid in [
        "",
        "incorrect",
        "01234567-1234-5678-90ab-0123456789a/",
        "0123456711234-5678-90ab-0123456789ab",
    ] {
        assert!(NotificationApp::thread_link(invalid).is_none());
    }
    assert!(NotificationApp::WeChat.matches_entry("微信"));
    assert!(NotificationApp::WeChat.matches_entry("Weixin"));
    assert!(!NotificationApp::WeChat.matches_entry("企业微信"));
    assert!(!NotificationApp::WeChat.matches_entry("卸载微信"));
    assert!(!NotificationApp::Codex.matches_entry("Codex CLI"));
}
pub fn system_exe(name: &str) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(buf.as_mut_ptr(), 512)
    } as usize;
    format!(
        "{}\\{}",
        String::from_utf16_lossy(&buf[..len.min(512)]),
        name
    )
}
pub fn pick(h: HWND, exe: bool) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 32768];
    let filter = wide(if exe {
        "应用程序\0*.exe\0"
    } else {
        "所有文件\0*.*\0"
    });
    let mut f = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as _,
        hwndOwner: h,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: 32768,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut f) } == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(
        &buf[..buf.iter().position(|&u| u == 0)?],
    ))
}
pub fn native_menu(h: HWND, entries: &[&str]) -> i32 {
    unsafe {
        let menu = CreatePopupMenu();
        for (i, e) in entries.iter().enumerate() {
            AppendMenuW(menu, MF_STRING, i + 1, wide(e.replace('&', "&&")).as_ptr());
        }
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        SetForegroundWindow(h);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            h,
            null(),
        );
        DestroyMenu(menu);
        cmd
    }
}

pub fn choose_dir(h: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::UI::Shell::*;
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        dlg.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR)
            .ok()?;
        dlg.Show(Some(windows::Win32::Foundation::HWND(h as _)))
            .ok()?;
        let p = dlg
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let result = p.to_string().ok();
        CoTaskMemFree(Some(p.as_ptr().cast()));
        result
    }
}
