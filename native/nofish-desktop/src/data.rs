use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

pub fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn number(v: &Value, d: f64) -> f64 {
    v.as_f64().unwrap_or(d)
}
const SYSTEM_ITEMS: [(&str, &str); 3] = [
    ("此电脑", "shell:MyComputerFolder"),
    ("回收站", "shell:RecycleBinFolder"),
    ("控制面板", "shell:ControlPanelFolder"),
];
pub(crate) fn seed_computer(f: &mut Value) {
    if f["style"] != "Computer" || f["systemItemsInitialized"] == true {
        return;
    }
    if f["items"].is_null() {
        f["items"] = json!([])
    }
    let Some(items) = f["items"].as_array_mut() else {
        return;
    };
    for (name, target) in SYSTEM_ITEMS {
        if !items.iter().any(|item| {
            let source = text(&item["source"]);
            source.eq_ignore_ascii_case(target)
                || Path::new(source).file_stem().and_then(OsStr::to_str) == Some(name)
                || (name == "控制面板" && source.to_ascii_lowercase().ends_with("\\control.exe"))
        }) {
            items.push(json!({"source":target}));
        }
    }
    f["systemItemsInitialized"] = json!(true);
}
pub fn display(s: &str) -> String {
    if let Some((title, _)) = SYSTEM_ITEMS
        .iter()
        .find(|(_, target)| s.eq_ignore_ascii_case(target))
    {
        return (*title).to_owned();
    }
    let p = Path::new(s);
    let label = if p.is_dir() {
        p.file_name()
    } else {
        p.file_stem()
    };
    label.and_then(|s| s.to_str()).unwrap_or(s).to_owned()
}
#[derive(Clone, Debug, Default)]
pub struct App {
    pub id: String,
    pub title: String,
    pub target: String,
    pub args: String,
    pub cwd: String,
    pub icon: String,
    pub missing: bool,
    pub directory: bool,
    pub aliases: Vec<String>,
}
impl App {
    // Directory enumeration already supplied the type. Avoid a second stat per row.
    pub fn entry(path: &str, title: &str, directory: bool) -> Self {
        Self {
            target: path.into(),
            title: title.into(),
            directory,
            ..Default::default()
        }
    }
    pub fn path(s: &str) -> Self {
        Self {
            target: s.into(),
            title: display(s),
            icon: s.into(),
            ..Default::default()
        }
    }
    fn parse(v: &Value) -> Self {
        let get = |k: &str| text(&v[k]).to_owned();
        let mut a = Self {
            id: get("id"),
            title: get("displayName"),
            target: get("target"),
            args: get("arguments"),
            cwd: get("workingDirectory"),
            icon: get("iconSource"),
            directory: false,
            missing: v["isTargetMissing"] == true,
            aliases: list(&v["searchAliases"])
                .iter()
                .map(|s| text(s).to_lowercase())
                .collect(),
        };
        if a.icon.is_empty() {
            a.icon = a.target.clone();
        }
        a
    }
    pub fn cache(&self, root: &Path) -> PathBuf {
        let name = self.icon.trim().to_lowercase();
        let v = if name.ends_with(".lnk") || name.ends_with("devmgmt.msc") {
            "shortcut-v7"
        } else {
            "icon-high-resolution-v5"
        };
        let hash = Sha256::digest(format!("{v}\0{name}"));
        root.join("icons").join(format!(
            "{:x}.png",
            u128::from_be_bytes(hash[..16].try_into().unwrap())
        ))
    }
}
// Preserve indirect and legacy references (including IDs used as object keys).
fn strings(value: &Value) -> HashSet<&str> {
    fn collect<'a>(value: &'a Value, out: &mut HashSet<&'a str>) {
        match value {
            Value::String(s) => {
                out.insert(s);
            }
            Value::Array(items) => {
                for item in items {
                    collect(item, out);
                }
            }
            Value::Object(map) => {
                for (key, item) in map {
                    out.insert(key);
                    collect(item, out);
                }
            }
            _ => {}
        }
    }
    let mut out = HashSet::new();
    collect(value, &mut out);
    out
}

// Keep ranking inputs alongside the application. No filesystem, transliteration
// or app reconstruction in the per-keystroke loop.
pub(super) struct SearchApp {
    app: App,
    name: Vec<u16>,
    full: Vec<u16>,
    short: Vec<u16>,
}
impl SearchApp {
    pub fn index(apps: Vec<App>) -> Vec<Self> {
        apps.into_iter()
            .filter_map(|app| {
                let ext = Path::new(&app.target).extension()?;
                if !(ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("lnk")) {
                    return None;
                }
                let name = app.title.to_lowercase();
                let (full, short) = pinyin(&name);
                Some(Self {
                    app,
                    name: name.encode_utf16().collect(),
                    full: full.encode_utf16().collect(),
                    short: short.encode_utf16().collect(),
                })
            })
            .collect()
    }
}

pub struct Data {
    pub root: PathBuf,
    pub settings: Value,
    pub apps: Value,
    pub layout: Value,
    pub pins: Value,
    pub(super) catalog: Vec<SearchApp>,
    local: std::cell::OnceCell<Vec<SearchApp>>,
    pub wallpaper: std::cell::RefCell<wallpaper::Cache>,
}
fn initial() -> [(&'static str, Value); 4] {
    let folders = [
        ("电脑", "Computer", "Line"),
        ("开发", "Development", "Solid"),
        ("调试", "Debugging", "Line"),
        ("文件", "Files", "Solid"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, style, variant))| {
        json!({"id":format!("{:032x}",i+1),
            "name":name,"style":style,"iconVariant":variant,"iconSize":48,
            "items":[],"directories":[]})
    })
    .collect::<Vec<_>>();
    let settings = json!({
        "dock":{"folders":folders,"showLauncherEntry":true,"showStatusBar":true,
            "statusBarSecondaryItems":["performance"],"placement":"BottomCenter",
            "disableTaskbar":false,"taskbarMode":false,"leftAppBar":false,"taskbarWithCards":false},
        "appearance":{"interfaceFont":"OPPO Sans 4.0",
            "dockGlassMaterial":"FrostedGlass","dockGlassTransparency":1.0,
            "launcherGlassMaterial":"AndroidLiquidGlass","launcherGlassTransparency":0.4,
            "controlCenterGlassMaterial":"FrostedGlass","controlCenterGlassTransparency":0.5,
            "islandGlassMaterial":"PureBlack","islandOpenGlassMaterial":"FrostedGlass",
            "islandOpenGlassTransparency":0.35},
        "launcher":{"useLauncherForWindowsKey":false,"rows":5,"columns":7},
        "island":{"enabled":true}
    });
    [
        ("settings.json", settings),
        ("apps.json", json!({"items":[]})),
        ("dock-layout.json", json!({"pinnedItemIds":[]})),
        (
            "launcher-layout.json",
            json!({"schemaVersion":2,"pages":[]}),
        ),
    ]
}

fn read(root: &Path, file: &str) -> io::Result<Value> {
    let f = fs::read(root.join(file))?;
    serde_json::from_slice(f.strip_prefix(&[239, 187, 191]).unwrap_or(&f))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}
fn save(root: &Path, file: &str, v: &Value) -> io::Result<()> {
    atomic_write(root, file, |f| {
        serde_json::to_writer_pretty(f, v)?;
        Ok(())
    })
}
fn valid(file: &str, v: &Value) -> bool {
    match file {
        "apps.json" => v["items"]
            .as_array()
            .is_some_and(|items| items.iter().all(|i| i["id"].is_string())),
        "launcher-layout.json" => v["pages"]
            .as_array()
            .is_some_and(|pages| pages.iter().all(|p| p["slots"].is_array())),
        "dock-layout.json" => v["pinnedItemIds"]
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string)),
        "settings.json" => {
            v["dock"].is_object()
                && ["appearance", "island", "launcher"]
                    .iter()
                    .all(|&k| v[k].is_null() || v[k].is_object())
                && (v["dock"]["folders"].is_null()
                    || v["dock"]["folders"].as_array().is_some_and(|folders| {
                        folders.iter().all(|f| {
                            f.is_object()
                                && ["items", "directories"]
                                    .iter()
                                    .all(|&k| f[k].is_null() || f[k].is_array())
                        })
                    }))
        }
        _ => false,
    }
}
fn candidate(dir: &Path, name: &str, kind: &str) -> io::Result<Option<Value>> {
    match read(dir, name) {
        Ok(v) => Ok(valid(kind, &v).then_some(v)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidData
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}
fn mirror(root: &Path, file: &str, v: &Value) {
    let dir = root.join("recovery");
    if fs::create_dir_all(&dir)
        .and_then(|_| save(&dir, file, v))
        .is_err()
    {
        diagnostics::event("snapshot-failed", 0);
    }
}
fn recover(root: &Path, file: &str, loaded: Option<&Value>) -> io::Result<Value> {
    let dir = root.join("recovery");
    if let Some(v) = candidate(root, file, file)? {
        if loaded.is_none() && read(&dir, file).ok().as_ref() != Some(&v) {
            mirror(root, file, &v);
        }
        return Ok(v);
    }
    let existing = root.join(file);
    let damaged = existing.try_exists()?;
    if damaged {
        // Never replace a damaged document unless its original bytes are preserved.
        fs::create_dir_all(&dir)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut src = fs::File::open(&existing)?;
        let mut dst = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(dir.join(format!("{file}.{stamp}.corrupt")))?;
        io::copy(&mut src, &mut dst)?;
        dst.sync_all()?;
    }
    let (value, source) = if let Some(v) = loaded {
        (v.clone(), 4)
    } else if let Some(v) = candidate(&dir, file, file)? {
        (v, 1)
    } else if let Some(v) = candidate(root, &format!("{file}.bak"), file)? {
        (v, 2)
    } else {
        let (_, v) = initial()
            .into_iter()
            .find(|(name, _)| *name == file)
            .ok_or_else(|| io::Error::other("未知配置"))?;
        (v, 3)
    };
    save(root, file, &value)?;
    if source != 1 {
        mirror(root, file, &value);
    }
    if damaged || source != 3 {
        diagnostics::event("config-recovered", source);
    }
    Ok(value)
}
pub fn atomic_write(
    root: &Path,
    file: &str,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    static TEMP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = root.join(format!(
        ".{file}.{}.{}.tmp",
        std::process::id(),
        TEMP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let r = (|| {
        write(&mut f)?;
        f.sync_all()?;
        drop(f);
        if unsafe {
            MoveFileExW(
                wide(tmp.as_os_str()).as_ptr(),
                wide(root.join(file).as_os_str()).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();
    if r.is_err() {
        let _ = fs::remove_file(tmp);
    }
    r
}
impl Data {
    pub fn load(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        let mut settings = recover(&root, "settings.json", None)?;
        if let Some(folders) = settings["dock"]
            .get_mut("folders")
            .and_then(Value::as_array_mut)
        {
            let mut changed = false;
            for f in folders {
                if f["style"] == "Computer" && f["systemItemsInitialized"] != true {
                    seed_computer(f);
                    changed = true;
                }
            }
            if changed {
                save(&root, "settings.json", &settings)?;
                mirror(&root, "settings.json", &settings);
            }
        }
        let apps = recover(&root, "apps.json", None)?;
        let layout = recover(&root, "launcher-layout.json", None)?;
        let pins = recover(&root, "dock-layout.json", None)?;
        Ok(Self {
            root,
            apps,
            settings,
            layout,
            pins,
            catalog: vec![],
            local: Default::default(),
            wallpaper: Default::default(),
        })
    }
    pub fn dock(&self) -> &Value {
        &self.settings["dock"]
    }
    pub fn folders(&self) -> &[Value] {
        list(&self.dock()["folders"])
    }
    pub fn item(&self, id: &str) -> Option<App> {
        list(&self.apps["items"])
            .iter()
            .find(|v| v["id"] == id)
            .map(App::parse)
    }
    pub fn pinned(&self) -> Vec<App> {
        list(&self.pins["pinnedItemIds"])
            .iter()
            .filter_map(|v| self.item(text(v)))
            .collect()
    }
    pub fn launcher(&self) -> Vec<App> {
        list(&self.layout["pages"])
            .iter()
            .flat_map(|p| list(&p["slots"]))
            .filter_map(|v| self.item(text(&v["itemId"])))
            .collect()
    }
    pub fn folder(&self, n: usize) -> Vec<App> {
        let f = &self.folders()[n];
        if f["style"] == "Files" {
            list(&f["directories"])
                .iter()
                .map(|v| App::entry(text(v), text(v), true))
                .collect()
        } else {
            list(&f["items"])
                .iter()
                .filter_map(|v| {
                    let mut app = App::path(text(&v["source"]));
                    if app.target.is_empty() {
                        return None;
                    }
                    if let Some(a) = self.item(&app.target) {
                        app = a;
                    }
                    Some(app)
                })
                .collect()
        }
    }
    pub fn search(&self, q: &str) -> Vec<App> {
        if q.trim().is_empty() {
            return self.launcher();
        }
        let local = self.local.get_or_init(|| SearchApp::index(self.launcher()));
        let query = q.trim().to_lowercase();
        let needle: Vec<_> = query.encode_utf16().collect();
        let mut seen = HashSet::new();
        let mut hits = Vec::new();
        for (i, key) in local.iter().chain(&self.catalog).enumerate() {
            let app = &key.app;
            let mut k = rt::rank(&needle, &key.name, &key.full, &key.short);
            if k < 0 && app.aliases.iter().any(|s| s.contains(&query)) {
                k = 5;
            }
            if k < 0 || (i >= local.len() && seen.contains(&key.name)) {
                continue;
            }
            if !app.missing {
                seen.insert(&key.name);
            }
            hits.push((k, app.missing, app));
        }
        hits.sort_by_key(|x| (x.0, x.1));
        hits.into_iter().map(|x| x.2.clone()).collect()
    }
    pub fn edit(&mut self, file: &str, change: impl FnOnce(&mut Value)) -> io::Result<()> {
        let slot = match file {
            "apps.json" => &mut self.apps,
            "settings.json" => &mut self.settings,
            "launcher-layout.json" => &mut self.layout,
            "dock-layout.json" => &mut self.pins,
            _ => return Err(io::Error::other("未知配置")),
        };
        if recover(&self.root, file, Some(slot))? != *slot {
            return Err(io::Error::other("配置已被其他程序修改，请重新加载"));
        }
        let mut next = slot.clone();
        change(&mut next);
        if next != *slot {
            let check_refs = match file {
                "settings.json" => slot["dock"]["folders"] != next["dock"]["folders"],
                "apps.json" => false,
                _ => true,
            };
            if !valid(file, &next) {
                return Err(io::Error::other("配置结构无效，已保留原文件"));
            }
            save(&self.root, file, &next)?;
            mirror(&self.root, file, &next);
            let old = std::mem::replace(slot, next);
            if matches!(file, "apps.json" | "launcher-layout.json") {
                self.local.take();
            }
            if check_refs {
                self.release_entries(&old)?;
            }
        }
        Ok(())
    }
    // Called after committing a layout edit. Only release records that were
    // referenced before this edit. Never remove the target file or shortcut.
    fn release_entries(&mut self, old: &Value) -> io::Result<()> {
        let old_refs = strings(old);
        let mut unused: HashSet<String> = list(&self.apps["items"])
            .iter()
            .filter_map(|app| app["id"].as_str())
            .filter(|id| !id.is_empty() && old_refs.contains(id))
            .map(str::to_owned)
            .collect();
        let configs = [
            ("settings.json", &self.settings),
            ("launcher-layout.json", &self.layout),
            ("dock-layout.json", &self.pins),
        ];
        for (_, cfg) in configs {
            if unused.is_empty() {
                return Ok(());
            }
            for id in strings(cfg) {
                unused.remove(id);
            }
        }
        if unused.is_empty() {
            return Ok(());
        }
        // If another instance edited a layout, defer cleanup rather than
        // removing a record referenced by the new version.
        for (file, cfg) in configs {
            if read(&self.root, file)? != *cfg {
                return Ok(());
            }
        }
        self.edit("apps.json", |apps| {
            apps["items"]
                .as_array_mut()
                .unwrap()
                .retain(|a| !unused.contains(text(&a["id"])));
        })
    }
    pub fn shows_performance(&self) -> bool {
        let dock = self.dock();
        dock["showStatusBar"] != false
            && list(&dock["statusBarSecondaryItems"])
                .iter()
                .any(|v| v == "performance")
    }
    pub fn add(&mut self, folder: Option<usize>, paths: &[String], pin: bool) -> io::Result<()> {
        if let Some(n) = folder {
            let dirs = self.folders()[n]["style"] == "Files";
            return self.edit("settings.json", |v| {
                let f = &mut v["dock"]["folders"][n];
                let Some(a) = f[if dirs { "directories" } else { "items" }].as_array_mut() else {
                    return;
                };
                for s in paths {
                    if dirs && !Path::new(s).is_dir() {
                        continue;
                    }
                    if !a
                        .iter()
                        .any(|x| text(if dirs { x } else { &x["source"] }).eq_ignore_ascii_case(s))
                    {
                        a.push(if dirs { json!(s) } else { json!({"source":s}) });
                    }
                }
            });
        }
        let mut known: HashMap<_, _> = list(&self.apps["items"])
            .iter()
            .map(|v| (text(&v["target"]).to_lowercase(), text(&v["id"]).to_owned()))
            .collect();
        let mut placed: HashSet<String> = if pin {
            list(&self.pins["pinnedItemIds"])
                .iter()
                .map(|v| text(v).to_owned())
                .collect()
        } else {
            list(&self.layout["pages"])
                .iter()
                .flat_map(|p| list(&p["slots"]))
                .map(|slot| text(&slot["itemId"]).to_owned())
                .collect()
        };
        let mut records = vec![];
        let mut ids = vec![];
        for s in paths.iter().filter(|s| !s.is_empty()) {
            let key = s.to_lowercase();
            let id = known.entry(key.clone()).or_default();
            if id.is_empty() {
                let digest = Sha256::digest(&key);
                *id = format!(
                    "{:032x}",
                    u128::from_be_bytes(digest[..16].try_into().unwrap())
                );
                let kind = if Path::new(s).is_dir() {
                    "Folder"
                } else if key.ends_with(".lnk") {
                    "Shortcut"
                } else if key.ends_with(".exe") {
                    "Program"
                } else {
                    "File"
                };
                records.push(json!({"id":*id,"displayName":display(s),"target":s,"iconSource":s,"kind":kind,"searchAliases":[],"isTargetMissing":false}));
            }
            if placed.insert(id.clone()) {
                ids.push(id.clone());
            }
        }
        let (file, layout) = if pin {
            ("dock-layout.json", &self.pins)
        } else {
            ("launcher-layout.json", &self.layout)
        };
        if !records.is_empty() {
            // Check both documents before publishing new records. Commit records
            // first so interrupted writes cannot leave dangling layout IDs.
            if !ids.is_empty() && recover(&self.root, file, Some(layout))? != *layout {
                return Err(io::Error::other("配置已被其他程序修改，请重新加载"));
            }
            self.edit("apps.json", |v| {
                v["items"].as_array_mut().unwrap().extend(records)
            })?;
        }
        if ids.is_empty() {
            return Ok(());
        }
        let cap = (number(&self.settings["launcher"]["rows"], 5.)
            * number(&self.settings["launcher"]["columns"], 7.)) as usize;
        self.edit(file, |v| {
            if pin {
                v["pinnedItemIds"]
                    .as_array_mut()
                    .unwrap()
                    .extend(ids.into_iter().map(Value::String));
                return;
            }
            let pages = v["pages"].as_array_mut().unwrap();
            for id in ids {
                if pages
                    .last()
                    .is_none_or(|p| !p["slots"].is_array() || list(&p["slots"]).len() >= cap)
                {
                    pages.push(json!({"id":format!("page-{id}"),"slots":[]}));
                }
                pages.last_mut().unwrap()["slots"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"kind":"App","itemId":id}));
            }
        })
    }
    pub fn rearrange(
        &mut self,
        folder: Option<usize>,
        app: &App,
        to: Option<usize>,
        pin: bool,
    ) -> io::Result<()> {
        let apply = |arr: &mut Vec<Value>, index: usize| {
            let slot = arr.remove(index);
            if let Some(at) = to {
                arr.insert(at.min(arr.len()), slot);
            }
        };
        if pin {
            return self.edit("dock-layout.json", |v| {
                let a = v["pinnedItemIds"].as_array_mut().unwrap();
                if let Some(i) = a.iter().position(|x| *x == app.id) {
                    apply(a, i);
                }
            });
        }
        if let Some(n) = folder {
            return self.edit("settings.json", |v| {
                let f = &mut v["dock"]["folders"][n];
                let dirs = f["style"] == "Files";
                if let Some(a) = f[if dirs { "directories" } else { "items" }].as_array_mut()
                    && let Some(i) = a.iter().position(|x| {
                        if dirs {
                            *x == app.target
                        } else {
                            x["source"] == app.target
                                || (!app.id.is_empty() && x["source"] == app.id)
                        }
                    })
                {
                    apply(a, i);
                }
            });
        }
        self.edit("launcher-layout.json", |v| {
            let pages = v["pages"].as_array_mut().unwrap();
            let mut slots: Vec<_> = pages
                .iter()
                .enumerate()
                .flat_map(|(i, p)| {
                    list(&p["slots"])
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| v["kind"] == "App")
                        .map(move |(j, v)| (i, j, v.clone()))
                })
                .collect();
            if let Some(i) = slots.iter().position(|(_, _, v)| v["itemId"] == app.id) {
                if to.is_some() {
                    let mut values = slots.iter().map(|s| s.2.clone()).collect::<Vec<_>>();
                    apply(&mut values, i);
                    for ((p, j, _), val) in slots.drain(..).zip(values) {
                        pages[p]["slots"][j] = val;
                    }
                } else {
                    let (p, j, _) = slots[i];
                    pages[p]["slots"].as_array_mut().unwrap().remove(j);
                }
            }
        })
    }
}

pub(super) fn pinyin(s: &str) -> (String, String) {
    static MAP: std::sync::OnceLock<HashMap<char, &'static str>> = std::sync::OnceLock::new();
    let map = MAP.get_or_init(|| {
        include_str!("../assets/unihan-mandarin-17.txt")
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once('\t')?;
                Some((
                    char::from_u32(u32::from_str_radix(k.strip_prefix("U+")?, 16).ok()?)?,
                    v,
                ))
            })
            .collect()
    });
    let (mut full, mut start) = (String::new(), String::new());
    for c in s.chars() {
        if let Some(r) = map.get(&c) {
            full.push_str(r);
            if let Some(c) = r.chars().next() {
                start.push(c);
            }
        } else if c.is_alphanumeric() {
            full.push(c);
            start.push(c);
        }
    }
    (full, start)
}
pub fn installed() -> Vec<App> {
    fn scan(path: &Path, l: usize, a: &mut Vec<App>) {
        if l > 9 {
            return;
        }
        if let Ok(entries) = fs::read_dir(path) {
            for e in entries.flatten() {
                let Ok(ty) = e.file_type() else {
                    continue;
                };
                if ty.is_dir() {
                    use std::os::windows::fs::MetadataExt;
                    if e.metadata().is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
                        continue;
                    }
                    scan(&e.path(), l + 1, a);
                } else if e
                    .path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
                {
                    let p = e.path();
                    let s = p.to_string_lossy();
                    a.push(App::path(&s));
                }
            }
        }
    }
    let mut apps = vec![];
    for key in ["ProgramData", "APPDATA"] {
        if let Some(base) = std::env::var_os(key) {
            scan(
                &PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs"),
                0,
                &mut apps,
            );
        }
    }
    apps.sort_by(|a, b| a.title.cmp(&b.title));
    apps
}
