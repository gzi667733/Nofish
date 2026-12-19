//! 只使用 Windows 和用户明确提供的应用入口。禁止递归收集安装目录中的 EXE。
use super::*;
use crate::files::shortcut;
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::atomic::Ordering,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
mod registered;

const READY: &str = ".nofish-ready";
pub(super) fn eligible(title: &str, path: &Path, args: &str) -> bool {
    let title = title.trim().to_lowercase();
    let Some(stem) = path.file_stem().and_then(OsStr::to_str) else {
        return false;
    };
    let name = stem.to_ascii_lowercase();
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '_'));
    if title.is_empty()
        || !name.chars().any(char::is_alphabetic)
        || !title.chars().any(char::is_alphabetic)
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        || matches!(
            base,
            "python"
                | "pythonw"
                | "py"
                | "pip"
                | "java"
                | "javaw"
                | "node"
                | "dotnet"
                | "ruby"
                | "php"
                | "cmd"
                | "powershell"
                | "rundll"
                | "regsvr"
                | "conhost"
                | "wscript"
                | "cscript"
                | "msiexec"
                | "mshta"
                | "explorer"
                | "control"
                | "nofish"
                | "7zg"
                | "7za"
                | "7z"
                | "7zr"
                | "7zsfx"
                | "update"
                | "installer"
                | "install"
                | "repair"
                | "uninstaller"
                | "cefsharp.browsersubprocess"
                | "msedgewebview"
                | "winver"
                | "hipslog"
                | "mysql_configurator"
                | "userlayout"
                | "appcertui"
                | "silverlight.configuration"
        )
    {
        return false;
    }
    if [
        "卸载",
        "安装包",
        "安装程序",
        "驱动",
        "更新程序",
        "运行库",
        "配置工具",
        "帮助文档",
        "自述文件",
        "诊断工具",
        "uninstall ",
        "driver",
        " redistributable",
        " runtime",
        "installer",
        " sdk",
        "debugger",
        "readme",
        "documentation",
        "command line client",
        "configurator",
        "release notes",
        "0install",
        "webview2",
    ]
    .iter()
    .any(|k| title.contains(k))
        && title != "geek uninstaller"
    {
        return false;
    }
    if [
        "unins",
        "setup",
        "crash",
        "vc_redist",
        "vcredist",
        "dotnet-runtime",
        "windowsdesktop-runtime",
        "python-",
        "driver",
        "dpinst",
        "adb.",
        "vstoinstaller",
        "dxsetup",
        "winsdksetup",
        "python3.",
    ]
    .iter()
    .any(|k| name.starts_with(k))
        || [
            "driver",
            "setup",
            "uninstall",
            "installer",
            "crashreporter",
            "crashhandler",
            "updater",
            "_update",
            "_agent",
            "_proxy",
            "_broker",
            "_worker",
            "service",
            "renderer",
            "elevated",
            "subprocess",
        ]
        .iter()
        .any(|k| base.ends_with(k))
        || (base.ends_with("helper") && !matches!(base, "g-helper" | "ghelper"))
    {
        return false;
    }
    let args = args.to_ascii_lowercase();
    if [
        "--uninstall",
        "/uninstall",
        "-uninstall",
        "--update",
        "--squirrel",
        "/remove",
        "--remove",
        "--background",
        "--service",
    ]
    .iter()
    .any(|k| args.contains(k))
    {
        return false;
    }
    if name == "0install-win" && args.is_empty() {
        return false;
    }
    if name == "7zfm" && !title.starts_with("7-zip") {
        return false;
    }
    if path.components().any(|c| {
        let s = c.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(
            s.as_str(),
            "driver"
                | "drivers"
                | "driverstore"
                | "driverpack"
                | "redist"
                | "sdk"
                | "redistributables"
                | "temp"
                | "tmp"
                | "cache"
                | "download"
                | "package cache"
                | "node_modules"
                | "installer"
                | "installers"
                | "windows kits"
                | "windowsapps"
                | "winsxs"
                | "syswow64"
                | "webview2"
                | "edgewebview"
                | "microsoft.net"
                | "systemapps"
                | "dotnet"
                | "crashdumps"
                | ".venv"
        ) || s.starts_with("nofish-backup-")
    }) {
        return false;
    }
    true
}
fn gui(path: &Path) -> io::Result<bool> {
    // 仅读取 PE 头，不加载模块、不启动候选程序。
    let mut file = fs::File::open(path)?;
    let mut dos = [0; 64];
    file.read_exact(&mut dos)?;
    if &dos[..2] != b"MZ" {
        return Ok(false);
    }
    let offset = u32::from_le_bytes(dos[60..64].try_into().unwrap());
    if !(64..=1024 * 1024).contains(&offset) {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(offset.into()))?;
    let mut pe = [0; 94];
    file.read_exact(&mut pe)?;
    Ok(&pe[..4] == b"PE\0\0"
        && pe[23] & 0x20 == 0
        && matches!(&pe[24..26], [11, 1] | [11, 2])
        && pe[92..94] == [2, 0])
}
pub(super) fn key(p: &Path) -> String {
    // Windows 解析快捷方式时会把 8.3 短路径还原成长路径。
    let raw = p.to_string_lossy();
    if raw.contains('~')
        && let Ok(full) = p.canonicalize()
    {
        return full
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_lowercase();
    }
    raw.trim_start_matches(r"\\?\").to_lowercase()
}

fn local(p: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| p.starts_with(root)) && !p.to_string_lossy().starts_with(r"\\")
}
fn shortcuts(folder: &Path) -> Vec<App> {
    let mut links = vec![];
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
                && entry.file_type().is_ok_and(|t| t.is_file())
            {
                links.push(App::path(&path.to_string_lossy()))
            }
        }
    }
    links.sort_by(|a, b| a.title.cmp(&b.title));
    links
}
fn candidates(dir: &Path, existing: &[String], roots: &[PathBuf]) -> Vec<App> {
    // 除了系统入口，也识别用户已用于整理应用的独立快捷方式文件夹。
    let mut folders = shortcut::desktop_folders();
    let mut refs = HashMap::new();
    for s in existing {
        let path = Path::new(s);
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            && let Some(parent) = path.parent()
            && local(parent, roots)
            && parent != dir
            && Some(parent) != dir.parent()
        {
            *refs.entry(parent.to_owned()).or_insert(0) += 1;
        }
    }
    folders.extend(refs.into_iter().filter_map(|(p, n)| (n >= 2).then_some(p)));
    folders.sort();
    folders.dedup();
    let mut apps = Vec::new();
    for folder in folders {
        if local(&folder, roots) {
            apps.extend(shortcuts(&folder))
        }
    }
    apps.extend(data::installed());
    apps.extend(registered::programs());
    apps
}
// 共用启动器的应用可有独立入口，不能让游戏链接覆盖 Steam 主程序。
pub(super) fn identity(exe: &Path, args: &str) -> String {
    let mut id = key(exe);
    let command = args.trim().to_ascii_lowercase();
    if !command.is_empty()
        && (id.ends_with(r"\0install-win.exe")
            || command.contains("-applaunch")
            || command.contains("steam://")
            || command.contains("--app-id="))
    {
        id.push('\0');
        id.push_str(&command);
    }
    id
}
fn target(s: &str) -> String {
    if !s.to_ascii_lowercase().ends_with(".lnk") {
        return key(Path::new(s));
    }
    shortcut::program(s)
        .map(|link| identity(&link.exe, &link.arguments))
        .unwrap_or_else(|| s.to_lowercase())
}
pub(super) fn collect(
    dir: &Path,
    roots: Vec<PathBuf>,
    sources: Vec<App>,
    progress: &AtomicUsize,
) -> io::Result<Vec<Row>> {
    fs::create_dir_all(dir)?;
    let marker = dir.join(READY);
    let ready = marker.is_file();
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut names = HashSet::new();
    let mut failed = 0;
    // 优先复用已生成的链接。中断后续建时也不会生成同名副本。
    let mut inputs = shortcuts(dir);
    let count = inputs.len();
    if !ready {
        inputs.extend(sources)
    }
    for (idx, app) in inputs.into_iter().enumerate() {
        let source = Path::new(&app.target);
        if !local(source, &roots) {
            continue;
        }
        let (exe, args) = if source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            let Some(link) = shortcut::program(&app.target) else {
                continue;
            };
            (link.exe, link.arguments)
        } else {
            (source.to_owned(), String::new())
        };
        if !local(&exe, &roots) || !eligible(&app.title, &exe, &args) {
            continue;
        }
        // 跳过系统维护工具和被安装器托管的引导程序。
        let file = exe
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if let Some(win) = std::env::var_os("SystemRoot")
            && exe.starts_with(win)
            && !matches!(
                file.as_str(),
                "notepad.exe"
                    | "mspaint.exe"
                    | "calc.exe"
                    | "mstsc.exe"
                    | "regedit.exe"
                    | "perfmon.exe"
                    | "taskmgr.exe"
                    | "charmap.exe"
                    | "snippingtool.exe"
                    | "msinfo32.exe"
                    | "osk.exe"
                    | "magnify.exe"
            )
        {
            continue;
        }
        let id = identity(&exe, &args);
        let caption = app.title.trim().to_lowercase();
        if seen.contains(&id) || names.contains(&caption) || !gui(&exe).unwrap_or(false) {
            continue;
        }
        let link = if idx < count {
            app
        } else {
            let Ok(created) = shortcut::create(&app, dir) else {
                failed += 1;
                continue;
            };
            progress.fetch_add(1, Ordering::Relaxed);
            App::path(&created.to_string_lossy())
        };
        let mut row = Row::new(link, &exe);
        row.key = id.clone();
        seen.insert(id);
        names.insert(caption);
        rows.push(row)
    }
    if !ready {
        if rows.is_empty() {
            return Err(io::Error::other(
                "未识别到可用的软件入口，请检查程序目录权限",
            ));
        }
        if failed > 0 {
            diagnostics::event("shortcut-skipped", failed)
        }
        fs::write(marker, b"2")?;
    }
    rows.sort_by_cached_key(|r| r.app.title.to_lowercase());
    Ok(rows)
}
pub(super) fn run(
    dir: PathBuf,
    progress: Arc<AtomicUsize>,
    existing: Vec<String>,
) -> Result<Output, String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?
    }
    let result = (|| {
        let roots: Vec<_> = file_index::drives()
            .into_iter()
            .map(|c| PathBuf::from(format!("{}:\\", c as char)))
            .collect();
        let menu = if dir.join(READY).is_file() {
            vec![]
        } else {
            candidates(&dir, &existing, &roots)
        };
        let rows = collect(&dir, roots, menu, &progress)
            .map_err(|e| format!("读取或创建快捷方式失败，{e}"))?;
        let resolved = existing
            .into_iter()
            .map(|s| {
                let k = target(&s);
                (s, k)
            })
            .collect();
        Ok(Output { rows, resolved })
    })();
    unsafe { CoUninitialize() }
    result
}
