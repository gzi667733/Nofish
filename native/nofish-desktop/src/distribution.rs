//! The shareable EXE has no dependency on the developer's Data directory.
use crate::data;
#[cfg(test)]
use serde_json::json;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(super) fn home() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("Nofish"))
        .ok_or_else(|| io::Error::other("找不到当前用户的本地应用数据目录"))
}

fn prepare_dir(root: &Path) -> io::Result<()> {
    fs::create_dir_all(root.join("icons"))?;
    Ok(())
}

fn resource(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if fs::metadata(dir.join(name)).is_ok_and(|m| m.len() == bytes.len() as u64)
        && (bytes.len() > 1_000_000 || fs::read(dir.join(name))? == bytes)
    {
        return Ok(());
    }
    data::atomic_write(dir, name, |f| f.write_all(bytes))
}

pub(super) fn prepare(custom: Option<PathBuf>) -> io::Result<PathBuf> {
    prepare_at(&home()?, custom)
}

fn prepare_at(base: &Path, custom: Option<PathBuf>) -> io::Result<PathBuf> {
    let fonts = base.join("fonts");
    let legal = base.join("Licenses");
    fs::create_dir_all(&fonts)?;
    fs::create_dir_all(&legal)?;
    resource(
        &fonts,
        "OPPO Sans 4.0 License Notice.txt",
        include_bytes!("../fonts/OPPO Sans 4.0 License Notice.txt"),
    )?;
    resource(
        &fonts,
        "OPPO Sans 4.0.ttf",
        include_bytes!("../fonts/OPPO Sans 4.0.ttf"),
    )?;
    resource(
        &legal,
        "Unicode.txt",
        include_bytes!("../../../docs/third-party/unicode-license-v3.txt"),
    )?;
    resource(
        &legal,
        "AndroidLiquidGlass.txt",
        include_bytes!("../../../docs/third-party/android-liquid-glass/NOTICE.md"),
    )?;
    resource(
        &legal,
        "AndroidLiquidGlass-LICENSE.txt",
        include_bytes!("../../../docs/third-party/android-liquid-glass/LICENSE"),
    )?;
    resource(
        &legal,
        "Rust-dependencies.txt",
        include_bytes!("../assets/rust-notices.txt"),
    )?;
    resource(
        &legal,
        "Nofish-LICENSE.txt",
        include_bytes!("../../../LICENSE"),
    )?;
    resource(
        &legal,
        "Brands.txt",
        include_bytes!("../../../docs/third-party/brands.txt"),
    )?;
    resource(
        &legal,
        "Privacy.txt",
        include_bytes!("../../../docs/PRIVACY.txt"),
    )?;
    resource(
        &legal,
        "Weather.txt",
        include_bytes!("../../../docs/third-party/weather.txt"),
    )?;
    resource(
        &legal,
        "Nofish.txt",
        concat!(
            "Nofish ",
            env!("CARGO_PKG_VERSION"),
            " · Windows x64\r\n",
            "开发者：",
            env!("CARGO_PKG_AUTHORS"),
            "\r\n",
            "Nofish 将应用启动、窗口切换、通知和系统控制集成到 Windows 桌面。\r\n",
            "个人可为自用和测试修改、编译并运行软件。公开分享修改后的源码仅需注明原项目 Nofish 和原作者",
            env!("CARGO_PKG_AUTHORS"),
            "，无需另行申请。\r\n",
            "禁止商用。向他人分发原版或修改版 EXE、安装包等成品仍须事先取得作者书面授权。\r\n",
            "禁止擅自添加、替换或覆盖收款码、改动收款链接后传播，即使免费分发。不得冒名收款。\r\n",
            "欢迎分享官方下载链接。完整许可见 Nofish-LICENSE.txt。\r\n",
            "隐私说明见 Privacy.txt，预报与地名数据来源见 Weather.txt。\r\n",
            "第三方声明位于 Licenses 目录，OPPO Sans 4.0 字体及其许可位于同级 fonts 目录。\r\n"
        )
        .as_bytes(),
    )?;
    let root = custom.unwrap_or_else(|| base.join("Data"));
    prepare_dir(&root)?;
    Ok(root)
}

#[cfg(test)]
#[test]
fn clean_profile_is_usable_and_keeps_changes() {
    let root = std::env::temp_dir().join(format!(
        "nofish-new-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let install = root.join("install");
    let profile = prepare_at(&install, Some(root.clone())).unwrap();
    assert_eq!(profile, root);
    let legal = install.join("Licenses");
    assert_eq!(
        fs::read(legal.join("Nofish-LICENSE.txt")).unwrap(),
        include_bytes!("../../../LICENSE").as_slice()
    );
    assert_eq!(
        fs::read(legal.join("Privacy.txt")).unwrap(),
        include_bytes!("../../../docs/PRIVACY.txt").as_slice()
    );
    for notice in [
        "Weather.txt",
        "Brands.txt",
        "Unicode.txt",
        "AndroidLiquidGlass.txt",
        "AndroidLiquidGlass-LICENSE.txt",
        "Rust-dependencies.txt",
    ] {
        assert!(fs::metadata(legal.join(notice)).unwrap().len() > 0);
    }
    let mut d = data::Data::load(root.clone()).unwrap();
    assert_eq!(d.folders().len(), 4);
    assert_eq!(
        d.folder(0)
            .iter()
            .map(|a| a.title.as_str())
            .collect::<Vec<_>>(),
        ["此电脑", "回收站", "控制面板"]
    );
    assert!((1..4).all(|i| d.folder(i).is_empty()));
    assert!(d.launcher().is_empty() && d.pinned().is_empty());
    assert_eq!(d.dock()["disableTaskbar"], false);
    assert_eq!(d.settings["launcher"]["useLauncherForWindowsKey"], false);
    d.edit("settings.json", |v| {
        v["appearance"]["windowAnimation"] = json!(false)
    })
    .unwrap();
    fs::remove_file(root.join("apps.json")).unwrap();
    prepare_dir(&root).unwrap();
    assert_eq!(
        data::Data::load(root.clone()).unwrap().settings["appearance"]["windowAnimation"],
        false
    );
    fs::remove_dir_all(root).unwrap();
}
