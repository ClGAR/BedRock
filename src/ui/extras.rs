//! Behavior behind the look and behavior settings: pictures, folder styles, vault settings,
//! shortcuts, typing helpers and link updates.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use iced::widget::{Space, button, column, container, mouse_area, row, stack, text, text_editor};
use iced::{Element, Length, Padding, Point, Size, Task, Theme};

use super::activity::Activity;
use super::file_menu::FileMenu;
use super::gallery::Gallery;
use super::graph_view::{self, GraphStyle};
use super::icons::{self, FOLDER_ICONS, IconKind};
use super::options::{self, Flag};
use super::picture::{self, Finish, Slot};
use super::cloud::Cloud;
use super::{compact, skills_hub};
use super::loading::Loading;
use super::previews::Previews;
use super::quick::Usage;
use super::split::Split;
use super::viewer::Viewer;
use super::space::{Motion, NoteShape};
use super::{App, Message, ViewMode, blocks, hotkeys, platform, theme};
use crate::backup::{self, Backup};
use crate::changes::{self, Removed};
use crate::frontmatter;
use crate::graph;
use crate::snapshots;
use crate::vault;
use crate::vault_config::{self, AiChange, FolderStyle, VaultConfig, clean_folder};

const FOLDER_MENU: Size = Size::new(256.0, 210.0);
const SHOWN_AI_CHANGES: usize = 8;
const SHOWN_DELETED: usize = 8;

/// A folder setting with a text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderField {
    Daily,
    NewNotes,
    Excluded,
    AiBlocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureUse {
    Background,
    Cover,
}

/// A change made in Settings or a small menu.
#[derive(Debug, Clone)]
pub enum Change {
    Flag(Flag),
    Accent(Option<[u8; 3]>),
    AccentTyped(String),
    NoteFont(String),
    GraphStyle(GraphStyle),
    GraphMotion(Motion),
    NoteShape(NoteShape),
    BackgroundDim(u8),
    PickPicture(PictureUse),
    ClearBackground,
    ClearCover,
    Zoom(isize),
    RecordHotkey(hotkeys::Action),
    HotkeyPressed(String),
    ResetHotkeys,
    FolderTyped(FolderField, String),
    ApplyFolder(FolderField),
    RemoveFolder(FolderField, String),
    SnapshotsKept(usize),
    AiReadOnly,
    /// Puts BedRock into the start menu and on the desktop.
    AddShortcuts,
    /// Lets other apps open notes with `bedrock://` links.
    AddLinks,
    /// Puts a deleted note back.
    BringBack(String),
    /// Asks for a folder and copies all notes into it.
    Backup,
    BackedUp(Option<Result<Backup, String>>),
    OpenFolderMenu(PathBuf),
    CloseFolderMenu,
    FolderIcon(Option<IconKind>),
    FolderColor(Option<usize>),
    Copy(String),
    Rescaled(f32),
}

/// State of these features that is not stored anywhere.
#[derive(Default)]
pub struct Extra {
    /// The graph on Home and in the settings.
    pub brain: super::brain::Brain,
    /// When a part of the settings was chosen in the menu.
    pub settings_jump: Option<std::time::Instant>,
    pub updates: super::updates::Updates,
    pub background: Slot,
    pub cover: Slot,
    /// Note, `cover` value and size the cover was last looked up for.
    cover_key: Option<(PathBuf, String, u32)>,
    pub(super) picking: Option<(PictureUse, Receiver<Option<PathBuf>>)>,
    pub accent_typed: String,
    pub recording: Option<hotkeys::Action>,
    /// Message shown at the top of the settings page.
    pub notice: String,
    typed_folders: [String; 4],
    pub folder_menu: Option<(PathBuf, Point)>,
    pub file_menu: Option<FileMenu>,
    /// All folders of the vault, also empty ones.
    pub folders: Vec<PathBuf>,
    /// Pictures or other files came or went, so the sidebar is out of date.
    pub has_new_files: bool,
    /// The activity on Home has to be counted again.
    pub is_activity_old: bool,
    pub activity: Option<Activity>,
    pub recent_ai: Vec<AiChange>,
    /// Deleted notes that can come back, for the settings.
    pub deleted: Vec<Removed>,
    pub is_backing_up: bool,
    /// Physical pixels per logical pixel of the screen; `0.0` until known.
    screen_scale: f32,
    pub startup_ms: u128,
    pub usage: Usage,
    /// This window only shows one note, beside the window with everything.
    pub is_extra_window: bool,
    /// A `bedrock://` link that waits until the notes are known.
    pub link: Option<String>,
    /// Pinned tabs and workspaces.
    pub layouts: super::layouts::Layouts,
    /// The question where a note goes.
    pub merge: Option<super::composer::Merge>,
    pub slides: Option<super::slides::Slides>,
    pub recorder: super::recorder::Recorder,
    pub vim: super::vim::Vim,
    /// The open preview of what AI tools get of a note.
    pub compact: Option<compact::Preview>,
    pub skills: Option<Box<skills_hub::Hub>>,
    /// Goes on when the Skills Hub is closed.
    pub downloads: Option<skills_hub::Downloads>,
    /// Which AI tools know BedRock.
    pub connect: super::connect::Connect,
    /// The notes sorted by category.
    pub categories: super::categories::Sidebar,
    /// The choice of folders is open.
    pub organizer: Option<super::organizer::Organizer>,
    /// The page for new users is open.
    pub welcome: Option<super::welcome::Welcome>,
    /// Accounts, sync and publishing.
    pub cloud: Cloud,
    /// The vault is being read.
    pub loading: Option<Loading>,
    pub loads: u64,
    /// Read the vault again after this message.
    pub wants_reload: bool,
    /// Windows is set to show no animations.
    pub no_animation: bool,
    /// Folded headings and callouts of the open note, by [`blocks::fold_key`].
    pub folds: HashSet<u64>,
    /// Their places in the note.
    pub toggled: Vec<usize>,
    /// The menu below the line that is written.
    pub picks: super::quick::Picks,
    pub previews: Previews,
    /// What is being dragged in the sidebar, and the folder under the mouse.
    pub drag: Option<(PathBuf, Option<PathBuf>)>,
    pub closed_tabs: Vec<PathBuf>,
    /// The other of two notes side by side.
    pub split: Option<Split>,
    /// A file that is shown instead of a note.
    pub viewer: Option<Viewer>,
    /// How often a note was opened.
    pub opened: u64,
    /// Pictures in the open note.
    pub gallery: Gallery,
    /// The block a search or the outline jumped to.
    pub found_block: Option<usize>,
    /// Row and column of the open table cell.
    pub cell: (usize, usize),
    /// Property and text being typed, before spaces at the end are removed.
    pub property_draft: (String, String),
}

impl Extra {
    pub fn typed_folder(&self, field: FolderField) -> &str {
        &self.typed_folders[field as usize]
    }
}

/// Fills the settings fields with the stored values.
pub fn prepare_settings(app: &mut App) {
    app.extra.notice.clear();
    app.extra.recording = None;
    hotkeys::set_recording(false);
    app.extra.accent_typed = app.options.accent.map(options::to_hex).unwrap_or_default();
    app.extra.typed_folders = [
        app.vault_config.daily_folder.clone(),
        app.vault_config.new_note_folder.clone(),
        String::new(),
        String::new(),
    ];
    app.extra.recent_ai = vault_config::read_ai_log(&app.vault_root)
        .into_iter()
        .rev()
        .take(SHOWN_AI_CHANGES)
        .collect();
    app.extra.deleted = changes::recoverable(&app.vault_root);
    app.extra.deleted.truncate(SHOWN_DELETED);
}

fn save_vault_config(app: &mut App) {
    if let Err(err) = app.vault_config.save(&app.vault_root) {
        app.extra.notice = format!("Could not save the vault settings: {err}");
    }
}

/// `Notes backup 2026-12-31`
fn backup_name(vault: &Path) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64);
    let (year, month, day) = crate::templates::date_of_day((now + crate::templates::utc_offset_secs()).div_euclid(86_400));
    format!("{} backup {year:04}-{month:02}-{day:02}", super::vault_folder_name(vault))
}

pub fn apply(app: &mut App, change: Change) -> Task<Message> {
    app.extra.notice.clear();
    match change {
        Change::Flag(flag) => {
            let on = app.options.flag(flag);
            *on = !*on;
            let on = *on;
            match flag {
                Flag::GraphFolderColors => app.extra.brain.forget(),
                Flag::OpenInSource => app.raw_mode = on,
                Flag::VimKeys => app.extra.vim.rest(),
                Flag::Covers => app.extra.cover_key = None,
                _ => {}
            }
            super::persist_app_prefs(app);
        }
        Change::Accent(accent) => {
            app.options.accent = accent;
            app.extra.accent_typed = accent.map(options::to_hex).unwrap_or_default();
            super::persist_app_prefs(app);
        }
        Change::AccentTyped(typed) => {
            if let Some(rgb) = options::parse_hex(&typed) {
                app.options.accent = Some(rgb);
                super::persist_app_prefs(app);
            }
            app.extra.accent_typed = typed;
        }
        Change::NoteFont(name) => {
            app.options.note_font = name;
            super::persist_app_prefs(app);
        }
        Change::GraphStyle(style) => {
            app.options.graph_style = style;
            app.extra.brain.forget();
            super::persist_app_prefs(app);
        }
        Change::NoteShape(shape) => {
            app.options.note_shape = shape;
            super::persist_app_prefs(app);
        }
        Change::GraphMotion(motion) => {
            app.options.graph_motion = motion;
            super::persist_app_prefs(app);
        }
        Change::BackgroundDim(dim) => {
            app.options.background_dim = dim.min(options::MAX_BACKGROUND_DIM);
            super::persist_app_prefs(app);
        }
        Change::PickPicture(purpose) => {
            // The dialog blocks, so it gets its own thread; `poll` picks up the answer.
            let (tx, rx) = mpsc::channel();
            let dialog = std::thread::Builder::new()
                .name("file-dialog".to_string())
                .spawn(move || {
                    let _ = tx.send(platform::pick_picture());
                });
            match dialog {
                Ok(_) => app.extra.picking = Some((purpose, rx)),
                Err(err) => app.extra.notice = format!("Could not open the file picker: {err}"),
            }
            app.menu_open = false;
        }
        Change::ClearBackground => {
            app.options.background = None;
            super::persist_app_prefs(app);
        }
        Change::ClearCover => {
            app.menu_open = false;
            return super::update(app, Message::RemoveProperty("cover".to_string()));
        }
        Change::Zoom(delta) => {
            app.options.zoom = if delta == 0 { 100 } else { app.options.zoom_step(delta) };
            super::persist_app_prefs(app);
        }
        Change::RecordHotkey(action) => {
            let is_same = app.extra.recording == Some(action);
            app.extra.recording = (!is_same).then_some(action);
            hotkeys::set_recording(!is_same);
        }
        Change::HotkeyPressed(keys) => {
            hotkeys::set_recording(false);
            if let Some(action) = app.extra.recording.take()
                && let Err(reason) = hotkeys::set(action, &keys)
            {
                app.extra.notice = reason;
            }
        }
        Change::ResetHotkeys => hotkeys::reset_all(),
        Change::FolderTyped(field, typed) => app.extra.typed_folders[field as usize] = typed,
        Change::ApplyFolder(field) => apply_folder(app, field),
        Change::RemoveFolder(field, folder) => {
            let is_other = |f: &String| *f != folder;
            match field {
                FolderField::Excluded => {
                    app.vault_config.excluded.retain(is_other);
                    save_vault_config(app);
                    super::reload_vault(app);
                }
                FolderField::AiBlocked => {
                    app.vault_config.ai_blocked.retain(is_other);
                    save_vault_config(app);
                }
                FolderField::Daily | FolderField::NewNotes => {}
            }
        }
        Change::SnapshotsKept(count) => {
            app.vault_config.snapshots_kept = count;
            save_vault_config(app);
        }
        Change::AddShortcuts => {
            app.extra.notice = match platform::add_shortcuts() {
                Ok(()) => "BedRock is in the start menu and on the desktop".to_string(),
                Err(problem) => format!("This did not work: {problem}"),
            };
        }
        Change::AddLinks => {
            app.extra.notice = match platform::register_links() {
                Ok(()) => "Links that start with bedrock:// open here now".to_string(),
                Err(problem) => format!("This did not work: {problem}"),
            };
        }
        Change::BringBack(path) => {
            let done = changes::bring_back(&app.vault_root, &path);
            app.extra.deleted = changes::recoverable(&app.vault_root);
            app.extra.deleted.truncate(SHOWN_DELETED);
            match done {
                Ok(_) => {
                    super::reload_vault(app);
                    app.extra.notice = format!("{path} is back");
                }
                Err(problem) => app.extra.notice = format!("This did not work: {problem}"),
            }
        }
        Change::Backup => {
            if app.extra.is_backing_up {
                return Task::none();
            }
            super::flush_all_pending_saves(app);
            app.extra.is_backing_up = true;
            let (send, done) = iced::futures::channel::oneshot::channel();
            let (vault, name) = (app.vault_root.clone(), backup_name(&app.vault_root));
            // The dialog and the copying take a while, so they get their own thread.
            let _ = std::thread::Builder::new().spawn(move || {
                let made = platform::pick_folder().map(|place| backup::copy(&vault, &place, &name));
                let _ = send.send(made);
            });
            return Task::perform(done, |made| Message::Extra(Change::BackedUp(made.unwrap_or_else(|_| Some(Err("it stopped".to_string()))))));
        }
        Change::BackedUp(made) => {
            app.extra.is_backing_up = false;
            app.extra.notice = match made {
                None => String::new(),
                Some(Ok(backup)) if backup.missed.is_empty() => format!("Backup ready: {} files in {}", backup.files, backup.folder.display()),
                Some(Ok(backup)) => {
                    let first = backup.missed[0].display();
                    format!("{} files copied to {}, but {} could not be read, like {first}", backup.files, backup.folder.display(), backup.missed.len())
                }
                Some(Err(problem)) => format!("The backup did not work: {problem}"),
            };
        }
        Change::AiReadOnly => {
            app.vault_config.ai_read_only = !app.vault_config.ai_read_only;
            save_vault_config(app);
        }
        Change::OpenFolderMenu(folder) => {
            let at = super::last_cursor_pos().unwrap_or(app.cursor_pos);
            app.extra.file_menu = None;
            app.extra.folder_menu = Some((folder, at));
        }
        Change::CloseFolderMenu => app.extra.folder_menu = None,
        Change::FolderIcon(icon) => {
            style_folder(app, |style| {
                style.icon = icon.map(IconKind::name).unwrap_or_default();
            });
        }
        Change::FolderColor(color) => style_folder(app, |style| style.color = color),
        Change::Copy(content) => {
            app.extra.notice = "Copied".to_string();
            return iced::clipboard::write(content);
        }
        Change::Rescaled(scale) => app.extra.screen_scale = scale,
    }
    Task::none()
}

fn apply_folder(app: &mut App, field: FolderField) {
    let typed = app.extra.typed_folder(field).to_string();
    let Some(folder) = clean_folder(&typed) else {
        app.extra.notice = "Use a folder inside the vault, like Work/Ideas".to_string();
        return;
    };
    let config = &mut app.vault_config;
    let list = match field {
        FolderField::Daily => {
            if folder.is_empty() {
                config.daily_folder = VaultConfig::default().daily_folder;
            } else {
                config.daily_folder = folder;
            }
            app.extra.typed_folders[field as usize] = config.daily_folder.clone();
            app.extra.notice = "Saved".to_string();
            save_vault_config(app);
            return;
        }
        FolderField::NewNotes => {
            config.new_note_folder = folder.clone();
            app.extra.typed_folders[field as usize] = folder;
            app.extra.notice = "Saved".to_string();
            save_vault_config(app);
            return;
        }
        FolderField::Excluded => &mut config.excluded,
        FolderField::AiBlocked => &mut config.ai_blocked,
    };
    if folder.is_empty() || list.iter().any(|known| known.eq_ignore_ascii_case(&folder)) {
        return;
    }
    if !app.vault_root.join(&folder).is_dir() {
        app.extra.notice = format!("There is no folder \"{folder}\" in this vault");
        return;
    }
    list.push(folder);
    app.extra.typed_folders[field as usize].clear();
    save_vault_config(app);
    if field == FolderField::Excluded {
        super::reload_vault(app);
    }
}

fn style_folder(app: &mut App, edit: impl FnOnce(&mut FolderStyle)) {
    let Some((folder, _)) = &app.extra.folder_menu else {
        return;
    };
    let folder = vault_config::relative(&app.vault_root, folder);
    let mut style = app
        .vault_config
        .folder_style(&folder)
        .cloned()
        .unwrap_or(FolderStyle { folder, icon: String::new(), color: None });
    edit(&mut style);
    app.vault_config.set_folder_style(style);
    save_vault_config(app);
    app.extra.brain.forget();
}

/// Gives folders with a chosen color that color in the graph.
pub fn color_graph(app: &App, layout: &mut graph_view::GraphLayout) {
    layout.show_folder_colors = app.options.graph_folder_colors;
    layout.shape = app.options.note_shape;
    for group in &mut layout.groups {
        let folder = vault_config::relative(&app.vault_root, &group.dir);
        // The closest styled folder decides, so subfolders follow their parent.
        let mut at = Some(folder.as_str());
        while let Some(path) = at {
            if let Some(color) = app.vault_config.folder_style(path).and_then(|s| s.color) {
                group.color = color;
                break;
            }
            at = path.rsplit_once('/').map(|(parent, _)| parent);
        }
    }
}

/// Regular background work: finished pictures and file dialogs.
pub fn poll(app: &mut App) {
    if let Some(reason) = app.extra.background.poll() {
        app.status = format!("Background picture: {reason}");
    }
    if let Some(reason) = app.extra.cover.poll() {
        app.status = format!("Cover: {reason}");
    }
    let answer = match &app.extra.picking {
        Some((purpose, rx)) => match rx.try_recv() {
            Ok(path) => Some((*purpose, path)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some((*purpose, None)),
        },
        None => None,
    };
    if let Some((purpose, path)) = answer {
        app.extra.picking = None;
        if let Some(path) = path {
            use_picture(app, purpose, path);
        }
    }
    request_background(app);
}

fn use_picture(app: &mut App, purpose: PictureUse, path: PathBuf) {
    match purpose {
        PictureUse::Background => {
            app.options.background = Some(path);
            super::persist_app_prefs(app);
        }
        PictureUse::Cover => match keep_in_vault(&app.vault_root, &path) {
            Ok(value) => {
                super::apply_set_property(app, "cover", &value);
            }
            Err(err) => app.status = format!("Could not copy the picture: {err}"),
        },
    }
}

/// Vault-relative path of a picture, copied to `attachments` when it lies elsewhere.
fn keep_in_vault(vault_root: &Path, picture: &Path) -> std::io::Result<String> {
    if picture.starts_with(vault_root) {
        return Ok(vault_config::relative(vault_root, picture));
    }
    let folder = vault_root.join("attachments");
    std::fs::create_dir_all(&folder)?;
    let stem = picture.file_stem().unwrap_or_default().to_string_lossy();
    let extension = picture.extension().unwrap_or_default().to_string_lossy();
    let mut target = folder.join(format!("{stem}.{extension}"));
    let mut number = 1;
    while target.exists() {
        number += 1;
        target = folder.join(format!("{stem} {number}.{extension}"));
    }
    std::fs::copy(picture, &target)?;
    Ok(vault_config::relative(vault_root, &target))
}

/// Physical pixels per logical one, with the zoom level.
pub fn pixel_scale(app: &App) -> f32 {
    let screen = if app.extra.screen_scale > 0.0 { app.extra.screen_scale } else { 1.0 };
    screen * f32::from(app.options.zoom) / 100.0
}

/// The chosen motion, or none when Windows is set to show no animations.
pub fn motion(app: &App) -> Motion {
    if app.extra.no_animation { Motion::Off } else { app.options.graph_motion }
}

fn pixels(app: &App, logical: f32) -> u32 {
    (logical * pixel_scale(app)).round().max(1.0) as u32
}

fn request_background(app: &mut App) {
    let request = app.options.background.clone().map(|path| picture::Request {
        path,
        width: pixels(app, app.window_size.width),
        height: pixels(app, app.window_size.height),
        finish: Finish::Dimmed {
            color: theme::palette(app.theme_preset).canvas,
            dim: app.options.background_dim,
        },
    });
    app.extra.background.request(request);
}

/// The value of the open note's `cover` property.
pub fn cover_value(app: &App) -> Option<String> {
    let Some(blocks::Block::Frontmatter(raw)) = app.blocks.first() else {
        return None;
    };
    frontmatter::parse_frontmatter(raw)
        .0
        .and_then(|fm| fm.get_property("cover"))
        .filter(|value| !value.is_empty())
}

fn request_cover(app: &mut App) {
    let key = app
        .selected_note
        .clone()
        .filter(|_| app.options.show_covers && app.mode == ViewMode::Note && !app.raw_mode)
        .zip(cover_value(app))
        .map(|(note, value)| {
            let width = if app.readable_line_length {
                f32::from(app.column_width)
            } else {
                1200.0
            };
            (note, value, pixels(app, width))
        });
    if key == app.extra.cover_key {
        return;
    }
    let request = key.as_ref().and_then(|(note, value, width)| {
        Some(picture::Request {
            path: picture::cover_path(&app.vault_root, note, value)?,
            width: *width,
            height: pixels(app, picture::COVER_HEIGHT),
            finish: Finish::Faded,
        })
    });
    app.extra.cover.request(request);
    app.extra.cover_key = key;
}

/// Brings colors and pictures in line with the settings after every message.
pub fn refresh_look(app: &mut App) {
    request_cover(app);
    super::split::refresh(app);
    app.extra.gallery.follow(app.selected_note.as_deref());
    app.extra.toggled = blocks::toggled_blocks(&app.blocks, &app.extra.folds);
    // Nobody can edit or look for something in a folded part, so it opens.
    if !app.extra.toggled.is_empty() {
        let shown = blocks::visible_blocks(&app.blocks, &app.extra.toggled);
        let is_hidden = |idx: Option<usize>| idx.is_some_and(|idx| shown.binary_search(&idx).is_err());
        if is_hidden(app.editing_block) || is_hidden(app.extra.found_block) {
            app.extra.folds.clear();
            app.extra.toggled.clear();
        }
    }
    let tokens = theme::customized(
        app.theme_preset,
        app.options.accent,
        app.extra.background.picture().is_some(),
    );
    if tokens != theme::current() {
        theme::set_current(tokens);
    }
}

/// Types a pair of brackets or quotes around the cursor. Returns whether it did.
pub fn auto_pair(content: &mut text_editor::Content, typed: char) -> bool {
    use text_editor::{Action, Edit, Motion};

    let closing = match typed {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '"' | '`' => typed,
        ')' | ']' | '}' => typed,
        _ => return false,
    };
    let is_closing_only = matches!(typed, ')' | ']' | '}');
    if let Some(selected) = content.selection().filter(|s| !s.is_empty()) {
        if is_closing_only {
            return false;
        }
        let wrapped = format!("{typed}{selected}{closing}");
        content.perform(Action::Edit(Edit::Paste(std::sync::Arc::new(wrapped))));
        return true;
    }

    let at = content.cursor().position;
    let line = content.line(at.line).map(|line| line.text.to_string()).unwrap_or_default();
    let (before, after) = line.split_at_checked(at.column).unwrap_or((&line, ""));
    let next = after.chars().next();
    // Typing the closing character steps over the one already there.
    if typed == closing && next == Some(closing) {
        content.perform(Action::Move(Motion::Right));
        return true;
    }
    let is_free_after = next.is_none_or(|c| c.is_whitespace() || matches!(c, ')' | ']' | '}'));
    let is_quote_in_word = typed == closing && before.ends_with(|c: char| c.is_alphanumeric() || c == typed);
    if is_closing_only || !is_free_after || is_quote_in_word {
        return false;
    }
    content.perform(Action::Edit(Edit::Insert(typed)));
    content.perform(Action::Edit(Edit::Insert(closing)));
    content.perform(Action::Move(Motion::Left));
    true
}

/// Points links in other notes at a renamed or moved note. Returns how many notes changed.
pub fn update_links(app: &mut App, old_path: &Path, new_path: &Path) -> BTreeSet<PathBuf> {
    if !app.options.update_links {
        return BTreeSet::new();
    }
    let without_extension = |path: &Path| {
        vault_config::relative(&app.vault_root, &path.with_extension(""))
    };
    let (old, new) = (without_extension(old_path), without_extension(new_path));
    // Another note with the old name may be the one that links without a folder mean.
    let old_key = graph::normalize_note_key(old_path);
    let is_ambiguous = app
        .notes
        .iter()
        .any(|note| note != new_path && graph::normalize_note_key(note) == old_key);
    let linking: Vec<PathBuf> = app
        .graph
        .backlinks_for(old_path)
        .iter()
        .filter(|note| *note != old_path && *note != new_path)
        .cloned()
        .collect();
    let mut changed = BTreeSet::new();
    for note in linking {
        let Some(content) = vault::read_note(&note)
            .ok()
            .and_then(|content| if is_ambiguous { graph::rewrite_paths(&content, &old, &new) } else { graph::rewrite_links(&content, &old, &new) })
        else {
            continue;
        };
        let is_written = snapshots::create_snapshot(&app.vault_root, &note).is_ok()
            && vault::write_note(&note, &content).is_ok();
        if is_written {
            super::upsert_note_in_state(app, note.clone(), &content);
            changed.insert(note);
        }
    }
    changed
}

/// Small window to pick a folder's icon and color.
pub fn view_folder_menu(app: &App, p: theme::PaletteTokens) -> Option<Element<'_, Message>> {
    let (folder, at) = app.extra.folder_menu.as_ref()?;
    let relative = vault_config::relative(&app.vault_root, folder);
    let style = app.vault_config.folder_style(&relative);
    let chosen_color = style.and_then(|s| s.color);
    let chosen_icon = style.and_then(|s| IconKind::folder_icon(&s.icon));
    let icon_color = chosen_color.map_or(p.text_muted, |c| p.series[c % p.series.len()]);

    let mut colors = row![reset_button(chosen_color.is_none(), Change::FolderColor(None), p)].spacing(2);
    for (idx, &color) in p.series.iter().enumerate() {
        let dot = container(Space::new().width(14).height(14)).style(move |_: &Theme| {
            container::Style {
                background: Some(color.into()),
                border: iced::Border {
                    radius: 7.0.into(),
                    ..iced::Border::default()
                },
                ..container::Style::default()
            }
        });
        colors = colors.push(menu_button(
            dot.into(),
            chosen_color == Some(idx),
            Change::FolderColor(Some(idx)),
        ));
    }

    let mut icon_rows = column![].spacing(2);
    let mut choices = vec![None];
    choices.extend(FOLDER_ICONS.map(Some));
    for line in choices.chunks(9) {
        let mut icons_row = row![].spacing(2);
        for &choice in line {
            icons_row = icons_row.push(match choice {
                None => reset_button(chosen_icon.is_none(), Change::FolderIcon(None), p),
                Some(icon) => menu_button(
                    icons::icon(icon, 14.0, icon_color),
                    chosen_icon == Some(icon),
                    Change::FolderIcon(Some(icon)),
                ),
            });
        }
        icon_rows = icon_rows.push(icons_row);
    }

    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let card = mouse_area(
        container(
            column![
                text(super::truncate_ellipsis(&name, 28)).size(12).color(p.text_primary),
                text("Color").size(11).color(p.text_quiet),
                colors,
                text("Icon").size(11).color(p.text_quiet),
                icon_rows,
            ]
            .spacing(6),
        )
        .width(FOLDER_MENU.width)
        .padding(10)
        .style(theme::floating_popover_container),
    )
    .on_press(Message::Noop);

    let at = super::clamp_popup_pos(*at, FOLDER_MENU.width, FOLDER_MENU.height, app.window_size);
    let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(Message::Extra(Change::CloseFolderMenu));
    let placed = container(card).padding(Padding::ZERO.top(at.y).left(at.x));
    Some(stack![iced::widget::opaque(backdrop), placed].into())
}

fn menu_button(content: Element<'_, Message>, is_active: bool, change: Change) -> Element<'_, Message> {
    button(container(content).center(Length::Fill))
        .width(24)
        .height(24)
        .padding(0)
        .style(theme::nav_pill_button(is_active))
        .on_press(Message::Extra(change))
        .into()
}

fn reset_button<'a>(is_active: bool, change: Change, p: theme::PaletteTokens) -> Element<'a, Message> {
    menu_button(icons::icon(IconKind::Close, 11.0, p.text_quiet), is_active, change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use text_editor::{Action, Content, Edit, Motion};

    fn typed(start: &str, keys: &str) -> String {
        let mut content = Content::with_text(start);
        content.perform(Action::Move(Motion::DocumentEnd));
        for key in keys.chars() {
            if !auto_pair(&mut content, key) {
                content.perform(Action::Edit(Edit::Insert(key)));
            }
        }
        content.text().trim_end().to_string()
    }

    #[test]
    fn pairs_close_and_step_over() {
        assert_eq!(typed("", "(a)b"), "(a)b");
        assert_eq!(typed("", "[[Note"), "[[Note]]");
        assert_eq!(typed("", "say \"hi\" x"), "say \"hi\" x");
        assert_eq!(typed("", "it`s"), "it`s");
        assert_eq!(typed("", "``"), "``");
        assert_eq!(typed("é ", "("), "é ()");
    }

    #[test]
    fn pairs_wrap_the_selection_and_leave_words_alone() {
        let mut content = Content::with_text("word");
        content.perform(Action::SelectAll);
        assert!(auto_pair(&mut content, '['));
        assert_eq!(content.text().trim_end(), "[word]");

        let mut content = Content::with_text("word");
        assert!(!auto_pair(&mut content, '('), "cursor directly before a word");
        assert!(!auto_pair(&mut content, 'x'));
    }

    #[test]
    fn pictures_from_outside_are_copied_without_overwriting() {
        let vault = tempfile::tempdir().expect("vault");
        let other = tempfile::tempdir().expect("other");
        let picture = other.path().join("sky.png");
        std::fs::write(&picture, "new").expect("picture");
        assert_eq!(keep_in_vault(vault.path(), &picture).expect("copy"), "attachments/sky.png");
        assert_eq!(keep_in_vault(vault.path(), &picture).expect("copy"), "attachments/sky 2.png");
        let inside = vault.path().join("attachments").join("sky.png");
        assert_eq!(keep_in_vault(vault.path(), &inside).expect("same"), "attachments/sky.png");
    }
}
