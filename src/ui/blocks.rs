//! Normal block-style Markdown editor: lossless parse/serialize + click-to-edit block view.

use iced::border::Radius;
use iced::font::Weight;
use iced::widget::{
    button, column, container, mouse_area, rich_text, row, scrollable, span, text, text_editor,
    Id, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Padding};

use super::gallery::Gallery;
use super::icons::{self, IconKind};
use super::links;
use super::{code, diagram, math, quick, recorder, spell};
use super::previews::{self, Excerpt};
use super::wrap;
use super::long_list::LongList;
use super::theme;
use super::table::{Align, CellMove, Table, TableEdit};
use super::Message;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Block {
    Frontmatter(String),
    Heading { level: u8, text: String }, // 1..=6
    Paragraph(String),
    Checklist { checked: bool, text: String },
    Bullet(String),
    CodeBlock { lang: String, code: String, fence: Fence },
    Callout {
        kind: String,
        title: String,
        lines: Vec<String>,
        /// The exact Markdown; the other fields are read from it.
        source: String,
        /// `lines` as blocks, for lists, tables and callouts in it.
        body: Vec<Block>,
        /// Whether it can be folded, and if so whether it starts folded.
        folds: Option<bool>,
    },
    Quote(String),
    Table(Table),
    Raw(String), // lossless passthrough for horizontal rules, HTML, etc.
    Blank,
}

/// The lines around a code block as they are in the note. Empty for a new block.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Fence {
    pub open: String,
    /// `None` when the block runs to the end of the note without a closing line.
    pub close: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineToken {
    Text(String),
    Wikilink { key: String, display: String },
    Tag(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    /// Highlight color.
    pub mark: Option<Mark>,
    /// Comments and other things that are not part of the text.
    pub is_quiet: bool,
    pub is_math: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Yellow,
    Red,
    Orange,
    Green,
    Blue,
    Purple,
}

/// Obsidian picks the color of a highlight by its first character.
const MARKS: [(char, Mark); 6] = [
    ('🔴', Mark::Red),
    ('🟠', Mark::Orange),
    ('🟡', Mark::Yellow),
    ('🟢', Mark::Green),
    ('🔵', Mark::Blue),
    ('🟣', Mark::Purple),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    Styled {
        text: String,
        style: InlineStyle,
    },
    Wikilink {
        key: String,
        display: String,
        style: InlineStyle,
    },
    /// A link to an address or file, also a picture where only its name fits.
    Link {
        target: String,
        text: String,
        style: InlineStyle,
    },
    Tag {
        tag: String,
        style: InlineStyle,
    },
}

fn parse_fence_open(line: &str) -> Option<(char, usize, String)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    let ch = *bytes.get(i)? as char;
    if ch != '`' && ch != '~' {
        return None;
    }
    let mut len = 0;
    while i + len < bytes.len() && bytes[i + len] == ch as u8 {
        len += 1;
    }
    if len < 3 {
        return None;
    }
    let info = &line[i + len..];
    if ch == '`' && info.contains('`') {
        return None;
    }
    Some((ch, len, info.trim().to_string()))
}

fn is_fence_close(line: &str, ch: char, min_len: usize) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < 3 && bytes[i] == b' ' {
        i += 1;
    }
    let mut len = 0;
    while i + len < bytes.len() && bytes[i + len] == ch as u8 {
        len += 1;
    }
    len >= min_len && line[i + len..].trim().is_empty()
}

fn parse_heading(line: &str) -> Option<(u8, String)> {
    let bytes = line.as_bytes();
    let mut level = 0usize;
    while level < bytes.len() && level < 6 && bytes[level] == b'#' {
        level += 1;
    }
    if level == 0 || bytes.get(level) != Some(&b' ') {
        return None;
    }
    Some((level as u8, line[level + 1..].to_string()))
}

fn parse_checklist(line: &str) -> Option<(bool, String)> {
    for (prefix, checked) in [
        ("- [ ] ", false),
        ("- [x] ", true),
        ("- [X] ", true),
        ("* [ ] ", false),
        ("* [x] ", true),
        ("* [X] ", true),
    ] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return Some((checked, rest.to_string()));
        }
    }
    None
}

/// A list line split into its parts, e.g. `  2. Text` or `  - [ ] Text`.
///
/// Nested and numbered items stay [`Block::Paragraph`] with their exact source text, so
/// saving never changes them; this only drives how they look and how Enter continues them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListLine<'a> {
    /// Leading whitespace of the line.
    pub indent: &'a str,
    /// `-`, `*`, `+`, `1.` or `1)`.
    pub marker: &'a str,
    /// Checkbox state of a task item.
    pub checked: Option<bool>,
    pub text: &'a str,
}

impl<'a> ListLine<'a> {
    pub fn parse(line: &'a str) -> Option<Self> {
        let body = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - body.len()];
        let digits = body.bytes().take_while(u8::is_ascii_digit).count();
        let marker_len = match digits {
            0 if body.starts_with(['-', '*', '+']) => 1,
            1..=9 if body[digits..].starts_with(['.', ')']) => digits + 1,
            _ => return None,
        };
        let (marker, rest) = body.split_at(marker_len);
        let text = rest.strip_prefix(' ')?;
        let task = [("[ ] ", false), ("[x] ", true), ("[X] ", true)]
            .into_iter()
            .find_map(|(mark, checked)| Some((checked, text.strip_prefix(mark)?)));
        let (checked, text) = match task {
            Some((checked, text)) if digits == 0 => (Some(checked), text),
            _ => (None, text),
        };
        Some(Self { indent, marker, checked, text })
    }

    /// Byte length of everything before the text.
    pub fn prefix_len(&self) -> usize {
        self.indent.len() + self.marker.len() + 1 + if self.checked.is_some() { 4 } else { 0 }
    }

    /// Prefix for the item after this one: same indent, next number, unchecked.
    pub fn next_prefix(&self) -> String {
        let marker = self.marker.trim_end_matches(['.', ')']);
        let marker = match marker.parse::<u64>() {
            Ok(number) => format!("{}{}", number + 1, &self.marker[marker.len()..]),
            Err(_) => self.marker.to_string(),
        };
        let task = if self.checked.is_some() { "[ ] " } else { "" };
        format!("{}{marker} {task}", self.indent)
    }

    /// The same line with its checkbox flipped.
    pub fn toggled(&self) -> Option<String> {
        let mark = if self.checked? { ' ' } else { 'x' };
        Some(format!("{}{} [{mark}] {}", self.indent, self.marker, self.text))
    }

    fn indent_px(&self) -> f32 {
        let columns: usize = self.indent.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
        columns.min(24) as f32 * 9.0
    }
}

fn is_horizontal_rule(line: &str) -> bool {
    let trimmed = line.trim();
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        match marker {
            None => {
                marker = Some(ch);
                count = 1;
            }
            Some(m) if m == ch => count += 1,
            Some(_) => return false,
        }
    }
    count >= 3
}

fn is_table_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('|')
}

fn parse_callout_header(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("> [!")?;
    let close = rest.find(']')?;
    let kind = &rest[..close];
    if kind.is_empty()
        || !kind
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let after = &rest[close + 1..];
    // `[!faq]-` and `[!faq]+` are foldable callouts.
    let after = after.strip_prefix(['-', '+']).unwrap_or(after).trim();
    Some((kind.to_string(), after.to_string()))
}

/// Whether a callout with this first line can be folded, and starts folded.
fn callout_folds(header: &str) -> Option<bool> {
    let after = &header[header.find(']')? + 1..];
    match after.as_bytes().first() {
        Some(b'-') => Some(true),
        Some(b'+') => Some(false),
        _ => None,
    }
}

fn callout_color(kind: &str, p: theme::PaletteTokens) -> Color {
    match kind.to_ascii_lowercase().as_str() {
        "tip" => p.success,
        "warning" | "important" => p.warning,
        "caution" | "danger" => p.danger,
        _ => p.accent,
    }
}

fn callout_display_title(kind: &str, title: &str) -> String {
    if !title.is_empty() {
        return title.to_string();
    }
    let mut chars = kind.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str().to_ascii_lowercase()),
        None => "Note".to_string(),
    }
}

/// Parses Markdown into lossless line-oriented blocks (CRLF-safe).
pub fn parse_blocks(md: &str) -> Vec<Block> {
    parse_nested(md, 0)
}

/// Callouts can hold callouts. Deeper than this they stay text.
const MAX_CALLOUT_DEPTH: usize = 6;

/// The last line of a `$$` formula or a `%%` comment that starts on the first line.
fn long_part_end(lines: &[&str]) -> Option<usize> {
    let first = lines[0].trim();
    let mark = ["$$", "%%"].into_iter().find(|mark| first.starts_with(mark))?;
    let rest = &first[2..];
    if rest.contains(mark) {
        // A formula on a line of its own. Comments in one line are part of the text.
        return (mark == "$$" && rest.len() > 2 && rest.ends_with(mark)).then_some(0);
    }
    lines.iter().skip(1).take(500).position(|line| line.contains(mark)).map(|at| at + 1)
}

/// What a formula block says, without its signs.
fn formula(raw: &str) -> Option<&str> {
    raw.trim().strip_prefix("$$")?.strip_suffix("$$")
}

fn parse_nested(md: &str, depth: usize) -> Vec<Block> {
    let lines: Vec<&str> = md.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    // Strictly detect YAML frontmatter on line 0 (allowing optional UTF-8 BOM).
    if let Some(first) = lines.first() {
        let first_clean = first.strip_prefix('\u{FEFF}').unwrap_or(first);
        if depth == 0 && first_clean.trim() == "---" {
            let mut close_idx: Option<usize> = None;
            for (idx, line) in lines.iter().enumerate().skip(1) {
                let t = line.trim();
                if t == "---" || t == "..." {
                    close_idx = Some(idx);
                    break;
                }
            }
            if let Some(end) = close_idx {
                blocks.push(Block::Frontmatter(lines[..=end].join("\n")));
                i = end + 1;
            }
        }
    }

    let mut active_fence: Option<(char, usize, String, usize)> = None;

    while i < lines.len() {
        let line = lines[i];
        if let Some((ch, min_len, lang, start)) = active_fence.take() {
            if is_fence_close(line, ch, min_len) {
                blocks.push(code_block(lang, &lines[start..i], Some(line)));
            } else {
                active_fence = Some((ch, min_len, lang, start));
            }
            i += 1;
            continue;
        }

        if let Some((ch, len, lang)) = parse_fence_open(line) {
            active_fence = Some((ch, len, lang, i));
            i += 1;
            continue;
        }

        if depth <= MAX_CALLOUT_DEPTH
            && let Some((kind, title)) = parse_callout_header(line)
        {
            let start = i;
            let mut body_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                if parse_callout_header(next).is_some() {
                    break;
                }
                if let Some(rest) = next.strip_prefix("> ") {
                    body_lines.push(rest.to_string());
                    i += 1;
                } else if next == ">" {
                    body_lines.push(String::new());
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::Callout {
                kind,
                title,
                body: parse_nested(&body_lines.join("\n"), depth + 1),
                folds: callout_folds(line),
                lines: body_lines,
                source: lines[start..i].join("\n"),
            });
            continue;
        }

        if let Some(end) = long_part_end(&lines[i..]) {
            blocks.push(Block::Raw(lines[i..=i + end].join("\n")));
            i += end + 1;
            continue;
        }

        let block = parse_line(line);
        if let Some(dashes) = lines.get(i + 1)
            && can_start_table(&block)
            && Table::starts_with(line, dashes)
        {
            let rows = lines[i + 2..].iter().take_while(|line| is_table_row(line)).count();
            if let Some(table) = Table::parse(&lines[i..i + 2 + rows]) {
                blocks.push(Block::Table(table));
                i += 2 + rows;
                continue;
            }
        }
        blocks.push(block);
        i += 1;
    }

    if let Some((_ch, _len, lang, start)) = active_fence {
        blocks.push(code_block(lang, &lines[start..], None));
    }

    blocks
}

fn can_start_table(block: &Block) -> bool {
    match block {
        Block::Raw(_) => true,
        Block::Paragraph(text) => ListLine::parse(text).is_none(),
        _ => false,
    }
}

/// A table ends at a line without bars or at the start of another block.
fn is_table_row(line: &str) -> bool {
    line.contains('|') && parse_fence_open(line).is_none() && can_start_table(&parse_line(line))
}

/// A block for one line outside of code and callouts.
///
/// Lines a block could not write back exactly, such as `* item` or a line of spaces, stay
/// paragraphs with their source text.
fn parse_line(line: &str) -> Block {
    let block = if line.is_empty() {
        Block::Blank
    } else if let Some((level, text)) = parse_heading(line) {
        Block::Heading { level, text }
    } else if let Some((checked, text)) = parse_checklist(line) {
        Block::Checklist { checked, text }
    } else if let Some(rest) = line.strip_prefix("- ") {
        Block::Bullet(rest.to_string())
    } else if let Some(rest) = line.strip_prefix("> ") {
        Block::Quote(rest.to_string())
    } else if line == ">" {
        Block::Quote(String::new())
    } else if is_table_line(line) || is_horizontal_rule(line) {
        Block::Raw(line.to_string())
    } else {
        Block::Paragraph(line.to_string())
    };
    if serialize_block(&block, true) == line {
        block
    } else {
        Block::Paragraph(line.to_string())
    }
}

/// A code block from its opening line and the lines after it.
fn code_block(lang: String, lines: &[&str], close: Option<&str>) -> Block {
    let block = Block::CodeBlock {
        lang,
        code: lines[1..].join("\n"),
        fence: Fence {
            open: lines[0].to_string(),
            close: close.map(ToOwned::to_owned),
        },
    };
    let mut source = lines.join("\n");
    if let Some(close) = close {
        source.push('\n');
        source.push_str(close);
    }
    if serialize_block(&block, true) == source { block } else { Block::Raw(source) }
}

fn serialize_code(lang: &str, code: &str, fence: &Fence, is_last: bool) -> String {
    let mut open = fence.open.clone();
    let mut close = fence.close.clone();
    if open.is_empty() {
        open = format!("```{lang}");
        close = Some("```".to_string());
    }
    if let Some((ch, len, _)) = parse_fence_open(&open) {
        // Text after an open-ended block would become part of it.
        if close.is_none() && !is_last {
            close = Some(ch.to_string().repeat(len));
        }
        if close.is_some() && code.lines().any(|line| is_fence_close(line, ch, len)) {
            // Code that contains a closing line needs longer lines around it.
            let longest = code
                .lines()
                .map(|line| line.trim_start().chars().take_while(|c| *c == ch).count())
                .max()
                .unwrap_or(len);
            let marks = ch.to_string().repeat(longest + 1);
            open = open.replacen(&ch.to_string().repeat(len), &marks, 1);
            close = Some(marks);
        }
    }
    let mut out = open;
    if !code.is_empty() {
        out.push('\n');
        out.push_str(code);
    }
    if let Some(close) = close {
        out.push('\n');
        out.push_str(&close);
    }
    out
}

fn serialize_block(block: &Block, is_last: bool) -> String {
    match block {
        Block::Frontmatter(text) | Block::Paragraph(text) | Block::Raw(text) => text.clone(),
        Block::Heading { level, text } => {
            let hashes = "#".repeat(usize::from((*level).clamp(1, 6)));
            format!("{hashes} {text}")
        }
        Block::Checklist { checked, text } => {
            let mark = if *checked { 'x' } else { ' ' };
            format!("- [{mark}] {text}")
        }
        Block::Bullet(text) => format!("- {text}"),
        Block::CodeBlock { lang, code, fence } => serialize_code(lang, code, fence, is_last),
        Block::Callout { source, .. } => source.clone(),
        Block::Table(table) => table.source(),
        Block::Quote(text) if text.is_empty() => ">".to_string(),
        Block::Quote(text) => format!("> {text}"),
        Block::Blank => String::new(),
    }
}

/// Writes blocks back as Markdown. Blocks from [`parse_blocks`] that were not changed keep
/// their exact text. Empty slice returns `""`.
pub fn serialize_blocks(blocks: &[Block]) -> String {
    if blocks.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = blocks
        .iter()
        .enumerate()
        .map(|(i, block)| serialize_block(block, i + 1 == blocks.len()))
        .collect();
    let mut out = parts.join("\n");
    out.push('\n');
    out
}

const LINE_NUMBER_WIDTH: f32 = 30.0;

/// Number of lines a block takes in the Markdown source.
fn source_lines(block: &Block) -> usize {
    let lines = |text: &str| text.split('\n').count();
    match block {
        Block::Frontmatter(raw) | Block::Raw(raw) => lines(raw),
        Block::CodeBlock { lang, code, fence } => lines(&serialize_code(lang, code, fence, true)),
        Block::Callout { source, .. } => lines(source),
        Block::Table(table) => table.line_count(),
        _ => 1,
    }
}

/// Splits raw block text directly into plain text, `[[wikilink]]`, and `#tag` tokens.
pub fn split_inline_tokens(text: &str) -> Vec<InlineToken> {
    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let mut cursor = 0usize;
    let mut plain_start = 0usize;

    while cursor < bytes.len() {
        if bytes[cursor] == b'[' && bytes.get(cursor + 1) == Some(&b'[') {
            if let Some(rel_end) = text[cursor + 2..].find("]]") {
                let inner = &text[cursor + 2..cursor + 2 + rel_end];
                if !inner.is_empty() && !inner.contains('\n') {
                    let (target_raw, display_raw) = match inner.split_once('|') {
                        Some((t, alias)) => (t.trim(), alias.trim()),
                        None => (inner.trim(), inner.trim()),
                    };
                    let key_lower = target_raw.to_lowercase();
                    let key = key_lower
                        .strip_suffix(".md")
                        .map(|s| s.trim().to_string())
                        .unwrap_or(key_lower);
                    if !key.is_empty() {
                        if plain_start < cursor {
                            tokens.push(InlineToken::Text(text[plain_start..cursor].to_string()));
                        }
                        let display = if display_raw.is_empty() {
                            target_raw.to_string()
                        } else {
                            display_raw.to_string()
                        };
                        tokens.push(InlineToken::Wikilink { key, display });
                        cursor = cursor + 2 + rel_end + 2;
                        plain_start = cursor;
                        continue;
                    }
                }
            }
        }

        if bytes[cursor] == b'#' {
            let valid_prev = cursor == 0 || text[..cursor].chars().next_back().is_some_and(char::is_whitespace);
            if valid_prev {
                let mut end = cursor + 1;
                while end < bytes.len()
                    && matches!(
                        bytes[end],
                        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-'
                    )
                {
                    end += 1;
                }
                if end > cursor + 1 {
                    let raw_tag = &text[cursor + 1..end];
                    if raw_tag.bytes().any(|b| !b.is_ascii_digit()) {
                        if plain_start < cursor {
                            tokens.push(InlineToken::Text(text[plain_start..cursor].to_string()));
                        }
                        tokens.push(InlineToken::Tag(raw_tag.to_lowercase()));
                        cursor = end;
                        plain_start = cursor;
                        continue;
                    }
                }
            }
        }

        cursor += text[cursor..].chars().next().map_or(1, char::len_utf8);
    }

    if plain_start < text.len() {
        tokens.push(InlineToken::Text(text[plain_start..].to_string()));
    }
    tokens
}

fn push_styled_text(out: &mut Vec<InlineSpan>, s: &str, style: InlineStyle) {
    if s.is_empty() {
        return;
    }
    if let Some(InlineSpan::Styled {
        text: prev,
        style: prev_style,
    }) = out.last_mut()
    {
        if *prev_style == style {
            prev.push_str(s);
            return;
        }
    }
    out.push(InlineSpan::Styled {
        text: s.to_string(),
        style,
    });
}

fn find_closing_marker(text: &str, start: usize, marker: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mlen = marker.len();
    let mut i = start;
    while i + mlen <= bytes.len() {
        if &bytes[i..i + mlen] == marker.as_bytes() {
            // For single '*', skip '**' runs so we don't confuse bold with italic.
            if marker == "*" && (bytes.get(i + 1) == Some(&b'*')) {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// Starts the target of a link to a footnote.
pub const FOOTNOTE: &str = "footnote:";

enum Footnote<'a> {
    Mark(&'a str),
    Text(&'a str),
}

/// `[^id]` or `^[text]` at the start of a text, with its length.
fn parse_footnote(text: &str) -> Option<(Footnote<'_>, usize)> {
    if let Some(inside) = text.strip_prefix("[^") {
        let end = inside.find(']')?;
        let id = &inside[..end];
        let is_id = !id.is_empty() && !id.contains(|c: char| c.is_whitespace() || c == '[');
        return is_id.then_some((Footnote::Mark(id), end + 3));
    }
    let inside = text.strip_prefix("^[")?;
    let end = inside.find(']').filter(|end| *end > 0)?;
    Some((Footnote::Text(&inside[..end]), end + 3))
}

/// The text of a footnote: `[^id]: text`.
pub fn footnote_text(line: &str) -> Option<(&str, &str)> {
    let (id, text) = line.strip_prefix("[^")?.split_once("]:")?;
    (!id.is_empty() && !id.contains([' ', ']'])).then_some((id, text.trim()))
}

/// Digits as small raised ones, other names in brackets.
fn raised(id: &str) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    id.chars()
        .map(|c| c.to_digit(10).map(|digit| DIGITS[digit as usize]))
        .collect::<Option<String>>()
        .unwrap_or_else(|| format!("[{id}]"))
}

/// Length of `$...$` at the start of a text.
fn formula_length(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('$')?;
    let end = inside.find('$')?;
    let is_formula = end > 0
        && !inside.starts_with(char::is_whitespace)
        && !inside[..end].ends_with(char::is_whitespace)
        && !inside[end + 1..].starts_with(|c: char| c.is_ascii_digit());
    is_formula.then_some(end + 2)
}

/// The text between underscores that start at `at`, and the length with them.
fn parse_underscores(text: &str, at: usize) -> Option<(&str, usize)> {
    let before = text[..at].chars().next_back();
    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let rest = &text[at..];
    let mark = if rest.starts_with("__") { "__" } else { "_" };
    let inside = &rest[mark.len()..];
    if !inside.starts_with(|c: char| !c.is_whitespace() && c != '_') {
        return None;
    }
    let end = inside.match_indices(mark).map(|(end, _)| end).find(|&end| {
        let after = inside[end + mark.len()..].chars().next();
        !inside[..end].ends_with(char::is_whitespace)
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })?;
    Some((&inside[..end], end + 2 * mark.len()))
}

/// The target of a line that shows another note: `![[Note#Part]]`.
pub fn embedded_note(line: &str) -> Option<&str> {
    let inside = line.trim().strip_prefix("![[")?.strip_suffix("]]")?;
    let target = inside.split('|').next().unwrap_or(inside).trim();
    let is_note = !target.is_empty() && !inside.contains("]]") && links::parse_picture(line.trim()).is_none();
    let has_other_type = std::path::Path::new(previews::split_target(target).0)
        .extension()
        .is_some_and(|extension| ["pdf", "canvas", "base", "mp3", "mp4", "wav"].iter().any(|t| extension.eq_ignore_ascii_case(t)));
    (is_note && !has_other_type).then_some(target)
}

fn parse_inline_spans_inner(
    text: &str,
    style: InlineStyle,
    depth: u8,
    out: &mut Vec<InlineSpan>,
) {
    let bytes = text.as_bytes();
    let mut cursor = 0usize;
    let mut plain_start = 0usize;

    while cursor < bytes.len() {
        // Inline code: literal inside backticks.
        if bytes[cursor] == b'`' {
            if let Some(end) = text[cursor + 1..].find('`') {
                let code_end = cursor + 1 + end;
                if end > 0 {
                    push_styled_text(out, &text[plain_start..cursor], style);
                    out.push(InlineSpan::Styled {
                        text: text[cursor + 1..code_end].to_string(),
                        style: InlineStyle {
                            code: true,
                            ..style
                        },
                    });
                    cursor = code_end + 1;
                    plain_start = cursor;
                    continue;
                }
            }
        }

        // Wikilink: [[Target]] or [[Target|Alias]].
        if bytes[cursor] == b'[' && bytes.get(cursor + 1) == Some(&b'[') {
            if let Some(rel_end) = text[cursor + 2..].find("]]") {
                let inner = &text[cursor + 2..cursor + 2 + rel_end];
                if !inner.is_empty() && !inner.contains('\n') {
                    let (target_raw, display_raw) = match inner.split_once('|') {
                        Some((t, alias)) => (t.trim(), alias.trim()),
                        None => (inner.trim(), inner.trim()),
                    };
                    let key_lower = target_raw.to_lowercase();
                    let key = key_lower
                        .strip_suffix(".md")
                        .map(|s| s.trim().to_string())
                        .unwrap_or(key_lower);
                    if !key.is_empty() {
                        // `![[Note]]` in the middle of a line is a link to the note.
                        let before = &text[plain_start..cursor];
                        push_styled_text(out, before.strip_suffix('!').unwrap_or(before), style);
                        let display_raw = if inner.contains('|') {
                            display_raw.to_string()
                        } else {
                            // `Note#Heading` reads better as a way.
                            display_raw.trim_start_matches('#').replace('#', " › ")
                        };
                        let display = if display_raw.is_empty() {
                            target_raw.to_string()
                        } else {
                            display_raw.to_string()
                        };
                        out.push(InlineSpan::Wikilink {
                            key,
                            display,
                            style,
                        });
                        cursor = cursor + 2 + rel_end + 2;
                        plain_start = cursor;
                        continue;
                    }
                }
            }
        }

        // A backslash makes the next sign plain text.
        if bytes[cursor] == b'\\' && bytes.get(cursor + 1).is_some_and(u8::is_ascii_punctuation) {
            push_styled_text(out, &text[plain_start..cursor], style);
            push_styled_text(out, &text[cursor + 1..cursor + 2], style);
            cursor += 2;
            plain_start = cursor;
            continue;
        }

        // $Formulas$, but not prices like $5 and $10.
        if bytes[cursor] == b'$'
            && let Some(length) = formula_length(&text[cursor..])
        {
            push_styled_text(out, &text[plain_start..cursor], style);
            let shown = math::inline(&text[cursor + 1..cursor + length - 1]);
            push_styled_text(out, &shown, InlineStyle { is_math: true, ..style });
            cursor += length;
            plain_start = cursor;
            continue;
        }

        // %%Comments%% stay visible for editing, but quiet.
        if text[cursor..].starts_with("%%")
            && let Some(end) = find_closing_marker(text, cursor + 2, "%%")
            && end > cursor + 2
        {
            push_styled_text(out, &text[plain_start..cursor], style);
            let quiet = InlineStyle { is_quiet: true, ..style };
            push_styled_text(out, &text[cursor..end + 2], quiet);
            cursor = end + 2;
            plain_start = cursor;
            continue;
        }

        // Footnotes: [^1] leads to its text, ^[text] has it with it.
        if let Some((note, len)) = parse_footnote(&text[cursor..]) {
            push_styled_text(out, &text[plain_start..cursor], style);
            match note {
                Footnote::Mark(id) => out.push(InlineSpan::Link {
                    target: format!("{FOOTNOTE}{id}"),
                    text: raised(id),
                    style,
                }),
                Footnote::Text(inside) => {
                    let quiet = InlineStyle { is_quiet: true, ..style };
                    push_styled_text(out, &format!(" ({inside})"), quiet);
                }
            }
            cursor += len;
            plain_start = cursor;
            continue;
        }

        // Pictures, links and addresses.
        let link = match bytes[cursor] {
            b'!' => links::parse_picture(&text[cursor..])
                .map(|(picture, len)| (picture.label, picture.target, len)),
            b'[' => links::parse_link(&text[cursor..])
                .map(|link| (link.text.to_string(), link.target, link.len)),
            b'<' | b'h' | b'H' => Some(cursor)
                .filter(|_| {
                    !text[..cursor].chars().next_back().is_some_and(char::is_alphanumeric)
                })
                .and_then(|_| links::parse_address(&text[cursor..]))
                .map(|link| (link.text.to_string(), link.target, link.len)),
            _ => None,
        };
        if let Some((label, target, len)) = link {
            push_styled_text(out, &text[plain_start..cursor], style);
            let mut parts = Vec::new();
            if depth < 4 && bytes[cursor] == b'[' {
                parse_inline_spans_inner(&label, style, depth + 1, &mut parts);
            } else {
                push_styled_text(&mut parts, &label, style);
            }
            out.extend(parts.into_iter().map(|part| {
                let (text, style) = match part {
                    InlineSpan::Styled { text, style } | InlineSpan::Link { text, style, .. } => {
                        (text, style)
                    }
                    InlineSpan::Wikilink { display, style, .. } => (display, style),
                    InlineSpan::Tag { tag, style } => (format!("#{tag}"), style),
                };
                InlineSpan::Link { target: target.clone(), text, style }
            }));
            cursor += len;
            plain_start = cursor;
            continue;
        }

        // Highlight: ==text==, or ==🔴text== in a color. Spaces inside mean a comparison.
        if depth < 4
            && text[cursor..].starts_with("==")
            && text[cursor + 2..].starts_with(|c: char| !c.is_whitespace() && c != '=')
            && let Some(end) = find_closing_marker(text, cursor + 2, "==")
            && !text[..end].ends_with(char::is_whitespace)
        {
            push_styled_text(out, &text[plain_start..cursor], style);
            let inside = &text[cursor + 2..end];
            let color = MARKS
                .into_iter()
                .find_map(|(sign, mark)| Some((inside.strip_prefix(sign)?, mark)))
                .filter(|(inside, _)| !inside.is_empty());
            let (inside, mark) = color.unwrap_or((inside, Mark::Yellow));
            let style = InlineStyle { mark: Some(mark), ..style };
            parse_inline_spans_inner(inside, style, depth + 1, out);
            cursor = end + 2;
            plain_start = cursor;
            continue;
        }

        // ***Bold and italic***
        if depth < 4
            && text[cursor..].starts_with("***")
            && let Some(end) = find_closing_marker(text, cursor + 3, "***")
            && end > cursor + 3
        {
            push_styled_text(out, &text[plain_start..cursor], style);
            let both = InlineStyle { bold: true, italic: true, ..style };
            parse_inline_spans_inner(&text[cursor + 3..end], both, depth + 1, out);
            cursor = end + 3;
            plain_start = cursor;
            continue;
        }

        // __Bold__ and _italic_, but not the lines in snake_case_names.
        if depth < 4
            && bytes[cursor] == b'_'
            && let Some((inside, len)) = parse_underscores(text, cursor)
        {
            push_styled_text(out, &text[plain_start..cursor], style);
            let is_bold = len - inside.len() == 4;
            let style = if is_bold {
                InlineStyle { bold: true, ..style }
            } else {
                InlineStyle { italic: true, ..style }
            };
            parse_inline_spans_inner(inside, style, depth + 1, out);
            cursor += len;
            plain_start = cursor;
            continue;
        }

        // Bold: **text**
        if depth < 4 && bytes[cursor] == b'*' && bytes.get(cursor + 1) == Some(&b'*') {
            if let Some(end) = find_closing_marker(text, cursor + 2, "**") {
                if end > cursor + 2 {
                    push_styled_text(out, &text[plain_start..cursor], style);
                    parse_inline_spans_inner(
                        &text[cursor + 2..end],
                        InlineStyle {
                            bold: true,
                            ..style
                        },
                        depth + 1,
                        out,
                    );
                    cursor = end + 2;
                    plain_start = cursor;
                    continue;
                }
            }
        }

        // Italic: *text* (never match '**')
        if depth < 4
            && bytes[cursor] == b'*'
            && bytes.get(cursor + 1) != Some(&b'*')
            && (cursor == 0 || bytes[cursor - 1] != b'*')
            // `2 * 3 * 4` is not italic.
            && !text[cursor + 1..].starts_with(char::is_whitespace)
        {
            if let Some(end) = find_closing_marker(text, cursor + 1, "*") {
                if end > cursor + 1 {
                    push_styled_text(out, &text[plain_start..cursor], style);
                    parse_inline_spans_inner(
                        &text[cursor + 1..end],
                        InlineStyle {
                            italic: true,
                            ..style
                        },
                        depth + 1,
                        out,
                    );
                    cursor = end + 1;
                    plain_start = cursor;
                    continue;
                }
            }
        }

        // Strikethrough: ~~text~~
        if depth < 4 && bytes[cursor] == b'~' && bytes.get(cursor + 1) == Some(&b'~') {
            if let Some(end) = find_closing_marker(text, cursor + 2, "~~") {
                if end > cursor + 2 {
                    push_styled_text(out, &text[plain_start..cursor], style);
                    parse_inline_spans_inner(
                        &text[cursor + 2..end],
                        InlineStyle {
                            strike: true,
                            ..style
                        },
                        depth + 1,
                        out,
                    );
                    cursor = end + 2;
                    plain_start = cursor;
                    continue;
                }
            }
        }

        // Tag: #tag
        if bytes[cursor] == b'#' {
            let valid_prev = cursor == 0
                || text[..cursor]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace);
            if valid_prev {
                let tag = text[cursor + 1..]
                    .split(|c: char| !c.is_alphanumeric() && !"_-/".contains(c))
                    .next()
                    .unwrap_or_default();
                let end = cursor + 1 + tag.trim_end_matches('/').len();
                if end > cursor + 1 {
                    let raw_tag = &text[cursor + 1..end];
                    if raw_tag.chars().any(|c| !c.is_ascii_digit()) {
                        push_styled_text(out, &text[plain_start..cursor], style);
                        out.push(InlineSpan::Tag {
                            tag: raw_tag.to_lowercase(),
                            style,
                        });
                        cursor = end;
                        plain_start = cursor;
                        continue;
                    }
                }
            }
        }

        cursor += text[cursor..].chars().next().map_or(1, char::len_utf8);
    }

    push_styled_text(out, &text[plain_start..], style);
}

/// Parses inline Markdown formatting, wikilinks, and tags into styled spans.
pub fn parse_inline_spans(text: &str) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    parse_inline_spans_inner(text, InlineStyle::default(), 0, &mut out);
    out
}

/// The note, or the left one of two.
const LEFT_SCROLL: Id = Id::new("bedrock_note_scroll");
const RIGHT_SCROLL: Id = Id::new("bedrock_right_note_scroll");

fn note_scroll(is_right: bool) -> Id {
    if is_right { RIGHT_SCROLL } else { LEFT_SCROLL }
}

/// The block a search or the outline jumped to.
const FOUND_BLOCK: Id = Id::new("bedrock_found_block");

/// The block that holds a line of the source. `None` for the properties at the top.
pub fn block_at_line(blocks: &[Block], line: usize) -> Option<usize> {
    let mut end = 0;
    blocks
        .iter()
        .position(|block| {
            end += source_lines(block);
            line < end
        })
        .filter(|&idx| !matches!(blocks[idx], Block::Frontmatter(_)))
}

/// Shows the start of the note.
pub fn scroll_to_top(is_right: bool) -> iced::Task<Message> {
    let start = scrollable::AbsoluteOffset { x: 0.0, y: 0.0 };
    iced::widget::operation::scroll_to(note_scroll(is_right), start)
}

/// Scrolls the note so that the found block is near the top.
pub fn scroll_to_found(is_right: bool) -> iced::Task<Message> {
    use iced::advanced::widget::operation::{Outcome, Scrollable, scrollable};
    use iced::advanced::widget::{Operation, operate};
    use iced::{Rectangle, Vector};

    /// Space kept above the block.
    const MARGIN: f32 = 90.0;

    struct Find {
        note: Id,
        /// Top of the note.
        top: Option<f32>,
        found: Option<f32>,
    }
    impl Operation<Message> for Find {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
            operate(self);
        }

        fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
            if id == Some(&FOUND_BLOCK) {
                self.found = Some(bounds.y);
            }
        }

        fn scrollable(
            &mut self,
            id: Option<&Id>,
            _bounds: Rectangle,
            content_bounds: Rectangle,
            _translation: Vector,
            _state: &mut dyn Scrollable,
        ) {
            if id == Some(&self.note) {
                self.top = Some(content_bounds.y);
            }
        }

        fn finish(&self) -> Outcome<Message> {
            let (Some(top), Some(found)) = (self.top, self.found) else {
                return Outcome::None;
            };
            let y = (found - top - MARGIN).max(0.0);
            let offset = scrollable::AbsoluteOffset { x: None, y: Some(y) };
            Outcome::Chain(Box::new(scrollable::scroll_to(self.note.clone(), offset)))
        }
    }
    operate(Find { note: note_scroll(is_right), top: None, found: None })
}

/// The end of the text in a note.
const NOTE_END: Id = Id::new("bedrock_note_end");

/// Starts a line at the end of the note if the mouse was pressed below the text.
pub fn press_page(is_right: bool, mouse_y: f32) -> iced::Task<Message> {
    use iced::advanced::widget::operation::{Outcome, Scrollable};
    use iced::advanced::widget::{Operation, operate};
    use iced::{Rectangle, Vector};

    struct Find {
        note: Id,
        mouse_y: f32,
        scrolled: Option<f32>,
        end: Option<f32>,
    }
    impl Operation<Message> for Find {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
            operate(self);
        }

        // With two notes side by side, only the end inside the right one counts.
        fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
            if id == Some(&NOTE_END) && self.scrolled.is_some() && self.end.is_none() {
                self.end = Some(bounds.y);
            }
        }

        fn scrollable(&mut self, id: Option<&Id>, _: Rectangle, _: Rectangle, translation: Vector, _: &mut dyn Scrollable) {
            if id == Some(&self.note) {
                self.scrolled = Some(translation.y);
            }
        }

        fn finish(&self) -> Outcome<Message> {
            match (self.scrolled, self.end) {
                (Some(scrolled), Some(end)) if self.mouse_y > end - scrolled => Outcome::Some(Message::WriteBelow),
                _ => Outcome::None,
            }
        }
    }
    operate(Find { note: note_scroll(is_right), mouse_y, scrolled: None, end: None })
}

pub fn block_input_id(idx: usize) -> Id {
    Id::from(format!("bedrock_block_{idx}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BlockLink {
    Wikilink(String),
    Target(String),
    Tag(String),
}

fn link_to_message(link: BlockLink) -> Message {
    match link {
        BlockLink::Wikilink(key) => Message::OpenWikilink(key),
        BlockLink::Target(target) => Message::OpenLink(target),
        BlockLink::Tag(tag) => Message::SearchChanged(format!("tag:#{tag}")),
    }
}

fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 1.8,
        2 => 1.45,
        3 => 1.22,
        4 => 1.1,
        _ => 1.0,
    }
}

fn blockquote_bar_style(theme: &iced::Theme) -> container::Style {
    let p = theme::from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.border_input)),
        ..container::Style::default()
    }
}

fn check_indicator_style(checked: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |theme: &iced::Theme, status: button::Status| {
        let p = theme::from_theme(theme);
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, border_color) = if checked {
            (Some(Background::Color(p.accent)), p.accent)
        } else if hovered {
            (Some(Background::Color(p.hover)), p.text_primary)
        } else {
            (None, p.text_muted)
        };
        button::Style {
            background: bg,
            text_color: p.canvas,
            border: Border {
                color: border_color,
                width: 1.5,
                radius: Radius::from(4.0),
            },
            ..button::Style::default()
        }
    }
}

fn apply_span_font(base_font: Font, style: InlineStyle) -> Font {
    if style.code {
        return Font::MONOSPACE;
    }
    if style.is_math {
        return Font { style: iced::font::Style::Italic, ..math::FONT };
    }
    let mut font = base_font;
    if style.bold {
        font.weight = Weight::Bold;
    }
    if style.italic {
        font.style = iced::font::Style::Italic;
    }
    font
}

/// Effective maximum width for the centered reading column.
pub fn reading_column_max_width(readable_line_length: bool, column_width: u16) -> f32 {
    if readable_line_length {
        f32::from(column_width)
    } else {
        f32::INFINITY
    }
}

/// Invisible, never wraps. See [`splits_word`].
const WORD_JOINER: char = '\u{2060}';

/// Whether two neighboring spans meet inside one word.
///
/// cosmic-text 0.15 shapes an all-ASCII word entirely in the font of its first letter, so
/// `(` + code `03-AI` lost its monospace start. A [`WORD_JOINER`] at the seam makes the
/// word non-ASCII, which takes the path that respects every span's font.
fn splits_word(before: &str, after: &str) -> bool {
    before.ends_with(|c: char| !c.is_whitespace())
        && after.starts_with(|c: char| !c.is_whitespace())
}

fn join_spans<Link>(spans: &mut [iced::widget::text::Span<'static, Link>]) {
    for i in 1..spans.len() {
        if spans[i - 1].font != spans[i].font && splits_word(&spans[i - 1].text, &spans[i].text) {
            spans[i].text = format!("{WORD_JOINER}{}", spans[i].text).into();
        }
    }
}

fn check_box<'a>(
    checked: bool,
    on_press: Option<Message>,
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    button(
        container(text(if checked { "✓" } else { " " }).size(10).color(p.canvas))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .width(16)
    .height(16)
    .padding(0)
    .on_press_maybe(on_press)
    .style(check_indicator_style(checked))
    .into()
}

/// Renders one line of text, with bullet, number or checkbox if it is a list item.
/// Tasks with other marks, like `[/] started` or `[-] dropped`.
fn task_mark(text: &str) -> Option<(char, &str)> {
    let inside = text.strip_prefix('[')?;
    let mark = inside.chars().next().filter(|mark| "/-<>!?*+\"iIlbpcSfkwud".contains(*mark))?;
    Some((mark, inside[mark.len_utf8()..].strip_prefix("] ")?))
}

fn render_text_line<'a>(
    raw: &str,
    font: Font,
    size: f32,
    line_height: f32,
    on_check: Option<Message>,
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    if let Some((id, note)) = footnote_text(raw) {
        let size = (size - 1.0).max(11.0);
        let id = text(format!("{id}.")).size(size).color(p.text_quiet);
        let id = id.line_height(iced::widget::text::LineHeight::Relative(line_height));
        return row![id, render_inline_text(note, font, size, p.text_muted, line_height, p)]
            .spacing(8)
            .into();
    }
    let Some(item) = ListLine::parse(raw) else {
        return render_inline_text(raw, font, size, p.text_primary, line_height, p);
    };
    let marker: Element<'a, Message> = match item.checked {
        Some(checked) => container(check_box(checked, on_check, p))
            .padding(Padding::ZERO.top((size * line_height - 16.0).max(0.0) * 0.5))
            .into(),
        None if let Some((mark, _)) = task_mark(item.text) => container(text(mark.to_string()).size(11).color(p.accent))
            .center(16)
            .style(theme::code_block_container)
            .into(),
        None => {
            let label = if item.marker.len() == 1 { "•" } else { item.marker };
            text(label.to_string())
                .size(size)
                .font(font)
                .color(p.text_muted)
                .line_height(iced::widget::text::LineHeight::Relative(line_height))
                .into()
        }
    };
    let color = if item.checked == Some(true) {
        p.text_muted
    } else {
        p.text_primary
    };
    container(
        row![marker, render_inline_text(task_mark(item.text).map_or(item.text, |(_, text)| text), font, size, color, line_height, p)]
            .spacing(10)
            .width(Length::Fill),
    )
    .padding(Padding::ZERO.left(item.indent_px()))
    .width(Length::Fill)
    .into()
}

fn render_inline_text<'a>(
    raw: &str,
    font: Font,
    size: f32,
    base_color: Color,
    line_height: f32,
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    render_aligned_text(raw, font, size, base_color, line_height, Align::None, p)
}

fn render_aligned_text<'a>(
    raw: &str,
    font: Font,
    size: f32,
    base_color: Color,
    line_height: f32,
    align: Align,
    p: theme::PaletteTokens,
) -> Element<'a, Message> {
    let parsed = parse_inline_spans(raw);
    if parsed.is_empty() {
        return text(" ")
            .size(size)
            .font(font)
            .color(base_color)
            .line_height(iced::widget::text::LineHeight::Relative(line_height))
            .width(Length::Fill)
            .into();
    }
    let mut spans: Vec<iced::widget::text::Span<'static, BlockLink>> = parsed
        .into_iter()
        .map(|item| {
            let (text, style, link) = match item {
                InlineSpan::Styled { text, style } => (text, style, None),
                InlineSpan::Wikilink { key, display, style } => {
                    (display, style, Some(BlockLink::Wikilink(key)))
                }
                InlineSpan::Link { target, text, style } => {
                    (text, style, Some(BlockLink::Target(target)))
                }
                InlineSpan::Tag { tag, style } => {
                    (format!("#{tag}"), style, Some(BlockLink::Tag(tag)))
                }
            };
            let color = match link {
                Some(_) => p.accent,
                None if style.is_quiet => p.text_quiet,
                None if style.code => p.code_text,
                None if style.strike => p.text_muted,
                None => base_color,
            };
            let mut part = span(text)
                .size(size)
                .font(apply_span_font(font, style))
                .color(color)
                .strikethrough(style.strike)
                .link_maybe(link);
            if let Some(mark) = style.mark {
                part = part
                    .background(theme::mark_color(mark, p))
                    .border(Border::default().rounded(2.0));
            }
            part
        })
        .collect();
    join_spans(&mut spans);
    let is_note_link = |link: &BlockLink| match link {
        BlockLink::Wikilink(_) => true,
        BlockLink::Target(target) => matches!(links::resolve_target(target), links::Target::Note(_)),
        BlockLink::Tag(_) => false,
    };
    let watched = spans.iter().any(|span| span.link.as_ref().is_some_and(is_note_link)).then(|| spans.clone());
    let align = match align {
        Align::None => iced::advanced::text::Alignment::Default,
        Align::Left => iced::advanced::text::Alignment::Left,
        Align::Center => iced::advanced::text::Alignment::Center,
        Align::Right => iced::advanced::text::Alignment::Right,
    };
    let text: Element<'a, Message> = rich_text(spans)
        .line_height(iced::widget::text::LineHeight::Relative(line_height))
        .on_link_click(link_to_message)
        // Long words and addresses break instead of running into the next column.
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        .align_x(align)
        .width(Length::Fill)
        .into();
    let Some(spans) = watched else {
        return text;
    };
    let on_rest = |link: &BlockLink| {
        let target = match link {
            BlockLink::Wikilink(target) => target.clone(),
            BlockLink::Target(target) => match links::resolve_target(target) {
                links::Target::Note(note) => {
                    let note = note.to_lowercase();
                    let name = note.strip_suffix(".md").unwrap_or(&note).rsplit('/').next()?.to_string();
                    let part = target.split_once('#').map(|(_, part)| format!("#{part}"));
                    name + part.as_deref().unwrap_or_default()
                }
                _ => return None,
            },
            BlockLink::Tag(_) => return None,
        };
        Some(Message::Preview(previews::Event::Rest(target)))
    };
    let leave = Message::Preview(previews::Event::Leave);
    wrap::watch_links(text, spans, (size, line_height), align, on_rest, leave)
}

/// Whether `block` is edited as one wrapping line of text (Enter starts a new block).
pub fn is_line_block(block: &Block) -> bool {
    match block {
        Block::Heading { .. }
        | Block::Paragraph(_)
        | Block::Checklist { .. }
        | Block::Bullet(_)
        | Block::Quote(_)
        | Block::Blank => true,
        Block::CodeBlock { .. }
        | Block::Callout { .. }
        | Block::Frontmatter(_)
        | Block::Table(_)
        | Block::Raw(_) => false,
    }
}

fn line_block_binding(
    idx: usize,
    is_empty: bool,
    has_menu: bool,
    press: text_editor::KeyPress,
) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, key::Named};
    if has_menu && press.modifiers.is_empty() {
        match press.key {
            Key::Named(Named::ArrowDown) => return Some(text_editor::Binding::Custom(Message::Picks(quick::Event::Next))),
            Key::Named(Named::ArrowUp) => return Some(text_editor::Binding::Custom(Message::Picks(quick::Event::Back))),
            // The menu closes, but the cursor stays in the line.
            Key::Named(Named::Escape) => return Some(text_editor::Binding::Custom(Message::Noop)),
            _ => {}
        }
    }
    match text_editor::Binding::from_key_press(press)? {
        text_editor::Binding::Enter => {
            Some(text_editor::Binding::Custom(Message::BlockSubmit(idx)))
        }
        text_editor::Binding::Backspace if is_empty => {
            Some(text_editor::Binding::Custom(Message::DeleteEmptyBlock))
        }
        other => Some(other),
    }
}

/// Wrapping editor for a line block, laid out like the text it replaces.
fn line_block_input<'a>(
    (idx, spelling, has_menu): (usize, bool, bool),
    content: &'a text_editor::Content,
    placeholder: &'static str,
    font: Font,
    size: f32,
    line_height: f32,
) -> Element<'a, Message> {
    let is_empty = content.is_empty();
    text_editor(content)
        .id(block_input_id(idx))
        .placeholder(placeholder)
        .on_action(Message::BlockCodeAction)
        .key_binding(move |press| line_block_binding(idx, is_empty, has_menu, press))
        .font(font)
        .size(size)
        .line_height(iced::widget::text::LineHeight::Relative(line_height))
        .padding(0)
        .style(theme::borderless_editor)
        .highlight_with::<spell::Marks>(spelling, spell::format)
        .into()
}

/// Draws a line with its pictures below the text.
fn with_pictures<'a>(
    raw: &str,
    gallery: &'a Gallery,
    p: theme::PaletteTokens,
    draw: &dyn Fn(&str) -> Element<'a, Message>,
) -> Element<'a, Message> {
    let Some((text, pictures)) = links::split_pictures(raw) else {
        return draw(raw);
    };
    let line = (!text.trim().is_empty()).then(|| draw(&text));
    let pictures = pictures.into_iter().map(|picture| gallery.view(picture, p));
    iced::widget::Column::with_children(line.into_iter().chain(pictures)).width(Length::Fill).into()
}

/// A callout. `fold` is whether it is folded and the message to change that.
fn view_callout<'a>(
    look: NoteLook<'a>,
    (kind, title): (&'a str, &'a str),
    body: &'a [Block],
    fold: Option<(bool, Message)>,
) -> Element<'a, Message> {
    let p = look.palette;
    let accent = callout_color(kind, p);
    let title_font = Font { weight: Weight::Bold, ..look.base_font };
    let size = f32::from(look.base_size);
    let title = text(callout_display_title(kind, title)).size(size).font(title_font).color(accent);
    let is_folded = matches!(fold, Some((true, _)));
    let head: Element<'a, Message> = match fold {
        Some((is_folded, message)) => {
            row![title, fold_button(is_folded, message, accent)].spacing(6).align_y(Alignment::Center).into()
        }
        None => title.into(),
    };
    let mut content = column![head].spacing(4).width(Length::Fill);
    if !is_folded {
        for block in body {
            content = content.push(view_plain(look, block));
        }
    }
    let content = content.height(Length::Shrink);
    let row = row![
        container(Space::new()).width(2).height(Length::Fill).style(theme::callout_accent_bar(accent)),
        container(content).padding(Padding::ZERO.left(12)).width(Length::Fill),
    ]
    .width(Length::Fill)
    // As high as its text, also in another callout, where the bar would count as endless.
    .height(Length::Shrink);
    container(row).width(Length::Fill).padding(12).style(theme::callout_container).into()
}

fn fold_button<'a>(is_folded: bool, message: Message, color: Color) -> Element<'a, Message> {
    let icon = if is_folded { IconKind::ChevronRight } else { IconKind::ChevronDown };
    button(icons::icon(icon, 12.0, color)).padding([1, 4]).style(theme::ghost_button).on_press(message).into()
}

/// A block that cannot be edited where it stands: in a callout or from another note.
fn view_plain<'a>(look: NoteLook<'a>, block: &'a Block) -> Element<'a, Message> {
    let NoteLook { base_font: font, line_height, palette: p, gallery, .. } = look;
    let size = f32::from(look.base_size);
    let line = |raw: &str, font: Font, size: f32| {
        with_pictures(raw, gallery, p, &|text| render_text_line(text, font, size, line_height, None, p))
    };
    match block {
        Block::Frontmatter(_) => Space::new().into(),
        Block::Blank => Space::new().height(6).into(),
        Block::Heading { level, text } => {
            let font = Font { weight: Weight::Bold, ..font };
            line(text, font, size * (1.0 + (heading_scale(*level) - 1.0) * 0.6))
        }
        Block::Callout { kind, title, body, .. } => view_callout(look, (kind, title), body, None),
        Block::Table(table) => {
            let look = TableLook {
                font,
                size: (size - 1.0).max(12.0),
                line_height,
                available: 520.0,
                palette: p,
                is_editable: false,
            };
            view_table(0, table, None, look_editor(), look, gallery)
        }
        Block::CodeBlock { code, lang, .. } => {
            let drawing = (lang.trim() == "mermaid").then(|| diagram::view(code, 480.0)).flatten();
            let code = drawing.unwrap_or_else(|| code::view(code, lang, (size - 1.0).max(12.0), p));
            container(code).width(Length::Fill).padding(10).style(theme::code_block_container).into()
        }
        Block::Quote(text) => row![
            container(Space::new()).width(2).height(Length::Fill).style(blockquote_bar_style),
            render_inline_text(text, font, size, p.text_muted, line_height, p),
        ]
        .height(Length::Shrink)
        .spacing(10)
        .into(),
        Block::Raw(raw) if let Some(formula) = formula(raw) => math::view(formula, size + 2.0, p),
        other => line(&serialize_block(other, true), font, size),
    }
}

/// Blocks of another note.
pub fn view_excerpt<'a>(blocks: &'a [Block], look: NoteLook<'a>) -> Element<'a, Message> {
    let look = NoteLook { base_size: (look.base_size - 1).max(12), ..look };
    let blocks = blocks.iter().map(|block| view_plain(look, block));
    iced::widget::Column::with_children(blocks).spacing(6).width(Length::Fill).into()
}

/// A note shown inside this one.
fn view_embedded<'a>(
    look: NoteLook<'a>,
    target: &str,
    excerpt: Option<&'a Option<Excerpt>>,
) -> Element<'a, Message> {
    let p = look.palette;
    let title = |label: String| {
        button(text(label).size(12).color(p.accent))
            .padding(0)
            .style(theme::ghost_button)
            .on_press(Message::OpenWikilink(target.to_lowercase()))
    };
    let content: Element<'a, Message> = match excerpt {
        Some(Some(excerpt)) => {
            column![title(excerpt.title.clone()), view_excerpt(&excerpt.blocks, look)].spacing(6).into()
        }
        Some(None) => text(format!("{target}: note not found")).size(12).color(p.text_quiet).into(),
        None => title(target.to_string()).into(),
    };
    let load = Message::Preview(previews::Event::Load(target.to_string()));
    let content = container(content).width(Length::Fill).padding(12).style(theme::callout_container);
    iced::widget::sensor(content)
        .key(target.to_string())
        .anticipate(400)
        .on_show(move |_| load.clone())
        .into()
}

/// An empty editor for tables that are only shown.
fn look_editor() -> &'static text_editor::Content {
    thread_local! {
        static EMPTY: &'static text_editor::Content = Box::leak(Box::new(text_editor::Content::new()));
    }
    EMPTY.with(|empty| *empty)
}

fn cell_binding(press: text_editor::KeyPress) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, key::Named};
    let is_focused = matches!(press.status, text_editor::Status::Focused { .. });
    if is_focused && press.key == Key::Named(Named::Tab) && !press.modifiers.control() {
        let step = if press.modifiers.shift() { CellMove::Previous } else { CellMove::Next };
        return Some(text_editor::Binding::Custom(Message::MoveCell(step)));
    }
    match text_editor::Binding::from_key_press(press)? {
        text_editor::Binding::Enter => {
            Some(text_editor::Binding::Custom(Message::MoveCell(CellMove::Below)))
        }
        other => Some(other),
    }
}

/// How tables are drawn in one note.
#[derive(Clone, Copy)]
struct TableLook {
    font: Font,
    size: f32,
    line_height: f32,
    /// Width of the text column.
    available: f32,
    palette: theme::PaletteTokens,
    /// Whether cells can be edited.
    is_editable: bool,
}

/// Draws a table. `open` is the cell being edited.
fn view_table<'a>(
    idx: usize,
    table: &'a Table,
    open: Option<(usize, usize)>,
    editor: &'a text_editor::Content,
    look: TableLook,
    gallery: &'a Gallery,
) -> Element<'a, Message> {
    let TableLook { font, size, line_height, available, palette: p, is_editable } = look;
    let view_cell = move |cell: (usize, usize)| -> Element<'a, Message> {
        let font = if cell.0 == 0 { Font { weight: Weight::Bold, ..font } } else { font };
        if open == Some(cell) {
            return text_editor(editor)
                .id(block_input_id(idx))
                .on_action(Message::BlockCodeAction)
                .key_binding(cell_binding)
                .font(font)
                .size(size)
                .line_height(iced::widget::text::LineHeight::Relative(line_height))
                .padding(0)
                .style(theme::open_cell)
                .into();
        }
        let align = table.align(cell.1);
        let content = with_pictures(table.cell(cell), gallery, p, &|text| {
            render_aligned_text(text, font, size, p.text_primary, line_height, align, p)
        });
        let content = container(content).width(Length::Fill);
        if !is_editable {
            return content.into();
        }
        mouse_area(content)
        .on_press(Message::EditCell(idx, cell.0, cell.1))
        .into()
    };
    let (widths, total) = table.layout(size * 0.58, CELL_PADDING * 2.0 + 1.0, available);
    let columns = widths.into_iter().enumerate().map(|(column, width)| {
        iced::widget::table::column(view_cell((0, column)), move |row: usize| {
            view_cell((row, column))
        })
        .width(Length::FillPortion(width.round().clamp(1.0, 9999.0) as u16))
    });
    let grid = iced::widget::table(columns, 1..table.row_count())
        .width(Length::Fill)
        .padding_x(CELL_PADDING)
        .padding_y(5.0);
    // Four thin lines: one border around a long table is slow to draw while scrolling.
    let line = |width: Length, height: Length| {
        container(Space::new()).width(width).height(height).style(theme::table_line)
    };
    let (one, fill) = (Length::Fixed(1.0), Length::Fill);
    let grid = column![
        line(fill, one),
        row![line(one, fill), grid, line(one, fill)],
        line(fill, one),
    ];
    let grid = container(grid).max_width(total);
    let mut content = column![grid].spacing(4).width(Length::Fill);
    if let Some((_, column)) = open {
        let tool = |label: &'static str, edit: TableEdit, is_active: bool| {
            button(text(label).size(11))
                .padding([2, 7])
                .style(if is_active { theme::ghost_button_active } else { theme::ghost_button })
                .on_press(Message::EditTable(edit))
        };
        let align = table.align(column);
        let toggle = |label: &'static str, to: Align| {
            // Choosing the active alignment again removes it.
            tool(label, TableEdit::Align(if align == to { Align::None } else { to }), align == to)
        };
        content = content.push(
            row![
                tool("+ Row", TableEdit::AddRow, false),
                tool("− Row", TableEdit::RemoveRow, false),
                tool("+ Column", TableEdit::AddColumn, false),
                tool("− Column", TableEdit::RemoveColumn, false),
                toggle("Left", Align::Left),
                toggle("Center", Align::Center),
                toggle("Right", Align::Right),
            ]
            .spacing(2)
            .wrap(),
        );
    }
    container(content).padding([4, 0]).width(Length::Fill).into()
}

const CELL_PADDING: f32 = 10.0;

/// How a note is shown.
#[derive(Clone, Copy)]
pub struct NoteLook<'a> {
    pub blocks: &'a [Block],
    pub editing_block: Option<usize>,
    pub open_cell: (usize, usize),
    pub code_editor: &'a text_editor::Content,
    pub base_font: Font,
    pub base_size: u16,
    pub readable_line_length: bool,
    pub column_width: u16,
    /// Name of the recording that is heard now.
    pub playing: Option<&'a str>,
    pub line_height: f32,
    pub palette: theme::PaletteTokens,
    pub line_numbers: bool,
    pub gallery: &'a Gallery,
    pub found_block: Option<usize>,
    /// Folded headings, and callouts that are not as they start. Ascending.
    pub toggled: &'a [usize],
    /// The note is on the right of another one.
    pub is_right: bool,
    pub spelling: bool,
    /// The menu below the line that is written.
    pub picks: &'a quick::Picks,
    pub excerpts: &'a std::collections::HashMap<String, Option<Excerpt>>,
}

/// Tells a heading or callout apart from all others, also after text was added above.
pub fn fold_key(blocks: &[Block], idx: usize) -> Option<u64> {
    let block = blocks.get(idx).filter(|block| can_fold(block))?;
    let same_before = blocks[..idx].iter().filter(|other| *other == block).count();
    Some(hash_of((block, same_before)))
}

fn can_fold(block: &Block) -> bool {
    matches!(block, Block::Heading { .. } | Block::Callout { folds: Some(_), .. }) || list_indent(block).is_some()
}

/// How far a list item stands to the right, in columns.
fn list_indent(block: &Block) -> Option<usize> {
    match block {
        Block::Bullet(_) | Block::Checklist { .. } => Some(0),
        Block::Paragraph(line) => {
            let item = ListLine::parse(line)?;
            Some(item.indent.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum())
        }
        _ => None,
    }
}

/// Whether items below this one belong to it.
fn has_items(blocks: &[Block], idx: usize) -> bool {
    let next = blocks.get(idx + 1).and_then(list_indent);
    next.is_some_and(|next| list_indent(&blocks[idx]).is_some_and(|own| next > own))
}

/// The blocks whose [`fold_key`] is in `keys`.
pub fn toggled_blocks(blocks: &[Block], keys: &std::collections::HashSet<u64>) -> Vec<usize> {
    if keys.is_empty() {
        return Vec::new();
    }
    let mut seen: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
    let mut found = Vec::new();
    for (idx, block) in blocks.iter().enumerate().filter(|(_, block)| can_fold(block)) {
        let count = seen.entry(hash_of(block)).or_default();
        if keys.contains(&hash_of((block, *count))) {
            found.push(idx);
        }
        *count += 1;
    }
    found
}

/// The blocks that are not hidden below a folded heading.
pub fn visible_blocks(blocks: &[Block], toggled: &[usize]) -> Vec<usize> {
    let mut hidden_below = None;
    let mut hidden_items = None;
    (0..blocks.len())
        .filter(|idx| {
            if let Some(top) = hidden_items {
                if list_indent(&blocks[*idx]).is_some_and(|indent| indent > top) {
                    return false;
                }
                hidden_items = None;
            }
            if hidden_below.is_none() && toggled.binary_search(idx).is_ok() && has_items(blocks, *idx) {
                hidden_items = list_indent(&blocks[*idx]);
            }
            if let Block::Heading { level, .. } = blocks[*idx] {
                if hidden_below.is_some_and(|top| level <= top) {
                    hidden_below = None;
                }
                if hidden_below.is_none() && toggled.binary_search(idx).is_ok() {
                    hidden_below = Some(level);
                    return true;
                }
            }
            hidden_below.is_none()
        })
        .collect()
}

/// Draws one block. `first_line` is its line in the source, for the line numbers.
fn view_block<'a>(look: NoteLook<'a>, idx: usize, first_line: usize) -> Element<'a, Message> {
    let NoteLook {
        blocks,
        editing_block,
        open_cell,
        code_editor,
        base_font,
        readable_line_length,
        column_width,
        line_height,
        palette: p,
        line_numbers,
        gallery,
        found_block,
        ..
    } = look;
    let body_size = f32::from(look.base_size);
    let block = &blocks[idx];
    let is_editing = editing_block == Some(idx);
    let menu = if is_editing && is_line_block(block) { quick::view_menu(look.picks, &code_editor.text(), p) } else { None };
    let has_menu = menu.is_some();
    let with_pictures =
        |raw: &str, draw: &dyn Fn(&str) -> Element<'a, Message>| with_pictures(raw, gallery, p, draw);
    let is_toggled = look.toggled.binary_search(&idx).is_ok();
    let block_el: Element<'a, Message> = match block {
        Block::Frontmatter(_) => Space::new().height(0).width(0).into(),
        Block::Heading { level, text: content } => {
            let h_size = body_size * heading_scale(*level);
            let h_font = Font {
                weight: Weight::Bold,
                ..base_font
            };
            let inner: Element<'a, Message> = if is_editing {
                line_block_input((idx, look.spelling, has_menu), code_editor, "Heading", h_font, h_size, 1.25)
            } else {
                mouse_area(
                    container(with_pictures(content, &|text| {
                        render_inline_text(
                            text,
                            h_font,
                            h_size,
                            p.text_primary,
                            1.25,
                            p,
                        )
                    }))
                    .width(Length::Fill),
                )
                .on_press(Message::EditBlock(idx))
                .into()
            };
            let fold = fold_button(
                is_toggled,
                Message::ToggleFold(idx),
                if is_toggled { p.accent } else { p.text_quiet },
            );
            container(row![inner, fold].spacing(6).align_y(Alignment::Center))
                .width(Length::Fill)
                .padding(Padding {
                    top: 8.0,
                    right: 0.0,
                    bottom: 2.0,
                    left: 0.0,
                })
                .into()
        }
        Block::Paragraph(content) => {
            if is_editing {
                line_block_input((idx, look.spelling, has_menu), code_editor, "Write...", base_font, body_size, line_height)
            } else if let Some(name) = recorder::sound(content) {
                recorder::view(name, look.playing, p)
            } else if let Some(target) = embedded_note(content) {
                mouse_area(view_embedded(look, target, look.excerpts.get(target)))
                    .on_press(Message::EditBlock(idx))
                    .into()
            } else {
                mouse_area(
                    container(with_pictures(content, &|text| {
                        render_text_line(
                            text,
                            base_font,
                            body_size,
                            line_height,
                            Some(Message::ToggleBlockCheck(idx)),
                            p,
                        )
                    }))
                    .width(Length::Fill),
                )
                .on_press(Message::EditBlock(idx))
                .into()
            }
        }
        Block::Checklist { checked, text: content } => {
            let checkbox = check_box(*checked, Some(Message::ToggleBlockCheck(idx)), p);

            let text_color = if *checked {
                p.text_muted
            } else {
                p.text_primary
            };
            let body: Element<'a, Message> = if is_editing {
                line_block_input((idx, look.spelling, has_menu), code_editor, "Task...", base_font, body_size, line_height)
            } else {
                mouse_area(
                    container(with_pictures(content, &|text| {
                        render_inline_text(
                            text,
                            base_font,
                            body_size,
                            text_color,
                            line_height,
                            p,
                        )
                    }))
                    .width(Length::Fill),
                )
                .on_press(Message::EditBlock(idx))
                .into()
            };

            row![checkbox, body]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .into()
        }
        Block::Bullet(content) if !is_editing && task_mark(content).is_some() => {
            let line = format!("- {content}");
            mouse_area(render_text_line(&line, base_font, body_size, line_height, None, p))
                .on_press(Message::EditBlock(idx))
                .into()
        }
        Block::Bullet(content) => {
            let body: Element<'a, Message> = if is_editing {
                line_block_input((idx, look.spelling, has_menu), code_editor, "List item...", base_font, body_size, line_height)
            } else {
                mouse_area(
                    container(with_pictures(content, &|text| {
                        render_inline_text(
                            text,
                            base_font,
                            body_size,
                            p.text_primary,
                            line_height,
                            p,
                        )
                    }))
                    .width(Length::Fill),
                )
                .on_press(Message::EditBlock(idx))
                .into()
            };
            row![
                text("•")
                    .size(body_size)
                    .color(p.text_muted),
                body,
            ]
            .spacing(10)
            .align_y(Alignment::Start)
            .width(Length::Fill)
            .into()
        }
        Block::Callout { kind, title, body, folds, .. } => {
            if is_editing {
                let editor = text_editor(code_editor)
                    .on_action(Message::BlockCodeAction)
                    .font(Font::MONOSPACE)
                    .size((body_size - 1.0).max(12.0))
                    .line_height(iced::widget::text::LineHeight::Relative(line_height))
                    .padding(0)
                    .style(theme::borderless_editor);
                container(editor)
                    .width(Length::Fill)
                    .padding(12)
                    .style(theme::callout_container)
                    .into()
            } else {
                let fold = folds.map(|starts| (starts != is_toggled, Message::ToggleFold(idx)));
                mouse_area(view_callout(look, (kind, title), body, fold))
                    .on_press(Message::EditBlock(idx))
                    .into()
            }
        }
        Block::Quote(content) => {
            let body: Element<'a, Message> = if is_editing {
                line_block_input((idx, look.spelling, has_menu), code_editor, "Quote...", base_font, body_size, line_height)
            } else {
                mouse_area(
                    container(with_pictures(content, &|text| {
                        render_inline_text(
                            text,
                            base_font,
                            body_size,
                            p.text_muted,
                            line_height,
                            p,
                        )
                    }))
                    .width(Length::Fill),
                )
                .on_press(Message::EditBlock(idx))
                .into()
            };
            row![
                container(Space::new())
                    .width(2)
                    .height(Length::Fill)
                    .style(blockquote_bar_style),
                container(body)
                    .padding(Padding {
                        top: 2.0,
                        right: 0.0,
                        bottom: 2.0,
                        left: 12.0,
                    })
                    .width(Length::Fill),
            ]
            .width(Length::Fill)
            .into()
        }
        Block::CodeBlock { lang, code, .. } => {
            let code_size = (body_size - 1.0).max(12.0);
            if is_editing {
                let editor = text_editor(code_editor)
                    .on_action(Message::BlockCodeAction)
                    .font(Font::MONOSPACE)
                    .size(code_size)
                    .padding(0)
                    .style(theme::borderless_editor)
                    .highlight_with::<code::CodeColors>(lang.clone(), code::format);
                container(editor)
                    .width(Length::Fill)
                    .padding(12)
                    .style(theme::code_block_container)
                    .into()
            } else {
                let mut col = column![].spacing(4).width(Length::Fill);
                if !lang.is_empty() {
                    col = col.push(
                        text(lang.as_str())
                            .size(11)
                            .font(Font::MONOSPACE)
                            .color(p.text_quiet),
                    );
                }
                let available = reading_column_max_width(readable_line_length, column_width).min(1100.0) - 24.0;
                let drawing = (lang.trim() == "mermaid").then(|| diagram::view(code, available)).flatten();
                col = col.push(drawing.unwrap_or_else(|| code::view(code, lang, code_size, p)));
                mouse_area(
                    container(col)
                        .width(Length::Fill)
                        .padding(12)
                        .style(theme::code_block_container),
                )
                .on_press(Message::EditBlock(idx))
                .into()
            }
        }
        Block::Table(table) => {
            let look = TableLook {
                font: base_font,
                size: (body_size - 1.0).max(12.0),
                line_height,
                available: reading_column_max_width(readable_line_length, column_width).min(1100.0),
                palette: p,
                is_editable: true,
            };
            let open = is_editing.then(|| table.clamp(open_cell));
            view_table(idx, table, open, code_editor, look, gallery)
        }
        Block::Raw(raw) => {
            let raw_size = (body_size - 1.0).max(12.0);
            if is_editing {
                let editor = text_editor(code_editor)
                    .on_action(Message::BlockCodeAction)
                    .font(Font::MONOSPACE)
                    .size(raw_size)
                    .padding(0)
                    .style(theme::borderless_editor);
                container(editor)
                    .width(Length::Fill)
                    .padding(8)
                    .style(theme::code_block_container)
                    .into()
            } else {
                let content: Element<'a, Message> = match formula(raw) {
                    Some(formula) => math::view(formula, body_size + 4.0, p),
                    None => {
                        let color = if raw.trim_start().starts_with("%%") { p.text_quiet } else { p.text_muted };
                        text(raw.as_str()).size(raw_size).font(Font::MONOSPACE).color(color).into()
                    }
                };
                mouse_area(container(content).width(Length::Fill).padding([2, 0]))
                .on_press(Message::EditBlock(idx))
                .into()
            }
        }
        Block::Blank => {
            if is_editing {
                line_block_input((idx, look.spelling, has_menu), code_editor, "Write...", base_font, body_size, line_height)
            } else {
                mouse_area(
                    container(Space::new())
                        .width(Length::Fill)
                        .height(10),
                )
                .on_press(Message::EditBlock(idx))
                .into()
            }
        }
    };

    // Also without a menu, because a line that gets another parent loses its cursor.
    let block_el: Element<'a, Message> = if is_editing { column![block_el].push(menu).spacing(4).into() } else { block_el };
    let block_el: Element<'a, Message> = if has_items(blocks, idx) {
        let color = if is_toggled { p.accent } else { p.text_quiet };
        row![container(block_el).width(Length::Fill), fold_button(is_toggled, Message::ToggleFold(idx), color)]
            .spacing(6)
            .into()
    } else {
        block_el
    };
    let block_el = if found_block == Some(idx) {
        container(block_el)
            .id(FOUND_BLOCK)
            // The color shows around blocks that have their own background.
            .padding([3, 5])
            .style(theme::found_block)
            .width(Length::Fill)
            .into()
    } else {
        block_el
    };
    let block_el = mouse_area(block_el).on_right_press(Message::OpenEditorContextMenu(Some(idx)));
    if !line_numbers {
        return block_el.into();
    }
    let number = container(text(first_line).size(11).color(p.text_quiet))
        .width(LINE_NUMBER_WIDTH)
        .align_x(Alignment::End);
    row![number, block_el].spacing(12).into()
}

/// Roughly how high a block will be, before it is laid out.
fn expected_height(block: &Block, width: f32, body_size: f32, line_height: f32) -> f32 {
    let line = body_size * line_height;
    let per_line = (width / (body_size * 0.52)).max(10.0);
    let wrapped = |text: &str, per_line: f32| (text.len() as f32 / per_line).ceil().max(1.0);
    match block {
        Block::Frontmatter(_) => 0.0,
        Block::Blank => 10.0,
        Block::Heading { level, text } => {
            let scale = heading_scale(*level);
            wrapped(text, per_line / scale) * body_size * scale * 1.25 + 10.0
        }
        Block::Paragraph(text) | Block::Bullet(text) | Block::Quote(text) => {
            wrapped(text, per_line) * line
        }
        Block::Checklist { text, .. } => wrapped(text, per_line - 4.0) * line,
        Block::CodeBlock { code, .. } => {
            (code.split('\n').count() as f32 + 1.0) * (body_size - 1.0) * 1.3 + 26.0
        }
        Block::Callout { lines, .. } => {
            let text: f32 = lines.iter().map(|text| wrapped(text, per_line - 6.0) * line + 4.0).sum();
            text + body_size * 1.3 + 24.0
        }
        Block::Table(table) => {
            let columns = table.column_count().max(1) as f32;
            let rows = (0..table.row_count()).map(|row| {
                let longest = (0..table.column_count())
                    .map(|column| table.cell((row, column)).len())
                    .max()
                    .unwrap_or(0) as f32;
                (longest / (per_line / columns)).ceil().max(1.0) * line + 11.0
            });
            rows.sum::<f32>() + 9.0
        }
        Block::Raw(text) => text.split('\n').count() as f32 * body_size * 1.3 + 4.0,
    }
}

fn hash_of(value: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub fn view_blocks<'a>(
    look: NoteLook<'a>,
    inline_props: Option<Element<'a, Message>>,
    cover: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let NoteLook { blocks, readable_line_length, column_width, line_height, palette: p, .. } = look;
    let body_size = f32::from(look.base_size);
    // Lines are only counted if they are shown: for a long note that takes a moment.
    let mut line = 1;
    let first_lines: Vec<usize> = blocks
        .iter()
        .filter(|_| look.line_numbers)
        .map(|block| {
            let first = line;
            line += source_lines(block);
            first
        })
        .collect();
    let view = move |idx: usize| {
        view_block(look, idx, first_lines.get(idx).copied().unwrap_or_default())
    };

    let shown = visible_blocks(blocks, look.toggled);
    let start = usize::from(matches!(blocks.first(), Some(Block::Frontmatter(_))));
    let has_cover = cover.is_some();
    let mut items: Vec<Element<'a, Message>> = cover.into_iter().collect();
    // The properties stand below a title at the top of the note, or above everything else.
    let mut rest = start;
    if let Some(properties) = inline_props {
        let first = blocks[start..].iter().position(|block| *block != Block::Blank);
        rest = match first.map(|at| start + at) {
            Some(at) if matches!(blocks[at], Block::Heading { level: 1, .. }) => at + 1,
            Some(at) => at,
            None => blocks.len(),
        };
        items.extend(shown.iter().copied().filter(|idx| (start..rest).contains(idx)).map(&view));
        items.push(properties);
    }

    if items.len() == usize::from(has_cover) && rest >= blocks.len() {
        let empty = container(
            column![
                text("Empty note")
                    .size(body_size)
                    .color(p.text_muted),
                text("Click anywhere to start writing...")
                    .size((body_size - 2.0).max(12.0))
                    .color(p.text_quiet),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .style(theme::canvas_container);

        return mouse_area(empty)
            .on_press(Message::EditBlock(0))
            .on_right_press(Message::OpenEditorContextMenu(None))
            .into();
    }

    let shown: Vec<usize> = shown.into_iter().filter(|idx| *idx >= rest).collect();
    if !shown.is_empty() {
        let is_toggled = |idx: &usize| look.toggled.binary_search(idx).is_ok();
        let keys = shown.iter().map(|idx| hash_of((&blocks[*idx], is_toggled(idx), has_items(blocks, *idx)))).collect();
        let font = (look.base_font, look.base_size, line_height.to_bits(), look.line_numbers);
        let place = |idx: Option<usize>| idx.and_then(|idx| shown.binary_search(&idx).ok());
        let (editing, found) = (place(look.editing_block), place(look.found_block));
        let numbers = shown.clone();
        let list = LongList::new(keys, hash_of(font), 8.0, move |i| view(shown[i]), move |i, width| {
            expected_height(&blocks[numbers[i]], width, body_size, line_height)
        })
        .keep(editing, found);
        items.push(list.into());
    }
    items.push(container(Space::new()).id(NOTE_END).into());
    let doc_col = column(items).spacing(8).width(Length::Fill);

    let max_w = reading_column_max_width(readable_line_length, column_width);
    let (pad_top, pad_h) = if readable_line_length {
        (32.0, 40.0)
    } else {
        (36.0, 44.0)
    };
    let doc_column = container(doc_col)
        .width(Length::Fill)
        .max_width(max_w);
    let reading_col: Element<'a, Message> = container(doc_column)
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .padding(Padding {
            top: pad_top,
            right: pad_h,
            bottom: 96.0,
            left: pad_h,
        })
        .into();

    let body = container(
        scrollable(reading_col)
            .id(note_scroll(look.is_right))
            .direction(theme::scrollbar())
            .style(theme::subtle_scrollable)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::canvas_container);

    mouse_area(body)
        .on_press(Message::PressPage)
        .on_right_press(Message::OpenEditorContextMenu(None))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note from somebody else must not be able to stop the app.
    #[test]
    fn strange_notes_do_not_stop_the_app() {
        const PARTS: [&str; 34] = [
            "> ", ">", "[!note]+ ", "- ", "- [ ] ", "1. ", "  ", "\t", "# ", "```", "```mermaid\n", "~~~", "---\n", "$$", "$", "\\frac{", "{", "}", "\\begin{matrix}", "&", "|", "|-|\n", "[[", "]]", "![[", "[^1]", "](", "==",
            "**", "`", "%%", "é😀\u{301}", "\n", "\r\n",
        ];
        let read = |note: &str| {
            for block in parse_blocks(note) {
                std::hint::black_box(&block);
            }
            for line in note.lines() {
                std::hint::black_box(parse_inline_spans(line));
            }
            std::hint::black_box(crate::tex::mathml(note, true));
            let board = crate::kanban::parse_all_tasks(note);
            std::hint::black_box(crate::kanban::serialize_board(&board));
            std::hint::black_box(crate::ai_compact::compact(note, 20));
            std::hint::black_box(crate::frontmatter::parse_frontmatter(note));
            std::hint::black_box(crate::graph::extract_wikilinks(note));
            std::hint::black_box(crate::ui::data::parse_json(note));
            std::hint::black_box(crate::ui::data::parse_yaml(note));
        };
        let work = move || {
            let mut seed = 11_u32;
            let mut next = |below: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as usize % below
            };
            for _ in 0..3000 {
                read(&(0..40).map(|_| PARTS[next(PARTS.len())]).collect::<String>());
            }
            for part in PARTS.into_iter().chain(["[", "(", "{\"a\":", "a:\n ", "<", "*", "_"]) {
                let started = std::time::Instant::now();
                read(&part.repeat(4000));
                assert!(started.elapsed().as_secs() < 5, "{part:?} takes {:?}", started.elapsed());
            }
        };
        // The window has a stack of 1 MB.
        let thread = std::thread::Builder::new().stack_size(1024 * 1024).spawn(work).expect("thread");
        assert!(thread.join().is_ok());
    }

    #[test]
    fn source_lines_match_the_saved_text() {
        let md = "---\na: 1\n---\n# T\n\n```rs\nx\n\ny\n```\n> [!tip] C\n> a\n> b\n- l\n```\n```\n| a |\n";
        let blocks = parse_blocks(md);
        let total: usize = blocks.iter().map(source_lines).sum();
        assert_eq!(total, md.lines().count());
        assert_eq!(serialize_blocks(&blocks), md);
    }

    #[test]
    fn lines_lead_to_their_block() {
        let blocks = parse_blocks("---\na: 1\n---\n# T\n\n```\nx\ny\n```\nend\n");
        let at = |line| block_at_line(&blocks, line);
        assert_eq!([at(0), at(2), at(3), at(4)], [None, None, Some(1), Some(2)]);
        assert_eq!([at(5), at(7), at(8), at(9), at(10)], [Some(3), Some(3), Some(3), Some(4), None]);
    }

    #[test]
    fn list_lines_split_indent_marker_and_checkbox() {
        let parse = |line| ListLine::parse(line).map(|l| (l.indent, l.marker, l.checked, l.text));
        assert_eq!(parse("  - Primary: `x`"), Some(("  ", "-", None, "Primary: `x`")));
        assert_eq!(parse("12) Twelve"), Some(("", "12)", None, "Twelve")));
        assert_eq!(parse("\t* [X] Done"), Some(("\t", "*", Some(true), "Done")));
        assert_eq!(parse("1. [ ] literal"), Some(("", "1.", None, "[ ] literal")));
        for plain in ["", "  text", "-text", "1.5 GB", "2026 plan", "**bold** a", "é - x", "---"] {
            assert_eq!(parse(plain), None, "{plain:?}");
        }
    }

    #[test]
    fn list_lines_continue_and_toggle() {
        let next = |line| ListLine::parse(line).map(|l| l.next_prefix());
        assert_eq!(next("  - a").as_deref(), Some("  - "));
        assert_eq!(next(" 9. a").as_deref(), Some(" 10. "));
        assert_eq!(next("  - [x] a").as_deref(), Some("  - [ ] "));
        let toggle = |line| ListLine::parse(line).and_then(|l| l.toggled());
        assert_eq!(toggle("  - [ ] a").as_deref(), Some("  - [x] a"));
        assert_eq!(toggle("  - [x] a").as_deref(), Some("  - [ ] a"));
        assert_eq!(toggle("  - a"), None);
        for line in ["  - a", "3. b", "  * [x] c"] {
            let item = ListLine::parse(line).unwrap();
            assert_eq!(&line[item.prefix_len()..], item.text);
        }
    }

    #[test]
    fn nested_and_numbered_lists_roundtrip_unchanged() {
        let md = "1. One\n   - Sub `code`\n     * [ ] Task\n\t+ Tab\n2) Two\n";
        assert_eq!(serialize_blocks(&parse_blocks(md)), md);
    }

    #[test]
    fn font_changes_inside_a_word_get_a_word_joiner() {
        let code = Font::MONOSPACE;
        let mut spans: Vec<iced::widget::text::Span<'static, ()>> = vec![
            span("see (").font(Font::DEFAULT),
            span("03-AI").font(code),
            span(") and ").font(Font::DEFAULT),
            span("x").font(code),
            span(" end").font(Font::DEFAULT),
        ];
        join_spans(&mut spans);
        let texts: Vec<&str> = spans.iter().map(|s| s.text.as_ref()).collect();
        assert_eq!(texts, ["see (", "\u{2060}03-AI", "\u{2060}) and ", "x", " end"]);
    }

    #[test]
    fn roundtrips_headings_paragraphs_checklists_bullets_quotes_code_and_blanks() {
        let md = "\
# Title
## Subtitle

Plain paragraph line.
- [ ] Open task
- [x] Done task
- Bullet item
> Quoted thought
```rust
fn main() {}
```
";
        let blocks = parse_blocks(md);
        assert_eq!(
            blocks,
            vec![
                Block::Heading {
                    level: 1,
                    text: "Title".to_string()
                },
                Block::Heading {
                    level: 2,
                    text: "Subtitle".to_string()
                },
                Block::Blank,
                Block::Paragraph("Plain paragraph line.".to_string()),
                Block::Checklist {
                    checked: false,
                    text: "Open task".to_string()
                },
                Block::Checklist {
                    checked: true,
                    text: "Done task".to_string()
                },
                Block::Bullet("Bullet item".to_string()),
                Block::Quote("Quoted thought".to_string()),
                Block::CodeBlock {
                    lang: "rust".to_string(),
                    code: "fn main() {}".to_string(),
                    fence: Fence { open: "```rust".to_string(), close: Some("```".to_string()) },
                },
            ]
        );
        assert_eq!(serialize_blocks(&blocks), md);
    }

    #[test]
    fn tables_are_one_block_and_end_where_the_next_block_starts() {
        let md = "Text\n| A | B |\n| - | -: |\n| 1 | 2 |\nafter | x\n- a | b\n---\n***\n| no | table |\n";
        let blocks = parse_blocks(md);
        assert_eq!(serialize_blocks(&blocks), md);
        assert_eq!(blocks[0], Block::Paragraph("Text".to_string()));
        assert!(matches!(&blocks[1], Block::Table(t) if t.row_count() == 3 && t.cell((2, 1)) == "x"));
        assert_eq!(blocks[2], Block::Bullet("a | b".to_string()));
        assert_eq!(blocks[3..], ["---", "***", "| no | table |"].map(|l| Block::Raw(l.to_string())));
        for md in ["- a | b\n--|--\n", "# a | b\n--|--\n", "> a | b\n--|--\n"] {
            assert!(!parse_blocks(md).iter().any(|b| matches!(b, Block::Table(_))), "{md}");
        }
    }

    #[test]
    fn handles_crlf_and_empty_input() {
        assert_eq!(parse_blocks(""), Vec::<Block>::new());
        assert_eq!(serialize_blocks(&[]), "");

        let crlf = "# Hello\r\n\r\n- [x] Done\r\n";
        let blocks = parse_blocks(crlf);
        assert_eq!(
            blocks,
            vec![
                Block::Heading {
                    level: 1,
                    text: "Hello".to_string()
                },
                Block::Blank,
                Block::Checklist {
                    checked: true,
                    text: "Done".to_string()
                },
            ]
        );
        assert_eq!(serialize_blocks(&blocks), "# Hello\n\n- [x] Done\n");
    }

    #[test]
    fn every_kind_of_markdown_is_written_back_exactly() {
        let pieces = [
            "", " ", "\t", "text", "# H", "#  H ", "####### x", "- a", "* a", "+ a", "-\ta", "- ",
            "- [ ] t", "- [x] t", "- [X] t", "* [x] t", "- [?] t", "  - n", "1. a", "2) b", ">", "> ",
            "> q", ">q", "> > q", "> [!note]", "> [!faq]- T", "> [!tip]+", "> [!note]  T ", ">  x",
            "```", "```js", "``` js x=1", "  ```lua", "````md", "`````", "~~~", "~~~~ py", "   ~~~",
            "``` ", "| a | b |", "|---|---|", "a | b", "--|--", "|:-:|", "| x |", "\\|", "---", "***", "- - -", "...", "$$", "%%", "é ✓",
        ];
        // Simple repeatable random numbers.
        let mut seed = 7_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize
        };
        for round in 0..20_000 {
            let count = 1 + next() % 9;
            let lines: Vec<&str> = (0..count).map(|_| pieces[next() % pieces.len()]).collect();
            let md = lines.join("\n") + "\n";
            let blocks = parse_blocks(&md);
            assert_eq!(serialize_blocks(&blocks), md, "round {round}");
            assert_eq!(blocks.iter().map(source_lines).sum::<usize>(), count, "{md:?}");
        }
    }

    #[test]
    fn code_with_fences_in_it_gets_longer_fences() {
        let mut blocks = parse_blocks("  ```md title\nx\n  ```\nafter\n");
        let Some(Block::CodeBlock { code, .. }) = blocks.first_mut() else {
            panic!("a code block");
        };
        *code = "```js\nlet a;\n```".to_string();
        let md = serialize_blocks(&blocks);
        assert_eq!(md, "  ````md title\n```js\nlet a;\n```\n````\nafter\n");
        assert!(matches!(&parse_blocks(&md)[..], [Block::CodeBlock { .. }, Block::Paragraph(_)]));
    }

    #[test]
    fn an_open_code_block_is_closed_only_when_text_follows() {
        let mut blocks = parse_blocks("```js\nlet a;\n");
        assert_eq!(serialize_blocks(&blocks), "```js\nlet a;\n");
        blocks.push(Block::Paragraph("after".to_string()));
        assert_eq!(serialize_blocks(&blocks), "```js\nlet a;\n```\nafter\n");
    }

    #[test]
    fn splits_inline_wikilinks_and_tags_without_splitting_brackets() {
        let tokens = split_inline_tokens(
            "See [[Welcome.md|Home]] and [[Projects]] with #Rust #123 and #void-vault!",
        );
        assert_eq!(
            tokens,
            vec![
                InlineToken::Text("See ".to_string()),
                InlineToken::Wikilink {
                    key: "welcome".to_string(),
                    display: "Home".to_string()
                },
                InlineToken::Text(" and ".to_string()),
                InlineToken::Wikilink {
                    key: "projects".to_string(),
                    display: "Projects".to_string()
                },
                InlineToken::Text(" with ".to_string()),
                InlineToken::Tag("rust".to_string()),
                InlineToken::Text(" #123 and ".to_string()),
                InlineToken::Tag("void-vault".to_string()),
                InlineToken::Text("!".to_string()),
            ]
        );
    }

    #[test]
    fn roundtrips_frontmatter_and_callouts_losslessly() {
        let md = "\
---
title: BedRock Spec
tags: [rust, notes]
---

# Overview
> [!NOTE] Architecture
> Zero JS runtime.
>
> Local `.md` files.
> [!tip]
> Keep RAM under 30 MB.
";
        let blocks = parse_blocks(md);
        assert_eq!(
            blocks,
            vec![
                Block::Frontmatter("---\ntitle: BedRock Spec\ntags: [rust, notes]\n---".to_string()),
                Block::Blank,
                Block::Heading {
                    level: 1,
                    text: "Overview".to_string(),
                },
                Block::Callout {
                    kind: "NOTE".to_string(),
                    title: "Architecture".to_string(),
                    lines: vec![
                        "Zero JS runtime.".to_string(),
                        String::new(),
                        "Local `.md` files.".to_string(),
                    ],
                    body: parse_blocks("Zero JS runtime.\n\nLocal `.md` files."),
                    folds: None,
                    source: "> [!NOTE] Architecture\n> Zero JS runtime.\n>\n> Local `.md` files."
                        .to_string(),
                },
                Block::Callout {
                    kind: "tip".to_string(),
                    title: String::new(),
                    lines: vec!["Keep RAM under 30 MB.".to_string()],
                    body: parse_blocks("Keep RAM under 30 MB."),
                    folds: None,
                    source: "> [!tip]\n> Keep RAM under 30 MB.".to_string(),
                },
            ]
        );
        assert_eq!(serialize_blocks(&blocks), md);
    }

    #[test]
    fn parses_inline_bold_italic_code_strike_links_and_tags() {
        let spans = parse_inline_spans(
            "Use **bold**, *italic*, `code`, ~~old~~, [[Welcome|Home]], #rust, and lone * star.",
        );
        assert_eq!(
            spans,
            vec![
                InlineSpan::Styled {
                    text: "Use ".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Styled {
                    text: "bold".to_string(),
                    style: InlineStyle {
                        bold: true,
                        ..InlineStyle::default()
                    },
                },
                InlineSpan::Styled {
                    text: ", ".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Styled {
                    text: "italic".to_string(),
                    style: InlineStyle {
                        italic: true,
                        ..InlineStyle::default()
                    },
                },
                InlineSpan::Styled {
                    text: ", ".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Styled {
                    text: "code".to_string(),
                    style: InlineStyle {
                        code: true,
                        ..InlineStyle::default()
                    },
                },
                InlineSpan::Styled {
                    text: ", ".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Styled {
                    text: "old".to_string(),
                    style: InlineStyle {
                        strike: true,
                        ..InlineStyle::default()
                    },
                },
                InlineSpan::Styled {
                    text: ", ".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Wikilink {
                    key: "welcome".to_string(),
                    display: "Home".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Styled {
                    text: ", ".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Tag {
                    tag: "rust".to_string(),
                    style: InlineStyle::default(),
                },
                InlineSpan::Styled {
                    text: ", and lone * star.".to_string(),
                    style: InlineStyle::default(),
                },
            ]
        );
    }

    #[test]
    fn more_markdown_is_read_like_obsidian() {
        let read = |text: &str| -> Vec<String> {
            parse_inline_spans(text)
                .into_iter()
                .map(|span| match span {
                    InlineSpan::Styled { text, style } => {
                        let marks = [(style.bold, 'b'), (style.italic, 'i'), (style.is_quiet, 'q')];
                        let marks: String = marks.iter().filter(|(on, _)| *on).map(|(_, c)| *c).collect();
                        format!("{text}|{marks}")
                    }
                    InlineSpan::Link { target, text, .. } => format!("{text}>{target}"),
                    InlineSpan::Tag { tag, .. } => format!("#{tag}"),
                    InlineSpan::Wikilink { key, display, .. } => format!("{display}>>{key}"),
                })
                .collect()
        };
        assert_eq!(read("__b__ _i_ ***x***"), ["b|b", " |", "i|i", " |", "x|bi"]);
        for plain in ["snake_case_name", "_ a _", "a __ b", "__init", "2 * 3 * 4 %", "x^2 [^ a]"] {
            assert_eq!(read(plain), [format!("{plain}|")], "{plain}");
        }
        assert_eq!(read("_a_b_"), ["a_b|i"]);
        assert_eq!(read(r"\*no\* \_x"), ["*no* _x|"]);
        assert_eq!(read("a %%hid%% b"), ["a |", "%%hid%%|q", " b|"]);
        assert_eq!(read("x[^12] y[^ab] ^[in]"), ["x|", "¹²>footnote:12", " y|", "[ab]>footnote:ab", " |", " (in)|q"]);
        assert_eq!(read("#a/b/ #été #1 #1a"), ["#a/b", "/ |", "#été", " #1 |", "#1a"]);
        assert_eq!(read("[[N#H]] [[#H]] ![[N]]"), ["N › H>>n#h", " |", "H>>#h", " |", "N>>n"]);
        assert_eq!(footnote_text("[^1]: some *text*"), Some(("1", "some *text*")));
        assert_eq!(footnote_text("[^1] text"), None);
        assert_eq!(embedded_note(" ![[Note#Part|x]] "), Some("Note#Part"));
        for other in ["![[a.png]]", "![[a.pdf]]", "[[Note]]", "![[A]] ![[B]]", "x ![[A]]"] {
            assert_eq!(embedded_note(other), None, "{other}");
        }
    }

    #[test]
    fn callouts_hold_blocks_and_can_be_folded() {
        let md = "> [!faq]- Q\n> | a |\n> |---|\n> - x\n> > [!tip]+ In\n> > y\n> ---\n> > z\n";
        let blocks = parse_blocks(md);
        assert_eq!(serialize_blocks(&blocks), md);
        let Block::Callout { body, folds, .. } = &blocks[0] else { panic!("callout") };
        assert_eq!(*folds, Some(true));
        assert!(matches!(&body[0], Block::Table(_)) && matches!(&body[1], Block::Bullet(_)));
        assert!(matches!(&body[2], Block::Callout { folds: Some(false), body, .. } if body.len() == 1));
        let deep = format!("{}[!a] b\n", "> ".repeat(3000));
        assert_eq!(serialize_blocks(&parse_blocks(&deep)), deep);
    }

    #[test]
    fn formulas_comments_and_lists() {
        let md = "$$\nx^2\n$$\n$$ y $$\n%% a\nb %% c\n%%one%%\n$$ open\n- a\n  - b\n    - c\n  - d\n- e\n- [/] half\n";
        let blocks = parse_blocks(md);
        assert_eq!(serialize_blocks(&blocks), md);
        assert_eq!(blocks[0], Block::Raw("$$\nx^2\n$$".into()));
        assert_eq!(formula("$$ y $$"), Some(" y "));
        assert_eq!(blocks[2], Block::Raw("%% a\nb %% c".into()));
        assert!(matches!(&blocks[3], Block::Paragraph(text) if text == "%%one%%"));
        assert!(matches!(&blocks[4], Block::Paragraph(_)));
        assert_eq!(visible_blocks(&blocks, &[5]), [0, 1, 2, 3, 4, 5, 9, 10]);
        assert_eq!(visible_blocks(&blocks, &[6]), [0, 1, 2, 3, 4, 5, 6, 8, 9, 10]);
        assert_eq!(visible_blocks(&blocks, &[8]).len(), 11, "an item without items has nothing to fold");
        assert_eq!(task_mark("[/] half"), Some(('/', "half")));
        for no in ["[a](b) c", "[x] y", "[ ] y", "[/]"] {
            assert_eq!(task_mark(no), None);
        }
        for price in ["$5 and $10", "$ x $", "a$", "$$"] {
            assert_eq!(formula_length(price), None, "{price}");
        }
        assert_eq!(formula_length("$x^2$, y"), Some(5));
    }

    #[test]
    fn folded_headings_hide_what_is_below_them() {
        let blocks = parse_blocks("a\n# A\nx\n## B\ny\n## B\nz\n# C\nw\n");
        let fold = |idx: &[usize]| {
            let keys = idx.iter().filter_map(|&idx| fold_key(&blocks, idx)).collect();
            let toggled = toggled_blocks(&blocks, &keys);
            assert_eq!(toggled, idx);
            visible_blocks(&blocks, &toggled)
        };
        assert_eq!(fold(&[]), (0..9).collect::<Vec<_>>());
        assert_eq!(fold(&[1]), [0, 1, 7, 8]);
        assert_eq!(fold(&[5]), [0, 1, 2, 3, 4, 5, 7, 8], "only one of two with the same name");
        assert_eq!(fold(&[1, 3, 7]), [0, 1, 7]);
        assert_eq!(fold_key(&blocks, 0), None);
    }

    #[test]
    fn links_and_highlights_become_spans() {
        let read = |text: &str| -> Vec<String> {
            let show = |style: InlineStyle| match style {
                InlineStyle { mark: Some(mark), bold, .. } => format!("{mark:?}{}", if bold { "+b" } else { "" }),
                InlineStyle { bold: true, .. } => "b".to_string(),
                _ => String::new(),
            };
            parse_inline_spans(text)
                .into_iter()
                .map(|span| match span {
                    InlineSpan::Styled { text, style } => format!("{text}|{}", show(style)),
                    InlineSpan::Link { target, text, style } => format!("{text}>{target}|{}", show(style)),
                    other => format!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(read("a ==b **c**== d"), ["a |", "b |Yellow", "c|Yellow+b", " d|"]);
        assert_eq!(read("==🔴no== ==29=="), ["no|Red", " |", "29|Yellow"]);
        for plain in ["a == b == c", "x ==", "====", "=====", "if a==b", "== T ==", "==a =="] {
            assert_eq!(read(plain), [format!("{plain}|")], "{plain}");
        }
        assert_eq!(read("[a **b**](https://x.y)."), ["a >https://x.y|", "b>https://x.y|b", ".|"]);
        assert_eq!(read("(see https://x.y/z)"), ["(see |", "https://x.y/z>https://x.y/z|", ")|"]);
        assert_eq!(read("![Pic](a.png) ![[b.png|40]]"), ["Pic>a.png|", " |", "b.png>b.png|"]);
        assert_eq!(read("**https://x.y**"), ["https://x.y>https://x.y|b"]);
        assert_eq!(read("xhttps://x.y é[ ] \\[a](b)"), ["xhttps://x.y é[ ] [a](b)|"]);
        assert_eq!(read("==https://x.y=="), ["https://x.y>https://x.y|Yellow"]);
        assert!(matches!(&parse_inline_spans("[[N]](x)")[0], InlineSpan::Wikilink { .. }));
    }

    #[test]
    fn inline_spans_handle_multibyte_utf8_around_markers() {
        let s = "Alpha **bold — with em-dash** and ~~strike → arrow~~ and *italic 日本語*";
        let spans = parse_inline_spans(s);
        assert!(spans.iter().any(|sp| matches!(
            sp,
            InlineSpan::Styled { text, style } if style.bold && text == "bold — with em-dash"
        )));
        assert!(spans.iter().any(|sp| matches!(
            sp,
            InlineSpan::Styled { text, style } if style.strike && text == "strike → arrow"
        )));
        assert!(spans.iter().any(|sp| matches!(
            sp,
            InlineSpan::Styled { text, style } if style.italic && text == "italic 日本語"
        )));
        // Unclosed ** followed by multibyte char must never panic.
        let _ = parse_inline_spans("**unclosed ending in —");
    }

    #[test]
    fn reading_column_max_width_respects_toggle() {
        assert_eq!(reading_column_max_width(true, 720), 720.0);
        assert_eq!(reading_column_max_width(true, 920), 920.0);
        assert!(reading_column_max_width(false, 720).is_infinite());
    }
}
