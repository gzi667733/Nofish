//! 使用现有状态计时器调度更新，不增加常驻线程。
use super::*;
use serde_json::{Value, json};
use std::{
    fs, io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
mod install;
mod release;
use release::Release;
const DAY: u64 = 86400;
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const PREFS: &str = "updates.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Check,
    Auto,
    Later,
    Ignore,
    Install,
    Cancel,
    Notes,
}
enum Reply {
    Checked(Option<Release>),
    Ready(install::Stage),
}
type Job = Request<Result<Reply, &'static str>>;
#[derive(Default)]
pub struct Updater {
    prefs: Value,
    due: u64,
    job: Option<Job>,
    automatic: bool,
    pub downloading: bool,
    progress: Arc<AtomicU64>,
    offer: Option<Release>,
    note: String,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Updater {
    pub fn load(&mut self, root: &Path) {
        self.prefs = fs::read(root.join(PREFS))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .filter(|v| v.is_object())
            .unwrap_or(json!({}));
        let t = now();
        self.due = self.prefs["next"]
            .as_u64()
            .filter(|n| *n <= t + DAY)
            .unwrap_or(0)
            .max(t + 20);
    }
    fn save(&mut self, root: &Path, v: Value) {
        if atomic_write(root, PREFS, |f| Ok(serde_json::to_writer(f, &v)?)).is_err() {
            self.note = "更新偏好保存失败，请检查数据目录权限".into();
        } else {
            self.prefs = v
        }
    }
    pub fn auto(&self) -> bool {
        self.prefs["auto"] != false
    }
    pub fn checking(&self) -> bool {
        self.job.is_some() && !self.downloading
    }
    pub fn version(&self) -> Option<&str> {
        self.offer.as_ref().map(|r| r.version.as_str())
    }
    pub fn status(&self) -> String {
        if self.checking() {
            return "正在检查 GitHub 正式版…".into();
        }
        if self.downloading
            && let Some(r) = &self.offer
        {
            let n = self.progress.load(Ordering::Relaxed);
            return if n >= r.size {
                "正在校验安装文件…".into()
            } else {
                format!("正在下载  {}%   ·   完成后自动重启", n * 100 / r.size)
            };
        }
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if let Some(r) = &self.offer {
            return format!(
                "发现新版本 {}   ·   {:.1} MB",
                r.version,
                r.size as f64 / 1048576.
            );
        }
        if let Some(tag) = self.prefs["ignore"].as_str()
            && release::version(tag) > release::version(CURRENT)
        {
            return format!("已忽略 {tag}，手动检查可重新查看");
        }
        "仅提醒正式版，确认后才下载".into()
    }
    fn check(&mut self, automatic: bool) {
        if self.job.is_some() {
            return;
        }
        self.automatic = automatic;
        self.note.clear();
        self.offer = None;
        self.due = now() + 3600;
        self.job = Request::start(
            null_mut(),
            0,
            "Nofish 更新检查",
            Some(Duration::from_secs(35)),
            |stop| release::latest(&stop, CURRENT).map(Reply::Checked),
        )
        .ok();
        if self.job.is_none() {
            self.note = "无法启动检查，请重试".into()
        }
    }
    fn checked(&mut self, root: &Path, found: Option<Release>) -> bool {
        let mut prefs = self.prefs.clone();
        self.due = now() + DAY;
        prefs["next"] = json!(self.due);
        self.offer = found.filter(|r| !self.automatic || prefs["ignore"] != r.version);
        if self.offer.is_none() && !self.automatic {
            self.note = "已是最新版本".into()
        }
        self.save(root, prefs);
        self.automatic && self.offer.is_some()
    }
    fn defer(&mut self, root: &Path, ignore: bool) {
        let Some(r) = self.offer.take() else { return };
        let mut prefs = self.prefs.clone();
        self.due = now() + DAY;
        prefs["next"] = json!(self.due);
        if ignore {
            prefs["ignore"] = json!(r.version);
            self.note = format!("已忽略 {}，手动检查可重新查看", r.version);
        } else {
            prefs["ignore"] = Value::Null;
            self.note = if self.auto() {
                "已推迟一天，仍可手动检查"
            } else {
                "已暂缓更新，可随时手动检查"
            }
            .into();
        }
        self.save(root, prefs);
    }
}

impl Desk {
    pub fn update_action(&mut self, action: Action) {
        let u = &mut self.updates;
        let badge = u.offer.is_some();
        let root = &self.data.root;
        match action {
            Action::Auto => {
                let mut prefs = u.prefs.clone();
                prefs["auto"] = json!(!u.auto());
                u.note.clear();
                u.save(root, prefs);
                if !u.auto() && u.automatic && u.checking() {
                    u.job = None
                }
            }
            Action::Cancel if u.downloading => {
                u.job = None;
                u.downloading = false;
                u.note = "下载已取消，当前版本保持不变".into();
            }
            _ if u.job.is_some() => return,
            Action::Check => u.check(false),
            Action::Later | Action::Ignore => u.defer(root, action == Action::Ignore),
            Action::Notes => {
                if let Some(tag) = u.version() {
                    let url = format!("https://github.com/gzi667733/Nofish/releases/tag/v{tag}");
                    std::thread::spawn(move || unsafe {
                        ShellExecuteW(
                            null_mut(),
                            wide("open").as_ptr(),
                            wide(url).as_ptr(),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        );
                    });
                }
            }
            Action::Install if cfg!(feature = "single-exe") && !self.isolated => {
                let Some(r) = u.offer.clone() else { return };
                if self.files.busy() || self.game.is_some() {
                    u.note = "请等待文件操作或模式切换完成后再更新".into();
                } else {
                    u.progress = Arc::default();
                    let progress = u.progress.clone();
                    u.job = Request::start(
                        null_mut(),
                        0,
                        "Nofish 下载",
                        Some(Duration::from_secs(600)),
                        move |stop| install::prepare(&r, &stop, &progress).map(Reply::Ready),
                    )
                    .ok();
                    u.downloading = u.job.is_some();
                    if !u.downloading {
                        u.note = "无法开始下载，请重试".into()
                    }
                }
            }
            _ => return,
        }
        if badge != u.offer.is_some() {
            self.redraw_bar()
        }
        self.redraw();
    }
    pub fn update_tick(&mut self) -> bool {
        if self.game.is_some() || (self.isolated && self.updates.job.is_none()) {
            return false;
        }
        let u = &mut self.updates;
        let badge = u.offer.is_some();
        if u.job.is_none() {
            if cfg!(feature = "single-exe") && u.auto() && now() >= u.due {
                u.check(true);
            } else {
                return false;
            }
        } else if let Some(result) = Request::poll(&mut u.job) {
            u.downloading = false;
            match result.and_then(|v| v.map_err(str::to_owned)) {
                Ok(Reply::Checked(found)) => {
                    if u.checked(&self.data.root, found)
                        && let Some(tag) = u.version()
                    {
                        notify(self.main, tag);
                    }
                }
                Ok(Reply::Ready(stage)) => {
                    if self.files.busy() {
                        u.note = "文件操作尚未结束，请完成后重新更新".into();
                    } else {
                        match stage.restart(&self.data.root) {
                            Ok(()) => return true,
                            Err(e) => u.note = e.into(),
                        }
                    }
                }
                Err(e) => u.note = e,
            }
        } else if !u.downloading {
            return false;
        }
        if badge != u.offer.is_some() {
            self.redraw_bar()
        }
        if self.page == Settings || self.page == Tray {
            self.redraw()
        }
        false
    }
}
fn notify(hwnd: HWND, version: &str) {
    use windows_sys::Win32::UI::Shell::*;
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    for (dst, c) in data
        .szInfoTitle
        .iter_mut()
        .zip(format!("Nofish {version} 可更新").encode_utf16())
    {
        *dst = c
    }
    for (dst, c) in data
        .szInfo
        .iter_mut()
        .zip("点击查看更新，可选择立即更新、稍后提醒或忽略此版本。".encode_utf16())
    {
        *dst = c
    }
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}
pub fn wait_for_exit(pid: u32) -> io::Result<()> {
    use windows_sys::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            let e = io::Error::last_os_error();
            return if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
                Ok(())
            } else {
                Err(e)
            };
        }
        let result = WaitForSingleObject(h, 30000);
        CloseHandle(h);
        if result != WAIT_OBJECT_0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "single-exe")]
    #[test]
    #[ignore = "需要 Windows 桌面，显示带模拟版本的更新页并检查点击区域"]
    fn update_panel_on_desktop() {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _graphics = UiRuntime::start().unwrap();
            let dir = std::env::temp_dir().join(format!(
                "Nofish-update-ui-{}-{}",
                std::process::id(),
                now()
            ));
            fs::create_dir(&dir).unwrap();
            let mut d = Desk::new(Data::load(dir.clone()).unwrap(), true);
            d.pop = window("NofishTestUpdates").unwrap();
            SetWindowLongW(d.pop, GWL_EXSTYLE, (WS_EX_LAYERED | WS_EX_APPWINDOW) as i32);
            SetWindowTextW(d.pop, wide("Nofish 更新页测试").as_ptr());
            d.options.tab = settings::ABOUT;
            d.updates.load(&dir);
            d.updates.offer = Some(Release {
                version: "0.2.4（测试）".into(),
                size: 28833280,
                digest: String::new(),
            });
            d.show(Settings);
            println!(
                "DPI {}  font {}",
                GetDpiForWindow(d.pop),
                typography::selected(&d.data)
            );
            for action in [
                Action::Check,
                Action::Auto,
                Action::Install,
                Action::Later,
                Action::Ignore,
                Action::Notes,
            ] {
                assert!(
                    d.hits
                        .iter()
                        .any(|(_, op)| *op == crate::Action::Pref(settings::Op::Update(action)))
                );
            }
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(28) {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, d.pop, 0, 0, PM_REMOVE) != 0 {
                    if m.message == HIDE || m.message == WM_LBUTTONUP || m.message == WM_KEYDOWN {
                        break;
                    }
                    DispatchMessageW(&m);
                }
                if matches!(m.message, HIDE | WM_LBUTTONUP | WM_KEYDOWN) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            DestroyWindow(d.pop);
            drop(d);
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn ignore_only_selected_version_and_manual_override() {
        let root =
            std::env::temp_dir().join(format!("nofish-remind-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let offer = |v: &str| {
            Some(Release {
                version: v.into(),
                size: 10,
                digest: String::new(),
            })
        };
        let mut u = Updater::default();
        u.load(&root);
        u.automatic = true;
        assert!(u.checked(&root, offer("1.0.0")));
        u.defer(&root, true);
        let mut u = Updater::default();
        u.load(&root);
        assert!(u.due >= now() + DAY - 2);
        u.automatic = true;
        assert!(!u.checked(&root, offer("1.0.0")));
        assert!(u.version().is_none());
        u.automatic = false;
        assert!(!u.checked(&root, offer("1.0.0")));
        assert_eq!(u.version(), Some("1.0.0"));
        u.automatic = true;
        assert!(u.checked(&root, offer("1.0.1")));
        u.defer(&root, false);
        assert!(u.version().is_none());
        assert!(u.checked(&root, offer("1.0.1")));
        fs::remove_dir_all(root).unwrap();
    }
}
