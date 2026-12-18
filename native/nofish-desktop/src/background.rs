//! One-shot background requests. Only an owned value crosses back to the UI.
//! Dropping the receiver discards a stale result even if a shell call returns late.
use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(super) struct Request<T> {
    rx: mpsc::Receiver<Result<T, String>>,
    cancel: Arc<AtomicBool>,
    deadline: Option<Instant>,
}

impl<T: Send + 'static> Request<T> {
    pub fn start(
        hwnd: HWND,
        msg: u32,
        name: &'static str,
        timeout: Option<Duration>,
        work: impl FnOnce(Arc<AtomicBool>) -> T + Send + 'static,
    ) -> std::io::Result<Self> {
        let hwnd = hwnd as usize;
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(stop)))
                    .map_err(|_| format!("{name} 操作意外中断"));
                if tx.send(result).is_ok() && hwnd != 0 {
                    unsafe {
                        PostMessageW(hwnd as HWND, msg, 0, 0);
                    }
                }
            })?;
        Ok(Self {
            rx,
            cancel,
            deadline: timeout.map(|d| Instant::now() + d),
        })
    }
    pub fn poll(slot: &mut Option<Self>) -> Option<Result<T, String>> {
        let job = slot.as_ref()?;
        let value = match job.rx.try_recv() {
            Ok(out) => out,
            Err(mpsc::TryRecvError::Disconnected) => Err("后台任务中断".into()),
            Err(mpsc::TryRecvError::Empty) if job.deadline.is_some_and(|d| Instant::now() >= d) => {
                Err("等待超时，请重试".into())
            }
            Err(_) => return None,
        };
        if value.is_err() {
            diagnostics::event("worker-interrupted", 0);
        }
        *slot = None;
        Some(value)
    }
}
impl<T> Drop for Request<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panic_and_timeout_release_the_slot() {
        let mut job = Some(
            Request::start(null_mut(), 0, "test", None, |_| -> () { panic!("worker") }).unwrap(),
        );
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(r) = Request::poll(&mut job) {
                assert!(r.is_err());
                break;
            }
            assert!(Instant::now() < end);
            std::thread::yield_now()
        }
        assert!(job.is_none());
        let (tx, rx) = mpsc::channel::<()>();
        let mut job = Some(
            Request::start(null_mut(), 0, "slow", Some(Duration::ZERO), move |stop| {
                let _ = rx.recv_timeout(Duration::from_secs(2));
                assert!(stop.load(Ordering::Acquire))
            })
            .unwrap(),
        );
        assert!(Request::poll(&mut job).unwrap().is_err());
        assert!(job.is_none());
        drop(tx);
    }
}
