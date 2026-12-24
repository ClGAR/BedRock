//! Vercel Black iced 0.14 3-pane user interface.

pub mod activity;
pub mod base;
pub mod blocks;
pub mod cards;
pub mod categories;
pub mod cloud;
mod compact;
mod composer;
pub mod launch;
mod layouts;
mod recorder;
mod slides;
mod stacks;
mod vim;
pub mod connect;
pub mod code;
pub mod context_menu;
pub mod data;
mod dialog;
pub mod diagram;
pub mod extras;
pub mod file_menu;
pub mod finder;
pub mod folders;
pub mod gallery;
pub mod brain;
pub mod graph_styles;
pub mod graph_view;
pub mod hotkeys;
pub mod home;
pub mod icons;
pub mod links;
pub mod loading;
pub mod long_list;
pub mod math;
pub mod motion;
pub mod note_text;
pub mod options;
pub mod picture;
pub mod platform;
pub mod spell;
pub mod split;
pub mod viewer;
pub mod previews;
pub mod quick;
mod quiet;
mod backups;
pub mod preview;
pub mod settings;
mod organizer;
mod skill_goals;
mod skills_hub;
mod tags;
pub mod space;
pub mod table;
pub mod theme;
pub mod updates;
mod tour;
pub mod welcome;
pub mod wrap;

use std::collections::{BTreeMap, HashSet};
use std::hash::{DefaultHasher, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use iced::widget::{
    button, canvas, column, container, mouse_area, operation, row, scrollable, stack, text,
    text_editor, text_input, tooltip, Id, Space,
};
use iced::{
    mouse, Alignment, Background, Border, Color, Element, Event, Font, Length, Padding, Point,
    Rectangle, Renderer, Size, Subscription, Task, Theme,
};

use extras::{Change, Extra};
use hotkeys::{Action, with_keys};
use icons::IconKind;
use options::Options;
use tooltip::Position;

use self::note_text::NoteText;
use crate::frontmatter;
use crate::graph::{self, KnowledgeGraph};
use crate::merge;
use crate::kanban::{self, Board};
use crate::search;
use crate::snapshots;
use crate::templates;
pub use crate::templates::{format_utc_date_from_unix_secs, today_date};
use crate::vault;
use crate::vault_config::{self, VaultConfig};

const RIBBON_WIDTH: f32 = 40.0;
const RIBBON_MENU_WIDTH: f32 = 228.0;
const RIBBON_MENU_HEIGHT: f32 = 188.0;
const DEFAULT_WINDOW_WIDTH: f32 = 1280.0;
const DEFAULT_WINDOW_HEIGHT: f32 = 800.0;
const DEFAULT_LEFT_SIDEBAR_WIDTH: f32 = 248.0;
const MIN_LEFT_SIDEBAR_WIDTH: f32 = 180.0;
const MAX_LEFT_SIDEBAR_WIDTH: f32 = 480.0;
const DEFAULT_RIGHT_SIDEBAR_WIDTH: f32 = 256.0;
const MIN_RIGHT_SIDEBAR_WIDTH: f32 = 200.0;
const MAX_RIGHT_SIDEBAR_WIDTH: f32 = 480.0;
const SPLITTER_HIT_WIDTH: f32 = 6.0;
const TAB_BAR_HEIGHT: f32 = 38.0;
const TAB_MIN_WIDTH: f32 = 140.0;
const TAB_MAX_WIDTH: f32 = 210.0;
const WINDOW_CTRL_WIDTH: f32 = 40.0;
const DRAG_ROOM: f32 = 48.0;
const RESIZE_EDGE_PX: f32 = 4.0;
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(350);
const HEADER_HEIGHT: f32 = 36.0;
const STATUS_HEIGHT: f32 = 24.0;
const MAX_NAV_HISTORY: usize = 50;
const HINT_DELAY: Duration = Duration::from_millis(350);
const KANBAN_COL_WIDTH: f32 = 280.0;
const BEDROCK_ICON_64_RGBA: &[u8] = include_bytes!("../../assets/bedrock-64.rgba");
const HOME_ICON_SRC_DIM: usize = 64;
const HOME_ICON_GRID: usize = 22;

const STARTER_WELCOME: &str = "\
# BedRock

Pure-Rust local-first Markdown knowledge base.

Try clicking [[Projects]] or tagging notes with #bedrock #rust.

## Todo
- [ ] Write your first note
- [ ] Try switching between Editor and Kanban

## Done
- [x] Launch BedRock
";

const STARTER_PROJECTS: &str = "\
# Projects

#projects

## Backlog
- [ ] Organize ideas
";

pub const MIN_FONT_SIZE: u16 = 12;
pub const MAX_FONT_SIZE: u16 = 26;
pub const DEFAULT_FONT_SIZE: u16 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontChoice {
    Sans,
    Mono,
    Serif,
}

impl FontChoice {
    pub fn to_font(self) -> Font {
        match self {
            FontChoice::Sans => Font::DEFAULT,
            FontChoice::Mono => Font::MONOSPACE,
            FontChoice::Serif => Font::with_name("Georgia"),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            FontChoice::Sans => "sans",
            FontChoice::Mono => "mono",
            FontChoice::Serif => "serif",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatAction {
    Bold,
    Italic,
    CycleHeading,
    Bullet,
    Task,
    Code,
}

pub fn clamp_font_size(size: u16) -> u16 {
    size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreFeature {
    Backlinks,
    Board,
    DailyNotes,
    Snapshots,
    Templates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RibbonItem {
    Board,
    Daily,
    Templates,
}

pub fn clamp_popup_pos(pos: Point, popup_w: f32, popup_h: f32, win: Size) -> Point {
    let max_x = (win.width - popup_w - 4.0).max(4.0);
    let max_y = (win.height - popup_h - 4.0).max(4.0);
    Point::new(pos.x.clamp(4.0, max_x), pos.y.clamp(4.0, max_y))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitterSide {
    Left,
    Right,
}

pub fn clamp_left_sidebar_width(w: f32) -> f32 {
    if !w.is_finite() {
        return DEFAULT_LEFT_SIDEBAR_WIDTH;
    }
    w.clamp(MIN_LEFT_SIDEBAR_WIDTH, MAX_LEFT_SIDEBAR_WIDTH)
}

pub fn clamp_right_sidebar_width(w: f32) -> f32 {
    if !w.is_finite() {
        return DEFAULT_RIGHT_SIDEBAR_WIDTH;
    }
    w.clamp(MIN_RIGHT_SIDEBAR_WIDTH, MAX_RIGHT_SIDEBAR_WIDTH)
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppPrefs {
    pub font_choice: FontChoice,
    pub font_size: u16,
    pub readable_line_length: bool,
    pub column_width: u16,
    pub line_height: f32,
    pub show_formatting_bar: bool,
    pub theme_preset: theme::ThemePreset,
    pub feat_backlinks: bool,
    pub feat_board: bool,
    pub feat_daily_notes: bool,
    pub feat_snapshots: bool,
    pub feat_templates: bool,
    pub ribbon_hidden: bool,
    pub ribbon_show_board: bool,
    pub ribbon_show_daily: bool,
    pub ribbon_show_templates: bool,
    pub left_sidebar_width: f32,
    pub right_sidebar_width: f32,
    pub options: Options,
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            font_choice: FontChoice::Sans,
            font_size: DEFAULT_FONT_SIZE,
            readable_line_length: true,
            column_width: 720,
            line_height: 1.5,
            show_formatting_bar: false,
            theme_preset: theme::ThemePreset::VercelBlack,
            feat_backlinks: true,
            feat_board: true,
            feat_daily_notes: true,
            feat_snapshots: true,
            feat_templates: true,
            ribbon_hidden: false,
            ribbon_show_board: true,
            ribbon_show_daily: true,
            ribbon_show_templates: false,
            left_sidebar_width: DEFAULT_LEFT_SIDEBAR_WIDTH,
            right_sidebar_width: DEFAULT_RIGHT_SIDEBAR_WIDTH,
            options: Options::default(),
        }
    }
}

pub fn validate_column_width(width: u16) -> u16 {
    match width {
        700 | 720 | 760 | 920 => width,
        _ => 720,
    }
}

pub fn validate_line_height(height: f32) -> f32 {
    if (height - 1.4).abs() < 0.01 {
        1.4
    } else if (height - 1.5).abs() < 0.01 {
        1.5
    } else if (height - 1.65).abs() < 0.01 {
        1.65
    } else {
        1.5
    }
}

pub fn parse_app_prefs(raw: &str) -> AppPrefs {
    let mut prefs = AppPrefs::default();
    for line in raw.lines() {
        let trimmed = line.trim();
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim();
        match key.as_str() {
            "font" => match val.to_ascii_lowercase().as_str() {
                "sans" => prefs.font_choice = FontChoice::Sans,
                "mono" => prefs.font_choice = FontChoice::Mono,
                "serif" => prefs.font_choice = FontChoice::Serif,
                _ => {}
            },
            "size" => {
                if let Ok(parsed) = val.parse::<u16>() {
                    prefs.font_size = clamp_font_size(parsed);
                }
            }
            "readable_line_length" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.readable_line_length = true,
                "false" => prefs.readable_line_length = false,
                _ => {}
            },
            "column_width" => {
                if let Ok(parsed) = val.parse::<u16>() {
                    prefs.column_width = validate_column_width(parsed);
                }
            }
            "line_height" => {
                if let Ok(parsed) = val.parse::<f32>() {
                    prefs.line_height = validate_line_height(parsed);
                }
            }
            "show_formatting_bar" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.show_formatting_bar = true,
                "false" => prefs.show_formatting_bar = false,
                _ => {}
            },
            "theme" => {
                prefs.theme_preset = theme::ThemePreset::from_str(val);
            }
            "feat_backlinks" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.feat_backlinks = true,
                "false" => prefs.feat_backlinks = false,
                _ => {}
            },
            "feat_board" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.feat_board = true,
                "false" => prefs.feat_board = false,
                _ => {}
            },
            "feat_daily_notes" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.feat_daily_notes = true,
                "false" => prefs.feat_daily_notes = false,
                _ => {}
            },
            "feat_snapshots" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.feat_snapshots = true,
                "false" => prefs.feat_snapshots = false,
                _ => {}
            },
            "feat_templates" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.feat_templates = true,
                "false" => prefs.feat_templates = false,
                _ => {}
            },
            "ribbon_hidden" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.ribbon_hidden = true,
                "false" => prefs.ribbon_hidden = false,
                _ => {}
            },
            "ribbon_show_board" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.ribbon_show_board = true,
                "false" => prefs.ribbon_show_board = false,
                _ => {}
            },
            "ribbon_show_daily" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.ribbon_show_daily = true,
                "false" => prefs.ribbon_show_daily = false,
                _ => {}
            },
            "ribbon_show_templates" => match val.to_ascii_lowercase().as_str() {
                "true" => prefs.ribbon_show_templates = true,
                "false" => prefs.ribbon_show_templates = false,
                _ => {}
            },
            "left_sidebar_width" => {
                if let Ok(parsed) = val.parse::<f32>() {
                    prefs.left_sidebar_width = clamp_left_sidebar_width(parsed);
                }
            }
            "right_sidebar_width" => {
                if let Ok(parsed) = val.parse::<f32>() {
                    prefs.right_sidebar_width = clamp_right_sidebar_width(parsed);
                }
            }
            _ => prefs.options.read(&key, val),
        }
    }
    prefs
}

pub fn serialize_app_prefs(prefs: &AppPrefs) -> String {
    let line_height = validate_line_height(prefs.line_height);
    let lh_str = if (line_height - 1.4).abs() < 0.01 {
        "1.4"
    } else if (line_height - 1.65).abs() < 0.01 {
        "1.65"
    } else {
        "1.5"
    };
    format!(
        "font={}\nsize={}\nreadable_line_length={}\ncolumn_width={}\nline_height={}\nshow_formatting_bar={}\ntheme={}\nfeat_backlinks={}\nfeat_board={}\nfeat_daily_notes={}\nfeat_snapshots={}\nfeat_templates={}\nribbon_hidden={}\nribbon_show_board={}\nribbon_show_daily={}\nribbon_show_templates={}\nleft_sidebar_width={}\nright_sidebar_width={}\n{}",
        prefs.font_choice.as_str(),
        clamp_font_size(prefs.font_size),
        prefs.readable_line_length,
        validate_column_width(prefs.column_width),
        lh_str,
        prefs.show_formatting_bar,
        prefs.theme_preset.as_str(),
        prefs.feat_backlinks,
        prefs.feat_board,
        prefs.feat_daily_notes,
        prefs.feat_snapshots,
        prefs.feat_templates,
        prefs.ribbon_hidden,
        prefs.ribbon_show_board,
        prefs.ribbon_show_daily,
        prefs.ribbon_show_templates,
        clamp_left_sidebar_width(prefs.left_sidebar_width),
        clamp_right_sidebar_width(prefs.right_sidebar_width),
        prefs.options.serialize(),
    )
}

pub fn parse_prefs(raw: &str) -> (FontChoice, u16) {
    let prefs = parse_app_prefs(raw);
    (prefs.font_choice, prefs.font_size)
}

pub fn serialize_prefs(font: FontChoice, size: u16) -> String {
    format!("font={}\nsize={}\n", font.as_str(), clamp_font_size(size))
}

pub fn cycle_heading_line(line: &str) -> String {
    if let Some(rest) = line.strip_prefix("### ") {
        rest.to_string()
    } else if let Some(rest) = line.strip_prefix("## ") {
        format!("### {rest}")
    } else if let Some(rest) = line.strip_prefix("# ") {
        format!("## {rest}")
    } else {
        format!("# {line}")
    }
}

pub fn apply_format_to_line(line: &str, action: FormatAction) -> String {
    match action {
        FormatAction::CycleHeading => cycle_heading_line(line),
        FormatAction::Bold => {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                "**bold**".to_string()
            } else {
                format!("**{trimmed}**")
            }
        }
        FormatAction::Italic => {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                "*italic*".to_string()
            } else {
                format!("*{trimmed}*")
            }
        }
        FormatAction::Bullet => {
            if let Some(rest) = line.strip_prefix("- ") {
                rest.to_string()
            } else {
                format!("- {line}")
            }
        }
        FormatAction::Task => {
            if let Some(rest) = line.strip_prefix("- [ ] ") {
                rest.to_string()
            } else {
                format!("- [ ] {line}")
            }
        }
        FormatAction::Code => {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                "`code`".to_string()
            } else {
                format!("`{trimmed}`")
            }
        }
    }
}

fn apply_format_to_text(text: &str, cursor_line: usize, action: FormatAction) -> String {
    let trailing_newline = text.ends_with('\n');
    let mut lines: Vec<String> = text.lines().map(ToOwned::to_owned).collect();
    if lines.is_empty() {
        return apply_format_to_line("", action);
    }
    let target_idx = if cursor_line < lines.len() {
        cursor_line
    } else {
        lines
            .iter()
            .rposition(|l| !l.trim().is_empty())
            .unwrap_or(lines.len() - 1)
    };
    lines[target_idx] = apply_format_to_line(&lines[target_idx], action);
    let mut out = lines.join("\n");
    if trailing_newline {
        out.push('\n');
    }
    out
}

/// Dragging a file or folder in the sidebar.
#[derive(Debug, Clone)]
pub enum DragEvent {
    Start(PathBuf),
    /// The mouse is over this folder, or over a file in it.
    Over(PathBuf),
    Drop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Note,
    Kanban,
    /// A picture, base or canvas.
    File,
    /// The dashboard.
    Home,
    /// Skills for the AI.
    Skills,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Files,
    Search,
    Categories,
    Tags,
    Bookmarks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    Backlinks,
    Links,
    Tags,
    Properties,
    Outline,
    Footnotes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteSubmode {
    Templates,
    Snapshots,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeEntry {
    Dir {
        path: PathBuf,
        name: String,
        depth: usize,
        collapsed: bool,
    },
    Note {
        path: PathBuf,
        label: String,
        depth: usize,
    },
    Asset {
        name: String,
        path: PathBuf,
        kind: vault::AssetKind,
        depth: usize,
    },
}

pub const MAX_UNDO: usize = 100;
const DISK_DEBOUNCE: Duration = Duration::from_millis(400);

#[derive(Debug, Default, Clone)]
pub struct UndoHistory {
    undo: Vec<String>,
    redo: Vec<String>,
}

impl UndoHistory {
    pub fn push(&mut self, snapshot: String) {
        if self.undo.last().is_some_and(|last| last == &snapshot) {
            return;
        }
        if self.undo.len() >= MAX_UNDO {
            let overflow = self.undo.len() + 1 - MAX_UNDO;
            self.undo.drain(0..overflow);
        }
        self.undo.push(snapshot);
        self.redo.clear();
    }

    pub fn undo(&mut self, current: &str) -> Option<String> {
        let prev = self.undo.pop()?;
        self.redo.push(current.to_string());
        Some(prev)
    }

    pub fn redo(&mut self, current: &str) -> Option<String> {
        let next = self.redo.pop()?;
        self.undo.push(current.to_string());
        Some(next)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

pub fn should_flush_disk(dirty_since: Option<Instant>, now: Instant) -> bool {
    dirty_since.is_some_and(|t| now.saturating_duration_since(t) >= DISK_DEBOUNCE)
}

pub fn is_double_click(prev: Option<Instant>, now: Instant) -> bool {
    prev.is_some_and(|t| now.saturating_duration_since(t) < DOUBLE_CLICK_WINDOW)
}

#[derive(Debug, Clone)]
pub enum Message {
    SelectNote(PathBuf),
    SwitchTab(usize),
    CloseTab(usize),
    CloseActiveTab,
    ReopenTab,
    CycleTab,
    NavBack,
    NavForward,
    RevealFolder(PathBuf),
    EditorAction(text_editor::Action),
    SaveNote,
    Undo,
    Redo,
    ToggleRawMode,
    EditBlock(usize),
    /// Block, row and column of a table cell.
    EditCell(usize, usize, usize),
    MoveCell(table::CellMove),
    EditTable(table::TableEdit),
    BlockCodeAction(text_editor::Action),
    BlockSubmit(usize),
    CommitBlockEdit,
    /// The mouse was pressed beside or below the text.
    PressPage,
    /// Writes on at the end of the note.
    WriteBelow,
    ToggleBlockCheck(usize),
    DeleteEmptyBlock,
    SetFont(FontChoice),
    SetTheme(theme::ThemePreset),
    AdjustFontSize(i16),
    ToggleSettings,
    SetSettingsTab(settings::SettingsTab),
    /// The settings page moved.
    SettingsScrolled,
    /// This part of the settings is in sight.
    SettingsSeen(settings::SettingsTab),
    SettingsSearchChanged(String),
    ToggleCoreFeature(CoreFeature),
    ToggleReadableLineLength,
    SetColumnWidth(u16),
    SetLineHeight(f32),
    ToggleFormattingBar,
    ApplyFormat(FormatAction),
    WindowCloseRequested(iced::window::Id),
    /// Installs the newer version if needed, closes this one and starts that.
    Update,
    Updates(updates::Event),
    Backups(backups::Event),
    TitlebarPress,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    WindowCloseHover(bool),
    WindowDragResize(iced::window::Direction),
    SetMode(ViewMode),
    ToggleBoard,
    ToggleEditMode,
    EnterEditMode,
    ExitEditMode,
    FocusSearch,
    FocusNewNote,
    StartCreateNote,
    CancelCreateNote,
    OpenDailyNote,
    ToggleVaultSwitcher,
    CloseVaultSwitcher,
    VaultFooterHover(bool),
    ToggleManageVaults,
    OpenRecentVault(PathBuf),
    RemoveRecentVault(PathBuf),
    ToggleMenu,
    ToggleInspector,
    SetInspectorTab(InspectorTab),
    ToggleInspectorShowContext,
    ToggleInspectorExpandAll,
    ToggleInspectorSortDesc,
    ToggleInspectorFilter,
    InspectorFilterChanged(String),
    ToggleLinkedSection,
    ToggleUnlinkedSection,
    OpenBacklinksInspector,
    ToggleOpenTabsMenu,
    CloseOpenTabsMenu,
    SetSidebarTab(SidebarTab),
    ToggleSidebar,
    SplitterHover(Option<SplitterSide>),
    SplitterPress(SplitterSide),
    SplitterRelease,
    GoHome,
    /// The Skills Hub, or one of its goals.
    OpenSkills(Option<usize>),
    OpenHomeNote,
    CursorMoved(Point),
    WindowResized(Size),
    Extra(Change),
    /// The vault it belongs to, and what was counted.
    ActivityLoaded(PathBuf, activity::Activity),
    OpenRibbonMenu,
    CloseRibbonMenu,
    OpenEditorContextMenu(Option<usize>),
    CloseEditorContextMenu,
    SetContextSubmenu(Option<context_menu::ContextSubmenu>),
    ContextMenuAction(context_menu::ContextAction),
    ClipboardPaste {
        text: Option<String>,
        plain: bool,
    },
    ToggleRibbonHidden,
    ToggleRibbonItem(RibbonItem),
    ToggleCreateFolder,
    NewFolderInputChanged(String),
    SubmitNewFolder,
    CollapseAllFolders,
    OpenExternalAsset(PathBuf),
    DismissTransient,
    JumpToBlock(usize),
    PropKeyChanged(String),
    PropValChanged(String),
    AddProperty,
    RemoveProperty(String),
    TogglePropsCollapsed,
    SetPropertyValue(String, String),
    InlineTagInputChanged(String),
    AddInlineTag,
    StartAddPropertyInline,
    CancelAddPropertyInline,
    InlinePropKeyChanged(String),
    InlinePropValChanged(String),
    AddInlineProperty,
    RemoveTagPill(String),
    RemoveListPropertyItem(String, String),
    ToggleBookmark,
    ClosePalette,
    PaletteQueryChanged(String),
    OpenTemplatesPalette,
    OpenSnapshotsPalette,
    OpenVersionHistory,
    CloseVersionHistory,
    ApplyTemplate(PathBuf),
    RestoreSnapshot(String),
    VaultInputChanged(String),
    SwitchVault,
    /// Asks Windows for a folder and opens it as the vault.
    PickVault,
    PickedVault(Option<PathBuf>),
    TogglePreviewTask(usize),
    ToggleDir(PathBuf),
    StartRename,
    CancelRename,
    RenameInputChanged(String),
    ConfirmRename,
    StartMoveNote,
    CancelMoveNote,
    MoveTargetInputChanged(String),
    ConfirmMoveNote,
    CopyNotePath,
    ShowInExplorer,
    ShowFootnotes,
    RevealInNavigation,
    OpenFindReplace,
    CloseFindReplace,
    FindQueryChanged(String),
    ReplaceQueryChanged(String),
    FindReplaceNext,
    FindReplaceAll,
    RequestDelete,
    CancelDelete,
    ConfirmDelete,
    SearchChanged(String),
    /// Adds a filter to the search field.
    SearchFilter(&'static str),
    Search(finder::Event),
    File(file_menu::Event),
    NewNoteNameChanged(String),
    CreateNote,
    OpenWikilink(String),
    /// The target of a Markdown link or an address.
    OpenLink(String),
    Gallery(gallery::Event),
    Preview(previews::Event),
    Loading(loading::Event),
    Layouts(layouts::Event),
    Composer(composer::Event),
    Slides(slides::Event),
    Recorder(recorder::Event),
    Brain(brain::Event),
    /// A key in source mode with Vim keys.
    Vim(char),
    Cloud(cloud::Event),
    Compact(compact::Event),
    Skills(skills_hub::Event),
    Connect(connect::Event),
    Welcome(welcome::Event),
    Tour(tour::Event),
    Categories(categories::Event),
    Organizer(organizer::Event),
    CopyText(String),
    /// A command from the menu after `/`.
    Slash(context_menu::ContextAction),
    Picks(quick::Event),
    OpenSettingsAt(settings::SettingsTab),
    /// From the note beside the one that is edited.
    OtherPane(Box<Message>),
    ToggleSplit,
    Viewer(viewer::Event),
    RandomNote,
    /// A new note named after the date and time.
    UniqueNote,
    /// Folds or opens the heading or callout at a block.
    ToggleFold(usize),
    Drag(DragEvent),
    OpenGraphNode(PathBuf),
    ToggleCard(usize, usize),
    MoveCard(usize, usize, usize),
    RemoveCard(usize, usize),
    NewCardInputChanged(usize, String),
    AddCard(usize),
    BoardFilterChanged(String),
    SetBoardPriorityFilter(Option<kanban::Priority>),
    ToggleBoardTagFilter(String),
    ToggleBoardHideDone,
    StartAddColumn,
    CancelAddColumn,
    NewColumnTitleChanged(String),
    ConfirmAddColumn,
    StartRenameColumn(usize),
    RenameColumnInputChanged(String),
    ConfirmRenameColumn,
    CancelRenameColumn,
    StartEditCard(usize, usize),
    EditCardInputChanged(String),
    ConfirmEditCard,
    CancelEditCard,
    ToggleAddCardCol(usize),
    CycleCardPriority(usize, usize),
    ReorderCard(usize, usize, isize),
    PollWatcher,
    Noop,
}

pub struct App {
    pub vault_root: PathBuf,
    pub notes: Vec<PathBuf>,
    pub assets: Vec<(PathBuf, vault::AssetKind)>,
    pub selected_note: Option<PathBuf>,
    pub open_tabs: Vec<PathBuf>,
    pub active_tab: usize,
    pub nav_history: Vec<PathBuf>,
    pub nav_history_idx: usize,
    pub editor: NoteText,
    pub blocks: Vec<blocks::Block>,
    pub editing_block: Option<usize>,
    pub block_code_editor: text_editor::Content,
    pub editing: bool,
    pub raw_mode: bool,
    pub font_choice: FontChoice,
    pub font_size: u16,
    pub readable_line_length: bool,
    pub column_width: u16,
    pub line_height: f32,
    pub show_formatting_bar: bool,
    pub theme_preset: theme::ThemePreset,
    pub is_dirty: bool,
    pub dirty_since: Option<Instant>,
    pub last_written_note: Option<(PathBuf, String)>,
    pub history: UndoHistory,
    pub last_typing_snapshot_at: Option<Instant>,
    pub mode: ViewMode,
    pub last_content_mode: ViewMode,
    pub board: Board,
    pub new_card_inputs: Vec<String>,
    pub board_filter: String,
    pub board_priority_filter: Option<kanban::Priority>,
    pub board_tag_filter: Option<String>,
    pub board_hide_done: bool,
    pub adding_column: bool,
    pub new_column_title: String,
    pub renaming_column: Option<usize>,
    pub rename_column_input: String,
    pub editing_card: Option<(usize, usize)>,
    pub edit_card_input: String,
    pub adding_card_col: Option<usize>,
    pub new_note_name: String,
    pub creating_note: bool,
    pub creating_folder: bool,
    pub new_folder_input: String,
    pub search_query: String,
    pub finder: finder::Finder,
    pub collapsed_dirs: HashSet<PathBuf>,
    pub rename_input: String,
    pub rename_active: bool,
    pub confirm_delete: bool,
    pub vault_input: String,
    pub vault_switcher_open: bool,
    pub vault_footer_hovered: bool,
    pub manage_vaults_open: bool,
    pub recent_vaults: Vec<PathBuf>,
    pub menu_open: bool,
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub inspector_show_context: bool,
    pub inspector_expand_all: bool,
    pub inspector_sort_desc: bool,
    pub inspector_filter_open: bool,
    pub inspector_filter: String,
    pub linked_expanded: bool,
    pub unlinked_expanded: bool,
    pub linked_snippets: Vec<(PathBuf, String)>,
    pub unlinked_mentions: Vec<(PathBuf, String)>,
    pub unlinked_cache_key: Option<(PathBuf, usize)>,
    pub open_tabs_menu_open: bool,
    pub sidebar_open: bool,
    pub sidebar_tab: SidebarTab,
    pub left_sidebar_width: f32,
    pub right_sidebar_width: f32,
    pub dragging_splitter: Option<SplitterSide>,
    pub hovered_splitter: Option<SplitterSide>,
    pub drag_start_x: f32,
    pub drag_start_width: f32,
    pub settings_open: bool,
    pub settings_tab: settings::SettingsTab,
    pub settings_query: String,
    pub feat_backlinks: bool,
    pub feat_board: bool,
    pub feat_daily_notes: bool,
    pub feat_snapshots: bool,
    pub feat_templates: bool,
    pub cursor_pos: Point,
    pub window_size: Size,
    pub ribbon_menu_open: bool,
    pub ribbon_menu_pos: Point,
    pub context_menu: context_menu::EditorContextMenu,
    pub ribbon_hidden: bool,
    pub ribbon_show_board: bool,
    pub ribbon_show_daily: bool,
    pub ribbon_show_templates: bool,
    pub prop_key_input: String,
    pub prop_val_input: String,
    pub props_collapsed: bool,
    pub note_date_fallback: String,
    pub inline_tag_input: String,
    pub adding_property_inline: bool,
    pub inline_prop_key: String,
    pub inline_prop_val: String,
    pub moving_note: bool,
    pub move_target_input: String,
    pub snapshots_open: bool,
    pub find_open: bool,
    pub find_query: String,
    pub replace_query: String,
    pub bookmarks: Vec<String>,
    pub palette_open: bool,
    pub palette_query: String,
    pub palette_submode: PaletteSubmode,
    pub palette_templates: Vec<PathBuf>,
    pub palette_snapshots: Vec<snapshots::SnapshotInfo>,
    pub graph: KnowledgeGraph,
    pub options: Options,
    pub extra: Extra,
    /// Settings stored in the vault, shared with the MCP server.
    pub vault_config: VaultConfig,
    /// Sidebar rows built by `refresh_tree` for the state hashed in `tree_key`.
    pub tree: Vec<TreeEntry>,
    tree_key: Option<u64>,
    pub status: String,
    pub home_icon_cache: canvas::Cache,
    pub last_titlebar_click: Option<Instant>,
    pub window_close_hovered: bool,
    _watcher: Option<notify::RecommendedWatcher>,
    watch_rx: Option<Receiver<vault::VaultEvent>>,
}

fn strip_unc_prefix(path: &Path) -> &Path {
    path.to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(Path::new)
        .unwrap_or(path)
}

/// Normalizes a note path to a forward-slash, lowercase vault-relative search key.
pub fn normalized_search_key(vault_root: &Path, path: &Path) -> String {
    let root = strip_unc_prefix(vault_root);
    let p = strip_unc_prefix(path);
    let rel = p.strip_prefix(root).unwrap_or(p);
    rel.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn same_note(vault_root: &Path, a: &Path, b: &Path) -> bool {
    normalized_search_key(vault_root, a) == normalized_search_key(vault_root, b)
}

/// Resolves the vault Home note in strict priority order using case-insensitive relative paths.
pub fn resolve_home_note(vault_root: &Path, notes: &[PathBuf]) -> Option<PathBuf> {
    if notes.is_empty() {
        return None;
    }
    let keyed: Vec<(String, &PathBuf)> = notes
        .iter()
        .map(|p| (normalized_search_key(vault_root, p), p))
        .collect();

    // 1. 00-HOME/Home.md
    if let Some((_, p)) = keyed.iter().find(|(k, _)| k == "00-home/home.md") {
        return Some((*p).clone());
    }
    // 2. First .md note directly or nested under 00-HOME/ (sorted)
    if let Some((_, p)) = keyed
        .iter()
        .filter(|(k, _)| k.starts_with("00-home/") && k.ends_with(".md"))
        .min_by(|(a, _), (b, _)| a.cmp(b))
    {
        return Some((*p).clone());
    }
    // 3. START-HERE.md (at vault root)
    if let Some((_, p)) = keyed.iter().find(|(k, _)| k == "start-here.md") {
        return Some((*p).clone());
    }
    // 4. README.md (at vault root)
    if let Some((_, p)) = keyed.iter().find(|(k, _)| k == "readme.md") {
        return Some((*p).clone());
    }
    // 5. BedRock.md or Welcome.md (at vault root)
    if let Some((_, p)) = keyed.iter().find(|(k, _)| k == "bedrock.md") {
        return Some((*p).clone());
    }
    if let Some((_, p)) = keyed.iter().find(|(k, _)| k == "welcome.md") {
        return Some((*p).clone());
    }
    // 6. First root .md note, or first note overall
    if let Some((_, p)) = keyed
        .iter()
        .find(|(k, _)| !k.contains('/') && k.ends_with(".md"))
    {
        return Some((*p).clone());
    }
    notes.first().cloned()
}

fn downsample_rgba_to_grid(
    src: &[u8],
    src_dim: usize,
    dst_dim: usize,
) -> Vec<Color> {
    let mut out = vec![Color::TRANSPARENT; dst_dim * dst_dim];
    if src_dim == 0 || dst_dim == 0 || src.len() < src_dim * src_dim * 4 {
        return out;
    }
    let scale = src_dim as f32 / dst_dim as f32;
    for dy in 0..dst_dim {
        let sy0 = dy as f32 * scale;
        let sy1 = (dy + 1) as f32 * scale;
        let iy0 = sy0.floor() as usize;
        let iy1 = (sy1.ceil() as usize).min(src_dim);
        for dx in 0..dst_dim {
            let sx0 = dx as f32 * scale;
            let sx1 = (dx + 1) as f32 * scale;
            let ix0 = sx0.floor() as usize;
            let ix1 = (sx1.ceil() as usize).min(src_dim);

            let mut sum_w = 0.0_f32;
            let mut sum_a = 0.0_f32;
            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;

            for sy in iy0..iy1 {
                let wy = (sy1.min((sy + 1) as f32) - sy0.max(sy as f32)).max(0.0);
                for sx in ix0..ix1 {
                    let wx = (sx1.min((sx + 1) as f32) - sx0.max(sx as f32)).max(0.0);
                    let w = wx * wy;
                    let idx = (sy * src_dim + sx) * 4;
                    let a = src[idx + 3] as f32 / 255.0;
                    sum_w += w;
                    sum_a += a * w;
                    sum_r += (src[idx] as f32 / 255.0) * a * w;
                    sum_g += (src[idx + 1] as f32 / 255.0) * a * w;
                    sum_b += (src[idx + 2] as f32 / 255.0) * a * w;
                }
            }

            if sum_w > 0.0 && sum_a > 0.001 {
                out[dy * dst_dim + dx] = Color::from_rgba(
                    (sum_r / sum_a).clamp(0.0, 1.0),
                    (sum_g / sum_a).clamp(0.0, 1.0),
                    (sum_b / sum_a).clamp(0.0, 1.0),
                    (sum_a / sum_w).clamp(0.0, 1.0),
                );
            }
        }
    }
    out
}

struct HomeIconProgram<'a> {
    cache: &'a canvas::Cache,
}

impl<M> canvas::Program<M> for HomeIconProgram<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            let grid = downsample_rgba_to_grid(
                BEDROCK_ICON_64_RGBA,
                HOME_ICON_SRC_DIM,
                HOME_ICON_GRID,
            );
            let dim = bounds.width.min(bounds.height);
            let cell = dim / HOME_ICON_GRID as f32;
            let ox = (bounds.width - dim) * 0.5;
            let oy = (bounds.height - dim) * 0.5;
            let seam_pad = 0.08_f32;

            for dy in 0..HOME_ICON_GRID {
                for dx in 0..HOME_ICON_GRID {
                    let c = grid[dy * HOME_ICON_GRID + dx];
                    if c.a <= 0.004 {
                        continue;
                    }
                    let opaque = c.a >= 0.99;
                    let pad_x = if opaque
                        && dx + 1 < HOME_ICON_GRID
                        && grid[dy * HOME_ICON_GRID + dx + 1].a >= 0.99
                    {
                        seam_pad
                    } else {
                        0.0
                    };
                    let pad_y = if opaque
                        && dy + 1 < HOME_ICON_GRID
                        && grid[(dy + 1) * HOME_ICON_GRID + dx].a >= 0.99
                    {
                        seam_pad
                    } else {
                        0.0
                    };
                    frame.fill_rectangle(
                        Point::new(ox + dx as f32 * cell, oy + dy as f32 * cell),
                        Size::new(cell + pad_x, cell + pad_y),
                        c,
                    );
                }
            }
        });
        vec![geom]
    }
}

fn view_home_icon<'a>(cache: &'a canvas::Cache, size: f32) -> Element<'a, Message> {
    canvas::Canvas::new(HomeIconProgram { cache })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

fn is_under_dot_dir(vault_root: &Path, path: &Path) -> bool {
    let root = strip_unc_prefix(vault_root);
    let p = strip_unc_prefix(path);
    let rel = p.strip_prefix(root).unwrap_or(p);
    rel.components().any(|c| match c {
        Component::Normal(name) => vault::is_hidden_folder(&name.to_string_lossy()),
        _ => false,
    })
}

/// Sanitizes a user-provided note filename into `<stem>.md` or returns a static error message.
pub fn sanitize_note_filename(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    let stem = trimmed
        .strip_suffix(".md")
        .or_else(|| trimmed.strip_suffix(".MD"))
        .map(str::trim)
        .unwrap_or(trimmed);

    if stem.is_empty() {
        return Err("Note name cannot be empty");
    }
    if stem == "." || stem == ".." || stem.contains("..") {
        return Err("Note name cannot contain '..'");
    }
    if stem
        .chars()
        .any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err("Note name contains invalid path characters");
    }
    Ok(format!("{stem}.md"))
}

/// Validates a rename target in the same parent directory as `old_path`.
/// Rejects overwrite collisions while allowing pure case-only renames.
pub fn validate_rename_target(old_path: &Path, raw_name: &str) -> Result<PathBuf, &'static str> {
    let filename = sanitize_note_filename(raw_name)?;
    let parent = old_path.parent().ok_or("Note has no parent directory")?;
    let new_path = parent.join(&filename);

    let same_ci = old_path
        .file_name()
        .zip(new_path.file_name())
        .is_some_and(|(a, b)| a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()));

    if !same_ci {
        if new_path.exists() {
            return Err("A note with that name already exists");
        }
        if let Ok(entries) = std::fs::read_dir(parent) {
            let target_lower = filename.to_lowercase();
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().to_lowercase() == target_lower {
                    return Err("A note with that name already exists");
                }
            }
        }
    }

    Ok(new_path)
}

/// Sanitizes a relative folder path (allowing nested `/` or `\`), rejecting traversal and illegal chars.
pub fn sanitize_folder_path(raw: &str) -> Result<PathBuf, &'static str> {
    let trimmed = raw.trim().trim_matches(|c| c == '/' || c == '\\');
    if trimmed.is_empty() {
        return Err("Folder name cannot be empty");
    }
    let mut out = PathBuf::new();
    for seg in trimmed.split(['/', '\\']) {
        let seg = seg.trim();
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." || seg.contains("..") {
            return Err("Folder name cannot contain '..'");
        }
        if seg
            .chars()
            .any(|c| matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return Err("Folder name contains invalid path characters");
        }
        out.push(seg);
    }
    if out.as_os_str().is_empty() {
        return Err("Folder name cannot be empty");
    }
    Ok(out)
}

/// Validates a move destination folder relative to `vault_root`.
/// Blocks `..` traversal, illegal characters, escapes outside `vault_root`, and collisions.
pub fn validate_move_target(
    vault_root: &Path,
    old_path: &Path,
    raw_folder: &str,
) -> Result<PathBuf, &'static str> {
    let filename = old_path
        .file_name()
        .ok_or("Note has no file name")?;
    let trimmed = raw_folder.trim();
    let root_norm = strip_unc_prefix(vault_root);

    let target_dir = if trimmed.is_empty()
        || trimmed == "."
        || trimmed == "/"
        || trimmed == "\\"
    {
        root_norm.to_path_buf()
    } else {
        let p = Path::new(trimmed);
        if p.is_absolute() || trimmed.starts_with('/') || trimmed.starts_with('\\') {
            return Err("Target folder must be relative to vault root");
        }
        let rel = sanitize_folder_path(trimmed)?;
        let candidate = root_norm.join(rel);
        if !candidate.starts_with(root_norm) {
            return Err("Target folder escapes vault root");
        }
        if candidate.exists() {
            if let (Ok(canon_root), Ok(canon_dir)) = (
                std::fs::canonicalize(vault_root),
                std::fs::canonicalize(&candidate),
            ) {
                if !canon_dir.starts_with(&canon_root) {
                    return Err("Target folder escapes vault root");
                }
            }
        }
        candidate
    };

    let new_path = target_dir.join(filename);
    if !same_note(vault_root, old_path, &new_path) {
        if new_path.exists() {
            return Err("A note with that name already exists in target folder");
        }
        if target_dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&target_dir) {
                let target_lower = filename.to_string_lossy().to_lowercase();
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().to_lowercase() == target_lower {
                        return Err("A note with that name already exists in target folder");
                    }
                }
            }
        }
    }

    Ok(new_path)
}

/// Finds non-overlapping case-insensitive literal byte ranges for `needle` in `haystack`.
pub fn find_ci_ranges(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let needle_lower: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_lower.is_empty() {
        return Vec::new();
    }
    let mut h_chars: Vec<(usize, usize, char)> = Vec::new();
    for (byte_idx, ch) in haystack.char_indices() {
        let end_byte = byte_idx + ch.len_utf8();
        for lc in ch.to_lowercase() {
            h_chars.push((byte_idx, end_byte, lc));
        }
    }
    let mut ranges = Vec::new();
    let n = needle_lower.len();
    let mut i = 0;
    while i + n <= h_chars.len() {
        let mut matched = true;
        for j in 0..n {
            if h_chars[i + j].2 != needle_lower[j] {
                matched = false;
                break;
            }
        }
        if matched {
            ranges.push((h_chars[i].0, h_chars[i + n - 1].1));
            i += n;
        } else {
            i += 1;
        }
    }
    ranges
}

pub fn count_find_matches(text: &str, query: &str) -> usize {
    find_ci_ranges(text, query).len()
}

pub fn format_match_count(count: usize) -> String {
    match count {
        0 => "No matches".to_string(),
        1 => "1 match".to_string(),
        n => format!("{n} matches"),
    }
}

fn file_modified_date(path: &Path) -> String {
    let secs = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    match secs {
        Some(s) => format_utc_date_from_unix_secs(s),
        None => String::new(),
    }
}

fn is_standard_property_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "type" | "status" | "date" | "tags" | "tag"
    )
}

fn commit_frontmatter_edit(app: &mut App, before: String, updated: String, throttle_undo: bool) {
    if throttle_undo {
        let now = Instant::now();
        let should_snapshot = app
            .last_typing_snapshot_at
            .is_none_or(|t| now.saturating_duration_since(t) >= DISK_DEBOUNCE);
        if should_snapshot {
            app.history.push(before);
            app.last_typing_snapshot_at = Some(now);
        }
    } else {
        app.history.push(before);
        app.last_typing_snapshot_at = None;
    }
    let updated = vault::keep_line_endings(app.editor.as_str(), &updated);
    app.editor = NoteText::new(updated.as_str());
    app.blocks = blocks::parse_blocks(&updated);
    app.editing_block = None;
    if let Some(sel) = app.selected_note.clone() {
        app.graph.update_note(sel, &updated);
    }
    mark_dirty(app);
}

fn apply_add_property(app: &mut App, raw_key: &str, raw_val: &str) -> bool {
    let key = raw_key.trim();
    let val = raw_val.trim();
    if key.is_empty() || app.selected_note.is_none() {
        return false;
    }
    let before = app.editor.text();
    let (fm_opt, body) = frontmatter::parse_frontmatter(&before);
    let mut fm = fm_opt.unwrap_or_default();
    if !frontmatter::is_valid_key(key) {
        app.status = "A property name cannot contain : or # or start with a symbol".to_string();
        return false;
    }
    if fm.get_property(key).is_some_and(|value| !value.is_empty()) {
        app.status = format!("This note already has \"{key}\"");
        return false;
    }
    fm.set_property(key, val);
    let updated = frontmatter::serialize_frontmatter(&fm, &body);
    commit_frontmatter_edit(app, before, updated, false);
    true
}

fn apply_set_property(app: &mut App, raw_key: &str, raw_val: &str) -> bool {
    let key = raw_key.trim();
    if key.is_empty() || app.selected_note.is_none() {
        return false;
    }
    let before = app.editor.text();
    let (fm_opt, body) = frontmatter::parse_frontmatter(&before);
    let mut fm = fm_opt.unwrap_or_default();
    if fm.get_property(key).as_deref() == Some(raw_val.trim()) || !fm.is_one_line(key) {
        return false;
    }
    fm.set_property(key, raw_val.trim());
    let updated = frontmatter::serialize_frontmatter(&fm, &body);
    commit_frontmatter_edit(app, before, updated, true);
    true
}

fn apply_add_tag(app: &mut App, raw_tag: &str) -> bool {
    if app.selected_note.is_none() {
        return false;
    }
    let before = app.editor.text();
    let (fm_opt, body) = frontmatter::parse_frontmatter(&before);
    let mut fm = fm_opt.unwrap_or_default();
    if !fm.add_tag(raw_tag) {
        return false;
    }
    let updated = frontmatter::serialize_frontmatter(&fm, &body);
    commit_frontmatter_edit(app, before, updated, false);
    true
}

fn apply_remove_tag_pill(app: &mut App, tag: &str) -> bool {
    if app.selected_note.is_none() {
        return false;
    }
    let before = app.editor.text();
    let (fm_opt, body) = frontmatter::parse_frontmatter(&before);
    let Some(mut fm) = fm_opt else {
        return false;
    };
    if !fm.remove_tag(tag) {
        return false;
    }
    let updated = frontmatter::serialize_frontmatter(&fm, &body);
    commit_frontmatter_edit(app, before, updated, false);
    true
}

fn apply_remove_list_property_item(app: &mut App, key: &str, item: &str) -> bool {
    if app.selected_note.is_none() {
        return false;
    }
    let before = app.editor.text();
    let (fm_opt, body) = frontmatter::parse_frontmatter(&before);
    let Some(mut fm) = fm_opt else {
        return false;
    };
    if !fm.remove_list_item(key, item) {
        return false;
    }
    let updated = frontmatter::serialize_frontmatter(&fm, &body);
    commit_frontmatter_edit(app, before, updated, false);
    true
}

/// Replaces the first case-insensitive match of `find_query` with `replace_query`.
/// Pushes an undo snapshot before mutating. Returns `1` if replaced, `0` otherwise.
pub fn find_replace_next(app: &mut App) -> usize {
    if app.selected_note.is_none() || app.find_query.is_empty() {
        return 0;
    }
    let before = app.editor.text();
    let ranges = find_ci_ranges(&before, &app.find_query);
    let Some(&(start, end)) = ranges.first() else {
        return 0;
    };
    let mut updated = String::with_capacity(before.len() + app.replace_query.len());
    updated.push_str(&before[..start]);
    updated.push_str(&app.replace_query);
    updated.push_str(&before[end..]);
    app.history.push(before);
    app.last_typing_snapshot_at = None;
    app.editor = NoteText::new(updated.as_str());
    app.blocks = blocks::parse_blocks(&updated);
    app.editing_block = None;
    mark_dirty(app);
    1
}

/// Replaces all case-insensitive matches of `find_query` with `replace_query`.
/// Pushes one undo snapshot before mutating. Returns the number of replaced occurrences.
pub fn find_replace_all(app: &mut App) -> usize {
    if app.selected_note.is_none() || app.find_query.is_empty() {
        return 0;
    }
    let before = app.editor.text();
    let ranges = find_ci_ranges(&before, &app.find_query);
    if ranges.is_empty() {
        return 0;
    }
    let mut updated = String::with_capacity(before.len());
    let mut cursor = 0;
    for &(start, end) in &ranges {
        updated.push_str(&before[cursor..start]);
        updated.push_str(&app.replace_query);
        cursor = end;
    }
    updated.push_str(&before[cursor..]);
    let count = ranges.len();
    app.history.push(before);
    app.last_typing_snapshot_at = None;
    app.editor = NoteText::new(updated.as_str());
    app.blocks = blocks::parse_blocks(&updated);
    app.editing_block = None;
    mark_dirty(app);
    count
}

/// A row of the sidebar that can be dragged, and dropped on. `folder` is where things go that
/// are dropped on it.
fn drag_row<'a>(
    app: &App,
    row: Element<'a, Message>,
    file: &Path,
    folder: &Path,
) -> Element<'a, Message> {
    // The widgets are the same with and without a drag, or the drag would be forgotten.
    let row = mouse_area(wrap::draggable(row, file.to_path_buf()));
    if app.extra.drag.is_some() {
        row.on_enter(Message::Drag(DragEvent::Over(folder.to_path_buf()))).into()
    } else {
        row.into()
    }
}

fn is_bookmarked(app: &App, note: &Path) -> bool {
    app.bookmarks.contains(&normalized_search_key(&app.vault_root, note))
}

fn toggle_bookmark(app: &mut App, note: &Path) {
    let key = normalized_search_key(&app.vault_root, note);
    if let Some(pos) = app.bookmarks.iter().position(|b| b == &key) {
        app.bookmarks.remove(pos);
    } else {
        app.bookmarks.push(key);
    }
    save_bookmarks(&app.vault_root, &app.bookmarks);
}

fn rename_bookmark_key(app: &mut App, old_path: &Path, new_path: &Path) {
    let old_key = normalized_search_key(&app.vault_root, old_path);
    let new_key = normalized_search_key(&app.vault_root, new_path);
    let mut changed = false;
    for b in &mut app.bookmarks {
        if *b == old_key {
            *b = new_key.clone();
            changed = true;
        }
    }
    if changed {
        save_bookmarks(&app.vault_root, &app.bookmarks);
    }
}

#[derive(Default)]
struct TreeNode {
    dirs: BTreeMap<(String, String), (PathBuf, TreeNode)>,
    notes: Vec<(String, String, PathBuf)>,
    assets: Vec<(String, String, PathBuf, vault::AssetKind)>,
}

fn flatten_tree(node: TreeNode, depth: usize, collapsed: &HashSet<PathBuf>, out: &mut Vec<TreeEntry>) {
    for ((_, name), (path, child)) in node.dirs {
        let is_collapsed = collapsed.contains(&path);
        out.push(TreeEntry::Dir {
            path,
            name,
            depth,
            collapsed: is_collapsed,
        });
        if !is_collapsed {
            flatten_tree(child, depth + 1, collapsed, out);
        }
    }
    let mut notes = node.notes;
    notes.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, label, path) in notes {
        out.push(TreeEntry::Note { path, label, depth });
    }
    let mut assets = node.assets;
    assets.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, name, path, kind) in assets {
        out.push(TreeEntry::Asset {
            name,
            path,
            kind,
            depth,
        });
    }
}

fn insert_tree_dirs<'a>(
    tree: &'a mut TreeNode,
    vault_root: &Path,
    dir_parts: &[String],
) -> &'a mut TreeNode {
    let mut cursor = tree;
    let mut dir_accum = vault_root.to_path_buf();
    for dir_name in dir_parts {
        dir_accum.push(dir_name);
        let key = (dir_name.to_lowercase(), dir_name.clone());
        let entry = cursor
            .dirs
            .entry(key)
            .or_insert_with(|| (dir_accum.clone(), TreeNode::default()));
        cursor = &mut entry.1;
    }
    cursor
}

fn relative_path_parts(vault_root: &Path, path: &Path) -> Vec<String> {
    let root_norm = strip_unc_prefix(vault_root);
    let norm = strip_unc_prefix(path);
    let rel = norm.strip_prefix(root_norm).unwrap_or(norm);
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// Collects every nested ancestor directory path across `notes` and `assets`,
/// matching the exact `PathBuf` keys used by `build_tree_entries` and `collapsed_dirs`.
#[cfg(test)]
pub fn collect_all_dirs(
    vault_root: &Path,
    notes: &[PathBuf],
    assets: &[(PathBuf, vault::AssetKind)],
) -> HashSet<PathBuf> {
    let mut dirs = HashSet::new();
    for p in notes.iter().chain(assets.iter().map(|(p, _)| p)) {
        let parts = relative_path_parts(vault_root, p);
        if parts.len() > 1 {
            let mut acc = vault_root.to_path_buf();
            for part in &parts[..parts.len() - 1] {
                acc.push(part);
                dirs.insert(acc.clone());
            }
        }
    }
    dirs
}

/// Truncates `s` to at most `max_chars` Unicode scalar values, appending `…` if truncated.
pub fn truncate_ellipsis(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('\u{2026}');
    out
}

fn sidebar_max_chars(sidebar_width: f32, depth: usize, badge_px: f32) -> usize {
    let avail_px = sidebar_width - (depth as f32 * 14.0) - badge_px - 36.0;
    (avail_px / 7.2).floor().max(8.0) as usize
}

/// Builds a flattened, collapsible folder tree with folders sorted before files at every depth.
pub fn build_tree_entries(
    vault_root: &Path,
    notes: &[PathBuf],
    assets: &[(PathBuf, vault::AssetKind)],
    folders: &[PathBuf],
    collapsed: &HashSet<PathBuf>,
) -> Vec<TreeEntry> {
    let mut tree = TreeNode::default();

    for folder in folders {
        insert_tree_dirs(&mut tree, vault_root, &relative_path_parts(vault_root, folder));
    }

    for note_path in notes {
        let parts = relative_path_parts(vault_root, note_path);
        if parts.is_empty() {
            continue;
        }
        let cursor = insert_tree_dirs(&mut tree, vault_root, &parts[..parts.len() - 1]);
        let label = note_title(note_path);
        cursor.notes.push((label.to_lowercase(), label, note_path.clone()));
    }

    for (asset_path, kind) in assets {
        let parts = relative_path_parts(vault_root, asset_path);
        if parts.is_empty() {
            continue;
        }
        let cursor = insert_tree_dirs(&mut tree, vault_root, &parts[..parts.len() - 1]);
        let name = parts[parts.len() - 1].clone();
        cursor
            .assets
            .push((name.to_lowercase(), name, asset_path.clone(), *kind));
    }

    let mut out = Vec::new();
    flatten_tree(tree, 0, collapsed, &mut out);
    out
}

fn note_title(path: &Path) -> String {
    // Every skill has a file with this name, its folder says which one it is.
    let named = if path.file_name().is_some_and(|name| name == crate::skills::FILE) { path.parent() } else { None };
    named.unwrap_or(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn display_relative(vault_root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(vault_root).unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

/// Returns the forward-slash parent folder path relative to `vault_root`,
/// or an empty string if `path` lives directly at the vault root.
pub fn parent_folder_subtitle(vault_root: &Path, path: &Path) -> String {
    let parts = relative_path_parts(vault_root, path);
    if parts.len() <= 1 {
        String::new()
    } else {
        parts[..parts.len() - 1].join("/")
    }
}

/// Formats a vault-relative note label with trailing `.md` / `.MD` stripped.
pub fn display_note_label(vault_root: &Path, path: &Path) -> String {
    let rel = display_relative(vault_root, path);
    let len = rel.len();
    if len >= 3 && rel.as_bytes()[len - 3..].eq_ignore_ascii_case(b".md") {
        rel[..len - 3].to_string()
    } else {
        rel
    }
}

pub fn vault_counts(
    vault_root: &Path,
    notes: &[PathBuf],
    assets: &[(PathBuf, vault::AssetKind)],
) -> (usize, usize) {
    let mut dirs = HashSet::new();
    for path in notes.iter().chain(assets.iter().map(|(p, _)| p)) {
        let parts = relative_path_parts(vault_root, path);
        if parts.len() > 1 {
            let mut acc = String::new();
            for dir in &parts[..parts.len() - 1] {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(dir);
                dirs.insert(acc.clone());
            }
        }
    }
    (notes.len() + assets.len(), dirs.len())
}

pub fn format_note_count(count: usize) -> String {
    if count == 1 {
        "1 note".to_string()
    } else {
        format!("{count} notes")
    }
}

pub fn format_with_commas(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let len = bytes.len();
    if len <= 3 {
        return s;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub fn format_word_count(count: usize) -> String {
    if count == 1 {
        "1 word".to_string()
    } else {
        format!("{} words", format_with_commas(count))
    }
}

pub fn format_char_count(count: usize) -> String {
    if count == 1 {
        "1 character".to_string()
    } else {
        format!("{} characters", format_with_commas(count))
    }
}

pub fn format_backlink_count(count: usize) -> String {
    if count == 1 {
        "1 backlink".to_string()
    } else {
        format!("{} backlinks", format_with_commas(count))
    }
}

fn first_ci_snippet(content: &str, needle: &str) -> Option<String> {
    if needle.is_empty() {
        return None;
    }
    for line in content.lines() {
        if !find_ci_ranges(line, needle).is_empty() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                return Some(truncate_label(trimmed, 120));
            }
        }
    }
    None
}

/// Finds notes that mention `active_path`'s stem (case-insensitive) without being in `linked_paths`.
/// Excludes `active_path` itself and caps results at `limit`.
pub fn find_unlinked_mentions(
    vault_root: &Path,
    active_path: &Path,
    notes: &[PathBuf],
    linked_paths: &[PathBuf],
    limit: usize,
) -> Vec<(PathBuf, String)> {
    if limit == 0 {
        return Vec::new();
    }
    let stem = active_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .unwrap_or("");
    if stem.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::new();
    for path in notes {
        if results.len() >= limit {
            break;
        }
        if same_note(vault_root, active_path, path) {
            continue;
        }
        if linked_paths
            .iter()
            .any(|linked| same_note(vault_root, linked, path))
        {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(path) else {
            continue;
        };
        if let Some(snippet) = first_ci_snippet(&content, stem) {
            results.push((path.clone(), snippet));
        }
    }
    results
}

fn invalidate_unlinked_cache(app: &mut App) {
    app.unlinked_cache_key = None;
}

fn refresh_backlinks_data_if_needed(app: &mut App) {
    if !app.inspector_open || app.inspector_tab != InspectorTab::Backlinks || !app.feat_backlinks {
        return;
    }
    let Some(active) = app.selected_note.clone() else {
        app.linked_snippets.clear();
        app.unlinked_mentions.clear();
        app.unlinked_cache_key = None;
        return;
    };
    let key = (active.clone(), app.notes.len());
    if app.unlinked_cache_key.as_ref() == Some(&key) {
        return;
    }
    let linked = app.graph.backlinks_for(&active).to_vec();
    let stem = active
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .unwrap_or("");
    let mut linked_snippets = Vec::with_capacity(linked.len());
    if !stem.is_empty() {
        for lp in &linked {
            if let Ok(content) = std::fs::read_to_string(lp) {
                if let Some(snip) = first_ci_snippet(&content, stem) {
                    linked_snippets.push((lp.clone(), snip));
                }
            }
        }
    }
    app.linked_snippets = linked_snippets;
    app.unlinked_mentions =
        find_unlinked_mentions(&app.vault_root, &active, &app.notes, &linked, 50);
    app.unlinked_cache_key = Some(key);
}

fn truncate_label(label: &str, max_chars: usize) -> String {
    if label.chars().count() <= max_chars {
        label.to_string()
    } else {
        let mut out: String = label.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('\u{2026}');
        out
    }
}

fn find_note_by_search_key(vault_root: &Path, notes: &[PathBuf], key: &str) -> Option<PathBuf> {
    notes
        .iter()
        .find(|p| normalized_search_key(vault_root, p) == key)
        .cloned()
}

/// The note a link names, also by one of its `aliases`.
fn resolve_note(app: &App, target: &str) -> Option<PathBuf> {
    resolve_wikilink_path(&app.notes, target).or_else(|| app.graph.aliases.get(&target.trim().to_lowercase()).cloned())
}

fn resolve_wikilink_path(notes: &[PathBuf], target: &str) -> Option<PathBuf> {
    let wanted = target.trim().to_lowercase();
    let wanted = wanted
        .strip_suffix(".md")
        .map(str::trim)
        .unwrap_or(&wanted);
    let stem = wanted.rsplit('/').next().map_or(wanted, str::trim);
    let mut matches = notes
        .iter()
        .filter(|p| graph::normalize_note_key(p).is_some_and(|key| key == stem));
    let first = matches.clone().next();
    // `[[folder/Note]]` prefers the note in that folder.
    let suffix = format!("{wanted}.md");
    matches
        .find(|p| {
            wanted.contains('/')
                && p.to_string_lossy().replace('\\', "/").to_lowercase().ends_with(&suffix)
        })
        .or(first)
        .cloned()
}

/// Opens an Explorer window with the file selected. The file itself is not started.
fn show_in_explorer(app: &mut App, path: &Path) {
    if cfg!(test) {
        app.status = format!("Explorer: {}", path.display());
        return;
    }
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Explorer only understands backslashes.
        let path: PathBuf = path.components().collect();
        std::process::Command::new(crate::install::windows_program("explorer.exe"))
            .arg(format!("/select,{}", path.display()))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
    };
    #[cfg(not(windows))]
    let result = vault::open_external_path(path.parent().unwrap_or(path));
    app.status = match result {
        Ok(()) => "Opened in Explorer".to_string(),
        Err(err) => format!("Explorer failed: {err}"),
    };
}

/// Scrolls the open note to a block and marks it.
/// Puts the cursor into an empty line at the end of the open note.
fn write_below(app: &mut App) -> Task<Message> {
    if !app.blocks.last().is_some_and(|last| blocks::is_line_block(last) && block_is_empty(last)) {
        // Text right below a table would be a row of it.
        if matches!(app.blocks.last(), Some(blocks::Block::Table(_))) {
            app.blocks.push(blocks::Block::Blank);
        }
        app.blocks.push(blocks::Block::Paragraph(String::new()));
    }
    let last = app.blocks.len() - 1;
    if !blocks::visible_blocks(&app.blocks, &app.extra.toggled).contains(&last) {
        // The end is below a folded heading.
        app.extra.folds.clear();
    }
    handle_message(app, Message::EditBlock(last))
}

fn jump_to_block(app: &mut App, idx: usize) -> Task<Message> {
    app.editing_block = None;
    app.extra.found_block = Some(idx);
    blocks::scroll_to_found(split::is_right(app))
}

/// Scrolls to the heading or block a link names after `#`.
fn jump_to_part(app: &mut App, part: Option<&str>) -> Task<Message> {
    let Some(part) = part else {
        return Task::none();
    };
    match previews::find_part(&app.blocks, &links::percent_decode(part)) {
        Some(idx) if !app.raw_mode => jump_to_block(app, idx),
        Some(_) => Task::none(),
        None => {
            app.status = format!("\"{part}\" is not in this note");
            Task::none()
        }
    }
}

/// Opens the note a wikilink names, at its heading. A note that does not exist is created.
fn open_wikilink(app: &mut App, target: &str) -> Task<Message> {
    let (name, part) = previews::split_target(target);
    if name.is_empty() {
        return jump_to_part(app, part);
    }
    let path = match resolve_note(app, name) {
        Some(path) => path,
        // While names are missing, it could look as if the note did not exist.
        None => match loading::wait(app).and_then(|()| create_linked_note(app, name)) {
            Ok(path) => path,
            Err(problem) => {
                app.status = problem;
                return Task::none();
            }
        },
    };
    app.mode = ViewMode::Note;
    app.last_content_mode = ViewMode::Note;
    open_note_in_tab(app, path, true);
    jump_to_part(app, part)
}

fn create_linked_note(app: &mut App, name: &str) -> Result<PathBuf, String> {
    let known = |extension: &str| {
        ["png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "pdf", "canvas", "base", "mp3", "mp4", "wav"]
            .contains(&extension)
    };
    if name.rsplit_once('.').is_some_and(|(_, extension)| known(extension)) {
        return Err(format!("Not a note: {name}"));
    }
    let written = previews::as_written(app.editor.as_str(), name);
    let (folder, file) = written.rsplit_once('/').unwrap_or((&app.vault_config.new_note_folder, &written));
    let folder = vault_config::clean_folder(folder).ok_or("This link does not work as a folder")?;
    let path = app.vault_root.join(folder).join(sanitize_note_filename(file)?);
    let path: PathBuf = path.components().collect();
    let content = format!("# {}\n", note_title(&path));
    if !path.exists() {
        vault::write_note(&path, &content).map_err(|err| format!("The note could not be created: {err}"))?;
        app.status = format!("Created {}", note_title(&path));
    }
    let path = upsert_note_in_state(app, path, &content);
    app.extra.previews.clear();
    app.finder.mark_stale();
    Ok(path)
}

fn drag(app: &mut App, event: DragEvent) {
    match event {
        DragEvent::Start(file) => app.extra.drag = Some((file, None)),
        DragEvent::Over(folder) => {
            if let Some((_, over)) = &mut app.extra.drag {
                *over = Some(folder);
            }
        }
        DragEvent::Drop => {
            let Some((file, Some(folder))) = app.extra.drag.take() else {
                return;
            };
            if file.parent() == Some(&folder) || folder.starts_with(&file) {
                return;
            }
            let folder = vault_config::relative(&app.vault_root, &folder);
            if let Err(problem) = file_menu::move_to(app, &file, &folder) {
                app.status = problem;
            }
        }
    }
}

/// Opens the target of a Markdown link: web pages in the browser, notes here. Other files
/// are only shown in Explorer, because a note could link to a program.
fn open_link(app: &mut App, target: &str) -> Task<Message> {
    let note = app.selected_note.clone().unwrap_or_default();
    match links::resolve_target(target) {
        links::Target::Web(address) => {
            if cfg!(test) {
                app.status = format!("Browser: {address}");
                return Task::none();
            }
            app.status = match platform::open_address(&address) {
                Ok(()) => format!("Opened {address}"),
                Err(err) => format!("Could not open {address}: {err}"),
            };
        }
        links::Target::Note(name) => {
            let has_extension = name.to_lowercase().ends_with(".md");
            let file = if has_extension { name.clone() } else { format!("{name}.md") };
            let found = links::candidates(&app.vault_root, &note, &file)
                .into_iter()
                .find_map(|path| {
                    app.notes.iter().find(|n| same_note(&app.vault_root, n, &path)).cloned()
                })
                .or_else(|| resolve_wikilink_path(&app.notes, &name.replace('\\', "/")));
            match found {
                Some(path) => {
                    app.mode = ViewMode::Note;
                    app.last_content_mode = ViewMode::Note;
                    open_note_in_tab(app, path, true);
                    return jump_to_part(app, previews::split_target(target).1);
                }
                None => app.status = format!("Note not found: {name}"),
            }
        }
        links::Target::File(file) => {
            let mut places = links::candidates(&app.vault_root, &note, &file);
            places.extend(Some(PathBuf::from(&file)).filter(|path| path.is_absolute()));
            match places.into_iter().find(|path| path.exists()) {
                Some(path) => show_in_explorer(app, &path),
                None => app.status = format!("File not found: {file}"),
            }
        }
        links::Target::Unsupported => app.status = format!("This kind of link is not opened: {target}"),
    }
    Task::none()
}

fn reset_board_ui(app: &mut App) {
    app.board_filter.clear();
    app.board_priority_filter = None;
    app.board_tag_filter = None;
    app.board_hide_done = false;
    app.adding_column = false;
    app.new_column_title.clear();
    app.renaming_column = None;
    app.rename_column_input.clear();
    app.editing_card = None;
    app.edit_card_input.clear();
    app.adding_card_col = None;
}

fn load_note(app: &mut App, path: PathBuf) {
    match vault::read_note(&path) {
        Ok(content) => {
            app.editor = NoteText::new(content.as_str());
            app.blocks = blocks::parse_blocks(&content);
            app.editing_block = None;
            app.block_code_editor = text_editor::Content::new();
            app.board = kanban::parse_all_tasks(&content);
            app.new_card_inputs = vec![String::new(); app.board.columns.len()];
            reset_board_ui(app);
            app.selected_note = Some(path.clone());
            app.last_written_note = Some((path.clone(), content.clone()));
            app.note_date_fallback = file_modified_date(&path);
            app.extra.usage.opened(&app.vault_root, &path);
            app.extra.found_block = None;
            app.extra.vim.rest();
            app.extra.folds.clear();
            app.extra.previews.clear();
            app.extra.opened += 1;
            app.is_dirty = false;
            app.dirty_since = None;
            app.history.clear();
            app.last_typing_snapshot_at = None;
            app.editing = false;
            app.confirm_delete = false;
            app.rename_active = false;
            app.rename_input.clear();
            app.moving_note = false;
            app.move_target_input.clear();
            app.snapshots_open = false;
            app.inline_tag_input.clear();
            app.adding_property_inline = false;
            app.inline_prop_key.clear();
            app.inline_prop_val.clear();
            app.menu_open = false;
            app.open_tabs_menu_open = false;
            close_context_menu(app);
            invalidate_unlinked_cache(app);
            refresh_backlinks_data_if_needed(app);
            app.status.clear();
        }
        Err(err) => {
            app.status = format!("Failed to read note: {err}");
        }
    }
}

fn open_note_in_tab(app: &mut App, path: PathBuf, record_history: bool) {
    flush_all_pending_saves(app);
    if let Some(existing_idx) = app
        .open_tabs
        .iter()
        .position(|p| same_note(&app.vault_root, p, &path))
    {
        app.active_tab = existing_idx;
    } else {
        app.open_tabs.push(path.clone());
        app.active_tab = app.open_tabs.len() - 1;
    }

    if record_history {
        let same_as_current = app
            .nav_history
            .get(app.nav_history_idx)
            .is_some_and(|cur| same_note(&app.vault_root, cur, &path));
        if !same_as_current {
            if !app.nav_history.is_empty() {
                let keep_len = (app.nav_history_idx + 1).min(app.nav_history.len());
                app.nav_history.truncate(keep_len);
            }
            app.nav_history.push(path.clone());
            if app.nav_history.len() > MAX_NAV_HISTORY {
                let overflow = app.nav_history.len() - MAX_NAV_HISTORY;
                app.nav_history.drain(0..overflow);
            }
            app.nav_history_idx = app.nav_history.len() - 1;
        }
    }

    load_note(app, path);
}

fn close_tab(app: &mut App, idx: usize) {
    if idx >= app.open_tabs.len() {
        return;
    }
    if layouts::is_pinned(app, &app.open_tabs[idx]) {
        app.status = "This tab is pinned. Right-click it to unpin it".to_string();
        return;
    }
    let was_active = idx == app.active_tab;
    let closed_path = app.open_tabs[idx].clone();
    let closed_is_selected = app
        .selected_note
        .as_ref()
        .is_some_and(|sel| same_note(&app.vault_root, sel, &closed_path));

    flush_all_pending_saves(app);
    app.open_tabs.remove(idx);
    app.extra.closed_tabs.retain(|path| *path != closed_path);
    app.extra.closed_tabs.push(closed_path);

    if app.open_tabs.is_empty() {
        app.active_tab = 0;
        app.selected_note = None;
        app.editor = NoteText::default();
        app.blocks.clear();
        app.editing_block = None;
        app.block_code_editor = text_editor::Content::new();
        app.board = Board::default();
        app.new_card_inputs.clear();
        reset_board_ui(app);
        app.is_dirty = false;
        app.dirty_since = None;
        app.history.clear();
        app.last_typing_snapshot_at = None;
        app.editing = false;
        close_context_menu(app);
        app.confirm_delete = false;
        app.rename_active = false;
        app.rename_input.clear();
        app.moving_note = false;
        app.move_target_input.clear();
        app.snapshots_open = false;
        app.note_date_fallback.clear();
        app.inline_tag_input.clear();
        app.adding_property_inline = false;
        app.inline_prop_key.clear();
        app.inline_prop_val.clear();
        app.menu_open = false;
    } else if was_active || closed_is_selected {
        let next_idx = idx.min(app.open_tabs.len() - 1);
        app.active_tab = next_idx;
        let next_path = app.open_tabs[next_idx].clone();
        load_note(app, next_path);
    } else if idx < app.active_tab {
        app.active_tab = app.active_tab.saturating_sub(1);
    }
}

fn rename_path_in_tabs_and_history(app: &mut App, old_path: &Path, new_path: &Path) {
    split::note_moved(app, old_path, new_path);
    layouts::note_moved(app, old_path, new_path);
    for p in &mut app.open_tabs {
        if same_note(&app.vault_root, p, old_path) {
            *p = new_path.to_path_buf();
        }
    }
    for p in &mut app.nav_history {
        if same_note(&app.vault_root, p, old_path) {
            *p = new_path.to_path_buf();
        }
    }
}

fn remove_path_from_tabs_and_history(app: &mut App, path: &Path) {
    layouts::note_gone(app, path);
    let mut removed_before_active = 0usize;
    let old_active = app.active_tab;
    let mut idx = 0usize;
    app.open_tabs.retain(|p| {
        let keep = !same_note(&app.vault_root, p, path);
        if !keep && idx < old_active {
            removed_before_active += 1;
        }
        idx += 1;
        keep
    });
    app.active_tab = if app.open_tabs.is_empty() {
        0
    } else {
        old_active
            .saturating_sub(removed_before_active)
            .min(app.open_tabs.len() - 1)
    };

    let mut hist_removed_before = 0usize;
    let old_hist_idx = app.nav_history_idx;
    let mut hidx = 0usize;
    app.nav_history.retain(|p| {
        let keep = !same_note(&app.vault_root, p, path);
        if !keep && hidx < old_hist_idx {
            hist_removed_before += 1;
        }
        hidx += 1;
        keep
    });
    app.nav_history_idx = if app.nav_history.is_empty() {
        0
    } else {
        old_hist_idx
            .saturating_sub(hist_removed_before)
            .min(app.nav_history.len() - 1)
    };
}

fn pair_typed(content: &mut text_editor::Content, action: &text_editor::Action) -> bool {
    match action {
        text_editor::Action::Edit(text_editor::Edit::Insert(typed)) => {
            extras::auto_pair(content, *typed)
        }
        _ => false,
    }
}

fn mark_dirty(app: &mut App) {
    app.is_dirty = true;
    app.dirty_since = Some(Instant::now());
}

fn sync_editor_from_board(app: &mut App) {
    let serialized = kanban::serialize_board(&app.board);
    let serialized = vault::keep_line_endings(app.editor.as_str(), &serialized);
    app.editor = NoteText::new(serialized.as_str());
    app.blocks = blocks::parse_blocks(&serialized);
    app.editing_block = None;
    mark_dirty(app);
}

fn sync_editor_from_blocks(app: &mut App) {
    let serialized = blocks::serialize_blocks(&app.blocks);
    let serialized = vault::keep_line_endings(app.editor.as_str(), &serialized);
    app.editor = NoteText::new(serialized.as_str());
    mark_dirty(app);
}

fn block_is_empty(block: &blocks::Block) -> bool {
    match block {
        blocks::Block::Heading { text, .. }
        | blocks::Block::Paragraph(text)
        | blocks::Block::Checklist { text, .. }
        | blocks::Block::Bullet(text)
        | blocks::Block::Quote(text) => text.is_empty(),
        blocks::Block::Blank => true,
        blocks::Block::Frontmatter(raw) | blocks::Block::Raw(raw) => raw.is_empty(),
        blocks::Block::CodeBlock { code, .. } => code.is_empty(),
        blocks::Block::Table(_) => false,
        blocks::Block::Callout { title, lines, .. } => {
            title.is_empty() && lines.iter().all(String::is_empty)
        }
    }
}

fn set_block_text(block: &mut blocks::Block, new_text: String) {
    match block {
        blocks::Block::Heading { text, .. }
        | blocks::Block::Paragraph(text)
        | blocks::Block::Checklist { text, .. }
        | blocks::Block::Bullet(text)
        | blocks::Block::Quote(text) => *text = new_text,
        blocks::Block::Blank => {
            if !new_text.is_empty() {
                *block = blocks::Block::Paragraph(new_text);
            }
        }
        blocks::Block::CodeBlock { code, .. } => *code = new_text,
        blocks::Block::Callout { .. } | blocks::Block::Table(_) => {
            let mut parsed = blocks::parse_blocks(&new_text);
            *block = match parsed.pop() {
                None => blocks::Block::Blank,
                Some(only) if parsed.is_empty() => only,
                // Text around the callout becomes its own blocks when the edit ends.
                _ => blocks::Block::Raw(new_text),
            };
        }
        blocks::Block::Frontmatter(raw) | blocks::Block::Raw(raw) => *raw = new_text,
    }
}

fn apply_format_to_block(block: &mut blocks::Block, action: FormatAction) {
    match action {
        FormatAction::CycleHeading => match block {
            blocks::Block::Heading { level, text } => {
                if *level >= 3 {
                    *block = blocks::Block::Paragraph(text.clone());
                } else {
                    *level += 1;
                }
            }
            blocks::Block::Paragraph(text)
            | blocks::Block::Bullet(text)
            | blocks::Block::Quote(text)
            | blocks::Block::Checklist { text, .. } => {
                *block = blocks::Block::Heading {
                    level: 1,
                    text: text.clone(),
                };
            }
            blocks::Block::Blank => {
                *block = blocks::Block::Heading {
                    level: 1,
                    text: String::new(),
                };
            }
            blocks::Block::CodeBlock { .. }
            | blocks::Block::Raw(_)
            | blocks::Block::Frontmatter(_)
            | blocks::Block::Table(_)
            | blocks::Block::Callout { .. } => {}
        },
        FormatAction::Bullet => match block {
            blocks::Block::Bullet(text) => *block = blocks::Block::Paragraph(text.clone()),
            blocks::Block::Paragraph(text)
            | blocks::Block::Heading { text, .. }
            | blocks::Block::Quote(text)
            | blocks::Block::Checklist { text, .. } => {
                *block = blocks::Block::Bullet(text.clone());
            }
            blocks::Block::Blank => *block = blocks::Block::Bullet(String::new()),
            blocks::Block::CodeBlock { .. }
            | blocks::Block::Raw(_)
            | blocks::Block::Frontmatter(_)
            | blocks::Block::Table(_)
            | blocks::Block::Callout { .. } => {}
        },
        FormatAction::Task => match block {
            blocks::Block::Checklist { text, .. } => {
                *block = blocks::Block::Paragraph(text.clone());
            }
            blocks::Block::Paragraph(text)
            | blocks::Block::Heading { text, .. }
            | blocks::Block::Bullet(text)
            | blocks::Block::Quote(text) => {
                *block = blocks::Block::Checklist {
                    checked: false,
                    text: text.clone(),
                };
            }
            blocks::Block::Blank => {
                *block = blocks::Block::Checklist {
                    checked: false,
                    text: String::new(),
                };
            }
            blocks::Block::CodeBlock { .. }
            | blocks::Block::Raw(_)
            | blocks::Block::Frontmatter(_)
            | blocks::Block::Table(_)
            | blocks::Block::Callout { .. } => {}
        },
        FormatAction::Bold | FormatAction::Italic | FormatAction::Code => match block {
            blocks::Block::Heading { text, .. }
            | blocks::Block::Paragraph(text)
            | blocks::Block::Checklist { text, .. }
            | blocks::Block::Bullet(text)
            | blocks::Block::Quote(text) => {
                *text = apply_format_to_line(text, action);
            }
            blocks::Block::Blank => {
                *block = blocks::Block::Paragraph(apply_format_to_line("", action));
            }
            blocks::Block::CodeBlock { .. }
            | blocks::Block::Raw(_)
            | blocks::Block::Frontmatter(_)
            | blocks::Block::Table(_)
            | blocks::Block::Callout { .. } => {}
        },
    }
}

fn load_code_editor_for_block(app: &mut App, idx: usize) {
    app.extra.picks = quick::Picks::default();
    if let Some(blocks::Block::Table(table)) = app.blocks.get(idx) {
        app.extra.cell = table.clamp(app.extra.cell);
        app.block_code_editor = text_editor::Content::with_text(table.cell(app.extra.cell));
        app.block_code_editor
            .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
        return;
    }
    match app.blocks.get(idx) {
        Some(blocks::Block::CodeBlock { code, .. }) => {
            app.block_code_editor = text_editor::Content::with_text(code);
        }
        Some(
            blocks::Block::Frontmatter(raw)
            | blocks::Block::Raw(raw)
            | blocks::Block::Callout { source: raw, .. },
        ) => {
            app.block_code_editor = text_editor::Content::with_text(raw);
        }
        Some(block) => {
            app.block_code_editor = text_editor::Content::with_text(&block_plain_text(block));
            app.block_code_editor
                .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
        }
        None => {
            app.block_code_editor = text_editor::Content::new();
        }
    }
}

fn block_editor_text(app: &App) -> String {
    let text = app.block_code_editor.text();
    text.strip_suffix('\n').map(ToOwned::to_owned).unwrap_or(text)
}

/// Reloads the open line editor when something else (a menu, undo, replace) changed its block.
fn sync_line_editor(app: &mut App) {
    let Some(idx) = app.editing_block else {
        return;
    };
    let is_stale = app.blocks.get(idx).is_some_and(|block| match block {
        // Spaces around the text belong to the table, not to the cell.
        blocks::Block::Table(table) => {
            table.cell(app.extra.cell) != block_editor_text(app).trim()
        }
        _ => blocks::is_line_block(block) && block_plain_text(block) != block_editor_text(app),
    });
    if is_stale {
        load_code_editor_for_block(app, idx);
    }
}

fn search_input_id() -> Id {
    Id::new("bedrock_search")
}

fn new_note_input_id() -> Id {
    Id::new("bedrock_new_note")
}

fn new_folder_input_id() -> Id {
    Id::new("bedrock_new_folder")
}

fn editor_id() -> Id {
    Id::new("bedrock_editor")
}

fn palette_input_id() -> Id {
    Id::new("bedrock_palette")
}

fn find_input_id() -> Id {
    Id::new("bedrock_find")
}

fn move_target_input_id() -> Id {
    Id::new("bedrock_move_target")
}

fn inline_prop_key_id() -> Id {
    Id::new("bedrock_inline_prop_key")
}

fn inspector_filter_input_id() -> Id {
    Id::new("bedrock_inspector_filter")
}

/// Extracts H1..=H4 headings as `(block_idx, level, text)` for the inspector outline.
pub fn extract_outline(blocks: &[blocks::Block]) -> Vec<(usize, u8, String)> {
    blocks
        .iter()
        .enumerate()
        .filter_map(|(idx, block)| match block {
            blocks::Block::Heading { level, text } if (1..=4).contains(level) => {
                Some((idx, *level, text.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Case-insensitive ordered subsequence match. Empty query matches all candidates.
pub fn fuzzy_match(query: &str, candidate: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let mut cand_chars = candidate.chars().flat_map(char::to_lowercase);
    q.chars()
        .all(|qc| cand_chars.any(|cc| cc == qc))
}

/// How well `query` fits a name; lower is better. `None` if it does not fit at all.
fn match_rank(query: &str, name: &str) -> Option<usize> {
    match name.find(query) {
        Some(0) if name.len() == query.len() => Some(0),
        Some(0) => Some(1),
        // At the start of a word.
        Some(at) if name[..at].ends_with([' ', '-', '_', '/', '(']) => Some(2),
        Some(_) => Some(3),
        None => {
            let words = query.split_whitespace();
            if words.clone().count() > 1 && words.clone().all(|word| name.contains(word)) {
                return Some(4);
            }
            fuzzy_match(query, name).then_some(5)
        }
    }
}

/// The notes that fit best, as title, path to show and file.
fn rank_notes<'a>(
    vault_root: &Path,
    notes: &'a [PathBuf],
    usage: &quick::Usage,
    query: &str,
    limit: usize,
) -> Vec<(String, String, &'a PathBuf)> {
    let query = search::fold(query.trim());
    let mut found: Vec<_> = notes
        .iter()
        .filter_map(|path| {
            let (title, label) = (note_title(path), display_note_label(vault_root, path));
            let in_title = match_rank(&query, &search::fold(&title));
            // A match only in the folder counts less than any in the name.
            let rank = in_title.or_else(|| match_rank(&query, &search::fold(&label)).map(|r| r + 6))?;
            let points = std::cmp::Reverse(usage.points(vault_root, path));
            Some((rank, points, title.chars().count(), title, label, path))
        })
        .collect();
    if query.is_empty() {
        // Used notes first, the rest as in the sidebar.
        found.sort_by_key(|note| note.1);
    } else {
        // Of notes that fit equally well, the one that is used more.
        found.sort_by(|a, b| (a.0, a.1, a.2, &a.3, &a.4).cmp(&(b.0, b.1, b.2, &b.3, &b.4)));
    }
    found.truncate(limit);
    found.into_iter().map(|(_, _, _, title, label, path)| (title, label, path)).collect()
}

fn bookmarks_path(vault_root: &Path) -> PathBuf {
    vault_root.join(".bedrock").join("bookmarks.txt")
}

pub fn load_bookmarks(vault_root: &Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(bookmarks_path(vault_root)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let key = line.trim();
        if !key.is_empty() && !out.iter().any(|existing: &String| existing == key) {
            out.push(key.to_string());
        }
    }
    out
}

pub fn save_bookmarks(vault_root: &Path, bookmarks: &[String]) {
    let path = bookmarks_path(vault_root);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut data = bookmarks.join("\n");
    if !data.is_empty() {
        data.push('\n');
    }
    let _ = std::fs::write(path, data.as_bytes());
}

fn close_palette(app: &mut App) {
    app.palette_open = false;
    app.palette_query.clear();
}

fn close_context_menu(app: &mut App) {
    app.context_menu.open = false;
    app.context_menu.submenu = None;
    app.context_menu.target_block = None;
}

fn wrap_marker(text: &str, open: &str, close: &str, sample: &str) -> String {
    if text.trim().is_empty() {
        format!("{open}{sample}{close}")
    } else {
        format!("{open}{text}{close}")
    }
}

fn block_plain_text(block: &blocks::Block) -> String {
    match block {
        blocks::Block::Heading { text, .. }
        | blocks::Block::Paragraph(text)
        | blocks::Block::Checklist { text, .. }
        | blocks::Block::Bullet(text)
        | blocks::Block::Quote(text)
        | blocks::Block::Raw(text)
        | blocks::Block::Frontmatter(text) => text.clone(),
        blocks::Block::CodeBlock { code, .. } => code.clone(),
        blocks::Block::Callout { source, .. } => source.clone(),
        blocks::Block::Table(table) => table.source(),
        blocks::Block::Blank => String::new(),
    }
}

fn block_text_for_conversion(block: &blocks::Block) -> Option<String> {
    match block {
        blocks::Block::Heading { text, .. }
        | blocks::Block::Paragraph(text)
        | blocks::Block::Checklist { text, .. }
        | blocks::Block::Bullet(text)
        | blocks::Block::Quote(text)
        | blocks::Block::Raw(text) => Some(text.clone()),
        blocks::Block::CodeBlock { code, .. } => Some(code.clone()),
        blocks::Block::Callout { lines, .. } => Some(lines.join("\n")),
        blocks::Block::Blank => Some(String::new()),
        blocks::Block::Frontmatter(_) | blocks::Block::Table(_) => None,
    }
}

fn push_undo_snapshot(app: &mut App) {
    let before = app.editor.text();
    app.history.push(before);
    app.last_typing_snapshot_at = None;
}

fn mutate_raw_editor(app: &mut App, f: impl FnOnce(&str) -> String) {
    push_undo_snapshot(app);
    let current = app.editor.text();
    let updated = f(&current);
    app.editor = NoteText::new(updated.as_str());
    app.blocks = blocks::parse_blocks(&updated);
    mark_dirty(app);
}

fn mutate_block_text(app: &mut App, target: Option<usize>, f: impl FnOnce(&str) -> String) {
    if app.blocks.is_empty() {
        app.blocks.push(blocks::Block::Paragraph(String::new()));
    }
    let idx = target.unwrap_or(app.blocks.len() - 1).min(app.blocks.len() - 1);
    if matches!(app.blocks.get(idx), Some(blocks::Block::Frontmatter(_))) {
        return;
    }
    let is_table = matches!(app.blocks.get(idx), Some(blocks::Block::Table(_)));
    if is_table && app.editing_block != Some(idx) {
        app.status = "Click a table cell first".to_string();
        return;
    }
    push_undo_snapshot(app);
    let cell = app.extra.cell;
    match app.blocks.get_mut(idx) {
        Some(blocks::Block::Table(table)) => {
            let updated = f(table.cell(cell));
            table.set_cell(cell, &updated);
        }
        Some(block) => {
            let updated = f(&block_plain_text(block));
            set_block_text(block, updated);
        }
        None => {}
    }
    sync_editor_from_blocks(app);
}

/// Adds an empty table below the target block and opens its first cell.
fn insert_table(app: &mut App, target: Option<usize>) -> Task<Message> {
    push_undo_snapshot(app);
    let last = app.blocks.len().checked_sub(1);
    let at = target.or(last).filter(|&i| i < app.blocks.len());
    let table = blocks::Block::Table(table::Table::new());
    let idx = match at {
        Some(i) if app.blocks[i] == blocks::Block::Blank => {
            app.blocks[i] = table;
            i
        }
        Some(i) => {
            app.blocks.splice(i + 1..i + 1, [blocks::Block::Blank, table]);
            i + 2
        }
        None => {
            app.blocks.push(table);
            0
        }
    };
    // Text right below would become part of the table.
    if app.blocks.get(idx + 1).is_some_and(|next| *next != blocks::Block::Blank) {
        app.blocks.insert(idx + 1, blocks::Block::Blank);
    }
    sync_editor_from_blocks(app);
    update(app, Message::EditCell(idx, 0, 0))
}

fn insert_block_at_target(app: &mut App, target: Option<usize>, new_block: blocks::Block) {
    push_undo_snapshot(app);
    match target.and_then(|i| app.blocks.get(i).map(|b| (i, b))) {
        Some((i, blocks::Block::Blank)) => {
            app.blocks[i] = new_block;
        }
        Some((i, _)) => {
            let insert_at = (i + 1).min(app.blocks.len());
            app.blocks.insert(insert_at, new_block);
        }
        None => {
            app.blocks.push(new_block);
        }
    }
    sync_editor_from_blocks(app);
}

/// The wrong word at the cursor of the edited line, with its place in the line.
fn wrong_word(app: &App, target: Option<usize>) -> Option<(std::ops::Range<usize>, String)> {
    let block = app.blocks.get(app.editing_block?)?;
    if !app.options.spelling || target != app.editing_block || !blocks::is_line_block(block) {
        return None;
    }
    let line = block_editor_text(app);
    let place = app.block_code_editor.cursor().position;
    let range = spell::wrong_word_at(&line, place.column).filter(|_| place.line == 0)?;
    let word = line[range.clone()].to_string();
    Some((range, word))
}

fn apply_context_action(
    app: &mut App,
    action: context_menu::ContextAction,
) -> Task<Message> {
    use context_menu::ContextAction as A;

    if matches!(action, A::Paste | A::PastePlain) {
        let plain = matches!(action, A::PastePlain);
        let fallback_target = app.context_menu.target_block.or(app.editing_block);
        app.context_menu.open = false;
        app.context_menu.submenu = None;
        app.context_menu.target_block = fallback_target;
        return iced::clipboard::read().map(move |text| Message::ClipboardPaste { text, plain });
    }

    let target = app.context_menu.target_block.take().or(app.editing_block);
    let spelling = app.context_menu.spelling.take();
    close_context_menu(app);

    match action {
        A::MoveToNewNote => {
            if let Err(problem) = composer::extract(app, target) {
                app.status = problem;
            }
        }
        A::LearnWord => {
            if let Some((word, _)) = spelling {
                spell::learn(&word);
                // A new editor marks its words again.
                if let Some(idx) = app.editing_block {
                    load_code_editor_for_block(app, idx);
                }
            }
        }
        A::Spelling(number) => {
            let better = spelling.and_then(|(_, better)| better.into_iter().nth(number));
            if let (Some((range, _)), Some(better)) = (wrong_word(app, target), better) {
                let mut line = block_editor_text(app);
                line.replace_range(range, &better);
                app.block_code_editor.perform(text_editor::Action::SelectAll);
                let paste = text_editor::Edit::Paste(std::sync::Arc::new(line));
                return handle_message(app, Message::BlockCodeAction(text_editor::Action::Edit(paste)));
            }
        }
        A::AddLink => {
            if app.raw_mode {
                mutate_raw_editor(app, |cur| format!("{cur}[[Note]]"));
            } else {
                mutate_block_text(app, target, |t| format!("{t}[[Note]]"));
            }
        }
        A::AddExternalLink => {
            if app.raw_mode {
                mutate_raw_editor(app, |cur| format!("{cur}[link](https://)"));
            } else {
                mutate_block_text(app, target, |t| format!("{t}[link](https://)"));
            }
        }
        A::FormatBold
        | A::FormatItalic
        | A::FormatStrike
        | A::FormatInlineCode
        | A::FormatHighlight => {
            let (open, close, sample) = match action {
                A::FormatBold => ("**", "**", "bold"),
                A::FormatItalic => ("*", "*", "italic"),
                A::FormatStrike => ("~~", "~~", "text"),
                A::FormatInlineCode => ("`", "`", "code"),
                _ => ("==", "==", "highlight"),
            };
            if app.raw_mode {
                let cursor_line = app.editor.cursor_line();
                mutate_raw_editor(app, |cur| {
                    let trailing = cur.ends_with('\n');
                    let mut lines: Vec<String> = cur.lines().map(ToOwned::to_owned).collect();
                    if lines.is_empty() {
                        return wrap_marker("", open, close, sample);
                    }
                    let line_idx = cursor_line.min(lines.len() - 1);
                    lines[line_idx] = wrap_marker(lines[line_idx].trim(), open, close, sample);
                    let mut out = lines.join("\n");
                    if trailing {
                        out.push('\n');
                    }
                    out
                });
            } else {
                mutate_block_text(app, target, |t| wrap_marker(t, open, close, sample));
            }
        }
        A::ParaH1
        | A::ParaH2
        | A::ParaH3
        | A::ParaBody
        | A::ParaBullet
        | A::ParaChecklist
        | A::ParaQuote
        | A::ParaCodeBlock => {
            if app.raw_mode {
                let prefix = match action {
                    A::ParaH1 => "# ",
                    A::ParaH2 => "## ",
                    A::ParaH3 => "### ",
                    A::ParaBullet => "- ",
                    A::ParaChecklist => "- [ ] ",
                    A::ParaQuote => "> ",
                    A::ParaCodeBlock => "```\n",
                    _ => "",
                };
                let suffix = if matches!(action, A::ParaCodeBlock) {
                    "\n```"
                } else {
                    ""
                };
                let cursor_line = app.editor.cursor_line();
                mutate_raw_editor(app, |cur| {
                    let trailing = cur.ends_with('\n');
                    let mut lines: Vec<String> = cur.lines().map(ToOwned::to_owned).collect();
                    if lines.is_empty() {
                        return format!("{prefix}{suffix}");
                    }
                    let line_idx = cursor_line.min(lines.len() - 1);
                    lines[line_idx] = format!("{prefix}{}{suffix}", lines[line_idx]);
                    let mut out = lines.join("\n");
                    if trailing {
                        out.push('\n');
                    }
                    out
                });
            } else if let Some(idx) = target.filter(|&i| i < app.blocks.len()) {
                if let Some(body) = block_text_for_conversion(&app.blocks[idx]) {
                    push_undo_snapshot(app);
                    app.blocks[idx] = match action {
                        A::ParaH1 => blocks::Block::Heading {
                            level: 1,
                            text: body,
                        },
                        A::ParaH2 => blocks::Block::Heading {
                            level: 2,
                            text: body,
                        },
                        A::ParaH3 => blocks::Block::Heading {
                            level: 3,
                            text: body,
                        },
                        A::ParaBullet => blocks::Block::Bullet(body),
                        A::ParaChecklist => blocks::Block::Checklist {
                            checked: false,
                            text: body,
                        },
                        A::ParaQuote => blocks::Block::Quote(body),
                        A::ParaCodeBlock => blocks::Block::CodeBlock {
                            lang: String::new(),
                            code: body,
                            fence: blocks::Fence::default(),
                        },
                        _ => blocks::Block::Paragraph(body),
                    };
                    if app.editing_block == Some(idx) {
                        load_code_editor_for_block(app, idx);
                    }
                    sync_editor_from_blocks(app);
                }
            } else {
                let new_block = match action {
                    A::ParaH1 => blocks::Block::Heading {
                        level: 1,
                        text: String::new(),
                    },
                    A::ParaH2 => blocks::Block::Heading {
                        level: 2,
                        text: String::new(),
                    },
                    A::ParaH3 => blocks::Block::Heading {
                        level: 3,
                        text: String::new(),
                    },
                    A::ParaBullet => blocks::Block::Bullet(String::new()),
                    A::ParaChecklist => blocks::Block::Checklist {
                        checked: false,
                        text: String::new(),
                    },
                    A::ParaQuote => blocks::Block::Quote(String::new()),
                    A::ParaCodeBlock => blocks::Block::CodeBlock {
                        lang: String::new(),
                        code: String::new(),
                        fence: blocks::Fence::default(),
                    },
                    _ => blocks::Block::Paragraph(String::new()),
                };
                insert_block_at_target(app, None, new_block);
            }
        }
        A::InsertTemplate => {
            return update(app, Message::OpenTemplatesPalette);
        }
        A::InsertDailyLink => {
            let link = format!("[[{}/{}]]", app.vault_config.daily_folder, today_date());
            if app.raw_mode {
                mutate_raw_editor(app, |cur| format!("{cur}{link}"));
            } else {
                mutate_block_text(app, target, |t| format!("{t}{link}"));
            }
        }
        A::InsertCallout => {
            if app.raw_mode {
                mutate_raw_editor(app, |cur| {
                    if cur.is_empty() || cur.ends_with('\n') {
                        format!("{cur}> [!note]\n> ")
                    } else {
                        format!("{cur}\n> [!note]\n> ")
                    }
                });
            } else {
                insert_block_at_target(
                    app,
                    target,
                    blocks::Block::Callout {
                        kind: "note".to_string(),
                        title: String::new(),
                        lines: vec![String::new()],
                        source: "> [!note]\n>".to_string(),
                        body: vec![blocks::Block::Blank],
                        folds: None,
                    },
                );
            }
        }
        A::InsertTable => {
            if app.raw_mode {
                mutate_raw_editor(app, |cur| {
                    let gap = match cur {
                        "" => "",
                        _ if cur.ends_with("\n\n") => "",
                        _ if cur.ends_with('\n') => "\n",
                        _ => "\n\n",
                    };
                    format!("{cur}{gap}{}\n", table::Table::new().source())
                });
            } else {
                return insert_table(app, target);
            }
        }
        A::InsertHr => {
            if app.raw_mode {
                mutate_raw_editor(app, |cur| {
                    if cur.is_empty() || cur.ends_with('\n') {
                        format!("{cur}---\n")
                    } else {
                        format!("{cur}\n---\n")
                    }
                });
            } else {
                insert_block_at_target(app, target, blocks::Block::Raw("---".to_string()));
            }
        }
        A::Copy => {
            let copied = if app.raw_mode {
                app.editor.text()
            } else if let Some(idx) = target.filter(|&i| i < app.blocks.len()) {
                block_plain_text(&app.blocks[idx])
            } else {
                app.editor.text()
            };
            return iced::clipboard::write(copied);
        }
        A::Cut => {
            if app.raw_mode {
                let cut = app.editor.text();
                push_undo_snapshot(app);
                app.editor = NoteText::default();
                app.blocks = Vec::new();
                mark_dirty(app);
                return iced::clipboard::write(cut);
            } else if let Some(idx) = target.filter(|&i| i < app.blocks.len()) {
                let cut = block_plain_text(&app.blocks[idx]);
                push_undo_snapshot(app);
                if let Some(block) = app.blocks.get_mut(idx) {
                    set_block_text(block, String::new());
                }
                if app.editing_block == Some(idx) {
                    load_code_editor_for_block(app, idx);
                }
                sync_editor_from_blocks(app);
                return iced::clipboard::write(cut);
            }
        }
        A::SelectAll => {
            if app.raw_mode {
                app.editor.perform(text_editor::Action::SelectAll);
                return operation::focus(editor_id());
            } else if let Some(idx) = target.filter(|&i| i < app.blocks.len()) {
                app.editing_block = Some(idx);
                load_code_editor_for_block(app, idx);
                app.block_code_editor
                    .perform(text_editor::Action::SelectAll);
                if app.blocks.get(idx).is_some_and(blocks::is_line_block) {
                    return operation::focus(blocks::block_input_id(idx));
                }
            } else if !app.blocks.is_empty() {
                let idx = 0;
                app.editing_block = Some(idx);
                load_code_editor_for_block(app, idx);
                return operation::focus(blocks::block_input_id(idx));
            }
        }
        A::Paste | A::PastePlain => {}
    }

    Task::none()
}

fn apply_clipboard_paste(app: &mut App, raw_text: String, plain: bool) {
    let target = app.context_menu.target_block.take().or(app.editing_block);
    let content = if plain {
        context_menu::strip_markdown_plain(&raw_text)
    } else {
        raw_text
    };
    if content.is_empty() {
        return;
    }
    if app.raw_mode {
        mutate_raw_editor(app, |cur| format!("{cur}{content}"));
    } else {
        mutate_block_text(app, target, |t| format!("{t}{content}"));
        if let Some(idx) = target.filter(|&i| i < app.blocks.len()) {
            if app.editing_block == Some(idx) {
                load_code_editor_for_block(app, idx);
            }
        }
    }
}

/// Validates and resolves a user-provided vault directory path without canonicalizing (`\\?\`).
pub fn validate_vault_path(raw: &str) -> Result<PathBuf, &'static str> {
    let trimmed = raw.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .map(str::trim)
        .unwrap_or(trimmed);

    if unquoted.is_empty() {
        return Err("Vault path cannot be empty");
    }

    let raw_path = PathBuf::from(unquoted);
    let resolved = if raw_path.is_relative() {
        std::env::current_dir()
            .map(|cwd| cwd.join(&raw_path))
            .unwrap_or(raw_path)
    } else {
        raw_path
    };

    if resolved.exists() && !resolved.is_dir() {
        return Err("Vault path is a file, not a directory");
    }

    Ok(resolved)
}

const MAX_RECENT_VAULTS: usize = 8;
const SIDEBAR_FOOTER_HEIGHT: f32 = 36.0;
const VAULT_POPOVER_WIDTH: f32 = 236.0;

fn normalized_vault_key(path: &Path) -> String {
    let s = path.to_string_lossy();
    let trimmed = s.trim().replace('/', "\\");
    let mut out = trimmed.trim_end_matches('\\');
    if out.is_empty() {
        out = trimmed.as_str();
    } else if out.len() == 2 && out.as_bytes().get(1) == Some(&b':') {
        return format!("{}\\", out.to_lowercase());
    }
    out.to_lowercase()
}

pub fn parse_recent_vaults(raw: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = PathBuf::from(trimmed);
        let key = normalized_vault_key(&path);
        if seen.insert(key) {
            out.push(path);
            if out.len() >= MAX_RECENT_VAULTS {
                break;
            }
        }
    }
    out
}

pub fn serialize_recent_vaults(vaults: &[PathBuf]) -> String {
    let mut out = String::new();
    for v in vaults.iter().take(MAX_RECENT_VAULTS) {
        let s = v.to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

pub fn push_recent_vault(list: &mut Vec<PathBuf>, path: PathBuf) {
    let key = normalized_vault_key(&path);
    list.retain(|existing| normalized_vault_key(existing) != key);
    list.insert(0, path);
    if list.len() > MAX_RECENT_VAULTS {
        list.truncate(MAX_RECENT_VAULTS);
    }
}

pub fn remove_recent_vault(list: &mut Vec<PathBuf>, path: &Path) {
    let key = normalized_vault_key(path);
    list.retain(|existing| normalized_vault_key(existing) != key);
}

fn recent_vaults_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|dir| PathBuf::from(dir).join("BedRock").join("recent_vaults.txt"))
}

fn load_recent_vaults() -> Vec<PathBuf> {
    let Some(cfg) = recent_vaults_config_path() else {
        return Vec::new();
    };
    match std::fs::read_to_string(cfg) {
        Ok(raw) => parse_recent_vaults(&raw),
        Err(_) => Vec::new(),
    }
}

fn persist_recent_vaults(vaults: &[PathBuf]) {
    if cfg!(test) {
        return;
    }
    let Some(cfg) = recent_vaults_config_path() else {
        return;
    };
    if let Some(parent) = cfg.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(cfg, serialize_recent_vaults(vaults).as_bytes());
}

fn last_vault_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|dir| PathBuf::from(dir).join("BedRock").join("last_vault.txt"))
}

fn prefs_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|dir| PathBuf::from(dir).join("BedRock").join("prefs.txt"))
}

fn load_app_prefs() -> AppPrefs {
    let Some(cfg) = prefs_config_path() else {
        return AppPrefs::default();
    };
    match std::fs::read_to_string(cfg) {
        Ok(raw) => parse_app_prefs(&raw),
        Err(_) => AppPrefs::default(),
    }
}

fn persist_app_prefs(app: &App) {
    if cfg!(test) || app.extra.is_extra_window {
        return;
    }
    let Some(cfg) = prefs_config_path() else {
        return;
    };
    if let Some(parent) = cfg.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let prefs = AppPrefs {
        font_choice: app.font_choice,
        font_size: app.font_size,
        readable_line_length: app.readable_line_length,
        column_width: app.column_width,
        line_height: app.line_height,
        show_formatting_bar: app.show_formatting_bar,
        theme_preset: app.theme_preset,
        feat_backlinks: app.feat_backlinks,
        feat_board: app.feat_board,
        feat_daily_notes: app.feat_daily_notes,
        feat_snapshots: app.feat_snapshots,
        feat_templates: app.feat_templates,
        ribbon_hidden: app.ribbon_hidden,
        ribbon_show_board: app.ribbon_show_board,
        ribbon_show_daily: app.ribbon_show_daily,
        ribbon_show_templates: app.ribbon_show_templates,
        left_sidebar_width: app.left_sidebar_width,
        right_sidebar_width: app.right_sidebar_width,
        options: app.options.clone(),
    };
    let _ = std::fs::write(cfg, serialize_app_prefs(&prefs).as_bytes());
}

fn load_last_vault() -> Option<PathBuf> {
    let cfg = last_vault_config_path()?;
    let raw = std::fs::read_to_string(cfg).ok()?;
    let path = validate_vault_path(&raw).ok()?;
    path.is_dir().then_some(path)
}

fn persist_last_vault(vault_root: &Path) {
    if cfg!(test) {
        return;
    }
    let Some(cfg) = last_vault_config_path() else {
        return;
    };
    if let Some(parent) = cfg.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(cfg, vault_root.to_string_lossy().as_bytes());
}

/// ` (links updated in 3 notes)`, or nothing.
fn relinked_note(count: usize) -> String {
    match count {
        0 => String::new(),
        n => format!(" (links updated in {})", format_note_count(n)),
    }
}

fn vault_folder_name(vault_root: &Path) -> String {
    vault_root
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| vault_root.to_string_lossy().into_owned())
}

/// Watches the vault for changes by other programs. The text says what went wrong.
type Watch = (Option<notify::RecommendedWatcher>, Option<Receiver<vault::VaultEvent>>, Option<String>);

fn start_watcher(vault_root: &Path) -> Watch {
    match vault::watch_vault(vault_root) {
        Ok((watcher, rx)) => (Some(watcher), Some(rx), None),
        Err(err) => (None, None, Some(format!("Watcher unavailable: {err}"))),
    }
}

/// Deletes the search index that versions before this one kept in the vault.
fn remove_old_index(vault_root: &Path) {
    let index = vault_root.join(".bedrock").join("index");
    if index.join("meta.json").is_file() {
        // It is only a leftover, so nothing depends on this working.
        let _ = std::thread::Builder::new().spawn(move || std::fs::remove_dir_all(index));
    }
}

/// The note behind the dashboard at start: the last one, or simply the first.
fn start_note(app: &App) -> Option<PathBuf> {
    let last = app
        .options
        .last_note
        .as_ref()
        .filter(|note| app.notes.contains(note))
        .cloned();
    last.or_else(|| app.notes.first().cloned())
}

/// Reads the vault again after folders were hidden or shown.
fn reload_vault(app: &mut App) {
    flush_all_pending_saves(app);
    if cfg!(test) {
        let _ = loading::start(app, false);
    } else {
        app.extra.wants_reload = true;
    }
}

pub fn boot() -> (App, Task<Message>) {
    let started = Instant::now();
    hotkeys::load();
    let start = launch::start();
    let is_extra_window = start.note.is_some();
    let mut recent_vaults = load_recent_vaults();
    let known_root = start.vault.or_else(load_last_vault);
    // A new user chooses the folder on the welcome page. Until then nothing is made or read.
    let is_new_user = known_root.is_none() && recent_vaults.is_empty();
    let raw_root = known_root.unwrap_or_else(|| {
        if is_new_user { welcome::suggested_vault() } else { PathBuf::from("./vault") }
    });
    let vault_root = if raw_root.is_relative() {
        std::env::current_dir()
            .map(|cwd| cwd.join(&raw_root))
            .unwrap_or(raw_root)
    } else {
        raw_root
    };

    let mut create_err: Option<String> = None;
    if !is_new_user && !vault_root.exists() {
        if let Err(err) = std::fs::create_dir_all(&vault_root) {
            create_err = Some(format!("Failed to create vault dir: {err}"));
        }
    }

    let vault_config = VaultConfig::load(&vault_root).unwrap_or_default();
    let (_watcher, watch_rx, watch_problem) =
        if is_new_user { (None, None, None) } else { start_watcher(&vault_root) };

    let prefs = load_app_prefs();
    let bookmarks = load_bookmarks(&vault_root);
    if !is_new_user && !is_extra_window {
        push_recent_vault(&mut recent_vaults, vault_root.clone());
        persist_recent_vaults(&recent_vaults);
    }

    let mut app = App {
        vault_input: vault_root.to_string_lossy().into_owned(),
        vault_switcher_open: false,
        vault_footer_hovered: false,
        manage_vaults_open: false,
        recent_vaults,
        menu_open: false,
        inspector_open: false,
        inspector_tab: InspectorTab::Backlinks,
        inspector_show_context: false,
        inspector_expand_all: true,
        inspector_sort_desc: false,
        inspector_filter_open: false,
        inspector_filter: String::new(),
        linked_expanded: true,
        unlinked_expanded: true,
        linked_snippets: Vec::new(),
        unlinked_mentions: Vec::new(),
        unlinked_cache_key: None,
        open_tabs_menu_open: false,
        sidebar_open: true,
        sidebar_tab: SidebarTab::Files,
        left_sidebar_width: clamp_left_sidebar_width(prefs.left_sidebar_width),
        right_sidebar_width: clamp_right_sidebar_width(prefs.right_sidebar_width),
        dragging_splitter: None,
        hovered_splitter: None,
        drag_start_x: 0.0,
        drag_start_width: 0.0,
        settings_open: false,
        settings_tab: settings::SettingsTab::Appearance,
        settings_query: String::new(),
        feat_backlinks: prefs.feat_backlinks,
        feat_board: prefs.feat_board,
        feat_daily_notes: prefs.feat_daily_notes,
        feat_snapshots: prefs.feat_snapshots,
        feat_templates: prefs.feat_templates,
        cursor_pos: Point::ORIGIN,
        window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        ribbon_menu_open: false,
        ribbon_menu_pos: Point::ORIGIN,
        context_menu: context_menu::EditorContextMenu::default(),
        ribbon_hidden: prefs.ribbon_hidden,
        ribbon_show_board: prefs.ribbon_show_board,
        ribbon_show_daily: prefs.ribbon_show_daily,
        ribbon_show_templates: prefs.ribbon_show_templates,
        prop_key_input: String::new(),
        prop_val_input: String::new(),
        props_collapsed: false,
        note_date_fallback: String::new(),
        inline_tag_input: String::new(),
        adding_property_inline: false,
        inline_prop_key: String::new(),
        inline_prop_val: String::new(),
        moving_note: false,
        move_target_input: String::new(),
        snapshots_open: false,
        find_open: false,
        find_query: String::new(),
        replace_query: String::new(),
        bookmarks,
        palette_open: false,
        palette_query: String::new(),
        palette_submode: PaletteSubmode::Templates,
        palette_templates: Vec::new(),
        palette_snapshots: Vec::new(),
        vault_root,
        notes: Vec::new(),
        assets: Vec::new(),
        selected_note: None,
        open_tabs: Vec::new(),
        active_tab: 0,
        nav_history: Vec::new(),
        nav_history_idx: 0,
        editor: NoteText::default(),
        blocks: Vec::new(),
        editing_block: None,
        block_code_editor: text_editor::Content::new(),
        editing: false,
        raw_mode: false,
        font_choice: prefs.font_choice,
        font_size: prefs.font_size,
        readable_line_length: prefs.readable_line_length,
        column_width: prefs.column_width,
        line_height: prefs.line_height,
        show_formatting_bar: prefs.show_formatting_bar,
        theme_preset: prefs.theme_preset,
        is_dirty: false,
        dirty_since: None,
        last_written_note: None,
        last_titlebar_click: None,
        window_close_hovered: false,
        history: UndoHistory::default(),
        last_typing_snapshot_at: None,
        mode: ViewMode::Note,
        last_content_mode: ViewMode::Note,
        board: Board::default(),
        new_card_inputs: Vec::new(),
        board_filter: String::new(),
        board_priority_filter: None,
        board_tag_filter: None,
        board_hide_done: false,
        adding_column: false,
        new_column_title: String::new(),
        renaming_column: None,
        rename_column_input: String::new(),
        editing_card: None,
        edit_card_input: String::new(),
        adding_card_col: None,
        new_note_name: String::new(),
        creating_note: false,
        creating_folder: false,
        new_folder_input: String::new(),
        search_query: String::new(),
            finder: finder::Finder::default(),
        collapsed_dirs: HashSet::new(),
        rename_input: String::new(),
        rename_active: false,
        confirm_delete: false,
        graph: KnowledgeGraph::new(),
        options: prefs.options,
        extra: Extra::default(),
        vault_config,
        tree: Vec::new(),
        tree_key: None,
        status: String::new(),
        home_icon_cache: canvas::Cache::new(),
        _watcher,
        watch_rx,
    };

    app.extra.is_extra_window = is_extra_window;
    app.extra.link = start.link;
    if is_extra_window {
        app.sidebar_open = false;
        app.ribbon_hidden = true;
    }
    app.raw_mode = app.options.open_in_source;
    app.extra.no_animation = !platform::allows_animation();
    motion::allow(!app.extra.no_animation);
    // The note of the last time needs no list of all notes, so it is there at once.
    let last = app.options.last_note.clone().filter(|note| note.starts_with(&app.vault_root) && note.is_file());
    if let Some(note) = start.note.or(last) {
        open_note_in_tab(&mut app, note, true);
    }
    if !is_new_user && !is_extra_window {
        layouts::start(&mut app);
        home::open(&mut app);
    }
    if let Some(problem) = create_err.or(watch_problem) {
        app.status = problem;
    }
    let task = if is_new_user {
        app.extra.welcome = Some(welcome::Welcome::default());
        Task::none()
    } else {
        loading::start(&mut app, true)
    };
    refresh_tree(&mut app);
    extras::poll(&mut app);
    extras::refresh_look(&mut app);
    app.extra.startup_ms = started.elapsed().as_millis();
    (app, task)
}

#[cfg(not(test))]
static LAST_CURSOR: std::sync::OnceLock<std::sync::Mutex<Option<Point>>> =
    std::sync::OnceLock::new();
#[cfg(test)]
thread_local! {
    static TEST_LAST_CURSOR: std::cell::Cell<Option<Point>> = const { std::cell::Cell::new(None) };
    static TEST_TRACK_CURSOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(not(test))]
static TRACK_CURSOR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn set_track_cursor(active: bool) {
    #[cfg(test)]
    {
        TEST_TRACK_CURSOR.with(|c| c.set(active));
    }
    #[cfg(not(test))]
    {
        TRACK_CURSOR.store(active, std::sync::atomic::Ordering::Relaxed);
    }
}

fn is_tracking_cursor() -> bool {
    #[cfg(test)]
    {
        TEST_TRACK_CURSOR.with(|c| c.get())
    }
    #[cfg(not(test))]
    {
        TRACK_CURSOR.load(std::sync::atomic::Ordering::Relaxed)
    }
}

fn set_last_cursor(pos: Point) {
    #[cfg(test)]
    {
        TEST_LAST_CURSOR.with(|c| c.set(Some(pos)));
    }
    #[cfg(not(test))]
    {
        if let Ok(mut guard) = LAST_CURSOR
            .get_or_init(|| std::sync::Mutex::new(None))
            .lock()
        {
            *guard = Some(pos);
        }
    }
}

pub fn last_cursor_pos() -> Option<Point> {
    #[cfg(test)]
    {
        TEST_LAST_CURSOR.with(|c| c.get())
    }
    #[cfg(not(test))]
    {
        LAST_CURSOR
            .get_or_init(|| std::sync::Mutex::new(None))
            .lock()
            .ok()
            .and_then(|guard| *guard)
    }
}

fn handle_event(
    event: Event,
    status: iced::event::Status,
    id: iced::window::Id,
) -> Option<Message> {
    handle_event_with_tracking(event, status, id, is_tracking_cursor())
}

/// While slides are shown, the keys turn the pages.
fn handle_event_with_slides(
    event: Event,
    status: iced::event::Status,
    id: iced::window::Id,
) -> Option<Message> {
    if matches!(event, Event::Keyboard(_)) { slides::key(&event) } else { handle_event(event, status, id) }
}

/// During the tour, the keys go through its steps.
fn handle_event_with_tour(
    event: Event,
    status: iced::event::Status,
    id: iced::window::Id,
) -> Option<Message> {
    if matches!(event, Event::Keyboard(_)) { tour::key(&event) } else { handle_event(event, status, id) }
}

/// Shortcuts would change the vault behind the welcome page.
fn handle_event_without_keys(
    event: Event,
    status: iced::event::Status,
    id: iced::window::Id,
) -> Option<Message> {
    if matches!(event, Event::Keyboard(_)) { None } else { handle_event(event, status, id) }
}

fn handle_event_with_tracking(
    event: Event,
    status: iced::event::Status,
    _id: iced::window::Id,
    track_cursor: bool,
) -> Option<Message> {
    match event {
        Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            set_last_cursor(position);
            return if track_cursor {
                Some(Message::CursorMoved(position))
            } else {
                None
            };
        }
        Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            if track_cursor {
                return Some(Message::SplitterRelease);
            }
        }
        Event::Window(iced::window::Event::Rescaled(scale)) => {
            return Some(Message::Extra(Change::Rescaled(scale)));
        }
        Event::Window(iced::window::Event::Resized(size)) => {
            return Some(Message::WindowResized(size));
        }
        _ => {}
    }
    let Event::Keyboard(iced::keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        ..
    }) = event
    else {
        return None;
    };
    use iced::keyboard::{Key, key::Named};
    if !modifiers.control() && !modifiers.alt() && !modifiers.shift() {
        if key == Key::Named(Named::Escape) {
            return Some(Message::DismissTransient);
        }
        if status == iced::event::Status::Ignored && key == Key::Named(Named::Backspace) {
            return Some(Message::DeleteEmptyBlock);
        }
    }
    let keys = hotkeys::combo(&key, physical_key, modifiers)?;
    if hotkeys::is_recording() {
        return Some(Message::Extra(Change::HotkeyPressed(keys)));
    }
    hotkeys::message_for(&keys)
}

pub fn subscription(app: &App) -> Subscription<Message> {
    set_track_cursor(app.dragging_splitter.is_some() || app.extra.drag.is_some());
    let keys = if app.extra.welcome.is_some() {
        iced::event::listen_with(handle_event_without_keys)
    } else if app.extra.tour.is_some() {
        iced::event::listen_with(handle_event_with_tour)
    } else if app.extra.slides.is_some() {
        iced::event::listen_with(handle_event_with_slides)
    } else {
        iced::event::listen_with(handle_event)
    };
    let tick = iced::time::every(Duration::from_millis(500)).filter_map(|_| quiet::look());
    let close = iced::window::close_requests().map(Message::WindowCloseRequested);
    Subscription::batch([tick, keys, close])
}

fn upsert_note_in_state(app: &mut App, path: PathBuf, content: &str) -> PathBuf {
    let stored_path = app
        .notes
        .iter()
        .find(|p| same_note(&app.vault_root, p, &path))
        .cloned()
        .unwrap_or_else(|| {
            app.notes.push(path.clone());
            app.notes.sort();
            path
        });
    app.graph.update_note(stored_path.clone(), content);
    split::note_changed(app, &stored_path, content);
    invalidate_unlinked_cache(app);
    refresh_backlinks_data_if_needed(app);
    app.finder.mark_stale();
    stored_path
}

/// Puts another text into the open note. Undo brings the old one back.
fn replace_text(app: &mut App, content: &str) {
    app.history.push(app.editor.text());
    app.last_typing_snapshot_at = None;
    app.editor = NoteText::new(content);
    app.blocks = blocks::parse_blocks(content);
    app.editing_block = None;
    app.block_code_editor = text_editor::Content::new();
    app.board = kanban::parse_all_tasks(content);
    app.new_card_inputs = vec![String::new(); app.board.columns.len()];
}

/// Replaces and saves the open note, and keeps the current version in its history.
fn restore_text(app: &mut App, content: &str, status: &str) {
    flush_all_pending_saves(app);
    let Some(note) = app.selected_note.clone() else {
        return;
    };
    if let Err(err) = snapshots::create_snapshot(&app.vault_root, &note) {
        app.status = format!("Not restored, because no copy could be made: {err}");
        return;
    }
    replace_text(app, content);
    save_current_note(app);
    if app.status.is_empty() {
        app.status = status.to_string();
    }
}

/// Another program or device changed the open note while it is edited here.
fn bring_together(app: &mut App, path: &Path, theirs: &str) {
    let rel = display_relative(&app.vault_root, path);
    let base = app.last_written_note.as_ref().filter(|(note, _)| same_note(&app.vault_root, note, path));
    let merged = base.and_then(|(_, base)| merge::three_way(base, app.editor.as_str(), theirs));
    let _ = snapshots::create_snapshot(&app.vault_root, path);
    if let Some(merged) = merged {
        replace_text(app, &merged);
        app.last_written_note = Some((path.to_path_buf(), theirs.to_string()));
        mark_dirty(app);
        app.status = format!("{rel} was changed elsewhere too. Both changes are in it now");
        return;
    }
    // The same lines: the note here goes on, the other version gets a file of its own.
    let stamp = templates::today_date();
    let title = note_title(path);
    let copy = (1..100)
        .map(|number| if number == 1 { format!("{title}.conflict-{stamp}.md") } else { format!("{title}.conflict-{stamp}-{number}.md") })
        .map(|name| path.with_file_name(name))
        .find(|copy| !copy.exists());
    app.status = match copy.map(|copy| vault::write_note(&copy, theirs).map(|()| copy)) {
        Some(Ok(copy)) => {
            app.last_written_note = Some((path.to_path_buf(), theirs.to_string()));
            let name = note_title(&copy);
            upsert_note_in_state(app, copy, theirs);
            format!("Both sides changed the same lines. The other version is in {name}")
        }
        _ => format!("{rel} was changed elsewhere too. That version is in Version history"),
    };
}

fn is_self_write(app: &App, path: &Path, content: &str) -> bool {
    app.last_written_note
        .as_ref()
        .is_some_and(|(last_path, last_content)| {
            same_note(&app.vault_root, last_path, path) && last_content == content
        })
}

fn apply_vault_event(app: &mut App, event: vault::VaultEvent) {
    match event {
        vault::VaultEvent::Other(path) => {
            if is_under_dot_dir(&app.vault_root, &path)
                || app.vault_config.is_excluded(&app.vault_root, &path)
            {
                return;
            }
            if vault::is_asset(&path) {
                app.extra.has_new_files = true;
            } else {
                folders::check_outside_change(app, &path);
            }
        }
        vault::VaultEvent::Created(path) => {
            if is_under_dot_dir(&app.vault_root, &path)
                || app.vault_config.is_excluded(&app.vault_root, &path)
            {
                return;
            }
            if let Ok(content) = vault::read_note(&path) {
                let _ = upsert_note_in_state(app, path, &content);
            }
        }
        vault::VaultEvent::Modified(path) => {
            if is_under_dot_dir(&app.vault_root, &path)
                || app.vault_config.is_excluded(&app.vault_root, &path)
            {
                return;
            }
            if let Ok(content) = vault::read_note(&path) {
                let is_selected = app
                    .selected_note
                    .as_ref()
                    .is_some_and(|sel| same_note(&app.vault_root, sel, &path));
                if is_selected && (is_self_write(app, &path, &content) || content == app.editor.text())
                {
                    return;
                }
                let stored_path = upsert_note_in_state(app, path, &content);
                if is_selected {
                    let rel = display_relative(&app.vault_root, &stored_path);
                    if app.is_dirty {
                        bring_together(app, &stored_path, &content);
                    } else {
                        app.last_written_note = Some((stored_path.clone(), content.clone()));
                        app.editor = NoteText::new(content.as_str());
                        app.blocks = blocks::parse_blocks(&content);
                        app.editing_block = None;
                        app.block_code_editor = text_editor::Content::new();
                        app.board = kanban::parse_all_tasks(&content);
                        app.new_card_inputs = vec![String::new(); app.board.columns.len()];
                        app.history.clear();
                        app.last_typing_snapshot_at = None;
                        app.status = format!("Reloaded {rel} (external edit)");
                    }
                }
            }
        }
        // Saving puts a new file in the place of the old one.
        vault::VaultEvent::Removed(path) if path.is_file() => {
            apply_vault_event(app, vault::VaultEvent::Modified(path));
        }
        vault::VaultEvent::Removed(path) => {
            if is_under_dot_dir(&app.vault_root, &path)
                || app.vault_config.is_excluded(&app.vault_root, &path)
            {
                return;
            }
            let removed_path = if let Some(idx) = app
                .notes
                .iter()
                .position(|p| same_note(&app.vault_root, p, &path))
            {
                app.notes.remove(idx)
            } else {
                path
            };
            app.graph.remove_note(&removed_path);
            invalidate_unlinked_cache(app);
            refresh_backlinks_data_if_needed(app);
            app.finder.mark_stale();
            remove_path_from_tabs_and_history(app, &removed_path);

            let is_selected = app
                .selected_note
                .as_ref()
                .is_some_and(|sel| same_note(&app.vault_root, sel, &removed_path));
            if is_selected {
                app.selected_note = None;
                app.editor = NoteText::default();
                app.blocks.clear();
                app.editing_block = None;
                app.block_code_editor = text_editor::Content::new();
                app.board = Board::default();
                app.new_card_inputs.clear();
                app.is_dirty = false;
                app.dirty_since = None;
                app.history.clear();
                app.last_typing_snapshot_at = None;
                app.confirm_delete = false;
                app.rename_active = false;
                app.rename_input.clear();
                app.status = format!(
                    "Deleted externally: {}",
                    display_relative(&app.vault_root, &removed_path)
                );
            }
        }
    }
}

pub fn title(app: &App) -> String {
    let dirty = if app.is_dirty { " *" } else { "" };
    match &app.selected_note {
        Some(path) => format!("BedRock — {}{dirty}", note_title(path)),
        None => "BedRock".to_string(),
    }
}

pub fn theme(app: &App) -> Theme {
    theme::build_theme(app.theme_preset)
}

/// Keeps the text that is about to be replaced by typed text. Saving goes on without it.
fn keep_version(app: &App, path: &Path, content: &str) {
    if app.feat_snapshots {
        let _ = snapshots::keep_before_typing(&app.vault_root, path, content);
    }
}

/// When a version was kept, in the time of this computer.
fn version_time(version: &snapshots::SnapshotInfo) -> String {
    cloud::when((version.timestamp_ms / 1000) as f64)
}

fn flush_disk_and_graph(app: &mut App) -> bool {
    let Some(path) = app.selected_note.clone() else {
        app.dirty_since = None;
        return false;
    };
    let content = app.editor.text();
    keep_version(app, &path, &content);
    match vault::write_note(&path, &content) {
        Ok(()) => {
            app.graph.update_note(path.clone(), &content);
            split::note_changed(app, &path, &content);
            app.last_written_note = Some((path, content));
            app.dirty_since = None;
            app.is_dirty = false;
            app.finder.mark_stale();
            true
        }
        Err(err) => {
            app.status = format!("Save failed: {err}");
            false
        }
    }
}

fn flush_all_pending_saves(app: &mut App) {
    if app.is_dirty || app.dirty_since.is_some() {
        save_current_note(app);
    }
}

fn save_current_note(app: &mut App) {
    let Some(path) = app.selected_note.clone() else {
        app.status = "No note selected".to_string();
        return;
    };
    let content = app.editor.text();
    keep_version(app, &path, &content);
    match vault::write_note(&path, &content) {
        Ok(()) => {
            app.graph.update_note(path.clone(), &content);
            split::note_changed(app, &path, &content);
            app.last_written_note = Some((path.clone(), content.clone()));
            app.dirty_since = None;
            app.is_dirty = false;
            app.finder.mark_stale();
            app.status.clear();
        }
        Err(err) => {
            app.status = format!("Save failed: {err}");
        }
    }
}

/// Rebuilds the sidebar tree only when the vault root, files, or collapsed folders changed.
fn refresh_tree(app: &mut App) {
    let mut hasher = DefaultHasher::new();
    let mut add = |path: &Path| {
        hasher.write(path.as_os_str().as_encoded_bytes());
        hasher.write_u8(0xFF); // Separator: never part of an encoded path.
    };
    add(&app.vault_root);
    app.notes.iter().for_each(|p| add(p));
    add(Path::new("|assets|"));
    app.assets.iter().for_each(|(p, _)| add(p));
    add(Path::new("|folders|"));
    app.extra.folders.iter().for_each(|p| add(p));
    add(Path::new("|collapsed|"));
    app.collapsed_dirs.iter().for_each(|p| add(p));
    let key = Some(hasher.finish());
    if app.tree_key != key {
        app.tree = build_tree_entries(
            &app.vault_root,
            &app.notes,
            &app.assets,
            &app.extra.folders,
            &app.collapsed_dirs,
        );
        app.tree_key = key;
    }
}

/// What is on screen besides the settings.
fn shown_place(app: &App) -> (ViewMode, Option<PathBuf>, usize, bool, SidebarTab) {
    (app.mode, app.selected_note.clone(), app.active_tab, app.sidebar_open, app.sidebar_tab)
}

pub fn update(app: &mut App, message: Message) -> Task<Message> {
    let opened = app.extra.opened;
    let is_look = matches!(message, Message::PollWatcher);
    let is_found = matches!(message, Message::Tour(tour::Event::Found(..)));
    let before = (app.settings_open && !is_look).then(|| shown_place(app));
    let mut task = handle_message(app, message);
    // The bars beside the settings stay usable: going somewhere leaves the settings.
    if let Some(before) = before
        && app.settings_open
        && before != shown_place(app)
    {
        app.settings_open = false;
        app.settings_query.clear();
        // The files were hidden by the settings, so this shows them.
        app.sidebar_open |= before.3;
    }
    if std::mem::take(&mut app.extra.wants_reload) {
        task = Task::batch([task, loading::start(app, false)]);
    }
    if app.extra.opened != opened {
        // Another note starts at its top, not where the last one was.
        task = blocks::scroll_to_top(split::is_right(app)).chain(task);
    }
    app.editor.show_editor(app.raw_mode && app.mode == ViewMode::Note);
    sync_line_editor(app);
    refresh_tree(app);
    extras::refresh_look(app);
    brain::follow(app);
    quiet::after(app, is_look);
    let shown = Task::batch([home::refresh(app), categories::refresh(app), skills_hub::follow(app), connect::follow(app)]);
    let tour = if is_look || is_found { Task::none() } else { tour::follow(app) };
    Task::batch([task, finder::refresh(app), shown, tour])
}

/// Font for notes: an installed one by name, or the Sans, Mono or Serif choice.
pub fn note_font(app: &App) -> Font {
    match app.options.note_font.trim() {
        "" => app.font_choice.to_font(),
        name => font_named(name),
    }
}

/// iced needs font names that live forever. The few names ever used are kept once each.
fn font_named(name: &str) -> Font {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let Ok(mut names) = NAMES.lock() else {
        return Font::DEFAULT;
    };
    let known = names.iter().copied().find(|known| *known == name);
    Font::with_name(known.unwrap_or_else(|| {
        let kept: &'static str = Box::leak(name.to_string().into_boxed_str());
        names.push(kept);
        kept
    }))
}

/// Interface size chosen in the settings.
pub fn zoom(app: &App) -> f32 {
    f32::from(app.options.zoom) / 100.0
}

fn handle_message(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::SelectNote(path) => {
            close_palette(app);
            app.mode = ViewMode::Note;
            app.last_content_mode = ViewMode::Note;
            open_note_in_tab(app, path, true);
        }
        Message::SwitchTab(idx) => {
            if let Some(path) = app.open_tabs.get(idx).cloned() {
                close_palette(app);
                app.mode = ViewMode::Note;
                app.last_content_mode = ViewMode::Note;
                open_note_in_tab(app, path, true);
            }
        }
        Message::CloseTab(idx) => {
            close_tab(app, idx);
        }
        Message::CloseActiveTab => {
            if !app.open_tabs.is_empty() {
                close_tab(app, app.active_tab);
            }
        }
        Message::CycleTab => {
            if app.open_tabs.len() > 1 {
                let next = (app.active_tab + 1) % app.open_tabs.len();
                let path = app.open_tabs[next].clone();
                close_palette(app);
                app.mode = ViewMode::Note;
                app.last_content_mode = ViewMode::Note;
                open_note_in_tab(app, path, true);
            }
        }
        Message::NavBack => {
            if app.nav_history_idx > 0 && app.nav_history_idx < app.nav_history.len() {
                app.nav_history_idx -= 1;
                let path = app.nav_history[app.nav_history_idx].clone();
                close_palette(app);
                app.mode = ViewMode::Note;
                app.last_content_mode = ViewMode::Note;
                open_note_in_tab(app, path, false);
            }
        }
        Message::NavForward => {
            if app.nav_history_idx + 1 < app.nav_history.len() {
                app.nav_history_idx += 1;
                let path = app.nav_history[app.nav_history_idx].clone();
                close_palette(app);
                app.mode = ViewMode::Note;
                app.last_content_mode = ViewMode::Note;
                open_note_in_tab(app, path, false);
            }
        }
        Message::RevealFolder(folder_path) => {
            app.sidebar_open = true;
            app.sidebar_tab = SidebarTab::Files;
            app.collapsed_dirs.remove(&folder_path);
            let mut cur = folder_path.parent();
            while let Some(p) = cur {
                app.collapsed_dirs.remove(p);
                if p == app.vault_root {
                    break;
                }
                cur = p.parent();
            }
        }
        Message::EditorAction(action) => {
            let is_edit = action.is_edit();
            let is_enter = matches!(&action, text_editor::Action::Edit(text_editor::Edit::Enter));
            if is_edit {
                let now = Instant::now();
                let should_snapshot = is_enter
                    || app
                        .last_typing_snapshot_at
                        .is_none_or(|t| now.saturating_duration_since(t) >= DISK_DEBOUNCE);
                if should_snapshot {
                    let before = app.editor.text();
                    app.history.push(before);
                    app.last_typing_snapshot_at = Some(now);
                }
            }
            if !(app.options.auto_pair && app.editor.edit(|editor| pair_typed(editor, &action))) {
                app.editor.perform(action);
            }
            if is_edit {
                mark_dirty(app);
            }
        }
        Message::SaveNote => {
            flush_all_pending_saves(app);
        }
        Message::Undo => {
            let current = app.editor.text();
            if let Some(prev) = app.history.undo(&current) {
                app.editor = NoteText::new(prev.as_str());
                app.blocks = blocks::parse_blocks(&prev);
                app.editing_block = app.editing_block.filter(|&i| i < app.blocks.len());
                if let Some(idx) = app.editing_block {
                    load_code_editor_for_block(app, idx);
                }
                if app.mode == ViewMode::Kanban {
                    app.board = kanban::parse_all_tasks(&prev);
                    app.new_card_inputs = vec![String::new(); app.board.columns.len()];
                }
                app.last_typing_snapshot_at = None;
                mark_dirty(app);
            }
        }
        Message::Redo => {
            let current = app.editor.text();
            if let Some(next) = app.history.redo(&current) {
                app.editor = NoteText::new(next.as_str());
                app.blocks = blocks::parse_blocks(&next);
                app.editing_block = app.editing_block.filter(|&i| i < app.blocks.len());
                if let Some(idx) = app.editing_block {
                    load_code_editor_for_block(app, idx);
                }
                if app.mode == ViewMode::Kanban {
                    app.board = kanban::parse_all_tasks(&next);
                    app.new_card_inputs = vec![String::new(); app.board.columns.len()];
                }
                app.last_typing_snapshot_at = None;
                mark_dirty(app);
            }
        }
        Message::ToggleRawMode => {
            close_palette(app);
            close_context_menu(app);
            app.menu_open = false;
            if app.raw_mode {
                let raw_text = app.editor.text();
                app.blocks = blocks::parse_blocks(&raw_text);
                app.editing_block = None;
                app.block_code_editor = text_editor::Content::new();
                app.raw_mode = false;
            } else {
                app.editing_block = None;
                app.block_code_editor = text_editor::Content::new();
                app.raw_mode = true;
            }
        }
        Message::EditBlock(idx) => {
            if app.mode == ViewMode::Note && !app.raw_mode && app.selected_note.is_some() {
                if app.blocks.is_empty() {
                    app.blocks.push(blocks::Block::Paragraph(String::new()));
                }
                let target = idx.min(app.blocks.len() - 1);
                app.extra.found_block = None;
                app.editing_block = Some(target);
                load_code_editor_for_block(app, target);
                if !matches!(
                    app.blocks.get(target),
                    Some(
                        blocks::Block::CodeBlock { .. }
                            | blocks::Block::Raw(_)
                            | blocks::Block::Frontmatter(_)
                            | blocks::Block::Callout { .. }
                    )
                ) {
                    return operation::focus(blocks::block_input_id(target));
                }
            }
        }
        Message::EditCell(idx, row, column) => {
            if app.mode == ViewMode::Note && !app.raw_mode && app.selected_note.is_some() {
                app.extra.found_block = None;
                app.editing_block = Some(idx);
                app.extra.cell = (row, column);
                load_code_editor_for_block(app, idx);
                return operation::focus(blocks::block_input_id(idx));
            }
        }
        Message::MoveCell(direction) => {
            let before = app.editor.text();
            if let Some(idx) = app.editing_block
                && let Some(blocks::Block::Table(table)) = app.blocks.get_mut(idx)
            {
                let rows = table.row_count();
                app.extra.cell = table.step(app.extra.cell, direction);
                if table.row_count() != rows {
                    app.history.push(before);
                    app.last_typing_snapshot_at = None;
                    sync_editor_from_blocks(app);
                }
                load_code_editor_for_block(app, idx);
                return operation::focus(blocks::block_input_id(idx));
            }
        }
        Message::EditTable(edit) => {
            let before = app.editor.text();
            if let Some(idx) = app.editing_block
                && let Some(blocks::Block::Table(table)) = app.blocks.get_mut(idx)
                && let Some(cell) = table.edit(app.extra.cell, edit)
            {
                app.extra.cell = cell;
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                sync_editor_from_blocks(app);
                load_code_editor_for_block(app, idx);
                return operation::focus(blocks::block_input_id(idx));
            }
        }
        Message::BlockCodeAction(action) => {
            let is_edit = action.is_edit();
            let pasted_lines = matches!(
                &action,
                text_editor::Action::Edit(text_editor::Edit::Paste(text)) if text.trim_end().contains('\n')
            );
            if is_edit {
                let now = Instant::now();
                if app
                    .last_typing_snapshot_at
                    .is_none_or(|t| now.saturating_duration_since(t) >= DISK_DEBOUNCE)
                {
                    let before = app.editor.text();
                    app.history.push(before);
                    app.last_typing_snapshot_at = Some(now);
                }
            }
            if !(app.options.auto_pair && pair_typed(&mut app.block_code_editor, &action)) {
                app.block_code_editor.perform(action);
            }
            quick::follow(app, is_edit);
            if is_edit {
                if let Some(idx) = app.editing_block {
                    let updated = block_editor_text(app);
                    if let Some(block) = app.blocks.get_mut(idx) {
                        let split_lines = pasted_lines && blocks::is_line_block(block);
                        match block {
                            blocks::Block::Table(table) => {
                                table.set_cell(app.extra.cell, &updated);
                            }
                            _ => set_block_text(block, updated),
                        }
                        sync_editor_from_blocks(app);
                        if split_lines {
                            // Several pasted lines become several blocks.
                            app.blocks = blocks::parse_blocks(app.editor.as_str());
                            app.editing_block = None;
                            app.block_code_editor = text_editor::Content::new();
                        }
                    }
                }
            }
        }
        Message::BlockSubmit(idx) => {
            if app.editing_block == Some(idx)
                && let Some(task) = quick::enter(app)
            {
                return task;
            }
            if let Some(current) = app.blocks.get(idx).cloned() {
                let before = app.editor.text();
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                let item = match &current {
                    blocks::Block::Paragraph(text) if app.options.smart_lists => {
                        blocks::ListLine::parse(text)
                    }
                    _ => None,
                };
                let is_empty_item = match &current {
                    blocks::Block::Bullet(text) | blocks::Block::Checklist { text, .. } => {
                        text.is_empty()
                    }
                    _ => item.is_some_and(|item| item.text.is_empty()),
                };
                if is_empty_item && app.editing_block == Some(idx) {
                    // Enter on an empty list item ends the list.
                    app.blocks[idx] = blocks::Block::Paragraph(String::new());
                    load_code_editor_for_block(app, idx);
                    sync_editor_from_blocks(app);
                    return operation::focus(blocks::block_input_id(idx));
                }
                let next_block = match &current {
                    _ if !app.options.smart_lists => blocks::Block::Paragraph(String::new()),
                    blocks::Block::Bullet(_) => blocks::Block::Bullet(String::new()),
                    blocks::Block::Checklist { .. } => blocks::Block::Checklist {
                        checked: false,
                        text: String::new(),
                    },
                    blocks::Block::Paragraph(_)
                    | blocks::Block::Heading { .. }
                    | blocks::Block::Quote(_)
                    | blocks::Block::Blank
                    | blocks::Block::CodeBlock { .. }
                    | blocks::Block::Callout { .. }
                    | blocks::Block::Frontmatter(_)
                    | blocks::Block::Table(_)
                    | blocks::Block::Raw(_) => blocks::Block::Paragraph(String::new()),
                };
                let insert_at = (idx + 1).min(app.blocks.len());
                app.blocks.insert(insert_at, next_block);
                // Text after the cursor moves to the new block.
                let whole = block_editor_text(app);
                let at = app.block_code_editor.cursor().position;
                // Nested and numbered items continue with the next marker.
                let prefix = item
                    .filter(|item| {
                        app.editing_block != Some(idx) || at.column >= item.prefix_len()
                    })
                    .map(|item| item.next_prefix())
                    .unwrap_or_default();
                let mut new_text = prefix.clone();
                if app.editing_block == Some(idx)
                    && blocks::is_line_block(&current)
                    && at.line == 0
                    && let Some((head, tail)) = whole.split_at_checked(at.column)
                    && !tail.is_empty()
                {
                    if let Some(block) = app.blocks.get_mut(idx) {
                        set_block_text(block, head.to_string());
                    }
                    new_text.push_str(tail);
                }
                if let Some(block) = app.blocks.get_mut(insert_at) {
                    set_block_text(block, new_text);
                }
                app.editing_block = Some(insert_at);
                load_code_editor_for_block(app, insert_at);
                app.block_code_editor.move_to(text_editor::Cursor {
                    position: text_editor::Position {
                        line: 0,
                        column: prefix.len(),
                    },
                    selection: None,
                });
                sync_editor_from_blocks(app);
                return operation::focus(blocks::block_input_id(insert_at));
            }
        }
        Message::CommitBlockEdit => {
            if let Some(idx) = app.editing_block.take() {
                app.block_code_editor = text_editor::Content::new();
                if matches!(app.blocks.get(idx), Some(blocks::Block::Raw(_))) {
                    app.blocks = blocks::parse_blocks(app.editor.as_str());
                }
            }
        }
        Message::PressPage => {
            let y = last_cursor_pos().unwrap_or(app.cursor_pos).y;
            return Task::batch([handle_message(app, Message::CommitBlockEdit), blocks::press_page(split::is_right(app), y)]);
        }
        Message::WriteBelow => return write_below(app),
        Message::ToggleBlockCheck(idx) => {
            if let Some(blocks::Block::Checklist { checked, .. }) = app.blocks.get_mut(idx) {
                let before = app.editor.text();
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                *checked = !*checked;
                sync_editor_from_blocks(app);
            } else if let Some(blocks::Block::Paragraph(text)) = app.blocks.get_mut(idx)
                && let Some(toggled) =
                    blocks::ListLine::parse(text).and_then(|item| item.toggled())
            {
                let before = app.editor.text();
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                *text = toggled;
                sync_editor_from_blocks(app);
            }
        }
        Message::DeleteEmptyBlock => {
            if app.mode != ViewMode::Note
                || app.raw_mode
                || app.creating_note
                || app.rename_active
                || app.vault_switcher_open
            {
                return Task::none();
            }
            if let Some(idx) = app.editing_block {
                if app.blocks.len() > 1
                    && app.blocks.get(idx).is_some_and(block_is_empty)
                {
                    let before = app.editor.text();
                    app.history.push(before);
                    app.last_typing_snapshot_at = None;
                    app.blocks.remove(idx);
                    let prev_idx = idx.saturating_sub(1);
                    app.editing_block = Some(prev_idx);
                    load_code_editor_for_block(app, prev_idx);
                    sync_editor_from_blocks(app);
                    if !matches!(
                        app.blocks.get(prev_idx),
                        Some(
                            blocks::Block::CodeBlock { .. }
                                | blocks::Block::Raw(_)
                                | blocks::Block::Frontmatter(_)
                                | blocks::Block::Callout { .. }
                        )
                    ) {
                        return operation::focus(blocks::block_input_id(prev_idx));
                    }
                }
            }
        }
        Message::SetFont(font) => {
            app.font_choice = font;
            persist_app_prefs(app);
        }
        Message::SetTheme(preset) => {
            app.theme_preset = preset;
            persist_app_prefs(app);
        }
        Message::AdjustFontSize(delta) => {
            let next = (i32::from(app.font_size) + i32::from(delta))
                .clamp(i32::from(MIN_FONT_SIZE), i32::from(MAX_FONT_SIZE)) as u16;
            app.font_size = clamp_font_size(next);
            persist_app_prefs(app);
        }
        Message::ToggleSettings => {
            extras::prepare_settings(app);
            close_palette(app);
            close_context_menu(app);
            app.ribbon_menu_open = false;
            app.settings_open = !app.settings_open;
            if app.settings_open {
                app.vault_input = app.vault_root.to_string_lossy().into_owned();
                return Task::batch([cloud::refresh(app), settings::jump(app, app.settings_tab)]);
            }
            app.settings_query.clear();
        }
        Message::SetSettingsTab(tab) => {
            extras::prepare_settings(app);
            app.settings_tab = tab;
            app.settings_query.clear();
            if matches!(tab, settings::SettingsTab::Sync | settings::SettingsTab::Publish) {
                return Task::batch([cloud::refresh(app), settings::jump(app, tab)]);
            }
            return settings::jump(app, tab);
        }
        Message::SettingsScrolled => return settings::look(app),
        Message::SettingsSeen(tab) => {
            if app.settings_open && app.settings_tab != tab && !app.settings_tab.is_own_page() {
                app.settings_tab = tab;
                if tab == settings::SettingsTab::Sync {
                    return cloud::refresh(app);
                }
            }
        }
        Message::SettingsSearchChanged(query) => {
            app.settings_query = query;
        }
        Message::Noop => {}
        Message::ToggleCoreFeature(feat) => {
            match feat {
                CoreFeature::Backlinks => {
                    app.feat_backlinks = !app.feat_backlinks;
                    if !app.feat_backlinks && app.inspector_tab == InspectorTab::Backlinks {
                        app.inspector_tab = InspectorTab::Links;
                    }
                    invalidate_unlinked_cache(app);
                    refresh_backlinks_data_if_needed(app);
                }
                CoreFeature::Board => app.feat_board = !app.feat_board,
                CoreFeature::DailyNotes => app.feat_daily_notes = !app.feat_daily_notes,
                CoreFeature::Snapshots => app.feat_snapshots = !app.feat_snapshots,
                CoreFeature::Templates => app.feat_templates = !app.feat_templates,
            }
            persist_app_prefs(app);
        }
        Message::ToggleReadableLineLength => {
            app.readable_line_length = !app.readable_line_length;
            persist_app_prefs(app);
        }
        Message::SetColumnWidth(width) => {
            app.column_width = validate_column_width(width);
            persist_app_prefs(app);
        }
        Message::SetLineHeight(height) => {
            app.line_height = validate_line_height(height);
            persist_app_prefs(app);
        }
        Message::ToggleFormattingBar => {
            app.show_formatting_bar = !app.show_formatting_bar;
            persist_app_prefs(app);
        }
        Message::ApplyFormat(action) => {
            if app.selected_note.is_some() {
                if app.mode == ViewMode::Note && !app.raw_mode {
                    if let Some(idx) = app.editing_block {
                        if let Some(block) = app.blocks.get_mut(idx) {
                            let before = app.editor.text();
                            app.history.push(before);
                            app.last_typing_snapshot_at = None;
                            let is_inline = matches!(
                                action,
                                FormatAction::Bold | FormatAction::Italic | FormatAction::Code
                            );
                            match block {
                                blocks::Block::Table(table) if is_inline => {
                                    let cell = app.extra.cell;
                                    let updated = apply_format_to_line(table.cell(cell), action);
                                    table.set_cell(cell, &updated);
                                }
                                _ => apply_format_to_block(block, action),
                            }
                            sync_editor_from_blocks(app);
                            return Task::none();
                        }
                    }
                }
                let before = app.editor.text();
                let cursor_line = app.editor.cursor_line();
                let updated = apply_format_to_text(&before, cursor_line, action);
                let updated = vault::keep_line_endings(&before, &updated);
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                app.editor = NoteText::new(updated.as_str());
                app.blocks = blocks::parse_blocks(&updated);
                mark_dirty(app);
            }
        }
        Message::WindowCloseRequested(id) => {
            recorder::close(app);
            flush_all_pending_saves(app);
            if !app.extra.is_extra_window {
                app.extra.usage.save();
            }
            app.options.last_note = app.selected_note.clone();
            persist_app_prefs(app);
            return iced::window::close(id);
        }
        Message::TitlebarPress => {
            let now = Instant::now();
            if is_double_click(app.last_titlebar_click, now) {
                app.last_titlebar_click = None;
                return iced::window::oldest().and_then(iced::window::toggle_maximize);
            }
            app.last_titlebar_click = Some(now);
            return iced::window::oldest().and_then(|id| platform::end_old_drag(id).chain(iced::window::drag(id)));
        }
        Message::Update => return updates::start(app),
        Message::Updates(event) => return updates::update(app, event),
        Message::Backups(event) => return backups::update(app, event),
        Message::WindowMinimize => {
            return iced::window::oldest().and_then(|id| iced::window::minimize(id, true));
        }
        Message::WindowToggleMaximize => {
            return iced::window::oldest().and_then(iced::window::toggle_maximize);
        }
        Message::WindowClose => {
            recorder::close(app);
            flush_all_pending_saves(app);
            app.options.last_note = app.selected_note.clone();
            persist_app_prefs(app);
            return iced::window::oldest().and_then(iced::window::close);
        }
        Message::WindowCloseHover(hovered) => {
            app.window_close_hovered = hovered;
        }
        Message::WindowDragResize(dir) => {
            return iced::window::oldest().and_then(move |id| platform::end_old_drag(id).chain(iced::window::drag_resize(id, dir)));
        }
        Message::SetMode(mode) => set_view_mode(app, mode),
        Message::ToggleBoard => {
            close_palette(app);
            if app.mode == ViewMode::Kanban {
                set_view_mode(app, ViewMode::Note);
            } else {
                set_view_mode(app, ViewMode::Kanban);
            }
        }
        Message::ToggleEditMode => {
            if app.mode == ViewMode::Note {
                if app.editing {
                    if app.is_dirty {
                        save_current_note(app);
                    }
                    app.editing = false;
                } else {
                    app.editing = true;
                    return operation::focus(editor_id());
                }
            } else {
                set_view_mode(app, ViewMode::Note);
                app.editing = true;
                return operation::focus(editor_id());
            }
        }
        Message::EnterEditMode => {
            if app.mode == ViewMode::Note && !app.editing && app.selected_note.is_some() {
                app.editing = true;
                return operation::focus(editor_id());
            }
        }
        Message::ExitEditMode => {
            if app.mode == ViewMode::Note && app.editing {
                if app.is_dirty {
                    save_current_note(app);
                }
                app.editing = false;
            }
        }
        Message::FocusSearch => return finder::open(app),
        Message::FocusNewNote => {
            return operation::focus(new_note_input_id());
        }
        Message::StartCreateNote => {
            close_palette(app);
            app.sidebar_open = true;
            app.sidebar_tab = SidebarTab::Files;
            app.creating_note = true;
            app.new_note_name.clear();
            return operation::focus(new_note_input_id());
        }
        Message::CancelCreateNote => {
            app.creating_note = false;
            app.new_note_name.clear();
        }
        Message::OpenDailyNote => {
            close_palette(app);
            let date = today_date();
            let folder = app.vault_config.daily_folder.clone();
            let path = app.vault_root.join(&folder).join(format!("{date}.md"));
            let existed = path.exists();
            if !existed {
                let initial = format!("# {date}\n\n");
                if let Err(err) = vault::write_note(&path, &initial) {
                    app.status = format!("Daily note failed: {err}");
                    return Task::none();
                }
                let _ = upsert_note_in_state(app, path.clone(), &initial);
            } else if !app.notes.iter().any(|p| same_note(&app.vault_root, p, &path)) {
                app.notes.push(path.clone());
                app.notes.sort();
            }
            app.mode = ViewMode::Note;
            app.last_content_mode = ViewMode::Note;
            open_note_in_tab(app, path, true);
            if !existed {
                app.status = format!("Created {folder}/{date}.md");
            }
        }
        Message::ToggleVaultSwitcher => {
            app.vault_switcher_open = !app.vault_switcher_open;
            app.vault_footer_hovered = false;
            app.manage_vaults_open = false;
            if app.vault_switcher_open {
                app.vault_input = app.vault_root.to_string_lossy().into_owned();
            }
        }
        Message::CloseVaultSwitcher => {
            app.vault_switcher_open = false;
            app.manage_vaults_open = false;
        }
        Message::VaultFooterHover(hovered) => {
            app.vault_footer_hovered = hovered;
        }
        Message::ToggleManageVaults => {
            app.manage_vaults_open = !app.manage_vaults_open;
            if app.manage_vaults_open {
                app.vault_input = app.vault_root.to_string_lossy().into_owned();
            }
        }
        Message::OpenRecentVault(path) => {
            if normalized_vault_key(&path) == normalized_vault_key(&app.vault_root) {
                app.vault_switcher_open = false;
                app.manage_vaults_open = false;
                return Task::none();
            }
            app.vault_input = path.to_string_lossy().into_owned();
            return update(app, Message::SwitchVault);
        }
        Message::RemoveRecentVault(path) => {
            if normalized_vault_key(&path) != normalized_vault_key(&app.vault_root) {
                remove_recent_vault(&mut app.recent_vaults, &path);
                persist_recent_vaults(&app.recent_vaults);
            }
        }
        Message::ToggleMenu => {
            app.menu_open = !app.menu_open;
            if app.menu_open {
                app.snapshots_open = false;
            } else {
                app.confirm_delete = false;
                app.moving_note = false;
                app.move_target_input.clear();
            }
        }
        Message::ToggleInspector => {
            close_palette(app);
            app.inspector_open = !app.inspector_open;
            if app.inspector_open {
                if !app.feat_backlinks && app.inspector_tab == InspectorTab::Backlinks {
                    app.inspector_tab = InspectorTab::Links;
                }
                refresh_backlinks_data_if_needed(app);
            }
        }
        Message::ShowFootnotes => {
            app.inspector_open = true;
            app.inspector_tab = InspectorTab::Footnotes;
        }
        Message::SetInspectorTab(tab) => {
            let next_tab = if !app.feat_backlinks && tab == InspectorTab::Backlinks {
                InspectorTab::Links
            } else {
                tab
            };
            app.inspector_tab = next_tab;
            if next_tab == InspectorTab::Backlinks {
                refresh_backlinks_data_if_needed(app);
            }
        }
        Message::ToggleInspectorShowContext => {
            app.inspector_show_context = !app.inspector_show_context;
            if app.inspector_show_context {
                refresh_backlinks_data_if_needed(app);
            }
        }
        Message::ToggleInspectorExpandAll => {
            app.inspector_expand_all = !app.inspector_expand_all;
            app.linked_expanded = app.inspector_expand_all;
            app.unlinked_expanded = app.inspector_expand_all;
        }
        Message::ToggleInspectorSortDesc => {
            app.inspector_sort_desc = !app.inspector_sort_desc;
        }
        Message::ToggleInspectorFilter => {
            app.inspector_filter_open = !app.inspector_filter_open;
            if app.inspector_filter_open {
                return operation::focus(inspector_filter_input_id());
            } else {
                app.inspector_filter.clear();
            }
        }
        Message::InspectorFilterChanged(value) => {
            app.inspector_filter = value;
        }
        Message::ToggleLinkedSection => {
            app.linked_expanded = !app.linked_expanded;
        }
        Message::ToggleUnlinkedSection => {
            app.unlinked_expanded = !app.unlinked_expanded;
        }
        Message::OpenBacklinksInspector => {
            close_palette(app);
            app.inspector_open = true;
            app.inspector_tab = if app.feat_backlinks {
                InspectorTab::Backlinks
            } else {
                InspectorTab::Links
            };
            refresh_backlinks_data_if_needed(app);
        }
        Message::ToggleOpenTabsMenu => {
            app.open_tabs_menu_open = !app.open_tabs_menu_open;
            if app.open_tabs_menu_open {
                app.menu_open = false;
                close_context_menu(app);
            }
        }
        Message::CloseOpenTabsMenu => {
            app.open_tabs_menu_open = false;
        }
        Message::SetSidebarTab(tab) => {
            if tab == SidebarTab::Search {
                return finder::open(app);
            }
            app.sidebar_open = true;
            app.sidebar_tab = tab;
        }
        Message::ToggleSidebar => {
            app.sidebar_open = !app.sidebar_open;
        }
        Message::ToggleCreateFolder => {
            app.sidebar_open = true;
            app.sidebar_tab = SidebarTab::Files;
            app.creating_folder = !app.creating_folder;
            app.new_folder_input.clear();
            if app.creating_folder {
                return operation::focus(new_folder_input_id());
            }
        }
        Message::NewFolderInputChanged(value) => {
            app.new_folder_input = value;
        }
        Message::SubmitNewFolder => {
            let folder_rel = match sanitize_folder_path(&app.new_folder_input) {
                Ok(rel) => rel,
                Err(msg) => {
                    app.status = msg.to_string();
                    return Task::none();
                }
            };
            let target = app.vault_root.join(&folder_rel);
            match std::fs::create_dir_all(&target) {
                Ok(()) => {
                    let mut cur = target.parent();
                    while let Some(p) = cur {
                        app.collapsed_dirs.remove(p);
                        if p == app.vault_root {
                            break;
                        }
                        cur = p.parent();
                    }
                    app.collapsed_dirs.remove(&target);
                    folders::rescan(app);
                    app.creating_folder = false;
                    app.new_folder_input.clear();
                    app.status = format!(
                        "Created folder {}",
                        display_relative(&app.vault_root, &target)
                    );
                }
                Err(err) => {
                    app.status = format!("Create folder failed: {err}");
                }
            }
        }
        Message::CollapseAllFolders => {
            app.collapsed_dirs = app.extra.folders.iter().cloned().collect();
        }
        Message::OpenExternalAsset(path) => {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("asset")
                .to_string();
            match vault::open_external_path(&path) {
                Ok(()) => app.status = format!("Opened {name}"),
                Err(err) => app.status = format!("Open failed: {err}"),
            }
        }
        Message::JumpToBlock(idx) => {
            if app.selected_note.is_some() {
                if app.raw_mode {
                    let raw = app.editor.text();
                    app.blocks = blocks::parse_blocks(&raw);
                    app.raw_mode = false;
                }
                app.mode = ViewMode::Note;
                app.last_content_mode = ViewMode::Note;
                if !app.blocks.is_empty() {
                    let target = idx.min(app.blocks.len() - 1);
                    app.editing_block = None;
                    app.extra.found_block = Some(target);
                    return blocks::scroll_to_found(split::is_right(app));
                }
            }
        }
        Message::PropKeyChanged(value) => {
            app.prop_key_input = value;
        }
        Message::PropValChanged(value) => {
            app.prop_val_input = value;
        }
        Message::AddProperty => {
            let key = app.prop_key_input.clone();
            let val = app.prop_val_input.clone();
            if apply_add_property(app, &key, &val) {
                app.prop_key_input.clear();
                app.prop_val_input.clear();
            }
        }
        Message::TogglePropsCollapsed => {
            app.props_collapsed = !app.props_collapsed;
        }
        Message::SetPropertyValue(key, value) => {
            let _ = apply_set_property(app, &key, &value);
            app.extra.property_draft = (key, value);
        }
        Message::InlineTagInputChanged(value) => {
            app.inline_tag_input = value;
        }
        Message::AddInlineTag => {
            let tag = app.inline_tag_input.clone();
            if apply_add_tag(app, &tag) {
                app.inline_tag_input.clear();
            }
        }
        Message::StartAddPropertyInline => {
            app.menu_open = false;
            app.snapshots_open = false;
            if app.selected_note.is_some() {
                app.mode = ViewMode::Note;
                app.last_content_mode = ViewMode::Note;
                if app.raw_mode {
                    let raw = app.editor.text();
                    app.blocks = blocks::parse_blocks(&raw);
                    app.editing_block = None;
                    app.raw_mode = false;
                }
                app.adding_property_inline = true;
                app.inline_prop_key.clear();
                app.inline_prop_val.clear();
                return operation::focus(inline_prop_key_id());
            }
        }
        Message::CancelAddPropertyInline => {
            app.adding_property_inline = false;
            app.inline_prop_key.clear();
            app.inline_prop_val.clear();
        }
        Message::InlinePropKeyChanged(value) => {
            app.inline_prop_key = value;
        }
        Message::InlinePropValChanged(value) => {
            app.inline_prop_val = value;
        }
        Message::AddInlineProperty => {
            let key = app.inline_prop_key.clone();
            let val = app.inline_prop_val.clone();
            if apply_add_property(app, &key, &val) {
                app.inline_prop_key.clear();
                app.inline_prop_val.clear();
                app.adding_property_inline = false;
            }
        }
        Message::RemoveTagPill(tag) => {
            let _ = apply_remove_tag_pill(app, &tag);
        }
        Message::RemoveListPropertyItem(key, item) => {
            let _ = apply_remove_list_property_item(app, &key, &item);
        }
        Message::RemoveProperty(key) => {
            if app.selected_note.is_some() {
                let before = app.editor.text();
                let (fm_opt, body) = frontmatter::parse_frontmatter(&before);
                if let Some(mut fm) = fm_opt {
                    if fm.remove_property(&key) {
                        let updated = frontmatter::serialize_frontmatter(&fm, &body);
                        commit_frontmatter_edit(app, before, updated, false);
                    }
                }
            }
        }
        Message::ToggleBookmark => {
            close_palette(app);
            app.menu_open = false;
            if let Some(selected) = app.selected_note.clone() {
                toggle_bookmark(app, &selected);
            }
        }
        Message::ClosePalette => {
            close_palette(app);
        }
        Message::PaletteQueryChanged(value) => {
            app.palette_query = value;
        }
        Message::OpenTemplatesPalette => {
            app.palette_open = true;
            app.palette_query.clear();
            app.palette_submode = PaletteSubmode::Templates;
            app.palette_templates = templates::list_templates(&app.vault_root).unwrap_or_default();
            return operation::focus(palette_input_id());
        }
        Message::OpenSnapshotsPalette => {
            app.snapshots_open = false;
            app.palette_open = true;
            app.palette_query.clear();
            app.palette_submode = PaletteSubmode::Snapshots;
            app.palette_snapshots = app
                .selected_note
                .as_deref()
                .and_then(|p| snapshots::list_snapshots(&app.vault_root, p).ok())
                .unwrap_or_default();
            return operation::focus(palette_input_id());
        }
        Message::OpenVersionHistory => {
            close_palette(app);
            app.menu_open = false;
            app.moving_note = false;
            app.rename_active = false;
            app.confirm_delete = false;
            app.find_open = false;
            app.palette_snapshots = app
                .selected_note
                .as_deref()
                .and_then(|p| snapshots::list_snapshots(&app.vault_root, p).ok())
                .unwrap_or_default();
            app.snapshots_open = true;
        }
        Message::CloseVersionHistory => {
            app.snapshots_open = false;
        }
        Message::ApplyTemplate(tpl_path) => {
            let Some(selected) = app.selected_note.clone() else {
                app.status = "No note selected".to_string();
                close_palette(app);
                return Task::none();
            };
            let title = note_title(&selected);
            match templates::apply_template(&tpl_path, &title) {
                Ok(rendered) => {
                    let before = app.editor.text();
                    let updated = if before.trim().is_empty() {
                        rendered
                    } else if before.ends_with("\n\n") {
                        format!("{before}{rendered}")
                    } else if before.ends_with('\n') {
                        format!("{before}\n{rendered}")
                    } else {
                        format!("{before}\n\n{rendered}")
                    };
                    app.history.push(before);
                    app.last_typing_snapshot_at = None;
                    app.editor = NoteText::new(updated.as_str());
                    app.blocks = blocks::parse_blocks(&updated);
                    app.editing_block = None;
                    mark_dirty(app);
                    app.status = format!("Inserted template {}", note_title(&tpl_path));
                }
                Err(err) => {
                    app.status = format!("Template failed: {err}");
                }
            }
            close_palette(app);
        }
        Message::RestoreSnapshot(id) => {
            let Some(selected) = app.selected_note.clone() else {
                app.status = "No note selected".to_string();
                close_palette(app);
                return Task::none();
            };
            match snapshots::restore_snapshot(&app.vault_root, &selected, &id) {
                Ok(content) => {
                    replace_text(app, &content);
                    app.graph.update_note(selected.clone(), &content);
                    app.finder.mark_stale();
                    app.last_written_note = Some((selected, content));
                    app.is_dirty = false;
                    app.dirty_since = None;
                    app.status = "The older version is back. The text before it is in Version history".to_string();
                }
                Err(err) => {
                    app.status = format!("Restore failed: {err}");
                }
            }
            app.snapshots_open = false;
            close_palette(app);
        }
        Message::SplitterHover(side) => {
            app.hovered_splitter = side;
        }
        Message::SplitterPress(side) => {
            app.dragging_splitter = Some(side);
            app.drag_start_x = last_cursor_pos().unwrap_or(app.cursor_pos).x;
            app.drag_start_width = match side {
                SplitterSide::Left => app.left_sidebar_width,
                SplitterSide::Right => app.right_sidebar_width,
            };
            set_track_cursor(true);
        }
        Message::SplitterRelease => {
            let was_dragging = app.dragging_splitter.take().is_some();
            set_track_cursor(false);
            if was_dragging {
                persist_app_prefs(app);
            }
        }
        Message::CursorMoved(pos) => {
            app.cursor_pos = pos;
            set_last_cursor(pos);
            if let Some(side) = app.dragging_splitter {
                match side {
                    SplitterSide::Left => {
                        let dx = pos.x - app.drag_start_x;
                        app.left_sidebar_width =
                            clamp_left_sidebar_width(app.drag_start_width + dx);
                    }
                    SplitterSide::Right => {
                        let dx = app.drag_start_x - pos.x;
                        app.right_sidebar_width =
                            clamp_right_sidebar_width(app.drag_start_width + dx);
                    }
                }
            }
        }
        Message::WindowResized(size) => {
            app.window_size = size;
        }
        Message::OpenRibbonMenu => {
            close_palette(app);
            close_context_menu(app);
            app.menu_open = false;
            app.ribbon_menu_open = true;
            app.ribbon_menu_pos = last_cursor_pos().unwrap_or(app.cursor_pos);
        }
        Message::CloseRibbonMenu => {
            app.ribbon_menu_open = false;
        }
        Message::OpenEditorContextMenu(target_block) => {
            close_palette(app);
            app.menu_open = false;
            app.ribbon_menu_open = false;
            app.context_menu = context_menu::EditorContextMenu {
                open: true,
                pos: last_cursor_pos().unwrap_or(app.cursor_pos),
                target_block,
                submenu: None,
                spelling: wrong_word(app, target_block).map(|(_, word)| {
                    let better = spell::suggestions(&word);
                    (word, better)
                }),
            };
        }
        Message::CloseEditorContextMenu => {
            close_context_menu(app);
        }
        Message::SetContextSubmenu(submenu) => {
            if app.context_menu.open {
                app.context_menu.submenu = submenu;
            }
        }
        Message::ContextMenuAction(action) => {
            return apply_context_action(app, action);
        }
        Message::ClipboardPaste { text, plain } => {
            if let Some(raw_text) = text {
                apply_clipboard_paste(app, raw_text, plain);
            } else {
                app.context_menu.target_block = None;
            }
        }
        Message::ToggleRibbonHidden => {
            app.ribbon_hidden = !app.ribbon_hidden;
            app.ribbon_menu_open = false;
            persist_app_prefs(app);
        }
        Message::ToggleRibbonItem(item) => {
            match item {
                RibbonItem::Board => app.ribbon_show_board = !app.ribbon_show_board,
                RibbonItem::Daily => app.ribbon_show_daily = !app.ribbon_show_daily,
                RibbonItem::Templates => app.ribbon_show_templates = !app.ribbon_show_templates,
            }
            persist_app_prefs(app);
        }
        Message::GoHome => home::open(app),
        Message::OpenSkills(goal) => return skills_hub::open(app, goal),
        Message::OpenHomeNote => {
            app.mode = ViewMode::Note;
            app.last_content_mode = ViewMode::Note;
            app.settings_open = false;
            app.settings_query.clear();
            close_transient_overlays(app);
            if let Some(home) = resolve_home_note(&app.vault_root, &app.notes) {
                open_note_in_tab(app, home, true);
            } else {
                app.status = "No notes found in vault".to_string();
            }
        }
        Message::DismissTransient => {
            if quick::close(app) {
                return Task::none();
            }
            if app.settings_open {
                app.settings_open = false;
                app.settings_query.clear();
                return Task::none();
            }
            if has_transient_overlays(app) {
                close_transient_overlays(app);
            } else if app.editing_block.is_some() {
                if app.is_dirty {
                    save_current_note(app);
                }
                app.editing_block = None;
                app.block_code_editor = text_editor::Content::new();
            } else if app.mode == ViewMode::Note && app.editing {
                if app.is_dirty {
                    save_current_note(app);
                }
                app.editing = false;
            }
        }
        Message::VaultInputChanged(value) => {
            app.vault_input = value;
        }
        Message::PickVault => {
            let (send, chosen) = iced::futures::channel::oneshot::channel();
            // The dialog blocks, so it gets its own thread.
            let _ = std::thread::Builder::new().spawn(move || send.send(platform::pick_folder("Choose the folder for your notes")));
            return Task::perform(chosen, |folder| Message::PickedVault(folder.ok().flatten()));
        }
        Message::PickedVault(None) => {}
        Message::PickedVault(Some(folder)) => {
            app.vault_input = folder.to_string_lossy().into_owned();
            return update(app, Message::SwitchVault);
        }
        Message::SwitchVault => {
            let target = match validate_vault_path(&app.vault_input) {
                Ok(p) => p,
                Err(msg) => {
                    app.status = msg.to_string();
                    return Task::none();
                }
            };
            if !target.exists() {
                if let Err(err) = std::fs::create_dir_all(&target) {
                    app.status = format!("Failed to create vault dir: {err}");
                    return Task::none();
                }
            }

            recorder::close(app);
            flush_all_pending_saves(app);
            // Release the old watcher before opening the new vault.
            app._watcher = None;
            app.watch_rx = None;

            app.selected_note = None;
            app.open_tabs.clear();
            app.active_tab = 0;
            app.nav_history.clear();
            app.nav_history_idx = 0;
            app.editor = NoteText::default();
            app.blocks.clear();
            app.editing_block = None;
            app.block_code_editor = text_editor::Content::new();
            app.board = Board::default();
            app.new_card_inputs.clear();
            reset_board_ui(app);
            app.graph = KnowledgeGraph::new();
            app.collapsed_dirs.clear();
            app.search_query.clear();
            app.finder.clear();
            app.finder.restart();
            app.is_dirty = false;
            app.dirty_since = None;
            app.last_written_note = None;
            app.history.clear();
            app.last_typing_snapshot_at = None;
            app.confirm_delete = false;
            app.rename_active = false;
            app.rename_input.clear();

            app.extra.usage.save();
            let vault_config = VaultConfig::load(&target).unwrap_or_default();
            let (watcher, watch_rx, problem) = start_watcher(&target);
            app.vault_root = target.clone();
            app.vault_config = vault_config;
            app.vault_input = target.to_string_lossy().into_owned();
            app.vault_switcher_open = false;
            app.manage_vaults_open = false;
            push_recent_vault(&mut app.recent_vaults, target.clone());
            persist_recent_vaults(&app.recent_vaults);
            app.creating_folder = false;
            app.new_folder_input.clear();
            app.notes.clear();
            app.assets.clear();
            app.extra.folders.clear();
            app.extra.split = None;
            app.extra.viewer = None;
            app.extra.activity = None;
            app.extra.closed_tabs.clear();
            app.extra.brain = brain::Brain::default();
            layouts::start(app);
            app.bookmarks = load_bookmarks(&target);
            close_palette(app);
            app._watcher = watcher;
            app.watch_rx = watch_rx;
            app.status = problem.unwrap_or_else(|| format!("Switched vault to {}", vault_folder_name(&target)));
            persist_last_vault(&target);
            return loading::start(app, true);
        }
        Message::TogglePreviewTask(task_idx) => {
            let before = app.editor.text();
            if let Some(updated) = preview::toggle_task_line(&before, task_idx) {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                app.editor = NoteText::new(updated.as_str());
                app.blocks = blocks::parse_blocks(&updated);
                mark_dirty(app);
            }
        }
        Message::ToggleDir(dir_path) => {
            if !app.collapsed_dirs.remove(&dir_path) {
                app.collapsed_dirs.insert(dir_path);
            }
        }
        Message::StartRename => {
            if let Some(path) = &app.selected_note {
                app.rename_input = note_title(path);
                app.rename_active = true;
                app.confirm_delete = false;
                app.menu_open = false;
            }
        }
        Message::CancelRename => {
            app.rename_active = false;
            app.rename_input.clear();
        }
        Message::RenameInputChanged(value) => {
            app.rename_input = value;
        }
        Message::ConfirmRename => {
            let Some(old_path) = app.selected_note.clone() else {
                app.rename_active = false;
                return Task::none();
            };
            let new_path = match validate_rename_target(&old_path, &app.rename_input) {
                Ok(p) => p,
                Err(msg) => {
                    app.status = msg.to_string();
                    return Task::none();
                }
            };
            if new_path == old_path {
                app.rename_active = false;
                app.rename_input.clear();
                return Task::none();
            }
            let relinked = match file_menu::relocate(app, &old_path, &new_path) {
                Ok(relinked) => relinked,
                Err(err) => {
                    app.status = format!("Rename failed: {err}");
                    return Task::none();
                }
            };
            app.rename_active = false;
            app.rename_input.clear();
            app.status = format!(
                "Renamed to {}{}",
                display_relative(&app.vault_root, &new_path),
                relinked_note(relinked)
            );
        }
        Message::StartMoveNote => {
            if let Some(path) = &app.selected_note {
                let parts = relative_path_parts(&app.vault_root, path);
                app.move_target_input = if parts.len() > 1 {
                    parts[..parts.len() - 1].join("/")
                } else {
                    String::new()
                };
                app.moving_note = true;
                app.rename_active = false;
                app.confirm_delete = false;
                app.menu_open = false;
                app.snapshots_open = false;
                return operation::focus(move_target_input_id());
            }
        }
        Message::CancelMoveNote => {
            app.moving_note = false;
            app.move_target_input.clear();
        }
        Message::MoveTargetInputChanged(value) => {
            app.move_target_input = value;
        }
        Message::ConfirmMoveNote => {
            let Some(old_path) = app.selected_note.clone() else {
                app.moving_note = false;
                return Task::none();
            };
            let new_path = match validate_move_target(&app.vault_root, &old_path, &app.move_target_input) {
                Ok(p) => p,
                Err(msg) => {
                    app.status = msg.to_string();
                    return Task::none();
                }
            };
            if same_note(&app.vault_root, &old_path, &new_path) {
                app.moving_note = false;
                app.move_target_input.clear();
                return Task::none();
            }
            let relinked = match file_menu::relocate(app, &old_path, &new_path) {
                Ok(relinked) => relinked,
                Err(err) => {
                    app.status = format!("Move failed: {err}");
                    return Task::none();
                }
            };
            app.moving_note = false;
            app.move_target_input.clear();
            app.status = format!(
                "Moved to {}{}",
                display_relative(&app.vault_root, &new_path),
                relinked_note(relinked)
            );
        }
        Message::CopyNotePath => {
            app.menu_open = false;
            if let Some(path) = &app.selected_note {
                let text_path = path.to_string_lossy().into_owned();
                app.status = "Copied path".to_string();
                return iced::clipboard::write(text_path);
            }
        }
        Message::ShowInExplorer => {
            app.menu_open = false;
            if let Some(path) = app.selected_note.clone() {
                show_in_explorer(app, &path);
            }
        }
        Message::RevealInNavigation => {
            app.menu_open = false;
            if let Some(path) = &app.selected_note {
                let mut cur = path.parent();
                while let Some(dir) = cur {
                    app.collapsed_dirs.remove(dir);
                    if same_note(&app.vault_root, dir, &app.vault_root) {
                        break;
                    }
                    cur = dir.parent();
                }
                app.sidebar_open = true;
                app.sidebar_tab = SidebarTab::Files;
                app.status = "Revealed in navigation".to_string();
            }
        }
        Message::OpenFindReplace => {
            app.menu_open = false;
            app.snapshots_open = false;
            app.find_open = true;
            return operation::focus(find_input_id());
        }
        Message::CloseFindReplace => {
            app.find_open = false;
        }
        Message::FindQueryChanged(value) => {
            app.find_query = value;
        }
        Message::ReplaceQueryChanged(value) => {
            app.replace_query = value;
        }
        Message::FindReplaceNext => {
            let replaced = find_replace_next(app);
            app.status = if replaced > 0 {
                "Replaced 1 match".to_string()
            } else {
                "No matches".to_string()
            };
        }
        Message::FindReplaceAll => {
            let replaced = find_replace_all(app);
            app.status = if replaced > 0 {
                format!("Replaced {replaced} {}", if replaced == 1 { "match" } else { "matches" })
            } else {
                "No matches".to_string()
            };
        }
        Message::RequestDelete => {
            if app.selected_note.is_some() {
                app.confirm_delete = true;
                app.rename_active = false;
                app.menu_open = false;
            }
        }
        Message::CancelDelete => {
            app.confirm_delete = false;
        }
        Message::ConfirmDelete => {
            app.menu_open = false;
            let Some(old_path) = app.selected_note.clone() else {
                app.confirm_delete = false;
                return Task::none();
            };
            let rel = display_relative(&app.vault_root, &old_path);
            if let Err(err) = file_menu::delete(app, &old_path) {
                app.status = format!("Delete failed: {err}");
                app.confirm_delete = false;
                return Task::none();
            }
            app.confirm_delete = false;
            app.rename_active = false;
            app.rename_input.clear();
            app.status = format!("Deleted {rel}");
        }
        Message::SearchChanged(query) => {
            app.search_query = query;
            if !app.search_query.is_empty() {
                app.sidebar_open = true;
                app.sidebar_tab = SidebarTab::Search;
            }
            app.finder.restart();
        }
        Message::SearchFilter(filter) => {
            app.search_query.push_str(filter);
            app.finder.restart();
            return Task::batch([
                operation::focus(search_input_id()),
                operation::move_cursor_to_end(search_input_id()),
            ]);
        }
        Message::Search(event) => return finder::update(app, event),
        Message::File(event) => return file_menu::update(app, event),
        Message::Layouts(event) => return layouts::update(app, event),
        Message::Composer(event) => return composer::update(app, event),
        Message::Slides(event) => return slides::update(app, event),
        Message::Recorder(event) => {
            app.menu_open = false;
            return recorder::update(app, event);
        }
        Message::Brain(event) => brain::update(app, event),
        Message::Vim(key) => return vim::update(app, key),
        Message::NewNoteNameChanged(name) => {
            app.new_note_name = name;
        }
        Message::CreateNote => {
            let filename = match sanitize_note_filename(&app.new_note_name) {
                Ok(name) => name,
                Err(msg) => {
                    app.status = msg.to_string();
                    return Task::none();
                }
            };
            let path = app
                .vault_root
                .join(&app.vault_config.new_note_folder)
                .join(&filename);
            if path.exists() {
                app.new_note_name.clear();
                app.creating_note = false;
                app.mode = ViewMode::Note;
                app.last_content_mode = ViewMode::Note;
                open_note_in_tab(app, path, true);
                app.status = format!("Note already exists: {filename}");
                return Task::none();
            }
            let stem = note_title(&path);
            let initial = format!("# {stem}\n");
            match vault::write_note(&path, &initial) {
                Ok(()) => {
                    if !app.notes.contains(&path) {
                        app.notes.push(path.clone());
                        app.notes.sort();
                    }
                    app.graph.update_note(path.clone(), &initial);
                    app.finder.mark_stale();
                    app.new_note_name.clear();
                    app.creating_note = false;
                    app.mode = ViewMode::Note;
                    app.last_content_mode = ViewMode::Note;
                    open_note_in_tab(app, path, true);
                    app.status = format!("Created {filename}");
                    return write_below(app);
                }
                Err(err) => {
                    app.status = format!("Create failed: {err}");
                }
            }
        }
        Message::OpenWikilink(target) => {
            return open_wikilink(app, &target);
        }
        Message::Preview(event) => return previews::update(app, event),
        Message::Loading(event) => loading::update(app, event),
        Message::Cloud(event) => return cloud::update(app, event),
        Message::Compact(event) => return compact::update(app, event),
        Message::Skills(event) => return skills_hub::update(app, event),
        Message::Connect(event) => return connect::update(app, event),
        Message::Welcome(event) => return welcome::update(app, event),
        Message::Tour(event) => tour::update(app, event),
        Message::Categories(event) => return categories::update(app, event),
        Message::Organizer(event) => return organizer::update(app, event),
        Message::CopyText(text) => return iced::clipboard::write(text),
        Message::Slash(action) => return quick::run_slash(app, action),
        Message::Picks(event) => return quick::update(app, event),
        Message::OpenSettingsAt(tab) => {
            app.extra.cloud.log_open = false;
            let open = if app.settings_open { Task::none() } else { handle_message(app, Message::ToggleSettings) };
            return Task::batch([open, handle_message(app, Message::SetSettingsTab(tab))]);
        }
        Message::OtherPane(message) => return split::update(app, *message),
        Message::ToggleSplit => {
            app.menu_open = false;
            split::toggle(app);
        }
        Message::Viewer(event) => return viewer::update(app, event),
        Message::RandomNote => {
            let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let number = time.map_or(0, |time| time.subsec_nanos() as usize / 100);
            if let Some(path) = app.notes.get(number % app.notes.len().max(1)).cloned() {
                app.mode = ViewMode::Note;
                open_note_in_tab(app, path, true);
            }
        }
        Message::UniqueNote => {
            let name = crate::templates::time_name();
            let folder = vault_config::clean_folder(&app.vault_config.new_note_folder).unwrap_or_default();
            let folder: PathBuf = app.vault_root.join(folder).components().collect();
            match folders::create_note(app, &folder, &name) {
                Ok(()) => return write_below(app),
                Err(problem) => app.status = problem,
            }
        }
        Message::ToggleFold(idx) => {
            if let Some(key) = blocks::fold_key(&app.blocks, idx)
                && !app.extra.folds.remove(&key)
            {
                app.extra.folds.insert(key);
            }
        }
        Message::ReopenTab => {
            while let Some(path) = app.extra.closed_tabs.pop() {
                if path.is_file() && !app.open_tabs.contains(&path) {
                    app.mode = ViewMode::Note;
                    app.last_content_mode = ViewMode::Note;
                    open_note_in_tab(app, path, true);
                    break;
                }
            }
        }
        Message::Drag(event) => drag(app, event),
        Message::OpenLink(target) => {
            if let Some(id) = target.strip_prefix(blocks::FOOTNOTE) {
                let is_text = |block: &blocks::Block| {
                    matches!(block, blocks::Block::Paragraph(line)
                        if blocks::footnote_text(line).is_some_and(|(found, _)| found == id))
                };
                let Some(idx) = app.blocks.iter().position(is_text) else {
                    app.status = format!("This note has no text for footnote {id}");
                    return Task::none();
                };
                return jump_to_block(app, idx);
            }
            return open_link(app, &target);
        }
        Message::Gallery(event) => {
            let scale = extras::pixel_scale(app);
            return app.extra.gallery.update(event, &app.vault_root, scale);
        }
        Message::OpenGraphNode(path) => {
            app.mode = ViewMode::Note;
            app.last_content_mode = ViewMode::Note;
            open_note_in_tab(app, path, true);
        }
        Message::ToggleCard(col_idx, card_idx) => {
            let before = app.editor.text();
            if kanban::toggle_card(&mut app.board, col_idx, card_idx) {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                sync_editor_from_board(app);
            }
        }
        Message::MoveCard(from_col, card_idx, to_col) => {
            let before = app.editor.text();
            if kanban::move_card(&mut app.board, from_col, card_idx, to_col) {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                app.editing_card = None;
                app.edit_card_input.clear();
                sync_editor_from_board(app);
            }
        }
        Message::RemoveCard(col_idx, card_idx) => {
            let before = app.editor.text();
            if kanban::remove_card(&mut app.board, col_idx, card_idx).is_some() {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                if app
                    .editing_card
                    .is_some_and(|(c, _)| c == col_idx)
                {
                    app.editing_card = None;
                    app.edit_card_input.clear();
                }
                sync_editor_from_board(app);
            }
        }
        Message::NewCardInputChanged(col_idx, value) => {
            if app.new_card_inputs.len() < app.board.columns.len() {
                app.new_card_inputs.resize(app.board.columns.len(), String::new());
            }
            if let Some(slot) = app.new_card_inputs.get_mut(col_idx) {
                *slot = value;
            }
        }
        Message::AddCard(col_idx) => {
            let before = app.editor.text();
            let text = app
                .new_card_inputs
                .get(col_idx)
                .cloned()
                .unwrap_or_default();
            if kanban::add_card(&mut app.board, col_idx, text) {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                if let Some(slot) = app.new_card_inputs.get_mut(col_idx) {
                    slot.clear();
                }
                app.adding_card_col = None;
                sync_editor_from_board(app);
            }
        }
        Message::BoardFilterChanged(value) => {
            app.board_filter = value;
        }
        Message::SetBoardPriorityFilter(priority) => {
            app.board_priority_filter = priority;
        }
        Message::ToggleBoardTagFilter(tag) => {
            if app.board_tag_filter.as_deref() == Some(tag.as_str()) {
                app.board_tag_filter = None;
            } else {
                app.board_tag_filter = Some(tag);
            }
        }
        Message::ToggleBoardHideDone => {
            app.board_hide_done = !app.board_hide_done;
        }
        Message::StartAddColumn => {
            app.adding_column = true;
            app.new_column_title.clear();
            return operation::focus(Id::new("bedrock_new_column"));
        }
        Message::CancelAddColumn => {
            app.adding_column = false;
            app.new_column_title.clear();
        }
        Message::NewColumnTitleChanged(value) => {
            app.new_column_title = value;
        }
        Message::ConfirmAddColumn => {
            let before = app.editor.text();
            let title = app.new_column_title.clone();
            if kanban::add_column(&mut app.board, title) {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                app.new_card_inputs.push(String::new());
                app.adding_column = false;
                app.new_column_title.clear();
                sync_editor_from_board(app);
            }
        }
        Message::StartRenameColumn(col_idx) => {
            if let Some(col) = app.board.columns.get(col_idx) {
                app.renaming_column = Some(col_idx);
                app.rename_column_input = col.title.clone();
                return operation::focus(Id::new("bedrock_rename_column"));
            }
        }
        Message::RenameColumnInputChanged(value) => {
            app.rename_column_input = value;
        }
        Message::ConfirmRenameColumn => {
            if let Some(col_idx) = app.renaming_column {
                let before = app.editor.text();
                let title = app.rename_column_input.clone();
                if kanban::rename_column(&mut app.board, col_idx, title) {
                    app.history.push(before);
                    app.last_typing_snapshot_at = None;
                    sync_editor_from_board(app);
                }
            }
            app.renaming_column = None;
            app.rename_column_input.clear();
        }
        Message::CancelRenameColumn => {
            app.renaming_column = None;
            app.rename_column_input.clear();
        }
        Message::StartEditCard(col_idx, card_idx) => {
            if let Some(card) = app
                .board
                .columns
                .get(col_idx)
                .and_then(|c| c.cards.get(card_idx))
            {
                app.editing_card = Some((col_idx, card_idx));
                app.edit_card_input = card.text.clone();
                return operation::focus(Id::new("bedrock_edit_card"));
            }
        }
        Message::EditCardInputChanged(value) => {
            app.edit_card_input = value;
        }
        Message::ConfirmEditCard => {
            if let Some((col_idx, card_idx)) = app.editing_card {
                let before = app.editor.text();
                let text = app.edit_card_input.clone();
                if kanban::edit_card_text(&mut app.board, col_idx, card_idx, text) {
                    app.history.push(before);
                    app.last_typing_snapshot_at = None;
                    sync_editor_from_board(app);
                }
            }
            app.editing_card = None;
            app.edit_card_input.clear();
        }
        Message::CancelEditCard => {
            app.editing_card = None;
            app.edit_card_input.clear();
        }
        Message::ToggleAddCardCol(col_idx) => {
            if app.adding_card_col == Some(col_idx) {
                app.adding_card_col = None;
            } else {
                app.adding_card_col = Some(col_idx);
            }
        }
        Message::CycleCardPriority(col_idx, card_idx) => {
            let current = app
                .board
                .columns
                .get(col_idx)
                .and_then(|c| c.cards.get(card_idx))
                .map(|c| kanban::parse_card_priority(&c.text))
                .unwrap_or(kanban::Priority::None);
            let next = current.cycle();
            let before = app.editor.text();
            if kanban::set_card_priority(&mut app.board, col_idx, card_idx, next) {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                sync_editor_from_board(app);
            }
        }
        Message::ReorderCard(col_idx, card_idx, delta) => {
            let before = app.editor.text();
            if kanban::reorder_card(&mut app.board, col_idx, card_idx, delta) {
                app.history.push(before);
                app.last_typing_snapshot_at = None;
                app.editing_card = None;
                app.edit_card_input.clear();
                sync_editor_from_board(app);
            }
        }
        Message::Extra(change) => return extras::apply(app, change),
        Message::ActivityLoaded(root, activity) => {
            if root == app.vault_root {
                app.extra.activity = Some(activity);
            }
        }
        Message::PollWatcher => {
            extras::poll(app);
            if !app.extra.is_extra_window {
                app.extra.updates.poll();
            }
            recorder::poll(app);
            let mut events = Vec::new();
            if let Some(rx) = &app.watch_rx {
                while let Ok(ev) = rx.try_recv() {
                    events.push(ev);
                }
            }
            for ev in events {
                apply_vault_event(app, ev);
            }
            if std::mem::take(&mut app.extra.has_new_files) {
                skills_hub::write_guides(app);
                folders::rescan(app);
            }
            let now = Instant::now();
            if should_flush_disk(app.dirty_since, now) {
                let _ = flush_disk_and_graph(app);
            }
            if app.extra.is_extra_window {
                return Task::none();
            }
            return Task::batch([cloud::tick(app), launch::poll(app), updates::tick(app), backups::tick(app)]);
        }
    }
    Task::none()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let center = stacks::around(app, view_center_pane(app), p);

    let mut panes = row![].height(Length::Fill).width(Length::Fill);

    if !app.ribbon_hidden {
        panes = panes.push(view_ribbon(app)).push(
            container(Space::new())
                .width(1)
                .height(Length::Fill)
                .style(theme::pane_edge_container),
        );
    }

    if app.sidebar_open {
        panes = panes
            .push(container(view_left_pane(app)).id(tour::id(tour::Spot::Files)))
            .push(view_splitter(app, SplitterSide::Left));
    }

    let line = || container(Space::new()).width(1).height(Length::Fill).style(theme::pane_edge_container);
    panes = match split::view(app, note_look(app, p), p) {
        Some(other) if split::is_right(app) => panes.push(other).push(line()).push(center),
        Some(other) => panes.push(center).push(line()).push(other),
        None => panes.push(center),
    };

    if app.inspector_open {
        panes = panes
            .push(view_splitter(app, SplitterSide::Right))
            .push(view_inspector(app));
    }

    let (watch_dot_color, _watch_label) = if app._watcher.is_none() {
        (p.text_quiet, "Watch off")
    } else {
        (p.accent, "Watching")
    };

    let status_left: Element<'_, Message> = if !app.status.is_empty() {
        text(app.status.clone())
            .size(11)
            .color(p.text_quiet)
            .wrapping(text::Wrapping::None)
            .into()
    } else {
        Space::new().width(Length::Shrink).into()
    };

    let backlink_count = app
        .selected_note
        .as_deref()
        .map(|s| app.graph.backlinks_for(s).len())
        .unwrap_or(0);
    let backlinks_label = format_backlink_count(backlink_count);
    let (words, characters) = app.editor.counts();
    let word_count = format_word_count(words);
    let char_count = format_char_count(characters);

    let backlinks_btn = button(
        text(backlinks_label)
            .size(11)
            .wrapping(text::Wrapping::None),
    )
    .on_press(Message::OpenBacklinksInspector)
    .padding([2, 4])
    .style(theme::ghost_button);

    let mode_icon_btn = button(icons::icon(
        IconKind::PenLine,
        12.0,
        if app.raw_mode {
            p.accent
        } else {
            p.text_quiet
        },
    ))
    .on_press(Message::ToggleRawMode)
    .padding([2, 4])
    .style(theme::ghost_button);
    let mode_icon_btn = hint(mode_icon_btn, with_keys("Source mode: plain Markdown", Action::SourceMode), Position::Top);

    let status_bar = container(
        row![
            status_left,
            Space::new().width(Length::Fill),
            backlinks_btn,
            text("·").size(11).color(p.text_quiet),
            mode_icon_btn,
            text("·").size(11).color(p.text_quiet),
            text(word_count)
                .size(11)
                .color(p.text_quiet)
                .wrapping(text::Wrapping::None),
            text("·").size(11).color(p.text_quiet),
            text(char_count)
                .size(11)
                .color(p.text_quiet)
                .wrapping(text::Wrapping::None),
            text("●").size(8).color(watch_dot_color),
        ]
        .push(vim::label(app).map(|mode| text(mode).size(11).color(p.accent)))
        .push(recorder::status(app, p))
        .push(cloud::status_button(app, p))
        .spacing(6)
        .align_y(Alignment::Center)
        .padding([0, 12]),
    )
    .width(Length::Fill)
    .height(STATUS_HEIGHT)
    .align_y(Alignment::Center)
    .style(theme::status_bar_container);

    let shell = column![view_tab_bar(app), panes]
        .push((app.options.show_status_bar || recorder::is_on(app)).then(|| {
            column![
                container(Space::new())
                    .width(Length::Fill)
                    .height(1)
                    .style(theme::pane_edge_container),
                status_bar,
            ]
        }))
        .width(Length::Fill)
        .height(Length::Fill);

    let base: Element<'_, Message> = match app.extra.background.picture() {
        Some(background) => picture::behind(background, shell),
        None => container(shell)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::canvas_container)
            .into(),
    };

    // Always a stack: if it was one only while something is open, opening that would make
    // everything new, and lists would jump to their start.
    let mut layers = stack![base].width(Length::Fill).height(Length::Fill);

    if app.open_tabs_menu_open {
        let backdrop = mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseOpenTabsMenu);

        let mut list = column![].spacing(2);
        if app.open_tabs.is_empty() {
            list = list.push(
                container(
                    text("No open tabs")
                        .size(12)
                        .color(p.text_quiet),
                )
                .padding([6, 10]),
            );
        } else {
            for (idx, tab_path) in app.open_tabs.iter().enumerate() {
                let active = idx == app.active_tab;
                let label = truncate_label(&note_title(tab_path), 28);
                list = list.push(
                    button(
                        text(label)
                            .size(12)
                            .color(if active { p.accent } else { p.text_primary })
                            .wrapping(text::Wrapping::None),
                    )
                    .on_press(Message::SwitchTab(idx))
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(if active {
                        theme::ghost_button_active
                    } else {
                        theme::ghost_button
                    }),
                );
            }
        }

        let popover = container(scrollable(list).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(Length::Shrink))
            .width(Length::Fixed(220.0))
            .max_height(320.0)
            .padding(6)
            .style(theme::floating_popover_container);

        let right_pad = if app.inspector_open {
            app.right_sidebar_width + SPLITTER_HIT_WIDTH + 30.0
        } else {
            WINDOW_CTRL_WIDTH * 3.0 + 44.0
        };

        let overlay = container(popover)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Start)
            .padding(Padding {
                top: TAB_BAR_HEIGHT + 4.0,
                right: right_pad,
                bottom: 0.0,
                left: 0.0,
            });

        layers = layers.push(iced::widget::opaque(backdrop)).push(overlay);
    }

    if app.vault_switcher_open {
        let backdrop = mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseVaultSwitcher);

        let left_pad = if !app.ribbon_hidden {
            RIBBON_WIDTH + 1.0 + 6.0
        } else {
            6.0
        };
        let status_height = if app.options.show_status_bar { STATUS_HEIGHT + 1.0 } else { 0.0 };
        let bottom_pad = status_height + SIDEBAR_FOOTER_HEIGHT + 6.0;

        let overlay = container(view_vault_switcher_popover(app))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::End)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: bottom_pad,
                left: left_pad,
            });

        layers = layers.push(iced::widget::opaque(backdrop)).push(overlay);
    } else if app.vault_footer_hovered && app.sidebar_open && !app.settings_open {
        let left_pad = if !app.ribbon_hidden {
            RIBBON_WIDTH + 1.0 + 6.0
        } else {
            6.0
        };
        let status_height = if app.options.show_status_bar { STATUS_HEIGHT + 1.0 } else { 0.0 };
        let bottom_pad = status_height + SIDEBAR_FOOTER_HEIGHT + 6.0;
        let (file_count, folder_count) = vault_counts(&app.vault_root, &app.notes, &app.assets);
        let tooltip = container(
            column![
                text(app.vault_root.to_string_lossy().into_owned())
                    .size(12)
                    .color(p.text_primary)
                    .align_x(iced::alignment::Horizontal::Center),
                text(format!(
                    "{} {}, {} {}",
                    format_with_commas(file_count),
                    if file_count == 1 { "file" } else { "files" },
                    format_with_commas(folder_count),
                    if folder_count == 1 { "folder" } else { "folders" },
                ))
                .size(11)
                .color(p.text_muted)
                .align_x(iced::alignment::Horizontal::Center),
            ]
            .spacing(4)
            .align_x(Alignment::Center),
        )
        .max_width(280.0)
        .padding([10, 14])
        .style(theme::floating_popover_container);

        let tip_overlay = container(tooltip)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::End)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: bottom_pad,
                left: left_pad,
            });

        layers = layers.push(tip_overlay);
    }

    if app.settings_open {
        let left = if app.ribbon_hidden { 0.0 } else { RIBBON_WIDTH + 1.0 };
        let bottom = if app.options.show_status_bar { STATUS_HEIGHT + 1.0 } else { 0.0 };
        let page = iced::widget::opaque(settings::view_settings(app, p));
        layers = layers.push(container(page).padding(Padding { top: TAB_BAR_HEIGHT, left, bottom, right: 0.0 }));
    }
    if let Some(page) = welcome::view(app, p) {
        layers = layers.push(page);
    }
    if let Some(menu) = extras::view_folder_menu(app, p) {
        layers = layers.push(menu);
    }
    if let Some(choice) = organizer::view(app, p) {
        layers = layers.push(choice);
    }
    if let Some(preview) = categories::view_tidy(app, p) {
        layers = layers.push(preview);
    }
    if let Some(window) = layouts::view(app, p) {
        layers = layers.push(window);
    }
    if let Some(window) = composer::view(app, p) {
        layers = layers.push(window);
    }
    if let Some(preview) = compact::view(app, p) {
        layers = layers.push(preview);
    }

    if let Some(log) = cloud::view_log(app, p) {
        layers = layers.push(log);
    }
    if let Some(window) = previews::view(app, note_look(app, p)) {
        layers = layers.push(window);
    }
    if let Some((file, over)) = &app.extra.drag {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let place = over.as_ref().map(|folder| vault_config::relative(&app.vault_root, folder));
        let label = match place.as_deref() {
            Some("") => format!("{name} → vault"),
            Some(folder) => format!("{name} → {folder}"),
            None => name.into_owned(),
        };
        let tip = container(text(truncate_ellipsis(&label, 44)).size(12).color(p.text_primary))
            .padding([4, 8])
            .style(theme::floating_popover_container);
        let at = app.cursor_pos;
        layers = layers.push(container(tip).padding(Padding::ZERO.top(at.y + 14.0).left(at.x + 10.0)));
    }
    if let Some(menu) = file_menu::view(app, p) {
        layers = layers.push(menu);
    }

    if app.palette_open {
        let backdrop = mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::ClosePalette);

        let overlay = container(view_palette_overlay(app))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Start)
            .padding(Padding {
                top: 72.0,
                right: 16.0,
                bottom: 16.0,
                left: 16.0,
            });

        layers = layers.push(iced::widget::opaque(backdrop)).push(overlay);
    }

    if app.ribbon_menu_open {
        let clamped = clamp_popup_pos(
            app.ribbon_menu_pos,
            RIBBON_MENU_WIDTH,
            RIBBON_MENU_HEIGHT,
            app.window_size,
        );
        let backdrop = mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseRibbonMenu);

        let overlay = container(view_ribbon_menu(app))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Start)
            .padding(Padding {
                top: clamped.y,
                right: 0.0,
                bottom: 0.0,
                left: clamped.x,
            });

        layers = layers.push(iced::widget::opaque(backdrop)).push(overlay);
    }

    if app.context_menu.open {
        layers = layers.push(context_menu::view_context_menu(
            &app.context_menu,
            p,
            app.window_size,
        ));
    }

    if let Some(tour) = tour::view(app, p) {
        layers = layers.push(tour);
    }
    if let Some(slides) = slides::view(app, note_look(app, p), p) {
        return layers.push(slides).into();
    }
    layers.push(view_resize_edges()).into()
}

fn new_window(app: &App) -> Message {
    app.selected_note.clone().map_or(Message::Noop, |note| Message::Layouts(layouts::Event::NewWindow(note)))
}

/// What the search box offers besides notes, as name, keys and message.
fn commands(app: &App) -> [(&'static str, &'static str, Message); 34] {
    [
        ("Home", "Ctrl+Shift+A", Message::GoHome),
        ("New Note", "Ctrl+N", Message::StartCreateNote),
        ("Today", "Ctrl+D", Message::OpenDailyNote),
        ("Insert Template", "Tpl", Message::OpenTemplatesPalette),
        ("Restore Snapshot", "History", Message::OpenSnapshotsPalette),
        ("Toggle Board", "Board", Message::ToggleBoard),
        ("Toggle Inspector", "Ctrl+\\", Message::ToggleInspector),
        ("Toggle Bookmark", "Star", Message::ToggleBookmark),
        ("Reopen Closed Tab", "Ctrl+Shift+T", Message::ReopenTab),
        ("Split View", "Ctrl+Shift+D", Message::ToggleSplit),
        ("New Canvas", "Cards", Message::Viewer(viewer::Event::NewCanvas)),
        ("New Base", "Table", Message::Viewer(viewer::Event::NewBase)),
        ("Random Note", "", Message::RandomNote),
        ("Organize Notes", "Folders", Message::Organizer(organizer::Event::Open)),
        ("Tidy Up", "", Message::Categories(categories::Event::Tidy)),
        ("All Tags", "#", Message::SetSidebarTab(SidebarTab::Tags)),
        ("Unique Note", "Now", Message::UniqueNote),
        ("Raw Markdown", "Ctrl+Shift+M", Message::ToggleRawMode),
        ("Settings", "Ctrl+,", Message::ToggleSettings),
        ("Workspaces", "Tabs", Message::Layouts(layouts::Event::Workspaces)),
        (if app.options.stacked_tabs { "Tabs on Top" } else { "Stack Tabs" }, "Tabs", stacks::toggle()),
        ("Pin Tab", "Tabs", Message::Layouts(layouts::Event::PinOpenNote)),
        ("Open in New Window", "", new_window(app)),
        ("Merge Note Into…", "", Message::Composer(composer::Event::AskMerge)),
        ("Start Slides", "Show", Message::Slides(slides::Event::Start)),
        (if recorder::is_on(app) { "Stop Recording" } else { "Record Voice Note" }, "Mic", Message::Recorder(recorder::Event::Toggle)),
        ("Footnotes", "[^1]", Message::ShowFootnotes),
        ("Open Skills Hub", "AI", Message::OpenSkills(None)),
        ("Sync Now", "Cloud", cloud::sync_message(app)),
        ("Keyboard Shortcuts", "Help", Message::OpenSettingsAt(settings::SettingsTab::Hotkeys)),
        ("Take the Tour", "Help", Message::Tour(tour::Event::Start)),
        ("Show First Steps", "Help", Message::Extra(extras::Change::Flag(options::Flag::Guide))),
        ("Show Welcome Page", "Help", Message::Welcome(welcome::Event::Open)),
        ("Publish Website", "Cloud", Message::OpenSettingsAt(settings::SettingsTab::Publish)),
    ]
}

fn view_palette_overlay(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let placeholder = match app.palette_submode {
        PaletteSubmode::Templates => "Filter templates...",
        PaletteSubmode::Snapshots => "Filter snapshots...",
    };

    let input = text_input(placeholder, &app.palette_query)
        .id(palette_input_id())
        .on_input(Message::PaletteQueryChanged)
        .padding([8, 10])
        .size(13)
        .style(theme::borderless_input)
        .width(Length::Fill);

    let header = row![
        input,
        button(text("Esc").size(10).color(p.text_quiet))
            .on_press(Message::ClosePalette)
            .padding([3, 6])
            .style(theme::ghost_button),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut list_col = column![].spacing(2);
    let q = app.palette_query.trim();

    match app.palette_submode {
        PaletteSubmode::Templates => {
            if app.palette_templates.is_empty() {
                list_col = list_col.push(
                    container(
                        text("No templates found in templates/*.md")
                            .size(12)
                            .color(p.text_quiet),
                    )
                    .padding([8, 10]),
                );
            } else {
                let mut count = 0usize;
                for tpl in &app.palette_templates {
                    let name = note_title(tpl);
                    if fuzzy_match(q, &name) {
                        count += 1;
                        list_col = list_col.push(
                            button(
                                row![
                                    text(name).size(12).color(p.text_primary),
                                    Space::new().width(Length::Fill),
                                    text("template").size(10).color(p.text_quiet),
                                ]
                                .align_y(Alignment::Center),
                            )
                            .width(Length::Fill)
                            .padding([6, 10])
                            .style(theme::ghost_button)
                            .on_press(Message::ApplyTemplate(tpl.clone())),
                        );
                    }
                }
                if count == 0 {
                    list_col = list_col.push(
                        container(text("No matching templates").size(12).color(p.text_quiet))
                            .padding([8, 10]),
                    );
                }
            }
        }
        PaletteSubmode::Snapshots => {
            if app.palette_snapshots.is_empty() {
                list_col = list_col.push(
                    container(
                        text("No older versions of this note")
                            .size(12)
                            .color(p.text_quiet),
                    )
                    .padding([8, 10]),
                );
            } else {
                let mut count = 0usize;
                for snap in &app.palette_snapshots {
                    if fuzzy_match(q, &version_time(snap)) {
                        count += 1;
                        list_col = list_col.push(
                            button(
                                row![
                                    text(version_time(snap)).size(12).color(p.text_primary),
                                    Space::new().width(Length::Fill),
                                    text("restore").size(10).color(p.text_quiet),
                                ]
                                .align_y(Alignment::Center),
                            )
                            .width(Length::Fill)
                            .padding([6, 10])
                            .style(theme::ghost_button)
                            .on_press(Message::RestoreSnapshot(snap.id.clone())),
                        );
                    }
                }
                if count == 0 {
                    list_col = list_col.push(
                        container(text("No matching versions").size(12).color(p.text_quiet))
                            .padding([8, 10]),
                    );
                }
            }
        }
    }

    container(
        column![
            header,
            container(Space::new())
                .width(Length::Fill)
                .height(1)
                .style(theme::pane_edge_container),
            scrollable(list_col).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(Length::Shrink).width(Length::Fill),
        ]
        .spacing(6),
    )
    .width(Length::Fixed(520.0))
    .max_height(380.0)
    .padding(10)
    .style(theme::floating_popover_container)
    .into()
}

fn set_view_mode(app: &mut App, mode: ViewMode) {
    app.last_content_mode = mode;
    match mode {
        ViewMode::Kanban => {
            app.editing = false;
            app.board = kanban::parse_all_tasks(&app.editor.text());
            app.new_card_inputs = vec![String::new(); app.board.columns.len()];
            app.mode = ViewMode::Kanban;
        }
        ViewMode::Note => {
            // Never overwrite editor text when returning from Kanban without card mutation.
            app.mode = ViewMode::Note;
        }
        ViewMode::File => app.mode = if app.extra.viewer.is_some() { ViewMode::File } else { ViewMode::Note },
        ViewMode::Home | ViewMode::Skills => app.mode = mode,
    }
}

/// Before a page that belongs to no note. What was typed is saved first.
fn leave_note(app: &mut App) {
    flush_all_pending_saves(app);
    close_transient_overlays(app);
    app.editing = false;
    app.editing_block = None;
}

fn has_transient_overlays(app: &App) -> bool {
    app.palette_open
        || app.extra.categories.is_asking()
        || app.extra.organizer.is_some()
        || app.menu_open
        || app.open_tabs_menu_open
        || app.ribbon_menu_open
        || app.context_menu.open
        || app.creating_note
        || app.creating_folder
        || app.rename_active
        || app.moving_note
        || app.confirm_delete
        || app.snapshots_open
        || app.find_open
        || app.adding_property_inline
        || app.vault_switcher_open
        || app.extra.folder_menu.is_some()
        || app.extra.file_menu.is_some()
        || app.extra.recording.is_some()
        || app.extra.drag.is_some()
        || app.extra.previews.is_open()
        || app.extra.cloud.log_open
        || app.extra.compact.is_some()
        || app.extra.merge.is_some()
        || app.extra.layouts.menu.is_some()
        || app.extra.layouts.list.is_some()
        || app.manage_vaults_open
        || app.adding_column
        || app.renaming_column.is_some()
        || app.editing_card.is_some()
        || app.adding_card_col.is_some()
}

fn close_transient_overlays(app: &mut App) {
    app.extra.folder_menu = None;
    app.extra.file_menu = None;
    app.extra.drag = None;
    app.extra.previews.close();
    app.extra.cloud.log_open = false;
    app.extra.compact = None;
    app.extra.merge = None;
    app.extra.layouts.menu = None;
    app.extra.layouts.list = None;
    app.extra.categories.close();
    app.extra.organizer = None;
    app.extra.recording = None;
    hotkeys::set_recording(false);
    close_palette(app);
    close_context_menu(app);
    app.menu_open = false;
    app.open_tabs_menu_open = false;
    app.ribbon_menu_open = false;
    app.creating_note = false;
    app.new_note_name.clear();
    app.creating_folder = false;
    app.new_folder_input.clear();
    app.rename_active = false;
    app.rename_input.clear();
    app.moving_note = false;
    app.move_target_input.clear();
    app.confirm_delete = false;
    app.snapshots_open = false;
    app.find_open = false;
    app.adding_property_inline = false;
    app.inline_tag_input.clear();
    app.inline_prop_key.clear();
    app.inline_prop_val.clear();
    app.vault_switcher_open = false;
    app.manage_vaults_open = false;
    app.adding_column = false;
    app.new_column_title.clear();
    app.renaming_column = None;
    app.rename_column_input.clear();
    app.editing_card = None;
    app.edit_card_input.clear();
    app.adding_card_col = None;
}

/// Shows the name of a button while the mouse rests on it.
pub(super) fn hint<'a>(
    content: impl Into<Element<'a, Message>>,
    name: impl Into<String>,
    place: tooltip::Position,
) -> Element<'a, Message> {
    let name = text(name.into()).size(12).wrapping(text::Wrapping::None);
    let name = container(name).padding([4, 8]).style(theme::floating_popover_container);
    tooltip(content, name, place).gap(4).delay(HINT_DELAY).into()
}

fn ribbon_btn<'a>(
    name: String,
    icon: Element<'a, Message>,
    active: bool,
    msg: Message,
) -> Element<'a, Message> {
    let btn = button(
        container(icon)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(theme::transparent_icon_button)
    .on_press(msg);

    let indicator = if active {
        container(Space::new())
            .width(2)
            .height(18)
            .style(theme::active_accent_bar)
    } else {
        container(Space::new()).width(2).height(18)
    };

    row![indicator, hint(btn, name, Position::Right)]
        .spacing(2)
        .align_y(Alignment::Center)
        .into()
}

fn view_ribbon(app: &App) -> Element<'_, Message> {
    let p = theme::current();

    let files_active =
        app.mode == ViewMode::Note && app.sidebar_open && app.sidebar_tab == SidebarTab::Files;
    let board_active = app.mode == ViewMode::Kanban;

    let color_for = |active: bool| {
        if active {
            p.accent
        } else {
            p.text_muted
        }
    };

    let files_msg = if !app.sidebar_open || app.sidebar_tab != SidebarTab::Files {
        Message::SetSidebarTab(SidebarTab::Files)
    } else {
        Message::ToggleSidebar
    };

    let mut col = column![
        ribbon_btn(
            with_keys("Home", Action::Home),
            view_home_icon(&app.home_icon_cache, 22.0),
            app.mode == ViewMode::Home,
            Message::GoHome,
        ),
        container(ribbon_btn(
            "Skills for your AI".to_string(),
            icons::icon(IconKind::Skills, 19.0, color_for(app.mode == ViewMode::Skills)),
            app.mode == ViewMode::Skills,
            Message::OpenSkills(None),
        ))
        .id(tour::id(tour::Spot::Skills)),
        ribbon_btn(
            "Files".to_string(),
            icons::icon(IconKind::Files, 16.0, color_for(app.sidebar_open && app.sidebar_tab == SidebarTab::Files)),
            files_active,
            files_msg,
        ),
    ];
    // The open sidebar has Search beside Bookmarks.
    if !app.sidebar_open {
        col = col.push(ribbon_btn(
            with_keys("Search", Action::FocusSearch),
            icons::icon(IconKind::Search, 16.0, p.text_muted),
            false,
            Message::FocusSearch,
        ));
    }
    if app.feat_daily_notes && app.ribbon_show_daily {
        col = col.push(ribbon_btn(
            with_keys("Today's note", Action::DailyNote),
            icons::icon(IconKind::Calendar, 16.0, p.text_muted),
            false,
            Message::OpenDailyNote,
        ));
    }
    if app.feat_board && app.ribbon_show_board {
        col = col.push(ribbon_btn(
            "Board: tasks of this note as cards".to_string(),
            icons::icon(IconKind::Board, 16.0, color_for(board_active)),
            board_active,
            Message::ToggleBoard,
        ));
    }
    if app.feat_templates && app.ribbon_show_templates {
        col = col.push(ribbon_btn(
            "Insert template".to_string(),
            icons::icon(IconKind::Templates, 16.0, p.text_muted),
            false,
            Message::OpenTemplatesPalette,
        ));
    }
    // The sidebar footer has the Settings gear while the sidebar is open.
    let settings_btn = (!app.sidebar_open).then(|| {
        ribbon_btn(
            with_keys("Settings", Action::Settings),
            icons::icon(IconKind::Settings, 16.0, color_for(app.settings_open)),
            app.settings_open,
            Message::ToggleSettings,
        )
    });
    let col = col
        .push(Space::new().height(Length::Fill))
        .push(settings_btn)
        .spacing(4)
        .padding(Padding {
            top: 8.0,
            right: 2.0,
            bottom: 8.0,
            left: 0.0,
        })
        .align_x(Alignment::Center)
        .height(Length::Fill)
        .width(RIBBON_WIDTH);

    mouse_area(
        container(col)
            .width(RIBBON_WIDTH)
            .height(Length::Fill)
            .style(theme::sidebar_container),
    )
    .on_right_press(Message::OpenRibbonMenu)
    .into()
}

fn view_ribbon_menu(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let items: [(IconKind, &'static str, bool, RibbonItem); 3] = [
        (
            IconKind::Board,
            "Board",
            app.ribbon_show_board,
            RibbonItem::Board,
        ),
        (
            IconKind::Calendar,
            "Open today's daily note",
            app.ribbon_show_daily,
            RibbonItem::Daily,
        ),
        (
            IconKind::Templates,
            "Insert template",
            app.ribbon_show_templates,
            RibbonItem::Templates,
        ),
    ];

    let mut list = column![].spacing(1);
    for (ic, label, checked, item) in items {
        let mut r = row![
            icons::icon(ic, 14.0, p.text_muted),
            text(label)
                .size(12)
                .color(p.text_primary)
                .wrapping(text::Wrapping::None),
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if checked {
            r = r.push(icons::icon(IconKind::Check, 14.0, p.accent));
        }
        list = list.push(
            button(r)
                .width(Length::Fill)
                .padding([6, 10])
                .style(theme::ghost_button)
                .on_press(Message::ToggleRibbonItem(item)),
        );
    }

    list = list.push(
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(theme::pane_edge_container),
    );
    list = list.push(
        button(
            row![
                icons::icon(IconKind::EyeOff, 14.0, p.text_muted),
                text("Hide ribbon")
                    .size(12)
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 10])
        .style(theme::ghost_button)
        .on_press(Message::ToggleRibbonHidden),
    );

    container(list)
        .width(Length::Fixed(RIBBON_MENU_WIDTH))
        .padding(4)
        .style(theme::floating_popover_container)
        .into()
}

fn view_splitter(app: &App, side: SplitterSide) -> Element<'_, Message> {
    let active = app.hovered_splitter == Some(side) || app.dragging_splitter == Some(side);
    let line_width = if active { 2.0 } else { 1.0 };
    let line_style: fn(&Theme) -> container::Style = if active {
        theme::splitter_accent_bar
    } else {
        theme::pane_edge_container
    };
    let line = container(Space::new())
        .width(Length::Fixed(line_width))
        .height(Length::Fill)
        .style(line_style);

    let strip = container(line)
        .width(Length::Fixed(SPLITTER_HIT_WIDTH))
        .height(Length::Fill)
        .center_x(Length::Fixed(SPLITTER_HIT_WIDTH));

    mouse_area(strip)
        .on_enter(Message::SplitterHover(Some(side)))
        .on_exit(Message::SplitterHover(None))
        .on_press(Message::SplitterPress(side))
        .on_release(Message::SplitterRelease)
        .interaction(mouse::Interaction::ResizingHorizontally)
        .into()
}

fn view_left_pane(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let mut content = column![].spacing(10);

    match app.sidebar_tab {
        SidebarTab::Files => {
            let files_header = row![
                text("FILES").size(11).color(p.text_quiet),
                Space::new().width(Length::Fill),
                organizer::open_button(app, p),
                hint(button(icons::icon(IconKind::Plus, 14.0, p.text_muted))
                    .on_press(Message::StartCreateNote)
                    .padding([3, 4])
                    .style(theme::ghost_button), with_keys("New note", Action::NewNote), Position::Bottom),
                hint(button(icons::icon(
                    IconKind::FolderPlus,
                    14.0,
                    if app.creating_folder {
                        p.text_primary
                    } else {
                        p.text_muted
                    },
                ))
                .on_press(Message::ToggleCreateFolder)
                .padding([3, 4])
                .style(if app.creating_folder {
                    theme::ghost_button_active
                } else {
                    theme::ghost_button
                }), "New folder", Position::Bottom),
                hint(button(icons::icon(IconKind::FoldVertical, 14.0, p.text_muted))
                    .on_press(Message::CollapseAllFolders)
                    .padding([3, 4])
                    .style(theme::ghost_button), "Close all folders", Position::Bottom),
            ]
            .spacing(2)
            .align_y(Alignment::Center)
            .padding([0, 4]);

            content = content.push(files_header);

            if app.creating_folder {
                let inline_folder = row![
                    text_input("Folder name...", &app.new_folder_input)
                        .id(new_folder_input_id())
                        .on_input(Message::NewFolderInputChanged)
                        .on_submit(Message::SubmitNewFolder)
                        .padding([5, 8])
                        .size(12)
                        .style(theme::borderless_input)
                        .width(Length::Fill),
                    button(icons::icon(IconKind::Close, 13.0, p.text_muted))
                        .on_press(Message::ToggleCreateFolder)
                        .padding([4, 5])
                        .style(theme::ghost_button),
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                content = content.push(inline_folder);
            }

            if app.creating_note {
                let inline_create = row![
                    text_input("Note title...", &app.new_note_name)
                        .id(new_note_input_id())
                        .on_input(Message::NewNoteNameChanged)
                        .on_submit(Message::CreateNote)
                        .padding([5, 8])
                        .size(12)
                        .style(theme::borderless_input)
                        .width(Length::Fill),
                    button(icons::icon(IconKind::Close, 13.0, p.text_muted))
                        .on_press(Message::CancelCreateNote)
                        .padding([4, 5])
                        .style(theme::ghost_button),
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                content = content.push(inline_create);
            }

            let mut list_col = column![].spacing(2).width(Length::Fill);
            if app.tree.is_empty() {
                let hint = if app.extra.loading.is_some() { "Loading notes…" } else { "No notes yet" };
                list_col = list_col.push(container(text(hint).size(12).color(p.text_quiet)).padding([6, 8]));
            }
            for entry in app.tree.iter().cloned() {
                match entry {
                    TreeEntry::Dir {
                        path,
                        name,
                        depth,
                        collapsed,
                    } => {
                        let chevron_kind = if collapsed {
                            IconKind::ChevronRight
                        } else {
                            IconKind::ChevronDown
                        };
                        let left_pad = 8.0 + (depth as f32) * 14.0;
                        let relative = vault_config::relative(&app.vault_root, &path);
                        let style = app.vault_config.folder_style(&relative);
                        let name_color = style
                            .and_then(|s| s.color)
                            .map_or(p.text_muted, |c| p.series[c % p.series.len()]);
                        let folder_icon = style
                            .and_then(|s| IconKind::folder_icon(&s.icon))
                            .map(|kind| icons::icon(kind, 13.0, name_color));
                        let icon_px = if folder_icon.is_some() { 34.0 } else { 16.0 };
                        let max_chars = sidebar_max_chars(app.left_sidebar_width, depth, icon_px);
                        let menu_path = path.clone();
                        let display_name = truncate_ellipsis(&name, max_chars);
                        let btn = button(
                            row![icons::icon(chevron_kind, 12.0, p.text_quiet)]
                                .push(folder_icon)
                                .push(
                                    text(display_name)
                                        .size(12)
                                        .color(name_color)
                                        .wrapping(text::Wrapping::None),
                                )
                            .spacing(4)
                            .height(Length::Fill)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .height(Length::Fixed(26.0))
                        .padding(Padding {
                            top: 0.0,
                            right: 8.0,
                            bottom: 0.0,
                            left: left_pad,
                        })
                        .style(theme::ghost_button)
                        .on_press(Message::ToggleDir(path));
                        list_col = list_col.push(drag_row(app, file_menu::with_menu(btn, &menu_path), &menu_path, &menu_path));
                    }
                    TreeEntry::Note { path, label, depth } => {
                        let is_active = app.selected_note.as_ref() == Some(&path);
                        let left_pad = 8.0 + (depth as f32) * 14.0;
                        let max_chars = sidebar_max_chars(app.left_sidebar_width, depth, 0.0);
                        let display_label = truncate_ellipsis(&label, max_chars);
                        let btn = button(
                            container(
                                text(display_label)
                                    .size(13)
                                    .wrapping(text::Wrapping::None),
                            )
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .height(Length::Fixed(26.0))
                        .padding(Padding {
                            top: 0.0,
                            right: 8.0,
                            bottom: 0.0,
                            left: left_pad,
                        })
                        .style(theme::nav_pill_button(is_active))
                        .on_press(Message::SelectNote(path.clone()));
                        let folder = path.parent().unwrap_or(&app.vault_root);
                        list_col = list_col.push(drag_row(app, file_menu::with_menu(btn, &path), &path, folder));
                    }
                    TreeEntry::Asset {
                        name,
                        path,
                        kind,
                        depth,
                    } => {
                        let left_pad = 8.0 + (depth as f32) * 14.0;
                        let extension = path
                            .extension()
                            .map(|extension| extension.to_string_lossy().to_uppercase())
                            .unwrap_or_default();
                        let (badge_label, badge_px) = match kind {
                            vault::AssetKind::Picture | vault::AssetKind::Document if extension.len() > 3 => (extension.as_str(), 38.0),
                            vault::AssetKind::Picture | vault::AssetKind::Document => (extension.as_str(), 32.0),
                            vault::AssetKind::Base => ("BASE", 38.0),
                            vault::AssetKind::Canvas => ("CANVAS", 50.0),
                        };
                        let max_chars = sidebar_max_chars(app.left_sidebar_width, depth, badge_px);
                        let display_name = truncate_ellipsis(&name, max_chars);
                        let badge = container(text(badge_label.to_string()).size(9).color(p.text_quiet))
                            .padding(Padding::from([1, 4]))
                            .style(theme::tag_pill_quiet);
                        let btn = button(
                            row![
                                text(display_name)
                                    .size(12)
                                    .color(p.text_muted)
                                    .wrapping(text::Wrapping::None),
                                Space::new().width(Length::Fill),
                                badge,
                            ]
                            .spacing(6)
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .height(Length::Fixed(26.0))
                        .padding(Padding {
                            top: 0.0,
                            right: 8.0,
                            bottom: 0.0,
                            left: left_pad,
                        })
                        .style(theme::ghost_button)
                        .on_press(Message::Viewer(viewer::Event::Open(path.clone())));
                        list_col = list_col.push(file_menu::with_menu(btn, &path));
                    }
                }
            }
            content = content.push(
                scrollable(list_col)
                    .direction(theme::slim_scrollbar()).style(theme::subtle_scrollable)
                    .width(Length::Fill)
                    .height(Length::Fill),
            );
        }
        SidebarTab::Search => {
            content = content.push(finder::view(app));
        }
        SidebarTab::Categories => {
            content = content.push(categories::view(app, p));
        }
        SidebarTab::Tags => {
            content = content.push(tags::view(app, p));
        }
        SidebarTab::Bookmarks => {
            let resolved_bookmarks: Vec<PathBuf> = app
                .bookmarks
                .iter()
                .filter_map(|key| find_note_by_search_key(&app.vault_root, &app.notes, key))
                .collect();

            let mut list_col = column![].spacing(2).width(Length::Fill);
            if resolved_bookmarks.is_empty() {
                list_col = list_col.push(
                    container(text("No bookmarks yet").size(12).color(p.text_quiet))
                        .padding([4, 6]),
                );
            } else {
                for path in resolved_bookmarks {
                    let is_active = app.selected_note.as_ref() == Some(&path);
                    let label = note_title(&path);
                    let btn = button(
                        row![
                            icons::icon(IconKind::Bookmark, 12.0, p.accent),
                            text(label)
                                .size(13)
                                .wrapping(text::Wrapping::None),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .height(Length::Fixed(28.0))
                    .padding([0, 8])
                    .style(if is_active {
                        theme::ghost_button_active
                    } else {
                        theme::ghost_button
                    })
                    .on_press(Message::SelectNote(path.clone()));
                    list_col = list_col.push(file_menu::with_menu(btn, &path));
                }
            }

            content = content.push(
                scrollable(list_col)
                    .direction(theme::slim_scrollbar()).style(theme::subtle_scrollable)
                    .width(Length::Fill)
                    .height(Length::Fill),
            );
        }
    }

    let upper = container(content)
        .padding(Padding {
            top: 10.0,
            right: 10.0,
            bottom: 6.0,
            left: 10.0,
        })
        .width(Length::Fill)
        .height(Length::Fill);

    let vault_btn = mouse_area(
        button(
            container(
                row![
                    icons::icon(IconKind::ChevronsUpDown, 14.0, p.text_muted),
                    text(truncate_ellipsis(
                        &vault_folder_name(&app.vault_root),
                        sidebar_max_chars(app.left_sidebar_width, 0, 56.0),
                    ))
                        .size(14)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(30.0))
        .padding([0, 8])
        .style(if app.vault_switcher_open {
            theme::ghost_button_active
        } else {
            theme::ghost_button
        })
        .on_press(Message::ToggleVaultSwitcher),
    )
    .on_enter(Message::VaultFooterHover(true))
    .on_exit(Message::VaultFooterHover(false));

    let settings_btn = button(icons::icon(
        IconKind::Settings,
        16.0,
        if app.settings_open { p.accent } else { p.text_muted },
    ))
    .on_press(Message::ToggleSettings)
    .padding(7)
    .style(theme::ghost_button);
    let settings_btn = hint(settings_btn, with_keys("Settings", Action::Settings), Position::Top);
    let settings_btn = container(settings_btn).id(tour::id(tour::Spot::Settings));

    let footer_row = container(
        row![vault_btn, settings_btn]
            .spacing(4)
            .align_y(Alignment::Center),
    )
        .width(Length::Fill)
        .height(Length::Fixed(SIDEBAR_FOOTER_HEIGHT))
        .padding([0, 8])
        .align_y(Alignment::Center);

    let shell = column![
        upper,
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(theme::pane_edge_container),
        footer_row,
    ]
    .width(app.left_sidebar_width)
    .height(Length::Fill);

    container(shell)
        .width(app.left_sidebar_width)
        .height(Length::Fill)
        .style(theme::sidebar_container)
        .into()
}

fn view_vault_switcher_popover(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let active_key = normalized_vault_key(&app.vault_root);

    let mut name_counts: BTreeMap<String, usize> = BTreeMap::new();
    for v in &app.recent_vaults {
        *name_counts
            .entry(vault_folder_name(v).to_lowercase())
            .or_insert(0) += 1;
    }

    let mut list = column![].spacing(1);
    for v in &app.recent_vaults {
        let is_active = normalized_vault_key(v) == active_key;
        let name = vault_folder_name(v);
        let has_dup_name = name_counts.get(&name.to_lowercase()).copied().unwrap_or(0) > 1;

        let label: Element<'_, Message> = if has_dup_name {
            let parent = v
                .parent()
                .map(|par| par.to_string_lossy().into_owned())
                .unwrap_or_default();
            column![
                text(name)
                    .size(12)
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None),
                text(parent)
                    .size(10)
                    .color(p.text_quiet)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(1)
            .into()
        } else {
            text(name)
                .size(12)
                .color(p.text_primary)
                .wrapping(text::Wrapping::None)
                .into()
        };

        let mut row_content = row![label, Space::new().width(Length::Fill)]
            .spacing(6)
            .align_y(Alignment::Center);
        if is_active {
            row_content = row_content.push(icons::icon(IconKind::Check, 13.0, p.accent));
        }

        let pick_btn = button(row_content)
            .width(Length::Fill)
            .padding([6, 8])
            .style(if is_active {
                theme::ghost_button_active
            } else {
                theme::ghost_button
            })
            .on_press(Message::OpenRecentVault(v.clone()));

        if app.manage_vaults_open && !is_active {
            list = list.push(
                row![
                    pick_btn,
                    hint(button(icons::icon(IconKind::Close, 11.0, p.text_quiet))
                        .on_press(Message::RemoveRecentVault(v.clone()))
                        .padding([5, 6])
                        .style(theme::ghost_destructive_button), "Remove from this list", Position::Top),
                ]
                .spacing(2)
                .align_y(Alignment::Center),
            );
        } else {
            list = list.push(pick_btn);
        }
    }

    let mut body = column![
        scrollable(list).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(Length::Shrink),
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(theme::pane_edge_container),
        button(
            row![
                icons::icon(IconKind::Vault, 14.0, p.text_muted),
                text("Manage vaults...")
                    .size(12)
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([6, 8])
        .style(if app.manage_vaults_open {
            theme::ghost_button_active
        } else {
            theme::ghost_button
        })
        .on_press(Message::ToggleManageVaults),
    ]
    .spacing(4);

    if app.manage_vaults_open {
        let inline_manage = container(
            column![
                text_input("Open vault folder...", &app.vault_input)
                    .on_input(Message::VaultInputChanged)
                    .on_submit(Message::SwitchVault)
                    .padding([5, 8])
                    .size(12)
                    .style(theme::borderless_input)
                    .width(Length::Fill),
                row![
                    button(text("Open").size(11))
                        .on_press(Message::SwitchVault)
                        .padding([3, 8])
                        .style(theme::ghost_button_active),
                    button(text("Cancel").size(11))
                        .on_press(Message::ToggleManageVaults)
                        .padding([3, 8])
                        .style(theme::ghost_button),
                ]
                .spacing(6),
            ]
            .spacing(6),
        )
        .padding([4, 4])
        .width(Length::Fill);
        body = body.push(inline_manage);
    }

    container(body)
        .width(Length::Fixed(VAULT_POPOVER_WIDTH))
        .max_height(360.0)
        .padding(5)
        .style(theme::floating_popover_container)
        .into()
}

fn sidebar_top_tab_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = theme::from_theme(theme);
        let (background, text_color) = if active {
            (Some(Background::Color(p.active)), p.accent)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (Some(Background::Color(p.hover)), p.text_primary)
                }
                button::Status::Active | button::Status::Disabled => (None, p.text_muted),
            }
        };
        button::Style {
            background,
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: iced::border::Radius::from(theme::RADIUS_MD),
            },
            ..button::Style::default()
        }
    }
}

fn tab_bar_shell_style(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        if active {
            theme::tab_active_container(theme)
        } else {
            let p = theme::from_theme(theme);
            container::Style {
                background: Some(Background::Color(Color::TRANSPARENT)),
                text_color: Some(p.text_muted),
                ..container::Style::default()
            }
        }
    }
}

fn tab_title_button_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        if active {
            let p = theme::from_theme(theme);
            button::Style {
                background: None,
                text_color: p.text_primary,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: iced::border::Radius {
                        top_left: 8.0,
                        top_right: 0.0,
                        bottom_right: 0.0,
                        bottom_left: 0.0,
                    },
                },
                ..button::Style::default()
            }
        } else {
            theme::tab_inactive_button(theme, status)
        }
    }
}

fn tab_width_for_label(label: &str) -> f32 {
    (label.chars().count() as f32 * 7.2 + 52.0).clamp(TAB_MIN_WIDTH, TAB_MAX_WIDTH)
}

fn resize_strip<'a>(
    dir: iced::window::Direction,
    cursor: mouse::Interaction,
    w: Length,
    h: Length,
) -> Element<'a, Message> {
    mouse_area(Space::new().width(w).height(h))
        .interaction(cursor)
        .on_press(Message::WindowDragResize(dir))
        .into()
}

fn view_resize_edges<'a>() -> Element<'a, Message> {
    use iced::mouse::Interaction;
    use iced::window::Direction;

    let e = RESIZE_EDGE_PX;
    let top_row = row![
        resize_strip(Direction::NorthWest, Interaction::ResizingDiagonallyDown, Length::Fixed(e), Length::Fixed(e)),
        resize_strip(Direction::North, Interaction::ResizingVertically, Length::Fill, Length::Fixed(e)),
        resize_strip(Direction::NorthEast, Interaction::ResizingDiagonallyUp, Length::Fixed(e), Length::Fixed(e)),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(e));

    let mid_row = row![
        resize_strip(Direction::West, Interaction::ResizingHorizontally, Length::Fixed(e), Length::Fill),
        Space::new().width(Length::Fill).height(Length::Fill),
        resize_strip(Direction::East, Interaction::ResizingHorizontally, Length::Fixed(e), Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let bot_row = row![
        resize_strip(Direction::SouthWest, Interaction::ResizingDiagonallyUp, Length::Fixed(e), Length::Fixed(e)),
        resize_strip(Direction::South, Interaction::ResizingVertically, Length::Fill, Length::Fixed(e)),
        resize_strip(Direction::SouthEast, Interaction::ResizingDiagonallyDown, Length::Fixed(e), Length::Fixed(e)),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(e));

    column![top_row, mid_row, bot_row]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_tab_bar(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let mut tabs_row = row![].height(Length::Fixed(TAB_BAR_HEIGHT)).align_y(Alignment::Center);

    // Stacked tabs have their names beside the note.
    let on_top = if stacks::is_on(app) { &[] } else { app.open_tabs.as_slice() };
    for (idx, tab_path) in on_top.iter().enumerate() {
        let is_active = idx == app.active_tab;
        let label = truncate_label(&note_title(tab_path), 21);
        let tab_width = tab_width_for_label(&label);
        let title_btn = button(
            container(
                text(label)
                    .size(12)
                    .color(if is_active {
                        p.text_primary
                    } else {
                        p.text_muted
                    })
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Center)
            .clip(true),
        )
        .padding(Padding {
            top: 0.0,
            right: 4.0,
            bottom: 0.0,
            left: 12.0,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(tab_title_button_style(is_active))
        .on_press(Message::SwitchTab(idx));
        let title_btn = mouse_area(title_btn).on_right_press(Message::Layouts(layouts::Event::TabMenu(idx)));

        let is_pinned = layouts::is_pinned(app, tab_path);
        let close_btn = button(
            container(icons::icon(
                if is_pinned { IconKind::Pin } else { IconKind::Close },
                12.0,
                if is_active {
                    p.text_muted
                } else {
                    p.text_quiet
                },
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(20.0))
        .height(Length::Fixed(20.0))
        .padding(0)
        .style(theme::ghost_button)
        .on_press(if is_pinned { Message::Layouts(layouts::Event::Pin(idx)) } else { Message::CloseTab(idx) });
        let close_btn = hint(close_btn, if is_pinned { "Unpin tab" } else { "Close tab" }, Position::Bottom);

        let inner_row = row![title_btn, close_btn]
            .spacing(2)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 6.0,
                bottom: 0.0,
                left: 0.0,
            })
            .align_y(Alignment::Center);

        let tab_item: Element<'_, Message> = if is_active {
            let tab_surface = container(inner_row)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(tab_bar_shell_style(true));
            let framed = container(tab_surface)
                .width(Length::Fixed(tab_width))
                .max_width(TAB_MAX_WIDTH)
                .height(Length::Fill)
                .padding(Padding {
                    top: 1.0,
                    right: 1.0,
                    bottom: 0.0,
                    left: 1.0,
                })
                .style(theme::tab_active_frame_container);
            container(framed)
                .padding(Padding {
                    top: 4.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                })
                .height(Length::Fixed(TAB_BAR_HEIGHT))
                .into()
        } else {
            let tab_surface = container(inner_row)
                .width(Length::Fixed(tab_width))
                .max_width(TAB_MAX_WIDTH)
                .height(Length::Fill)
                .style(tab_bar_shell_style(false));
            container(tab_surface)
                .padding(Padding {
                    top: 4.0,
                    right: 0.0,
                    bottom: 1.0,
                    left: 0.0,
                })
                .height(Length::Fixed(TAB_BAR_HEIGHT))
                .into()
        };

        tabs_row = tabs_row.push(tab_item);

        let next_is_inactive = idx + 1 < app.open_tabs.len() && idx + 1 != app.active_tab;
        if !is_active && next_is_inactive {
            tabs_row = tabs_row.push(
                container(
                    container(Space::new())
                        .width(1)
                        .height(16)
                        .style(theme::pane_edge_container),
                )
                .height(Length::Fixed(TAB_BAR_HEIGHT))
                .align_y(Alignment::Center),
            );
        }
    }

    let drag_spacer = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(Message::TitlebarPress);

    let tabs_scroll = scrollable(tabs_row)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new()
                .width(0)
                .scroller_width(0),
        ))
        .width(Length::Shrink)
        .height(Length::Fixed(TAB_BAR_HEIGHT));

    // However many tabs are open, some room to grab the window is left beside them.
    let tabs_scroll = container(tabs_scroll).padding(Padding::ZERO.right(DRAG_ROOM));
    let tabs_area = stack![drag_spacer, tabs_scroll]
        .width(Length::Fill)
        .height(Length::Fixed(TAB_BAR_HEIGHT));

    let add_btn = button(icons::icon(IconKind::Plus, 14.0, p.text_muted))
        .on_press(Message::StartCreateNote)
        .padding([5, 6])
        .style(theme::ghost_button);
    let add_btn = hint(add_btn, with_keys("New note", Action::NewNote), Position::Bottom);

    let update_btn = (app.extra.updates.has_newer() && !app.extra.is_extra_window).then(|| {
        let is_busy = app.extra.updates.is_installing;
        let update = button(text(if is_busy { "Updating…" } else { "Update" }).size(12).color(p.accent))
            .on_press_maybe((!is_busy).then_some(Message::Update))
            .padding([4, 10])
            .style(theme::ghost_button_active);
        hint(update, app.extra.updates.about(), Position::Bottom)
    });

    let tabs_dropdown_btn = button(icons::icon(
        IconKind::ChevronDown,
        13.0,
        if app.open_tabs_menu_open {
            p.accent
        } else {
            p.text_muted
        },
    ))
    .on_press(Message::ToggleOpenTabsMenu)
    .padding([5, 6])
    .style(theme::inspector_tab_button(app.open_tabs_menu_open));
    let tabs_dropdown_btn = hint(tabs_dropdown_btn, "All open tabs", Position::Bottom);

    let right_toggle_btn = button(icons::icon(
        IconKind::PanelRight,
        15.0,
        if app.inspector_open {
            p.accent
        } else {
            p.text_muted
        },
    ))
    .on_press(Message::ToggleInspector)
    .padding([5, 6])
    .style(theme::ghost_button);
    let right_toggle_btn = hint(right_toggle_btn, with_keys("Links, tags and outline", Action::Inspector), Position::Bottom);

    let pane_divider = || {
        container(Space::new())
            .width(1)
            .height(Length::Fixed(TAB_BAR_HEIGHT))
            .style(theme::pane_edge_container)
    };

    let ctrl_divider = container(
        container(Space::new())
            .width(1)
            .height(16)
            .style(theme::pane_edge_container),
    )
    .padding(Padding {
        top: 0.0,
        right: if app.inspector_open { 2.0 } else { 4.0 },
        bottom: 0.0,
        left: if app.inspector_open { 2.0 } else { 4.0 },
    })
    .height(Length::Fixed(TAB_BAR_HEIGHT))
    .align_y(Alignment::Center);

    let min_btn = button(
        container(icons::icon(IconKind::WindowMinimize, 12.0, p.text_muted))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(WINDOW_CTRL_WIDTH))
    .height(Length::Fixed(TAB_BAR_HEIGHT))
    .padding(0)
    .style(theme::ghost_button)
    .on_press(Message::WindowMinimize);
    let min_btn = hint(min_btn, "Minimize", Position::Bottom);

    let max_btn = button(
        container(icons::icon(IconKind::WindowMaximize, 12.0, p.text_muted))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(WINDOW_CTRL_WIDTH))
    .height(Length::Fixed(TAB_BAR_HEIGHT))
    .padding(0)
    .style(theme::ghost_button)
    .on_press(Message::WindowToggleMaximize);
    let max_btn = hint(max_btn, "Maximize or restore", Position::Bottom);

    let close_icon_color = if app.window_close_hovered {
        p.accent_white
    } else {
        p.text_muted
    };
    let close_btn = mouse_area(
        button(
            container(icons::icon(IconKind::Close, 12.0, close_icon_color))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(WINDOW_CTRL_WIDTH))
        .height(Length::Fixed(TAB_BAR_HEIGHT))
        .padding(0)
        .style(theme::window_close_button)
        .on_press(Message::WindowClose),
    )
    .on_enter(Message::WindowCloseHover(true))
    .on_exit(Message::WindowCloseHover(false));
    let close_btn = hint(close_btn, "Close", Position::Bottom);

    let left_toggle_btn = container(
        button(icons::icon(
            IconKind::PanelLeft,
            15.0,
            if app.sidebar_open {
                p.accent
            } else {
                p.text_muted
            },
        ))
        .on_press(Message::ToggleSidebar)
        .padding([5, 6])
        .style(theme::ghost_button),
    )
    .width(Length::Fixed(RIBBON_WIDTH))
    .height(Length::Fixed(TAB_BAR_HEIGHT))
    .center_x(Length::Fixed(RIBBON_WIDTH))
    .align_y(Alignment::Center);

    let mut bar_row = row![left_toggle_btn]
        .width(Length::Fill)
        .height(Length::Fixed(TAB_BAR_HEIGHT))
        .align_y(Alignment::Center);

    if !app.ribbon_hidden {
        bar_row = bar_row.push(pane_divider());
    }

    if app.sidebar_open {
        let sidebar_tab_btn = |name: String, kind: IconKind, tab: SidebarTab| {
            let active = app.sidebar_tab == tab;
            let icon_color = if active { p.accent } else { p.text_muted };
            hint(button(icons::icon(kind, 15.0, icon_color))
                .padding([5, 7])
                .style(sidebar_top_tab_button(active))
                .on_press(Message::SetSidebarTab(tab)), name, Position::Bottom)
        };

        let sidebar_zone_width = if app.ribbon_hidden {
            (app.left_sidebar_width + 2.5 - RIBBON_WIDTH).max(0.0)
        } else {
            app.left_sidebar_width + 2.5
        };

        let sidebar_tabs = container(
            row![
                sidebar_tab_btn("Files".to_string(), IconKind::Files, SidebarTab::Files),
                sidebar_tab_btn("Categories".to_string(), IconKind::Categories, SidebarTab::Categories),
                sidebar_tab_btn("Tags".to_string(), IconKind::Tag, SidebarTab::Tags),
                sidebar_tab_btn("Bookmarks".to_string(), IconKind::Bookmark, SidebarTab::Bookmarks),
                container(sidebar_tab_btn(with_keys("Search", Action::FocusSearch), IconKind::Search, SidebarTab::Search)).id(tour::id(tour::Spot::Search)),
                mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                    .on_press(Message::TitlebarPress),
            ]
            .spacing(4)
            .height(Length::Fixed(TAB_BAR_HEIGHT))
            .padding(Padding {
                top: 0.0,
                right: 6.0,
                bottom: 0.0,
                left: 8.0,
            })
            .align_y(Alignment::Center),
        )
        .width(Length::Fixed(sidebar_zone_width))
        .height(Length::Fixed(TAB_BAR_HEIGHT))
        .align_y(Alignment::Center);

        bar_row = bar_row.push(sidebar_tabs).push(pane_divider());
    }

    bar_row = bar_row.push(tabs_area);

    if app.inspector_open {
        let center_actions = container(
            row![update_btn, add_btn, tabs_dropdown_btn, right_toggle_btn]
                .spacing(0)
                .align_y(Alignment::Center),
        )
        .height(Length::Fixed(TAB_BAR_HEIGHT))
        .padding(Padding {
            top: 0.0,
            right: 4.0,
            bottom: 0.0,
            left: 4.0,
        })
        .align_y(Alignment::Center);

        let inspector_tab_btn = |name: &str, kind: IconKind, tab: InspectorTab| {
            let active = app.inspector_tab == tab;
            hint(button(icons::icon(
                kind,
                14.0,
                if active { p.accent } else { p.text_muted },
            ))
            .padding([5, 4])
            .style(theme::inspector_tab_button(active))
            .on_press(Message::SetInspectorTab(tab)), name, Position::Bottom)
        };

        let mut inspector_tabs = row![].spacing(2).align_y(Alignment::Center);
        if app.feat_backlinks {
            inspector_tabs =
                inspector_tabs.push(inspector_tab_btn("Backlinks", IconKind::Backlinks, InspectorTab::Backlinks));
        }
        inspector_tabs = inspector_tabs
            .push(inspector_tab_btn(
                "Links in this note",
                IconKind::OutgoingLinks,
                InspectorTab::Links,
            ))
            .push(inspector_tab_btn("Tags", IconKind::Tag, InspectorTab::Tags))
            .push(inspector_tab_btn(
                "Properties",
                IconKind::Properties,
                InspectorTab::Properties,
            ))
            .push(inspector_tab_btn(
                "Outline",
                IconKind::ListOutline,
                InspectorTab::Outline,
            ))
            .push(inspector_tab_btn("Footnotes", IconKind::Footnote, InspectorTab::Footnotes));

        let inspector_header = container(
            row![
                inspector_tabs,
                mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                    .on_press(Message::TitlebarPress),
                ctrl_divider,
                min_btn,
                max_btn,
                close_btn,
            ]
            .spacing(0)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: 4.0,
            })
            .height(Length::Fixed(TAB_BAR_HEIGHT))
            .align_y(Alignment::Center),
        )
        .width(Length::Fixed(app.right_sidebar_width + 2.5))
        .height(Length::Fixed(TAB_BAR_HEIGHT))
        .align_y(Alignment::Center);

        bar_row = bar_row
            .push(center_actions)
            .push(pane_divider())
            .push(inspector_header);
    } else {
        let right_controls = container(
            row![
                update_btn,
                add_btn,
                tabs_dropdown_btn,
                right_toggle_btn,
                ctrl_divider,
                min_btn,
                max_btn,
                close_btn,
            ]
            .spacing(0)
            .align_y(Alignment::Center),
        )
        .height(Length::Fixed(TAB_BAR_HEIGHT))
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: 4.0,
        })
        .align_y(Alignment::Center);

        bar_row = bar_row.push(right_controls);
    }

    let bar_bottom_line = column![
        Space::new().width(Length::Fill).height(Length::Fill),
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(theme::pane_edge_container),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(TAB_BAR_HEIGHT));

    container(stack![bar_bottom_line, bar_row])
        .width(Length::Fill)
        .height(Length::Fixed(TAB_BAR_HEIGHT))
        .style(theme::sidebar_container)
        .into()
}

fn note_look(app: &App, p: theme::PaletteTokens) -> blocks::NoteLook<'_> {
    blocks::NoteLook {
        blocks: &app.blocks,
        editing_block: app.editing_block,
        open_cell: app.extra.cell,
        code_editor: &app.block_code_editor,
        base_font: note_font(app),
        base_size: app.font_size,
        readable_line_length: app.readable_line_length,
        column_width: app.column_width,
        line_height: app.line_height,
        palette: p,
        line_numbers: app.options.line_numbers,
        gallery: &app.extra.gallery,
        found_block: app.extra.found_block,
        is_right: split::is_right(app),
        spelling: app.options.spelling,
        picks: &app.extra.picks,
        toggled: &app.extra.toggled,
        excerpts: &app.extra.previews.excerpts,
        playing: recorder::playing(app),
    }
}

fn view_center_pane(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    // Home and the skills belong to no note, so they have no header either.
    let has_header = !matches!(app.mode, ViewMode::Home | ViewMode::Skills);

    let mut shell = column![];

    if has_header {
        let can_back = app.nav_history_idx > 0 && app.nav_history_idx < app.nav_history.len();
        let can_forward = app.nav_history_idx + 1 < app.nav_history.len();

        let back_btn = button(icons::icon(
            IconKind::ArrowLeft,
            14.0,
            if can_back { p.text_muted } else { p.text_quiet },
        ))
        .padding([4, 6])
        .style(theme::ghost_button)
        .on_press_maybe(can_back.then_some(Message::NavBack));
        let back_btn = hint(back_btn, "Back", Position::Bottom);

        let forward_btn = button(icons::icon(
            IconKind::ArrowRight,
            14.0,
            if can_forward {
                p.text_muted
            } else {
                p.text_quiet
            },
        ))
        .padding([4, 6])
        .style(theme::ghost_button)
        .on_press_maybe(can_forward.then_some(Message::NavForward));
        let forward_btn = hint(forward_btn, "Forward", Position::Bottom);

        let mut header_row = row![back_btn, forward_btn]
            .spacing(4)
            .align_y(Alignment::Center)
            .padding([0, 12]);

        if app.mode == ViewMode::File {
            header_row = header_row.push(viewer::header(app, p));
        } else if let Some(selected) = &app.selected_note {
            let parts = relative_path_parts(&app.vault_root, selected);
            if parts.len() > 1 {
                let mut acc = app.vault_root.clone();
                for seg in &parts[..parts.len() - 1] {
                    acc.push(seg);
                    header_row = header_row
                        .push(
                            button(
                                text(seg.clone())
                                    .size(12)
                                    .color(p.text_muted)
                                    .wrapping(text::Wrapping::None),
                            )
                            .padding([2, 4])
                            .style(theme::ghost_button)
                            .on_press(Message::RevealFolder(acc.clone())),
                        )
                        .push(text("/").size(11).color(p.text_quiet));
                }
            }
            header_row = header_row.push(
                text(note_title(selected))
                    .size(13)
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None),
            );
        } else {
            header_row = header_row.push(
                text("No note selected")
                    .size(13)
                    .color(p.text_quiet)
                    .wrapping(text::Wrapping::None),
            );
        }

        header_row = header_row.push(Space::new().width(if app.mode == ViewMode::File { Length::Shrink } else { Length::Fill }));

        header_row = header_row.push(compact::chip(app, p));
        header_row = header_row.push(
            hint(button(icons::icon(
                IconKind::BookOpen,
                14.0,
                if app.raw_mode {
                    p.accent
                } else {
                    p.text_muted
                },
            ))
            .on_press(Message::ToggleRawMode)
            .padding([4, 6])
            .style(theme::ghost_button), with_keys("Source mode: plain Markdown", Action::SourceMode), Position::Bottom),
        );

        if app.feat_board {
            header_row = header_row.push(
                hint(button(icons::icon(
                    IconKind::Board,
                    14.0,
                    if app.mode == ViewMode::Kanban {
                        p.accent
                    } else {
                        p.text_muted
                    },
                ))
                .on_press(Message::ToggleBoard)
                .padding([4, 6])
                .style(theme::inspector_tab_button(app.mode == ViewMode::Kanban)), "Board: tasks of this note as cards", Position::Bottom),
            );
        }

        if app.selected_note.is_some() {
            header_row = header_row.push(
                hint(button(icons::icon(
                    IconKind::MoreVertical,
                    14.0,
                    if app.menu_open {
                        p.text_primary
                    } else {
                        p.text_muted
                    },
                ))
                .on_press(Message::ToggleMenu)
                .padding([4, 6])
                .style(if app.menu_open {
                    theme::ghost_button_active
                } else {
                    theme::ghost_button
                }), "More actions", Position::Bottom),
            );
        }

        let header = mouse_area(
            container(header_row)
                .width(Length::Fill)
                .height(HEADER_HEIGHT)
                .align_y(Alignment::Center)
                .style(theme::header_canvas_container),
        )
        .on_press(Message::ExitEditMode);

        shell = shell.push(header);
    }

    let body: Element<'_, Message> = match app.mode {
        ViewMode::Note if app.selected_note.is_none() => container(
            column![
                text("No note selected")
                    .size(15)
                    .color(p.text_muted),
                text("Select a note from the sidebar or press Ctrl+N to create one.")
                    .size(12)
                    .color(p.text_quiet),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .style(theme::canvas_container)
        .into(),
        ViewMode::Note if let (true, Some(content)) = (app.raw_mode, app.editor.editor()) => {
            let editor = text_editor(content)
                .id(editor_id())
                .placeholder("Start writing Markdown...")
                .on_action(Message::EditorAction)
                .font(note_font(app))
                .size(f32::from(app.font_size))
                .line_height(text::LineHeight::Relative(app.line_height))
                .padding(Padding {
                    top: 36.0,
                    right: 0.0,
                    bottom: 96.0,
                    left: 0.0,
                })
                .height(Length::Fill)
                .style(theme::borderless_editor);
            let mode = app.extra.vim.mode;
            let editor: Element<'_, Message> = if app.options.vim_keys {
                editor.key_binding(move |press| vim::binding(mode, press)).into()
            } else {
                editor.into()
            };
            let max_w =
                blocks::reading_column_max_width(app.readable_line_length, app.column_width);
            let pad_h = if app.readable_line_length {
                40.0
            } else {
                44.0
            };
            let doc_column = container(editor)
                .width(Length::Fill)
                .height(Length::Fill)
                .max_width(max_w);
            let raw_body: Element<'_, Message> = container(doc_column)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .padding(Padding {
                    top: 0.0,
                    right: pad_h,
                    bottom: 0.0,
                    left: pad_h,
                })
                .style(theme::canvas_container)
                .into();
            mouse_area(raw_body)
                .on_right_press(Message::OpenEditorContextMenu(None))
                .into()
        }
        ViewMode::Note => blocks::view_blocks(
            note_look(app, p),
            view_inline_properties(app, p, app.editor.as_str()),
            app.extra.cover.picture().map(picture::banner),
        ),
        ViewMode::Kanban => view_kanban_board(app),
        ViewMode::File => viewer::view(app, p),
        ViewMode::Home => home::view(app, p),
        ViewMode::Skills => skills_hub::view(app, p),
    };

    let has_menu_overlay =
        app.menu_open || app.rename_active || app.moving_note || app.confirm_delete;

    // Always a stack, so that the note keeps its place when something opens above it.
    let content_area: Element<'_, Message> = {
        let mut layers = stack![body];

        if has_menu_overlay {
            let dismiss_layer = mouse_area(
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::DismissTransient);

            let popover_body: Element<'_, Message> = if app.rename_active {
                column![
                    text_input("New note name...", &app.rename_input)
                        .on_input(Message::RenameInputChanged)
                        .on_submit(Message::ConfirmRename)
                        .padding([5, 8])
                        .size(12)
                        .width(Length::Fill)
                        .style(theme::borderless_input),
                    row![
                        button(text("Apply").size(12))
                            .on_press(Message::ConfirmRename)
                            .padding([4, 10])
                            .style(theme::ghost_button_active),
                        button(text("Cancel").size(12))
                            .on_press(Message::CancelRename)
                            .padding([4, 10])
                            .style(theme::ghost_button),
                    ]
                    .spacing(6),
                ]
                .spacing(8)
                .into()
            } else if app.moving_note {
                column![
                    text("Move to folder").size(11).color(p.text_quiet),
                    text_input("folder/sub (empty = root)", &app.move_target_input)
                        .id(move_target_input_id())
                        .on_input(Message::MoveTargetInputChanged)
                        .on_submit(Message::ConfirmMoveNote)
                        .padding([5, 8])
                        .size(12)
                        .width(Length::Fill)
                        .style(theme::borderless_input),
                    row![
                        button(text("Move").size(12))
                            .on_press(Message::ConfirmMoveNote)
                            .padding([4, 10])
                            .style(theme::ghost_button_active),
                        button(text("Cancel").size(12))
                            .on_press(Message::CancelMoveNote)
                            .padding([4, 10])
                            .style(theme::ghost_button),
                    ]
                    .spacing(6),
                ]
                .spacing(8)
                .into()
            } else if app.confirm_delete {
                column![
                    text("Delete file?").size(12).color(p.text_muted),
                    row![
                        button(text("Confirm").size(12))
                            .on_press(Message::ConfirmDelete)
                            .padding([4, 10])
                            .style(theme::destructive_confirm_button),
                        button(text("Cancel").size(12))
                            .on_press(Message::CancelDelete)
                            .padding([4, 10])
                            .style(theme::ghost_button),
                    ]
                    .spacing(6),
                ]
                .spacing(8)
                .into()
            } else {
                let mode_label = if app.raw_mode {
                    "Live Preview"
                } else {
                    "Source mode"
                };
                let is_bookmarked = app.selected_note.as_ref().is_some_and(|sel| {
                    let key = normalized_search_key(&app.vault_root, sel);
                    app.bookmarks.iter().any(|b| b == &key)
                });
                let bookmark_label = if is_bookmarked {
                    "Remove bookmark"
                } else {
                    "Bookmark"
                };
                let menu_item = |label: &'static str, msg: Message| {
                    button(text(label).size(12))
                        .on_press(msg)
                        .width(Length::Fill)
                        .padding([5, 8])
                        .style(theme::ghost_button)
                };
                column![
                    menu_item(mode_label, Message::ToggleRawMode),
                    menu_divider(),
                    menu_item(
                        if app.extra.split.is_some() { "Close split view" } else { "Split view" },
                        Message::ToggleSplit,
                    ),
                    menu_item("Open in new window", new_window(app)),
                    menu_item("Show as slides", Message::Slides(slides::Event::Start)),
                    menu_item(if recorder::is_on(app) { "Stop recording" } else { "Record a voice note" }, Message::Recorder(recorder::Event::Toggle)),
                    menu_divider(),
                    menu_item("Rename", Message::StartRename),
                    menu_item("Move file", Message::StartMoveNote),
                    menu_item("Merge into…", Message::Composer(composer::Event::AskMerge)),
                    menu_item(bookmark_label, Message::ToggleBookmark),
                    menu_item("Add file property", Message::StartAddPropertyInline),
                    menu_item(
                        "Choose cover picture",
                        Message::Extra(Change::PickPicture(extras::PictureUse::Cover)),
                    ),
                    menu_divider(),
                    menu_item("Find / Replace", Message::OpenFindReplace),
                    menu_divider(),
                ]
                .push(compact::menu(app))
                .push(menu_item("Copy path", Message::CopyNotePath))
                .extend([
                    menu_item("Version history", Message::OpenVersionHistory).into(),
                    menu_item("Show in Explorer", Message::ShowInExplorer).into(),
                    menu_item("Reveal in navigation", Message::RevealInNavigation).into(),
                    menu_divider(),
                    button(text("Delete file").size(12))
                        .on_press(Message::RequestDelete)
                        .width(Length::Fill)
                        .padding([5, 8])
                        .style(danger_menu_button)
                        .into(),
                ])
                .push(
                    extras::cover_value(app)
                        .map(|_| menu_item("Remove cover", Message::Extra(Change::ClearCover))),
                )
                .spacing(2)
                .into()
            };

            let popover = container(popover_body)
                .width(Length::Fixed(232.0))
                .padding(6)
                .style(theme::floating_popover_container);

            let overlay = container(popover)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::End)
                .align_y(Alignment::Start)
                .padding(Padding {
                    top: 6.0,
                    right: 12.0,
                    bottom: 0.0,
                    left: 0.0,
                });

            layers = layers.push(iced::widget::opaque(dismiss_layer)).push(overlay);
        }

        if app.snapshots_open {
            let dismiss_layer = mouse_area(
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::CloseVersionHistory);

            layers = layers
                .push(iced::widget::opaque(dismiss_layer))
                .push(view_snapshots_overlay(app, p));
        }

        if app.find_open {
            layers = layers.push(view_find_replace_overlay(app, p));
        }

        layers
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };

    shell
        .push(motion::covered(content_area, app.settings_open))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn menu_divider<'a>() -> Element<'a, Message> {
    container(
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(theme::pane_edge_container),
    )
    .padding([4, 2])
    .into()
}

fn danger_menu_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme::from_theme(theme);
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => {
            Some(Background::Color(p.danger_hover_bg))
        }
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background,
        text_color: p.danger,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: iced::border::Radius::from(theme::RADIUS_SM),
        },
        ..button::Style::default()
    }
}

fn pill_button_style(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme::from_theme(theme);
    let (bg, fg) = match status {
        button::Status::Hovered | button::Status::Pressed => (p.hover, p.text_primary),
        button::Status::Active | button::Status::Disabled => (p.tag_pill_bg, p.tag_pill_text),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: iced::border::Radius::from(theme::RADIUS_SM),
        },
        ..button::Style::default()
    }
}

fn prop_value_input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = theme::from_theme(theme);
    let bg = match status {
        text_input::Status::Hovered | text_input::Status::Focused { .. } => {
            Background::Color(p.hover)
        }
        text_input::Status::Active | text_input::Status::Disabled => {
            Background::Color(Color::TRANSPARENT)
        }
    };
    text_input::Style {
        background: bg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: iced::border::Radius::from(theme::RADIUS_SM),
        },
        icon: p.text_quiet,
        placeholder: p.text_quiet,
        value: p.text_primary,
        selection: p.selection_bg,
    }
}

fn view_inline_properties<'a>(
    app: &'a App,
    p: theme::PaletteTokens,
    content: &str,
) -> Option<Element<'a, Message>> {
    if app.selected_note.is_none() {
        return None;
    }
    let (fm_opt, _) = frontmatter::parse_frontmatter(content);

    let type_val = fm_opt
        .as_ref()
        .and_then(|fm| fm.get_property("type"))
        .unwrap_or_default();
    let status_val = fm_opt
        .as_ref()
        .and_then(|fm| fm.get_property("status"))
        .unwrap_or_default();
    let date_val = fm_opt
        .as_ref()
        .and_then(|fm| fm.get_property("date").or_else(|| fm.get_property("updated")))
        .unwrap_or_else(|| app.note_date_fallback.clone());
    let tags = fm_opt
        .as_ref()
        .map(frontmatter::Frontmatter::tags)
        .unwrap_or_default();
    let custom_props: Vec<(String, String)> = fm_opt
        .as_ref()
        .map(frontmatter::Frontmatter::properties)
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, _)| !is_standard_property_key(k))
        .collect();

    let chevron = if app.props_collapsed {
        IconKind::ChevronRight
    } else {
        IconKind::ChevronDown
    };
    let header_btn = button(
        row![
            icons::icon(chevron, 12.0, p.text_quiet),
            text("Properties").size(12).color(p.text_muted),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .on_press(Message::TogglePropsCollapsed)
    .padding([2, 2])
    .style(theme::ghost_button);

    let mut col = column![header_btn].spacing(4).width(Length::Fill);

    if !app.props_collapsed {
        let make_key_cell = |kind: IconKind, label: String| {
            row![
                icons::icon(kind, 12.0, p.text_quiet),
                text(label)
                    .size(12)
                    .color(p.text_muted)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(7)
            .width(Length::Fixed(120.0))
            .align_y(Alignment::Center)
        };

        let make_text_row = |kind: IconKind,
                             key: &str,
                             placeholder: &'a str,
                             value: &str,
                             removable: bool|
         -> Element<'a, Message> {
            let key_for_input = key.to_string();
            let is_editable = fm_opt.as_ref().is_none_or(|fm| fm.is_one_line(key));
            // What was typed, with spaces at the end that are not saved yet.
            let (draft_key, draft) = &app.extra.property_draft;
            let shown = if draft_key == key && draft.trim() == value { draft } else { value };
            let input = text_input(placeholder, shown)
                .on_input_maybe(is_editable.then_some(move |v| {
                    Message::SetPropertyValue(key_for_input.clone(), v)
                }))
                .padding([3, 6])
                .size(12)
                .width(Length::Fill)
                .style(prop_value_input_style);
            let mut r = row![make_key_cell(kind, key.to_string()), input]
                .spacing(8)
                .width(Length::Fill)
                .align_y(Alignment::Center);
            if removable {
                let key_for_remove = key.to_string();
                r = r.push(
                    hint(button(icons::icon(IconKind::Close, 11.0, p.text_quiet))
                        .on_press(Message::RemoveProperty(key_for_remove))
                        .padding([3, 4])
                        .style(theme::ghost_button), "Remove property", Position::Top),
                );
            }
            r.into()
        };

        col = col.push(make_text_row(
            IconKind::AlignLeft,
            "type",
            "Empty",
            &type_val,
            false,
        ));
        col = col.push(make_text_row(
            IconKind::AlignLeft,
            "status",
            "Empty",
            &status_val,
            false,
        ));
        col = col.push(make_text_row(
            IconKind::Calendar,
            "date",
            "YYYY-MM-DD",
            &date_val,
            false,
        ));

        let mut tag_items: Vec<Element<'a, Message>> = tags
            .iter()
            .map(|tag| {
                let tag_label = format!("{tag} ×");
                let tag_owned = tag.clone();
                button(text(tag_label).size(11))
                    .on_press(Message::RemoveTagPill(tag_owned))
                    .padding([2, 7])
                    .style(pill_button_style)
                    .into()
            })
            .collect();
        tag_items.push(
            text_input("+ tag", &app.inline_tag_input)
                .on_input(Message::InlineTagInputChanged)
                .on_submit(Message::AddInlineTag)
                .padding([2, 6])
                .size(11)
                .width(Length::Fixed(72.0))
                .style(prop_value_input_style)
                .into(),
        );
        let tag_row_vals = iced::widget::Row::with_children(tag_items)
            .spacing(6)
            .wrap();
        col = col.push(
            row![make_key_cell(IconKind::Tag, "tags".to_string()), tag_row_vals]
                .spacing(8)
                .width(Length::Fill)
                .align_y(Alignment::Center),
        );

        for (key, value) in custom_props {
            col = col.push(make_text_row(
                IconKind::AlignLeft,
                &key,
                "Empty",
                &value,
                true,
            ));
        }

        if app.adding_property_inline {
            col = col.push(
                row![
                    text_input("key", &app.inline_prop_key)
                        .id(inline_prop_key_id())
                        .on_input(Message::InlinePropKeyChanged)
                        .on_submit(Message::AddInlineProperty)
                        .padding([3, 6])
                        .size(12)
                        .width(Length::Fixed(120.0))
                        .style(prop_value_input_style),
                    text_input("value", &app.inline_prop_val)
                        .on_input(Message::InlinePropValChanged)
                        .on_submit(Message::AddInlineProperty)
                        .padding([3, 6])
                        .size(12)
                        .width(Length::Fill)
                        .style(prop_value_input_style),
                    button(text("Add").size(11))
                        .on_press(Message::AddInlineProperty)
                        .padding([2, 8])
                        .style(theme::ghost_button_active),
                    button(icons::icon(IconKind::Close, 11.0, p.text_quiet))
                        .on_press(Message::CancelAddPropertyInline)
                        .padding([3, 4])
                        .style(theme::ghost_button),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        } else {
            col = col.push(
                button(
                    row![
                        icons::icon(IconKind::Plus, 12.0, p.text_quiet),
                        text("Add property").size(12).color(p.text_quiet),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .on_press(Message::StartAddPropertyInline)
                .padding([3, 2])
                .style(theme::ghost_button),
            );
        }
    }

    col = col.push(
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(theme::pane_edge_container),
    );

    Some(
        container(col)
            .width(Length::Fill)
            .padding(Padding {
                top: 4.0,
                right: 0.0,
                bottom: 8.0,
                left: 0.0,
            })
            .into(),
    )
}

fn view_snapshots_overlay<'a>(app: &'a App, p: theme::PaletteTokens) -> Element<'a, Message> {
    let mut col = column![
        row![
            text("Version history").size(12).color(p.text_primary),
            Space::new().width(Length::Fill),
            button(text("×").size(12))
                .on_press(Message::CloseVersionHistory)
                .padding([1, 5])
                .style(theme::ghost_button),
        ]
        .align_y(Alignment::Center),
        menu_divider(),
    ]
    .spacing(4);

    if app.palette_snapshots.is_empty() {
        col = col.push(text("No older versions yet").size(11).color(p.text_quiet));
    } else {
        let mut list = column![].spacing(2);
        for snap in &app.palette_snapshots {
            list = list.push(
                row![
                    text(version_time(snap))
                        .size(11)
                        .color(p.text_muted)
                        .width(Length::Fill),
                    button(text("Restore").size(11))
                        .on_press(Message::RestoreSnapshot(snap.id.clone()))
                        .padding([2, 7])
                        .style(theme::ghost_button_active),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        col = col.push(scrollable(list).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(Length::Fixed(200.0)));
    }
    col = col.push(cloud::view_versions(app, p));

    let popover = container(col)
        .width(Length::Fixed(280.0))
        .padding(10)
        .style(theme::floating_popover_container);

    container(popover)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: 6.0,
            right: 12.0,
            bottom: 0.0,
            left: 0.0,
        })
        .into()
}

fn view_find_replace_overlay<'a>(app: &'a App, p: theme::PaletteTokens) -> Element<'a, Message> {
    let match_count = if app.find_query.is_empty() {
        String::new()
    } else {
        format_match_count(count_find_matches(app.editor.as_str(), &app.find_query))
    };

    let mut find_row = row![
        text_input("Find...", &app.find_query)
            .id(find_input_id())
            .on_input(Message::FindQueryChanged)
            .on_submit(Message::FindReplaceNext)
            .padding([4, 7])
            .size(12)
            .width(Length::Fill)
            .style(theme::borderless_input),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if !match_count.is_empty() {
        find_row = find_row.push(
            text(match_count)
                .size(10)
                .color(p.text_quiet)
                .wrapping(text::Wrapping::None),
        );
    }

    find_row = find_row.push(
        button(text("×").size(12))
            .on_press(Message::CloseFindReplace)
            .padding([2, 6])
            .style(theme::ghost_button),
    );

    let replace_row = row![
        text_input("Replace...", &app.replace_query)
            .on_input(Message::ReplaceQueryChanged)
            .on_submit(Message::FindReplaceNext)
            .padding([4, 7])
            .size(12)
            .width(Length::Fill)
            .style(theme::borderless_input),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let actions_row = row![
        button(text("Replace").size(11))
            .on_press(Message::FindReplaceNext)
            .padding([3, 9])
            .style(theme::ghost_button_active),
        button(text("Replace All").size(11))
            .on_press(Message::FindReplaceAll)
            .padding([3, 9])
            .style(theme::ghost_button),
    ]
    .spacing(6);

    let popover = container(column![find_row, replace_row, actions_row].spacing(6))
        .width(Length::Fixed(310.0))
        .padding(10)
        .style(theme::floating_popover_container);

    container(popover)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: 6.0,
            right: 12.0,
            bottom: 0.0,
            left: 0.0,
        })
        .into()
}

fn board_status_dot_style(title: &str) -> impl Fn(&Theme) -> container::Style {
    let lower = title.trim().to_ascii_lowercase();
    move |theme: &Theme| {
        let p = theme::from_theme(theme);
        let radius = iced::border::Radius::from(5.0);
        match lower.as_str() {
            "backlog" | "todo" => container::Style {
                background: None,
                border: Border {
                    color: p.text_quiet,
                    width: 1.5,
                    radius,
                },
                ..container::Style::default()
            },
            "doing" | "in progress" => container::Style {
                background: Some(Background::Color(p.accent)),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius,
                },
                ..container::Style::default()
            },
            "done" => container::Style {
                background: Some(Background::Color(p.success)),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius,
                },
                ..container::Style::default()
            },
            _ => container::Style {
                background: Some(Background::Color(p.text_quiet)),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius,
                },
                ..container::Style::default()
            },
        }
    }
}

fn priority_color(priority: kanban::Priority, p: theme::PaletteTokens) -> Color {
    match priority {
        kanban::Priority::Urgent => p.danger,
        kanban::Priority::High => p.warning,
        kanban::Priority::Med => p.accent,
        kanban::Priority::Low => p.text_muted,
        kanban::Priority::None => p.text_quiet,
    }
}

fn collect_board_tags(board: &Board) -> Vec<String> {
    let mut tags = Vec::new();
    for col in &board.columns {
        for card in &col.cards {
            tags.extend(kanban::extract_card_tags(&card.text));
        }
    }
    tags.sort();
    tags.dedup();
    tags
}

fn card_matches_filters(
    card: &kanban::Card,
    filter_lower: &str,
    priority_filter: Option<kanban::Priority>,
    tag_filter: Option<&str>,
    hide_done: bool,
) -> bool {
    if hide_done && card.done {
        return false;
    }
    if let Some(p) = priority_filter {
        if kanban::parse_card_priority(&card.text) != p {
            return false;
        }
    }
    if let Some(tag) = tag_filter {
        if !kanban::extract_card_tags(&card.text)
            .iter()
            .any(|t| t == tag)
        {
            return false;
        }
    }
    if !filter_lower.is_empty() && !card.text.to_lowercase().contains(filter_lower) {
        return false;
    }
    true
}

fn view_kanban_toolbar(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let filter_box = container(
        row![
            icons::icon(IconKind::Search, 13.0, p.text_quiet),
            text_input("Filter cards...", &app.board_filter)
                .on_input(Message::BoardFilterChanged)
                .padding([4, 4])
                .size(12)
                .style(theme::borderless_input)
                .width(Length::Fill),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .padding([0, 8]),
    )
    .width(Length::Fixed(200.0))
    .style(theme::search_box_container);

    let prio_btn = |label: &'static str, target: Option<kanban::Priority>| {
        let active = app.board_priority_filter == target;
        let label_color = if active {
            target.map(|pr| priority_color(pr, p)).unwrap_or(p.text_primary)
        } else {
            p.text_muted
        };
        button(text(label).size(11).color(label_color))
            .on_press(Message::SetBoardPriorityFilter(target))
            .padding([4, 8])
            .style(if active {
                theme::ghost_button_active
            } else {
                theme::ghost_button
            })
    };

    let prio_row = row![
        prio_btn("All", None),
        prio_btn("Urgent", Some(kanban::Priority::Urgent)),
        prio_btn("High", Some(kanban::Priority::High)),
        prio_btn("Med", Some(kanban::Priority::Med)),
        prio_btn("Low", Some(kanban::Priority::Low)),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let hide_done_btn = button(
        row![
            icons::icon(
                IconKind::Check,
                12.0,
                if app.board_hide_done {
                    p.accent
                } else {
                    p.text_muted
                },
            ),
            text("Hide Done").size(11),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .on_press(Message::ToggleBoardHideDone)
    .padding([4, 8])
    .style(if app.board_hide_done {
        theme::ghost_button_active
    } else {
        theme::ghost_button
    });

    let col_creator: Element<'_, Message> = if app.adding_column {
        row![
            text_input("Column title...", &app.new_column_title)
                .id(Id::new("bedrock_new_column"))
                .on_input(Message::NewColumnTitleChanged)
                .on_submit(Message::ConfirmAddColumn)
                .padding([4, 8])
                .size(12)
                .style(theme::borderless_input)
                .width(Length::Fixed(140.0)),
            button(text("Add").size(11))
                .on_press(Message::ConfirmAddColumn)
                .padding([4, 8])
                .style(theme::ghost_button_active),
            button(text("Cancel").size(11))
                .on_press(Message::CancelAddColumn)
                .padding([4, 8])
                .style(theme::ghost_button),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    } else {
        button(
            row![
                icons::icon(IconKind::Plus, 12.0, p.text_muted),
                text("Column").size(11),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .on_press(Message::StartAddColumn)
        .padding([4, 8])
        .style(theme::ghost_button)
        .into()
    };

    // A narrow window needs a second row.
    let top_row = row![filter_box, prio_row, hide_done_btn, col_creator].spacing(12).align_y(Alignment::Center).wrap().vertical_spacing(8);

    let mut toolbar_col = column![top_row].spacing(8);

    let all_tags = collect_board_tags(&app.board);
    if !all_tags.is_empty() {
        let mut tags_row = row![].spacing(4).align_y(Alignment::Center);
        for tag in all_tags {
            let active = app.board_tag_filter.as_deref() == Some(tag.as_str());
            tags_row = tags_row.push(
                button(
                    text(format!("#{tag}"))
                        .size(11)
                        .color(if active {
                            p.accent
                        } else {
                            p.text_muted
                        }),
                )
                .on_press(Message::ToggleBoardTagFilter(tag))
                .padding([2, 8])
                .style(if active {
                    theme::ghost_button_active
                } else {
                    theme::ghost_button
                }),
            );
        }
        toolbar_col = toolbar_col.push(
            scrollable(tags_row)
                .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::hidden())),
        );
    }

    container(toolbar_col)
        .width(Length::Fill)
        .padding([16, 24])
        .style(theme::header_canvas_container)
        .into()
}

fn view_kanban_board(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let toolbar = view_kanban_toolbar(app);

    if app.board.columns.is_empty() {
        let empty = container(
            column![
                text("No tasks in this note yet")
                    .size(14)
                    .color(p.text_primary),
                text("Press Column above and call it To do. Then add your tasks with its plus.")
                    .size(12)
                    .color(p.text_muted),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .style(theme::canvas_container);

        return column![
            toolbar,
            container(Space::new())
                .width(Length::Fill)
                .height(1)
                .style(theme::pane_edge_container),
            empty,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    let filter_lower = app.board_filter.trim().to_lowercase();
    let has_filter = !filter_lower.is_empty()
        || app.board_priority_filter.is_some()
        || app.board_tag_filter.is_some()
        || app.board_hide_done;
    let col_count = app.board.columns.len();
    let mut board_row = row![].spacing(16).padding(24).align_y(Alignment::Start);

    for (col_idx, col) in app.board.columns.iter().enumerate() {
        let total_cards = col.cards.len();
        let visible_cards: Vec<(usize, &kanban::Card)> = col
            .cards
            .iter()
            .enumerate()
            .filter(|(_, card)| {
                card_matches_filters(
                    card,
                    &filter_lower,
                    app.board_priority_filter,
                    app.board_tag_filter.as_deref(),
                    app.board_hide_done,
                )
            })
            .collect();

        let visible_count = visible_cards.len();
        let mut cards_col = column![].spacing(8);
        if visible_cards.is_empty() {
            cards_col = cards_col.push(
                text("No cards")
                    .size(12)
                    .color(p.text_quiet),
            );
        }
        for (card_idx, card) in visible_cards {
            let check = if card.done { "●" } else { "○" };
            let check_color = if card.done {
                p.success
            } else {
                p.text_quiet
            };

            let is_editing = app.editing_card == Some((col_idx, card_idx));
            let card_body: Element<'_, Message> = if is_editing {
                row![
                    text_input("Card text...", &app.edit_card_input)
                        .id(Id::new("bedrock_edit_card"))
                        .on_input(Message::EditCardInputChanged)
                        .on_submit(Message::ConfirmEditCard)
                        .padding([4, 6])
                        .size(12)
                        .style(theme::borderless_input)
                        .width(Length::Fill),
                    button(text("×").size(11))
                        .on_press(Message::CancelEditCard)
                        .padding([2, 5])
                        .style(theme::ghost_button),
                ]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
            } else {
                let display_raw = kanban::card_display_text(&card.text);
                let display_text = if display_raw.is_empty() {
                    card.text.clone()
                } else {
                    display_raw
                };
                button(
                    text(display_text)
                        .size(13)
                        .color(if card.done {
                            p.text_quiet
                        } else {
                            p.text_primary
                        }),
                )
                .on_press(Message::StartEditCard(col_idx, card_idx))
                .padding([2, 2])
                .width(Length::Fill)
                .style(theme::ghost_button)
                .into()
            };

            let top_row = row![
                button(text(check).size(12).color(check_color))
                    .on_press(Message::ToggleCard(col_idx, card_idx))
                    .padding([1, 4])
                    .style(theme::ghost_button),
                card_body,
            ]
            .spacing(6)
            .align_y(Alignment::Start);

            let priority = kanban::parse_card_priority(&card.text);
            let prio_label = if priority == kanban::Priority::None {
                "Priority"
            } else {
                priority.label()
            };
            let mut meta_row = row![
                button(text(prio_label).size(10).color(priority_color(priority, p)))
                    .on_press(Message::CycleCardPriority(col_idx, card_idx))
                    .padding([2, 6])
                    .style(theme::ghost_button),
            ]
            .spacing(4)
            .align_y(Alignment::Center);

            for tag in kanban::extract_card_tags(&card.text) {
                meta_row = meta_row.push(
                    container(text(format!("#{tag}")).size(10).color(p.tag_pill_text))
                        .padding(Padding::from([2, 6]))
                        .style(theme::tag_pill_quiet),
                );
            }

            let mut actions = row![Space::new().width(Length::Fill)]
                .spacing(2)
                .align_y(Alignment::Center);

            if card_idx > 0 {
                actions = actions.push(
                    button(text("↑").size(10))
                        .on_press(Message::ReorderCard(col_idx, card_idx, -1))
                        .padding([1, 4])
                        .style(theme::ghost_button),
                );
            }
            if card_idx + 1 < total_cards {
                actions = actions.push(
                    button(text("↓").size(10))
                        .on_press(Message::ReorderCard(col_idx, card_idx, 1))
                        .padding([1, 4])
                        .style(theme::ghost_button),
                );
            }
            if col_idx > 0 {
                actions = actions.push(
                    button(text("←").size(10))
                        .on_press(Message::MoveCard(col_idx, card_idx, col_idx - 1))
                        .padding([1, 4])
                        .style(theme::ghost_button),
                );
            }
            if col_idx + 1 < col_count {
                actions = actions.push(
                    button(text("→").size(10))
                        .on_press(Message::MoveCard(col_idx, card_idx, col_idx + 1))
                        .padding([1, 4])
                        .style(theme::ghost_button),
                );
            }
            actions = actions.push(
                button(text("×").size(11))
                    .on_press(Message::RemoveCard(col_idx, card_idx))
                    .padding([1, 4])
                    .style(theme::ghost_destructive_button),
            );

            let bottom_row = row![meta_row, actions]
                .spacing(4)
                .align_y(Alignment::Center);

            let card_box = container(column![top_row, bottom_row].spacing(8))
                .width(Length::Fill)
                .padding(12)
                .style(theme::kanban_card_quiet);

            cards_col = cards_col.push(card_box);
        }

        let status_dot = container(Space::new())
            .width(10)
            .height(10)
            .style(board_status_dot_style(&col.title));

        let title_el: Element<'_, Message> = if app.renaming_column == Some(col_idx) {
            row![
                text_input("Column title...", &app.rename_column_input)
                    .id(Id::new("bedrock_rename_column"))
                    .on_input(Message::RenameColumnInputChanged)
                    .on_submit(Message::ConfirmRenameColumn)
                    .padding([3, 6])
                    .size(12)
                    .style(theme::borderless_input)
                    .width(Length::Fill),
                button(text("×").size(11))
                    .on_press(Message::CancelRenameColumn)
                    .padding([1, 4])
                    .style(theme::ghost_button),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        } else {
            button(
                text(col.title.clone())
                    .size(13)
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None),
            )
            .on_press(Message::StartRenameColumn(col_idx))
            .padding([1, 4])
            .style(theme::ghost_button)
            .into()
        };

        let count_label = if has_filter {
            format!("{visible_count}/{total_cards}")
        } else {
            total_cards.to_string()
        };

        let col_header = row![
            status_dot,
            title_el,
            Space::new().width(Length::Fill),
            text(count_label)
                .size(11)
                .color(p.text_quiet),
            hint(button(icons::icon(IconKind::Plus, 12.0, p.text_muted))
                .on_press(Message::ToggleAddCardCol(col_idx))
                .padding([3, 5])
                .style(if app.adding_card_col == Some(col_idx) {
                    theme::ghost_button_active
                } else {
                    theme::ghost_button
                }), "Add a card", Position::Top),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let mut col_inner = column![col_header, cards_col].spacing(10);

        if app.adding_card_col == Some(col_idx) {
            let input_value = app
                .new_card_inputs
                .get(col_idx)
                .map(String::as_str)
                .unwrap_or("");
            let add_row = row![
                text_input("Add card...", input_value)
                    .on_input(move |val| Message::NewCardInputChanged(col_idx, val))
                    .on_submit(Message::AddCard(col_idx))
                    .padding([5, 8])
                    .size(12)
                    .style(theme::borderless_input)
                    .width(Length::Fill),
                button(icons::icon(IconKind::Plus, 12.0, p.text_muted))
                    .on_press(Message::AddCard(col_idx))
                    .padding([5, 7])
                    .style(theme::ghost_button),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            col_inner = col_inner.push(add_row);
        }

        let col_container = container(col_inner)
            .width(KANBAN_COL_WIDTH)
            .padding(12)
            .style(theme::kanban_column_quiet);

        board_row = board_row.push(col_container);
    }

    let horizontal = scrollable(board_row).direction(scrollable::Direction::Both {
        vertical: theme::page_scrollbar(),
        horizontal: theme::page_scrollbar(),
    }).style(theme::subtle_scrollable);

    column![
        toolbar,
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(theme::pane_edge_container),
        container(horizontal)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::canvas_container),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_inspector(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let filter_lower = app.inspector_filter.trim().to_lowercase();

    let sub_btn = |name: &str, kind: IconKind, active: bool, msg: Message| {
        hint(button(icons::icon(
            kind,
            14.0,
            if active { p.accent } else { p.text_muted },
        ))
        .padding([4, 6])
        .style(theme::inspector_tab_button(active))
        .on_press(msg), name, Position::Bottom)
    };

    let sub_toolbar = container(
        row![
            sub_btn(
                "Show the text around links",
                IconKind::ShowContext,
                app.inspector_show_context,
                Message::ToggleInspectorShowContext,
            ),
            sub_btn(
                "Open or close all groups",
                IconKind::ExpandCollapse,
                !app.inspector_expand_all,
                Message::ToggleInspectorExpandAll,
            ),
            sub_btn(
                "Sort the other way",
                IconKind::SortLines,
                app.inspector_sort_desc,
                Message::ToggleInspectorSortDesc,
            ),
            sub_btn(
                "Filter",
                IconKind::Search,
                app.inspector_filter_open,
                Message::ToggleInspectorFilter,
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(32.0))
    .center_x(Length::Fill)
    .align_y(Alignment::Center);

    let mut body = column![].spacing(4).padding(Padding {
        top: 6.0,
        right: 12.0,
        bottom: 12.0,
        left: 12.0,
    });

    match app.inspector_tab {
        InspectorTab::Backlinks => {
            let mut linked_items: Vec<(&PathBuf, Option<&str>)> = app
                .selected_note
                .as_ref()
                .map(|sel| app.graph.backlinks_for(sel))
                .unwrap_or(&[])
                .iter()
                .map(|lp| {
                    let snip = app
                        .linked_snippets
                        .iter()
                        .find(|(p_item, _)| same_note(&app.vault_root, p_item, lp))
                        .map(|(_, s)| s.as_str());
                    (lp, snip)
                })
                .filter(|(lp, snip)| {
                    if filter_lower.is_empty() {
                        return true;
                    }
                    let title = note_title(lp).to_lowercase();
                    let sub = parent_folder_subtitle(&app.vault_root, lp).to_lowercase();
                    title.contains(&filter_lower)
                        || sub.contains(&filter_lower)
                        || snip.is_some_and(|s| s.to_lowercase().contains(&filter_lower))
                })
                .collect();

            linked_items.sort_by(|(a, _), (b, _)| {
                let ord = note_title(a)
                    .to_lowercase()
                    .cmp(&note_title(b).to_lowercase());
                if app.inspector_sort_desc {
                    ord.reverse()
                } else {
                    ord
                }
            });

            let linked_header = button(
                row![
                    text("Linked mentions")
                        .size(12)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::None),
                    Space::new().width(Length::Fill),
                    text(linked_items.len().to_string())
                        .size(11)
                        .color(p.text_quiet),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([3, 2])
            .style(theme::ghost_button)
            .on_press(Message::ToggleLinkedSection);

            body = body.push(linked_header);

            if app.linked_expanded {
                if linked_items.is_empty() {
                    body = body.push(
                        container(
                            text("No backlinks found.")
                                .size(12)
                                .color(p.text_quiet),
                        )
                        .padding(Padding {
                            top: 4.0,
                            right: 2.0,
                            bottom: 2.0,
                            left: 2.0,
                        }),
                    );
                } else {
                    for (link_path, snip) in linked_items {
                        let title = truncate_label(&note_title(link_path), 28);
                        let subtitle = parent_folder_subtitle(&app.vault_root, link_path);
                        let mut lines = column![
                            text(title)
                                .size(12)
                                .color(p.text_primary)
                                .wrapping(text::Wrapping::None),
                        ]
                        .spacing(1);
                        if !subtitle.is_empty() {
                            lines = lines.push(
                                text(truncate_label(&subtitle, 34))
                                    .size(10)
                                    .color(p.text_quiet)
                                    .wrapping(text::Wrapping::None),
                            );
                        }
                        if app.inspector_show_context {
                            if let Some(s) = snip {
                                lines = lines.push(
                                    text(truncate_label(s, 72))
                                        .size(11)
                                        .color(p.text_muted),
                                );
                            }
                        }
                        body = body.push(
                            button(lines)
                                .padding([5, 6])
                                .width(Length::Fill)
                                .style(theme::ghost_button)
                                .on_press(Message::SelectNote(link_path.clone())),
                        );
                    }
                }
            }

            body = body.push(Space::new().height(22));

            let mut unlinked_items: Vec<&(PathBuf, String)> = app
                .unlinked_mentions
                .iter()
                .filter(|(up, snip)| {
                    if filter_lower.is_empty() {
                        return true;
                    }
                    let title = note_title(up).to_lowercase();
                    let sub = parent_folder_subtitle(&app.vault_root, up).to_lowercase();
                    title.contains(&filter_lower)
                        || sub.contains(&filter_lower)
                        || snip.to_lowercase().contains(&filter_lower)
                })
                .collect();

            unlinked_items.sort_by(|(a, _), (b, _)| {
                let ord = note_title(a)
                    .to_lowercase()
                    .cmp(&note_title(b).to_lowercase());
                if app.inspector_sort_desc {
                    ord.reverse()
                } else {
                    ord
                }
            });

            let unlinked_header = button(
                row![
                    text("Unlinked mentions")
                        .size(12)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::None),
                    Space::new().width(Length::Fill),
                    text(unlinked_items.len().to_string())
                        .size(11)
                        .color(p.text_quiet),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([3, 2])
            .style(theme::ghost_button)
            .on_press(Message::ToggleUnlinkedSection);

            body = body.push(unlinked_header);

            if app.unlinked_expanded {
                if unlinked_items.is_empty() {
                    body = body.push(
                        container(
                            text("No unlinked mentions found.")
                                .size(12)
                                .color(p.text_quiet),
                        )
                        .padding(Padding {
                            top: 4.0,
                            right: 2.0,
                            bottom: 2.0,
                            left: 2.0,
                        }),
                    );
                } else {
                    for (mention_path, snip) in unlinked_items {
                        let title = truncate_label(&note_title(mention_path), 28);
                        let subtitle = parent_folder_subtitle(&app.vault_root, mention_path);
                        let mut lines = column![
                            text(title)
                                .size(12)
                                .color(p.text_primary)
                                .wrapping(text::Wrapping::None),
                        ]
                        .spacing(1);
                        if !subtitle.is_empty() {
                            lines = lines.push(
                                text(truncate_label(&subtitle, 34))
                                    .size(10)
                                    .color(p.text_quiet)
                                    .wrapping(text::Wrapping::None),
                            );
                        }
                        if app.inspector_show_context {
                            lines = lines.push(
                                text(truncate_label(snip, 72))
                                    .size(11)
                                    .color(p.text_muted),
                            );
                        }
                        body = body.push(
                            button(lines)
                                .padding([5, 6])
                                .width(Length::Fill)
                                .style(theme::ghost_button)
                                .on_press(Message::SelectNote(mention_path.clone())),
                        );
                    }
                }
            }
        }
        InspectorTab::Links => {
            let mut outgoing: Vec<&(String, String)> = app
                .selected_note
                .as_ref()
                .map(|sel| app.graph.outgoing_links_display(sel))
                .unwrap_or(&[])
                .iter()
                .filter(|(k, d)| {
                    filter_lower.is_empty()
                        || k.to_lowercase().contains(&filter_lower)
                        || d.to_lowercase().contains(&filter_lower)
                })
                .collect();
            outgoing.sort_by(|a, b| {
                let ord = a.1.to_lowercase().cmp(&b.1.to_lowercase());
                if app.inspector_sort_desc {
                    ord.reverse()
                } else {
                    ord
                }
            });
            body = body.push(
                row![
                    text("Outgoing links")
                        .size(12)
                        .color(p.text_primary),
                    Space::new().width(Length::Fill),
                    text(outgoing.len().to_string())
                        .size(11)
                        .color(p.text_quiet),
                ]
                .align_y(Alignment::Center),
            );
            if outgoing.is_empty() {
                body = body.push(
                    text("No outgoing links found.")
                        .size(12)
                        .color(p.text_quiet),
                );
            } else {
                for (target_key, raw_display) in outgoing {
                    let item: Element<'_, Message> =
                        if let Some(path) = resolve_wikilink_path(&app.notes, target_key) {
                            let title = truncate_label(&note_title(&path), 28);
                            let subtitle = parent_folder_subtitle(&app.vault_root, &path);
                            let mut lines = column![
                                text(title)
                                    .size(12)
                                    .color(p.text_primary)
                                    .wrapping(text::Wrapping::None),
                            ]
                            .spacing(1);
                            if !subtitle.is_empty() {
                                lines = lines.push(
                                    text(truncate_label(&subtitle, 34))
                                        .size(10)
                                        .color(p.text_quiet)
                                        .wrapping(text::Wrapping::None),
                                );
                            }
                            button(lines)
                                .padding([5, 6])
                                .width(Length::Fill)
                                .style(theme::ghost_button)
                                .on_press(Message::OpenWikilink(target_key.clone()))
                                .into()
                        } else {
                            let title = truncate_label(raw_display, 28);
                            button(
                                text(title)
                                    .size(12)
                                    .color(p.text_quiet)
                                    .wrapping(text::Wrapping::None),
                            )
                            .padding([4, 6])
                            .width(Length::Fill)
                            .style(theme::ghost_button)
                            .on_press(Message::OpenWikilink(target_key.clone()))
                            .into()
                        };
                    body = body.push(item);
                }
            }
        }
        InspectorTab::Tags => {
            let mut note_tags: Vec<&String> = if let Some(selected) = &app.selected_note {
                app.graph
                    .tags
                    .iter()
                    .filter_map(|(tag, paths)| {
                        (paths.contains(selected)
                            && (filter_lower.is_empty()
                                || tag.to_lowercase().contains(&filter_lower)))
                        .then_some(tag)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            note_tags.sort_by(|a, b| {
                let ord = a.to_lowercase().cmp(&b.to_lowercase());
                if app.inspector_sort_desc {
                    ord.reverse()
                } else {
                    ord
                }
            });
            body = body.push(
                row![
                    text("Tags")
                        .size(12)
                        .color(p.text_primary),
                    Space::new().width(Length::Fill),
                    text(note_tags.len().to_string())
                        .size(11)
                        .color(p.text_quiet),
                ]
                .align_y(Alignment::Center),
            );
            if note_tags.is_empty() {
                body = body.push(
                    text("No tags found.")
                        .size(12)
                        .color(p.text_quiet),
                );
            } else {
                for tag in note_tags {
                    body = body.push(
                        button(text(format!("#{tag}")).size(12))
                            .padding(Padding::from([2, 8]))
                            .style(|t, status| {
                                let p = theme::from_theme(t);
                                let (bg, fg) = match status {
                                    button::Status::Hovered | button::Status::Pressed => {
                                        (p.hover, p.text_primary)
                                    }
                                    button::Status::Active | button::Status::Disabled => {
                                        (p.tag_bg, p.text_muted)
                                    }
                                };
                                button::Style {
                                    background: Some(Background::Color(bg)),
                                    text_color: fg,
                                    border: Border {
                                        color: Color::TRANSPARENT,
                                        width: 0.0,
                                        radius: iced::border::Radius::from(theme::RADIUS_SM),
                                    },
                                    ..button::Style::default()
                                }
                            })
                            .on_press(Message::SearchChanged(format!("tag:#{tag}"))),
                    );
                }
            }
        }
        InspectorTab::Properties => {
            let content = app.editor.text();
            let (fm_opt, _) = frontmatter::parse_frontmatter(&content);
            let mut props: Vec<(String, String)> = fm_opt
                .as_ref()
                .map(frontmatter::Frontmatter::properties)
                .unwrap_or_default()
                .into_iter()
                .filter(|(k, v)| {
                    filter_lower.is_empty()
                        || k.to_lowercase().contains(&filter_lower)
                        || v.to_lowercase().contains(&filter_lower)
                })
                .collect();
            if app.inspector_sort_desc {
                props.sort_by(|a, b| b.0.to_lowercase().cmp(&a.0.to_lowercase()));
            }
            body = body.push(
                row![
                    text("Properties")
                        .size(12)
                        .color(p.text_primary),
                    Space::new().width(Length::Fill),
                    text(props.len().to_string())
                        .size(11)
                        .color(p.text_quiet),
                ]
                .align_y(Alignment::Center),
            );
            if props.is_empty() {
                body = body.push(
                    text("No properties found.")
                        .size(12)
                        .color(p.text_quiet),
                );
            } else {
                for (key, value) in props {
                    body = body.push(
                        row![
                            text(format!("{key}:"))
                                .size(11)
                                .color(p.text_quiet)
                                .wrapping(text::Wrapping::None),
                            text(truncate_label(&value, 24))
                                .size(12)
                                .color(p.text_muted)
                                .width(Length::Fill),
                            button(text("×").size(11).color(p.text_quiet))
                                .on_press(Message::RemoveProperty(key))
                                .padding([1, 4])
                                .style(theme::ghost_button),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    );
                }
            }
            if app.selected_note.is_some() {
                body = body.push(Space::new().height(12)).push(
                    column![
                        text_input("key", &app.prop_key_input)
                            .on_input(Message::PropKeyChanged)
                            .on_submit(Message::AddProperty)
                            .padding([4, 7])
                            .size(11)
                            .width(Length::Fill)
                            .style(theme::borderless_input),
                        text_input("value", &app.prop_val_input)
                            .on_input(Message::PropValChanged)
                            .on_submit(Message::AddProperty)
                            .padding([4, 7])
                            .size(11)
                            .width(Length::Fill)
                            .style(theme::borderless_input),
                        button(
                            row![
                                icons::icon(IconKind::Plus, 12.0, p.text_primary),
                                text("Add property").size(11),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        )
                        .on_press(Message::AddProperty)
                        .padding([4, 8])
                        .width(Length::Fill)
                        .style(theme::ghost_button_active),
                    ]
                    .spacing(6),
                );
            }
        }
        InspectorTab::Footnotes => {
            let notes: Vec<(usize, &str, &str)> = app
                .blocks
                .iter()
                .enumerate()
                .filter_map(|(idx, block)| match block {
                    blocks::Block::Paragraph(line) => blocks::footnote_text(line).map(|(id, note)| (idx, id, note)),
                    _ => None,
                })
                .filter(|(_, id, note)| filter_lower.is_empty() || note.to_lowercase().contains(&filter_lower) || id.to_lowercase() == filter_lower)
                .collect();
            let count = text(notes.len().to_string()).size(11).color(p.text_quiet);
            body = body.push(row![text("Footnotes").size(12).color(p.text_primary).width(Length::Fill), count].align_y(Alignment::Center));
            if notes.is_empty() {
                body = body.push(text("No footnotes. Write [^1] in the text, and [^1]: with its words on a line below.").size(12).color(p.text_quiet));
            }
            for (idx, id, note) in notes {
                let label = row![text(format!("{id}.")).size(12).color(p.text_quiet), text(note.to_string()).size(12).color(p.text_muted)].spacing(6);
                body = body.push(button(label).padding([4, 6]).width(Length::Fill).style(theme::ghost_button).on_press(Message::JumpToBlock(idx)));
            }
        }
        InspectorTab::Outline => {
            let mut outline_items: Vec<(usize, u8, String)> = if app.selected_note.is_some() {
                extract_outline(&app.blocks)
                    .into_iter()
                    .filter(|(_, _, h)| {
                        filter_lower.is_empty() || h.to_lowercase().contains(&filter_lower)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if app.inspector_sort_desc {
                outline_items.reverse();
            }
            body = body.push(
                row![
                    text("Outline")
                        .size(12)
                        .color(p.text_primary),
                    Space::new().width(Length::Fill),
                    text(outline_items.len().to_string())
                        .size(11)
                        .color(p.text_quiet),
                ]
                .align_y(Alignment::Center),
            );
            if outline_items.is_empty() {
                body = body.push(
                    text("No headings found.")
                        .size(12)
                        .color(p.text_quiet),
                );
            } else {
                for (block_idx, level, heading_text) in outline_items {
                    let left_pad = 6.0 + (level.saturating_sub(1) as f32) * 10.0;
                    body = body.push(
                        button(
                            text(heading_text)
                                .size(12)
                                .color(p.text_muted)
                                .wrapping(text::Wrapping::None),
                        )
                        .padding(Padding {
                            top: 3.0,
                            right: 6.0,
                            bottom: 3.0,
                            left: left_pad,
                        })
                        .width(Length::Fill)
                        .style(theme::ghost_button)
                        .on_press(Message::JumpToBlock(block_idx)),
                    );
                }
            }
        }
    }

    let mut shell = column![sub_toolbar]
        .width(Length::Fill)
        .height(Length::Fill);

    if app.inspector_filter_open {
        shell = shell.push(
            container(
                text_input("Filter...", &app.inspector_filter)
                    .id(inspector_filter_input_id())
                    .on_input(Message::InspectorFilterChanged)
                    .padding([4, 8])
                    .size(11)
                    .width(Length::Fill)
                    .style(theme::borderless_input),
            )
            .padding(Padding {
                top: 0.0,
                right: 10.0,
                bottom: 6.0,
                left: 10.0,
            }),
        );
    }

    shell = shell.push(scrollable(body).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(Length::Fill));

    container(shell)
        .width(app.right_sidebar_width)
        .height(Length::Fill)
        .style(theme::sidebar_container)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn test_app(initial_md: &str) -> App {
        App {
            vault_root: PathBuf::from("vault"),
            notes: Vec::new(),
            assets: Vec::new(),
            selected_note: None,
            open_tabs: Vec::new(),
            active_tab: 0,
            nav_history: Vec::new(),
            nav_history_idx: 0,
            editor: NoteText::new(initial_md),
            blocks: blocks::parse_blocks(initial_md),
            editing_block: None,
            block_code_editor: text_editor::Content::new(),
            editing: false,
            raw_mode: false,
            font_choice: FontChoice::Sans,
            font_size: DEFAULT_FONT_SIZE,
            readable_line_length: true,
            column_width: 720,
            line_height: 1.5,
            show_formatting_bar: false,
            theme_preset: theme::ThemePreset::VercelBlack,
            is_dirty: false,
            dirty_since: None,
            last_written_note: None,
            last_titlebar_click: None,
            window_close_hovered: false,
            history: UndoHistory::default(),
            last_typing_snapshot_at: None,
            mode: ViewMode::Note,
            last_content_mode: ViewMode::Note,
            board: Board::default(),
            new_card_inputs: Vec::new(),
            board_filter: String::new(),
            board_priority_filter: None,
            board_tag_filter: None,
            board_hide_done: false,
            adding_column: false,
            new_column_title: String::new(),
            renaming_column: None,
            rename_column_input: String::new(),
            editing_card: None,
            edit_card_input: String::new(),
            adding_card_col: None,
            new_note_name: String::new(),
            creating_note: false,
            creating_folder: false,
            new_folder_input: String::new(),
            search_query: String::new(),
            finder: finder::Finder::default(),
            collapsed_dirs: HashSet::new(),
            rename_input: String::new(),
            rename_active: false,
            confirm_delete: false,
            vault_input: String::new(),
            vault_switcher_open: false,
        vault_footer_hovered: false,
            manage_vaults_open: false,
            recent_vaults: Vec::new(),
            menu_open: false,
            inspector_open: false,
            inspector_tab: InspectorTab::Backlinks,
            inspector_show_context: false,
            inspector_expand_all: true,
            inspector_sort_desc: false,
            inspector_filter_open: false,
            inspector_filter: String::new(),
            linked_expanded: true,
            unlinked_expanded: true,
            linked_snippets: Vec::new(),
            unlinked_mentions: Vec::new(),
            unlinked_cache_key: None,
            open_tabs_menu_open: false,
            sidebar_open: true,
            sidebar_tab: SidebarTab::Files,
            left_sidebar_width: DEFAULT_LEFT_SIDEBAR_WIDTH,
            right_sidebar_width: DEFAULT_RIGHT_SIDEBAR_WIDTH,
            dragging_splitter: None,
            hovered_splitter: None,
            drag_start_x: 0.0,
            drag_start_width: 0.0,
            settings_open: false,
            settings_tab: settings::SettingsTab::Appearance,
            settings_query: String::new(),
            feat_backlinks: true,
            feat_board: true,
            feat_daily_notes: true,
            feat_snapshots: true,
            feat_templates: true,
            cursor_pos: Point::ORIGIN,
            window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            ribbon_menu_open: false,
            ribbon_menu_pos: Point::ORIGIN,
            context_menu: context_menu::EditorContextMenu::default(),
            ribbon_hidden: false,
            ribbon_show_board: true,
            ribbon_show_daily: true,
            ribbon_show_templates: false,
            prop_key_input: String::new(),
            prop_val_input: String::new(),
            props_collapsed: false,
            note_date_fallback: String::new(),
            inline_tag_input: String::new(),
            adding_property_inline: false,
            inline_prop_key: String::new(),
            inline_prop_val: String::new(),
            moving_note: false,
            move_target_input: String::new(),
            snapshots_open: false,
            find_open: false,
            find_query: String::new(),
            replace_query: String::new(),
            bookmarks: Vec::new(),
            palette_open: false,
            palette_query: String::new(),
            palette_submode: PaletteSubmode::Templates,
            palette_templates: Vec::new(),
            palette_snapshots: Vec::new(),
            graph: KnowledgeGraph::new(),
            options: Options::default(),
            extra: Extra::default(),
            vault_config: VaultConfig::default(),
            tree: Vec::new(),
            tree_key: None,
            status: String::new(),
            home_icon_cache: canvas::Cache::new(),
            _watcher: None,
            watch_rx: None,
        }
    }

    #[test]
    fn normalized_search_key_normalizes_separators_and_case() {
        let root = Path::new("C:/Vault");
        let path = Path::new("C:/Vault\\Notes\\MyNote.MD");
        assert_eq!(normalized_search_key(root, path), "notes/mynote.md");
    }

    #[test]
    fn sanitize_note_filename_rejects_traversal_and_illegal_chars() {
        assert_eq!(sanitize_note_filename("  Idea  "), Ok("Idea.md".to_string()));
        assert_eq!(sanitize_note_filename("Plan.md"), Ok("Plan.md".to_string()));
        assert!(sanitize_note_filename("").is_err());
        assert!(sanitize_note_filename("   ").is_err());
        assert!(sanitize_note_filename("..").is_err());
        assert!(sanitize_note_filename("foo..bar").is_err());
        assert!(sanitize_note_filename("sub/note").is_err());
        assert!(sanitize_note_filename("sub\\note").is_err());
        assert!(sanitize_note_filename("bad:name").is_err());
        assert!(sanitize_note_filename("bad*name").is_err());
        assert!(sanitize_note_filename("bad?name").is_err());
        assert!(sanitize_note_filename("bad\"name").is_err());
        assert!(sanitize_note_filename("bad<name").is_err());
        assert!(sanitize_note_filename("bad>name").is_err());
        assert!(sanitize_note_filename("bad|name").is_err());
    }

    #[test]
    fn kanban_toggle_does_not_overwrite_editor_without_card_mutation() {
        let original = "\
# Mixed Note

## Todo
Some non-task prose that must not be lost.
- [ ] First task
";
        let mut app = test_app(original);

        let _ = update(&mut app, Message::SetMode(ViewMode::Kanban));
        assert_eq!(app.mode, ViewMode::Kanban);
        assert_eq!(app.new_card_inputs.len(), app.board.columns.len());

        let _ = update(&mut app, Message::SetMode(ViewMode::Note));
        assert_eq!(app.mode, ViewMode::Note);
        assert_eq!(app.editor.text(), original);
        assert!(!app.is_dirty);
    }

    #[test]
    fn watcher_created_inserts_sorted_and_indexes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let z_path = root.join("Zebra.md");
        let a_path = root.join("Alpha.md");
        let dot_path = root.join(".bedrock").join("Hidden.md");
        vault::write_note(&z_path, "# Zebra\n").expect("write zebra");
        vault::write_note(&a_path, "# Alpha\n\n[[Zebra]] #fresh\n").expect("write alpha");
        vault::write_note(&dot_path, "# Hidden\n").expect("write hidden");

        let mut app = test_app("");
        app.vault_root = root.clone();
        app.notes = vec![z_path.clone()];
        app.search_query = "fresh".to_string();

        apply_vault_event(&mut app, vault::VaultEvent::Created(dot_path.clone()));
        assert_eq!(app.notes, vec![z_path.clone()]);

        apply_vault_event(&mut app, vault::VaultEvent::Created(a_path.clone()));
        assert_eq!(app.notes, vec![a_path.clone(), z_path.clone()]);
        assert_eq!(app.graph.backlinks_for(&z_path), &[a_path.clone()]);
        settle_search(&mut app);
        assert_eq!(app.finder.results.total, 1);
        assert_eq!(app.finder.results.hits[0].path, a_path);
    }

    #[test]
    fn watcher_modified_skips_identical_and_preserves_dirty_buffer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let note_path = root.join("Note.md");
        let initial = "# Note\n\nOriginal\n";
        vault::write_note(&note_path, initial).expect("write initial");

        let mut app = test_app(initial);
        app.vault_root = root;
        app.notes = vec![note_path.clone()];
        app.selected_note = Some(note_path.clone());
        app.status = "Saved Note.md".to_string();

        // Identical content causes no reload churn.
        apply_vault_event(&mut app, vault::VaultEvent::Modified(note_path.clone()));
        assert_eq!(app.editor.text(), initial);
        assert_eq!(app.status, "Saved Note.md");

        // Dirty buffer is preserved on external modification.
        app.is_dirty = true;
        vault::write_note(&note_path, "# Note\n\nExternal change\n").expect("write external");
        apply_vault_event(&mut app, vault::VaultEvent::Modified(note_path));
        assert_eq!(app.editor.text(), initial);
        assert!(app.is_dirty);
        assert!(app.status.contains("The other version is in"));
    }

    #[test]
    fn watcher_modified_reloads_clean_selected_note() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let note_path = root.join("Board.md");
        let initial = "# Board\n\n## Todo\n- [ ] Old\n";
        let updated = "# Board\n\n## Todo\n- [x] New\n";
        vault::write_note(&note_path, updated).expect("write updated");

        let mut app = test_app(initial);
        app.vault_root = root;
        app.notes = vec![note_path.clone()];
        app.selected_note = Some(note_path.clone());
        app.is_dirty = false;

        apply_vault_event(&mut app, vault::VaultEvent::Modified(note_path));
        assert_eq!(app.editor.text(), updated);
        assert_eq!(app.board.columns.len(), 1);
        assert_eq!(app.board.columns[0].cards.len(), 1);
        assert!(app.board.columns[0].cards[0].done);
        assert_eq!(app.new_card_inputs.len(), 1);
        assert!(app.status.contains("Reloaded Board.md"));
    }

    #[test]
    fn watcher_removed_clears_selected_note_cleanly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let note_path = root.join("Gone.md");
        let other_path = root.join("Other.md");
        let content = "# Gone\n\n[[Other]]\n\n## Todo\n- [ ] Task\n";

        let mut app = test_app(content);
        app.vault_root = root.clone();
        app.notes = vec![note_path.clone(), other_path.clone()];
        app.selected_note = Some(note_path.clone());
        app.board = kanban::parse_all_tasks(content);
        app.new_card_inputs = vec![String::new()];
        app.is_dirty = true;
        app.graph.update_note(note_path.clone(), content);
        vault::write_note(&note_path, content).expect("write gone");
        app.search_query = "gone".to_string();
        settle_search(&mut app);
        assert_eq!(app.finder.results.total, 1);

        std::fs::remove_file(&note_path).expect("remove");
        apply_vault_event(&mut app, vault::VaultEvent::Removed(note_path));
        assert_eq!(app.notes, vec![other_path]);
        assert!(app.selected_note.is_none());
        assert_eq!(app.editor.text(), "");
        assert!(app.board.columns.is_empty());
        assert!(app.new_card_inputs.is_empty());
        assert!(!app.is_dirty);
        settle_search(&mut app);
        assert!(app.finder.results.hits.is_empty());
        assert!(app.status.contains("Deleted externally: Gone.md"));
    }

    fn settle_search(app: &mut App) {
        let _ = finder::start(app);
    }

    #[test]
    fn searching_shows_lines_and_opens_the_note_there() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let (one, two) = (root.join("One.md"), root.join("Two.md"));
        vault::write_note(&one, "# One\n\nred apples\n\n- green pears\n").expect("one");
        vault::write_note(&two, "red\n").expect("two");
        let mut app = test_app("red\n");
        app.vault_root = root;
        app.notes = vec![one.clone(), two.clone()];
        app.selected_note = Some(two.clone());
        let _ = update(&mut app, Message::SearchChanged("red".into()));
        assert_eq!(app.finder.results.total, 2);
        let _ = update(&mut app, Message::SearchChanged("PEARS red".into()));
        let hit = app.finder.results.hits[0].clone();
        assert_eq!((app.finder.results.total, hit.path.clone()), (1, one.clone()));
        assert_eq!(hit.lines.iter().map(|line| line.number).collect::<Vec<_>>(), [2, 4]);

        let _ = update(&mut app, Message::Search(finder::Event::Open(hit.path, Some(4))));
        assert_eq!(app.selected_note, Some(one));
        assert_eq!(app.extra.found_block, Some(4));
        // Text that is not saved yet is found too.
        let _ = update(&mut app, Message::EditBlock(2));
        type_text(&mut app, "blue");
        let _ = update(&mut app, Message::SearchChanged("blue".into()));
        assert_eq!(app.finder.results.total, 1);
        let _ = update(&mut app, Message::SearchChanged("/(/".into()));
        assert_eq!(app.finder.results.total, 0);
        let _ = update(&mut app, Message::SearchChanged(String::new()));
        let _ = update(&mut app, Message::SearchFilter("tag:"));
        assert_eq!(app.search_query, "tag:");
    }

    #[test]
    fn one_search_finds_names_text_and_commands() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let (plan, other) = (root.join("Plan.md"), root.join("Other.md"));
        vault::write_note(&plan, "nothing\n").expect("plan");
        vault::write_note(&other, "the plan is here\n").expect("other");
        let mut app = test_app("");
        app.vault_root = root;
        app.notes = vec![other.clone(), plan.clone()];
        let _ = update(&mut app, Message::FocusSearch);
        assert_eq!(app.finder.names.len(), 2, "notes to go to before typing");
        let _ = update(&mut app, Message::SearchChanged("plan".into()));
        assert_eq!(app.finder.names[0].2, plan);
        assert!(app.finder.results.hits.iter().any(|hit| hit.path == other && !hit.lines.is_empty()));
        let _ = finder::view(&app);
        let _ = update(&mut app, Message::Search(finder::Event::OpenFirst));
        assert_eq!(app.selected_note, Some(plan));

        // Only in the text.
        let _ = update(&mut app, Message::SearchChanged("is here".into()));
        assert!(app.finder.names.is_empty());
        let _ = update(&mut app, Message::Search(finder::Event::OpenFirst));
        assert_eq!(app.selected_note, Some(other));
        // Filters are about the text.
        let _ = update(&mut app, Message::SearchChanged("path:plan".into()));
        assert!(app.finder.names.is_empty());
        let _ = update(&mut app, Message::SearchChanged("organize notes".into()));
        let _ = update(&mut app, Message::Search(finder::Event::OpenFirst));
        assert!(app.extra.organizer.is_some());
    }

    #[test]
    fn the_palette_lists_the_best_names_first() {
        let root = Path::new("v");
        let notes: Vec<PathBuf> =
            ["Big Plan.md", "Plan.md", "Planning.md", "plan/Other.md", "Airplane.md", "Pál Lána.md"]
                .iter()
                .map(|path| root.join(path))
                .collect();
        let names = |query: &str| -> Vec<String> {
            rank_notes(root, &notes, &quick::Usage::default(), query, 60).into_iter().map(|(title, ..)| title).collect()
        };
        assert_eq!(names("plan"), ["Plan", "Planning", "Big Plan", "Airplane", "Pál Lána", "Other"]);
        assert_eq!(names("plan big"), ["Big Plan"]);
        assert_eq!(names("").len(), 6);
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            let action = text_editor::Action::Edit(text_editor::Edit::Insert(c));
            let _ = update(app, Message::BlockCodeAction(action));
        }
    }

    #[test]
    fn line_block_editing_types_at_end_and_enter_splits_at_cursor() {
        let mut app = test_app("Héllo **bold** world\n");
        app.selected_note = Some(PathBuf::from("C:/V/A.md"));
        let _ = update(&mut app, Message::EditBlock(0));
        assert_eq!(block_editor_text(&app), "Héllo **bold** world");
        type_text(&mut app, "!");
        assert_eq!(app.blocks[0], blocks::Block::Paragraph("Héllo **bold** world!".into()));

        app.block_code_editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 0, column: "Héllo ".len() },
            selection: None,
        });
        let _ = update(&mut app, Message::BlockSubmit(0));
        assert_eq!(app.blocks[0], blocks::Block::Paragraph("Héllo ".into()));
        assert_eq!(app.blocks[1], blocks::Block::Paragraph("**bold** world!".into()));
        assert_eq!(app.editing_block, Some(1));
        type_text(&mut app, ">");
        assert_eq!(app.blocks[1], blocks::Block::Paragraph(">**bold** world!".into()));

        let _ = update(&mut app, Message::Undo);
        assert_eq!(app.blocks.len(), blocks::parse_blocks(app.editor.as_str()).len());
    }

    #[test]
    fn enter_at_end_of_bullet_opens_empty_bullet_and_backspace_removes_it() {
        let mut app = test_app("- one\n");
        app.selected_note = Some(PathBuf::from("C:/V/A.md"));
        let _ = update(&mut app, Message::EditBlock(0));
        let _ = update(&mut app, Message::BlockSubmit(0));
        assert_eq!(app.blocks[1], blocks::Block::Bullet(String::new()));
        let _ = update(&mut app, Message::DeleteEmptyBlock);
        assert_eq!(app.editing_block, Some(0));
        assert_eq!(block_editor_text(&app), "one");
        assert_eq!(app.blocks[0], blocks::Block::Bullet("one".into()));
    }

    #[test]
    fn enter_continues_nested_and_numbered_items_and_ends_empty_ones() {
        let mut app = test_app("1. First\n  - [x] Sub task\n");
        app.selected_note = Some(PathBuf::from("C:/V/A.md"));
        let _ = update(&mut app, Message::EditBlock(0));
        let _ = update(&mut app, Message::BlockSubmit(0));
        type_text(&mut app, "Second");
        assert_eq!(app.editor.text().trim_end(), "1. First\n2. Second\n  - [x] Sub task");

        // Split in the middle of a nested task.
        let _ = update(&mut app, Message::EditBlock(2));
        app.block_code_editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 0, column: "  - [x] Sub ".len() },
            selection: None,
        });
        let _ = update(&mut app, Message::BlockSubmit(2));
        assert_eq!(app.blocks[2], blocks::Block::Paragraph("  - [x] Sub ".into()));
        assert_eq!(app.blocks[3], blocks::Block::Paragraph("  - [ ] task".into()));

        // Enter twice: the empty item turns into a plain line, no extra block.
        let _ = update(&mut app, Message::EditBlock(3));
        let _ = update(&mut app, Message::BlockSubmit(3));
        assert_eq!(app.blocks[4], blocks::Block::Paragraph("  - [ ] ".into()));
        let _ = update(&mut app, Message::BlockSubmit(4));
        assert_eq!(app.blocks[4], blocks::Block::Paragraph(String::new()));
        assert_eq!(app.blocks.len(), 5);
        assert_eq!(app.editing_block, Some(4));
    }

    #[test]
    fn nested_task_checkbox_toggles_only_its_mark() {
        let mut app = test_app("- top\n    - [ ] deep `[ ]` task\n");
        let _ = update(&mut app, Message::ToggleBlockCheck(1));
        assert_eq!(app.editor.text().trim_end(), "- top\n    - [x] deep `[ ]` task");
    }

    #[test]
    fn typing_over_a_note_keeps_the_older_text() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let path = dir.path().join("A.md");
        let old = "a line of mine\n".repeat(40);
        let save = |has_history: bool| {
            vault::write_note(&path, &old).expect("write note");
            let mut app = test_app("only this\n");
            app.feat_snapshots = has_history;
            app.vault_root = dir.path().to_path_buf();
            app.selected_note = Some(path.clone());
            assert!(flush_disk_and_graph(&mut app));
            snapshots::list_snapshots(dir.path(), &path).expect("list snapshots")
        };
        assert!(save(false).is_empty(), "Version history is off");
        let kept = save(true);
        assert_eq!(kept.len(), 1);
        assert_eq!(vault::read_note(&kept[0].path).expect("read snapshot"), old);
    }

    #[test]
    fn external_edit_during_unsaved_changes_is_kept_as_snapshot() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let path = dir.path().join("A.md");
        vault::write_note(&path, "from the AI\n").expect("write note");
        let mut app = test_app("my edit\n");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![path.clone()];
        app.selected_note = Some(path.clone());
        mark_dirty(&mut app);
        apply_vault_event(&mut app, vault::VaultEvent::Modified(path.clone()));
        assert_eq!(app.editor.text().trim_end(), "my edit");
        let kept = snapshots::list_snapshots(dir.path(), &path).expect("list snapshots");
        assert_eq!(kept.len(), 1);
        assert_eq!(vault::read_note(&kept[0].path).expect("read snapshot"), "from the AI\n");
    }

    #[test]
    fn folder_wikilinks_open_the_note_in_that_folder() {
        let notes = [PathBuf::from("C:/V/A/Index.md"), PathBuf::from("C:/V/B/Index.md")];
        assert_eq!(resolve_wikilink_path(&notes, "B/Index"), Some(notes[1].clone()));
        assert_eq!(resolve_wikilink_path(&notes, "Index"), Some(notes[0].clone()));
        assert_eq!(resolve_wikilink_path(&notes, "Gone/Index"), Some(notes[0].clone()));
        assert_eq!(resolve_wikilink_path(&notes, "Nope"), None);
    }

    #[test]
    fn renaming_updates_links_in_other_notes_with_a_backup() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let root = dir.path().to_path_buf();
        let (old, linking) = (root.join("Old.md"), root.join("sub").join("L.md"));
        vault::write_note(&old, "# Old\n").expect("write old");
        vault::write_note(&linking, "see [[Old|it]]\n").expect("write linking");
        let mut app = test_app("# Old\n");
        app.vault_root = root.clone();
        app.notes = vec![old.clone(), linking.clone()];
        app.graph.update_note(old.clone(), "# Old\n");
        app.graph.update_note(linking.clone(), "see [[Old|it]]\n");
        app.selected_note = Some(old.clone());
        app.rename_input = "New".to_string();
        let _ = update(&mut app, Message::ConfirmRename);

        let new = root.join("New.md");
        assert!(new.exists() && !old.exists());
        assert_eq!(vault::read_note(&linking).expect("read"), "see [[New|it]]\n");
        assert_eq!(app.graph.backlinks_for(&new), [linking.clone()]);
        assert_eq!(snapshots::list_snapshots(&root, &linking).expect("list").len(), 1);
        assert!(app.status.contains("links updated in 1 note"), "{}", app.status);

        // Switched off: the link stays as it is.
        app.options.update_links = false;
        app.rename_input = "Newer".to_string();
        let _ = update(&mut app, Message::ConfirmRename);
        assert_eq!(vault::read_note(&linking).expect("read"), "see [[New|it]]\n");
    }

    #[test]
    fn new_and_daily_notes_use_the_chosen_folders() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.vault_config.new_note_folder = "Inbox".to_string();
        app.vault_config.daily_folder = "Journal".to_string();
        app.new_note_name = "Idea".to_string();
        let _ = update(&mut app, Message::CreateNote);
        assert!(dir.path().join("Inbox").join("Idea.md").exists());
        let _ = update(&mut app, Message::OpenDailyNote);
        let daily = format!("{}.md", today_date());
        assert!(dir.path().join("Journal").join(daily).exists());
    }

    #[test]
    fn settings_changes_apply_and_bad_folders_are_refused() {
        let dir = tempfile::tempdir().expect("create tempdir");
        std::fs::create_dir(dir.path().join("Private")).expect("folder");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        let field = extras::FolderField::AiBlocked;
        for (typed, expected) in [("../x", 0), ("Gone", 0), ("private/", 1), ("PRIVATE", 1)] {
            let _ = update(&mut app, Message::Extra(Change::FolderTyped(field, typed.to_string())));
            let _ = update(&mut app, Message::Extra(Change::ApplyFolder(field)));
            assert_eq!(app.vault_config.ai_blocked.len(), expected, "{typed}");
        }
        let _ = update(&mut app, Message::Extra(Change::AiReadOnly));
        assert_eq!(VaultConfig::load(dir.path()).expect("load"), app.vault_config);

        let _ = update(&mut app, Message::Extra(Change::Accent(Some([1, 2, 3]))));
        assert_eq!(theme::current().accent.into_rgba8(), [1, 2, 3, 255]);
        let _ = update(&mut app, Message::Extra(Change::Zoom(1)));
        assert_eq!(zoom(&app), 1.1);
        let _ = update(&mut app, Message::SetTheme(theme::ThemePreset::Paper));
        assert_eq!(theme::current().canvas, theme::palette(theme::ThemePreset::Paper).canvas);
    }

    #[test]
    fn hidden_folders_disappear_until_shown_again() {
        let dir = tempfile::tempdir().expect("create tempdir");
        vault::write_note(&dir.path().join("a.md"), "a\n").expect("write");
        vault::write_note(&dir.path().join("Old").join("b.md"), "b\n").expect("write");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        let field = extras::FolderField::Excluded;
        let _ = update(&mut app, Message::Extra(Change::FolderTyped(field, "Old".to_string())));
        let _ = update(&mut app, Message::Extra(Change::ApplyFolder(field)));
        assert_eq!(app.notes.len(), 1);
        let _ = update(&mut app, Message::Extra(Change::RemoveFolder(field, "Old".to_string())));
        assert_eq!(app.notes.len(), 2);
    }

    #[test]
    fn manual_save_writes_note_without_saved_text() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let path = dir.path().join("A.md");
        vault::write_note(&path, "old\n").expect("write note");
        let mut app = test_app("new\n");
        app.vault_root = dir.path().to_path_buf();
        app.selected_note = Some(path.clone());
        mark_dirty(&mut app);
        let _ = update(&mut app, Message::SaveNote);
        assert_eq!(vault::read_note(&path).expect("read note").trim_end(), "new");
        assert!(!app.is_dirty);
        assert_eq!(app.status, "");
    }

    #[test]
    fn pasting_several_lines_into_a_line_block_keeps_every_line() {
        let mut app = test_app("Start\n");
        app.selected_note = Some(PathBuf::from("C:/V/A.md"));
        let _ = update(&mut app, Message::EditBlock(0));
        let paste = text_editor::Edit::Paste(std::sync::Arc::new(" a\n- b\n# c".to_string()));
        let _ = update(&mut app, Message::BlockCodeAction(text_editor::Action::Edit(paste)));
        assert!(app.editor.text().starts_with("Start a\n- b\n# c"));
        assert!(app.blocks.contains(&blocks::Block::Bullet("b".into())));
        assert_eq!(app.editing_block, None);
    }

    #[test]
    fn external_block_change_reloads_open_line_editor() {
        let mut app = test_app("word\n");
        app.selected_note = Some(PathBuf::from("C:/V/A.md"));
        let _ = update(&mut app, Message::EditBlock(0));
        mutate_block_text(&mut app, Some(0), |t| format!("**{t}**"));
        let _ = update(&mut app, Message::Noop);
        assert_eq!(block_editor_text(&app), "**word**");
    }

    #[test]
    fn sidebar_tree_follows_notes_and_collapsed_dirs() {
        let mut app = test_app("");
        app.vault_root = PathBuf::from("C:/V");
        app.notes = vec![PathBuf::from("C:/V/dir/A.md"), PathBuf::from("C:/V/B.md")];
        let _ = update(&mut app, Message::Noop);
        assert_eq!(app.tree.len(), 3);

        let _ = update(&mut app, Message::ToggleDir(PathBuf::from("C:/V/dir")));
        assert_eq!(app.tree.len(), 2);

        app.notes.push(PathBuf::from("C:/V/C.md"));
        let _ = update(&mut app, Message::Noop);
        assert_eq!(app.tree.len(), 3);
        assert_eq!(
            app.tree,
            build_tree_entries(&app.vault_root, &app.notes, &app.assets, &app.extra.folders, &app.collapsed_dirs)
        );
    }

    #[test]
    fn formats_counts_and_strips_md_sidebar_labels() {
        assert_eq!(format_note_count(1), "1 note");
        assert_eq!(format_note_count(2), "2 notes");
        assert_eq!(format_word_count(1), "1 word");
        assert_eq!(format_word_count(0), "0 words");

        let root = Path::new("C:/Vault");
        assert_eq!(
            display_note_label(root, Path::new("C:/Vault/Projects.md")),
            "Projects"
        );
        assert_eq!(
            display_note_label(root, Path::new("C:/Vault/sub/Idea.MD")),
            "sub/Idea"
        );
    }

    #[test]
    fn tree_entries_sort_folders_before_files_and_respect_collapsed() {
        let root = Path::new("vault");
        let notes = vec![
            root.join("Zebra.md"),
            root.join("Alpha.md"),
            root.join("notes").join("Beta.md"),
            root.join("notes").join("nested").join("Deep.md"),
            root.join("archive").join("Old.md"),
        ];

        let expanded = build_tree_entries(root, &notes, &[], &[], &HashSet::new());
        let labels: Vec<String> = expanded
            .iter()
            .map(|e| match e {
                TreeEntry::Dir { name, depth, collapsed, .. } => {
                    format!("D:{depth}:{collapsed}:{name}")
                }
                TreeEntry::Note { label, depth, .. } => format!("N:{depth}:{label}"),
                TreeEntry::Asset { name, kind, depth, .. } => {
                    format!("A:{depth}:{kind:?}:{name}")
                }
            })
            .collect();
        assert_eq!(
            labels,
            vec![
                "D:0:false:archive",
                "N:1:Old",
                "D:0:false:notes",
                "D:1:false:nested",
                "N:2:Deep",
                "N:1:Beta",
                "N:0:Alpha",
                "N:0:Zebra",
            ]
        );

        let mut collapsed_set = HashSet::new();
        collapsed_set.insert(root.join("notes"));
        let collapsed = build_tree_entries(root, &notes, &[], &[], &collapsed_set);
        let collapsed_labels: Vec<String> = collapsed
            .iter()
            .map(|e| match e {
                TreeEntry::Dir { name, depth, collapsed, .. } => {
                    format!("D:{depth}:{collapsed}:{name}")
                }
                TreeEntry::Note { label, depth, .. } => format!("N:{depth}:{label}"),
                TreeEntry::Asset { name, kind, depth, .. } => {
                    format!("A:{depth}:{kind:?}:{name}")
                }
            })
            .collect();
        assert_eq!(
            collapsed_labels,
            vec![
                "D:0:false:archive",
                "N:1:Old",
                "D:0:true:notes",
                "N:0:Alpha",
                "N:0:Zebra",
            ]
        );
    }

    #[test]
    fn rename_target_blocks_collision_and_preserves_parent_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sub = dir.path().join("sub");
        std::fs::create_dir_all(&sub).expect("mkdir");
        let alpha = sub.join("Alpha.md");
        let beta = sub.join("Beta.md");
        vault::write_note(&alpha, "# Alpha\n").expect("write alpha");
        vault::write_note(&beta, "# Beta\n").expect("write beta");

        // Preserves parent directory
        let ok = validate_rename_target(&alpha, "Gamma").expect("rename to Gamma");
        assert_eq!(ok, sub.join("Gamma.md"));

        // Allows case-only rename of same file
        let case_ok = validate_rename_target(&alpha, "alpha").expect("case rename");
        assert_eq!(case_ok, sub.join("alpha.md"));

        // Blocks collision with existing sibling (including different case)
        assert!(validate_rename_target(&alpha, "Beta").is_err());
        assert!(validate_rename_target(&alpha, "beta.md").is_err());

        // Rejects path traversal
        assert!(validate_rename_target(&alpha, "../Escape").is_err());
    }

    #[test]
    fn delete_confirm_resets_on_selection_change() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        let b = dir.path().join("B.md");
        vault::write_note(&a, "# A\n").expect("write A");
        vault::write_note(&b, "# B\n").expect("write B");

        let mut app = test_app("# A\n");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone(), b.clone()];
        app.selected_note = Some(a);
        app.confirm_delete = true;
        app.rename_active = true;
        app.rename_input = "Temp".to_string();

        load_note(&mut app, b);
        assert!(!app.confirm_delete);
        assert!(!app.rename_active);
        assert!(app.rename_input.is_empty());
    }

    #[test]
    fn formats_utc_date_from_unix_secs_handles_epoch_and_leap_years() {
        assert_eq!(format_utc_date_from_unix_secs(0), "1970-01-01");
        assert_eq!(format_utc_date_from_unix_secs(1_709_164_800), "2024-02-29");
        assert_eq!(format_utc_date_from_unix_secs(951_782_400), "2000-02-29");
        assert_eq!(format_utc_date_from_unix_secs(1_797_811_200), "2026-12-21");
    }

    #[test]
    fn validate_vault_path_rejects_empty_and_files() {
        assert!(validate_vault_path("").is_err());
        assert!(validate_vault_path("   ").is_err());
        assert!(validate_vault_path("\"   \"").is_err());

        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("note.md");
        std::fs::write(&file, "# File\n").expect("write file");
        assert!(validate_vault_path(&file.to_string_lossy()).is_err());

        let quoted = format!("\"{}\"", dir.path().to_string_lossy());
        let ok = validate_vault_path(&quoted).expect("valid temp dir");
        assert_eq!(ok, dir.path());
    }

    #[test]
    fn toggle_edit_mode_and_board_toggle() {
        let mut app = test_app("# Note\n");
        assert_eq!(app.mode, ViewMode::Note);
        assert!(!app.editing);
        let _ = update(&mut app, Message::ToggleEditMode);
        assert_eq!(app.mode, ViewMode::Note);
        assert!(app.editing);
        let _ = update(&mut app, Message::ToggleBoard);
        assert_eq!(app.mode, ViewMode::Kanban);
        assert!(!app.editing);
        let _ = update(&mut app, Message::ToggleBoard);
        assert_eq!(app.mode, ViewMode::Note);
        assert!(!app.editing);
    }

    #[test]
    fn transient_ui_toggles_and_escape_dismisses_all() {
        let mut app = test_app("# Note\n");
        assert!(!app.inspector_open);
        assert!(!app.menu_open);

        let _ = update(&mut app, Message::ToggleInspector);
        assert!(app.inspector_open);
        let _ = update(&mut app, Message::ToggleInspector);
        assert!(!app.inspector_open);

        let _ = update(&mut app, Message::ToggleMenu);
        assert!(app.menu_open);
        let _ = update(&mut app, Message::StartCreateNote);
        app.new_note_name = "Draft".to_string();
        app.vault_switcher_open = true;
        app.rename_active = true;
        app.rename_input = "Renamed".to_string();
        app.confirm_delete = true;

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.menu_open);
        assert!(!app.creating_note);
        assert!(app.new_note_name.is_empty());
        assert!(!app.vault_switcher_open);
        assert!(!app.rename_active);
        assert!(app.rename_input.is_empty());
        assert!(!app.confirm_delete);
    }

    #[test]
    fn opened_note_defaults_to_preview_and_click_enters_edit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        vault::write_note(&a, "# A\n").expect("write A");

        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone()];
        app.editing = true;

        load_note(&mut app, a);
        assert_eq!(app.mode, ViewMode::Note);
        assert!(!app.editing);

        let _ = update(&mut app, Message::EnterEditMode);
        assert!(app.editing);
    }

    #[test]
    fn exit_edit_auto_saves_dirty_note_and_returns_to_preview() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        vault::write_note(&a, "# A\n").expect("write A");

        let mut app = test_app("# A\n\nUpdated body\n");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone()];
        app.selected_note = Some(a.clone());
        app.editing = true;
        app.is_dirty = true;

        let _ = update(&mut app, Message::ExitEditMode);
        assert!(!app.editing);
        assert!(!app.is_dirty);
        assert_eq!(vault::read_note(&a).expect("read A"), "# A\n\nUpdated body\n");
    }

    #[test]
    fn escape_dismisses_transient_first_then_exits_edit_mode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        vault::write_note(&a, "# A\n").expect("write A");

        let mut app = test_app("# A\n\nDraft\n");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone()];
        app.selected_note = Some(a.clone());
        app.editing = true;
        app.is_dirty = true;
        app.menu_open = true;

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.menu_open);
        assert!(app.editing);
        assert!(app.is_dirty);

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.editing);
        assert!(!app.is_dirty);
        assert_eq!(vault::read_note(&a).expect("read A"), "# A\n\nDraft\n");
    }

    #[test]
    fn switching_note_auto_saves_and_resets_to_preview() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        let b = dir.path().join("B.md");
        vault::write_note(&a, "# A\n").expect("write A");
        vault::write_note(&b, "# B\n").expect("write B");

        let mut app = test_app("# A\n\nSaved on switch\n");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone(), b.clone()];
        app.selected_note = Some(a.clone());
        app.editing = true;
        app.is_dirty = true;

        let _ = update(&mut app, Message::SelectNote(b.clone()));
        assert_eq!(vault::read_note(&a).expect("read A"), "# A\n\nSaved on switch\n");
        assert_eq!(app.selected_note.as_ref(), Some(&b));
        assert_eq!(app.mode, ViewMode::Note);
        assert!(!app.editing);
        assert!(!app.is_dirty);
        assert_eq!(app.editor.text(), "# B\n");
    }

    #[test]
    fn undo_history_push_pop_redo_and_cap_100() {
        let mut h = UndoHistory::default();
        for i in 0..105 {
            h.push(format!("v{i}"));
        }
        let mut current = "v105".to_string();
        let mut popped = 0;
        while let Some(prev) = h.undo(&current) {
            current = prev;
            popped += 1;
        }
        assert_eq!(popped, MAX_UNDO);
        assert_eq!(current, "v5");

        let mut redone = 0;
        while let Some(next) = h.redo(&current) {
            current = next;
            redone += 1;
        }
        assert_eq!(redone, MAX_UNDO);
        assert_eq!(current, "v105");
    }

    #[test]
    fn undo_history_clears_redo_on_new_edit() {
        let mut h = UndoHistory::default();
        h.push("a".to_string());
        h.push("b".to_string());
        assert_eq!(h.undo("c"), Some("b".to_string()));
        h.push("b2".to_string());
        assert_eq!(h.redo("x"), None);
    }

    #[test]
    fn debounce_helpers_respect_400ms_and_1000ms_thresholds() {
        let t0 = Instant::now();
        assert!(!should_flush_disk(None, t0));
        assert!(!should_flush_disk(Some(t0), t0 + Duration::from_millis(399)));
        assert!(should_flush_disk(Some(t0), t0 + Duration::from_millis(400)));

    }

    #[test]
    fn self_write_guard_skips_reload_and_preserves_history() {
        let dir = tempfile::tempdir().expect("tempdir");
        let note_path = dir.path().join("Note.md");
        let body = "# Note\n\nSaved by app\n";
        vault::write_note(&note_path, body).expect("write note");

        let mut app = test_app(body);
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![note_path.clone()];
        app.selected_note = Some(note_path.clone());
        app.last_written_note = Some((note_path.clone(), body.to_string()));
        app.history.push("# Note\n".to_string());
        app.status = "Saved Note.md".to_string();

        apply_vault_event(&mut app, vault::VaultEvent::Modified(note_path));
        assert_eq!(app.editor.text(), body);
        assert_eq!(app.status, "Saved Note.md");
        assert_eq!(app.history.undo(body), Some("# Note\n".to_string()));
    }

    #[test]
    fn prefs_roundtrip_and_corrupt_fallback() {
        let serialized = serialize_prefs(FontChoice::Mono, 18);
        assert_eq!(serialized, "font=mono\nsize=18\n");
        assert_eq!(parse_prefs(&serialized), (FontChoice::Mono, 18));

        let serif = serialize_prefs(FontChoice::Serif, 99);
        assert_eq!(parse_prefs(&serif), (FontChoice::Serif, MAX_FONT_SIZE));

        assert_eq!(parse_prefs(""), (FontChoice::Sans, DEFAULT_FONT_SIZE));
        assert_eq!(
            parse_prefs("garbage\nfont=comic\nsize=abc\n"),
            (FontChoice::Sans, DEFAULT_FONT_SIZE)
        );
    }

    #[test]
    fn font_size_clamps_12_to_26() {
        assert_eq!(clamp_font_size(0), MIN_FONT_SIZE);
        assert_eq!(clamp_font_size(11), MIN_FONT_SIZE);
        assert_eq!(clamp_font_size(12), 12);
        assert_eq!(clamp_font_size(18), 18);
        assert_eq!(clamp_font_size(26), 26);
        assert_eq!(clamp_font_size(40), MAX_FONT_SIZE);
    }

    #[test]
    fn cycle_heading_line_rotates_h1_h2_h3_plain() {
        let s1 = cycle_heading_line("Title");
        assert_eq!(s1, "# Title");
        let s2 = cycle_heading_line(&s1);
        assert_eq!(s2, "## Title");
        let s3 = cycle_heading_line(&s2);
        assert_eq!(s3, "### Title");
        let s4 = cycle_heading_line(&s3);
        assert_eq!(s4, "Title");
    }

    #[test]
    fn extract_outline_filters_h1_to_h4() {
        let blocks = vec![
            blocks::Block::Heading {
                level: 1,
                text: "One".to_string(),
            },
            blocks::Block::Paragraph("Body".to_string()),
            blocks::Block::Heading {
                level: 2,
                text: "Two".to_string(),
            },
            blocks::Block::Heading {
                level: 4,
                text: "Four".to_string(),
            },
            blocks::Block::Heading {
                level: 5,
                text: "Five".to_string(),
            },
            blocks::Block::Heading {
                level: 6,
                text: "Six".to_string(),
            },
        ];
        assert_eq!(
            extract_outline(&blocks),
            vec![
                (0, 1, "One".to_string()),
                (2, 2, "Two".to_string()),
                (3, 4, "Four".to_string()),
            ]
        );
    }

    #[test]
    fn fuzzy_match_matches_subsequence_case_insensitively() {
        assert!(fuzzy_match("", "Anything"));
        assert!(fuzzy_match("   ", "Anything"));
        assert!(fuzzy_match("nt", "New Note"));
        assert!(fuzzy_match("NN", "new note"));
        assert!(fuzzy_match("brk", "BedRock"));
        assert!(!fuzzy_match("tvv", "BedRock"));
        assert!(!fuzzy_match("xyz", "BedRock"));
    }

    #[test]
    fn bookmarks_roundtrip_and_toggle() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let note = root.join("Projects.md");
        vault::write_note(&note, "# Projects\n").expect("write note");

        let mut app = test_app("# Projects\n");
        app.vault_root = root.clone();
        app.notes = vec![note.clone()];
        app.selected_note = Some(note);

        let _ = update(&mut app, Message::ToggleBookmark);
        assert_eq!(app.bookmarks, vec!["projects.md".to_string()]);
        assert_eq!(load_bookmarks(&root), vec!["projects.md".to_string()]);

        let _ = update(&mut app, Message::ToggleBookmark);
        assert!(app.bookmarks.is_empty());
        assert!(load_bookmarks(&root).is_empty());
    }

    #[test]
    fn ctrl_p_opens_the_search_and_escape_closes_the_popup() {
        let ev = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character("p".into()),
            modified_key: iced::keyboard::Key::Character("p".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyP),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::CTRL,
            text: None,
            repeat: false,
        });
        assert!(matches!(
            handle_event(ev, iced::event::Status::Ignored, iced::window::Id::unique()),
            Some(Message::FocusSearch)
        ));

        let mut app = test_app("# Note\n");
        app.sidebar_open = false;
        app.settings_open = true;
        let _ = update(&mut app, Message::FocusSearch);
        assert!(app.sidebar_open && !app.settings_open);
        assert_eq!(app.sidebar_tab, SidebarTab::Search);

        let _ = update(&mut app, Message::OpenTemplatesPalette);
        assert!(app.palette_open);
        app.palette_query = "abc".to_string();
        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.palette_open);
        assert!(app.palette_query.is_empty());
    }

    #[test]
    fn prefs_roundtrip_all_settings_and_corrupt_fallback() {
        let custom = AppPrefs {
            font_choice: FontChoice::Serif,
            font_size: 19,
            readable_line_length: false,
            column_width: 920,
            line_height: 1.65,
            show_formatting_bar: true,
            theme_preset: theme::ThemePreset::ObsidianDark,
            feat_backlinks: true,
            feat_board: false,
            feat_daily_notes: true,
            feat_snapshots: false,
            feat_templates: true,
            ..AppPrefs::default()
        };
        let raw = serialize_app_prefs(&custom);
        assert!(raw.contains("theme=obsidian_dark\n"));
        assert_eq!(parse_app_prefs(&raw), custom);

        let fallback = parse_app_prefs(
            "garbage\nfont=comic\nsize=999\nreadable_line_length=maybe\ncolumn_width=812\nline_height=2.2\nshow_formatting_bar=nope\ntheme=unknown\n",
        );
        assert_eq!(fallback.font_choice, FontChoice::Sans);
        assert_eq!(fallback.font_size, MAX_FONT_SIZE);
        assert!(fallback.readable_line_length);
        assert_eq!(fallback.column_width, 720);
        assert!((fallback.line_height - 1.5).abs() < 0.001);
        assert!(!fallback.show_formatting_bar);
        assert_eq!(fallback.theme_preset, theme::ThemePreset::VercelBlack);
        assert_eq!(parse_app_prefs(""), AppPrefs::default());
    }

    #[test]
    fn settings_opens_and_escape_closes() {
        let ev = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character(",".into()),
            modified_key: iced::keyboard::Key::Character(",".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Comma),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::CTRL,
            text: None,
            repeat: false,
        });
        assert!(matches!(
            handle_event(ev, iced::event::Status::Ignored, iced::window::Id::unique()),
            Some(Message::ToggleSettings)
        ));

        let mut app = test_app("# Note\n");
        assert!(!app.settings_open);
        assert_eq!(app.settings_tab, settings::SettingsTab::Appearance);

        let _ = update(&mut app, Message::ToggleSettings);
        assert!(app.settings_open);

        let _ = update(&mut app, Message::SetSettingsTab(settings::SettingsTab::AiMcp));
        assert_eq!(app.settings_tab, settings::SettingsTab::AiMcp);

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.settings_open);
    }

    #[test]
    fn core_features_prefs_roundtrip_and_default_true() {
        let def = AppPrefs::default();
        assert!(def.feat_backlinks);
        assert!(def.feat_board);
        assert!(def.feat_daily_notes);
        assert!(def.feat_snapshots);
        assert!(def.feat_templates);

        let custom = AppPrefs {
            feat_backlinks: false,
            feat_board: false,
            feat_daily_notes: true,
            feat_snapshots: false,
            feat_templates: true,
            ..AppPrefs::default()
        };
        let raw = serialize_app_prefs(&custom);
        assert!(raw.contains("feat_backlinks=false\n"));
        assert!(raw.contains("feat_board=false\n"));
        assert!(raw.contains("feat_daily_notes=true\n"));
        assert!(raw.contains("feat_snapshots=false\n"));
        assert!(raw.contains("feat_templates=true\n"));
        assert_eq!(parse_app_prefs(&raw), custom);

        let fallback = parse_app_prefs(
            "feat_backlinks=nope\nfeat_board=maybe\nfeat_daily_notes=1\nfeat_snapshots=\nfeat_templates=yes\n",
        );
        assert!(fallback.feat_backlinks);
        assert!(fallback.feat_board);
        assert!(fallback.feat_daily_notes);
        assert!(fallback.feat_snapshots);
        assert!(fallback.feat_templates);
    }

    #[test]
    fn escape_closes_settings_and_clears_query() {
        let mut app = test_app("# Note\n");
        let _ = update(&mut app, Message::ToggleSettings);
        assert!(app.settings_open);

        let _ = update(&mut app, Message::SettingsSearchChanged("graph".to_string()));
        assert_eq!(app.settings_query, "graph");

        let _ = update(&mut app, Message::SetSettingsTab(settings::SettingsTab::Advanced));
        assert_eq!(app.settings_tab, settings::SettingsTab::Advanced);
        assert!(app.settings_query.is_empty());

        let _ = update(&mut app, Message::SettingsSearchChanged("font".to_string()));
        assert_eq!(app.settings_query, "font");

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.settings_open);
        assert!(app.settings_query.is_empty());
    }

    #[test]
    fn tree_entries_merge_assets_preserve_kind_and_respect_collapsed() {
        let root = Path::new("vault");
        let notes = vec![
            root.join("notes").join("Beta.md"),
            root.join("Alpha.md"),
        ];
        let assets = vec![
            (root.join("media").join("diagram.png"), vault::AssetKind::Picture),
            (root.join("notes").join("schema.base"), vault::AssetKind::Base),
            (root.join("cover.PNG"), vault::AssetKind::Picture),
        ];

        let expanded = build_tree_entries(root, &notes, &assets, &[], &HashSet::new());
        let labels: Vec<String> = expanded
            .iter()
            .map(|e| match e {
                TreeEntry::Dir { name, depth, collapsed, .. } => {
                    format!("D:{depth}:{collapsed}:{name}")
                }
                TreeEntry::Note { label, depth, .. } => format!("N:{depth}:{label}"),
                TreeEntry::Asset { name, kind, depth, .. } => {
                    format!("A:{depth}:{kind:?}:{name}")
                }
            })
            .collect();
        assert_eq!(
            labels,
            vec![
                "D:0:false:media",
                "A:1:Picture:diagram.png",
                "D:0:false:notes",
                "N:1:Beta",
                "A:1:Base:schema.base",
                "N:0:Alpha",
                "A:0:Picture:cover.PNG",
            ]
        );

        let mut collapsed_set = HashSet::new();
        collapsed_set.insert(root.join("notes"));
        let collapsed = build_tree_entries(root, &notes, &assets, &[], &collapsed_set);
        assert!(!collapsed.iter().any(|e| matches!(
            e,
            TreeEntry::Asset { name, .. } if name == "schema.base"
        )));
        assert!(collapsed.iter().any(|e| matches!(
            e,
            TreeEntry::Asset { name, kind: vault::AssetKind::Picture, .. } if name == "diagram.png"
        )));
    }

    #[test]
    fn sidebar_tabs_creating_folder_and_escape_dismissal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app("# Note\n");
        app.vault_root = dir.path().to_path_buf();
        app.sidebar_open = false;

        let _ = update(&mut app, Message::SetSidebarTab(SidebarTab::Search));
        assert!(app.sidebar_open);
        assert_eq!(app.sidebar_tab, SidebarTab::Search);

        let _ = update(&mut app, Message::SetSidebarTab(SidebarTab::Bookmarks));
        assert_eq!(app.sidebar_tab, SidebarTab::Bookmarks);

        let _ = update(&mut app, Message::ToggleSidebar);
        assert!(!app.sidebar_open);

        let _ = update(&mut app, Message::ToggleCreateFolder);
        assert!(app.sidebar_open);
        assert_eq!(app.sidebar_tab, SidebarTab::Files);
        assert!(app.creating_folder);

        let _ = update(&mut app, Message::NewFolderInputChanged("Drafts".to_string()));
        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.creating_folder);
        assert!(app.new_folder_input.is_empty());

        let _ = update(&mut app, Message::ToggleCreateFolder);
        let _ = update(&mut app, Message::NewFolderInputChanged("projects/sub".to_string()));
        let _ = update(&mut app, Message::SubmitNewFolder);
        assert!(!app.creating_folder);
        assert!(app.new_folder_input.is_empty());
        assert!(dir.path().join("projects").join("sub").is_dir());

        app.notes = vec![dir.path().join("projects").join("sub").join("A.md")];
        let _ = update(&mut app, Message::CollapseAllFolders);
        assert!(app.collapsed_dirs.contains(&dir.path().join("projects")));
        assert!(app.collapsed_dirs.contains(&dir.path().join("projects").join("sub")));
    }

    #[test]
    fn tabs_dedupe_duplicate_note_and_focus_existing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        vault::write_note(&a, "# A\n").expect("write A");

        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone()];

        let _ = update(&mut app, Message::SelectNote(a.clone()));
        assert_eq!(app.open_tabs.len(), 1);
        assert_eq!(app.active_tab, 0);

        let _ = update(&mut app, Message::SelectNote(a.clone()));
        assert_eq!(app.open_tabs.len(), 1);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.selected_note.as_ref(), Some(&a));
    }

    #[test]
    fn tabs_close_adjusts_active_index_cleanly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        let b = dir.path().join("B.md");
        let c = dir.path().join("C.md");
        vault::write_note(&a, "# A\n").expect("write A");
        vault::write_note(&b, "# B\n").expect("write B");
        vault::write_note(&c, "# C\n").expect("write C");

        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone(), b.clone(), c.clone()];

        let _ = update(&mut app, Message::SelectNote(a.clone()));
        let _ = update(&mut app, Message::SelectNote(b.clone()));
        let _ = update(&mut app, Message::SelectNote(c.clone()));
        assert_eq!(app.open_tabs, vec![a.clone(), b.clone(), c.clone()]);
        assert_eq!(app.active_tab, 2);

        // Close before active: active_tab shifts down, C stays selected
        let _ = update(&mut app, Message::CloseTab(0));
        assert_eq!(app.open_tabs, vec![b.clone(), c.clone()]);
        assert_eq!(app.active_tab, 1);
        assert_eq!(app.selected_note.as_ref(), Some(&c));

        // Close active last tab: selects B at index 0
        let _ = update(&mut app, Message::CloseActiveTab);
        assert_eq!(app.open_tabs, vec![b.clone()]);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.selected_note.as_ref(), Some(&b));

        // Close sole tab: clears selected_note safely
        let _ = update(&mut app, Message::CloseTab(0));
        assert!(app.open_tabs.is_empty());
        assert_eq!(app.active_tab, 0);
        assert!(app.selected_note.is_none());
    }

    #[test]
    fn rename_replaces_old_path_in_tabs_and_history() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = dir.path().join("Old.md");
        vault::write_note(&old, "# Old\n").expect("write Old");

        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![old.clone()];
        let _ = update(&mut app, Message::SelectNote(old.clone()));

        let _ = update(&mut app, Message::StartRename);
        let _ = update(&mut app, Message::RenameInputChanged("New".to_string()));
        let _ = update(&mut app, Message::ConfirmRename);

        let expected = dir.path().join("New.md");
        assert_eq!(app.open_tabs, vec![expected.clone()]);
        assert_eq!(app.nav_history, vec![expected.clone()]);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.nav_history_idx, 0);
    }

    #[test]
    fn delete_and_watcher_removed_sync_tabs_and_history_without_oob() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        let b = dir.path().join("B.md");
        vault::write_note(&a, "# A\n").expect("write A");
        vault::write_note(&b, "# B\n").expect("write B");

        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone(), b.clone()];
        let _ = update(&mut app, Message::SelectNote(a.clone()));
        let _ = update(&mut app, Message::SelectNote(b.clone()));
        assert_eq!(app.open_tabs.len(), 2);
        assert_eq!(app.nav_history.len(), 2);

        // Delete active note B
        let _ = update(&mut app, Message::RequestDelete);
        let _ = update(&mut app, Message::ConfirmDelete);
        assert_eq!(app.open_tabs, vec![a.clone()]);
        assert_eq!(app.nav_history, vec![a.clone()]);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.nav_history_idx, 0);
        assert!(app.selected_note.is_none());

        // Watcher removes remaining note A
        std::fs::remove_file(&a).expect("remove");
        apply_vault_event(&mut app, vault::VaultEvent::Removed(a));
        assert!(app.open_tabs.is_empty());
        assert!(app.nav_history.is_empty());
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.nav_history_idx, 0);
    }

    #[test]
    fn nav_back_forward_bounds_and_truncates_on_new_branch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("A.md");
        let b = dir.path().join("B.md");
        let c = dir.path().join("C.md");
        vault::write_note(&a, "# A\n").expect("write A");
        vault::write_note(&b, "# B\n").expect("write B");
        vault::write_note(&c, "# C\n").expect("write C");

        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![a.clone(), b.clone(), c.clone()];

        let _ = update(&mut app, Message::SelectNote(a.clone()));
        let _ = update(&mut app, Message::SelectNote(b.clone()));
        assert_eq!(app.nav_history, vec![a.clone(), b.clone()]);
        assert_eq!(app.nav_history_idx, 1);

        // Forward at tip is a no-op
        let _ = update(&mut app, Message::NavForward);
        assert_eq!(app.nav_history_idx, 1);
        assert_eq!(app.selected_note.as_ref(), Some(&b));

        // Back to A
        let _ = update(&mut app, Message::NavBack);
        assert_eq!(app.nav_history_idx, 0);
        assert_eq!(app.selected_note.as_ref(), Some(&a));

        // Back at start is a no-op
        let _ = update(&mut app, Message::NavBack);
        assert_eq!(app.nav_history_idx, 0);
        assert_eq!(app.selected_note.as_ref(), Some(&a));

        // Opening C from A truncates B branch
        let _ = update(&mut app, Message::SelectNote(c.clone()));
        assert_eq!(app.nav_history, vec![a.clone(), c.clone()]);
        assert_eq!(app.nav_history_idx, 1);
        assert_eq!(app.selected_note.as_ref(), Some(&c));

        // Forward past C is a no-op
        let _ = update(&mut app, Message::NavForward);
        assert_eq!(app.nav_history_idx, 1);
        assert_eq!(app.selected_note.as_ref(), Some(&c));

        // Backlink singular/plural formatter
        assert_eq!(format_backlink_count(0), "0 backlinks");
        assert_eq!(format_backlink_count(1), "1 backlink");
        assert_eq!(format_backlink_count(3), "3 backlinks");

        // Ctrl+W and Ctrl+Tab shortcuts
        let ctrl_w = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character("w".into()),
            modified_key: iced::keyboard::Key::Character("w".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyW),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::CTRL,
            text: None,
            repeat: false,
        });
        assert!(matches!(
            handle_event(ctrl_w, iced::event::Status::Ignored, iced::window::Id::unique()),
            Some(Message::CloseActiveTab)
        ));

        let ctrl_tab = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
            modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Tab),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::CTRL,
            text: None,
            repeat: false,
        });
        assert!(matches!(
            handle_event(ctrl_tab, iced::event::Status::Ignored, iced::window::Id::unique()),
            Some(Message::CycleTab)
        ));
    }

    #[test]
    fn add_file_property_initializes_frontmatter_and_preserves_body() {
        let mut app = test_app("# Title\n\nBody paragraph 1.\nBody paragraph 2.\n");
        app.selected_note = Some(PathBuf::from("vault/Note.md"));
        app.inline_prop_key = "status".to_string();
        app.inline_prop_val = "draft".to_string();
        app.adding_property_inline = true;

        let _ = update(&mut app, Message::AddInlineProperty);
        let text = app.editor.text();
        assert_eq!(
            text,
            "---\nstatus: draft\n---\n# Title\n\nBody paragraph 1.\nBody paragraph 2.\n"
        );
        assert!(!app.adding_property_inline);
        assert!(app.is_dirty);
        assert!(matches!(app.blocks.first(), Some(blocks::Block::Frontmatter(_))));

        let _ = update(&mut app, Message::Undo);
        assert_eq!(
            app.editor.text(),
            "# Title\n\nBody paragraph 1.\nBody paragraph 2.\n"
        );
    }

    #[test]
    fn remove_tag_pill_updates_frontmatter_and_pushes_undo() {
        let mut app = test_app("---\ntags: [rust, iced, notes]\n---\n# Hello\n");
        app.selected_note = Some(PathBuf::from("vault/Tags.md"));

        let _ = update(&mut app, Message::RemoveTagPill("iced".to_string()));
        assert_eq!(app.editor.text(), "---\ntags: [rust, notes]\n---\n# Hello\n");
        assert!(app.is_dirty);

        let _ = update(&mut app, Message::Undo);
        assert_eq!(
            app.editor.text(),
            "---\ntags: [rust, iced, notes]\n---\n# Hello\n"
        );
    }

    /// The lines that differ between two texts of the same length.
    fn changed_lines(before: &str, after: &str) -> Vec<(String, String)> {
        assert_eq!(before.matches('\n').count(), after.matches('\n').count(), "{after}");
        before
            .split('\n')
            .zip(after.split('\n'))
            .filter(|(a, b)| a != b)
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn an_edit_changes_only_its_own_line() {
        let body = "- [ ] tick\n\n````md\n```js\nlet a;\n```\n````\n* star\n~~~\n```\n~~~\n> [!faq]- T\n> a\n  ```lua\n  x\n  ```\n \nend";
        let with_end = format!("{body}\n");
        for md in [body.to_string(), with_end.clone(), with_end.replace('\n', "\r\n")] {
            let mut app = test_app(&md);
            app.selected_note = Some(PathBuf::from("vault/N.md"));
            let _ = update(&mut app, Message::ToggleBlockCheck(0));
            let changed = changed_lines(&md, &app.editor.text());
            assert_eq!(changed.len(), 1, "{changed:?}");
            assert!(changed[0].1.starts_with("- [x] tick"));
            let _ = update(&mut app, Message::ToggleBlockCheck(0));
            assert_eq!(app.editor.text(), md);

            let _ = update(&mut app, Message::SetPropertyValue("status".into(), "a: b".into()));
            let text = app.editor.text();
            assert!(text.ends_with(&md), "{text}");
            assert!(text.contains("status: \"a: b\""));
            if md.contains("\r\n") {
                assert_eq!(text.matches("\r\n").count(), text.matches('\n').count());
            }
        }
    }

    #[test]
    fn changes_from_elsewhere_come_together_with_unsaved_ones() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("N.md");
        vault::write_note(&path, "one\ntwo\nthree\n").expect("note");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![path.clone()];
        open_note_in_tab(&mut app, path.clone(), true);
        let elsewhere = |app: &mut App, here: &str, there: &str| {
            replace_text(app, here);
            mark_dirty(app);
            vault::write_note(&path, there).expect("elsewhere");
            apply_vault_event(app, vault::VaultEvent::Modified(path.clone()));
            app.editor.text()
        };
        assert_eq!(elsewhere(&mut app, "ONE\ntwo\nthree\n", "one\ntwo\nthree\nfour\n"), "ONE\ntwo\nthree\nfour\n");
        assert!(app.is_dirty && app.notes.len() == 1);
        // The next one starts from what is on the disk now.
        assert_eq!(elsewhere(&mut app, "mine\ntwo\nthree\nfour\n", "yours\ntwo\nthree\nfour\n"), "mine\ntwo\nthree\nfour\n");
        assert_eq!(app.notes.len(), 2);
        let copy = app.notes.iter().find(|note| note.to_string_lossy().contains("conflict")).expect("copy");
        assert_eq!(std::fs::read_to_string(copy).expect("read"), "yours\ntwo\nthree\nfour\n");

        restore_text(&mut app, "old\n", "Restored");
        assert_eq!(std::fs::read_to_string(dir.path().join("N.md")).expect("read"), "old\n");
        assert!(snapshots::list_snapshots(dir.path(), &dir.path().join("N.md")).is_ok_and(|list| !list.is_empty()));
    }

    #[test]
    fn wrong_words_are_replaced_from_the_menu() {
        if spell::suggestions("recieve").is_empty() {
            return;
        }
        let mut app = test_app("I recieve it\n");
        app.selected_note = Some(PathBuf::from("x.md"));
        let _ = update(&mut app, Message::EditBlock(0));
        app.block_code_editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: 0, column: 4 },
            selection: None,
        });
        let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
        let better = app.context_menu.spelling.clone().map(|(_, better)| better).unwrap_or_default();
        let at = better.iter().position(|word| word == "receive").expect("suggested");
        let _ = update(&mut app, Message::ContextMenuAction(context_menu::ContextAction::Spelling(at)));
        assert_eq!(block_editor_text(&app), "I receive it");
    }

    #[test]
    fn links_lead_to_headings_and_make_missing_notes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let (one, two) = (root.join("One.md"), root.join("Two.md"));
        vault::write_note(&one, "[[Two#Part B]] [[New Idea]] [[Ideas/Deep One|x]] [[p.png]]\n\n## Here\n").expect("one");
        vault::write_note(&two, "# Two\n\n## Part A\n\n## Part B\n\ntext ^id\n").expect("two");
        let mut app = test_app("");
        app.vault_root = root.clone();
        app.notes = vec![one.clone(), two.clone()];
        let mut open = |target: &str| {
            open_note_in_tab(&mut app, one.clone(), true);
            app.status.clear();
            let _ = update(&mut app, Message::OpenWikilink(target.to_string()));
            (app.selected_note.clone().expect("note"), app.extra.found_block, app.status.clone())
        };
        assert_eq!(open("two#part b"), (two.clone(), Some(4), String::new()));
        assert_eq!(open("two#^id").1, Some(6));
        assert!(open("two#gone").2.contains("is not in this note"));
        assert_eq!(open("#here"), (one.clone(), Some(2), String::new()));
        assert_eq!(open("new idea").0, root.join("New Idea.md"));
        assert_eq!(open("ideas/deep one").0, root.join("Ideas").join("Deep One.md"));
        assert_eq!(open("p.png"), (one.clone(), None, "Not a note: p.png".into()));
        assert!(!root.join("p.png.md").exists());
        assert_eq!(std::fs::read_to_string(root.join("New Idea.md")).expect("new"), "# New Idea\n");
        // Tabs come back in the order they were closed.
        let tabs = app.open_tabs.clone();
        let _ = update(&mut app, Message::CloseTab(tabs.len() - 1));
        let _ = update(&mut app, Message::CloseTab(0));
        let _ = update(&mut app, Message::ReopenTab);
        assert_eq!(app.selected_note, Some(tabs[0].clone()));
        let _ = update(&mut app, Message::ReopenTab);
        assert_eq!(app.selected_note.as_ref(), tabs.last());
        assert_eq!(app.open_tabs.len(), tabs.len());
        let _ = update(&mut app, Message::ReopenTab);
    }

    #[test]
    fn previews_folds_and_dragging() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let (one, two) = (root.join("One.md"), root.join("sub").join("Two.md"));
        vault::write_note(&one, "# A\n[[Two]]\n# B\nend\n").expect("one");
        vault::write_note(&two, "# Two\ntext\n").expect("two");
        let mut app = test_app("");
        app.vault_root = root.clone();
        app.notes = vec![one.clone(), two.clone()];
        folders::rescan(&mut app);
        open_note_in_tab(&mut app, one.clone(), true);

        let _ = update(&mut app, Message::Preview(previews::Event::Rest("two".into())));
        assert!(app.extra.previews.excerpts["two"].as_ref().is_some_and(|e| e.blocks.len() == 2));
        assert!(previews::view(&app, note_look(&app, theme::current())).is_some());
        // From the link into the window, and out of it.
        for (event, stays_open) in [
            (previews::Event::Enter, true),
            (previews::Event::Leave, true),
            (previews::Event::Exit, false),
        ] {
            let _ = update(&mut app, Message::Preview(event));
            assert_eq!(app.extra.previews.closes_at.is_none(), stays_open);
        }
        let _ = update(&mut app, Message::Preview(previews::Event::Rest("gone".into())));
        let _ = update(&mut app, Message::DismissTransient);
        assert!(previews::view(&app, note_look(&app, theme::current())).is_none());

        let _ = update(&mut app, Message::ToggleFold(0));
        assert_eq!(app.extra.toggled, [0]);
        assert_eq!(blocks::visible_blocks(&app.blocks, &app.extra.toggled), [0, 2, 3]);
        let _ = update(&mut app, Message::EditBlock(1));
        assert!(app.extra.toggled.is_empty(), "the edited line is not hidden");

        let send = |app: &mut App, event| drop(update(app, Message::Drag(event)));
        send(&mut app, DragEvent::Start(one.clone()));
        send(&mut app, DragEvent::Over(root.clone()));
        send(&mut app, DragEvent::Drop);
        assert!(one.exists(), "it is there already");
        send(&mut app, DragEvent::Start(one.clone()));
        send(&mut app, DragEvent::Drop);
        assert!(one.exists() && app.extra.drag.is_none());
        send(&mut app, DragEvent::Start(one.clone()));
        send(&mut app, DragEvent::Over(root.join("sub")));
        send(&mut app, DragEvent::Drop);
        assert!(root.join("sub").join("One.md").exists() && !one.exists());
        send(&mut app, DragEvent::Start(root.join("sub")));
        send(&mut app, DragEvent::Over(root.join("sub")));
        send(&mut app, DragEvent::Drop);
        assert!(root.join("sub").is_dir());
    }

    #[test]
    fn links_open_notes_and_only_show_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let (from, to) = (root.join("a").join("From.md"), root.join("b").join("My note.md"));
        for path in [&from, &to, &root.join("My note.md"), &root.join("b").join("run.bat")] {
            vault::write_note(path, "x\n").expect("file");
        }
        let mut app = test_app("x\n");
        app.vault_root = root.clone();
        app.notes = vec![root.join("My note.md"), from.clone(), to.clone()];
        let mut open = |target: &str| {
            app.selected_note = Some(from.clone());
            app.status.clear();
            let _ = update(&mut app, Message::OpenLink(target.to_string()));
            (app.selected_note.clone().expect("note"), app.status.clone())
        };
        assert_eq!(open("../b/My%20note.md#Part").0, to);
        assert_eq!(open("b/My note").0, to);
        assert_eq!(open("My note.md").0, root.join("My note.md"));
        assert_eq!(open("gone.md").1, "Note not found: gone.md");
        assert_eq!(open("https://a.b/c").1, "Browser: https://a.b/c");
        assert!(open("../b/run.bat").1.starts_with("Explorer: "));
        assert_eq!(open("../b/none.bat").1, "File not found: ../b/none.bat");
        assert!(open("javascript:x").1.starts_with("This kind of link"));
    }

    #[test]
    fn table_cells_are_edited_in_place() {
        let md = "Top\n\n| Name | Note  |\n| ---- | ----- |\n| Ann  | x\\|y  |\n\nend\n";
        let mut app = test_app(md);
        app.selected_note = Some(PathBuf::from("vault/N.md"));
        let typed = |app: &mut App, text: &str| {
            for c in text.chars() {
                let insert = text_editor::Action::Edit(text_editor::Edit::Insert(c));
                let _ = update(app, Message::BlockCodeAction(insert));
            }
        };
        let _ = update(&mut app, Message::EditCell(2, 1, 1));
        assert_eq!(block_editor_text(&app), "x|y");
        typed(&mut app, " z|");
        assert_eq!(block_editor_text(&app), "x|y z|");
        assert_eq!(app.editor.text(), md.replace("x\\|y  |", "x\\|y z\\| |"));

        // Tab from the last cell starts a new row, and undo takes it away again.
        let _ = update(&mut app, Message::MoveCell(table::CellMove::Next));
        assert_eq!(app.extra.cell, (2, 0));
        typed(&mut app, "Bob");
        assert!(app.editor.text().contains("\n| Bob"));
        assert!(app.editor.text().ends_with("|\n\nend\n"));
        let paste = text_editor::Edit::Paste(std::sync::Arc::new("a\nb".to_string()));
        let _ = update(&mut app, Message::BlockCodeAction(text_editor::Action::Edit(paste)));
        assert_eq!(block_editor_text(&app), "Boba b");

        let _ = update(&mut app, Message::ApplyFormat(FormatAction::Bold));
        assert_eq!(block_editor_text(&app), "**Boba b**");
        let _ = update(&mut app, Message::EditTable(table::TableEdit::RemoveRow));
        assert_eq!(app.extra.cell, (1, 0));
        let _ = update(&mut app, Message::Undo);
        assert!(app.editor.text().contains("**Boba b**"));
        while app.history.undo(&app.editor.text()).is_some_and(|text| text != md) {}
        assert!(matches!(app.blocks[2], blocks::Block::Table(_)));
    }

    #[test]
    fn a_new_table_stands_apart_from_the_text_around_it() {
        for (md, target, expected) in [
            ("a\nb\n", 0, "a\n\nT\n\nb\n"),
            ("a\n\nb\n", 1, "a\nT\n\nb\n"),
            ("a\n", 0, "a\n\nT\n"),
        ] {
            let mut app = test_app(md);
            app.selected_note = Some(PathBuf::from("vault/N.md"));
            let _ = insert_table(&mut app, Some(target));
            let expected = expected.replace('T', &table::Table::new().source());
            assert_eq!(app.editor.text(), expected);
            let idx = app.editing_block.expect("the table is open");
            assert!(matches!(app.blocks[idx], blocks::Block::Table(_)));
            assert!(blocks::parse_blocks(&expected).contains(&app.blocks[idx]));
        }
    }

    #[test]
    fn text_typed_below_a_callout_is_kept() {
        let mut app = test_app("> [!tip]- T\n> a\n\nend\n");
        app.selected_note = Some(PathBuf::from("vault/N.md"));
        let _ = update(&mut app, Message::EditBlock(0));
        let end = text_editor::Action::Move(text_editor::Motion::DocumentEnd);
        let _ = update(&mut app, Message::BlockCodeAction(end));
        for edit in [text_editor::Edit::Enter, text_editor::Edit::Insert('x')] {
            let _ = update(&mut app, Message::BlockCodeAction(text_editor::Action::Edit(edit)));
        }
        assert_eq!(app.editor.text(), "> [!tip]- T\n> a\nx\n\nend\n");
        let _ = update(&mut app, Message::CommitBlockEdit);
        assert!(matches!(app.blocks[0], blocks::Block::Callout { .. }));
        assert_eq!(app.blocks[1], blocks::Block::Paragraph("x".to_string()));
    }

    #[test]
    fn spaces_can_be_typed_in_a_property() {
        let mut app = test_app("---\nstatus: in\nlist:\n  - a\nlong: >\n  text\n---\n");
        app.selected_note = Some(PathBuf::from("vault/N.md"));
        for typed in ["in ", "in p"] {
            let _ = update(&mut app, Message::SetPropertyValue("status".into(), typed.into()));
            assert_eq!(app.extra.property_draft.1, typed);
        }
        // Long texts and existing values are not overwritten.
        let _ = update(&mut app, Message::SetPropertyValue("long".into(), "x".into()));
        assert!(!apply_add_property(&mut app, "list", "b"));
        assert_eq!(
            app.editor.text(),
            "---\nstatus: in p\nlist:\n  - a\nlong: >\n  text\n---\n"
        );
    }

    #[test]
    fn opening_note_without_frontmatter_is_non_destructive() {
        let dir = std::env::temp_dir().join(format!(
            "bedrock_props_nondestructive_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp vault");
        let note_path = dir.join("Plain.md");
        let original = "# Plain Note\n\nNo frontmatter here.\n";
        std::fs::write(&note_path, original).expect("write note");

        let mut app = test_app("");
        app.vault_root = dir.clone();
        load_note(&mut app, note_path.clone());

        assert!(!app.is_dirty);
        assert!(app.dirty_since.is_none());
        assert_eq!(app.editor.text(), original);
        assert_eq!(std::fs::read_to_string(&note_path).expect("read note"), original);
        assert_eq!(app.note_date_fallback.len(), 10);
        assert_eq!(app.note_date_fallback.as_bytes()[4], b'-');
        assert_eq!(app.note_date_fallback.as_bytes()[7], b'-');
        assert!(app.history.undo(&original).is_none());

        let _ = update(&mut app, Message::TogglePropsCollapsed);
        assert!(app.props_collapsed);
        assert!(!app.is_dirty);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editing_type_or_adding_tag_initializes_frontmatter_and_marks_dirty() {
        let mut app = test_app("# Spec\n\nBody text.\n");
        let note_path = PathBuf::from("vault/Spec.md");
        app.selected_note = Some(note_path.clone());

        let _ = update(
            &mut app,
            Message::SetPropertyValue("type".to_string(), "spec".to_string()),
        );
        assert_eq!(app.editor.text(), "---\ntype: spec\n---\n# Spec\n\nBody text.\n");
        assert!(app.is_dirty);
        assert!(app.dirty_since.is_some());

        let _ = update(&mut app, Message::InlineTagInputChanged("#Rust".to_string()));
        let _ = update(&mut app, Message::AddInlineTag);
        assert!(app.inline_tag_input.is_empty());
        assert_eq!(
            app.editor.text(),
            "---\ntype: spec\ntags: [rust]\n---\n# Spec\n\nBody text.\n"
        );
        assert_eq!(graph::extract_tags(&app.editor.text()), vec!["rust"]);

        let _ = update(&mut app, Message::Undo);
        assert_eq!(app.editor.text(), "---\ntype: spec\n---\n# Spec\n\nBody text.\n");
        let _ = update(&mut app, Message::Undo);
        assert_eq!(app.editor.text(), "# Spec\n\nBody text.\n");
    }

    #[test]
    fn find_replace_next_and_all_push_undo_snapshots() {
        let mut app = test_app("Alpha beta ALPHA gamma alpha.");
        app.selected_note = Some(PathBuf::from("vault/Find.md"));
        app.find_query = "alpha".to_string();
        app.replace_query = "omega".to_string();

        assert_eq!(count_find_matches(app.editor.as_str(), &app.find_query), 3);
        assert_eq!(find_replace_next(&mut app), 1);
        assert_eq!(app.editor.text(), "omega beta ALPHA gamma alpha.");
        assert_eq!(count_find_matches(app.editor.as_str(), &app.find_query), 2);
        assert_eq!(format_match_count(2), "2 matches");

        let _ = update(&mut app, Message::Undo);
        assert_eq!(app.editor.text(), "Alpha beta ALPHA gamma alpha.");

        assert_eq!(find_replace_all(&mut app), 3);
        assert_eq!(app.editor.text(), "omega beta omega gamma omega.");
        assert_eq!(format_match_count(0), "No matches");

        let _ = update(&mut app, Message::Undo);
        assert_eq!(app.editor.text(), "Alpha beta ALPHA gamma alpha.");
    }

    #[test]
    fn validate_move_target_blocks_escape_and_collision() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let src = root.join("Note.md");
        vault::write_note(&src, "# Note").expect("write src");

        let existing_dir = root.join("archive");
        std::fs::create_dir_all(&existing_dir).expect("mkdir archive");
        vault::write_note(&existing_dir.join("Note.md"), "# Existing").expect("write existing");

        assert!(validate_move_target(root, &src, "..").is_err());
        assert!(validate_move_target(root, &src, "../outside").is_err());
        assert!(validate_move_target(root, &src, "a/../../outside").is_err());
        assert!(validate_move_target(root, &src, "archive").is_err());

        let valid = validate_move_target(root, &src, "projects/2026").expect("valid move");
        assert_eq!(valid, strip_unc_prefix(root).join("projects").join("2026").join("Note.md"));
    }

    #[test]
    fn escape_dismisses_find_moving_snapshots_and_inline_prop() {
        let mut app = test_app("# Note\n");
        app.find_open = true;
        app.moving_note = true;
        app.move_target_input = "sub".to_string();
        app.snapshots_open = true;
        app.adding_property_inline = true;
        app.inline_prop_key = "k".to_string();
        app.inline_prop_val = "v".to_string();

        let ctrl_f = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character("f".into()),
            modified_key: iced::keyboard::Key::Character("f".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyF),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::CTRL,
            text: None,
            repeat: false,
        });
        assert!(matches!(
            handle_event(ctrl_f, iced::event::Status::Ignored, iced::window::Id::unique()),
            Some(Message::OpenFindReplace)
        ));

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.find_open);
        assert!(!app.moving_note);
        assert!(app.move_target_input.is_empty());
        assert!(!app.snapshots_open);
        assert!(!app.adding_property_inline);
        assert!(app.inline_prop_key.is_empty());
        assert!(app.inline_prop_val.is_empty());
    }

    #[test]
    fn parent_folder_subtitle_formats_nested_single_and_root() {
        let root = Path::new("C:/vault");
        assert_eq!(
            parent_folder_subtitle(root, Path::new("C:/vault/03-AI-SYSTEMS/Skills/Claude Skills.md")),
            "03-AI-SYSTEMS/Skills"
        );
        assert_eq!(
            parent_folder_subtitle(root, Path::new("C:/vault/Projects/Plan.md")),
            "Projects"
        );
        assert_eq!(
            parent_folder_subtitle(root, Path::new("C:/vault/Welcome.md")),
            ""
        );
    }

    #[test]
    fn inspector_tab_switches_via_message() {
        let mut app = test_app("# Note\n");
        assert!(!app.inspector_open);
        assert_eq!(app.inspector_tab, InspectorTab::Backlinks);

        let _ = update(&mut app, Message::SetInspectorTab(InspectorTab::Links));
        assert_eq!(app.inspector_tab, InspectorTab::Links);

        let _ = update(&mut app, Message::SetInspectorTab(InspectorTab::Tags));
        assert_eq!(app.inspector_tab, InspectorTab::Tags);

        let _ = update(&mut app, Message::SetInspectorTab(InspectorTab::Properties));
        assert_eq!(app.inspector_tab, InspectorTab::Properties);

        let _ = update(&mut app, Message::SetInspectorTab(InspectorTab::Outline));
        assert_eq!(app.inspector_tab, InspectorTab::Outline);

        let _ = update(&mut app, Message::SetInspectorTab(InspectorTab::Backlinks));
        assert_eq!(app.inspector_tab, InspectorTab::Backlinks);
    }

    #[test]
    fn format_with_commas_formats_thousands_groups() {
        assert_eq!(format_with_commas(0), "0");
        assert_eq!(format_with_commas(999), "999");
        assert_eq!(format_with_commas(1391), "1,391");
        assert_eq!(format_with_commas(1234567), "1,234,567");
        assert_eq!(format_char_count(1391), "1,391 characters");
        assert_eq!(format_word_count(1200), "1,200 words");
    }

    #[test]
    fn find_unlinked_mentions_excludes_self_and_linked_and_respects_limit() {
        let dir = std::env::temp_dir().join(format!(
            "bedrock_unlinked_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp vault");

        let target = dir.join("Project Alpha.md");
        let linked = dir.join("Linked.md");
        let mention_a = dir.join("MentionA.md");
        let mention_b = dir.join("MentionB.md");
        let unrelated = dir.join("Unrelated.md");

        std::fs::write(&target, "# Project Alpha\nSelf mention of Project Alpha.\n").unwrap();
        std::fs::write(&linked, "Links to [[Project Alpha]] and mentions project alpha.\n").unwrap();
        std::fs::write(&mention_a, "Discussing project alpha architecture today.\n").unwrap();
        std::fs::write(&mention_b, "Follow-up on PROJECT ALPHA timeline.\n").unwrap();
        std::fs::write(&unrelated, "Nothing relevant here.\n").unwrap();

        let notes = vec![
            target.clone(),
            linked.clone(),
            mention_a.clone(),
            mention_b.clone(),
            unrelated,
        ];
        let linked_paths = vec![linked];

        let found_all = find_unlinked_mentions(&dir, &target, &notes, &linked_paths, 50);
        assert_eq!(found_all.len(), 2);
        assert_eq!(found_all[0].0, mention_a);
        assert!(found_all[0].1.to_lowercase().contains("project alpha"));
        assert_eq!(found_all[1].0, mention_b);

        let found_limited = find_unlinked_mentions(&dir, &target, &notes, &linked_paths, 1);
        assert_eq!(found_limited.len(), 1);
        assert_eq!(found_limited[0].0, mention_a);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspector_sub_toolbar_toggles_update_state() {
        let mut app = test_app("# Note\n");
        assert!(!app.inspector_show_context);
        assert!(app.inspector_expand_all);
        assert!(app.linked_expanded);
        assert!(app.unlinked_expanded);
        assert!(!app.inspector_sort_desc);
        assert!(!app.inspector_filter_open);

        let _ = update(&mut app, Message::ToggleInspectorShowContext);
        assert!(app.inspector_show_context);
        let _ = update(&mut app, Message::ToggleInspectorShowContext);
        assert!(!app.inspector_show_context);

        let _ = update(&mut app, Message::ToggleInspectorExpandAll);
        assert!(!app.inspector_expand_all);
        assert!(!app.linked_expanded);
        assert!(!app.unlinked_expanded);
        let _ = update(&mut app, Message::ToggleInspectorExpandAll);
        assert!(app.inspector_expand_all);
        assert!(app.linked_expanded);
        assert!(app.unlinked_expanded);

        let _ = update(&mut app, Message::ToggleInspectorSortDesc);
        assert!(app.inspector_sort_desc);

        let _ = update(&mut app, Message::ToggleInspectorFilter);
        assert!(app.inspector_filter_open);
        let _ = update(&mut app, Message::InspectorFilterChanged("alpha".to_string()));
        assert_eq!(app.inspector_filter, "alpha");
        let _ = update(&mut app, Message::ToggleInspectorFilter);
        assert!(!app.inspector_filter_open);
        assert!(app.inspector_filter.is_empty());
    }

    #[test]
    fn left_and_right_sidebar_collapse_independently() {
        let mut app = test_app("# Note\n");
        assert!(app.sidebar_open);
        assert!(!app.inspector_open);

        let _ = update(&mut app, Message::ToggleSidebar);
        assert!(!app.sidebar_open);
        assert!(!app.inspector_open);

        let _ = update(&mut app, Message::ToggleInspector);
        assert!(!app.sidebar_open);
        assert!(app.inspector_open);

        let _ = update(&mut app, Message::ToggleSidebar);
        assert!(app.sidebar_open);
        assert!(app.inspector_open);

        let _ = update(&mut app, Message::ToggleInspector);
        assert!(app.sidebar_open);
        assert!(!app.inspector_open);

        let _ = update(&mut app, Message::OpenBacklinksInspector);
        assert!(app.inspector_open);
        assert_eq!(app.inspector_tab, InspectorTab::Backlinks);
    }

    #[test]
    fn sidebar_and_inspector_top_bar_transitions_preserve_tabs_and_styles() {
        let mut app = test_app("# Note\n");
        let p = theme::palette(app.theme_preset);
        let th = theme::build_theme(app.theme_preset);

        let active_style = sidebar_top_tab_button(true)(&th, button::Status::Active);
        assert_eq!(active_style.background, Some(Background::Color(p.active)));
        assert_eq!(active_style.text_color, p.accent);
        assert_eq!(active_style.border.width, 0.0);
        assert_eq!(
            active_style.border.radius,
            iced::border::Radius::from(theme::RADIUS_MD)
        );

        let inactive_style = sidebar_top_tab_button(false)(&th, button::Status::Active);
        assert_eq!(inactive_style.background, None);
        assert_eq!(inactive_style.text_color, p.text_muted);

        for tab in [SidebarTab::Files, SidebarTab::Search, SidebarTab::Categories, SidebarTab::Tags, SidebarTab::Bookmarks] {
            let _ = update(&mut app, Message::SetSidebarTab(tab));
            assert!(app.sidebar_open);
            assert_eq!(app.sidebar_tab, tab);
            let _ = view(&app);
        }

        let _ = update(&mut app, Message::ToggleSidebar);
        assert!(!app.sidebar_open);
        let _ = view(&app);

        let _ = update(&mut app, Message::ToggleInspector);
        assert!(app.inspector_open);
        for tab in [
            InspectorTab::Backlinks,
            InspectorTab::Links,
            InspectorTab::Tags,
            InspectorTab::Properties,
            InspectorTab::Outline,
        ] {
            let _ = update(&mut app, Message::SetInspectorTab(tab));
            assert_eq!(app.inspector_tab, tab);
            let _ = view(&app);
        }

        // Collapse left back open with inspector open, then hide ribbon.
        let _ = update(&mut app, Message::ToggleSidebar);
        assert!(app.sidebar_open && app.inspector_open);
        let _ = view(&app);

        let _ = update(&mut app, Message::ToggleRibbonHidden);
        assert!(app.ribbon_hidden);
        let _ = view(&app);

        // Collapse inspector back down while sidebar stays on last chosen tab.
        let _ = update(&mut app, Message::ToggleInspector);
        assert!(!app.inspector_open);
        assert_eq!(app.sidebar_tab, SidebarTab::Bookmarks);
        let _ = view(&app);
    }

    #[test]
    fn clamp_popup_pos_keeps_popup_inside_window_bounds() {
        let win = Size::new(800.0, 600.0);
        assert_eq!(
            clamp_popup_pos(Point::new(100.0, 120.0), 200.0, 180.0, win),
            Point::new(100.0, 120.0)
        );
        assert_eq!(
            clamp_popup_pos(Point::new(790.0, 590.0), 200.0, 180.0, win),
            Point::new(596.0, 416.0)
        );
        assert_eq!(
            clamp_popup_pos(Point::new(-50.0, -20.0), 200.0, 180.0, win),
            Point::new(4.0, 4.0)
        );
        assert_eq!(
            clamp_popup_pos(Point::new(100.0, 100.0), 300.0, 300.0, Size::new(100.0, 100.0)),
            Point::new(4.0, 4.0)
        );
    }

    #[test]
    fn ribbon_prefs_roundtrip_and_defaults() {
        let def = AppPrefs::default();
        assert!(!def.ribbon_hidden);
        assert!(def.ribbon_show_board);
        assert!(def.ribbon_show_daily);
        assert!(!def.ribbon_show_templates);

        let custom = AppPrefs {
            ribbon_hidden: true,
            ribbon_show_board: false,
            ribbon_show_daily: false,
            ribbon_show_templates: true,
            ..AppPrefs::default()
        };
        let raw = serialize_app_prefs(&custom);
        assert!(raw.contains("ribbon_hidden=true\n"));
        assert!(raw.contains("ribbon_show_templates=true\n"));
        assert_eq!(parse_app_prefs(&raw), custom);

        let fallback = parse_app_prefs(
            "ribbon_hidden=nope\nribbon_show_board=maybe\nribbon_show_templates=1\n",
        );
        assert!(!fallback.ribbon_hidden);
        assert!(!fallback.ribbon_show_templates);
    }

    #[test]
    fn open_ribbon_menu_and_escape_dismisses() {
        let mut app = test_app("# Note\n");
        let _ = update(&mut app, Message::CursorMoved(Point::new(24.0, 180.0)));
        let _ = update(&mut app, Message::OpenRibbonMenu);
        assert!(app.ribbon_menu_open);
        assert_eq!(app.ribbon_menu_pos, Point::new(24.0, 180.0));

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.ribbon_menu_open);

        let ctrl_shift_b = Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character("b".into()),
            modified_key: iced::keyboard::Key::Character("B".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyB),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::CTRL | iced::keyboard::Modifiers::SHIFT,
            text: None,
            repeat: false,
        });
        assert!(matches!(
            handle_event(
                ctrl_shift_b,
                iced::event::Status::Ignored,
                iced::window::Id::unique()
            ),
            Some(Message::ToggleRibbonHidden)
        ));
    }

    #[test]
    fn settings_modal_noop_and_toggle_switches() {
        let mut app = test_app("# Note\n");
        let _ = update(&mut app, Message::ToggleSettings);
        let _ = update(&mut app, Message::SettingsSearchChanged("graph".to_string()));
        assert!(app.settings_open);
        assert_eq!(app.settings_query, "graph");

        // Noop leaves modal and query untouched (absorbs clicks inside modal card).
        let _ = update(&mut app, Message::Noop);
        assert!(app.settings_open);
        assert_eq!(app.settings_query, "graph");

        // ToggleSettings closes modal and clears query.
        let _ = update(&mut app, Message::ToggleSettings);
        assert!(!app.settings_open);
        assert!(app.settings_query.is_empty());

        // Escape closes Settings first without dismissing underlying transient state.
        app.menu_open = true;
        let _ = update(&mut app, Message::ToggleSettings);
        let _ = update(&mut app, Message::SettingsSearchChanged("font".to_string()));
        app.menu_open = true;
        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.settings_open);
        assert!(app.settings_query.is_empty());
        assert!(app.menu_open);

        // Boolean setting toggles flip expected fields.
        let orig_rll = app.readable_line_length;
        let _ = update(&mut app, Message::ToggleReadableLineLength);
        assert_eq!(app.readable_line_length, !orig_rll);

        let orig_fb = app.show_formatting_bar;
        let _ = update(&mut app, Message::ToggleFormattingBar);
        assert_eq!(app.show_formatting_bar, !orig_fb);

        let orig_features = [
            app.feat_backlinks,
            app.feat_board,
            app.feat_daily_notes,
            app.feat_snapshots,
            app.feat_templates,
        ];
        for feat in [
            CoreFeature::Backlinks,
            CoreFeature::Board,
            CoreFeature::DailyNotes,
            CoreFeature::Snapshots,
            CoreFeature::Templates,
        ] {
            let _ = update(&mut app, Message::ToggleCoreFeature(feat));
        }
        assert_eq!(app.feat_backlinks, !orig_features[0]);
        assert_eq!(app.feat_board, !orig_features[1]);
        assert_eq!(app.feat_daily_notes, !orig_features[2]);
        assert_eq!(app.feat_snapshots, !orig_features[3]);
        assert_eq!(app.feat_templates, !orig_features[4]);
    }

    #[test]
    fn context_menu_submenu_toggle_and_escape_dismisses() {
        let mut app = test_app("hello world");
        app.cursor_pos = Point::new(140.0, 220.0);

        let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
        assert!(app.context_menu.open);
        assert_eq!(app.context_menu.pos, Point::new(140.0, 220.0));
        assert_eq!(app.context_menu.target_block, Some(0));
        assert_eq!(app.context_menu.submenu, None);

        let _ = update(
            &mut app,
            Message::SetContextSubmenu(Some(context_menu::ContextSubmenu::Format)),
        );
        assert_eq!(
            app.context_menu.submenu,
            Some(context_menu::ContextSubmenu::Format)
        );

        let _ = update(
            &mut app,
            Message::SetContextSubmenu(Some(context_menu::ContextSubmenu::Paragraph)),
        );
        assert_eq!(
            app.context_menu.submenu,
            Some(context_menu::ContextSubmenu::Paragraph)
        );

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.context_menu.open);
        assert_eq!(app.context_menu.submenu, None);
        assert_eq!(app.context_menu.target_block, None);
    }

    #[test]
    fn context_menu_format_actions_push_undo_and_wrap_block() {
        let cases = [
            (context_menu::ContextAction::FormatBold, "**hello**"),
            (context_menu::ContextAction::FormatItalic, "*hello*"),
            (context_menu::ContextAction::FormatStrike, "~~hello~~"),
            (context_menu::ContextAction::FormatInlineCode, "`hello`"),
            (context_menu::ContextAction::FormatHighlight, "==hello=="),
        ];

        for (action, expected) in cases {
            let mut app = test_app("hello");
            let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
            let _ = update(&mut app, Message::ContextMenuAction(action));

            assert!(!app.context_menu.open);
            assert!(app.is_dirty);
            assert_eq!(app.blocks[0], blocks::Block::Paragraph(expected.to_string()));
            assert_eq!(app.history.undo(&app.editor.text()).as_deref(), Some("hello"));
        }
    }

    #[test]
    fn context_menu_paragraph_conversions_push_undo_and_update_block() {
        let mut app = test_app("Body line");

        let conversions = [
            (
                context_menu::ContextAction::ParaH1,
                blocks::Block::Heading {
                    level: 1,
                    text: "Body line".to_string(),
                },
            ),
            (
                context_menu::ContextAction::ParaH2,
                blocks::Block::Heading {
                    level: 2,
                    text: "Body line".to_string(),
                },
            ),
            (
                context_menu::ContextAction::ParaH3,
                blocks::Block::Heading {
                    level: 3,
                    text: "Body line".to_string(),
                },
            ),
            (
                context_menu::ContextAction::ParaBullet,
                blocks::Block::Bullet("Body line".to_string()),
            ),
            (
                context_menu::ContextAction::ParaChecklist,
                blocks::Block::Checklist {
                    checked: false,
                    text: "Body line".to_string(),
                },
            ),
            (
                context_menu::ContextAction::ParaQuote,
                blocks::Block::Quote("Body line".to_string()),
            ),
            (
                context_menu::ContextAction::ParaCodeBlock,
                blocks::Block::CodeBlock {
                    lang: String::new(),
                    code: "Body line".to_string(),
                    fence: blocks::Fence::default(),
                },
            ),
            (
                context_menu::ContextAction::ParaBody,
                blocks::Block::Paragraph("Body line".to_string()),
            ),
        ];

        for (action, expected) in conversions {
            let before = app.editor.text();
            app.is_dirty = false;
            let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
            let _ = update(&mut app, Message::ContextMenuAction(action));

            assert!(app.is_dirty);
            assert_eq!(app.blocks[0], expected);
            assert_eq!(
                app.history.undo(&app.editor.text()).as_deref(),
                Some(before.as_str())
            );
        }
    }

    #[test]
    fn context_menu_insert_links_and_paste_plain_push_undo() {
        let mut app = test_app("Start ");
        let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
        let _ = update(
            &mut app,
            Message::ContextMenuAction(context_menu::ContextAction::AddLink),
        );
        assert_eq!(
            app.blocks[0],
            blocks::Block::Paragraph("Start [[Note]]".to_string())
        );
        assert!(app.is_dirty);

        app.is_dirty = false;
        let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
        let _ = update(
            &mut app,
            Message::ContextMenuAction(context_menu::ContextAction::InsertDailyLink),
        );
        let expected_daily = format!("Start [[Note]][[daily/{}]]", today_date());
        assert_eq!(app.blocks[0], blocks::Block::Paragraph(expected_daily));
        assert!(app.is_dirty);

        app.is_dirty = false;
        let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
        let _ = update(
            &mut app,
            Message::ContextMenuAction(context_menu::ContextAction::InsertCallout),
        );
        assert!(matches!(
            app.blocks[1],
            blocks::Block::Callout { ref kind, .. } if kind == "note"
        ));
        assert!(app.is_dirty);

        app.is_dirty = false;
        let _ = update(&mut app, Message::OpenEditorContextMenu(Some(1)));
        let _ = update(
            &mut app,
            Message::ContextMenuAction(context_menu::ContextAction::InsertHr),
        );
        assert_eq!(app.blocks[2], blocks::Block::Raw("---".to_string()));
        assert!(app.is_dirty);

        // Paste plain strips outer Markdown wrapper and preserves undo.
        let mut paste_app = test_app("Hello ");
        paste_app.context_menu.target_block = Some(0);
        let _ = update(
            &mut paste_app,
            Message::ClipboardPaste {
                text: Some("**world**".to_string()),
                plain: true,
            },
        );
        assert_eq!(
            paste_app.blocks[0],
            blocks::Block::Paragraph("Hello world".to_string())
        );
        assert!(paste_app.is_dirty);
        assert_eq!(
            paste_app.history.undo(&paste_app.editor.text()).as_deref(),
            Some("Hello ")
        );
    }

    #[test]
    fn context_menu_insert_template_opens_templates_palette() {
        let mut app = test_app("Note");
        let _ = update(&mut app, Message::OpenEditorContextMenu(Some(0)));
        let _ = update(
            &mut app,
            Message::ContextMenuAction(context_menu::ContextAction::InsertTemplate),
        );
        assert!(!app.context_menu.open);
        assert!(app.palette_open);
        assert_eq!(app.palette_submode, PaletteSubmode::Templates);
    }

    #[test]
    fn resolve_home_note_priority_order() {
        let root = Path::new(r"C:\vault");
        let p = |rel: &str| root.join(rel);

        // Empty
        assert_eq!(resolve_home_note(root, &[]), None);

        // All candidates present -> 00-HOME/Home.md wins (case-insensitive)
        let all = vec![
            p("notes/other.md"),
            p("alpha.md"),
            p("Welcome.md"),
            p("BedRock.md"),
            p("README.md"),
            p("START-HERE.md"),
            p("00-HOME/z-index.md"),
            p("00-home/a-index.md"),
            p("00-home/HOME.md"),
        ];
        assert_eq!(resolve_home_note(root, &all), Some(p("00-home/HOME.md")));

        // No 00-HOME/Home.md -> first sorted .md under 00-HOME/ (including nested)
        let under_home = vec![
            p("START-HERE.md"),
            p("00-HOME/z.md"),
            p("00-HOME/sub/a.md"),
            p("00-HOME/b.md"),
        ];
        assert_eq!(resolve_home_note(root, &under_home), Some(p("00-HOME/b.md")));

        // Nested only under 00-HOME/
        let nested_home = vec![
            p("START-HERE.md"),
            p("00-HOME/sub/zeta.md"),
            p("00-HOME/sub/alpha.md"),
        ];
        assert_eq!(
            resolve_home_note(root, &nested_home),
            Some(p("00-HOME/sub/alpha.md"))
        );

        // START-HERE.md beats README.md
        let start_here = vec![p("README.md"), p("Welcome.md"), p("start-here.md")];
        assert_eq!(resolve_home_note(root, &start_here), Some(p("start-here.md")));

        // README.md beats BedRock.md and Welcome.md
        let readme = vec![p("Welcome.md"), p("BedRock.md"), p("readme.md")];
        assert_eq!(resolve_home_note(root, &readme), Some(p("readme.md")));

        // BedRock.md / Welcome.md beat other root notes
        let bedrock = vec![p("aaa.md"), p("Welcome.md"), p("bedrock.md")];
        assert_eq!(resolve_home_note(root, &bedrock), Some(p("bedrock.md")));

        let welcome = vec![p("aaa.md"), p("welcome.md")];
        assert_eq!(resolve_home_note(root, &welcome), Some(p("welcome.md")));

        // First root .md beats nested note
        let root_fallback = vec![p("nested/one.md"), p("first-root.md"), p("second-root.md")];
        assert_eq!(
            resolve_home_note(root, &root_fallback),
            Some(p("first-root.md"))
        );

        // Nested only -> first note overall
        let nested_only = vec![p("nested/only.md"), p("nested/two.md")];
        assert_eq!(
            resolve_home_note(root, &nested_only),
            Some(p("nested/only.md"))
        );
    }

    #[test]
    fn the_home_note_opens_and_closes_overlays() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let home_dir = root.join("00-HOME");
        std::fs::create_dir_all(&home_dir).expect("mkdir");
        let home_path = home_dir.join("Home.md");
        let other_path = root.join("Other.md");
        std::fs::write(&home_path, "# Home\n").expect("write home");
        std::fs::write(&other_path, "# Other\n").expect("write other");

        let mut app = test_app("# Other\n");
        app.vault_root = root;
        app.notes = vec![other_path.clone(), home_path.clone()];
        app.selected_note = Some(other_path.clone());
        app.open_tabs = vec![other_path];
        app.mode = ViewMode::Home;
        app.settings_open = true;
        app.palette_open = true;
        app.menu_open = true;

        let _ = update(&mut app, Message::OpenHomeNote);
        assert_eq!(app.mode, ViewMode::Note);
        assert!(!app.settings_open);
        assert!(!app.palette_open);
        assert!(!app.menu_open);
        assert_eq!(app.selected_note, Some(home_path));
    }

    #[test]
    fn home_icon_downsample_keeps_transparent_corners() {
        assert_eq!(BEDROCK_ICON_64_RGBA.len(), HOME_ICON_SRC_DIM * HOME_ICON_SRC_DIM * 4);
        let grid = downsample_rgba_to_grid(
            BEDROCK_ICON_64_RGBA,
            HOME_ICON_SRC_DIM,
            HOME_ICON_GRID,
        );
        assert_eq!(grid.len(), HOME_ICON_GRID * HOME_ICON_GRID);
        assert_eq!(grid[0].a, 0.0);
        assert_eq!(grid[HOME_ICON_GRID - 1].a, 0.0);
        assert_eq!(grid[(HOME_ICON_GRID - 1) * HOME_ICON_GRID].a, 0.0);
        assert_eq!(grid[HOME_ICON_GRID * HOME_ICON_GRID - 1].a, 0.0);
        assert!(grid.iter().any(|c| c.a > 0.5));
    }

    #[test]
    fn titlebar_double_click_threshold() {
        let t0 = Instant::now();
        assert!(!is_double_click(None, t0));
        assert!(is_double_click(Some(t0), t0 + Duration::from_millis(120)));
        assert!(is_double_click(Some(t0), t0 + Duration::from_millis(349)));
        assert!(!is_double_click(Some(t0), t0 + Duration::from_millis(350)));
        assert!(!is_double_click(Some(t0), t0 + Duration::from_millis(600)));
    }

    #[test]
    fn recent_vaults_parse_serialize_dedupe_and_cap() {
        let raw = "\n  C:\\Vaults\\Alpha  \n\nC:/vaults/alpha/\nC:\\Vaults\\Two\nC:\\Vaults\\Three\nC:\\Vaults\\Four\nC:\\Vaults\\Five\nC:\\Vaults\\Six\nC:\\Vaults\\Seven\nC:\\Vaults\\Eight\nC:\\Vaults\\Nine\n";
        let parsed = parse_recent_vaults(raw);
        assert_eq!(parsed.len(), 8);
        assert_eq!(parsed[0], PathBuf::from("C:\\Vaults\\Alpha"));
        assert_eq!(parsed[1], PathBuf::from("C:\\Vaults\\Two"));
        assert_eq!(parsed[7], PathBuf::from("C:\\Vaults\\Eight"));

        let serialized = serialize_recent_vaults(&parsed);
        let round_tripped = parse_recent_vaults(&serialized);
        assert_eq!(round_tripped, parsed);
    }

    #[test]
    fn push_recent_vault_moves_existing_to_front_and_caps() {
        let mut list = vec![
            PathBuf::from("C:\\V1"),
            PathBuf::from("C:\\V2"),
            PathBuf::from("C:\\V3"),
            PathBuf::from("C:\\V4"),
            PathBuf::from("C:\\V5"),
            PathBuf::from("C:\\V6"),
            PathBuf::from("C:\\V7"),
            PathBuf::from("C:\\V8"),
        ];

        push_recent_vault(&mut list, PathBuf::from("c:/v5/"));
        assert_eq!(list.len(), 8);
        assert_eq!(list[0], PathBuf::from("c:/v5/"));
        assert_eq!(list[1], PathBuf::from("C:\\V1"));
        assert!(!list.contains(&PathBuf::from("C:\\V5")));

        push_recent_vault(&mut list, PathBuf::from("C:\\V9"));
        assert_eq!(list.len(), 8);
        assert_eq!(list[0], PathBuf::from("C:\\V9"));
        assert_eq!(list[7], PathBuf::from("C:\\V7"));
    }

    #[test]
    fn remove_recent_vault_removes_case_insensitively_without_panic() {
        let mut list = vec![
            PathBuf::from("C:\\Alpha"),
            PathBuf::from("C:\\Beta"),
        ];
        remove_recent_vault(&mut list, Path::new("c:/alpha/"));
        assert_eq!(list, vec![PathBuf::from("C:\\Beta")]);
        remove_recent_vault(&mut list, Path::new("C:\\Missing"));
        assert_eq!(list, vec![PathBuf::from("C:\\Beta")]);
    }

    #[test]
    fn dismiss_transient_closes_vault_switcher_and_manage_vaults() {
        let mut app = test_app("");
        app.vault_switcher_open = true;
        app.manage_vaults_open = true;

        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.vault_switcher_open);
        assert!(!app.manage_vaults_open);

        app.manage_vaults_open = true;
        let _ = update(&mut app, Message::DismissTransient);
        assert!(!app.manage_vaults_open);
    }

    #[test]
    fn collect_all_dirs_returns_all_nested_ancestor_dirs() {
        let root = Path::new("C:\\Vault");
        let notes = vec![
            root.join("Root.md"),
            root.join("00-HOME").join("START-HERE.md"),
            root.join("a").join("b").join("c").join("Note.md"),
        ];
        let assets = vec![(root.join("assets").join("sub").join("img.png"), vault::AssetKind::Picture)];

        let dirs = collect_all_dirs(root, &notes, &assets);
        assert_eq!(dirs.len(), 6);
        assert!(dirs.contains(&root.join("00-HOME")));
        assert!(dirs.contains(&root.join("a")));
        assert!(dirs.contains(&root.join("a").join("b")));
        assert!(dirs.contains(&root.join("a").join("b").join("c")));
        assert!(dirs.contains(&root.join("assets")));
        assert!(dirs.contains(&root.join("assets").join("sub")));
        assert!(!dirs.contains(root));
    }

    #[test]
    fn truncate_ellipsis_handles_utf8_and_bounds() {
        assert_eq!(truncate_ellipsis("short", 10), "short");
        assert_eq!(truncate_ellipsis("exact", 5), "exact");
        assert_eq!(truncate_ellipsis("abcdef", 5), "abcd\u{2026}");
        assert_eq!(truncate_ellipsis("αβγδεζ", 4), "αβγ\u{2026}");
        assert_eq!(truncate_ellipsis("🚀🔥✨🌟", 3), "🚀🔥\u{2026}");
        assert_eq!(truncate_ellipsis("hello", 1), "\u{2026}");
        assert_eq!(truncate_ellipsis("hello", 0), "");
    }

    #[test]
    fn handle_event_suppresses_normal_cursor_moved_flood() {
        let pos = Point::new(123.0, 456.0);
        let ev = Event::Mouse(iced::mouse::Event::CursorMoved { position: pos });
        assert!(handle_event(ev.clone(), iced::event::Status::Ignored, iced::window::Id::unique()).is_none());
        assert_eq!(last_cursor_pos(), Some(pos));
        assert!(matches!(
            handle_event_with_tracking(ev, iced::event::Status::Ignored, iced::window::Id::unique(), true),
            Some(Message::CursorMoved(p)) if p == pos
        ));
    }

    #[test]
    fn sidebar_width_clamping_bounds_and_non_finite() {
        assert_eq!(clamp_left_sidebar_width(100.0), MIN_LEFT_SIDEBAR_WIDTH);
        assert_eq!(clamp_left_sidebar_width(180.0), 180.0);
        assert_eq!(clamp_left_sidebar_width(300.0), 300.0);
        assert_eq!(clamp_left_sidebar_width(900.0), MAX_LEFT_SIDEBAR_WIDTH);
        assert_eq!(clamp_left_sidebar_width(f32::NAN), DEFAULT_LEFT_SIDEBAR_WIDTH);
        assert_eq!(
            clamp_left_sidebar_width(f32::INFINITY),
            DEFAULT_LEFT_SIDEBAR_WIDTH
        );

        assert_eq!(clamp_right_sidebar_width(120.0), MIN_RIGHT_SIDEBAR_WIDTH);
        assert_eq!(clamp_right_sidebar_width(200.0), 200.0);
        assert_eq!(clamp_right_sidebar_width(340.0), 340.0);
        assert_eq!(clamp_right_sidebar_width(900.0), MAX_RIGHT_SIDEBAR_WIDTH);
        assert_eq!(
            clamp_right_sidebar_width(f32::NAN),
            DEFAULT_RIGHT_SIDEBAR_WIDTH
        );
        assert_eq!(
            clamp_right_sidebar_width(f32::NEG_INFINITY),
            DEFAULT_RIGHT_SIDEBAR_WIDTH
        );
    }

    #[test]
    fn sidebar_width_prefs_roundtrip_and_corrupt_fallback() {
        let def = AppPrefs::default();
        assert_eq!(def.left_sidebar_width, 248.0);
        assert_eq!(def.right_sidebar_width, 256.0);

        let custom = AppPrefs {
            left_sidebar_width: 312.5,
            right_sidebar_width: 290.0,
            ..AppPrefs::default()
        };
        let raw = serialize_app_prefs(&custom);
        assert!(raw.contains("left_sidebar_width=312.5\n"));
        assert!(raw.contains("right_sidebar_width=290\n"));
        assert_eq!(parse_app_prefs(&raw), custom);

        let corrupt = parse_app_prefs("left_sidebar_width=nope\nright_sidebar_width=NaN\n");
        assert_eq!(corrupt.left_sidebar_width, DEFAULT_LEFT_SIDEBAR_WIDTH);
        assert_eq!(corrupt.right_sidebar_width, DEFAULT_RIGHT_SIDEBAR_WIDTH);

        let clamped = parse_app_prefs("left_sidebar_width=10\nright_sidebar_width=999\n");
        assert_eq!(clamped.left_sidebar_width, MIN_LEFT_SIDEBAR_WIDTH);
        assert_eq!(clamped.right_sidebar_width, MAX_RIGHT_SIDEBAR_WIDTH);
    }

    #[test]
    fn splitter_drag_press_move_release_updates_widths_and_tracking() {
        let mut app = test_app("# Note\n");
        assert_eq!(app.dragging_splitter, None);
        assert_eq!(app.left_sidebar_width, 248.0);
        assert_eq!(app.right_sidebar_width, 256.0);

        let _ = update(&mut app, Message::SplitterHover(Some(SplitterSide::Left)));
        assert_eq!(app.hovered_splitter, Some(SplitterSide::Left));

        // Left splitter drag right widens left sidebar
        let _ = update(&mut app, Message::CursorMoved(Point::new(248.0, 200.0)));
        let _ = update(&mut app, Message::SplitterPress(SplitterSide::Left));
        assert_eq!(app.dragging_splitter, Some(SplitterSide::Left));
        assert!(is_tracking_cursor());

        let _ = update(&mut app, Message::CursorMoved(Point::new(308.0, 200.0)));
        assert_eq!(app.left_sidebar_width, 308.0);

        // Clamp upper bound
        let _ = update(&mut app, Message::CursorMoved(Point::new(900.0, 200.0)));
        assert_eq!(app.left_sidebar_width, 480.0);

        // Global left mouse release emits SplitterRelease while dragging
        let release_ev = Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        ));
        assert!(matches!(
            handle_event(release_ev.clone(), iced::event::Status::Ignored, iced::window::Id::unique()),
            Some(Message::SplitterRelease)
        ));

        let _ = update(&mut app, Message::SplitterRelease);
        assert_eq!(app.dragging_splitter, None);
        assert!(!is_tracking_cursor());
        assert!(handle_event(release_ev, iced::event::Status::Ignored, iced::window::Id::unique()).is_none());

        // Right splitter drag left widens right sidebar
        let _ = update(&mut app, Message::CursorMoved(Point::new(1024.0, 200.0)));
        let _ = update(&mut app, Message::SplitterPress(SplitterSide::Right));
        let _ = update(&mut app, Message::CursorMoved(Point::new(974.0, 200.0)));
        assert_eq!(app.right_sidebar_width, 306.0);

        // Clamp lower bound
        let _ = update(&mut app, Message::CursorMoved(Point::new(1200.0, 200.0)));
        assert_eq!(app.right_sidebar_width, 200.0);

        let _ = update(&mut app, Message::SplitterRelease);
        assert_eq!(app.dragging_splitter, None);
        assert!(!is_tracking_cursor());
    }
}
