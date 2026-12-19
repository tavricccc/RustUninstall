//! Running official uninstallers and safely removing confirmed leftover files & registry keys.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::leftovers::{LeftoverItem, LeftoverKind};
use crate::model::InstalledApp;
use crate::parse::parse_uninstall_command;
use crate::protect::{is_protected_path, is_protected_registry_key};
use crate::registry::{
    RegBackupKey, delete_registry_key, delete_registry_value, registry_key_exists, save_reg_backup,
    snapshot_registry_tree, snapshot_registry_value,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallPhase {
    /// Initial uninstaller or its descendant process tree is actively running.
    RunningProcess,
    /// Tracked process(es) exited, but the app's Uninstall registry key is still present
    /// (e.g., a detached child window is still open, or the user cancelled the uninstaller).
    AwaitingRemoval,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitAction {
    Continue,
    ProceedToScan,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct UninstallOutcome {
    pub exit_code: Option<i32>,
    pub elevated_via_uac: bool,
    pub cancelled: bool,
}

#[derive(Debug, Clone)]
pub enum UninstallError {
    NoUninstallCommand,
    InvalidCommand(String),
    UserCancelledUac,
    LaunchFailed(String),
}

impl std::fmt::Display for UninstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoUninstallCommand => write!(f, "No uninstall command found"),
            Self::InvalidCommand(s) => write!(f, "Invalid uninstall command: {s}"),
            Self::UserCancelledUac => write!(f, "Elevation cancelled by user"),
            Self::LaunchFailed(s) => write!(f, "Failed to launch uninstaller: {s}"),
        }
    }
}

impl std::error::Error for UninstallError {}

/// Launches the application's official uninstaller and waits until it and its child uninstaller
/// processes finish.
pub fn run_official_uninstaller(
    app: &InstalledApp,
    quiet: bool,
) -> Result<UninstallOutcome, UninstallError> {
    run_official_uninstaller_with_wait(app, quiet, |_| WaitAction::Continue)
}

/// Launches the application's official uninstaller and waits robustly:
/// 1. Tracks the initial process and its entire descendant process tree (handling NSIS/Inno/custom
///    bootstrapper uninstallers that copy themselves to `%TEMP%`, spawn a child, and exit at once).
/// 2. If all tracked processes exit while the app's Uninstall registry key (and install folder)
///    are still present — e.g. a detached uninstaller window is still open, or the user clicked
///    Cancel in the official uninstaller — enters `UninstallPhase::AwaitingRemoval` and watches
///    for removal until it disappears or `on_tick` returns `ProceedToScan` / `Cancel`.
pub fn run_official_uninstaller_with_wait<F>(
    app: &InstalledApp,
    quiet: bool,
    on_tick: F,
) -> Result<UninstallOutcome, UninstallError>
where
    F: FnMut(UninstallPhase) -> WaitAction,
{
    let raw = app
        .preferred_uninstall_string(quiet)
        .ok_or(UninstallError::NoUninstallCommand)?;
    let parsed = parse_uninstall_command(raw)
        .ok_or_else(|| UninstallError::InvalidCommand(raw.to_string()))?;

    platform::run_and_wait_tree(app, &parsed.executable, &parsed.arguments, on_tick)
}

/// Pure helper: expands `tracked` with any running process whose parent is already tracked, or
/// any newly spawned process whose executable name matches common self-copying uninstaller helpers.
pub(crate) fn expand_tracked_pids(
    snapshot: &[(u32, u32, String)],
    baseline_pids: &HashSet<u32>,
    self_pid: u32,
    uninstaller_stem: &str,
    tracked: &mut HashSet<u32>,
) -> bool {
    let mut changed = true;
    while changed {
        changed = false;
        for (pid, parent_pid, exe_name) in snapshot {
            if *pid == 0 || *pid == self_pid || tracked.contains(pid) {
                continue;
            }
            let by_parent = *parent_pid != 0 && tracked.contains(parent_pid);
            let by_helper_name = !baseline_pids.contains(pid)
                && looks_like_uninstaller_helper(exe_name, uninstaller_stem);
            if by_parent || by_helper_name {
                tracked.insert(*pid);
                changed = true;
            }
        }
    }

    snapshot
        .iter()
        .any(|(pid, _, _)| *pid != 0 && tracked.contains(pid))
}

/// Detects classic self-copying uninstaller helper executable names spawned in `%TEMP%`
/// (NSIS `Au_.exe`, Inno Setup `unins000.exe` / `_iu*.tmp`, InstallShield/custom `*uninst*.exe`).
pub(crate) fn looks_like_uninstaller_helper(exe_name: &str, uninstaller_stem: &str) -> bool {
    let lower = exe_name.to_ascii_lowercase();
    if lower == "au_.exe"
        || lower.starts_with("au_")
        || lower.starts_with("unins")
        || lower.starts_with("_iu")
        || lower.contains("uninst")
    {
        return true;
    }
    if !uninstaller_stem.is_empty() && uninstaller_stem.len() >= 4 {
        let stem_lower = uninstaller_stem.to_ascii_lowercase();
        if stem_lower != "msiexec"
            && stem_lower != "rundll32"
            && stem_lower != "cmd"
            && stem_lower != "powershell"
            && lower == format!("{stem_lower}.exe")
        {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Default)]
pub struct RemovalReport {
    pub removed_files: usize,
    pub removed_registry: usize,
    pub failed: Vec<(String, String)>,
    pub backup_path: Option<PathBuf>,
}

/// Safely removes all checked items in `items`:
/// 1. Re-validates hard protection rules on every item.
/// 2. Automatically exports a `.reg` backup file to `backup_dir` before touching any registry item.
/// 3. Moves files/folders/shortcuts to the Recycle Bin by default (or permanently deletes if
///    `permanent_files` is true).
pub fn delete_leftovers(
    items: &[LeftoverItem],
    app_name: &str,
    permanent_files: bool,
    backup_dir: &Path,
) -> RemovalReport {
    let mut report = RemovalReport::default();

    let checked: Vec<&LeftoverItem> = items.iter().filter(|i| i.checked).collect();
    if checked.is_empty() {
        return report;
    }

    // 1. Collect & back up registry items first.
    let reg_items: Vec<&LeftoverItem> = checked
        .iter()
        .copied()
        .filter(|i| i.kind.is_registry())
        .collect();

    if !reg_items.is_empty() {
        let mut backup_keys: Vec<RegBackupKey> = Vec::new();
        for item in &reg_items {
            match item.kind {
                LeftoverKind::RegistryKey => {
                    if !is_protected_registry_key(&item.path) {
                        backup_keys.extend(snapshot_registry_tree(&item.path));
                    }
                }
                LeftoverKind::RegistryValue => {
                    if let Some(val_name) = &item.value_name
                        && let Some(snap) = snapshot_registry_value(&item.path, val_name)
                    {
                        backup_keys.push(snap);
                    }
                }
                _ => {}
            }
        }

        let backup_ok = if backup_keys.is_empty() {
            true
        } else {
            match save_reg_backup(backup_dir, app_name, &backup_keys) {
                Ok(path) => {
                    report.backup_path = Some(path);
                    true
                }
                Err(e) => {
                    report.failed.push((
                        "Registry backup".into(),
                        format!("Skipped registry deletion because .reg backup failed: {e}"),
                    ));
                    false
                }
            }
        };

        if backup_ok {
            for item in &reg_items {
                let res = match item.kind {
                    LeftoverKind::RegistryKey => {
                        if is_protected_registry_key(&item.path) {
                            Err("Protected registry key".into())
                        } else {
                            delete_registry_key(&item.path)
                        }
                    }
                    LeftoverKind::RegistryValue => match &item.value_name {
                        Some(val_name) => delete_registry_value(&item.path, val_name),
                        None => Err("Missing value name".into()),
                    },
                    _ => Ok(()),
                };
                match res {
                    Ok(()) => report.removed_registry += 1,
                    Err(e) => report.failed.push((item.display_target(), e)),
                }
            }
        }
    }

    // 2. Collect safe filesystem items.
    let mut fs_paths: Vec<PathBuf> = Vec::new();
    for item in checked.iter().copied().filter(|i| !i.kind.is_registry()) {
        if is_protected_path(&item.path) {
            report
                .failed
                .push((item.path.clone(), "Protected system path".into()));
            continue;
        }
        let p = PathBuf::from(&item.path);
        if p.exists() {
            fs_paths.push(p);
        }
    }

    if !fs_paths.is_empty() {
        if permanent_files {
            for path in &fs_paths {
                let res = if path.is_dir() {
                    fs::remove_dir_all(path)
                } else {
                    fs::remove_file(path)
                };
                match res {
                    Ok(()) => report.removed_files += 1,
                    Err(e) => report
                        .failed
                        .push((path.to_string_lossy().into_owned(), e.to_string())),
                }
            }
        } else {
            platform::move_to_recycle_bin(&fs_paths);
            for path in &fs_paths {
                if !path.exists() {
                    report.removed_files += 1;
                } else {
                    report.failed.push((
                        path.to_string_lossy().into_owned(),
                        "Could not move to Recycle Bin (in use or access denied)".into(),
                    ));
                }
            }
        }
    }

    report
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_WANTNUKEWARNING, FOFX_RECYCLEONDELETE,
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
    };
    use windows::core::{HSTRING, Result as WinResult};

    const ERROR_ELEVATION_REQUIRED: i32 = 740;
    const POLL_INTERVAL_MS: u64 = 200;
    const GRACE_RESNAPSHOT_MS: u64 = 350;
    const AWAIT_POLL_MS: u64 = 350;
    const SETTLE_AFTER_REMOVAL_MS: u64 = 750;

    enum SpawnedProcess {
        StdChild(std::process::Child),
        ShellHandle(windows_sys::Win32::Foundation::HANDLE, u32),
    }

    impl SpawnedProcess {
        fn pid(&self) -> u32 {
            match self {
                Self::StdChild(c) => c.id(),
                Self::ShellHandle(_, pid) => *pid,
            }
        }

        /// Returns `Some(exit_code)` once the initial process has exited, or `None` if still alive.
        fn try_exit_code(&mut self) -> Option<Option<i32>> {
            use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
            use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};

            match self {
                Self::StdChild(child) => match child.try_wait() {
                    Ok(Some(status)) => Some(status.code()),
                    Ok(None) => None,
                    Err(_) => Some(None),
                },
                Self::ShellHandle(h, _) => {
                    if h.is_null() {
                        return Some(None);
                    }
                    let wait = unsafe { WaitForSingleObject(*h, 0) };
                    if wait == WAIT_OBJECT_0 {
                        let mut code: u32 = 0;
                        let exit = if unsafe { GetExitCodeProcess(*h, &mut code) } != 0 {
                            Some(code as i32)
                        } else {
                            None
                        };
                        Some(exit)
                    } else {
                        None
                    }
                }
            }
        }
    }

    impl Drop for SpawnedProcess {
        fn drop(&mut self) {
            if let Self::ShellHandle(h, _) = self
                && !h.is_null()
            {
                unsafe {
                    windows_sys::Win32::Foundation::CloseHandle(*h);
                }
                *h = std::ptr::null_mut();
            }
        }
    }

    fn snapshot_processes() -> Vec<(u32, u32, String)> {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        };

        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return Vec::new();
        }

        let mut out = Vec::new();
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                out.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
                if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                    break;
                }
            }
        }

        unsafe {
            CloseHandle(snap);
        }
        out
    }

    fn process_image_path(pid: u32) -> Option<PathBuf> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        };

        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
        unsafe {
            CloseHandle(handle);
        }
        if ok != 0 && len > 0 {
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        } else {
            None
        }
    }

    fn spawn_uninstaller(exe: &str, args: &str) -> Result<(SpawnedProcess, bool), UninstallError> {
        let mut cmd = Command::new(exe);
        if !args.is_empty() {
            cmd.raw_arg(args);
        }
        match cmd.spawn() {
            Ok(child) => Ok((SpawnedProcess::StdChild(child), false)),
            Err(e) if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
                spawn_elevated(exe, args).map(|p| (p, true))
            }
            Err(e) => Err(UninstallError::LaunchFailed(e.to_string())),
        }
    }

    fn spawn_elevated(exe: &str, args: &str) -> Result<SpawnedProcess, UninstallError> {
        use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
        use windows_sys::Win32::System::Threading::GetProcessId;
        use windows_sys::Win32::UI::Shell::{
            SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let to_wide = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
        let verb = to_wide(OsStr::new("runas"));
        let file = to_wide(OsStr::new(exe));
        let params = to_wide(OsStr::new(args));

        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = if args.is_empty() {
            std::ptr::null()
        } else {
            params.as_ptr()
        };
        info.nShow = SW_SHOWNORMAL;

        let ok = unsafe { ShellExecuteExW(&mut info) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_CANCELLED {
                return Err(UninstallError::UserCancelledUac);
            }
            return Err(UninstallError::LaunchFailed(format!(
                "ShellExecuteExW error {err}"
            )));
        }

        let pid = if info.hProcess.is_null() {
            0
        } else {
            unsafe { GetProcessId(info.hProcess) }
        };
        Ok(SpawnedProcess::ShellHandle(info.hProcess, pid))
    }

    pub fn run_and_wait_tree<F>(
        app: &InstalledApp,
        exe: &str,
        args: &str,
        mut on_tick: F,
    ) -> Result<UninstallOutcome, UninstallError>
    where
        F: FnMut(UninstallPhase) -> WaitAction,
    {
        use std::time::Duration;

        let existed_before = registry_key_exists(&app.registry_full_path);
        let install_dir = app.install_location.as_deref();
        let install_dir_existed_before = install_dir.is_some_and(Path::exists);
        let install_dir_lower =
            install_dir.map(|p| p.to_string_lossy().to_ascii_lowercase());

        let baseline_pids: HashSet<u32> = snapshot_processes()
            .into_iter()
            .map(|(pid, _, _)| pid)
            .collect();
        let self_pid = std::process::id();
        let uninstaller_stem = Path::new(exe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");

        let (mut proc_handle, elevated_via_uac) = spawn_uninstaller(exe, args)?;
        let mut tracked: HashSet<u32> = HashSet::new();
        if proc_handle.pid() != 0 {
            tracked.insert(proc_handle.pid());
        }

        let mut initial_exit_code: Option<i32> = None;
        let mut initial_exited = false;
        let mut grace_checked = false;

        // Phase 1: Wait until the initial process AND its descendant / helper processes exit.
        loop {
            match on_tick(UninstallPhase::RunningProcess) {
                WaitAction::Cancel => {
                    return Ok(UninstallOutcome {
                        exit_code: None,
                        elevated_via_uac,
                        cancelled: true,
                    });
                }
                WaitAction::ProceedToScan => {
                    return Ok(UninstallOutcome {
                        exit_code: initial_exit_code,
                        elevated_via_uac,
                        cancelled: false,
                    });
                }
                WaitAction::Continue => {}
            }

            if !initial_exited && let Some(code) = proc_handle.try_exit_code() {
                initial_exited = true;
                initial_exit_code = code;
            }

            let snap = snapshot_processes();

            // Also track any newly spawned process whose image lives inside the app's install dir.
            if let Some(dir_lower) = &install_dir_lower {
                for (pid, _, _) in &snap {
                    if *pid != 0
                        && *pid != self_pid
                        && !baseline_pids.contains(pid)
                        && !tracked.contains(pid)
                        && let Some(img) = process_image_path(*pid)
                        && img.to_string_lossy().to_ascii_lowercase().starts_with(dir_lower)
                    {
                        tracked.insert(*pid);
                    }
                }
            }

            let any_tracked_alive = expand_tracked_pids(
                &snap,
                &baseline_pids,
                self_pid,
                uninstaller_stem,
                &mut tracked,
            );

            if initial_exited && !any_tracked_alive {
                if !grace_checked {
                    // Catch the brief hand-off window where a bootstrapper exits right after
                    // spawning a temp copy (e.g. NSIS `~nsu.tmp\Au_.exe` or Inno `unins000.exe`).
                    grace_checked = true;
                    std::thread::sleep(Duration::from_millis(GRACE_RESNAPSHOT_MS));
                    continue;
                }
                break;
            }

            grace_checked = false;
            std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
        }

        // Phase 2: If the app's Uninstall registry key AND install folder are STILL present,
        // either a detached uninstaller window is still open on screen or the user cancelled it.
        // Do NOT prematurely scan the still-installed app as leftovers!
        let still_registered = existed_before && registry_key_exists(&app.registry_full_path);
        let dir_still_present =
            !install_dir_existed_before || install_dir.is_some_and(Path::exists);

        if still_registered && dir_still_present {
            loop {
                match on_tick(UninstallPhase::AwaitingRemoval) {
                    WaitAction::Cancel => {
                        return Ok(UninstallOutcome {
                            exit_code: initial_exit_code,
                            elevated_via_uac,
                            cancelled: true,
                        });
                    }
                    WaitAction::ProceedToScan => {
                        return Ok(UninstallOutcome {
                            exit_code: initial_exit_code,
                            elevated_via_uac,
                            cancelled: false,
                        });
                    }
                    WaitAction::Continue => {}
                }

                let reg_gone = !registry_key_exists(&app.registry_full_path);
                let dir_gone =
                    install_dir_existed_before && install_dir.is_some_and(|p| !p.exists());
                if reg_gone || dir_gone {
                    std::thread::sleep(Duration::from_millis(SETTLE_AFTER_REMOVAL_MS));
                    break;
                }

                std::thread::sleep(Duration::from_millis(AWAIT_POLL_MS));
            }
        } else {
            // Brief settle so trailing file deletions complete before leftover scan.
            std::thread::sleep(Duration::from_millis(500));
        }

        Ok(UninstallOutcome {
            exit_code: initial_exit_code,
            elevated_via_uac,
            cancelled: false,
        })
    }

    pub fn move_to_recycle_bin(paths: &[PathBuf]) {
        let _ = recycle(paths);
    }

    fn recycle(paths: &[PathBuf]) -> WinResult<()> {
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let needs_uninit = init.is_ok();
            let res = (|| -> WinResult<()> {
                let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                op.SetOperationFlags(
                    FOFX_RECYCLEONDELETE
                        | FOF_NOCONFIRMATION
                        | FOF_WANTNUKEWARNING
                        | FOF_NOERRORUI,
                )?;
                let mut queued = false;
                for path in paths {
                    if let Ok(item) =
                        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path.as_os_str()), None)
                    {
                        op.DeleteItem(&item, None)?;
                        queued = true;
                    }
                }
                if queued {
                    op.PerformOperations()?;
                }
                Ok(())
            })();
            if needs_uninit {
                CoUninitialize();
            }
            res
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn run_and_wait_tree<F>(
        _app: &InstalledApp,
        _exe: &str,
        _args: &str,
        _on_tick: F,
    ) -> Result<UninstallOutcome, UninstallError>
    where
        F: FnMut(UninstallPhase) -> WaitAction,
    {
        Err(UninstallError::LaunchFailed("Windows only".into()))
    }

    pub fn move_to_recycle_bin(paths: &[PathBuf]) {
        for p in paths {
            if p.is_dir() {
                let _ = fs::remove_dir_all(p);
            } else {
                let _ = fs::remove_file(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::leftovers::{Confidence, LeftoverReason};

    #[test]
    fn delete_leftovers_blocks_protected_paths_and_removes_temp_files() {
        let base = std::env::temp_dir().join(format!("rustuninstall-del-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let safe_dir = base.join("FakeApp");
        let backup_dir = base.join("backups");
        fs::create_dir_all(&safe_dir).unwrap();
        fs::write(safe_dir.join("a.txt"), b"hello").unwrap();

        let items = vec![
            LeftoverItem {
                kind: LeftoverKind::Directory,
                confidence: Confidence::High,
                path: safe_dir.to_string_lossy().into_owned(),
                value_name: None,
                size_bytes: 5,
                reason: LeftoverReason::RemainingInstallDir,
                checked: true,
            },
            LeftoverItem {
                kind: LeftoverKind::Directory,
                confidence: Confidence::High,
                path: r"C:\Windows".into(),
                value_name: None,
                size_bytes: 0,
                reason: LeftoverReason::RemainingInstallDir,
                checked: true,
            },
        ];

        // Use permanent_files = true inside temp dir so we don't pollute the user's real Recycle Bin.
        let report = delete_leftovers(&items, "FakeApp", true, &backup_dir);
        assert_eq!(report.removed_files, 1);
        assert!(!safe_dir.exists());
        assert_eq!(report.failed.len(), 1);
        assert!(report.failed[0].0.contains("Windows"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn tracks_transitive_descendants_and_temp_uninstaller_helpers() {
        let baseline: HashSet<u32> = [100, 200, 300].into_iter().collect();
        let snapshot = vec![
            (100, 4, "explorer.exe".into()),
            (200, 100, "chrome.exe".into()),
            (500, 100, "cmd.exe".into()),          // unrelated new process
            (601, 600, "helper.exe".into()),       // direct child of initial pid 600
            (602, 601, "cleanup.exe".into()),      // grandchild of initial pid 600
            (700, 100, "Au_.exe".into()),          // detached NSIS temp copy
        ];

        let mut tracked: HashSet<u32> = [600].into_iter().collect();
        let alive = expand_tracked_pids(&snapshot, &baseline, 999, "uninstall", &mut tracked);

        assert!(alive);
        assert!(tracked.contains(&601));
        assert!(tracked.contains(&602));
        assert!(tracked.contains(&700));
        assert!(!tracked.contains(&500));
        assert!(!tracked.contains(&200));
    }

    #[test]
    fn helper_name_detection_ignores_normal_apps() {
        assert!(looks_like_uninstaller_helper("Au_.exe", "uninstall"));
        assert!(looks_like_uninstaller_helper("unins000.exe", "unins000"));
        assert!(looks_like_uninstaller_helper("_iu14D2N.tmp", "unins000"));
        assert!(looks_like_uninstaller_helper("GoLinkUninstall.exe", "GoLinkUninstall"));
        assert!(!looks_like_uninstaller_helper("chrome.exe", "uninstall"));
        assert!(!looks_like_uninstaller_helper("cmd.exe", "cmd"));
    }
}
