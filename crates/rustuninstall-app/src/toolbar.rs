use cpui::{Appearance, Button, Element, IconName, Rect, Sizing, Ui};

use crate::i18n::Strings;
use crate::state::{AppScope, AppState, ViewMode};

const SEARCH_MIN_W: f32 = 160.0;
const SEARCH_MAX_W: f32 = 340.0;
/// Room for left scope/refresh + right theme/window controls + drag space.
const BAR_RESERVED_W: f32 = 460.0;

pub fn show_header(ui: &mut Ui<'_>, state: &mut AppState) {
    let lang = state.lang;
    let tr = lang.tr();
    let search_w = (ui.window_size().0 - BAR_RESERVED_W).clamp(SEARCH_MIN_W, SEARCH_MAX_W);
    let in_list = matches!(state.view, ViewMode::AppList);
    let mut trigger_refresh = false;

    ui.column().w_fill().children(|ui| {
        // Unified frameless 46px title bar: empty space drags the window cleanly.
        ui.row()
            .w_fill()
            .h(46)
            .pl(8)
            .pr(6)
            .gap(8)
            .drag_window()
            .children(|ui| {
                if in_list {
                    // Left: compact scope switch (Apps / All) + quiet Refresh icon.
                    let prev_scope = state.scope;
                    ui.segmented(&mut state.scope)
                        .small()
                        .aria_label(tr.scope_aria)
                        .children(|group| {
                            group.item(AppScope::Desktop, tr.scope_apps);
                            group.item(AppScope::All, tr.scope_all);
                        });
                    if state.scope != prev_scope {
                        state.rebuild_visible();
                    }

                    if ui
                        .button(tr.refresh)
                        .ghost()
                        .small()
                        .icon(IconName::RotateCcw)
                        .icon_only()
                        .disabled(state.loading)
                        .tooltip(tr.refresh)
                        .clicked()
                    {
                        trigger_refresh = true;
                    }

                    // Center: instant search field with generous drag room on both sides.
                    ui.spacer();
                    let search = ui
                        .text_input(&mut state.search_query)
                        .placeholder(tr.search_placeholder)
                        .icon(IconName::Search)
                        .clearable()
                        .small()
                        .w(search_w)
                        .response();
                    if search.changed() {
                        state.rebuild_visible();
                    }
                    if std::mem::take(&mut state.focus_search) {
                        ui.focus(&search);
                    }
                }
                ui.spacer();

                // Right: quiet theme toggle + Windows 11 Snap-compatible window controls.
                let theme_icon = match state.appearance {
                    Appearance::System => IconName::Monitor,
                    Appearance::Light => IconName::Sun,
                    Appearance::Dark => IconName::Moon,
                };
                if ui
                    .button(tr.theme_aria)
                    .ghost()
                    .small()
                    .icon(theme_icon)
                    .icon_only()
                    .tooltip(lang.appearance_tooltip(state.appearance))
                    .clicked()
                {
                    let next = state.cycle_appearance();
                    ui.set_appearance(next);
                }

                show_window_buttons(ui, tr);
            });

        // Subtle 2px sliding progress line only while loading or uninstalling.
        if state.is_busy() {
            show_busy_progress_line(ui, state);
        }
    });

    if trigger_refresh {
        let waker = ui.waker();
        state.refresh_apps(waker, false);
    }
}

fn show_window_buttons(ui: &mut Ui<'_>, tr: &Strings) {
    let maximized = ui.window_maximized();
    let (resize_label, resize_icon) = if maximized {
        (tr.window_restore, IconName::WindowRestore)
    } else {
        (tr.window_maximize, IconName::WindowMaximize)
    };

    ui.row().pl(4).gap(2).children(|ui| {
        if window_button(ui, tr.window_minimize, IconName::Minus).clicked() {
            ui.minimize_window();
        }
        // Marked so Windows 11 offers Snap Layouts on hover.
        if window_button(ui, resize_label, resize_icon)
            .maximize_button()
            .clicked()
        {
            ui.set_window_maximized(!maximized);
        }
        if window_button(ui, tr.window_close, IconName::Close).clicked() {
            ui.request_close();
        }
    });
}

fn window_button<'u, 'a>(
    ui: &'u mut Ui<'a>,
    label: &str,
    icon: IconName,
) -> Element<'u, 'a, Button> {
    ui.button(label)
        .ghost()
        .icon(icon)
        .icon_only()
        .tooltip(label)
        .tab_stop(false)
}

fn show_busy_progress_line(ui: &mut Ui<'_>, state: &AppState) {
    let elapsed = match &state.view {
        ViewMode::Busy { started_at, .. } => started_at.elapsed().as_secs_f32(),
        _ => state
            .loading_started_at
            .map_or(0.0, |t| t.elapsed().as_secs_f32()),
    };

    ui.canvas(Sizing::FILL, 2).pointer_events_none().paint(|p| {
        let (w, h) = p.size();
        let t = *p.theme();
        p.rect(Rect::new(0.0, 0.0, w, h), t.border.alpha(0.45));
        let seg_w = (w * 0.28).clamp(64.0, 260.0);
        let cycle = (elapsed * 0.65).fract();
        let x = -seg_w + cycle * (w + seg_w);
        let x0 = x.max(0.0);
        let x1 = (x + seg_w).min(w);
        if x1 > x0 {
            p.rect(Rect::new(x0, 0.0, x1 - x0, h), t.accent);
        }
    });
}
