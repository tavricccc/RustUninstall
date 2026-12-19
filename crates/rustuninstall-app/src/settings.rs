use std::fs;
use std::path::PathBuf;

use cpui::{Appearance, Ui};
use rustuninstall_core::{SortColumn, SortOrder};

use crate::i18n::Lang;
use crate::state::{AppScope, AppState};

pub const DEFAULT_WINDOW: (f32, f32) = (1040.0, 680.0);

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub lang: Lang,
    pub appearance: Appearance,
    pub sort_col: SortColumn,
    pub sort_order: SortOrder,
    pub scope: AppScope,
    pub window: (f32, f32),
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: Lang::default(),
            appearance: Appearance::System,
            sort_col: SortColumn::Name,
            sort_order: SortOrder::Asc,
            scope: AppScope::Desktop,
            window: DEFAULT_WINDOW,
            maximized: false,
        }
    }
}

const LANGS: [(&str, Lang); 2] = [("zh-TW", Lang::ZhTw), ("en", Lang::En)];
const APPEARANCES: [(&str, Appearance); 3] = [
    ("system", Appearance::System),
    ("light", Appearance::Light),
    ("dark", Appearance::Dark),
];
const COLUMNS: [(&str, SortColumn); 4] = [
    ("name", SortColumn::Name),
    ("publisher", SortColumn::Publisher),
    ("size", SortColumn::Size),
    ("installed", SortColumn::InstalledOn),
];
const ORDERS: [(&str, SortOrder); 2] = [("asc", SortOrder::Asc), ("desc", SortOrder::Desc)];
const SCOPES: [(&str, AppScope); 2] = [("desktop", AppScope::Desktop), ("all", AppScope::All)];

fn read<T: Copy>(names: &[(&str, T)], text: &str, slot: &mut T) {
    if let Some(&(_, value)) = names.iter().find(|(name, _)| *name == text) {
        *slot = value;
    }
}

fn name<T: PartialEq>(names: &[(&'static str, T)], value: &T) -> &'static str {
    names
        .iter()
        .find(|(_, other)| other == value)
        .map_or("", |(name, _)| name)
}

fn read_length(text: &str, slot: &mut f32) {
    if let Ok(value) = text.parse::<f32>()
        && (400.0..=20_000.0).contains(&value)
    {
        *slot = value;
    }
}

impl Settings {
    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "language" => read(&LANGS, value, &mut s.lang),
                "theme" => read(&APPEARANCES, value, &mut s.appearance),
                "sort_column" => read(&COLUMNS, value, &mut s.sort_col),
                "sort_order" => read(&ORDERS, value, &mut s.sort_order),
                "scope" => read(&SCOPES, value, &mut s.scope),
                "window_width" => read_length(value, &mut s.window.0),
                "window_height" => read_length(value, &mut s.window.1),
                "maximized" => s.maximized = value == "true",
                _ => {}
            }
        }
        s
    }

    fn to_text(&self) -> String {
        format!(
            "language={}\ntheme={}\nsort_column={}\nsort_order={}\nscope={}\n\
             window_width={}\nwindow_height={}\nmaximized={}\n",
            name(&LANGS, &self.lang),
            name(&APPEARANCES, &self.appearance),
            name(&COLUMNS, &self.sort_col),
            name(&ORDERS, &self.sort_order),
            name(&SCOPES, &self.scope),
            self.window.0.round(),
            self.window.1.round(),
            self.maximized,
        )
    }
}

pub struct SettingsFile {
    path: PathBuf,
    saved: Settings,
}

impl SettingsFile {
    pub fn open() -> Option<Self> {
        let folder = std::env::var_os(if cfg!(windows) { "APPDATA" } else { "HOME" })?;
        let path = PathBuf::from(folder)
            .join("RustUninstall")
            .join("settings.ini");
        let saved = fs::read_to_string(&path)
            .map_or_else(|_| Settings::default(), |text| Settings::parse(&text));
        Some(Self { path, saved })
    }

    pub fn saved(&self) -> &Settings {
        &self.saved
    }

    pub fn sync(&mut self, ui: &Ui<'_>, state: &AppState) {
        if ui.input().down {
            return;
        }
        let maximized = ui.window_maximized();
        let current = Settings {
            lang: state.lang,
            appearance: state.appearance,
            sort_col: state.sort_col,
            sort_order: state.sort_order,
            scope: state.scope,
            window: if maximized {
                self.saved.window
            } else {
                let (w, h) = ui.window_size();
                (w.round(), h.round())
            },
            maximized,
        };
        if current == self.saved {
            return;
        }
        if let Some(folder) = self.path.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let _ = fs::write(&self.path, current.to_text());
        self.saved = current;
    }
}
