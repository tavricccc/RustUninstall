//! Extracts real Windows application icons (`DisplayIcon` / `.exe` / `.ico`) into 32x32 RGBA
//! `cpui::Bitmap`s on a background thread with path-level deduplication.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use cpui::Bitmap;
use rustuninstall_core::{InstalledApp, expand_env_vars, parse_uninstall_command};

const ICON_PX: u32 = 32;

/// Parsed icon file path and optional icon resource index (can be negative for resource IDs).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IconSpec {
    pub path: String,
    pub index: i32,
}

/// Parses a Windows `DisplayIcon` registry string such as:
/// - `"C:\Program Files\App\app.exe",0`
/// - `C:\Program Files\App\app.exe,-101`
/// - `"%ProgramFiles%\App\app.ico"`
pub fn parse_display_icon(raw: &str) -> Option<IconSpec> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (raw_path, index) = if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_q) = rest.find('"') {
            let path = &rest[..end_q];
            let tail = rest[end_q + 1..].trim();
            let idx = tail
                .strip_prefix(',')
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0);
            (path, idx)
        } else {
            (rest, 0)
        }
    } else if let Some(comma) = trimmed.rfind(',') {
        let maybe_idx = trimmed[comma + 1..].trim();
        if let Ok(idx) = maybe_idx.parse::<i32>() {
            (trimmed[..comma].trim(), idx)
        } else {
            (trimmed, 0)
        }
    } else {
        (trimmed, 0)
    };

    let expanded = expand_env_vars(raw_path.trim().trim_matches('"'));
    if expanded.is_empty() {
        return None;
    }
    Some(IconSpec {
        path: expanded,
        index,
    })
}

/// Resolves the best icon source for an installed app:
/// 1. `DisplayIcon` if the file exists.
/// 2. Executable inside `InstallLocation` (preferring one matching the app name).
/// 3. Executable from `UninstallString` (excluding generic `msiexec`/`rundll32`/`cmd`).
pub fn resolve_icon_spec(app: &InstalledApp) -> Option<IconSpec> {
    if let Some(raw) = &app.display_icon
        && let Some(spec) = parse_display_icon(raw)
        && Path::new(&spec.path).is_file()
    {
        return Some(spec);
    }

    if let Some(dir) = &app.install_location
        && let Some(exe) = find_best_exe_in_dir(dir, &app.display_name)
    {
        return Some(IconSpec {
            path: exe.to_string_lossy().into_owned(),
            index: 0,
        });
    }

    if let Some(raw) = app.preferred_uninstall_string(false)
        && let Some(parsed) = parse_uninstall_command(raw)
    {
        let lower = parsed.executable.to_ascii_lowercase();
        let generic = lower.ends_with("msiexec.exe")
            || lower.ends_with("msiexec")
            || lower.ends_with("rundll32.exe")
            || lower.ends_with("cmd.exe")
            || lower.ends_with("powershell.exe")
            || lower.ends_with("pwsh.exe");
        if !generic && Path::new(&parsed.executable).is_file() {
            return Some(IconSpec {
                path: parsed.executable,
                index: 0,
            });
        }
    }

    None
}

fn find_best_exe_in_dir(dir: &Path, app_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let name_lower = app_name.to_ascii_lowercase();
    let mut best: Option<(u8, PathBuf)> = None;

    for entry in entries.flatten().take(64) {
        let path = entry.path();
        let is_exe = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        if !is_exe || !path.is_file() {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_uninst = stem.contains("unins") || stem.contains("setup") || stem.contains("crash");
        let score = if !is_uninst && !stem.is_empty() && name_lower.contains(&stem) {
            3
        } else if !is_uninst {
            2
        } else {
            1
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, path));
            if score == 3 {
                break;
            }
        }
    }

    best.map(|(_, p)| p)
}

/// Extracts icons for a list of apps, deduplicating repeated `(path, index)` pairs.
pub fn extract_icons_batch(apps: &[InstalledApp]) -> Vec<(String, Bitmap)> {
    let mut cache: HashMap<IconSpec, Option<Bitmap>> = HashMap::new();
    let mut out = Vec::with_capacity(apps.len());

    for app in apps {
        let Some(spec) = resolve_icon_spec(app) else {
            continue;
        };
        let bmp = cache
            .entry(spec.clone())
            .or_insert_with(|| platform::extract_bitmap(&spec.path, spec.index))
            .clone();
        if let Some(bitmap) = bmp {
            out.push((app.id.clone(), bitmap));
        }
    }

    out
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
    use windows::core::PCWSTR;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DI_NORMAL, DestroyIcon, DrawIconEx, HICON, PrivateExtractIconsW,
    };

    pub fn extract_bitmap(path: &str, index: i32) -> Option<Bitmap> {
        let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();

        let mut hicon: HICON = null_mut();
        let mut icon_id: u32 = 0;
        let extracted = unsafe {
            PrivateExtractIconsW(
                wide.as_ptr(),
                index,
                ICON_PX as i32,
                ICON_PX as i32,
                &mut hicon,
                &mut icon_id,
                1,
                0,
            )
        };

        if extracted == 0 || hicon.is_null() {
            // Fallback to shell file icon (handles .ico files or default file icons).
            let mut shfi = SHFILEINFOW::default();
            let res = unsafe {
                SHGetFileInfoW(
                    PCWSTR(wide.as_ptr()),
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    Some(&mut shfi),
                    std::mem::size_of::<SHFILEINFOW>() as u32,
                    SHGFI_ICON | SHGFI_LARGEICON,
                )
            };
            if res == 0 || shfi.hIcon.0.is_null() {
                return None;
            }
            hicon = shfi.hIcon.0;
        }

        let bmp = hicon_to_bitmap(hicon);
        unsafe {
            DestroyIcon(hicon);
        }
        bmp
    }

    fn hicon_to_bitmap(hicon: HICON) -> Option<Bitmap> {
        let w = ICON_PX as usize;
        let h = ICON_PX as usize;
        let byte_len = w * h * 4;

        // Render onto transparent black first.
        let mut on_black = render_icon_on_bg(hicon, 0x00)?;

        // Check whether the icon wrote real alpha values (32-bit ARGB icons do).
        let has_alpha = on_black.chunks_exact(4).any(|px| px[3] != 0);
        if !has_alpha {
            // Legacy 1-bit mask icon: also render onto solid white to recover exact opacity.
            if let Some(on_white) = render_icon_on_bg(hicon, 0xFF) {
                for (b, w_px) in on_black.chunks_exact_mut(4).zip(on_white.chunks_exact(4)) {
                    // If pixel stayed black on white bg or colored, it's opaque; if it became
                    // pure white on white bg and pure black on black bg, it's transparent.
                    let is_transparent = b[0] == 0
                        && b[1] == 0
                        && b[2] == 0
                        && w_px[0] == 255
                        && w_px[1] == 255
                        && w_px[2] == 255;
                    b[3] = if is_transparent { 0 } else { 255 };
                }
            }
        }

        // Convert BGRA -> RGBA.
        let mut rgba = vec![0u8; byte_len];
        for (src, dst) in on_black.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }

        Bitmap::from_rgba(ICON_PX, ICON_PX, rgba)
    }

    fn render_icon_on_bg(hicon: HICON, fill_byte: u8) -> Option<Vec<u8>> {
        let w = ICON_PX as i32;
        let h = ICON_PX as i32;
        let byte_len = (ICON_PX * ICON_PX * 4) as usize;

        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            if hdc.is_null() {
                return None;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed()],
            };

            let mut bits: *mut std::ffi::c_void = null_mut();
            let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if hbm.is_null() || bits.is_null() {
                DeleteDC(hdc);
                return None;
            }

            let old = SelectObject(hdc, hbm);
            let slice = std::slice::from_raw_parts_mut(bits as *mut u8, byte_len);
            slice.fill(fill_byte);

            let ok = DrawIconEx(hdc, 0, 0, hicon, w, h, 0, null_mut(), DI_NORMAL);
            let out = if ok != 0 { Some(slice.to_vec()) } else { None };

            SelectObject(hdc, old);
            DeleteObject(hbm);
            DeleteDC(hdc);
            let _ = null::<u8>();
            out
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn extract_bitmap(_path: &str, _index: i32) -> Option<Bitmap> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_unquoted_and_negative_display_icons() {
        assert_eq!(
            parse_display_icon(r#""C:\Program Files\App\app.exe",0"#),
            Some(IconSpec {
                path: r"C:\Program Files\App\app.exe".into(),
                index: 0,
            })
        );
        assert_eq!(
            parse_display_icon(r"C:\Program Files\App\app.exe,-101"),
            Some(IconSpec {
                path: r"C:\Program Files\App\app.exe".into(),
                index: -101,
            })
        );
        assert_eq!(
            parse_display_icon(r#""C:\Program Files\App\icon.ico""#),
            Some(IconSpec {
                path: r"C:\Program Files\App\icon.ico".into(),
                index: 0,
            })
        );
        assert_eq!(parse_display_icon("   "), None);
    }
}
