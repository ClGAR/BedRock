//! Search through all notes, with the rules of Obsidian's search.
//!
//! There is no index: the notes are read again for each search, on a few threads. That takes
//! about 50 ms for 20 MB, needs no memory in between, and is never out of date.

use std::cell::OnceCell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::SystemTime;

use regex::{Regex, RegexBuilder};

use crate::{frontmatter, graph};

const THREADS: usize = 4;
/// Lines kept for one note. More are only counted.
const MAX_LINES: usize = 20;
/// Characters shown of a matching line, and how many of them stand before the match.
const LINE_CHARS: usize = 120;
const CHARS_BEFORE: usize = 30;
/// Deepest nesting of brackets in a query.
const MAX_DEPTH: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Line,
    /// Lines without an empty line between them.
    Block,
    /// From one heading to the next.
    Section,
    Task,
    TaskTodo,
    TaskDone,
}

#[derive(Debug, Clone)]
enum Node {
    /// Plain text, as typed and [`fold`]ed. `is_exact` respects upper and lower case.
    Text { raw: String, folded: String, is_exact: bool },
    Pattern(Regex),
    All(Vec<Node>),
    Any(Vec<Node>),
    Not(Box<Node>),
    File(Box<Node>),
    Path(Box<Node>),
    Content(Box<Node>),
    Tag(String),
    /// All of it inside one part of the note.
    Within(Unit, Box<Node>),
    Property { name: String, value: PropertyTest },
}

#[derive(Debug, Clone)]
enum PropertyTest {
    Exists,
    Empty,
    Below(f64),
    Above(f64),
    Matches(Box<Node>),
}

/// What to look for.
#[derive(Debug, Clone)]
pub struct Query(Node);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Relevance,
    Name,
    /// Last changed first.
    Recent,
}

/// A line with a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HitLine {
    /// Line in the note, from `0`.
    pub number: usize,
    /// The line, or the part of a long one around the match.
    pub text: String,
    /// Bytes of `text` that match.
    pub marks: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub title: String,
    pub lines: Vec<HitLine>,
    /// All matching lines, also those not in `lines`.
    pub line_count: usize,
    pub score: usize,
    modified: Option<SystemTime>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Results {
    /// The best hits, at most as many as asked for.
    pub hits: Vec<Hit>,
    /// Notes that match.
    pub total: usize,
}

// ---- comparing text

/// The letter without its accent, for lowercase Latin letters.
fn plain_letter(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' | '\u{1EA1}'..='\u{1EB7}' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | '\u{1EB9}'..='\u{1EC7}' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | '\u{1EC9}'..='\u{1ECB}' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | '\u{1ECD}'..='\u{1EE3}' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | '\u{1EE5}'..='\u{1EF1}' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' | '\u{1EF3}'..='\u{1EF9}' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    }
}

fn push_folded(c: char, out: &mut String) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        return;
    }
    let is_accent = |c: &char| ('\u{300}'..='\u{36F}').contains(c);
    out.extend(c.to_lowercase().filter(|c| !is_accent(c)).map(plain_letter));
}

/// Lowercase text without accents. Line breaks stay where they are.
fn fold_into(text: &str, out: &mut String) {
    out.clear();
    if text.is_ascii() {
        out.push_str(text);
        out.make_ascii_lowercase();
    } else {
        out.reserve(text.len());
        text.chars().for_each(|c| push_folded(c, out));
    }
}

pub fn fold(text: &str) -> String {
    let mut out = String::new();
    fold_into(text, &mut out);
    out
}

// ---- reading a query

struct Parser<'a> {
    rest: &'a str,
    is_exact: bool,
    depth: usize,
}

/// Splits `text` at the first `end` that has no backslash before it.
fn until(text: &str, end: char) -> Option<(&str, &str)> {
    let mut is_escaped = false;
    for (i, c) in text.char_indices() {
        match c {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            _ if c == end => return Some((&text[..i], &text[i + c.len_utf8()..])),
            _ => {}
        }
    }
    None
}

impl<'a> Parser<'a> {
    fn text(&self, raw: &str) -> Node {
        Node::Text { raw: raw.to_string(), folded: fold(raw), is_exact: self.is_exact }
    }

    fn is_or(&self) -> bool {
        self.rest
            .strip_prefix("OR")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', '(', ')']))
    }

    /// Groups between `OR`, up to a closing bracket or the end.
    fn any(&mut self) -> Result<Option<Node>, String> {
        let mut groups = Vec::new();
        loop {
            groups.extend(self.all()?);
            if !self.is_or() {
                break;
            }
            self.rest = &self.rest[2..];
        }
        Ok(if groups.len() > 1 { Some(Node::Any(groups)) } else { groups.pop() })
    }

    fn all(&mut self) -> Result<Option<Node>, String> {
        let mut parts = Vec::new();
        loop {
            self.rest = self.rest.trim_start();
            let is_end = self.rest.is_empty() || self.depth > 0 && self.rest.starts_with(')');
            if is_end || self.is_or() {
                break;
            }
            parts.extend(self.item()?);
        }
        Ok(if parts.len() > 1 { Some(Node::All(parts)) } else { parts.pop() })
    }

    /// One word, phrase, bracket or filter. `None` for an unfinished one, as in `tag:`.
    fn item(&mut self) -> Result<Option<Node>, String> {
        if self.depth > MAX_DEPTH {
            return Err("too many brackets".to_string());
        }
        self.depth += 1;
        let item = self.item_inside();
        self.depth -= 1;
        item
    }

    fn item_inside(&mut self) -> Result<Option<Node>, String> {
        let rest = self.rest;
        if let Some(after) = rest.strip_prefix('-')
            && after.starts_with(|c: char| c != '-' && !c.is_whitespace())
        {
            self.rest = after;
            return Ok(self.item()?.map(|node| Node::Not(Box::new(node))));
        }
        if let Some(after) = rest.strip_prefix('(') {
            self.rest = after;
            let inside = self.any()?;
            self.rest = self.rest.strip_prefix(')').unwrap_or(self.rest);
            return Ok(inside);
        }
        if let Some(after) = rest.strip_prefix('"') {
            // The closing quote is still missing while someone types.
            let (phrase, after) = until(after, '"').unwrap_or((after, ""));
            self.rest = after;
            let phrase = phrase.replace("\\\"", "\"");
            return Ok((!phrase.is_empty()).then(|| self.text(&phrase)));
        }
        if let Some(after) = rest.strip_prefix('/')
            && let Some((pattern, after)) = until(after, '/')
            && !pattern.is_empty()
        {
            self.rest = after;
            return RegexBuilder::new(&pattern.replace("\\/", "/"))
                .case_insensitive(!self.is_exact)
                .multi_line(true)
                .build()
                .map(|pattern| Some(Node::Pattern(pattern)))
                .map_err(|_| format!("/{pattern}/ is not a valid pattern"));
        }
        if let Some(after) = rest.strip_prefix('[')
            && !after.starts_with('[')
            && let Some((inside, after)) = until(after, ']')
            && !inside.trim().is_empty()
        {
            self.rest = after;
            return self.property(inside).map(Some);
        }
        if let Some((name, after)) = rest.split_once(':')
            && let Some(make) = filter(name)
        {
            self.rest = after;
            if after.is_empty() || after.starts_with(char::is_whitespace) {
                return Ok(None);
            }
            let was_exact = self.is_exact;
            match name {
                "match-case" => self.is_exact = true,
                "ignore-case" => self.is_exact = false,
                _ => {}
            }
            // `task-todo:""` finds every open task.
            if let Some(rest) = after.strip_prefix("\"\"") {
                self.rest = rest;
                return Ok(Some(make(self.text(""))));
            }
            let inside = self.item();
            self.is_exact = was_exact;
            return Ok(inside?.map(make));
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || self.depth > 1 && c == ')')
            .unwrap_or(rest.len());
        // A lone closing bracket is text, and the parser must always move on.
        let end = end.max(rest.chars().next().map_or(0, char::len_utf8));
        self.rest = &rest[end..];
        Ok(Some(self.text(&rest[..end])))
    }

    /// `[name]`, `[name:value]`, `[name:null]`, `[name:<5]`.
    fn property(&self, inside: &str) -> Result<Node, String> {
        let (name, value) = inside.split_once(':').unwrap_or((inside, ""));
        let value = value.trim();
        let number = |sign| value.strip_prefix(sign)?.trim().parse::<f64>().ok();
        let value = if value.is_empty() {
            PropertyTest::Exists
        } else if value == "null" {
            PropertyTest::Empty
        } else if let Some(limit) = number('<') {
            PropertyTest::Below(limit)
        } else if let Some(limit) = number('>') {
            PropertyTest::Above(limit)
        } else {
            let mut parser = Parser { rest: value, is_exact: self.is_exact, depth: self.depth };
            // `any` stops at a closing bracket it does not know.
            match parser.any()? {
                Some(node) if parser.rest.is_empty() => PropertyTest::Matches(Box::new(node)),
                _ => PropertyTest::Matches(Box::new(self.text(value))),
            }
        };
        let name = fold(name.trim().trim_matches(['"', '\'']));
        Ok(Node::Property { name, value })
    }
}

/// The filter called `name`.
fn filter(name: &str) -> Option<fn(Node) -> Node> {
    Some(match name {
        "file" => |node| Node::File(Box::new(node)),
        "path" => |node| Node::Path(Box::new(node)),
        "content" => |node| Node::Content(Box::new(node)),
        "tag" => tags_of,
        "line" => |node| Node::Within(Unit::Line, Box::new(node)),
        "block" => |node| Node::Within(Unit::Block, Box::new(node)),
        "section" => |node| Node::Within(Unit::Section, Box::new(node)),
        "task" => |node| Node::Within(Unit::Task, Box::new(node)),
        "task-todo" => |node| Node::Within(Unit::TaskTodo, Box::new(node)),
        "task-done" => |node| Node::Within(Unit::TaskDone, Box::new(node)),
        "match-case" | "ignore-case" => |node| node,
        _ => return None,
    })
}

/// Turns the words after `tag:` into tags, also inside brackets.
fn tags_of(node: Node) -> Node {
    match node {
        Node::Text { folded, .. } => Node::Tag(folded.trim_start_matches('#').to_string()),
        Node::All(nodes) => Node::All(nodes.into_iter().map(tags_of).collect()),
        Node::Any(nodes) => Node::Any(nodes.into_iter().map(tags_of).collect()),
        Node::Not(node) => Node::Not(Box::new(tags_of(*node))),
        other => other,
    }
}

impl Query {
    /// Reads a query. `None` if there is nothing to look for yet; the error is a message for
    /// the user.
    pub fn parse(text: &str) -> Result<Option<Self>, String> {
        let mut parser = Parser { rest: text, is_exact: false, depth: 0 };
        Ok(parser.any()?.map(Self))
    }

    /// Looks for any of the words, for when no note has all of them.
    pub fn any_word(text: &str) -> Option<Self> {
        let words: Vec<Node> = text
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .filter(|word| !word.is_empty())
            .map(|word| Node::Text { raw: word.to_string(), folded: fold(word), is_exact: false })
            .collect();
        (!words.is_empty()).then_some(Self(Node::Any(words)))
    }
}

// ---- testing a note

/// A note while it is searched. Parts that only some queries need are found on first use.
struct Doc<'a> {
    path: (&'a str, String),
    name: (&'a str, String),
    raw: &'a str,
    folded: &'a str,
    lines: OnceCell<Vec<(usize, usize)>>,
    tags: OnceCell<Vec<String>>,
    properties: OnceCell<Vec<(String, String)>>,
}

/// The part of a note a condition is tested on.
#[derive(Clone, Copy)]
enum Area<'a> {
    /// The text and the file name.
    Note,
    Content,
    /// Some lines of the text, the last one not included.
    Lines(usize, usize),
    /// A text outside the note's content.
    Other(&'a str, &'a str),
}

fn line_starts(text: &str) -> impl Iterator<Item = usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1))
}

/// The state inside `- [x]`, if the line is a task.
fn task_state(line: &str) -> Option<char> {
    let line = line.trim_start();
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = match digits {
        0 => line.strip_prefix(['-', '*', '+'])?,
        _ => line[digits..].strip_prefix(['.', ')'])?,
    };
    let mut state = rest.strip_prefix(" [")?.chars();
    let mark = state.next()?;
    state.as_str().starts_with(']').then_some(mark)
}

fn is_heading(line: &str) -> bool {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&level) && line[level..].starts_with(' ')
}

impl<'a> Doc<'a> {
    fn new(path: &'a str, raw: &'a str, folded: &'a str) -> Self {
        let name = path.rsplit('/').next().unwrap_or(path);
        Self {
            path: (path, fold(path)),
            name: (name, fold(name)),
            raw,
            folded,
            lines: OnceCell::new(),
            tags: OnceCell::new(),
            properties: OnceCell::new(),
        }
    }

    /// Where each line starts, in the text and in the folded text.
    fn lines(&self) -> &[(usize, usize)] {
        self.lines
            .get_or_init(|| line_starts(self.raw).zip(line_starts(self.folded)).collect())
    }

    /// The first line after the properties.
    fn properties_end(&self) -> usize {
        if self.raw.lines().next().is_none_or(|line| line.trim() != "---") {
            return 0;
        }
        let end = self.raw.lines().skip(1).position(|line| matches!(line.trim(), "---" | "..."));
        end.map_or(0, |end| end + 2)
    }

    fn slice(&self, from: usize, to: usize) -> (&'a str, &'a str) {
        let lines = self.lines();
        let end = (self.raw.len(), self.folded.len());
        let (start, end) = (lines[from], lines.get(to).copied().unwrap_or(end));
        (&self.raw[start.0..end.0], &self.folded[start.1..end.1])
    }

    fn line(&self, number: usize) -> &'a str {
        self.slice(number, number + 1).0.trim_end_matches(['\n', '\r'])
    }

    fn text<'b>(&self, area: Area<'b>) -> (&'b str, &'b str)
    where
        'a: 'b,
    {
        match area {
            Area::Note | Area::Content => (self.raw, self.folded),
            Area::Lines(from, to) => self.slice(from, to),
            Area::Other(raw, folded) => (raw, folded),
        }
    }

    /// The parts of an area, as line ranges.
    fn parts(&self, unit: Unit, area: Area<'_>) -> Vec<(usize, usize)> {
        let (from, to) = match area {
            Area::Note | Area::Content => (0, self.lines().len()),
            Area::Lines(from, to) => (from, to),
            Area::Other(..) => return Vec::new(),
        };
        let is_task = |line: usize, wanted: fn(char) -> bool| {
            task_state(self.line(line)).is_some_and(wanted)
        };
        let single = |wanted: &dyn Fn(usize) -> bool| {
            (from..to).filter(|line| wanted(*line)).map(|line| (line, line + 1)).collect()
        };
        match unit {
            Unit::Line => single(&|_| true),
            Unit::Task => single(&|line| is_task(line, |_| true)),
            Unit::TaskTodo => single(&|line| is_task(line, |mark| mark == ' ')),
            Unit::TaskDone => single(&|line| is_task(line, |mark| matches!(mark, 'x' | 'X'))),
            Unit::Block | Unit::Section => {
                let mut parts = Vec::new();
                let mut start = None;
                for line in from..to {
                    let text = self.line(line);
                    let is_gap = unit == Unit::Block && text.trim().is_empty();
                    if (is_gap || unit == Unit::Section && is_heading(text))
                        && let Some(start) = start.take()
                    {
                        parts.push((start, line));
                    }
                    if !is_gap {
                        start.get_or_insert(line);
                    }
                }
                parts.extend(start.map(|start| (start, to)));
                parts
            }
        }
    }

    fn matches(&self, node: &Node, area: Area<'_>) -> bool {
        match node {
            Node::Text { raw, folded, is_exact } => {
                let has = |(text, plain): (&str, &str)| {
                    if *is_exact { text.contains(raw.as_str()) } else { plain.contains(folded.as_str()) }
                };
                has(self.text(area))
                    || matches!(area, Area::Note) && has((self.name.0, self.name.1.as_str()))
            }
            Node::Pattern(pattern) => {
                pattern.is_match(self.text(area).0)
                    || matches!(area, Area::Note) && pattern.is_match(self.name.0)
            }
            Node::All(nodes) => nodes.iter().all(|node| self.matches(node, area)),
            Node::Any(nodes) => nodes.iter().any(|node| self.matches(node, area)),
            Node::Not(node) => !self.matches(node, area),
            Node::File(node) => self.matches(node, Area::Other(self.name.0, &self.name.1)),
            Node::Path(node) => self.matches(node, Area::Other(self.path.0, &self.path.1)),
            Node::Content(node) => {
                let area = if matches!(area, Area::Note) { Area::Content } else { area };
                self.matches(node, area)
            }
            Node::Tag(tag) => {
                if !self.folded.contains(tag.as_str()) {
                    return false;
                }
                let is_match = |found: &String| {
                    found.strip_prefix(tag.as_str()).is_some_and(|rest| {
                        rest.is_empty() || rest.starts_with('/')
                    })
                };
                match area {
                    Area::Lines(..) => {
                        graph::extract_tags(self.text(area).0).iter().map(|t| fold(t)).any(|t| is_match(&t))
                    }
                    _ => self
                        .tags
                        .get_or_init(|| graph::extract_tags(self.raw).iter().map(|t| fold(t)).collect())
                        .iter()
                        .any(is_match),
                }
            }
            Node::Within(unit, node) => self
                .parts(*unit, area)
                .into_iter()
                .any(|(from, to)| self.matches(node, Area::Lines(from, to))),
            Node::Property { name, value } => {
                let properties = self.properties.get_or_init(|| {
                    let properties = frontmatter::parse_frontmatter(self.raw).0;
                    let properties = properties.map(|p| p.properties()).unwrap_or_default();
                    properties.into_iter().map(|(name, value)| (fold(&name), value)).collect()
                });
                properties.iter().filter(|(found, _)| found == name).any(|(_, found)| {
                    let number = || found.trim().parse::<f64>().ok();
                    match value {
                        PropertyTest::Exists => true,
                        PropertyTest::Empty => found.is_empty() || found == "[]",
                        PropertyTest::Below(limit) => number().is_some_and(|n| n < *limit),
                        PropertyTest::Above(limit) => number().is_some_and(|n| n > *limit),
                        PropertyTest::Matches(node) => {
                            self.matches(node, Area::Other(found, &fold(found)))
                        }
                    }
                })
            }
        }
    }

    /// Lines of the text that made `node` true.
    fn found_lines(&self, node: &Node, area: Area<'_>, out: &mut Vec<usize>) {
        let base = match area {
            Area::Note | Area::Content => 0,
            Area::Lines(from, _) => from,
            Area::Other(..) => return,
        };
        let (raw, folded) = self.text(area);
        let lines = self.lines();
        let start = lines[base];
        // The line of a byte in the folded or in the original text.
        let line_of = |at: usize, is_folded: bool| {
            let at = at + if is_folded { start.1 } else { start.0 };
            lines.partition_point(|line| (if is_folded { line.1 } else { line.0 }) <= at) - 1
        };
        match node {
            Node::Text { raw: text, is_exact: true, .. } => {
                out.extend(raw.match_indices(text.as_str()).map(|(i, _)| line_of(i, false)));
            }
            Node::Text { folded: text, .. } if !text.is_empty() => {
                out.extend(folded.match_indices(text.as_str()).map(|(i, _)| line_of(i, true)));
            }
            Node::Text { .. } => {
                if let Area::Lines(from, _) = area {
                    out.push(from);
                }
            }
            Node::Pattern(pattern) => {
                out.extend(pattern.find_iter(raw).map(|found| line_of(found.start(), false)));
            }
            Node::Tag(tag) => {
                let tag = format!("#{tag}");
                out.extend(folded.match_indices(&tag).map(|(i, _)| line_of(i, true)));
            }
            Node::All(nodes) | Node::Any(nodes) => {
                nodes.iter().for_each(|node| self.found_lines(node, area, out));
            }
            Node::Content(node) => self.found_lines(node, area, out),
            Node::Within(unit, node) => {
                for (from, to) in self.parts(*unit, area) {
                    let part = Area::Lines(from, to);
                    if self.matches(node, part) {
                        self.found_lines(node, part, out);
                    }
                }
            }
            Node::Not(_) | Node::File(_) | Node::Path(_) | Node::Property { .. } => {}
        }
    }
}

/// The parts of a query that can be marked in a line.
fn marked_nodes<'q>(node: &'q Node, out: &mut Vec<&'q Node>) {
    match node {
        Node::Text { .. } | Node::Pattern(_) | Node::Tag(_) => out.push(node),
        Node::All(nodes) | Node::Any(nodes) => nodes.iter().for_each(|node| marked_nodes(node, out)),
        Node::Content(node) | Node::Within(_, node) => marked_nodes(node, out),
        Node::Not(_) | Node::File(_) | Node::Path(_) | Node::Property { .. } => {}
    }
}

/// Bytes of `line` that match one of `nodes`, in order and without overlaps.
fn marks(line: &str, nodes: &[&Node]) -> Vec<Range<usize>> {
    let mut folded = String::with_capacity(line.len());
    // For each byte of the folded line, the character of the line it came from.
    let mut origin: Vec<(usize, usize)> = Vec::with_capacity(line.len());
    for (i, c) in line.char_indices() {
        push_folded(c, &mut folded);
        origin.resize(folded.len(), (i, i + c.len_utf8()));
    }
    let mut found: Vec<Range<usize>> = Vec::new();
    for node in nodes {
        match node {
            Node::Text { raw, is_exact: true, .. } if !raw.is_empty() => {
                found.extend(line.match_indices(raw.as_str()).map(|(i, part)| i..i + part.len()));
            }
            Node::Pattern(pattern) => {
                found.extend(pattern.find_iter(line).map(|m| m.range()).filter(|m| !m.is_empty()));
            }
            Node::Text { folded: text, .. } | Node::Tag(text) if !text.is_empty() => {
                let is_tag = matches!(node, Node::Tag(_));
                let text = if is_tag { format!("#{text}") } else { text.clone() };
                found.extend(
                    folded
                        .match_indices(&text)
                        .map(|(i, part)| origin[i].0..origin[i + part.len() - 1].1),
                );
            }
            _ => {}
        }
    }
    found.sort_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(found.len());
    for range in found {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// A line as it is shown: without indent, and cut to the part around the first match.
fn shown_line(number: usize, line: &str, nodes: &[&Node]) -> HitLine {
    let line = line.trim();
    let marks = marks(line, nodes);
    let first = marks.first().map_or(0, |mark| mark.start);
    let mut start = 0;
    if line[..first].chars().count() > CHARS_BEFORE {
        start = line[..first].char_indices().rev().nth(CHARS_BEFORE - 1).map_or(0, |(i, _)| i);
        // Not in the middle of a word.
        start += line[start..first].find(' ').map_or(0, |space| space + 1);
    }
    let end = line[start..].char_indices().nth(LINE_CHARS).map_or(line.len(), |(i, _)| start + i);
    let before = if start > 0 { "…" } else { "" };
    let after = if end < line.len() { "…" } else { "" };
    let shift = |at: usize| at.clamp(start, end) - start + before.len();
    HitLine {
        number,
        text: format!("{before}{}{after}", &line[start..end]),
        marks: marks
            .into_iter()
            .filter(|mark| mark.start < end && mark.end > start)
            .map(|mark| shift(mark.start)..shift(mark.end))
            .collect(),
    }
}

/// How well a note fits: its name counts most, then headings, then the number of lines.
fn score(doc: &Doc<'_>, title: &str, nodes: &[&Node], lines: &[usize]) -> usize {
    let title = fold(title);
    let texts: Vec<&str> = nodes
        .iter()
        .filter_map(|node| match node {
            Node::Text { folded, .. } | Node::Tag(folded) => Some(folded.as_str()),
            _ => None,
        })
        .collect();
    let in_title: usize = texts
        .iter()
        .map(|text| match title.find(text) {
            Some(0) if title.len() == text.len() => 200,
            Some(0) => 60,
            Some(_) => 40,
            None => 0,
        })
        .sum();
    let is_whole_title = texts.len() > 1 && title == texts.join(" ");
    let headings = lines.iter().take(200).filter(|line| is_heading(doc.line(**line))).count();
    // Lines with several of the words are worth more than the words spread over the note.
    let together = lines
        .iter()
        .take(200)
        .filter(|line| {
            let line = doc.slice(**line, **line + 1).1;
            texts.len() > 1 && texts.iter().all(|text| line.contains(text))
        })
        .count();
    in_title
        + if is_whole_title { 200 } else { 0 }
        + headings.min(5) * 8
        + together.min(5) * 12
        + lines.len().min(20)
}

fn search_text(query: &Query, nodes: &[&Node], path: PathBuf, shown: &str, raw: &str, folded: &str) -> Option<Hit> {
    let doc = Doc::new(shown, raw, folded);
    if !doc.matches(&query.0, Area::Note) {
        return None;
    }
    let mut lines = Vec::new();
    doc.found_lines(&query.0, Area::Note, &mut lines);
    lines.sort_unstable();
    lines.dedup();
    // Properties say less than the text, so they come last.
    let start = doc.properties_end();
    lines.sort_by_key(|&line| line < start);
    let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    Some(Hit {
        score: score(&doc, &title, nodes, &lines),
        title,
        line_count: lines.len(),
        lines: lines
            .iter()
            .take(MAX_LINES)
            .map(|&line| shown_line(line, doc.line(line), nodes))
            .collect(),
        modified: None,
        path,
    })
}

/// Searches `notes`. `open` is a note with text that is not saved yet. Returns `None` if
/// `cancel` was set meanwhile.
pub fn run(
    query: &Query,
    vault_root: &Path,
    notes: &[PathBuf],
    open: Option<&(PathBuf, String)>,
    sort: Sort,
    limit: usize,
    cancel: &AtomicBool,
) -> Option<Results> {
    let mut nodes = Vec::new();
    marked_nodes(&query.0, &mut nodes);
    let next = AtomicUsize::new(0);
    let found: Mutex<Vec<Hit>> = Mutex::new(Vec::new());
    let work = || {
        let mut folded = String::new();
        let mut hits = Vec::new();
        while !cancel.load(Ordering::Relaxed) {
            let Some(path) = notes.get(next.fetch_add(1, Ordering::Relaxed)) else {
                break;
            };
            let unsaved = open.filter(|(open, _)| open == path).map(|(_, text)| text.as_str());
            let bytes = match unsaved {
                Some(_) => Vec::new(),
                None => std::fs::read(path).unwrap_or_default(),
            };
            let saved = String::from_utf8_lossy(&bytes);
            let raw = unsaved.unwrap_or(&saved);
            let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
            fold_into(raw, &mut folded);
            let shown = path.strip_prefix(vault_root).unwrap_or(path);
            let shown = shown.to_string_lossy().replace('\\', "/");
            if let Some(mut hit) = search_text(query, &nodes, path.clone(), &shown, raw, &folded) {
                if sort == Sort::Recent {
                    hit.modified = std::fs::metadata(path).and_then(|data| data.modified()).ok();
                }
                hits.push(hit);
            }
        }
        if let Ok(mut found) = found.lock() {
            found.append(&mut hits);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..THREADS.min(notes.len()) {
            scope.spawn(work);
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let mut hits = found.into_inner().unwrap_or_default();
    let by_name = |a: &Hit, b: &Hit| {
        fold(&a.title).cmp(&fold(&b.title)).then_with(|| a.path.cmp(&b.path))
    };
    match sort {
        Sort::Relevance => hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| by_name(a, b))),
        Sort::Name => hits.sort_by(by_name),
        Sort::Recent => hits.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| by_name(a, b))),
    }
    let total = hits.len();
    hits.truncate(limit);
    hits.shrink_to_fit();
    Some(Results { hits, total })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: [(&str, &str); 5] = [
        (
            "work/plan.md",
            "# Plan\nThe quarterly budget meeting\nsecond line apples #work/now\n\n- [ ] call Dana\n- [x] email Bo\n",
        ),
        ("home/cook.md", "Budgeting for apples and café\n\nmeeting budget\n"),
        (
            "home/run.md",
            "---\nstatus: Draft\ntags: [Sport]\nkm: 5\nempty:\n---\n## Runner\nnothing here\n## Food\napples\n",
        ),
        ("Budget.md", "Only the name fits, not the text.\n"),
        ("Über Größe.md", "ÀÉÎ x́ straße\r\nzweite Zeile\r\n"),
    ];

    /// Names of the notes that match, in order of their name.
    fn found(query: &str) -> Vec<&'static str> {
        let query = Query::parse(query).expect("valid").expect("something to find");
        let mut nodes = Vec::new();
        marked_nodes(&query.0, &mut nodes);
        NOTES
            .iter()
            .filter(|(path, text)| {
                search_text(&query, &nodes, PathBuf::from(path), path, text, &fold(text)).is_some()
            })
            .map(|(path, _)| path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md"))
            .collect()
    }

    fn lines(query: &str, text: &str) -> Vec<usize> {
        let query = Query::parse(query).expect("valid").expect("query");
        let mut nodes = Vec::new();
        marked_nodes(&query.0, &mut nodes);
        search_text(&query, &nodes, PathBuf::from("n.md"), "n.md", text, &fold(text))
            .map(|hit| hit.lines.iter().map(|line| line.number).collect())
            .unwrap_or_default()
    }

    #[test]
    fn words_phrases_and_logic() {
        assert_eq!(found("budget"), ["plan", "cook", "Budget"]);
        assert_eq!(found("udge"), ["plan", "cook", "Budget"], "parts of words");
        assert_eq!(found("budget apples"), ["plan", "cook"], "all words");
        assert_eq!(found("\"budget meeting\""), ["plan"]);
        assert_eq!(found("\"budget meet"), ["plan"], "still typing");
        assert_eq!(found("apples -budget"), ["run"]);
        assert_eq!(found("quarterly OR runner"), ["plan", "run"]);
        assert_eq!(found("apples (quarterly OR runner)"), ["plan", "run"]);
        assert_eq!(found("apples -(quarterly OR runner)"), ["cook"]);
        assert_eq!(found("apples -\"budget meeting\" budget"), ["cook"]);
        assert!(found("budget runner").is_empty());
    }

    #[test]
    fn accents_and_case_do_not_matter_unless_asked() {
        assert_eq!(found("cafe"), ["cook"]);
        assert_eq!(found("CAFÉ"), ["cook"]);
        assert_eq!(found("uber"), ["Über Größe"]);
        assert_eq!(found("aei x"), ["Über Größe"]);
        assert_eq!(found("match-case:Budget"), ["cook", "Budget"]);
        assert_eq!(found("match-case:(The ignore-case:APPLES)"), ["plan"]);
    }

    #[test]
    fn filters_look_in_the_right_place() {
        assert_eq!(found("path:home"), ["cook", "run"]);
        assert_eq!(found("path:home/r"), ["run"]);
        assert_eq!(found("file:budget"), ["Budget"]);
        assert_eq!(found("file:.md budget -apples"), ["Budget"]);
        assert_eq!(found("content:budget"), ["plan", "cook"]);
        assert_eq!(found("tag:#work"), ["plan"], "also tags below it");
        assert_eq!(found("tag:work/now"), ["plan"]);
        assert_eq!(found("tag:sport"), ["run"], "tags from properties");
        assert_eq!(found("tag:(sport OR #work)"), ["plan", "run"]);
        assert!(found("tag:wor").is_empty());
        assert_eq!(found("line:(second apples)"), ["plan"]);
        assert!(found("line:(quarterly apples)").is_empty());
        assert_eq!(found("block:(quarterly apples)"), ["plan"]);
        assert!(found("block:(budgeting meeting)").is_empty());
        assert_eq!(found("section:(food apples)"), ["run"]);
        assert!(found("section:(runner apples)").is_empty());
        assert_eq!(found("task:dana"), ["plan"]);
        assert_eq!(found("task:(dana OR bo)"), ["plan"]);
        assert!(found("task-done:dana").is_empty());
        assert_eq!(found("task-todo:dana"), ["plan"]);
        assert_eq!(found("task-todo:\"\""), ["plan"]);
        assert_eq!(found("/budg\\w+ing/"), ["cook"]);
        assert_eq!(found("path:/^work/"), ["plan"]);
    }

    #[test]
    fn properties_can_be_tested() {
        assert_eq!(found("[status]"), ["run"]);
        assert_eq!(found("[status:draft]"), ["run"]);
        assert_eq!(found("[Status:(done OR draft)]"), ["run"]);
        assert_eq!(found("[status:done OR draft]"), ["run"]);
        assert!(found("[status:done]").is_empty());
        assert_eq!(found("[km:<6]"), ["run"]);
        assert!(found("[km:>5]").is_empty());
        assert_eq!(found("[empty:null]"), ["run"]);
        assert!(found("[status:null]").is_empty());
    }

    #[test]
    fn odd_queries_are_text_or_a_clear_message() {
        for unfinished in ["", "  ", "tag:", "path: ", "\"", "()", "-()", "(", "\"\"", "OR", "a:b OR".trim_start_matches("a:b ")] {
            assert!(Query::parse(unfinished).expect("valid").is_none(), "{unfinished:?}");
        }
        for text in ["---", ":", "a:b", ")", "[", "[]", "[[Note", "/", "/x", "a)b", "-", "OR2", "🎉", "x\\"] {
            assert!(Query::parse(text).expect("valid").is_some(), "{text:?}");
        }
        assert_eq!(lines("f(x)", "a\nf(x)\n"), [1]);
        assert_eq!(lines("[[Note", "[[Note]]\n"), [0]);
        assert!(Query::parse("/(/").expect_err("bad pattern").contains("not a valid pattern"));
        assert!(Query::parse(&"(".repeat(5000)).is_err());
        assert!(Query::parse(&"-a".repeat(5000)).is_ok());
    }

    #[test]
    fn matching_lines_are_the_ones_that_count() {
        let text = "one two\n\none\ntwo one\n- [ ] one\n";
        assert_eq!(lines("one", text), [0, 2, 3, 4]);
        assert_eq!(lines("line:(one two)", text), [0, 3]);
        assert_eq!(lines("one -three", text), [0, 2, 3, 4]);
        assert_eq!(lines("task:one", text), [4]);
        assert_eq!(lines("task:\"\"", text), [4]);
        assert_eq!(lines("one\\s*$", text), Vec::<usize>::new());
        assert_eq!(lines("/^one$/", text), [2]);
        assert_eq!(lines("tag:a", "x\n#a/b and #a\n"), [1]);
        assert_eq!(lines("one", "---\nt: one\n---\none\n---\none\n"), [3, 5, 1], "properties last");
    }

    #[test]
    fn lines_show_the_match_and_mark_it() {
        let show = |query: &str, line: &str| {
            let query = Query::parse(query).expect("valid").expect("query");
            let mut nodes = Vec::new();
            marked_nodes(&query.0, &mut nodes);
            let shown = shown_line(0, line, &nodes);
            let marked: Vec<String> =
                shown.marks.iter().map(|mark| shown.text[mark.clone()].to_string()).collect();
            (shown.text, marked)
        };
        assert_eq!(show("cafe", "  Das Café, CAFÉ! "), ("Das Café, CAFÉ!".into(), vec!["Café".into(), "CAFE".into()]));
        assert_eq!(show("ab bc", "abc x"), ("abc x".into(), vec!["abc".into()]));
        assert_eq!(show("path:x", "abc"), ("abc".into(), vec![]));
        let long = format!("{}needle {}", "wörd ".repeat(100), "tail ".repeat(100));
        let (text, marked) = show("needle", &long);
        assert_eq!(marked, ["needle"]);
        assert!(text.starts_with("…wörd") && text.ends_with('…') && text.chars().count() < 130, "{text}");
    }

    #[test]
    fn notes_are_read_ranked_and_limited() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let mut notes = Vec::new();
        for (path, text) in NOTES {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(&path, text).expect("note");
            notes.push(path);
        }
        notes.push(root.join("gone.md"));
        let go = |query: &str, open: Option<&(PathBuf, String)>, sort, limit| {
            let query = Query::parse(query).expect("valid").expect("query");
            run(&query, root, &notes, open, sort, limit, &AtomicBool::new(false)).expect("not cancelled")
        };
        let titles = |results: &Results| -> Vec<String> {
            results.hits.iter().map(|hit| hit.title.clone()).collect()
        };
        let all = go("budget", None, Sort::Relevance, 9);
        assert_eq!(titles(&all), ["Budget", "cook", "plan"]);
        assert_eq!(all.hits[1].line_count, 2);
        let named = go("budget", None, Sort::Name, 2);
        assert_eq!((titles(&named), named.total), (vec!["Budget".to_string(), "cook".into()], 3));
        assert_eq!(go("budget", None, Sort::Recent, 9).total, 3);

        let unsaved = (notes[2].clone(), "a new budget".to_string());
        assert_eq!(go("budget", Some(&unsaved), Sort::Name, 9).total, 4);
        let query = Query::parse("budget").expect("valid").expect("query");
        assert!(run(&query, root, &notes, None, Sort::Name, 9, &AtomicBool::new(true)).is_none());
        let any = Query::any_word("quarterly, zweite?").expect("words");
        let any = run(&any, root, &notes, None, Sort::Name, 9, &AtomicBool::new(false));
        assert_eq!(any.map(|results| results.total), Some(2));
    }
}
