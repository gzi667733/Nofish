//! 启动台与软件分类共用第一次生成的链接，勾选状态仅属于本次打开的表格。
use super::*;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
mod scan;
mod table;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Open,
    Back,
    Row(usize),
    SelectAll,
    Apply,
    Retry,
}

struct Row {
    app: App,
    key: String,
    path: String,
    search: String,
}
impl Row {
    fn new(mut app: App, path: &Path) -> Self {
        // 启动时保留原快捷方式，显示时使用真实程序图标。
        app.icon = path.to_string_lossy().into_owned();
        let title = app.title.to_lowercase();
        let (full, abbr) = pinyin(&title);
        let key = scan::key(path);
        let search = format!("{title}\n{full}\n{abbr}\n{key}");
        Self {
            app,
            key,
            search,
            path: path.to_string_lossy().into_owned(),
        }
    }
}
struct Output {
    rows: Vec<Row>,
    resolved: HashMap<String, String>,
}
// 只收集当前布局中实际使用的入口。未放置的应用记录和文件映射不计入。
struct Place {
    page: Option<Page>,
    name: String,
    targets: Vec<String>,
}
fn places(data: &Data) -> Vec<Place> {
    let mut out = vec![
        Place {
            page: Some(Launcher),
            name: "启动台".into(),
            targets: data.launcher().into_iter().map(|a| a.target).collect(),
        },
        Place {
            page: None,
            name: "Console".into(),
            targets: data.pinned().into_iter().map(|a| a.target).collect(),
        },
    ];
    for (i, f) in data.folders().iter().enumerate() {
        if f["style"] == "Files" {
            continue;
        }
        let targets = list(&f["items"])
            .iter()
            .map(|item| {
                let src = text(&item["source"]);
                data.item(src).map_or_else(|| src.to_owned(), |a| a.target)
            })
            .collect();
        out.push(Place {
            page: Some(Folder(i)),
            name: text(&f["name"]).to_owned(),
            targets,
        });
    }
    out
}
#[derive(Default)]
pub struct Picker {
    source: Page,
    loading: Option<Request<Result<Output, String>>>,
    progress: Arc<AtomicUsize>,
    rows: Vec<Row>,
    visible: Vec<usize>,
    chosen: HashSet<usize>,
    existing: HashSet<usize>,
    elsewhere: HashMap<usize, Vec<String>>,
    error: String,
}
impl Picker {
    pub fn close(&mut self) {
        let loading = self.loading.take();
        let progress = self.progress.clone();
        *self = Self {
            loading,
            progress,
            ..Default::default()
        };
    }
    fn choose(&mut self, op: Op) {
        match op {
            Op::Row(i) if i < self.rows.len() && !self.existing.contains(&i) => {
                if !self.chosen.insert(i) {
                    self.chosen.remove(&i);
                }
            }
            Op::SelectAll => {
                let all = self
                    .visible
                    .iter()
                    .all(|i| self.existing.contains(i) || self.chosen.contains(i));
                for &i in &self.visible {
                    if !self.existing.contains(&i) {
                        if all {
                            self.chosen.remove(&i);
                        } else {
                            self.chosen.insert(i);
                        }
                    }
                }
            }
            _ => (),
        }
    }
    fn filter(&mut self, q: &str) {
        let q = q.trim().to_lowercase();
        self.visible = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| row.search.contains(&q).then_some(i))
            .collect()
    }
    fn receive(&mut self, result: Output, placed: Vec<Place>) {
        self.rows = result.rows;
        self.existing.clear();
        self.elsewhere.clear();
        // 同一软件可出现在多个位置，只锁定当前目的地的重复项。
        let mut lookup = HashMap::new();
        for (i, row) in self.rows.iter().enumerate() {
            lookup.insert(row.key.clone(), i);
            lookup.insert(row.app.target.to_lowercase(), i);
        }
        for place in placed {
            let mut matched = HashSet::new();
            for path in place.targets {
                let row = result
                    .resolved
                    .get(&path)
                    .and_then(|key| lookup.get(key))
                    .or_else(|| lookup.get(&path.to_lowercase()));
                let Some(&i) = row else { continue };
                if !matched.insert(i) {
                    continue;
                }
                if place.page == Some(self.source) {
                    self.existing.insert(i);
                } else {
                    self.elsewhere
                        .entry(i)
                        .or_default()
                        .push(place.name.clone());
                }
            }
        }
    }
    fn status(&self, i: usize) -> Option<String> {
        if self.existing.contains(&i) {
            return Some("已添加".into());
        }
        let names = self.elsewhere.get(&i)?;
        if names.len() == 1 {
            let name = &names[0];
            let short = if name.chars().count() > 7 {
                format!("{}…", name.chars().take(6).collect::<String>())
            } else {
                name.clone()
            };
            Some(format!("已添加 · {short}"))
        } else {
            Some(format!("已添加 · {} 处", names.len()))
        }
    }
}
impl Desk {
    fn quick_start(&mut self) {
        if self.picker.loading.is_some() {
            return;
        }
        self.picker.error.clear();
        let Ok(exe) = std::env::current_exe() else {
            self.picker.error = "无法确定 Nofish 所在目录".into();
            return;
        };
        let dir = if self.isolated {
            self.data.root.join("Shortcuts")
        } else {
            exe.with_file_name("Shortcuts")
        };
        self.picker.progress = Arc::default();
        // 旧目录曾包含内部组件，不能直接作为新版候选表。
        let dir = dir.join("Applications");
        let progress = self.picker.progress.clone();
        let existing = places(&self.data)
            .into_iter()
            .flat_map(|p| p.targets)
            .collect();
        match Request::start(self.main, QUICK_DONE, "quick-add", None, move |_| {
            scan::run(dir, progress, existing)
        }) {
            Ok(job) => self.picker.loading = Some(job),
            Err(e) => self.picker.error = e.to_string(),
        }
    }
    pub fn quick_reply(&mut self) {
        let Some(reply) = Request::poll(&mut self.picker.loading) else {
            if self.picker.loading.is_some() && self.page == Quick {
                self.redraw()
            }
            return;
        };
        if self.page != Quick {
            return;
        }
        match reply.and_then(|r| r) {
            Ok(output) => self.picker.receive(output, places(&self.data)),
            Err(e) => self.picker.error = e,
        }
        self.filter_quick();
    }
    pub fn filter_quick(&mut self) {
        self.picker.filter(&self.query);
        self.index = 0;
        self.redraw()
    }
    pub fn quick_page(&mut self, next: bool) {
        let last = self
            .picker
            .visible
            .len()
            .div_ceil(self.cap.max(1))
            .saturating_sub(1);
        self.index = if next {
            (self.index + 1).min(last)
        } else {
            self.index.saturating_sub(1)
        };
        self.redraw()
    }
    pub fn pick_app(&mut self, op: Op) {
        if op == Op::Open && self.app_grid() {
            self.picker.source = self.page;
            self.quick_start();
            self.show(Quick);
            return;
        }
        if self.page != Quick {
            return;
        }
        let to = self.picker.source;
        match op {
            Op::Back => return self.show(to),
            Op::Retry => self.quick_start(),
            Op::Apply => {
                if self.picker.chosen.is_empty() {
                    return;
                }
                let paths = self
                    .picker
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.picker.chosen.contains(i))
                    .map(|(_, r)| r.app.target.clone())
                    .collect::<Vec<_>>();
                let folder = match to {
                    Folder(n)
                        if self
                            .data
                            .folders()
                            .get(n)
                            .is_some_and(|f| f["style"] != "Files") =>
                    {
                        Some(n)
                    }
                    Launcher => None,
                    _ => return,
                };
                if let Err(e) = self.data.add(folder, &paths, false) {
                    message(self.pop, &e.to_string());
                    return;
                }
                self.reusable = false;
                self.show(to);
                self.redraw_bar();
                return;
            }
            _ => self.picker.choose(op),
        }
        self.redraw();
    }
}
