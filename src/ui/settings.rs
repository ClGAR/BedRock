//! The settings: one long page with a menu beside it, and a search.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::advanced::widget::{Id, Operation, operate, operation};
use iced::border::Radius;
use iced::widget::{
    button, column, container, responsive, row, scrollable, slider, stack, text, text_input, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Padding, Rectangle, Task, Theme, Vector};

use super::cloud;
use super::icons::{self, IconKind};
use super::motion;
use super::theme;
use super::activity::ai_change_row;
use super::extras::{Change, FolderField, PictureUse};
use super::graph_view::GraphStyle;
use super::hotkeys;
use super::options::{Flag, MAX_BACKGROUND_DIM};
use super::space::{Motion, NoteShape};
use super::theme::ThemePreset;
use super::{App, CoreFeature, FontChoice, Message};

pub(super) const SEMIBOLD: Font = Font { weight: iced::font::Weight::Semibold, ..Font::DEFAULT };
pub const NAV_WIDTH: f32 = 216.0;
const CONTENT_MAX_WIDTH: f32 = 960.0;
const PAGE_MAX_WIDTH: f32 = 1760.0;
/// From this width on, the example of the graph is beside the settings it shows.
const TWO_COLUMNS: f32 = 880.0;
/// Settings of the look that the example shows.
const SHOWN_IN_EXAMPLE: usize = 7;
/// A part of the page counts as reached this far below the top.
const READING_LINE: f32 = 130.0;
/// After a click in the menu, the page moves by itself.
const JUMP: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Sync,
    Appearance,
    Editor,
    FilesVault,
    AiMcp,
    Hotkeys,
    Advanced,
    /// Not in the menu. Advanced leads to it.
    Publish,
}

impl SettingsTab {
    /// In the order of the page.
    const ALL: [SettingsTab; 7] = [
        SettingsTab::Sync,
        SettingsTab::Appearance,
        SettingsTab::Editor,
        SettingsTab::FilesVault,
        SettingsTab::AiMcp,
        SettingsTab::Hotkeys,
        SettingsTab::Advanced,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Sync => "Sync",
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Editor => "Writing",
            SettingsTab::FilesVault => "Notes & folders",
            SettingsTab::AiMcp => "Connect your AI",
            SettingsTab::Hotkeys => "Keyboard shortcuts",
            SettingsTab::Advanced => "Advanced",
            SettingsTab::Publish => "Website",
        }
    }

    /// Shown alone, not as a part of the long page.
    pub fn is_own_page(self) -> bool {
        self == SettingsTab::Publish
    }
}

pub fn matches_query(query: &str, section: &str, label: &str, description: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    label.to_ascii_lowercase().contains(&q)
        || description.to_ascii_lowercase().contains(&q)
        || section.to_ascii_lowercase().contains(&q)
}

fn page_id() -> Id {
    Id::new("settings-page")
}

fn part_id(tab: SettingsTab) -> Id {
    Id::from(format!("settings-{tab:?}"))
}

/// Looks up where the parts of the page are.
struct Find {
    ids: Vec<(SettingsTab, Id)>,
    /// Tops of the parts that are there.
    tops: Vec<(SettingsTab, f32)>,
    /// Top of the page and how far it is scrolled.
    page: Option<(f32, f32)>,
    /// The part to move to, or none to find out which one is in sight.
    target: Option<SettingsTab>,
}

impl Find {
    fn new(target: Option<SettingsTab>) -> Self {
        Self { ids: SettingsTab::ALL.map(|tab| (tab, part_id(tab))).into(), tops: Vec::new(), page: None, target }
    }
}

/// The last part that starts above the reading line.
fn part_at(tops: &[(SettingsTab, f32)], line: f32) -> Option<SettingsTab> {
    let above = tops.iter().rev().find(|(_, top)| *top <= line);
    above.or(tops.first()).map(|(tab, _)| *tab)
}

impl Operation<Message> for Find {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if let Some((tab, _)) = self.ids.iter().find(|(_, part)| Some(part) == id) {
            self.tops.push((*tab, bounds.y));
        }
    }

    fn scrollable(&mut self, id: Option<&Id>, _bounds: Rectangle, content: Rectangle, moved: Vector, _state: &mut dyn operation::Scrollable) {
        if id == Some(&page_id()) {
            self.page = Some((content.y, moved.y));
        }
    }

    fn finish(&self) -> operation::Outcome<Message> {
        let Some((start, moved)) = self.page else {
            return operation::Outcome::None;
        };
        let Some(target) = self.target else {
            let seen = part_at(&self.tops, start + moved + READING_LINE);
            return seen.map_or(operation::Outcome::None, |tab| operation::Outcome::Some(Message::SettingsSeen(tab)));
        };
        let Some((_, top)) = self.tops.iter().find(|(tab, _)| *tab == target) else {
            return operation::Outcome::None;
        };
        let offset = operation::scrollable::AbsoluteOffset { x: None, y: Some((top - start - 8.0).max(0.0)) };
        operation::Outcome::Chain(Box::new(operation::scrollable::scroll_to(page_id(), offset)))
    }
}

/// Moves the page to a part of it.
pub fn jump(app: &mut App, tab: SettingsTab) -> Task<Message> {
    app.extra.settings_jump = Some(Instant::now());
    operate(Find::new(Some(tab)))
}

/// Finds out which part is in sight after scrolling.
pub fn look(app: &App) -> Task<Message> {
    if app.extra.settings_jump.is_some_and(|time| time.elapsed() < JUMP) {
        return Task::none();
    }
    operate(Find::new(None))
}

/// The settings: a menu on the left, and one long page to scroll through.
pub fn view_settings(app: &App, p: theme::PaletteTokens) -> Element<'_, Message> {
    let search_box = container(
        row![
            icons::icon(IconKind::Search, 13.0, p.text_quiet),
            text_input("Search settings...", &app.settings_query)
                .on_input(Message::SettingsSearchChanged)
                .padding([6, 4])
                .size(12)
                .style(theme::borderless_input)
                .width(Length::Fill),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .padding([0, 8]),
    )
    .width(Length::Fill)
    .style(theme::search_box_container);

    let query = app.settings_query.trim();
    let is_website = query.is_empty() && app.settings_tab == SettingsTab::Publish;
    let current = if is_website { SettingsTab::Advanced } else { app.settings_tab };
    let chosen = query.is_empty().then(|| SettingsTab::ALL.iter().position(|tab| *tab == current)).flatten();
    let items = column(SettingsTab::ALL.map(|tab| nav_item(tab, query.is_empty() && current == tab, p)));
    let items = scrollable(motion::rail(items, chosen, p.accent, p.border_card)).direction(theme::slim_scrollbar()).style(theme::subtle_scrollable).height(Length::Fill);
    let title = text("Settings").size(20).font(SEMIBOLD).color(p.text_primary);
    let version = text(concat!("BedRock ", env!("CARGO_PKG_VERSION"))).size(11).color(p.text_quiet);
    let menu = container(column![title, search_box, items, version].spacing(18))
        .width(NAV_WIDTH)
        .height(Length::Fill)
        .padding(Padding::from([26, 18]).bottom(12));

    let page = if is_website { view_website(app, p) } else { responsive(move |size| view_page(app, size, p)).into() };
    let close = button(container(icons::icon(IconKind::Close, 14.0, p.text_muted)).center(Length::Fill))
        .width(30)
        .height(30)
        .padding(0)
        .style(theme::ghost_button)
        .on_press(Message::ToggleSettings);
    let close = container(close).align_right(Length::Fill).padding(Padding::from([12, 14]));
    // Always in sight, wherever the page is.
    let notice = (!app.extra.notice.is_empty()).then(|| {
        let notice = container(text(app.extra.notice.as_str()).size(12).color(p.text_primary)).padding([8, 14]).style(theme::floating_popover_container);
        container(notice).center_x(Length::Fill).align_bottom(Length::Fill).padding(18)
    });
    let page = stack![page, close].push(notice).width(Length::Fill).height(Length::Fill);

    let edge = container(Space::new()).width(1).height(Length::Fill).style(theme::pane_edge_container);
    container(row![menu, edge, page]).width(Length::Fill).height(Length::Fill).style(theme::canvas_container).into()
}

fn view_website(app: &App, p: theme::PaletteTokens) -> Element<'_, Message> {
    let back = small_button("Back", Message::SetSettingsTab(SettingsTab::Advanced));
    let title = text(SettingsTab::Publish.label()).size(22).font(SEMIBOLD).color(p.text_primary);
    let page = column![back, title, plain_list(cloud::publish_rows(app, p, ""))].spacing(12).max_width(CONTENT_MAX_WIDTH);
    scrollable(container(page).center_x(Length::Fill).padding(Padding::from([26, 36]).bottom(60)))
        .direction(theme::scrollbar())
        .style(theme::subtle_scrollable)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// All parts below each other, or what fits the search.
fn view_page(app: &App, size: iced::Size, p: theme::PaletteTokens) -> Element<'_, Message> {
    let query = app.settings_query.trim();
    // On a large screen the graph gets the room beside the settings.
    let width = (size.width - 2.0 * 36.0).min(PAGE_MAX_WIDTH);
    let mut page = column![].spacing(44).width(Length::Fill).max_width(PAGE_MAX_WIDTH);
    let mut is_empty = true;
    for tab in SettingsTab::ALL {
        let rows = tab_rows(tab, app, p, query);
        if rows.is_empty() {
            continue;
        }
        is_empty = false;
        let body = if tab == SettingsTab::Appearance && query.is_empty() { view_look(app, rows, width, size.height, p) } else { container(plain_list(rows)).max_width(CONTENT_MAX_WIDTH).into() };
        let title = text(tab.label()).size(22).font(SEMIBOLD).color(p.text_primary);
        page = page.push(container(column![title, body].spacing(8)).id(part_id(tab)).width(Length::Fill));
    }
    if is_empty {
        page = page.push(text("No matching settings").size(13).color(p.text_muted));
    }
    let id = if query.is_empty() { page_id() } else { Id::new("settings-found") };
    scrollable(container(page).center_x(Length::Fill).padding(Padding::from([26, 36]).bottom(60)))
        .id(id)
        .on_scroll(|_| Message::SettingsScrolled)
        .direction(theme::scrollbar())
        .style(theme::subtle_scrollable)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Colors and graph with an example of the graph, on the page itself without a frame.
fn view_look<'a>(app: &'a App, mut rows: Vec<Element<'a, Message>>, width: f32, height: f32, p: theme::PaletteTokens) -> Element<'a, Message> {
    let rest = rows.split_off(rows.len().min(SHOWN_IN_EXAMPLE));
    let caption = text("What it would look like").size(13).color(p.text_muted);
    let example = |height: f32| column![container(caption).center_x(Length::Fill), container(super::brain::example(app, p)).height(height)].spacing(6);
    if width >= TWO_COLUMNS {
        let left = container(plain_list(rows)).width((width * 0.42).clamp(470.0, 600.0));
        let right = container(example((height - 130.0).clamp(460.0, 780.0))).width(Length::Fill);
        column![row![left, right].spacing(20), container(plain_list(rest)).max_width(CONTENT_MAX_WIDTH)].into()
    } else {
        rows.extend(rest);
        column![container(example((height * 0.52).clamp(300.0, 460.0))).padding(Padding::ZERO.top(6)), plain_list(rows)].spacing(4).into()
    }
}

fn nav_item<'a>(tab: SettingsTab, is_active: bool, p: theme::PaletteTokens) -> Element<'a, Message> {
    let label = text(tab.label()).size(13).wrapping(text::Wrapping::None).color(if is_active { p.text_primary } else { p.text_muted });
    button(container(label).center_y(Length::Fill))
        .width(Length::Fill)
        .height(31)
        .padding([0, 16])
        .style(theme::gliding_item(is_active))
        .on_press(Message::SetSettingsTab(tab))
        .into()
}

/// Name and purpose at the top of a page.
pub(super) fn page_header<'a>(title: &'a str, about: &'a str, p: theme::PaletteTokens) -> Element<'a, Message> {
    column![
        text(title).size(20).font(SEMIBOLD).color(p.text_primary),
        text(about).size(12).color(p.text_muted),
    ]
    .spacing(2)
    .into()
}

/// Settings with a thin line below each.
fn plain_list<'a>(rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let mut list = column![].width(Length::Fill);
    for item in rows {
        list = list.push(item).push(container(Space::new()).width(Length::Fill).height(1).style(theme::pane_edge_container));
    }
    list.into()
}

/// Name and purpose, on one line where there is room.
fn words<'a>(label: &'static str, description: &'static str, p: theme::PaletteTokens) -> Element<'a, Message> {
    let words = row![text(label).size(13).color(p.text_primary), text(description).size(12).color(p.text_quiet)];
    words.spacing(10).align_y(Alignment::Center).wrap().vertical_spacing(2).into()
}

pub(super) fn setting_row<'a>(
    label: &'static str,
    description: &'static str,
    p: theme::PaletteTokens,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![
        container(words(label, description, p)).width(Length::Fill),
        control.into(),
    ]
    .spacing(16)
    .align_y(Alignment::Center)
    .padding([13, 0])
    .into()
}

fn option_btn<'a>(label: &'a str, active: bool, msg: Message) -> Element<'a, Message> {
    button(text(label).size(12))
        .on_press(msg)
        .padding([4, 10])
        .style(if active {
            theme::ghost_button_active
        } else {
            theme::ghost_button
        })
        .into()
}

/// Choices of which one is on, side by side.
fn segments<'a>(choices: impl IntoIterator<Item = (&'a str, bool, Message)>, p: theme::PaletteTokens) -> Element<'a, Message> {
    let (mut line, mut chosen) = (row![].spacing(2), None);
    for (at, (label, is_active, message)) in choices.into_iter().enumerate() {
        if is_active {
            chosen = Some(at);
        }
        line = line.push(button(text(label).size(12)).on_press(message).padding([4, 10]).style(theme::gliding_item(is_active)));
    }
    container(motion::glide(line, chosen, p.active, theme::RADIUS_MD)).padding(3).style(theme::choice_groove).into()
}

pub(super) fn toggle_switch<'a>(on: bool, p: theme::PaletteTokens, msg: Message) -> Element<'a, Message> {
    motion::switch(on, p, msg)
}

fn option_row<'a>(
    app: &App,
    flag: Flag,
    label: &'static str,
    description: &'static str,
    p: theme::PaletteTokens,
) -> (&'static str, &'static str, Element<'a, Message>) {
    let on = *app.options.clone().flag(flag);
    let switch = toggle_switch(on, p, Message::Extra(Change::Flag(flag)));
    (label, description, switch)
}

pub(super) fn stepper<'a>(value: String, less: Message, more: Message, p: theme::PaletteTokens) -> Element<'a, Message> {
    let step = |label, message| {
        button(text(label).size(12))
            .on_press(message)
            .padding([4, 10])
            .style(theme::ghost_button)
    };
    row![step("-", less), text(value).size(12).color(p.text_primary), step("+", more)]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

/// Rows that match the search, in the usual label-and-control layout.
fn matching_rows<'a>(
    tab: SettingsTab,
    query: &str,
    p: theme::PaletteTokens,
    rows: Vec<(&'static str, &'static str, Element<'a, Message>)>,
) -> Vec<Element<'a, Message>> {
    rows.into_iter()
        .filter(|(label, description, _)| matches_query(query, tab.label(), label, description))
        .map(|(label, description, control)| setting_row(label, description, p, control))
        .collect()
}

/// A setting whose control needs the full width below its name.
fn wide_row<'a>(
    label: &'static str,
    description: &'static str,
    p: theme::PaletteTokens,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    column![
        words(label, description, p),
        control.into(),
    ]
    .spacing(8)
    .padding([13, 0])
    .into()
}

pub(super) fn small_button<'a>(label: &'a str, message: Message) -> Element<'a, Message> {
    button(text(label).size(12))
        .on_press(message)
        .padding([5, 12])
        .style(theme::outlined_button)
        .into()
}

fn folder_input<'a>(app: &'a App, field: FolderField, hint: &'a str, action: &'a str) -> Element<'a, Message> {
    row![
        text_input(hint, app.extra.typed_folder(field))
            .on_input(move |typed| Message::Extra(Change::FolderTyped(field, typed)))
            .on_submit(Message::Extra(Change::ApplyFolder(field)))
            .padding([5, 8])
            .size(12)
            .width(Length::Fill)
            .style(theme::framed_input),
        small_button(action, Message::Extra(Change::ApplyFolder(field))),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// Text field to add a folder, and the added ones with a remove button.
fn folder_list<'a>(
    app: &'a App,
    field: FolderField,
    folders: &'a [String],
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    let mut list = column![folder_input(app, field, "Folder in this vault", "Add")].spacing(6);
    for folder in folders {
        list = list.push(
            row![
                text(folder.as_str()).size(12).color(p.text_muted).width(Length::Fill),
                button(icons::icon(IconKind::Close, 12.0, p.text_quiet))
                    .on_press(Message::Extra(Change::RemoveFolder(field, folder.clone())))
                    .padding(5)
                    .style(theme::ghost_button),
            ]
            .align_y(Alignment::Center),
        );
    }
    list.into()
}

/// What most people never need, so that it is not in their way.
fn advanced_rows<'a>(app: &'a App, p: theme::PaletteTokens, query: &str) -> Vec<Element<'a, Message>> {
    let mut rows = if query.is_empty() {
        let open = small_button("Open", Message::SetSettingsTab(SettingsTab::Publish));
        vec![setting_row("Website", "Put notes you choose on the internet for everyone.", p, open)]
    } else {
        cloud::publish_rows(app, p, query)
    };
    let part = |feature: CoreFeature, on: bool| toggle_switch(on, p, Message::ToggleCoreFeature(feature));
    let (exe, _) = mcp_program();
    let (exe, vault) = (exe.to_string_lossy().into_owned(), app.vault_root.to_string_lossy().into_owned());
    let command = format!("claude mcp add --scope user bedrock -- \"{exe}\" \"{vault}\"");
    let inside = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let config = format!(
        "{{\n  \"mcpServers\": {{\n    \"bedrock\": {{\n      \"command\": \"{}\",\n      \"args\": [\"{}\"]\n    }}\n  }}\n}}",
        inside(&exe),
        inside(&vault)
    );
    let copy = |label, content| small_button(label, Message::Extra(Change::Copy(content)));
    let windows = row![
        small_button("Add icons", Message::Extra(Change::AddShortcuts)),
        small_button("Turn on links", Message::Extra(Change::AddLinks)),
    ];
    let list = vec![
        option_row(app, Flag::OpenInSource, "Open notes in source mode", "Show raw Markdown instead of the formatted note.", p),
        option_row(app, Flag::LineNumbers, "Line numbers", "Beside the note, in source mode.", p),
        option_row(app, Flag::VimKeys, "Vim keys", "In source mode, for people who know Vim.", p),
        option_row(app, Flag::StackedTabs, "Stacked tabs", "Open notes stand side by side with their names on the edge.", p),
        ("Icon bar", "The narrow bar on the left. Right-click it to choose its icons.", toggle_switch(!app.ribbon_hidden, p, Message::ToggleRibbonHidden)),
        option_row(app, Flag::StatusBar, "Status bar", "Backlinks, words and sync at the bottom.", p),
        option_row(app, Flag::CheckUpdates, "Look for updates", "Asks GitHub now and then for a newer BedRock and shows Update at the top. Nothing about your notes is sent.", p),
        ("Backlinks", "Which notes link to the open one, on the right.", part(CoreFeature::Backlinks, app.feat_backlinks)),
        ("Daily notes", "A note for each day.", part(CoreFeature::DailyNotes, app.feat_daily_notes)),
        ("Board", "Tasks as cards in columns.", part(CoreFeature::Board, app.feat_board)),
        ("Templates", "New notes from the folder templates.", part(CoreFeature::Templates, app.feat_templates)),
        ("Version history", "Keeps older versions of your notes on this computer.", part(CoreFeature::Snapshots, app.feat_snapshots)),
        ("Versions kept", "Older versions stored per note.", versions_kept(app, p)),
        option_row(app, Flag::AiCompact, "Short view for AI", "AI tools get long notes as a short view. This adds a preview and a switch to the note menu. Notes are never changed.", p),
        ("Tour", "Six short steps through BedRock.", small_button("Take the tour", Message::Tour(super::tour::Event::Start))),
        ("Crash file", "Says why BedRock closed by itself. Nothing from your notes is in it and it is never sent.", crash_file(p)),
        (
            "Connect another AI by hand",
            "For tools that BedRock does not find by itself.",
            row![copy("Copy command", command), copy("Copy JSON", config)].spacing(8).into(),
        ),
        ("BedRock in Windows", "Icons in the start menu and on the desktop, and bedrock:// links. The setup file does both by itself.", windows.spacing(8).into()),
    ];
    rows.extend(matching_rows(SettingsTab::Advanced, query, p, list));
    rows
}


/// Small picture of a theme: its page, side bar, text and main colors.
pub(super) fn theme_card<'a>(app: &App, preset: ThemePreset, p: theme::PaletteTokens) -> Element<'a, Message> {
    let look = theme::palette(preset);
    let is_active = app.theme_preset == preset;
    let block = |color: Color, width: f32, height: f32| {
        container(Space::new().width(width).height(height)).style(move |_: &Theme| container::Style {
            background: Some(Background::Color(color)),
            border: Border { radius: Radius::from(2.0), ..Border::default() },
            ..container::Style::default()
        })
    };
    let mut dots = row![block(look.accent, 14.0, 8.0)].spacing(4);
    for color in look.series.into_iter().take(4) {
        dots = dots.push(block(color, 8.0, 8.0));
    }
    let picture = row![
        block(look.surface, 26.0, 46.0),
        column![
            block(look.text_primary, 62.0, 4.0),
            block(look.text_muted, 48.0, 4.0),
            block(look.text_quiet, 54.0, 4.0),
            dots,
        ]
        .spacing(6),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    column![
        button(picture)
            .width(Length::Fill)
            .padding(8)
            .style(theme::choice_card(look, is_active))
            .on_press(Message::SetTheme(preset)),
        text(preset.label())
            .size(11)
            .color(if is_active { p.accent } else { p.text_muted }),
    ]
    .spacing(4)
    .width(Length::FillPortion(1))
    .into()
}

const ACCENTS: [[u8; 3]; 8] = [
    [0x32, 0x91, 0xFF],
    [0x8A, 0x5C, 0xF5],
    [0xE8, 0x5D, 0xA8],
    [0xE5, 0x48, 0x4D],
    [0xF0, 0x8A, 0x3C],
    [0xD9, 0xA9, 0x1C],
    [0x3F, 0xB9, 0x50],
    [0x2B, 0xB8, 0xB0],
];

/// Common Windows fonts that read well in notes.
const NOTE_FONTS: [&str; 6] = ["Segoe UI", "Calibri", "Verdana", "Georgia", "Cambria", "Consolas"];

fn look_rows<'a>(app: &'a App, p: theme::PaletteTokens, query: &str) -> Vec<Element<'a, Message>> {
    let is_shown = |label, description| matches_query(query, SettingsTab::Appearance.label(), label, description);
    let mut rows: Vec<Element<'a, Message>> = Vec::new();

    let (label, description) = ("Theme", "Colors of the whole app and the graph.");
    if is_shown(label, description) {
        let mut cards = column![].spacing(12);
        for line in ThemePreset::ALL.chunks(4) {
            let line = line.iter().map(|preset| theme_card(app, *preset, p));
            cards = cards.push(row(line).spacing(12));
        }
        rows.push(wide_row(label, description, p, cards));
    }

    let (label, description) = ("Accent color", "Links, switches and highlights. Type any color like #7C3AED.");
    if is_shown(label, description) {
        let own = app.options.accent.is_none();
        let mut choices = row![option_btn("Theme's own", own, Message::Extra(Change::Accent(None)))]
            .spacing(4)
            .align_y(Alignment::Center);
        for rgb in ACCENTS {
            let color = theme::customized(app.theme_preset, Some(rgb), false).accent;
            let dot = container(Space::new().width(16).height(16)).style(move |_: &Theme| container::Style {
                background: Some(Background::Color(color)),
                border: Border { radius: Radius::from(8.0), ..Border::default() },
                ..container::Style::default()
            });
            choices = choices.push(
                button(dot)
                    .padding(5)
                    .style(theme::nav_pill_button(app.options.accent == Some(rgb)))
                    .on_press(Message::Extra(Change::Accent(Some(rgb)))),
            );
        }
        choices = choices.push(
            text_input("#7C3AED", &app.extra.accent_typed)
                .on_input(|typed| Message::Extra(Change::AccentTyped(typed)))
                .padding([5, 8])
                .size(12)
                .width(86)
                .style(theme::framed_input),
        );
        rows.push(wide_row(label, description, p, choices));
    }

    let (label, description) = ("Graph style", "How your notes look on Home. Drag to spin.");
    if is_shown(label, description) {
        rows.push(wide_row(label, description, p, graph_styles(app, p)));
    }
    let (label, description) = ("Note shape", "What your notes look like in every graph. In Solar rings, the planets.");
    if is_shown(label, description) {
        let shapes = NoteShape::ALL.map(|shape| (shape.label(), app.options.note_shape == shape, Message::Extra(Change::NoteShape(shape))));
        rows.push(wide_row(label, description, p, segments(shapes, p)));
    }
    let motion = Motion::ALL.map(|motion| (motion.label(), app.options.graph_motion == motion, Message::Extra(Change::GraphMotion(motion))));
    let description = if app.extra.no_animation {
        "Off, because Windows is set to show no animations."
    } else {
        "Calm moves only when you do. Full rests when you leave the window."
    };
    rows.extend(matching_rows(
        SettingsTab::Appearance,
        query,
        p,
        vec![("Graph motion", description, segments(motion, p))],
    ));
    rows.extend(matching_rows(
        SettingsTab::Appearance,
        query,
        p,
        vec![option_row(
            app,
            Flag::GraphFolderColors,
            "Color graph by folder",
            "Right-click a folder to pick its color.",
            p,
        )],
    ));

    let (label, description) = ("Background picture", "Your own picture behind the notes.");
    if is_shown(label, description) {
        let name = app
            .options
            .background
            .as_deref()
            .and_then(|path| path.file_name())
            .map(|name| super::truncate_ellipsis(&name.to_string_lossy(), 30));
        let has_picture = name.is_some();
        let choose = Message::Extra(Change::PickPicture(PictureUse::Background));
        let buttons = row![
            text(name.unwrap_or_else(|| "None".to_string()))
                .size(12)
                .color(p.text_muted)
                .width(Length::Fill),
        ]
        .push(has_picture.then(|| small_button("Remove", Message::Extra(Change::ClearBackground))))
        .push(small_button("Choose…", choose))
        .spacing(8)
        .align_y(Alignment::Center);
        let dimmer = has_picture.then(|| {
            row![
                text("Dimmed").size(12).color(p.text_muted),
                slider(0..=MAX_BACKGROUND_DIM, app.options.background_dim, |dim| {
                    Message::Extra(Change::BackgroundDim(dim))
                })
                .step(5_u8)
                .style(theme::setting_slider),
                text(format!("{}%", app.options.background_dim)).size(12).color(p.text_primary),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
        });
        rows.push(wide_row(label, description, p, column![buttons].push(dimmer).spacing(10)));
    }
    rows.extend(matching_rows(
        SettingsTab::Appearance,
        query,
        p,
        vec![option_row(app, Flag::Covers, "Note covers", "Show the picture in a note's cover property.", p)],
    ));
    rows
}

fn tab_rows<'a>(
    tab: SettingsTab,
    app: &'a App,
    p: theme::PaletteTokens,
    query: &str,
) -> Vec<Element<'a, Message>> {
    match tab {
        SettingsTab::Sync => cloud::sync_rows(app, p, query),
        SettingsTab::Appearance => {
            let mut rows = look_rows(app, p, query);
            rows.extend(appearance_rows(app, p, query));
            rows
        }
        SettingsTab::Editor => editor_rows(app, p, query),
        SettingsTab::FilesVault => files_vault_rows(app, p, query),
        SettingsTab::AiMcp => ai_mcp_rows(app, p, query),
        SettingsTab::Hotkeys => hotkey_rows(app, p, query),
        SettingsTab::Advanced => advanced_rows(app, p, query),
        SettingsTab::Publish => cloud::publish_rows(app, p, query),
    }
}

fn appearance_rows<'a>(
    app: &'a App,
    p: theme::PaletteTokens,
    query: &str,
) -> Vec<Element<'a, Message>> {
    let section = SettingsTab::Appearance.label();
    let zoom = |delta| Message::Extra(Change::Zoom(delta));
    let size = row![small_button("Reset", zoom(0)), stepper(format!("{}%", app.options.zoom), zoom(-1), zoom(1), p)];
    let size = size.spacing(8).align_y(Alignment::Center).into();
    let mut rows = matching_rows(SettingsTab::Appearance, query, p, vec![("Size of the app", "Everything larger or smaller, from 80% to 175%.", size)]);

    if matches_query(
        query,
        section,
        "Font family",
        "For reading and writing.",
    ) {
        let control = segments(
            [
                ("Sans", app.font_choice == FontChoice::Sans, Message::SetFont(FontChoice::Sans)),
                ("Mono", app.font_choice == FontChoice::Mono, Message::SetFont(FontChoice::Mono)),
                ("Serif", app.font_choice == FontChoice::Serif, Message::SetFont(FontChoice::Serif)),
            ],
            p,
        );
        rows.push(setting_row(
            "Font family",
            "For reading and writing.",
            p,
            control,
        ));
    }

    let (label, description) = ("Installed font", "Any font on this computer, by name. Empty uses the choice above.");
    if matches_query(query, section, label, description) {
        let current = app.options.note_font.as_str();
        let buttons = NOTE_FONTS.map(|name| {
            option_btn(name, current == name, Message::Extra(Change::NoteFont(name.to_string())))
        });
        let field = text_input("Font name", current)
            .on_input(|name| Message::Extra(Change::NoteFont(name)))
            .padding([5, 8])
            .size(12)
            .style(theme::framed_input);
        rows.push(wide_row(label, description, p, column![field, row(buttons).spacing(4)].spacing(8)));
    }

    if matches_query(query, section, "Font size", "Range 12px to 26px.") {
        let control = row![
            button(text("-").size(12))
                .on_press(Message::AdjustFontSize(-1))
                .padding([4, 10])
                .style(theme::ghost_button),
            text(format!("{}px", app.font_size))
                .size(12)
                .color(p.text_primary),
            button(text("+").size(12))
                .on_press(Message::AdjustFontSize(1))
                .padding([4, 10])
                .style(theme::ghost_button),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        rows.push(setting_row("Font size", "Range 12px to 26px.", p, control));
    }

    if matches_query(
        query,
        section,
        "Readable line length",
        "Keeps lines short on a wide window.",
    ) {
        let control = toggle_switch(
            app.readable_line_length,
            p,
            Message::ToggleReadableLineLength,
        );
        rows.push(setting_row(
            "Readable line length",
            "Keeps lines short on a wide window.",
            p,
            control,
        ));
    }

    if app.readable_line_length && matches_query(
        query,
        section,
        "Column width",
        "How wide a note gets, in pixels.",
    ) {
        let control = segments(
            [
                ("700", app.column_width == 700, Message::SetColumnWidth(700)),
                ("720", app.column_width == 720, Message::SetColumnWidth(720)),
                ("760", app.column_width == 760, Message::SetColumnWidth(760)),
                ("920", app.column_width == 920, Message::SetColumnWidth(920)),
            ],
            p,
        );
        rows.push(setting_row(
            "Column width",
            "How wide a note gets, in pixels.",
            p,
            control,
        ));
    }

    if matches_query(
        query,
        section,
        "Line height",
        "Room between the lines.",
    ) {
        let control = segments(
            [
                ("1.4", (app.line_height - 1.4).abs() < 0.01, Message::SetLineHeight(1.4)),
                ("1.5", (app.line_height - 1.5).abs() < 0.01, Message::SetLineHeight(1.5)),
                ("1.65", (app.line_height - 1.65).abs() < 0.01, Message::SetLineHeight(1.65)),
            ],
            p,
        );
        rows.push(setting_row(
            "Line height",
            "Room between the lines.",
            p,
            control,
        ));
    }

    rows
}

fn editor_rows<'a>(app: &'a App, p: theme::PaletteTokens, query: &str) -> Vec<Element<'a, Message>> {
    let rows = vec![
        option_row(app, Flag::SmartLists, "Smart lists", "Enter continues bullets, numbers and checkboxes.", p),
        option_row(app, Flag::Spelling, "Check spelling", "Marks wrong words in the line you write. Right-click one for suggestions.", p),
        option_row(app, Flag::AutoPair, "Close brackets and quotes", "Typing ( also adds ), and wraps selected text.", p),
        (
            "Formatting bar",
            "Buttons for bold, lists and code above the note.",
            toggle_switch(app.show_formatting_bar, p, Message::ToggleFormattingBar),
        ),
    ];
    matching_rows(SettingsTab::Editor, query, p, rows)
}

fn files_vault_rows<'a>(
    app: &'a App,
    p: theme::PaletteTokens,
    query: &str,
) -> Vec<Element<'a, Message>> {
    let section = SettingsTab::FilesVault.label();
    let mut rows = Vec::new();

    let (label, description) = ("Your notes are here", "A normal folder on this computer. Choose another one to open or make another vault.");
    if matches_query(query, section, label, description) {
        let path = text(app.vault_root.to_string_lossy().into_owned()).size(12).color(p.text_muted).width(Length::Fill);
        let path = row![path, small_button("Choose another…", Message::PickVault)].spacing(8).align_y(Alignment::Center);
        rows.push(wide_row(label, description, p, path));
    }

    let is_shown = |label, description| matches_query(query, section, label, description);
    let (label, description) = ("Backup", "Copies all your notes to a folder you choose, like one on a USB drive.");
    if is_shown(label, description) {
        let is_busy = app.extra.is_backing_up;
        let label_of = if is_busy { "Working…" } else { "Make a backup…" };
        let button = button(text(label_of).size(12)).padding([5, 12]).style(theme::outlined_button);
        rows.push(setting_row(label, description, p, button.on_press_maybe((!is_busy).then_some(Message::Extra(Change::Backup)))));
    }
    let (label, description) = ("Automatic backup", "Once a day, when something changed. Keeps the last 7 and one for each of the 3 months before.");
    if is_shown(label, description) {
        rows.push(wide_row(label, description, p, super::backups::view(app, p)));
    }
    let (label, description) = ("Deleted notes", "The latest ones. Each comes back where it was.");
    if is_shown(label, description) {
        let mut list = column![].spacing(4);
        if app.extra.deleted.is_empty() {
            list = list.push(text("None").size(12).color(p.text_quiet));
        }
        for note in &app.extra.deleted {
            list = list.push(
                row![
                    text(super::activity::short_time(note.unix_secs)).size(12).color(p.text_quiet).width(84),
                    text(note.path.as_str()).size(12).color(p.text_primary).width(Length::Fill),
                    small_button("Bring back", Message::Extra(Change::BringBack(note.path.clone()))),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        rows.push(wide_row(label, description, p, list));
    }
    let (label, description) = ("Folder for new notes", "Where Ctrl+N puts notes. Empty means the vault itself.");
    if is_shown(label, description) {
        rows.push(wide_row(label, description, p, folder_input(app, FolderField::NewNotes, "Vault", "Save")));
    }
    let (label, description) = ("Folder for daily notes", "Also used by connected AI tools.");
    if is_shown(label, description) {
        rows.push(wide_row(label, description, p, folder_input(app, FolderField::Daily, "daily", "Save")));
    }
    rows.extend(matching_rows(
        SettingsTab::FilesVault,
        query,
        p,
        vec![
            (
                "Organize automatically",
                "Loose notes and text files go to the folder of their category. Never the one you have open.",
                toggle_switch(app.vault_config.auto_organize, p, Message::Categories(super::categories::Event::Automatic(!app.vault_config.auto_organize))),
            ),
            option_row(app, Flag::UpdateLinks, "Update links", "When you rename or move a note, links to it follow.", p),
            option_row(app, Flag::RecycleBin, "Delete to Recycle Bin", "Off deletes files for good. A snapshot is kept either way.", p),
        ],
    ));
    let (label, description) = ("Hidden folders", "Not shown in the sidebar, search or graph. The files stay.");
    if is_shown(label, description) {
        let list = folder_list(app, FolderField::Excluded, &app.vault_config.excluded, p);
        rows.push(wide_row(label, description, p, list));
    }

    rows
}

fn crash_file<'a>(p: theme::PaletteTokens) -> Element<'a, Message> {
    match crate::crash::file() {
        Some(file) => small_button("Show", Message::Backups(super::backups::Event::Show(file))),
        None => text("No crashes").size(12).color(p.text_quiet).into(),
    }
}

fn versions_kept<'a>(app: &App, p: theme::PaletteTokens) -> Element<'a, Message> {
    let choices = [("10", 10), ("20", 20), ("50", 50), ("100", 100)];
    segments(choices.map(|(label, count)| (label, app.vault_config.snapshots_kept == count, Message::Extra(Change::SnapshotsKept(count)))), p)
}

fn graph_styles<'a>(app: &App, p: theme::PaletteTokens) -> Element<'a, Message> {
    segments(GraphStyle::ALL.map(|style| (style.label(), app.options.graph_style == style, Message::Extra(Change::GraphStyle(style)))), p)
}

fn hotkey_rows<'a>(app: &'a App, p: theme::PaletteTokens, query: &str) -> Vec<Element<'a, Message>> {
    let mut rows = Vec::new();
    let intro = "Click a shortcut, then press the new keys. Esc cancels.";
    if query.is_empty() {
        let reset = hotkeys::has_custom()
            .then(|| small_button("Reset all", Message::Extra(Change::ResetHotkeys)));
        rows.push(
            row![text(intro).size(12).color(p.text_muted).width(Length::Fill)]
                .push(reset)
                .align_y(Alignment::Center)
                .padding([9, 0])
                .into(),
        );
    }
    for (action, name, ..) in hotkeys::ACTIONS {
        let keys = hotkeys::display(&hotkeys::current(action));
        if !matches_query(query, SettingsTab::Hotkeys.label(), name, &keys) {
            continue;
        }
        let is_recording = app.extra.recording == Some(action);
        let shown = if is_recording { "Press keys…".to_string() } else { keys };
        rows.push(
            row![
                text(name).size(13).color(p.text_primary).width(Length::Fill),
                button(text(shown).size(11).font(Font::MONOSPACE))
                    .padding([4, 10])
                    .style(if is_recording {
                        theme::ghost_button_active
                    } else {
                        theme::ghost_button
                    })
                    .on_press(Message::Extra(Change::RecordHotkey(action))),
            ]
            .padding([5, 0])
            .align_y(Alignment::Center)
            .into(),
        );
    }
    rows
}

/// The program AI tools start, and whether it is there.
fn mcp_program() -> (PathBuf, bool) {
    let candidate = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("bedrock-mcp.exe")))
        .unwrap_or_else(|| PathBuf::from("bedrock-mcp.exe"));
    let exists = candidate.is_file();
    (candidate, exists)
}

fn ai_mcp_rows<'a>(
    app: &'a App,
    p: theme::PaletteTokens,
    query: &str,
) -> Vec<Element<'a, Message>> {
    let section = SettingsTab::AiMcp.label();
    let mut rows = if query.is_empty() { super::connect::rows(app, p) } else { Vec::new() };
    if query.is_empty() && !mcp_program().1 {
        let missing = "bedrock-mcp.exe is missing beside BedRock, so AI tools cannot connect.";
        rows.push(container(text(missing).size(12).color(p.danger)).padding([10, 0]).into());
    }
    rows.extend(matching_rows(
        SettingsTab::AiMcp,
        query,
        p,
        vec![
            (
                "Read-only for AI",
                "AI tools can read and search, but not change any note.",
                toggle_switch(app.vault_config.ai_read_only, p, Message::Extra(Change::AiReadOnly)),
            ),
        ],
    ));
    let (label, description) = ("Folders hidden from AI", "AI tools can neither see nor change these.");
    if matches_query(query, section, label, description) {
        let list = folder_list(app, FolderField::AiBlocked, &app.vault_config.ai_blocked, p);
        rows.push(wide_row(label, description, p, list));
    }
    let (label, description) = ("Changes made by AI", "The latest ones. Undo with Version history in a note's menu.");
    if matches_query(query, section, label, description) {
        let mut list = column![].spacing(6);
        if app.extra.recent_ai.is_empty() {
            list = list.push(text("None yet").size(12).color(p.text_muted));
        }
        for change in &app.extra.recent_ai {
            list = list.push(ai_change_row(change, p));
        }
        rows.push(wide_row(label, description, p, list));
    }

    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_has_settings() {
        let app = super::super::tests::test_app("");
        for tab in SettingsTab::ALL {
            assert!(!tab_rows(tab, &app, theme::current(), "").is_empty(), "{tab:?}");
        }
        assert!(tab_rows(SettingsTab::Appearance, &app, theme::current(), "").len() > SHOWN_IN_EXAMPLE);
    }

    #[test]
    fn the_website_has_its_own_page() {
        use super::super::update;
        let mut app = super::super::tests::test_app("# A");
        let _ = update(&mut app, Message::OpenSettingsAt(SettingsTab::Publish));
        let _ = super::super::view(&app);
        let _ = update(&mut app, Message::SettingsSeen(SettingsTab::Editor));
        assert!(app.settings_tab == SettingsTab::Publish, "scrolling does not leave it");
        for query in ["website", "vim", "snapshots", "zoom"] {
            app.settings_query = query.to_string();
            let _ = super::super::view(&app);
        }
        let found = |query: &str| SettingsTab::ALL.iter().map(|tab| tab_rows(*tab, &app, theme::current(), query).len()).sum::<usize>();
        assert!(found("publish") == 1 && found("vim") == 1 && found("google") == 1);
    }

    #[test]
    fn the_part_at_the_reading_line_is_marked() {
        let tops = [(SettingsTab::Sync, 30.0), (SettingsTab::Appearance, 400.0), (SettingsTab::Editor, 900.0)];
        assert_eq!(part_at(&tops, 0.0), Some(SettingsTab::Sync));
        assert_eq!(part_at(&tops, 399.0), Some(SettingsTab::Sync));
        assert_eq!(part_at(&tops, 400.0), Some(SettingsTab::Appearance));
        assert_eq!(part_at(&tops, 5_000.0), Some(SettingsTab::Editor));
        assert_eq!(part_at(&[], 5.0), None);
    }

    #[test]
    fn going_somewhere_leaves_the_settings() {
        use super::super::{ViewMode, update};
        let mut app = super::super::tests::test_app("# A");
        app.sidebar_open = true;
        let _ = update(&mut app, Message::ToggleSettings);
        let _ = super::super::view(&app);
        let _ = update(&mut app, Message::SettingsSeen(SettingsTab::Editor));
        assert!(app.settings_open && app.settings_tab == SettingsTab::Editor);
        let _ = update(&mut app, Message::GoHome);
        assert!(!app.settings_open && app.mode == ViewMode::Home);
        assert!(app.sidebar_open);
    }

    #[test]
    fn settings_query_matches_case_insensitively() {
        assert!(matches_query("", "Appearance", "Theme", "Switch palettes"));
        assert!(matches_query("   ", "Appearance", "Theme", "Switch palettes"));
        assert!(matches_query("THEME", "Appearance", "Theme", "Switch palettes"));
        assert!(matches_query("palettes", "Appearance", "Theme", "Switch palettes"));
        assert!(matches_query("appear", "Appearance", "Theme", "Switch palettes"));
        assert!(!matches_query("zzzz_no_match", "Appearance", "Theme", "Switch palettes"));
    }
}
