//! Mapped roots are shortcuts. Only their children are real file operations.
use super::*;
use std::path::Path;
use windows::Win32::{System::Com::*, UI::Shell::*};
use windows::core::PCWSTR;
pub(crate) mod shortcut;

#[derive(Default)]
pub(super) struct Panel {
    pub center: Option<(i32, i32)>,
    job: Option<Request<Result<(), String>>>,
    listing: Option<Request<std::io::Result<Vec<App>>>>,
    pub error: Option<String>,
    quit: bool,
}

impl Panel {
    pub fn defer_exit(&mut self) -> bool {
        self.quit = self.job.is_some();
        self.quit
    }
    pub fn loading(&self) -> bool {
        self.listing.is_some()
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

fn listing(
    path: &Path,
    order: &serde_json::Value,
    stop: &std::sync::atomic::AtomicBool,
) -> std::io::Result<Vec<App>> {
    let rank: std::collections::HashMap<_, _> = list(order)
        .iter()
        .enumerate()
        .map(|(i, v)| (text(v), i))
        .collect();
    let mut files = vec![];
    for entry in path.read_dir()? {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(vec![]);
        }
        let file = entry?;
        let directory = file.file_type()?.is_dir();
        let app = App::entry(
            &file.path().to_string_lossy(),
            &file.file_name().to_string_lossy(),
            directory,
        );
        let index = rank.get(app.title.as_str()).copied().unwrap_or(usize::MAX);
        files.push((index, !directory, app));
    }
    files.sort_by(|a, b| (a.0, a.1, &a.2.title).cmp(&(b.0, b.1, &b.2.title)));
    Ok(files.into_iter().map(|(_, _, app)| app).collect())
}

enum Operation {
    Copy(PathBuf),
    Move(PathBuf),
    Recycle,
}

fn shell_item(path: &Path) -> windows::core::Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None) }
}

// Use Shell conflict dialogs, undo and recycling. Never retry a failed
// recycle as a permanent filesystem deletion.
fn perform(owner: usize, op: Operation, paths: &[PathBuf]) -> windows::core::Result<()> {
    unsafe {
        let files: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        if owner != 0 {
            files.SetOwnerWindow(windows::Win32::Foundation::HWND(owner as _))?;
        }
        let mut flags = FOFX_ADDUNDORECORD | FOF_NO_CONNECTED_ELEMENTS | FOF_NORECURSEREPARSE;
        let dest = match &op {
            Operation::Copy(p) | Operation::Move(p) => Some(shell_item(p)?),
            Operation::Recycle => {
                flags |= FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING;
                None
            }
        };
        files.SetOperationFlags(flags)?;
        for path in paths {
            let item = shell_item(path)?;
            match &op {
                Operation::Copy(_) => {
                    files.CopyItem(&item, dest.as_ref().unwrap(), PCWSTR::null(), None)?
                }
                Operation::Move(_) => {
                    files.MoveItem(&item, dest.as_ref().unwrap(), PCWSTR::null(), None)?
                }
                Operation::Recycle => files.DeleteItem(&item, None)?,
            }
        }
        files.PerformOperations()?;
        if files.GetAnyOperationsAborted()?.as_bool() {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                0x800704c7_u32 as i32,
            )));
        }
        Ok(())
    }
}
fn run(owner: usize, op: Operation, paths: &[PathBuf]) -> Result<(), String> {
    shell_job(|| perform(owner, op, paths))
}

fn shell_job(job: impl FnOnce() -> windows::core::Result<()>) -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = job();
        CoUninitialize();
        match result {
            Err(e) if e.code().0 as u32 == 0x800704c7 => Ok(()),
            other => other.map_err(|e| e.to_string()),
        }
    }
}

impl Desk {
    pub(super) fn load_dir(&mut self, n: usize, path: PathBuf) {
        let order = self.data.folders()[n]["fileOrder"][path.to_string_lossy().as_ref()].clone();
        match Request::start(
            self.main,
            LIST_DONE,
            "folder-read",
            Some(std::time::Duration::from_secs(20)),
            move |stop| listing(&path, &order, &stop),
        ) {
            Ok(req) => self.files.listing = Some(req),
            Err(e) => self.files.error = Some(e.to_string()),
        }
    }
    pub(super) fn cancel_listing(&mut self) {
        self.files.listing = None;
        self.files.error = None;
    }
    pub(super) fn listing_done(&mut self) {
        let Some(result) = Request::poll(&mut self.files.listing) else {
            return;
        };
        if !self.dirs() || self.path.is_empty() {
            return;
        }
        match result.and_then(|v| v.map_err(|e| e.to_string())) {
            Ok(items) => self.items = items,
            Err(e) => self.files.error = Some(format!("读取失败，按 F5 重试 · {e}")),
        }
        self.motion.popup = Blank;
        if matches!(self.pressed, Item(_)) {
            self.cancel_item_drag();
            self.pressed = Blank;
        }
        self.redraw();
    }
    #[cfg(test)]
    pub(super) fn await_listing(&mut self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while self.files.loading() {
            assert!(std::time::Instant::now() < until);
            self.listing_done();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(self.files.error.is_none());
    }
    pub(super) fn dirs(&self) -> bool {
        matches!(self.page,Folder(n) if self.data.folders().get(n).is_some_and(|f| f["style"]=="Files"))
    }
    pub(super) fn sort_file(&mut self, from: usize, to: usize) -> std::io::Result<()> {
        let (Folder(n), Some(dir)) = (self.page, self.path.last()) else {
            return Ok(());
        };
        if !self.dirs() || from >= self.items.len() || to >= self.items.len() {
            return Ok(());
        }
        let mut names: Vec<_> = self.items.iter().map(|a| &a.title).collect();
        let moved = names.remove(from);
        names.insert(to, moved);
        self.data.edit("settings.json", |v| {
            v["dock"]["folders"][n]["fileOrder"][dir.to_string_lossy().as_ref()] =
                serde_json::json!(names);
        })
    }
    fn start_file_job(&mut self, op: Operation, paths: Vec<PathBuf>) {
        if self.files.busy() || paths.is_empty() {
            return;
        }
        let owner = self.pop as usize;
        self.queue_file_job(move || run(owner, op, &paths));
    }
    pub(crate) fn desktop_shortcut(&mut self, app: App) {
        if self.files.busy() {
            message(self.pop, "上一项文件操作仍在进行，请稍后重试。");
            return;
        }
        self.queue_file_job(move || shell_job(|| shortcut::desktop(&app)));
    }
    fn queue_file_job(&mut self, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
        // 文件操作可能在等待外壳对话框，不能在超时后分离或提前退出。
        match Request::start(self.main, FILES_DONE, "file-operation", None, move |_| {
            job()
        }) {
            Ok(job) => {
                self.files.job = Some(job);
                self.redraw();
            }
            Err(e) => message(self.pop, &e.to_string()),
        }
    }
    pub(super) fn files_done(&mut self) {
        let Some(result) = Request::poll(&mut self.files.job) else {
            return;
        };
        let result = result.and_then(|v| v);
        if self.files.quit {
            unsafe {
                PostMessageW(self.main, EXIT, 0, 0);
            }
            return;
        }
        if self.dirs() {
            // Row indices can now point to different files.
            if matches!(self.pressed, Item(_)) {
                self.cancel_item_drag();
                self.pressed = Blank;
            }
            self.motion.popup = Blank;
            self.refresh();
            self.redraw();
        }
        if let Err(error) = result {
            message(self.pop, &format!("文件操作失败：{error}"));
        }
    }
    pub(super) fn recycle_file(&mut self, index: usize) {
        let (Some(parent), Some(item)) = (self.path.last(), self.items.get(index)) else {
            return;
        };
        let path = PathBuf::from(&item.target);
        if !self.dirs() || path.parent() != Some(parent) || self.files.busy() {
            return;
        }
        let prompt = format!(
            "将以下项目移入回收站？\n\n{}\n\n这会删除磁盘中的实际项目。",
            path.display()
        );
        if unsafe {
            MessageBoxW(
                self.pop,
                wide(prompt).as_ptr(),
                wide("删除到回收站").as_ptr(),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            )
        } == IDYES
        {
            self.start_file_job(Operation::Recycle, vec![path]);
        }
    }

    // A folder on the root background adds a mapping. Dropping onto an
    // existing row or inside an open directory operates on the actual files.
    pub(super) fn drop_into_files(&mut self, folder: usize, target: Action, paths: Vec<String>) {
        if paths.is_empty() || self.files.busy() {
            return;
        }
        let directory = if let Item(i) = target
            && let Some(item) = self.items.get(i)
            && item.directory
        {
            PathBuf::from(&item.target)
        } else if let Some(path) = self.path.last().filter(|_| self.page == Folder(folder)) {
            path.clone()
        } else if paths.iter().all(|p| Path::new(p).is_dir()) {
            self.add(false, paths, Go(Folder(folder)));
            return;
        } else {
            let folders = list(&self.data.folders()[folder]["directories"]);
            let mut options: Vec<_> = folders.iter().map(text).collect();
            if options.is_empty() {
                message(self.pop, "请先映射一个文件夹，再拖入文件。");
                return;
            }
            if options.len() == 1 {
                PathBuf::from(options[0])
            } else {
                options.push("取消");
                let pick = menu(typography::selected(&self.data), self.pop, &options);
                if pick <= 0 || pick as usize > folders.len() {
                    return;
                }
                PathBuf::from(options[pick as usize - 1])
            }
        };
        let paths: Vec<_> = paths.into_iter().map(PathBuf::from).collect();
        if paths
            .iter()
            .any(|p| !p.is_absolute() || p.file_name().is_none() || directory.starts_with(p))
        {
            message(self.pop, "不能把文件夹放进它自己或它的子目录。");
            return;
        }
        let label = directory.to_string_lossy();
        let op = match menu(
            typography::selected(&self.data),
            self.pop,
            &[
                &format!("移动到 {label}"),
                &format!("复制到 {label}"),
                "取消",
            ],
        ) {
            1 => Operation::Move(directory),
            2 => Operation::Copy(directory),
            _ => return,
        };
        self.start_file_job(op, paths);
    }
}

#[test]
fn shell_transfers_use_real_files() {
    let root = std::env::temp_dir().join(format!("nofish-transfer-test-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let dest = root.join("文件");
    std::fs::create_dir(&dest).unwrap();
    let original = root.join("test.txt");
    let content = b"test transfer";
    std::fs::write(&original, content).unwrap();
    run(
        0,
        Operation::Copy(dest.clone()),
        std::slice::from_ref(&original),
    )
    .unwrap();
    assert!(original.is_file());
    let copied = dest.join("test.txt");
    assert_eq!(std::fs::read(&copied).unwrap(), content);
    let moved = dest.join("sub");
    std::fs::create_dir(&moved).unwrap();
    run(
        0,
        Operation::Move(moved.clone()),
        std::slice::from_ref(&copied),
    )
    .unwrap();
    assert!(!copied.exists());
    assert_eq!(std::fs::read(moved.join("test.txt")).unwrap(), content);
    std::fs::remove_file(moved.join("test.txt")).unwrap();
    std::fs::remove_file(original).unwrap();
    for dir in [moved, dest, root] {
        std::fs::remove_dir(dir).unwrap();
    }
}

// Exercise the actual worker -> window message -> refreshed hit list path.
#[cfg(test)]
pub(super) fn check_updates(d: &mut Desk, folder: &Path) {
    use std::time::{Duration, Instant};
    assert_ne!(FILES_DONE, ADMIN_FAILED);
    let root = folder.parent().unwrap();
    let name = format!("Nofish-refresh-test-{}.txt", std::process::id());
    let source = root.join(&name);
    let copy = folder.join(&name);
    let initial = d.items.len();
    std::fs::write(&source, b"Nofish temporary refresh test").unwrap();
    let wait = |d: &mut Desk| {
        assert!(d.files.busy());
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, d.main, FILES_DONE, FILES_DONE, PM_REMOVE) == 0 {
                assert!(Instant::now() < deadline, "missing file job completion");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(msg.message, FILES_DONE);
            assert!(d.event(&msg));
        }
        assert!(!d.files.busy());
        d.await_listing();
        assert_eq!(
            d.hits.iter().filter(|(_, a)| matches!(a, Item(_))).count(),
            d.items.len()
        );
    };
    d.start_file_job(Operation::Copy(folder.to_owned()), vec![source.clone()]);
    wait(d);
    assert!(copy.is_file());
    assert_eq!(d.items.len(), initial + 1);
    assert!(d.items.iter().any(|a| a.title == name));
    // Avoid adding items to the user's Recycle Bin in ordinary test runs.
    let op = if std::env::var_os("NOFISH_TEST_RECYCLE").is_some() {
        Operation::Recycle
    } else {
        let out = root.join("out");
        std::fs::create_dir(&out).unwrap();
        Operation::Move(out)
    };
    d.start_file_job(op, vec![copy.clone()]);
    wait(d);
    assert!(!copy.exists() && source.is_file());
    assert_eq!(d.items.len(), initial);
    assert!(!d.items.iter().any(|a| a.title == name));
}
