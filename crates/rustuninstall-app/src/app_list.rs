//! Minimalist sortable program list + Winc-inspired right-click context menu.
//!
//! No redundant toolbar action buttons above the list — right-click menu, double-click, and
//! keyboard shortcuts handle everything cleanly.

use cpui::{Align, Color, CursorIcon, IconName, Key, Response, Shortcut, Sizing, Ui};
use rustuninstall_core::{InstalledApp, SortColumn, SortOrder, format_bytes};

use crate::palette::{menu_theme, selection_tint};
use crate::shell;
use crate::state::AppState;

pub const ROW_HEIGHT: f32 = 32.0;
pub const CONTENT_PX: f32 = 12.0;
pub const CARD_PX: f32 = 6.0;
pub const FORCE_DIALOG: &str = "force_removal_confirm";

const COL_PUBLISHER_W: f32 = 200.0;
const COL_SIZE_W: f32 = 96.0;
const COL_DATE_W: f32 = 104.0;

#[derive(Debug, Clone)]
pub enum ListAction {
    Select(String),
    SortBy(SortColumn),
    Uninstall(InstalledApp),
    AskForceRemoval(InstalledApp),
    OpenFolder(InstalledApp),
    OpenRegistry(InstalledApp),
    CopyName(String),
    CopyRegPath(String),
    CopyInfo(InstalledApp),
}

pub fn show_app_list(ui: &mut Ui<'_>, state: &mut AppState) {
    let mut actions = Vec::new();
    let theme = ui.theme();
    let tr = state.lang.tr();
    let show_publisher = ui.window_size().0 >= 860.0;

    card(ui, |ui| {
        if state.loading && state.all_apps.is_empty() {
            ui.column()
                .fill()
                .justify_center()
                .items_center()
                .gap(10)
                .children(|ui| {
                    ui.spinner();
                    ui.text(tr.loading_title).text_sm().muted();
                });
            return;
        }

        // Clean 28px sortable header row.
        ui.row()
            .w_fill()
            .h(28)
            .px(CONTENT_PX)
            .gap(12)
            .bg(theme.background)
            .children(|ui| {
                header_cell(
                    ui,
                    tr.col_name,
                    SortColumn::Name,
                    state.sort_col,
                    state.sort_order,
                    Sizing::FILL,
                    Align::Start,
                    &mut actions,
                );
                if show_publisher {
                    header_cell(
                        ui,
                        tr.col_publisher,
                        SortColumn::Publisher,
                        state.sort_col,
                        state.sort_order,
                        Sizing::Fixed(COL_PUBLISHER_W),
                        Align::Start,
                        &mut actions,
                    );
                }
                header_cell(
                    ui,
                    tr.col_size,
                    SortColumn::Size,
                    state.sort_col,
                    state.sort_order,
                    Sizing::Fixed(COL_SIZE_W),
                    Align::End,
                    &mut actions,
                );
                header_cell(
                    ui,
                    tr.col_installed,
                    SortColumn::InstalledOn,
                    state.sort_col,
                    state.sort_order,
                    Sizing::Fixed(COL_DATE_W),
                    Align::End,
                    &mut actions,
                );
            });

        hairline(ui, theme.border.alpha(0.55));

        if state.visible_indices.is_empty() {
            ui.empty(tr.empty_search_title)
                .icon(IconName::Search)
                .description(tr.empty_search_desc);
            return;
        }

        let sel_bg = selection_tint(&theme);
        let hover_bg = theme.muted.alpha(0.55);
        let count = state.visible_indices.len();

        let list = ui
            .list(count)
            .row_height(ROW_HEIGHT)
            .fill()
            .show(|ui, row_idx| {
                let app_idx = state.visible_indices[row_idx];
                let app = &state.all_apps[app_idx];
                let is_selected = state.selected_id.as_deref() == Some(app.id.as_str());
                let row_bg = if is_selected {
                    sel_bg
                } else {
                    theme.background
                };

                let (_, resp) = ui
                    .row()
                    .w_fill()
                    .h(ROW_HEIGHT)
                    .px(CONTENT_PX)
                    .gap(12)
                    .rounded_md()
                    .bg(row_bg)
                    .hover(|s| if is_selected { s } else { s.bg(hover_bg) })
                    .children_with_response(|ui| {
                        // Name + subtle inline version.
                        ui.row().w_fill().gap(8).children(|ui| {
                            if let Some(bmp) = state.icons.get(&app.id) {
                                ui.image(bmp).w(18).h(18);
                            } else {
                                ui.row()
                                    .w(18)
                                    .h(18)
                                    .justify_center()
                                    .items_center()
                                    .children(|ui| {
                                        ui.icon(IconName::Package)
                                            .size(15)
                                            .text_color(theme.muted_foreground);
                                    });
                            }

                            ui.text(&app.display_name)
                                .text_sm()
                                .font_medium()
                                .truncate();

                            if let Some(ver) = &app.display_version {
                                ui.text(ver).text_sm().muted().truncate();
                            }
                            ui.spacer();
                        });

                        if show_publisher {
                            ui.text(app.publisher.as_deref().unwrap_or("—"))
                                .text_sm()
                                .muted()
                                .truncate()
                                .w(COL_PUBLISHER_W);
                        }

                        ui.text(format_bytes(app.estimated_size_bytes))
                            .text_sm()
                            .tabular_nums(true)
                            .text_align(Align::End)
                            .w(COL_SIZE_W);

                        ui.text(app.install_date.as_deref().unwrap_or("—"))
                            .text_sm()
                            .muted()
                            .tabular_nums(true)
                            .text_align(Align::End)
                            .w(COL_DATE_W);
                    });

                if resp.double_clicked() {
                    actions.push(ListAction::Select(app.id.clone()));
                    actions.push(ListAction::Uninstall(app.clone()));
                } else if resp.clicked() || resp.secondary_clicked() {
                    actions.push(ListAction::Select(app.id.clone()));
                }

                show_context_menu(ui, state, &resp, app, &mut actions);
            });

        if let Some(row) = state.scroll_to_row.take() {
            ui.scroll_to_row(&list, row);
        }
    });

    apply_actions(ui, state, actions);
}

/// Winc-inspired right-click context menu: compact, text-only, cleanly grouped, with destructive
/// actions at the bottom in red.
fn show_context_menu(
    ui: &mut Ui<'_>,
    state: &AppState,
    target: &Response,
    app: &InstalledApp,
    actions: &mut Vec<ListAction>,
) {
    let tr = state.lang.tr();
    let has_folder = app
        .install_location
        .as_ref()
        .is_some_and(|p| p.exists());
    let has_uninstaller = app.preferred_uninstall_string(false).is_some();

    ui.with_theme(menu_theme(ui.theme()), |ui| {
        ui.context_menu(target).children(|ui| {
            if ui
                .menu_item(tr.menu_open_folder)
                .disabled(!has_folder)
                .clicked()
            {
                actions.push(ListAction::OpenFolder(app.clone()));
            }
            if ui.menu_item(tr.menu_open_registry).clicked() {
                actions.push(ListAction::OpenRegistry(app.clone()));
            }

            ui.menu_separator();

            if ui.menu_item(tr.menu_copy_name).clicked() {
                actions.push(ListAction::CopyName(app.display_name.clone()));
            }
            if ui.menu_item(tr.menu_copy_reg).clicked() {
                actions.push(ListAction::CopyRegPath(app.registry_full_path.clone()));
            }
            if ui
                .menu_item(tr.menu_copy_info)
                .shortcut(Shortcut::command('c'))
                .clicked()
            {
                actions.push(ListAction::CopyInfo(app.clone()));
            }

            ui.menu_separator();

            if ui
                .menu_item(tr.menu_uninstall)
                .shortcut(Shortcut::new(Key::Delete))
                .danger()
                .disabled(!has_uninstaller)
                .clicked()
            {
                actions.push(ListAction::Uninstall(app.clone()));
            }
            if ui
                .menu_item(tr.menu_force)
                .shortcut(Shortcut::new(Key::Delete).shift())
                .danger()
                .clicked()
            {
                actions.push(ListAction::AskForceRemoval(app.clone()));
            }
        });
    });
}

pub fn apply_actions(ui: &mut Ui<'_>, state: &mut AppState, actions: Vec<ListAction>) {
    for action in actions {
        match action {
            ListAction::Select(id) => state.selected_id = Some(id),
            ListAction::SortBy(col) => state.set_sort(col),
            ListAction::Uninstall(app) => {
                let waker = ui.waker();
                state.start_uninstall(app, false, waker);
            }
            ListAction::AskForceRemoval(app) => {
                state.pending_force_app = Some(app);
                ui.open_dialog(FORCE_DIALOG);
            }
            ListAction::OpenFolder(app) => {
                if let Some(dir) = &app.install_location {
                    shell::open_folder(dir);
                }
            }
            ListAction::OpenRegistry(app) => {
                shell::open_registry_key(&app.registry_full_path);
            }
            ListAction::CopyName(name) => {
                ui.copy_text(name);
            }
            ListAction::CopyRegPath(path) => {
                ui.copy_text(path);
            }
            ListAction::CopyInfo(app) => {
                ui.copy_text(format_app_info(&app));
            }
        }
    }
}

pub fn format_app_info(app: &InstalledApp) -> String {
    let mut lines = vec![format!("Name: {}", app.display_name)];
    if let Some(v) = &app.display_version {
        lines.push(format!("Version: {v}"));
    }
    if let Some(p) = &app.publisher {
        lines.push(format!("Publisher: {p}"));
    }
    if let Some(d) = &app.install_date {
        lines.push(format!("Installed: {d}"));
    }
    if let Some(loc) = &app.install_location {
        lines.push(format!("Location: {}", loc.display()));
    }
    lines.push(format!("Registry: {}", app.registry_full_path));
    lines.join("\r\n")
}

pub fn show_force_removal_dialog(ui: &mut Ui<'_>, state: &mut AppState) {
    let lang = state.lang;
    let tr = lang.tr();
    let app_name = state
        .pending_force_app
        .as_ref()
        .map_or("", |a| a.display_name.as_str());
    let confirmed = ui
        .alert_dialog(FORCE_DIALOG, lang.format_force_confirm_title(app_name))
        .description(tr.force_confirm_desc)
        .confirm(tr.force_confirm_btn)
        .confirmed();
    if confirmed
        && let Some(app) = state.pending_force_app.take()
    {
        let waker = ui.waker();
        state.start_uninstall(app, true, waker);
    }
    if ui.dialog_dismissed(FORCE_DIALOG) {
        state.pending_force_app = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn header_cell(
    ui: &mut Ui<'_>,
    label: &str,
    col: SortColumn,
    active_col: SortColumn,
    order: SortOrder,
    width: Sizing,
    align: Align,
    actions: &mut Vec<ListAction>,
) {
    let active = active_col == col;
    let arrow = if active {
        match order {
            SortOrder::Asc => " ▴",
            SortOrder::Desc => " ▾",
        }
    } else {
        ""
    };
    let text = format!("{label}{arrow}");
    let theme = ui.theme();

    let (_, resp) = ui.row().w(width).h(24).children_with_response(|ui| {
        let t = ui
            .text(&text)
            .text_sm()
            .font_medium()
            .text_align(align)
            .w_fill();
        if active {
            t.text_color(theme.foreground);
        } else {
            t.muted();
        }
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if resp.clicked() {
        actions.push(ListAction::SortBy(col));
    }
}

pub fn hairline(ui: &mut Ui<'_>, color: Color) {
    ui.row().w_fill().h(1).bg(color);
}

/// Rounded surface that groups the main region of the window.
pub fn card(ui: &mut Ui<'_>, content: impl FnOnce(&mut Ui<'_>)) {
    let theme = ui.theme();
    ui.column()
        .fill()
        .px(CARD_PX)
        .py(4)
        .bg(theme.background)
        .rounded_lg()
        .border(1, theme.border)
        .overflow_hidden()
        .children(content);
}
