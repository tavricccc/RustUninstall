use std::path::PathBuf;

/// Which of the 4 standard Windows Uninstall registry views an entry came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegistryHive {
    Hklm64,
    Hklm32,
    Hkcu64,
    Hkcu32,
}

impl RegistryHive {
    pub const ALL: [Self; 4] = [Self::Hklm64, Self::Hklm32, Self::Hkcu64, Self::Hkcu32];

    pub fn root_name(self) -> &'static str {
        match self {
            Self::Hklm64 | Self::Hklm32 => "HKEY_LOCAL_MACHINE",
            Self::Hkcu64 | Self::Hkcu32 => "HKEY_CURRENT_USER",
        }
    }

    pub fn short_root(self) -> &'static str {
        match self {
            Self::Hklm64 | Self::Hklm32 => "HKLM",
            Self::Hkcu64 | Self::Hkcu32 => "HKCU",
        }
    }

    pub fn uninstall_subpath(self) -> &'static str {
        match self {
            Self::Hklm64 | Self::Hkcu64 => r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            Self::Hklm32 | Self::Hkcu32 => {
                r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"
            }
        }
    }

    pub fn full_key_path(self, subkey: &str) -> String {
        format!(
            r"{}\{}\{}",
            self.root_name(),
            self.uninstall_subpath(),
            subkey
        )
    }

    pub fn short_key_path(self, subkey: &str) -> String {
        format!(
            r"{}\{}\{}",
            self.short_root(),
            self.uninstall_subpath(),
            subkey
        )
    }

    pub fn is_machine_wide(self) -> bool {
        matches!(self, Self::Hklm64 | Self::Hklm32)
    }

    pub fn is_32bit(self) -> bool {
        matches!(self, Self::Hklm32 | Self::Hkcu32)
    }
}

/// An installed desktop program discovered from the Windows Registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    /// Stable unique key (`hive:subkey`).
    pub id: String,
    pub registry_hive: RegistryHive,
    pub registry_subkey: String,
    /// Full path for Regedit / `.reg` export (`HKEY_LOCAL_MACHINE\...`).
    pub registry_full_path: String,
    pub display_name: String,
    pub publisher: Option<String>,
    pub display_version: Option<String>,
    /// Normalized `YYYY-MM-DD` if known.
    pub install_date: Option<String>,
    /// `YYYYMMDD` integer for fast sorting (0 if unknown).
    pub install_date_raw: u32,
    /// Estimated size in bytes (from `EstimatedSize` KB * 1024; 0 if unreported).
    pub estimated_size_bytes: u64,
    pub install_location: Option<PathBuf>,
    /// True when `install_location` was inferred from `DisplayIcon` or `UninstallString`.
    pub inferred_install_location: bool,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    pub display_icon: Option<String>,
    pub msi_product_code: Option<String>,
    pub url_info_about: Option<String>,
    pub is_system_component: bool,
    pub is_windows_update: bool,
    pub is_windows_installer: bool,
}

impl InstalledApp {
    /// Whether this entry should be hidden from the default clean list (matching GeekUninstaller).
    pub fn is_hidden_by_default(&self) -> bool {
        self.is_system_component
            || self.is_windows_update
            || (self.uninstall_string.is_none() && self.quiet_uninstall_string.is_none())
    }

    /// Best command string to invoke for uninstalling.
    pub fn preferred_uninstall_string(&self, quiet: bool) -> Option<&str> {
        if quiet {
            self.quiet_uninstall_string
                .as_deref()
                .or(self.uninstall_string.as_deref())
        } else {
            self.uninstall_string
                .as_deref()
                .or(self.quiet_uninstall_string.as_deref())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortColumn {
    #[default]
    Name,
    Size,
    InstalledOn,
    Publisher,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Asc,
    Desc,
}

impl SortOrder {
    pub fn flipped(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

pub fn sort_apps(apps: &mut [InstalledApp], col: SortColumn, order: SortOrder) {
    apps.sort_by(|a, b| {
        let ord = match col {
            SortColumn::Name => a
                .display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase()),
            SortColumn::Size => a
                .estimated_size_bytes
                .cmp(&b.estimated_size_bytes)
                .then_with(|| {
                    a.display_name
                        .to_lowercase()
                        .cmp(&b.display_name.to_lowercase())
                }),
            SortColumn::InstalledOn => {
                a.install_date_raw.cmp(&b.install_date_raw).then_with(|| {
                    a.display_name
                        .to_lowercase()
                        .cmp(&b.display_name.to_lowercase())
                })
            }
            SortColumn::Publisher => {
                let pa = a.publisher.as_deref().unwrap_or("").to_lowercase();
                let pb = b.publisher.as_deref().unwrap_or("").to_lowercase();
                pa.cmp(&pb).then_with(|| {
                    a.display_name
                        .to_lowercase()
                        .cmp(&b.display_name.to_lowercase())
                })
            }
        };
        match order {
            SortOrder::Asc => ord,
            SortOrder::Desc => ord.reverse(),
        }
    });
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes == 0 {
        return "—".to_string();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut unit = 0usize;
    while val >= 1024.0 && unit < UNITS.len() - 1 {
        val /= 1024.0;
        unit += 1;
    }
    if val >= 100.0 {
        format!("{val:.1} {}", UNITS[unit])
    } else {
        format!("{val:.2} {}", UNITS[unit])
    }
}

pub fn format_bytes_nonzero(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    format_bytes(bytes)
}

pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Converts a Windows `FILETIME` (100ns ticks since 1601-01-01) to `(YYYY-MM-DD, YYYYMMDD)`.
pub fn filetime_to_date(ft: u64) -> Option<(String, u32)> {
    const WINDOWS_TO_UNIX_SECS: u64 = 11_644_473_600;
    let secs = ft / 10_000_000;
    if secs <= WINDOWS_TO_UNIX_SECS {
        return None;
    }
    let unix = (secs - WINDOWS_TO_UNIX_SECS) as i64;
    let days = unix.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    if !(1980..=2100).contains(&y) {
        return None;
    }
    let raw = (y as u32) * 10_000 + (m as u32) * 100 + (d as u32);
    Some((format!("{y:04}-{m:02}-{d:02}"), raw))
}
