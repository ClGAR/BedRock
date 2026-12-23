//! The text of the open note.

use std::cell::OnceCell;

use iced::widget::text_editor::{Action, Content, Cursor};

/// The text of the open note, with an editor for it only while source mode is open. Making
/// the editor lays out the whole note, which takes a second for a very long one.
#[derive(Default)]
pub struct NoteText {
    text: String,
    editor: Option<Content>,
    /// Words and characters, counted when they are first asked for.
    counts: OnceCell<(usize, usize)>,
}

impl NoteText {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Number of words and characters.
    pub fn counts(&self) -> (usize, usize) {
        *self
            .counts
            .get_or_init(|| (self.text.split_whitespace().count(), self.text.chars().count()))
    }

    /// Makes the source editor or takes it away.
    pub fn show_editor(&mut self, is_shown: bool) {
        if !is_shown {
            self.editor = None;
        } else if self.editor.is_none() {
            self.editor = Some(Content::with_text(&self.text));
        }
    }

    /// The source editor, if source mode is open.
    pub fn editor(&self) -> Option<&Content> {
        self.editor.as_ref()
    }

    /// Changes the text through the editor.
    pub fn edit<T>(&mut self, change: impl FnOnce(&mut Content) -> T) -> T {
        self.show_editor(true);
        let editor = self.editor.get_or_insert_with(Content::new);
        let result = change(editor);
        self.text = editor.text();
        self.counts.take();
        result
    }

    pub fn perform(&mut self, action: Action) {
        if action.is_edit() {
            self.edit(|editor| editor.perform(action));
        } else {
            self.show_editor(true);
            if let Some(editor) = &mut self.editor {
                editor.perform(action);
            }
        }
    }

    /// Line of the cursor in source mode, the first one otherwise.
    pub fn cursor_line(&self) -> usize {
        self.editor.as_ref().map_or(0, |editor| editor.cursor().position.line)
    }

    pub fn move_to(&mut self, cursor: Cursor) {
        self.show_editor(true);
        if let Some(editor) = &mut self.editor {
            editor.move_to(cursor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::text_editor::Edit;

    #[test]
    fn the_editor_and_the_text_stay_the_same() {
        for text in ["", "a", "a\n", "a\r\nb\r\n", "\n\n"] {
            let mut note = NoteText::new(text);
            assert!(note.editor().is_none());
            note.show_editor(true);
            note.perform(Action::SelectAll);
            assert_eq!(note.text(), text);
            assert_eq!(note.editor().map(Content::text).as_deref(), Some(text));
        }
        let mut note = NoteText::new("ab\n");
        note.perform(Action::Edit(Edit::Insert('x')));
        assert_eq!((note.as_str(), note.counts()), ("xab\n", (1, 4)));
        note.perform(Action::Edit(Edit::Insert(' ')));
        assert_eq!((note.as_str(), note.counts()), ("x ab\n", (2, 5)));
        note.show_editor(false);
        assert_eq!((note.as_str(), note.cursor_line()), ("x ab\n", 0));
    }
}
