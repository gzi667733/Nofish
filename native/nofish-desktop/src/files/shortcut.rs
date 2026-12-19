//! 从面板拖到桌面仅导出快捷方式，不移动源文件，不覆盖已有入口。
use super::*;
use std::fs::File;
use windows::core::{Interface, Result};

/// 仅读取链接元数据；保留原链接作为启动入口，避免丢失工作目录和必要参数。
pub(crate) struct ProgramLink {
    pub exe: PathBuf,
    pub icon: Option<(String, i32)>,
    pub arguments: String,
}
pub(crate) fn program(path: &str) -> Option<ProgramLink> {
    fn read(buf: &[u16]) -> String {
        String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())])
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(PCWSTR(wide(path).as_ptr()), STGM_READ).ok()?;
        let mut buf = vec![0u16; 32768];
        let exe = crate::launch::link_path(&link, &mut buf)?;
        if !exe.is_absolute()
            || !exe
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        {
            return None;
        }
        buf[0] = 0;
        link.GetArguments(&mut buf).ok()?;
        let arguments = read(&buf);
        let mut idx = 0;
        buf[0] = 0;
        let icon = if link.GetIconLocation(&mut buf, &mut idx).is_ok() && buf[0] != 0 {
            Some((read(&buf), idx))
        } else {
            None
        };
        Some(ProgramLink {
            exe,
            arguments,
            icon,
        })
    }
}

pub(crate) fn desktop_folders() -> Vec<PathBuf> {
    [&FOLDERID_Desktop, &FOLDERID_PublicDesktop]
        .into_iter()
        .filter_map(|id| unsafe {
            let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let folder = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            Some(PathBuf::from(folder.ok()?))
        })
        .collect()
}

pub(super) fn desktop(app: &App) -> Result<()> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)?;
        let folder = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        create(app, Path::new(&folder?))?;
    }
    Ok(())
}

fn name(app: &App) -> String {
    let path = Path::new(&app.target);
    let title = if app.title.trim().is_empty() || app.title == app.target {
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&app.title)
    } else {
        &app.title
    };
    let title = if title.to_ascii_lowercase().ends_with(".lnk") {
        &title[..title.len() - 4]
    } else {
        title
    };
    let clean = title
        .trim()
        .chars()
        .take(110)
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect::<String>();
    let clean = clean.trim_end_matches([' ', '.']);
    if clean.is_empty() {
        "快捷方式".into()
    } else {
        clean.to_owned()
    }
}

pub(crate) fn create(app: &App, folder: &Path) -> Result<PathBuf> {
    let path = Path::new(&app.target);
    let stem = name(app);
    let existing = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        && !path.is_dir();
    let target = wide(&app.target);
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? };
    let file: IPersistFile = link.cast()?;
    unsafe {
        if existing {
            // 保留原有的工作目录、启动参数、图标和虚拟目录信息，避免生成多层链接。
            file.Load(PCWSTR(target.as_ptr()), STGM_READ)?;
        } else if path.is_absolute() {
            if !path.try_exists()? {
                return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
            }
            link.SetPath(PCWSTR(target.as_ptr()))?;
        } else {
            let mut pidl = null_mut();
            SHParseDisplayName(PCWSTR(target.as_ptr()), None, &mut pidl, 0, None)?;
            let set = link.SetIDList(pidl);
            CoTaskMemFree(Some(pidl.cast()));
            set?;
        }
        if !app.args.is_empty() {
            link.SetArguments(PCWSTR(wide(&app.args).as_ptr()))?;
        }
        if !app.cwd.is_empty() {
            link.SetWorkingDirectory(PCWSTR(wide(&app.cwd).as_ptr()))?;
        }
    }
    for index in 1..=10000 {
        let dest = if index == 1 {
            folder.join(format!("{stem}.lnk"))
        } else {
            folder.join(format!("{stem} ({index}).lnk"))
        };
        match File::create_new(&dest) {
            Ok(reservation) => drop(reservation),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
        if let Err(e) = unsafe { file.Save(PCWSTR(wide(&dest).as_ptr()), false) } {
            let _ = std::fs::remove_file(&dest);
            return Err(e);
        }
        return Ok(dest);
    }
    Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn exports_files_directories_and_links_without_replacing_anything() {
        let dir = std::env::temp_dir().join(format!("nofish-shortcuts-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let root = dir.join("实际目录");
        fs::create_dir(&root).unwrap();
        let source = root.join("文档.txt");
        fs::write(&source, b"source").unwrap();
        let collision = dir.join("文档.txt.lnk");
        fs::write(&collision, b"existing").unwrap();
        shell_job(|| unsafe {
            let mut app = App::entry(&source.to_string_lossy(), "文档.txt", false);
            let file_link = create(&app, &dir)?;
            assert_eq!(file_link.file_name().unwrap(), "文档.txt (2).lnk");
            app.title = "带参数".into();
            app.args = "--test-file".into();
            app.cwd = root.to_string_lossy().into_owned();
            let original = create(&app, &dir)?;
            let copy = create(&App::path(&original.to_string_lossy()), &dir)?;
            let folder = create(
                &App::entry(&root.to_string_lossy(), &root.to_string_lossy(), true),
                &dir,
            )?;
            assert_eq!(folder.file_name().unwrap(), "实际目录.lnk");
            for (p, expected) in [(&copy, &source), (&folder, &root), (&file_link, &source)] {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let file: IPersistFile = link.cast()?;
                file.Load(PCWSTR(wide(p).as_ptr()), STGM_READ)?;
                let mut buf = [0u16; 1024];
                let pidl = link.GetIDList()?;
                let resolved = SHGetPathFromIDListEx(pidl, &mut buf, GPFIDL_DEFAULT);
                CoTaskMemFree(Some(pidl.cast()));
                assert!(resolved.as_bool());
                let value = |buf: &[u16]| {
                    String::from_utf16_lossy(&buf[..buf.iter().position(|&v| v == 0).unwrap()])
                };
                assert_eq!(
                    PathBuf::from(value(&buf)).canonicalize().unwrap(),
                    expected.canonicalize().unwrap()
                );
                if p == &copy {
                    link.GetArguments(&mut buf)?;
                    assert_eq!(value(&buf), app.args);
                    link.GetWorkingDirectory(&mut buf)?;
                    assert_eq!(
                        PathBuf::from(value(&buf)).canonicalize().unwrap(),
                        root.canonicalize().unwrap()
                    );
                }
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(&collision).unwrap(), b"existing");
        assert_eq!(fs::read(&source).unwrap(), b"source");
        fs::remove_dir_all(dir).unwrap();
    }
}
