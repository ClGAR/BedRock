//! Diagrams from ```` ```mermaid ```` blocks: flowcharts and sequence diagrams.

use std::collections::HashMap;

use iced::widget::canvas::{self, Frame, Geometry, LineDash, Path, Stroke, Text};
use iced::{Element, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, mouse};

use super::theme::{self, PaletteTokens};
use super::Message;

const TEXT_SIZE: f32 = 13.0;
const CHAR: f32 = 7.1;
const LINE: f32 = 17.0;
/// Between boxes of one layer, and between layers.
const GAP: f32 = 26.0;
const LAYER_GAP: f32 = 54.0;
const MAX_NODES: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Box,
    Round,
    Circle,
    Diamond,
    Note,
}

#[derive(Debug, Clone, PartialEq)]
enum Item {
    Box { area: Rectangle, shape: Shape, text: String },
    Line { points: Vec<Point>, is_sideways: bool, has_arrow: bool, is_dashed: bool, is_thick: bool },
    Label { at: Point, text: String },
}

/// A finished drawing, back to front.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    size: Size,
    items: Vec<Item>,
}

fn text_size(text: &str) -> Size {
    let width = text.lines().map(|line| line.chars().count()).max().unwrap_or(0) as f32;
    Size::new(width * CHAR, text.lines().count().max(1) as f32 * LINE)
}

/// Label text without quotes, with line breaks, wrapped at a readable width.
fn clean(label: &str) -> String {
    let label = label.trim().trim_matches('"');
    let label = label.replace("<br/>", "\n").replace("<br>", "\n").replace("<br />", "\n").replace("\\n", "\n");
    let mut out = String::new();
    for (i, line) in label.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut width = 0;
        for word in line.split_whitespace() {
            let length = word.chars().count();
            if width > 0 {
                let is_full = width + length > 28;
                out.push(if is_full { '\n' } else { ' ' });
                width = if is_full { 0 } else { width + 1 };
            }
            out.push_str(word);
            width += length;
        }
    }
    out
}

/// The drawing for a diagram, or `None` for kinds that are not known.
pub fn read(source: &str) -> Option<Drawing> {
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("%%"));
    let head = lines.next()?;
    let mut words = head.trim_end_matches(';').split_whitespace();
    match words.next()? {
        "graph" | "flowchart" => {
            let direction = words.next().unwrap_or("TD").to_string();
            let chart = Chart::read(lines);
            (!chart.nodes.is_empty()).then(|| chart.lay_out(&direction))
        }
        "sequenceDiagram" => sequence(lines),
        _ => None,
    }
}

// ---- Flowcharts

struct Node {
    text: String,
    shape: Shape,
}

struct Edge {
    from: usize,
    to: usize,
    label: String,
    has_arrow: bool,
    is_dashed: bool,
    is_thick: bool,
}

#[derive(Default)]
struct Chart {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    by_id: HashMap<String, usize>,
}

/// An arrow like `-->`, `-.->`, `==>`, `---` or `-- text -->` at the start of a text: the
/// label, its look and its length.
fn read_arrow(text: &str) -> Option<(String, bool, bool, bool, usize)> {
    let body = text.trim_start_matches(['<', 'o', 'x']);
    let skipped = text.len() - body.len();
    let run = |text: &str| text.bytes().take_while(|b| b"-=.".contains(b)).count();
    let first = run(body);
    if first < 2 {
        return None;
    }
    let line = &body[..first];
    let (is_dashed, is_thick) = (line.contains('.'), line.contains('='));
    let rest = &body[first..];
    let ends_with_sign = |rest: &str| rest.starts_with('>') || rest.starts_with("o ") || rest.starts_with("x ");
    if ends_with_sign(rest) || first > 2 {
        let has_arrow = rest.starts_with('>');
        let mut length = skipped + first + usize::from(ends_with_sign(rest));
        let after = text[length..].trim_start();
        if let Some(label) = after.strip_prefix('|')
            && let Some(end) = label.find('|')
        {
            length = text.len() - after.len() + end + 2;
            return Some((clean(&label[..end]), has_arrow, is_dashed, is_thick, length));
        }
        return Some((String::new(), has_arrow, is_dashed, is_thick, length));
    }
    // `-- text -->`
    let end = ["-->", "---", "==>", "===", ".->", ".-"].iter().filter_map(|end| rest.find(end)).min()?;
    let tail = &rest[end..];
    let second = run(tail);
    let has_arrow = tail[second..].starts_with('>');
    let length = skipped + first + end + second + usize::from(has_arrow);
    Some((clean(&rest[..end]), has_arrow, is_dashed, is_thick, length))
}

impl Chart {
    fn read<'a>(lines: impl Iterator<Item = &'a str>) -> Self {
        let mut chart = Self::default();
        const SKIPPED: [&str; 8] =
            ["subgraph", "end", "style", "classDef", "class", "linkStyle", "click", "direction"];
        for line in lines.flat_map(|line| line.split(';')).map(str::trim) {
            let word = line.split_whitespace().next().unwrap_or_default();
            if !word.is_empty() && !SKIPPED.contains(&word) && chart.nodes.len() < MAX_NODES {
                chart.read_line(line);
            }
        }
        chart
    }

    fn read_line(&mut self, line: &str) {
        let mut rest = line;
        let mut before: Vec<usize> = Vec::new();
        let mut arrow = None;
        loop {
            let mut group = Vec::new();
            while let Some((node, length)) = self.read_node(rest) {
                group.push(node);
                rest = rest[length..].trim_start();
                match rest.strip_prefix('&') {
                    Some(more) => rest = more.trim_start(),
                    None => break,
                }
            }
            if let Some((label, has_arrow, is_dashed, is_thick)) = arrow.take() {
                for &from in &before {
                    for &to in &group {
                        let label = String::clone(&label);
                        self.edges.push(Edge { from, to, label, has_arrow, is_dashed, is_thick });
                    }
                }
            }
            let Some((label, has_arrow, is_dashed, is_thick, length)) = read_arrow(rest) else {
                return;
            };
            if group.is_empty() {
                return;
            }
            arrow = Some((label, has_arrow, is_dashed, is_thick));
            before = group;
            rest = rest[length..].trim_start();
        }
    }

    /// A node like `id`, `id[Text]`, `id(Text)` or `id{Text}`, and its length.
    fn read_node(&mut self, text: &str) -> Option<(usize, usize)> {
        let bytes = text.as_bytes();
        let mut end = 0;
        for (i, c) in text.char_indices() {
            // A minus belongs to a name only between letters: `a-b`, but not `a-->b`.
            let is_inner_minus = c == '-' && i > 0 && bytes.get(i + 1).is_some_and(u8::is_ascii_alphanumeric);
            if !(c.is_alphanumeric() || c == '_' || is_inner_minus) {
                break;
            }
            end = i + c.len_utf8();
        }
        if end == 0 {
            return None;
        }
        let id = &text[..end];
        const SHAPES: [(&str, &str, Shape); 10] = [
            ("([", "])", Shape::Round),
            ("[[", "]]", Shape::Box),
            ("[(", ")]", Shape::Round),
            ("((", "))", Shape::Circle),
            ("{{", "}}", Shape::Diamond),
            ("[/", "/]", Shape::Box),
            ("[", "]", Shape::Box),
            ("(", ")", Shape::Round),
            ("{", "}", Shape::Diamond),
            (">", "]", Shape::Box),
        ];
        let after = &text[end..];
        let found = SHAPES.iter().find_map(|(open, close, shape)| {
            let inside = after.strip_prefix(open)?;
            let stop = inside.find(close)?;
            Some((clean(&inside[..stop]), *shape, open.len() + stop + close.len()))
        });
        let node = *self.by_id.entry(id.to_string()).or_insert_with(|| {
            self.nodes.push(Node { text: id.to_string(), shape: Shape::Box });
            self.nodes.len() - 1
        });
        let mut length = end;
        if let Some((label, shape, extra)) = found {
            self.nodes[node] = Node { text: label, shape };
            length += extra;
        }
        // `id:::class`
        if let Some(class) = text[length..].strip_prefix(":::") {
            length += 3 + class.bytes().take_while(u8::is_ascii_alphanumeric).count();
        }
        Some((node, length))
    }

    /// Edges that lead back to a node they come from, so that the rest has an order.
    fn back_edges(&self) -> Vec<bool> {
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        for (i, edge) in self.edges.iter().enumerate() {
            out[edge.from].push(i);
        }
        let mut is_back = vec![false; self.edges.len()];
        // 0: new, 1: on the way, 2: done.
        let mut state = vec![0_u8; self.nodes.len()];
        for start in 0..self.nodes.len() {
            if state[start] != 0 {
                continue;
            }
            state[start] = 1;
            let mut way = vec![(start, 0)];
            while let Some((node, next)) = way.last_mut() {
                let Some(&edge) = out[*node].get(*next) else {
                    state[*node] = 2;
                    way.pop();
                    continue;
                };
                *next += 1;
                let to = self.edges[edge].to;
                match state[to] {
                    0 => {
                        state[to] = 1;
                        way.push((to, 0));
                    }
                    1 => is_back[edge] = true,
                    _ => {}
                }
            }
        }
        is_back
    }

    fn lay_out(&self, direction: &str) -> Drawing {
        let is_sideways = matches!(direction, "LR" | "RL");
        let is_reversed = matches!(direction, "BT" | "RL");
        let is_back = self.back_edges();
        let ends = |i: usize| {
            let edge = &self.edges[i];
            if is_back[i] { (edge.to, edge.from) } else { (edge.from, edge.to) }
        };

        // The layer of a node is one after the last node that leads to it.
        let mut layer = vec![0_usize; self.nodes.len()];
        for _ in 0..self.nodes.len() {
            let mut is_done = true;
            for i in 0..self.edges.len() {
                let (from, to) = ends(i);
                if from != to && layer[to] <= layer[from] {
                    layer[to] = layer[from] + 1;
                    is_done = false;
                }
            }
            if is_done {
                break;
            }
        }

        let sizes: Vec<Size> = self
            .nodes
            .iter()
            .map(|node| {
                let text = text_size(&node.text);
                match node.shape {
                    Shape::Diamond => Size::new(text.width * 1.35 + 44.0, text.height * 1.5 + 30.0),
                    Shape::Circle => {
                        let side = text.width.max(text.height) + 28.0;
                        Size::new(side, side)
                    }
                    _ => Size::new(text.width + 28.0, text.height + 18.0),
                }
            })
            .collect();
        // Places: the nodes, then one for each layer a long edge passes.
        let mut layers: Vec<Vec<usize>> = vec![Vec::new(); layer.iter().max().map_or(0, |last| last + 1)];
        let mut place_sizes = sizes.clone();
        for (node, &layer) in layer.iter().enumerate() {
            layers[layer].push(node);
        }
        let mut ways: Vec<Vec<usize>> = Vec::new();
        for i in 0..self.edges.len() {
            let (from, to) = ends(i);
            let mut way = vec![from];
            for between in layers.iter_mut().take(layer[to]).skip(layer[from] + 1) {
                place_sizes.push(Size::new(6.0, 6.0));
                between.push(place_sizes.len() - 1);
                way.push(place_sizes.len() - 1);
            }
            way.push(to);
            ways.push(way);
        }

        // Each place wants to be in the middle of the places it is connected to.
        let mut near: Vec<Vec<usize>> = vec![Vec::new(); place_sizes.len()];
        for pair in ways.iter().flat_map(|way| way.windows(2)) {
            near[pair[0]].push(pair[1]);
            near[pair[1]].push(pair[0]);
        }
        let mut position = vec![0.0_f32; place_sizes.len()];
        for nodes in &layers {
            for (at, &node) in nodes.iter().enumerate() {
                position[node] = at as f32;
            }
        }
        let layer_count = layers.len();
        for sweep in 0..6 {
            let order: Vec<usize> =
                if sweep % 2 == 0 { (0..layer_count).collect() } else { (0..layer_count).rev().collect() };
            for number in order {
                let mut wanted: Vec<(f32, usize)> = layers[number]
                    .iter()
                    .map(|&node| {
                        let sum: f32 = near[node].iter().map(|&other| position[other]).sum();
                        let count = near[node].len();
                        (if count == 0 { position[node] } else { sum / count as f32 }, node)
                    })
                    .collect();
                wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
                layers[number] = wanted.iter().map(|(_, node)| *node).collect();
                for (at, (_, node)) in wanted.iter().enumerate() {
                    position[*node] = at as f32;
                }
            }
        }

        // Across: side by side, then moved toward what they are connected to.
        let across = |size: Size| if is_sideways { size.height } else { size.width };
        let along = |size: Size| if is_sideways { size.width } else { size.height };
        let mut center = vec![0.0_f32; place_sizes.len()];
        for nodes in &layers {
            let total: f32 = nodes.iter().map(|&node| across(place_sizes[node]) + GAP).sum();
            let mut at = -total / 2.0;
            for &node in nodes {
                let size = across(place_sizes[node]) + GAP;
                center[node] = at + size / 2.0;
                at += size;
            }
        }
        for sweep in 0..8 {
            let order: Vec<usize> =
                if sweep % 2 == 0 { (0..layer_count).collect() } else { (0..layer_count).rev().collect() };
            for number in order {
                let nodes = &layers[number];
                let wanted: Vec<f32> = nodes
                    .iter()
                    .map(|&node| {
                        let sum: f32 = near[node].iter().map(|&other| center[other]).sum();
                        if near[node].is_empty() { center[node] } else { sum / near[node].len() as f32 }
                    })
                    .collect();
                let distance =
                    |a: usize, b: usize| (across(place_sizes[a]) + across(place_sizes[b])) / 2.0 + GAP;
                // Packed from the left and from the right; the middle of both is balanced.
                let mut left = wanted.clone();
                for i in 1..nodes.len() {
                    left[i] = left[i].max(left[i - 1] + distance(nodes[i - 1], nodes[i]));
                }
                let mut right = wanted;
                for i in (0..nodes.len().saturating_sub(1)).rev() {
                    right[i] = right[i].min(right[i + 1] - distance(nodes[i], nodes[i + 1]));
                }
                for (i, &node) in nodes.iter().enumerate() {
                    center[node] = (left[i] + right[i]) / 2.0;
                }
            }
        }

        let has_labels = self.edges.iter().any(|edge| !edge.label.is_empty());
        let label_space = if !has_labels {
            0.0
        } else if is_sideways {
            self.edges.iter().map(|edge| text_size(&edge.label).width).fold(0.0, f32::max)
        } else {
            LINE
        };
        let mut start = 0.0;
        let mut middle = vec![0.0_f32; place_sizes.len()];
        for nodes in &layers {
            let deep = nodes.iter().map(|&node| along(place_sizes[node])).fold(0.0, f32::max);
            for &node in nodes {
                middle[node] = start + deep / 2.0;
            }
            start += deep + LAYER_GAP + label_space;
        }
        let length = start - LAYER_GAP - label_space;
        let first = (0..center.len())
            .map(|i| center[i] - across(place_sizes[i]) / 2.0)
            .fold(f32::INFINITY, f32::min);
        let last = (0..center.len())
            .map(|i| center[i] + across(place_sizes[i]) / 2.0)
            .fold(f32::NEG_INFINITY, f32::max);
        const EDGE: f32 = 4.0;
        // Room at the side for arrows from a node to itself.
        let loops = if self.edges.iter().any(|edge| edge.from == edge.to) { 40.0 } else { 0.0 };
        let point = |along: f32, across: f32| {
            let along = if is_reversed { length - along } else { along } + EDGE;
            let across = across - first + EDGE;
            if is_sideways { Point::new(along, across) } else { Point::new(across, along) }
        };
        let size = {
            let (along, across) = (length + EDGE * 2.0, last - first + EDGE * 2.0 + loops);
            if is_sideways { Size::new(along, across) } else { Size::new(across, along) }
        };

        let mut items = Vec::new();
        let mut labels = Vec::new();
        for (i, edge) in self.edges.iter().enumerate() {
            let (has_arrow, is_dashed, is_thick) = (edge.has_arrow, edge.is_dashed, edge.is_thick);
            if edge.from == edge.to {
                let half = across(sizes[edge.from]) / 2.0;
                let (m, c) = (middle[edge.from], center[edge.from] + half);
                let points = vec![point(m - 8.0, c), point(m - 8.0, c + 26.0), point(m + 8.0, c + 26.0), point(m + 8.0, c)];
                items.push(Item::Line { points, is_sideways: !is_sideways, has_arrow, is_dashed, is_thick });
                continue;
            }
            let way = &ways[i];
            let mut points: Vec<Point> = way.iter().map(|&place| point(middle[place], center[place])).collect();
            let (from, to) = ends(i);
            let last_at = points.len() - 1;
            points[0] = point(middle[from] + along(sizes[from]) / 2.0, center[from]);
            points[last_at] = point(middle[to] - along(sizes[to]) / 2.0, center[to]);
            if is_back[i] {
                points.reverse();
            }
            if !edge.label.is_empty() {
                let at = (points.len() - 1) / 2;
                let (a, b) = (points[at], points[at + 1]);
                let at = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                labels.push(Item::Label { at, text: edge.label.clone() });
            }
            items.push(Item::Line { points, is_sideways, has_arrow, is_dashed, is_thick });
        }
        for (i, node) in self.nodes.iter().enumerate() {
            let at = point(middle[i], center[i]);
            let corner = Point::new(at.x - sizes[i].width / 2.0, at.y - sizes[i].height / 2.0);
            let area = Rectangle::new(corner, sizes[i]);
            items.push(Item::Box { area, shape: node.shape, text: node.text.clone() });
        }
        items.extend(labels);
        Drawing { size, items }
    }
}

// ---- Sequence diagrams

fn sequence<'a>(lines: impl Iterator<Item = &'a str>) -> Option<Drawing> {
    enum Step {
        Message { from: usize, to: usize, text: String, is_dashed: bool, has_arrow: bool },
        Note { from: usize, to: usize, text: String },
        Part(String),
    }
    let mut people: Vec<(String, String)> = Vec::new();
    let mut steps = Vec::new();
    let mut person = |id: &str, name: Option<&str>| {
        let id = id.trim().trim_start_matches(['+', '-']);
        let at = people.iter().position(|(known, _)| known == id).unwrap_or_else(|| {
            people.push((id.to_string(), clean(id)));
            people.len() - 1
        });
        if let Some(name) = name {
            people[at].1 = clean(name);
        }
        at
    };
    for line in lines.take(MAX_NODES) {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "participant" | "actor" => {
                let (id, name) = rest.split_once(" as ").map_or((rest, None), |(id, name)| (id, Some(name)));
                person(id, name);
            }
            "Note" | "note" => {
                let (place, text) = rest.split_once(':').unwrap_or((rest, ""));
                let ids = ["over ", "left of ", "right of "].iter().find_map(|start| place.strip_prefix(start));
                let mut ids = ids.unwrap_or(place).split(',');
                let from = person(ids.next().unwrap_or_default(), None);
                let to = ids.next().map_or(from, |id| person(id, None));
                steps.push(Step::Note { from: from.min(to), to: from.max(to), text: clean(text) });
            }
            "loop" | "alt" | "else" | "opt" | "par" | "and" | "critical" | "break" => {
                steps.push(Step::Part(clean(&format!("{word} {rest}"))));
            }
            "end" | "activate" | "deactivate" | "autonumber" | "rect" | "title" => {}
            _ => {
                let (way, text) = line.split_once(':').unwrap_or((line, ""));
                const ARROWS: [&str; 8] = ["-->>", "->>", "--x", "--)", "-->", "-x", "-)", "->"];
                let found = ARROWS.iter().filter_map(|arrow| Some((way.find(arrow)?, *arrow)));
                let Some((at, arrow)) = found.min_by_key(|(at, arrow)| (*at, 9 - arrow.len())) else {
                    continue;
                };
                let (from, to) = (person(&way[..at], None), person(&way[at + arrow.len()..], None));
                let has_arrow = !matches!(arrow, "->" | "-->");
                steps.push(Step::Message { from, to, text: clean(text), is_dashed: arrow.starts_with("--"), has_arrow });
            }
        }
    }
    if people.is_empty() {
        return None;
    }

    // Far enough apart for the names and for the texts between neighbors.
    let widths: Vec<f32> = people.iter().map(|(_, name)| text_size(name).width + 28.0).collect();
    let mut gaps: Vec<f32> = widths.windows(2).map(|pair| (pair[0] + pair[1]) / 2.0 + 30.0).collect();
    for step in &steps {
        let (from, to, text) = match step {
            Step::Message { from, to, text, .. } | Step::Note { from, to, text } => (*from, *to, text),
            Step::Part(_) => continue,
        };
        let (first, last) = (from.min(to), from.max(to));
        let needed = (text_size(text).width + 36.0) / (last - first).max(1) as f32;
        for gap in gaps.iter_mut().take(last.max(first + 1)).skip(first) {
            *gap = gap.max(needed);
        }
    }
    let mut x = vec![widths[0] / 2.0 + 4.0];
    for gap in &gaps {
        x.push(x[x.len() - 1] + gap);
    }
    let mut width = x[x.len() - 1] + widths[widths.len() - 1] / 2.0 + 4.0;
    let head = people.iter().map(|(_, name)| text_size(name).height).fold(0.0, f32::max) + 18.0;
    let mut y = head + 22.0;
    let mut items = Vec::new();
    for step in &steps {
        match step {
            Step::Message { from, to, text, is_dashed, has_arrow } => {
                let height = if text.is_empty() { 0.0 } else { text_size(text).height };
                let (a, b) = (x[*from], x[*to]);
                let (has_arrow, is_dashed) = (*has_arrow, *is_dashed);
                let line = |points| Item::Line { points, is_sideways: true, has_arrow, is_dashed, is_thick: false };
                if from == to {
                    items.push(line(vec![Point::new(a, y), Point::new(a + 34.0, y), Point::new(a + 34.0, y + 18.0), Point::new(a, y + 18.0)]));
                    let half = text_size(text).width / 2.0;
                    items.push(Item::Label { at: Point::new(a + 42.0 + half, y + 9.0), text: text.clone() });
                    width = width.max(a + 50.0 + half * 2.0);
                    y += 26.0 + height;
                } else {
                    y += height;
                    if !text.is_empty() {
                        items.push(Item::Label { at: Point::new((a + b) / 2.0, y - height / 2.0 - 3.0), text: text.clone() });
                    }
                    items.push(line(vec![Point::new(a, y), Point::new(b, y)]));
                    y += 24.0;
                }
            }
            Step::Note { from, to, text } => {
                let size = text_size(text);
                let half = (size.width / 2.0 + 12.0).max((x[*to] - x[*from]) / 2.0 + 20.0);
                let middle = ((x[*from] + x[*to]) / 2.0).max(half + 2.0);
                let area = Rectangle::new(Point::new(middle - half, y - 8.0), Size::new(half * 2.0, size.height + 12.0));
                width = width.max(middle + half + 4.0);
                items.push(Item::Box { area, shape: Shape::Note, text: text.clone() });
                y += size.height + 26.0;
            }
            Step::Part(text) => {
                let points = vec![Point::new(4.0, y), Point::new(width - 4.0, y)];
                items.push(Item::Line { points, is_sideways: true, has_arrow: false, is_dashed: true, is_thick: false });
                items.push(Item::Label { at: Point::new(text_size(text).width / 2.0 + 12.0, y), text: text.clone() });
                y += 28.0;
            }
        }
    }
    let mut all = Vec::new();
    for (i, (_, name)) in people.iter().enumerate() {
        let points = vec![Point::new(x[i], head), Point::new(x[i], y)];
        all.push(Item::Line { points, is_sideways: false, has_arrow: false, is_dashed: true, is_thick: false });
        let area = Rectangle::new(Point::new(x[i] - widths[i] / 2.0, 2.0), Size::new(widths[i], head - 2.0));
        all.push(Item::Box { area, shape: Shape::Box, text: name.clone() });
    }
    all.extend(items);
    Some(Drawing { size: Size::new(width, y + 4.0), items: all })
}

// ---- Drawing

struct Picture {
    drawing: Drawing,
    p: PaletteTokens,
}

/// Draws a line through points with soft bends, and an arrow at its end.
#[allow(clippy::too_many_arguments)]
pub fn draw_line(frame: &mut Frame, points: &[Point], is_sideways: bool, has_arrow: bool, dash: &[f32], width: f32, color: iced::Color) {
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return;
    };
    let bend = |a: Point, b: Point| {
        if is_sideways {
            let middle = (a.x + b.x) / 2.0;
            (Point::new(middle, a.y), Point::new(middle, b.y))
        } else {
            let middle = (a.y + b.y) / 2.0;
            (Point::new(a.x, middle), Point::new(b.x, middle))
        }
    };
    let path = Path::new(|path| {
        path.move_to(first);
        for pair in points.windows(2) {
            let is_straight = pair[0].x == pair[1].x || pair[0].y == pair[1].y;
            if is_straight {
                path.line_to(pair[1]);
            } else {
                let (a, b) = bend(pair[0], pair[1]);
                path.bezier_curve_to(a, b, pair[1]);
            }
        }
    });
    let stroke = Stroke {
        line_dash: LineDash { segments: dash, offset: 0 },
        ..Stroke::default().with_color(color).with_width(width)
    };
    frame.stroke(&path, stroke);
    if !has_arrow || points.len() < 2 {
        return;
    }
    // The curve arrives straight along its axis.
    let before = points[points.len() - 2];
    let is_level = before.y == last.y || (is_sideways && before.x != last.x);
    let direction = if is_level {
        Vector::new((last.x - before.x).signum(), 0.0)
    } else {
        Vector::new(0.0, (last.y - before.y).signum())
    };
    let side = Vector::new(-direction.y, direction.x);
    let back = Point::new(last.x - direction.x * 8.0, last.y - direction.y * 8.0);
    let head = Path::new(|path| {
        path.move_to(last);
        path.line_to(back + side * 4.0);
        path.line_to(back - side * 4.0);
        path.close();
    });
    frame.fill(&head, color);
}

impl canvas::Program<Message> for Picture {
    type State = canvas::Cache;

    fn draw(
        &self,
        cache: &canvas::Cache,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        vec![cache.draw(renderer, bounds.size(), |frame| {
            let Drawing { size, items } = &self.drawing;
            let scale = (bounds.width / size.width).min(1.0);
            frame.translate(Vector::new((bounds.width - size.width * scale) / 2.0, 0.0));
            frame.scale(scale);
            items.iter().for_each(|item| draw_item(frame, item, self.p));
        })]
    }
}

fn draw_item(frame: &mut Frame, item: &Item, p: PaletteTokens) {
    let write = |frame: &mut Frame, at: Point, content: &str, color| {
        frame.fill_text(Text {
            content: content.to_string(),
            position: at,
            color,
            size: Pixels(TEXT_SIZE),
            line_height: iced::widget::text::LineHeight::Absolute(Pixels(LINE)),
            align_x: iced::advanced::text::Alignment::Center,
            align_y: alignment::Vertical::Center,
            ..Text::default()
        });
    };
    match item {
        Item::Line { points, is_sideways, has_arrow, is_dashed, is_thick } => {
            let dash: &[f32] = if *is_dashed { &[4.0, 4.0] } else { &[] };
            let width = if *is_thick { 2.4 } else { 1.2 };
            draw_line(frame, points, *is_sideways, *has_arrow, dash, width, p.text_muted);
        }
        Item::Label { at, text } => {
            let size = text_size(text);
            let corner = Point::new(at.x - size.width / 2.0 - 4.0, at.y - size.height / 2.0);
            frame.fill_rectangle(corner, Size::new(size.width + 8.0, size.height), p.surface);
            write(frame, *at, text, p.text_muted);
        }
        Item::Box { area, shape, text } => {
            let center = area.center();
            let path = match shape {
                Shape::Diamond => Path::new(|path| {
                    path.move_to(Point::new(center.x, area.y));
                    path.line_to(Point::new(area.x + area.width, center.y));
                    path.line_to(Point::new(center.x, area.y + area.height));
                    path.line_to(Point::new(area.x, center.y));
                    path.close();
                }),
                Shape::Circle => Path::circle(center, area.width / 2.0),
                Shape::Round => Path::rounded_rectangle(area.position(), area.size(), (area.height / 2.0).min(16.0).into()),
                Shape::Box | Shape::Note => Path::rounded_rectangle(area.position(), area.size(), 4.0.into()),
            };
            let (fill, line) = if *shape == Shape::Note { (p.tag_bg, p.border) } else { (p.card, p.accent) };
            frame.fill(&path, fill);
            frame.stroke(&path, Stroke::default().with_color(line).with_width(1.2));
            write(frame, center, text, p.text_primary);
        }
    }
}

/// A diagram, or `None` if it cannot be drawn. `available` is the width of the note.
pub fn view<'a>(source: &str, available: f32) -> Option<Element<'a, Message>> {
    let drawing = read(source)?;
    let scale = (available / drawing.size.width).min(1.0);
    let height = drawing.size.height * scale;
    let picture = Picture { drawing, p: theme::current() };
    Some(iced::widget::canvas(picture).width(Length::Fill).height(height).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(drawing: &Drawing) -> Vec<(String, Rectangle)> {
        let area = |item: &Item| match item {
            Item::Box { area, text, .. } => Some((text.clone(), *area)),
            _ => None,
        };
        drawing.items.iter().filter_map(area).collect()
    }

    #[test]
    fn flowcharts_are_laid_out_without_overlaps() {
        let source = "graph TD;\n%% note\nA[Start here] --> B{Is it?}\nB -->|Yes| C(OK)\nB -- No --> D((x))\nC & D -.-> E\nE ==> A\nE --> E\nA --> E\nsubgraph s\nend\nstyle A fill:#f9f\n";
        for direction in ["TD", "LR", "BT", "RL"] {
            let drawing = read(&source.replace("TD", direction)).expect("chart");
            let all = boxes(&drawing);
            assert_eq!(
                all.iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>(),
                ["Start here", "Is it?", "OK", "x", "E"]
            );
            let page = Rectangle::with_size(drawing.size);
            for (i, (text, area)) in all.iter().enumerate() {
                assert!(area.is_within(&page), "{text} {area:?} {page:?}");
                assert!(all[..i].iter().all(|(_, other)| !other.intersects(area)), "{direction} {text}");
            }
            let is_down = all[0].1.y < all[4].1.y;
            let is_right = all[0].1.x < all[4].1.x;
            assert!(match direction { "TD" => is_down, "BT" => !is_down, "LR" => is_right, _ => !is_right });
            let lines = drawing.items.iter().filter(|item| matches!(item, Item::Line { .. })).count();
            assert_eq!(lines, 8);
            let labels = |item: &Item| matches!(item, Item::Label { text, .. } if text == "Yes" || text == "No");
            assert_eq!(drawing.items.iter().filter(|item| labels(item)).count(), 2);
        }
    }

    #[test]
    fn sequences_are_read() {
        let source = "sequenceDiagram\nparticipant A as Ann\nA->>+B: Hello<br>you\nB-->>-A: Hi\nA->>A: think\nNote over A,B: both\nloop daily\nB-)A: x\nend\n";
        let drawing = read(source).expect("sequence");
        let texts: Vec<String> = boxes(&drawing).into_iter().map(|(text, _)| text).collect();
        assert_eq!(texts, ["Ann", "B", "both"]);
        assert!(drawing.size.width > 100.0 && drawing.size.height > 200.0);
    }

    #[test]
    fn other_or_broken_diagrams_are_no_drawing_and_no_crash() {
        for source in ["", "pie\n\"a\": 1", "graph TD", "graph LR\n-->", "sequenceDiagram"] {
            assert_eq!(read(source), None, "{source}");
        }
        for source in ["graph LR\na--", "graph\na[b", "graph\né-->ü|x", "graph\na-->|x", "sequenceDiagram\n->>:", "graph\na-b --> c-d"] {
            let _ = read(source);
        }
        let long: String = (0..600).map(|i| format!("n{i} --> n{}\n", i + 1)).collect();
        assert!(read(&format!("graph TD\n{long}")).is_some());
    }
}
