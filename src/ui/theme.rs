//! Dual theme tokens (Vercel Black + Obsidian Dark) and widget style helpers for `iced 0.14`.

use iced::border::Radius;
use iced::theme::Palette;
use iced::widget::{button, container, scrollable, text_editor, text_input};
use iced::{Background, Border, Color, Theme};

pub const RADIUS_SM: f32 = 4.0;
pub const RADIUS_MD: f32 = 6.0;
pub const RADIUS_CARD: f32 = 10.0;
pub const RADIUS_MODAL: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreset {
    #[default]
    VercelBlack,
    ObsidianDark,
    Catppuccin,
    TokyoNight,
    RosePine,
    Nord,
    CyberGlow,
    Paper,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 8] = [
        ThemePreset::VercelBlack,
        ThemePreset::ObsidianDark,
        ThemePreset::Catppuccin,
        ThemePreset::TokyoNight,
        ThemePreset::RosePine,
        ThemePreset::Nord,
        ThemePreset::CyberGlow,
        ThemePreset::Paper,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ThemePreset::VercelBlack => "vercel_black",
            ThemePreset::ObsidianDark => "obsidian_dark",
            ThemePreset::Catppuccin => "catppuccin",
            ThemePreset::TokyoNight => "tokyo_night",
            ThemePreset::RosePine => "rose_pine",
            ThemePreset::Nord => "nord",
            ThemePreset::CyberGlow => "cyber_glow",
            ThemePreset::Paper => "paper",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            ThemePreset::VercelBlack => "Vercel Black",
            ThemePreset::ObsidianDark => "Obsidian Dark",
            ThemePreset::Catppuccin => "Catppuccin",
            ThemePreset::TokyoNight => "Tokyo Night",
            ThemePreset::RosePine => "Rosé Pine",
            ThemePreset::Nord => "Nord",
            ThemePreset::CyberGlow => "Cyber Glow",
            ThemePreset::Paper => "Paper (light)",
        }
    }

    pub fn from_str(s: &str) -> ThemePreset {
        let wanted = s.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|preset| preset.as_str() == wanted)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaletteTokens {
    pub canvas: Color,
    pub surface: Color,
    pub card: Color,
    pub tag_bg: Color,
    pub tag_pill_bg: Color,
    pub tag_pill_text: Color,
    pub subtle_border: Color,
    pub hover: Color,
    pub active: Color,
    pub pane_edge: Color,
    pub border: Color,
    pub border_card: Color,
    pub border_input: Color,
    pub text_primary: Color,
    pub text_muted: Color,
    pub text_quiet: Color,
    pub accent_white: Color,
    pub accent: Color,
    /// Done and tips.
    pub success: Color,
    /// High priority and warnings.
    pub warning: Color,
    pub code_text: Color,
    pub danger: Color,
    pub danger_hover_bg: Color,
    pub selection_bg: Color,
    /// Background of the note area; transparent over a background picture.
    pub page: Color,
    /// Background of the bars around it; see-through over a background picture.
    pub side: Color,
    /// Distinct colors for folders in the graph and sidebar.
    pub series: [Color; 8],
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
}

pub const VERCEL_BLACK: PaletteTokens = PaletteTokens {
    canvas: rgb(0x00, 0x00, 0x00),          // #000000
    surface: rgb(0x0A, 0x0A, 0x0A),         // #0A0A0A
    card: rgb(0x11, 0x11, 0x11),            // #111111
    tag_bg: rgb(0x14, 0x14, 0x14),          // #141414
    tag_pill_bg: rgb(0x17, 0x17, 0x17),     // #171717
    tag_pill_text: rgb(0xA0, 0xA0, 0xA0),   // #A0A0A0
    subtle_border: rgb(0x16, 0x16, 0x16),   // #161616
    hover: rgb(0x1A, 0x1A, 0x1A),           // #1A1A1A
    active: rgb(0x1A, 0x1A, 0x1A),          // #1A1A1A
    pane_edge: rgb(0x1A, 0x1A, 0x1A),       // #1A1A1A
    border: rgb(0x1F, 0x1F, 0x1F),          // #1F1F1F
    border_card: rgb(0x22, 0x22, 0x22),     // #222222
    border_input: rgb(0x26, 0x26, 0x26),    // #262626
    text_primary: rgb(0xED, 0xED, 0xED),    // #EDEDED
    text_muted: rgb(0x9A, 0x9A, 0x9A),      // #9A9A9A
    text_quiet: rgb(0x7D, 0x7D, 0x7D),      // #7D7D7D
    accent_white: Color::WHITE,             // #FFFFFF
    accent: rgb(0x32, 0x91, 0xFF),          // #3291FF
    success: rgb(0x3F, 0xB9, 0x50),         // #3FB950
    warning: rgb(0xF5, 0xA6, 0x23),         // #F5A623
    code_text: rgb(0xA0, 0xA0, 0xA0),       // #A0A0A0
    danger: rgb(0xFF, 0x5F, 0x56),          // #FF5F56
    danger_hover_bg: rgb(0x2A, 0x14, 0x14), // #2A1414
    selection_bg: rgba(0x32, 0x91, 0xFF, 0.30),
    page: rgb(0x00, 0x00, 0x00),
    side: rgb(0x0A, 0x0A, 0x0A),
    series: DARK_SERIES,
};

pub const OBSIDIAN_DARK: PaletteTokens = PaletteTokens {
    canvas: rgb(0x1E, 0x1E, 0x1E),          // #1E1E1E
    surface: rgb(0x24, 0x24, 0x24),         // #242424
    card: rgb(0x26, 0x26, 0x26),            // #262626
    tag_bg: rgb(0x2A, 0x2A, 0x2A),          // #2A2A2A
    tag_pill_bg: rgba(0x8A, 0x5C, 0xF5, 0.18), // rgba(#8A5CF5, 0.18)
    tag_pill_text: rgb(0xC4, 0xB5, 0xFD),   // #C4B5FD
    subtle_border: rgb(0x2A, 0x2A, 0x2A),   // #2A2A2A
    hover: rgb(0x2E, 0x2E, 0x2E),           // #2E2E2E
    active: rgb(0x32, 0x32, 0x32),          // #323232
    pane_edge: rgb(0x36, 0x36, 0x36),       // #363636
    border: rgb(0x36, 0x36, 0x36),          // #363636
    border_card: rgb(0x36, 0x36, 0x36),     // #363636
    border_input: rgb(0x3F, 0x3F, 0x3F),    // #3F3F3F
    text_primary: rgb(0xDA, 0xDA, 0xDA),    // #DADADA
    text_muted: rgb(0xA8, 0xA8, 0xA8),      // #A8A8A8
    text_quiet: rgb(0x85, 0x85, 0x85),      // #858585
    accent_white: Color::WHITE,             // #FFFFFF
    accent: rgb(0x8A, 0x5C, 0xF5),          // #8A5CF5
    success: rgb(0x3F, 0xB9, 0x50),         // #3FB950
    warning: rgb(0xF5, 0xA6, 0x23),         // #F5A623
    code_text: rgb(0xA0, 0xA0, 0xA0),       // #A0A0A0
    danger: rgb(0xFB, 0x46, 0x4C),          // #FB464C
    danger_hover_bg: rgb(0x3A, 0x1D, 0x20), // #3A1D20
    selection_bg: rgba(0x8A, 0x5C, 0xF5, 0.30),
    page: rgb(0x1E, 0x1E, 0x1E),
    side: rgb(0x24, 0x24, 0x24),
    series: DARK_SERIES,
};

const fn hex(value: u32) -> Color {
    rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

const fn fade(color: Color, alpha: f32) -> Color {
    Color::from_rgba(color.r, color.g, color.b, alpha)
}

const DARK_SERIES: [Color; 8] = [
    hex(0x6CB6FF),
    hex(0xE2A478),
    hex(0x7FD18C),
    hex(0xD98AD0),
    hex(0xE6C66A),
    hex(0x9D8CFF),
    hex(0x5FD0C5),
    hex(0xF0808A),
];

/// The few colors a theme picks; the rest of its tokens follow from them.
struct Swatch {
    canvas: u32,
    surface: u32,
    card: u32,
    hover: u32,
    line: u32,
    line_strong: u32,
    text: u32,
    muted: u32,
    quiet: u32,
    accent: u32,
    success: u32,
    warning: u32,
    danger: u32,
    series: [u32; 8],
}

const fn tokens(s: Swatch) -> PaletteTokens {
    let accent = hex(s.accent);
    let danger = hex(s.danger);
    let mut series = [Color::BLACK; 8];
    let mut i = 0;
    while i < series.len() {
        series[i] = hex(s.series[i]);
        i += 1;
    }
    PaletteTokens {
        canvas: hex(s.canvas),
        surface: hex(s.surface),
        card: hex(s.card),
        tag_bg: hex(s.card),
        tag_pill_bg: fade(accent, 0.16),
        tag_pill_text: accent,
        subtle_border: hex(s.line),
        hover: hex(s.hover),
        active: hex(s.hover),
        pane_edge: hex(s.line),
        border: hex(s.line),
        border_card: hex(s.line),
        border_input: hex(s.line_strong),
        text_primary: hex(s.text),
        text_muted: hex(s.muted),
        text_quiet: hex(s.quiet),
        accent_white: Color::WHITE,
        accent,
        success: hex(s.success),
        warning: hex(s.warning),
        code_text: hex(s.muted),
        danger,
        danger_hover_bg: fade(danger, 0.16),
        selection_bg: fade(accent, 0.30),
        page: hex(s.canvas),
        side: hex(s.surface),
        series,
    }
}

const CATPPUCCIN: PaletteTokens = tokens(Swatch {
    canvas: 0x1E1E2E,
    surface: 0x181825,
    card: 0x26263A,
    hover: 0x313244,
    line: 0x313244,
    line_strong: 0x45475A,
    text: 0xCDD6F4,
    muted: 0xA6ADC8,
    quiet: 0x7F849C,
    accent: 0xCBA6F7,
    success: 0xA6E3A1,
    warning: 0xF9E2AF,
    danger: 0xF38BA8,
    series: [0x89B4FA, 0xFAB387, 0xA6E3A1, 0xF5C2E7, 0xF9E2AF, 0xCBA6F7, 0x94E2D5, 0xF38BA8],
});

const TOKYO_NIGHT: PaletteTokens = tokens(Swatch {
    canvas: 0x1A1B26,
    surface: 0x16161E,
    card: 0x20212E,
    hover: 0x292E42,
    line: 0x292E42,
    line_strong: 0x3B4261,
    text: 0xC0CAF5,
    muted: 0xA9B1D6,
    quiet: 0x737AA2,
    accent: 0x7AA2F7,
    success: 0x9ECE6A,
    warning: 0xE0AF68,
    danger: 0xF7768E,
    series: [0x7AA2F7, 0xFF9E64, 0x9ECE6A, 0xBB9AF7, 0xE0AF68, 0x7DCFFF, 0x1ABC9C, 0xF7768E],
});

const ROSE_PINE: PaletteTokens = tokens(Swatch {
    canvas: 0x191724,
    surface: 0x1F1D2E,
    card: 0x26233A,
    hover: 0x2E2B45,
    line: 0x2E2B45,
    line_strong: 0x403D52,
    text: 0xE0DEF4,
    muted: 0x9893B2,
    quiet: 0x7F7A9A,
    accent: 0xC4A7E7,
    success: 0x9CCFD8,
    warning: 0xF6C177,
    danger: 0xEB6F92,
    series: [0x9CCFD8, 0xF6C177, 0x56949F, 0xC4A7E7, 0xEBBCBA, 0x7F9CD8, 0xEB6F92, 0xB4C890],
});

const NORD: PaletteTokens = tokens(Swatch {
    canvas: 0x2E3440,
    surface: 0x292E39,
    card: 0x353C4A,
    hover: 0x3B4252,
    line: 0x3B4252,
    line_strong: 0x4C566A,
    text: 0xE5E9F0,
    muted: 0xB6BFCF,
    quiet: 0x929CB0,
    accent: 0x88C0D0,
    success: 0xA3BE8C,
    warning: 0xEBCB8B,
    danger: 0xD9737D,
    series: [0x88C0D0, 0xD08770, 0xA3BE8C, 0xB48EAD, 0xEBCB8B, 0x81A1C1, 0x8FBCBB, 0xD9737D],
});

const CYBER_GLOW: PaletteTokens = tokens(Swatch {
    canvas: 0x0A0A14,
    surface: 0x0F0F1E,
    card: 0x15152A,
    hover: 0x1D1D3A,
    line: 0x23234A,
    line_strong: 0x34346B,
    text: 0xDCE6FF,
    muted: 0x9FA9D6,
    quiet: 0x7780B0,
    accent: 0xFF4FA3,
    success: 0x39F5A8,
    warning: 0xFFD23F,
    danger: 0xFF5C6C,
    series: [0x2DE2FF, 0xFF9F43, 0x39F5A8, 0xFF4FA3, 0xFFE14D, 0xA66BFF, 0x3D8BFF, 0xFF5C6C],
});

const PAPER: PaletteTokens = tokens(Swatch {
    canvas: 0xFCFCFA,
    surface: 0xF3F3F0,
    card: 0xFFFFFF,
    hover: 0xE7E7E2,
    line: 0xDEDED8,
    line_strong: 0xC4C4BC,
    text: 0x1F1F1F,
    muted: 0x565656,
    quiet: 0x747470,
    accent: 0x6B45E0,
    success: 0x1F8A3B,
    warning: 0xA65E00,
    danger: 0xC62F3B,
    series: [0x2F6FD0, 0xB8621B, 0x2E8B4A, 0xA83E95, 0x8F7400, 0x6B45E0, 0x138078, 0xC23B4B],
});

pub fn palette(preset: ThemePreset) -> PaletteTokens {
    match preset {
        ThemePreset::VercelBlack => VERCEL_BLACK,
        ThemePreset::ObsidianDark => OBSIDIAN_DARK,
        ThemePreset::Catppuccin => CATPPUCCIN,
        ThemePreset::TokyoNight => TOKYO_NIGHT,
        ThemePreset::RosePine => ROSE_PINE,
        ThemePreset::Nord => NORD,
        ThemePreset::CyberGlow => CYBER_GLOW,
        ThemePreset::Paper => PAPER,
    }
}

/// The preset with the user's accent color, see-through where a picture lies behind it.
pub fn customized(
    preset: ThemePreset,
    accent: Option<[u8; 3]>,
    over_picture: bool,
) -> PaletteTokens {
    let mut p = palette(preset);
    if let Some([r, g, b]) = accent {
        p.accent = rgb(r, g, b);
        p.selection_bg = fade(p.accent, 0.30);
        p.tag_pill_bg = fade(p.accent, 0.16);
        p.tag_pill_text = p.accent;
    }
    if over_picture {
        p.page = Color::TRANSPARENT;
        p.side = fade(p.surface, 0.55);
    }
    p
}

thread_local! {
    /// Tokens in use. Widget styles only receive an iced `Theme`, which has no room for them.
    static CURRENT: std::cell::Cell<PaletteTokens> = const { std::cell::Cell::new(VERCEL_BLACK) };
}

pub fn set_current(p: PaletteTokens) {
    CURRENT.set(p);
}

pub fn current() -> PaletteTokens {
    CURRENT.get()
}

pub fn build_theme(preset: ThemePreset) -> Theme {
    let p = palette(preset);
    let danger = match preset {
        ThemePreset::VercelBlack => rgb(0xE5, 0x48, 0x4D),
        _ => p.danger,
    };
    Theme::custom_with_fn(
        preset.label().to_string(),
        Palette {
            background: p.canvas,
            text: p.text_primary,
            primary: p.accent_white,
            success: p.accent,
            warning: p.text_muted,
            danger,
        },
        move |palette| {
            let mut colors = iced::theme::palette::Extended::generate(palette);
            // The lines in tables; their widget has no other way to set a color.
            colors.background.strong.color = p.border;
            colors
        },
    )
}

pub fn from_theme(theme: &Theme) -> PaletteTokens {
    let canvas = theme.palette().background;
    let current = current();
    if current.canvas == canvas {
        return current;
    }
    ThemePreset::ALL
        .into_iter()
        .map(palette)
        .find(|p| p.canvas == canvas)
        .unwrap_or(current)
}

fn border_all(color: Color, width: f32, radius: f32) -> Border {
    Border {
        color,
        width,
        radius: Radius::from(radius),
    }
}

pub fn canvas_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.page)),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn sidebar_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.side)),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn link_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(p.hover)),
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background,
        text_color: p.accent,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

// --- Containers ---

pub fn pane_edge_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.pane_edge)),
        ..container::Style::default()
    }
}

pub fn splitter_accent_bar(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.accent)),
        ..container::Style::default()
    }
}

pub fn header_canvas_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.page)),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn status_bar_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.page)),
        text_color: Some(p.text_quiet),
        ..container::Style::default()
    }
}

pub fn active_accent_bar(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.accent)),
        border: border_all(Color::TRANSPARENT, 0.0, 1.0),
        ..container::Style::default()
    }
}

pub fn tab_active_frame_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.pane_edge)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius {
                top_left: 9.0,
                top_right: 9.0,
                bottom_right: 0.0,
                bottom_left: 0.0,
            },
        },
        ..container::Style::default()
    }
}

pub fn tab_active_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.canvas)),
        text_color: Some(p.text_primary),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius {
                top_left: 8.0,
                top_right: 8.0,
                bottom_right: 0.0,
                bottom_left: 0.0,
            },
        },
        ..container::Style::default()
    }
}

pub fn popover_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.card)),
        border: border_all(p.border_card, 1.0, RADIUS_MD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn floating_popover_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.card)),
        border: border_all(p.border_input, 1.0, RADIUS_MD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn modal_backdrop_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.62,
        })),
        ..container::Style::default()
    }
}

pub fn modal_card_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.canvas)),
        border: border_all(p.border_input, 1.0, RADIUS_MODAL),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

/// A page over the whole window.
pub fn modal_content_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.canvas)),
        border: Border { radius: Radius::default().right(RADIUS_MODAL - 1.0), ..Border::default() },
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

/// How much of a card over the map is there. Less would make its text hard to read.
const GLASS: f32 = 0.45;

/// A group of things that belong together, one layer above the page.
pub fn raised_card(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.card)),
        border: border_all(p.border_card, 1.0, RADIUS_CARD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

/// The same over a picture that shows through.
pub fn glass_card(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style { background: Some(Background::Color(p.card.scale_alpha(GLASS))), border: border_all(p.border_card.scale_alpha(0.8), 1.0, RADIUS_CARD), ..raised_card(theme) }
}

/// A line of a note that is new or gone, with a quiet ground in its color.
pub fn changed_line(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(color.scale_alpha(0.13))),
        text_color: Some(color),
        border: border_all(Color::TRANSPARENT, 0.0, 4.0),
        ..container::Style::default()
    }
}

/// Small square behind an icon or a letter.
pub fn icon_tile(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(color.scale_alpha(0.16))),
        text_color: Some(color),
        border: border_all(Color::TRANSPARENT, 0.0, 8.0),
        ..container::Style::default()
    }
}

/// The groove a row of choices lies in.
pub fn choice_groove(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(from_theme(theme).canvas)),
        border: border_all(Color::TRANSPARENT, 0.0, 8.0),
        ..container::Style::default()
    }
}

/// An item whose highlight is drawn by [`super::motion::glide`].
pub fn gliding_item(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| button::Style {
        background: if active { None } else { nav_pill_button(false)(theme, status).background },
        ..nav_pill_button(active)(theme, status)
    }
}

/// The one main action of a page.
pub fn primary_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Active => p.text_primary,
        button::Status::Hovered | button::Status::Pressed => p.text_primary.scale_alpha(0.86),
        button::Status::Disabled => p.active,
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: if status == button::Status::Disabled { p.text_quiet } else { p.canvas },
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_MD),
        ..button::Style::default()
    }
}

/// A button that stands out from the card it is on.
pub fn outlined_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let is_hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(Background::Color(if is_hovered { p.active } else { p.canvas })),
        text_color: if status == button::Status::Disabled { p.text_quiet } else { p.text_primary },
        border: border_all(if is_hovered { p.text_quiet } else { p.border_input }, 1.0, RADIUS_MD),
        ..button::Style::default()
    }
}

pub fn search_box_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.card)),
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_MD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn kanban_column_quiet(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface)),
        border: border_all(p.subtle_border, 1.0, RADIUS_MD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn kanban_card_quiet(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.card)),
        border: border_all(p.border_card, 1.0, RADIUS_MD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn code_block_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface)),
        border: border_all(p.border, 1.0, RADIUS_MD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

/// The block a search jumped to.
pub fn found_block(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.accent.scale_alpha(0.22))),
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..container::Style::default()
    }
}

/// Lines in fractions and roots.
pub fn math_line(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(from_theme(theme).text_primary)),
        ..container::Style::default()
    }
}

/// Background of highlighted text.
pub fn mark_color(mark: super::blocks::Mark, p: PaletteTokens) -> Color {
    use super::blocks::Mark;
    let color = match mark {
        Mark::Yellow => p.warning,
        Mark::Red => p.danger,
        Mark::Orange => p.series[1],
        Mark::Green => p.success,
        Mark::Blue => p.series[0],
        Mark::Purple => p.series[5],
    };
    color.scale_alpha(0.30)
}

/// A line of the frame around a table.
pub fn table_line(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(from_theme(theme).border)),
        ..container::Style::default()
    }
}

/// The table cell being edited.
pub fn open_cell(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        border: border_all(from_theme(theme).accent, 1.0, 2.0),
        ..borderless_editor(theme, status)
    }
}

pub fn callout_container(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface)),
        border: border_all(p.pane_edge, 1.0, RADIUS_MD),
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

pub fn callout_accent_bar(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(color)),
        border: border_all(Color::TRANSPARENT, 0.0, 1.0),
        ..container::Style::default()
    }
}

pub fn tag_pill_quiet(theme: &Theme) -> container::Style {
    let p = from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.tag_pill_bg)),
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        text_color: Some(p.tag_pill_text),
        ..container::Style::default()
    }
}

pub fn inspector_icon_outer(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = from_theme(theme);
        let color = if active { p.accent } else { p.text_muted };
        container::Style {
            background: None,
            border: border_all(color, 1.0, 2.0),
            ..container::Style::default()
        }
    }
}

pub fn inspector_icon_strip(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = from_theme(theme);
        let color = if active { p.accent } else { p.text_muted };
        container::Style {
            background: Some(Background::Color(color)),
            ..container::Style::default()
        }
    }
}

pub fn inspector_tab_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = from_theme(theme);
        if active {
            button::Style {
                background: Some(Background::Color(Color { a: 0.14, ..p.accent })),
                text_color: p.accent,
                border: border_all(Color::TRANSPARENT, 0.0, RADIUS_MD),
                ..button::Style::default()
            }
        } else {
            let background = match status {
                button::Status::Hovered | button::Status::Pressed => {
                    Some(Background::Color(p.hover))
                }
                button::Status::Active | button::Status::Disabled => None,
            };
            let text_color = match status {
                button::Status::Hovered | button::Status::Pressed => p.text_primary,
                button::Status::Active => p.text_muted,
                button::Status::Disabled => p.text_quiet,
            };
            button::Style {
                background,
                text_color,
                border: border_all(Color::TRANSPARENT, 0.0, RADIUS_MD),
                ..button::Style::default()
            }
        }
    }
}

// --- Buttons ---

pub fn ghost_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(p.hover)),
        button::Status::Active | button::Status::Disabled => None,
    };
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => p.text_primary,
        button::Status::Active => p.text_muted,
        button::Status::Disabled => p.text_quiet,
    };
    button::Style {
        background,
        text_color,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

pub fn ghost_button_active(theme: &Theme, _status: button::Status) -> button::Style {
    let p = from_theme(theme);
    button::Style {
        background: Some(Background::Color(p.active)),
        text_color: p.text_primary,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

/// Transparent, borderless icon button at rest with a subtle hover lift.
pub fn transparent_icon_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Hovered => Some(Background::Color(Color { a: 0.55, ..p.hover })),
        button::Status::Pressed => Some(Background::Color(p.hover)),
        button::Status::Active | button::Status::Disabled => None,
    };
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => p.text_primary,
        button::Status::Active => p.text_muted,
        button::Status::Disabled => p.text_quiet,
    };
    button::Style {
        background,
        text_color,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

pub fn nav_pill_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = from_theme(theme);
        if active {
            button::Style {
                background: Some(Background::Color(p.active)),
                text_color: p.text_primary,
                border: border_all(Color::TRANSPARENT, 0.0, RADIUS_MD),
                ..button::Style::default()
            }
        } else {
            let background = match status {
                button::Status::Hovered | button::Status::Pressed => {
                    Some(Background::Color(p.hover))
                }
                button::Status::Active | button::Status::Disabled => None,
            };
            let text_color = match status {
                button::Status::Hovered | button::Status::Pressed => p.text_primary,
                button::Status::Active => p.text_muted,
                button::Status::Disabled => p.text_quiet,
            };
            button::Style {
                background,
                text_color,
                border: border_all(Color::TRANSPARENT, 0.0, RADIUS_MD),
                ..button::Style::default()
            }
        }
    }
}

pub fn ghost_destructive_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => {
            Some(Background::Color(p.danger_hover_bg))
        }
        button::Status::Active | button::Status::Disabled => None,
    };
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => p.danger,
        button::Status::Active => p.text_muted,
        button::Status::Disabled => p.text_quiet,
    };
    button::Style {
        background,
        text_color,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

pub fn window_close_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Hovered => Some(Background::Color(p.danger)),
        button::Status::Pressed => Some(Background::Color(Color {
            a: 0.85,
            ..p.danger
        })),
        button::Status::Active | button::Status::Disabled => None,
    };
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => p.accent_white,
        button::Status::Active => p.text_muted,
        button::Status::Disabled => p.text_quiet,
    };
    button::Style {
        background,
        text_color,
        border: border_all(Color::TRANSPARENT, 0.0, 0.0),
        ..button::Style::default()
    }
}

pub fn destructive_confirm_button(theme: &Theme, _status: button::Status) -> button::Style {
    let p = from_theme(theme);
    button::Style {
        background: Some(Background::Color(p.danger)),
        text_color: p.canvas,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

pub fn tab_active_button(theme: &Theme, _status: button::Status) -> button::Style {
    let p = from_theme(theme);
    button::Style {
        background: Some(Background::Color(p.canvas)),
        text_color: p.text_primary,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: Radius {
                top_left: 8.0,
                top_right: 8.0,
                bottom_right: 0.0,
                bottom_left: 0.0,
            },
        },
        ..button::Style::default()
    }
}

pub fn tab_inactive_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(p.hover)),
        button::Status::Active | button::Status::Disabled => None,
    };
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => p.text_primary,
        button::Status::Active | button::Status::Disabled => p.text_muted,
    };
    button::Style {
        background,
        text_color,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

pub fn dirty_save_pill(theme: &Theme, status: button::Status) -> button::Style {
    let p = from_theme(theme);
    let background = match status {
        button::Status::Hovered => Color::from_rgb(0.90, 0.90, 0.90),
        button::Status::Pressed => Color::from_rgb(0.80, 0.80, 0.80),
        button::Status::Active | button::Status::Disabled => p.accent_white,
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: p.canvas,
        border: border_all(Color::TRANSPARENT, 0.0, RADIUS_SM),
        ..button::Style::default()
    }
}

// --- Inputs & editor ---

pub fn borderless_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = from_theme(theme);
    let (border_color, border_width) = match status {
        text_input::Status::Focused { .. } => (p.accent, 1.0),
        text_input::Status::Hovered
        | text_input::Status::Active
        | text_input::Status::Disabled => (Color::TRANSPARENT, 0.0),
    };
    text_input::Style {
        background: Background::Color(p.card),
        border: border_all(border_color, border_width, RADIUS_MD),
        icon: p.text_muted,
        placeholder: p.text_quiet,
        value: p.text_primary,
        selection: p.selection_bg,
    }
}

pub fn borderless_editor(theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    let p = from_theme(theme);
    text_editor::Style {
        background: Background::Color(p.canvas),
        border: border_all(Color::TRANSPARENT, 0.0, 0.0),
        placeholder: p.text_quiet,
        value: p.text_primary,
        selection: p.selection_bg,
    }
}

pub fn setting_slider(theme: &Theme, status: iced::widget::slider::Status) -> iced::widget::slider::Style {
    use iced::widget::slider::{Handle, HandleShape, Rail, Status, Style};
    let p = from_theme(theme);
    let radius = if status == Status::Active { 7.0 } else { 8.0 };
    Style {
        rail: Rail {
            backgrounds: (p.accent.into(), p.border_input.into()),
            width: 4.0,
            border: border_all(Color::TRANSPARENT, 0.0, 2.0),
        },
        handle: Handle {
            shape: HandleShape::Circle { radius },
            background: p.accent_white.into(),
            border_width: 1.0,
            border_color: p.border_input,
        },
    }
}

/// Field with a visible frame, for forms.
pub fn framed_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = from_theme(theme);
    let line = match status {
        text_input::Status::Focused { .. } => p.accent,
        _ => p.border_input,
    };
    text_input::Style {
        background: p.canvas.into(),
        border: border_all(line, 1.0, RADIUS_SM),
        icon: p.text_quiet,
        placeholder: p.text_quiet,
        value: p.text_primary,
        selection: p.selection_bg,
    }
}

/// A theme card in the settings, framed when it is the one in use.
pub fn choice_card(p: PaletteTokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let around = from_theme(theme);
        let line = match (active, status) {
            (true, _) => around.accent,
            (false, button::Status::Hovered | button::Status::Pressed) => around.text_quiet,
            _ => around.border_input,
        };
        button::Style {
            background: Some(p.canvas.into()),
            text_color: p.text_primary,
            border: border_all(line, if active { 2.0 } else { 1.0 }, RADIUS_MD),
            ..button::Style::default()
        }
    }
}

/// Free room beside the scrollbar. The window is resized with a strip at its edge, and a
/// scrollbar under that strip can't be grabbed.
const SCROLLBAR_MARGIN: f32 = 5.0;
const _: () = assert!(SCROLLBAR_MARGIN > super::RESIZE_EDGE_PX);

/// The scrollbar of a page. It is wide enough to grab, and stays clear of the strip at the edge
/// of the window that resizes it.
pub fn scrollbar() -> scrollable::Direction {
    scrollable::Direction::Vertical(page_scrollbar())
}

pub fn page_scrollbar() -> scrollable::Scrollbar {
    scrollable::Scrollbar::new().width(6).scroller_width(6).margin(SCROLLBAR_MARGIN)
}

/// The scrollbar of a list in the sidebar, where buttons reach to the edge.
pub fn slim_scrollbar() -> scrollable::Direction {
    scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(5).scroller_width(5).margin(1))
}

pub fn subtle_scrollable(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let p = from_theme(theme);
    let base = scrollable::default(theme, status);
    let (v_active, h_active) = match status {
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged,
            is_horizontal_scrollbar_dragged,
            ..
        } => (
            if is_vertical_scrollbar_dragged {
                p.text_muted
            } else {
                Color { a: 0.35, ..p.text_quiet }
            },
            if is_horizontal_scrollbar_dragged {
                p.text_muted
            } else {
                Color { a: 0.35, ..p.text_quiet }
            },
        ),
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            is_horizontal_scrollbar_hovered,
            ..
        } => (
            if is_vertical_scrollbar_hovered {
                Color { a: 0.75, ..p.text_muted }
            } else {
                Color { a: 0.35, ..p.text_quiet }
            },
            if is_horizontal_scrollbar_hovered {
                Color { a: 0.75, ..p.text_muted }
            } else {
                Color { a: 0.35, ..p.text_quiet }
            },
        ),
        scrollable::Status::Active { .. } => (
            Color { a: 0.35, ..p.text_quiet },
            Color { a: 0.35, ..p.text_quiet },
        ),
    };
    let make_rail = |color: Color| scrollable::Rail {
        background: None,
        border: border_all(Color::TRANSPARENT, 0.0, 3.0),
        scroller: scrollable::Scroller {
            background: Background::Color(color),
            border: border_all(Color::TRANSPARENT, 0.0, 3.0),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: make_rail(v_active),
        horizontal_rail: make_rail(h_active),
        gap: None,
        auto_scroll: base.auto_scroll,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_take_every_color_from_the_palette() {
        for (file, source) in [
            ("mod.rs", include_str!("mod.rs")),
            ("blocks.rs", include_str!("blocks.rs")),
            ("graph_view.rs", include_str!("graph_view.rs")),
            ("icons.rs", include_str!("icons.rs")),
            ("settings.rs", include_str!("settings.rs")),
            ("context_menu.rs", include_str!("context_menu.rs")),
        ] {
            assert!(!source.contains("Color::from_rgb("), "hardcoded color in {file}");
            assert!(!source.contains("Color::from_rgb8("), "hardcoded color in {file}");
        }
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let light = |c: Color| {
            let [r, g, b, _] = c.into_linear();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn all_themes_are_readable() {
        for preset in &ThemePreset::ALL {
            let p = palette(*preset);
            for back in [p.canvas, p.surface, p.card] {
                assert!(contrast(p.text_primary, back) >= 7.0, "{preset:?} text");
                assert!(contrast(p.text_muted, back) >= 4.5, "{preset:?} muted");
                assert!(contrast(p.text_quiet, back) >= 3.0, "{preset:?} quiet");
                assert!(contrast(p.accent, back) >= 3.0, "{preset:?} accent");
            }
            for color in p.series {
                assert!(contrast(color, p.canvas) >= 3.0, "{preset:?} series");
            }
        }
    }

    #[test]
    fn custom_accent_and_picture_change_only_their_tokens() {
        let p = customized(ThemePreset::Nord, Some([255, 0, 0]), true);
        assert_eq!(p.accent, rgb(255, 0, 0));
        assert_eq!(p.canvas, NORD.canvas);
        assert_eq!(p.page.a, 0.0);
        assert!(p.side.a > 0.0 && p.side.a < 1.0);
        assert_eq!(customized(ThemePreset::Nord, None, false), NORD);
    }

    #[test]
    fn from_theme_matches_built_presets() {
        for preset in ThemePreset::ALL {
            assert_eq!(from_theme(&build_theme(preset)), palette(preset));
            assert_eq!(ThemePreset::from_str(preset.as_str()), preset);
        }
    }

    #[test]
    fn theme_preset_str_roundtrip_and_fallback() {
        assert_eq!(
            ThemePreset::from_str(ThemePreset::VercelBlack.as_str()),
            ThemePreset::VercelBlack
        );
        assert_eq!(
            ThemePreset::from_str(ThemePreset::ObsidianDark.as_str()),
            ThemePreset::ObsidianDark
        );
        assert_eq!(ThemePreset::from_str("OBSIDIAN_DARK"), ThemePreset::ObsidianDark);
        assert_eq!(ThemePreset::from_str("invalid"), ThemePreset::VercelBlack);
        assert_eq!(ThemePreset::from_str(""), ThemePreset::VercelBlack);
    }

    #[test]
    fn modal_styles_use_expected_backdrop_alpha_and_radius() {
        let theme = build_theme(ThemePreset::VercelBlack);
        let backdrop = modal_backdrop_container(&theme);
        let card = modal_card_container(&theme);
        match backdrop.background {
            Some(Background::Color(c)) => {
                assert!((c.a - 0.62).abs() < 0.001);
                assert_eq!(c.r, 0.0);
                assert_eq!(c.g, 0.0);
                assert_eq!(c.b, 0.0);
            }
            _ => panic!("expected backdrop color"),
        }
        assert_eq!(card.border.radius, Radius::from(RADIUS_MODAL));
        assert_eq!(card.border.width, 1.0);
        assert_eq!(card.border.color, VERCEL_BLACK.border_input);
    }

    #[test]
    fn tag_pill_styles_use_theme_tokens() {
        let vercel = build_theme(ThemePreset::VercelBlack);
        let v_pill = tag_pill_quiet(&vercel);
        assert_eq!(v_pill.background, Some(Background::Color(VERCEL_BLACK.tag_pill_bg)));
        assert_eq!(v_pill.text_color, Some(VERCEL_BLACK.tag_pill_text));

        let obsidian = build_theme(ThemePreset::ObsidianDark);
        let o_pill = tag_pill_quiet(&obsidian);
        assert_eq!(o_pill.background, Some(Background::Color(OBSIDIAN_DARK.tag_pill_bg)));
        assert_eq!(o_pill.text_color, Some(OBSIDIAN_DARK.tag_pill_text));
    }

    #[test]
    fn window_close_button_fills_danger_only_on_hover_or_press() {
        let theme = build_theme(ThemePreset::VercelBlack);
        let rest = window_close_button(&theme, button::Status::Active);
        assert_eq!(rest.background, None);
        assert_eq!(rest.text_color, VERCEL_BLACK.text_muted);

        let hovered = window_close_button(&theme, button::Status::Hovered);
        assert_eq!(hovered.background, Some(Background::Color(VERCEL_BLACK.danger)));
        assert_eq!(hovered.text_color, VERCEL_BLACK.accent_white);

        let pressed = window_close_button(&theme, button::Status::Pressed);
        assert!(pressed.background.is_some());
        assert_eq!(pressed.text_color, VERCEL_BLACK.accent_white);
    }

    #[test]
    fn connected_active_tab_style_rounds_top_only_and_matches_canvas() {
        for preset in ThemePreset::ALL {
            let p = palette(preset);
            let theme = build_theme(preset);
            let expected_radius = Radius {
                top_left: 8.0,
                top_right: 8.0,
                bottom_right: 0.0,
                bottom_left: 0.0,
            };

            let shell = tab_active_container(&theme);
            assert_eq!(shell.background, Some(Background::Color(p.canvas)));
            assert_eq!(shell.border.radius, expected_radius);
            assert_eq!(shell.border.width, 0.0);

            let btn = tab_active_button(&theme, button::Status::Active);
            assert_eq!(btn.background, Some(Background::Color(p.canvas)));
            assert_eq!(btn.border.radius, expected_radius);
            assert_eq!(btn.border.width, 0.0);
        }
    }

    #[test]
    fn subtle_scrollable_has_transparent_rail_and_muted_scroller() {
        for preset in ThemePreset::ALL {
            let p = palette(preset);
            let theme = build_theme(preset);
            let active = subtle_scrollable(
                &theme,
                scrollable::Status::Active {
                    is_horizontal_scrollbar_disabled: true,
                    is_vertical_scrollbar_disabled: false,
                },
            );
            assert_eq!(active.vertical_rail.background, None);
            assert_eq!(active.horizontal_rail.background, None);
            assert_eq!(
                active.vertical_rail.scroller.background,
                Background::Color(Color { a: 0.35, ..p.text_quiet })
            );

            let hovered = subtle_scrollable(
                &theme,
                scrollable::Status::Hovered {
                    is_horizontal_scrollbar_hovered: false,
                    is_vertical_scrollbar_hovered: true,
                    is_horizontal_scrollbar_disabled: true,
                    is_vertical_scrollbar_disabled: false,
                },
            );
            assert_eq!(
                hovered.vertical_rail.scroller.background,
                Background::Color(Color { a: 0.75, ..p.text_muted })
            );

            let dragged = subtle_scrollable(
                &theme,
                scrollable::Status::Dragged {
                    is_horizontal_scrollbar_dragged: false,
                    is_vertical_scrollbar_dragged: true,
                    is_horizontal_scrollbar_disabled: true,
                    is_vertical_scrollbar_disabled: false,
                },
            );
            assert_eq!(
                dragged.vertical_rail.scroller.background,
                Background::Color(p.text_muted)
            );
        }
    }
}
