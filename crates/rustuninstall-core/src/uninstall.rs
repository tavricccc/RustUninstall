//! Running official uninstallers and safely removing confirmed leftover files & registry keys.

use std::fs;
use std::path::{Path, PathBuf};

use crate::leftovers::{LeftoverItem, LeftoverKind};
use crate::model::InstalledApp;
use crate::parse::parse_uninstall_command;
use crate::protect::{is_protected_path, is_protected_registry_key};
use crate::registry::{
    RegBackupKey, delete_registry_key, delete_registry_value, save_reg_backup,
    snapshot_registry_tree, snapshot_registry_value,
};

#[derive(Debug, Clone)]
pub struct UninstallOutcome {
    pub exit_code: Option<i32>,
    pub elevated_via_uac: bool,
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

/// Launches the application's official uninstaller and waits until it exits.
/// If the uninstaller requires elevation and we are not elevated, invokes UAC (`runas`) and waits.
pub fn run_official_uninstaller(
    app: &InstalledApp,
    quiet: bool,
) -> Result<UninstallOutcome, UninstallError> {
    let raw = app
        .preferred_uninstall_string(quiet)
        .ok_or(UninstallError::NoUninstallCommand)?;
    let parsed = parse_uninstall_command(raw)
        .ok_or_else(|| UninstallError::InvalidCommand(raw.to_string()))?;

    platform::run_and_wait(&parsed.executable, &parsed.arguments)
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

    pub fn run_and_wait(exe: &str, args: &str) -> Result<UninstallOutcome, UninstallError> {
        let mut cmd = Command::new(exe);
        if !args.is_empty() {
            cmd.raw_arg(args);
        }
        match cmd.status() {
            Ok(status) => Ok(UninstallOutcome {
                exit_code: status.code(),
                elevated_via_uac: false,
            }),
            Err(e) if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
                run_elevated_and_wait(exe, args)
            }
            Err(e) => Err(UninstallError::LaunchFailed(e.to_string())),
        }
    }

    fn run_elevated_and_wait(exe: &str, args: &str) -> Result<UninstallOutcome, UninstallError> {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, INFINITE, WaitForSingleObject,
        };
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

        let mut exit_code: Option<i32> = None;
        if !info.hProcess.is_null() {
            unsafe {
                WaitForSingleObject(info.hProcess, INFINITE);
                let mut code: u32 = 0;
                if GetExitCodeProcess(info.hProcess, &mut code) != 0 {
                    exit_code = Some(code as i32);
                }
                CloseHandle(info.hProcess);
            }
        }

        Ok(UninstallOutcome {
            exit_code,
            elevated_via_uac: true,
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

    pub fn run_and_wait(_exe: &str, _args: &str) -> Result<UninstallOutcome, UninstallError> {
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
}
