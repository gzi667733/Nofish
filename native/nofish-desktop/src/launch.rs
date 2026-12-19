//! 解析和启动均放在短生命周期的 STA 线程，避免外壳扩展阻塞 Console。
use super::*;
use std::path::Path;
use windows::{
    Win32::{
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
                CoAllowSetForegroundWindow, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize, IDispatch, IPersistFile, IServiceProvider, STGM_READ,
            },
            Variant::VARIANT,
        },
        UI::Shell::{
            GPFIDL_DEFAULT, IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellLinkW,
            IShellWindows, SHGetPathFromIDListEx, SID_STopLevelBrowser, SVGIO_BACKGROUND,
            SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellLink, ShellWindows,
        },
    },
    core::{BSTR, Interface, PCWSTR},
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};

pub(super) fn explorer() -> PathBuf {
    PathBuf::from(system_exe("")).with_file_name("explorer.exe")
}

fn plain_target(target: &str, args: &str) -> Option<PathBuf> {
    let path = Path::new(target);
    if !args.is_empty() || !path.is_absolute() {
        return None;
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
    {
        return Some(path.to_owned());
    }
    // A PIDL also covers shortcuts created by dragging a Windows known folder.
    // Virtual locations (e.g. Recycle Bin) have no filesystem path and must
    // retain the original shell verb. Never launch an extracted executable.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(PCWSTR(wide(path).as_ptr()), STGM_READ).ok()?;
        let mut buf = vec![0u16; 32768];
        link.GetArguments(&mut buf).ok()?;
        if buf[0] != 0 {
            return None;
        }
        link_path(&link, &mut buf)
    }
}
pub(crate) fn link_path(link: &IShellLinkW, buf: &mut [u16]) -> Option<PathBuf> {
    unsafe {
        let pidl = link.GetIDList().ok()?;
        if pidl.is_null() {
            return None;
        }
        let ok = SHGetPathFromIDListEx(pidl, buf, GPFIDL_DEFAULT);
        CoTaskMemFree(Some(pidl.cast()));
        if !ok.as_bool() {
            return None;
        }
        let end = buf.iter().position(|v| *v == 0)?;
        let path = PathBuf::from(String::from_utf16(&buf[..end]).ok()?);
        path.is_absolute().then_some(path)
    }
}

// 只唤回同一安装路径下唯一的项目主窗口，避免误开欢迎页、辅助窗口或另一版本。
fn hidden_ide_frame(path: &Path) -> Option<HWND> {
    let expected = path.to_str()?;
    let mut found = None;
    let mut hwnd = null_mut();
    unsafe {
        loop {
            hwnd = FindWindowExW(
                null_mut(),
                hwnd,
                windows_sys::core::w!("SunAwtFrame"),
                null(),
            );
            if hwnd.is_null() {
                return found;
            }
            let mut pid = 0;
            if !GetWindow(hwnd, GW_OWNER).is_null()
                || GetWindowTextLengthW(hwnd) == 0
                || GetWindowThreadProcessId(hwnd, &mut pid) == 0
                || !sound::process_path(pid).is_some_and(|p| p.eq_ignore_ascii_case(expected))
            {
                continue;
            }
            if found.is_some()
                || IsWindowVisible(hwnd) != 0
                || IsIconic(hwnd) == 0
                || IsWindowEnabled(hwnd) == 0
                || display::cloaked(hwnd)
            {
                return None;
            }
            found = Some(hwnd);
        }
    }
}

// 本机诊断版临时停用启动拦截和专用还原，不删除原修复。
pub(crate) const PYCHARM_FIX: bool = !cfg!(feature = "window-probe");
pub(crate) fn pycharm_exe(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("pycharm64.exe"))
}

// 仅处理 PyCharm 独立主窗口，不接管其他 Java 应用、项目弹窗或工具窗口。
pub(super) fn pycharm_frame(hwnd: HWND, pid: u32) -> bool {
    let mut name = [0u16; 32];
    unsafe {
        let len = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        len > 0
            && name[..len as usize]
                .iter()
                .copied()
                .eq("SunAwtFrame".encode_utf16())
            && GetWindow(hwnd, GW_OWNER).is_null()
            && GetWindowTextLengthW(hwnd) > 0
            && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0
            && sound::process_path(pid).is_some_and(|p| pycharm_exe(Path::new(&p)))
    }
}

// 由 PyCharm 自己处理系统命令，不重写窗口布局，也不在还原过程中再次强切焦点。
pub(super) fn switch_pycharm(hwnd: HWND, minimize: bool) -> bool {
    unsafe {
        if IsWindowEnabled(hwnd) == 0 || display::cloaked(hwnd) {
            return false;
        }
        if IsWindowVisible(hwnd) == 0 {
            // 兼容已经同时隐藏、最小化的旧窗口。普通隐藏窗口不强制打开。
            return !minimize && IsIconic(hwnd) != 0 && ShowWindowAsync(hwnd, SW_RESTORE) != 0;
        }
        let command = if minimize { SC_MINIMIZE } else { SC_RESTORE };
        if PostMessageW(hwnd, WM_SYSCOMMAND, command as WPARAM, 0) != 0 {
            return true;
        }
        ShowWindowAsync(hwnd, if minimize { SW_MINIMIZE } else { SW_RESTORE }) != 0
    }
}

fn restore_pycharm(path: &Path) -> bool {
    if !pycharm_exe(path) {
        return false;
    }
    let Some(hwnd) = hidden_ide_frame(path) else {
        return false;
    };
    // 在启动工作线程内确认窗口确实恢复，失败时仍让资源管理器执行原快捷方式。
    if !switch_pycharm(hwnd, false) {
        return false;
    }
    for _ in 0..10 {
        if unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 } {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

enum Verb {
    Open,
    RunAs,
}
pub(super) fn run_as(target: &str, args: &str, cwd: &str) -> Result<(), u32> {
    invoke(Verb::RunAs, target, args, cwd)
}

fn submit(
    owner: HWND,
    job: impl FnOnce() -> Result<(), u32> + Send + 'static,
) -> std::io::Result<()> {
    let hwnd = owner as usize;
    std::thread::Builder::new()
        .name("Nofish open".into())
        .spawn(move || {
            if let Err(code) = job() {
                unsafe {
                    PostMessageW(hwnd as HWND, OPEN_FAILED, code as usize, 0);
                }
            }
        })?;
    Ok(())
}

pub(super) fn open(owner: HWND, app: App) {
    if let Err(e) = submit(owner, move || {
        invoke(Verb::Open, &app.target, &app.args, &app.cwd)
    }) {
        message(owner, &format!("无法提交打开请求。{e}"));
    }
}

fn outcome(error: u32) -> Result<(), u32> {
    match error {
        ERROR_CANCELLED => Ok(()),
        ERROR_SUCCESS => Err(ERROR_GEN_FAILURE),
        code => Err(code),
    }
}

fn invoke(verb: Verb, target: &str, args: &str, cwd: &str) -> Result<(), u32> {
    if target.is_empty() {
        return Err(ERROR_FILE_NOT_FOUND);
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.code().0 as u32)?;
        let result = dispatch(verb, target, args, cwd);
        CoUninitialize();
        result
    }
}

fn desktop_program(verb: &Verb, target: &str) -> bool {
    let path = Path::new(target);
    matches!(verb, Verb::Open)
        && path.is_absolute()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("lnk"))
}

// 从当前桌面取得资源管理器的自动化接口。每次只在启动线程内使用，避免重启后持有失效接口。
fn desktop_shell() -> windows::core::Result<IShellDispatch2> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let empty = VARIANT::default();
        let mut hwnd = 0;
        let desktop =
            windows.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let services: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        // 部分桌面视图只接受先获取 IDispatch，再查询文件夹接口。
        let background: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
        let folder: IShellFolderViewDual = background.cast()?;
        folder.Application()?.cast()
    }
}

fn desktop_open(shell: IShellDispatch2, target: &str, args: &str, cwd: &str) -> Result<(), u32> {
    // 未指定参数和起始目录时让快捷方式使用自己的设置。
    let optional = |value: &str| {
        if value.is_empty() {
            VARIANT::default()
        } else {
            VARIANT::from(value)
        }
    };
    unsafe {
        let _ = CoAllowSetForegroundWindow(&shell, None);
        shell.ShellExecute(
            &BSTR::from(target),
            &optional(args),
            &optional(cwd),
            &VARIANT::from("open"),
            &VARIANT::from(SW_SHOWNORMAL),
        )
    }
    .map_err(|e| {
        let code = e.code().0 as u32;
        if code & 0xffff_0000 == 0x8007_0000 {
            code & 0xffff
        } else {
            code
        }
    })
    .or_else(outcome)
}

fn dispatch(verb: Verb, target: &str, args: &str, cwd: &str) -> Result<(), u32> {
    if matches!(verb, Verb::Open)
        && let Some(path) = plain_target(target, args)
    {
        #[cfg(feature = "window-probe")]
        if diagnostics::probe::typora::matches(&path) {
            diagnostics::probe::note(null_mut(), 0, "typora-launch-request", format_args!(""));
        }
        if !PYCHARM_FIX && pycharm_exe(&path) {
            // 诊断版仍经正常的资源管理器启动入口，不主动找回隐藏窗口。
            diagnostics::event("pycharm-launch-request", 1);
        }
        if PYCHARM_FIX && restore_pycharm(&path) {
            return Ok(());
        }
        if path.is_dir() {
            return std::process::Command::new(explorer())
                .arg(path)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.raw_os_error().map_or(ERROR_GEN_FAILURE, |c| c as u32));
        }
    }
    // 仅在尚未交给桌面时回退，避免用户取消或请求返回错误后重复启动。
    if desktop_program(&verb, target)
        && let Ok(shell) = desktop_shell()
    {
        return desktop_open(shell, target, args, cwd);
    }
    let file = wide(target);
    let parameters = wide(args);
    let directory = wide(cwd);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // This worker has no message loop. Finish the shell handoff here;
        // do not wait for the launched program to exit.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: match verb {
            Verb::Open => windows_sys::core::w!("open"),
            Verb::RunAs => windows_sys::core::w!("runas"),
        },
        lpFile: file.as_ptr(),
        lpParameters: if args.is_empty() {
            null()
        } else {
            parameters.as_ptr()
        },
        lpDirectory: if cwd.is_empty() {
            null()
        } else {
            directory.as_ptr()
        },
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            outcome(GetLastError())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "需要运行中的 Windows 资源管理器桌面"]
    fn desktop_interface_is_available() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let result = desktop_shell().map(drop);
            CoUninitialize();
            result.expect("无法获取当前桌面启动接口");
        }
    }

    #[test]
    fn desktop_launch_is_limited_to_normal_programs_and_shortcuts() {
        for path in [r"D:\开发 工具\应用.LnK", r"C:\Tools\app.EXE"] {
            assert!(desktop_program(&Verb::Open, path));
            assert!(!desktop_program(&Verb::RunAs, path));
        }
        for path in [
            "relative.exe",
            r"C:\文档\报告.pdf",
            r"shell:AppsFolder\app",
            "https://example.org/file.exe",
        ] {
            assert!(!desktop_program(&Verb::Open, path));
        }
    }
    #[test]
    fn pycharm_executable_is_exact() {
        assert!(pycharm_exe(Path::new(r"C:\IDE\PyCharm64.EXE")));
        for file in [
            "java.exe",
            "idea64.exe",
            "otherpycharm64.exe",
            "pycharm64.exe.lnk",
        ] {
            assert!(!pycharm_exe(Path::new(file)));
        }
    }

    #[test]
    fn only_hidden_minimized_matching_ide_frame_is_selected() {
        let exe = std::env::current_exe().unwrap();
        unsafe {
            let name = wide("SunAwtFrame");
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: instance,
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                name.as_ptr(),
                wide("Nofish test").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                400,
                260,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            assert!(!hwnd.is_null());
            SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
            assert_eq!(hidden_ide_frame(&exe), None);
            assert!(!switch_pycharm(hwnd, false));
            assert!(!pycharm_frame(hwnd, std::process::id()));
            ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            assert_eq!(hidden_ide_frame(&exe), None);
            ShowWindow(hwnd, SW_HIDE);
            assert_ne!(IsIconic(hwnd), 0);
            assert_eq!(hidden_ide_frame(&exe), Some(hwnd));
            assert_eq!(hidden_ide_frame(&exe.with_file_name("other.exe")), None);
            assert!(!restore_pycharm(&exe));
            assert!(!switch_pycharm(hwnd, true));
            assert!(switch_pycharm(hwnd, false));
            let pump = || {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
            };
            pump();
            assert!(IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0);
            for minimized in [true, false] {
                assert!(switch_pycharm(hwnd, minimized));
                pump();
                assert_ne!(IsWindowVisible(hwnd), 0);
                assert_eq!(IsIconic(hwnd) != 0, minimized);
            }
            DestroyWindow(hwnd);
            UnregisterClassW(name.as_ptr(), instance);
        }
    }

    #[test]
    fn cancellation_is_silent_but_failure_is_reported() {
        assert_eq!(outcome(ERROR_CANCELLED), Ok(()));
        assert_eq!(outcome(ERROR_SUCCESS), Err(ERROR_GEN_FAILURE));
        assert_eq!(outcome(ERROR_ACCESS_DENIED), Err(ERROR_ACCESS_DENIED));
        assert_eq!(run_as("", "", ""), Err(ERROR_FILE_NOT_FOUND));
    }

    #[test]
    fn stalled_shell_does_not_block_the_caller() {
        use std::sync::mpsc;
        use std::time::Duration;
        let (tx, rx) = mpsc::channel();
        let (started, worker) = mpsc::channel();
        let caller = std::thread::current().id();
        submit(null_mut(), move || {
            started.send(std::thread::current().id()).unwrap();
            rx.recv_timeout(Duration::from_secs(3)).unwrap();
            Ok(())
        })
        .unwrap();
        assert_ne!(worker.recv_timeout(Duration::from_secs(1)).unwrap(), caller);
        tx.send(()).unwrap();
    }
    #[test]
    fn folder_link_resolves_and_program_link_stays_intact() {
        let dir = std::env::temp_dir().join(format!("nofish-open-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let dest = dir.join("下载 folder");
        std::fs::create_dir(&dest).unwrap();
        assert!(explorer().is_file());
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            for (name, path) in [
                ("资料.LNK", dest.as_path()),
                ("应用.lnk", explorer().as_path()),
            ] {
                let lnk = dir.join(name);
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(PCWSTR(wide(path).as_ptr())).unwrap();
                let file: IPersistFile = link.cast().unwrap();
                file.Save(PCWSTR(wide(&lnk).as_ptr()), true).unwrap();
                let found = plain_target(&lnk.to_string_lossy(), "");
                // The shell expands 8.3 aliases in the user profile.
                assert_eq!(
                    found.map(|p| p.canonicalize().unwrap()),
                    Some(path.canonicalize().unwrap())
                );
                assert!(plain_target(&lnk.to_string_lossy(), "arg").is_none());
                link.SetArguments(PCWSTR(wide("project").as_ptr())).unwrap();
                file.Save(PCWSTR(wide(&lnk).as_ptr()), true).unwrap();
                assert!(plain_target(&lnk.to_string_lossy(), "").is_none());
                std::fs::remove_file(lnk).unwrap();
            }
            if let Ok(real) = std::env::var("NOFISH_TEST_DOWNLOAD_LINK") {
                let expected =
                    PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join("Downloads");
                assert_eq!(
                    plain_target(&real, "").unwrap().canonicalize().unwrap(),
                    expected.canonicalize().unwrap()
                );
            }
            CoUninitialize();
        }
        std::fs::remove_dir(dest).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
