//! Calm, full-card Leftovers Review view showing High vs Medium confidence items, checkboxes,
//! reclaimable size, Recycle Bin / Permanent toggle, automatic `.reg` backup note, and safe
//! confirmation dialog.

use std::sync::Arc;

use cpui::{Align, IconName, Rect, Ui};
use rustuninstall_core::{Confidence, LeftoverKind, UninstallPhase, format_bytes};

use crate::app_list::{CONTENT_PX, card, hairline};
use crate::palette::medium_confidence_color;
use crate::state::{AppState, UninstallControl, ViewMode};

pub const REMOVE_DIALOG: &str = "confirm_leftover_removal";
const ROW_H: f32 = 32.0;

enum ReviewRow {
    Header(Confidence, usize),
    Item(usize),
}

pub fn show_busy_view(
    ui: &mut Ui<'_>,
    state: &AppState,
    app_name: &str,
    force: bool,
    control: Option<&Arc<UninstallControl>>,
) {
    let lang = state.lang;
    let tr = lang.tr();
    let awaiting = control.is_some_and(|c| c.phase() == UninstallPhase::AwaitingRemoval);

    card(ui, |ui| {
        ui.column()
            .fill()
            .justify_center()
            .items_center()
            .gap(10)
            .children(|ui| {
                ui.spinner();
                let title = if awaiting {
                    lang.format_awaiting_removal(app_name)
                } else {
                    lang.format_uninstalling(app_name, force)
                };
                ui.text(title).font_medium();
                if !force {
                    let desc = if awaiting {
                        tr.awaiting_removal_desc
                    } else {
                        tr.uninstalling_desc
                    };
                    ui.text(desc).text_sm().muted();
                }
                if let Some(ctrl) = control {
                    ui.row().pt(8).gap(8).children(|ui| {
                        let cancel_label = if awaiting {
                            tr.btn_back_to_list
                        } else {
                            tr.btn_cancel
                        };
                        if ui.button(cancel_label).outline().small().clicked() {
                            ctrl.request_cancel();
                        }
                        if ui.button(tr.btn_scan_now).ghost().small().clicked() {
                            ctrl.request_proceed_now();
                        }
                    });
                }
            });
    });
}

pub fn show_leftovers_view(ui: &mut Ui<'_>, state: &mut AppState) {
    let lang = state.lang;
    let tr = lang.tr();
    let theme = ui.theme();

    let mut do_skip = false;
    let mut do_confirm = false;

    if let ViewMode::Leftovers(review) = &mut state.view {
        let (checked_files, checked_reg, reclaim_bytes) = review.checked_counts();
        let checked_total = checked_files + checked_reg;
        let total_items = review.items.len();

        // Build grouped row descriptors (High section, then Medium section).
        let mut rows = Vec::with_capacity(total_items + 2);
        let high_indices: Vec<usize> = review
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| (it.confidence == Confidence::High).then_some(i))
            .collect();
        let med_indices: Vec<usize> = review
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| (it.confidence == Confidence::Medium).then_some(i))
            .collect();

        if !high_indices.is_empty() {
            rows.push(ReviewRow::Header(Confidence::High, high_indices.len()));
            for idx in high_indices {
                rows.push(ReviewRow::Item(idx));
            }
        }
        if !med_indices.is_empty() {
            rows.push(ReviewRow::Header(Confidence::Medium, med_indices.len()));
            for idx in med_indices {
                rows.push(ReviewRow::Item(idx));
            }
        }

        card(ui, |ui| {
            // Header strip inside card: title, summary, quick High-only / None buttons.
            ui.row()
                .w_fill()
                .h(42)
                .px(CONTENT_PX)
                .gap(10)
                .children(|ui| {
                    ui.text(&review.app_name).font_medium().truncate();
                    ui.text("·").text_sm().muted();
                    ui.text(lang.format_leftover_summary(
                        total_items,
                        checked_total,
                        reclaim_bytes,
                    ))
                    .text_sm()
                    .muted()
                    .tabular_nums(true)
                    .truncate();
                    ui.spacer();

                    if ui.button(tr.btn_select_high).ghost().small().clicked() {
                        review.select_high_only();
                    }
                    if ui.button(tr.btn_select_none).ghost().small().clicked() {
                        review.select_none();
                    }
                });

            hairline(ui, theme.border.alpha(0.55));

            // Virtualized grouped leftover rows.
            let hover_bg = theme.muted.alpha(0.45);
            let med_color = medium_confidence_color(&theme);

            ui.list(rows.len())
                .row_height(ROW_H)
                .fill()
                .show(|ui, row_idx| match rows[row_idx] {
                    ReviewRow::Header(conf, count) => {
                        let (dot_color, title, hint) = match conf {
                            Confidence::High => (theme.accent, tr.tier_high, tr.tier_high_hint),
                            Confidence::Medium => (med_color, tr.tier_medium, tr.tier_medium_hint),
                        };
                        ui.row()
                            .w_fill()
                            .h(ROW_H)
                            .px(CONTENT_PX)
                            .gap(8)
                            .children(|ui| {
                                ui.canvas(8, 8).pointer_events_none().paint(move |p| {
                                    p.rounded(Rect::new(0.0, 0.0, 8.0, 8.0), 4.0, dot_color);
                                });
                                ui.text(format!("{title} ({count})"))
                                    .text_sm()
                                    .font_medium();
                                ui.text(hint).text_sm().muted().truncate();
                            });
                    }
                    ReviewRow::Item(item_idx) => {
                        let item = &mut review.items[item_idx];
                        let icon = match item.kind {
                            LeftoverKind::Directory => IconName::Folder,
                            LeftoverKind::File => IconName::File,
                            LeftoverKind::Shortcut => IconName::Link,
                            LeftoverKind::RegistryKey | LeftoverKind::RegistryValue => {
                                IconName::Key
                            }
                        };
                        let target = item.display_target();
                        let reason = lang.reason_label(item.reason);
                        let size_text = if item.kind.is_registry() {
                            "—".to_string()
                        } else {
                            format_bytes(item.size_bytes)
                        };

                        ui.row()
                            .w_fill()
                            .h(ROW_H)
                            .px(CONTENT_PX)
                            .gap(10)
                            .rounded_md()
                            .hover(|s| s.bg(hover_bg))
                            .children(|ui| {
                                ui.checkbox(&mut item.checked, "");
                                ui.icon(icon)
                                    .size(14)
                                    .text_color(theme.muted_foreground);
                                let path_text = ui
                                    .text(&target)
                                    .text_sm()
                                    .truncate()
                                    .w_fill()
                                    .response();
                                ui.tooltip(&path_text, &target);

                                ui.badge(reason);

                                ui.text(size_text)
                                    .text_sm()
                                    .muted()
                                    .tabular_nums(true)
                                    .text_align(Align::End)
                                    .w(84);
                            });
                    }
                });

            hairline(ui, theme.border.alpha(0.55));

            // Footer bar inside card: Recycle Bin / Permanent option + .reg note + Skip / Remove.
            ui.row()
                .w_fill()
                .h(46)
                .px(CONTENT_PX)
                .gap(12)
                .children(|ui| {
                    ui.checkbox(&mut review.permanent_delete, tr.permanent_delete);
                    if checked_reg > 0 {
                        ui.text("·").text_sm().muted();
                        ui.text(tr.reg_backup_note).text_sm().muted().truncate();
                    }
                    ui.spacer();

                    if ui.button(tr.btn_skip).outline().small().clicked() {
                        do_skip = true;
                    }
                    if ui
                        .button(lang.format_remove_selected(checked_total))
                        .danger()
                        .small()
                        .icon(IconName::Trash)
                        .disabled(checked_total == 0)
                        .clicked()
                    {
                        do_confirm = true;
                    }
                });
        });
    }

    if do_skip {
        state.view = ViewMode::AppList;
        let waker = ui.waker();
        state.refresh_apps(waker);
    } else if do_confirm {
        ui.open_dialog(REMOVE_DIALOG);
    }
}

pub fn show_remove_confirm_dialog(ui: &mut Ui<'_>, state: &mut AppState) {
    let lang = state.lang;
    let tr = lang.tr();
    let Some((files, reg, bytes, permanent)) = (match &state.view {
        ViewMode::Leftovers(review) => {
            let (f, r, b) = review.checked_counts();
            Some((f, r, b, review.permanent_delete))
        }
        _ => None,
    }) else {
        return;
    };

    let count = files + reg;
    let confirmed = ui
        .alert_dialog(
            REMOVE_DIALOG,
            lang.format_confirm_remove_title(count, permanent),
        )
        .description(lang.format_confirm_remove_desc(files, reg, bytes, permanent))
        .confirm(tr.confirm_remove_btn)
        .confirmed();
    if confirmed {
        let waker = ui.waker();
        state.start_delete_leftovers(waker);
    }
}
