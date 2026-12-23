//! The short movements of the interface: a page that rises into place, a highlight that glides
//! to the chosen item, and the knob of a switch. Nothing moves when Windows shows no animations.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Border, Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, touch, window};

use super::{Message, theme};

const RISE: Duration = Duration::from_millis(190);
const GLIDE: Duration = Duration::from_millis(180);
const SWITCH: Duration = Duration::from_millis(140);
const RISE_PIXELS: f32 = 10.0;
const RAIL: f32 = 2.0;

static IS_ALLOWED: AtomicBool = AtomicBool::new(true);

pub fn allow(is_allowed: bool) {
    IS_ALLOWED.store(is_allowed, Ordering::Relaxed);
}

/// The same value for the same page.
pub fn key(page: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    page.hash(&mut hasher);
    hasher.finish()
}

/// How far a movement is, from 0 to 1. Fast at first, then it settles.
#[derive(Debug, Clone, Copy)]
struct Clock {
    since: Option<Instant>,
    progress: f32,
}

impl Clock {
    const DONE: Self = Self { since: None, progress: 1.0 };

    fn started() -> Self {
        if IS_ALLOWED.load(Ordering::Relaxed) { Self { since: None, progress: 0.0 } } else { Self::DONE }
    }

    fn advance(&mut self, now: Instant, delay: Duration, length: Duration) {
        let since = *self.since.get_or_insert(now);
        let passed = now.saturating_duration_since(since).saturating_sub(delay);
        let part = (passed.as_secs_f32() / length.as_secs_f32()).min(1.0);
        self.progress = if part >= 1.0 { 1.0 } else { 1.0 - (1.0 - part).powi(4) };
    }

    fn is_moving(&self) -> bool {
        self.progress < 1.0
    }
}

fn between(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress
}

enum Kind {
    /// Comes up from a little below. `veil` is the color behind it, which fades away.
    Rise { key: u64, delay: Duration, veil: Color },
    /// Draws the highlight behind the chosen item of a row or column.
    Glide { chosen: Option<usize>, color: Color, radius: f32, rail: Option<Color> },
    /// Keeps its place while something lies on top of it, but neither moves nor is drawn.
    Covered(bool),
}

struct State {
    clock: Clock,
    key: u64,
    chosen: Option<usize>,
    from: Rectangle,
    /// Where the highlight is or goes to, relative to the row or column.
    to: Option<Rectangle>,
}

impl State {
    fn highlight(&self) -> Option<Rectangle> {
        let (from, to, progress) = (self.from, self.to?, self.clock.progress);
        Some(Rectangle {
            x: between(from.x, to.x, progress),
            y: between(from.y, to.y, progress),
            width: between(from.width, to.width, progress),
            height: between(from.height, to.height, progress),
        })
    }

    fn follow(&mut self, chosen: Option<usize>, target: Option<Rectangle>) {
        if self.to != target {
            // Only another choice moves it, not a window of another size.
            match (self.highlight(), target) {
                (Some(from), Some(_)) if chosen != self.chosen => {
                    self.from = from;
                    self.clock = Clock::started();
                }
                _ => {
                    self.from = target.unwrap_or_default();
                    self.clock = Clock::DONE;
                }
            }
            self.to = target;
        }
        self.chosen = chosen;
    }
}

struct Moving<'a> {
    content: Element<'a, Message>,
    kind: Kind,
}

/// Lets a page come up when it appears, and again when `key` is another one.
pub fn rise<'a>(content: impl Into<Element<'a, Message>>, key: u64, delay_ms: u64, veil: Color) -> Element<'a, Message> {
    let kind = Kind::Rise { key, delay: Duration::from_millis(delay_ms), veil };
    Element::new(Moving { content: content.into(), kind })
}

/// Something that is not drawn while the settings cover it.
pub fn covered<'a>(content: impl Into<Element<'a, Message>>, is_covered: bool) -> Element<'a, Message> {
    Element::new(Moving { content: content.into(), kind: Kind::Covered(is_covered) })
}

/// Marks the item number `chosen` of a row or column. The items themselves show no background.
pub fn glide<'a>(items: impl Into<Element<'a, Message>>, chosen: Option<usize>, color: Color, radius: f32) -> Element<'a, Message> {
    Element::new(Moving { content: items.into(), kind: Kind::Glide { chosen, color, radius, rail: None } })
}

/// Marks the chosen item of a column with a piece of the line beside the items.
pub fn rail<'a>(items: impl Into<Element<'a, Message>>, chosen: Option<usize>, color: Color, line: Color) -> Element<'a, Message> {
    Element::new(Moving { content: items.into(), kind: Kind::Glide { chosen, color, radius: 0.0, rail: Some(line) } })
}

impl Widget<Message, Theme, Renderer> for Moving<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        let (key, clock) = match self.kind {
            Kind::Rise { key, .. } => (key, Clock::started()),
            Kind::Glide { .. } | Kind::Covered(_) => (0, Clock::DONE),
        };
        tree::State::new(State { clock, key, chosen: None, from: Rectangle::default(), to: None })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        if let Kind::Rise { key, .. } = self.kind {
            let state = tree.state.downcast_mut::<State>();
            if state.key != key {
                state.key = key;
                state.clock = Clock::started();
            }
        }
        tree.diff_children(&[&self.content]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            if matches!(self.kind, Kind::Covered(true)) {
                return;
            }
            let state = tree.state.downcast_mut::<State>();
            let (delay, length) = match self.kind {
                Kind::Rise { delay, .. } => (delay, RISE),
                Kind::Glide { chosen, .. } => {
                    let start = layout.position();
                    let item = chosen.and_then(|at| layout.children().nth(at)).map(|item| item.bounds());
                    state.follow(chosen, item.map(|item| item - Vector::new(start.x, start.y)));
                    (Duration::ZERO, GLIDE)
                }
                Kind::Covered(_) => (Duration::ZERO, GLIDE),
            };
            if state.clock.is_moving() {
                state.clock.advance(*now, delay, length);
                shell.request_redraw();
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let mut content = |renderer: &mut Renderer| {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        };
        let bounds = layout.bounds();
        match self.kind {
            Kind::Rise { veil, .. } if state.clock.is_moving() => {
                let left = 1.0 - state.clock.progress;
                let Some(shown) = bounds.intersection(viewport) else {
                    return;
                };
                renderer.with_layer(shown, |renderer| {
                    renderer.with_translation(Vector::new(0.0, RISE_PIXELS * left), &mut content);
                });
                renderer.with_layer(shown, |renderer| {
                    renderer.fill_quad(Quad { bounds: shown, ..Quad::default() }, veil.scale_alpha(left));
                });
            }
            Kind::Covered(true) => {}
            Kind::Rise { .. } | Kind::Covered(false) => content(renderer),
            Kind::Glide { color, radius, rail, .. } => {
                if let Some(line) = rail {
                    let end = layout.children().last().map_or(bounds.y, |item| item.bounds().y + item.bounds().height);
                    renderer.fill_quad(Quad { bounds: Rectangle { width: RAIL, height: end - bounds.y, ..bounds }, ..Quad::default() }, line);
                }
                if let Some(highlight) = state.highlight() {
                    let mut bounds = highlight + Vector::new(bounds.x, bounds.y);
                    if rail.is_some() {
                        bounds.width = RAIL;
                    }
                    let border = Border { radius: radius.into(), ..Border::default() };
                    renderer.fill_quad(Quad { bounds, border, ..Quad::default() }, color);
                }
                content(renderer);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

const TRACK: Size = Size::new(38.0, 22.0);
const KNOB: f32 = 16.0;

struct Switch {
    is_on: bool,
    palette: theme::PaletteTokens,
    message: Message,
}

struct SwitchState {
    is_on: bool,
    is_pressed: bool,
    clock: Clock,
}

/// A switch whose knob slides over.
pub fn switch<'a>(is_on: bool, palette: theme::PaletteTokens, message: Message) -> Element<'a, Message> {
    Element::new(Switch { is_on, palette, message })
}

impl Widget<Message, Theme, Renderer> for Switch {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SwitchState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SwitchState { is_on: self.is_on, is_pressed: false, clock: Clock::DONE })
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<SwitchState>();
        if state.is_on != self.is_on {
            state.is_on = self.is_on;
            state.clock = Clock::started();
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(TRACK.width.into(), TRACK.height.into())
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, TRACK.width, TRACK.height)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<SwitchState>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if cursor.is_over(layout.bounds()) {
                    state.is_pressed = true;
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) | Event::Touch(touch::Event::FingerLifted { .. }) => {
                if std::mem::take(&mut state.is_pressed) && cursor.is_over(layout.bounds()) {
                    shell.publish(self.message.clone());
                    shell.capture_event();
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => state.is_pressed = false,
            Event::Window(window::Event::RedrawRequested(now)) if state.clock.is_moving() => {
                state.clock.advance(*now, Duration::ZERO, SWITCH);
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Pointer } else { mouse::Interaction::None }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let progress = tree.state.downcast_ref::<SwitchState>().clock.progress;
        let on = if self.is_on { progress } else { 1.0 - progress };
        let (off, accent) = (self.palette.border_input, self.palette.accent);
        let track = Color {
            r: between(off.r, accent.r, on),
            g: between(off.g, accent.g, on),
            b: between(off.b, accent.b, on),
            a: 1.0,
        };
        let bounds = layout.bounds();
        let round = |radius: f32| Border { radius: radius.into(), ..Border::default() };
        renderer.fill_quad(Quad { bounds, border: round(TRACK.height / 2.0), ..Quad::default() }, track);
        let edge = (TRACK.height - KNOB) / 2.0;
        let x = between(edge, TRACK.width - KNOB - edge, on);
        let knob = Rectangle { x: bounds.x + x, y: bounds.y + edge, width: KNOB, height: KNOB };
        renderer.fill_quad(Quad { bounds: knob, border: round(KNOB / 2.0), ..Quad::default() }, self.palette.accent_white);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movements_start_fast_and_end() {
        let start = Instant::now();
        let mut clock = Clock { since: None, progress: 0.0 };
        let mut at = |ms: u64| {
            clock.advance(start + Duration::from_millis(ms), Duration::from_millis(20), Duration::from_millis(100));
            clock.progress
        };
        assert_eq!(at(0), 0.0);
        assert_eq!(at(20), 0.0, "waits first");
        assert!(at(70) > 0.9);
        assert_eq!(at(120), 1.0);
        assert!(!clock.is_moving());
    }

    #[test]
    fn the_highlight_moves_for_a_choice_and_jumps_for_a_new_size() {
        let item = |y: f32, width: f32| Some(Rectangle { x: 0.0, y, width, height: 30.0 });
        let mut state = State { clock: Clock::DONE, key: 0, chosen: None, from: Rectangle::default(), to: None };
        state.follow(Some(0), item(0.0, 100.0));
        assert_eq!((state.highlight(), state.clock.is_moving()), (item(0.0, 100.0), false), "appears where it belongs");
        state.follow(Some(2), item(60.0, 100.0));
        assert_eq!((state.highlight(), state.clock.is_moving()), (item(0.0, 100.0), true));
        state.clock.progress = 0.5;
        assert_eq!(state.highlight(), item(30.0, 100.0));
        state.follow(Some(2), item(60.0, 80.0));
        assert_eq!((state.highlight(), state.clock.is_moving()), (item(60.0, 80.0), false));
        state.follow(None, None);
        assert_eq!(state.highlight(), None);
    }
}
