//! Code in colors, shown and while it is edited.

use std::ops::Range;

use iced::advanced::text::highlighter::Format;
use iced::advanced::text::{Highlighter, Span};
use iced::widget::{rich_text, text};
use iced::{Color, Element, Font, Length};

use super::theme::PaletteTokens;
use super::{Message, theme};
use crate::highlight::{Kind, Language, color_line, language};

fn color(kind: Kind, p: PaletteTokens) -> Color {
    match kind {
        Kind::Comment => p.text_quiet,
        Kind::Text => p.success,
        Kind::Number | Kind::Value => p.warning,
        Kind::Keyword => p.accent,
        Kind::Call => p.series[1],
    }
}

/// Longer code is shown in one color, because each colored word costs memory.
const MAX_COLORED: usize = 60_000;

/// Code that is only shown.
pub fn view<'a>(code: &'a str, name: &str, size: f32, p: PaletteTokens) -> Element<'a, Message> {
    let Some(language) = language(name).filter(|_| code.len() <= MAX_COLORED) else {
        return text(if code.is_empty() { " " } else { code })
            .size(size)
            .font(Font::MONOSPACE)
            .color(p.text_primary)
            .into();
    };
    let mut spans: Vec<Span<'a, ()>> = Vec::new();
    let mut open = None;
    let mut plain_start = 0;
    let mut line_start = 0;
    for line in code.split_inclusive('\n') {
        let parts = color_line(language, line.trim_end_matches(['\n', '\r']), &mut open);
        for (range, kind) in parts {
            let (start, end) = (line_start + range.start, line_start + range.end);
            if plain_start < start {
                spans.push(Span::new(&code[plain_start..start]));
            }
            spans.push(Span::new(&code[start..end]).color(color(kind, p)));
            plain_start = end;
        }
        line_start += line.len();
    }
    if plain_start < code.len() || spans.is_empty() {
        spans.push(Span::new(if code.is_empty() { " " } else { &code[plain_start..] }));
    }
    rich_text(spans).size(size).font(Font::MONOSPACE).color(p.text_primary).width(Length::Fill).into()
}

/// Colors for code while it is edited.
pub struct CodeColors {
    language: Option<&'static Language>,
    /// What is open at the start of each line that was colored.
    open: Vec<Option<usize>>,
}

impl Highlighter for CodeColors {
    type Settings = String;
    type Highlight = Kind;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Kind)>;

    fn new(name: &String) -> Self {
        Self { language: language(name), open: vec![None] }
    }

    fn update(&mut self, name: &String) {
        *self = Self::new(name);
    }

    fn change_line(&mut self, line: usize) {
        self.open.truncate((line + 1).max(1));
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let mut open = self.open.last().copied().flatten();
        let parts = self.language.map(|language| color_line(language, line, &mut open));
        self.open.push(open);
        parts.unwrap_or_default().into_iter()
    }

    fn current_line(&self) -> usize {
        self.open.len() - 1
    }
}

pub fn format(kind: &Kind, theme: &iced::Theme) -> Format<Font> {
    Format { color: Some(color(*kind, theme::from_theme(theme))), font: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_a_line_colors_the_rest_again() {
        let mut colors = CodeColors::new(&"lua".to_string());
        for line in ["--[[", "a", "]]"] {
            assert_eq!(colors.highlight_line(line).count(), 1);
        }
        assert_eq!(colors.current_line(), 3);
        colors.change_line(0);
        assert_eq!(colors.current_line(), 0);
        colors.highlight_line("x");
        assert_eq!(colors.highlight_line("a").count(), 0);
    }
}
