//! JSON and the part of YAML that properties and `.base` files use.

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    /// Seconds since 1970.
    Time(i64),
    List(Vec<Value>),
    /// In the order of the file.
    Map(Vec<(String, Value)>),
}

/// Values nested deeper than this are refused.
const MAX_DEPTH: usize = 60;

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(entries) => entries.iter().find(|(known, _)| known == key).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn set(&mut self, key: &str, value: Value) {
        if let Value::Map(entries) = self {
            match entries.iter_mut().find(|(known, _)| known == key) {
                Some((_, old)) => *old = value,
                None => entries.push((key.to_string(), value)),
            }
        }
    }

    pub fn text(&self, key: &str) -> &str {
        match self.get(key) {
            Some(Value::Text(text)) => text,
            _ => "",
        }
    }

    pub fn number(&self, key: &str) -> f64 {
        match self.get(key) {
            Some(Value::Number(number)) => *number,
            _ => 0.0,
        }
    }

    pub fn list(&self, key: &str) -> &[Value] {
        match self.get(key) {
            Some(Value::List(items)) => items,
            _ => &[],
        }
    }
}

// ---- JSON

pub fn parse_json(source: &str) -> Option<Value> {
    let mut reader = Json { rest: source.trim_start_matches('\u{FEFF}') };
    let value = reader.value(0)?;
    reader.rest.trim().is_empty().then_some(value)
}

struct Json<'a> {
    rest: &'a str,
}

impl Json<'_> {
    fn take(&mut self, start: &str) -> bool {
        self.rest = self.rest.trim_start();
        let rest = self.rest.strip_prefix(start);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        for (word, value) in [("null", Value::Null), ("true", Value::Bool(true)), ("false", Value::Bool(false))] {
            if self.take(word) {
                return Some(value);
            }
        }
        if self.take("{") {
            let mut entries = Vec::new();
            while !self.take("}") {
                if !entries.is_empty() && !self.take(",") {
                    return None;
                }
                let key = self.string()?;
                if !self.take(":") {
                    return None;
                }
                entries.push((key, self.value(depth + 1)?));
            }
            return Some(Value::Map(entries));
        }
        if self.take("[") {
            let mut items = Vec::new();
            while !self.take("]") {
                if !items.is_empty() && !self.take(",") {
                    return None;
                }
                items.push(self.value(depth + 1)?);
            }
            return Some(Value::List(items));
        }
        if self.rest.starts_with('"') {
            return self.string().map(Value::Text);
        }
        let end = self.rest.find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c))).unwrap_or(self.rest.len());
        let number = self.rest[..end].parse::<f64>().ok().filter(|number| number.is_finite())?;
        self.rest = &self.rest[end..];
        Some(Value::Number(number))
    }

    fn string(&mut self) -> Option<String> {
        if !self.take("\"") {
            return None;
        }
        let mut out = String::new();
        let mut chars = self.rest.char_indices();
        let mut high = None;
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => {
                    self.rest = &self.rest[i + 1..];
                    return Some(out);
                }
                '\\' => {
                    let (at, escape) = chars.next()?;
                    match escape {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'u' => {
                            let code = u32::from_str_radix(self.rest.get(at + 1..at + 5)?, 16).ok()?;
                            chars.nth(3)?;
                            match (high.take(), code) {
                                (_, 0xD800..=0xDBFF) => high = Some(code),
                                (Some(high), 0xDC00..=0xDFFF) => {
                                    let code = 0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00);
                                    out.push(char::from_u32(code)?);
                                }
                                _ => out.push(char::from_u32(code).unwrap_or('\u{FFFD}')),
                            }
                        }
                        other => out.push(other),
                    }
                }
                c => out.push(c),
            }
        }
        None
    }
}

fn write_json_text(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// JSON like Obsidian writes canvas files: lists of the outer map have one entry per line.
pub fn write_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, 0, &mut out);
    out
}

fn write_value(value: &Value, depth: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(on) => out.push_str(if *on { "true" } else { "false" }),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::Time(time) => out.push_str(&time.to_string()),
        Value::Text(text) => write_json_text(text, out),
        Value::List(items) => {
            let is_long = depth == 1 && !items.is_empty();
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i > 0 { "," } else { "" });
                out.push_str(if is_long { "\n\t\t" } else { "" });
                write_value(item, depth + 1, out);
            }
            out.push_str(if is_long { "\n\t]" } else { "]" });
        }
        Value::Map(entries) => {
            let is_long = depth == 0 && !entries.is_empty();
            out.push('{');
            for (i, (key, item)) in entries.iter().enumerate() {
                out.push_str(if i > 0 { "," } else { "" });
                out.push_str(if is_long { "\n\t" } else { "" });
                write_json_text(key, out);
                out.push(':');
                write_value(item, depth + 1, out);
            }
            out.push_str(if is_long { "\n}" } else { "}" });
        }
    }
}

// ---- YAML

/// Maps, lists, `[a, b]`, quoted and plain values, and texts after `|` and `>`.
pub fn parse_yaml(source: &str) -> Value {
    let lines: Vec<(usize, &str)> = source
        .lines()
        .map(|line| (line.len() - line.trim_start().len(), line.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#') && *line != "---")
        .collect();
    let mut at = 0;
    parse_part(&lines, &mut at, 0, 0)
}

/// Splits `key: value`, also with a quoted key.
fn split_key(line: &str) -> Option<(String, &str)> {
    if let Some(quote) = line.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let end = line[1..].find(quote)? + 1;
        let value = line[end + 1..].trim_start().strip_prefix(':')?;
        return Some((line[1..end].to_string(), value.trim()));
    }
    let at = line.find(": ").or_else(|| line.ends_with(':').then(|| line.len() - 1))?;
    let key = line[..at].trim();
    (!key.is_empty() && !key.starts_with(['[', '{']) && !key.contains(['"', '\'', '('])).then(|| (key.to_string(), line[at + 1..].trim()))
}

fn parse_part(lines: &[(usize, &str)], at: &mut usize, indent: usize, depth: usize) -> Value {
    let Some(&(first_indent, first)) = lines.get(*at) else {
        return Value::Null;
    };
    if first_indent < indent || depth > MAX_DEPTH {
        return Value::Null;
    }
    let is_item = |line: &str| line == "-" || line.starts_with("- ");
    if is_item(first) {
        let mut items = Vec::new();
        while let Some(&(own, line)) = lines.get(*at) {
            if own != first_indent || !is_item(line) {
                break;
            }
            let rest = line[1..].trim_start();
            if rest.is_empty() {
                *at += 1;
                items.push(parse_part(lines, at, own + 1, depth + 1));
            } else if is_item(rest) || split_key(rest).is_some() {
                // `- key: value`: a map that starts on the line of the dash.
                let inner = own + line.len() - rest.len();
                let start = *at;
                let end = lines[start + 1..].iter().position(|(i, _)| *i <= own).map_or(lines.len(), |n| start + 1 + n);
                let mut own_lines = lines[start..end].to_vec();
                own_lines[0] = (inner, rest);
                let mut inner_at = 0;
                items.push(parse_part(&own_lines, &mut inner_at, inner, depth + 1));
                *at = end;
            } else {
                *at += 1;
                items.push(parse_scalar(rest));
            }
        }
        return Value::List(items);
    }
    if split_key(first).is_none() {
        *at += 1;
        return parse_scalar(first);
    }
    let mut entries = Vec::new();
    while let Some(&(own, line)) = lines.get(*at) {
        let Some((key, value)) = split_key(line).filter(|_| own == first_indent && !is_item(line)) else {
            break;
        };
        *at += 1;
        let value = if matches!(value, "|" | ">" | "|-" | ">-" | "|+" | ">+") {
            let start = *at;
            while lines.get(*at).is_some_and(|(inner, _)| *inner > own) {
                *at += 1;
            }
            let texts: Vec<&str> = lines[start..*at].iter().map(|(_, line)| *line).collect();
            Value::Text(texts.join(if value.starts_with('|') { "\n" } else { " " }))
        } else if value.is_empty() || value.starts_with('#') {
            // A list may stand as far left as its key.
            let next = lines.get(*at).filter(|(inner, line)| *inner > own || *inner == own && is_item(line));
            match next {
                Some(&(inner, _)) => parse_part(lines, at, inner, depth + 1),
                None => Value::Null,
            }
        } else {
            parse_scalar(value)
        };
        entries.push((key, value));
        // Lines that belong to nothing are skipped.
        while lines.get(*at).is_some_and(|(inner, _)| *inner > own) {
            *at += 1;
        }
    }
    Value::Map(entries)
}

fn parse_scalar(raw: &str) -> Value {
    let raw = raw.trim();
    if let Some(inside) = raw.strip_prefix('"').and_then(|text| text.strip_suffix('"')) {
        return parse_json(raw).unwrap_or_else(|| Value::Text(inside.to_string()));
    }
    if let Some(inside) = raw.strip_prefix('\'').and_then(|text| text.strip_suffix('\'')) {
        return Value::Text(inside.replace("''", "'"));
    }
    if let Some(inside) = raw.strip_prefix('[').and_then(|text| text.strip_suffix(']'))
        && !raw.starts_with("[[")
    {
        let items = split_outside_quotes(inside);
        return Value::List(items.into_iter().filter(|item| !item.is_empty()).map(parse_scalar).collect());
    }
    let raw = raw.split(" #").next().unwrap_or(raw).trim();
    match raw {
        "" | "~" | "null" => Value::Null,
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => match raw.parse::<f64>() {
            Ok(number) if number.is_finite() && !raw.starts_with('+') => Value::Number(number),
            _ => Value::Text(raw.to_string()),
        },
    }
}

fn split_outside_quotes(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut quote) = (0, None);
    for (i, c) in text.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == ',' => {
                parts.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_read_and_written_the_same() {
        let source = "{\n\t\"nodes\":[\n\t\t{\"id\":\"a\",\"x\":-10,\"w\":1.5,\"text\":\"A \\\"b\\\"\\nü\"},\n\t\t{\"id\":\"b\",\"list\":[1,true,null]}\n\t],\n\t\"edges\":[]\n}";
        let value = parse_json(source).expect("json");
        assert_eq!(write_json(&value), source);
        assert_eq!(value.list("nodes")[0].text("text"), "A \"b\"\nü");
        assert_eq!(value.list("nodes")[0].number("x"), -10.0);
        assert_eq!(parse_json("\"\\ud83d\\ude80\\u00e9\""), Some(Value::Text("🚀é".into())));
        let deep = "[".repeat(100_000);
        for bad in ["", "{", "[1", "[1 2]", "{\"a\"}", "nul", "\"a", "\"\\u12", "1 2", &deep] {
            assert_eq!(parse_json(bad), None);
        }
    }

    #[test]
    fn yaml_of_bases_is_read() {
        let value = parse_yaml(
            "filters:\n  and:\n    - file.hasTag(\"a: b\")\n    - or:\n        - status != \"done\"\n        - 'x'\nviews:\n  - type: table\n    name: \"My view\"\n    order:\n      - file.name\n      - note.a\n    limit: 5\n  - type: cards\nnames: [a, \"b, c\", 3]\ntext: |\n  one\n  two\nempty:\nlist:\n- 1\n- true # yes\n",
        );
        let and = value.get("filters").map(|filters| filters.list("and")).expect("and");
        assert_eq!(and[0], Value::Text("file.hasTag(\"a: b\")".into()));
        assert_eq!(and[1].list("or").len(), 2);
        let views = value.list("views");
        assert_eq!((views.len(), views[0].text("name"), views[0].number("limit")), (2, "My view", 5.0));
        assert_eq!(views[0].list("order").len(), 2);
        assert_eq!(value.list("names")[1], Value::Text("b, c".into()));
        assert_eq!(value.text("text"), "one\ntwo");
        assert_eq!(value.get("empty"), Some(&Value::Null));
        assert_eq!(value.list("list"), [Value::Number(1.0), Value::Bool(true)]);
        for odd in ["", "-", "- - - a", ":", "a:\n    b\n  c", "'", "[", "- a:\n- b"] {
            let _ = parse_yaml(odd);
        }
    }
}
