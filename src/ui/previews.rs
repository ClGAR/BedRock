//! Parts of other notes shown in this one: embedded notes and the window over a link.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::futures::channel::oneshot;
use iced::widget::{Space, column, container, mouse_area, scrollable, text};
use iced::{Element, Length, Padding, Point, Size, Task};

use super::blocks::{self, Block, NoteLook};
use super::{App, Message, theme};
use crate::{graph, search, vault};

const WINDOW: Size = Size::new(420.0, 320.0);
/// Time to move the mouse from the link into the window.
const CLOSE_AFTER: Duration = Duration::from_millis(500);
const MAX_BLOCKS: usize = 60;

#[derive(Debug, Clone)]
pub enum Event {
    /// An embedded note came near the screen.
    Load(String),
    /// The mouse rests on a link to a note.
    Rest(String),
    Leave,
    /// The mouse went into the window.
    Enter,
    /// The mouse left the window.
    Exit,
    CloseIfDue,
}

/// A part of a note.
pub struct Excerpt {
    pub path: PathBuf,
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Default)]
pub struct Previews {
    /// By link target. `None` for a note that does not exist.
    pub excerpts: HashMap<String, Option<Excerpt>>,
    window: Option<(String, Point)>,
    pub closes_at: Option<Instant>,
    /// The mouse is in the window.
    is_inside: bool,
}

impl Previews {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_open(&self) -> bool {
        self.window.is_some()
    }

    pub fn close(&mut self) {
        self.window = None;
        self.closes_at = None;
        self.is_inside = false;
    }
}

/// A link target as note name and the part after `#`.
pub fn split_target(target: &str) -> (&str, Option<&str>) {
    match target.split_once('#') {
        Some((note, part)) => (note.trim(), Some(part.trim()).filter(|part| !part.is_empty())),
        None => (target.trim(), None),
    }
}

/// Heading text as links write it: without formatting and signs links cannot have.
fn plain_heading(text: &str) -> String {
    let text: String = search::fold(text)
        .chars()
        .map(|c| if "[]*_`#|^:\\=~".contains(c) { ' ' } else { c })
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The block a link like `Note#Heading` or `Note#^id` leads to.
pub fn find_part(blocks: &[Block], part: &str) -> Option<usize> {
    if let Some(id) = part.strip_prefix('^') {
        let mark = format!("^{}", id.to_lowercase());
        let at = blocks.iter().position(|block| {
            let text = blocks::serialize_blocks(std::slice::from_ref(block)).to_lowercase();
            text.split_whitespace().next_back() == Some(mark.as_str())
        })?;
        // On a line of its own the mark belongs to the block above.
        let is_alone = matches!(&blocks[at], Block::Paragraph(text) if text.trim().to_lowercase() == mark);
        let above = blocks[..at].iter().rposition(|block| *block != Block::Blank);
        return if is_alone { above.or(Some(at)) } else { Some(at) };
    }
    let wanted = plain_heading(part.rsplit('#').next().unwrap_or(part));
    blocks.iter().position(
        |block| matches!(block, Block::Heading { text, .. } if plain_heading(text) == wanted),
    )
}

/// The part of a note a link means, or its start.
fn excerpt(mut blocks: Vec<Block>, part: Option<&str>) -> Vec<Block> {
    if let Some(at) = part.and_then(|part| find_part(&blocks, part)) {
        let end = match blocks[at] {
            Block::Heading { level: top, .. } => blocks[at + 1..]
                .iter()
                .position(|block| matches!(block, Block::Heading { level, .. } if *level <= top))
                .map_or(blocks.len(), |length| at + 1 + length),
            _ => at + 1,
        };
        blocks.truncate(end);
        blocks.drain(..at);
    }
    blocks.retain(|block| !matches!(block, Block::Frontmatter(_)));
    blocks.truncate(MAX_BLOCKS);
    while blocks.last() == Some(&Block::Blank) {
        blocks.pop();
    }
    blocks
}

fn load(app: &mut App, target: &str) {
    if app.extra.previews.excerpts.contains_key(target) {
        return;
    }
    let (name, part) = split_target(target);
    let path = if name.is_empty() {
        app.selected_note.clone()
    } else {
        super::resolve_note(app, name)
    };
    let found = path.and_then(|path| {
        let content = vault::read_note(&path).ok()?;
        let blocks = excerpt(blocks::parse_blocks(&content), part);
        Some(Excerpt { title: super::note_title(&path), path, blocks })
    });
    app.extra.previews.excerpts.insert(target.to_string(), found);
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Load(target) => load(app, &target),
        Event::Rest(target) => {
            load(app, &target);
            let is_same = app.extra.previews.window.as_ref().is_some_and(|(open, _)| *open == target);
            let has_text = matches!(
                app.extra.previews.excerpts.get(&target),
                Some(Some(excerpt)) if !excerpt.blocks.is_empty()
            );
            if has_text && !is_same {
                let at = super::last_cursor_pos().unwrap_or(app.cursor_pos);
                app.extra.previews.window = Some((target, at));
            }
            app.extra.previews.closes_at = None;
        }
        Event::Enter => {
            app.extra.previews.is_inside = true;
            app.extra.previews.closes_at = None;
        }
        // Going from the link into the window is no reason to close it.
        Event::Leave if app.extra.previews.is_inside => {}
        Event::Leave | Event::Exit if app.extra.previews.window.is_some() => {
            app.extra.previews.is_inside = false;
            app.extra.previews.closes_at = Some(Instant::now() + CLOSE_AFTER);
            let (tx, rx) = oneshot::channel();
            let _ = std::thread::Builder::new().spawn(move || {
                std::thread::sleep(CLOSE_AFTER);
                let _ = tx.send(());
            });
            return Task::perform(rx, |_| Message::Preview(Event::CloseIfDue));
        }
        Event::Leave | Event::Exit => {}
        Event::CloseIfDue => {
            if app.extra.previews.closes_at.is_some_and(|at| at <= Instant::now()) {
                app.extra.previews.close();
            }
        }
    }
    Task::none()
}

/// The window over a link.
pub fn view<'a>(app: &'a App, look: NoteLook<'a>) -> Option<Element<'a, Message>> {
    let (target, at) = app.extra.previews.window.as_ref()?;
    let excerpt = app.extra.previews.excerpts.get(target)?.as_ref()?;
    let p = look.palette;
    let content = column![
        text(&excerpt.title).size(11).color(p.text_quiet),
        scrollable(blocks::view_excerpt(&excerpt.blocks, look))
            .direction(theme::scrollbar())
            .style(theme::subtle_scrollable),
    ]
    .spacing(6);
    let card = container(content)
        .width(WINDOW.width)
        .max_height(WINDOW.height)
        .padding(12)
        .style(theme::floating_popover_container);
    let card = mouse_area(card)
        .on_enter(Message::Preview(Event::Enter))
        .on_exit(Message::Preview(Event::Exit))
        .on_press(Message::Noop)
        // Nothing below the window reacts to the mouse.
        .interaction(iced::mouse::Interaction::Idle);
    // Below the link, or above it near the bottom of the window.
    let is_low = at.y + 16.0 + WINDOW.height > app.window_size.height;
    let y = if is_low { (at.y - 16.0 - WINDOW.height).max(4.0) } else { at.y + 16.0 };
    let x = (at.x - 24.0).clamp(4.0, (app.window_size.width - WINDOW.width - 8.0).max(4.0));
    let card: Element<'a, Message> = if is_low {
        container(card).height(WINDOW.height).align_y(iced::alignment::Vertical::Bottom).into()
    } else {
        card.into()
    };
    Some(column![Space::new().height(y), container(card).padding(Padding::ZERO.left(x))].width(Length::Fill).into())
}

/// The name of a link as the note writes it. The app compares names in lowercase, but a new
/// note should get the name as it was typed.
pub fn as_written(content: &str, target: &str) -> String {
    let found = graph::link_targets(content).find(|written| written.to_lowercase() == target);
    found.map_or_else(|| target.to_string(), ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_find_headings_and_marked_blocks() {
        let blocks = blocks::parse_blocks(
            "# Top\n\n## My **bold**: [[Goal]]\ntext\n### Sub\nmore ^abc-1\n\n| a |\n|---|\n\n^tab\n## End\n",
        );
        let at = |part| find_part(&blocks, part);
        assert_eq!(at("my bold goal"), Some(2));
        assert_eq!(at("Top#Sub"), Some(4));
        assert_eq!(at("^ABC-1"), Some(5));
        assert!(matches!(at("^tab").map(|i| &blocks[i]), Some(Block::Table(_))));
        assert_eq!((at("none"), at("^none")), (None, None));
        let part = excerpt(blocks.clone(), Some("my bold goal"));
        assert!(matches!(part.first(), Some(Block::Heading { level: 2, .. })));
        assert!(!part.iter().any(|b| matches!(b, Block::Heading { text, .. } if text == "End")));
        assert_eq!(excerpt(blocks, Some("^abc-1")).len(), 1);
        assert_eq!(excerpt(blocks::parse_blocks("---\na: 1\n---\nx\n\n"), None).len(), 1);
    }

    #[test]
    fn targets_and_names_are_split_and_restored() {
        assert_eq!(split_target("a/b #C #D"), ("a/b", Some("C #D")));
        assert_eq!(split_target("#x"), ("", Some("x")));
        assert_eq!(split_target("n#"), ("n", None));
        assert_eq!(as_written("see [[My Note|x]]", "my note"), "My Note");
        assert_eq!(as_written("", "my note"), "my note");
    }
}
