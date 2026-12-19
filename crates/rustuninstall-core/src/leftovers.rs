//! Pre-uninstall app fingerprinting & post-uninstall leftover scanner with confidence tiers.
//!
//! - **High confidence (checked by default)**:
//!   - Remaining `InstallLocation` (verified not protected & not a shared publisher root)
//!   - Dead `.lnk` shortcuts in Desktop / Start Menu pointing inside `InstallLocation`
//!   - Remaining Uninstall registry key
//!   - Run / RunOnce startup registry values pointing inside `InstallLocation`
//! - **Medium confidence (unchecked by default)**:
//!   - Targeted scans in `%AppData%`, `%LocalAppData%`, `%ProgramData%`, `%LocalAppData%\Programs`
//!     matching `<Publisher>\<AppName>` or exact `<AppName>`
//!   - Targeted scans in `HKCU\Software`, `HKLM\SOFTWARE`, `HKLM\SOFTWARE\WOW6432Node`
//!     matching `<Publisher>\<AppName>`, exact `<AppName>`, or MSI ProductCode GUID
//! - **Hard protection (never offered)**:
//!   - Protected Windows / system / shared runtime paths and registry keys
//!   - Publisher collision protection: if another installed app shares `Publisher`, NEVER offer
//!     the parent `Publisher` folder or `Software\<Publisher>` key.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{InstalledApp, RegistryHive};
use crate::protect::{
    PublisherIndex, is_protected_path, is_protected_registry_key, is_shared_runtime_app,
    normalize_publisher,
};
use crate::registry::{enum_registry_string_values, enum_registry_subkeys, registry_key_exists};

/// Confidence tier for a discovered leftover item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    /// Checked by default: directly tied to the uninstalled app's own install path or Uninstall key.
    High,
    /// Unchecked by default: heuristic match in AppData / ProgramData / Software registry.
    Medium,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeftoverKind {
    Directory,
    File,
    Shortcut,
    RegistryKey,
    RegistryValue,
}

impl LeftoverKind {
    pub fn is_registry(self) -> bool {
        matches!(self, Self::RegistryKey | Self::RegistryValue)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeftoverReason {
    RemainingInstallDir,
    DeadShortcut,
    RemainingUninstallKey,
    StartupEntry,
    AppDataMatch,
    SoftwareRegistryMatch,
    MsiGuidMatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftoverItem {
    pub kind: LeftoverKind,
    pub confidence: Confidence,
    /// Full filesystem path or full registry key path (`HKEY_CURRENT_USER\...`).
    pub path: String,
    /// Populated only for `LeftoverKind::RegistryValue`.
    pub value_name: Option<String>,
    /// Disk bytes (0 for registry items).
    pub size_bytes: u64,
    pub reason: LeftoverReason,
    /// Default selection state: `true` for High confidence, `false` for Medium.
    pub checked: bool,
}

impl LeftoverItem {
    pub fn display_target(&self) -> String {
        match &self.value_name {
            Some(val) => format!(r"{} → {}", self.path, val),
            None => self.path.clone(),
        }
    }
}

/// Snapshot of an application's identity captured *before* running the official uninstaller.
#[derive(Debug, Clone)]
pub struct AppFingerprint {
    pub display_name: String,
    /// Cleaned app name with trailing version numbers / `(64-bit)` stripped for matching folders.
    pub clean_name: String,
    pub publisher: Option<String>,
    pub registry_hive: RegistryHive,
    pub registry_subkey: String,
    pub registry_full_path: String,
    pub install_location: Option<PathBuf>,
    pub msi_product_code: Option<String>,
    /// True if another installed app shares this publisher (or it's a core vendor like Microsoft).
    pub publisher_collision: bool,
    /// True if the app looks like a shared runtime (VC++, .NET, DirectX).
    pub is_shared_runtime: bool,
}

impl AppFingerprint {
    pub fn capture(app: &InstalledApp, publisher_index: &PublisherIndex) -> Self {
        let publisher_collision = publisher_index.has_collision(app.publisher.as_deref());
        let is_shared_runtime = is_shared_runtime_app(&app.display_name);
        let clean_name = clean_app_name(&app.display_name);
        Self {
            display_name: app.display_name.clone(),
            clean_name,
            publisher: app.publisher.clone(),
            registry_hive: app.registry_hive,
            registry_subkey: app.registry_subkey.clone(),
            registry_full_path: app.registry_full_path.clone(),
            install_location: app.install_location.clone(),
            msi_product_code: app.msi_product_code.clone(),
            publisher_collision,
            is_shared_runtime,
        }
    }
}

/// Strips trailing version strings and architecture tags from a `DisplayName`:
/// `"7-Zip 24.08 (x64)"` -> `"7-Zip"`, `"Acme Widget v2.1.0"` -> `"Acme Widget"`.
pub fn clean_app_name(name: &str) -> String {
    let mut s = name.trim().to_string();
    // Strip trailing parenthetical architecture/edition hints like `(x64)`, `(64-bit)`, `(32-bit)`.
    loop {
        let trimmed = s.trim_end();
        if let Some(open) = trimmed.rfind('(')
            && trimmed.ends_with(')')
        {
            let inside = trimmed[open + 1..trimmed.len() - 1].to_lowercase();
            if inside.contains("64")
                || inside.contains("32")
                || inside.contains("x86")
                || inside.contains("arm")
                || inside.contains("user")
                || inside.contains("machine")
            {
                s = trimmed[..open].trim_end().to_string();
                continue;
            }
        }
        break;
    }
    // Strip trailing version token like `24.08`, `v1.2.3`, `1.0`.
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() >= 2 {
        let last = parts[parts.len() - 1].trim_start_matches(['v', 'V']);
        if !last.is_empty()
            && last.contains('.')
            && last
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
        {
            s = parts[..parts.len() - 1].join(" ");
        }
    }
    s.trim().to_string()
}

/// Roots scanned for leftovers. Parameterized so unit tests can use isolated temp directories.
#[derive(Debug, Clone, Default)]
pub struct ScanRoots {
    pub shortcut_dirs: Vec<PathBuf>,
    pub app_data_dirs: Vec<PathBuf>,
    pub startup_reg_keys: Vec<String>,
    pub software_reg_roots: Vec<String>,
}

impl ScanRoots {
    pub fn windows_default() -> Self {
        let mut shortcut_dirs = Vec::new();
        let mut app_data_dirs = Vec::new();

        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let p = PathBuf::from(profile);
            shortcut_dirs.push(p.join("Desktop"));
        }
        if let Some(public) = std::env::var_os("PUBLIC") {
            shortcut_dirs.push(PathBuf::from(public).join("Desktop"));
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let p = PathBuf::from(&appdata);
            shortcut_dirs.push(p.join(r"Microsoft\Windows\Start Menu\Programs"));
            app_data_dirs.push(p);
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let p = PathBuf::from(&local);
            app_data_dirs.push(p.join("Programs"));
            app_data_dirs.push(p);
        }
        if let Some(progdata) = std::env::var_os("PROGRAMDATA") {
            let p = PathBuf::from(&progdata);
            shortcut_dirs.push(p.join(r"Microsoft\Windows\Start Menu\Programs"));
            app_data_dirs.push(p);
        }

        let startup_reg_keys = vec![
            r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run".into(),
            r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\RunOnce".into(),
            r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Run".into(),
            r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce".into(),
            r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run".into(),
        ];

        let software_reg_roots = vec![
            r"HKEY_CURRENT_USER\Software".into(),
            r"HKEY_LOCAL_MACHINE\SOFTWARE".into(),
            r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node".into(),
        ];

        Self {
            shortcut_dirs,
            app_data_dirs,
            startup_reg_keys,
            software_reg_roots,
        }
    }
}

/// Abstracts registry queries & `.lnk` target resolution so leftover scanning can be unit tested
/// with pure mock data without ever touching the real Windows Registry.
pub trait ScanProvider {
    fn key_exists(&self, full_path: &str) -> bool;
    fn enum_subkeys(&self, full_path: &str) -> Vec<String>;
    fn enum_string_values(&self, full_path: &str) -> Vec<(String, String)>;
    fn resolve_shortcut_target(&self, lnk_path: &Path) -> Option<PathBuf>;
}

pub struct WindowsScanProvider;

impl ScanProvider for WindowsScanProvider {
    fn key_exists(&self, full_path: &str) -> bool {
        registry_key_exists(full_path)
    }

    fn enum_subkeys(&self, full_path: &str) -> Vec<String> {
        enum_registry_subkeys(full_path)
    }

    fn enum_string_values(&self, full_path: &str) -> Vec<(String, String)> {
        enum_registry_string_values(full_path)
    }

    fn resolve_shortcut_target(&self, lnk_path: &Path) -> Option<PathBuf> {
        resolve_lnk_target(lnk_path)
    }
}

/// Scans the live Windows machine (read-only) for leftovers of `fp`.
pub fn scan_leftovers(fp: &AppFingerprint, force_removal: bool) -> Vec<LeftoverItem> {
    let roots = ScanRoots::windows_default();
    scan_leftovers_with_provider(fp, force_removal, &roots, &WindowsScanProvider)
}

/// Core leftover scanner with injectable roots and registry/shortcut provider.
pub fn scan_leftovers_with_provider(
    fp: &AppFingerprint,
    force_removal: bool,
    roots: &ScanRoots,
    provider: &dyn ScanProvider,
) -> Vec<LeftoverItem> {
    let mut items = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();

    let mut push_unique = |item: LeftoverItem| {
        let dedup_key = format!(
            "{:?}:{}:{}",
            item.kind,
            item.path.to_lowercase(),
            item.value_name.as_deref().unwrap_or("").to_lowercase()
        );
        if seen_paths.insert(dedup_key) {
            items.push(item);
        }
    };

    // -------------------------------------------------------------------------
    // HIGH CONFIDENCE (checked by default)
    // -------------------------------------------------------------------------

    // 1. Remaining InstallLocation (only if not protected and not a colliding publisher root).
    if let Some(install_dir) = &fp.install_location {
        let dir_str = install_dir.to_string_lossy().into_owned();
        if install_dir.exists()
            && !is_protected_path(&dir_str)
            && !is_colliding_publisher_dir(install_dir, fp)
        {
            let size_bytes = dir_size_capped(install_dir, 50_000);
            push_unique(LeftoverItem {
                kind: LeftoverKind::Directory,
                confidence: Confidence::High,
                path: dir_str,
                value_name: None,
                size_bytes,
                reason: LeftoverReason::RemainingInstallDir,
                checked: true,
            });
        }
    }

    // 2. Remaining Uninstall registry key.
    if provider.key_exists(&fp.registry_full_path)
        && !is_protected_registry_key(&fp.registry_full_path)
    {
        push_unique(LeftoverItem {
            kind: LeftoverKind::RegistryKey,
            confidence: Confidence::High,
            path: fp.registry_full_path.clone(),
            value_name: None,
            size_bytes: 0,
            reason: LeftoverReason::RemainingUninstallKey,
            checked: true,
        });
    }

    // 3. Dead shortcuts (.lnk) pointing inside InstallLocation.
    if let Some(install_dir) = &fp.install_location {
        let norm_install = normalize_path_prefix(install_dir);
        for dir in &roots.shortcut_dirs {
            scan_shortcuts_in_dir(
                dir,
                &norm_install,
                force_removal,
                provider,
                &mut push_unique,
                0,
            );
        }
    }

    // 4. Startup (Run / RunOnce) registry entries referencing InstallLocation.
    if let Some(install_dir) = &fp.install_location {
        let norm_install = normalize_path_prefix(install_dir);
        for run_key in &roots.startup_reg_keys {
            for (val_name, val_data) in provider.enum_string_values(run_key) {
                let norm_data = val_data.replace('/', "\\").to_lowercase();
                if norm_data.contains(&norm_install) {
                    push_unique(LeftoverItem {
                        kind: LeftoverKind::RegistryValue,
                        confidence: Confidence::High,
                        path: run_key.clone(),
                        value_name: Some(val_name),
                        size_bytes: 0,
                        reason: LeftoverReason::StartupEntry,
                        checked: true,
                    });
                }
            }
        }
    }

    // Shared runtimes (VC++, .NET, DirectX) stop at High confidence — never heuristically sweep.
    if fp.is_shared_runtime {
        sort_leftovers(&mut items);
        return items;
    }

    // -------------------------------------------------------------------------
    // MEDIUM CONFIDENCE (unchecked by default)
    // -------------------------------------------------------------------------
    let app_candidates = name_match_candidates(fp);
    let pub_clean = fp
        .publisher
        .as_deref()
        .map(str::trim)
        .filter(|s| s.len() >= 3);

    // 5. Targeted AppData / LocalAppData / ProgramData scans.
    for root in &roots.app_data_dirs {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let entry_name = entry.file_name().to_string_lossy().into_owned();
            let entry_str = entry_path.to_string_lossy().into_owned();

            // Skip if already covered by InstallLocation.
            if fp
                .install_location
                .as_ref()
                .is_some_and(|loc| paths_equal(&entry_path, loc))
            {
                continue;
            }

            // Check `<Publisher>\<AppName>` first.
            if let Some(pub_name) = pub_clean
                && matches_publisher_name(&entry_name, pub_name)
                && entry_path.is_dir()
            {
                // Look inside the publisher folder for the specific app folder.
                if let Ok(sub_entries) = fs::read_dir(&entry_path) {
                    for sub in sub_entries.flatten() {
                        let sub_name = sub.file_name().to_string_lossy().into_owned();
                        if matches_any_app_name(&sub_name, &app_candidates) {
                            let sub_path = sub.path();
                            let sub_str = sub_path.to_string_lossy().into_owned();
                            if !is_protected_path(&sub_str) {
                                let size_bytes = if sub_path.is_dir() {
                                    dir_size_capped(&sub_path, 20_000)
                                } else {
                                    sub.metadata().map_or(0, |m| m.len())
                                };
                                push_unique(LeftoverItem {
                                    kind: if sub_path.is_dir() {
                                        LeftoverKind::Directory
                                    } else {
                                        LeftoverKind::File
                                    },
                                    confidence: Confidence::Medium,
                                    path: sub_str,
                                    value_name: None,
                                    size_bytes,
                                    reason: LeftoverReason::AppDataMatch,
                                    checked: false,
                                });
                            }
                        }
                    }
                }
                // Publisher collision protection: NEVER offer the parent `<Publisher>` folder if
                // another installed app shares this publisher!
                continue;
            }

            // Direct `<AppName>` match in AppData / ProgramData.
            if matches_any_app_name(&entry_name, &app_candidates) && !is_protected_path(&entry_str)
            {
                let size_bytes = if entry_path.is_dir() {
                    dir_size_capped(&entry_path, 20_000)
                } else {
                    entry.metadata().map_or(0, |m| m.len())
                };
                push_unique(LeftoverItem {
                    kind: if entry_path.is_dir() {
                        LeftoverKind::Directory
                    } else {
                        LeftoverKind::File
                    },
                    confidence: Confidence::Medium,
                    path: entry_str,
                    value_name: None,
                    size_bytes,
                    reason: LeftoverReason::AppDataMatch,
                    checked: false,
                });
            }
        }
    }

    // 6. Targeted HKCU\Software & HKLM\SOFTWARE scans.
    for reg_root in &roots.software_reg_roots {
        for subkey in provider.enum_subkeys(reg_root) {
            let full_sub = format!(r"{reg_root}\{subkey}");

            // Check `<Publisher>\<AppName>` inside Software\<Publisher>.
            if let Some(pub_name) = pub_clean
                && matches_publisher_name(&subkey, pub_name)
            {
                for child in provider.enum_subkeys(&full_sub) {
                    if matches_any_app_name(&child, &app_candidates)
                        || fp
                            .msi_product_code
                            .as_deref()
                            .is_some_and(|g| child.eq_ignore_ascii_case(g))
                    {
                        let child_full = format!(r"{full_sub}\{child}");
                        if !is_protected_registry_key(&child_full) {
                            push_unique(LeftoverItem {
                                kind: LeftoverKind::RegistryKey,
                                confidence: Confidence::Medium,
                                path: child_full,
                                value_name: None,
                                size_bytes: 0,
                                reason: LeftoverReason::SoftwareRegistryMatch,
                                checked: false,
                            });
                        }
                    }
                }
                // Publisher collision protection: NEVER offer the parent `Software\<Publisher>`
                // key when another installed app shares this publisher!
                if !fp.publisher_collision
                    && matches_any_app_name(&subkey, &app_candidates)
                    && !is_protected_registry_key(&full_sub)
                {
                    push_unique(LeftoverItem {
                        kind: LeftoverKind::RegistryKey,
                        confidence: Confidence::Medium,
                        path: full_sub,
                        value_name: None,
                        size_bytes: 0,
                        reason: LeftoverReason::SoftwareRegistryMatch,
                        checked: false,
                    });
                }
                continue;
            }

            // Direct `Software\<AppName>` or `Software\<MSI-GUID>` match.
            let is_guid_match = fp
                .msi_product_code
                .as_deref()
                .is_some_and(|g| subkey.eq_ignore_ascii_case(g));
            if (is_guid_match || matches_any_app_name(&subkey, &app_candidates))
                && !is_protected_registry_key(&full_sub)
            {
                push_unique(LeftoverItem {
                    kind: LeftoverKind::RegistryKey,
                    confidence: Confidence::Medium,
                    path: full_sub,
                    value_name: None,
                    size_bytes: 0,
                    reason: if is_guid_match {
                        LeftoverReason::MsiGuidMatch
                    } else {
                        LeftoverReason::SoftwareRegistryMatch
                    },
                    checked: false,
                });
            }
        }
    }

    sort_leftovers(&mut items);
    items
}

fn sort_leftovers(items: &mut [LeftoverItem]) {
    items.sort_by(|a, b| {
        a.confidence
            .cmp(&b.confidence)
            .then_with(|| a.kind.is_registry().cmp(&b.kind.is_registry()))
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase()))
    });
}

fn is_colliding_publisher_dir(dir: &Path, fp: &AppFingerprint) -> bool {
    if !fp.publisher_collision {
        return false;
    }
    let Some(pub_name) = fp.publisher.as_deref() else {
        return false;
    };
    let Some(leaf) = dir.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    matches_publisher_name(leaf, pub_name)
        && !matches_any_app_name(leaf, &name_match_candidates(fp))
}

fn name_match_candidates(fp: &AppFingerprint) -> Vec<String> {
    let mut out = Vec::new();
    for raw in [&fp.display_name, &fp.clean_name] {
        let trimmed = raw.trim();
        // Require >= 4 chars so tiny names like "Go", "R", "Git" don't false-positive.
        if trimmed.len() >= 4 {
            let lower = trimmed.to_lowercase();
            let compact: String = lower
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            if !out.contains(&lower) {
                out.push(lower);
            }
            if compact.len() >= 4 && !out.contains(&compact) {
                out.push(compact);
            }
        }
    }
    out
}

fn matches_any_app_name(folder_or_key: &str, candidates: &[String]) -> bool {
    let lower = folder_or_key.trim().to_lowercase();
    if lower.len() < 4 {
        return false;
    }
    let compact: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    candidates.iter().any(|c| *c == lower || *c == compact)
}

fn matches_publisher_name(folder_or_key: &str, publisher: &str) -> bool {
    let norm_pub = normalize_publisher(publisher);
    let norm_cand = normalize_publisher(folder_or_key);
    norm_pub.len() >= 3
        && (norm_cand == norm_pub || folder_or_key.trim().eq_ignore_ascii_case(publisher.trim()))
}

fn normalize_path_prefix(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\").to_lowercase();
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/']))
}

fn scan_shortcuts_in_dir(
    dir: &Path,
    norm_install_prefix: &str,
    force_removal: bool,
    provider: &dyn ScanProvider,
    push: &mut impl FnMut(LeftoverItem),
    depth: usize,
) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_shortcuts_in_dir(
                &path,
                norm_install_prefix,
                force_removal,
                provider,
                push,
                depth + 1,
            );
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !is_lnk {
            continue;
        }
        if let Some(target) = provider.resolve_shortcut_target(&path) {
            let norm_target = target.to_string_lossy().replace('/', "\\").to_lowercase();
            let points_into_app = norm_target.starts_with(norm_install_prefix)
                || norm_target == norm_install_prefix.trim_end_matches('\\');
            // Offer shortcut if it's dead (target gone) OR we're doing Force Removal.
            if points_into_app && (force_removal || !target.exists()) {
                let path_str = path.to_string_lossy().into_owned();
                if !is_protected_path(&path_str) {
                    let size_bytes = entry.metadata().map_or(0, |m| m.len());
                    push(LeftoverItem {
                        kind: LeftoverKind::Shortcut,
                        confidence: Confidence::High,
                        path: path_str,
                        value_name: None,
                        size_bytes,
                        reason: LeftoverReason::DeadShortcut,
                        checked: true,
                    });
                }
            }
        }
    }
}

/// Computes directory size up to `max_entries` files so leftover scanning stays instant even on
/// huge folders.
fn dir_size_capped(dir: &Path, max_entries: usize) -> u64 {
    let mut total = 0u64;
    let mut count = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            count += 1;
            if count > max_entries {
                return total;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                // Skip symlinks/junctions to avoid loops.
                if !meta.file_type().is_symlink() {
                    stack.push(entry.path());
                }
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Resolves a Windows `.lnk` file target using COM `IShellLinkW` + `IPersistFile`.
#[cfg(windows)]
fn resolve_lnk_target(lnk_path: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
    use windows::core::{HSTRING, Interface};

    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let needs_uninit = init.is_ok();
        let result = (|| -> windows::core::Result<Option<PathBuf>> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let persist: IPersistFile = link.cast()?;
            persist.Load(&HSTRING::from(lnk_path.as_os_str()), STGM_READ)?;
            let mut buf = [0u16; 1024];
            link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if len == 0 {
                return Ok(None);
            }
            let target = String::from_utf16_lossy(&buf[..len]);
            Ok(Some(PathBuf::from(target)))
        })();
        if needs_uninit {
            CoUninitialize();
        }
        result.ok().flatten()
    }
}

#[cfg(not(windows))]
fn resolve_lnk_target(_lnk_path: &Path) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct MockProvider {
        existing_keys: HashSet<String>,
        subkeys: HashMap<String, Vec<String>>,
        string_values: HashMap<String, Vec<(String, String)>>,
        shortcuts: HashMap<PathBuf, PathBuf>,
    }

    impl ScanProvider for MockProvider {
        fn key_exists(&self, full_path: &str) -> bool {
            self.existing_keys.contains(full_path)
        }
        fn enum_subkeys(&self, full_path: &str) -> Vec<String> {
            self.subkeys.get(full_path).cloned().unwrap_or_default()
        }
        fn enum_string_values(&self, full_path: &str) -> Vec<(String, String)> {
            self.string_values
                .get(full_path)
                .cloned()
                .unwrap_or_default()
        }
        fn resolve_shortcut_target(&self, lnk_path: &Path) -> Option<PathBuf> {
            self.shortcuts.get(lnk_path).cloned()
        }
    }

    fn make_app(id: &str, name: &str, pub_name: &str, install_dir: Option<PathBuf>) -> InstalledApp {
        InstalledApp {
            id: id.into(),
            registry_hive: RegistryHive::Hklm64,
            registry_subkey: id.into(),
            registry_full_path: RegistryHive::Hklm64.full_key_path(id),
            display_name: name.into(),
            publisher: Some(pub_name.into()),
            display_version: Some("1.0".into()),
            install_date: None,
            install_date_raw: 0,
            estimated_size_bytes: 0,
            install_location: install_dir,
            inferred_install_location: false,
            uninstall_string: Some("uninst.exe".into()),
            quiet_uninstall_string: None,
            display_icon: None,
            msi_product_code: Some("{11111111-2222-3333-4444-555555555555}".into()),
            url_info_about: None,
            is_system_component: false,
            is_windows_update: false,
            is_windows_installer: false,
        }
    }

    #[test]
    fn classifies_high_and_medium_confidence_and_protects_publisher_collision() {
        let base = std::env::temp_dir().join(format!("rustuninstall-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let install_dir = base.join("ProgramFiles").join("Acme Studio").join("AcmePad");
        let desktop = base.join("Desktop");
        let appdata = base.join("AppData");

        fs::create_dir_all(&install_dir).unwrap();
        fs::write(install_dir.join("leftover.dll"), vec![0u8; 2048]).unwrap();
        fs::create_dir_all(&desktop).unwrap();
        let lnk = desktop.join("AcmePad.lnk");
        fs::write(&lnk, b"fake-lnk").unwrap();

        // Publisher folder in AppData has BOTH AcmePad and sibling AcmeDraw!
        fs::create_dir_all(appdata.join("Acme Studio").join("AcmePad")).unwrap();
        fs::create_dir_all(appdata.join("Acme Studio").join("AcmeDraw")).unwrap();
        fs::write(
            appdata.join("Acme Studio").join("AcmePad").join("cfg.json"),
            b"{}",
        )
        .unwrap();

        let app_pad = make_app("AcmePad", "AcmePad 2.1 (x64)", "Acme Studio", Some(install_dir.clone()));
        let app_draw = make_app("AcmeDraw", "AcmeDraw 1.0", "Acme Studio", None);
        let pub_idx = PublisherIndex::from_apps(&[app_pad.clone(), app_draw]);
        let fp = AppFingerprint::capture(&app_pad, &pub_idx);
        assert!(fp.publisher_collision, "sibling app shares publisher");
        assert_eq!(fp.clean_name, "AcmePad");

        let run_key = r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run".to_string();
        let sw_root = r"HKEY_CURRENT_USER\Software".to_string();
        let pub_reg = r"HKEY_CURRENT_USER\Software\Acme Studio".to_string();

        let mut provider = MockProvider {
            existing_keys: HashSet::from([app_pad.registry_full_path.clone()]),
            subkeys: HashMap::from([
                (sw_root.clone(), vec!["Acme Studio".into(), "OtherApp".into()]),
                (pub_reg.clone(), vec!["AcmePad".into(), "AcmeDraw".into()]),
            ]),
            string_values: HashMap::from([(
                run_key.clone(),
                vec![(
                    "AcmePadTray".into(),
                    format!(r#""{}\tray.exe" --minimized"#, install_dir.display()),
                )],
            )]),
            shortcuts: HashMap::from([(lnk.clone(), install_dir.join("acmepad.exe"))]),
        };
        // Ensure target exe does NOT exist so shortcut is dead.
        assert!(!install_dir.join("acmepad.exe").exists());
        let _ = &mut provider;

        let roots = ScanRoots {
            shortcut_dirs: vec![desktop],
            app_data_dirs: vec![appdata.clone()],
            startup_reg_keys: vec![run_key.clone()],
            software_reg_roots: vec![sw_root],
        };

        let leftovers = scan_leftovers_with_provider(&fp, false, &roots, &provider);

        // High confidence items: InstallLocation, Uninstall key, Dead shortcut, Startup Run value.
        let high: Vec<_> = leftovers
            .iter()
            .filter(|i| i.confidence == Confidence::High)
            .collect();
        assert_eq!(high.len(), 4, "high items: {high:?}");
        assert!(high.iter().all(|i| i.checked));

        // Medium confidence items: AppData\Acme Studio\AcmePad and HKCU\Software\Acme Studio\AcmePad.
        let medium: Vec<_> = leftovers
            .iter()
            .filter(|i| i.confidence == Confidence::Medium)
            .collect();
        assert_eq!(medium.len(), 2, "medium items: {medium:?}");
        assert!(medium.iter().all(|i| !i.checked));

        // CRITICAL: Parent publisher folder & registry key MUST NOT be offered!
        let pub_folder_str = appdata.join("Acme Studio").to_string_lossy().into_owned();
        assert!(
            leftovers.iter().all(|i| !i.path.eq_ignore_ascii_case(&pub_folder_str)),
            "must never offer colliding publisher folder"
        );
        assert!(
            leftovers.iter().all(|i| !i.path.eq_ignore_ascii_case(&pub_reg)),
            "must never offer colliding publisher registry key"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn cleans_app_name_for_matching() {
        assert_eq!(clean_app_name("7-Zip 24.08 (x64)"), "7-Zip");
        assert_eq!(clean_app_name("Visual Studio Code (User)"), "Visual Studio Code");
        assert_eq!(clean_app_name("Acme Widget v3.2.1"), "Acme Widget");
    }
}
