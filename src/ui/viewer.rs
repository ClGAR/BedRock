//! Files that are not notes, shown in the place of the note: pictures, bases and canvases.

use std::path::{Path, PathBuf};

use iced::futures::channel::oneshot;
use iced::widget::{Space, button, container, row, scrollable, text, text_editor};
use iced::{Alignment, Element, Length, Point, Task, Vector};

use super::gallery::{self, Gallery};
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, base, cards, links};
use crate::{vault, vault_config};

#[derive(Debug, Clone)]
pub enum Event {
    /// Shows a file.
    Open(PathBuf),
    /// Opens the file in its own program.
    OpenOutside,
    NewBase,
    NewCanvas,
    Gallery(gallery::Event),
    BaseNotes(PathBuf, Vec<base::Note>),
    BaseView(usize),
    BasePage(usize),
    BaseSort(usize),
    AddCard,
    AddCardAt(Point),
    ShowAll,
    SelectCard(Option<usize>),
    OpenCard(usize),
    MoveCard(usize, Vector),
    RemoveCard,
    CardText(text_editor::Action),
}

enum Content {
    Picture(links::PictureRef, Gallery),
    Base(Box<base::Open>),
    /// With the text of the file as it was last read or written.
    Canvas(Box<cards::Board>, String),
    Problem(String),
}

pub struct Viewer {
    pub path: PathBuf,
    content: Content,
}

/// Whether the app can show this file itself.
pub fn can_show(path: &Path) -> bool {
    super::platform::is_picture(path) || has_type(path, "base") || has_type(path, "canvas")
}

fn has_type(path: &Path, wanted: &str) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

fn open(app: &mut App, path: PathBuf) -> Task<Message> {
    super::flush_all_pending_saves(app);
    let mut task = Task::none();
    let content = if super::platform::is_picture(&path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut gallery = Gallery::default();
        gallery.follow(Some(&path));
        let target = vault_config::relative(&app.vault_root, &path);
        Content::Picture(links::PictureRef { target, label: name, size: None }, gallery)
    } else {
        match vault::read_note(&path) {
            Err(err) => Content::Problem(format!("This file could not be read: {err}")),
            Ok(source) if has_type(&path, "base") => {
                task = read_notes(app, &path);
                Content::Base(Box::new(base::Open::new(&source)))
            }
            Ok(source) => match cards::Board::read(&source) {
                Some(board) => Content::Canvas(Box::new(board), source),
                None => Content::Problem("This canvas file is damaged, so it is left as it is.".into()),
            },
        }
    };
    app.extra.viewer = Some(Viewer { path, content });
    app.mode = ViewMode::File;
    task
}

fn read_notes(app: &App, path: &Path) -> Task<Message> {
    let (tx, rx) = oneshot::channel();
    let (root, notes, path) = (app.vault_root.clone(), app.notes.clone(), path.to_path_buf());
    let _ = std::thread::Builder::new().name("base".into()).spawn(move || {
        let _ = tx.send(base::read_notes(&root, &notes));
    });
    Task::perform(rx, move |notes| Message::Viewer(Event::BaseNotes(path.clone(), notes.unwrap_or_default())))
}

/// Makes a new file with a free name in the folder for new notes and shows it.
fn create(app: &mut App, extension: &str, source: &str) -> Task<Message> {
    let folder = vault_config::clean_folder(&app.vault_config.new_note_folder).unwrap_or_default();
    let folder: PathBuf = app.vault_root.join(folder).components().collect();
    let name = |number: usize| match number {
        1 => format!("Untitled.{extension}"),
        number => format!("Untitled {number}.{extension}"),
    };
    let Some(path) = (1..1000).map(|number| folder.join(name(number))).find(|path| !path.exists()) else {
        return Task::none();
    };
    if let Err(err) = vault::write_note(&path, source) {
        app.status = format!("The file could not be created: {err}");
        return Task::none();
    }
    super::folders::rescan(app);
    open(app, path)
}

/// Writes the open canvas, unless another program changed the file in the meantime.
fn save(app: &mut App) {
    let Some(Viewer { path, content: Content::Canvas(board, known) }) = &mut app.extra.viewer else {
        return;
    };
    let source = board.write();
    if source == *known {
        return;
    }
    let on_disk = vault::read_note(path).unwrap_or_default();
    if on_disk != *known {
        if let Some(changed) = cards::Board::read(&on_disk) {
            **board = changed;
            *known = on_disk;
        }
        app.status = "The canvas was changed by another program and is loaded again".into();
        return;
    }
    match vault::write_note(path, &source) {
        Ok(()) => *known = source,
        Err(err) => app.status = format!("Save failed: {err}"),
    }
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Open(path) if can_show(&path) => return open(app, path),
        Event::Open(path) => return Task::done(Message::OpenExternalAsset(path)),
        Event::NewBase => return create(app, "base", base::NEW_FILE),
        Event::NewCanvas => return create(app, "canvas", "{\n\t\"nodes\":[],\n\t\"edges\":[]\n}"),
        _ => {}
    }
    let (root, scale) = (app.vault_root.clone(), super::extras::pixel_scale(app));
    let Some(viewer) = &mut app.extra.viewer else {
        return Task::none();
    };
    match (event, &mut viewer.content) {
        (Event::OpenOutside, _) => return Task::done(Message::OpenExternalAsset(viewer.path.clone())),
        (Event::Gallery(event), Content::Picture(_, gallery)) => {
            return gallery.update(event, &root, scale).map(wrap_gallery);
        }
        (Event::BaseNotes(path, notes), Content::Base(base)) if path == viewer.path => {
            base.notes = Some(notes);
            base.refresh();
        }
        (Event::BaseView(view), Content::Base(base)) => {
            base.view = view;
            base.sort = None;
            base.refresh();
        }
        (Event::BasePage(page), Content::Base(base)) => base.page = page,
        (Event::BaseSort(column), Content::Base(base)) => {
            // Up, down, then the order of the file again.
            base.sort = match base.sort {
                Some((sorted, false)) if sorted == column => Some((column, true)),
                Some((sorted, true)) if sorted == column => None,
                _ => Some((column, false)),
            };
            base.refresh();
        }
        (event, Content::Canvas(board, _)) => {
            match event {
                Event::AddCard => board.add(board.free_place()),
                Event::AddCardAt(at) => board.add(at),
                Event::ShowAll => board.shown += 1,
                Event::SelectCard(card) if card != board.selected => board.select(card),
                Event::MoveCard(card, by) => board.move_by(card, by),
                Event::RemoveCard => board.remove(),
                Event::CardText(action) => {
                    board.editor.perform(action);
                    board.take_text();
                }
                Event::OpenCard(card) => {
                    let target = board.target(card).map(ToString::to_string);
                    return target.map_or_else(Task::none, |target| open_target(app, &target));
                }
                _ => {}
            }
            save(app);
        }
        _ => {}
    }
    Task::none()
}

/// Opens what a card shows: a note, another file or a web page.
fn open_target(app: &mut App, target: &str) -> Task<Message> {
    if target.contains("://") {
        return super::open_link(app, target);
    }
    let path: PathBuf = app.vault_root.join(target).components().collect();
    if !path.starts_with(&app.vault_root) || !path.is_file() {
        app.status = format!("File not found: {target}");
        return Task::none();
    }
    if app.notes.contains(&path) {
        return Task::done(Message::SelectNote(path));
    }
    if can_show(&path) {
        return open(app, path);
    }
    super::show_in_explorer(app, &path);
    Task::none()
}

fn wrap_gallery(message: Message) -> Message {
    match message {
        Message::Gallery(event) => Message::Viewer(Event::Gallery(event)),
        other => other,
    }
}

pub fn view(app: &App, p: PaletteTokens) -> Element<'_, Message> {
    let Some(viewer) = &app.extra.viewer else {
        return Space::new().into();
    };
    let content: Element<'_, Message> = match &viewer.content {
        Content::Picture(picture, gallery) => {
            let picture = gallery.view(picture.clone(), p).map(wrap_gallery);
            scrollable(container(picture).padding(24).width(Length::Fill))
                .direction(theme::scrollbar()).style(theme::subtle_scrollable)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
        Content::Base(base) => base.view(p),
        Content::Canvas(board, _) => board.view(p),
        Content::Problem(problem) => {
            container(text(problem.as_str()).size(13).color(p.text_muted)).center(Length::Fill).into()
        }
    };
    container(content).width(Length::Fill).height(Length::Fill).style(theme::canvas_container).into()
}

/// Name of the file and a button for its own program.
pub fn header(app: &App, p: PaletteTokens) -> Element<'_, Message> {
    let path = app.extra.viewer.as_ref().map(|viewer| viewer.path.as_path()).unwrap_or(Path::new(""));
    let name = vault_config::relative(&app.vault_root, path);
    row![
        text(name).size(13).color(p.text_primary).wrapping(text::Wrapping::None),
        Space::new().width(Length::Fill),
        button(text("Open in its program").size(12))
            .padding([4, 8])
            .style(theme::ghost_button)
            .on_press(Message::Viewer(Event::OpenOutside)),
    ]
    .width(Length::Fill)
    .align_y(Alignment::Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update};
    use super::*;

    #[test]
    fn files_open_and_canvases_are_saved() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let note = root.join("N.md");
        vault::write_note(&note, "---\nn: 4\n---\ntext").expect("note");
        let mut app = test_app("");
        app.vault_root = root.clone();
        app.notes = vec![note.clone()];

        let _ = update(&mut app, Message::Viewer(Event::NewCanvas));
        let file = root.join("Untitled.canvas");
        assert_eq!(app.mode, ViewMode::File);
        assert!(app.assets.iter().any(|(path, _)| *path == file));
        let _ = update(&mut app, Message::Viewer(Event::AddCard));
        let _ = update(&mut app, Message::Viewer(Event::MoveCard(0, Vector::new(30.0, 0.0))));
        let source = std::fs::read_to_string(&file).expect("saved");
        assert!(source.contains("\"x\":30"), "{source}");
        let _ = view(&app, theme::current());

        // Another program changed the file: its text wins.
        let changed = source.replace("\"x\":30", "\"x\":77");
        std::fs::write(&file, &changed).expect("outside");
        let _ = update(&mut app, Message::Viewer(Event::MoveCard(0, Vector::new(1.0, 0.0))));
        assert_eq!(std::fs::read_to_string(&file).expect("read"), changed);
        let _ = update(&mut app, Message::Viewer(Event::MoveCard(0, Vector::new(1.0, 0.0))));
        assert!(std::fs::read_to_string(&file).expect("read").contains("\"x\":78"));

        // A damaged file is never written.
        std::fs::write(&file, "{ no").expect("damage");
        let _ = update(&mut app, Message::Viewer(Event::Open(file.clone())));
        let _ = update(&mut app, Message::Viewer(Event::AddCard));
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "{ no");

        let _ = update(&mut app, Message::Viewer(Event::NewBase));
        let path = app.extra.viewer.as_ref().map(|viewer| viewer.path.clone()).expect("viewer");
        let notes = base::read_notes(&root, &app.notes);
        let _ = update(&mut app, Message::Viewer(Event::BaseNotes(path, notes)));
        let _ = update(&mut app, Message::Viewer(Event::BaseSort(0)));
        let _ = view(&app, theme::current());
        let _ = update(&mut app, Message::SelectNote(note));
        assert_eq!(app.mode, ViewMode::Note);
    }
}
