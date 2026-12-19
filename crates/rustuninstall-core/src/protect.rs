//! Hard protection rules: paths, registry keys, shared runtimes, and Publisher collision checks.
//!
//! Adapted and expanded from RustTree's `protect.rs`. Any item flagged here is NEVER offered for
//! deletion and NEVER deleted even if passed directly to the removal engine.

use std::collections::HashMap;

use crate::InstalledApp;

/// Folders directly under a drive that Windows or installed programs need.
const DRIVE_FOLDERS: [&str; 14] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "users",
    "recovery",
    "boot",
    "efi",
    "perflogs",
    "system volume information",
    "$recycle.bin",
    "$winreagent",
    "msocache",
    "intel",
];

/// Files directly under a drive that Windows keeps in use.
const DRIVE_FILES: [&str; 8] = [
    "pagefile.sys",
    "swapfile.sys",
    "hiberfil.sys",
    "dumpstack.log.tmp",
    "dumpstack.log",
    "bootmgr",
    "bootnxt",
    "bootsect.bak",
];

/// Folders in a user's profile that hold the settings or personal data of every program.
const PROFILE_FOLDERS: [&str; 15] = [
    "appdata",
    r"appdata\local",
    r"appdata\locallow",
    r"appdata\roaming",
    r"appdata\local\temp",
    r"appdata\local\programs",
    r"appdata\local\microsoft",
    r"appdata\roaming\microsoft",
    r"appdata\roaming\microsoft\windows",
    r"appdata\roaming\microsoft\windows\start menu",
    r"appdata\roaming\microsoft\windows\start menu\programs",
    "desktop",
    "documents",
    "downloads",
    "saved games",
];

/// Protected subfolders directly under `Program Files`, `Program Files (x86)`, or `ProgramData`.
const PROTECTED_SHARED_SUBFOLDERS: [&str; 16] = [
    "common files",
    "windowsapps",
    "windows defender",
    "windows defender advanced threat protection",
    "windows mail",
    "windows media player",
    "windows nt",
    "windows photo viewer",
    "windows portable devices",
    "windows security",
    "windowspowershell",
    "internet explorer",
    "microsoft",
    "dotnet",
    "reference assemblies",
    "msbuild",
];

/// Generic / system vendor names whose top-level folder or Software registry key must NEVER be
/// deleted wholesale by a leftover scanner.
const PROTECTED_VENDOR_ROOTS: [&str; 10] = [
    "microsoft",
    "windows",
    "microsoft corporation",
    "intel",
    "intel corporation",
    "amd",
    "advanced micro devices",
    "nvidia",
    "nvidia corporation",
    "realtek",
];

/// Keywords indicating a shared runtime or driver package whose folders must not be heuristically
/// swept.
const SHARED_RUNTIME_MARKERS: [&str; 11] = [
    "visual c++",
    "vc++",
    "vcredist",
    "microsoft .net",
    ".net runtime",
    ".net desktop runtime",
    ".net sdk",
    "directx",
    "windows driver package",
    "vulkan runtime",
    "openal",
];

/// Whether deleting `path` could break Windows, user profiles, or shared runtimes.
/// Expects an absolute Windows path; relative or empty paths are always protected.
pub fn is_protected_path(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return true;
    }
    let normalized = trimmed.replace('/', "\\").to_lowercase();
    let Some((drive, rest)) = normalized.split_once(":\\") else {
        // UNC paths: protect server and share roots.
        let share = normalized
            .strip_prefix(r"\\")
            .map(|p| p.trim_end_matches('\\'));
        return share.is_none_or(|p| p.split('\\').count() <= 2);
    };
    let rest = rest.trim_end_matches('\\');
    if drive.len() != 1 || !drive.chars().all(|c| c.is_ascii_alphabetic()) || rest.is_empty() {
        return true;
    }

    let (top, inside) = rest.split_once('\\').unwrap_or((rest, ""));
    if inside.is_empty() {
        return top.starts_with('$') || DRIVE_FOLDERS.contains(&top) || DRIVE_FILES.contains(&top);
    }

    match top {
        // For an uninstaller, NEVER touch anything under C:\Windows.
        "windows"
        | "system volume information"
        | "$recycle.bin"
        | "$extend"
        | "recovery"
        | "boot"
        | "efi" => true,

        "program files" | "program files (x86)" | "programdata" => {
            let first = inside.split('\\').next().unwrap_or("");
            if PROTECTED_SHARED_SUBFOLDERS.contains(&first) {
                return true;
            }
            // Protect top-level vendor folders for core hardware/OS vendors.
            if !inside.contains('\\') && PROTECTED_VENDOR_ROOTS.contains(&first) {
                return true;
            }
            // Protect shared Start Menu root under ProgramData.
            if top == "programdata" && inside.starts_with(r"microsoft\windows\start menu") {
                return true;
            }
            false
        }

        "users" => match inside.split_once('\\') {
            None => true,
            Some((user, in_profile)) => {
                if user == "public" && !in_profile.contains('\\') {
                    return true;
                }
                if PROFILE_FOLDERS.contains(&in_profile) || in_profile.starts_with("ntuser.dat") {
                    return true;
                }
                // Protect vendor root inside AppData\Local or AppData\Roaming for OS/HW vendors.
                for prefix in [r"appdata\local\", r"appdata\roaming\", r"appdata\locallow\"] {
                    if let Some(rel) = in_profile.strip_prefix(prefix) {
                        if !rel.contains('\\') && PROTECTED_VENDOR_ROOTS.contains(&rel) {
                            return true;
                        }
                        if rel.starts_with(r"microsoft\windows\") {
                            return true;
                        }
                    }
                }
                false
            }
        },

        _ => false,
    }
}

/// Protected registry key prefixes/exact keys that must NEVER be deleted.
const PROTECTED_REG_EXACT: [&str; 18] = [
    "hklm",
    "hkcu",
    "hkey_local_machine",
    "hkey_current_user",
    r"hkey_local_machine\software",
    r"hkey_current_user\software",
    r"hkey_local_machine\software\wow6432node",
    r"hkey_current_user\software\wow6432node",
    r"hkey_local_machine\software\microsoft",
    r"hkey_current_user\software\microsoft",
    r"hkey_local_machine\software\wow6432node\microsoft",
    r"hkey_current_user\software\wow6432node\microsoft",
    r"hkey_local_machine\software\microsoft\windows",
    r"hkey_current_user\software\microsoft\windows",
    r"hkey_local_machine\software\microsoft\windows\currentversion\uninstall",
    r"hkey_current_user\software\microsoft\windows\currentversion\uninstall",
    r"hkey_local_machine\software\wow6432node\microsoft\windows\currentversion\uninstall",
    r"hkey_current_user\software\wow6432node\microsoft\windows\currentversion\uninstall",
];

const PROTECTED_REG_PREFIXES: [&str; 6] = [
    r"hkey_local_machine\system",
    r"hkey_local_machine\hardware",
    r"hkey_local_machine\sam",
    r"hkey_local_machine\security",
    r"hkey_local_machine\software\policies",
    r"hkey_current_user\software\policies",
];

/// Whether deleting `key_path` (full registry path) is forbidden.
pub fn is_protected_registry_key(key_path: &str) -> bool {
    let norm = normalize_reg_path(key_path);
    if norm.is_empty() {
        return true;
    }
    if PROTECTED_REG_EXACT.contains(&norm.as_str()) {
        return true;
    }
    if PROTECTED_REG_PREFIXES
        .iter()
        .any(|p| norm == *p || norm.starts_with(&format!(r"{p}\")))
    {
        return true;
    }
    // Must be at least 3 segments deep (e.g. HKEY_CURRENT_USER\Software\SomeApp).
    let segments: Vec<&str> = norm.split('\\').collect();
    if segments.len() < 3 {
        return true;
    }
    // Protect Run / RunOnce container keys themselves (individual values may be deleted, not the key).
    if norm.ends_with(r"\currentversion\run") || norm.ends_with(r"\currentversion\runonce") {
        return true;
    }
    // Protect `...\Software\Classes` and `...\Software\Microsoft\Windows NT`.
    if norm.contains(r"\software\classes") || norm.contains(r"\microsoft\windows nt") {
        return true;
    }
    // Protect top-level vendor keys for OS/hardware vendors under Software\.
    for prefix in [
        r"hkey_local_machine\software\",
        r"hkey_current_user\software\",
        r"hkey_local_machine\software\wow6432node\",
        r"hkey_current_user\software\wow6432node\",
    ] {
        if let Some(rest) = norm.strip_prefix(prefix)
            && !rest.contains('\\')
            && PROTECTED_VENDOR_ROOTS.contains(&rest)
        {
            return true;
        }
    }
    false
}

/// Normalizes `HKLM\...` / `HKCU\...` to lowercase `hkey_local_machine\...` / `hkey_current_user\...`.
pub fn normalize_reg_path(key_path: &str) -> String {
    let trimmed = key_path.trim().trim_end_matches('\\').to_lowercase();
    if let Some(rest) = trimmed.strip_prefix(r"hklm\") {
        format!(r"hkey_local_machine\{rest}")
    } else if let Some(rest) = trimmed.strip_prefix(r"hkcu\") {
        format!(r"hkey_current_user\{rest}")
    } else {
        trimmed
    }
}

/// Whether an app name looks like a shared runtime or driver that should not trigger broad leftover sweeps.
pub fn is_shared_runtime_app(display_name: &str) -> bool {
    let lower = display_name.to_lowercase();
    SHARED_RUNTIME_MARKERS.iter().any(|m| lower.contains(m))
}

/// Normalizes a publisher name for collision comparison (strips common corporate suffixes).
pub fn normalize_publisher(publisher: &str) -> String {
    let mut s = publisher.trim().to_lowercase();
    for suffix in [
        ", inc.",
        " inc.",
        " inc",
        ", llc",
        " llc",
        ", ltd.",
        " ltd.",
        " ltd",
        " corporation",
        " corp.",
        " corp",
        " co., ltd.",
        " gmbh",
        " s.a.",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim_end_matches([',', '.', ' ']).to_string();
        }
    }
    s.trim().to_string()
}

/// Tracks how many installed applications share each normalized Publisher.
///
/// If another installed app shares the same Publisher as the app being uninstalled, we NEVER
/// offer the parent `Publisher` folder or `Software\<Publisher>` registry key for deletion.
#[derive(Debug, Default, Clone)]
pub struct PublisherIndex {
    counts: HashMap<String, usize>,
}

impl PublisherIndex {
    pub fn from_apps(apps: &[InstalledApp]) -> Self {
        let mut counts = HashMap::new();
        for app in apps {
            if let Some(pub_name) = &app.publisher {
                let norm = normalize_publisher(pub_name);
                if !norm.is_empty() {
                    *counts.entry(norm).or_insert(0) += 1;
                }
            }
        }
        Self { counts }
    }

    /// Returns `true` if at least one *other* installed app shares this publisher, or if the
    /// publisher is a protected vendor root (like Microsoft, Intel, NVIDIA).
    pub fn has_collision(&self, publisher: Option<&str>) -> bool {
        let Some(pub_name) = publisher else {
            return false;
        };
        let norm = normalize_publisher(pub_name);
        if norm.is_empty() {
            return false;
        }
        if PROTECTED_VENDOR_ROOTS.contains(&norm.as_str()) {
            return true;
        }
        self.counts.get(&norm).copied().unwrap_or(0) > 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RegistryHive;

    fn mock_app(id: &str, name: &str, publisher: Option<&str>) -> InstalledApp {
        InstalledApp {
            id: id.into(),
            registry_hive: RegistryHive::Hklm64,
            registry_subkey: id.into(),
            registry_full_path: RegistryHive::Hklm64.full_key_path(id),
            display_name: name.into(),
            publisher: publisher.map(Into::into),
            display_version: None,
            install_date: None,
            install_date_raw: 0,
            estimated_size_bytes: 0,
            install_location: None,
            inferred_install_location: false,
            uninstall_string: Some("uninst.exe".into()),
            quiet_uninstall_string: None,
            display_icon: None,
            msi_product_code: None,
            url_info_about: None,
            is_system_component: false,
            is_windows_update: false,
            is_windows_installer: false,
        }
    }

    #[test]
    fn system_and_shared_paths_are_protected() {
        for path in [
            r"C:\",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\Temp\anything",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\Program Files\Common Files",
            r"C:\Program Files\Common Files\Something",
            r"C:\Program Files\Microsoft",
            r"C:\Program Files\dotnet",
            r"C:\ProgramData",
            r"C:\ProgramData\Microsoft\Windows\Start Menu",
            r"C:\Users\tav",
            r"C:\Users\tav\AppData",
            r"C:\Users\tav\AppData\Local",
            r"C:\Users\tav\AppData\Roaming",
            r"C:\Users\tav\AppData\Local\Programs",
            r"C:\Users\tav\AppData\Local\Microsoft",
            r"C:\Users\tav\Desktop",
            r"C:\Users\tav\Documents",
            r"\\server\share",
            "relative\\path",
            "",
        ] {
            assert!(is_protected_path(path), "{path} must be protected");
        }
    }

    #[test]
    fn app_specific_paths_are_deletable() {
        for path in [
            r"C:\Program Files\AcmeWidget",
            r"C:\Program Files (x86)\FooBar Studio\Widget",
            r"C:\Users\tav\AppData\Local\AcmeWidget",
            r"C:\Users\tav\AppData\Roaming\AcmeWidget",
            r"C:\Users\tav\AppData\Local\Programs\AcmeWidget",
            r"C:\ProgramData\AcmeWidget",
            r"D:\Apps\MyTool",
        ] {
            assert!(!is_protected_path(path), "{path} should be deletable");
        }
    }

    #[test]
    fn protected_registry_keys_are_blocked() {
        for key in [
            r"HKEY_LOCAL_MACHINE",
            r"HKLM\SOFTWARE",
            r"HKCU\Software\Microsoft",
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\SYSTEM\CurrentControlSet\Services\Foo",
            r"HKCU\Software\Classes\Foo",
            r"HKLM\SOFTWARE\NVIDIA Corporation",
            r"HKCU\Software\Intel",
        ] {
            assert!(
                is_protected_registry_key(key),
                "{key} must be protected"
            );
        }

        for key in [
            r"HKCU\Software\AcmeWidget",
            r"HKLM\SOFTWARE\AcmeCorp\AcmeWidget",
            r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\AcmeWidget",
        ] {
            assert!(
                !is_protected_registry_key(key),
                "{key} should be deletable"
            );
        }
    }

    #[test]
    fn publisher_collision_detects_sibling_apps() {
        let apps = vec![
            mock_app("1", "JetBrains Rider", Some("JetBrains s.r.o.")),
            mock_app("2", "JetBrains RustRover", Some("JetBrains s.r.o.")),
            mock_app("3", "Solo Tool", Some("SoloSoft Inc.")),
            mock_app("4", "VS Code", Some("Microsoft Corporation")),
        ];
        let idx = PublisherIndex::from_apps(&apps);
        assert!(idx.has_collision(Some("JetBrains s.r.o.")));
        assert!(!idx.has_collision(Some("SoloSoft Inc.")));
        assert!(idx.has_collision(Some("Microsoft Corporation")));
        assert!(!idx.has_collision(None));
    }

    #[test]
    fn shared_runtime_detection() {
        assert!(is_shared_runtime_app(
            "Microsoft Visual C++ 2015-2022 Redistributable (x64)"
        ));
        assert!(is_shared_runtime_app("Microsoft .NET Desktop Runtime 8.0"));
        assert!(!is_shared_runtime_app("7-Zip 24.08 (x64)"));
    }
}
