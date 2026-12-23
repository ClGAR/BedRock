//! The right-click menu of files in the sidebar, and what it does to a note that does not
//! have to be open.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use iced::widget::{Id, Space, button, column, container, mouse_area, operation, row, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding, Point, Size, Task};

use super::icons::{self, IconKind};
use super::note_text::NoteText;
use super::{App, Message, blocks, theme};
use crate::{graph, kanban, search, snapshots, vault, vault_config};

const WIDTH: f32 = 236.0;
/// Height kept free for the menu, so it does not leave the window.
const HEIGHT: f32 = 300.0;
/// Folders offered when moving a note.
const MAX_FOLDERS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    Actions,
    NewNote(String),
    NewFolder(String),
    Rename(String),
    Move(String),
    /// With what will be lost.
    Delete(String),
}

/// The open menu.
#[derive(Debug, Clone)]
pub struct FileMenu {
    /// A note, another file or a folder.
    file: PathBuf,
    is_folder: bool,
    at: Point,
    page: Page,
    /// Why the last action did not work.
    problem: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Event {
    Show(PathBuf),
    Close,
    Open,
    OpenBeside,
    Duplicate,
    Bookmark,
    CopyLink,
    CopyPath,
    /// A `bedrock://` link for other apps.
    CopyAppLink,
    NewWindow,
    ShowInExplorer,
    /// Color and icon of a folder.
    Look,
    AskNote,
    AskSubfolder,
    AskName,
    AskFolder,
    AskDelete,
    Typed(String),
    /// Enter in the text field, or the button next to it.
    Confirm,
    MoveTo(String),
}

fn input_id() -> Id {
    Id::new("bedrock_file_menu")
}

fn is_note(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// Text of a file as it is now, also if it is open and not saved yet.
fn current_text(app: &App, note: &Path) -> Option<String> {
    if app.selected_note.as_deref() == Some(note) {
        return Some(app.editor.text());
    }
    vault::read_note(note).ok()
}

/// Gives a note another name or folder, on disk and everywhere in the app. Returns how many
/// notes had links to it that were changed.
pub fn relocate(app: &mut App, old: &Path, new: &Path) -> Result<usize, String> {
    super::loading::wait(app)?;
    super::flush_all_pending_saves(app);
    let content = current_text(app, old).ok_or("The note could not be read")?;
    if let Some(folder) = new.parent() {
        std::fs::create_dir_all(folder).map_err(|err| err.to_string())?;
    }
    std::fs::rename(old, new).map_err(|err| err.to_string())?;
    snapshots::move_history(&app.vault_root, old, new);
    app.notes.retain(|note| !super::same_note(&app.vault_root, note, old));
    app.notes.push(new.to_path_buf());
    app.notes.sort();
    let is_open = app.selected_note.as_deref() == Some(old);
    if is_open {
        app.selected_note = Some(new.to_path_buf());
    }
    super::rename_path_in_tabs_and_history(app, old, new);
    super::rename_bookmark_key(app, old, new);
    let known: HashSet<PathBuf> = app
        .notes
        .iter()
        .chain(app.assets.iter().map(|(asset, _)| asset))
        .cloned()
        .chain([old.to_path_buf()])
        .collect();
    let mut relinked = super::extras::update_links(app, old, new);
    app.graph.remove_note(old);
    app.graph.update_note(new.to_path_buf(), &content);
    if app.options.update_links {
        let names: Vec<String> = graph::normalize_note_key(old).into_iter().collect();
        let notes = HashMap::from([(old.to_path_buf(), new.to_path_buf())]);
        let moved = |file: &Path| (file == old).then(|| new.to_path_buf());
        let existed = |file: &Path| known.contains(file);
        relinked.extend(super::folders::update_file_links(app, &names, &notes, &moved, &existed));
        // The note itself does not count: its text says the same as before.
        if relinked.remove(new) && is_open {
            reload_open_note(app);
        }
    }
    let relinked = relinked.len();
    if relinked > 0 && !is_open {
        reload_open_note(app);
    }
    refresh(app);
    Ok(relinked)
}

/// Shows the open note again if its file was changed by a link update.
pub(super) fn reload_open_note(app: &mut App) {
    let Some(note) = app.selected_note.clone() else {
        return;
    };
    let Ok(content) = vault::read_note(&note) else {
        return;
    };
    if content == app.editor.as_str() {
        return;
    }
    app.history.push(app.editor.text());
    app.editor = NoteText::new(content.as_str());
    app.blocks = blocks::parse_blocks(&content);
    app.editing_block = None;
    app.board = kanban::parse_all_tasks(&content);
    app.last_written_note = Some((note, content));
}

pub(super) fn refresh(app: &mut App) {
    super::invalidate_unlinked_cache(app);
    super::refresh_backlinks_data_if_needed(app);
    app.finder.mark_stale();
}

/// Deletes a file, to the Recycle Bin if that is the setting. Notes get a snapshot first.
pub fn delete(app: &mut App, file: &Path) -> Result<(), String> {
    let is_open = app.selected_note.as_deref() == Some(file);
    if is_note(file) {
        if is_open {
            super::flush_all_pending_saves(app);
        }
        let _ = snapshots::create_snapshot(&app.vault_root, file);
        let _ = crate::changes::log_removed(&app.vault_root, file);
    }
    // Tests must not fill the real Recycle Bin.
    if app.options.recycle_bin && !cfg!(test) {
        super::platform::recycle(file)?;
    } else {
        std::fs::remove_file(file).map_err(|err| err.to_string())?;
    }
    app.assets.retain(|(asset, _)| asset != file);
    if !is_note(file) {
        return Ok(());
    }
    app.notes.retain(|note| !super::same_note(&app.vault_root, note, file));
    super::remove_path_from_tabs_and_history(app, file);
    app.graph.remove_note(file);
    if is_open {
        close_deleted_note(app);
    }
    refresh(app);
    Ok(())
}

/// Shows no note, after the open one was deleted.
pub(super) fn close_deleted_note(app: &mut App) {
    app.linked_snippets.clear();
    app.unlinked_mentions.clear();
    app.selected_note = None;
    app.editor = NoteText::default();
    app.blocks.clear();
    app.editing_block = None;
    app.block_code_editor = iced::widget::text_editor::Content::new();
    app.board = kanban::Board::default();
    app.new_card_inputs.clear();
    app.is_dirty = false;
    app.dirty_since = None;
}

/// Copies a note to `Name 1.md` next to it.
fn duplicate(app: &mut App, note: &Path) -> Result<PathBuf, String> {
    let content = current_text(app, note).ok_or("The note could not be read")?;
    let stem = note.file_stem().unwrap_or_default().to_string_lossy();
    let copy = (1..)
        .map(|number| note.with_file_name(format!("{stem} {number}.md")))
        .find(|path| !path.exists())
        .ok_or("No free name")?;
    vault::write_note(&copy, &content).map_err(|err| err.to_string())?;
    super::upsert_note_in_state(app, copy.clone(), &content);
    refresh(app);
    Ok(copy)
}

/// The link to a file, with its folder if another note has the same name.
pub(super) fn link_to(app: &App, file: &Path) -> String {
    let relative = vault_config::relative(&app.vault_root, file);
    if !is_note(file) {
        let name = relative.rsplit('/').next().unwrap_or(&relative);
        return format!("![[{name}]]");
    }
    let key = graph::normalize_note_key(file);
    let same = app.notes.iter().filter(|note| graph::normalize_note_key(note) == key).count();
    let name = relative.strip_suffix(".md").unwrap_or(&relative);
    if same > 1 {
        format!("[[{name}]]")
    } else {
        format!("[[{}]]", name.rsplit('/').next().unwrap_or(name))
    }
}

/// Folders that fit what was typed, best first. `""` is the vault itself. A folder cannot go
/// into itself, so it is not offered for its own `file`.
fn folders(app: &App, file: &Path, typed: &str) -> Vec<String> {
    let mut folders = vec![String::new()];
    folders.extend(
        app.extra
            .folders
            .iter()
            .filter(|folder| !folder.starts_with(file))
            .map(|folder| vault_config::relative(&app.vault_root, folder)),
    );
    let query = search::fold(typed.trim().trim_matches('/'));
    if !query.is_empty() {
        let mut ranked: Vec<(usize, usize, String)> = folders
            .into_iter()
            .filter_map(|folder| {
                let plain = search::fold(&folder);
                let name = plain.rsplit('/').next().unwrap_or(&plain).to_string();
                let rank = super::match_rank(&query, &name)
                    .or_else(|| super::match_rank(&query, &plain).map(|rank| rank + 6))?;
                Some((rank, folder.len(), folder))
            })
            .collect();
        ranked.sort();
        folders = ranked.into_iter().map(|(.., folder)| folder).collect();
    }
    folders.truncate(MAX_FOLDERS);
    folders
}

fn folder_label(folder: &str) -> String {
    if folder.is_empty() { "/ (vault)".to_string() } else { folder.to_string() }
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    if let Event::Show(file) = event {
        super::close_transient_overlays(app);
        let at = super::last_cursor_pos().unwrap_or(app.cursor_pos);
        app.extra.file_menu = Some(FileMenu {
            is_folder: file.is_dir(),
            file,
            at,
            page: Page::Actions,
            problem: None,
        });
        return Task::none();
    }
    // The menu closes with the action, unless it has more to ask or something went wrong.
    let Some(mut menu) = app.extra.file_menu.take() else {
        return Task::none();
    };
    let file = menu.file.clone();
    let name = if menu.is_folder {
        file.file_name().unwrap_or_default().to_string_lossy().into_owned()
    } else {
        super::note_title(&file)
    };
    let mut writing = Task::none();
    let result: Result<Task<Message>, String> = match event {
        Event::Show(_) | Event::Close => Ok(Task::none()),
        Event::Open if is_note(&file) => {
            return super::update(app, Message::SelectNote(file));
        }
        Event::Open => return super::update(app, Message::Viewer(super::viewer::Event::Open(file))),
        Event::OpenBeside => {
            super::split::open(app, Some(file));
            Ok(Task::none())
        }
        Event::Duplicate => duplicate(app, &file).map(|copy| {
            app.status = format!("Copied to {}", super::note_title(&copy));
            Task::none()
        }),
        Event::Bookmark => {
            super::toggle_bookmark(app, &file);
            Ok(Task::none())
        }
        Event::CopyLink => {
            app.status = "Copied link".to_string();
            Ok(iced::clipboard::write(link_to(app, &file)))
        }
        Event::CopyAppLink => {
            app.status = "Copied. Other apps can open this note with it".to_string();
            Ok(iced::clipboard::write(super::launch::link_for(app, &file)))
        }
        Event::NewWindow => return super::update(app, Message::Layouts(super::layouts::Event::NewWindow(file))),
        Event::CopyPath => {
            app.status = "Copied path".to_string();
            Ok(iced::clipboard::write(file.to_string_lossy().into_owned()))
        }
        Event::ShowInExplorer => {
            super::show_in_explorer(app, &file);
            Ok(Task::none())
        }
        Event::Look => {
            let change = super::extras::Change::OpenFolderMenu(file);
            return super::update(app, Message::Extra(change));
        }
        Event::AskNote
        | Event::AskSubfolder
        | Event::AskName
        | Event::AskFolder
        | Event::AskDelete => {
            menu.page = match event {
                Event::AskNote => Page::NewNote("Untitled".to_string()),
                Event::AskSubfolder => Page::NewFolder("New folder".to_string()),
                Event::AskName => Page::Rename(name),
                Event::AskFolder => Page::Move(String::new()),
                _ => Page::Delete(warning(app, &file, menu.is_folder)),
            };
            menu.problem = None;
            app.extra.file_menu = Some(menu);
            return Task::batch([
                operation::focus(input_id()),
                operation::select_all(input_id()),
            ]);
        }
        Event::Typed(typed) => {
            match &mut menu.page {
                Page::NewNote(text)
                | Page::NewFolder(text)
                | Page::Rename(text)
                | Page::Move(text) => *text = typed,
                Page::Actions | Page::Delete(_) => {}
            }
            menu.problem = None;
            app.extra.file_menu = Some(menu);
            return Task::none();
        }
        Event::Confirm => match menu.page.clone() {
            Page::NewNote(typed) => super::folders::create_note(app, &file, &typed).map(|()| writing = super::write_below(app)),
            Page::NewFolder(typed) => super::folders::create(app, &file, &typed).map(|folder| {
                let folder = vault_config::relative(&app.vault_root, &folder);
                app.status = format!("Created folder {folder}");
            }),
            Page::Rename(typed) if menu.is_folder => {
                super::folders::rename(app, &file, &typed).map(|relinked| {
                    app.status =
                        format!("Renamed to {}{}", typed.trim(), super::relinked_note(relinked));
                })
            }
            Page::Rename(typed) => rename(app, &file, &typed),
            Page::Move(typed) => {
                let first = folders(app, &file, &typed).into_iter().next();
                move_to(app, &file, &first.unwrap_or(typed))
            }
            Page::Delete(_) if menu.is_folder => super::folders::delete(app, &file)
                .map(|()| app.status = format!("Deleted folder {name}")),
            Page::Delete(_) => delete(app, &file).map(|()| app.status = format!("Deleted {name}")),
            Page::Actions => Ok(()),
        }
        .map(|()| writing),
        Event::MoveTo(folder) => move_to(app, &file, &folder).map(|()| Task::none()),
    };
    result.unwrap_or_else(|problem| {
        menu.problem = Some(problem);
        app.extra.file_menu = Some(menu);
        Task::none()
    })
}

fn rename(app: &mut App, note: &Path, typed: &str) -> Result<(), String> {
    let new = super::validate_rename_target(note, typed)?;
    if new == note {
        return Ok(());
    }
    let relinked = relocate(app, note, &new)?;
    app.status = format!("Renamed to {}{}", super::note_title(&new), super::relinked_note(relinked));
    Ok(())
}

/// What deleting means, to read before saying yes.
fn warning(app: &App, file: &Path, is_folder: bool) -> String {
    let place = if app.options.recycle_bin {
        "It goes to the Recycle Bin."
    } else {
        "It is deleted for good."
    };
    let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    if is_folder {
        return match super::folders::count_files(file) {
            (0, 0) => format!("The folder is empty. {place}"),
            (notes, 0) => format!("With {}. {place}", count(notes, "note")),
            (0, others) => format!("With {}. {place}", count(others, "file")),
            (notes, others) => {
                format!("With {} and {}. {place}", count(notes, "note"), count(others, "other file"))
            }
        };
    }
    match if is_note(file) { app.graph.backlinks_for(file).len() } else { 0 } {
        0 => place.to_string(),
        1 => format!("1 note links to it. {place}"),
        n => format!("{n} notes link to it. {place}"),
    }
}

pub(super) fn move_to(app: &mut App, note: &Path, folder: &str) -> Result<(), String> {
    if note.is_dir() {
        let relinked = super::folders::move_into(app, note, folder)?;
        app.status = format!("Moved to {}{}", folder_label(folder), super::relinked_note(relinked));
        return Ok(());
    }
    let new = super::validate_move_target(&app.vault_root, note, folder)?;
    if super::same_note(&app.vault_root, note, &new) {
        return Err("The note is already in this folder".to_string());
    }
    let is_blocked = |app: &App, note: &Path| {
        let path = vault_config::relative(&app.vault_root, note);
        vault_config::is_inside_any(&path, &app.vault_config.ai_blocked)
    };
    let was_blocked = is_blocked(app, note);
    let relinked = relocate(app, note, &new)?;
    let opened = if was_blocked && !is_blocked(app, &new) { " · AI tools can see it now" } else { "" };
    app.status =
        format!("Moved to {}{}{opened}", folder_label(folder), super::relinked_note(relinked));
    Ok(())
}

/// Opens the menu on a right-click on `element`.
pub fn with_menu<'a>(element: impl Into<Element<'a, Message>>, file: &Path) -> Element<'a, Message> {
    mouse_area(element)
        .on_right_press(Message::File(Event::Show(file.to_path_buf())))
        .into()
}

fn delete_button<'a>(p: theme::PaletteTokens) -> Element<'a, Message> {
    button(
        row![icons::icon(IconKind::Close, 13.0, p.danger), text("Delete…").size(12).color(p.danger)]
            .spacing(9)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([5, 8])
    .style(theme::ghost_button)
    .on_press(Message::File(Event::AskDelete))
    .into()
}

pub fn view(app: &App, p: theme::PaletteTokens) -> Option<Element<'_, Message>> {
    let menu = app.extra.file_menu.as_ref()?;
    let file = &menu.file;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name.strip_suffix(".md").unwrap_or(&name);
    let send = Message::File;
    let action = |icon: IconKind, label: String, event: Event| {
        button(
            row![icons::icon(icon, 13.0, p.text_muted), text(label).size(12)]
                .spacing(9)
                .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([5, 8])
        .style(theme::ghost_button)
        .on_press(send(event))
    };
    let line = || {
        container(container(Space::new()).width(Length::Fill).height(1).style(theme::table_line))
            .padding([3, 4])
    };
    let field = |placeholder: &'static str, value: &str| {
        container(
            text_input(placeholder, value)
                .id(input_id())
                .on_input(|typed| Message::File(Event::Typed(typed)))
                .on_submit(send(Event::Confirm))
                .padding([5, 8])
                .size(12)
                .style(theme::borderless_input),
        )
        .style(theme::search_box_container)
    };
    let title = |label: String| container(text(label).size(11).color(p.text_quiet)).padding([2, 8]);

    let mut card = match &menu.page {
        Page::Actions if menu.is_folder => column![
            title(super::truncate_ellipsis(name, 32)),
            action(IconKind::Plus, "New note".into(), Event::AskNote),
            action(IconKind::FolderPlus, "New folder".into(), Event::AskSubfolder),
            line(),
            action(IconKind::Palette, "Color and icon…".into(), Event::Look),
            action(IconKind::PenLine, "Rename…".into(), Event::AskName),
            action(IconKind::FolderLink, "Move to…".into(), Event::AskFolder),
            line(),
            action(IconKind::Clipboard, "Copy path".into(), Event::CopyPath),
            action(IconKind::ExternalLink, "Show in Explorer".into(), Event::ShowInExplorer),
            line(),
            delete_button(p),
        ],
        Page::Actions => {
            let mut list = column![
                title(super::truncate_ellipsis(name, 32)),
                action(IconKind::BookOpen, "Open".into(), Event::Open),
            ];
            if is_note(file) {
                let is_marked = super::is_bookmarked(app, file);
                let mark = if is_marked { "Remove bookmark" } else { "Bookmark" };
                list = list
                    .push(action(IconKind::PanelRight, "Open to the side".into(), Event::OpenBeside))
                    .push(action(IconKind::ExternalLink, "Open in new window".into(), Event::NewWindow))
                    .push(action(IconKind::Copy, "Make a copy".into(), Event::Duplicate))
                    .push(action(IconKind::Bookmark, mark.into(), Event::Bookmark))
                    .push(line())
                    .push(action(IconKind::PenLine, "Rename…".into(), Event::AskName))
                    .push(action(IconKind::FolderLink, "Move to…".into(), Event::AskFolder));
            }
            list.push(line())
                .push(action(IconKind::Link, "Copy link".into(), Event::CopyLink))
                .push(is_note(file).then(|| action(IconKind::Link, "Copy link for other apps".into(), Event::CopyAppLink)))
                .push(action(IconKind::Clipboard, "Copy path".into(), Event::CopyPath))
                .push(action(IconKind::ExternalLink, "Show in Explorer".into(), Event::ShowInExplorer))
                .push(line())
                .push(delete_button(p))
        }
        Page::NewNote(typed) => {
            column![title("Name of the note, then Enter".into()), field("Name", typed)].spacing(4)
        }
        Page::NewFolder(typed) => {
            column![title("Name of the folder, then Enter".into()), field("Name", typed)].spacing(4)
        }
        Page::Rename(typed) => {
            column![title("New name, then Enter".into()), field("Name", typed)].spacing(4)
        }
        Page::Move(typed) => {
            let mut list = column![
                title(format!("Move {}", super::truncate_ellipsis(name, 26))),
                field("Folder", typed),
            ]
            .spacing(2);
            let found = folders(app, file, typed);
            let is_new = !typed.trim().is_empty()
                && !found.iter().any(|folder| folder.eq_ignore_ascii_case(typed.trim()));
            for folder in found {
                let label = super::truncate_ellipsis(&folder_label(&folder), 34);
                list = list.push(action(IconKind::Files, label, Event::MoveTo(folder)));
            }
            if is_new {
                let label = format!("New: {}", super::truncate_ellipsis(typed.trim(), 28));
                let folder = typed.trim().to_string();
                list = list.push(action(IconKind::FolderPlus, label, Event::MoveTo(folder)));
            }
            list
        }
        Page::Delete(warning) => {
            column![
                container(
                    column![
                        text(format!("Delete {}?", super::truncate_ellipsis(name, 26))).size(12),
                        text(warning.clone()).size(11).color(p.text_muted),
                    ]
                    .spacing(3),
                )
                .padding([4, 8]),
                row![
                    button(text("Delete").size(12).color(p.danger))
                        .padding([4, 12])
                        .style(theme::ghost_button_active)
                        .on_press(send(Event::Confirm)),
                    button(text("Cancel").size(12))
                        .padding([4, 12])
                        .style(theme::ghost_button)
                        .on_press(send(Event::Close)),
                ]
                .spacing(6)
                .padding([0, 8]),
            ]
            .spacing(6)
        }
    };
    if let Some(problem) = &menu.problem {
        card = card.push(container(text(problem.clone()).size(11).color(p.danger)).padding([3, 8]));
    }

    let size = Size::new(WIDTH, HEIGHT);
    let at = super::clamp_popup_pos(menu.at, size.width, size.height, app.window_size);
    let card = mouse_area(
        container(card).width(WIDTH).padding(5).style(theme::floating_popover_container),
    )
    .on_press(Message::Noop);
    let close = || Message::File(Event::Close);
    let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(close())
        .on_right_press(close());
    let placed = container(card).padding(Padding::ZERO.top(at.y).left(at.x));
    Some(stack![iced::widget::opaque(backdrop), placed].into())
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    /// A vault with `A.md` (open, links to B), `sub/B.md`, `sub/C.md` and a picture.
    fn vault_app() -> (tempfile::TempDir, App, [PathBuf; 3]) {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let notes = [root.join("A.md"), root.join("sub").join("B.md"), root.join("sub").join("C.md")];
        let texts = ["see [[B|b]] and [[sub/B]]\n", "# B\n", "[[B#Part]]\n"];
        let mut app = test_app(texts[0]);
        for (note, text) in notes.iter().zip(texts) {
            vault::write_note(note, text).expect("note");
            app.graph.update_note(note.clone(), text);
        }
        app.vault_root = root;
        super::super::folders::rescan(&mut app);
        app.notes = notes.to_vec();
        app.selected_note = Some(notes[0].clone());
        app.open_tabs = vec![notes[0].clone(), notes[1].clone()];
        (dir, app, notes)
    }

    fn go(app: &mut App, file: &Path, events: Vec<Event>) {
        let _ = update(app, Event::Show(file.to_path_buf()));
        for event in events {
            let _ = update(app, event);
        }
    }

    #[test]
    fn a_closed_note_can_be_renamed_and_links_follow() {
        let (_dir, mut app, [a, b, c]) = vault_app();
        let steps = vec![Event::AskName, Event::Typed("New name".into()), Event::Confirm];
        go(&mut app, &b, steps);
        let new = b.with_file_name("New name.md");
        assert!(new.exists() && !b.exists());
        assert!(app.extra.file_menu.is_none());
        assert_eq!(app.notes, [a.clone(), c.clone(), new.clone()]);
        assert_eq!(app.open_tabs, [a.clone(), new]);
        // The open note links to it, so its text changes on screen and on disk.
        let expected = "see [[New name|b]] and [[sub/New name]]\n";
        assert_eq!(app.selected_note, Some(a.clone()));
        assert_eq!(app.editor.as_str(), expected);
        assert_eq!(std::fs::read_to_string(&a).expect("a"), expected);
        assert_eq!(std::fs::read_to_string(&c).expect("c"), "[[New name#Part]]\n");
        assert!(!app.is_dirty && app.status.contains("links updated in 2 notes"), "{}", app.status);
    }

    #[test]
    fn file_links_follow_a_moved_note() {
        let (dir, mut app, [a, b, c]) = vault_app();
        for (note, text) in [(&a, "[b](sub/B.md)\n"), (&b, "[c](C.md) [a](../A.md)\n")] {
            vault::write_note(note, text).expect("note");
            app.graph.update_note(note.clone(), text);
        }
        app.editor = NoteText::new("[b](sub/B.md)\n");
        go(&mut app, &b, vec![Event::AskFolder, Event::MoveTo("x y".into())]);
        let moved = dir.path().join("x y").join("B.md");
        assert_eq!(std::fs::read_to_string(&moved).expect("b"), "[c](../sub/C.md) [a](../A.md)\n");
        assert_eq!(app.editor.as_str(), "[b](x%20y/B.md)\n");
        assert!(app.graph.backlinks_for(&c).contains(&moved));
    }

    #[test]
    fn a_name_that_exists_is_refused_and_the_menu_stays() {
        let (_dir, mut app, [_, b, c]) = vault_app();
        go(&mut app, &b, vec![Event::AskName, Event::Typed("c".into()), Event::Confirm]);
        let menu = app.extra.file_menu.clone().expect("still open");
        assert!(menu.problem.is_some_and(|problem| problem.contains("already exists")));
        assert!(b.exists() && c.exists());
        let _ = update(&mut app, Event::Close);
        assert!(app.extra.file_menu.is_none());
    }

    #[test]
    fn notes_move_to_a_folder_that_fits_or_a_new_one() {
        let (dir, mut app, [a, b, _]) = vault_app();
        assert_eq!(folders(&app, &a, ""), ["", "sub"]);
        assert_eq!(folders(&app, &dir.path().join("sub"), ""), [""]);
        go(&mut app, &a, vec![Event::AskFolder, Event::Typed("su".into()), Event::Confirm]);
        let moved = dir.path().join("sub").join("A.md");
        assert!(moved.exists() && !a.exists());
        assert_eq!(app.selected_note, Some(moved));
        go(&mut app, &b, vec![Event::AskFolder, Event::MoveTo("x/y".into())]);
        assert!(dir.path().join("x").join("y").join("B.md").exists());
        // Unchanged places and places outside of the vault are refused.
        let c = dir.path().join("sub").join("C.md");
        for folder in ["sub", "../out"] {
            go(&mut app, &c, vec![Event::MoveTo(folder.into())]);
            assert!(app.extra.file_menu.as_ref().is_some_and(|menu| menu.problem.is_some()));
        }
        assert!(c.exists());
    }

    #[test]
    fn copies_and_deletes_leave_the_open_note_alone() {
        let (dir, mut app, [a, b, _]) = vault_app();
        let copy = |number| dir.path().join("sub").join(format!("B {number}.md"));
        go(&mut app, &b, vec![Event::Duplicate]);
        go(&mut app, &b, vec![Event::Duplicate]);
        assert_eq!(std::fs::read_to_string(copy(2)).expect("copy"), "# B\n");
        assert!(app.notes.contains(&copy(1)) && app.notes.contains(&copy(2)));

        // Asking does not delete yet.
        go(&mut app, &b, vec![Event::AskDelete]);
        assert!(b.exists());
        go(&mut app, &b, vec![Event::AskDelete, Event::Confirm]);
        assert!(!b.exists() && !app.notes.contains(&b));
        assert_eq!(app.open_tabs, [a.clone()]);
        assert_eq!((app.selected_note.clone(), app.editor.as_str().is_empty()), (Some(a.clone()), false));
        go(&mut app, &a, vec![Event::AskDelete, Event::Confirm]);
        assert!(!a.exists() && app.selected_note.is_none() && app.blocks.is_empty());
    }

    #[test]
    fn links_have_a_folder_only_if_needed() {
        let (dir, mut app, [a, b, _]) = vault_app();
        assert_eq!(link_to(&app, &b), "[[B]]");
        app.notes.push(dir.path().join("b.md"));
        assert_eq!(link_to(&app, &b), "[[sub/B]]");
        assert_eq!(link_to(&app, &a), "[[A]]");
        assert_eq!(link_to(&app, &dir.path().join("x").join("p.png")), "![[p.png]]");
    }

    #[test]
    fn folders_have_their_own_actions() {
        let (dir, mut app, [_, b, _]) = vault_app();
        let sub = dir.path().join("sub");
        go(&mut app, &sub, vec![Event::AskNote, Event::Typed("Fresh".into()), Event::Confirm]);
        assert_eq!(app.selected_note, Some(sub.join("Fresh.md")));
        go(&mut app, &sub, vec![Event::AskSubfolder, Event::Typed("deep".into()), Event::Confirm]);
        assert!(sub.join("deep").is_dir());
        go(&mut app, &sub, vec![Event::AskDelete]);
        let page = app.extra.file_menu.as_ref().map(|menu| menu.page.clone());
        assert!(matches!(page, Some(Page::Delete(text)) if text.starts_with("With 3 notes.")));
        go(&mut app, &sub, vec![Event::AskName, Event::Typed("top".into()), Event::Confirm]);
        assert!(dir.path().join("top").join("B.md").exists() && !b.exists());
        go(&mut app, &dir.path().join("top"), vec![Event::Look]);
        assert!(app.extra.folder_menu.is_some() && app.extra.file_menu.is_none());
    }

    #[test]
    fn unsaved_text_is_kept_when_the_open_note_moves() {
        let (_dir, mut app, [a, ..]) = vault_app();
        app.editor = NoteText::new("changed [[B]]\n");
        super::super::mark_dirty(&mut app);
        go(&mut app, &a, vec![Event::AskName, Event::Typed("Z".into()), Event::Confirm]);
        let text = std::fs::read_to_string(a.with_file_name("Z.md")).expect("moved");
        assert_eq!(text, "changed [[B]]\n");
    }
}
