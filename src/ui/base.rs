//! `.base` files: tables of notes with filters, sorting and formulas.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

use super::data::{self, Value};
use super::theme::{self, PaletteTokens};
use super::{Message, viewer};
use crate::{graph, search, templates, vault};

// ---- Formulas

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Value(Value),
    Name(String),
    Get(Box<Expr>, String),
    /// A function, or one of a value in front of a dot.
    Call(Option<Box<Expr>>, String, Vec<Expr>),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
}

const MAX_DEPTH: usize = 40;

/// Reads formulas like `file.hasTag("a") && note.price * 2 > 10`.
struct Parser<'a> {
    rest: &'a str,
    depth: usize,
}

/// Signs from weak to strong.
const LEVELS: [&[&str]; 5] = [&["||"], &["&&"], &["==", "!=", ">=", "<=", ">", "<"], &["+", "-"], &["*", "/", "%"]];

impl Parser<'_> {
    fn take(&mut self, start: &str) -> bool {
        self.rest = self.rest.trim_start();
        let rest = self.rest.strip_prefix(start);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn level(&mut self, level: usize) -> Option<Expr> {
        let Some(signs) = LEVELS.get(level) else {
            return self.single();
        };
        let mut left = self.level(level + 1)?;
        while let Some(sign) = signs.iter().find(|sign| self.take(sign)) {
            left = Expr::Binary(sign, Box::new(left), Box::new(self.level(level + 1)?));
        }
        Some(left)
    }

    fn single(&mut self) -> Option<Expr> {
        self.depth += 1;
        let expr = if self.depth > MAX_DEPTH { None } else { self.single_inner() };
        self.depth -= 1;
        expr
    }

    fn single_inner(&mut self) -> Option<Expr> {
        if self.take("!") {
            return Some(Expr::Not(Box::new(self.single()?)));
        }
        if self.take("-") {
            return Some(Expr::Minus(Box::new(self.single()?)));
        }
        let mut expr = if self.take("(") {
            let inside = self.level(0)?;
            self.take(")").then_some(inside)?
        } else if self.take("[") {
            Expr::Call(None, "list".into(), self.arguments("]")?)
        } else if let Some(quote) = self.rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            let end = self.rest[1..].find(quote)? + 1;
            let value = self.rest[1..end].to_string();
            self.rest = &self.rest[end + 1..];
            Expr::Value(Value::Text(value))
        } else {
            let word = self.word()?;
            match word.as_str() {
                "true" => Expr::Value(Value::Bool(true)),
                "false" => Expr::Value(Value::Bool(false)),
                "null" => Expr::Value(Value::Null),
                _ => match word.parse::<f64>() {
                    Ok(number) => Expr::Value(Value::Number(number)),
                    Err(_) if self.rest.starts_with('(') => {
                        self.take("(");
                        Expr::Call(None, word, self.arguments(")")?)
                    }
                    Err(_) => Expr::Name(word),
                },
            }
        };
        loop {
            if self.rest.starts_with('.') {
                self.take(".");
                let name = self.word()?;
                expr = if self.rest.starts_with('(') {
                    self.take("(");
                    Expr::Call(Some(Box::new(expr)), name, self.arguments(")")?)
                } else {
                    Expr::Get(Box::new(expr), name)
                };
            } else if self.rest.starts_with('[') {
                self.take("[");
                let Expr::Value(Value::Text(name)) = self.level(0)? else {
                    return None;
                };
                self.take("]").then_some(())?;
                expr = Expr::Get(Box::new(expr), name);
            } else {
                return Some(expr);
            }
        }
    }

    fn arguments(&mut self, end: &str) -> Option<Vec<Expr>> {
        let mut arguments = Vec::new();
        while !self.take(end) {
            if !arguments.is_empty() && !self.take(",") {
                return None;
            }
            arguments.push(self.level(0)?);
        }
        Some(arguments)
    }

    fn word(&mut self) -> Option<String> {
        self.rest = self.rest.trim_start();
        let is_number = self.rest.starts_with(|c: char| c.is_ascii_digit());
        let end = self
            .rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || is_number && c == '.'))
            .unwrap_or(self.rest.len());
        let word = self.rest[..end].to_string();
        self.rest = &self.rest[end..];
        (!word.is_empty()).then_some(word)
    }
}

fn parse_formula(source: &str) -> Option<Expr> {
    let mut parser = Parser { rest: source, depth: 0 };
    let expr = parser.level(0)?;
    parser.rest.trim().is_empty().then_some(expr)
}

// ---- Notes

#[derive(Debug, Clone, Default)]
pub struct Note {
    pub path: PathBuf,
    /// Relative to the vault, with `/`.
    place: String,
    tags: Vec<String>,
    links: Vec<String>,
    properties: Value,
    modified: i64,
    created: i64,
    size: u64,
}

impl Note {
    fn read(root: &Path, path: &Path) -> Option<Self> {
        let content = vault::read_note(path).ok()?;
        let file = std::fs::metadata(path).ok()?;
        let seconds = |time: std::io::Result<std::time::SystemTime>| {
            time.ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| time.as_secs() as i64)
        };
        let properties = content
            .strip_prefix("---")
            .and_then(|rest| Some(&rest[..rest.find("\n---")?]))
            .map_or(Value::Map(Vec::new()), data::parse_yaml);
        Some(Self {
            place: path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/"),
            path: path.to_path_buf(),
            tags: graph::extract_tags(&content).into_iter().map(|tag| tag.to_lowercase()).collect(),
            links: graph::link_targets(&content).map(str::to_lowercase).collect(),
            properties,
            modified: seconds(file.modified()),
            created: seconds(file.created()),
            size: file.len(),
        })
    }

    fn name(&self) -> String {
        super::note_title(&self.path)
    }

    fn folder(&self) -> &str {
        self.place.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    fn file(&self, field: &str) -> Value {
        let list = |items: &[String]| Value::List(items.iter().cloned().map(Value::Text).collect());
        match field {
            "name" | "basename" | "file" => Value::Text(self.name()),
            "path" => Value::Text(self.place.clone()),
            "folder" => Value::Text(self.folder().to_string()),
            "ext" => Value::Text("md".into()),
            "size" => Value::Number(self.size as f64),
            "mtime" => Value::Time(self.modified),
            "ctime" => Value::Time(self.created),
            "tags" => list(&self.tags),
            "links" => list(&self.links),
            _ => Value::Null,
        }
    }
}

/// Reads all notes for a table. Takes a moment in a large vault.
pub fn read_notes(root: &Path, notes: &[PathBuf]) -> Vec<Note> {
    let workers = std::thread::available_parallelism().map_or(2, |count| count.get().clamp(1, 6));
    let size = notes.len().div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        let parts: Vec<_> = notes
            .chunks(size)
            .map(|part| scope.spawn(move || part.iter().filter_map(|path| Note::read(root, path)).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|part| part.join().unwrap_or_default()).collect()
    })
}

// ---- Values

fn is_true(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(on) => *on,
        Value::Number(number) => *number != 0.0,
        Value::Text(text) => !text.is_empty(),
        Value::Time(_) => true,
        Value::List(items) => !items.is_empty(),
        Value::Map(entries) => !entries.is_empty(),
    }
}

/// A date like `2026-12-31` or `2026-12-31T10:20` in seconds.
fn parse_time(text: &str) -> Option<i64> {
    let day = templates::day_number(text.get(..10)?)?;
    let clock = text.get(11..).unwrap_or_default();
    let mut parts = clock.split(':').map(|part| part.parse::<i64>().unwrap_or(0));
    let (hours, minutes) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    Some(day * 86_400 + hours * 3600 + minutes * 60)
}

/// `2 days`, `1w` or `3h` in seconds.
fn parse_duration(text: &str) -> Option<i64> {
    let text = text.trim();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let count: i64 = text[..digits].parse().ok()?;
    let unit = text[digits..].trim();
    let seconds = match unit.trim_end_matches('s') {
        "" if unit == "s" => 1,
        "second" => 1,
        "m" | "minute" => 60,
        "h" | "hour" => 3600,
        "d" | "day" => 86_400,
        "w" | "week" => 604_800,
        "M" | "month" => 2_592_000,
        "y" | "year" => 31_536_000,
        _ => return None,
    };
    count.checked_mul(seconds)
}

pub fn show(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(on) => (if *on { "yes" } else { "no" }).to_string(),
        Value::Number(number) => ((number * 100.0).round() / 100.0).to_string(),
        Value::Text(text) => text.trim_start_matches("[[").trim_end_matches("]]").to_string(),
        Value::Time(time) => {
            let (year, month, day) = templates::date_of_day(time.div_euclid(86_400));
            format!("{year:04}-{month:02}-{day:02}")
        }
        Value::List(items) => items.iter().map(show).collect::<Vec<_>>().join(", "),
        Value::Map(entries) => format!("{} properties", entries.len()),
    }
}

fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
        (Value::Time(a), Value::Time(b)) => a.cmp(b),
        (Value::Time(a), Value::Text(b)) => parse_time(b).map_or(Ordering::Less, |b| a.cmp(&b)),
        (Value::Text(a), Value::Time(b)) => parse_time(a).map_or(Ordering::Less, |a| a.cmp(b)),
        (Value::Text(a), Value::Number(b)) => a.parse::<f64>().map_or(Ordering::Greater, |a| a.total_cmp(b)),
        (Value::Number(a), Value::Text(b)) => b.parse::<f64>().map_or(Ordering::Less, |b| a.total_cmp(&b)),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        _ => search::fold(&show(a)).cmp(&search::fold(&show(b))),
    }
}

/// What a formula can use: a note and the other formulas of the file.
struct Scope<'a> {
    note: &'a Note,
    formulas: &'a [(String, Option<Expr>)],
    now: i64,
}

impl Scope<'_> {
    fn property(&self, name: &str) -> Value {
        let value = self.note.properties.get(name).or_else(|| match &self.note.properties {
            Value::Map(entries) => {
                entries.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, value)| value)
            }
            _ => None,
        });
        value.cloned().unwrap_or_default()
    }

    fn eval(&self, expr: &Expr, depth: usize) -> Value {
        if depth > MAX_DEPTH {
            return Value::Null;
        }
        let eval = |expr: &Expr| self.eval(expr, depth + 1);
        match expr {
            Expr::Value(value) => value.clone(),
            Expr::Name(name) if name == "file" => self.note.file("name"),
            Expr::Name(name) => self.property(name),
            Expr::Get(from, name) => match &**from {
                Expr::Name(root) if root == "file" => self.note.file(name),
                Expr::Name(root) if root == "note" => self.property(name),
                Expr::Name(root) if root == "formula" => {
                    let formula = self.formulas.iter().find(|(known, _)| known == name);
                    formula.and_then(|(_, formula)| formula.as_ref()).map(eval).unwrap_or_default()
                }
                from => {
                    let value = eval(from);
                    match (name.as_str(), &value) {
                        ("length", Value::Text(text)) => Value::Number(text.chars().count() as f64),
                        ("length", Value::List(items)) => Value::Number(items.len() as f64),
                        ("year", Value::Time(time)) => {
                            Value::Number(templates::date_of_day(time.div_euclid(86_400)).0 as f64)
                        }
                        _ => value.get(name).cloned().unwrap_or_default(),
                    }
                }
            },
            Expr::Not(inner) => Value::Bool(!is_true(&eval(inner))),
            Expr::Minus(inner) => match eval(inner) {
                Value::Number(number) => Value::Number(-number),
                _ => Value::Null,
            },
            Expr::Binary("&&", a, b) => Value::Bool(is_true(&eval(a)) && is_true(&eval(b))),
            Expr::Binary("||", a, b) => Value::Bool(is_true(&eval(a)) || is_true(&eval(b))),
            Expr::Binary(sign, a, b) => binary(sign, eval(a), eval(b)),
            Expr::Call(None, name, arguments) => {
                let mut values = arguments.iter().map(eval);
                let first = values.next().unwrap_or_default();
                match name.as_str() {
                    "now" => Value::Time(self.now),
                    "today" => Value::Time(self.now.div_euclid(86_400) * 86_400),
                    "date" => match &first {
                        Value::Text(text) => parse_time(text).map_or(Value::Null, Value::Time),
                        _ => first,
                    },
                    "number" => match &first {
                        Value::Text(text) => text.trim().parse().map_or(Value::Null, Value::Number),
                        _ => first,
                    },
                    "link" => first,
                    "list" => Value::List(if arguments.is_empty() { Vec::new() } else { [first].into_iter().chain(values).collect() }),
                    "if" => {
                        let (yes, no) = (values.next().unwrap_or_default(), values.next().unwrap_or_default());
                        if is_true(&first) { yes } else { no }
                    }
                    "max" | "min" => {
                        let wanted = if name == "max" { Ordering::Greater } else { Ordering::Less };
                        values.fold(first, |best, next| if compare(&next, &best) == wanted { next } else { best })
                    }
                    _ => Value::Null,
                }
            }
            Expr::Call(Some(from), name, arguments) => {
                let arguments: Vec<Value> = arguments.iter().map(eval).collect();
                if matches!(&**from, Expr::Name(root) if root == "file")
                    && let Some(value) = self.file_call(name, &arguments)
                {
                    return value;
                }
                method(&eval(from), name, &arguments)
            }
        }
    }

    fn file_call(&self, name: &str, arguments: &[Value]) -> Option<Value> {
        let texts = arguments.iter().map(|value| show(value).trim_start_matches('#').to_lowercase());
        let is_any = |check: &dyn Fn(&str) -> bool| Some(Value::Bool(texts.clone().any(|text| check(&text))));
        match name {
            "hasTag" => is_any(&|tag| {
                self.note.tags.iter().any(|own| own == tag || own.strip_prefix(tag).is_some_and(|rest| rest.starts_with('/')))
            }),
            "inFolder" => is_any(&|folder| {
                let (own, folder) = (self.note.folder().to_lowercase(), folder.trim_matches('/'));
                folder.is_empty() || own == folder || own.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
            }),
            "hasLink" => is_any(&|link| {
                let name = |path: &str| path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_string();
                self.note.links.iter().any(|own| name(own) == name(link))
            }),
            "hasProperty" => {
                let name = arguments.first().map(show).unwrap_or_default();
                Some(Value::Bool(self.note.properties.get(&name).is_some()))
            }
            _ => None,
        }
    }
}

fn binary(sign: &str, a: Value, b: Value) -> Value {
    let is_same = || compare(&a, &b) == Ordering::Equal && (a == Value::Null) == (b == Value::Null);
    match sign {
        "==" => return Value::Bool(is_same()),
        "!=" => return Value::Bool(!is_same()),
        // Notes without the property are never larger or smaller.
        ">" | "<" | ">=" | "<=" if a == Value::Null || b == Value::Null => return Value::Bool(false),
        ">" => return Value::Bool(compare(&a, &b) == Ordering::Greater),
        "<" => return Value::Bool(compare(&a, &b) == Ordering::Less),
        ">=" => return Value::Bool(compare(&a, &b) != Ordering::Less),
        "<=" => return Value::Bool(compare(&a, &b) != Ordering::Greater),
        _ => {}
    }
    match (sign, &a, &b) {
        (_, Value::Number(a), Value::Number(b)) => {
            let result = match sign {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" => a / b,
                _ => a % b,
            };
            if result.is_finite() { Value::Number(result) } else { Value::Null }
        }
        ("-", Value::Time(a), Value::Time(b)) => Value::Number((a - b) as f64 * 1000.0),
        ("+" | "-", Value::Time(time), Value::Text(text)) => match parse_duration(text) {
            Some(length) => Value::Time(if sign == "+" { time.saturating_add(length) } else { time.saturating_sub(length) }),
            None => Value::Null,
        },
        ("+", Value::Null, Value::Null) => Value::Null,
        ("+", ..) => Value::Text(show(&a) + &show(&b)),
        _ => Value::Null,
    }
}

fn method(from: &Value, name: &str, arguments: &[Value]) -> Value {
    let first = arguments.first().cloned().unwrap_or_default();
    let has = |wanted: &Value| match from {
        Value::List(items) => items.iter().any(|item| compare(item, wanted) == Ordering::Equal),
        Value::Null => false,
        other => search::fold(&show(other)).contains(&search::fold(&show(wanted))),
    };
    let shown = || search::fold(&show(from));
    match name {
        "contains" => Value::Bool(has(&first)),
        "containsAny" => Value::Bool(arguments.iter().any(has)),
        "containsAll" => Value::Bool(arguments.iter().all(has)),
        "startsWith" => Value::Bool(shown().starts_with(&search::fold(&show(&first)))),
        "endsWith" => Value::Bool(shown().ends_with(&search::fold(&show(&first)))),
        "isEmpty" => Value::Bool(!matches!(from, Value::Bool(_) | Value::Number(_)) && !is_true(from)),
        "isTruthy" => Value::Bool(is_true(from)),
        "lower" => Value::Text(show(from).to_lowercase()),
        "upper" => Value::Text(show(from).to_uppercase()),
        "title" | "toString" | "format" | "relative" => Value::Text(show(from)),
        "trim" => Value::Text(show(from).trim().to_string()),
        "join" => match from {
            Value::List(items) => Value::Text(items.iter().map(show).collect::<Vec<_>>().join(&show(&first))),
            _ => from.clone(),
        },
        "round" | "toFixed" | "abs" | "ceil" | "floor" => match from {
            Value::Number(number) => {
                let digits = if let Value::Number(digits) = first { digits.clamp(0.0, 9.0) as i32 } else { 0 };
                let step = 10_f64.powi(digits);
                Value::Number(match name {
                    "abs" => number.abs(),
                    "ceil" => number.ceil(),
                    "floor" => number.floor(),
                    _ => (number * step).round() / step,
                })
            }
            _ => Value::Null,
        },
        _ => Value::Null,
    }
}

// ---- Files

#[derive(Debug, Clone)]
enum Filter {
    Formula(Expr),
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Vec<Filter>),
}

impl Filter {
    fn read(value: &Value, problems: &mut Vec<String>) -> Option<Self> {
        match value {
            Value::Text(source) => {
                let formula = parse_formula(source);
                if formula.is_none() {
                    problems.push(format!("This filter is not understood: {source}"));
                }
                formula.map(Self::Formula)
            }
            Value::Map(entries) => {
                let (kind, inner) = entries.first()?;
                let inner = match inner {
                    Value::List(items) => items.iter().filter_map(|item| Self::read(item, problems)).collect(),
                    other => Self::read(other, problems).into_iter().collect(),
                };
                match kind.as_str() {
                    "and" => Some(Self::And(inner)),
                    "or" => Some(Self::Or(inner)),
                    "not" => Some(Self::Not(inner)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn fits(&self, scope: &Scope<'_>) -> bool {
        match self {
            Self::Formula(formula) => is_true(&scope.eval(formula, 0)),
            Self::And(all) => all.iter().all(|filter| filter.fits(scope)),
            Self::Or(any) => any.is_empty() || any.iter().any(|filter| filter.fits(scope)),
            Self::Not(none) => !none.iter().any(|filter| filter.fits(scope)),
        }
    }
}

struct View {
    name: String,
    filter: Option<Filter>,
    columns: Vec<String>,
    /// Column and whether the largest comes first.
    sort: Vec<(String, bool)>,
    limit: usize,
}

pub struct Table {
    views: Vec<View>,
    filter: Option<Filter>,
    formulas: Vec<(String, Option<Expr>)>,
    names: Vec<(String, String)>,
    pub problems: Vec<String>,
}

/// Rows of a view, ready to be shown.
pub struct Rows {
    pub titles: Vec<String>,
    pub rows: Vec<(PathBuf, Vec<String>)>,
    /// How many notes fit, before the limit.
    pub count: usize,
}

impl Table {
    pub fn read(source: &str) -> Self {
        let value = data::parse_yaml(source);
        let mut problems = Vec::new();
        let map = |key: &str| match value.get(key) {
            Some(Value::Map(entries)) => entries.clone(),
            _ => Vec::new(),
        };
        let formulas = map("formulas")
            .into_iter()
            .map(|(name, source)| {
                let formula = parse_formula(&show(&source));
                if formula.is_none() {
                    problems.push(format!("This formula is not understood: {name}"));
                }
                (name, formula)
            })
            .collect();
        let mut views: Vec<View> = Vec::new();
        for view in value.list("views") {
            let name = if view.text("name").is_empty() { "Table" } else { view.text("name") };
            let sort = view.list("sort").iter().map(|sort| {
                let column = if sort.text("property").is_empty() { sort.text("column") } else { sort.text("property") };
                (column.to_string(), sort.text("direction").eq_ignore_ascii_case("desc"))
            });
            views.push(View {
                name: name.to_string(),
                filter: view.get("filters").and_then(|filter| Filter::read(filter, &mut problems)),
                columns: view.list("order").iter().map(show).collect(),
                sort: sort.collect(),
                limit: view.number("limit").max(0.0) as usize,
            });
        }
        if views.is_empty() {
            views.push(View { name: "Table".into(), filter: None, columns: Vec::new(), sort: Vec::new(), limit: 0 });
        }
        let names = map("properties").into_iter().map(|(id, look)| (id, look.text("displayName").to_string()));
        Self {
            filter: value.get("filters").and_then(|filter| Filter::read(filter, &mut problems)),
            views,
            formulas,
            names: names.filter(|(_, name)| !name.is_empty()).collect(),
            problems,
        }
    }

    /// `sort` is a column chosen by a click.
    pub fn rows(&self, notes: &[Note], view: usize, sort: Option<(usize, bool)>) -> Rows {
        let view = &self.views[view.min(self.views.len() - 1)];
        let columns = if view.columns.is_empty() { vec!["file.name".to_string()] } else { view.columns.clone() };
        let formula = |id: &str| parse_formula(id).unwrap_or_else(|| Expr::Name(id.to_string()));
        // Names of properties can have spaces and signs, so they are not read as formulas.
        let column = |id: &str| match id.split_once('.') {
            Some((root @ ("file" | "note" | "formula"), name)) => {
                Expr::Get(Box::new(Expr::Name(root.to_string())), name.to_string())
            }
            _ => Expr::Get(Box::new(Expr::Name("note".into())), id.to_string()),
        };
        let shown: Vec<Expr> = columns.iter().map(|id| column(id)).collect();
        let sorts: Vec<(Expr, bool)> = match sort.and_then(|(at, is_down)| Some((shown.get(at)?.clone(), is_down))) {
            Some(sort) => vec![sort],
            None => view.sort.iter().map(|(id, is_down)| (formula(id), *is_down)).collect(),
        };
        let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64);
        let mut found: Vec<(Vec<Value>, &Note)> = notes
            .iter()
            .filter_map(|note| {
                let scope = Scope { note, formulas: &self.formulas, now };
                let fits = [&self.filter, &view.filter].into_iter().flatten().all(|filter| filter.fits(&scope));
                fits.then(|| (sorts.iter().map(|(sort, _)| scope.eval(sort, 0)).collect(), note))
            })
            .collect();
        found.sort_by(|(a, _), (b, _)| {
            let one = |i: usize| {
                let order = compare(&a[i], &b[i]);
                // Empty cells come last both ways.
                match (a[i] == Value::Null, b[i] == Value::Null) {
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    _ if sorts[i].1 => order.reverse(),
                    _ => order,
                }
            };
            (0..sorts.len()).map(one).find(|order| *order != Ordering::Equal).unwrap_or(Ordering::Equal)
        });
        let count = found.len();
        if view.limit > 0 {
            found.truncate(view.limit);
        }
        let titles = columns.iter().map(|id| {
            let short = id.split_once('.').map_or(id.as_str(), |(_, name)| name);
            let is_same = |known: &str| known == id || known == short || known.strip_prefix("note.") == Some(id);
            let known = self.names.iter().find(|(known, _)| is_same(known));
            known.map_or_else(|| short.to_string(), |(_, name)| name.clone())
        });
        let rows = found.iter().map(|(_, note)| {
            let scope = Scope { note, formulas: &self.formulas, now };
            (note.path.clone(), shown.iter().map(|column| show(&scope.eval(column, 0))).collect())
        });
        Rows { titles: titles.collect(), rows: rows.collect(), count }
    }

    pub fn view_names(&self) -> impl Iterator<Item = &str> {
        self.views.iter().map(|view| view.name.as_str())
    }
}

/// Rows shown at once. More would make scrolling slow.
const PAGE: usize = 200;

/// What is open in the viewer.
pub struct Open {
    pub table: Table,
    /// `None` while the notes are read.
    pub notes: Option<Vec<Note>>,
    pub view: usize,
    pub sort: Option<(usize, bool)>,
    pub rows: Option<Rows>,
    pub page: usize,
}

impl Open {
    pub fn new(source: &str) -> Self {
        Self { table: Table::read(source), notes: None, view: 0, sort: None, rows: None, page: 0 }
    }

    pub fn refresh(&mut self) {
        self.rows = self.notes.as_ref().map(|notes| self.table.rows(notes, self.view, self.sort));
        self.page = 0;
    }

    pub fn view<'a>(&'a self, p: PaletteTokens) -> Element<'a, Message> {
        let quiet = |content: String| text(content).size(12).color(p.text_quiet);
        let Some(rows) = &self.rows else {
            return container(quiet("Reading notes…".into())).center(Length::Fill).into();
        };
        let send = |event| Message::Viewer(event);
        let tabs = self.table.view_names().enumerate().map(|(i, name)| {
            button(text(name).size(12))
                .padding([4, 10])
                .style(theme::nav_pill_button(i == self.view))
                .on_press(send(viewer::Event::BaseView(i)))
                .into()
        });
        let pages = rows.rows.len().div_ceil(PAGE).max(1);
        let page = self.page.min(pages - 1);
        let step = |label: &'static str, to: Option<usize>| {
            button(text(label).size(12))
                .padding([4, 8])
                .style(theme::ghost_button)
                .on_press_maybe(to.filter(|to| *to < pages).map(|to| send(viewer::Event::BasePage(to))))
        };
        let count = quiet(match rows.count {
            1 => "1 note".into(),
            count => format!("{count} notes"),
        });
        let mut head = row![iced::widget::Row::with_children(tabs).spacing(4), Space::new().width(Length::Fill), count]
            .spacing(8)
            .align_y(Alignment::Center);
        if pages > 1 {
            head = head
                .push(step("‹", page.checked_sub(1)))
                .push(quiet(format!("{} / {pages}", page + 1)))
                .push(step("›", Some(page + 1)));
        }

        let width = |i: usize| Length::FillPortion(if i == 0 { 3 } else { 2 });
        let titles = rows.titles.iter().enumerate().map(|(i, title)| {
            let mark = match self.sort {
                Some((sorted, is_down)) if sorted == i => if is_down { " ↓" } else { " ↑" },
                _ => "",
            };
            button(text(format!("{title}{mark}")).size(12).color(p.text_muted).wrapping(text::Wrapping::None))
                .width(width(i))
                .padding([6, 8])
                .style(theme::ghost_button)
                .on_press(send(viewer::Event::BaseSort(i)))
                .into()
        });
        let line = || container(Space::new()).width(Length::Fill).height(1).style(theme::table_line);
        let mut list = column![iced::widget::Row::with_children(titles), line()];
        for (path, cells) in rows.rows.iter().skip(page * PAGE).take(PAGE) {
            let cells = cells.iter().enumerate().map(|(i, cell)| {
                let color = if i == 0 { p.text_primary } else { p.text_muted };
                container(text(cell.as_str()).size(13).color(color)).width(width(i)).padding([5, 8]).into()
            });
            list = list.push(
                button(iced::widget::Row::with_children(cells))
                    .padding(0)
                    .width(Length::Fill)
                    .style(theme::ghost_button)
                    .on_press(Message::SelectNote(path.clone())),
            );
            list = list.push(line());
        }
        let mut content = column![head].spacing(12);
        for problem in &self.table.problems {
            content = content.push(text(problem.as_str()).size(12).color(p.warning));
        }
        content = content.push(list);
        scrollable(container(content).padding(24).width(Length::Fill))
            .direction(theme::scrollbar()).style(theme::subtle_scrollable)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

/// The text of a new file: all notes, last changed first.
pub const NEW_FILE: &str = "views:\n  - type: table\n    name: All notes\n    order:\n      - file.name\n      - file.folder\n      - file.tags\n      - file.mtime\n    sort:\n      - property: file.mtime\n        direction: DESC\n";

#[cfg(test)]
mod tests {
    use super::*;

    fn note(name: &str, place: &str, yaml: &str) -> Note {
        Note {
            path: PathBuf::from(format!("{name}.md")),
            place: place.to_string(),
            tags: vec!["game/roblox".into()],
            links: vec!["ideas/plan".into()],
            properties: data::parse_yaml(yaml),
            modified: 86_400 * 100,
            created: 0,
            size: 10,
        }
    }

    #[test]
    fn formulas_are_calculated() {
        let note = note("A", "Work/Sub/A.md", "price: 3\nstatus: Done\nlist: [a, b]\nday: 2026-01-02\nMy Name: x\n");
        let formulas = vec![("twice".to_string(), parse_formula("price * 2"))];
        let scope = Scope { note: &note, formulas: &formulas, now: 86_400 * 101 };
        let eval = |source: &str| show(&scope.eval(&parse_formula(source).expect(source), 0));
        for (source, expected) in [
            ("1 + 2 * 3 - -1", "8"),
            ("(1 + 2) * 3 % 5", "4"),
            ("formula.twice >= 6 && status == \"done\"", "yes"),
            ("note[\"My Name\"] + '!'", "x!"),
            ("file.hasTag('game') && !file.hasTag('gam')", "yes"),
            ("file.inFolder('work') && !file.inFolder(\"Wor\")", "yes"),
            ("file.hasLink('Plan')", "yes"),
            ("list.contains('b') && list.length == 2", "yes"),
            ("missing > 1 || missing < 1", "no"),
            ("missing.isEmpty()", "yes"),
            ("if(price > 2, 'big', 'small')", "big"),
            ("file.mtime > now() - '1 week'", "yes"),
            ("file.mtime > now() - \"1d\"", "no"),
            ("day < date('2026-01-03')", "yes"),
            ("date(day) + '1 month'", "2026-02-01"),
            ("price / 0", ""),
            ("(price / 7).round(2)", "0.43"),
            ("[1, 2].contains(2)", "yes"),
        ] {
            assert_eq!(eval(source), expected, "{source}");
        }
        let deep = "(".repeat(10_000);
        for bad in ["", "1 +", "a b", "f(", "'a", "a[1]", &deep] {
            assert_eq!(parse_formula(bad), None, "{bad:.20}");
        }
    }

    #[test]
    fn tables_filter_sort_and_limit() {
        let notes = [
            note("A", "x/A.md", "n: 2\nstatus: open"),
            note("B", "x/B.md", "n: 10\nstatus: open"),
            note("C", "y/C.md", "n: 5\nstatus: open"),
            note("D", "x/D.md", "status: open"),
            note("E", "x/E.md", "n: 1\nstatus: done"),
        ];
        let table = Table::read(
            "filters:\n  and:\n    - file.inFolder(\"x\")\n    - not:\n        - status == \"done\"\nproperties:\n  note.n:\n    displayName: Count\nviews:\n  - type: table\n    name: One\n    order:\n      - file.name\n      - n\n    sort:\n      - property: n\n        direction: DESC\n  - type: table\n    name: Two\n    limit: 1\n    filters: n > 1\n",
        );
        assert!(table.problems.is_empty());
        assert_eq!(table.view_names().collect::<Vec<_>>(), ["One", "Two"]);
        let names = |rows: &Rows| rows.rows.iter().map(|(_, cells)| cells[0].clone()).collect::<Vec<_>>();
        let rows = table.rows(&notes, 0, None);
        assert_eq!((names(&rows), rows.titles), (vec!["B".into(), "A".into(), "D".into()], vec!["name".into(), "Count".into()]));
        assert_eq!(names(&table.rows(&notes, 0, Some((1, false)))), ["A", "B", "D"]);
        let rows = table.rows(&notes, 1, None);
        assert_eq!((rows.rows.len(), rows.count), (1, 2));
        assert_eq!(Table::read("views:\n  - filters: \"a b c\"").problems.len(), 1);
        assert_eq!(Table::read(NEW_FILE).rows(&notes, 0, None).titles.len(), 4);
        let _ = Table::read("").rows(&notes, 9, Some((9, true)));
    }
}
