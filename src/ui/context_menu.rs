//! Obsidian-style right-click editor context menu with cascading submenus.

use iced::border::Radius;
use iced::widget::{button, column, container, mouse_area, row, stack, text, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Point, Size, Theme};

use super::icons::{self, IconKind};
use super::theme;
use super::Message;

pub const MENU_WIDTH: f32 = 210.0;
pub const MENU_HEIGHT: f32 = 320.0;
pub const SUBMENU_WIDTH: f32 = 210.0;
const MENU_EDGE_PAD: f32 = 4.0;
const MENU_RADIUS: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextSubmenu {
    Format,
    Paragraph,
    Insert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextAction {
    AddLink,
    AddExternalLink,
    FormatBold,
    FormatItalic,
    FormatStrike,
    FormatInlineCode,
    FormatHighlight,
    ParaH1,
    ParaH2,
    ParaH3,
    ParaBody,
    ParaBullet,
    ParaChecklist,
    ParaQuote,
    ParaCodeBlock,
    InsertTemplate,
    InsertDailyLink,
    InsertCallout,
    InsertTable,
    InsertHr,
    Cut,
    Copy,
    Paste,
    PastePlain,
    SelectAll,
    /// Replaces the wrong word with a suggestion.
    Spelling(usize),
    LearnWord,
    /// The section or paragraph becomes a note of its own.
    MoveToNewNote,
}

#[derive(Debug, Clone, Default)]
pub struct EditorContextMenu {
    pub open: bool,
    pub pos: Point,
    pub target_block: Option<usize>,
    pub submenu: Option<ContextSubmenu>,
    /// The wrong word at the cursor, and better ones.
    pub spelling: Option<(String, Vec<String>)>,
}

/// Clamps the top-left position of the main menu so it stays inside `win`.
pub fn clamp_menu_pos(pos: Point, menu_w: f32, menu_h: f32, win: Size) -> Point {
    let max_x = (win.width - menu_w - MENU_EDGE_PAD).max(MENU_EDGE_PAD);
    let max_y = (win.height - menu_h - MENU_EDGE_PAD).max(MENU_EDGE_PAD);
    Point::new(
        pos.x.clamp(MENU_EDGE_PAD, max_x),
        pos.y.clamp(MENU_EDGE_PAD, max_y),
    )
}

/// Places a submenu adjacent to `parent`, flipping left near the right edge and clamping vertically.
pub fn submenu_pos(
    parent: Point,
    parent_w: f32,
    sub_w: f32,
    sub_h: f32,
    y_offset: f32,
    win: Size,
) -> Point {
    let right_x = parent.x + parent_w + MENU_EDGE_PAD;
    let x = if right_x + sub_w + MENU_EDGE_PAD <= win.width {
        right_x
    } else {
        (parent.x - sub_w - MENU_EDGE_PAD).max(MENU_EDGE_PAD)
    };
    let max_y = (win.height - sub_h - MENU_EDGE_PAD).max(MENU_EDGE_PAD);
    let y = (parent.y + y_offset).clamp(MENU_EDGE_PAD, max_y);
    Point::new(x, y)
}

/// Strips matching outer Markdown formatting markers (`**`, `*`, `~~`, `==`, `` ` ``) for plain paste.
pub fn strip_markdown_plain(s: &str) -> String {
    let mut cur = s.trim();
    loop {
        let mut stripped = None;
        for delim in ["**", "~~", "==", "`", "*"] {
            if let Some(inner) = cur.strip_prefix(delim).and_then(|t| t.strip_suffix(delim)) {
                if !inner.is_empty() && !inner.contains(delim) {
                    stripped = Some(inner);
                    break;
                }
            }
        }
        match stripped {
            Some(inner) => cur = inner,
            None => break,
        }
    }
    cur.to_string()
}

fn menu_card_style(theme: &Theme) -> container::Style {
    let p = theme::from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.card)),
        border: Border {
            color: p.border_input,
            width: 1.0,
            radius: Radius::from(MENU_RADIUS),
        },
        text_color: Some(p.text_primary),
        ..container::Style::default()
    }
}

fn menu_divider_style(theme: &Theme) -> container::Style {
    let p = theme::from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.pane_edge)),
        ..container::Style::default()
    }
}

fn menu_row_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = theme::from_theme(theme);
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if hovered || active {
            Some(Background::Color(p.hover))
        } else {
            Some(Background::Color(Color::TRANSPARENT))
        };
        button::Style {
            background: bg,
            text_color: p.text_primary,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(theme::RADIUS_SM),
            },
            ..button::Style::default()
        }
    }
}

fn action_row<'a>(
    icon_kind: Option<IconKind>,
    label: &'static str,
    action: ContextAction,
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    let mut r = row![].spacing(8).align_y(Alignment::Center);
    if let Some(ic) = icon_kind {
        r = r.push(icons::icon(ic, 14.0, p.text_muted));
    }
    r = r.push(
        text(label)
            .size(12)
            .color(p.text_primary)
            .wrapping(text::Wrapping::None),
    );
    r = r.push(Space::new().width(Length::Fill));

    let btn = button(r)
        .width(Length::Fill)
        .padding([6, 10])
        .style(menu_row_button(false))
        .on_press(Message::ContextMenuAction(action));

    mouse_area(btn)
        .on_enter(Message::SetContextSubmenu(None))
        .into()
}

fn submenu_action_row<'a>(
    label: &'static str,
    action: ContextAction,
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    let r = row![
        text(label)
            .size(12)
            .color(p.text_primary)
            .wrapping(text::Wrapping::None),
        Space::new().width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    button(r)
        .width(Length::Fill)
        .padding([6, 10])
        .style(menu_row_button(false))
        .on_press(Message::ContextMenuAction(action))
        .into()
}

fn submenu_trigger_row<'a>(
    icon_kind: IconKind,
    label: &'static str,
    sub: ContextSubmenu,
    is_open: bool,
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    let r = row![
        icons::icon(icon_kind, 14.0, p.text_muted),
        text(label)
            .size(12)
            .color(p.text_primary)
            .wrapping(text::Wrapping::None),
        Space::new().width(Length::Fill),
        icons::icon(IconKind::ChevronRight, 13.0, p.text_muted),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let btn = button(r)
        .width(Length::Fill)
        .padding([6, 10])
        .style(menu_row_button(is_open))
        .on_press(Message::SetContextSubmenu(Some(sub)));

    mouse_area(btn)
        .on_enter(Message::SetContextSubmenu(Some(sub)))
        .into()
}

fn divider<'a>() -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(menu_divider_style)
        .into()
}

fn submenu_metrics(sub: ContextSubmenu) -> (f32, f32) {
    match sub {
        ContextSubmenu::Format => (62.0, 148.0),
        ContextSubmenu::Paragraph => (90.0, 232.0),
        ContextSubmenu::Insert => (118.0, 120.0),
    }
}

fn view_submenu_card<'a>(sub: ContextSubmenu, p: theme::PaletteTokens) -> Element<'a, Message> {
    let items: Vec<(&'static str, ContextAction)> = match sub {
        ContextSubmenu::Format => vec![
            ("Bold (**text**)", ContextAction::FormatBold),
            ("Italic (*text*)", ContextAction::FormatItalic),
            ("Strikethrough (~~text~~)", ContextAction::FormatStrike),
            ("Inline code (`code`)", ContextAction::FormatInlineCode),
            ("Highlight (==text==)", ContextAction::FormatHighlight),
        ],
        ContextSubmenu::Paragraph => vec![
            ("Heading 1", ContextAction::ParaH1),
            ("Heading 2", ContextAction::ParaH2),
            ("Heading 3", ContextAction::ParaH3),
            ("Body text", ContextAction::ParaBody),
            ("Bullet list", ContextAction::ParaBullet),
            ("Checklist", ContextAction::ParaChecklist),
            ("Quote", ContextAction::ParaQuote),
            ("Code block", ContextAction::ParaCodeBlock),
        ],
        ContextSubmenu::Insert => vec![
            ("Template", ContextAction::InsertTemplate),
            ("Daily note link", ContextAction::InsertDailyLink),
            ("Callout (> [!note])", ContextAction::InsertCallout),
            ("Table", ContextAction::InsertTable),
            ("Horizontal rule (---)", ContextAction::InsertHr),
        ],
    };

    let mut list = column![].spacing(1);
    for (label, action) in items {
        list = list.push(submenu_action_row(label, action, p));
    }

    container(list)
        .width(Length::Fixed(SUBMENU_WIDTH))
        .padding(4)
        .style(menu_card_style)
        .into()
}

/// Renders the full-window dismiss backdrop and floating context menu (+ optional submenu).
pub fn view_context_menu<'a>(
    menu: &'a EditorContextMenu,
    p: theme::PaletteTokens,
    win: Size,
) -> Element<'a, Message> {
    // The submenus stand next to their rows, which are lower with suggestions above them.
    let extra = menu.spelling.as_ref().map_or(0.0, |(_, better)| (better.len() + 1) as f32 * 28.0 + 2.0);
    let last = if menu.target_block.is_some() { 30.0 } else { 0.0 };
    let origin = clamp_menu_pos(menu.pos, MENU_WIDTH, MENU_HEIGHT + extra + last, win);

    let backdrop = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(Message::CloseEditorContextMenu)
    .on_right_press(Message::CloseEditorContextMenu);

    let main_list = column![
        action_row(Some(IconKind::Link), "Add link", ContextAction::AddLink, p),
        action_row(
            Some(IconKind::ExternalLink),
            "Add external link",
            ContextAction::AddExternalLink,
            p,
        ),
        divider(),
        submenu_trigger_row(
            IconKind::Format,
            "Format",
            ContextSubmenu::Format,
            menu.submenu == Some(ContextSubmenu::Format),
            p,
        ),
        submenu_trigger_row(
            IconKind::Paragraph,
            "Paragraph",
            ContextSubmenu::Paragraph,
            menu.submenu == Some(ContextSubmenu::Paragraph),
            p,
        ),
        submenu_trigger_row(
            IconKind::Insert,
            "Insert",
            ContextSubmenu::Insert,
            menu.submenu == Some(ContextSubmenu::Insert),
            p,
        ),
        divider(),
        action_row(Some(IconKind::Scissors), "Cut", ContextAction::Cut, p),
        action_row(Some(IconKind::Copy), "Copy", ContextAction::Copy, p),
        action_row(Some(IconKind::Clipboard), "Paste", ContextAction::Paste, p),
        action_row(
            Some(IconKind::Clipboard),
            "Paste as plain text",
            ContextAction::PastePlain,
            p,
        ),
        action_row(
            Some(IconKind::SelectAll),
            "Select all",
            ContextAction::SelectAll,
            p,
        ),
    ]
    .push(menu.target_block.map(|_| divider()))
    .push(menu.target_block.map(|_| action_row(Some(IconKind::Scissors), "Move to a new note", ContextAction::MoveToNewNote, p)))
    .spacing(1);

    let main_list = match &menu.spelling {
        Some((word, better)) => {
            let line = |label: String, action: ContextAction| {
                button(text(label).size(12))
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(menu_row_button(false))
                    .on_press(Message::ContextMenuAction(action))
            };
            let mut list = column![].spacing(1);
            for (i, better) in better.iter().enumerate() {
                list = list.push(line(better.clone(), ContextAction::Spelling(i)));
            }
            list.push(line(format!("Add \"{word}\" to the dictionary"), ContextAction::LearnWord))
                .push(divider())
                .push(main_list)
        }
        None => main_list,
    };
    let main_card = container(main_list)
        .width(Length::Fixed(MENU_WIDTH))
        .padding(4)
        .style(menu_card_style);

    let main_layer = container(main_card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: origin.y,
            right: 0.0,
            bottom: 0.0,
            left: origin.x,
        });

    let mut layers = stack![iced::widget::opaque(backdrop), main_layer]
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(sub) = menu.submenu {
        let (y_offset, sub_h) = submenu_metrics(sub);
        let y_offset = y_offset + extra;
        let sub_origin = submenu_pos(origin, MENU_WIDTH, SUBMENU_WIDTH, sub_h, y_offset, win);
        let sub_layer = container(view_submenu_card(sub, p))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Start)
            .padding(Padding {
                top: sub_origin.y,
                right: 0.0,
                bottom: 0.0,
                left: sub_origin.x,
            });
        layers = layers.push(sub_layer);
    }

    layers.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_menu_pos_keeps_menu_inside_window() {
        let win = Size::new(1000.0, 700.0);
        assert_eq!(
            clamp_menu_pos(Point::new(100.0, 120.0), 210.0, 320.0, win),
            Point::new(100.0, 120.0)
        );
        assert_eq!(
            clamp_menu_pos(Point::new(-20.0, -10.0), 210.0, 320.0, win),
            Point::new(4.0, 4.0)
        );
        assert_eq!(
            clamp_menu_pos(Point::new(950.0, 650.0), 210.0, 320.0, win),
            Point::new(786.0, 376.0)
        );
    }

    #[test]
    fn submenu_pos_flips_left_near_right_edge_and_clamps_bottom() {
        let win = Size::new(1000.0, 500.0);
        // Plenty of room on right.
        let right = submenu_pos(Point::new(200.0, 100.0), 210.0, 210.0, 150.0, 60.0, win);
        assert_eq!(right, Point::new(414.0, 160.0));

        // Near right edge: flip left of parent.
        let flipped = submenu_pos(Point::new(780.0, 400.0), 210.0, 210.0, 150.0, 60.0, win);
        assert_eq!(flipped, Point::new(566.0, 346.0));
    }

    #[test]
    fn strip_markdown_plain_strips_outer_markers_without_mangling_inner() {
        assert_eq!(strip_markdown_plain("**bold**"), "bold");
        assert_eq!(strip_markdown_plain("*italic*"), "italic");
        assert_eq!(strip_markdown_plain("~~old~~"), "old");
        assert_eq!(strip_markdown_plain("==hi=="), "hi");
        assert_eq!(strip_markdown_plain("`code`"), "code");
        assert_eq!(strip_markdown_plain("***both***"), "both");
        assert_eq!(strip_markdown_plain("**a** and **b**"), "**a** and **b**");
        assert_eq!(strip_markdown_plain("plain text"), "plain text");
    }
}
