//! Only read session rows that the running WeChat client exposes through UI Automation.
//! Triggered by shell flashes. Previews never go to disk or to a network service.
use super::*;
use std::{
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        System::{Com::*, Variant::VARIANT},
        UI::Accessibility::*,
    },
    core::Interface,
};

const PREFIX: &str = "session_item_";

#[derive(Clone, Debug, PartialEq)]
struct Row {
    key: String,
    contact: String,
    summary: String,
    unread: u32,
    minute: Option<u32>,
}

// 数字、单位、状态分开解析，避免把聊天正文里的数字或方括号表情当成未读数。
fn badge(line: &str) -> Option<(u32, &str)> {
    let bracket = line.starts_with('[');
    let text = line.strip_prefix('[').unwrap_or(line).trim_start();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let amount = text[..digits].parse::<u32>().ok()?;
    let rest = text[digits..].strip_prefix('+').unwrap_or(&text[digits..]);
    let unit = rest.trim_start();
    if bracket {
        let inner = unit.strip_prefix('条').unwrap_or(unit);
        return Some((amount, inner.trim_start().strip_prefix(']')?.trim_start()));
    }
    if let Some(state) = unit.strip_prefix('条') {
        return matches!(state.trim(), "未读" | "未读消息" | "新消息").then_some((amount, ""));
    }
    if rest == unit {
        return None;
    }
    let mut parts = unit.split_ascii_whitespace();
    let first = parts.next()?;
    let valid = match parts.next() {
        None => first.eq_ignore_ascii_case("unread"),
        Some(word) => {
            (first.eq_ignore_ascii_case("unread") || first.eq_ignore_ascii_case("new"))
                && (word.eq_ignore_ascii_case("message") || word.eq_ignore_ascii_case("messages"))
        }
    };
    (valid && parts.next().is_none()).then_some((amount, ""))
}

fn minute(text: &str) -> Option<u32> {
    let (hour, tail) = text.split_once(':')?;
    let (clock, half) = match (
        hour.strip_prefix("上午"),
        hour.strip_prefix("下午"),
        tail.split_once(' '),
    ) {
        (Some(h), _, None) => ((h, tail), Some(0)),
        (_, Some(h), None) => ((h, tail), Some(12)),
        (_, _, Some((m, "AM"))) => ((hour, m), Some(0)),
        (_, _, Some((m, "PM"))) => ((hour, m), Some(12)),
        _ => ((hour, tail), None),
    };
    let (h, m) = (clock.0.trim(), clock.1);
    if !(1..=2).contains(&h.len())
        || m.len() != 2
        || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let hour = h.parse::<u32>().ok()?;
    let minutes = m.parse::<u32>().ok()?;
    let resolved = match half {
        Some(offset) if (1..=12).contains(&hour) => hour % 12 + offset,
        None if hour < 24 => hour,
        _ => return None,
    };
    (minutes < 60).then_some(resolved * 60 + minutes)
}

#[derive(Default)]
struct ChatPreview<'a> {
    message: &'a str,
    timestamp: Option<u32>,
    pending: u32,
    new_marker: bool,
    silenced: bool,
    directed: bool,
}

impl<'a> ChatPreview<'a> {
    // 展示通知和判断已读使用同一份会话解析结果。仅有状态、时间不能证明已读。
    fn read(label: &'a str) -> Self {
        let mut chat = Self::default();
        for part in label.lines().skip(1).map(str::trim) {
            match part {
                "" | "Pinned" | "置顶聊天" | "已置顶" => (),
                "静音" | "Muted" | "Do Not Disturb" | "消息免打扰" | "免打扰" => {
                    chat.silenced = true
                }
                "有人@我" | "Mentioned you" | "@我" => chat.directed = true,
                "New messages" | "以下为新消息" | "有新消息" => chat.new_marker = true,
                _ => {
                    let body = match badge(part) {
                        Some((n, payload)) => {
                            chat.pending = chat.pending.max(n);
                            payload
                        }
                        None => {
                            if let Some(time) = minute(part) {
                                chat.timestamp = Some(time);
                                continue;
                            }
                            if chat.timestamp.is_some() {
                                continue;
                            }
                            part
                        }
                    };
                    if !body.is_empty() {
                        chat.directed |= body.starts_with("[@我]") || body.starts_with("[有人@我]");
                        chat.message = body;
                    }
                }
            }
        }
        chat
    }

    fn is_read(&self) -> bool {
        !self.message.is_empty() && self.pending == 0 && !self.new_marker && !self.directed
    }
}

fn parse(key: String, name: &str) -> Option<Row> {
    match key.strip_prefix(PREFIX)? {
        ""
        | "foldgroup"
        | "notifymessage"
        | "officialaccounts"
        | "brandsessionholder"
        | "brandservicesessionholder" => return None,
        id if id.starts_with("gh_") => return None,
        _ => {}
    }
    let title = name.lines().next()?.trim();
    if matches!(
        title,
        "" | "服务通知" | "订阅号" | "服务号" | "公众号" | "折叠的群聊" | "折叠的聊天"
    ) {
        return None;
    }
    let chat = ChatPreview::read(name);
    if chat.pending == 0 || chat.message.is_empty() || (chat.silenced && !chat.directed) {
        return None;
    }
    Some(Row {
        key,
        contact: feed::compact(title, 96),
        summary: feed::compact(chat.message, 360),
        unread: chat.pending,
        minute: chat.timestamp,
    })
}

// Avoid treating old unread rows as notifications just because the client flashed.
fn recent(rows: Vec<Row>, now: u32) -> Vec<Row> {
    let mut result: Vec<_> = rows
        .iter()
        .filter(|r| r.minute.is_some_and(|t| (now + 1440 - t) % 1440 <= 2))
        .take(8)
        .cloned()
        .collect();
    if result.is_empty() && rows.len() == 1 && rows[0].minute.is_none() {
        result = rows;
    }
    result
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn with_list<T>(
    hwnd: HWND,
    f: impl FnOnce(&IUIAutomation, &IUIAutomationElement) -> Option<T>,
) -> Option<T> {
    if !NotificationApp::WeChat.owns(hwnd) {
        return None;
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apt = Apartment;
        let ui: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let settings: IUIAutomation2 = ui.cast().ok()?;
        settings.SetConnectionTimeout(900).ok()?;
        settings.SetTransactionTimeout(900).ok()?;
        let root = ui
            .ElementFromHandle(windows::Win32::Foundation::HWND(hwnd.cast()))
            .ok()?;
        f(&ui, &root)
    }
}

// Only consult notifications after a WeChat flash and with existing Windows consent.
// Check the publisher and timestamp before requesting any notification text.
fn toast_rows(when: u64) -> Option<Vec<Row>> {
    use windows::UI::Notifications::{KnownNotificationBindings, Management::*, NotificationKinds};
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    struct Runtime;
    impl Drop for Runtime {
        fn drop(&mut self) {
            unsafe {
                RoUninitialize();
            }
        }
    }
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).ok()?;
    }
    let _runtime = Runtime;
    let listener = UserNotificationListener::Current().ok()?;
    if listener.GetAccessStatus().ok()? != UserNotificationListenerAccessStatus::Allowed {
        return None;
    }
    let generic = KnownNotificationBindings::ToastGeneric().ok()?;
    let values = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .ok()?
        .join()
        .ok()?;
    let mut out = vec![];
    for notification in values {
        let Ok(created) = notification.CreationTime() else {
            continue;
        };
        let seconds = created.UniversalTime / 10_000_000 - 11_644_473_600;
        if seconds.abs_diff(when as i64) > 5 {
            continue;
        }
        let Ok(app) = notification.AppInfo() else {
            continue;
        };
        let Ok(name) = app.DisplayInfo().and_then(|info| info.DisplayName()) else {
            continue;
        };
        if !matches!(
            name.to_string_lossy().to_ascii_lowercase().as_str(),
            "微信" | "wechat" | "weixin"
        ) {
            continue;
        }
        let Ok(parts) = notification
            .Notification()
            .and_then(|t| t.Visual())
            .and_then(|v| v.GetBinding(&generic))
            .and_then(|b| b.GetTextElements())
        else {
            continue;
        };
        let text: Vec<_> = parts
            .into_iter()
            .filter_map(|p| p.Text().ok().map(|s| s.to_string_lossy()))
            .filter(|s| !s.trim().is_empty())
            .take(4)
            .collect();
        let Some((title, body)) = text.split_first() else {
            continue;
        };
        let summary = feed::compact(&body.join(" "), 360);
        if summary.is_empty() {
            continue;
        }
        out.push((
            seconds,
            Row {
                key: format!("toast:{}", notification.Id().ok()?),
                contact: feed::compact(title, 96),
                summary,
                unread: 1,
                minute: None,
            },
        ));
    }
    out.sort_by_key(|(seconds, _)| std::cmp::Reverse(*seconds));
    Some(out.into_iter().take(8).map(|(_, row)| row).collect())
}

fn session_labels(hwnd: HWND) -> Vec<(String, String)> {
    with_list(hwnd, |ui, root| unsafe {
        let filter = ui
            .CreatePropertyConditionEx(
                UIA_AutomationIdPropertyId,
                &VARIANT::from(PREFIX),
                PropertyConditionFlags_MatchSubstring,
            )
            .ok()?;
        let items = match root.FindAll(TreeScope_Descendants, &filter) {
            Ok(items) if items.Length().ok()? > 0 => items,
            _ => {
                let list = ui
                    .CreatePropertyCondition(
                        UIA_ControlTypePropertyId,
                        &VARIANT::from(UIA_ListItemControlTypeId.0),
                    )
                    .ok()?;
                root.FindAll(TreeScope_Descendants, &list).ok()?
            }
        };
        let mut rows = vec![];
        for n in 0..items.Length().ok()?.min(96) {
            let Ok(item) = items.GetElement(n) else {
                continue;
            };
            let key = item.CurrentAutomationId().unwrap_or_default().to_string();
            if key.starts_with(PREFIX)
                && let Ok(label) = item.CurrentName()
            {
                rows.push((key, label.to_string()));
            }
        }
        Some(rows)
    })
    .unwrap_or_default()
}

fn read(hwnd: HWND) -> Vec<Row> {
    let rows = session_labels(hwnd)
        .into_iter()
        .filter_map(|(key, label)| parse(key, &label))
        .collect();
    let mut time = SYSTEMTIME::default();
    unsafe {
        GetLocalTime(&mut time);
    }
    recent(rows, time.wHour as u32 * 60 + time.wMinute as u32)
}

// The main chat survives closing to the tray. Login, settings and preview
// windows can share the process, so don't pick an arbitrary visible window.
pub(super) fn chat_window(hwnd: HWND) -> bool {
    unsafe {
        if hwnd.is_null()
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) != 0
        {
            return false;
        }
        let mut title = [0u16; 64];
        let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
        if n <= 0 || !system::wechat_tray_name(&String::from_utf16_lossy(&title[..n as usize])) {
            return false;
        }
        let mut class = [0u16; 96];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        chat_frame(&class, GetWindowLongW(hwnd, GWL_STYLE) as u32)
            && NotificationApp::WeChat.owns(hwnd)
    }
}

fn chat_frame(class: &str, style: u32) -> bool {
    class == "WeChatMainWndForPC"
        || (class.starts_with("Qt")
            && class.ends_with("QWindowIcon")
            && style & WS_MAXIMIZEBOX != 0)
}

// Hidden and minimized chats must never acknowledge new notifications.
fn main_chat(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 && chat_window(hwnd) }
}

// Missing rows can be off-screen. Only a matching, populated row without
// an unread badge is evidence of a read. Never age out an unread chat.
fn confirmed_read(card: &feed::Card, labels: &[(String, String)]) -> bool {
    let mut matches = labels.iter().filter(|(key, label)| {
        (key == &card.id || card.id.starts_with("toast:"))
            && label
                .lines()
                .next()
                .is_some_and(|name| name.trim() == card.title)
    });
    let Some((_, label)) = matches.next() else {
        return false;
    };
    if matches.next().is_some() {
        return false;
    }
    ChatPreview::read(label).is_read()
}

#[derive(Debug, PartialEq, Eq)]
enum Wake {
    Focus,
    Tray,
    Restore,
    Wait,
}

fn wake_action(visible: bool, minimized: bool, enabled: bool, tray: bool) -> Wake {
    match (visible, minimized, enabled, tray) {
        (_, _, false, _) => Wake::Wait,
        (true, false, _, _) => Wake::Focus,
        (_, _, _, true) => Wake::Tray,
        (true, true, _, false) => Wake::Restore,
        _ => Wake::Wait,
    }
}

// 只在内存中保存来源。通知卡片、预览队列和已读判断共用这个身份。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) struct Source {
    pub(super) pid: u32,
    pub(super) hwnd: usize,
}

fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn main_windows() -> Vec<Source> {
    unsafe extern "system" fn collect(h: HWND, param: LPARAM) -> i32 {
        if chat_window(h) {
            let mut pid = 0;
            if GetWindowThreadProcessId(h, &mut pid) != 0 && pid != 0 {
                (*(param as *mut Vec<Source>)).push(Source {
                    pid,
                    hwnd: h as usize,
                });
            }
        }
        1
    }
    let mut result = Vec::new();
    unsafe {
        EnumWindows(Some(collect), std::ptr::from_mut(&mut result) as LPARAM);
    }
    result
}

impl Source {
    pub(super) fn from_flash(h: HWND) -> Option<Self> {
        let mut pid = 0;
        if h.is_null() || unsafe { GetWindowThreadProcessId(h, &mut pid) } == 0 || pid == 0 {
            return None;
        }
        if chat_window(h) {
            return Some(Self {
                pid,
                hwnd: h as usize,
            });
        }
        // 微信有时从辅助窗口发送闪烁事件，只在同进程内查找主窗口。
        if !NotificationApp::WeChat.owns(h) {
            return None;
        }
        unique(main_windows().into_iter().filter(|w| w.pid == pid))
    }
    fn current(self) -> Option<HWND> {
        let h = self.hwnd as HWND;
        let mut pid = 0;
        (unsafe { GetWindowThreadProcessId(h, &mut pid) } != 0 && pid == self.pid && chat_window(h))
            .then_some(h)
    }
    fn resolve(self) -> Option<HWND> {
        self.current().or_else(|| {
            unique(main_windows().into_iter().filter(|w| w.pid == self.pid)).map(|w| w.hwnd as HWND)
        })
    }
    fn single(self) -> bool {
        let windows = main_windows();
        windows.as_slice() == [self]
    }
}

// 微信双开时，Windows 可能给其中一个图标分配 GUID，另一个才有窗口句柄。
// 先确认有句柄的归属；只有余下恰好一个微信和一个 GUID 时才能唯一对应。
fn instance_icon(
    pid: u32,
    ids: &[tray_source::Id],
    windows: &[Source],
    owner: impl Fn(tray_source::Id) -> Option<u32>,
) -> Option<tray_source::Id> {
    use tray_source::Id;
    if windows.iter().filter(|w| w.pid == pid).count() != 1 {
        return None;
    }
    let mut pending = windows
        .iter()
        .map(|w| w.pid)
        .collect::<std::collections::HashSet<_>>();
    let mut unassigned = None;
    let mut complete = pending.len() == windows.len() && windows.len() == ids.len();
    let mut matched = None;
    for &id in ids {
        match id {
            Id::Window(..) => {
                let Some(registered) = owner(id) else {
                    complete = false;
                    continue;
                };
                if !pending.remove(&registered) {
                    complete = false;
                }
                if registered == pid && matched.replace(id).is_some() {
                    return None;
                }
            }
            Id::Guid(_) => {
                if unassigned.replace(id).is_some() {
                    complete = false;
                }
            }
        }
    }
    matched.or_else(|| {
        if complete && pending.len() == 1 && pending.contains(&pid) {
            unassigned
        } else {
            None
        }
    })
}

fn registered_icon(pid: u32) -> Option<tray_source::Id> {
    instance_icon(
        pid,
        &tray_source::wechat_ids(),
        &main_windows(),
        tray_source::Id::pid,
    )
}

fn chat_tray_button(initial: HWND, source: Source) -> Option<system::TrayButton> {
    if main_chat(initial) {
        return None;
    }
    let ids = tray_source::wechat_ids();
    let windows = main_windows();
    // 灵动岛刚收回时前台窗口可能短暂为空，等窗口切换完成再向系统托盘请求定位。
    let mut owner = unsafe { GetForegroundWindow() };
    for _ in 0..6 {
        if !owner.is_null() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
        owner = unsafe { GetForegroundWindow() };
    }
    if ids.len() > 1
        || windows.as_slice() != [source]
        || ids
            .first()
            .and_then(|id| id.pid())
            .is_some_and(|pid| pid != source.pid)
    {
        // 已最小化但仍可见的微信可直接给来源窗口发送还原命令，避免碰到另一个账号。
        if unsafe { IsWindowVisible(initial) != 0 && IsIconic(initial) != 0 } {
            return None;
        }
        let id = instance_icon(source.pid, &ids, &windows, tray_source::Id::pid)?;
        let button = tray_recovery::wechat_button(owner, id, || false)?;
        // 查找期间可能发生账号退出、重开或托盘重排，发送点击前再核验一次。
        return (registered_icon(source.pid) == Some(id) && id.live()).then_some(button);
    }
    let mut buttons = system::tray_buttons().unwrap_or_default();
    if !initial.is_null()
        && unsafe { IsWindowVisible(initial) == 0 }
        && !buttons.iter().any(|b| system::wechat_tray_name(&b.name))
    {
        // 微信也可能固定在任务栏的通知区域，先查该区域，避免无谓地展开折叠托盘。
        let pinned =
            unsafe { system::tray_buttons_at(tray_recovery::taskbar_bridge()) }.unwrap_or_default();
        if pinned.iter().any(|b| system::wechat_tray_name(&b.name)) {
            buttons = pinned;
        } else if buttons.is_empty() {
            tray_recovery::initialize_overflow(owner, || false);
            for delay in [30, 60, 120] {
                thread::sleep(Duration::from_millis(delay));
                buttons = system::tray_buttons().unwrap_or_default();
                if !buttons.is_empty() {
                    break;
                }
            }
        }
    }
    let mut candidates = buttons
        .into_iter()
        .filter(|b| system::wechat_tray_name(&b.name));
    candidates.next().filter(|_| candidates.next().is_none())
}

// 微信使用自绘窗口。让客户端完成还原，避免在最小化动画中强切焦点，
// 或把已关闭到托盘的窗口仅从系统层面强制显示出来。
fn restore_chat(source: Source, button: Option<system::TrayButton>) -> Option<HWND> {
    unsafe {
        // 托盘查询期间窗口可能已经被用户还原或由客户端重建，操作前重新确认。
        let hwnd = source.resolve()?;
        let action = wake_action(
            IsWindowVisible(hwnd) != 0,
            IsIconic(hwnd) != 0,
            IsWindowEnabled(hwnd) != 0,
            button.is_some(),
        );
        #[cfg(test)]
        println!("唤醒方式 {action:?}");
        match action {
            Wake::Focus => {}
            Wake::Tray => button?.invoke(false).ok()?,
            Wake::Restore => {
                if PostMessageW(hwnd, WM_SYSCOMMAND, SC_RESTORE as WPARAM, 0) == 0 {
                    return None;
                }
            }
            Wake::Wait => return None,
        }
        let until = Instant::now() + Duration::from_millis(1500);
        let mut current = hwnd;
        while Instant::now() < until {
            if current.is_null() || IsWindow(current) == 0 {
                current = source.resolve()?;
            }
            if main_chat(current) && IsWindowEnabled(current) != 0 {
                let mut pid = 0;
                if GetWindowThreadProcessId(current, &mut pid) == 0 || pid != source.pid {
                    return None;
                }
                if GetForegroundWindow() != current {
                    SetForegroundWindow(current);
                }
                return Some(current);
            }
            thread::sleep(Duration::from_millis(30));
        }
    }
    None
}

pub(super) fn open_existing(source: Option<Source>, key: &str, contact: &str) -> bool {
    // 同一时间只发出一次唤醒请求，避免连续点击触发两次托盘切换。
    static WAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WAKING.lock().unwrap_or_else(|e| e.into_inner());
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return false;
    }
    let _apt = Apartment;
    let Some(source) = source.or_else(|| unique(main_windows().into_iter())) else {
        return false;
    };
    let Some(initial) = source.resolve() else {
        return false;
    };
    let button = chat_tray_button(initial, source);
    let Some(hwnd) = restore_chat(source, button) else {
        return false;
    };
    if key.starts_with(PREFIX) {
        select(hwnd, key, contact);
    }
    true
}

// 只在本次唤醒的主窗口已就绪且取得前台后定位会话，普通提醒无需操作会话列表。
fn select(hwnd: HWND, key: &str, contact: &str) {
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(120));
        if !main_chat(hwnd) || unsafe { IsWindowEnabled(hwnd) == 0 } {
            return;
        }
        if unsafe { GetForegroundWindow() != hwnd } {
            continue;
        }
        let selected = with_list(hwnd, |ui, root| unsafe {
            let filter = ui
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(key))
                .ok()?;
            let row = root.FindFirst(TreeScope_Descendants, &filter).ok()?;
            let name = row.CurrentName().ok()?.to_string();
            if name.lines().next()?.trim() != contact || GetForegroundWindow() != hwnd {
                return None;
            }
            if let Ok(pattern) = row.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            ) && pattern.Select().is_ok()
            {
                return Some(());
            }
            row.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .ok()?
                .Invoke()
                .ok()
        });
        if selected.is_some() {
            return;
        }
    }
}

#[cfg(test)]
#[test]
fn wechat_wake_routes() {
    use Wake::*;
    for tray in [true, false] {
        assert_eq!(wake_action(true, false, true, tray), Focus);
        assert_eq!(wake_action(true, false, false, tray), Wait);
        assert_eq!(wake_action(true, true, false, tray), Wait);
    }
    assert_eq!(wake_action(true, true, true, true), Tray);
    assert_eq!(wake_action(true, true, true, false), Restore);
    for minimized in [true, false] {
        assert_eq!(wake_action(false, minimized, true, true), Tray);
        assert_eq!(wake_action(false, minimized, true, false), Wait);
    }
}

#[cfg(test)]
#[test]
#[ignore = "需要已登录且最小化或收进托盘的微信，仅还原当前主窗口"]
fn wechat_background_notification() {
    unsafe {
        let hwnd = NotificationApp::WeChat.window();
        assert!(chat_window(hwnd) && !main_chat(hwnd));
        println!(
            "还原前，可见={}，最小化={}",
            IsWindowVisible(hwnd),
            IsIconic(hwnd)
        );
        assert!(open_existing(None, "", ""));
        thread::sleep(Duration::from_millis(400));
        assert!(main_chat(hwnd) && IsWindowEnabled(hwnd) != 0);
        println!(
            "微信已还原，原窗口处于前台={}",
            GetForegroundWindow() == hwnd
        );
    }
}

#[cfg(test)]
#[test]
#[ignore = "需要已登录且最小化的微信，验证托盘不可用时的系统还原"]
fn wechat_restore_without_tray() {
    unsafe {
        let hwnd = NotificationApp::WeChat.window();
        assert!(chat_window(hwnd) && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) != 0);
        assert_eq!(
            restore_chat(Source::from_flash(hwnd).unwrap(), None),
            Some(hwnd)
        );
        thread::sleep(Duration::from_millis(400));
        assert!(main_chat(hwnd) && IsWindowEnabled(hwnd) != 0);
        println!("系统还原后原窗口处于前台={}", GetForegroundWindow() == hwnd);
    }
}

#[derive(Default)]
pub struct Reader {
    source: Option<Source>,
    last_flash: Option<Instant>,
    job: Option<thread::JoinHandle<Vec<Row>>>,
    queued: Option<(usize, u64)>,
    prior: Vec<Row>,
    when: u64,
    checking: Option<thread::JoinHandle<Vec<feed::Card>>>,
    last_check: Option<Instant>,
}
impl Reader {
    pub(super) fn for_source(source: Source) -> Self {
        Self {
            source: Some(source),
            ..Default::default()
        }
    }
    pub(super) fn accept_flash(&mut self, now: Instant) -> bool {
        if self
            .last_flash
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(900))
        {
            return false;
        }
        self.last_flash = Some(now);
        true
    }

    fn acknowledge(
        &mut self,
        alerts: &mut Vec<feed::Card>,
        opened: bool,
        read: &[feed::Card],
    ) -> bool {
        let before = alerts.len();
        alerts.retain(|c| {
            !c.wechat
                || c.source != self.source
                || (!(opened && c.id.is_empty()) && !read.contains(c))
        });
        self.prior
            .retain(|row| !read.iter().any(|c| c.id == row.key));
        before != alerts.len()
    }

    // Called by the normal status tick and on foreground changes. Only
    // inspect session rows while WeChat is open with pending named alerts.
    pub fn sync(&mut self, alerts: &mut Vec<feed::Card>) -> bool {
        let mut changed = false;
        if self.checking.as_ref().is_some_and(|j| j.is_finished()) {
            let read = self.checking.take().unwrap().join().unwrap_or_default();
            changed = self.acknowledge(alerts, false, &read);
        }
        if !alerts.iter().any(|c| c.wechat && c.source == self.source) {
            return changed;
        }
        let hwnd = unsafe { GetForegroundWindow() };
        if !self
            .source
            .is_some_and(|source| source.hwnd == hwnd as usize && source.current() == Some(hwnd))
            || unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 }
        {
            return changed;
        }
        changed |= self.acknowledge(alerts, true, &[]);
        if self.checking.is_none()
            && self
                .last_check
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(1500))
            && alerts.iter().any(|c| c.wechat && c.source == self.source)
        {
            let handle = hwnd as usize;
            let cards: Vec<_> = alerts
                .iter()
                .filter(|c| c.wechat && c.source == self.source)
                .cloned()
                .collect();
            self.last_check = Some(Instant::now());
            self.checking = Some(thread::spawn(move || {
                let labels = session_labels(handle as HWND);
                cards
                    .into_iter()
                    .filter(|c| confirmed_read(c, &labels))
                    .collect()
            }));
        }
        changed
    }

    pub fn request(&mut self, hwnd: HWND, when: u64) {
        if self.job.is_some() {
            self.queued = Some((hwnd as usize, when));
            return;
        }
        self.when = when;
        let handle = hwnd as usize;
        let source = self.source;
        self.job = Some(thread::spawn(move || {
            thread::sleep(Duration::from_millis(350));
            if source.and_then(Source::current) != Some(handle as HWND) {
                return Vec::new();
            }
            let mut rows = read(handle as HWND);
            if rows.is_empty() {
                thread::sleep(Duration::from_millis(500));
                if source.and_then(Source::current) != Some(handle as HWND) {
                    return Vec::new();
                }
                rows = read(handle as HWND);
            }
            // 双开时系统通知不提供可靠的账号归属，不用它替换另一账号的消息。
            if rows.is_empty() && source.is_some_and(Source::single) {
                toast_rows(when).unwrap_or_default()
            } else {
                rows
            }
        }));
    }
    pub fn poll(&mut self, alerts: &mut Vec<feed::Card>) -> bool {
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return false;
        }
        let rows = self.job.take().unwrap().join().unwrap_or_default();
        let delivered = self.when;
        if let Some((handle, when)) = self.queued.take() {
            self.request(handle as HWND, when);
        }
        if rows.is_empty() {
            return false;
        }
        let Some(i) = alerts.iter().position(|c| {
            c.wechat && c.source == self.source && c.id.is_empty() && c.when == delivered
        }) else {
            return false;
        };
        let changed: Vec<_> = rows
            .iter()
            .filter(|r| !self.prior.contains(r))
            .cloned()
            .collect();
        self.prior = rows;
        if changed.is_empty() {
            // A repeated shell flash for an unchanged unread conversation.
            alerts.remove(i);
            return true;
        }
        let when = alerts[i].when;
        // Only the newest unread preview for each WeChat conversation belongs here.
        let duplicates = |c: &feed::Card| {
            c.wechat
                && c.source == self.source
                && !c.id.is_empty()
                && changed.iter().any(|row| row.key == c.id)
        };
        let before = alerts[..i].iter().filter(|c| duplicates(c)).count();
        alerts.retain(|c| !duplicates(c));
        let i = i - before;
        alerts.splice(
            i..=i,
            changed.into_iter().map(|row| feed::Card {
                wechat: true,
                source: self.source,
                id: row.key,
                title: row.contact,
                body: row.summary,
                when,
                ..Default::default()
            }),
        );
        alerts.truncate(48);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_chat_frame_excludes_login_and_tray_helpers() {
        let style = 0x96c70000;
        assert!(chat_frame("Qt51514QWindowIcon", style & !WS_VISIBLE));
        assert!(chat_frame("Qt51514QWindowIcon", style | WS_MINIMIZE));
        assert!(chat_frame("WeChatMainWndForPC", 0));
        assert!(!chat_frame("Qt51514QWindowIcon", style & !WS_MAXIMIZEBOX));
        assert!(!chat_frame("Qt51514WxTrayIconMessageWindowClass", style));
        assert!(!chat_frame("WeChatLoginWndForPC", style));
    }

    fn row(name: &str) -> Option<Row> {
        parse("session_item_test".into(), name)
    }
    #[test]
    fn localized_badges_agree_with_acknowledgement() {
        for label in [
            "[12条]",
            "[12+]",
            "12 条未读消息",
            "12条新消息",
            "12条未读",
            "12 unread",
            "12 unread messages",
            "12 New Messages",
        ] {
            let raw = format!("会话\n正文\n10:32\n{label}");
            assert_eq!(row(&raw).unwrap().unread, 12);
            assert!(!ChatPreview::read(&raw).is_read());
        }
        assert_eq!(
            row("会话\n[99+条] 正文\n下午1:02").unwrap().minute,
            Some(782)
        );
        assert_eq!(minute("12:00 AM"), Some(0));
        assert_eq!(minute("上午12:15"), Some(15));
        assert_eq!(minute("24:00"), None);
        assert_eq!(minute("15:15 PM"), None);
        assert_eq!(minute("00:60"), None);
        for body in [
            "2026",
            "[图片]",
            "[99++]",
            "3条未读消息测试",
            "1 unread message from me",
            "1new messages",
            "[4294967296条]",
        ] {
            assert_eq!(badge(body), None);
        }
        assert!(!ChatPreview::read("会话\nPinned\n12:05\nMuted").is_read());
        assert!(ChatPreview::read("会话\n[文件] 正文\n12:05").is_read());
        assert!(row("会话\n[2] 正文\nMuted").is_none());
        assert!(row("会话\n[2] 正文\nMuted\nMentioned you").is_some());
        assert_eq!(row("会话\n[2] [图片]\n13:00").unwrap().summary, "[图片]");
    }

    #[test]
    fn private_group_and_muted() {
        let r = row("小林\r\n[2条]\r\n开会吗？\r\n12:41").unwrap();
        assert_eq!(
            (r.contact.as_str(), r.summary.as_str(), r.unread),
            ("小林", "开会吗？", 2)
        );
        assert_eq!(
            row("讨论组\n[4条] 李：好了\n16:55").unwrap().summary,
            "李：好了"
        );
        assert!(row("群组\n[2]\n消息\n10:55\n消息免打扰").is_none());
        assert!(row("无未读\n旧消息\n12:30").is_none());
        assert!(row("群组\n[1]\n[有人@我] 看一下\n10:55\n免打扰").is_some());
        assert_eq!(minute("3:45 PM"), Some(945));
    }
    #[test]
    fn duplicate_tray_names_match_account_even_after_reordering() {
        use tray_source::Id;
        let (a, b) = (Id::Window(100, 1), Id::Window(200, 1));
        let owner = |id| match id {
            Id::Window(h, _) => Some(h as u32),
            _ => None,
        };
        let windows = [Source { pid: 100, hwnd: 1 }, Source { pid: 200, hwnd: 2 }];
        let pick = |pid, ids: &[Id]| instance_icon(pid, ids, &windows, owner);
        assert_eq!(pick(100, &[b, a]), Some(a));
        assert_eq!(pick(200, &[b, a]), Some(b));
        assert_eq!(pick(200, &[a]), None);
        assert_eq!(pick(200, &[a, b, Id::Window(200, 2)]), None);
        let guid = Id::Guid(1);
        for icons in [[guid, a], [a, guid]] {
            assert_eq!(pick(100, &icons), Some(a));
            assert_eq!(pick(200, &icons), Some(guid));
        }
        assert_eq!(pick(200, &[guid, Id::Guid(2)]), None);
        assert_eq!(pick(200, &[guid, Id::Window(999, 0)]), None);
        assert_eq!(pick(200, &[guid]), None);
        assert_eq!(pick(999, &[a, guid]), None);
        assert_eq!(instance_icon(200, &[a, guid], &windows, |_| None), None);
        assert_eq!(
            instance_icon(200, &[a, guid], &[windows[1]; 2], owner),
            None
        );
    }

    #[test]
    #[ignore = "需要两个已登录微信，只验证从通知来源到真实按钮的映射，不唤醒"]
    fn dual_notification_routes() {
        unsafe {
            let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let _apt = Apartment;
            let windows = main_windows();
            assert_eq!(windows.len(), 2);
            let mut resolved = std::collections::HashSet::new();
            for source in windows {
                let h = source.current().unwrap();
                assert_eq!(Source::from_flash(h), Some(source));
                let id = registered_icon(source.pid).expect("应能唯一定位图标");
                assert!(resolved.insert(id));
                let button = chat_tray_button(h, source);
                println!(
                    "pid={} visible={} minimized={} guid={} mapped={}",
                    source.pid,
                    IsWindowVisible(h),
                    IsIconic(h),
                    matches!(id, tray_source::Id::Guid(_)),
                    button.is_some()
                );
                if IsWindowVisible(h) == 0 {
                    assert!(button.is_some());
                }
            }
            SetThreadDpiAwarenessContext(old);
        }
    }

    #[test]
    fn concurrent_wechat_accounts_keep_separate_previews_and_receipts() {
        let now = Instant::now();
        let sources = [Source { pid: 1, hwnd: 41 }, Source { pid: 2, hwnd: 42 }];
        let mut readers = sources.map(Reader::for_source);
        let mut alerts = sources
            .map(|source| feed::Card {
                source: Some(source),
                wechat: true,
                when: 19,
                ..Default::default()
            })
            .to_vec();
        for r in &mut readers {
            assert!(r.accept_flash(now));
            assert!(!r.accept_flash(now + Duration::from_millis(150)));
            r.when = 19;
            let same = row("测试\n[1]\n消息\n23:59").unwrap();
            r.job = Some(thread::spawn(move || vec![same]));
        }
        let mut generic = alerts.clone();
        assert!(readers[0].acknowledge(&mut generic, true, &[]));
        assert_eq!(generic, [alerts[1].clone()]);
        for r in readers.iter_mut().rev() {
            while !r.job.as_ref().unwrap().is_finished() {
                thread::yield_now();
            }
            assert!(r.poll(&mut alerts));
        }
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[0].id, alerts[1].id);
        assert_eq!(alerts[0].source, Some(sources[0]));
        assert_eq!(alerts[1].source, Some(sources[1]));
        let first = alerts[0].clone();
        assert!(readers[0].acknowledge(&mut alerts, false, &[first]));
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].source, Some(sources[1]));
        assert_eq!(readers[1].prior.len(), 1);
    }

    #[test]
    fn opening_chat_acknowledges_only_generic_wechat_alerts() {
        let mut reader = Reader::default();
        let placeholder = feed::Card {
            wechat: true,
            ..Default::default()
        };
        let chat = feed::Card {
            id: "session_item_1".into(),
            ..placeholder.clone()
        };
        let codex = feed::Card::default();
        let mut alerts = vec![
            placeholder.clone(),
            chat.clone(),
            placeholder,
            codex.clone(),
        ];
        assert!(!reader.acknowledge(&mut alerts, false, &[]));
        assert!(reader.acknowledge(&mut alerts, true, &[]));
        assert_eq!(alerts, [chat, codex]);
        assert!(!reader.acknowledge(&mut alerts, true, &[]));
    }

    #[test]
    fn read_requires_matching_chat_and_never_clears_a_newer_message() {
        let chat = feed::Card {
            wechat: true,
            id: "session_item_1".into(),
            title: "测试".into(),
            when: 1,
            ..Default::default()
        };
        let check = |label: &str| confirmed_read(&chat, &[(chat.id.clone(), label.into())]);
        assert!(!confirmed_read(&chat, &[]));
        assert!(!check("测试"));
        assert!(!check("其他\n内容\n12:01"));
        assert!(!check("测试\n[3条] 消息\n12:01"));
        assert!(!check("测试\n内容\n12:01\n1条未读消息"));
        assert!(!check("测试\n有新消息\n12:01"));
        assert!(check("测试\n消息\n12:01"));
        let toast = feed::Card {
            id: "toast:5".into(),
            ..chat.clone()
        };
        let row = (chat.id.clone(), "测试\n消息\n12:01".to_string());
        assert!(confirmed_read(&toast, std::slice::from_ref(&row)));
        assert!(!confirmed_read(
            &toast,
            &[row.clone(), ("session_item_2".into(), row.1)]
        ));
        let mut reader = Reader::default();
        let new = feed::Card {
            when: 2,
            ..chat.clone()
        };
        let mut alerts = vec![new.clone()];
        assert!(!reader.acknowledge(&mut alerts, false, &[chat]));
        assert!(reader.acknowledge(&mut alerts, false, &[new]));
        assert!(alerts.is_empty());
    }

    #[test]
    fn replace_placeholder_and_respect_clear() {
        let r = row("测试\n[1]\n新消息\n23:59").unwrap();
        assert!(recent(vec![r.clone()], 0).len() == 1);
        assert!(recent(vec![r.clone()], 720).is_empty());
        let mut alerts = vec![feed::Card {
            wechat: true,
            when: 19,
            ..Default::default()
        }];
        let mut reader = Reader {
            when: 19,
            ..Default::default()
        };
        for clear in [false, true] {
            let mut msg = r.clone();
            if clear {
                alerts.clear();
                msg.unread += 1;
            }
            reader.job = Some(thread::spawn(move || vec![msg]));
            while !reader.job.as_ref().unwrap().is_finished() {
                thread::yield_now();
            }
            assert_eq!(reader.poll(&mut alerts), !clear);
            if clear {
                assert!(alerts.is_empty());
            } else {
                assert_eq!(alerts[0].body, "新消息");
            }
        }
    }
    #[test]
    #[ignore = "Read-only check of WeChat accessibility, no names or message bodies"]
    fn accessibility_check() {
        use windows::UI::Notifications::Management::*;
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        let _apt = Apartment;
        println!(
            "Existing Windows consent: {}",
            UserNotificationListener::Current()
                .and_then(|l| l.GetAccessStatus())
                .is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed)
        );
        use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId};
        unsafe extern "system" fn visit(hwnd: HWND, _l: LPARAM) -> i32 {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if NotificationApp::WeChat.owns(hwnd) {
                let size = with_list(hwnd, |ui, root| {
                    let filter = ui
                        .CreatePropertyConditionEx(
                            UIA_AutomationIdPropertyId,
                            &VARIANT::from(PREFIX),
                            PropertyConditionFlags_MatchSubstring,
                        )
                        .ok()?;
                    root.FindAll(TreeScope_Descendants, &filter)
                        .ok()?
                        .Length()
                        .ok()
                });
                if size.is_some_and(|n| n > 0) {
                    println!("accessible conversation controls available");
                }
            }
            1
        }
        unsafe {
            EnumWindows(Some(visit), 0);
        }
    }
}
