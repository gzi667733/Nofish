//! UAC may wait indefinitely for a human. Never wait on the Console thread,
//! or pass a Console window as a modal owner to a different thread.
use super::launch::run_as;
use super::*;
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

static PENDING: AtomicBool = AtomicBool::new(false);

struct Pending;
impl Drop for Pending {
    fn drop(&mut self) {
        PENDING.store(false, Ordering::Release);
    }
}

fn submit(work: impl FnOnce() + Send + 'static) -> io::Result<bool> {
    if PENDING.swap(true, Ordering::AcqRel) {
        return Ok(false);
    }
    let pending = Pending;
    std::thread::Builder::new()
        .name("Nofish elevation".into())
        .spawn(move || {
            let _pending = pending;
            work();
        })?;
    Ok(true)
}

fn terminal_path() -> String {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join(r"Microsoft\WindowsApps\wt.exe"))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| system_exe(r"WindowsPowerShell\v1.0\powershell.exe"))
}

fn launch(owner: HWND, job: impl FnOnce() -> Result<(), u32> + Send + 'static) {
    let hwnd = owner as usize;
    if let Err(e) = submit(move || {
        if let Err(code) = job() {
            unsafe {
                PostMessageW(hwnd as HWND, ADMIN_FAILED, code as usize, 0);
            }
        }
    }) {
        message(owner, &format!("无法提交管理员启动请求。{e}"));
    }
}

pub(super) fn terminal(owner: HWND) {
    launch(owner, || run_as(&terminal_path(), "", ""));
}
pub(super) fn application(owner: HWND, app: App) {
    launch(owner, move || run_as(&app.target, &app.args, &app.cwd));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    #[test]
    fn waiting_for_consent_does_not_block_or_queue_another_launch() {
        let (tx, rx) = mpsc::channel();
        let (started, worker) = mpsc::channel();
        let caller = std::thread::current().id();
        let timeout = Duration::from_secs(3);
        assert!(
            submit(move || {
                started.send(std::thread::current().id()).unwrap();
                let _ = rx.recv_timeout(timeout);
            })
            .unwrap()
        );
        assert_ne!(worker.recv_timeout(timeout).unwrap(), caller);
        assert!(!submit(|| panic!("duplicate launch")).unwrap());
        tx.send(()).unwrap();
        let start = Instant::now();
        while PENDING.load(Ordering::Acquire) {
            assert!(start.elapsed() < timeout);
            std::thread::yield_now();
        }
        let (tx, rx) = mpsc::channel();
        assert!(submit(move || tx.send(()).unwrap()).unwrap());
        rx.recv_timeout(timeout).unwrap();
    }
    #[test]
    fn terminal_target_exists_without_launching() {
        let path = PathBuf::from(terminal_path());
        println!("terminal: {:?}", path.file_name());
        assert!(path.is_absolute() && path.is_file());
    }
}
