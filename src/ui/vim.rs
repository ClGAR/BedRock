//! Vim keys for source mode: the commands people use all the time, not all of Vim. Works on the
//! text and the place of the cursor in it, so it knows nothing of the editor.

use std::ops::Range;

use iced::keyboard::{Key, key::Named};
use iced::widget::text_editor::{Action, Binding, Cursor, Edit, KeyPress, Position, Status};
use iced::Task;

use super::note_text::NoteText;
use super::{App, Message};

const ESCAPE: char = '\u{1b}';
const REDO: char = '\u{12}';
/// More repeats than this are a mistake.
const MOST: usize = 9999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    /// With whole lines or not.
    Visual(bool),
}

#[derive(Default)]
pub struct Vim {
    pub mode: Mode,
    /// Keys of a command that is not complete yet.
    keys: String,
    /// What was deleted or copied last, and whether it was whole lines.
    kept: (String, bool),
    /// Where the selection starts.
    anchor: usize,
}

/// What a key does with the text.
#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Go(usize),
    /// New text for a part, and the cursor after it.
    Change(Range<usize>, String, usize),
    Undo,
    Redo,
    Find,
}

/// How far an operator reaches with a motion.
#[derive(Clone, Copy, PartialEq)]
enum Reach {
    Before,
    With,
    Lines,
}

fn next(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

fn before(text: &str, at: usize) -> usize {
    text[..at].chars().next_back().map_or(0, |c| at - c.len_utf8())
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |end| end + 1)
}

/// The end of the line, before the characters that end it.
fn line_end(text: &str, at: usize) -> usize {
    let end = text[at..].find('\n').map_or(text.len(), |end| at + end);
    if end > line_start(text, at) && text[..end].ends_with('\r') { end - 1 } else { end }
}

/// The start of the next line, or the end of the text.
fn next_line(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |end| at + end + 1)
}

fn first_word(text: &str, at: usize) -> usize {
    let (start, end) = (line_start(text, at), line_end(text, at));
    text[start..end].find(|c: char| !c.is_whitespace()).map_or(start, |c| start + c)
}

/// The start of a line, counted from 1.
fn line_number(text: &str, number: usize) -> usize {
    let mut at = 0;
    for _ in 1..number {
        let below = next_line(text, at);
        if below >= text.len() {
            break;
        }
        at = below;
    }
    at
}

fn kind(c: char) -> u8 {
    if c.is_whitespace() { 0 } else if c.is_alphanumeric() || c == '_' { 1 } else { 2 }
}

fn kind_at(text: &str, at: usize) -> Option<u8> {
    text[at..].chars().next().map(kind)
}

fn skip(text: &str, mut at: usize, wanted: u8) -> usize {
    while kind_at(text, at) == Some(wanted) {
        at = next(text, at);
    }
    at
}

fn word_right(text: &str, at: usize) -> usize {
    let after = match kind_at(text, at) {
        Some(0) | None => at,
        Some(own) => skip(text, at, own),
    };
    skip(text, after, 0)
}

fn word_left(text: &str, mut at: usize) -> usize {
    let kind_before = |at: usize| text[..at].chars().next_back().map(kind);
    while kind_before(at) == Some(0) {
        at = before(text, at);
    }
    let own = kind_before(at);
    while own.is_some() && kind_before(at) == own {
        at = before(text, at);
    }
    at
}

/// The last letter of the word.
fn word_end(text: &str, at: usize) -> usize {
    let start = skip(text, next(text, at), 0);
    match kind_at(text, start) {
        Some(own) => before(text, skip(text, start, own)),
        None => at,
    }
}

/// The same column some lines up or down.
fn vertical(text: &str, at: usize, count: usize, is_down: bool) -> usize {
    let column = text[line_start(text, at)..at].chars().count();
    let mut start = line_start(text, at);
    for _ in 0..count {
        start = match is_down {
            true if text[start..].contains('\n') => next_line(text, start),
            false if start > 0 => line_start(text, start - 1),
            _ => break,
        };
    }
    let end = line_end(text, start);
    text[start..end].char_indices().nth(column).map_or(end, |(i, _)| start + i)
}

/// An empty line above or below.
fn paragraph(text: &str, at: usize, is_down: bool) -> usize {
    let is_empty = |start: usize| line_end(text, start) == start;
    let mut start = line_start(text, at);
    loop {
        if is_down {
            let below = next_line(text, start);
            if below >= text.len() {
                return text.len();
            }
            start = below;
        } else if start == 0 {
            return 0;
        } else {
            start = line_start(text, start - 1);
        }
        if is_empty(start) {
            return start;
        }
    }
}

/// Where a motion leads. `keys` is the whole motion, like `w`, `gg` or `f,`.
fn motion(text: &str, at: usize, keys: &str, count: Option<usize>) -> Option<(usize, Reach)> {
    let times = count.unwrap_or(1);
    let repeat = |step: fn(&str, usize) -> usize| (0..times).fold(at, |at, _| step(text, at));
    let (start, end) = (line_start(text, at), line_end(text, at));
    let mut letters = keys.chars();
    let found = match (letters.next()?, letters.next()) {
        ('h', None) => (repeat(before).max(start), Reach::Before),
        ('l' | ' ', None) => (repeat(next).min(end), Reach::Before),
        ('j', None) => (vertical(text, at, times, true), Reach::Lines),
        ('k', None) => (vertical(text, at, times, false), Reach::Lines),
        ('w', None) => (repeat(word_right), Reach::Before),
        ('b', None) => (repeat(word_left), Reach::Before),
        ('e', None) => (repeat(word_end), Reach::With),
        ('0', None) => (start, Reach::Before),
        ('^', None) => (first_word(text, at), Reach::Before),
        ('$', None) => (end, Reach::Before),
        ('G', None) => (line_number(text, count.unwrap_or(usize::MAX)), Reach::Lines),
        ('g', Some('g')) => (line_number(text, times), Reach::Lines),
        ('{', None) => (paragraph(text, at, false), Reach::Before),
        ('}', None) => (paragraph(text, at, true), Reach::Before),
        (find @ ('f' | 't'), Some(wanted)) => {
            let from = next(text, at).min(end);
            let (i, _) = text[from..end].match_indices(wanted).nth(times - 1)?;
            (if find == 'f' { from + i } else { before(text, from + i) }, Reach::With)
        }
        (find @ ('F' | 'T'), Some(wanted)) => {
            let (i, _) = text[start..at].rmatch_indices(wanted).nth(times - 1)?;
            (if find == 'F' { start + i } else { next(text, start + i) }, Reach::Before)
        }
        _ => return None,
    };
    Some(found)
}

/// The part `iw`, `a"` or `i(` means.
fn part(text: &str, at: usize, is_around: bool, what: char) -> Option<Range<usize>> {
    let (start, end) = (line_start(text, at), line_end(text, at));
    if what == 'w' {
        let own = kind_at(text, at).filter(|_| at < end)?;
        let from = text[start..at].char_indices().rev().take_while(|(_, c)| kind(*c) == own).last().map_or(at, |(i, _)| start + i);
        let to = skip(text, at, own).min(end);
        return Some(from..if is_around { skip(text, to, 0).min(end) } else { to });
    }
    let (open, close) = match what {
        '(' | ')' | 'b' => ('(', ')'),
        '[' | ']' => ('[', ']'),
        '{' | '}' | 'B' => ('{', '}'),
        '<' | '>' => ('<', '>'),
        '"' | '\'' | '`' | '*' => (what, what),
        _ => return None,
    };
    let (from, to) = if open == close {
        // Pairs are counted from the start of the line.
        let marks: Vec<usize> = text[start..end].match_indices(open).map(|(i, _)| start + i).collect();
        marks.chunks_exact(2).map(|pair| (pair[0], pair[1])).find(|(_, to)| at <= *to)?
    } else {
        let mut depth = 0;
        let from = text[..next(text, at)].char_indices().rev().find(|(i, c)| {
            depth += i32::from(*c == close && *i != at) - i32::from(*c == open);
            depth < 0
        })?.0;
        let mut depth = 0;
        let to = text[from..].char_indices().find(|(_, c)| {
            depth += i32::from(*c == open) - i32::from(*c == close);
            depth == 0
        })?.0;
        (from, from + to)
    };
    Some(if is_around { from..next(text, to) } else { next(text, from)..to })
}

/// Whole lines from one place to another, with the end of the last one.
fn lines(text: &str, a: usize, b: usize) -> Range<usize> {
    line_start(text, a.min(b))..next_line(text, a.max(b))
}

/// Splits `3d` or `12` into the number and what follows.
fn counted(keys: &str) -> (Option<usize>, &str) {
    // A zero alone is the start of the line.
    let digits = if keys.starts_with('0') { 0 } else { keys.bytes().take_while(u8::is_ascii_digit).count() };
    (keys[..digits].parse().ok().map(|count: usize| count.min(MOST)), &keys[digits..])
}

/// Whether more keys can make a command of these.
fn is_unfinished(keys: &str) -> bool {
    let (_, keys) = counted(keys);
    let keys = keys.strip_prefix(['d', 'c', 'y', '>', '<']).unwrap_or(keys);
    let (_, keys) = counted(keys);
    keys.is_empty() || matches!(keys, "g" | "f" | "t" | "F" | "T" | "r" | "i" | "a")
}

impl Vim {
    /// Another note starts in normal mode. What was copied is kept.
    pub fn rest(&mut self) {
        self.mode = Mode::Normal;
        self.keys.clear();
    }

    /// Applies `d`, `c`, `y`, `>` or `<` to a part.
    fn operate(&mut self, text: &str, at: usize, operator: char, range: Range<usize>, is_lines: bool) -> Step {
        let old = &text[range.clone()];
        self.mode = Mode::Normal;
        if matches!(operator, '>' | '<') {
            let range = lines(text, range.start, if range.end > range.start { before(text, range.end) } else { range.end });
            let old = &text[range.clone()];
            let shift = |line: &str| match operator {
                '>' if !line.trim().is_empty() => format!("\t{line}"),
                '>' => line.to_string(),
                _ => line.strip_prefix('\t').or_else(|| line.strip_prefix("    ")).unwrap_or(line.trim_start_matches(' ')).to_string(),
            };
            let new: String = old.split_inclusive('\n').map(shift).collect();
            return Step::Change(range.clone(), new, range.start);
        }
        self.kept = (old.to_string(), is_lines);
        match operator {
            'y' => Step::Go(if is_lines { at.min(range.end) } else { range.start }),
            'c' => {
                self.mode = Mode::Insert;
                // The line itself stays, only its text goes.
                let end = if is_lines { line_end(text, before(text, range.end).max(range.start)) } else { range.end };
                Step::Change(range.start..end.max(range.start), String::new(), range.start)
            }
            _ => {
                // The last line takes the end of the line above with it.
                let is_last = is_lines && range.end == text.len() && !old.ends_with('\n') && range.start > 0;
                let start = if is_last { line_end(text, range.start - 1) } else { range.start };
                let cursor = if is_last { line_start(text, start) } else { start };
                Step::Change(start..range.end, String::new(), cursor)
            }
        }
    }

    fn put(&self, text: &str, at: usize, is_after: bool, count: usize) -> Step {
        let (kept, is_lines) = &self.kept;
        let mut new = kept.repeat(count);
        if !is_lines {
            let place = if is_after { next(text, at).min(line_end(text, at)) } else { at };
            let end = place + new.len();
            return Step::Change(place..place, new, end.saturating_sub(1).max(place));
        }
        let place = if is_after { next_line(text, at) } else { line_start(text, at) };
        if !new.ends_with('\n') {
            new.push('\n');
        }
        if is_after && place == text.len() && !text.ends_with('\n') {
            // Below a last line without an end.
            let new = format!("\n{}", new.trim_end_matches('\n'));
            return Step::Change(place..place, new, place + 1);
        }
        Step::Change(place..place, new, place)
    }

    fn insert_at(&mut self, at: usize) -> Step {
        self.mode = Mode::Insert;
        Step::Go(at)
    }

    /// One key outside of insert mode.
    fn press(&mut self, text: &str, at: usize, key: char) -> Step {
        if key == ESCAPE {
            self.keys.clear();
            let was_insert = self.mode == Mode::Insert;
            self.mode = Mode::Normal;
            return Step::Go(if was_insert { before(text, at).max(line_start(text, at)) } else { at });
        }
        self.keys.push(key);
        let keys = std::mem::take(&mut self.keys);
        let is_visual = matches!(self.mode, Mode::Visual(_));
        // In a selection `d` needs no motion, but `iw` still has two letters.
        let is_operator = is_visual && matches!(key, 'd' | 'c' | 'y' | '>' | '<') && counted(&keys).1.len() == 1;
        if !is_operator && is_unfinished(&keys) && !(!is_visual && matches!(counted(&keys).1, "i" | "a")) {
            self.keys = keys;
            return Step::Wait;
        }
        let (count, command) = counted(&keys);
        if let Mode::Visual(is_lines) = self.mode {
            return self.press_visual(text, at, command, count, is_lines);
        }
        if let Some(operator) = command.chars().next().filter(|c| "dcy><".contains(*c)) {
            let (inner, rest) = counted(&command[1..]);
            let count = match (count, inner) {
                (None, None) => None,
                (a, b) => Some((a.unwrap_or(1) * b.unwrap_or(1)).min(MOST)),
            };
            return self.press_operator(text, at, operator, rest, count);
        }
        if let Some((to, _)) = motion(text, at, command, count) {
            return Step::Go(to);
        }
        let times = count.unwrap_or(1);
        let (start, end) = (line_start(text, at), line_end(text, at));
        let right = (0..times).fold(at, |at, _| next(text, at)).min(end);
        match command {
            "i" => self.insert_at(at),
            "a" => self.insert_at(next(text, at).min(end)),
            "I" => self.insert_at(first_word(text, at)),
            "A" => self.insert_at(end),
            "o" => {
                self.mode = Mode::Insert;
                Step::Change(end..end, "\n".into(), end + 1)
            }
            "O" => {
                self.mode = Mode::Insert;
                Step::Change(start..start, "\n".into(), start)
            }
            "x" => self.operate(text, at, 'd', at..right, false),
            "X" => self.operate(text, at, 'd', (0..times).fold(at, |at, _| before(text, at)).max(start)..at, false),
            "s" => self.operate(text, at, 'c', at..right, false),
            "S" => self.press_operator(text, at, 'c', "c", count),
            "D" => self.operate(text, at, 'd', at..end, false),
            "C" => self.operate(text, at, 'c', at..end, false),
            "Y" => self.press_operator(text, at, 'y', "y", count),
            "p" => self.put(text, at, true, times),
            "P" => self.put(text, at, false, times),
            "J" if next_line(text, at) < text.len() => {
                let below = next_line(text, at);
                let from = first_word(text, below);
                Step::Change(end..from, if line_end(text, below) > from { " ".into() } else { String::new() }, end)
            }
            "~" if at < end => {
                let c = text[at..].chars().next().unwrap_or(' ');
                let new: String = if c.is_uppercase() { c.to_lowercase().collect() } else { c.to_uppercase().collect() };
                let after = at + new.len();
                Step::Change(at..next(text, at), new, after)
            }
            "u" => Step::Undo,
            "\u{12}" => Step::Redo,
            "/" => Step::Find,
            "v" | "V" => {
                self.mode = Mode::Visual(command == "V");
                self.anchor = at;
                Step::Go(at)
            }
            _ => match command.strip_prefix('r').and_then(|new| new.chars().next()) {
                Some(new) if at < end => Step::Change(at..next(text, at), new.to_string(), at),
                _ => Step::Go(at),
            },
        }
    }

    fn press_operator(&mut self, text: &str, at: usize, operator: char, rest: &str, count: Option<usize>) -> Step {
        let mut letters = rest.chars();
        let first = letters.next();
        if first == Some(operator) {
            let last = vertical(text, at, count.unwrap_or(1) - 1, true);
            return self.operate(text, at, operator, lines(text, at, last), true);
        }
        if let (Some(place @ ('i' | 'a')), Some(what)) = (first, letters.next()) {
            return match part(text, at, place == 'a', what) {
                Some(range) => self.operate(text, at, operator, range, false),
                None => Step::Go(at),
            };
        }
        // `cw` leaves the space after the word, like in Vim.
        let rest = if operator == 'c' && rest == "w" && kind_at(text, at) != Some(0) { "e" } else { rest };
        let single = rest == "e" && operator == 'c' && kind_at(text, next(text, at)) != kind_at(text, at) && count.is_none();
        let Some((to, reach)) = (if single { Some((at, Reach::With)) } else { motion(text, at, rest, count) }) else {
            return Step::Go(at);
        };
        match reach {
            Reach::Lines => self.operate(text, at, operator, lines(text, at, to), true),
            Reach::With => self.operate(text, at, operator, at..next(text, to), false),
            // The last word of a line does not take the next line with it.
            Reach::Before if rest == "w" && to > line_end(text, at) && count.is_none() => {
                self.operate(text, at, operator, at..line_end(text, at), false)
            }
            Reach::Before => self.operate(text, at, operator, at.min(to)..at.max(to), false),
        }
    }

    /// The selected part of the text.
    fn selected(&self, text: &str, at: usize, is_lines: bool) -> Range<usize> {
        let anchor = self.anchor.min(text.len());
        if is_lines { lines(text, anchor, at) } else { anchor.min(at)..next(text, anchor.max(at)) }
    }

    fn press_visual(&mut self, text: &str, at: usize, command: &str, count: Option<usize>, is_lines: bool) -> Step {
        let range = self.selected(text, at, is_lines);
        let mut letters = command.chars();
        match (letters.next(), letters.next()) {
            (Some(operator @ ('d' | 'c' | 'y' | '>' | '<')), None) => self.operate(text, at, operator, range, is_lines),
            (Some('x'), None) => self.operate(text, at, 'd', range, is_lines),
            (Some('s'), None) => self.operate(text, at, 'c', range, is_lines),
            (Some('p'), None) => {
                self.mode = Mode::Normal;
                let new = self.kept.0.clone();
                Step::Change(range.clone(), new, range.start)
            }
            (Some(key @ ('v' | 'V')), None) => {
                self.mode = if is_lines == (key == 'V') { Mode::Normal } else { Mode::Visual(key == 'V') };
                Step::Go(at)
            }
            (Some('o'), None) => Step::Go(std::mem::replace(&mut self.anchor, at).min(text.len())),
            (Some(place @ ('i' | 'a')), Some(what)) => match part(text, at, place == 'a', what) {
                Some(range) if !range.is_empty() => {
                    self.anchor = range.start;
                    Step::Go(before(text, range.end))
                }
                _ => Step::Go(at),
            },
            _ => Step::Go(motion(text, at, command, count).map_or(at, |(to, _)| to)),
        }
    }
}

/// Place in the text of a place in the editor.
fn offset(text: &str, at: Position) -> usize {
    let start = line_number(text, at.line + 1);
    let mut place = (start + at.column).min(line_end(text, start));
    while !text.is_char_boundary(place) {
        place -= 1;
    }
    place
}

fn position(text: &str, at: usize) -> Position {
    Position { line: text[..at].matches('\n').count(), column: at - line_start(text, at) }
}

/// Moves the cursor. Outside of insert mode it covers the letter it stands on.
fn show(vim: &Vim, note: &mut NoteText, at: usize) {
    let text = note.text();
    let at = at.min(text.len());
    let cursor = match vim.mode {
        Mode::Insert => Cursor { position: position(&text, at), selection: None },
        Mode::Normal => {
            let end = line_end(&text, at);
            // On the last letter, not behind it.
            let at = if at >= end && at > line_start(&text, at) { before(&text, end) } else { at };
            let after = next(&text, at).min(end.max(at));
            Cursor { position: position(&text, at), selection: (after > at).then(|| position(&text, after)) }
        }
        Mode::Visual(is_lines) => {
            let range = vim.selected(&text, at, is_lines);
            // The cursor stays on its side, so that the next key starts from there.
            if is_lines || at >= vim.anchor {
                Cursor { position: position(&text, at), selection: Some(position(&text, range.start)) }
            } else {
                Cursor { position: position(&text, at), selection: Some(position(&text, range.end)) }
            }
        }
    };
    note.move_to(cursor);
}

/// The keys of the source editor.
pub fn binding(mode: Mode, press: KeyPress) -> Option<Binding<Message>> {
    if !matches!(press.status, Status::Focused { .. }) {
        return None;
    }
    let send = |key| Some(Binding::Custom(Message::Vim(key)));
    if press.key == Key::Named(Named::Escape) {
        return send(ESCAPE);
    }
    if mode == Mode::Insert {
        return Binding::from_key_press(press);
    }
    // AltGr counts as Ctrl and Alt, and writes characters like { on many keyboards.
    if press.modifiers.control() && !press.modifiers.alt() {
        return if press.key.to_latin(press.physical_key) == Some('r') { send(REDO) } else { Binding::from_key_press(press) };
    }
    match press.key {
        Key::Named(Named::ArrowLeft | Named::Backspace) => send('h'),
        Key::Named(Named::ArrowRight) => send('l'),
        Key::Named(Named::ArrowUp) => send('k'),
        Key::Named(Named::ArrowDown | Named::Enter) => send('j'),
        Key::Named(Named::Home) => send('0'),
        Key::Named(Named::End) => send('$'),
        Key::Named(Named::Delete) => send('x'),
        Key::Named(Named::Space) => send(' '),
        Key::Named(Named::PageUp | Named::PageDown) => Binding::from_key_press(press),
        _ => press.text.and_then(|typed| typed.chars().find(|c| !c.is_control())).and_then(send),
    }
}

/// Name of the mode for the bar at the bottom.
pub fn label(app: &App) -> Option<&'static str> {
    let is_shown = app.options.vim_keys && app.raw_mode && app.mode == super::ViewMode::Note && app.selected_note.is_some();
    is_shown.then_some(match app.extra.vim.mode {
        Mode::Normal => "NORMAL",
        Mode::Insert => "INSERT",
        Mode::Visual(false) => "VISUAL",
        Mode::Visual(true) => "VISUAL LINE",
    })
}

pub fn update(app: &mut App, key: char) -> Task<Message> {
    app.editor.show_editor(true);
    let text = app.editor.text();
    let Some(cursor) = app.editor.editor().map(|editor| editor.cursor()) else {
        return Task::none();
    };
    let at = offset(&text, cursor.position);
    let mut vim = std::mem::take(&mut app.extra.vim);
    let step = vim.press(&text, at, key);
    let mut task = Task::none();
    match step {
        Step::Wait => {}
        Step::Go(to) => show(&vim, &mut app.editor, to),
        Step::Change(range, new, cursor) => {
            if text[range.clone()] != *new {
                app.history.push(text.clone());
                app.last_typing_snapshot_at = Some(std::time::Instant::now());
                let selection = (!range.is_empty()).then(|| position(&text, range.end));
                app.editor.move_to(Cursor { position: position(&text, range.start), selection });
                let edit = if new.is_empty() { Edit::Delete } else { Edit::Paste(std::sync::Arc::new(new)) };
                app.editor.perform(Action::Edit(edit));
                super::mark_dirty(app);
            }
            show(&vim, &mut app.editor, cursor);
        }
        Step::Undo | Step::Redo => {
            let message = if step == Step::Undo { Message::Undo } else { Message::Redo };
            task = super::update(app, message);
            app.editor.show_editor(true);
            // Back to where the text is different.
            let new = app.editor.text();
            let same = text.char_indices().zip(new.chars()).find(|((_, a), b)| a != b).map_or(text.len().min(new.len()), |((i, _), _)| i);
            show(&vim, &mut app.editor, same);
        }
        Step::Find => task = super::update(app, Message::OpenFindReplace),
    }
    app.extra.vim = vim;
    task
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    /// Types keys with the cursor at `|` and returns the text with the cursor again.
    fn typed(start: &str, keys: &str) -> String {
        let at = start.find('|').expect("cursor");
        let mut text = start.replacen('|', "", 1);
        let (mut vim, mut at) = (Vim::default(), at);
        for key in keys.chars() {
            if vim.mode == Mode::Insert && key != ESCAPE {
                text.insert(at, key);
                at += key.len_utf8();
                continue;
            }
            match vim.press(&text, at, key) {
                Step::Go(to) => at = to,
                Step::Change(range, new, to) => {
                    text.replace_range(range, &new);
                    at = to;
                }
                _ => {}
            }
        }
        text.insert(at, '|');
        text
    }

    #[test]
    fn the_cursor_moves() {
        for (start, keys, end) in [
            ("|one two\nthree", "w", "one |two\nthree"),
            ("|one two\nthree", "2w", "one two\n|three"),
            ("one tw|o", "b", "one |two"),
            ("|one two", "e", "on|e two"),
            ("one t|wo", "0", "|one two"),
            ("|one", "$", "one|"),
            ("a|bc\nde\nfgh", "2j", "abc\nde\nf|gh"),
            ("a\nb\n|c", "gg", "|a\nb\nc"),
            ("|a\nb\nc", "G", "a\nb\n|c"),
            ("|a\nb\nc", "2G", "a\n|b\nc"),
            ("|a, b, c", "2f,", "a, b|, c"),
            ("é|ü ö", "h", "|éü ö"),
            ("|a\n\nb", "}", "a\n|\nb"),
        ] {
            assert_eq!(typed(start, keys), end, "{start} {keys}");
        }
    }

    #[test]
    fn text_is_deleted_changed_and_put_back() {
        for (start, keys, end) in [
            ("|one two", "dw", "|two"),
            ("one |two\nthree", "dw", "one |\nthree"),
            ("|a b c d", "d2w", "|c d"),
            ("a\n|b\nc", "dd", "a\n|c"),
            ("a\n|b", "dd", "|a"),
            ("|a\nb\nc", "2dd", "|c"),
            ("|a\nb", "ddp", "b\n|a"),
            ("|a\nb", "yyp", "a\n|a\nb"),
            ("one |two three", "cwx\u{1b}", "one |x three"),
            ("|a two", "cwx\u{1b}", "|x two"),
            ("say \"o|ld\" now", "ci\"new\u{1b}", "say \"ne|w\" now"),
            ("f(a, (b|), c)", "di(", "f(a, (|), c)"),
            ("one t|wo x", "daw", "one |x"),
            ("a|b", "x", "a|"),
            ("|ab", "rz", "|zb"),
            ("|ab", "~", "A|b"),
            ("|a\n  b", "J", "a| b"),
            ("a|b\nc", "onew\u{1b}", "ab\nne|w\nc"),
            ("a|b", "Onew\u{1b}", "ne|w\nab"),
            ("ab|c", "Ix\u{1b}", "|xabc"),
            ("|abc def", "vey", "|abc def"),
            ("|abc def", "ved", "| def"),
            ("a\n|b\nc\nd", "Vjd", "a\n|d"),
            ("|a\nb", ">>", "|\ta\nb"),
            ("\t|a\nb", "<<", "|a\nb"),
            ("a|bc\r\nd", "D", "a|\r\nd"),
            ("a|bc\r\nd", "ddP", "|abc\r\nd"),
        ] {
            assert_eq!(typed(start, keys), end, "{start} {keys:?}");
        }
        // Keys without a meaning change nothing.
        for keys in ["dz", "Zq", "9999999999x", "\u{1b}\u{1b}", "d\u{1b}w", "ci(", "p"] {
            let _ = typed("a|é\n\n", keys);
        }
        assert_eq!(typed("|a b", "d\u{1b}w"), "a |b");
    }

    #[test]
    fn the_editor_follows_and_undo_brings_text_back() {
        let mut app = test_app("one two\nthree\n");
        app.selected_note = Some("x.md".into());
        app.raw_mode = true;
        app.options.vim_keys = true;
        let press = |app: &mut App, keys: &str| {
            for key in keys.chars() {
                let _ = super::super::update(app, Message::Vim(key));
            }
        };
        press(&mut app, "ggwdw");
        assert_eq!((app.editor.as_str(), label(&app)), ("one \nthree\n", Some("NORMAL")));
        assert!(app.is_dirty);
        press(&mut app, "u");
        assert_eq!(app.editor.as_str(), "one two\nthree\n");
        press(&mut app, "\u{12}ggdG");
        assert_eq!(app.editor.as_str().trim(), "");
        press(&mut app, "uggVjy");
        assert_eq!(app.extra.vim.kept, ("one \nthree\n".to_string(), true));
        press(&mut app, "i");
        assert_eq!(label(&app), Some("INSERT"));
    }

    #[test]
    fn an_old_selection_never_takes_text_away() {
        let mut app = test_app("# Rome\nFood.\n\n## Food\npasta\npizza\n");
        app.selected_note = Some("x.md".into());
        app.raw_mode = true;
        app.options.vim_keys = true;
        for key in "ggwdwjVj\u{1b}Go".chars() {
            let _ = super::super::update(&mut app, Message::Vim(key));
        }
        assert_eq!(app.editor.as_str(), "# \nFood.\n\n## Food\npasta\npizza\n\n");
    }
}
