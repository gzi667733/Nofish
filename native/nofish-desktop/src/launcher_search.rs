use super::*;
use crate::{file_index as idx, index_service as svc};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

enum Update {
    Progress(String),
    Ready(String),
    Hits(u64, Vec<App>),
}
struct Session {
    work: Sender<(u64, String)>,
    replies: Receiver<Update>,
    job: Option<Request<io::Result<()>>>,
    generation: u64,
    loading: bool,
    progress: String,
    ready: String,
}
#[derive(Default)]
pub(super) struct SearchState {
    session: Option<Session>,
    catalog: Option<Request<Vec<SearchApp>>>,
    catalog_time: Option<std::time::Instant>,
}
impl SearchState {
    pub fn close_session(&mut self) {
        self.session = None;
    }
    pub fn invalidate_catalog(&mut self) {
        self.catalog_time = None;
    }
    fn needs_catalog(&self) -> bool {
        self.catalog.is_none()
            && self
                .catalog_time
                .is_none_or(|time| time.elapsed() >= Duration::from_secs(300))
    }
    pub fn enabled(&self) -> bool {
        self.session.is_some()
    }
    pub fn waiting(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.loading || !s.progress.is_empty())
    }
    pub fn hint(&self) -> &str {
        match &self.session {
            Some(s) if !s.progress.is_empty() => &s.progress,
            Some(s) if s.loading => "正在搜索…",
            Some(s) => &s.ready,
            _ => "",
        }
    }
}
fn session(
    stop: Arc<AtomicBool>,
    work: Receiver<(u64, String)>,
    notify: impl Fn(Update),
) -> io::Result<()> {
    let alive = || !stop.load(Ordering::Acquire);
    let mut pipe = svc::connect(&alive)?;
    let mut fallback = Vec::new();
    let mut volumes = vec![];
    loop {
        let msg = svc::next(&mut pipe, &alive)?;
        match msg.split_first() {
            Some((0, skipped)) => {
                for &letter in skipped {
                    if !letter.is_ascii_uppercase() {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    notify(Update::Progress(format!(
                        "正在扫描 {} 盘 · 普通权限",
                        letter as char
                    )));
                    fallback.push(idx::Volume::walk(letter, &alive)?);
                }
                break;
            }
            Some((&letter, [])) if letter.is_ascii_uppercase() => {
                volumes.push(format!("{}:", letter as char));
                notify(Update::Progress(format!(
                    "正在加载 {} 盘索引…",
                    letter as char
                )));
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
    }
    let hint = if fallback.is_empty() {
        format!("{} 个本地磁盘 · F5 刷新", volumes.len())
    } else {
        format!("{} 个磁盘 · {} 个普通扫描", volumes.len(), fallback.len())
    };
    notify(Update::Ready(hint));
    while alive() {
        let (mut id, mut query) = match work.recv_timeout(Duration::from_secs(30)) {
            Ok(x) => x,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                svc::keep_alive(&mut pipe)?;
                continue;
            }
        };
        // Coalesce short bursts, especially the intermediate stages of IME input.
        while let Ok(next) = work.recv_timeout(Duration::from_millis(65)) {
            (id, query) = next;
        }
        if !alive() {
            break;
        }
        if query.trim().is_empty() {
            continue;
        }
        let mut results = svc::query(&mut pipe, &query, &alive)?;
        results.extend(idx::search(&fallback, &query, &alive));
        results.sort_by_key(|hit| hit.0);
        let items = results
            .into_iter()
            .take(200)
            .map(|(_, path, directory)| {
                let title = std::path::Path::new(&path)
                    .file_name()
                    .and_then(OsStr::to_str)
                    .unwrap_or(&path);
                App::entry(&path, title, directory)
            })
            .collect();
        notify(Update::Hits(id, items));
    }
    Ok(())
}
impl Session {
    fn new(main: HWND) -> io::Result<Self> {
        let (work, rx) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let hwnd = main as usize;
        let job = Request::start(main, SEARCH_DONE, "file-search", None, move |stop| {
            session(stop, rx, move |update| {
                if tx.send(update).is_ok() {
                    unsafe {
                        PostMessageW(hwnd as HWND, SEARCH_DONE, 0, 0);
                    }
                }
            })
        })?;
        Ok(Self {
            work,
            replies,
            job: Some(job),
            generation: 0,
            loading: false,
            progress: "正在启动搜索服务…".into(),
            ready: String::new(),
        })
    }
    fn submit(&mut self, q: &str) {
        self.generation += 1;
        self.loading = !q.trim().is_empty();
        let _ = self.work.send((self.generation, q.into()));
    }
}
impl Desk {
    #[cfg(feature = "dev-preview")]
    // Render sample results for --preview without installing or starting a service.
    pub(super) fn preview_disk(&mut self, dir: &std::path::Path) -> io::Result<()> {
        self.search.session = Some(Session {
            work: mpsc::channel().0,
            replies: mpsc::channel().1,
            job: None,
            generation: 0,
            loading: false,
            progress: String::new(),
            ready: "5 个本地磁盘 · F5 刷新".into(),
        });
        self.query = "设计".into();
        self.items = vec![
            App::entry(r"D:\工作\设计", "设计", true),
            App::entry(r"D:\工作\设计\设计规范.pdf", "设计规范.pdf", false),
            App::entry(r"F:\资料\设计规范.pdf", "设计规范.pdf", false),
        ];
        self.preview_frame(false, &dir.join("FullSearch.png"))
    }
    pub(super) fn toggle_search(&mut self) {
        if self.page != Launcher {
            return;
        }
        if self.search.enabled() {
            self.search.session = None;
        } else {
            match svc::installed() {
                Ok(false) => {
                    let prompt = "首次启用需要管理员授权安装 Nofish File Search。仅在全盘搜索期间运行，文件名索引保存在本机。\n\n安装后可右键此开关卸载服务并清除缓存。现在安装吗？";
                    if unsafe {
                        MessageBoxW(
                            self.pop,
                            wide(prompt).as_ptr(),
                            wide("启用全盘搜索").as_ptr(),
                            MB_YESNO | MB_ICONQUESTION,
                        )
                    } != IDYES
                    {
                        return;
                    }
                    self.show(Closed);
                    self.install_search(false);
                    return;
                }
                Err(e) => {
                    message(self.pop, &e.to_string());
                    return;
                }
                Ok(true) => {}
            }
            match Session::new(self.main) {
                Ok(s) => self.search.session = Some(s),
                Err(e) => {
                    message(self.pop, &e.to_string());
                    return;
                }
            }
        }
        self.index = 0;
        self.reusable = false;
        self.refresh();
        self.redraw();
    }
    pub(super) fn remove_search(&mut self) {
        if self.search.enabled() {
            self.toggle_search()
        }
        if !svc::installed().unwrap_or(false) {
            message(self.pop, "本机未安装 Nofish 全盘搜索服务。");
            return;
        }
        if unsafe {
            MessageBoxW(
                self.pop,
                wide("卸载 Nofish 全盘搜索服务并清除文件名索引？个人文件不受影响。").as_ptr(),
                wide("卸载全盘搜索").as_ptr(),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        } == IDYES
        {
            self.show(Closed);
            self.install_search(true)
        }
    }
    fn install_search(&self, remove: bool) {
        let main = self.main as usize;
        let result = thread::Builder::new()
            .name("search-setup".into())
            .spawn(move || {
                if let Err(e) = svc::elevate(remove) {
                    unsafe {
                        PostMessageW(
                            main as HWND,
                            ADMIN_FAILED,
                            e.raw_os_error().unwrap_or(1) as usize,
                            0,
                        );
                    }
                }
            });
        if let Err(e) = result {
            message(self.main, &e.to_string())
        }
    }
    pub(super) fn launcher_items(&mut self) -> Vec<App> {
        if let Some(s) = self.search.session.as_mut() {
            s.submit(&self.query);
            return vec![];
        }
        if !self.query.trim().is_empty() && self.search.needs_catalog() && !self.isolated {
            match Request::start(
                self.main,
                SEARCH_DONE,
                "app-search",
                Some(Duration::from_secs(15)),
                |_| SearchApp::index(installed()),
            ) {
                Ok(job) => self.search.catalog = Some(job),
                Err(e) => message(self.pop, &e.to_string()),
            }
        }
        self.data.search(&self.query)
    }
    #[cfg(test)]
    pub(super) fn check_session(&mut self) {
        let (tx, rx) = mpsc::channel();
        let (work, requests) = mpsc::channel();
        self.search.session = Some(Session {
            work,
            replies: rx,
            job: None,
            generation: 0,
            loading: false,
            progress: String::new(),
            ready: "就绪".into(),
        });
        self.query = "a".into();
        self.refresh();
        self.query = "abc".into();
        self.refresh();
        tx.send(Update::Hits(1, vec![App::entry("a", "a", false)]))
            .unwrap();
        self.search_reply();
        assert!(self.items.is_empty());
        tx.send(Update::Hits(2, vec![App::entry("abc", "abc", false)]))
            .unwrap();
        self.search_reply();
        assert_eq!(self.items[0].title, "abc");
        self.select(Closed);
        assert!(!self.search.enabled());
        assert_eq!(requests.into_iter().count(), 2);
        assert!(self.query.is_empty());
    }
    pub(super) fn search_reply(&mut self) {
        let mut changed = false;
        if let Some(Ok(apps)) = Request::poll(&mut self.search.catalog) {
            self.data.catalog = apps;
            self.search.catalog_time = Some(std::time::Instant::now());
            if self.page == Launcher && !self.search.enabled() && !self.query.trim().is_empty() {
                self.items = self.data.search(&self.query);
                changed = true;
            }
        }
        if let Some(s) = self.search.session.as_mut() {
            if let Some(result) = Request::poll(&mut s.job) {
                let msg = match result {
                    Ok(Ok(())) => "服务连接已关闭".to_string(),
                    Ok(Err(e)) => e.to_string(),
                    Err(e) => e,
                };
                self.toggle_search();
                message(self.pop, &format!("全盘搜索已关闭。{msg}"));
                return;
            }
            while let Ok(event) = s.replies.try_recv() {
                match event {
                    Update::Progress(text) => s.progress = text,
                    Update::Ready(text) => {
                        s.progress.clear();
                        s.ready = text;
                    }
                    Update::Hits(id, hits) if id == s.generation => {
                        self.items = hits;
                        self.index = 0;
                        s.loading = false;
                    }
                    _ => continue,
                }
                changed = true;
            }
        }
        if changed {
            if matches!(self.pressed, Item(_)) {
                self.cancel_item_drag();
                self.pressed = Blank;
            }
            self.motion.popup = Blank;
            self.redraw();
        }
    }
}

#[cfg(test)]
#[test]
fn application_catalog_is_independent_from_the_search_session() {
    let mut state = SearchState::default();
    assert!(state.needs_catalog());
    state.catalog_time = Some(std::time::Instant::now());
    state.close_session();
    assert!(!state.needs_catalog());
    state.invalidate_catalog();
    assert!(state.needs_catalog());
}
