//! Formulas written like in LaTeX: `$x^2$` in a line and `$$...$$` on lines of their own.

use iced::font::Style;
use iced::widget::{Column, Row, Space, column, container, row, text};
use iced::{Alignment, Element, Font, Length, Padding};

use super::Message;
use super::theme::{self, PaletteTokens};
pub use crate::tex::inline;
use crate::tex::{Node, Nodes, parse};

pub const FONT: Font = Font::with_name("Cambria");

/// A formula on its own, with real fractions and roots.
pub fn view<'a>(formula: &str, size: f32, p: PaletteTokens) -> Element<'a, Message> {
    let nodes = parse(formula);
    container(view_nodes(&nodes, size, p)).center_x(Length::Fill).padding([8, 0]).into()
}

fn is_tall(nodes: &Nodes) -> bool {
    nodes.iter().any(|node| match node {
        Node::Fraction(..) | Node::Grid(_) => true,
        Node::Fence(_, inside, _) | Node::Root(_, inside) => is_tall(inside),
        _ => false,
    })
}

fn view_nodes<'a>(nodes: &Nodes, size: f32, p: PaletteTokens) -> Element<'a, Message> {
    let children = nodes.iter().map(|node| view_node(node, size, p));
    Row::with_children(children).width(Length::Shrink).align_y(Alignment::Center).into()
}

fn view_node<'a>(node: &Node, size: f32, p: PaletteTokens) -> Element<'a, Message> {
    let sign = |content: &str, size: f32, font: Font| {
        text(content.to_string()).size(size).font(font).color(p.text_primary).wrapping(text::Wrapping::None)
    };
    let line = || container(Space::new()).width(Length::Fill).height(1).style(theme::math_line);
    let small = (size * 0.72).max(9.0);
    match node {
        Node::Letter(text) => sign(text, size, Font { style: Style::Italic, ..FONT }).into(),
        Node::Sign(text) => sign(text, size, FONT).into(),
        Node::Big(text) if text.chars().count() > 1 => sign(text, size, FONT).into(),
        Node::Big(text) => sign(text, size * 1.5, FONT).into(),
        Node::Fraction(top, bottom) => container(
            column![view_nodes(top, size * 0.92, p), line(), view_nodes(bottom, size * 0.92, p)]
                .width(Length::Shrink)
                .spacing(2)
                .align_x(Alignment::Center),
        )
        .width(Length::Shrink)
        .padding([0, 3])
        .into(),
        Node::Root(index, inside) => {
            let sign_size = if is_tall(inside) { size * 1.9 } else { size * 1.1 };
            let inside = column![line(), view_nodes(inside, size, p)].width(Length::Shrink).spacing(1);
            row![view_nodes(index, small * 0.8, p), sign("√", sign_size, FONT), inside]
                .width(Length::Shrink)
                .align_y(Alignment::Center)
                .into()
        }
        Node::Script { base, above, below } => {
            let part = |nodes: &Nodes| view_nodes(nodes, small, p);
            if matches!(**base, Node::Big(_)) {
                return column![part(above), view_node(base, size, p), part(below)]
                    .width(Length::Shrink)
                    .align_x(Alignment::Center)
                    .padding([0, 3])
                    .into();
            }
            let scripts: Element<'a, Message> = match (above.is_empty(), below.is_empty()) {
                (false, true) => container(part(above)).padding(Padding::ZERO.bottom(size * 0.65)).into(),
                (true, false) => container(part(below)).padding(Padding::ZERO.top(size * 0.65)).into(),
                _ => column![part(above), part(below)].width(Length::Shrink).into(),
            };
            row![view_node(base, size, p), scripts].width(Length::Shrink).align_y(Alignment::Center).into()
        }
        Node::Fence(open, inside, close) => {
            let rows = inside.iter().find_map(|node| match node {
                Node::Grid(rows) => Some(rows.len() as f32),
                _ => None,
            });
            let scale = rows.map_or(if is_tall(inside) { 2.0 } else { 1.0 }, |rows| (rows * 1.25).max(1.0));
            row![sign(open, size * scale, FONT), view_nodes(inside, size, p), sign(close, size * scale, FONT)]
                .width(Length::Shrink)
                .align_y(Alignment::Center)
                .into()
        }
        Node::Grid(rows) => {
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            let height = size * if rows.iter().flatten().any(is_tall) { 2.8 } else { 1.6 };
            let empty = Nodes::new();
            let view_column = |column: usize| {
                let cells = rows.iter().map(|row| {
                    let cell = view_nodes(row.get(column).unwrap_or(&empty), size, p);
                    container(cell).height(height).align_y(Alignment::Center).into()
                });
                Column::with_children(cells).width(Length::Shrink).align_x(Alignment::Center).into()
            };
            Row::with_children((0..columns).map(view_column)).width(Length::Shrink).spacing(size * 0.7).into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_formulas_do_not_hang_or_crash() {
        let deep = format!("{}x", r"\frac{".repeat(5000));
        for formula in ["", "{", "}", "^", "_^_", r"\", r"\frac", r"\left", r"\begin{pmatrix} 1 & 2 \\ 3", r"\end", "é^é", &deep] {
            let _ = inline(formula);
            let _ = view(formula, 16.0, theme::current());
        }
        let matrix = parse(r"\begin{bmatrix} 1 & 2 \\ 3 & 4 \end{bmatrix} x");
        assert!(matches!(&matrix[0], Node::Fence(open, inside, _)
            if open == "[" && matches!(&inside[0], Node::Grid(rows) if rows.len() == 2 && rows[0].len() == 2)));
        assert_eq!(matrix.len(), 2);
    }
}
