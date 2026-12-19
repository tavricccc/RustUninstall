use cpui::{Appearance, Locale};
use rustuninstall_core::{LeftoverReason, format_bytes_nonzero, format_count};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    ZhTw,
    En,
}

impl Default for Lang {
    fn default() -> Self {
        if rustuninstall_core::is_system_zh_tw() {
            Self::ZhTw
        } else {
            Self::En
        }
    }
}

impl Lang {
    pub fn toggle(self) -> Self {
        match self {
            Lang::ZhTw => Lang::En,
            Lang::En => Lang::ZhTw,
        }
    }

    pub fn cpui_locale(self) -> Locale {
        match self {
            Lang::ZhTw => Locale::zh_tw(),
            Lang::En => Locale::en(),
        }
    }

    pub fn switch_label(self) -> &'static str {
        match self {
            Lang::ZhTw => "繁中",
            Lang::En => "EN",
        }
    }

    pub fn switch_tooltip(self) -> &'static str {
        match self {
            Lang::ZhTw => "Switch to English",
            Lang::En => "切換為繁體中文",
        }
    }

    pub fn tr(self) -> &'static Strings {
        match self {
            Lang::ZhTw => &ZH_TW,
            Lang::En => &EN,
        }
    }

    pub fn appearance_tooltip(self, appearance: Appearance) -> &'static str {
        match (self, appearance) {
            (Lang::ZhTw, Appearance::System) => "外觀：跟隨系統（點擊切換）",
            (Lang::ZhTw, Appearance::Light) => "外觀：淺色模式（點擊切換）",
            (Lang::ZhTw, Appearance::Dark) => "外觀：深色模式（點擊切換）",
            (Lang::En, Appearance::System) => "Theme: System (click to cycle)",
            (Lang::En, Appearance::Light) => "Theme: Light (click to cycle)",
            (Lang::En, Appearance::Dark) => "Theme: Dark (click to cycle)",
        }
    }

    pub fn reason_label(self, reason: LeftoverReason) -> &'static str {
        match (self, reason) {
            (Lang::ZhTw, LeftoverReason::RemainingInstallDir) => "安裝資料夾",
            (Lang::ZhTw, LeftoverReason::DeadShortcut) => "無效捷徑",
            (Lang::ZhTw, LeftoverReason::RemainingUninstallKey) => "解除安裝登錄檔",
            (Lang::ZhTw, LeftoverReason::StartupEntry) => "開機啟動項",
            (Lang::ZhTw, LeftoverReason::AppDataMatch) => "應用程式資料",
            (Lang::ZhTw, LeftoverReason::SoftwareRegistryMatch) => "軟體登錄檔",
            (Lang::ZhTw, LeftoverReason::MsiGuidMatch) => "MSI 登錄檔",
            (Lang::En, LeftoverReason::RemainingInstallDir) => "Install folder",
            (Lang::En, LeftoverReason::DeadShortcut) => "Dead shortcut",
            (Lang::En, LeftoverReason::RemainingUninstallKey) => "Uninstall key",
            (Lang::En, LeftoverReason::StartupEntry) => "Startup entry",
            (Lang::En, LeftoverReason::AppDataMatch) => "App data",
            (Lang::En, LeftoverReason::SoftwareRegistryMatch) => "Software key",
            (Lang::En, LeftoverReason::MsiGuidMatch) => "MSI key",
        }
    }

    pub fn format_app_summary(self, count: usize, total_bytes: u64) -> String {
        let c = format_count(count as u64);
        let size = format_bytes_nonzero(total_bytes);
        match self {
            Lang::ZhTw => format!("{c} 個程式 · {size}"),
            Lang::En => format!("{c} apps · {size}"),
        }
    }

    pub fn format_search_summary(self, shown: usize, total: usize) -> String {
        match self {
            Lang::ZhTw => format!("找到 {shown} / {total} 個程式"),
            Lang::En => format!("{shown} of {total} apps"),
        }
    }

    pub fn format_awaiting_removal(self, name: &str) -> String {
        match self {
            Lang::ZhTw => format!("等待「{name}」完成解除安裝…"),
            Lang::En => format!("Waiting for “{name}” to finish uninstalling…"),
        }
    }

    pub fn format_uninstalling(self, name: &str, force: bool) -> String {
        match (self, force) {
            (Lang::ZhTw, false) => format!("正在解除安裝「{name}」…"),
            (Lang::ZhTw, true) => format!("正在掃描「{name}」的殘留項目…"),
            (Lang::En, false) => format!("Uninstalling “{name}”…"),
            (Lang::En, true) => format!("Scanning leftovers for “{name}”…"),
        }
    }

    pub fn format_leftover_summary(self, total: usize, checked: usize, reclaim_bytes: u64) -> String {
        let size = format_bytes_nonzero(reclaim_bytes);
        match self {
            Lang::ZhTw => format!("找到 {total} 項殘留 · 已選 {checked} 項（可釋出 {size}）"),
            Lang::En => format!("{total} leftovers found · {checked} selected ({size})"),
        }
    }

    pub fn format_remove_selected(self, count: usize) -> String {
        match self {
            Lang::ZhTw => format!("移除已選項目 ({count})"),
            Lang::En => format!("Remove Selected ({count})"),
        }
    }

    pub fn format_confirm_remove_title(self, count: usize, permanent: bool) -> String {
        match (self, permanent) {
            (Lang::ZhTw, false) => format!("移除這 {count} 個殘留項目？"),
            (Lang::ZhTw, true) => format!("永久刪除這 {count} 個殘留項目？"),
            (Lang::En, false) => format!("Remove {count} leftover items?"),
            (Lang::En, true) => format!("Permanently delete {count} leftover items?"),
        }
    }

    pub fn format_confirm_remove_desc(
        self,
        files: usize,
        reg: usize,
        size_bytes: u64,
        permanent: bool,
    ) -> String {
        let size = format_bytes_nonzero(size_bytes);
        match (self, permanent) {
            (Lang::ZhTw, false) => format!(
                "{files} 個檔案/資料夾將移至資源回收筒（{size}），{reg} 個登錄檔項目將在刪除前自動匯出 .reg 備份。"
            ),
            (Lang::ZhTw, true) => format!(
                "{files} 個檔案/資料夾將永久刪除且無法復原（{size}），{reg} 個登錄檔項目將在刪除前自動匯出 .reg 備份。"
            ),
            (Lang::En, false) => format!(
                "{files} file/folder items will be moved to the Recycle Bin ({size}). {reg} registry items will be backed up to a .reg file first."
            ),
            (Lang::En, true) => format!(
                "{files} file/folder items will be permanently deleted ({size}). {reg} registry items will be backed up to a .reg file first."
            ),
        }
    }

    pub fn format_removal_done(
        self,
        files: usize,
        reg: usize,
        failed: usize,
        has_backup: bool,
    ) -> String {
        let removed = files + reg;
        match (self, failed, has_backup) {
            (Lang::ZhTw, 0, true) => format!("已清理 {removed} 個殘留項目（已自動備份 .reg）"),
            (Lang::ZhTw, 0, false) => format!("已清理 {removed} 個殘留項目"),
            (Lang::ZhTw, _, _) => format!("已清理 {removed} 項，另有 {failed} 項無法移除（可能使用中或需要管理員權限）"),
            (Lang::En, 0, true) => format!("Cleaned {removed} leftovers (.reg backup saved)"),
            (Lang::En, 0, false) => format!("Cleaned {removed} leftovers"),
            (Lang::En, _, _) => format!("Cleaned {removed} items; {failed} failed (in use or needs Admin)"),
        }
    }

    pub fn format_no_leftovers(self, name: &str) -> String {
        match self {
            Lang::ZhTw => format!("「{name}」已移除乾淨，未發現殘留項目"),
            Lang::En => format!("“{name}” is clean — no leftovers found"),
        }
    }

    pub fn format_uninstall_failed(self, err: &str) -> String {
        match self {
            Lang::ZhTw => format!("無法執行解除安裝程式：{err}"),
            Lang::En => format!("Failed to run uninstaller: {err}"),
        }
    }

    pub fn format_force_confirm_title(self, name: &str) -> String {
        match self {
            Lang::ZhTw => format!("強制移除「{name}」？"),
            Lang::En => format!("Force remove “{name}”?"),
        }
    }
}

pub struct Strings {
    pub scope_apps: &'static str,
    pub scope_all: &'static str,
    pub scope_aria: &'static str,
    pub refresh: &'static str,
    pub search_placeholder: &'static str,
    pub theme_aria: &'static str,
    pub window_minimize: &'static str,
    pub window_maximize: &'static str,
    pub window_restore: &'static str,
    pub window_close: &'static str,

    pub col_name: &'static str,
    pub col_publisher: &'static str,
    pub col_size: &'static str,
    pub col_installed: &'static str,

    pub menu_uninstall: &'static str,
    pub menu_force: &'static str,
    pub menu_open_folder: &'static str,
    pub menu_open_registry: &'static str,
    pub menu_copy_name: &'static str,
    pub menu_copy_reg: &'static str,
    pub menu_copy_info: &'static str,

    pub loading_title: &'static str,
    pub empty_search_title: &'static str,
    pub empty_search_desc: &'static str,
    pub uninstalling_desc: &'static str,
    pub awaiting_removal_desc: &'static str,
    pub btn_cancel: &'static str,
    pub btn_back_to_list: &'static str,
    pub btn_scan_now: &'static str,
    pub force_confirm_desc: &'static str,
    pub force_confirm_btn: &'static str,

    pub tier_high: &'static str,
    pub tier_high_hint: &'static str,
    pub tier_medium: &'static str,
    pub tier_medium_hint: &'static str,
    pub permanent_delete: &'static str,
    pub reg_backup_note: &'static str,
    pub btn_skip: &'static str,
    pub btn_select_high: &'static str,
    pub btn_select_none: &'static str,
    pub confirm_remove_btn: &'static str,

    pub btn_ok: &'static str,
    pub info_clean_title: &'static str,
    pub info_removal_done_title: &'static str,
    pub info_no_uninstaller_title: &'static str,
    pub info_error_title: &'static str,
    pub notice_no_uninstaller: &'static str,
    pub admin_hint: &'static str,
    pub admin_tooltip: &'static str,
    pub status_ready: &'static str,
}

const ZH_TW: Strings = Strings {
    scope_apps: "應用程式",
    scope_all: "全部項目",
    scope_aria: "顯示範圍",
    refresh: "重新整理 (F5)",
    search_placeholder: "搜尋已安裝程式…",
    theme_aria: "切換佈景主題",
    window_minimize: "最小化",
    window_maximize: "最大化",
    window_restore: "還原",
    window_close: "關閉",

    col_name: "名稱",
    col_publisher: "發行者",
    col_size: "大小",
    col_installed: "安裝日期",

    menu_uninstall: "解除安裝",
    menu_force: "強制移除…",
    menu_open_folder: "在檔案總管中開啟",
    menu_open_registry: "在登錄編輯程式中開啟",
    menu_copy_name: "複製名稱",
    menu_copy_reg: "複製登錄檔路徑",
    menu_copy_info: "複製程式資訊",

    loading_title: "正在讀取已安裝程式…",
    empty_search_title: "找不到符合的程式",
    empty_search_desc: "試試其他關鍵字，或切換為「全部項目」。",
    uninstalling_desc: "請完成官方解除安裝程式，結束後將自動掃描殘留項目。",
    awaiting_removal_desc: "尚未偵測到程式移除；若官方視窗仍開啟請先完成操作，若已取消請返回清單。",
    btn_cancel: "取消",
    btn_back_to_list: "返回清單",
    btn_scan_now: "立即掃描殘留",
    force_confirm_desc: "略過官方解除安裝程式，直接掃描此程式的安裝資料夾、捷徑與登錄檔殘留項目供您確認移除。",
    force_confirm_btn: "掃描殘留",

    tier_high: "高信心度",
    tier_high_hint: "預設勾選 · 直接關聯於安裝路徑或解除安裝登錄檔",
    tier_medium: "中信心度",
    tier_medium_hint: "預設不勾選 · 位於 AppData 或 Software 登錄檔，請確認後再勾選",
    permanent_delete: "永久刪除（不經資源回收筒）",
    reg_backup_note: "刪除登錄檔前將自動匯出 .reg 備份至本機 backups 資料夾",
    btn_skip: "略過",
    btn_select_high: "僅選高信心",
    btn_select_none: "全部取消",
    confirm_remove_btn: "確認移除",

    btn_ok: "確定",
    info_clean_title: "移除完成",
    info_removal_done_title: "清理完成",
    info_no_uninstaller_title: "無法執行官方解除安裝",
    info_error_title: "解除安裝失敗",
    notice_no_uninstaller: "此項目沒有官方解除安裝指令，請改用「強制移除」",
    admin_hint: "管理員權限",
    admin_tooltip: "以系統管理員身分執行，可完整移除所有程式與殘留",
    status_ready: "就緒",
};

const EN: Strings = Strings {
    scope_apps: "Apps",
    scope_all: "All",
    scope_aria: "List scope",
    refresh: "Refresh (F5)",
    search_placeholder: "Search installed apps…",
    theme_aria: "Toggle theme",
    window_minimize: "Minimize",
    window_maximize: "Maximize",
    window_restore: "Restore",
    window_close: "Close",

    col_name: "Name",
    col_publisher: "Publisher",
    col_size: "Size",
    col_installed: "Installed On",

    menu_uninstall: "Uninstall",
    menu_force: "Force Removal…",
    menu_open_folder: "Open in File Explorer",
    menu_open_registry: "Open in Registry Editor",
    menu_copy_name: "Copy Name",
    menu_copy_reg: "Copy Registry Path",
    menu_copy_info: "Copy App Info",

    loading_title: "Reading installed applications…",
    empty_search_title: "No matching applications",
    empty_search_desc: "Try another search term, or switch to “All”.",
    uninstalling_desc: "Complete the official uninstaller; leftovers will be scanned automatically when it finishes.",
    awaiting_removal_desc: "Removal not detected yet. Finish the official uninstaller if it is still open, or go back if you cancelled.",
    btn_cancel: "Cancel",
    btn_back_to_list: "Back to List",
    btn_scan_now: "Scan Leftovers Now",
    force_confirm_desc: "Skips the official uninstaller and scans the install folder, dead shortcuts, and registry entries for review.",
    force_confirm_btn: "Scan Leftovers",

    tier_high: "High Confidence",
    tier_high_hint: "Checked by default · directly tied to install path or Uninstall key",
    tier_medium: "Medium Confidence",
    tier_medium_hint: "Unchecked by default · AppData / Software matches, review before removing",
    permanent_delete: "Permanent delete (skip Recycle Bin)",
    reg_backup_note: "Registry items are automatically backed up to a .reg file before deletion",
    btn_skip: "Skip",
    btn_select_high: "High Only",
    btn_select_none: "Select None",
    confirm_remove_btn: "Remove",

    btn_ok: "OK",
    info_clean_title: "Uninstall Complete",
    info_removal_done_title: "Cleanup Complete",
    info_no_uninstaller_title: "No Official Uninstaller",
    info_error_title: "Uninstall Failed",
    notice_no_uninstaller: "No official uninstaller found — try Force Removal",
    admin_hint: "Administrator",
    admin_tooltip: "Run as Administrator to completely uninstall all apps and leftovers",
    status_ready: "Ready",
};
