//! Two notes side by side. Only one of them is edited at a time: it is the open note of the
//! app, and the other one waits here. A click into the other one makes them change roles.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Task};

use super::blocks::{self, Block, NoteLook};
use super::gallery::Gallery;
use super::icons::{self, IconKind};
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, previews};
use crate::vault;

/// The note that is not edited at the moment.
pub struct Split {
    pub path: PathBuf,
    pub text: String,
    blocks: Vec<Block>,
    folds: HashSet<u64>,
    toggled: Vec<usize>,
    gallery: Gallery,
    pub is_left: bool,
}

impl Split {
    fn new(path: PathBuf, text: String, is_left: bool) -> Self {
        let mut gallery = Gallery::default();
        gallery.follow(Some(&path));
        let blocks = blocks::parse_blocks(&text);
        Self { path, text, blocks, folds: HashSet::new(), toggled: Vec::new(), gallery, is_left }
    }
}

/// Whether the edited note is on the right.
pub fn is_right(app: &App) -> bool {
    app.extra.split.as_ref().is_some_and(|split| split.is_left)
}

/// Splits the view, with `path` or the same note on the right, or ends the split.
pub fn toggle(app: &mut App) {
    if app.extra.split.take().is_none() {
        open(app, None);
    }
}

/// Opens a note next to the current one.
pub fn open(app: &mut App, path: Option<PathBuf>) {
    super::flush_all_pending_saves(app);
    let Some(current) = app.selected_note.clone() else {
        app.status = "Open a note first".into();
        return;
    };
    match &app.extra.split {
        // The new note goes to the other side of the one that is edited.
        Some(_) => swap(app),
        None => app.extra.split = Some(Split::new(current, app.editor.text(), true)),
    }
    if let Some(path) = path {
        app.mode = ViewMode::Note;
        super::open_note_in_tab(app, path, true);
    }
}

/// Makes the other note the edited one.
fn swap(app: &mut App) {
    super::flush_all_pending_saves(app);
    let (Some(old), Some(split)) = (app.selected_note.clone(), app.extra.split.take()) else {
        return;
    };
    let waiting = Split {
        path: old,
        text: app.editor.text(),
        blocks: std::mem::take(&mut app.blocks),
        folds: std::mem::take(&mut app.extra.folds),
        toggled: std::mem::take(&mut app.extra.toggled),
        gallery: std::mem::take(&mut app.extra.gallery),
        is_left: !split.is_left,
    };
    app.mode = ViewMode::Note;
    app.last_content_mode = ViewMode::Note;
    // It is on the screen already, so it must not jump to its start.
    let opened = app.extra.opened;
    super::open_note_in_tab(app, split.path, true);
    app.extra.opened = opened;
    app.extra.folds = split.folds;
    app.extra.gallery = split.gallery;
    app.extra.split = Some(waiting);
}

/// Takes over a changed text of the other note.
pub fn note_changed(app: &mut App, path: &Path, text: &str) {
    app.extra.cloud.touch();
    app.extra.categories.touch();
    if let Some(split) = app.extra.split.as_mut().filter(|split| split.path == path && split.text != text) {
        split.text = text.to_string();
        split.blocks = blocks::parse_blocks(text);
    }
}

pub fn note_moved(app: &mut App, old: &Path, new: &Path) {
    if let Some(split) = app.extra.split.as_mut().filter(|split| split.path == old) {
        split.path = new.to_path_buf();
        split.gallery.follow(Some(new));
    }
}

/// Before each redraw: the split ends with its note.
pub fn refresh(app: &mut App) {
    let is_gone = |split: &Split| app.selected_note.is_none() || !app.notes.contains(&split.path);
    if app.extra.split.as_ref().is_some_and(is_gone) {
        app.extra.split = None;
    }
    if let Some(split) = &mut app.extra.split {
        split.toggled = blocks::toggled_blocks(&split.blocks, &split.folds);
    }
}

/// A message from the other note.
pub fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Gallery(event) => {
            let scale = super::extras::pixel_scale(app);
            let root = app.vault_root.clone();
            let Some(split) = &mut app.extra.split else {
                return Task::none();
            };
            split.gallery.update(event, &root, scale).map(wrap)
        }
        Message::Preview(event) => previews::update(app, event),
        Message::Noop => Task::none(),
        message => {
            swap(app);
            super::handle_message(app, message)
        }
    }
}

fn wrap(message: Message) -> Message {
    Message::OtherPane(Box::new(message))
}

/// The other note, with its name and a button to close it.
pub fn view<'a>(app: &'a App, look: NoteLook<'a>, p: PaletteTokens) -> Option<Element<'a, Message>> {
    let split = app.extra.split.as_ref()?;
    let is_same = app.selected_note.as_ref() == Some(&split.path);
    let look = NoteLook {
        blocks: if is_same { &app.blocks } else { &split.blocks },
        toggled: &split.toggled,
        gallery: &split.gallery,
        editing_block: None,
        found_block: None,
        is_right: !split.is_left,
        ..look
    };
    let source = if is_same { app.editor.as_str() } else { &split.text };
    let header = row![
        text(super::note_title(&split.path)).size(13).color(p.text_muted).wrapping(text::Wrapping::None),
        Space::new().width(Length::Fill),
        super::hint(button(icons::icon(IconKind::Close, 13.0, p.text_muted))
            .padding([4, 6])
            .style(theme::ghost_button)
            .on_press(Message::ToggleSplit), "Close this side", iced::widget::tooltip::Position::Bottom),
    ]
    .align_y(Alignment::Center)
    .padding([0, 12]);
    let header = mouse_area(
        container(header)
            .width(Length::Fill)
            .height(super::HEADER_HEIGHT)
            .align_y(Alignment::Center)
            .style(theme::header_canvas_container),
    )
    .on_press(wrap(Message::CommitBlockEdit));
    let cover = None;
    let note = blocks::view_blocks(look, super::view_inline_properties(app, p, source), cover).map(wrap);
    // Built like the pane of the edited note, so that both keep their place when they swap.
    let content = iced::widget::stack![note].width(Length::Fill).height(Length::Fill);
    Some(column![header, content].width(Length::Fill).height(Length::Fill).into())
}

/// Reads the other note again, for example after links in it changed.
pub fn reload(app: &mut App) {
    let Some(path) = app.extra.split.as_ref().map(|split| split.path.clone()) else {
        return;
    };
    if let Ok(text) = vault::read_note(&path) {
        note_changed(app, &path, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update};
    use super::*;

    #[test]
    fn two_notes_are_edited_in_turn() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let (one, two) = (root.join("One.md"), root.join("Two.md"));
        vault::write_note(&one, "# A\none\n").expect("one");
        vault::write_note(&two, "# B\ntwo\n").expect("two");
        let mut app = test_app("");
        app.vault_root = root.clone();
        app.notes = vec![one.clone(), two.clone()];
        let _ = update(&mut app, Message::SelectNote(one.clone()));
        open(&mut app, Some(two.clone()));
        let sides = |app: &App| {
            let split = app.extra.split.as_ref().expect("split");
            (app.selected_note.clone().expect("note"), split.path.clone(), is_right(app))
        };
        assert_eq!(sides(&app), (two.clone(), one.clone(), true));

        // Folding and typing in the other note.
        let _ = update(&mut app, Message::OtherPane(Box::new(Message::ToggleFold(0))));
        assert_eq!(sides(&app), (one.clone(), two.clone(), false));
        assert_eq!(app.extra.toggled, [0]);
        let opened = app.extra.opened;
        let _ = update(&mut app, Message::OtherPane(Box::new(Message::EditBlock(1))));
        assert_eq!((sides(&app).0, app.editing_block, app.extra.opened), (two.clone(), Some(1), opened));
        let _ = update(&mut app, Message::OtherPane(Box::new(Message::CommitBlockEdit)));
        assert_eq!(app.extra.toggled, [0], "folds stay with their note");

        // The same note on both sides follows what is typed; another program can change it too.
        note_changed(&mut app, &two, "new\n");
        assert_eq!(app.extra.split.as_ref().map(|split| split.text.as_str()), Some("new\n"));
        assert!(view(&app, super::super::note_look(&app, theme::current()), theme::current()).is_some());

        note_moved(&mut app, &two, &root.join("Three.md"));
        let _ = update(&mut app, Message::Noop);
        assert!(app.extra.split.is_none(), "it ends when its note is gone");
        let _ = update(&mut app, Message::ToggleSplit);
        assert!(app.extra.split.is_some());
        let _ = update(&mut app, Message::ToggleSplit);
        assert!(app.extra.split.is_none());
    }
}
