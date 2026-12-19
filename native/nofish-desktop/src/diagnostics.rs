//! Local, bounded incident records. Never record panic payloads, paths or UI text.
use super::*;
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::{Mutex, OnceLock, mpsc},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{ProcessStatus::*, Threading::*};

#[cfg(feature = "window-probe")]
pub(crate) mod probe;
pub(crate) mod switches;

const LIMIT: u64 = 256 * 1024;
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());
pub fn init(dir: &Path) {
    if ROOT.set(dir.join("diagnostics")).is_err() {
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        event(
            "panic-line",
            info.location().map_or(0, |loc| loc.line()) as u64,
        );
    }));
}
pub fn event(tag: &'static str, value: u64) {
    if let Some(dir) = ROOT.get()
        && let Ok(_lock) = LOCK.try_lock()
    {
        let _ = append(dir, tag, value);
    }
}
fn append(dir: &Path, tag: &str, value: impl std::fmt::Display) -> io::Result<()> {
    let t = view::clock();
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {} {} {}\n",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        std::process::id(),
        tag,
        value
    );
    append_bounded(dir, "events.log", "events.previous.log", LIMIT, &line)
}
fn append_bounded(
    dir: &Path,
    current: &str,
    previous: &str,
    limit: u64,
    line: &str,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(current);
    if fs::metadata(&path).is_ok_and(|m| m.len() + line.len() as u64 > limit) {
        let old = dir.join(previous);
        if old.try_exists()? {
            fs::remove_file(&old)?;
        }
        fs::rename(&path, old)?;
    }
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

// Sample process counters without enumerating handles, threads or windows.
pub(super) fn counters() -> Option<[u64; 4]> {
    unsafe {
        let process = GetCurrentProcess();
        let mut handles = 0;
        let mut pm = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if GetProcessHandleCount(process, &mut handles) == 0
            || GetProcessMemoryInfo(process, std::ptr::from_mut(&mut pm).cast(), size) == 0
        {
            return None;
        }
        Some([
            pm.PrivateUsage as u64 / 1024,
            handles as u64,
            GetGuiResources(process, GR_GDIOBJECTS) as u64,
            GetGuiResources(process, GR_USEROBJECTS) as u64,
        ])
    }
}
#[derive(Default)]
struct Trend {
    last: Option<[u64; 4]>,
    start: [u64; 4],
    rising: [u8; 4],
}
impl Trend {
    fn sample(&mut self, now: [u64; 4]) -> [bool; 4] {
        let mut warn = [false; 4];
        if let Some(prev) = self.last {
            for i in 0..4 {
                if now[i] <= prev[i] {
                    self.rising[i] = 0;
                } else {
                    if self.rising[i] == 0 {
                        self.start[i] = prev[i];
                    }
                    self.rising[i] = self.rising[i].saturating_add(1);
                    if self.rising[i] >= 3 && now[i] - self.start[i] >= [32768, 128, 64, 64][i] {
                        warn[i] = true;
                        self.rising[i] = 0;
                    }
                }
            }
        }
        self.last = Some(now);
        warn
    }
}
fn responsive(window: usize, timeout: u32) -> bool {
    let mut ignored = 0;
    unsafe {
        SendMessageTimeoutW(
            window as HWND,
            WM_NULL,
            0,
            0,
            SMTO_BLOCK | SMTO_ERRORONEXIT,
            timeout,
            &mut ignored,
        ) != 0
    }
}
pub(super) struct Watch(mpsc::Sender<()>);
impl Watch {
    pub fn start(hwnd: HWND) -> Option<Self> {
        let window = hwnd as usize;
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("health".into())
            .spawn(move || {
                let mut slow = None;
                let mut trend = Trend::default();
                let mut last = Instant::now();
                while matches!(
                    rx.recv_timeout(Duration::from_secs(3)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    switches::flush(false);
                    #[cfg(feature = "window-probe")]
                    probe::flush();
                    let begin = Instant::now();
                    let ok = responsive(window, 5000);
                    if unsafe { IsWindow(window as HWND) } == 0 {
                        break;
                    }
                    if !ok && slow.is_none() && begin.elapsed() >= Duration::from_millis(4900) {
                        slow = Some(begin);
                        event("ui-stall-ms", begin.elapsed().as_millis() as u64);
                    } else if ok && let Some(since) = slow.take() {
                        event("ui-responsive-ms", since.elapsed().as_millis() as u64);
                    }
                    if last.elapsed() >= Duration::from_secs(300) {
                        last = Instant::now();
                        if let Some(sample) = counters() {
                            for (i, warn) in trend.sample(sample).into_iter().enumerate() {
                                if warn {
                                    event(
                                        [
                                            "private-kib-growth",
                                            "handles-growth",
                                            "gdi-growth",
                                            "user-growth",
                                        ][i],
                                        sample[i],
                                    );
                                }
                            }
                        }
                    }
                }
            });
        if started.is_err() {
            event("health-start-failed", 0);
            return None;
        }
        Some(Self(tx))
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        // Do not join a worker that may be waiting for this window to respond.
        let _ = self.0.send(());
        switches::flush(true);
        #[cfg(feature = "window-probe")]
        {
            probe::typora::poll();
            probe::flush();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_log_and_trends() {
        let dir = std::env::temp_dir().join(format!("nf-diag-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for _ in 0..3 {
            fs::write(dir.join("events.log"), vec![b'x'; LIMIT as usize]).unwrap();
            append(&dir, "test", 7).unwrap();
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
            assert!(fs::metadata(dir.join("events.log")).unwrap().len() < LIMIT);
        }
        fs::remove_dir_all(dir).unwrap();
        let mut t = Trend::default();
        for n in 0..4 {
            assert_eq!(
                t.sample([50000 + n * 16000, 100 + n * 60, 150, 35]),
                [n == 3, n == 3, false, false]
            );
        }
        assert_eq!(t.sample([100, 100, 120, 15]), [false; 4]);
    }
    #[test]
    fn non_pumping_window_times_out_and_recovers() {
        unsafe {
            let w = window("NofishWatchTest").unwrap();
            let id = w as usize;
            assert!(
                !std::thread::spawn(move || responsive(id, 80))
                    .join()
                    .unwrap()
            );
            let job = std::thread::spawn(move || responsive(id, 1000));
            while !job.is_finished() {
                let mut msg = MSG::default();
                PeekMessageW(&mut msg, w, 0, 0, PM_NOREMOVE);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(job.join().unwrap());
            DestroyWindow(w);
        }
    }
}
