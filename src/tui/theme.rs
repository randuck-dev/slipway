//! Colours (a Rosé Pine palette) and glyphs shared by the views.
use ratatui::style::{Color, Modifier, Style};

pub const GOLD: Color = Color::Rgb(246, 193, 119);
pub const IRIS: Color = Color::Rgb(196, 167, 231);
pub const FOAM: Color = Color::Rgb(156, 207, 216);
pub const LOVE: Color = Color::Rgb(235, 111, 146);
pub const PINE: Color = Color::Rgb(49, 116, 143);
pub const ROSE: Color = Color::Rgb(235, 188, 186);
pub const MUTED: Color = Color::Rgb(144, 140, 170);
pub const TEXT: Color = Color::Rgb(224, 222, 244);
pub const SELECT_BG: Color = Color::Rgb(57, 53, 82);
pub const ADD_BG: Color = Color::Rgb(26, 51, 51);
pub const DEL_BG: Color = Color::Rgb(58, 30, 42);

pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// Nerd-font pull request glyph; its colour says what kind of PR it is.
pub const PR_ICON: &str = "\u{ea64}";

pub fn fg(c: Color) -> Style {
    Style::default().fg(c)
}

pub fn muted() -> Style {
    fg(MUTED)
}

pub fn bold(c: Color) -> Style {
    fg(c).add_modifier(Modifier::BOLD)
}

/// Colour of a PR by kind (spec T-4).
pub fn pr_color(kind: &str) -> Color {
    match kind {
        "merged" => IRIS,
        "closed" => LOVE,
        "draft" => MUTED,
        "approved" => FOAM,
        "changes_requested" => GOLD,
        _ => PINE,
    }
}

/// CI glyph and colour (spec T-4).
pub fn ci_mark(ci: &str) -> (&'static str, Color) {
    match ci {
        "passing" => ("✓", FOAM),
        "failing" => ("✗", LOVE),
        "pending" => ("…", GOLD),
        _ => ("•", MUTED),
    }
}
