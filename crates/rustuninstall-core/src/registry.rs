//! Windows Registry enumeration, inspection, `.reg` backup generation, and safe deletion.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{InstalledApp, RegistryHive, filetime_to_date};
use crate::parse::{extract_msi_product_code, infer_install_location, parse_install_date};
use crate::protect::is_protected_registry_key;

/// A registry value captured for `.reg` backup export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegBackupValue {
    Sz(String),
    ExpandSz(Vec<u8>),
    MultiSz(Vec<u8>),
    Dword(u32),
    Qword(u64),
    Binary(Vec<u8>),
    Other { reg_type: u32, data: Vec<u8> },
}

/// A registry key and its values captured for `.reg` backup export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegBackupKey {
    /// Full key path, e.g. `HKEY_CURRENT_USER\Software\AcmeWidget`.
    pub path: String,
    /// `(value_name, value_data)` pairs; empty name means the `(Default)` value `@`.
    pub values: Vec<(String, RegBackupValue)>,
}

/// Formats a list of registry keys into a standard `Windows Registry Editor Version 5.00` `.reg`
/// text document that can be double-clicked in Windows Explorer to restore the deleted keys.
pub fn generate_reg_backup(keys: &[RegBackupKey]) -> String {
    let mut out = String::from("Windows Registry Editor Version 5.00\r\n");
    for key in keys {
        out.push_str("\r\n[");
        out.push_str(&key.path);
        out.push_str("]\r\n");
        for (name, val) in &key.values {
            if name.is_empty() {
                out.push('@');
            } else {
                out.push('"');
                out.push_str(&escape_reg_string(name));
                out.push('"');
            }
            out.push('=');
            match val {
                RegBackupValue::Sz(s) => {
                    out.push('"');
                    out.push_str(&escape_reg_string(s));
                    out.push('"');
                }
                RegBackupValue::Dword(n) => {
                    out.push_str(&format!("dword:{n:08x}"));
                }
                RegBackupValue::Qword(n) => {
                    let bytes = n.to_le_bytes();
                    out.push_str("hex(b):");
                    out.push_str(&format_hex_bytes(&bytes));
                }
                RegBackupValue::ExpandSz(bytes) => {
                    out.push_str("hex(2):");
                    out.push_str(&format_hex_bytes(bytes));
                }
                RegBackupValue::MultiSz(bytes) => {
                    out.push_str("hex(7):");
                    out.push_str(&format_hex_bytes(bytes));
                }
                RegBackupValue::Binary(bytes) => {
                    out.push_str("hex:");
                    out.push_str(&format_hex_bytes(bytes));
                }
                RegBackupValue::Other { reg_type, data } => {
                    out.push_str(&format!("hex({reg_type:x}):"));
                    out.push_str(&format_hex_bytes(data));
                }
            }
            out.push_str("\r\n");
        }
    }
    out
}

fn escape_reg_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            '\r' | '\n' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

fn format_hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Default local backup directory: `%LOCALAPPDATA%\RustUninstall\backups`.
pub fn default_backup_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local).join("RustUninstall").join("backups")
    } else {
        std::env::temp_dir().join("RustUninstall").join("backups")
    }
}

/// Writes `keys` to a timestamped `.reg` file inside `backup_dir` encoded as UTF-16LE with BOM
/// (the native format expected by `regedit.exe` on Windows).
pub fn save_reg_backup(
    backup_dir: &Path,
    app_name: &str,
    keys: &[RegBackupKey],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(backup_dir)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let sanitized: String = app_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let sanitized = sanitized.trim_matches('_');
    let slug = if sanitized.is_empty() {
        "app"
    } else {
        sanitized
    };
    let path = backup_dir.join(format!("{ts}-{slug}.reg"));
    let text = generate_reg_backup(keys);
    // Encode as UTF-16LE with BOM (0xFF, 0xFE) so non-ASCII app names/paths restore cleanly.
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(&path, bytes)?;
    Ok(path)
}

/// Lists all installed applications across the 4 standard Windows Uninstall registry locations.
/// Returns all valid entries (including system components & updates, marked via flags so the UI
/// can filter cleanly).
pub fn list_installed_apps() -> Vec<InstalledApp> {
    platform::list_installed_apps()
}

/// Checks whether a full registry key path (e.g. `HKEY_CURRENT_USER\Software\Foo`) exists.
pub fn registry_key_exists(full_path: &str) -> bool {
    platform::registry_key_exists(full_path)
}

/// Lists immediate subkey names under a full registry key path.
pub fn enum_registry_subkeys(full_path: &str) -> Vec<String> {
    platform::enum_registry_subkeys(full_path)
}

/// Lists `(value_name, string_data)` for all `REG_SZ` / `REG_EXPAND_SZ` values in a key.
pub fn enum_registry_string_values(full_path: &str) -> Vec<(String, String)> {
    platform::enum_registry_string_values(full_path)
}

/// Recursively reads a registry key and all its subkeys for `.reg` backup export.
pub fn snapshot_registry_tree(full_path: &str) -> Vec<RegBackupKey> {
    platform::snapshot_registry_tree(full_path)
}

/// Reads a single registry value into a `RegBackupKey` for `.reg` backup export.
pub fn snapshot_registry_value(full_path: &str, value_name: &str) -> Option<RegBackupKey> {
    platform::snapshot_registry_value(full_path, value_name)
}

/// Safely deletes a registry key tree after verifying `!is_protected_registry_key`.
pub fn delete_registry_key(full_path: &str) -> Result<(), String> {
    if is_protected_registry_key(full_path) {
        return Err(format!("Refused to delete protected registry key: {full_path}"));
    }
    platform::delete_registry_key(full_path)
}

/// Safely deletes a single registry value (e.g. a dead Run startup entry).
pub fn delete_registry_value(full_path: &str, value_name: &str) -> Result<(), String> {
    if value_name.trim().is_empty() {
        return Err("Refused to delete unnamed default value".into());
    }
    platform::delete_registry_value(full_path, value_name)
}

/// Deduplicates entries that appear identically across 64-bit & 32-bit HKCU views.
pub(crate) fn deduplicate_apps(apps: Vec<InstalledApp>) -> Vec<InstalledApp> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(apps.len());
    for app in apps {
        let key = (
            app.registry_hive.root_name(),
            app.registry_subkey.to_lowercase(),
            app.display_name.to_lowercase(),
            app.display_version.as_deref().unwrap_or("").to_lowercase(),
        );
        if seen.insert(key) {
            out.push(app);
        }
    }
    out
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_32KEY,
        KEY_WOW64_64KEY, KEY_WRITE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_QWORD,
        REG_SZ, RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW,
        RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    struct RegKey(HKEY);

    impl Drop for RegKey {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }

    fn split_full_path(full_path: &str) -> Option<(HKEY, String, u32)> {
        let trimmed = full_path.trim().trim_end_matches('\\');
        let (root_str, sub) = trimmed.split_once('\\')?;
        let root = match root_str.to_uppercase().as_str() {
            "HKEY_LOCAL_MACHINE" | "HKLM" => HKEY_LOCAL_MACHINE,
            "HKEY_CURRENT_USER" | "HKCU" => HKEY_CURRENT_USER,
            _ => return None,
        };
        let sub_lower = sub.to_lowercase();
        if let Some(rest) = sub_lower.strip_prefix(r"software\wow6432node\") {
            // Open using the 32-bit view directly with `SOFTWARE\<rest>` so both 32-bit and 64-bit
            // processes resolve the exact WOW6432Node key.
            let orig_rest = &sub[r"software\wow6432node\".len()..];
            let _ = rest;
            Some((root, format!(r"SOFTWARE\{orig_rest}"), KEY_WOW64_32KEY))
        } else {
            Some((root, sub.to_string(), KEY_WOW64_64KEY))
        }
    }

    fn open_key(root: HKEY, sub: &str, access: u32) -> Option<RegKey> {
        let w = to_wide(sub);
        let mut hkey: HKEY = std::ptr::null_mut();
        let status = unsafe { RegOpenKeyExW(root, w.as_ptr(), 0, access, &mut hkey) };
        if status == ERROR_SUCCESS {
            Some(RegKey(hkey))
        } else {
            None
        }
    }

    fn query_string(hkey: HKEY, name: &str) -> Option<String> {
        let wname = to_wide(name);
        let mut reg_type: u32 = 0;
        let mut size: u32 = 0;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS || size == 0 {
            return None;
        }
        if reg_type != REG_SZ && reg_type != REG_EXPAND_SZ {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let units = (size as usize / 2).min(buf.len());
        let len = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
        let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    fn query_dword(hkey: HKEY, name: &str) -> Option<u32> {
        let wname = to_wide(name);
        let mut reg_type: u32 = 0;
        let mut val: u32 = 0;
        let mut size: u32 = 4;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                (&mut val as *mut u32).cast(),
                &mut size,
            )
        };
        if status == ERROR_SUCCESS && reg_type == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }

    fn query_last_write_time(hkey: HKEY) -> Option<u64> {
        let mut ft = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let status = unsafe {
            RegQueryInfoKeyW(
                hkey,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut ft,
            )
        };
        if status == ERROR_SUCCESS {
            Some(((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64))
        } else {
            None
        }
    }

    fn enum_subkeys_of_handle(hkey: HKEY) -> Vec<String> {
        let mut names = Vec::new();
        let mut index: u32 = 0;
        let mut buf = [0u16; 260];
        loop {
            let mut len = buf.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status == ERROR_SUCCESS {
                names.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            index += 1;
        }
        names
    }

    pub fn list_installed_apps() -> Vec<InstalledApp> {
        let mut apps = Vec::new();
        for hive in RegistryHive::ALL {
            let (root, access_view) = match hive {
                RegistryHive::Hklm64 => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
                RegistryHive::Hklm32 => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
                RegistryHive::Hkcu64 => (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
                RegistryHive::Hkcu32 => (HKEY_CURRENT_USER, KEY_WOW64_32KEY),
            };
            let base_subpath = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
            let Some(parent) = open_key(root, base_subpath, KEY_READ | access_view) else {
                continue;
            };
            for subkey in enum_subkeys_of_handle(parent.0) {
                let Some(child) = open_key(parent.0, &subkey, KEY_READ | access_view) else {
                    continue;
                };
                let Some(display_name) = query_string(child.0, "DisplayName") else {
                    continue;
                };

                let publisher = query_string(child.0, "Publisher");
                let display_version = query_string(child.0, "DisplayVersion");
                let uninstall_string = query_string(child.0, "UninstallString");
                let quiet_uninstall_string = query_string(child.0, "QuietUninstallString");
                let display_icon = query_string(child.0, "DisplayIcon");
                let raw_install_location = query_string(child.0, "InstallLocation");
                let url_info_about = query_string(child.0, "URLInfoAbout");
                let parent_key_name = query_string(child.0, "ParentKeyName");
                let release_type = query_string(child.0, "ReleaseType");

                let is_system_component = query_dword(child.0, "SystemComponent") == Some(1);
                let is_windows_installer = query_dword(child.0, "WindowsInstaller") == Some(1);
                let is_windows_update = parent_key_name.is_some()
                    || release_type.as_deref().is_some_and(|rt| {
                        let lower = rt.to_lowercase();
                        lower.contains("update") || lower.contains("hotfix")
                    })
                    || display_name.starts_with("KB")
                        && display_name[2..].chars().take(6).all(|c| c.is_ascii_digit());

                let estimated_size_bytes = query_dword(child.0, "EstimatedSize")
                    .map(|kb| u64::from(kb) * 1024)
                    .unwrap_or(0);

                let (install_date, install_date_raw) = query_string(child.0, "InstallDate")
                    .as_deref()
                    .and_then(parse_install_date)
                    .or_else(|| query_last_write_time(child.0).and_then(filetime_to_date))
                    .map_or((None, 0), |(s, n)| (Some(s), n));

                let (install_location, inferred_install_location) = infer_install_location(
                    raw_install_location.as_deref(),
                    display_icon.as_deref(),
                    uninstall_string.as_deref(),
                )
                .map_or((None, false), |(p, inf)| (Some(p), inf));

                let msi_product_code =
                    extract_msi_product_code(&subkey, uninstall_string.as_deref());

                let full_path = hive.full_key_path(&subkey);
                let id = format!("{hive:?}:{subkey}");

                apps.push(InstalledApp {
                    id,
                    registry_hive: hive,
                    registry_subkey: subkey,
                    registry_full_path: full_path,
                    display_name,
                    publisher,
                    display_version,
                    install_date,
                    install_date_raw,
                    estimated_size_bytes,
                    install_location,
                    inferred_install_location,
                    uninstall_string,
                    quiet_uninstall_string,
                    display_icon,
                    msi_product_code,
                    url_info_about,
                    is_system_component,
                    is_windows_update,
                    is_windows_installer,
                });
            }
        }
        deduplicate_apps(apps)
    }

    pub fn registry_key_exists(full_path: &str) -> bool {
        let Some((root, sub, view)) = split_full_path(full_path) else {
            return false;
        };
        open_key(root, &sub, KEY_READ | view).is_some()
    }

    pub fn enum_registry_subkeys(full_path: &str) -> Vec<String> {
        let Some((root, sub, view)) = split_full_path(full_path) else {
            return Vec::new();
        };
        let Some(key) = open_key(root, &sub, KEY_READ | view) else {
            return Vec::new();
        };
        enum_subkeys_of_handle(key.0)
    }

    pub fn enum_registry_string_values(full_path: &str) -> Vec<(String, String)> {
        let Some((root, sub, view)) = split_full_path(full_path) else {
            return Vec::new();
        };
        let Some(key) = open_key(root, &sub, KEY_READ | view) else {
            return Vec::new();
        };
        let mut results = Vec::new();
        for (name, val) in read_all_values(key.0) {
            match val {
                RegBackupValue::Sz(s) => results.push((name, s)),
                RegBackupValue::ExpandSz(bytes) => {
                    let s = utf16le_bytes_to_string(&bytes);
                    results.push((name, s));
                }
                _ => {}
            }
        }
        results
    }

    fn utf16le_bytes_to_string(bytes: &[u8]) -> String {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let len = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..len])
    }

    fn read_all_values(hkey: HKEY) -> Vec<(String, RegBackupValue)> {
        let mut out = Vec::new();
        let mut index: u32 = 0;
        let mut name_buf = vec![0u16; 512];
        let mut data_buf = vec![0u8; 4096];

        loop {
            let mut name_len = name_buf.len() as u32;
            let mut data_len = data_buf.len() as u32;
            let mut reg_type: u32 = 0;
            let status = unsafe {
                RegEnumValueW(
                    hkey,
                    index,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null_mut(),
                    &mut reg_type,
                    data_buf.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status == ERROR_MORE_DATA {
                if (data_len as usize) > data_buf.len() {
                    data_buf.resize(data_len as usize, 0);
                }
                if (name_len as usize) + 1 > name_buf.len() {
                    name_buf.resize(name_len as usize + 1, 0);
                }
                continue;
            }
            if status == ERROR_SUCCESS {
                let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let raw = &data_buf[..data_len as usize];
                let val = decode_value(reg_type, raw);
                out.push((name, val));
            }
            index += 1;
        }
        out
    }

    fn decode_value(reg_type: u32, raw: &[u8]) -> RegBackupValue {
        match reg_type {
            REG_SZ => RegBackupValue::Sz(utf16le_bytes_to_string(raw)),
            REG_EXPAND_SZ => RegBackupValue::ExpandSz(raw.to_vec()),
            REG_MULTI_SZ => RegBackupValue::MultiSz(raw.to_vec()),
            REG_DWORD if raw.len() >= 4 => {
                RegBackupValue::Dword(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
            }
            REG_QWORD if raw.len() >= 8 => RegBackupValue::Qword(u64::from_le_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ])),
            REG_BINARY => RegBackupValue::Binary(raw.to_vec()),
            _ => RegBackupValue::Other {
                reg_type,
                data: raw.to_vec(),
            },
        }
    }

    pub fn snapshot_registry_tree(full_path: &str) -> Vec<RegBackupKey> {
        let Some((root, sub, view)) = split_full_path(full_path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        snapshot_recursive(root, &sub, view, full_path, &mut out, 0);
        out
    }

    fn snapshot_recursive(
        root: HKEY,
        sub: &str,
        view: u32,
        display_path: &str,
        out: &mut Vec<RegBackupKey>,
        depth: usize,
    ) {
        if depth > 16 {
            return;
        }
        let Some(key) = open_key(root, sub, KEY_READ | view) else {
            return;
        };
        let values = read_all_values(key.0);
        out.push(RegBackupKey {
            path: display_path.to_string(),
            values,
        });
        for child_name in enum_subkeys_of_handle(key.0) {
            let child_sub = format!(r"{sub}\{child_name}");
            let child_display = format!(r"{display_path}\{child_name}");
            snapshot_recursive(root, &child_sub, view, &child_display, out, depth + 1);
        }
    }

    pub fn snapshot_registry_value(full_path: &str, value_name: &str) -> Option<RegBackupKey> {
        let (root, sub, view) = split_full_path(full_path)?;
        let key = open_key(root, &sub, KEY_READ | view)?;
        let values: Vec<_> = read_all_values(key.0)
            .into_iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(value_name))
            .collect();
        if values.is_empty() {
            return None;
        }
        Some(RegBackupKey {
            path: full_path.to_string(),
            values,
        })
    }

    pub fn delete_registry_key(full_path: &str) -> Result<(), String> {
        let Some((root, sub, view)) = split_full_path(full_path) else {
            return Err(format!("Invalid registry path: {full_path}"));
        };
        let Some((parent_sub, leaf)) = sub.rsplit_once('\\') else {
            return Err(format!("Refused to delete top-level key: {full_path}"));
        };
        let Some(parent) = open_key(root, parent_sub, KEY_WRITE | view) else {
            return Err(format!("Could not open parent key for: {full_path}"));
        };
        let leaf_w = to_wide(leaf);
        let status = unsafe { RegDeleteTreeW(parent.0, leaf_w.as_ptr()) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("RegDeleteTreeW failed (code {status}) for {full_path}"))
        }
    }

    pub fn delete_registry_value(full_path: &str, value_name: &str) -> Result<(), String> {
        let Some((root, sub, view)) = split_full_path(full_path) else {
            return Err(format!("Invalid registry path: {full_path}"));
        };
        let Some(key) = open_key(root, &sub, KEY_SET_VALUE | view) else {
            return Err(format!("Could not open key for write: {full_path}"));
        };
        let wname = to_wide(value_name);
        let status = unsafe { RegDeleteValueW(key.0, wname.as_ptr()) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!(
                "RegDeleteValueW failed (code {status}) for {full_path}\\{value_name}"
            ))
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn list_installed_apps() -> Vec<InstalledApp> {
        Vec::new()
    }
    pub fn registry_key_exists(_full_path: &str) -> bool {
        false
    }
    pub fn enum_registry_subkeys(_full_path: &str) -> Vec<String> {
        Vec::new()
    }
    pub fn enum_registry_string_values(_full_path: &str) -> Vec<(String, String)> {
        Vec::new()
    }
    pub fn snapshot_registry_tree(_full_path: &str) -> Vec<RegBackupKey> {
        Vec::new()
    }
    pub fn snapshot_registry_value(_full_path: &str, _value_name: &str) -> Option<RegBackupKey> {
        None
    }
    pub fn delete_registry_key(_full_path: &str) -> Result<(), String> {
        Err("Not supported on non-Windows".into())
    }
    pub fn delete_registry_value(_full_path: &str, _value_name: &str) -> Result<(), String> {
        Err("Not supported on non-Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_reg_backup_text() {
        let keys = vec![RegBackupKey {
            path: r"HKEY_CURRENT_USER\Software\AcmeWidget".into(),
            values: vec![
                ("".into(), RegBackupValue::Sz("DefaultVal".into())),
                (
                    "InstallPath".into(),
                    RegBackupValue::Sz(r#"C:\Program Files\Acme "Pro"\app.exe"#.into()),
                ),
                ("Version".into(), RegBackupValue::Dword(0x0000_0102)),
                ("Flags".into(), RegBackupValue::Binary(vec![0x01, 0xAB, 0xFF])),
            ],
        }];

        let reg = generate_reg_backup(&keys);
        assert!(reg.starts_with("Windows Registry Editor Version 5.00\r\n"));
        assert!(reg.contains(r"[HKEY_CURRENT_USER\Software\AcmeWidget]"));
        assert!(reg.contains(r#"@="DefaultVal""#));
        assert!(reg.contains(r#""InstallPath"="C:\\Program Files\\Acme \"Pro\"\\app.exe""#));
        assert!(reg.contains(r#""Version"=dword:00000102"#));
        assert!(reg.contains(r#""Flags"=hex:01,ab,ff"#));
    }

    #[test]
    fn saves_utf16le_reg_backup_file() {
        let dir = std::env::temp_dir().join(format!(
            "rustuninstall-reg-backup-test-{}",
            std::process::id()
        ));
        let keys = vec![RegBackupKey {
            path: r"HKEY_CURRENT_USER\Software\TestApp".into(),
            values: vec![("Name".into(), RegBackupValue::Sz("測試程式".into()))],
        }];
        let path = save_reg_backup(&dir, "Test App (v1.0)", &keys).expect("save backup");
        let raw = fs::read(&path).expect("read backup");
        assert!(raw.starts_with(&[0xFF, 0xFE]), "UTF-16LE BOM");
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let decoded = String::from_utf16(&units).expect("valid utf16");
        assert!(decoded.contains("Windows Registry Editor Version 5.00"));
        assert!(decoded.contains("測試程式"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn read_only_enumeration_smoke_test() {
        let apps = list_installed_apps();
        // Every Windows machine has at least a handful of installed entries.
        assert!(!apps.is_empty(), "expected installed apps on Windows");
        assert!(apps.iter().all(|a| !a.display_name.is_empty()));
    }
}
