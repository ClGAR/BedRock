//! The short view of a note for AI tools: its switch per note, a preview and copying it.

use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Font, Length, Task};

use super::theme::{self, PaletteTokens};
use super::{App, Message, menu_divider};
use crate::ai_compact::{self, Compact};

#[derive(Debug, Clone)]
pub enum Event {
    /// Switches the view on or off for the open note.
    Toggle,
    Preview,
    Copy,
    Close,
}

/// An open preview.
pub struct Preview {
    view: Compact,
    /// Estimated tokens of the full note and of the view.
    tokens: (usize, usize),
}

/// The view an AI tool gets of the open note.
fn make(app: &App) -> Compact {
    let source = app.editor.as_str();
    ai_compact::compact(source, ai_compact::settings(source).1)
}

/// Whether AI tools always get the open note in full.
pub fn is_full(app: &App) -> bool {
    app.options.ai_compact_tools && app.selected_note.is_some() && !ai_compact::settings(app.editor.as_str()).0
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    app.menu_open = false;
    if app.selected_note.is_none() {
        return Task::none();
    }
    match event {
        Event::Toggle if is_full(app) => {
            app.status = "AI tools get a short view of this note when it is long".to_string();
            return super::update(app, Message::RemoveProperty("ai_compact".to_string()));
        }
        Event::Toggle => {
            if super::apply_set_property(app, "ai_compact", "false") {
                app.status = "AI tools now always get this note in full".to_string();
            }
        }
        Event::Preview => {
            let view = make(app);
            let tokens = (ai_compact::tokens(app.editor.as_str()), ai_compact::tokens(&view.text));
            app.extra.compact = Some(Preview { view, tokens });
        }
        Event::Copy => {
            app.status = "Copied the short view".to_string();
            return iced::clipboard::write(make(app).text);
        }
        Event::Close => app.extra.compact = None,
    }
    Task::none()
}

/// Entries of the note's menu. None while the tools are off.
pub fn menu(app: &App) -> Option<Element<'_, Message>> {
    if !app.options.ai_compact_tools {
        return None;
    }
    let item = |label, event| {
        button(text(label).size(12))
            .on_press(Message::Compact(event))
            .width(Length::Fill)
            .padding([5, 8])
            .style(theme::ghost_button)
    };
    let switch = if is_full(app) { "Give AI tools the short view" } else { "Give AI tools the full note" };
    let items = column![
        item(switch, Event::Toggle),
        item("Preview the short view", Event::Preview),
        item("Copy the short view", Event::Copy),
        menu_divider(),
    ];
    Some(items.spacing(2).into())
}

/// A quiet word in the header of notes that AI tools always get in full.
pub fn chip(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    is_full(app).then(|| {
        button(text("AI: full note").size(11).color(p.text_quiet).wrapping(text::Wrapping::None))
            .on_press(Message::Compact(Event::Preview))
            .padding([3, 6])
            .style(theme::ghost_button)
            .into()
    })
}

/// `12345` as `12,345`.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn view(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let Preview { view, tokens: (before, after) } = app.extra.compact.as_ref()?;
    let summary = if view.is_compacted {
        let saved = 100 - (after * 100 / (*before).max(1)).min(100);
        let saved = if saved > 0 { format!("{saved}% less") } else { "nothing saved, it has many tiny parts".to_string() };
        format!(
            "{} of {} lines · about {} instead of {} tokens ({saved}, estimated)",
            grouped(view.shown),
            grouped(view.total),
            grouped(*after),
            grouped(*before)
        )
    } else {
        format!("{} lines · short enough, so AI tools get it unchanged · about {} tokens", grouped(view.total), grouped(*before))
    };
    let act = |label, event| button(text(label).size(12)).padding([5, 10]).style(theme::ghost_button).on_press(Message::Compact(event));
    let header = row![
        column![text("Short view for AI").size(14).color(p.text_primary), text(summary).size(11).color(p.text_muted)]
            .spacing(3)
            .width(Length::Fill),
        act("Copy", Event::Copy),
        act("Close", Event::Close),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let source = text(&view.text).size(12).font(Font::MONOSPACE).color(p.text_muted).width(Length::Fill);
    let body = scrollable(container(source).padding([4, 14])).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(Length::Fill).width(Length::Fill);
    let said = if is_full(app) { "AI tools get this note in full, not this view." } else { "The note itself is never changed." };
    let note = text(said).size(11).color(p.text_quiet);
    let card = container(column![header, menu_divider(), body, note].spacing(10))
        .padding(16)
        .max_width(820)
        .max_height(720)
        .style(theme::modal_card_container);
    let fill = || Space::new().width(Length::Fill).height(Length::Fill);
    let backdrop = mouse_area(container(fill()).style(theme::modal_backdrop_container)).on_press(Message::Compact(Event::Close));
    let placed = container(mouse_area(card).on_press(Message::Noop)).center(Length::Fill).padding(24);
    Some(iced::widget::stack![iced::widget::opaque(backdrop), placed].into())
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update as send};
    use super::*;

    #[test]
    fn nothing_shows_until_the_tools_are_on() {
        let mut app = test_app("---\nai_compact: false\n---\n# A\n");
        app.selected_note = Some("C:/none/a.md".into());
        assert!(!app.options.ai_compact_tools, "off by default");
        assert!(menu(&app).is_none() && !is_full(&app));
        app.options.ai_compact_tools = true;
        assert!(menu(&app).is_some() && is_full(&app));
    }

    #[test]
    fn the_switch_changes_only_the_property() {
        let body = format!("# A\n{}", "text\n\n".repeat(400));
        let mut app = test_app(&body);
        app.selected_note = Some("C:/none/a.md".into());
        app.options.ai_compact_tools = true;
        let _ = send(&mut app, Message::Compact(Event::Toggle));
        assert!(is_full(&app));
        assert_eq!(app.editor.as_str(), format!("---\nai_compact: false\n---\n{body}"));
        let before = app.editor.text();
        let _ = send(&mut app, Message::Compact(Event::Preview));
        let preview = app.extra.compact.as_ref().expect("open");
        assert!(preview.view.is_compacted && preview.view.shown <= 200 && preview.tokens.1 < preview.tokens.0);
        assert!(view(&app, theme::current()).is_some());
        assert_eq!(app.editor.text(), before);
        let _ = send(&mut app, Message::Compact(Event::Toggle));
        assert!(!is_full(&app) && app.editor.as_str().ends_with(&body));
        let _ = send(&mut app, Message::Compact(Event::Close));
        assert!(app.extra.compact.is_none());
    }

    #[test]
    fn numbers_are_grouped() {
        assert_eq!([5, 999, 1000, 1234567].map(grouped), ["5", "999", "1,000", "1,234,567"]);
    }
}
