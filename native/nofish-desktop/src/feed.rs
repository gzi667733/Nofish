//! Local, bounded activity cache. No external hooks.
#[path = "receipts.rs"]
mod receipts;
use super::*;
use receipts::Receipts;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
    thread::JoinHandle,
    time::{Instant, SystemTime},
};

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub body: String,
    pub active: bool,
    pub stopped: bool,
    pub project: String,
    pub wechat: bool,
    pub source: Option<wechat::Source>,
    pub when: u64,
}
impl Card {
    pub fn app(&self) -> NotificationApp {
        if self.wechat {
            NotificationApp::WeChat
        } else {
            NotificationApp::Codex
        }
    }
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn compact(s: &str, max: usize) -> String {
    let mut chars = s.trim().chars();
    let mut out = String::new();
    let mut space = false;
    for c in chars.by_ref().take(max) {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        if !c.is_control() {
            out.push(c);
        }
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
// Flatten Codex Markdown once, before truncation, for every notification surface.
pub(super) fn notification_text(source: &str, limit: usize) -> String {
    use pulldown_cmark::{Event, Options, Parser, TagEnd};
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut plain = String::new();
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Text(value) | Event::Code(value) => plain.push_str(&value),
            Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::End(
                TagEnd::Heading(_)
                | TagEnd::Paragraph
                | TagEnd::CodeBlock
                | TagEnd::Item
                | TagEnd::TableCell,
            ) => plain.push(' '),
            _ => {}
        }
    }
    compact(&plain, limit)
}
fn dirs(root: &Path) -> Vec<PathBuf> {
    let mut all: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_dir())
                && e.file_name()
                    .to_string_lossy()
                    .bytes()
                    .all(|b| b.is_ascii_digit())
        })
        .map(|e| e.path())
        .collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    all
}
fn home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|s| PathBuf::from(s).join(".codex")))
}
fn files(root: &Path) -> Vec<(SystemTime, u64, PathBuf)> {
    let mut out = Vec::new();
    let mut days = 0;
    'all: for year in dirs(&root.join("sessions")) {
        for month in dirs(&year) {
            for day in dirs(&month) {
                for e in fs::read_dir(day).into_iter().flatten().flatten() {
                    let name = e.file_name();
                    let name = name.to_string_lossy();
                    if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
                        continue;
                    }
                    if let Ok(meta) = e.metadata()
                        && meta.is_file()
                        && let Ok(m) = meta.modified()
                    {
                        out.push((m, meta.len(), e.path()));
                    }
                }
                days += 1;
                if days >= 45 {
                    break 'all;
                }
            }
        }
    }
    out.sort_unstable_by_key(|item| std::cmp::Reverse(item.0));
    out.truncate(60);
    out
}
fn tail(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut f = fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(size.saturating_sub(limit))).ok()?;
    let mut buf = Vec::new();
    f.take(limit).read_to_end(&mut buf).ok()?;
    Some(buf)
}
fn names(root: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(bytes) = tail(&root.join("session_index.jsonl"), 512 * 1024) {
        for line in bytes.split(|&b| b == b'\n') {
            if let Ok(v) = serde_json::from_slice::<Value>(line)
                && let (Some(id), Some(s)) = (v["id"].as_str(), v["thread_name"].as_str())
            {
                out.insert(id.into(), s.to_owned());
            }
        }
    }
    out
}
fn parse(bytes: &[u8], mut card: Card) -> Option<Card> {
    let mut prompt = String::new();
    for line in bytes.rsplit(|&b| b == b'\n') {
        if line.len() > 256 * 1024 || !line.starts_with(b"{") {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let p = &v["payload"];
        match (text(&v["type"]), text(&p["type"])) {
            ("event_msg", "task_started") => {
                card.active = true;
                if card.body.is_empty() {
                    card.body = "正在处理任务…".into();
                }
                break;
            }
            ("event_msg", "turn_aborted" | "task_failed") => {
                card.stopped = true;
                card.active = false;
                card.body = "任务已停止".into();
                break;
            }
            ("event_msg", "task_complete") => {
                if card.active {
                    break;
                }
                if card.body.is_empty() {
                    card.body = notification_text(text(&p["last_agent_message"]), 2400);
                }
                if card.body.is_empty() {
                    card.body = "任务已完成".into();
                }
                break;
            }
            ("event_msg", "agent_message") if card.body.is_empty() => {
                card.body = notification_text(text(&p["message"]), 2400);
                match text(&p["phase"]) {
                    "commentary" => card.active = true,
                    "final_answer" => break,
                    _ => {}
                }
            }
            // Large tool calls may push task_started outside the tail window.
            (
                "response_item",
                "function_call"
                | "function_call_output"
                | "custom_tool_call"
                | "custom_tool_call_output"
                | "reasoning",
            ) if card.body.is_empty() => card.active = true,
            ("event_msg", "user_message") => prompt = notification_text(text(&p["message"]), 64),
            ("response_item", "message")
                if p["role"] == "assistant"
                    && card.body.is_empty()
                    && matches!(text(&p["phase"]), "commentary" | "final_answer" | "") =>
            {
                if let Some(s) = p["content"]
                    .as_array()
                    .and_then(|a| a.iter().find(|b| b["type"] == "output_text"))
                    .and_then(|x| x["text"].as_str())
                {
                    card.body = notification_text(s, 2400);
                    card.active = p["phase"] == "commentary";
                    if !card.active {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    if card.title.is_empty() {
        card.title = if prompt.is_empty() {
            "Codex 会话".into()
        } else {
            prompt
        };
    } else {
        card.title = notification_text(&card.title, 80);
    }
    if card.active && card.body.is_empty() {
        card.body = "正在处理任务…".into();
    }
    if card.body.is_empty() {
        return None;
    }
    if now().saturating_sub(card.when) > 1800 {
        card.stopped |= card.active;
        card.active = false;
    }
    Some(card)
}
fn read(path: &Path, when: SystemTime, titles: &HashMap<String, String>) -> Option<Card> {
    let mut head = vec![0; 8192];
    let n = fs::File::open(path).ok()?.read(&mut head).ok()?;
    let first = String::from_utf8_lossy(&head[..n]);
    let meta = first.lines().next()?;
    if meta.contains("\"subagent\"") || meta.contains("\"parent_thread_id\"") {
        return None;
    }
    let id = path.file_stem()?.to_str()?.get(28..64)?.to_owned();
    // A session header can be longer than the prefix. Decode only the cwd string.
    let project = meta
        .split_once("\"cwd\"")
        .and_then(|(_, tail)| {
            let field = tail.trim_start().strip_prefix(':')?;
            let dir = serde_json::Deserializer::from_str(field)
                .into_iter::<String>()
                .next()?
                .ok()?;
            Some(compact(Path::new(&dir).file_name()?.to_str()?, 32))
        })
        .unwrap_or_default();
    let title = titles.get(&id).cloned().unwrap_or_default();
    let when = when.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    let card = Card {
        id,
        project,
        title,
        when,
        ..Default::default()
    };
    let bytes = tail(path, 512 * 1024)?;
    parse(&bytes, card.clone()).or_else(|| {
        if bytes.len() == 512 * 1024 {
            parse(&tail(path, 4 * 1024 * 1024)?, card)
        } else {
            None
        }
    })
}
#[derive(Default)]
struct Index {
    receipts: Option<Receipts>,
    cache: HashMap<PathBuf, (SystemTime, u64, Option<Card>)>,
}
impl Index {
    fn scan(mut self) -> (Self, Vec<Card>) {
        let mut list = Vec::new();
        let mut next = Self::default();
        if let Some(root) = home() {
            next.receipts = receipts::read(&root);
            let mut titles = None;
            for (when, size, path) in files(&root) {
                let result = match self.cache.remove(&path) {
                    Some((m, n, mut card)) if m == when && n == size => {
                        // Apply the parser's activity timeout to cached sessions too.
                        if let Some(row) = &mut card
                            && row.active
                            && now().saturating_sub(row.when) > 1800
                        {
                            row.active = false;
                            row.stopped = true;
                        }
                        card
                    }
                    prior => read(&path, when, titles.get_or_insert_with(|| names(&root))).or_else(
                        || {
                            prior
                                .and_then(|(_, _, c)| c)
                                .filter(|row| row.active && now().saturating_sub(row.when) < 30)
                        },
                    ),
                };
                if let Some(card) = &result
                    && !list.iter().any(|v: &Card| v.id == card.id)
                {
                    list.push(card.clone());
                }
                next.cache.insert(path, (when, size, result));
                if list.len() >= 12 {
                    break;
                }
            }
        }
        (next, list)
    }
}
// Windows keeps one change flag for the whole sessions tree. Polling that
// flag never reads directory entries, and a burst only causes one refresh.
struct Changes(usize);
impl Changes {
    fn watch(path: &Path) -> Option<Self> {
        use windows_sys::Win32::Storage::FileSystem::*;
        let flags = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let h = unsafe { FindFirstChangeNotificationW(wide(path).as_ptr(), 1, flags) };
        (h != INVALID_HANDLE_VALUE && !h.is_null()).then_some(Self(h as usize))
    }
    fn take(&self) -> Option<bool> {
        use windows_sys::Win32::{
            Storage::FileSystem::FindNextChangeNotification, System::Threading::WaitForSingleObject,
        };
        unsafe {
            match WaitForSingleObject(self.0 as HANDLE, 0) {
                WAIT_TIMEOUT => Some(false),
                WAIT_OBJECT_0 if FindNextChangeNotification(self.0 as HANDLE) != 0 => Some(true),
                _ => None,
            }
        }
    }
}
impl Drop for Changes {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Storage::FileSystem::FindCloseChangeNotification(self.0 as HANDLE);
        }
    }
}
enum Refresh {
    Sessions(Index, Vec<Card>, Option<Changes>),
    Receipts(Option<Receipts>),
}
#[derive(Default)]
pub struct Feed {
    index: Index,
    job: Option<JoinHandle<Refresh>>,
    watch: Option<Changes>,
    last_scan: Option<Instant>,
    last_receipts: Option<Instant>,
    pub sessions: Vec<Card>,
    pub unread: Vec<Card>,
    receipts: Option<Receipts>,
    dismissed: Vec<String>,
    data_dir: Option<PathBuf>,
    pub pending: Option<Card>,
    pub listening: bool,
    loaded: bool,
    previews: HashMap<wechat::Source, wechat::Reader>,
    pub(super) opening: Vec<JoinHandle<Option<Card>>>,
}
impl Feed {
    pub fn has_unread(&self) -> bool {
        !self.unread.is_empty()
    }
    pub fn dismiss(&mut self, selected: impl Fn(&Card) -> bool) {
        let mut save = false;
        self.unread.retain(|card| {
            if !selected(card) {
                return true;
            }
            if !card.wechat
                && let Some(Some(rev)) = self.receipts.as_ref().and_then(|r| r.get(&card.id))
                && !self.dismissed.contains(rev)
            {
                self.dismissed.insert(0, rev.clone());
                save = true;
            }
            false
        });
        if self.pending.as_ref().is_some_and(selected) {
            self.pending = None;
        }
        if save && let Some(root) = &self.data_dir {
            self.dismissed.truncate(128);
            let _ = atomic_write(root, "dismissed-replies.json", |file| {
                serde_json::to_writer(file, &self.dismissed)?;
                Ok(())
            });
        }
    }
    pub fn preview(&self) -> Option<&Card> {
        self.unread.first()
    }
    fn load_dismissed(&mut self, root: &Path) {
        self.dismissed = fs::read(root.join("dismissed-replies.json"))
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        self.data_dir = Some(root.to_owned());
    }
    pub fn request(&mut self, force: bool, root: &Path) {
        if self.data_dir.is_none() {
            self.load_dismissed(root);
        }
        if self.job.is_some() {
            return;
        }
        let elapsed = self.last_scan.map_or(u64::MAX, |t| t.elapsed().as_secs());
        let active = self.sessions.iter().any(|card| card.active);
        // Retry missing watches and open writers more often than quiet sessions.
        let fallback = if self.watch.is_none() {
            5
        } else if active {
            10
        } else {
            30
        };
        let mut scan = force || elapsed >= fallback;
        if (scan || elapsed >= 3)
            && let Some(w) = &self.watch
        {
            match w.take() {
                Some(changed) => scan |= changed,
                None => {
                    self.watch = None;
                    scan = true;
                }
            }
        }
        if scan {
            let index = std::mem::take(&mut self.index);
            let register = self.watch.is_none();
            self.last_scan = Some(Instant::now());
            self.last_receipts = self.last_scan;
            self.job = Some(std::thread::spawn(move || {
                // Arm first so writes during enumeration remain pending.
                let watch = if register {
                    home().and_then(|h| Changes::watch(&h.join("sessions")))
                } else {
                    None
                };
                let (index, cards) = index.scan();
                Refresh::Sessions(index, cards, watch)
            }));
        } else if self
            .last_receipts
            .is_none_or(|t| t.elapsed().as_secs() >= 3)
            && (self.unread.iter().any(|c| !c.wechat)
                || self
                    .sessions
                    .iter()
                    .any(|c| !c.active && !c.stopped && now().saturating_sub(c.when) <= 15))
        {
            // Reading a reply can change SQLite without writing a transcript.
            self.last_receipts = Some(Instant::now());
            self.job = Some(std::thread::spawn(|| {
                Refresh::Receipts(home().and_then(|h| receipts::read(&h)))
            }));
        }
    }
    pub fn pause(&mut self) {
        self.watch = None;
        self.last_scan = None;
    }
    pub fn sync_wechat(&mut self) -> bool {
        let mut changed = false;
        for reader in self.previews.values_mut() {
            changed |= reader.sync(&mut self.unread);
        }
        changed
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for reader in self.previews.values_mut() {
            changed |= reader.poll(&mut self.unread);
        }
        for index in (0..self.opening.len()).rev() {
            if self.opening[index].is_finished()
                && let Ok(Some(card)) = self.opening.swap_remove(index).join()
            {
                self.dismiss(|other| *other == card);
                changed = true;
            }
        }
        changed | self.sync_wechat() | self.poll_sessions()
    }
    fn poll_sessions(&mut self) -> bool {
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return false;
        }
        match self.job.take().unwrap().join() {
            Ok(Refresh::Sessions(mut index, cards, watch)) => {
                if self.last_scan.is_some() && watch.is_some() {
                    self.watch = watch;
                }
                // Keep the last valid snapshot on a transient lock or migration.
                let receipts = index.receipts.take().or_else(|| self.receipts.clone());
                self.index = index;
                self.update(cards, receipts)
            }
            Ok(Refresh::Receipts(Some(receipts))) if self.receipts.as_ref() != Some(&receipts) => {
                self.update(self.sessions.clone(), Some(receipts))
            }
            Err(_) => {
                self.last_scan = None;
                false
            }
            _ => false,
        }
    }
    fn update(&mut self, cards: Vec<Card>, receipts: Option<Receipts>) -> bool {
        if self.loaded && cards == self.sessions && receipts == self.receipts {
            return false;
        }
        let previous = std::mem::replace(&mut self.receipts, receipts);
        let status = |id: &str| self.receipts.as_ref().and_then(|r| r.get(id));
        // A read receipt can change without any change to the session file.
        if let Some(state) = &self.receipts {
            self.unread
                .retain(|c| c.wechat || matches!(state.get(&c.id), Some(Some(_))));
        }
        let timestamp = now();
        for card in cards.iter().rev().filter(|c| !c.active && !c.stopped) {
            let recent = self.loaded && timestamp.saturating_sub(card.when) <= 15;
            match status(&card.id) {
                Some(None) => continue,
                // When receipts are available, wait for confirmation even if
                // the transcript appears before the desktop client publishes it.
                None if self.receipts.is_some() => continue,
                Some(Some(revision)) if self.dismissed.contains(revision) => continue,
                Some(Some(_)) => {}
                None => {
                    // No receipt on older hosts. Never import their history.
                    if !recent
                        || self
                            .sessions
                            .iter()
                            .any(|c| c.id == card.id && !c.active && c.body == card.body)
                    {
                        continue;
                    }
                }
            }
            // Consecutive turns may produce identical text. The receipt revision
            // distinguishes those turns from a scan of the same reply.
            let same_turn = previous.as_ref().and_then(|r| r.get(&card.id)) == status(&card.id);
            if same_turn
                && self
                    .unread
                    .iter()
                    .any(|c| !c.wechat && c.id == card.id && c.body == card.body)
            {
                continue;
            }
            self.unread.retain(|c| c.wechat || c.id != card.id);
            self.unread.insert(0, card.clone());
            if recent {
                self.pending = Some(card.clone());
            }
        }
        self.unread.sort_by_key(|c| std::cmp::Reverse(c.when));
        self.unread.truncate(48);
        self.sessions = cards;
        self.loaded = true;
        true
    }
    pub fn clear_previews(&mut self) {
        self.previews.clear();
        self.opening.clear();
    }
    pub fn wechat(&mut self, hwnd: HWND) -> bool {
        let Some(source) = wechat::Source::from_flash(hwnd) else {
            return false;
        };
        self.previews
            .retain(|key, _| unsafe { IsWindow(key.hwnd as HWND) != 0 });
        let reader = self
            .previews
            .entry(source)
            .or_insert_with(|| wechat::Reader::for_source(source));
        if !reader.accept_flash(Instant::now()) {
            return false;
        }
        unsafe {
            let when = now();
            reader.request(source.hwnd as HWND, when);
            self.unread
                .retain(|c| !c.wechat || c.source != Some(source) || !c.id.is_empty());
            let mut buf = [0u16; 180];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), 180);
            let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            let body = if matches!(title.trim(), "" | "微信" | "WeChat" | "Weixin") {
                "收到新消息，打开微信查看".into()
            } else {
                compact(&title, 160)
            };
            self.unread.insert(
                0,
                Card {
                    wechat: true,
                    source: Some(source),
                    title: "微信".into(),
                    body,
                    when,
                    ..Default::default()
                },
            );
            self.unread.truncate(48);
            true
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_successful_activation_removes_the_selected_accounts_card() {
        let mut f = Feed::default();
        let mut a = Card {
            wechat: true,
            id: "session_item_same".into(),
            source: Some(wechat::Source { pid: 10, hwnd: 1 }),
            ..Default::default()
        };
        let first = a.clone();
        a.source = Some(wechat::Source { pid: 20, hwnd: 2 });
        f.unread = vec![first.clone(), a.clone()];
        for result in [None, Some(first)] {
            let success = result.is_some();
            let job = std::thread::spawn(move || result);
            while !job.is_finished() {
                std::thread::yield_now();
            }
            f.opening.push(job);
            assert_eq!(f.poll(), success);
            assert_eq!(f.unread.len(), if success { 1 } else { 2 });
        }
        assert_eq!(f.unread, [a]);
    }

    #[test]
    fn notifications_show_text_without_markdown() {
        let body = "## 更新\n\n- 间距增加 **14 px**，保留 [设置](https://example.org)。\n- `Nofish.exe` 和 *图标*";
        assert_eq!(
            notification_text(body, 2400),
            "更新 间距增加 14 px，保留 设置。 Nofish.exe 和 图标"
        );
        assert_eq!(notification_text("**123456**", 4), "1234…");
        assert_eq!(
            notification_text(r"2 * 3 = 6，`D:\Projects\test_app`，C# 和 #123", 80),
            r"2 * 3 = 6，D:\Projects\test_app，C# 和 #123"
        );
        let sample=br#"{"type":"event_msg","payload":{"type":"task_complete","last_agent_message":"**14 px**"}}"#;
        assert_eq!(parse(sample, Card::default()).unwrap().body, "14 px");
    }
    #[test]
    fn only_new_replies_pop_up() {
        let mut feed = Feed::default();
        let mut row = Card {
            id: "a".into(),
            body: "旧消息".into(),
            when: now(),
            ..Default::default()
        };
        feed.update(vec![row.clone()], None);
        assert!(feed.pending.is_none());
        assert!(!feed.has_unread());
        row.active = true;
        feed.update(vec![row.clone()], None);
        assert!(feed.pending.is_none());
        row.active = false;
        row.body = "新回复".into();
        feed.update(vec![row.clone()], None);
        assert_eq!(feed.pending.take().unwrap().body, "新回复");
        row.title = "标题变更".into();
        feed.update(vec![row.clone()], None);
        row.stopped = true;
        row.body = "已停止".into();
        feed.update(vec![row], None);
        assert!(feed.pending.is_none());
        assert_eq!(feed.unread.len(), 1);
        assert_eq!(feed.preview().unwrap().body, "新回复");
        let reply = feed.unread[0].clone();
        feed.unread.push(Card {
            wechat: true,
            ..Default::default()
        });
        feed.dismiss(|c| c == &reply);
        assert!(feed.has_unread() && feed.preview().unwrap().wechat);
        feed.dismiss(|_| true);
        assert!(!feed.has_unread());
    }
    #[test]
    fn receipts_filter_history_and_refresh_without_rewriting_the_transcript() {
        let mut feed = Feed::default();
        let cards: Vec<_> = (0..10)
            .map(|n| Card {
                id: n.to_string(),
                body: format!("reply {n}"),
                when: now() - 7200,
                ..Default::default()
            })
            .collect();
        let mut state: Receipts = cards.iter().map(|c| (c.id.clone(), None)).collect();
        state.insert("3".into(), Some("revision-1".into()));
        feed.update(cards.clone(), Some(state.clone()));
        assert_eq!(feed.unread, vec![cards[3].clone()]);
        assert!(feed.pending.is_none());
        state.insert("3".into(), None);
        feed.update(cards.clone(), Some(state.clone()));
        assert!(!feed.has_unread());
        state.insert("3".into(), Some("revision-2".into()));
        feed.update(cards.clone(), Some(state.clone()));
        feed.dismiss(|c| !c.wechat);
        assert!(!feed.has_unread());
        state.insert("4".into(), Some("revision-4".into()));
        feed.update(cards.clone(), Some(state.clone()));
        assert_eq!(feed.unread, vec![cards[4].clone()]);
        state.insert("3".into(), Some("revision-3".into()));
        feed.update(cards, Some(state));
        assert_eq!(feed.unread.len(), 2);
    }
    #[test]
    fn repeated_body_with_new_revision_refreshes_once() {
        let mut feed = Feed::default();
        let mut card = Card {
            id: "one".into(),
            body: "OK".into(),
            when: now() - 120,
            ..Default::default()
        };
        let mut state = Receipts::from([(card.id.clone(), Some("v1".into()))]);
        feed.update(vec![card.clone()], Some(state.clone()));
        assert!(feed.pending.is_none());
        card.when = now();
        state.insert(card.id.clone(), Some("v2".into()));
        feed.update(vec![card.clone()], Some(state.clone()));
        assert_eq!(feed.unread, [card.clone()]);
        assert_eq!(feed.pending.take(), Some(card.clone()));
        state.insert("other".into(), None);
        feed.update(vec![card], Some(state));
        assert!(feed.pending.is_none());
    }
    #[test]
    fn wait_for_confirmed_unread_and_remove_deleted_receipts() {
        let mut feed = Feed::default();
        let mut state = Receipts::new();
        feed.update(vec![], Some(state.clone()));
        let cards = vec![Card {
            id: "thread".into(),
            body: "reply".into(),
            when: now(),
            ..Default::default()
        }];
        feed.update(cards.clone(), Some(state.clone()));
        assert!(feed.pending.is_none() && !feed.has_unread());
        state.insert("thread".into(), Some("v1".into()));
        feed.update(cards.clone(), Some(state.clone()));
        assert_eq!(feed.pending.take(), Some(cards[0].clone()));
        assert_eq!(feed.unread, cards);
        state.clear();
        feed.update(cards, Some(state));
        assert!(!feed.has_unread());
    }
    #[test]
    #[ignore = "counts only, requires a Codex desktop database"]
    fn local_unread_count() {
        let mut index = Index::default();
        let mut feed = Feed::default();
        for _ in 0..2 {
            let (mut scanned, cards) = index.scan();
            let state = scanned.receipts.take().expect("read-only receipts");
            let expected = cards
                .iter()
                .filter(|c| !c.active && !c.stopped && matches!(state.get(&c.id), Some(Some(_))))
                .count();
            let total = cards.len();
            feed.update(cards, Some(state));
            println!(
                "scanned={total} unread={expected} displayed={}",
                feed.unread.len()
            );
            assert_eq!(feed.unread.len(), expected);
            index = scanned;
        }
    }
    #[test]
    fn partial_activity_tail_does_not_become_a_reply() {
        let sample=br#"{"type":"event_msg","payload":{"type":"agent_message","phase":"commentary","message":"running"}}
{"type":"response_item","payload":{"type":"function_call_output","output":"ignored"}}"#;
        let a = parse(
            sample,
            Card {
                when: now(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(a.active);
        assert_eq!(a.body, "running");
        let b = parse(
            br#"{"type":"response_item","payload":{"type":"function_call","name":"test"}}"#,
            Card {
                when: now(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(b.active);
        assert_eq!(b.body, "正在处理任务…");
    }
    #[test]
    fn visible_replies_only() {
        let sample=br#"{"type":"event_msg","payload":{"type":"task_started"}}
{"type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"visible"}]}}
{"type":"response_item","payload":{"type":"function_call_output","output":"ignored"}}"#;
        let a = parse(
            sample,
            Card {
                when: now(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(a.active);
        assert_eq!(a.body, "visible");
        let done=br#"{"type":"event_msg","payload":{"type":"task_complete","last_agent_message":"done"}}"#;
        assert_eq!(parse(done, Card::default()).unwrap().body, "done");
    }
    #[test]
    fn session_notifications_rearm_and_do_not_rescan_idle_directories() {
        let dir = std::env::temp_dir().join(format!("nf-watch-{}", std::process::id()));
        let nested = dir.join("2026/01/01");
        fs::create_dir_all(&nested).unwrap();
        let watch = Changes::watch(&dir).unwrap();
        assert_eq!(watch.take(), Some(false));
        let file = nested.join("rollout-test.jsonl");
        for data in ["start", "updated"] {
            fs::write(&file, data).unwrap();
            let start = Instant::now();
            while watch.take() != Some(true) {
                assert!(start.elapsed().as_secs() < 3);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        drop(watch);
        let mut feed = Feed {
            watch: Changes::watch(&dir),
            data_dir: Some(dir.clone()),
            last_scan: Some(Instant::now() - std::time::Duration::from_secs(6)),
            ..Default::default()
        };
        feed.request(false, &dir);
        assert!(feed.job.is_none());
        feed.pause();
        assert!(feed.watch.is_none() && feed.last_scan.is_none());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn local_check() {
        if std::env::var_os("NF_LOCAL_CHECK").is_some() {
            let (index, cards) = Index::default().scan();
            println!(
                "sessions {} named {}",
                cards.len(),
                cards.iter().filter(|c| c.title != "Codex 会话").count()
            );
            assert!(!cards.is_empty());
            let (_, again) = index.scan();
            assert!(!again.is_empty());
        }
    }
}
