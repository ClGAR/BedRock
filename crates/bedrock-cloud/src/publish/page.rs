//! One note as HTML.

use std::collections::{BTreeMap, BTreeSet};

use bedrock::{highlight, tex};
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd, TextMergeStream, html};

use super::{Found, Site};

/// Stands for the way from a page to the start of the site.
pub const ROOT: &str = "\u{1}";

const MAX_EMBEDS: usize = 3;

#[derive(Default)]
pub struct Rendered {
    pub html: String,
    /// Level, address and text.
    pub headings: Vec<(u8, String, String)>,
    /// Numbers of the notes this one links to.
    pub links: BTreeSet<usize>,
    /// Attachments: name on the site and path in the vault.
    pub files: BTreeMap<String, String>,
    /// The page has a password. Its attachments go into the locked text, not beside it.
    pub is_locked: bool,
    /// Bytes of these attachments.
    pub locked_size: u64,
    /// Why the page cannot be made.
    pub problem: Option<String>,
    /// Plain text for the search.
    pub text: String,
    /// Whether the note starts with its own large title.
    pub has_title: bool,
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Text for addresses: small letters, digits and `-`, in any language.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Takes `%%comments%%` out, but not what stands in code. A comment that never ends hides
/// the rest, because it was not meant for others.
pub fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<(char, usize)> = None;
    let mut is_comment = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start().trim_start_matches(['>', ' ']);
        let mark = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let length = mark.map_or(0, |mark| trimmed.chars().take_while(|c| *c == mark).count());
        if !is_comment {
            if let Some((open, needed)) = fence {
                out.push_str(line);
                if mark == Some(open) && length >= needed && trimmed[length..].trim().is_empty() {
                    fence = None;
                }
                continue;
            }
            if let Some(mark) = mark.filter(|_| length >= 3) {
                fence = Some((mark, length));
                out.push_str(line);
                continue;
            }
        }
        let mut rest = line;
        let mut is_code = false;
        while !rest.is_empty() {
            if rest.starts_with("%%") && !is_code {
                is_comment = !is_comment;
                rest = &rest[2..];
                continue;
            }
            let c = rest.chars().next().unwrap_or_default();
            if c == '`' && !is_comment {
                // Only code that ends in the same line protects anything.
                is_code = !is_code && rest[1..].contains('`');
            }
            if !is_comment {
                out.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
        if is_comment && line.ends_with('\n') && !out.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// The lines below a heading, or the block with a `^mark`.
fn section(text: &str, part: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if let Some(mark) = part.strip_prefix('^') {
        let mark = format!("^{mark}");
        let line = lines.iter().find(|line| line.trim_end().ends_with(&mark));
        return line.map(|line| line.trim_end().trim_end_matches(&mark).to_string()).unwrap_or_default();
    }
    let level = |line: &str| {
        let count = line.bytes().take_while(|byte| *byte == b'#').count();
        ((1..=6).contains(&count) && line[count..].starts_with(' ')).then_some(count)
    };
    let wanted = slug(part.rsplit('#').next().unwrap_or(part));
    let Some(start) = lines.iter().position(|line| level(line).is_some_and(|count| slug(&line[count..]) == wanted)) else {
        return text.to_string();
    };
    let own = level(lines[start]);
    let end = lines[start + 1..].iter().position(|line| level(line).is_some_and(|other| Some(other) <= own));
    lines[start..end.map_or(lines.len(), |end| start + 1 + end)].join("\n")
}

/// HTML that people write in notes. Everything else is shown as text, so that a clipped web
/// page cannot bring its scripts along.
fn safe_html(raw: &str) -> String {
    const TAGS: [&str; 16] =
        ["br", "sub", "sup", "kbd", "u", "mark", "b", "i", "em", "strong", "small", "s", "del", "ins", "summary", "details"];
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('<') {
        out.push_str(&escape(&rest[..start]));
        rest = &rest[start..];
        let end = rest.find('>').map_or(rest.len(), |end| end + 1);
        let tag = &rest[..end];
        let name = tag.trim_start_matches('<').trim_start_matches('/').trim_end_matches('>').trim_end_matches('/').trim();
        if TAGS.contains(&name.to_lowercase().as_str()) {
            out.push_str(&tag.to_lowercase());
        } else if !tag.starts_with("<!--") {
            out.push_str(&escape(tag));
        }
        rest = &rest[end..];
    }
    out + &escape(rest)
}

fn code_html(code: &str, name: &str) -> String {
    let name: String = name.split([' ', ',']).next().unwrap_or_default().chars().filter(|c| c.is_alphanumeric() || "+#-_".contains(*c)).collect();
    let mut out = format!("<pre data-language=\"{}\"><code>", escape(&name));
    let language = highlight::language(&name);
    let mut open = None;
    for line in code.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let mut at = 0;
        for (range, kind) in language.map(|language| highlight::color_line(language, content, &mut open)).unwrap_or_default() {
            let class = match kind {
                highlight::Kind::Comment => "comment",
                highlight::Kind::Text => "text",
                highlight::Kind::Number => "number",
                highlight::Kind::Keyword => "keyword",
                highlight::Kind::Value => "value",
                highlight::Kind::Call => "call",
            };
            out.push_str(&escape(&content[at..range.start]));
            out.push_str(&format!("<span class=\"c-{class}\">{}</span>", escape(&content[range.clone()])));
            at = range.end;
        }
        out.push_str(&escape(&content[at..]));
        out.push('\n');
    }
    out + "</code></pre>\n"
}

/// Highlights, tags and block marks in a piece of text.
fn rich_text(text: &str) -> String {
    let text = match text.trim_end().rsplit_once(" ^") {
        Some((before, mark)) if !mark.is_empty() && mark.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => before,
        _ => text,
    };
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(inside) = rest.strip_prefix("==")
            && let Some(end) = inside.find("==").filter(|end| *end > 0)
        {
            out.push_str(&format!("<mark>{}</mark>", escape(&inside[..end])));
            rest = &inside[end + 2..];
            continue;
        }
        let is_start = out.is_empty() || out.ends_with([' ', '(', '\n']);
        if is_start && let Some(inside) = rest.strip_prefix('#') {
            let length = inside.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))).unwrap_or(inside.len());
            if inside[..length].chars().any(|c| !c.is_ascii_digit()) {
                out.push_str(&format!("<span class=\"tag\">#{}</span>", escape(&inside[..length])));
                rest = &inside[length..];
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push_str(&escape(&rest[..c.len_utf8()]));
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS
}

/// What a callout says in `[!kind]+ Title`.
fn callout(text: &str) -> Option<(String, Option<bool>, String)> {
    let (kind, rest) = text.strip_prefix("[!")?.split_once(']')?;
    let (is_open, title) = match rest.chars().next() {
        Some('+') => (Some(true), &rest[1..]),
        Some('-') => (Some(false), &rest[1..]),
        _ => (None, rest),
    };
    let kind = slug(kind.split('|').next().unwrap_or(kind));
    let mut name = kind.chars();
    let name = name.next().map(|first| first.to_uppercase().collect::<String>() + name.as_str()).unwrap_or_default();
    let title = title.trim_start();
    Some((kind, is_open, if title.is_empty() { name } else { title.to_string() }))
}

pub fn render(site: &Site, note: usize) -> Rendered {
    let mut rendered = Rendered { is_locked: site.notes[note].is_locked(), ..Rendered::default() };
    let text = &site.notes[note].text;
    rendered.html = render_text(site, note, text, 0, &mut rendered);
    rendered
}

fn render_text(site: &Site, note: usize, text: &str, depth: usize, page: &mut Rendered) -> String {
    let events: Vec<Event<'_>> = TextMergeStream::new(Parser::new_ext(text, options())).collect();
    let mut out: Vec<Event<'_>> = Vec::with_capacity(events.len());
    let push_html = |out: &mut Vec<Event<'_>>, html: String| out.push(Event::InlineHtml(html.into()));
    // For each open link whether it is shown, for each open quote what closes it.
    let mut links: Vec<bool> = Vec::new();
    let mut quotes: Vec<Option<&str>> = Vec::new();
    // The end of the title of a callout, and what comes then.
    let mut title_end: Option<&str> = None;
    let mut i = 0;
    let mut is_start = true;
    let end_of = |from: usize, end: TagEnd| events[from..].iter().position(|event| *event == Event::End(end)).map_or(events.len(), |at| from + at);
    let text_of = |from: usize, to: usize| {
        events[from..to.min(events.len())]
            .iter()
            .map(|event| match event {
                Event::Text(text) | Event::Code(text) | Event::InlineMath(text) => text.as_ref(),
                Event::SoftBreak | Event::HardBreak => " ",
                _ => "",
            })
            .collect::<String>()
    };
    while i < events.len() {
        let event = events[i].clone();
        i += 1;
        let was_start = std::mem::replace(&mut is_start, false);
        match event {
            Event::Start(Tag::Heading { level, classes, attrs, .. }) => {
                let title = text_of(i, end_of(i, TagEnd::Heading(level)));
                let mut id = slug(&title);
                while depth == 0 && page.headings.iter().any(|(_, known, _)| *known == id) {
                    id.push_str("-2");
                }
                if depth == 0 {
                    page.has_title |= was_start && level as u8 == 1;
                    page.headings.push((level as u8, id.clone(), title));
                }
                out.push(Event::Start(Tag::Heading { level, id: Some(id.into()), classes, attrs }));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let end = end_of(i, TagEnd::CodeBlock);
                let code = text_of(i, end);
                let name = match &kind {
                    CodeBlockKind::Fenced(name) => name.as_ref(),
                    CodeBlockKind::Indented => "",
                };
                page.text.push_str(&code);
                out.push(Event::Html(code_html(&code, name).into()));
                i = end + 1;
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                let title = match (&events.get(i), &events.get(i + 1)) {
                    (Some(Event::Start(Tag::Paragraph)), Some(Event::Text(text))) => callout(text),
                    _ => None,
                };
                let Some((kind, is_open, title)) = title else {
                    quotes.push(None);
                    out.push(Event::Start(Tag::BlockQuote(kind)));
                    continue;
                };
                i += 2;
                let (start, close, end) = match is_open {
                    None => ("<div class=\"callout\"", "</div>", "</div></div>\n"),
                    Some(true) => ("<details open class=\"callout\"", "</summary>", "</div></details>\n"),
                    Some(false) => ("<details class=\"callout\"", "</summary>", "</div></details>\n"),
                };
                let head = if is_open.is_none() { "<div class=\"callout-title\">" } else { "<summary class=\"callout-title\">" };
                out.push(Event::Html(format!("{start} data-kind=\"{kind}\">{head}{}", rich_text(&title)).into()));
                quotes.push(Some(end));
                title_end = Some(close);
            }
            Event::End(TagEnd::BlockQuote(kind)) => match quotes.pop().flatten() {
                Some(end) => out.push(Event::Html(end.into())),
                None => out.push(Event::End(TagEnd::BlockQuote(kind))),
            },
            Event::SoftBreak | Event::HardBreak if title_end.is_some() => {
                let close = title_end.take().unwrap_or_default();
                out.push(Event::Html(format!("{close}<div class=\"callout-body\">").into()));
                out.push(Event::Start(Tag::Paragraph));
            }
            Event::End(TagEnd::Paragraph) if title_end.is_some() => {
                let close = title_end.take().unwrap_or_default();
                out.push(Event::Html(format!("{close}<div class=\"callout-body\">").into()));
            }
            Event::Start(Tag::Image { link_type, dest_url, .. }) => {
                let end = end_of(i, TagEnd::Image);
                let label = text_of(i, end);
                i = end + 1;
                push_html(&mut out, embed(site, note, link_type, &dest_url, &label, depth, page));
            }
            Event::Start(Tag::Link { link_type, dest_url, title, .. }) => {
                let is_wiki = matches!(link_type, LinkType::WikiLink { .. });
                let href = match site.find(note, &dest_url, is_wiki) {
                    Found::Page(number, part) => {
                        page.links.insert(number);
                        let part = part.filter(|part| !part.starts_with('^')).map(|part| format!("#{}", slug(part.rsplit('#').next().unwrap_or(part))));
                        Some((format!("{ROOT}{}{}", site.notes[number].url, part.unwrap_or_default()), "internal"))
                    }
                    Found::Here(part) => Some((format!("#{}", slug(part)), "here")),
                    Found::File(path) => Some((add_file(site, &path, page), "file")),
                    Found::Web(url) => Some((url.to_string(), "external")),
                    Found::Nothing => None,
                };
                links.push(href.is_some());
                if let Some((href, class)) = &href {
                    let more = if *class == "external" { " rel=\"noopener\" target=\"_blank\"".to_string() } else { save_as(href, dest_url.rsplit(['/', '\\']).next().unwrap_or(&dest_url)) };
                    let title = if title.is_empty() { String::new() } else { format!(" title=\"{}\"", escape(&title)) };
                    push_html(&mut out, format!("<a class=\"{class}\" href=\"{}\"{title}{more}>", escape(href)));
                }
                if let LinkType::WikiLink { has_pothole: false } = link_type {
                    // `Folder/Note#Part` reads better as `Note › Part`.
                    let name = dest_url.rsplit('/').next().unwrap_or(&dest_url).trim_start_matches('#').replace('#', " › ");
                    page.text.push_str(&name);
                    out.push(Event::Text(name.into()));
                    i = end_of(i, TagEnd::Link);
                }
            }
            Event::End(TagEnd::Link) => {
                if links.pop() == Some(true) {
                    push_html(&mut out, "</a>".to_string());
                }
            }
            Event::Text(text) => {
                page.text.push_str(&text);
                if links.is_empty() {
                    push_html(&mut out, rich_text(&text));
                } else {
                    out.push(Event::Text(text));
                }
            }
            Event::InlineMath(formula) => push_html(&mut out, tex::mathml(&formula, false)),
            Event::DisplayMath(formula) => push_html(&mut out, tex::mathml(&formula, true)),
            Event::Html(raw) => out.push(Event::Html(safe_html(&raw).into())),
            Event::InlineHtml(raw) => push_html(&mut out, safe_html(&raw)),
            Event::Code(code) => {
                page.text.push_str(&code);
                out.push(Event::Code(code));
            }
            Event::End(end) => {
                page.text.push(' ');
                out.push(Event::End(end));
            }
            Event::SoftBreak | Event::HardBreak => {
                page.text.push(' ');
                // One line in a note is one line on the page, like in the app.
                out.push(Event::HardBreak);
            }
            other => out.push(other),
        }
    }
    let mut result = String::new();
    html::push_html(&mut result, out.into_iter());
    result
}

/// All attachments of a page with a password together.
const MAX_LOCKED: u64 = 30 * 1024 * 1024;

fn kind_of(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default().to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" | "mov" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        _ => "application/octet-stream",
    }
}

/// Copies a file of the vault to the site and returns its address there. For a page with a
/// password it returns the file itself, since everybody could open a file beside the page.
fn add_file(site: &Site, path: &str, page: &mut Rendered) -> String {
    if page.is_locked {
        let file = site.vault.root.join(path);
        page.locked_size += std::fs::metadata(&file).map_or(0, |data| data.len());
        if page.locked_size > MAX_LOCKED {
            page.problem = Some(format!("a page with a password can hold {} MB of files, and {path} is too much", MAX_LOCKED / 1024 / 1024));
            return String::new();
        }
        return match std::fs::read(&file) {
            Ok(data) => format!("data:{};base64,{}", kind_of(path), crate::crypto::base64(&data)),
            Err(err) => {
                page.problem = Some(format!("{path} could not be read: {err}"));
                String::new()
            }
        };
    }
    let name = site.file_name(path);
    page.files.insert(name.clone(), path.to_string());
    format!("{ROOT}{}", crate::http::escape_path(&name))
}

/// Browsers do not open a file that is inside a page, but they save it.
fn save_as(href: &str, name: &str) -> String {
    if href.starts_with("data:") { format!(" download=\"{}\"", escape(name)) } else { String::new() }
}

fn embed(site: &Site, note: usize, kind: LinkType, target: &str, label: &str, depth: usize, page: &mut Rendered) -> String {
    let is_wiki = matches!(kind, LinkType::WikiLink { .. });
    // `![[a.png|300x200]]` and `![text|300](a.png)`
    let last = label.rsplit('|').next().unwrap_or(label).trim();
    let mut sizes = last.split('x').map(|size| size.parse::<u32>().ok());
    let size = match (sizes.next().flatten(), sizes.next()) {
        (Some(width), None) => format!(" width=\"{width}\""),
        (Some(width), Some(Some(height))) => format!(" width=\"{width}\" height=\"{height}\""),
        _ => String::new(),
    };
    let text = if size.is_empty() { label } else { label.rsplit_once('|').map_or("", |(text, _)| text) };
    match site.find(note, target, is_wiki) {
        Found::Web(url) if url.starts_with("https://") => {
            format!("<img loading=\"lazy\" src=\"{}\" alt=\"{}\"{size}>", escape(url), escape(text))
        }
        Found::File(path) => {
            let extension = path.rsplit('.').next().unwrap_or_default().to_lowercase();
            let href = add_file(site, &path, page);
            let name = path.rsplit('/').next().unwrap_or(&path);
            match extension.as_str() {
                "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "avif" => {
                    let text = if is_wiki && text == target { name } else { text };
                    format!("<img loading=\"lazy\" src=\"{href}\" alt=\"{}\"{size}>", escape(text))
                }
                "mp3" | "wav" | "m4a" | "ogg" | "flac" | "opus" => format!("<audio controls src=\"{href}\"></audio>"),
                "mp4" | "webm" | "mov" | "ogv" => format!("<video controls src=\"{href}\"{size}></video>"),
                _ => format!("<a class=\"file\" href=\"{href}\"{}>{}</a>", save_as(&href, name), escape(name)),
            }
        }
        Found::Page(number, part) if depth < MAX_EMBEDS && !site.notes[number].is_locked() => {
            page.links.insert(number);
            let other = &site.notes[number];
            let text = part.map_or_else(|| other.text.clone(), |part| section(&other.text, part));
            // Its headings and search text belong to its own page.
            let mut inner = Rendered { is_locked: page.is_locked, locked_size: page.locked_size, ..Rendered::default() };
            let html = render_text(site, number, &text, depth + 1, &mut inner);
            page.files.extend(inner.files);
            page.locked_size = inner.locked_size;
            page.problem = page.problem.take().or(inner.problem);
            format!(
                "</p><div class=\"embed\"><a class=\"internal embed-title\" href=\"{ROOT}{}\">{}</a>{html}</div><p>",
                other.url,
                escape(&other.title)
            )
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_never_reach_the_site() {
        for (text, expected) in [
            ("a %%secret%% b", "a  b"),
            ("a\n%%\nsecret\n%%\nb", "a\n\n\nb"),
            ("a %%never ends\nsecret", "a \n"),
            ("`%%code%%` x %%y%%", "`%%code%%` x "),
            ("a ` b %%secret%%", "a ` b "),
            ("```\n%%code%%\n```\n%%x%%", "```\n%%code%%\n```\n"),
            ("%%\n```\nsecret\n%%\nb", "\nb"),
        ] {
            let found = strip_comments(text);
            assert_eq!(found.split_whitespace().collect::<Vec<_>>(), expected.split_whitespace().collect::<Vec<_>>(), "{text}");
            assert!(!found.contains("secret"), "{found}");
        }
    }

    #[test]
    fn foreign_html_is_only_text() {
        assert_eq!(safe_html("<br>a<sup>2</SUP>"), "<br>a<sup>2</sup>");
        for bad in ["<script>x</script>", "<img src=x onerror=y>", "<b onclick=x>", "<iframe", "<svg/onload=x>", "< script >"] {
            assert!(!safe_html(bad).contains('<') , "{bad}");
        }
        assert_eq!(safe_html("<!-- note to me -->"), "");
    }

    #[test]
    fn sections_and_addresses() {
        let text = "# A\nx\n## B c\ny\n### D\nz\n## E\nlast ^m1";
        assert_eq!(section(text, "B c"), "## B c\ny\n### D\nz");
        assert_eq!(section(text, "^m1"), "last ");
        assert_eq!(slug("Größe & 2 mehr!"), "größe-2-mehr");
        assert_eq!(callout("[!faq]- Why?"), Some(("faq".into(), Some(false), "Why?".into())));
        assert_eq!(callout("[!tip]"), Some(("tip".into(), None, "Tip".into())));
        assert_eq!(rich_text("a ==b<== #t/x #1 c#d x ^id"), "a <mark>b&lt;</mark> <span class=\"tag\">#t/x</span> #1 c#d x");
    }
}
