use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use cpui::{Appearance, Bitmap, Waker};
use rustuninstall_core::{
    AppFingerprint, Confidence, InstalledApp, LeftoverItem, PublisherIndex, RemovalReport,
    SortColumn, SortOrder, UninstallPhase, WaitAction, default_backup_dir, delete_leftovers,
    is_elevated, list_installed_apps, run_official_uninstaller_with_wait, scan_leftovers,
    sort_apps,
};

use crate::i18n::Lang;
use crate::icons::extract_icons_batch;
use crate::settings::Settings;

#[derive(Debug, Clone)]
pub struct InfoModal {
    pub title: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppScope {
    /// Clean GeekUninstaller-style list: hides system components, updates, and non-uninstallable entries.
    #[default]
    Desktop,
    /// Shows every registry entry including system components and updates.
    All,
}

#[derive(Debug, Clone)]
pub struct LeftoversState {
    pub app_name: String,
    pub items: Vec<LeftoverItem>,
    pub permanent_delete: bool,
}

impl LeftoversState {
    pub fn checked_counts(&self) -> (usize, usize, u64) {
        let mut files = 0usize;
        let mut reg = 0usize;
        let mut bytes = 0u64;
        for item in &self.items {
            if item.checked {
                if item.kind.is_registry() {
                    reg += 1;
                } else {
                    files += 1;
                    bytes = bytes.saturating_add(item.size_bytes);
                }
            }
        }
        (files, reg, bytes)
    }

    pub fn select_high_only(&mut self) {
        for item in &mut self.items {
            item.checked = item.confidence == Confidence::High;
        }
    }

    pub fn select_none(&mut self) {
        for item in &mut self.items {
            item.checked = false;
        }
    }
}

#[derive(Debug)]
pub struct UninstallControl {
    phase: AtomicU8,
    cancel: AtomicBool,
    proceed_now: AtomicBool,
}

impl UninstallControl {
    pub fn new() -> Self {
        Self {
            phase: AtomicU8::new(0),
            cancel: AtomicBool::new(false),
            proceed_now: AtomicBool::new(false),
        }
    }

    pub fn phase(&self) -> UninstallPhase {
        match self.phase.load(Ordering::Relaxed) {
            1 => UninstallPhase::AwaitingRemoval,
            _ => UninstallPhase::RunningProcess,
        }
    }

    pub fn set_phase(&self, phase: UninstallPhase) -> bool {
        let val = match phase {
            UninstallPhase::RunningProcess => 0,
            UninstallPhase::AwaitingRemoval => 1,
        };
        self.phase.swap(val, Ordering::Relaxed) != val
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn request_proceed_now(&self) {
        self.proceed_now.store(true, Ordering::Relaxed);
    }

    pub fn poll_action(&self) -> WaitAction {
        if self.cancel.load(Ordering::Relaxed) {
            WaitAction::Cancel
        } else if self.proceed_now.load(Ordering::Relaxed) {
            WaitAction::ProceedToScan
        } else {
            WaitAction::Continue
        }
    }
}

#[derive(Debug, Clone)]
pub enum ViewMode {
    AppList,
    Busy {
        app_name: String,
        force: bool,
        started_at: Instant,
        control: Option<Arc<UninstallControl>>,
    },
    Leftovers(LeftoversState),
}

enum UninstallJobResult {
    Scanned {
        app_name: String,
        leftovers: Vec<LeftoverItem>,
    },
    Failed(String),
    Cancelled,
}

pub struct AppState {
    pub lang: Lang,
    pub appearance: Appearance,
    pub elevated: bool,
    pub scope: AppScope,
    pub sort_col: SortColumn,
    pub sort_order: SortOrder,

    pub all_apps: Vec<InstalledApp>,
    pub visible_indices: Vec<usize>,
    pub icons: HashMap<String, Bitmap>,
    pub search_query: String,
    pub focus_search: bool,
    pub selected_id: Option<String>,
    pub scroll_to_row: Option<usize>,

    pub view: ViewMode,
    pub loading: bool,
    pub loading_started_at: Option<Instant>,
    pub pending_force_app: Option<InstalledApp>,
    pub pending_info: Option<InfoModal>,
    pub open_info_dialog: bool,

    load_rx: Option<Receiver<Vec<InstalledApp>>>,
    icon_rx: Option<Receiver<Vec<(String, Bitmap)>>>,
    uninstall_rx: Option<Receiver<UninstallJobResult>>,
    delete_rx: Option<Receiver<RemovalReport>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            lang: Lang::default(),
            appearance: Appearance::System,
            elevated: is_elevated(),
            scope: AppScope::Desktop,
            sort_col: SortColumn::Name,
            sort_order: SortOrder::Asc,
            all_apps: Vec::new(),
            visible_indices: Vec::new(),
            icons: HashMap::new(),
            search_query: String::new(),
            focus_search: false,
            selected_id: None,
            scroll_to_row: None,
            view: ViewMode::AppList,
            loading: false,
            loading_started_at: None,
            pending_force_app: None,
            pending_info: None,
            open_info_dialog: false,
            load_rx: None,
            icon_rx: None,
            uninstall_rx: None,
            delete_rx: None,
        }
    }

    pub fn apply_settings(&mut self, settings: &Settings) {
        self.lang = settings.lang;
        self.appearance = settings.appearance;
        self.sort_col = settings.sort_col;
        self.sort_order = settings.sort_order;
        self.scope = settings.scope;
    }

    pub fn cycle_appearance(&mut self) -> Appearance {
        self.appearance = match self.appearance {
            Appearance::System => Appearance::Light,
            Appearance::Light => Appearance::Dark,
            Appearance::Dark => Appearance::System,
        };
        self.appearance
    }

    pub fn show_info(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.pending_info = Some(InfoModal {
            title: title.into(),
            message: message.into(),
        });
        self.open_info_dialog = true;
    }

    pub fn is_busy(&self) -> bool {
        self.loading || matches!(self.view, ViewMode::Busy { .. }) || self.delete_rx.is_some()
    }

    /// Loads `apps` directly (used by background poll and offscreen UI tests).
    pub fn load_apps(&mut self, mut apps: Vec<InstalledApp>) {
        sort_apps(&mut apps, self.sort_col, self.sort_order);
        self.all_apps = apps;
        self.rebuild_visible();
    }

    /// Triggers background enumeration of all installed apps without overwriting the status bar.
    pub fn refresh_apps(&mut self, waker: Waker) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.loading_started_at = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        self.load_rx = Some(rx);
        std::thread::spawn(move || {
            let apps = list_installed_apps();
            let _ = tx.send(apps);
            waker.wake();
        });
    }

    pub fn set_sort(&mut self, col: SortColumn) {
        if self.sort_col == col {
            self.sort_order = self.sort_order.flipped();
        } else {
            self.sort_col = col;
            self.sort_order = match col {
                SortColumn::Name | SortColumn::Publisher => SortOrder::Asc,
                SortColumn::Size | SortColumn::InstalledOn => SortOrder::Desc,
            };
        }
        sort_apps(&mut self.all_apps, self.sort_col, self.sort_order);
        self.rebuild_visible();
    }

    pub fn rebuild_visible(&mut self) {
        let q = self.search_query.trim().to_lowercase();
        self.visible_indices.clear();
        for (idx, app) in self.all_apps.iter().enumerate() {
            if self.scope == AppScope::Desktop && app.is_hidden_by_default() {
                continue;
            }
            if !q.is_empty() {
                let name_hit = app.display_name.to_lowercase().contains(&q);
                let pub_hit = app
                    .publisher
                    .as_deref()
                    .is_some_and(|p| p.to_lowercase().contains(&q));
                if !name_hit && !pub_hit {
                    continue;
                }
            }
            self.visible_indices.push(idx);
        }

        // Keep selection strictly in sync with visible rows.
        if let Some(sel) = &self.selected_id
            && !self
                .visible_indices
                .iter()
                .any(|&i| &self.all_apps[i].id == sel)
        {
            self.selected_id = None;
        }
    }

    pub fn selected_app(&self) -> Option<&InstalledApp> {
        let id = self.selected_id.as_deref()?;
        self.all_apps.iter().find(|a| a.id == id)
    }

    pub fn selected_visible_row(&self) -> Option<usize> {
        let id = self.selected_id.as_deref()?;
        self.visible_indices
            .iter()
            .position(|&idx| self.all_apps[idx].id == id)
    }

    pub fn select_visible_row(&mut self, row: usize) {
        if let Some(&idx) = self.visible_indices.get(row) {
            self.selected_id = Some(self.all_apps[idx].id.clone());
            self.scroll_to_row = Some(row);
        }
    }

    pub fn visible_total_bytes(&self) -> u64 {
        self.visible_indices
            .iter()
            .map(|&i| self.all_apps[i].estimated_size_bytes)
            .sum()
    }

    /// Starts standard Uninstall (runs official uninstaller, then scans leftovers) or Force Removal
    /// (skips official uninstaller, immediately scans leftovers).
    pub fn start_uninstall(&mut self, app: InstalledApp, force: bool, waker: Waker) {
        if !force && app.preferred_uninstall_string(false).is_none() {
            let tr = self.lang.tr();
            self.show_info(tr.info_no_uninstaller_title, tr.notice_no_uninstaller);
            return;
        }

        // Capture fingerprint & publisher collision index BEFORE uninstall runs.
        let pub_index = PublisherIndex::from_apps(&self.all_apps);
        let fingerprint = AppFingerprint::capture(&app, &pub_index);
        let app_name = app.display_name.clone();

        let control = (!force).then(|| Arc::new(UninstallControl::new()));
        self.view = ViewMode::Busy {
            app_name: app_name.clone(),
            force,
            started_at: Instant::now(),
            control: control.clone(),
        };

        let (tx, rx) = mpsc::channel();
        self.uninstall_rx = Some(rx);

        std::thread::spawn(move || {
            let result = if force {
                let leftovers = scan_leftovers(&fingerprint, true);
                UninstallJobResult::Scanned {
                    app_name,
                    leftovers,
                }
            } else {
                let ctrl = control.expect("control present for standard uninstall");
                let tick_waker = waker.clone();
                match run_official_uninstaller_with_wait(&app, false, |phase| {
                    if ctrl.set_phase(phase) {
                        tick_waker.wake();
                    }
                    ctrl.poll_action()
                }) {
                    Ok(outcome) if outcome.cancelled => UninstallJobResult::Cancelled,
                    Ok(_) => {
                        let leftovers = scan_leftovers(&fingerprint, false);
                        UninstallJobResult::Scanned {
                            app_name,
                            leftovers,
                        }
                    }
                    Err(rustuninstall_core::UninstallError::UserCancelledUac) => {
                        UninstallJobResult::Cancelled
                    }
                    Err(e) => UninstallJobResult::Failed(e.to_string()),
                }
            };
            let _ = tx.send(result);
            waker.wake();
        });
    }

    /// Executes safe deletion of all checked leftovers in the current `Leftovers` view.
    pub fn start_delete_leftovers(&mut self, waker: Waker) {
        let ViewMode::Leftovers(review) = &self.view else {
            return;
        };
        let items = review.items.clone();
        let app_name = review.app_name.clone();
        let permanent = review.permanent_delete;

        self.view = ViewMode::Busy {
            app_name: app_name.clone(),
            force: true,
            started_at: Instant::now(),
            control: None,
        };

        let (tx, rx) = mpsc::channel();
        self.delete_rx = Some(rx);

        std::thread::spawn(move || {
            let backup_dir = default_backup_dir();
            let report = delete_leftovers(&items, &app_name, permanent, &backup_dir);
            let _ = tx.send(report);
            waker.wake();
        });
    }

    /// Polls background jobs. Returns `true` while an animation/progress indicator needs repainting.
    pub fn poll_background(&mut self, waker: Waker) -> bool {
        if let Some(rx) = &self.load_rx
            && let Ok(apps) = rx.try_recv()
        {
            self.load_rx = None;
            self.loading = false;
            self.loading_started_at = None;
            self.load_apps(apps);

            // Extract real Windows app icons in the background for apps not yet cached.
            let missing: Vec<InstalledApp> = self
                .all_apps
                .iter()
                .filter(|a| !self.icons.contains_key(&a.id))
                .cloned()
                .collect();
            if !missing.is_empty() {
                let (tx, rx) = mpsc::channel();
                self.icon_rx = Some(rx);
                let icon_waker = waker.clone();
                std::thread::spawn(move || {
                    let batch = extract_icons_batch(&missing);
                    let _ = tx.send(batch);
                    icon_waker.wake();
                });
            }
        }

        if let Some(rx) = &self.icon_rx
            && let Ok(batch) = rx.try_recv()
        {
            self.icon_rx = None;
            for (id, bmp) in batch {
                self.icons.insert(id, bmp);
            }
        }

        if let Some(rx) = &self.uninstall_rx
            && let Ok(result) = rx.try_recv()
        {
            self.uninstall_rx = None;
            match result {
                UninstallJobResult::Scanned {
                    app_name,
                    leftovers,
                } => {
                    if leftovers.is_empty() {
                        self.view = ViewMode::AppList;
                        self.show_info(
                            self.lang.tr().info_clean_title,
                            self.lang.format_no_leftovers(&app_name),
                        );
                        self.refresh_apps(waker.clone());
                    } else {
                        self.view = ViewMode::Leftovers(LeftoversState {
                            app_name,
                            items: leftovers,
                            permanent_delete: false,
                        });
                    }
                }
                UninstallJobResult::Cancelled => {
                    self.view = ViewMode::AppList;
                    self.refresh_apps(waker.clone());
                }
                UninstallJobResult::Failed(err) => {
                    self.view = ViewMode::AppList;
                    self.show_info(
                        self.lang.tr().info_error_title,
                        self.lang.format_uninstall_failed(&err),
                    );
                }
            }
        }

        if let Some(rx) = &self.delete_rx
            && let Ok(report) = rx.try_recv()
        {
            self.delete_rx = None;
            self.view = ViewMode::AppList;
            self.show_info(
                self.lang.tr().info_removal_done_title,
                self.lang.format_removal_done(
                    report.removed_files,
                    report.removed_registry,
                    report.failed.len(),
                    report.backup_path.is_some(),
                ),
            );
            self.refresh_apps(waker);
        }

        self.is_busy()
    }
}
