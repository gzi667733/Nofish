//! Explorer may not create the overflow XAML tree until the first expansion.
//! Do not enumerate persistently, reuse stale UIA elements, or show registry-only icons.
use super::*;
use windows::Win32::{
    System::Com::{CLSCTX_ALL, CoCreateInstance},
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, TreeScope_Descendants,
        UIA_InvokePatternId,
    },
};

pub(super) const TIMER: usize = 13;
const DELAYS: [u32; 7] = [70, 140, 25, 60, 150, 300, 600];

#[derive(Default)]
pub(super) struct Load {
    next: usize,
    task: Option<Request<Reply>>,
    watch: Option<Request<Vec<tray_source::Id>>>,
    click: bool,
    #[cfg(test)]
    pub(super) simulated_misses: usize,
}
impl Load {
    pub(super) fn pending(&self) -> bool {
        self.next != 0 || self.task.is_some()
    }
    pub(super) fn clicking(&self) -> bool {
        self.click
    }
    fn delay(&mut self) -> Option<u32> {
        let delay = *DELAYS.get(self.next)?;
        self.next += 1;
        Some(delay)
    }
}

fn chevron_name(name: &str) -> bool {
    let compact = name.split_whitespace().collect::<String>().to_lowercase();
    matches!(
        compact.as_str(),
        "显示隐藏的图标" | "显示隐藏图标" | "顯示隱藏的圖示" | "showhiddenicons"
    )
}

unsafe fn shell_window(class: &str) -> HWND {
    let h = handle(class);
    let mut shell = 0;
    let mut pid = 0;
    if !h.is_null()
        && GetWindowThreadProcessId(GetShellWindow(), &mut shell) != 0
        && GetWindowThreadProcessId(h, &mut pid) != 0
        && pid == shell
    {
        h
    } else {
        null_mut()
    }
}

const HOST: &str = "TopLevelWindowForOverflowXamlIsland";

pub(super) unsafe fn taskbar_bridge() -> HWND {
    let bar = shell_window("Shell_TrayWnd");
    if bar.is_null() {
        return null_mut();
    }
    FindWindowExW(
        bar,
        null_mut(),
        wide("Windows.UI.Composition.DesktopWindowContentBridge").as_ptr(),
        null(),
    )
}

unsafe fn request_overflow(
    owner: HWND,
) -> windows::core::Result<Option<IUIAutomationInvokePattern>> {
    if GetForegroundWindow() != owner || IsWindowVisible(shell_window(HOST)) != 0 {
        return Ok(None);
    }
    let child = taskbar_bridge();
    if child.is_null() {
        return Ok(None);
    }
    let service: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL)?;
    let root = service.ElementFromHandle(windows::Win32::Foundation::HWND(child))?;
    let nodes = root.FindAll(TreeScope_Descendants, &service.CreateTrueCondition()?)?;
    for i in 0..nodes.Length()? {
        let Ok(button) = nodes.GetElement(i) else {
            continue;
        };
        if button.CurrentAutomationId().unwrap_or_default() != "SystemTrayIcon"
            || button.CurrentClassName().unwrap_or_default() != "SystemTray.NormalButton"
            || !chevron_name(&button.CurrentName().unwrap_or_default().to_string())
        {
            continue;
        }
        let invoke: IUIAutomationInvokePattern = button.GetCurrentPatternAs(UIA_InvokePatternId)?;
        if GetForegroundWindow() != owner || IsWindowVisible(shell_window(HOST)) != 0 {
            return Ok(None);
        }
        invoke.Invoke()?;
        return Ok(Some(invoke));
    }
    Ok(None)
}

impl Desk {
    pub(super) fn stop_tray_load(&mut self) {
        if self.tray_load.pending() && !self.pop.is_null() {
            unsafe {
                KillTimer(self.pop, TIMER);
            }
        }
        self.tray_load = Load::default();
    }
    pub(super) fn reload_tray(&mut self) {
        self.stop_tray_load();
        self.index = 0;
        self.tray_menu = false;
        self.pressed = Blank;
        self.motion.popup = Blank;
        self.apps.clear();
        self.retry_tray();
    }
    pub(super) fn tray_initializing(&self) -> bool {
        if self.page != Tray || !self.tray_load.click || self.tray_load.task.is_none() {
            return false;
        }
        unsafe {
            let fg = GetForegroundWindow();
            !fg.is_null() && (fg == shell_window(HOST) || fg == shell_window("Shell_TrayWnd"))
        }
    }
    pub(super) fn tray_action(&mut self, i: usize, right: bool) {
        self.stop_tray_load();
        let snapshot = self.apps.clone();
        let owner = self.pop as usize;
        self.tray_load.click = true;
        self.submit_tray(move |stop| {
            Reply::Action(right, invoke(owner as HWND, &snapshot, i, right, &stop))
        });
    }
    fn submit_tray(
        &mut self,
        work: impl FnOnce(std::sync::Arc<std::sync::atomic::AtomicBool>) -> Reply + Send + 'static,
    ) {
        match Request::start(
            self.pop,
            TRAY_DONE,
            "tray",
            Some(std::time::Duration::from_secs(6)),
            move |stop| {
                use windows::Win32::System::Com::{
                    COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
                };
                unsafe {
                    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                        return Reply::Failed;
                    }
                    let result = work(stop);
                    CoUninitialize();
                    result
                }
            },
        ) {
            Ok(job) => self.tray_load.task = Some(job),
            Err(_) => self.finish_tray(Reply::Failed),
        }
    }
    pub(super) fn tray_reply(&mut self) {
        if let Some(reply) = Request::poll(&mut self.tray_load.task)
            && self.page == Tray
        {
            self.finish_tray(reply.unwrap_or(Reply::Failed));
        }
        if self.page != Tray
            || self.isolated
            || self.tray_load.pending()
            || self.apps.is_empty()
            || self.pop.is_null()
            || self.pressed != Blank
            || unsafe { GetCapture() == self.pop }
        {
            return;
        }
        if let Some(Ok(gone)) = Request::poll(&mut self.tray_load.watch) {
            self.prune_tray(&gone);
        }
        if self.tray_load.watch.is_none() && !self.apps.is_empty() {
            // Watch only the identities on this panel. A new click, reload or
            // panel close drops the request, including any late reply.
            let ids: Vec<_> = self.apps.iter().map(|a| a.id).collect();
            let menu = self.tray_menu;
            self.tray_load.watch =
                Request::start(self.pop, TRAY_DONE, "tray-watch", None, move |stop| {
                    use std::sync::atomic::Ordering;
                    use std::time::Duration;
                    let mut gone = Vec::new();
                    for pass in 0.. {
                        let delay = if menu && pass < 40 { 160 } else { 650 };
                        std::thread::sleep(Duration::from_millis(delay));
                        for &id in &ids {
                            if stop.load(Ordering::Acquire) {
                                return Vec::new();
                            }
                            if !id.live() {
                                gone.push(id);
                            }
                        }
                        if !gone.is_empty() {
                            // Explorer can briefly lose a registration during a layout change.
                            std::thread::sleep(Duration::from_millis(70));
                            gone.retain(|id| !stop.load(Ordering::Acquire) && !id.live());
                            if !gone.is_empty() {
                                break;
                            }
                        }
                    }
                    gone
                })
                .ok();
        }
    }
    fn prune_tray(&mut self, gone: &[tray_source::Id]) {
        let count = self.apps.len();
        self.apps.retain(|a| !gone.contains(&a.id));
        if self.apps.len() != count {
            self.index = self
                .index
                .min(self.apps.len().saturating_sub(1) / self.cap.max(1));
            self.motion.popup = Blank;
            self.redraw();
        }
    }
    fn finish_tray(&mut self, reply: Reply) {
        match reply {
            Reply::Items(items) => {
                if items.is_empty() && self.schedule_retry() {
                    return;
                }
                self.stop_tray_load();
                self.apps = items;
                self.redraw();
            }
            Reply::Action(right, true) => {
                self.stop_tray_load();
                if !right {
                    self.show(Closed)
                }
            }
            Reply::Action(_, false) | Reply::Failed => {
                self.stop_tray_load();
                self.tray_menu = false;
                self.redraw();
                if unsafe { GetForegroundWindow() == self.pop } {
                    message(self.pop, "后台图标未响应或已变更，请重新打开面板后重试。");
                }
            }
        }
    }
    pub(super) fn retry_tray(&mut self) {
        if self.page != Tray || self.tray_load.task.is_some() {
            return;
        }
        if self.isolated || self.pop.is_null() {
            self.apps = tray_source::items();
            return;
        }
        unsafe {
            KillTimer(self.pop, TIMER);
        }
        #[cfg(test)]
        if self.tray_load.simulated_misses > 0 {
            self.tray_load.simulated_misses -= 1;
            self.schedule_retry();
            return;
        }
        self.submit_tray(|_| Reply::Items(tray_source::items()));
    }

    fn schedule_retry(&mut self) -> bool {
        self.tray_load
            .delay()
            .is_some_and(|delay| unsafe { SetTimer(self.pop, TIMER, delay, None) != 0 })
    }
}

enum Reply {
    Items(Vec<TrayItem>),
    Action(bool, bool),
    Failed,
}

// 资源管理器可能尚未创建折叠托盘。仅在用户主动打开时初始化，且只收回本次展开的面板。
pub(super) fn initialize_overflow(owner: HWND, cancelled: impl Fn() -> bool) {
    if owner.is_null() || cancelled() {
        return;
    }
    unsafe {
        if let Ok(Some(button)) = request_overflow(owner) {
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(12));
                let host = shell_window(HOST);
                if !host.is_null() && host == GetForegroundWindow() && IsWindowVisible(host) != 0 {
                    let _ = button.Invoke();
                    break;
                }
            }
            let fg = GetForegroundWindow();
            if !cancelled()
                && !fg.is_null()
                && (fg == shell_window(HOST) || fg == shell_window("Shell_TrayWnd"))
                && IsWindowVisible(owner) != 0
            {
                SetForegroundWindow(owner);
            }
        }
    }
}

// Keep the UI Automation interfaces in the apartment that obtained them.
fn invoke(
    owner: HWND,
    items: &[TrayItem],
    index: usize,
    right: bool,
    stop: &std::sync::atomic::AtomicBool,
) -> bool {
    let cancelled = || stop.load(std::sync::atomic::Ordering::Acquire);
    let mut requested = false;
    for delay in std::iter::once(0).chain(DELAYS) {
        if delay != 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay.into()));
        }
        if cancelled()
            || unsafe { GetForegroundWindow() != owner }
            || !items.get(index).is_some_and(TrayItem::live)
        {
            return false;
        }
        let Ok(buttons) = system::tray_buttons() else {
            return false;
        };
        if !buttons.is_empty() {
            let Some(i) =
                tray_source::target(items, index, buttons.iter().map(|b| b.name.as_str()))
            else {
                // 托盘有时分批加载。只重试查找，不重复投递已经发出的点击。
                continue;
            };
            return !cancelled()
                && unsafe { GetForegroundWindow() == owner }
                && items[index].live()
                && buttons[i].invoke(right).is_ok();
        }
        if !requested && !cancelled() {
            requested = true;
            initialize_overflow(owner, cancelled);
        }
    }
    false
}

#[cfg(test)]
pub(super) fn check_exit(d: &mut Desk) {
    use std::time::{Duration, Instant};
    let item = |h| TrayItem {
        id: tray_source::Id::Window(h, 1),
        name: "Test".into(),
        icon: vec![],
    };
    d.page = Tray;
    d.apps = (0..26).map(item).collect();
    d.cap = 25;
    d.index = 1;
    d.prune_tray(&[item(12).id]);
    assert_eq!(d.apps.len(), 25);
    assert_eq!(d.apps[12].id, item(13).id);
    assert_eq!(d.index, 0);
    let live = std::env::var_os("NF_CHECK_TRAY_EXIT").is_some();
    // Use this test's own window, never an icon belonging to a desktop app.
    let id = if live {
        let icon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        assert!(rt::notify(d.main as _, icon as _, TRAY, true));
        item(d.main as usize)
    } else {
        item(0)
    };
    d.apps = vec![id];
    d.tray_menu = true;
    d.isolated = false;
    d.tray_reply();
    if live {
        let registered = d.apps[0].live();
        assert!(rt::notify(d.main as _, 0, TRAY, false));
        assert!(registered);
    }
    assert!(d.tray_load.watch.is_some());
    let start = Instant::now();
    let limit = start + Duration::from_secs(3);
    while !d.apps.is_empty() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(15));
        d.tray_reply();
    }
    assert!(d.apps.is_empty());
    if live {
        println!("Tray removal observed after {:?}", start.elapsed());
    }
    assert_eq!(d.page, Tray);
    assert!(d.tray_load.watch.is_none());
    d.apps = vec![item(0)];
    d.tray_reply();
    d.isolated = true;
    d.select(Closed);
    assert!(d.tray_load.watch.is_none());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_overflow_button_matches() {
        for name in ["显示隐藏的图标", "顯示隱藏的圖示", "Show hidden icons"] {
            assert!(chevron_name(name));
        }
        for name in ["", "显示桌面", "微信", "Show hidden icons - Settings"] {
            assert!(!chevron_name(name));
        }
    }
    #[test]
    fn retry_budget_is_bounded() {
        let mut state = Load::default();
        assert!(!state.pending());
        assert_eq!(std::iter::from_fn(|| state.delay()).sum::<u32>(), 1345);
        assert!(state.delay().is_none());
    }
}
