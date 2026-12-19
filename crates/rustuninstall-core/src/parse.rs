//! Parsing helpers for UninstallString, InstallLocation inference, MSI GUIDs, and InstallDate.

use std::path::{Path, PathBuf};

use crate::protect::is_protected_path;

/// Parsed command line split into executable path and raw argument string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommand {
    pub executable: String,
    pub arguments: String,
    pub is_msi: bool,
}

/// Parses a Windows `UninstallString` into `(executable, arguments)`.
///
/// Handles:
/// - Quoted paths: `"C:\Program Files\App\uninst.exe" /S`
/// - Unquoted paths with spaces: `C:\Program Files\App\uninst.exe /silent`
/// - `MsiExec.exe /I{GUID}` (rewritten to `/X{GUID}` so it uninstalls instead of repair/modify)
/// - Environment variable expansion (`%ProgramFiles%`, `%LocalAppData%`, etc.)
pub fn parse_uninstall_command(raw: &str) -> Option<ParsedCommand> {
    let expanded = expand_env_vars(raw.trim());
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (exe, args) = if let Some(after_quote) = trimmed.strip_prefix('"') {
        let end = after_quote.find('"')?;
        let exe = after_quote[..end].trim().to_string();
        let args = after_quote[end + 1..].trim().to_string();
        (exe, args)
    } else {
        split_unquoted_command(trimmed)
    };

    if exe.is_empty() {
        return None;
    }

    let exe_lower = exe.to_lowercase();
    let is_msi = exe_lower == "msiexec"
        || exe_lower == "msiexec.exe"
        || exe_lower.ends_with(r"\msiexec.exe")
        || exe_lower.ends_with(r"\msiexec");

    let args = if is_msi {
        normalize_msi_uninstall_args(&args)
    } else {
        args
    };

    Some(ParsedCommand {
        executable: exe,
        arguments: args,
        is_msi,
    })
}

/// Splits an unquoted command line by finding a known executable extension boundary (`.exe`,
/// `.msi`, `.bat`, `.cmd`, `.com`) even when the path contains spaces.
fn split_unquoted_command(s: &str) -> (String, String) {
    let lower = s.to_lowercase();
    for ext in [".exe", ".msi", ".bat", ".cmd", ".com"] {
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(ext) {
            let end = search_from + rel + ext.len();
            let next_char = s[end..].chars().next();
            if next_char.is_none() || next_char.is_some_and(char::is_whitespace) {
                let exe = s[..end].trim().to_string();
                let args = s[end..].trim().to_string();
                return (exe, args);
            }
            search_from = end;
        }
    }
    match s.split_once(char::is_whitespace) {
        Some((exe, args)) => (exe.trim().to_string(), args.trim().to_string()),
        None => (s.to_string(), String::new()),
    }
}

/// Windows Installer entries often store `MsiExec.exe /I{GUID}` (which opens the modify/repair
/// dialog); converting `/I` -> `/X` directly launches Uninstall like GeekUninstaller.
fn normalize_msi_uninstall_args(args: &str) -> String {
    let trimmed = args.trim();
    for prefix in ["/I", "/i", "-I", "-i"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let next = rest.chars().next();
            if next.is_some_and(|c| c == '{' || c.is_whitespace()) {
                return format!("/X{rest}");
            }
        }
    }
    trimmed.to_string()
}

/// Expands `%VAR%` environment placeholders using the current process environment.
pub fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        if let Some(end) = after_start.find('%') {
            let var_name = &after_start[..end];
            if !var_name.is_empty()
                && var_name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '(' || c == ')')
                && let Ok(val) = std::env::var(var_name)
            {
                out.push_str(&val);
                rest = &after_start[end + 1..];
                continue;
            }
            out.push('%');
            rest = after_start;
        } else {
            out.push('%');
            rest = after_start;
            break;
        }
    }
    out.push_str(rest);
    out
}

/// Extracts an MSI ProductCode GUID `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` from the registry
/// subkey name or UninstallString.
pub fn extract_msi_product_code(subkey: &str, uninstall_str: Option<&str>) -> Option<String> {
    if let Some(guid) = find_guid(subkey) {
        return Some(guid);
    }
    uninstall_str.and_then(find_guid)
}

fn find_guid(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() < 38 {
        return None;
    }
    for i in 0..=bytes.len() - 38 {
        if bytes[i] == b'{' && bytes[i + 37] == b'}' {
            let candidate = &s[i..i + 38];
            if is_valid_guid(candidate) {
                return Some(candidate.to_uppercase());
            }
        }
    }
    None
}

fn is_valid_guid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 38 || b[0] != b'{' || b[37] != b'}' {
        return false;
    }
    for (idx, &ch) in b[1..37].iter().enumerate() {
        let is_dash = matches!(idx, 8 | 13 | 18 | 23);
        if is_dash {
            if ch != b'-' {
                return false;
            }
        } else if !ch.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Parses `YYYYMMDD` (the standard Registry `InstallDate` format) into `("YYYY-MM-DD", 20250115)`.
pub fn parse_install_date(raw: &str) -> Option<(String, u32)> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != 8 {
        return None;
    }
    let y: u32 = digits[0..4].parse().ok()?;
    let m: u32 = digits[4..6].parse().ok()?;
    let d: u32 = digits[6..8].parse().ok()?;
    if !(1980..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let num = y * 10_000 + m * 100 + d;
    Some((format!("{y:04}-{m:02}-{d:02}"), num))
}

/// System/wrapper executables whose parent folder must NEVER be inferred as an app's install dir.
const SYSTEM_UNINSTALLERS: [&str; 9] = [
    "msiexec.exe",
    "msiexec",
    "rundll32.exe",
    "rundll32",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "wscript.exe",
    "cscript.exe",
];

/// Infers a clean, safe `InstallLocation` from `InstallLocation`, `DisplayIcon`, or `UninstallString`.
/// Returns `(path, inferred)` where `inferred` is `false` when it came directly from `InstallLocation`.
pub fn infer_install_location(
    install_location: Option<&str>,
    display_icon: Option<&str>,
    uninstall_string: Option<&str>,
) -> Option<(PathBuf, bool)> {
    // 1. Direct InstallLocation value.
    if let Some(raw) = install_location
        && let Some(path) = clean_dir_candidate(raw)
    {
        return Some((path, false));
    }

    // 2. Infer from DisplayIcon (e.g. `"C:\Program Files\App\app.exe",0`).
    if let Some(icon) = display_icon
        && let Some(path) = dir_from_icon_string(icon)
    {
        return Some((path, true));
    }

    // 3. Infer from UninstallString executable path.
    if let Some(cmd) = uninstall_string
        && let Some(parsed) = parse_uninstall_command(cmd)
    {
        let exe_name = Path::new(&parsed.executable)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !parsed.is_msi
            && !SYSTEM_UNINSTALLERS.contains(&exe_name.as_str())
            && let Some(path) = dir_from_file_path(&parsed.executable)
        {
            return Some((path, true));
        }
    }

    None
}

fn clean_dir_candidate(raw: &str) -> Option<PathBuf> {
    let expanded = expand_env_vars(raw.trim());
    let cleaned = expanded.trim().trim_matches('"').trim_end_matches(['\\', '/']);
    if cleaned.is_empty() || is_protected_path(cleaned) {
        return None;
    }
    let lower = cleaned.to_lowercase();
    if lower.contains(r"\windows\installer") || lower.contains(r"\package cache") {
        return None;
    }
    Some(PathBuf::from(cleaned))
}

fn dir_from_icon_string(raw: &str) -> Option<PathBuf> {
    let expanded = expand_env_vars(raw.trim());
    let trimmed = expanded.trim();
    // Strip trailing icon index `,0` or `,-101`.
    let without_index = match trimmed.rsplit_once(',') {
        Some((left, right)) if right.trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => {
            left
        }
        _ => trimmed,
    };
    let file_path = without_index.trim().trim_matches('"');
    dir_from_file_path(file_path)
}

fn dir_from_file_path(file_path: &str) -> Option<PathBuf> {
    let cleaned = file_path.trim().trim_matches('"');
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_lowercase();
    if lower.contains(r"\windows\installer")
        || lower.contains(r"\package cache")
        || lower.contains(r"\temp\")
    {
        return None;
    }
    let mut dir = Path::new(cleaned).parent()?;
    // If the uninstaller lives in `<App>\Uninstall\uninst.exe` or `<App>\bin\app.exe`, step up one
    // level when the parent is still a safe app folder.
    if let Some(leaf) = dir.file_name().and_then(|n| n.to_str()) {
        let leaf_lower = leaf.to_lowercase();
        if matches!(leaf_lower.as_str(), "uninstall" | "uninst" | "bin")
            && let Some(parent) = dir.parent()
            && !is_protected_path(&parent.to_string_lossy())
        {
            dir = parent;
        }
    }
    let dir_str = dir.to_string_lossy();
    if is_protected_path(&dir_str) {
        return None;
    }
    Some(dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_unquoted_and_msi_commands() {
        let q = parse_uninstall_command(r#""C:\Program Files\Acme App\unins000.exe" /SILENT"#)
            .expect("quoted");
        assert_eq!(q.executable, r"C:\Program Files\Acme App\unins000.exe");
        assert_eq!(q.arguments, "/SILENT");
        assert!(!q.is_msi);

        let u = parse_uninstall_command(r"C:\Program Files\My App\uninstall.exe --force")
            .expect("unquoted with spaces");
        assert_eq!(u.executable, r"C:\Program Files\My App\uninstall.exe");
        assert_eq!(u.arguments, "--force");

        let msi = parse_uninstall_command(
            "MsiExec.exe /I{12345678-1234-1234-1234-1234567890AB}",
        )
        .expect("msi");
        assert_eq!(msi.executable, "MsiExec.exe");
        assert_eq!(msi.arguments, "/X{12345678-1234-1234-1234-1234567890AB}");
        assert!(msi.is_msi);

        let msi_x = parse_uninstall_command(
            "msiexec.exe /X {12345678-1234-1234-1234-1234567890AB} /qn",
        )
        .expect("msi /X");
        assert_eq!(
            msi_x.arguments,
            "/X {12345678-1234-1234-1234-1234567890AB} /qn"
        );
    }

    #[test]
    fn infers_install_location_safely() {
        // Direct location wins.
        assert_eq!(
            infer_install_location(
                Some(r#""C:\Program Files\7-Zip\""#),
                Some(r"C:\Other\icon.exe,0"),
                None,
            ),
            Some((PathBuf::from(r"C:\Program Files\7-Zip"), false))
        );

        // Falls back to DisplayIcon.
        assert_eq!(
            infer_install_location(
                None,
                Some(r#""C:\Program Files\Acme\acme.exe",0"#),
                Some("MsiExec.exe /X{12345678-1234-1234-1234-1234567890AB}"),
            ),
            Some((PathBuf::from(r"C:\Program Files\Acme"), true))
        );

        // Steps up from Uninstall subfolder in UninstallString.
        assert_eq!(
            infer_install_location(
                None,
                None,
                Some(r#""C:\Program Files\CoolTool\Uninstall\uninst.exe" /S"#),
            ),
            Some((PathBuf::from(r"C:\Program Files\CoolTool"), true))
        );

        // Rejects protected system folders & MSI Installer cache.
        assert_eq!(
            infer_install_location(
                Some(r"C:\Program Files"),
                Some(r"C:\Windows\Installer\{12345678-1234-1234-1234-1234567890AB}\icon.ico"),
                Some("MsiExec.exe /X{12345678-1234-1234-1234-1234567890AB}"),
            ),
            None
        );
    }

    #[test]
    fn extracts_msi_guid_and_install_date() {
        assert_eq!(
            extract_msi_product_code("{abcdef01-2345-6789-abcd-ef0123456789}", None),
            Some("{ABCDEF01-2345-6789-ABCD-EF0123456789}".into())
        );
        assert_eq!(
            extract_msi_product_code(
                "SomeApp",
                Some("MsiExec.exe /I{ABCDEF01-2345-6789-ABCD-EF0123456789}")
            ),
            Some("{ABCDEF01-2345-6789-ABCD-EF0123456789}".into())
        );
        assert_eq!(
            parse_install_date("20250318"),
            Some(("2025-03-18".into(), 20250318))
        );
        assert_eq!(parse_install_date("not-a-date"), None);
    }
}
