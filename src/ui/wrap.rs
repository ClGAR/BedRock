//! Widgets around another one that notice more than it does: resting on a link, and dragging.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::widget::text::Span;
use iced::{Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

use super::Message;

/// How long the mouse rests on a link before its note is shown.
const REST: Duration = Duration::from_millis(450);
/// Pixels the mouse moves with the button down before it is a drag and not a click.
const DRAG_DISTANCE: f32 = 6.0;

type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// What the wrapper looks for.
enum Watch<'a, Link> {
    /// Resting on a link in a text made of these spans.
    Links {
        spans: Vec<Span<'static, Link>>,
        size: f32,
        line_height: f32,
        align: text::Alignment,
        /// The message for a link, if it has something to show.
        on_rest: Box<dyn Fn(&Link) -> Option<Message> + 'a>,
        on_leave: Message,
    },
    /// Dragging the element away.
    Drag { on_start: Message, on_drop: Message },
}

#[derive(Default)]
struct State {
    /// Where the mouse was, relative to the element, and since when.
    rests: Option<(Point, Instant)>,
    /// A preview is open for a link here, or this element is being dragged.
    is_active: bool,
    pressed: Option<Point>,
}

pub struct Wrap<'a, Link> {
    content: Element<'a, Message>,
    watch: Watch<'a, Link>,
}

/// Calls `on_rest` when the mouse rests on a link of a text.
pub fn watch_links<'a, Link: Clone + 'static>(
    content: impl Into<Element<'a, Message>>,
    spans: Vec<Span<'static, Link>>,
    (size, line_height): (f32, f32),
    align: text::Alignment,
    on_rest: impl Fn(&Link) -> Option<Message> + 'a,
    on_leave: Message,
) -> Element<'a, Message> {
    let on_rest = Box::new(on_rest);
    let watch = Watch::Links { spans, size, line_height, align, on_rest, on_leave };
    Element::new(Wrap { content: content.into(), watch })
}

/// Lets a file or folder be dragged.
pub fn draggable<'a>(content: impl Into<Element<'a, Message>>, file: PathBuf) -> Element<'a, Message> {
    let watch = Watch::<()>::Drag {
        on_start: Message::Drag(super::DragEvent::Start(file)),
        on_drop: Message::Drag(super::DragEvent::Drop),
    };
    Element::new(Wrap { content: content.into(), watch })
}

impl<Link: Clone + 'static> Widget<Message, Theme, Renderer> for Wrap<'_, Link> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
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
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        let mut child_cursor = cursor;
        match &self.watch {
            Watch::Links { spans, size, line_height, align, on_rest, on_leave } => match event {
                Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                    if std::mem::take(&mut state.is_active) {
                        shell.publish(on_leave.clone());
                    }
                    let now = Instant::now();
                    state.rests = cursor.position_in(bounds).map(|at| (at, now));
                    if state.rests.is_some() {
                        shell.request_redraw_at(now + REST);
                    }
                }
                Event::Window(window::Event::RedrawRequested(now)) => {
                    if let Some((at, since)) = state.rests {
                        if now.duration_since(since) >= REST {
                            state.rests = None;
                            // The text is laid out once more only now, to find the link.
                            let paragraph = Paragraph::with_spans(text::Text {
                                content: spans.as_slice(),
                                bounds: bounds.size(),
                                size: Pixels(*size),
                                line_height: text::LineHeight::Relative(*line_height),
                                font: iced::Font::DEFAULT,
                                align_x: *align,
                                align_y: iced::alignment::Vertical::Top,
                                shaping: text::Shaping::Advanced,
                                wrapping: text::Wrapping::WordOrGlyph,
                            });
                            let link = paragraph.hit_span(at).and_then(|i| spans.get(i)?.link.as_ref());
                            if let Some(message) = link.and_then(on_rest) {
                                state.is_active = true;
                                shell.publish(message);
                            }
                        } else {
                            shell.request_redraw_at(since + REST);
                        }
                    }
                }
                _ => {}
            },
            Watch::Drag { on_start, on_drop } => match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    state.pressed = cursor.position_over(bounds);
                }
                Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    if let (Some(from), Some(at)) = (state.pressed, cursor.position())
                        && !state.is_active
                        && at.distance(from) > DRAG_DISTANCE
                    {
                        state.is_active = true;
                        shell.publish(on_start.clone());
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    state.pressed = None;
                    if std::mem::take(&mut state.is_active) {
                        shell.publish(on_drop.clone());
                        // Letting go of a drag is not a click on the button inside.
                        child_cursor = mouse::Cursor::Unavailable;
                    }
                }
                _ => {}
            },
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            child_cursor,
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
        let is_dragging = matches!(self.watch, Watch::Drag { .. })
            && tree.state.downcast_ref::<State>().is_active;
        if is_dragging {
            return mouse::Interaction::Grabbing;
        }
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
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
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
