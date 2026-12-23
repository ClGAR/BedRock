//! Flat YAML frontmatter parser and serializer with lossless round-tripping.

/// Parsed YAML frontmatter lines preserving unknown entries verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frontmatter {
    raw_lines: Vec<String>,
    /// The closing line, if it is not `---`.
    close: Option<String>,
}

/// Parses optional leading YAML frontmatter (`---` ... `---` or `...`).
///
/// Strips an optional leading UTF-8 BOM before checking the opening delimiter.
/// Returns `(None, md.to_string())` when no closing delimiter is found.
pub fn parse_frontmatter(md: &str) -> (Option<Frontmatter>, String) {
    let stripped = md.strip_prefix('\u{FEFF}').unwrap_or(md);
    let mut lines = stripped.split_inclusive('\n');

    let Some(first) = lines.next() else {
        return (None, md.to_string());
    };
    if first.trim_end_matches(['\r', '\n']).trim() != "---" {
        return (None, md.to_string());
    }

    let mut raw_lines = Vec::new();
    let mut consumed = first.len();
    let mut close = None;

    for line in lines {
        consumed += line.len();
        let trimmed_line = line.trim_end_matches(['\r', '\n']);
        let marker = trimmed_line.trim();
        if marker == "---" || marker == "..." {
            close = Some(trimmed_line.to_string());
            break;
        }
        raw_lines.push(trimmed_line.to_string());
    }

    let Some(close) = close else {
        return (None, md.to_string());
    };
    let close = Some(close).filter(|line| line != "---");

    let body = stripped[consumed..].to_string();
    (Some(Frontmatter { raw_lines, close }), body)
}

/// Serializes frontmatter followed by `body`.
pub fn serialize_frontmatter(fm: &Frontmatter, body: &str) -> String {
    let close = fm.close.as_deref().unwrap_or("---");
    if fm.raw_lines.is_empty() {
        return format!("---\n{close}\n{body}");
    }
    let joined = fm.raw_lines.join("\n");
    format!("---\n{joined}\n{close}\n{body}")
}

impl Frontmatter {
    /// A top-level line and the end of the lines that belong to its value.
    fn span_end(&self, pos: usize) -> usize {
        let mut end = pos + 1;
        for (i, line) in self.raw_lines.iter().enumerate().skip(pos + 1) {
            if line.trim().is_empty() {
                continue;
            }
            if !is_indented(line) && !is_list_item(line) {
                break;
            }
            end = i + 1;
        }
        end
    }

    /// Top-level entries as `(line, key, text after the colon)`.
    fn entries(&self) -> impl Iterator<Item = (usize, &str, &str)> {
        self.raw_lines.iter().enumerate().filter_map(|(i, line)| {
            if is_indented(line) || is_list_item(line) {
                return None;
            }
            split_kv(line).map(|(key, value)| (i, key, value.trim()))
        })
    }

    fn find(&self, key: &str) -> Option<(usize, &str)> {
        self.entries().find(|(_, k, _)| *k == key).map(|(pos, _, value)| (pos, value))
    }

    /// Items of a list written on several lines, as `(line, text)`.
    fn block_items(&self, pos: usize, value: &str) -> Option<Vec<(usize, &str)>> {
        let end = self.span_end(pos);
        if !value.is_empty() || end == pos + 1 {
            return None;
        }
        (pos + 1..end)
            .map(|i| (i, self.raw_lines[i].trim()))
            .filter(|(_, line)| !line.is_empty())
            .map(|(i, line)| {
                let text = line.strip_prefix("- ").or((line == "-").then_some(""))?;
                Some((i, text.trim()))
            })
            .collect()
    }

    fn tag_entries(&self) -> impl Iterator<Item = (usize, &str, &str)> {
        self.entries()
            .filter(|(_, key, _)| key.eq_ignore_ascii_case("tags") || key.eq_ignore_ascii_case("tag"))
    }

    /// Extracts normalized, sorted, deduplicated tags from `tags:` or `tag:`.
    pub fn tags(&self) -> Vec<String> {
        let mut tags = Vec::new();
        for (pos, _, value) in self.tag_entries() {
            match self.block_items(pos, value) {
                Some(items) => items.iter().for_each(|(_, item)| push_clean_tag(&mut tags, item)),
                None => {
                    let inner = flow_list(value).unwrap_or(value);
                    split_flow(inner).iter().for_each(|part| push_clean_tag(&mut tags, part));
                }
            }
        }
        tags.sort();
        tags.dedup();
        tags
    }

    /// Top-level properties as text to show: quotes are removed, and lists are written as
    /// `[a, b]` also when the note has them on several lines.
    pub fn properties(&self) -> Vec<(String, String)> {
        self.entries()
            .map(|(pos, key, value)| (key.to_string(), self.shown(pos, value)))
            .collect()
    }

    fn shown(&self, pos: usize, value: &str) -> String {
        if let Some(items) = self.block_items(pos, value) {
            let items: Vec<String> = items.iter().map(|(_, item)| flow_item(item)).collect();
            return format!("[{}]", items.join(", "));
        }
        let end = self.span_end(pos);
        if end > pos + 1 {
            let lines = self.raw_lines[pos + 1..end].iter().map(|line| line.trim());
            // `>` and `|` only say that a text follows.
            let first = Some(value.trim()).filter(|value| !value.starts_with(['>', '|']));
            let text = first.into_iter().chain(lines).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ");
            return unquote(&text);
        }
        unquote(value)
    }

    /// The value of the first property named `key`, as shown by [`Self::properties`].
    pub fn get_property(&self, key: &str) -> Option<String> {
        self.find(key).map(|(pos, value)| self.shown(pos, value))
    }

    /// Whether the value can be edited as one line of text. Long texts and nested values
    /// cannot, because they would lose their form.
    pub fn is_one_line(&self, key: &str) -> bool {
        self.find(key).is_none_or(|(pos, value)| {
            self.span_end(pos) == pos + 1 || self.block_items(pos, value).is_some()
        })
    }

    /// Sets a property from the text a person typed, replacing all lines of an old value.
    /// Text that YAML would read differently is put in quotes.
    pub fn set_property(&mut self, key: &str, value: &str) {
        let line = |value: String| {
            if value.is_empty() { format!("{key}:") } else { format!("{key}: {value}") }
        };
        match self.find(key) {
            Some((pos, old)) => {
                let new_line = line(quote(value.trim(), is_quoted(old)));
                let end = self.span_end(pos);
                self.raw_lines.splice(pos..end, [new_line]);
            }
            None => self.raw_lines.push(line(quote(value.trim(), false))),
        }
    }

    /// Removes a property with all lines of its value.
    pub fn remove_property(&mut self, key: &str) -> bool {
        let Some((pos, _)) = self.find(key) else {
            return false;
        };
        self.raw_lines.drain(pos..self.span_end(pos));
        true
    }

    /// Removes the items for which `is_match` is true and leaves the others as written. A
    /// list without items is removed.
    fn remove_items(&mut self, pos: usize, is_match: impl Fn(&str) -> bool) -> bool {
        let Some((_, key, value)) = self.entries().find(|(i, ..)| *i == pos) else {
            return false;
        };
        if let Some(items) = self.block_items(pos, value) {
            let count = items.len();
            let gone: Vec<usize> =
                items.iter().filter(|(_, item)| is_match(item)).map(|(i, _)| *i).collect();
            if gone.len() == count {
                self.raw_lines.drain(pos..self.span_end(pos));
                return true;
            }
            for i in gone.iter().rev() {
                self.raw_lines.remove(*i);
            }
            return !gone.is_empty();
        }
        let inner = flow_list(value);
        let parts = split_flow(inner.unwrap_or(value));
        let kept: Vec<&str> = parts.iter().copied().filter(|part| !is_match(part)).collect();
        if kept.len() == parts.len() {
            return false;
        }
        if kept.is_empty() {
            self.raw_lines.remove(pos);
        } else {
            let list = kept.join(", ");
            let list = if inner.is_some() { format!("[{list}]") } else { list };
            self.raw_lines[pos] = format!("{key}: {list}");
        }
        true
    }

    /// Removes one item of a list property. Returns `false` if there is no such item.
    pub fn remove_list_item(&mut self, key: &str, item: &str) -> bool {
        let Some((pos, value)) = self.find(key) else {
            return false;
        };
        if self.block_items(pos, value).is_none() && flow_list(value).is_none() {
            return false;
        }
        self.remove_items(pos, |raw| unquote(raw) == item)
    }

    /// Adds a normalized tag after the existing ones, which stay as written.
    /// Returns `false` if the tag is empty, numeric-only, or already present.
    pub fn add_tag(&mut self, tag: &str) -> bool {
        let mut cleaned = Vec::new();
        push_clean_tag(&mut cleaned, tag);
        let Some(new_tag) = cleaned.pop() else {
            return false;
        };
        if self.tags().contains(&new_tag) {
            return false;
        }
        let new_tag = flow_item(&quote(&new_tag, false));
        let Some((pos, key, value)) = self.tag_entries().next() else {
            self.raw_lines.push(format!("tags: [{new_tag}]"));
            return true;
        };
        if let Some(items) = self.block_items(pos, value) {
            let last = items.last().map_or(pos, |(i, _)| *i);
            let line = &self.raw_lines[last];
            let indent = &line[..line.len() - line.trim_start().len()];
            let line = format!("{indent}- {new_tag}");
            self.raw_lines.insert(last + 1, line);
            return true;
        }
        let mut parts = split_flow(flow_list(value).unwrap_or(value));
        parts.push(&new_tag);
        let line = format!("{key}: [{}]", parts.join(", "));
        self.raw_lines[pos] = line;
        true
    }

    /// Removes a normalized tag from `tags:`/`tag:`. Removes the key when no tags remain.
    /// Returns `false` if the tag was not present.
    pub fn remove_tag(&mut self, tag: &str) -> bool {
        let mut target = Vec::new();
        push_clean_tag(&mut target, tag);
        let Some(target) = target.pop() else {
            return false;
        };
        let is_match = |raw: &str| {
            let mut tags = Vec::new();
            push_clean_tag(&mut tags, raw);
            tags.first() == Some(&target)
        };
        let lines: Vec<usize> = self.tag_entries().map(|(pos, ..)| pos).collect();
        let mut is_removed = false;
        // From the end, so the earlier lines keep their numbers.
        for pos in lines.into_iter().rev() {
            is_removed |= self.remove_items(pos, is_match);
        }
        is_removed
    }
}

/// Whether text works as a property name without quotes.
pub fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains([':', '#', '\n'])
        && !key.starts_with([
            '-', '?', '"', '\'', '[', '{', '&', '*', '!', '|', '>', '%', '@', '`',
        ])
}

fn is_list_item(line: &str) -> bool {
    line == "-" || line.starts_with("- ")
}

/// The inside of `[a, b]`. `[[Note]]` is a link, not a list.
fn flow_list(value: &str) -> Option<&str> {
    let inner = value.strip_prefix('[')?.strip_suffix(']')?;
    let is_link = inner.starts_with('[') && !inner.contains(',');
    (!is_link).then_some(inner)
}

/// Items of an inline list. Commas in quotes, brackets and links do not separate.
fn split_flow(inner: &str) -> Vec<&str> {
    let (mut items, mut start, mut depth, mut open) = (Vec::new(), 0, 0_i32, None);
    for (i, c) in inner.char_indices() {
        match (open, c) {
            (Some(mark), _) if c == mark => open = None,
            (Some(_), _) => {}
            // A quote inside a word, as in `Dana's`, is only text.
            (None, '"' | '\'') if inner[start..i].trim().is_empty() => open = Some(c),
            (None, '[' | '{') => depth += 1,
            (None, ']' | '}') => depth -= 1,
            (None, ',') if depth <= 0 => {
                items.push(inner[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push(inner[start..].trim());
    items.retain(|item| !item.is_empty());
    items
}

/// An item as it must be written in an inline list.
fn flow_item(item: &str) -> String {
    if !is_quoted(item) && item.contains([',', '[', ']', '{', '}']) {
        return in_quotes(item);
    }
    item.to_string()
}

/// Whether a value is a complete quoted text.
fn is_quoted(value: &str) -> bool {
    let Some(mark) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
        return false;
    };
    let Some(inner) = value[1..].strip_suffix(mark) else {
        return false;
    };
    if mark == '\'' {
        return !inner.replace("''", "").contains('\'');
    }
    let mut is_escaped = false;
    for c in inner.chars() {
        match c {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '"' => return false,
            _ => {}
        }
    }
    !is_escaped
}

/// The text inside quotes. Values with special escapes stay as written.
fn unquote(value: &str) -> String {
    if !is_quoted(value) {
        return value.to_string();
    }
    let inner = &value[1..value.len() - 1];
    let text = if value.starts_with('\'') {
        inner.replace("''", "'")
    } else {
        let mut text = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some(c @ ('"' | '\\')) => text.push(c),
                    _ => return value.to_string(),
                },
                c => text.push(c),
            }
        }
        text
    };
    // Without the quotes this would look like a list.
    if flow_list(&text).is_some() { value.to_string() } else { text }
}

fn in_quotes(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Writes text as a YAML value, with quotes if it needs them or had them before.
fn quote(value: &str, was_quoted: bool) -> String {
    if value.is_empty() || is_quoted(value) || flow_list(value).is_some() {
        return value.to_string();
    }
    let is_misread = value.starts_with([
        '[', ']', '{', '}', ',', '#', '&', '*', '!', '|', '>', '%', '@', '`', '"', '\'',
    ]) || ["-", "?", ":"].contains(&value)
        || ["- ", "? ", ": "].iter().any(|start| value.starts_with(start))
        || value.ends_with(':')
        || value.contains(": ")
        || value.contains(" #");
    if was_quoted || is_misread { in_quotes(value) } else { value.to_string() }
}

fn is_indented(line: &str) -> bool {
    line.starts_with(' ') || line.starts_with('\t')
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return None;
    }
    let (key, val) = trimmed.split_once(':')?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some((key, val))
}

fn strip_quotes(s: &str) -> &str {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn push_clean_tag(out: &mut Vec<String>, raw: &str) {
    let cleaned = strip_quotes(raw).trim().trim_start_matches('#').trim();
    if cleaned.is_empty() || !cleaned.chars().any(|c| !c.is_ascii_digit()) {
        return;
    }
    out.push(cleaned.to_lowercase());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_preserving_unknown_lines_and_body() {
        let md = "\u{FEFF}---\ntitle: Spec\nunknown:\n  nested: value\n# a comment\ncustom: 42\n---\n# Body\nLine 2\n";
        let (fm, body) = parse_frontmatter(md);
        let fm = fm.expect("frontmatter should parse");

        assert_eq!(body, "# Body\nLine 2\n");
        let reserialized = serialize_frontmatter(&fm, &body);
        assert_eq!(
            reserialized,
            "---\ntitle: Spec\nunknown:\n  nested: value\n# a comment\ncustom: 42\n---\n# Body\nLine 2\n"
        );
    }

    #[test]
    fn parses_inline_and_multiline_tags() {
        let md = "---\r\ntags: [Rust, \"#Iced\", 2026, 'note/App']\r\ntag:\r\n  - Alpha\r\n  - #beta\r\n  - \"123\"\r\n...\r\nBody";
        let (fm, body) = parse_frontmatter(md);
        let fm = fm.expect("frontmatter should parse");
        assert_eq!(body, "Body");
        assert_eq!(fm.tags(), vec!["alpha", "beta", "iced", "note/app", "rust"]);

        let single_md = "---\ntags: One, two\n---\n";
        let (fm2, _) = parse_frontmatter(single_md);
        assert_eq!(fm2.expect("fm2").tags(), vec!["one", "two"]);

        let one_md = "---\ntags: solo\n---\n";
        let (fm3, _) = parse_frontmatter(one_md);
        assert_eq!(fm3.expect("fm3").tags(), vec!["solo"]);
    }

    #[test]
    fn set_and_remove_properties() {
        let md = "---\ntitle: Old\ntags:\n  - a\n  - b\nstatus: draft\n---\nBody\n";
        let (fm, _) = parse_frontmatter(md);
        let mut fm = fm.expect("fm");

        fm.set_property("title", "New");
        fm.set_property("author", "Ada");
        assert_eq!(
            fm.properties(),
            vec![
                ("title".to_string(), "New".to_string()),
                ("tags".to_string(), "[a, b]".to_string()),
                ("status".to_string(), "draft".to_string()),
                ("author".to_string(), "Ada".to_string()),
            ]
        );

        assert!(fm.remove_property("tags"));
        assert!(!fm.remove_property("missing"));
        assert_eq!(
            serialize_frontmatter(&fm, "Body\n"),
            "---\ntitle: New\nstatus: draft\nauthor: Ada\n---\nBody\n"
        );
    }

    #[test]
    fn no_frontmatter_or_unclosed_passes_through() {
        let plain = "# Just a heading\nNo frontmatter.\n";
        let (fm, body) = parse_frontmatter(plain);
        assert!(fm.is_none());
        assert_eq!(body, plain);

        let unclosed = "---\ntitle: Broken\nNo closing delimiter\n";
        let (fm, body) = parse_frontmatter(unclosed);
        assert!(fm.is_none());
        assert_eq!(body, unclosed);

        let empty_fm = "---\n---\nBody";
        let (fm, body) = parse_frontmatter(empty_fm);
        let fm = fm.expect("empty frontmatter");
        assert!(fm.properties().is_empty());
        assert_eq!(serialize_frontmatter(&fm, &body), empty_fm);
    }

    #[test]
    fn get_set_standard_and_custom_properties_and_tags_preserve_body() {
        let body = "# Note Title\n\nParagraph with **bold** and [[Link]].\n";
        let mut fm = Frontmatter::default();
        assert_eq!(fm.get_property("type"), None);

        fm.set_property("type", "project");
        fm.set_property("status", "active");
        fm.set_property("date", "2026-12-21");
        fm.set_property("owner", "alice");
        assert_eq!(fm.get_property("type").as_deref(), Some("project"));
        assert_eq!(fm.get_property("status").as_deref(), Some("active"));
        assert_eq!(fm.get_property("date").as_deref(), Some("2026-12-21"));
        assert_eq!(fm.get_property("owner").as_deref(), Some("alice"));

        assert!(fm.add_tag("Rust"));
        assert!(fm.add_tag("#Bedrock"));
        assert!(!fm.add_tag("rust"));
        assert!(!fm.add_tag("1234"));
        assert!(!fm.add_tag("   "));
        assert_eq!(fm.tags(), vec!["bedrock", "rust"]);

        let md = serialize_frontmatter(&fm, body);
        let (parsed, roundtripped_body) = parse_frontmatter(&md);
        let mut parsed = parsed.expect("serialized frontmatter should parse");
        assert_eq!(roundtripped_body, body);
        assert_eq!(parsed.get_property("type").as_deref(), Some("project"));
        assert_eq!(parsed.get_property("status").as_deref(), Some("active"));
        assert_eq!(parsed.get_property("date").as_deref(), Some("2026-12-21"));
        assert_eq!(parsed.get_property("owner").as_deref(), Some("alice"));
        assert_eq!(parsed.tags(), vec!["bedrock", "rust"]);

        assert!(parsed.remove_tag("rust"));
        assert!(!parsed.remove_tag("missing"));
        assert_eq!(parsed.tags(), vec!["bedrock"]);
        assert!(parsed.remove_tag("bedrock"));
        assert_eq!(parsed.get_property("tags"), None);
        assert_eq!(
            serialize_frontmatter(&parsed, &roundtripped_body),
            "---\ntype: project\nstatus: active\ndate: 2026-12-21\nowner: alice\n---\n# Note Title\n\nParagraph with **bold** and [[Link]].\n"
        );
    }

    fn edited(yaml: &str, edit: impl FnOnce(&mut Frontmatter)) -> String {
        let (fm, body) = parse_frontmatter(&format!("---\n{yaml}---\n"));
        let mut fm = fm.expect("frontmatter");
        edit(&mut fm);
        let text = serialize_frontmatter(&fm, &body);
        let yaml = text.strip_prefix("---\n").and_then(|text| text.strip_suffix("---\n"));
        yaml.expect("delimiters").to_string()
    }

    #[test]
    fn a_new_value_replaces_all_lines_of_the_old_one() {
        let yaml = "aliases:\n  - One\n  - Two\nnext: 1\n";
        let three = |fm: &mut Frontmatter| fm.set_property("aliases", "Three");
        assert_eq!(edited(yaml, three), "aliases: Three\nnext: 1\n");
        // YAML also allows lists without indent.
        let yaml = "aliases:\n- One\n- Two\nnext: 1\n";
        assert_eq!(edited(yaml, three), "aliases: Three\nnext: 1\n");
        assert_eq!(edited(yaml, |fm| assert!(fm.remove_property("aliases"))), "next: 1\n");
        let yaml = "text: >\n  one\n\n  two\n\n# note\nnext: 1\n";
        assert_eq!(edited(yaml, |fm| assert!(fm.remove_property("text"))), "\n# note\nnext: 1\n");
    }

    #[test]
    fn values_that_yaml_would_misread_get_quotes() {
        for (typed, written) in [
            ("A: b", r#""A: b""#),
            (r#"say "hi": now"#, r#""say \"hi\": now""#),
            (r"a\b: c", r#""a\\b: c""#),
            ("x #1", r#""x #1""#),
            ("#tag", r##""#tag""##),
            ("[[Note]]", r#""[[Note]]""#),
            ("- a", r#""- a""#),
            ("in progress", "in progress"),
            ("2026-12-21", "2026-12-21"),
            ("https://a.b/c", "https://a.b/c"),
            ("true", "true"),
            ("-5", "-5"),
            ("[a, b]", "[a, b]"),
            ("Dana's", "Dana's"),
        ] {
            let yaml = edited("k: old\n", |fm| fm.set_property("k", typed));
            assert_eq!(yaml, format!("k: {written}\n"));
            let (fm, _) = parse_frontmatter(&format!("---\n{yaml}---\n"));
            assert_eq!(fm.and_then(|fm| fm.get_property("k")).as_deref(), Some(typed));
        }
        // Text that had quotes keeps them, so `"007"` does not become a number.
        let yaml = edited("k: \"007\"\n", |fm| fm.set_property("k", "008"));
        assert_eq!(yaml, "k: \"008\"\n");
    }

    #[test]
    fn lists_are_shown_the_same_in_both_forms() {
        let md = "---\na:\n  - One\n  - \"x, y\"\n  - p, q\nb: ['s, t', u]\nlong: |\n  text\nmap:\n  k: v\nq: 'it''s'\n---\n";
        let fm = parse_frontmatter(md).0.expect("fm");
        assert_eq!(fm.get_property("a").as_deref(), Some(r#"[One, "x, y", "p, q"]"#));
        assert_eq!(fm.get_property("b").as_deref(), Some("['s, t', u]"));
        assert_eq!(fm.get_property("q").as_deref(), Some("it's"));
        assert_eq!(fm.properties().len(), 5);
        assert!(fm.is_one_line("a") && fm.is_one_line("b") && fm.is_one_line("missing"));
        assert!(!fm.is_one_line("long") && !fm.is_one_line("map"));
    }

    #[test]
    fn adding_and_removing_items_leaves_the_others_as_written() {
        let add = |tag: &'static str| move |fm: &mut Frontmatter| assert!(fm.add_tag(tag));
        let remove = |tag: &'static str| move |fm: &mut Frontmatter| assert!(fm.remove_tag(tag));
        let yaml = "tags:\n  - Zebra\n  - \"AI\"\nx: 1\n";
        assert_eq!(edited(yaml, add("new")), "tags:\n  - Zebra\n  - \"AI\"\n  - new\nx: 1\n");
        assert_eq!(edited(yaml, remove("zebra")), "tags:\n  - \"AI\"\nx: 1\n");
        assert_eq!(edited("tags: [Zebra, AI]\n", add("new")), "tags: [Zebra, AI, new]\n");
        assert_eq!(edited("tags: [Zebra, AI]\n", remove("ai")), "tags: [Zebra]\n");
        assert_eq!(edited("tags: one\n", add("two")), "tags: [one, two]\n");
        assert_eq!(edited("tags:\nx: 1\n", add("two")), "tags: [two]\nx: 1\n");
        assert_eq!(edited("tags: [a]\ntag:\n  - a\n  - b\n", remove("a")), "tag:\n  - b\n");

        let item = |item: &'static str| {
            move |fm: &mut Frontmatter| assert!(fm.remove_list_item("a", item))
        };
        assert_eq!(edited("a:\n- One\n- x, y\n", item("One")), "a:\n- x, y\n");
        assert_eq!(edited("a: [\"x, y\", z]\n", item("z")), "a: [\"x, y\"]\n");
        assert_eq!(edited("a: [z]\n", item("z")), "");
    }

    #[test]
    fn the_closing_line_stays() {
        let md = "---\na: 1\n...\nx\n";
        let (fm, body) = parse_frontmatter(md);
        assert_eq!(serialize_frontmatter(&fm.expect("fm"), &body), md);
    }
}
