#![cfg_attr(not(test), windows_subsystem = "windows")]
#![allow(unsafe_op_in_unsafe_fn)]
use nofish_runtime::standalone as rt;
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::GdiPlus::{GdiplusShutdown, GdiplusStartup, GdiplusStartupInput},
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetLocalTime},
    UI::{
        HiDpi::*,
        Input::KeyboardAndMouse::*,
        Shell::{
            DragAcceptFiles, DragFinish, DragQueryFileW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
            SHGetFileInfoW, ShellExecuteW,
        },
        WindowsAndMessaging::*,
    },
};
type R = rt::Rect;
fn r(x: i32, y: i32, w: i32, h: i32) -> R {
    R { x, y, w, h }
}
fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
mod data;
#[cfg(feature = "single-exe")]
mod distribution;
use data::*;
mod canvas;
mod tray_source;
use tray_source::TrayItem;
mod tray_recovery;
mod typography;
mod window_motion;
use canvas::*;
mod system;
mod taskbar;
use system::*;
mod admin;
mod background;
mod console_hide;
mod controls;
mod diagnostics;
mod display;
mod events;
mod explorer;
mod feed;
mod file_index;
mod game;
mod index_service;
mod launcher_search;
use background::Request;
mod files;
mod https;
mod input;
mod island;
mod launch;
mod motion;
mod outside;
#[cfg(feature = "dev-preview")]
mod preview;
mod quick;
mod registry;
mod running;
mod scroll;
mod settings;
mod sound;
mod sprite;
#[cfg(test)]
mod tests;
mod update;
mod view;
mod volume;
mod wallpaper;
mod weather;
mod wechat;
mod wireless;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Closed,
    Launcher,
    Folder(usize),
    Center,
    Calendar,
    Tray,
    Settings,
    FontList,
    Quick,
}
use Page::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Action {
    #[default]
    Blank,
    Go(Page),
    Pin(usize),
    Running(usize),
    MoreRunning(usize),
    Item(usize),
    TrayApp(usize),
    RetryTray,
    ShowUpdates,
    Prev,
    Next,
    Power,
    Event,
    Terminal,
    Network,
    Blue,
    Volume,
    Mute,
    Perf,
    Add,
    PickApp(quick::Op),
    Back,
    Search,
    FullSearch,
    Clear,
    GameMode,
    Control(controls::Op),
    Pref(settings::Op),
    ChooseFont(usize),
    Resize(i32),
    Quit,
}
use Action::*;
type Hits = Vec<(R, Action)>;
struct Desk {
    data: Data,
    images: Images,
    motion: motion::Motion,
    clock: motion::FrameClock,
    scale: f64,
    work: R,
    bar: R,
    panel: R,
    popup_display: Option<display::Display>,
    invalidate_screen: bool,
    main: HWND,
    side: HWND,
    pop: HWND,
    island: HWND,
    island_time: (u16, u16),
    date: (u16, u16, u16),
    isle: island::State,
    console: console_hide::ConsoleState,
    game: Option<game::Pending>,
    reusable: bool,
    bar_frame: Option<Frame>,
    panel_frame: Option<Frame>,
    tray_menu: bool,
    tray_shell_focus: HWND,
    tray_load: tray_recovery::Load,
    window_fade: Option<window_motion::Transition>,
    bar_scale: f64,
    controls: controls::Controls,
    picker: quick::Picker,
    updates: update::Updater,
    options: settings::Options,
    page: Page,
    files: files::Panel,
    scroll: scroll::FolderScroll,
    index: usize,
    cap: usize,
    cursor: input::Cursor,
    outside: outside::Outside,
    search: launcher_search::SearchState,
    query: String,
    path: Vec<PathBuf>,
    items: Vec<App>,
    bar_hits: Hits,
    hits: Hits,
    pressed: Action,
    item_drag: Option<events::ItemDrag>,
    apps: Vec<TrayItem>,
    sample: rt::Sampler,
    perf: (i32, i32),
    net: i32,
    audio: volume::Monitor,
    volume: i32,
    mute: bool,
    battery: (i32, bool),
    last: u64,
    isolated: bool,
    taskbar: taskbar::Guard,
    month: i32,
}
const CARDS: &str = "NofishWindowCards";
const BAR: &str = "NofishNativeBar";
const POP: &str = "NofishNativePopup";
const SHOW: u32 = WM_APP + 100;
const HIDE: u32 = SHOW + 1;
const EXIT: u32 = SHOW + 2;
const TOGGLE: u32 = SHOW + 3;
const TRAY: u32 = SHOW + 4;
const RESIZE: u32 = SHOW + 5;
const SHOW_SETTINGS: u32 = SHOW + 6;
const FRAME: u32 = SHOW + 7;
const CONTROL_READY: u32 = SHOW + 8;
// All handlers share this window message range, including worker replies.
const ADMIN_FAILED: u32 = SHOW + 9;
const APPBAR_CALLBACK: u32 = SHOW + 10;
const APPBAR_REPOSITION: u32 = SHOW + 11;
const FILES_DONE: u32 = SHOW + 12;
const OPEN_FAILED: u32 = SHOW + 13;
const LIST_DONE: u32 = SHOW + 14;
const TRAY_DONE: u32 = SHOW + 15;
const SEARCH_DONE: u32 = SHOW + 16;
const SEARCH_INSTALLED: u32 = SHOW + 17;
const AUDIO_CHANGED: u32 = SHOW + 18;
const STATUS_TIMER: usize = 1;
const DISMISS_TIMER: usize = 11;
const SHELL_RESTART: u32 = SHOW + 19;
const CAPTURE_LOST: u32 = SHOW + 20;
const MENU_CLOSED: u32 = SHOW + 21;
const QUICK_DONE: u32 = SHOW + 22;
const TRAY_CHECKED: u32 = SHOW + 23;
fn handle(class: &str) -> HWND {
    unsafe { FindWindowW(wide(class).as_ptr(), null()) }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    if m >= 0xc000 && m == explorer::broadcast() {
        // Explorer also uses synchronous broadcasts, bypassing GetMessage.
        PostMessageW(h, SHELL_RESTART, 0, 0);
        return 0;
    }
    if m == APPBAR_CALLBACK {
        if w == windows_sys::Win32::UI::Shell::ABN_POSCHANGED as usize {
            PostMessageW(h, APPBAR_REPOSITION, 0, 0);
        }
        return 0;
    }
    // 系统菜单的嵌套消息循环可能已取走鼠标离开通知。退出后由主循环核对悬停位置。
    if m == WM_EXITMENULOOP && w != 0 {
        PostMessageW(h, MENU_CLOSED, 0, 0);
    }
    // 捕获丢失是同步通知，转交主循环清理拖动预览。
    if m == WM_CAPTURECHANGED && h == handle(POP) {
        PostMessageW(h, CAPTURE_LOST, 0, 0);
    }
    if m == WM_ACTIVATE && h == handle(POP) {
        if w & 0xffff == 0 {
            SetTimer(h, DISMISS_TIMER, 100, None);
        } else {
            KillTimer(h, DISMISS_TIMER);
        }
    }
    if m == WM_CLOSE {
        PostMessageW(h, if h == handle(BAR) { EXIT } else { HIDE }, 0, 0);
        return 0;
    }
    if matches!(m, WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE) {
        let new_wallpaper =
            m == WM_DISPLAYCHANGE || (m == WM_SETTINGCHANGE && w == SPI_SETDESKWALLPAPER as usize);
        // Route through our own queue, even if another process has a
        // window with the same class (e.g. an isolated test).
        PostMessageW(h, RESIZE, new_wallpaper as usize, 0);
        return 0;
    }
    DefWindowProcW(h, m, w, l)
}

// Console 使用弹出窗口，启动时的显示指令可能留到首次跨进程还原。
// 在本进程的普通顶层窗口上处理它。窗口始终隐藏，不参与任务栏或焦点切换。
unsafe fn consume_startup_show() {
    use windows_sys::Win32::System::Threading::{
        GetStartupInfoW, STARTF_USESHOWWINDOW, STARTUPINFOW,
    };

    let mut startup = STARTUPINFOW::default();
    GetStartupInfoW(&mut startup);
    if startup.dwFlags & STARTF_USESHOWWINDOW == 0 || startup.wShowWindow == SW_SHOWNORMAL as u16 {
        return;
    }

    let h = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        windows_sys::core::w!("STATIC"),
        null(),
        WS_OVERLAPPED,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    if h.is_null() {
        diagnostics::event("startup-show-window-error", GetLastError() as u64);
        return;
    }
    ShowWindow(h, SW_HIDE);
    DestroyWindow(h);
    #[cfg(feature = "window-probe")]
    diagnostics::event("startup-show-consumed", u64::from(startup.wShowWindow));
}

unsafe fn window(class: &str) -> std::io::Result<HWND> {
    let name = wide(class);
    let instance = GetModuleHandleW(null());
    let wc = WNDCLASSW {
        hInstance: instance,
        lpszClassName: name.as_ptr(),
        lpfnWndProc: Some(if class == game::CLASS {
            game::tray_proc
        } else {
            proc
        }),
        hIcon: LoadIconW(instance, std::ptr::without_provenance(1)),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let h = CreateWindowExW(
        WS_EX_LAYERED
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | if class == BAR || class == island::CLASS || class == CARDS {
                WS_EX_NOACTIVATE
            } else {
                0
            },
        name.as_ptr(),
        wide("Nofish").as_ptr(),
        WS_POPUP,
        0,
        0,
        1,
        1,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if h.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    if class == BAR || class == POP {
        DragAcceptFiles(h, 1);
    }
    Ok(h)
}
impl Desk {
    fn new(data: Data, isolated: bool) -> Self {
        let mut d = Self {
            data,
            images: Images::default(),
            motion: motion::Motion::default(),
            clock: motion::FrameClock::new(),
            scale: 1.,
            work: R::default(),
            bar: R::default(),
            panel: R::default(),
            popup_display: None,
            invalidate_screen: false,
            main: null_mut(),
            side: null_mut(),
            pop: null_mut(),
            island: null_mut(),
            island_time: (0, 0),
            date: (0, 0, 0),
            isle: Default::default(),
            console: Default::default(),
            game: None,
            reusable: false,
            bar_frame: None,
            panel_frame: None,
            tray_menu: false,
            tray_shell_focus: null_mut(),
            tray_load: Default::default(),
            window_fade: None,
            bar_scale: 1.,
            controls: controls::Controls::default(),
            picker: quick::Picker::default(),
            updates: update::Updater::default(),
            options: settings::Options::default(),
            page: Closed,
            outside: Default::default(),
            search: Default::default(),
            files: Default::default(),
            scroll: Default::default(),
            index: 0,
            cap: 1,
            cursor: Default::default(),
            query: String::new(),
            path: vec![],
            items: vec![],
            bar_hits: vec![],
            hits: vec![],
            pressed: Blank,
            item_drag: None,
            apps: vec![],
            sample: rt::Sampler::default(),
            perf: (0, 0),
            net: 0,
            audio: Default::default(),
            volume: -1,
            mute: false,
            battery: (-1, false),
            last: 0,
            isolated,
            taskbar: taskbar::Guard::default(),
            month: 0,
        };
        d.screen();
        d.sample.load();
        d.status();
        d
    }
    fn screen(&mut self) {
        self.clock.refresh();
        if let Some(display) = display::at(0, 0) {
            self.work = display.work;
            self.scale = display.scale;
            return;
        }
        unsafe {
            let mut rect = RECT::default();
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut rect as *mut RECT).cast(), 0) == 0 {
                rect.right = GetSystemMetrics(SM_CXSCREEN);
                rect.bottom = GetSystemMetrics(SM_CYSCREEN);
            }
            self.work = r(
                rect.left,
                rect.top,
                (rect.right - rect.left).max(1),
                (rect.bottom - rect.top).max(1),
            );
            self.scale = (GetDpiForSystem() as f64 / 96.).max(1.);
        }
    }
    fn status(&mut self) {
        if self.data.shows_performance() {
            self.perf = self.sample.load();
        }
        if self.last.is_multiple_of(5) {
            self.net = rt::network();
            self.battery = rt::battery();
        }
        if !self.main.is_null() {
            self.sample_volume(Some(self.last));
        }
        let now = view::clock();
        self.island_time = (now.wHour, now.wMinute);
        self.date = (now.wYear, now.wMonth, now.wDay);
        self.last += 1;
    }
    unsafe fn run(&mut self, open_settings: bool) -> std::io::Result<()> {
        consume_startup_show();
        self.main = window(BAR)?;
        let watcher = (!self.isolated).then(|| diagnostics::Watch::start(self.main));
        self.side = window(CARDS)?;
        self.pop = window(POP)?;
        self.island = window(island::CLASS)?;
        self.sample_volume(None);
        self.refresh_tasks();
        self.redraw_bar();
        ShowWindow(self.main, SW_SHOWNOACTIVATE);
        self.redraw_island();
        // Request the matching small ICO frame at the current display scale.
        let tray_icon = LoadImageW(
            GetModuleHandleW(null()),
            std::ptr::without_provenance(1),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        let icon = if tray_icon.is_null() {
            LoadIconW(GetModuleHandleW(null()), std::ptr::without_provenance(1))
        } else {
            tray_icon
        };
        self.bind_key();
        if open_settings {
            PostMessageW(self.main, SHOW_SETTINGS, 0, 0);
        }
        self.install_auto_hide();
        let window_events = (!self.isolated).then(|| console_hide::WindowEvents::start(self.main));
        self.sync_taskbar();
        SetTimer(self.main, STATUS_TIMER, 1000, None);
        let mut msg = MSG::default();
        let mut shell = self.watch_shell();
        let mut explorer = explorer::Explorer::new();
        explorer.sync(self, icon, false);
        if !self.isolated {
            game::desktop_ready();
        }
        self.updates.load(&self.data.root);
        self.island_tick();
        while self.next_message(&mut msg) {
            // All four windows receive display broadcasts. Merge the burst.
            if msg.message == RESIZE
                && [self.main, self.pop, self.side, self.island].contains(&msg.hwnd)
            {
                msg.hwnd = self.main;
            }
            if shell != 0 && msg.hwnd == self.island && msg.message == shell {
                if msg.wParam == HSHELL_WINDOWCREATED as usize {
                    self.queue_opening(msg.lParam as HWND);
                } else {
                    self.shell_alert(&msg);
                }
                continue;
            }
            if msg.hwnd == self.island && self.island_event(&msg) {
                continue;
            }
            if msg.hwnd == self.side && self.card_event(&msg) {
                continue;
            }
            if msg.hwnd == self.main || msg.hwnd == self.pop {
                if msg.hwnd == self.main && self.game.is_some() && self.game_handoff(&msg) {
                    break;
                }
                if msg.message == EXIT {
                    if self.files.defer_exit() {
                        continue;
                    }
                    break;
                }
                if msg.hwnd == self.main
                    && (msg.message == SHELL_RESTART
                        || (msg.message == WM_TIMER && msg.wParam == STATUS_TIMER))
                {
                    #[cfg(feature = "window-probe")]
                    diagnostics::probe::typora::poll();
                    if msg.message == WM_TIMER && self.update_tick() {
                        break;
                    }
                    if msg.message == SHELL_RESTART {
                        self.console.tasks.shell_restarted();
                    }
                    explorer.sync(self, icon, msg.message == SHELL_RESTART);
                    if shell == 0 && self.shell_listening() {
                        shell = RegisterWindowMessageW(wide("SHELLHOOK").as_ptr());
                    }
                    if msg.message == SHELL_RESTART {
                        continue;
                    }
                }
                if self.event(&msg) {
                    continue;
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Remove our icon while the owning HWND is still live, before waiting
        // for the taskbar guard and the other desktop resources to shut down.
        let retry_icon = !self.isolated && !rt::notify(self.main as _, icon as _, TRAY, false);
        self.window_fade = None;
        self.stop_tray_load();
        drop(watcher);
        drop(window_events);
        self.audio = Default::default();
        self.outside.listen(self.pop, false);
        self.release_strip();
        self.close_cards();
        DestroyWindow(self.side);
        self.taskbar = taskbar::Guard::default();
        hook(false);
        if retry_icon {
            rt::notify(self.main as _, icon as _, TRAY, false);
        }
        if !tray_icon.is_null() {
            DestroyIcon(tray_icon);
        }
        if shell != 0 {
            DeregisterShellHookWindow(self.island);
        }
        DestroyWindow(self.island);
        DestroyWindow(self.pop);
        DestroyWindow(self.main);
        Ok(())
    }
}
fn start() -> std::io::Result<()> {
    let args = std::env::args_os().collect::<Vec<_>>();
    let option = |k: &str| {
        args.iter()
            .position(|s| s == k)
            .and_then(|n| args.get(n + 1))
            .map(PathBuf::from)
    };
    let flag = |k: &str| args.iter().any(|s| s == k);
    let data_dir = || -> std::io::Result<PathBuf> {
        #[cfg(feature = "single-exe")]
        {
            distribution::prepare(option("--data"))
        }
        #[cfg(not(feature = "single-exe"))]
        {
            Ok(option("--data").unwrap_or(std::env::current_exe()?.with_file_name("Data")))
        }
    };
    #[cfg(feature = "dev-preview")]
    if let Some(dir) = option("--preview") {
        return Desk::new(Data::load(data_dir()?)?, true).preview(dir);
    }
    let isolated = cfg!(feature = "dev-preview") && flag("--isolated");
    if let Some(pid) = option("--after-update") {
        update::wait_for_exit(pid.to_string_lossy().parse().unwrap_or_default())?;
    }
    let existing = handle(BAR);
    if !existing.is_null() && flag("--autostart") {
        return Ok(());
    }
    let cmd = if flag("--show-settings") {
        SHOW_SETTINGS
    } else if flag("--exit") {
        EXIT
    } else if flag("--hide-launcher") {
        HIDE
    } else {
        SHOW
    };
    if !existing.is_null() {
        unsafe {
            PostMessageW(existing, cmd, 0, 0);
        }
        return Ok(());
    }
    if matches!(cmd, EXIT | HIDE) {
        if cmd == EXIT && !isolated {
            game::exit_tray();
        }
        return Ok(());
    }
    // A direct launch must work even if the tray thread is unavailable.
    // Serialize simultaneous tray, shortcut and EXE launches until BAR exists.
    let _starting = if !isolated {
        let Some(guard) = game::start_guard()? else {
            return Ok(());
        };
        if !handle(BAR).is_null() {
            return Ok(());
        }
        Some(guard)
    } else {
        None
    };
    let data = data_dir()?;
    if !isolated {
        diagnostics::init(&data);
        #[cfg(feature = "window-probe")]
        {
            diagnostics::event("window-probe-start", 2);
            diagnostics::probe::note(null_mut(), 0, "probe-start", format_args!("version=2"));
        }
    }
    let mut d = Desk::new(Data::load(data)?, isolated);
    unsafe { d.run(flag("--show-settings")) }
}
// COM must be released on its initializing thread, after the last UI resource.
struct UiRuntime {
    token: usize,
    com: bool,
    _thread: std::marker::PhantomData<*mut ()>,
}
impl UiRuntime {
    fn start() -> Option<Self> {
        unsafe {
            let mut token = 0;
            if GdiplusStartup(
                &mut token,
                &GdiplusStartupInput {
                    GdiplusVersion: 1,
                    ..Default::default()
                },
                null_mut(),
            ) != 0
            {
                return None;
            }
            let com = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
            Some(Self {
                token,
                com: com.is_ok(),
                _thread: std::marker::PhantomData,
            })
        }
    }
}
impl Drop for UiRuntime {
    fn drop(&mut self) {
        unsafe {
            typography::shutdown();
            if self.com {
                windows::Win32::System::Com::CoUninitialize();
            }
            GdiplusShutdown(self.token);
        }
    }
}

fn main() {
    if game::run_if_helper() || index_service::command() || taskbar::run_if_helper() {
        return;
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let Some(runtime) = UiRuntime::start() else {
        std::process::exit(2);
    };
    let result = start();
    drop(runtime);
    if let Err(e) = result {
        diagnostics::event("startup-error", e.raw_os_error().unwrap_or(0) as u64);
        std::process::exit(1);
    }
}
