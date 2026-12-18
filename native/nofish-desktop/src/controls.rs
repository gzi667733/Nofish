//! Device snapshot and control center lifecycle. Commands run on the WinRT worker.
use super::*;
use sound::{Output, Session};
use std::sync::mpsc::{self, Receiver, Sender};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use wireless::Network as WifiRow;
mod actions;
mod panel;
#[cfg(feature = "dev-preview")]
mod preview;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::check_idle_worker;

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
pub enum Tab {
    #[default]
    Home,
    Wifi,
    Bluetooth,
    Outputs,
    Mixer,
}
use Tab::*;
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Op {
    Open(Tab),
    Toggle(usize),
    Pick(usize),
    Refresh,
    Pair,
    SoundSettings,
    Connect,
    Cancel,
    AppMute(usize),
    AppLevel(usize),
    Location,
}
use Op::*;
#[derive(Default, PartialEq)]
struct Snapshot {
    radios: [Option<bool>; 2],
    device: String,
    networks: Vec<WifiRow>,
    devices: Vec<Output>,
    sessions: Vec<Session>,
}
impl Snapshot {
    fn read(tab: Tab) -> Result<Self, &'static str> {
        let mut snap = Self::default();
        match tab {
            Home => {
                snap.radios = wireless::radios().unwrap_or_default();
                snap.device = sound::current().unwrap_or_default();
            }
            Wifi => {
                snap.networks = wireless::scan().map_err(|e| {
                    if e.code().0 as u32 == 0x80070005 {
                        "请允许 Windows 位置访问后刷新"
                    } else {
                        "无法扫描，请检查 Wi-Fi 是否开启"
                    }
                })?
            }
            Bluetooth => {
                snap.devices =
                    wireless::bt_devices().map_err(|_| "无法获取设备，请检查蓝牙是否开启")?
            }
            Outputs => snap.devices = sound::outputs(false).map_err(|_| "无法读取音频输出")?,
            Mixer => snap.sessions = sound::sessions(None).map_err(|_| "请先连接音频输出设备")?,
        }
        Ok(snap)
    }
}

type Task = Box<dyn FnOnce() -> Result<(), &'static str> + Send>;
struct Request {
    seq: u64,
    tab: Tab,
    action: Option<Task>,
}
struct Reply {
    seq: u64,
    data: Result<Snapshot, &'static str>,
    error: Option<&'static str>,
}
struct Worker {
    send: Sender<Request>,
    receive: Receiver<Reply>,
}
impl Worker {
    fn start(hwnd: HWND) -> Option<Self> {
        let hwnd = hwnd as usize;
        let (send, requests) = mpsc::channel::<Request>();
        let (replies, receive) = mpsc::channel();
        std::thread::Builder::new()
            .name("Nofish controls".into())
            .spawn(move || {
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
                    return;
                }
                for req in requests {
                    let error = req.action.and_then(|act| act().err());
                    let data = Snapshot::read(req.tab);
                    if replies
                        .send(Reply {
                            seq: req.seq,
                            data,
                            error,
                        })
                        .is_err()
                    {
                        break;
                    }
                    unsafe {
                        PostMessageW(hwnd as HWND, CONTROL_READY, 0, 0);
                    }
                }
                unsafe {
                    RoUninitialize();
                }
            })
            .ok()?;
        Some(Self { send, receive })
    }
}
#[derive(Default)]
pub struct Controls {
    pub tab: Tab,
    worker: Option<Worker>,
    idle: Option<std::time::Instant>,
    requested: Option<std::time::Instant>,
    seq: u64,
    busy: bool,
    changing: bool,
    snap: Snapshot,
    notice: &'static str,
    edit: Option<WifiRow>,
    password: String,
}
impl Controls {
    pub fn notice_empty(&self) -> bool {
        self.notice.is_empty()
    }
    fn reset_input(&mut self) {
        self.edit = None;
        self.password = String::new();
    }
    fn request(&mut self, action: Option<Task>) {
        self.requested = Some(std::time::Instant::now());
        self.seq += 1;
        self.changing = action.is_some();
        let req = Request {
            seq: self.seq,
            tab: self.tab,
            action,
        };
        self.busy = self
            .worker
            .as_ref()
            .is_some_and(|w| w.send.send(req).is_ok());
        if !self.busy {
            self.notice = "设备服务暂时不可用";
            self.changing = false;
        }
    }
    fn len(&self) -> usize {
        match self.tab {
            Home => 0,
            Wifi => self.snap.networks.len(),
            Bluetooth | Outputs => self.snap.devices.len(),
            Mixer => self.snap.sessions.len(),
        }
    }
    fn page_size(&self) -> usize {
        if self.tab == Mixer { 4 } else { 5 }
    }
}
impl Desk {
    // A rapid close/reopen should not spin up a second WinRT apartment
    // while the first is still waiting for the system radios. Only retain
    // the read-only home view, never credentials or device-changing work.
    pub(super) fn release_idle_controls(&mut self) {
        if self
            .controls
            .idle
            .is_some_and(|t| t.elapsed().as_secs() >= 5)
        {
            self.controls = Controls::default();
        }
    }
    pub fn controls_select(&mut self, page: Page) {
        self.release_idle_controls();
        let state = &mut self.controls;
        if state.tab == Home
            && !state.changing
            && state.worker.is_some()
            && state.edit.is_none()
            && state.password.is_empty()
            && state.notice.is_empty()
            && !(state.busy && state.requested.is_some_and(|t| t.elapsed().as_secs() >= 5))
        {
            if page == Center {
                state.idle = None;
                if !state.busy
                    && state
                        .requested
                        .is_none_or(|t| t.elapsed().as_millis() >= 700)
                {
                    state.request(None);
                }
            } else {
                state.idle.get_or_insert_with(std::time::Instant::now);
            }
            return;
        }
        self.controls = Controls::default();
        if page == Center && !self.main.is_null() {
            self.controls.worker = Worker::start(self.main);
            self.controls.request(None);
        }
    }
    pub fn control_reply(&mut self) {
        if self.page != Center || self.pressed != Blank {
            return;
        }
        let s = &mut self.controls;
        if s.worker.is_none() {
            return;
        }
        let mut changed = false;
        loop {
            let msg = match s.worker.as_ref().unwrap().receive.try_recv() {
                Ok(msg) => msg,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    s.busy = false;
                    s.changing = false;
                    s.notice = "设备服务暂时不可用";
                    changed = true;
                    break;
                }
            };
            if msg.seq != s.seq {
                continue;
            }
            s.busy = false;
            changed |= s.changing || s.tab == Wifi;
            s.changing = false;
            if let Some(error) = msg.error {
                s.notice = error;
                changed = true;
            } else if s.edit.is_some() {
                s.reset_input();
                changed = true;
            }
            match msg.data {
                Ok(data) => {
                    if s.snap != data || (s.tab != Home && s.len() == 0) {
                        changed = true;
                    }
                    s.snap = data;
                    self.index = self.index.min(s.len().saturating_sub(1) / s.page_size());
                }
                Err(text) => {
                    s.notice = text;
                    changed = true;
                }
            }
        }
        if changed {
            self.redraw();
        }
    }
    pub fn control_tick(&mut self) {
        self.control_reply();
        let s = &mut self.controls;
        if s.busy || s.edit.is_some() || self.pressed != Blank {
            return;
        }
        if matches!(s.tab, Home | Mixer | Outputs)
            || s.tab == Bluetooth && self.last.is_multiple_of(3)
        {
            s.request(None);
        }
    }
}
fn slider_hit(b: R) -> R {
    r(b.x - 8, b.y, b.w + 16, b.h)
}
fn slider_value(b: R, x: i32) -> i32 {
    ((x - b.x - 8) * 100 / (b.w - 16)).clamp(0, 100)
}
