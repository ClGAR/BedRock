//! A short view of a long note for AI tools: frontmatter, headings with their line ranges, rules,
//! tasks, links and first sentences. It only reads. The file is never changed.

use crate::frontmatter;

pub const DEFAULT_LINES: usize = 200;
const FEWEST_LINES: usize = 20;
const MOST_LINES: usize = 2000;
/// Characters of a line that are shown.
const LINE_CHARS: usize = 240;
/// Code blocks and tables up to this size may stay whole.
const SMALL_BLOCK: usize = 12;
/// Starts every compact text, so that it can be recognized.
pub const MARK: &str = "<!-- compact view:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compact {
    pub text: String,
    /// Lines of the whole note.
    pub total: usize,
    /// Lines of `text`.
    pub shown: usize,
    pub is_compacted: bool,
}

/// A heading and the lines that belong to it, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub level: usize,
    pub title: String,
    pub start: usize,
    pub end: usize,
}

/// Whether AI tools get the short view of a note when it is long, and its lines. They do unless
/// the note says `ai_compact: false`. `ai_max_lines` changes the number.
pub fn settings(md: &str) -> (bool, usize) {
    // The app asks for every frame, so the text below is left out.
    let head = md.find("\n---").map_or(md, |end| &md[..end + 4]);
    let properties = md.starts_with("---").then(|| frontmatter::parse_frontmatter(head).0).flatten();
    let get = |key: &str| properties.as_ref().and_then(|properties| properties.get_property(key));
    let is_on = !get("ai_compact").is_some_and(|value| value.trim().eq_ignore_ascii_case("false"));
    let lines = get("ai_max_lines").and_then(|value| value.trim().parse().ok()).unwrap_or(DEFAULT_LINES);
    (is_on, lines.clamp(FEWEST_LINES, MOST_LINES))
}

/// A rough number. Every AI counts a little differently.
pub fn tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Blank,
    Heading(usize),
    Code,
    Table,
    Text,
}

/// What each line after the frontmatter is. Lines are counted from 0.
fn kinds(lines: &[&str], from: usize) -> Vec<Kind> {
    let mut out = vec![Kind::Blank; from];
    let mut fence: Option<(char, usize)> = None;
    for line in &lines[from..] {
        let trimmed = line.trim();
        let mark = trimmed.chars().next().filter(|c| matches!(c, '`' | '~')).unwrap_or(' ');
        let run = trimmed.chars().take_while(|c| *c == mark).count();
        if let Some((open, length)) = fence {
            if mark == open && run >= length && trimmed.len() == run {
                fence = None;
            }
            out.push(Kind::Code);
            continue;
        }
        out.push(if mark != ' ' && run >= 3 && !trimmed[run..].contains('`') {
            fence = Some((mark, run));
            Kind::Code
        } else if trimmed.is_empty() {
            Kind::Blank
        } else if let Some((level, _)) = heading(line) {
            Kind::Heading(level)
        } else if trimmed.starts_with('|') {
            Kind::Table
        } else {
            Kind::Text
        });
    }
    out
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    let rest = line.get(level..)?;
    ((1..=6).contains(&level) && rest.starts_with([' ', '\t'])).then(|| (level, rest.trim()))
}

/// Lines of the frontmatter with both `---`. Zero without one.
fn frontmatter_lines(md: &str, lines: &[&str]) -> usize {
    if frontmatter::parse_frontmatter(md).0.is_none() {
        return 0;
    }
    lines.iter().skip(1).position(|line| matches!(line.trim(), "---" | "...")).map_or(0, |at| at + 2)
}

fn sections_of(lines: &[&str], kinds: &[Kind]) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (i, kind) in kinds.iter().enumerate() {
        let Kind::Heading(level) = *kind else { continue };
        while let Some(last) = open.pop_if(|last| out[*last].level >= level) {
            out[last].end = i;
        }
        open.push(out.len());
        let title = heading(lines[i]).map(|(_, title)| title.to_string()).unwrap_or_default();
        out.push(Section { level, title, start: i + 1, end: lines.len() });
    }
    out
}

/// All headings of a note with their lines.
pub fn sections(md: &str) -> Vec<Section> {
    let lines: Vec<&str> = md.lines().collect();
    sections_of(&lines, &kinds(&lines, frontmatter_lines(md, &lines)))
}

fn is_rule(line: &str) -> bool {
    const WORDS: [&str; 9] = ["MUST", "NEVER", "ALWAYS", "IMPORTANT", "WARNING", "REQUIRED", "FORBIDDEN", "Rule", "RULE"];
    line.trim_start().starts_with("> [!")
        || line.contains("DO NOT")
        || line.contains("Do not")
        || line.contains("Don't")
        || line.split(|c: char| !c.is_alphanumeric()).any(|word| WORDS.contains(&word) || word == "Rules")
}

fn is_task(line: &str) -> bool {
    let line = line.trim_start();
    let rest = line.strip_prefix(['-', '*', '+']).unwrap_or(line).trim_start();
    rest.len() < line.len() && rest.starts_with('[') && rest.chars().nth(2) == Some(']')
}

fn is_item(line: &str) -> bool {
    let line = line.trim_start();
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    line.starts_with("- ")
        || line.starts_with("* ")
        || line.starts_with("+ ")
        || digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
}

/// Lines that are shown together or not at all. A small `class` is more important.
struct Piece {
    class: u8,
    /// Which one of its class in the section, so that every section gets something.
    nth: usize,
    /// Places in the list of lines that are not blank.
    from: usize,
    to: usize,
}

fn pieces(lines: &[&str], kinds: &[Kind], filled: &[usize]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut seen = [0_usize; 13];
    let mut at = 0;
    while at < filled.len() {
        let line = lines[filled[at]];
        let kind = kinds[filled[at]];
        let mut end = at + 1;
        let mut add = |class: u8, from: usize, to: usize| {
            let nth = &mut seen[usize::from(class)];
            out.push(Piece { class, nth: *nth, from, to });
            *nth += 1;
        };
        match kind {
            // Deeper ones only go first when there is no room for all.
            Kind::Heading(level) => {
                add(level as u8 - 1, at, end);
                seen[6..].fill(0);
            }
            Kind::Code | Kind::Table => {
                while end < filled.len() && kinds[filled[end]] == kind {
                    end += 1;
                }
                if end - at <= SMALL_BLOCK {
                    add(11, at, end);
                } else if kind == Kind::Table {
                    add(11, at, at + 2);
                }
            }
            _ => {
                let follows = at > 0 && filled[at - 1] + 1 == filled[at] && kinds[filled[at - 1]] == Kind::Text;
                let class = if is_rule(line) {
                    6
                } else if is_task(line) {
                    7
                } else if line.contains("[[") || line.trim_start().starts_with('>') {
                    8
                } else if !follows || is_item(line) {
                    // Lists have many lines, so the first sentence of a paragraph is as good as a point.
                    9
                } else {
                    12
                };
                add(class, at, end);
            }
        }
        at = end;
    }
    out
}

/// The line, or its first sentences if it is long.
fn shorten(line: &str, number: usize) -> String {
    let line = line.trim_end();
    let Some((cut, _)) = line.char_indices().nth(LINE_CHARS) else {
        return line.to_string();
    };
    let start = &line[..cut];
    let end = [". ", "! ", "? "].iter().filter_map(|end| start.rfind(end)).max().filter(|end| *end > 40);
    let end = end.map(|end| end + 1).or_else(|| start.rfind(' ')).unwrap_or(cut);
    format!("{} … [L{number}]", start[..end].trim_end())
}

fn collapsed(lines: &[usize], kinds: &[Kind]) -> String {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return String::new();
    };
    let has = |kind: Kind| lines.iter().any(|line| kinds[*line] == kind);
    let what = match (has(Kind::Code), has(Kind::Table)) {
        (true, true) => " (code, table)",
        (true, false) => " (code)",
        (false, true) => " (table)",
        _ => "",
    };
    let count = last - first + 1;
    format!("<!-- collapsed: {count} line{} [L{}-L{}]{what} -->", if count == 1 { "" } else { "s" }, first + 1, last + 1)
}

/// The frontmatter in at most `room` lines, the usual properties first.
fn short_frontmatter(lines: &[&str], room: usize) -> Vec<String> {
    const KEYS: [&str; 11] =
        ["type", "status", "tags", "date", "title", "aliases", "name", "description", "ai_compact", "ai_max_lines", "created"];
    let count = lines.len();
    if count <= room {
        return lines.iter().enumerate().map(|(i, line)| shorten(line, i + 1)).collect();
    }
    let mut is_key = false;
    let mut order: Vec<(bool, usize)> = Vec::new();
    for (i, line) in lines.iter().enumerate().take(count - 1).skip(1) {
        if !line.starts_with([' ', '\t', '-']) {
            is_key = line.split_once(':').is_some_and(|(key, _)| KEYS.contains(&key.trim()));
        }
        order.push((!is_key, i));
    }
    order.sort_unstable();
    let mut kept: Vec<usize> = order.into_iter().map(|(_, i)| i).take(room.saturating_sub(3)).collect();
    kept.sort_unstable();
    let hidden = count - 2 - kept.len();
    let mut out = vec![lines[0].to_string()];
    out.extend(kept.into_iter().map(|i| shorten(lines[i], i + 1)));
    out.push(format!("# collapsed: {hidden} lines of [L2-L{}]", count - 1));
    out.push(lines[count - 1].to_string());
    out
}

/// The note in at most `max_lines` lines. Notes that are short enough stay as they are.
pub fn compact(md: &str, max_lines: usize) -> Compact {
    let max_lines = max_lines.clamp(FEWEST_LINES, MOST_LINES);
    let lines: Vec<&str> = md.lines().collect();
    let total = lines.len();
    // A few lines can be a long text too.
    if total <= max_lines && md.len() <= max_lines * LINE_CHARS {
        return Compact { text: md.to_string(), total, shown: total, is_compacted: false };
    }
    let from = frontmatter_lines(md, &lines);
    let kinds = kinds(&lines, from);
    let mut out = short_frontmatter(&lines[..from], max_lines / 4);
    let filled: Vec<usize> = (from..total).filter(|line| kinds[*line] != Kind::Blank).collect();

    // One line is for the note about the view, one for lines before the first shown one.
    let mut room = max_lines.saturating_sub(out.len() + 2);
    let mut kept = vec![false; filled.len()];
    let is_heading = |at: usize| matches!(kinds[filled[at]], Kind::Heading(_));
    let mut pieces = pieces(&lines, &kinds, &filled);
    pieces.sort_by_key(|piece| (piece.class, if piece.class < 6 { 0 } else { piece.nth }, piece.from));
    for piece in pieces {
        if room == 0 {
            break;
        }
        // Hidden lines need a line that says so, except after a heading, where it fits in.
        let had_note = piece.from > 0 && kept[piece.from - 1] && !is_heading(piece.from - 1);
        let is_more_hidden = piece.to < filled.len() && !kept[piece.to];
        let needs_note = is_more_hidden && !is_heading(piece.to - 1);
        let cost = piece.to - piece.from + usize::from(needs_note) - usize::from(had_note);
        if cost <= room {
            room -= cost;
            kept[piece.from..piece.to].fill(true);
        }
    }

    let sections = sections_of(&lines, &kinds);
    let mut ranges = sections.iter();
    let mut body: Vec<String> = Vec::new();
    let mut at = 0;
    while at < filled.len() {
        let line = filled[at];
        if kept[at] {
            body.push(if is_heading(at) {
                let section = ranges.find(|section| section.start == line + 1);
                let range = section.map(|section| format!(" [L{}-L{}]", section.start, section.end)).unwrap_or_default();
                shorten(lines[line], line + 1) + &range
            } else {
                shorten(lines[line], line + 1)
            });
            at += 1;
            continue;
        }
        let end = (at..filled.len()).find(|next| kept[*next]).unwrap_or(filled.len());
        let note = collapsed(&filled[at..end], &kinds);
        match body.last_mut().filter(|_| at > 0 && is_heading(at - 1)) {
            Some(heading) => *heading = format!("{heading} {note}"),
            None => body.push(note),
        }
        at = end;
    }
    let shown = out.len() + 1 + body.len();
    out.push(format!(
        "{MARK} {shown} of {total} lines. [L…] are lines of the full note, vault_read_section reads them. Never save this view over the note. -->"
    ));
    out.extend(body);
    Compact { text: out.join("\n") + "\n", total, shown, is_compacted: true }
}

/// `L12-L48`, `12-48`, `[L12-L48]` or `L12`.
fn parse_range(wanted: &str) -> Option<(usize, usize)> {
    let wanted = wanted.trim().trim_start_matches('[').trim_end_matches(']');
    let number = |text: &str| text.trim().trim_start_matches(['L', 'l']).parse::<usize>().ok();
    match wanted.split_once('-') {
        Some((start, end)) => Some((number(start)?, number(end)?)),
        None => number(wanted).map(|line| (line, line)),
    }
}

/// The lines of a heading or a range, exactly as in the file, with their first and last number.
pub fn read_section(md: &str, wanted: &str) -> Result<(usize, usize, String), String> {
    let lines: Vec<&str> = md.split_inclusive('\n').collect();
    let all = sections(md);
    let wanted = wanted.split_once(" <!-- collapsed").map_or(wanted, |(heading, _)| heading);
    let clean = wanted.trim().trim_start_matches('#').trim();
    // A heading copied from the compact view still has its range.
    let (title, range) = match clean.rfind(" [L") {
        Some(at) => (clean[..at].trim(), parse_range(&clean[at..])),
        None => (clean, None),
    };
    let found: Vec<&Section> = all.iter().filter(|section| section.title.eq_ignore_ascii_case(title)).collect();
    let (start, end) = match (range, found.as_slice()) {
        (Some(range), _) => range,
        (None, [only]) => (only.start, only.end),
        (None, []) => parse_range(clean).ok_or_else(|| {
            let known: Vec<&str> = all.iter().map(|section| section.title.as_str()).take(40).collect();
            format!("there is no heading \"{title}\". Headings: {}", known.join(", "))
        })?,
        (None, several) => {
            let ranges: Vec<String> = several.iter().map(|s| format!("L{}-L{}", s.start, s.end)).collect();
            return Err(format!("\"{title}\" is there {} times. Ask for one of the ranges: {}", several.len(), ranges.join(", ")));
        }
    };
    if start == 0 || start > end || start > lines.len() {
        return Err(format!("the note has the lines L1-L{}", lines.len()));
    }
    let end = end.min(lines.len());
    Ok((start, end, lines[start - 1..end].concat()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_note() -> String {
        let mut md = "---\ntype: guide\nstatus: active\ntags:\n  - a\n  - b\ndate: 2026-12-22\n---\n# Guide\n\n".to_string();
        for part in 0..12 {
            md += &format!("## Part {part}\n\nThis part is about number {part}. It has more.\nSecond line of the text.\nThird line.\n\n");
            md += "- [ ] open task\n- [x] done task\n- You MUST test this\n- see [[Other note]]\n\n### Code\n\n```rust\n";
            md += &"let x = 1; // # no heading\n".repeat(25);
            md += "```\n\n#### Deep\n\n| a | b |\n|--|--|\n";
            md += &"| 1 | 2 |\n".repeat(14);
            md += "\n";
        }
        md
    }

    #[test]
    fn short_notes_stay_as_they_are() {
        for md in ["", "# A\n\ntext", "---\na: 1\n---\r\nx\r\n"] {
            let view = compact(md, 200);
            assert!(!view.is_compacted && view.text == md, "{md:?}");
        }
    }

    #[test]
    fn long_notes_fit_and_keep_what_matters() {
        let md = long_note();
        assert!(md.lines().count() > 600);
        let view = compact(&md, 200);
        assert!(view.is_compacted && view.shown <= 200, "{}", view.shown);
        assert_eq!(view.text.lines().count(), view.shown);
        assert!(view.text.starts_with("---\ntype: guide\nstatus: active\ntags:\n  - a\n  - b\ndate: 2026-12-22\n---\n<!-- compact view:"));
        let headings = sections(&md);
        assert_eq!(headings.len(), 37);
        for section in &headings {
            let marks = "#".repeat(section.level);
            let wanted = format!("\n{marks} {} [L{}-L{}]", section.title, section.start, section.end);
            assert!(view.text.contains(&wanted), "{wanted}");
        }
        for (text, count) in [("- [ ] open task", 12), ("- [x] done task", 12), ("You MUST test", 12), ("[[Other note]]", 12)] {
            assert_eq!(view.text.matches(text).count(), count, "{text}");
        }
        assert!(view.text.contains("(code)") && !view.text.contains("let x"));
        assert!(tokens(&view.text) < tokens(&md) / 2);
    }

    #[test]
    fn every_hidden_line_is_in_a_range_that_can_be_read() {
        let md = long_note();
        let lines: Vec<&str> = md.lines().collect();
        for max in [20, 57, 120, 200] {
            let view = compact(&md, max);
            assert!(view.shown <= max && view.text.lines().count() == view.shown, "{max}");
            let mut is_covered = vec![false; lines.len()];
            for part in view.text.split("collapsed: ").skip(1) {
                let range = part.split_once('[').and_then(|(_, rest)| rest.split_once(']')).expect("range").0;
                let (start, end) = parse_range(range).expect("numbers");
                assert_eq!(read_section(&md, range).expect("read").2.lines().collect::<Vec<_>>(), &lines[start - 1..end]);
                is_covered[start - 1..end].fill(true);
            }
            for (line, _) in lines.iter().zip(&is_covered).skip(8).filter(|(line, is_covered)| !line.is_empty() && !**is_covered) {
                assert!(view.text.contains(line), "{max}: {line}");
            }
        }
    }

    #[test]
    fn the_limit_wins_over_many_headings_and_long_lines() {
        let many: String = (0..700).map(|i| format!("{} H{i}\ntext\n", if i % 10 == 0 { "#" } else { "###" })).collect();
        let view = compact(&many, 200);
        assert!(view.shown <= 200);
        assert!((0..70).all(|i| view.text.contains(&format!("\n# H{} [", i * 10))), "large headings stay");

        let wide = format!("# A\n{}\n", "Ein Satz mit Ümlaut. ".repeat(4000));
        let view = compact(&wide, 200);
        assert!(view.is_compacted && view.text.len() < 800 && view.text.contains("… [L2]"));

        let mut meta = "---\n".to_string();
        meta += &(0..300).map(|i| format!("k{i}: v\n")).collect::<String>();
        meta += "status: open\n---\n# T\n";
        let view = compact(&meta, 200);
        assert!(view.shown <= 200 && view.text.contains("status: open\n") && view.text.contains("# collapsed: "));
        assert!(frontmatter::parse_frontmatter(&view.text).0.is_some());
    }

    #[test]
    fn sections_are_found_by_name_and_by_lines() {
        let md = "# A\nx\n## B\r\ny\r\n## B\nz\n# C\n```\n# no\n```\n";
        assert_eq!(read_section(md, "a").expect("a"), (1, 6, "# A\nx\n## B\r\ny\r\n## B\nz\n".into()));
        assert!(read_section(md, "B").expect_err("twice").contains("L3-L4, L5-L6"));
        assert_eq!(read_section(md, "## B [L3-L4] <!-- collapsed: 1 line [L4-L4] -->").expect("copied").2, "## B\r\ny\r\n");
        assert_eq!(read_section(md, "[L2-L2]").expect("range").2, "x\n");
        assert_eq!(read_section(md, "9-99").expect("end").1, 10);
        for wrong in ["no", "L0", "5-2", "99", ""] {
            assert!(read_section(md, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn notes_choose_for_themselves() {
        assert_eq!(settings("# A\n"), (true, 200));
        assert_eq!(settings("---\nai_compact: true\nai_max_lines: 80\n---\n"), (true, 80));
        assert_eq!(settings("---\nai_compact: false\nai_max_lines: 1\n---\n"), (false, 20));
    }
}
