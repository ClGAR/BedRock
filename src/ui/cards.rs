//! `.canvas` files: cards on an endless board, in the format of jsoncanvas.org.

use iced::widget::canvas::{self, Action, Event as CanvasEvent, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{button, column, container, row, stack, text, text_editor};
use iced::{Color, Element, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, mouse};

use super::data::{self, Value};
use super::theme::{self, PaletteTokens};
use super::{Message, diagram, options, viewer};

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 3.0;

pub struct Board {
    /// The whole file, so that everything unknown stays.
    file: Value,
    pub selected: Option<usize>,
    pub editor: text_editor::Content,
    /// Another number shows everything again.
    pub shown: u64,
}

#[derive(Debug, Clone)]
struct Card {
    area: Rectangle,
    title: String,
    body: String,
    color: Option<Color>,
    is_group: bool,
}

fn node_area(node: &Value) -> Rectangle {
    let number = |key| node.number(key) as f32;
    Rectangle::new(
        Point::new(number("x"), number("y")),
        Size::new(number("width").max(20.0), number("height").max(20.0)),
    )
}

fn node_color(node: &Value, p: PaletteTokens) -> Option<Color> {
    let color = node.text("color");
    match color.parse::<usize>() {
        // Red, orange, yellow, green, cyan and purple in Obsidian.
        Ok(number @ 1..=6) => Some([p.danger, p.warning, p.series[2], p.success, p.series[4], p.accent][number - 1]),
        _ => options::parse_hex(color).map(|[r, g, b]| Color::from_rgb8(r, g, b)),
    }
}

impl Board {
    pub fn read(source: &str) -> Option<Self> {
        let file = if source.trim().is_empty() { Value::Map(Vec::new()) } else { data::parse_json(source)? };
        matches!(file, Value::Map(_)).then(|| Self {
            file,
            selected: None,
            editor: text_editor::Content::new(),
            shown: 0,
        })
    }

    pub fn write(&self) -> String {
        data::write_json(&self.file)
    }

    fn nodes(&self) -> &[Value] {
        self.file.list("nodes")
    }

    fn nodes_mut(&mut self) -> Option<&mut Vec<Value>> {
        if self.file.get("nodes").is_none() {
            self.file.set("nodes", Value::List(Vec::new()));
        }
        let Value::Map(entries) = &mut self.file else {
            return None;
        };
        entries.iter_mut().find(|(key, _)| key == "nodes").and_then(|(_, nodes)| match nodes {
            Value::List(nodes) => Some(nodes),
            _ => None,
        })
    }

    /// The file or address the card shows, if it is not a text.
    pub fn target(&self, card: usize) -> Option<&str> {
        let node = self.nodes().get(card)?;
        [node.text("file"), node.text("url")].into_iter().find(|target| !target.is_empty())
    }

    pub fn select(&mut self, card: Option<usize>) {
        self.selected = card;
        let source = card.and_then(|card| self.nodes().get(card)).map(|node| match node.text("type") {
            "group" => node.text("label"),
            _ => node.text("text"),
        });
        self.editor = text_editor::Content::with_text(source.unwrap_or_default());
    }

    pub fn move_by(&mut self, card: usize, by: Vector) {
        let Some(node) = self.nodes().get(card) else {
            return;
        };
        let area = node_area(node);
        // A group takes the cards in it along.
        let is_group = node.text("type") == "group";
        let moved: Vec<usize> = (0..self.nodes().len())
            .filter(|&i| i == card || is_group && node_area(&self.nodes()[i]).is_within(&area))
            .collect();
        let Some(nodes) = self.nodes_mut() else {
            return;
        };
        for i in moved {
            let (x, y) = (nodes[i].number("x"), nodes[i].number("y"));
            nodes[i].set("x", Value::Number((x + f64::from(by.x)).round()));
            nodes[i].set("y", Value::Number((y + f64::from(by.y)).round()));
        }
    }

    /// Takes over the text of the editor. Returns whether something changed.
    pub fn take_text(&mut self) -> bool {
        let written = self.editor.text();
        let Some(card) = self.selected else {
            return false;
        };
        let Some(node) = self.nodes_mut().and_then(|nodes| nodes.get_mut(card)) else {
            return false;
        };
        let key = if node.text("type") == "group" { "label" } else { "text" };
        if node.text(key) == written {
            return false;
        }
        node.set(key, Value::Text(written));
        true
    }

    /// Adds a text card and selects it.
    pub fn add(&mut self, at: Point) {
        let mut number = self.nodes().len();
        let id = loop {
            let id = format!("bedrock{number:08x}");
            if self.nodes().iter().all(|node| node.text("id") != id) {
                break id;
            }
            number += 1;
        };
        let number = |value: f32| Value::Number(f64::from(value.round()));
        let card = Value::Map(vec![
            ("id".into(), Value::Text(id)),
            ("type".into(), Value::Text("text".into())),
            ("text".into(), Value::Text(String::new())),
            ("x".into(), number(at.x)),
            ("y".into(), number(at.y)),
            ("width".into(), Value::Number(250.0)),
            ("height".into(), Value::Number(60.0 * 2.0)),
        ]);
        let Some(nodes) = self.nodes_mut() else {
            return;
        };
        nodes.push(card);
        let last = nodes.len() - 1;
        self.select(Some(last));
    }

    /// Removes the selected card and the lines to it.
    pub fn remove(&mut self) {
        let Some(card) = self.selected.take() else {
            return;
        };
        let Some(nodes) = self.nodes_mut().filter(|nodes| card < nodes.len()) else {
            return;
        };
        let id = nodes.remove(card).text("id").to_string();
        if let Value::Map(entries) = &mut self.file
            && let Some((_, Value::List(edges))) = entries.iter_mut().find(|(key, _)| key == "edges")
        {
            edges.retain(|edge| edge.text("fromNode") != id && edge.text("toNode") != id);
        }
        self.select(None);
    }

    /// A free place below everything.
    pub fn free_place(&self) -> Point {
        let areas = self.nodes().iter().map(node_area);
        areas.fold(Point::ORIGIN, |place, area| Point::new(place.x.min(area.x), place.y.max(area.y + area.height + 40.0)))
    }

    pub fn view<'a>(&'a self, p: PaletteTokens) -> Element<'a, Message> {
        let mut cards: Vec<Card> = Vec::new();
        for node in self.nodes() {
            let kind = node.text("type");
            let (title, body) = match kind {
                "file" => {
                    let name = node.text("file").rsplit('/').next().unwrap_or_default();
                    (name.trim_end_matches(".md").to_string(), node.text("subpath").to_string())
                }
                "link" => (node.text("url").to_string(), String::new()),
                "group" => (node.text("label").to_string(), String::new()),
                _ => (String::new(), node.text("text").to_string()),
            };
            cards.push(Card { area: node_area(node), title, body, color: node_color(node, p), is_group: kind == "group" });
        }
        let find = |id: &str| self.nodes().iter().position(|node| node.text("id") == id);
        let lines = self.file.list("edges").iter().filter_map(|edge| {
            Some(Line {
                from: (find(edge.text("fromNode"))?, side(edge.text("fromSide"))),
                to: (find(edge.text("toNode"))?, side(edge.text("toSide"))),
                has_arrow: edge.text("toEnd") != "none",
                label: edge.text("label").to_string(),
                color: node_color(edge, p),
            })
        });
        let picture = Picture { cards, lines: lines.collect(), selected: self.selected, shown: self.shown, p };
        let picture = iced::widget::canvas(picture).width(Length::Fill).height(Length::Fill);

        let send = |event| Message::Viewer(event);
        let tool = |label: &'static str, message: Option<Message>| {
            button(text(label).size(12)).padding([4, 10]).style(theme::ghost_button).on_press_maybe(message)
        };
        let has_target = self.selected.is_some_and(|card| self.target(card).is_some());
        let mut tools = row![tool("+ Card", Some(send(viewer::Event::AddCard))), tool("Show all", Some(send(viewer::Event::ShowAll)))]
            .spacing(4);
        if let Some(card) = self.selected {
            if has_target {
                tools = tools.push(tool("Open", Some(send(viewer::Event::OpenCard(card)))));
            }
            tools = tools.push(tool("Remove", Some(send(viewer::Event::RemoveCard))));
        }
        let mut panel = column![tools].spacing(6);
        if self.selected.is_some() && !has_target {
            panel = panel.push(
                text_editor(&self.editor)
                    .placeholder("Text of the card")
                    .on_action(|action| Message::Viewer(viewer::Event::CardText(action)))
                    .size(13)
                    .max_height(180.0)
                    .style(theme::borderless_editor),
            );
        }
        let panel = container(panel).padding(8).max_width(420).style(theme::floating_popover_container);
        stack![picture, container(panel).padding(12)].width(Length::Fill).height(Length::Fill).into()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

fn side(name: &str) -> Option<Side> {
    match name {
        "top" => Some(Side::Top),
        "right" => Some(Side::Right),
        "bottom" => Some(Side::Bottom),
        "left" => Some(Side::Left),
        _ => None,
    }
}

fn point_on(area: Rectangle, side: Side) -> Point {
    let center = area.center();
    match side {
        Side::Top => Point::new(center.x, area.y),
        Side::Bottom => Point::new(center.x, area.y + area.height),
        Side::Left => Point::new(area.x, center.y),
        Side::Right => Point::new(area.x + area.width, center.y),
    }
}

/// The side of `from` that faces `to`.
fn facing(from: Rectangle, to: Rectangle) -> Side {
    let (x, y) = (to.center_x() - from.center_x(), to.center_y() - from.center_y());
    if x.abs() > y.abs() {
        if x > 0.0 { Side::Right } else { Side::Left }
    } else if y > 0.0 {
        Side::Bottom
    } else {
        Side::Top
    }
}

struct Line {
    from: (usize, Option<Side>),
    to: (usize, Option<Side>),
    has_arrow: bool,
    label: String,
    color: Option<Color>,
}

struct Picture {
    cards: Vec<Card>,
    lines: Vec<Line>,
    selected: Option<usize>,
    shown: u64,
    p: PaletteTokens,
}

#[derive(Default)]
struct State {
    /// Zoom, and the place of the board's origin on the screen.
    camera: Option<(f32, Vector)>,
    shown: u64,
    drag: Option<Drag>,
    /// Place and time of the last press, to find double clicks.
    last_press: Option<(Point, std::time::Instant)>,
}

struct Drag {
    card: Option<usize>,
    from: Point,
    by: Vector,
}

impl Picture {
    /// The camera that shows all cards.
    fn fit(&self, size: Size) -> (f32, Vector) {
        let Some(all) = self.cards.iter().map(|card| card.area).reduce(|a, b| a.union(&b)) else {
            return (1.0, Vector::new(size.width / 2.0, size.height / 2.0));
        };
        let zoom = ((size.width - 80.0) / all.width).min((size.height - 80.0) / all.height).clamp(MIN_ZOOM, 1.0);
        let center = all.center();
        (zoom, Vector::new(size.width / 2.0 - center.x * zoom, size.height / 2.0 - center.y * zoom))
    }

    fn card_at(&self, at: Point) -> Option<usize> {
        let is_there = |i: &usize| self.cards[*i].area.contains(at);
        // Cards before groups, the one on top first.
        let mut cards = (0..self.cards.len()).rev().filter(is_there);
        cards.clone().find(|&i| !self.cards[i].is_group).or_else(|| cards.next())
    }

    fn draw_card(&self, frame: &mut Frame, i: usize, by: Vector, zoom: f32) {
        let (card, p) = (&self.cards[i], self.p);
        let area = card.area + by;
        let path = Path::rounded_rectangle(area.position(), area.size(), 8.0.into());
        let color = card.color.unwrap_or(p.border_input);
        let is_selected = self.selected == Some(i);
        let fill = if card.is_group { color.scale_alpha(0.08) } else { p.card };
        frame.fill(&path, fill);
        if !card.is_group && card.color.is_some() {
            frame.fill(&path, color.scale_alpha(0.10));
        }
        let line = if is_selected { p.accent } else { color };
        let width = if is_selected { 2.5 } else { 1.2 } / zoom.min(1.0);
        frame.stroke(&path, Stroke::default().with_color(line).with_width(width));
        // Letters smaller than this cannot be read.
        if 14.0 * zoom < 4.0 {
            return;
        }
        let write = |frame: &mut Frame, content: &str, at: Point, size: f32, color: Color, width: f32| {
            frame.fill_text(Text {
                content: content.to_string(),
                position: at,
                max_width: width,
                color,
                size: Pixels(size),
                ..Text::default()
            });
        };
        if card.is_group {
            write(frame, &card.title, Point::new(area.x + 4.0, area.y - 22.0), 15.0, p.text_muted, area.width);
            return;
        }
        let inside = Rectangle::new(
            Point::new(area.x + 12.0, area.y + 10.0),
            Size::new((area.width - 24.0).max(1.0), (area.height - 14.0).max(1.0)),
        );
        // Clipping would lose the zoom of the board, so lines stop where the card ends.
        let mut y = inside.y;
        let end = inside.y + inside.height;
        if !card.title.is_empty() {
            write(frame, &card.title, Point::new(inside.x, y), 15.0, p.accent, inside.width);
            y += 24.0;
        }
        for line in card.body.lines() {
            let plain = line.trim_start_matches('#');
            let is_heading = plain.len() < line.len() && plain.starts_with(' ');
            let (content, size) = if is_heading { (plain.trim(), 17.0) } else { (line, 14.0) };
            let rows = (content.chars().count() as f32 * size * 0.52 / inside.width).ceil().max(1.0);
            if y + rows * size * 1.35 > end + 2.0 {
                break;
            }
            let content = content.replace("**", "").replace("[[", "").replace("]]", "").replace("- ", "• ");
            write(frame, &content, Point::new(inside.x, y), size, p.text_primary, inside.width);
            y += rows * size * 1.35;
        }
    }
}

impl canvas::Program<Message> for Picture {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &CanvasEvent,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if state.shown != self.shown {
            state.shown = self.shown;
            state.camera = None;
        }
        let (zoom, place) = *state.camera.get_or_insert_with(|| self.fit(bounds.size()));
        let on_board = |at: Point| Point::new((at.x - place.x) / zoom, (at.y - place.y) / zoom);
        let CanvasEvent::Mouse(event) = event else {
            return None;
        };
        match event {
            mouse::Event::WheelScrolled { delta } => {
                let at = cursor.position_in(bounds)?;
                let steps = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 60.0,
                };
                let new = (zoom * 1.12_f32.powf(steps)).clamp(MIN_ZOOM, MAX_ZOOM);
                // The point under the mouse stays where it is.
                let fixed = on_board(at);
                state.camera = Some((new, Vector::new(at.x - fixed.x * new, at.y - fixed.y * new)));
                Some(Action::request_redraw().and_capture())
            }
            mouse::Event::ButtonPressed(mouse::Button::Left | mouse::Button::Middle) => {
                let at = cursor.position_in(bounds)?;
                let now = std::time::Instant::now();
                let is_double = state.last_press.is_some_and(|(before, then)| {
                    before.distance(at) < 6.0 && now.duration_since(then) < std::time::Duration::from_millis(400)
                });
                state.last_press = if is_double { None } else { Some((at, now)) };
                let is_left = matches!(event, mouse::Event::ButtonPressed(mouse::Button::Left));
                let card = self.card_at(on_board(at)).filter(|_| is_left);
                if is_double {
                    let message = match card {
                        Some(card) => viewer::Event::OpenCard(card),
                        None => viewer::Event::AddCardAt(on_board(at)),
                    };
                    return Some(Action::publish(Message::Viewer(message)).and_capture());
                }
                state.drag = Some(Drag { card, from: at, by: Vector::ZERO });
                Some(Action::publish(Message::Viewer(viewer::Event::SelectCard(card))).and_capture())
            }
            mouse::Event::CursorMoved { .. } => {
                let drag = state.drag.as_mut()?;
                let at = cursor.position_from(bounds.position())?;
                let by = at - drag.from;
                if drag.card.is_some() {
                    drag.by = by * (1.0 / zoom);
                } else {
                    state.camera = Some((zoom, place + by));
                    drag.from = at;
                }
                Some(Action::request_redraw().and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left | mouse::Button::Middle) => {
                let drag = state.drag.take()?;
                let card = drag.card.filter(|_| drag.by.x.abs() + drag.by.y.abs() > 2.0)?;
                Some(Action::publish(Message::Viewer(viewer::Event::MoveCard(card, drag.by))).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let (zoom, place) = state.camera.filter(|_| state.shown == self.shown).unwrap_or_else(|| self.fit(bounds.size()));
        let p = self.p;
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), p.page);
        frame.translate(place);
        frame.scale(zoom);
        let drag = state.drag.as_ref().and_then(|drag| Some((drag.card?, drag.by)));
        let by = |i: usize| match drag {
            Some((card, by)) if card == i => by,
            Some((card, by)) if self.cards[card].is_group && self.cards[i].area.is_within(&self.cards[card].area) => by,
            _ => Vector::ZERO,
        };
        let visible = Rectangle::new(
            Point::new(-place.x / zoom, -place.y / zoom),
            Size::new(bounds.width / zoom, bounds.height / zoom),
        );
        let is_visible = |i: &usize| (self.cards[*i].area + by(*i)).expand(30.0).intersects(&visible);
        let shown: Vec<usize> = (0..self.cards.len()).filter(is_visible).collect();
        for &i in shown.iter().filter(|i| self.cards[**i].is_group) {
            self.draw_card(&mut frame, i, by(i), zoom);
        }
        for line in &self.lines {
            let (from, to) = (self.cards[line.from.0].area + by(line.from.0), self.cards[line.to.0].area + by(line.to.0));
            let start_side = line.from.1.unwrap_or_else(|| facing(from, to));
            let end_side = line.to.1.unwrap_or_else(|| facing(to, from));
            let (a, b) = (point_on(from, start_side), point_on(to, end_side));
            let color = line.color.unwrap_or(p.text_quiet);
            let is_sideways = matches!(end_side, Side::Left | Side::Right);
            diagram::draw_line(&mut frame, &[a, b], is_sideways, line.has_arrow, &[], 1.6, color);
            if !line.label.is_empty() && 13.0 * zoom >= 4.0 {
                frame.fill_text(Text {
                    content: line.label.clone(),
                    position: Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0),
                    color: p.text_muted,
                    size: Pixels(13.0),
                    align_x: iced::advanced::text::Alignment::Center,
                    align_y: alignment::Vertical::Bottom,
                    ..Text::default()
                });
            }
        }
        for &i in shown.iter().filter(|i| !self.cards[**i].is_group) {
            self.draw_card(&mut frame, i, by(i), zoom);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match (&state.drag, cursor.position_in(bounds)) {
            (Some(_), _) => mouse::Interaction::Grabbing,
            (None, Some(_)) => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "{\n\t\"nodes\":[\n\t\t{\"id\":\"g\",\"type\":\"group\",\"x\":0,\"y\":0,\"width\":400,\"height\":300,\"label\":\"G\"},\n\t\t{\"id\":\"a\",\"type\":\"text\",\"text\":\"Hi\",\"x\":10,\"y\":10,\"width\":100,\"height\":50,\"custom\":[1,2]},\n\t\t{\"id\":\"f\",\"type\":\"file\",\"file\":\"x/N.md\",\"x\":900,\"y\":10,\"width\":100,\"height\":50}\n\t],\n\t\"edges\":[\n\t\t{\"id\":\"e\",\"fromNode\":\"a\",\"toNode\":\"f\"}\n\t],\n\t\"other\":true\n}";

    #[test]
    fn boards_are_changed_without_touching_the_rest() {
        let mut board = Board::read(FILE).expect("canvas");
        assert_eq!(board.write(), FILE);
        assert_eq!((board.target(2), board.target(1)), (Some("x/N.md"), None));
        board.move_by(1, Vector::new(5.4, -3.0));
        assert_eq!(board.write(), FILE.replace("\"x\":10,\"y\":10,\"width\":100,\"height\":50,\"custom\"", "\"x\":15,\"y\":7,\"width\":100,\"height\":50,\"custom\""));
        board.move_by(0, Vector::new(100.0, 0.0));
        assert_eq!(board.nodes()[1].number("x"), 115.0, "cards in a group move with it");
        assert_eq!(board.nodes()[2].number("x"), 900.0);

        board.select(Some(1));
        assert!(!board.take_text());
        board.editor = text_editor::Content::with_text("New\ntext");
        assert!(board.take_text());
        assert_eq!(board.nodes()[1].text("text"), "New\ntext");
        board.remove();
        assert_eq!((board.nodes().len(), board.file.list("edges").len()), (2, 0));
        board.remove();
        assert_eq!(board.nodes().len(), 2);
        board.add(Point::new(1.0, 2.0));
        assert_eq!((board.nodes().len(), board.selected), (3, Some(2)));
        assert_eq!(board.file.get("other"), Some(&Value::Bool(true)));
        assert!(Board::read(&board.write()).is_some());
    }

    #[test]
    fn empty_and_broken_files() {
        let mut board = Board::read(" ").expect("new");
        board.add(board.free_place());
        assert_eq!(board.nodes().len(), 1);
        assert!(Board::read("[]").is_none() && Board::read("{").is_none());
        let odd = Board::read("{\"nodes\":[1,{}],\"edges\":[{}]}").expect("odd");
        let _ = odd.view(theme::current());
    }
}
