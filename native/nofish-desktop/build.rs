// Keep OPPO Sans unmodified, with its original license, beside the executable.
fn main() {
    // 仅在本机构建显式提供源文件时加入额外设置页，普通构建无需该文件。
    println!("cargo:rustc-check-cfg=cfg(nofish_local_page)");
    println!("cargo:rerun-if-env-changed=NOFISH_LOCAL_PAGE");
    if let Some(source) = std::env::var_os("NOFISH_LOCAL_PAGE") {
        let source = std::path::Path::new(&source);
        assert!(
            source.is_absolute() && source.is_file(),
            "本机附加页面文件不存在"
        );
        println!("cargo:rerun-if-changed={}", source.display());
        println!("cargo:rustc-cfg=nofish_local_page");
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    embed_resources(&out);
    let profile = out
        .ancestors()
        .find(|p| p.ends_with("build"))
        .unwrap()
        .parent()
        .unwrap();
    let dest = profile.join("fonts");
    std::fs::create_dir_all(&dest).unwrap();
    for file in ["OPPO Sans 4.0 License Notice.txt", "OPPO Sans 4.0.ttf"] {
        println!("cargo:rerun-if-changed=fonts/{file}");
        std::fs::copy(std::path::Path::new("fonts").join(file), dest.join(file)).unwrap();
    }
}

fn embed_resources(out: &std::path::Path) {
    use std::{env, fs, path::PathBuf, process::Command};
    let icon = "assets/Nofish.ico";
    println!("cargo:rerun-if-changed={icon}");
    println!("cargo:rerun-if-env-changed=RC");
    let rc = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(|| {
            let root = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
            fs::read_dir(root)
                .ok()?
                .flatten()
                .map(|entry| entry.path().join("x64/rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    // Use the exact same artwork as the executable, never a historical Shell snapshot.
    let ico = fs::read(icon).unwrap();
    let entries = u16::from_le_bytes(ico[4..6].try_into().unwrap()) as usize;
    let frame = ico[6..]
        .as_chunks::<16>()
        .0
        .iter()
        .take(entries)
        .find(|d| d[0] == 80 && d[1] == 80)
        .expect("missing 80px tray frame");
    let len = u32::from_le_bytes(frame[8..12].try_into().unwrap()) as usize;
    let pos = u32::from_le_bytes(frame[12..16].try_into().unwrap()) as usize;
    let png = &ico[pos..pos + len];
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    fs::write(out.join("Nofish-tray.png"), png).unwrap();
    fs::copy(icon, out.join("Nofish.ico")).expect("copy Nofish icon");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let version = env!("CARGO_PKG_VERSION");
    let developer = env!("CARGO_PKG_AUTHORS");
    let numeric = format!(
        "{},{},{},0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    let resources = format!(
        r#"#pragma code_page(65001)
1 ICON "Nofish.ico"
LANGUAGE 0x04, 0x02
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0
FILEOS 0x40004L
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "080404B0"
        BEGIN
            VALUE "ProductName", "Nofish\0"
            VALUE "FileDescription", "Nofish 正式版\0"
            VALUE "ProductVersion", "{version}\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "CompanyName", "{developer}\0"
            VALUE "Comments", "开发者：{developer}\0"
            VALUE "InternalName", "Nofish\0"
            VALUE "OriginalFilename", "Nofish.exe\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0804, 1200
    END
END
"#
    );
    fs::write(out.join("Nofish.rc"), resources).unwrap();
    let status = Command::new(rc)
        .current_dir(out)
        .args(["/nologo", "/fo", "Nofish.res", "Nofish.rc"])
        .status()
        .expect("Windows SDK resource compiler");
    assert!(status.success(), "Nofish resource compilation failed");
    println!(
        "cargo:rustc-link-arg-bin=Nofish={}",
        out.join("Nofish.res").display()
    );
}
