//! Manual-start service. One local client per invocation, no resident broker.
//! The only client input is a search string. Never accept a disk, path, or command.
use super::file_index::{self as idx, Hit, Volume};
use super::*;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle},
    sync::atomic::{AtomicBool, Ordering},
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Security::{Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, *},
    Storage::FileSystem::*,
    System::{Pipes::*, Services::*},
};
const NAME: &str = "NofishFileSearch";
const HOST: &str = "--nofish-index-service";
const INSTALL: &str = "--install-nofish-search";
const REMOVE: &str = "--remove-nofish-search";
const EXE: &str = "NofishSearch.exe";
static STOP: AtomicBool = AtomicBool::new(false);
fn pipe(pid: u32) -> String {
    format!(r"\\.\pipe\Nofish.LocalSearch.v1.{pid}")
}
fn error() -> io::Error {
    io::Error::last_os_error()
}
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(error()) } else { Ok(()) }
}
fn cancelled() -> io::Error {
    io::ErrorKind::Interrupted.into()
}
struct Descriptor(PSECURITY_DESCRIPTOR);
impl Descriptor {
    fn new(s: &str) -> io::Result<Self> {
        let mut ptr = null_mut();
        unsafe {
            check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(s).as_ptr(),
                1,
                &mut ptr,
                null_mut(),
            ))?;
        }
        Ok(Self(ptr))
    }
    fn attrs(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
struct Service(SC_HANDLE);
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
impl Service {
    fn from(h: SC_HANDLE) -> io::Result<Self> {
        if h.is_null() {
            Err(error())
        } else {
            Ok(Self(h))
        }
    }
    fn manager(access: u32) -> io::Result<Self> {
        unsafe { Self::from(OpenSCManagerW(null(), null(), access)) }
    }
    fn open(access: u32) -> io::Result<Self> {
        unsafe {
            let mgr = Self::manager(SC_MANAGER_CONNECT)?;
            Self::from(OpenServiceW(mgr.0, wide(NAME).as_ptr(), access))
        }
    }
    fn status(&self) -> io::Result<SERVICE_STATUS_PROCESS> {
        let mut s = SERVICE_STATUS_PROCESS::default();
        unsafe {
            check(QueryServiceStatusEx(
                self.0,
                SC_STATUS_PROCESS_INFO,
                std::ptr::from_mut(&mut s).cast(),
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut 0,
            ))?
        }
        Ok(s)
    }
}
fn location() -> io::Result<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let ptr = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)
            .map_err(io::Error::other)?;
        let dir = ptr.to_string();
        windows::Win32::System::Com::CoTaskMemFree(Some(ptr.0.cast()));
        Ok(PathBuf::from(dir.map_err(io::Error::other)?).join("Nofish File Search"))
    }
}
// Do not install from a path writable by desktop users or reuse a pre-created directory.
fn install() -> io::Result<()> {
    let dest = location()?;
    let bin = dest.join(EXE);
    let manager = Service::manager(SC_MANAGER_CREATE_SERVICE)?;
    let private = Descriptor::new("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")?;
    let rights = Descriptor::new("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x14;;;IU)")?;
    let mut source = File::open(std::env::current_exe()?)?;
    unsafe {
        check(CreateDirectoryW(wide(&dest).as_ptr(), &private.attrs()))?;
    }
    let result = (|| -> io::Result<()> {
        let mut target = File::create_new(&bin)?;
        io::copy(&mut source, &mut target)?;
        target.sync_all()?;
        drop(target);
        let cmd = wide(format!("\"{}\" {HOST}", bin.display()));
        unsafe {
            let svc = Service::from(CreateServiceW(
                manager.0,
                wide(NAME).as_ptr(),
                wide("Nofish File Search").as_ptr(),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_DEMAND_START,
                SERVICE_ERROR_NORMAL,
                cmd.as_ptr(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
            ))?;
            if let Err(e) = check(SetServiceObjectSecurity(
                svc.0,
                DACL_SECURITY_INFORMATION,
                rights.0,
            )) {
                DeleteService(svc.0);
                return Err(e);
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&bin);
        let _ = fs::remove_dir(&dest);
    }
    result
}
fn remove() -> io::Result<()> {
    let dest = location()?;
    let svc = Service::open(SERVICE_QUERY_STATUS | 0x10000)?;
    if svc.status()?.dwCurrentState != SERVICE_STOPPED {
        return Err(io::Error::other("请先关闭全盘搜索，稍后再试。"));
    }
    use std::os::windows::fs::MetadataExt;
    if fs::symlink_metadata(&dest)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    unsafe {
        check(DeleteService(svc.0))?;
    }
    for letter in 'A'..='Z' {
        for ext in ["tmp", "nfi"] {
            let p = dest.join(format!("{letter}.{ext}"));
            if p.is_file() {
                fs::remove_file(p)?;
            }
        }
    }
    fs::remove_file(dest.join(EXE))?;
    fs::remove_dir(dest)
}
pub(super) fn installed() -> io::Result<bool> {
    match Service::open(SERVICE_QUERY_STATUS) {
        Ok(_) => Ok(true),
        Err(e) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => Ok(false),
        Err(e) => Err(e),
    }
}
pub(super) fn elevate(remove: bool) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::other("找不到程序目录"))?;
    launch::run_as(
        &exe.to_string_lossy(),
        if remove { REMOVE } else { INSTALL },
        &dir.to_string_lossy(),
    )
    .map_err(|e| io::Error::from_raw_os_error(e as i32))
}
pub(super) fn command() -> bool {
    let Some(arg) = std::env::args_os().nth(1) else {
        return false;
    };
    if arg == HOST {
        let mut name = wide(NAME);
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: name.as_mut_ptr(),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW::default(),
        ];
        unsafe {
            StartServiceCtrlDispatcherW(table.as_ptr());
        }
        return true;
    }
    let result = if arg == INSTALL {
        install()
    } else if arg == REMOVE {
        remove()
    } else {
        return false;
    };
    if let Err(e) = result {
        message(null_mut(), &format!("全盘搜索服务操作失败。{e}"))
    } else if arg == REMOVE {
        message(null_mut(), "全盘搜索服务及索引缓存已移除。")
    } else {
        unsafe {
            let h = handle(BAR);
            if !h.is_null() {
                PostMessageW(h, SEARCH_INSTALLED, 0, 0);
            }
        }
    }
    true
}
unsafe extern "system" fn handler(control: u32) {
    if control == SERVICE_CONTROL_STOP {
        STOP.store(true, Ordering::Release)
    }
}
unsafe extern "system" fn service_main(_: u32, _: *mut *mut u16) {
    let h = RegisterServiceCtrlHandlerW(wide(NAME).as_ptr(), Some(handler));
    if h.is_null() {
        return;
    }
    let mut status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: SERVICE_RUNNING,
        dwControlsAccepted: SERVICE_ACCEPT_STOP,
        ..Default::default()
    };
    SetServiceStatus(h, &status);
    let _ = std::panic::catch_unwind(serve);
    status.dwControlsAccepted = 0;
    status.dwCurrentState = SERVICE_STOPPED;
    SetServiceStatus(h, &status);
}
fn available(file: &File) -> io::Result<usize> {
    let mut count = 0;
    unsafe {
        check(PeekNamedPipe(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut count,
            null_mut(),
        ))?
    }
    Ok(count as usize)
}
fn send(f: &mut File, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    f.write_all(&(bytes.len() as u32).to_le_bytes())?;
    f.write_all(bytes)
}
fn receive(f: &mut File, max: usize, alive: &impl Fn() -> bool) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(180);
    let read = |f: &mut File, b: &mut [u8]| -> io::Result<()> {
        let mut pos = 0;
        while pos < b.len() {
            if !alive() {
                return Err(cancelled());
            }
            if Instant::now() > deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let n = available(f)?.min(b.len() - pos);
            if n == 0 {
                sleep(Duration::from_millis(12));
                continue;
            }
            f.read_exact(&mut b[pos..pos + n])?;
            pos += n;
        }
        Ok(())
    };
    let mut size = [0; 4];
    read(f, &mut size)?;
    let n = u32::from_le_bytes(size) as usize;
    if n > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; n];
    read(f, &mut b)?;
    Ok(b)
}
fn open_pipe(pid: u32) -> io::Result<File> {
    // Generic write would grant FILE_CREATE_PIPE_INSTANCE. Grant only write-data.
    unsafe {
        let h = CreateFileW(
            wide(pipe(pid)).as_ptr(),
            GENERIC_READ | FILE_WRITE_DATA,
            0,
            null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IMPERSONATION,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return Err(error());
        }
        Ok(File::from_raw_handle(h))
    }
}
pub(super) fn connect(alive: &impl Fn() -> bool) -> io::Result<File> {
    let svc = Service::open(SERVICE_QUERY_STATUS | SERVICE_START)?;
    let end = Instant::now() + Duration::from_secs(10);
    while alive() && Instant::now() < end {
        let s = svc.status()?;
        if s.dwCurrentState == SERVICE_STOPPED {
            unsafe {
                if StartServiceW(svc.0, 0, null()) == 0 {
                    let e = error();
                    if e.raw_os_error() != Some(ERROR_SERVICE_ALREADY_RUNNING as i32) {
                        return Err(e);
                    }
                }
            }
        } else if s.dwCurrentState == SERVICE_RUNNING
            && s.dwProcessId != 0
            && let Ok(mut file) = open_pipe(s.dwProcessId)
        {
            let mut pid = 0;
            unsafe {
                check(GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid))?;
            }
            if pid != s.dwProcessId || svc.status()?.dwProcessId != pid {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            send(&mut file, b"NFS1")?;
            return Ok(file);
        }
        sleep(Duration::from_millis(60))
    }
    Err(io::ErrorKind::TimedOut.into())
}
pub(super) fn keep_alive(f: &mut File) -> io::Result<()> {
    send(f, &[])
}
pub(super) fn next(file: &mut File, alive: &impl Fn() -> bool) -> io::Result<Vec<u8>> {
    receive(file, 1024 * 1024, alive)
}
pub(super) fn query(file: &mut File, q: &str, alive: &impl Fn() -> bool) -> io::Result<Vec<Hit>> {
    send(file, q.as_bytes())?;
    Ok(serde_json::from_slice(&next(file, alive)?)?)
}
struct Revert;
impl Drop for Revert {
    fn drop(&mut self) {
        unsafe {
            if RevertToSelf() == 0 {
                std::process::abort()
            }
        }
    }
}
// Validate visibility under the caller's token, including permission to list the parent.
// No raw index, protected paths, file contents or handles cross the pipe.
fn visible(file: &File, rows: Vec<Hit>) -> io::Result<Vec<Hit>> {
    unsafe { check(ImpersonateNamedPipeClient(file.as_raw_handle()))? }
    let _revert = Revert;
    let mut allowed = std::collections::HashMap::new();
    Ok(rows
        .into_iter()
        .filter(|(_, s, _)| {
            let p = std::path::Path::new(s);
            p.parent().is_some_and(|d| {
                *allowed
                    .entry(d.to_owned())
                    .or_insert_with(|| fs::read_dir(d).is_ok())
            }) && fs::symlink_metadata(p).is_ok()
        })
        .take(200)
        .collect())
}
fn serve() -> io::Result<()> {
    run_pipe(idx::drives(), vec![])
}
fn run_pipe(letters: Vec<u8>, mut volumes: Vec<Volume>) -> io::Result<()> {
    let sd = Descriptor::new("D:P(A;;GA;;;SY)(A;;0x12008b;;;IU)")?;
    let h = unsafe {
        CreateNamedPipeW(
            wide(pipe(std::process::id())).as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1024 * 1024 + 4096,
            8192,
            0,
            &sd.attrs(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(error());
    }
    let mut file = unsafe { File::from_raw_handle(h) };
    let alive = || !STOP.load(Ordering::Acquire);
    let start = Instant::now();
    while unsafe { ConnectNamedPipe(h, null_mut()) } == 0 {
        match unsafe { GetLastError() } {
            ERROR_PIPE_CONNECTED => break,
            ERROR_PIPE_LISTENING if alive() && start.elapsed().as_secs() < 8 => {
                sleep(Duration::from_millis(30))
            }
            _ => return Err(error()),
        }
    }
    while let Err(e) = available(&file) {
        if e.raw_os_error() != Some(ERROR_PIPE_LISTENING as i32)
            || !alive()
            || start.elapsed().as_secs() >= 8
        {
            return Err(e);
        }
        sleep(Duration::from_millis(20))
    }
    if receive(&mut file, 4, &alive)? != b"NFS1" {
        return Err(cancelled());
    }
    let cache = std::env::current_exe()?
        .parent()
        .ok_or_else(cancelled)?
        .to_owned();
    let mut missing = vec![];
    for letter in letters {
        send(&mut file, &[letter])?;
        let connected = || alive() && available(&file).is_ok();
        match Volume::ntfs(letter, &cache, &connected) {
            Ok(v) => volumes.push(v),
            Err(_) if !connected() => return Err(cancelled()),
            Err(_) => missing.push(letter),
        }
    }
    missing.insert(0, 0);
    send(&mut file, &missing)?;
    while alive() {
        let bytes = receive(&mut file, 1024, &alive)?;
        let q = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        if !q.is_empty() {
            let connected = || alive() && available(&file).is_ok();
            for v in &mut volumes {
                if v.update(&connected).is_err() {
                    if !connected() {
                        return Err(cancelled());
                    }
                    *v = Volume::ntfs(v.letter, &cache, &connected)?;
                }
            }
            let matches = idx::search(&volumes, q, &connected);
            let rows = visible(&file, matches)?;
            send(&mut file, &serde_json::to_vec(&rows)?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn local_session_uses_real_pipe_and_releases_on_close() {
    let path = std::env::current_exe().unwrap();
    let path = path.to_str().unwrap().trim_start_matches(r"\\?\");
    let mut v = Volume::default();
    v.letter = path.as_bytes()[0];
    let mut parent = 5;
    let parts: Vec<_> = path[3..].split('\\').collect();
    for (i, name) in parts.iter().enumerate() {
        let id = 16 + i as u64;
        v.add(id, parent, i + 1 != parts.len(), name);
        parent = id;
    }
    let server = std::thread::spawn(move || run_pipe(vec![], vec![v]));
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut file = loop {
        match open_pipe(std::process::id()) {
            Ok(f) => break f,
            Err(e) if server.is_finished() || Instant::now() > deadline => {
                panic!("pipe {e:?}, server {:?}", server.join())
            }
            Err(_) => sleep(Duration::from_millis(12)),
        }
    };
    let live = || Instant::now() < deadline;
    send(&mut file, b"NFS1").unwrap();
    assert_eq!(next(&mut file, &live).unwrap(), vec![0]);
    keep_alive(&mut file).unwrap();
    let hits = query(&mut file, parts.last().unwrap(), &live).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].1, path);
    drop(file);
    assert!(server.join().unwrap().is_err());
    assert!(live());
}
