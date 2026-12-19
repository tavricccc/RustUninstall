#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_list;
mod i18n;
mod icons;
mod leftovers_view;
mod palette;
mod settings;
mod shell;
mod state;
mod toolbar;

use cpui::{App, Bitmap, IconName, Key, Options, Shortcut, Ui};

use crate::i18n::Lang;
use app_list::{FORCE_DIALOG, ListAction, apply_actions, show_app_list, show_force_removal_dialog};
use leftovers_view::{
    REMOVE_DIALOG, show_busy_view, show_leftovers_view, show_remove_confirm_dialog,
};
use settings::{Settings, SettingsFile};
use state::{AppState, ViewMode};

const PAGE_ROWS: usize = 12;
const INFO_DIALOG: &str = "info_dialog";

struct RustUninstallApp {
    state: AppState,
    settings: Option<SettingsFile>,
    startup_load: bool,
}

impl RustUninstallApp {
    fn new(startup_load: bool) -> Self {
        Self {
            state: AppState::new(),
            settings: None,
            startup_load,
        }
    }
}

impl App for RustUninstallApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.startup_load {
            self.startup_load = false;
            let waker = ui.waker();
            self.state.refresh_apps(waker);
        }

        handle_keys(ui, &mut self.state);

        let waker = ui.waker();
        if self.state.poll_background(waker) {
            ui.request_repaint();
        }

        let frame = palette::frame(&ui.theme());
        ui.column().fill().bg(frame).children(|ui| {
            // 1. Minimal 46px frameless title bar.
            toolbar::show_header(ui, &mut self.state);

            // 2. Single calm card: app list, busy spinner, or leftovers review.
            ui.column().fill().px(8).children(|ui| match &self.state.view {
                ViewMode::AppList => show_app_list(ui, &mut self.state),
                ViewMode::Busy {
                    app_name,
                    force,
                    control,
                    ..
                } => {
                    let name = app_name.clone();
                    let is_force = *force;
                    let ctrl = control.clone();
                    show_busy_view(ui, &self.state, &name, is_force, ctrl.as_ref());
                }
                ViewMode::Leftovers(_) => show_leftovers_view(ui, &mut self.state),
            });

            // 3. Minimal 28px bottom status bar.
            show_status_bar(ui, &mut self.state);
        });

        show_force_removal_dialog(ui, &mut self.state);
        show_remove_confirm_dialog(ui, &mut self.state);
        show_info_dialog(ui, &mut self.state);

        if let Some(settings) = &mut self.settings {
            settings.sync(ui, &self.state);
        }
    }
}

fn handle_keys(ui: &mut Ui<'_>, state: &mut AppState) {
    if ui.is_dialog_open(FORCE_DIALOG)
        || ui.is_dialog_open(REMOVE_DIALOG)
        || ui.is_dialog_open(INFO_DIALOG)
    {
        return;
    }

    if matches!(state.view, ViewMode::Leftovers(_)) {
        if ui.key_pressed(Key::Escape) {
            state.view = ViewMode::AppList;
            let waker = ui.waker();
            state.refresh_apps(waker);
        }
        return;
    }

    if let ViewMode::Busy {
        control: Some(ctrl),
        ..
    } = &state.view
    {
        if ui.key_pressed(Key::Escape) {
            ctrl.request_cancel();
        }
        return;
    }

    if !matches!(state.view, ViewMode::AppList) {
        return;
    }

    if ui.shortcut_pressed(Shortcut::command('f')) {
        state.focus_search = true;
    }
    if ui.shortcut_pressed(Shortcut::new(Key::F5)) && !state.loading {
        let waker = ui.waker();
        state.refresh_apps(waker);
    }
    if ui.key_pressed(Key::Escape) && !state.search_query.is_empty() {
        state.search_query.clear();
        state.rebuild_visible();
    }

    let mut actions = Vec::new();
    if let Some(app) = state.selected_app().cloned() {
        if ui.shortcut_pressed(Shortcut::new(Key::Delete).shift()) {
            actions.push(ListAction::AskForceRemoval(app));
        } else if ui.shortcut_pressed(Shortcut::new(Key::Delete)) {
            actions.push(ListAction::Uninstall(app));
        } else if ui.shortcut_pressed(Shortcut::command('c')) {
            actions.push(ListAction::CopyInfo(app));
        }
    }

    // List keyboard navigation.
    if !state.visible_indices.is_empty() {
        const MOVES: [Key; 6] = [
            Key::Up,
            Key::Down,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
        ];
        if let Some(key) = MOVES.into_iter().find(|&k| ui.key_pressed(k)) {
            let last = state.visible_indices.len() - 1;
            let current = state.selected_visible_row();
            let next = match (key, current) {
                (Key::Home, _) => 0,
                (Key::End, _) => last,
                (_, None) => 0,
                (Key::Up, Some(i)) => i.saturating_sub(1),
                (Key::Down, Some(i)) => (i + 1).min(last),
                (Key::PageUp, Some(i)) => i.saturating_sub(PAGE_ROWS),
                (Key::PageDown, Some(i)) => (i + PAGE_ROWS).min(last),
                _ => 0,
            };
            state.select_visible_row(next);
        }
    }

    apply_actions(ui, state, actions);
}

fn show_info_dialog(ui: &mut Ui<'_>, state: &mut AppState) {
    if std::mem::take(&mut state.open_info_dialog) {
        ui.open_dialog(INFO_DIALOG);
    }
    let Some(info) = state.pending_info.clone() else {
        return;
    };
    let tr = state.lang.tr();
    let mut close = false;
    ui.dialog(INFO_DIALOG).title(&info.title).children(|ui| {
        ui.text(&info.message).text_sm().muted();
        ui.row().w_fill().pt(12).children(|ui| {
            ui.spacer();
            if ui.button(tr.btn_ok).primary().small().clicked() {
                close = true;
            }
        });
    });
    if close || ui.dialog_dismissed(INFO_DIALOG) {
        ui.close_dialog(INFO_DIALOG);
        state.pending_info = None;
    }
}

fn show_status_bar(ui: &mut Ui<'_>, state: &mut AppState) {
    let theme = ui.theme();
    let lang = state.lang;
    let tr = lang.tr();

    ui.row().w_fill().h(28).px(16).gap(10).children(|ui| {
        // Left: selected app location > clean app count & total size (never hijacked by notices).
        if let Some(app) = state.selected_app() {
            let path = app
                .install_location
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| app.registry_full_path.clone());
            ui.text(path).text_sm().muted().truncate().w_fill();
        } else if !state.all_apps.is_empty() {
            let summary = if !state.search_query.trim().is_empty() {
                lang.format_search_summary(state.visible_indices.len(), state.all_apps.len())
            } else {
                lang.format_app_summary(state.visible_indices.len(), state.visible_total_bytes())
            };
            ui.text(summary)
                .text_sm()
                .muted()
                .tabular_nums(true)
                .truncate()
                .w_fill();
        } else {
            ui.text(tr.status_ready).text_sm().muted().w_fill();
        }

        // Right: unobtrusive yellow warning icon ONLY when not elevated (nothing when elevated).
        if cfg!(windows) && !state.elevated {
            let warn_color = palette::warning_icon_color(&theme);
            let warn_theme = cpui::Theme {
                foreground: warn_color,
                ..theme
            };
            ui.with_theme(warn_theme, |ui| {
                let warn_btn = ui
                    .button(tr.admin_hint)
                    .ghost()
                    .small()
                    .icon(IconName::Warning)
                    .icon_only()
                    .tooltip(tr.admin_tooltip)
                    .response();
                if warn_btn.clicked() && rustuninstall_core::try_relaunch_elevated() {
                    std::process::exit(0);
                }
            });
        }

        show_language_menu(ui, state);
    });
}

fn show_language_menu(ui: &mut Ui<'_>, state: &mut AppState) {
    let label = state.lang.tr().language;
    let button = ui
        .button(label)
        .ghost()
        .small()
        .icon(IconName::Globe)
        .icon_only()
        .tooltip(label)
        .response();
    ui.with_theme(palette::menu_theme(ui.theme()), |ui| {
        ui.dropdown_menu(&button).children(|ui| {
            for lang in Lang::ALL {
                let item = ui.menu_item(lang.name()).checked(lang == state.lang);
                if item.clicked() {
                    state.lang = lang;
                    ui.set_locale(lang.cpui_locale());
                }
            }
        });
    });
}

fn main() -> Result<(), cpui::Error> {
    let no_elevate = std::env::args().any(|a| a == "--no-elevate");
    if cfg!(windows)
        && !no_elevate
        && !rustuninstall_core::is_elevated()
        && rustuninstall_core::try_relaunch_elevated()
    {
        return Ok(());
    }
    // User declined UAC or `--no-elevate` was passed: continue in standard mode with the
    // unobtrusive warning icon in the bottom-right corner.

    let settings_file = SettingsFile::open();
    let settings = settings_file
        .as_ref()
        .map_or_else(Settings::default, |file| file.saved().clone());

    let mut app = RustUninstallApp::new(true);
    app.state.apply_settings(&settings);
    app.settings = settings_file;

    let icon = Bitmap::from_rgba(64, 64, include_bytes!("../assets/icon-64.rgba").to_vec());
    let mut options = Options::new("RustUninstall")
        .size(settings.window.0, settings.window.1)
        .min_size(820, 540)
        .maximized(settings.maximized)
        .centered()
        .decorations(false)
        .appearance(settings.appearance)
        .locale(settings.lang.cpui_locale())
        .themes(palette::light_theme(), palette::dark_theme());
    if let Some(icon) = icon {
        options = options.icon(icon);
    }

    cpui::run(options, app)
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use cpui::{Context, FrameOutput, Offscreen};
    use rustuninstall_core::{
        Confidence, InstalledApp, LeftoverItem, LeftoverKind, LeftoverReason, RegistryHive,
    };

    fn sample_apps() -> Vec<InstalledApp> {
        vec![
            InstalledApp {
                id: "1".into(),
                registry_hive: RegistryHive::Hklm64,
                registry_subkey: "7-Zip".into(),
                registry_full_path: RegistryHive::Hklm64.full_key_path("7-Zip"),
                display_name: "7-Zip 24.08 (x64)".into(),
                publisher: Some("Igor Pavlov".into()),
                display_version: Some("24.08".into()),
                install_date: Some("2025-02-01".into()),
                install_date_raw: 20250201,
                estimated_size_bytes: 5_242_880,
                install_location: None,
                inferred_install_location: false,
                uninstall_string: Some(r"C:\Program Files\7-Zip\Uninstall.exe".into()),
                quiet_uninstall_string: None,
                display_icon: None,
                msi_product_code: None,
                url_info_about: None,
                is_system_component: false,
                is_windows_update: false,
                is_windows_installer: false,
            },
            InstalledApp {
                id: "2".into(),
                registry_hive: RegistryHive::Hkcu64,
                registry_subkey: "AcmePad".into(),
                registry_full_path: RegistryHive::Hkcu64.full_key_path("AcmePad"),
                display_name: "AcmePad".into(),
                publisher: Some("Acme Studio".into()),
                display_version: Some("1.2.0".into()),
                install_date: Some("2025-03-10".into()),
                install_date_raw: 20250310,
                estimated_size_bytes: 48_000_000,
                install_location: None,
                inferred_install_location: false,
                uninstall_string: Some(r"C:\AcmePad\uninst.exe".into()),
                quiet_uninstall_string: None,
                display_icon: None,
                msi_product_code: None,
                url_info_about: None,
                is_system_component: false,
                is_windows_update: false,
                is_windows_installer: false,
            },
        ]
    }

    fn press(app: &mut RustUninstallApp, width: f32, from_right: f32) -> (Context, Offscreen) {
        let mut canvas = Offscreen::new(width, 600.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(palette::light_theme());
        ctx.frame(&mut canvas, app);
        ctx.input.pointer = Some((width - from_right, 23.0));
        ctx.frame(&mut canvas, app);
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut canvas, app);
        ctx.input.pressed = false;
        (ctx, canvas)
    }

    fn click(app: &mut RustUninstallApp, width: f32, from_right: f32) -> FrameOutput {
        let (mut ctx, mut canvas) = press(app, width, from_right);
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(&mut canvas, app)
    }

    fn drags_window(app: &mut RustUninstallApp, width: f32, from_right: f32) -> bool {
        let (mut ctx, mut canvas) = press(app, width, from_right);
        ctx.input.pointer = Some((width - from_right, 43.0));
        ctx.frame(&mut canvas, app).drag_window
    }

    #[test]
    fn window_buttons_and_drag_space_work_at_every_width() {
        let app = &mut RustUninstallApp::new(false);
        app.state.load_apps(sample_apps());
        for width in [820.0, 1040.0, 1920.0] {
            assert!(click(app, width, 22.0).request_close, "close at {width}");
            assert_eq!(
                click(app, width, 56.0).window_maximized,
                Some(true),
                "maximize at {width}"
            );
            assert!(
                click(app, width, 90.0).minimize_window,
                "minimize at {width}"
            );
            let (ctx, _) = press(app, width, 56.0);
            assert!(ctx.maximize_button().is_some(), "snap layouts at {width}");

            let step = 16;
            let room = step
                * (8..width as usize)
                    .step_by(step)
                    .filter(|&x| drags_window(app, width, x as f32))
                    .count();
            assert!(room >= 80, "only {room}px drag room at {width}");
        }
    }

    #[test]
    fn search_keyboard_and_leftovers_view_render_cleanly() {
        let mut app = RustUninstallApp::new(false);
        app.state.load_apps(sample_apps());
        let mut canvas = Offscreen::new(1040.0, 680.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(palette::light_theme());
        ctx.frame(&mut canvas, &mut app);

        // Down arrow selects first row, then second row.
        ctx.input.push_shortcut(Shortcut::new(Key::Down));
        ctx.frame(&mut canvas, &mut app);
        assert_eq!(app.state.selected_id.as_deref(), Some("1"));
        ctx.input.push_shortcut(Shortcut::new(Key::Down));
        ctx.frame(&mut canvas, &mut app);
        assert_eq!(app.state.selected_id.as_deref(), Some("2"));

        // Ctrl+F + typing filters list and keeps selection in sync.
        ctx.input.push_shortcut(Shortcut::command('f'));
        ctx.frame(&mut canvas, &mut app);
        ctx.input.text.push_str("7-zip");
        ctx.frame(&mut canvas, &mut app);
        assert_eq!(app.state.visible_indices.len(), 1);
        assert_eq!(app.state.selected_id, None);

        // Leftovers view renders both High and Medium tiers cleanly.
        app.state.view = ViewMode::Leftovers(state::LeftoversState {
            app_name: "AcmePad".into(),
            items: vec![
                LeftoverItem {
                    kind: LeftoverKind::Directory,
                    confidence: Confidence::High,
                    path: r"C:\Program Files\AcmePad".into(),
                    value_name: None,
                    size_bytes: 1_048_576,
                    reason: LeftoverReason::RemainingInstallDir,
                    checked: true,
                },
                LeftoverItem {
                    kind: LeftoverKind::RegistryKey,
                    confidence: Confidence::Medium,
                    path: r"HKEY_CURRENT_USER\Software\AcmePad".into(),
                    value_name: None,
                    size_bytes: 0,
                    reason: LeftoverReason::SoftwareRegistryMatch,
                    checked: false,
                },
            ],
            permanent_delete: false,
        });
        ctx.frame(&mut canvas, &mut app);
        ctx.frame(&mut canvas, &mut app);
    }

    fn make_badge_icon(r: u8, g: u8, b: u8) -> Bitmap {
        let mut rgba = vec![0u8; 32 * 32 * 4];
        for y in 0..32usize {
            for x in 0..32usize {
                let dx = (x as f32 - 15.5).abs();
                let dy = (y as f32 - 15.5).abs();
                let inside = (dx <= 13.0 && dy <= 13.0)
                    && !((dx > 9.0 && dy > 9.0)
                        && ((dx - 9.0).hypot(dy - 9.0) > 4.0));
                if inside {
                    let i = (y * 32 + x) * 4;
                    let inner = dx <= 5.5 && dy <= 5.5;
                    if inner {
                        rgba[i] = 255;
                        rgba[i + 1] = 255;
                        rgba[i + 2] = 255;
                        rgba[i + 3] = 230;
                    } else {
                        rgba[i] = r;
                        rgba[i + 1] = g;
                        rgba[i + 2] = b;
                        rgba[i + 3] = 255;
                    }
                }
            }
        }
        Bitmap::from_rgba(32, 32, rgba).unwrap()
    }

    fn readme_apps() -> (Vec<InstalledApp>, Vec<(String, Bitmap)>) {
        let specs: &[(&str, &str, &str, &str, u32, u64, &str, (u8, u8, u8))] = &[
            ("1", "7-Zip", "Igor Pavlov", "24.09 (x64)", 20260112, 5_640_000, r"C:\Program Files\7-Zip", (48, 56, 70)),
            ("2", "Blender", "Blender Foundation", "4.3.2", 20260204, 1_180_000_000, r"C:\Program Files\Blender Foundation\Blender 4.3", (232, 125, 48)),
            ("3", "Discord", "Discord Inc.", "1.0.9182", 20251120, 412_000_000, r"C:\Users\User\AppData\Local\Discord", (88, 101, 242)),
            ("4", "Git", "The Git Development Community", "2.48.1", 20260128, 348_000_000, r"C:\Program Files\Git", (240, 80, 50)),
            ("5", "Mozilla Firefox", "Mozilla", "135.0.1", 20260218, 286_000_000, r"C:\Program Files\Mozilla Firefox", (255, 113, 57)),
            ("6", "Node.js", "Node.js Foundation", "22.13.1", 20260119, 98_500_000, r"C:\Program Files\nodejs", (95, 160, 78)),
            ("7", "OBS Studio", "OBS Project", "31.0.1", 20251208, 392_000_000, r"C:\Program Files\obs-studio", (42, 46, 56)),
            ("8", "Python 3.13", "Python Software Foundation", "3.13.2", 20260201, 142_000_000, r"C:\Users\User\AppData\Local\Programs\Python\Python313", (55, 118, 171)),
            ("9", "RustTree", "tavricccc", "0.1.1", 20260219, 6_200_000, r"C:\Program Files\RustTree", (55, 104, 200)),
            ("10", "Steam", "Valve Corporation", "2.10.91.91", 20250914, 1_450_000_000, r"C:\Program Files (x86)\Steam", (27, 40, 56)),
            ("11", "Visual Studio Code", "Microsoft Corporation", "1.97.2", 20260215, 428_000_000, r"C:\Users\User\AppData\Local\Programs\Microsoft VS Code", (0, 122, 204)),
            ("12", "VLC media player", "VideoLAN", "3.0.21", 20251003, 128_000_000, r"C:\Program Files\VideoLAN\VLC", (255, 136, 0)),
        ];
        let mut apps = Vec::new();
        let mut icons = Vec::new();
        for &(id, name, publisher, ver, raw_date, size, loc, (r, g, b)) in specs {
            let y = raw_date / 10000;
            let m = (raw_date / 100) % 100;
            let d = raw_date % 100;
            apps.push(InstalledApp {
                id: id.into(),
                registry_hive: RegistryHive::Hklm64,
                registry_subkey: name.into(),
                registry_full_path: RegistryHive::Hklm64.full_key_path(name),
                display_name: name.into(),
                publisher: Some(publisher.into()),
                display_version: Some(ver.into()),
                install_date: Some(format!("{y:04}-{m:02}-{d:02}")),
                install_date_raw: raw_date,
                estimated_size_bytes: size,
                install_location: Some(loc.into()),
                inferred_install_location: false,
                uninstall_string: Some(format!(r#""{loc}\uninstall.exe""#)),
                quiet_uninstall_string: None,
                display_icon: None,
                msi_product_code: None,
                url_info_about: None,
                is_system_component: false,
                is_windows_update: false,
                is_windows_installer: false,
            });
            icons.push((id.into(), make_badge_icon(r, g, b)));
        }
        (apps, icons)
    }

    fn write_bmp(path: &str, shot: &cpui::Snapshot) {
        use std::io::Write;
        let bytes = (shot.pixels.len() * 4) as u32;
        let mut file = std::io::BufWriter::new(std::fs::File::create(path).expect("create image"));
        let mut header = b"BM".to_vec();
        for v in [54 + bytes, 0, 54, 40, shot.width] {
            header.extend(v.to_le_bytes());
        }
        header.extend((-(shot.height as i32)).to_le_bytes());
        header.extend([1, 0, 32, 0]);
        for v in [0, bytes, 0, 0, 0, 0] {
            header.extend(v.to_le_bytes());
        }
        file.write_all(&header).expect("write header");
        for pixel in &shot.pixels {
            file.write_all(&pixel.to_le_bytes()).expect("write pixels");
        }
    }

    #[test]
    #[ignore]
    fn render_readme_screenshots() {
        let out_dir = std::env::var("RUSTUNINSTALL_SHOT_DIR").unwrap_or_else(|_| "docs".into());
        std::fs::create_dir_all(&out_dir).expect("create docs dir");

        let (apps, icons) = readme_apps();
        let w = 960.0;
        let h = 580.0;

        for (lang, suffix) in [(Lang::En, ""), (Lang::ZhTw, ".zh-TW")] {
            for (dark, dark_suffix) in [(false, ""), (true, "-dark")] {
                let mut app = RustUninstallApp::new(false);
                app.state.elevated = true;
                app.state.lang = lang;
                app.state.appearance = if dark {
                    cpui::Appearance::Dark
                } else {
                    cpui::Appearance::Light
                };
                app.state.load_apps(apps.clone());
                for (id, bmp) in &icons {
                    app.state.icons.insert(id.clone(), bmp.clone());
                }
                app.state.selected_id = Some("11".into()); // Visual Studio Code

                let theme = if dark {
                    palette::dark_theme()
                } else {
                    palette::light_theme()
                };
                let mut canvas = Offscreen::new(w, h, 1.5).expect("offscreen");
                let mut ctx = Context::new(theme);
                ctx.set_locale(lang.cpui_locale());
                for _ in 0..4 {
                    ctx.frame(&mut canvas, &mut app);
                }
                write_bmp(
                    &format!("{out_dir}/screenshot{dark_suffix}{suffix}.bmp"),
                    canvas.snapshot(),
                );
            }

            // Leftovers review screenshot (light theme).
            let mut app = RustUninstallApp::new(false);
            app.state.elevated = true;
            app.state.lang = lang;
            app.state.appearance = cpui::Appearance::Light;
            app.state.load_apps(apps.clone());
            app.state.view = ViewMode::Leftovers(state::LeftoversState {
                app_name: "OBS Studio".into(),
                items: vec![
                    LeftoverItem {
                        kind: LeftoverKind::Directory,
                        confidence: Confidence::High,
                        path: r"C:\Program Files\obs-studio".into(),
                        value_name: None,
                        size_bytes: 18_400_000,
                        reason: LeftoverReason::RemainingInstallDir,
                        checked: true,
                    },
                    LeftoverItem {
                        kind: LeftoverKind::Shortcut,
                        confidence: Confidence::High,
                        path: r"C:\Users\User\Desktop\OBS Studio.lnk".into(),
                        value_name: None,
                        size_bytes: 2_048,
                        reason: LeftoverReason::DeadShortcut,
                        checked: true,
                    },
                    LeftoverItem {
                        kind: LeftoverKind::RegistryKey,
                        confidence: Confidence::High,
                        path: r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\OBS Studio".into(),
                        value_name: None,
                        size_bytes: 0,
                        reason: LeftoverReason::RemainingUninstallKey,
                        checked: true,
                    },
                    LeftoverItem {
                        kind: LeftoverKind::Directory,
                        confidence: Confidence::Medium,
                        path: r"C:\Users\User\AppData\Roaming\obs-studio".into(),
                        value_name: None,
                        size_bytes: 4_850_000,
                        reason: LeftoverReason::AppDataMatch,
                        checked: false,
                    },
                    LeftoverItem {
                        kind: LeftoverKind::RegistryKey,
                        confidence: Confidence::Medium,
                        path: r"HKEY_CURRENT_USER\Software\OBS Studio".into(),
                        value_name: None,
                        size_bytes: 0,
                        reason: LeftoverReason::SoftwareRegistryMatch,
                        checked: false,
                    },
                ],
                permanent_delete: false,
            });
            let mut canvas = Offscreen::new(w, h, 1.5).expect("offscreen");
            let mut ctx = Context::new(palette::light_theme());
            ctx.set_locale(lang.cpui_locale());
            for _ in 0..4 {
                ctx.frame(&mut canvas, &mut app);
            }
            write_bmp(
                &format!("{out_dir}/leftovers{suffix}.bmp"),
                canvas.snapshot(),
            );
        }
    }
}
