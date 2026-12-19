//! Every color the interface uses beyond the `cpui` theme lives here.
//!
//! Derived from RustTree's quiet Winc-inspired visual language: off-white / charcoal cards on a
//! slightly darker frame, one calm blue accent, and restrained semantic tints.

use cpui::{Color, Theme};

/// Light theme: soft off-white cards, no pure white or pure black.
pub fn light_theme() -> Theme {
    Theme {
        background: Color::hex(0xfcfcfd),
        foreground: Color::hex(0x23262d),
        surface: Color::hex(0xffffff),
        muted: Color::hex(0xe4e7ec),
        muted_foreground: Color::hex(0x626975),
        border: Color::hex(0xe1e4e9),
        border_strong: Color::hex(0xc6cbd3),
        secondary: Color::hex(0xe8ebef),
        secondary_foreground: Color::hex(0x23262d),
        ..Theme::light()
    }
    .with_accent(Color::hex(0x3768c8))
    .with_font_size(13.5)
    .with_radius(7.0)
}

/// Dark theme: blue-grey charcoal.
pub fn dark_theme() -> Theme {
    Theme {
        background: Color::hex(0x1b1e23),
        foreground: Color::hex(0xd6dae0),
        surface: Color::hex(0x22262c),
        muted: Color::hex(0x272b32),
        muted_foreground: Color::hex(0x979eaa),
        border: Color::hex(0x2b2f37),
        border_strong: Color::hex(0x424854),
        secondary: Color::hex(0x2d323a),
        secondary_foreground: Color::hex(0xd6dae0),
        ..Theme::dark()
    }
    .with_accent(Color::hex(0x7aa8ea))
    .with_font_size(13.5)
    .with_radius(7.0)
}

/// `theme` with the denser rows and slightly smaller text of menus.
pub fn menu_theme(theme: Theme) -> Theme {
    Theme {
        font_size: 13.0,
        row_height: 25.0,
        ..theme
    }
}

/// Window frame behind the card, toolbar and status bar.
pub fn frame(theme: &Theme) -> Color {
    Color::hex(if theme.is_dark() { 0x14161a } else { 0xeceef2 })
}

/// Soft row selection tint.
pub fn selection_tint(theme: &Theme) -> Color {
    if theme.is_dark() {
        theme.accent.alpha(0.18)
    } else {
        theme.accent.alpha(0.10)
    }
}

/// Calm amber tint for Medium confidence indicators and unobtrusive non-admin warning icon.
pub fn medium_confidence_color(theme: &Theme) -> Color {
    Color::hex(if theme.is_dark() { 0xd4a45a } else { 0xb07a24 })
}

/// Unobtrusive warning yellow for the bottom-right non-elevated icon.
pub fn warning_icon_color(theme: &Theme) -> Color {
    Color::hex(if theme.is_dark() { 0xe5b94c } else { 0xc98a12 })
}
