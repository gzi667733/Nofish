use super::{release::Release, *};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, MoveFileW};

const WRITE: &str = "无法写入程序目录，请检查可用空间和目录权限";
const INVALID: &str = "文件大小或 SHA-256 校验失败，已保留当前版本";
pub(super) struct Stage {
    dir: PathBuf,
    exe: PathBuf,
    checked: Option<fs::File>,
}
impl Drop for Stage {
    fn drop(&mut self) {
        // 只清理本次下载的临时文件，若目录内还有旧版程序则保留目录。
        self.checked.take();
        let _ = fs::remove_file(self.dir.join("download.part"));
        let _ = fs::remove_dir(&self.dir);
    }
}
impl Stage {
    #[cfg(test)]
    fn prepare(exe: PathBuf, r: &Release, bytes: &[u8]) -> Result<Self, &'static str> {
        Self::write(exe, r, |file| file.write_all(bytes).map_err(|_| WRITE))
    }
    fn write(
        exe: PathBuf,
        r: &Release,
        stream: impl FnOnce(&mut fs::File) -> Result<(), &'static str>,
    ) -> Result<Self, &'static str> {
        let dir = exe.with_file_name(format!(
            "Nofish-backup-{}-{}-{}",
            env!("CARGO_PKG_VERSION"),
            std::process::id(),
            now()
        ));
        fs::create_dir(&dir).map_err(|_| WRITE)?;
        let mut stage = Self {
            dir,
            exe,
            checked: None,
        };
        let part = stage.dir.join("download.part");
        let mut file = fs::File::create_new(&part).map_err(|_| WRITE)?;
        stream(&mut file)?;
        file.sync_all().map_err(|_| WRITE)?;
        drop(file);
        // 校验实际落盘的内容。到启动为止允许改名但不允许再写入。
        let mut file = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .open(&part)
            .map_err(|_| WRITE)?;
        let mut hash = Sha256::new();
        let mut header = [0u8; 2];
        if file.metadata().map_err(|_| WRITE)?.len() != r.size
            || file.read_exact(&mut header).is_err()
            || &header != b"MZ"
        {
            return Err(INVALID);
        }
        hash.update(header);
        io::copy(&mut file, &mut hash).map_err(|_| WRITE)?;
        if format!("{:x}", hash.finalize()) != r.digest {
            return Err(INVALID);
        }
        stage.checked = Some(file);
        Ok(stage)
    }
    fn replace(&self, launch: impl FnOnce(&Path) -> io::Result<()>) -> Result<(), &'static str> {
        // 同盘改名，目标已存在就停下，绝不覆盖其它文件。
        fn rename(from: &Path, to: &Path) -> bool {
            unsafe { MoveFileW(wide(from).as_ptr(), wide(to).as_ptr()) != 0 }
        }
        let old = self.dir.join("Nofish.exe");
        let part = self.dir.join("download.part");
        if !rename(&self.exe, &old) {
            return Err("无法替换程序，请检查目录权限或稍后再试");
        }
        if rename(&part, &self.exe) {
            if launch(&self.exe).is_ok() {
                return Ok(());
            }
            if !rename(&self.exe, &part) {
                return Err("新版未能启动，旧程序在同目录的 Nofish-backup 文件夹内");
            }
        }
        if rename(&old, &self.exe) {
            Err("更新未完成，已恢复原程序")
        } else {
            Err("无法自动恢复，请从 Nofish-backup 文件夹取回原程序")
        }
    }
    pub(super) fn restart(self, root: &Path) -> Result<(), &'static str> {
        self.replace(|path| {
            Command::new(path)
                .arg("--after-update")
                .arg(std::process::id().to_string())
                .arg("--data")
                .arg(root)
                .current_dir(path.parent().unwrap())
                .spawn()
                .map(|_| ())
        })
    }
}
pub(super) fn prepare(
    r: &Release,
    stop: &AtomicBool,
    progress: &AtomicU64,
) -> Result<Stage, &'static str> {
    let exe = std::env::current_exe().map_err(|_| WRITE)?;
    Stage::write(exe, r, |file| {
        release::download(r, stop, |chunk| {
            file.write_all(chunk).map_err(|_| WRITE)?;
            progress.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            Ok(())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // 在独立副本内实际替换正在运行的映像，不接触用户的主程序。
    #[test]
    fn replace_running_copy() {
        let this = std::env::current_exe().unwrap();
        if std::env::var_os("NOFISH_SWAP_TEST").as_deref() == Some(this.as_os_str()) {
            let bytes = fs::read(&this).unwrap();
            let r = Release {
                version: "0.0.1".into(),
                size: bytes.len() as u64,
                digest: format!("{:x}", Sha256::digest(&bytes)),
            };
            let stage = Stage::prepare(this.clone(), &r, &bytes).unwrap();
            stage
                .replace(|path| {
                    let status = Command::new(path)
                        .arg("--list")
                        .stdout(std::process::Stdio::null())
                        .status()?;
                    assert!(status.success());
                    Ok(())
                })
                .unwrap();
            return;
        }
        let root =
            std::env::temp_dir().join(format!("nofish-live-swap-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let exe = root.join("Nofish.exe");
        fs::copy(&this, &exe).unwrap();
        let status = Command::new(&exe)
            .env("NOFISH_SWAP_TEST", &exe)
            .arg("--exact")
            .arg("update::install::tests::replace_running_copy")
            .status()
            .unwrap();
        assert!(status.success());
        assert!(
            fs::read_dir(&root)
                .unwrap()
                .flatten()
                .any(|e| e.path().join("Nofish.exe").is_file())
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replace_and_rollback_leave_profile_intact() {
        let root =
            std::env::temp_dir().join(format!("nofish-upgrade-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let exe = root.join("custom.exe");
        let profile = root.join("Data");
        fs::create_dir(&profile).unwrap();
        fs::write(profile.join("settings.json"), b"original profile").unwrap();
        fs::write(&exe, b"old").unwrap();
        let bytes = b"MZtest";
        let r = Release {
            version: "1.0.0".into(),
            size: bytes.len() as u64,
            digest: format!("{:x}", Sha256::digest(bytes)),
        };
        assert!(Stage::prepare(exe.clone(), &r, b"MZbad!").is_err());
        assert!(Stage::prepare(exe.clone(), &r, b"MZ").is_err());
        let stage = Stage::prepare(exe.clone(), &r, bytes).unwrap();
        assert!(stage.replace(|_| Err(io::Error::other("test"))).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        stage
            .replace(|p| {
                assert_eq!(p, exe);
                Ok(())
            })
            .unwrap();
        assert_eq!(fs::read(&exe).unwrap(), bytes);
        assert_eq!(fs::read(stage.dir.join("Nofish.exe")).unwrap(), b"old");
        assert_eq!(
            fs::read(profile.join("settings.json")).unwrap(),
            b"original profile"
        );
        drop(stage);
        fs::remove_dir_all(root).unwrap();
    }
}
