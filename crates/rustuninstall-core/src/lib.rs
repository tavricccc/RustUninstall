//! Core engine for RustUninstall: Windows Registry app enumeration, pre-uninstall
//! fingerprinting, confidence-tiered leftover scanning, hard protection rules, `.reg` backup
//! export, and safe removal.

pub mod elevation;
pub mod leftovers;
pub mod model;
pub mod parse;
pub mod protect;
pub mod registry;
pub mod uninstall;

pub use elevation::{is_elevated, is_system_zh_tw, try_relaunch_elevated};
pub use leftovers::{
    AppFingerprint, Confidence, LeftoverItem, LeftoverKind, LeftoverReason, ScanProvider,
    ScanRoots, clean_app_name, scan_leftovers, scan_leftovers_with_provider,
};
pub use model::{
    InstalledApp, RegistryHive, SortColumn, SortOrder, format_bytes, format_bytes_nonzero,
    format_count, sort_apps,
};
pub use parse::{
    ParsedCommand, expand_env_vars, extract_msi_product_code, infer_install_location,
    parse_install_date, parse_uninstall_command,
};
pub use protect::{
    PublisherIndex, is_protected_path, is_protected_registry_key, is_shared_runtime_app,
    normalize_publisher,
};
pub use registry::{
    RegBackupKey, RegBackupValue, default_backup_dir, generate_reg_backup, list_installed_apps,
    save_reg_backup,
};
pub use uninstall::{
    RemovalReport, UninstallError, UninstallOutcome, UninstallPhase, WaitAction, delete_leftovers,
    run_official_uninstaller, run_official_uninstaller_with_wait,
};
