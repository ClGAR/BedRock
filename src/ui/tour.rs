//! A short walk through the app for new users. It points at the real thing on the screen, one
//! after the other, and can be left at any time.

use iced::advanced::widget::operation::{self, Operation, Outcome};
use iced::advanced::widget::operate;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Id, Space, button, column, container, mouse_area, opaque, row, stack, text};
use iced::{Alignment, Element, Length, Rectangle, Size, Task};

use super::settings::SEMIBOLD;
use super::theme::{self, PaletteTokens};
use super::{App, Message, SidebarTab, home};

const WIDTH: f32 = 330.0;
/// More than the card ever needs, to keep it inside of the window.
const HEIGHT: f32 = 178.0;
const GAP: f32 = 14.0;
/// Room between a thing and the line around it.
const AROUND: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Map,
    NewNote,
    Files,
    Search,
    Skills,
    Settings,
}

struct Step {
    spot: Spot,
    title: &'static str,
    about: &'static str,
}

const STEPS: [Step; 6] = [
    Step { spot: Spot::Map, title: "This is your brain", about: "Every note you write becomes a small block here, with lines to the notes it is linked to. Drag to spin it, scroll to zoom." },
    Step { spot: Spot::NewNote, title: "Write something down", about: "An idea, a plan, a shopping list. In a note, type / for lists, tables and pictures, and [[ to link another note." },
    Step { spot: Spot::Files, title: "Your notes are here", about: "Each one is a normal file in a folder on your PC. You can sort them into folders, or let your AI suggest how." },
    Step { spot: Spot::Search, title: "Find anything", about: "Search the names and the text of all notes. The keys Ctrl+K open it from everywhere." },
    Step { spot: Spot::Skills, title: "Teach your AI", about: "A skill shows your AI how to do a job well, such as making a website or an Excel table. Pick a goal and download." },
    Step { spot: Spot::Settings, title: "Connect your AI", about: "Open Settings, then Connect your AI. Claude Code, Codex or Antigravity can then read your notes and remember what you wrote." },
];

#[derive(Debug, Clone, Copy)]
pub enum Event {
    Start,
    Next,
    Back,
    Skip,
    /// Where the thing of a step is, if it is on the screen.
    Found(Spot, Option<Rectangle>),
}

#[derive(Debug, Default)]
pub struct Tour {
    at: usize,
    place: Option<Rectangle>,
}

/// The name a thing on the screen has for the tour.
pub fn id(spot: Spot) -> Id {
    Id::new(match spot {
        Spot::Map => "tour-map",
        Spot::NewNote => "tour-new-note",
        Spot::Files => "tour-files",
        Spot::Search => "tour-search",
        Spot::Skills => "tour-skills",
        Spot::Settings => "tour-settings",
    })
}

struct Find {
    spot: Spot,
    id: Id,
    place: Option<Rectangle>,
}

impl Operation<Message> for Find {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.id) {
            self.place = Some(bounds);
        }
    }

    fn finish(&self) -> operation::Outcome<Message> {
        Outcome::Some(Message::Tour(Event::Found(self.spot, self.place)))
    }
}

/// Looks again where the thing is: the window or what is in it may have changed.
pub fn follow(app: &App) -> Task<Message> {
    match app.extra.tour.as_ref().and_then(|tour| STEPS.get(tour.at)) {
        Some(step) => operate(Find { spot: step.spot, id: id(step.spot), place: None }),
        None => Task::none(),
    }
}

pub fn update(app: &mut App, event: Event) {
    if matches!(event, Event::Start) {
        super::close_transient_overlays(app);
        home::open(app);
        // Everything it points at has to be there.
        app.sidebar_open = true;
        app.sidebar_tab = SidebarTab::Files;
        app.extra.tour = Some(Tour::default());
        return;
    }
    let Some(tour) = &mut app.extra.tour else { return };
    match event {
        Event::Next if tour.at + 1 < STEPS.len() => tour.at += 1,
        Event::Back => tour.at = tour.at.saturating_sub(1),
        Event::Found(spot, place) if STEPS.get(tour.at).is_some_and(|step| step.spot == spot) => tour.place = place,
        Event::Found(..) | Event::Start => {}
        Event::Next | Event::Skip => app.extra.tour = None,
    }
}

/// The keys during the tour. All others do nothing.
pub fn key(event: &iced::Event) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(key), .. }) = event else {
        return None;
    };
    let event = match key {
        Named::ArrowRight | Named::Enter | Named::Space => Event::Next,
        Named::ArrowLeft | Named::Backspace => Event::Back,
        Named::Escape => Event::Skip,
        _ => return None,
    };
    Some(Message::Tour(event))
}

/// Where the card goes: beside the thing, below it, or on it if it fills the page.
fn card_place(thing: Rectangle, window: Size) -> (f32, f32) {
    let inside = |at: f32, size: f32, room: f32| at.min(room - size - GAP).max(GAP);
    let right = thing.x + thing.width + GAP;
    let below = thing.y + thing.height + GAP;
    let (x, y) = if right + WIDTH + GAP <= window.width {
        (right, if thing.height > HEIGHT { thing.y + GAP } else { thing.y })
    } else if below + HEIGHT + GAP <= window.height {
        (thing.x + thing.width - WIDTH, below)
    } else {
        (thing.x + GAP, thing.y + thing.height - HEIGHT - GAP)
    };
    (inside(x, WIDTH, window.width), inside(y, HEIGHT, window.height))
}

pub fn view(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let tour = app.extra.tour.as_ref()?;
    let step = STEPS.get(tour.at)?;
    let window = app.window_size;
    let send = |event| Message::Tour(event);

    let is_last = tour.at + 1 == STEPS.len();
    let quiet = |label: &'static str, event| button(text(label).size(13)).padding([7, 10]).style(theme::ghost_button).on_press(send(event));
    let buttons = row![]
        .push((!is_last).then(|| quiet("Skip tour", Event::Skip)))
        .push(Space::new().width(Length::Fill))
        .push((tour.at > 0).then(|| quiet("Back", Event::Back)))
        .push(button(text(if is_last { "Done" } else { "Next" }).size(13).font(SEMIBOLD)).padding([7, 16]).style(theme::primary_button).on_press(send(Event::Next)))
        .spacing(4)
        .align_y(Alignment::Center);
    let title = row![
        text(step.title).size(16).font(SEMIBOLD).color(p.text_primary).width(Length::Fill),
        text(format!("{} of {}", tour.at + 1, STEPS.len())).size(12).color(p.text_quiet),
    ]
    .align_y(Alignment::Center);
    let card = column![title, text(step.about).size(13).color(p.text_muted), Space::new().height(4), buttons].spacing(8);
    let card = container(card).padding(16).width(WIDTH).style(theme::floating_popover_container);

    let shade = |width: Length, height: Length| container(Space::new()).width(width).height(height).style(theme::modal_backdrop_container);
    let whole = Rectangle::with_size(window);
    let thing = tour.place.map(|place| place.expand(AROUND)).and_then(|place| place.intersection(&whole));
    let (dark, (x, y)): (Element<'_, Message>, _) = match thing {
        Some(thing) => {
            let line = container(Space::new()).width(thing.width).height(thing.height).style(move |_| container::Style {
                border: iced::Border { color: p.accent, width: 2.0, radius: 8.0.into() },
                ..container::Style::default()
            });
            let middle = row![shade(thing.x.into(), Length::Fill), line, shade(Length::Fill, Length::Fill)].height(thing.height);
            let dark = column![shade(Length::Fill, thing.y.into()), middle, shade(Length::Fill, Length::Fill)];
            (dark.into(), card_place(thing, window))
        }
        None => (shade(Length::Fill, Length::Fill).into(), ((window.width - WIDTH) / 2.0, (window.height - HEIGHT) / 2.0)),
    };
    let placed = container(card).padding(iced::Padding::ZERO.left(x.max(0.0)).top(y.max(0.0)));
    // The window can still be moved, and nothing below can be clicked by accident.
    let bar = mouse_area(Space::new().width(Length::Fill).height(super::TAB_BAR_HEIGHT)).on_press(Message::TitlebarPress);
    Some(stack![opaque(dark), bar, placed].width(Length::Fill).height(Length::Fill).into())
}

#[cfg(test)]
mod tests {
    use super::super::{ViewMode, tests::test_app, update as send_to};
    use super::*;

    #[test]
    fn the_tour_goes_through_all_steps_and_can_be_skipped() {
        let mut app = test_app("");
        app.mode = ViewMode::Note;
        app.sidebar_open = false;
        app.settings_open = true;
        let send = |app: &mut App, event| drop(send_to(app, Message::Tour(event)));
        let at = |app: &App| app.extra.tour.as_ref().map(|tour| tour.at);
        send(&mut app, Event::Next);
        assert_eq!(at(&app), None, "nothing starts by itself");
        send(&mut app, Event::Start);
        assert!(app.mode == ViewMode::Home && app.sidebar_open && !app.settings_open);
        send(&mut app, Event::Back);
        assert_eq!(at(&app), Some(0));
        for step in 0..STEPS.len() {
            assert_eq!(at(&app), Some(step));
            assert!(view(&app, theme::current()).is_some(), "also before the thing is found");
            let place = Rectangle { x: 10.0, y: 60.0, width: 32.0, height: 32.0 };
            send(&mut app, Event::Found(STEPS[step].spot, Some(place)));
            assert_eq!(app.extra.tour.as_ref().and_then(|tour| tour.place), Some(place));
            let _ = super::super::view(&app);
            send(&mut app, Event::Next);
        }
        assert_eq!(at(&app), None, "Done ends it");
        send(&mut app, Event::Start);
        send(&mut app, Event::Next);
        send(&mut app, Event::Found(Spot::Map, None));
        assert_eq!(at(&app), Some(1), "an old answer changes nothing");
        send(&mut app, Event::Skip);
        assert_eq!(at(&app), None);
    }

    #[test]
    fn the_card_is_always_inside_the_window() {
        for window in [Size::new(1400.0, 900.0), Size::new(700.0, 480.0)] {
            for thing in [
                Rectangle { x: 5.0, y: 80.0, width: 32.0, height: 32.0 },
                Rectangle { x: 250.0, y: 850.0, width: 30.0, height: 30.0 },
                Rectangle { x: 290.0, y: 40.0, width: window.width - 290.0, height: window.height - 60.0 },
                Rectangle { x: window.width - 120.0, y: 60.0, width: 110.0, height: 32.0 },
            ] {
                let (x, y) = card_place(thing, window);
                assert!(x >= 0.0 && x + WIDTH <= window.width && y >= 0.0 && y + HEIGHT <= window.height, "{thing:?} in {window:?}: {x} {y}");
            }
        }
    }
}
