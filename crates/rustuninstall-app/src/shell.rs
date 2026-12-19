//! Windows Explorer & Regedit integration.

use std::path::Path;

/// Opens a folder in File Explorer.
pub fn open_folder(path: &Path) {
    platform::open_folder(path);
}

/// Opens Registry Editor (`regedit.exe`) directly navigated to `full_key_path`.
pub fn open_registry_key(full_key_path: &str) {
    platform::open_registry_key(full_key_path);
}

#[cfg(windows)]
mod platform {
    use std::path::Path;
    use std::process::Command;

    pub fn open_folder(path: &Path) {
        let p = path.to_string_lossy().into_owned();
        std::thread::spawn(move || {
            let _ = Command::new("explorer.exe").arg(&p).spawn();
        });
    }

    pub fn open_registry_key(full_key_path: &str) {
        let target = format!(r"Computer\{full_key_path}");
        std::thread::spawn(move || {
            // Set Regedit's LastKey so regedit.exe opens directly to this key.
            let _ = Command::new("reg.exe")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Applets\Regedit",
                    "/v",
                    "LastKey",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &target,
                    "/f",
                ])
                .output();
            let _ = Command::new("regedit.exe").arg("-m").spawn();
        });
    }
}

#[cfg(not(windows))]
mod platform {
    use std::path::Path;

    pub fn open_folder(_path: &Path) {}
    pub fn open_registry_key(_full_key_path: &str) {}
}
