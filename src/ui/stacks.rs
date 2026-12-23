//! Stacked tabs: the open notes stand beside each other like books, with their names on the
//! spines, and the open one lies open between them. Only that one is loaded.

use std::f32::consts::FRAC_PI_2;

use iced::widget::canvas::{self, Canvas, Frame, Geometry, Text};
use iced::widget::tooltip::Position;
use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Alignment, Color, Element, Length, Padding, Pixels, Point, Rectangle, Renderer, Theme, mouse};

use super::icons::{self, IconKind};
use super::options::Flag;
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, layouts};

const SPINE: f32 = 34.0;
/// The open note keeps at least this much room.
const NOTE: f32 = 420.0;
const TITLE_SIZE: f32 = 12.5;

/// Whether the spines are shown now. In a split view and beside Home the tabs stay on top.
pub fn is_on(app: &App) -> bool {
    app.options.stacked_tabs && app.mode == ViewMode::Note && app.open_tabs.len() > 1 && app.extra.split.is_none()
}

pub fn toggle() -> Message {
    Message::Extra(super::extras::Change::Flag(Flag::StackedTabs))
}

/// Which spines have room: a part of the tabs around the open one.
fn shown(count: usize, active: usize, width: f32) -> std::ops::Range<usize> {
    let room = (((width - NOTE) / SPINE) as usize).max(1);
    if count <= room {
        return 0..count;
    }
    // Two places are for the numbers of hidden tabs.
    let room = room.saturating_sub(2).max(1);
    let start = active.saturating_sub(room / 2).min(count - room);
    start..start + room
}

/// A name that is read from top to bottom.
struct Title {
    name: String,
    color: Color,
}

#[derive(Default)]
struct Drawn {
    cache: canvas::Cache,
    of: std::cell::RefCell<Option<(String, Color)>>,
}

impl canvas::Program<Message> for Title {
    type State = Drawn;

    fn draw(&self, state: &Drawn, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let now = Some((self.name.clone(), self.color));
        if *state.of.borrow() != now {
            state.cache.clear();
            state.of.replace(now);
        }
        vec![state.cache.draw(renderer, bounds.size(), |frame: &mut Frame| {
            frame.translate(iced::Vector::new(bounds.width / 2.0, 6.0));
            frame.rotate(FRAC_PI_2);
            frame.fill_text(Text {
                content: self.name.clone(),
                position: Point::ORIGIN,
                color: self.color,
                size: Pixels(TITLE_SIZE),
                align_y: iced::alignment::Vertical::Center,
                ..Text::default()
            });
        })]
    }
}

fn line<'a>() -> Element<'a, Message> {
    container(Space::new()).width(1).height(Length::Fill).style(theme::pane_edge_container).into()
}

fn spine(app: &App, idx: usize, height: f32, p: PaletteTokens) -> Element<'_, Message> {
    let Some(note) = app.open_tabs.get(idx) else {
        return Space::new().into();
    };
    let is_open = idx == app.active_tab;
    let is_pinned = layouts::is_pinned(app, note);
    let (icon, name, message) = if is_pinned {
        (IconKind::Pin, "Unpin tab", Message::Layouts(layouts::Event::Pin(idx)))
    } else {
        (IconKind::Close, "Close tab", Message::CloseTab(idx))
    };
    let close = button(icons::icon(icon, 12.0, if is_open { p.text_muted } else { p.text_quiet })).padding(5).style(theme::ghost_button).on_press(message);
    // The letters are about half as wide as high.
    let fits = ((height - 60.0) / (TITLE_SIZE * 0.56)).max(4.0) as usize;
    let title = Title { name: super::truncate_label(&super::note_title(note), fits), color: if is_open { p.text_primary } else { p.text_muted } };
    let title = button(Canvas::new(title).width(Length::Fill).height(Length::Fill))
        .padding(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(super::tab_title_button_style(is_open))
        .on_press(Message::SwitchTab(idx));
    let content = column![super::hint(close, name, Position::Right), title].spacing(4).align_x(Alignment::Center);
    let shape = container(content).width(SPINE - 1.0).height(Length::Fill).padding(Padding::ZERO.top(6)).style(super::tab_bar_shell_style(is_open));
    row![mouse_area(shape).on_right_press(Message::Layouts(layouts::Event::TabMenu(idx))), line()].into()
}

/// How many tabs have no room on one side. Opens the list of all.
fn hidden<'a>(count: usize, p: PaletteTokens) -> Option<Element<'a, Message>> {
    (count > 0).then(|| {
        let more = button(text(format!("+{count}")).size(11).color(p.text_quiet)).padding([8, 0]).style(theme::ghost_button).on_press(Message::ToggleOpenTabsMenu);
        let more = container(super::hint(more, "All open tabs", Position::Right)).center_x(SPINE - 1.0).height(Length::Fill).padding(Padding::ZERO.top(6));
        row![more, line()].into()
    })
}

/// Puts the spines around the open note.
pub fn around<'a>(app: &'a App, note: Element<'a, Message>, p: PaletteTokens) -> Element<'a, Message> {
    if !is_on(app) {
        return note;
    }
    let ribbon = if app.ribbon_hidden { 0.0 } else { super::RIBBON_WIDTH };
    let left = if app.sidebar_open { app.left_sidebar_width } else { 0.0 };
    let right = if app.inspector_open { app.right_sidebar_width } else { 0.0 };
    let range = shown(app.open_tabs.len(), app.active_tab, app.window_size.width - ribbon - left - right);
    let height = app.window_size.height - super::TAB_BAR_HEIGHT - super::STATUS_HEIGHT;
    let side = |range: std::ops::Range<usize>| row(range.map(|idx| spine(app, idx, height, p)));
    let middle = (app.active_tab + 1).clamp(range.start, range.end);
    let before = row![].push(hidden(range.start, p)).push(side(range.start..middle));
    let after = row![].push(side(middle..range.end)).push(hidden(app.open_tabs.len() - range.end, p));
    // The line on the left of the first spine behind the note.
    let edge = (middle < app.open_tabs.len()).then(line);
    row![before, container(note).width(Length::Fill), row![].push(edge).push(after)].width(Length::Fill).height(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update};
    use super::*;

    #[test]
    fn the_open_tab_always_has_a_spine() {
        assert_eq!(shown(5, 2, 1000.0), 0..5);
        for width in [100.0, 430.0, 600.0, 900.0, 1500.0] {
            for count in [1, 2, 9, 60] {
                for active in 0..count {
                    let range = shown(count, active, width);
                    assert!(range.contains(&active) && range.end <= count, "{width} {count} {active} {range:?}");
                    assert!(range.len() as f32 * SPINE <= (width - NOTE).max(SPINE), "{range:?} of {width}");
                }
            }
        }
    }

    #[test]
    fn stacked_tabs_open_and_close_notes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        for name in ["A", "B", "C"] {
            let note = dir.path().join(format!("{name}.md"));
            std::fs::write(&note, "x").expect("note");
            app.notes.push(note.clone());
            let _ = update(&mut app, Message::SelectNote(note));
        }
        assert!(!is_on(&app));
        let _ = update(&mut app, toggle());
        assert!(is_on(&app));
        let _ = super::super::view(&app);
        let _ = update(&mut app, Message::SwitchTab(0));
        assert_eq!(app.selected_note, app.open_tabs.first().cloned());
        super::super::split::open(&mut app, None);
        assert!(!is_on(&app), "a split view has its tabs on top");
        app.extra.split = None;
        let _ = update(&mut app, Message::CloseTab(0));
        let _ = update(&mut app, Message::CloseTab(0));
        assert!(!is_on(&app), "one note needs no spine");
    }
}
