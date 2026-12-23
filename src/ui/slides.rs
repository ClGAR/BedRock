//! Shows a note as slides over the whole screen. A line with `---` starts a new one, or a big
//! heading if the note has no such line.

use iced::keyboard::{self, Key, key::Named};
use iced::widget::tooltip::Position;
use iced::widget::{Space, button, column, container, opaque, operation, row, stack, text};
use iced::{Alignment, Element, Length, Task};

use super::blocks::{self, Block, NoteLook};
use super::icons::{self, IconKind};
use super::theme::{self, PaletteTokens};
use super::{App, Message, split};

const TEXT_SIZE: u16 = 26;
const WIDTH: u16 = 1100;

#[derive(Debug, Clone)]
pub enum Event {
    Start,
    Next,
    Back,
    First,
    Last,
    Close,
}

pub struct Slides {
    pages: Vec<Vec<Block>>,
    at: usize,
}

fn is_line(block: &Block) -> bool {
    matches!(block, Block::Raw(raw) if ["---", "***", "___"].contains(&raw.trim()))
}

fn split_pages(blocks: &[Block]) -> Vec<Vec<Block>> {
    let has_lines = blocks.iter().any(is_line);
    let mut pages: Vec<Vec<Block>> = vec![Vec::new()];
    for block in blocks.iter().filter(|block| !matches!(block, Block::Frontmatter(_))) {
        let starts = if has_lines { is_line(block) } else { matches!(block, Block::Heading { level: 1 | 2, .. }) };
        if starts {
            pages.push(Vec::new());
        }
        if let Some(page) = pages.last_mut()
            && !is_line(block)
            // Empty lines at the top would only push the text down.
            && (!page.is_empty() || *block != Block::Blank)
        {
            page.push(block.clone());
        }
    }
    pages.retain(|page| page.iter().any(|block| *block != Block::Blank));
    pages
}

fn full_screen(is_full: bool) -> Task<Message> {
    let mode = if is_full { iced::window::Mode::Fullscreen } else { iced::window::Mode::Windowed };
    iced::window::oldest().and_then(move |id| iced::window::set_mode(id, mode))
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    if matches!(event, Event::Start) {
        super::close_transient_overlays(app);
        if app.selected_note.is_none() {
            app.status = "Open a note first".to_string();
            return Task::none();
        }
        let pages = split_pages(&blocks::parse_blocks(app.editor.as_str()));
        if pages.is_empty() {
            app.status = "This note is empty".to_string();
            return Task::none();
        }
        app.settings_open = false;
        app.extra.slides = Some(Slides { pages, at: 0 });
        // Takes the keys away from the text below.
        return Task::batch([operation::focus(iced::widget::Id::new("slides")), full_screen(true)]);
    }
    let Some(slides) = &mut app.extra.slides else {
        return Task::none();
    };
    let last = slides.pages.len() - 1;
    let before = slides.at;
    slides.at = match event {
        Event::Next => (before + 1).min(last),
        Event::Back => before.saturating_sub(1),
        Event::First => 0,
        Event::Last => last,
        Event::Start => before,
        Event::Close => {
            app.extra.slides = None;
            return full_screen(false);
        }
    };
    if slides.at == before { Task::none() } else { blocks::scroll_to_top(!split::is_right(app)) }
}

/// The keys while slides are shown. All others do nothing.
pub fn key(event: &iced::Event) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(key), .. }) = event else {
        return None;
    };
    let event = match key {
        Named::ArrowRight | Named::ArrowDown | Named::PageDown | Named::Space | Named::Enter => Event::Next,
        Named::ArrowLeft | Named::ArrowUp | Named::PageUp | Named::Backspace => Event::Back,
        Named::Home => Event::First,
        Named::End => Event::Last,
        Named::Escape => Event::Close,
        _ => return None,
    };
    Some(Message::Slides(event))
}

/// Slides can be looked at, but not edited: a click goes on.
fn only_look(message: Message) -> Message {
    match message {
        Message::Gallery(_) | Message::Preview(_) => message,
        Message::OpenLink(ref target) if target.starts_with("http") => message,
        Message::PressPage | Message::EditBlock(_) => Message::Slides(Event::Next),
        _ => Message::Noop,
    }
}

pub fn view<'a>(app: &'a App, look: NoteLook<'a>, p: PaletteTokens) -> Option<Element<'a, Message>> {
    let slides = app.extra.slides.as_ref()?;
    let look = NoteLook {
        blocks: slides.pages.get(slides.at)?,
        editing_block: None,
        base_size: TEXT_SIZE,
        readable_line_length: true,
        column_width: WIDTH,
        line_numbers: false,
        found_block: None,
        // Another place to scroll than the one of the note below.
        is_right: !look.is_right,
        toggled: &[],
        ..look
    };
    let page = blocks::view_blocks(look, None, None).map(only_look);
    let step = |icon: IconKind, name: &'static str, event: Event| {
        super::hint(button(icons::icon(icon, 16.0, p.text_muted)).padding(8).style(theme::ghost_button).on_press(Message::Slides(event)), name, Position::Top)
    };
    let bar = row![
        Space::new().width(Length::Fill),
        step(IconKind::ArrowLeft, "Back", Event::Back),
        text(format!("{} / {}", slides.at + 1, slides.pages.len())).size(13).color(p.text_quiet),
        step(IconKind::ArrowRight, "Next", Event::Next),
        step(IconKind::Close, "End (Esc)", Event::Close),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let shown = column![container(page).height(Length::Fill), container(bar).padding([8, 16])];
    let shown = container(shown).padding(iced::Padding::ZERO.top(40)).width(Length::Fill).height(Length::Fill).style(theme::canvas_container);
    Some(stack![opaque(shown)].into())
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update as send_to};
    use super::*;

    #[test]
    fn a_note_becomes_slides() {
        let count = |text: &str| split_pages(&blocks::parse_blocks(text)).iter().map(Vec::len).collect::<Vec<_>>();
        assert_eq!(count("---\na: 1\n---\n# One\ntext\n\n---\n\n# Two\n---\n---\n"), [3, 1]);
        assert_eq!(count("# One\nx\n## Two\ny\n### Three\n"), [2, 3]);
        assert_eq!(count("only text"), [1]);
        assert!(count("---\na: 1\n---\n\n").is_empty());

        let mut app = test_app("# One\n---\n# Two\n");
        app.selected_note = Some("a.md".into());
        let _ = send_to(&mut app, Message::Slides(Event::Start));
        assert!(app.extra.slides.is_some());
        for (event, at) in [(Event::Back, 0), (Event::Next, 1), (Event::Next, 1), (Event::First, 0), (Event::Last, 1)] {
            let _ = send_to(&mut app, Message::Slides(event));
            assert_eq!(app.extra.slides.as_ref().map(|slides| slides.at), Some(at));
        }
        let _ = super::super::view(&app);
        assert!(matches!(only_look(Message::EditBlock(0)), Message::Slides(Event::Next)));
        assert!(matches!(only_look(Message::Undo), Message::Noop));
        let _ = send_to(&mut app, Message::Slides(Event::Close));
        assert!(app.extra.slides.is_none());
    }
}
