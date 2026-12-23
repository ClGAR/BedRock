//! Wikilink and tag extractor with forward and backlink maps.

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::vault::Stamp;

static WIKILINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[([^\[\]\r\n]+)\]\]").expect("valid static regex"));

static TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)#([\p{L}\p{N}_/-]+)").expect("valid static regex"));

/// In-memory forward link, backlink, and tag index for a Markdown vault.
#[derive(Debug, Default, Clone)]
pub struct KnowledgeGraph {
    /// Other names of notes, from their `aliases` property.
    pub aliases: HashMap<String, PathBuf>,
    pub forward: HashMap<PathBuf, Vec<String>>,
    pub forward_display: HashMap<PathBuf, Vec<(String, String)>>,
    pub backlinks: HashMap<String, Vec<PathBuf>>,
    pub tags: HashMap<String, Vec<PathBuf>>,
}

/// What one note says about others.
#[derive(Debug, Default)]
struct NoteLinks {
    links: Vec<(String, String)>,
    tags: Vec<String>,
    cover: Option<String>,
    aliases: Vec<String>,
}

impl NoteLinks {
    fn read(content: &str) -> Self {
        Self {
            links: extract_wikilinks_with_display(content),
            tags: extract_tags(content).into_iter().collect(),
            cover: cover_name(content),
            aliases: aliases(content),
        }
    }
}

/// A graph that is kept between questions and reads only the notes that changed.
#[derive(Debug, Default)]
pub struct LinkCache {
    graph: KnowledgeGraph,
    seen: HashMap<PathBuf, Stamp>,
}

impl LinkCache {
    /// The graph of exactly these notes. Only those with another stamp are read.
    pub fn refresh(&mut self, notes: Vec<(PathBuf, Stamp)>) -> &KnowledgeGraph {
        let is_changed = |(note, stamp): &&(PathBuf, Stamp)| self.seen.get(note) != Some(stamp);
        let changed: Vec<PathBuf> = notes.iter().filter(is_changed).map(|(note, _)| note.clone()).collect();
        let seen: HashMap<PathBuf, Stamp> = notes.into_iter().collect();
        let gone: HashSet<PathBuf> =
            self.seen.keys().filter(|note| !seen.contains_key(*note)).cloned().collect();
        if !gone.is_empty() {
            self.graph.remove_notes(&gone);
        }
        self.graph.reread(&changed);
        self.seen = seen;
        &self.graph
    }
}

impl KnowledgeGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears the index and re-indexes all provided `(path, content)` pairs.
    pub fn rebuild(&mut self, notes: &[(PathBuf, String)]) {
        self.forward.clear();
        self.forward_display.clear();
        self.backlinks.clear();
        self.tags.clear();
        self.aliases.clear();

        for (path, content) in notes {
            // The maps start empty, so skip `update_note`'s vault-wide stale-entry prune.
            // Duplicate paths would need it: the last one wins, as before.
            if self.forward.contains_key(path) {
                self.remove_note(path);
            }
            self.insert_note(path.clone(), content);
        }
    }

    /// Adds a note that is not in the graph yet. Faster than [`Self::update_note`].
    pub fn add_note(&mut self, path: PathBuf, content: &str) {
        self.insert_note(path, content);
    }

    /// Removes stale entries for `path` and re-indexes its wikilinks and tags.
    pub fn update_note(&mut self, path: PathBuf, content: &str) {
        self.remove_note(&path);
        self.insert_note(path, content);
    }

    fn insert_note(&mut self, path: PathBuf, content: &str) {
        self.insert(path, NoteLinks::read(content));
    }

    fn insert(&mut self, path: PathBuf, note: NoteLinks) {
        let links: Vec<String> = note.links.iter().map(|(key, _)| key.clone()).collect();
        for target in links.iter().chain(&note.cover) {
            insert_sorted_unique(self.backlinks.entry(target.clone()).or_default(), path.clone());
        }
        for tag in note.tags {
            insert_sorted_unique(self.tags.entry(tag).or_default(), path.clone());
        }
        for alias in note.aliases {
            self.aliases.entry(alias).or_insert_with(|| path.clone());
        }
        self.forward_display.insert(path.clone(), note.links);
        self.forward.insert(path, links);
    }

    /// Reads many notes at the same time. Most of it is waiting for the disk, and for the
    /// virus scanner when a file is opened for the first time.
    pub fn from_files(notes: &[PathBuf]) -> Self {
        let mut graph = Self::default();
        graph.add_files(notes);
        graph
    }

    /// Reads these notes again. Those that are gone are forgotten.
    pub fn reread(&mut self, notes: &[PathBuf]) {
        if notes.is_empty() {
            return;
        }
        self.remove_notes(&notes.iter().cloned().collect());
        self.add_files(notes);
    }

    fn add_files(&mut self, notes: &[PathBuf]) {
        let workers = std::thread::available_parallelism().map_or(4, |count| count.get().clamp(2, 8));
        let next = AtomicUsize::new(0);
        let read = || {
            let mut read = Vec::new();
            while let Some(path) = notes.get(next.fetch_add(1, Ordering::Relaxed)) {
                if let Ok(content) = crate::vault::read_note(path) {
                    read.push((path, NoteLinks::read(&content)));
                }
            }
            read
        };
        let mut all = if notes.len() < 16 {
            read()
        } else {
            std::thread::scope(|scope| {
                let workers: Vec<_> = (0..workers).map(|_| scope.spawn(read)).collect();
                workers.into_iter().flat_map(|worker| worker.join().unwrap_or_default()).collect()
            })
        };
        // The same order each time: of two notes with the same alias, the first one gets it.
        all.sort_unstable_by_key(|(path, _)| *path);
        for (path, links) in all {
            self.insert(path.clone(), links);
        }
    }

    /// Removes `path` from forward links, backlinks, and tags, dropping empty keys.
    pub fn remove_note(&mut self, path: &Path) {
        self.forward.remove(path);
        self.forward_display.remove(path);
        self.aliases.retain(|_, note| note != path);
        prune_path(&mut self.backlinks, path);
        prune_path(&mut self.tags, path);
    }

    /// Gives notes other paths. Links to them are found by their names, which must not change.
    pub fn rename_paths(&mut self, paths: &HashMap<PathBuf, PathBuf>) {
        for (old, new) in paths {
            if let Some(links) = self.forward.remove(old) {
                self.forward.insert(new.clone(), links);
            }
            if let Some(links) = self.forward_display.remove(old) {
                self.forward_display.insert(new.clone(), links);
            }
        }
        for note in self.aliases.values_mut() {
            if let Some(new) = paths.get(note) {
                note.clone_from(new);
            }
        }
        for notes in self.backlinks.values_mut().chain(self.tags.values_mut()) {
            let mut is_changed = false;
            for note in notes.iter_mut() {
                if let Some(new) = paths.get(note) {
                    note.clone_from(new);
                    is_changed = true;
                }
            }
            if is_changed {
                notes.sort();
            }
        }
    }

    /// Like [`Self::remove_note`] for many notes at once.
    pub fn remove_notes(&mut self, gone: &HashSet<PathBuf>) {
        self.forward.retain(|note, _| !gone.contains(note));
        self.forward_display.retain(|note, _| !gone.contains(note));
        self.aliases.retain(|_, note| !gone.contains(note));
        for map in [&mut self.backlinks, &mut self.tags] {
            map.retain(|_, notes| {
                notes.retain(|note| !gone.contains(note));
                !notes.is_empty()
            });
        }
    }

    /// Returns sorted note paths linking to `path`, or an empty slice if none exist.
    pub fn backlinks_for(&self, path: &Path) -> &[PathBuf] {
        let Some(key) = normalize_note_key(path) else {
            return &[];
        };
        self.backlinks.get(&key).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Returns sorted outgoing wikilink keys for `path`, or an empty slice if absent.
    pub fn outgoing_links(&self, path: &Path) -> &[String] {
        self.forward.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Returns sorted outgoing `(normalized_key, display_target)` wikilink pairs for `path`.
    pub fn outgoing_links_display(&self, path: &Path) -> &[(String, String)] {
        self.forward_display
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// Normalizes a note path to its trimmed lowercase file stem.
pub fn normalize_note_key(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?.trim();
    if stem.is_empty() {
        return None;
    }
    Some(stem.to_lowercase())
}

/// Extracts sorted, deduplicated `(normalized_lowercase_key, original_cased_target)` wikilink pairs.
pub fn extract_wikilinks_with_display(content: &str) -> Vec<(String, String)> {
    // These list everything, so they would hide the links people made.
    if crate::categories::is_index(content) {
        return Vec::new();
    }
    let text = extract_non_code_text(content);
    let mut links: BTreeMap<String, String> = BTreeMap::new();

    for cap in WIKILINK_RE.captures_iter(&text) {
        let Some(raw) = cap.get(1).map(|m| m.as_str()) else {
            continue;
        };
        let without_alias = raw.split('|').next().unwrap_or(raw);
        let without_fragment = without_alias.split('#').next().unwrap_or(without_alias);
        let trimmed = without_fragment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let len = trimmed.len();
        let display = if len >= 3 && trimmed.as_bytes()[len - 3..].eq_ignore_ascii_case(b".md") {
            trimmed[..len - 3].trim()
        } else {
            trimmed
        };
        if display.is_empty() {
            continue;
        }
        // `[[folder/Note]]` points to `Note`, the same key backlinks are looked up by.
        let stem = display.rsplit('/').next().map_or(display, str::trim);
        if stem.is_empty() {
            continue;
        }
        let key = stem.to_lowercase();
        links.entry(key).or_insert_with(|| display.to_string());
    }

    for path in file_links(content) {
        let stem = path.rsplit('/').next().unwrap_or(&path).trim().to_lowercase();
        if !stem.is_empty() {
            links.entry(stem).or_insert(path);
        }
    }

    links.into_iter().collect()
}

/// The names in `aliases` or `alias`, in lowercase like link targets.
fn aliases(content: &str) -> Vec<String> {
    if !content.starts_with("---") || !content.contains("\nalias") {
        return Vec::new();
    }
    let Some(properties) = crate::frontmatter::parse_frontmatter(content).0 else {
        return Vec::new();
    };
    let values = ["aliases", "alias"].into_iter().filter_map(|key| properties.get_property(key));
    values
        .flat_map(|value| {
            let value = value.trim().trim_start_matches('[').trim_end_matches(']').to_lowercase();
            value.split(',').map(|name| name.trim().trim_matches(['"', '\'']).to_string()).collect::<Vec<_>>()
        })
        .filter(|name| !name.is_empty())
        .collect()
}

/// Name of the cover picture, so that renaming its folder finds this note.
fn cover_name(content: &str) -> Option<String> {
    if !content.starts_with("---") || !content.contains("\ncover:") {
        return None;
    }
    let cover = crate::frontmatter::parse_frontmatter(content).0?.get_property("cover")?;
    let name = cover.trim_matches(['!', '[', ']']).rsplit(['/', '\\']).next()?.to_lowercase();
    (!name.is_empty()).then_some(name)
}

/// Points links at a renamed or moved note. `old` and `new` are vault-relative paths with
/// `/` and without `.md`. Folders, headings and display texts of the links are kept.
pub fn rewrite_links(content: &str, old: &str, new: &str) -> Option<String> {
    let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    let (old, old_name, new_name) = (old.to_lowercase(), name(old).to_lowercase(), name(new));
    retarget_links(content, |target| {
        let target = target.to_lowercase();
        if target == old && target.contains('/') {
            Some(new.to_string())
        } else {
            (target == old_name).then(|| new_name.clone())
        }
    })
}

/// Like `rewrite_links`, but only for links with the whole path, which mean no other note.
pub fn rewrite_paths(content: &str, old: &str, new: &str) -> Option<String> {
    let is_path = old.contains('/');
    retarget_links(content, |target| (is_path && target.to_lowercase() == old.to_lowercase()).then(|| new.to_string()))
}

/// Changes the targets of links. `retarget` gets a target without `.md`, heading and display
/// text, which are kept, and returns the new one or `None`. Returns `None` if nothing changed.
pub fn retarget_links(content: &str, retarget: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut changed = false;
    let result = WIKILINK_RE.replace_all(content, |caps: &regex::Captures<'_>| {
        let inner = &caps[1];
        let end = inner.find(['|', '#', '\\']).unwrap_or(inner.len());
        let (target, rest) = inner.split_at(end);
        let bare = target.trim();
        let has_extension = bare.to_lowercase().ends_with(".md");
        let bare = if has_extension { &bare[..bare.len() - 3] } else { bare };
        match retarget(bare).filter(|new| new != bare) {
            Some(new) => {
                changed = true;
                let extension = if has_extension { ".md" } else { "" };
                format!("[[{new}{extension}{rest}]]")
            }
            None => caps[0].to_string(),
        }
    });
    changed.then(|| result.into_owned())
}

/// Extracts sorted, deduplicated, normalized wikilink target keys from Markdown content.
pub fn extract_wikilinks(content: &str) -> Vec<String> {
    extract_wikilinks_with_display(content)
        .into_iter()
        .map(|(k, _)| k)
        .collect()
}

/// Extracts sorted, deduplicated, lowercase inline and frontmatter tags (without leading `#`).
pub fn extract_tags(content: &str) -> Vec<String> {
    let (fm, body) = crate::frontmatter::parse_frontmatter(content);
    let text = extract_non_code_text(&body);
    let mut tags = Vec::new();

    if let Some(fm) = fm {
        tags.extend(fm.tags());
    }

    for cap in TAG_RE.captures_iter(&text) {
        let Some(raw) = cap.get(1).map(|m| m.as_str()) else {
            continue;
        };
        if !raw.chars().any(|c| !c.is_ascii_digit()) {
            continue;
        }
        tags.push(raw.to_lowercase());
    }

    tags.sort();
    tags.dedup();
    tags
}

/// The targets of `[text](target)` and `![](target)` that are files of the vault, with their
/// path without `.md`.
fn file_links(content: &str) -> Vec<String> {
    if !content.contains("](") {
        return Vec::new();
    }
    Parser::new(content)
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                let target = local_target(&dest_url)?.0;
                let path = target.trim_start_matches("./").trim_start_matches("../").to_string();
                let is_note = path.to_lowercase().ends_with(".md");
                Some(if is_note { path[..path.len() - 3].to_string() } else { path })
            }
            _ => None,
        })
        .collect()
}

/// A link target as decoded path and the part after `#`, if it is a note or picture here.
fn local_target(target: &str) -> Option<(String, &str)> {
    let (path, part) = match target.find('#') {
        Some(at) => target.split_at(at),
        None => (target, ""),
    };
    let path = percent_decode(path).replace('\\', "/");
    let extension = path.rsplit_once('.')?.1.to_lowercase();
    let is_known =
        ["md", "png", "jpg", "jpeg", "gif", "bmp", "webp", "svg"].contains(&extension.as_str());
    (is_known && !path.contains(':') && !path.starts_with('/')).then_some((path, part))
}

/// `%20` and the like as text. Broken ones stay as written.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = text.get(i + 1..i + 3).filter(|_| bytes[i] == b'%');
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// The targets of all wikilinks as written, without heading and display text.
pub fn link_targets(content: &str) -> impl Iterator<Item = &str> {
    WIKILINK_RE.captures_iter(content).filter_map(|caps| {
        let inner = caps.get(1)?.as_str();
        let end = inner.find(['|', '#', '\\']).unwrap_or(inner.len());
        Some(inner[..end].trim())
    })
}

/// How files moved, for [`retarget_files`].
pub struct Moves<'a> {
    pub vault_root: &'a Path,
    /// The new path of a file, or `None` if it did not move.
    pub moved: &'a dyn Fn(&Path) -> Option<PathBuf>,
    /// Whether a file existed before the move.
    pub existed: &'a dyn Fn(&Path) -> bool,
}

/// `base` and a relative path as one path, without `..` in it.
fn join_plain(base: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = base.to_path_buf();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if !path.pop() {
                    return None;
                }
            }
            part => path.push(part),
        }
    }
    Some(path)
}

/// The way from a folder to a file, with `/`.
fn way_to(folder: &Path, file: &Path) -> String {
    let (from, to): (Vec<_>, Vec<_>) = (folder.components().collect(), file.components().collect());
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..".to_string(), from.len() - same);
    let down = to[same..].iter().map(|part| part.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

/// Changes `[text](path)`, `![](path)` and the `cover` of a note after files moved. `old` and
/// `new` are the folders of the note itself. Returns `None` if nothing changed.
pub fn retarget_files(content: &str, old: &Path, new: &Path, moves: &Moves<'_>) -> Option<String> {
    static FILE_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\]\((<[^>\r\n]+>|[^)\s]+)([ \t]+"[^"\r\n]*")?\)"#).expect("valid static regex")
    });
    static COVER_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^cover:[ \t]*([^\r\n]+)").expect("valid static regex"));
    let root = moves.vault_root;
    let follow = |target: &str, bases: &[(&Path, &Path)]| {
        let (path, part) = local_target(target)?;
        bases.iter().find_map(|(before, after)| {
            let file = join_plain(before, &path).filter(|file| (moves.existed)(file))?;
            let now = (moves.moved)(&file).unwrap_or_else(|| file.clone());
            let (was, is) = (way_to(before, &file), way_to(after, &now));
            Some((was != is).then_some((is, part.to_string())))
        })?
    };
    let mut changed = false;
    let mut result = FILE_LINK_RE.replace_all(content, |caps: &regex::Captures<'_>| {
        let written = &caps[1];
        let inside = written.strip_prefix('<').and_then(|w| w.strip_suffix('>'));
        let Some((path, part)) = follow(inside.unwrap_or(written), &[(old, new), (root, root)]) else {
            return caps[0].to_string();
        };
        changed = true;
        let title = caps.get(2).map_or("", |title| title.as_str());
        if inside.is_some() {
            format!("](<{path}{part}>{title})")
        } else {
            let path = path.replace('%', "%25").replace(' ', "%20").replace('(', "%28").replace(')', "%29");
            format!("]({path}{part}{title})")
        }
    });
    let properties_end = content.starts_with("---").then(|| result.find("\n---").unwrap_or(0));
    if let Some(end) = properties_end
        && let Some(caps) = COVER_RE.captures(&result[..end])
        && let Some(value) = caps.get(1)
    {
        let name = value.as_str().trim().trim_matches(['"', '\'', '!', '[', ']']);
        let attachments = root.join("attachments");
        if let Some((path, _)) = follow(name, &[(root, root), (old, new), (&attachments, &attachments)])
            && let Some(at) = value.as_str().find(name)
        {
            let start = value.start() + at;
            let mut text = result.to_string();
            text.replace_range(start..start + name.len(), &path);
            result = text.into();
            changed = true;
        }
    }
    changed.then(|| result.into_owned())
}

fn extract_non_code_text(content: &str) -> String {
    let mut buf = String::with_capacity(content.len());
    let mut in_code_block = false;

    for event in Parser::new(content) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                in_code_block = true;
                buf.push('\n');
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                buf.push('\n');
            }
            Event::Text(text) if !in_code_block => {
                buf.push_str(&text);
            }
            Event::Code(_) if !in_code_block => {
                // Sentinel prevents `` `code`#bad `` from matching start-of-string
                // while allowing `` `code` #good `` to match via its leading space.
                buf.push('.');
            }
            Event::SoftBreak | Event::HardBreak if !in_code_block => {
                buf.push('\n');
            }
            Event::Start(tag) if !in_code_block && is_block_start(&tag) => {
                buf.push('\n');
            }
            Event::End(tag_end) if !in_code_block && is_block_end(&tag_end) => {
                buf.push('\n');
            }
            _ => {}
        }
    }

    buf
}

fn is_block_start(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Paragraph
            | Tag::Heading { .. }
            | Tag::BlockQuote(_)
            | Tag::List(_)
            | Tag::Item
            | Tag::Table(_)
            | Tag::TableHead
            | Tag::TableRow
            | Tag::TableCell
    )
}

fn is_block_end(tag_end: &TagEnd) -> bool {
    matches!(
        tag_end,
        TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::Table
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::TableCell
    )
}

fn insert_sorted_unique(list: &mut Vec<PathBuf>, path: PathBuf) {
    if let Err(pos) = list.binary_search(&path) {
        list.insert(pos, path);
    }
}

fn prune_path(map: &mut HashMap<String, Vec<PathBuf>>, path: &Path) {
    map.retain(|_, paths| {
        if let Some(pos) = paths.iter().position(|p| p == path) {
            paths.remove(pos);
        }
        !paths.is_empty()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewriting_links_keeps_everything_else() {
        let text = "[[Old]] [[old|Shown]] [[A/Old#Part]] [[B/Old]] ![[Old.md]] [[Older]] a\\|[[Old\\|x]]";
        assert_eq!(
            rewrite_links(text, "A/Old", "A/New").as_deref(),
            Some("[[New]] [[New|Shown]] [[A/New#Part]] [[B/Old]] ![[New.md]] [[Older]] a\\|[[New\\|x]]")
        );
        // Moving keeps the name, so only links with the folder change.
        assert_eq!(
            rewrite_links("[[Old]] [[A/Old]]", "A/Old", "C/Old").as_deref(),
            Some("[[Old]] [[C/Old]]")
        );
        assert_eq!(rewrite_links("[[Other]]", "A/Old", "A/New"), None);
    }

    #[test]
    fn folder_links_count_as_backlinks() {
        let target = PathBuf::from("v/Skills/Claude Red.md");
        let mut graph = KnowledgeGraph::new();
        graph.rebuild(&[
            (target.clone(), String::new()),
            (PathBuf::from("v/Log.md"), "[[Skills/Claude Red|Red]] [[bad/]]".to_string()),
        ]);
        assert_eq!(graph.backlinks_for(&target), [PathBuf::from("v/Log.md")]);
    }

    #[test]
    fn rebuild_matches_incremental_updates() {
        let mut notes: Vec<(PathBuf, String)> = (0..40)
            .map(|i| {
                let body = format!("[[Note {}]] [[Hub]] #tag{} #all", (i * 7) % 40, i % 3);
                (PathBuf::from(format!("v/Note {i}.md")), body)
            })
            .collect();
        // Same path twice: only the last content may survive.
        notes.push((PathBuf::from("v/Note 3.md"), "[[Only This]] #last".to_string()));

        let mut rebuilt = KnowledgeGraph::new();
        rebuilt.rebuild(&notes);
        let mut updated = KnowledgeGraph::new();
        for (path, content) in &notes {
            updated.update_note(path.clone(), content);
        }

        assert_eq!(rebuilt.forward, updated.forward);
        assert_eq!(rebuilt.forward_display, updated.forward_display);
        assert_eq!(rebuilt.backlinks, updated.backlinks);
        assert_eq!(rebuilt.tags, updated.tags);
        assert_eq!(rebuilt.outgoing_links(Path::new("v/Note 3.md")), ["only this"]);
    }

    #[test]
    fn excludes_code_blocks_and_inline_code() {
        let md = "\
```markdown
[[FencedBacktick]] #fenced-tag
```

~~~
[[FencedTilde]] #tilde-tag
~~~

Inline `[[ignored]] #ignored` and `code`#notatag but `code` #valid and [[Real]].
";
        assert_eq!(extract_wikilinks(md), vec!["real"]);
        assert_eq!(extract_tags(md), vec!["valid"]);
    }

    #[test]
    fn normalizes_and_deduplicates_wikilinks() {
        let md = "\
[[Note]]
[[Note|My Alias]]
[[Note#Section]]
[[Note#^blk123]]
[[Note.MD]]
[[  Mixed Case.md | label ]]
[[#Same Note Heading]]
[[#^blk]]
[[]]
[[   ]]
[[.md]]
";
        assert_eq!(extract_wikilinks(md), vec!["mixed case", "note"]);
    }

    #[test]
    fn extracts_and_filters_inline_tags() {
        let md = "\
# Heading

Text with #rust and #nested/tag-1_a.
Consecutive #one #two.
URL https://example.com#frag should be ignored.
Numeric #1984 and #0 should be ignored.
Case #Rust/Iced normalizes.
";
        assert_eq!(
            extract_tags(md),
            vec!["nested/tag-1_a", "one", "rust", "rust/iced", "two"]
        );
    }

    #[test]
    fn rebuild_update_and_remove_maintain_sorted_backlinks_and_tags() {
        let a = PathBuf::from("notes/Alpha.md");
        let b = PathBuf::from("notes/Beta.md");
        let c = PathBuf::from("notes/Gamma.md");

        let mut graph = KnowledgeGraph::new();
        graph.rebuild(&[
            (c.clone(), "See [[Alpha]] and [[Beta]] #shared".to_string()),
            (a.clone(), "Links to [[Beta]] #rust".to_string()),
            (b.clone(), "No outgoing #shared".to_string()),
        ]);

        assert_eq!(graph.outgoing_links(&c), &["alpha", "beta"]);
        assert_eq!(graph.backlinks_for(&b), &[a.clone(), c.clone()]);
        assert_eq!(graph.backlinks_for(&a), &[c.clone()]);
        assert_eq!(graph.tags.get("shared").map(Vec::as_slice), Some(&[b.clone(), c.clone()][..]));

        // Update Gamma: drop Alpha + #shared, add Delta + #new.
        graph.update_note(c.clone(), "Now [[Delta]] #new");
        assert!(graph.backlinks_for(&a).is_empty());
        assert!(!graph.backlinks.contains_key("alpha"));
        assert_eq!(graph.backlinks_for(Path::new("Delta.md")), &[c.clone()]);
        assert_eq!(graph.tags.get("shared").map(Vec::as_slice), Some(&[b.clone()][..]));
        assert_eq!(graph.tags.get("new").map(Vec::as_slice), Some(&[c.clone()][..]));

        // Remove Beta and Gamma; empty buckets must be dropped.
        graph.remove_note(&b);
        graph.remove_note(&c);
        assert!(!graph.tags.contains_key("shared"));
        assert!(!graph.tags.contains_key("new"));
        assert!(!graph.backlinks.contains_key("delta"));
        assert!(!graph.forward.contains_key(&b));
        assert!(!graph.forward.contains_key(&c));
        assert!(!graph.forward_display.contains_key(&b));
        assert!(!graph.forward_display.contains_key(&c));
    }

    #[test]
    fn preserves_display_casing_for_outgoing_wikilinks() {
        let src = PathBuf::from("notes/Index.md");
        let md = "\
See [[Welcome|home]] and [[Roadmap Ideas#Q1]] and [[Spec.MD#^blk]].
Duplicate [[welcome]] keeps first casing.
";
        let mut graph = KnowledgeGraph::new();
        graph.update_note(src.clone(), md);

        assert_eq!(
            graph.outgoing_links(&src),
            &["roadmap ideas", "spec", "welcome"]
        );
        assert_eq!(
            graph.outgoing_links_display(&src),
            &[
                ("roadmap ideas".to_string(), "Roadmap Ideas".to_string()),
                ("spec".to_string(), "Spec".to_string()),
                ("welcome".to_string(), "Welcome".to_string()),
            ]
        );
    }

    #[test]
    fn extracts_frontmatter_tags_alongside_inline_tags() {
        let md = "\
---
title: Tagged
tags: [Rust, Shared]
---
Body with #inline and #shared tags.
";
        assert_eq!(extract_tags(md), vec!["inline", "rust", "shared"]);
    }

    #[test]
    fn file_links_count_and_follow_moves() {
        let links = extract_wikilinks("[a](../b/My%20note.md#H) ![](pic.PNG) [w](https://x.y/z.md) `[c](d.md)` [e](f.zip)");
        assert_eq!(links, ["my note", "pic.png"]);

        let root = Path::new("v");
        let files = ["a/n.md", "a/pic one.png", "b/x.md", "c/y.md"].map(|f| root.join(f));
        // Folder `a` became `z/a`.
        let moved = |file: &Path| file.strip_prefix(root.join("a")).ok().map(|f| root.join("z/a").join(f));
        let existed = |file: &Path| files.iter().any(|f| f == file);
        let moves = Moves { vault_root: root, moved: &moved, existed: &existed };
        // A note in `b` that links into the folder.
        let text = "[n](../a/n.md#P \"T\") [r](a/n.md) ![p](<../a/pic one.png>) [y](../c/y.md) [g](gone.md)";
        assert_eq!(
            retarget_files(text, &root.join("b"), &root.join("b"), &moves).as_deref(),
            Some("[n](../z/a/n.md#P \"T\") [r](z/a/n.md) ![p](<../z/a/pic one.png>) [y](../c/y.md) [g](gone.md)")
        );
        // A note that moved with the folder: only the way out of it changes.
        let text = "---\ncover: \"a/pic one.png\"\n---\n![p](pic%20one.png) [x](../b/x.md)\n";
        assert_eq!(
            retarget_files(text, &root.join("a"), &root.join("z/a"), &moves).as_deref(),
            Some("---\ncover: \"z/a/pic one.png\"\n---\n![p](pic%20one.png) [x](../../b/x.md)\n")
        );
        assert_eq!(retarget_files("[y](../c/y.md) x](", &root.join("b"), &root.join("b"), &moves), None);
    }

    #[test]
    fn aliases_follow_their_note() {
        let (a, b) = (PathBuf::from("A.md"), PathBuf::from("B.md"));
        let mut graph = KnowledgeGraph::new();
        graph.update_note(a.clone(), "---\naliases: [Big One, \"x\"]\n---\n");
        graph.update_note(b.clone(), "---\naliases:\n  - Two\n---\n");
        assert_eq!(graph.aliases.get("big one"), Some(&a));
        assert_eq!(graph.aliases.len(), 3);
        graph.rename_paths(&HashMap::from([(b, PathBuf::from("C.md"))]));
        assert_eq!(graph.aliases.get("two"), Some(&PathBuf::from("C.md")));
        graph.update_note(a, "text");
        assert_eq!(graph.aliases.len(), 1);
    }

    #[test]
    fn files_read_together_give_the_same_graph() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut one_by_one = KnowledgeGraph::new();
        let mut notes = Vec::new();
        for i in 0..60 {
            let path = dir.path().join(format!("N{i}.md"));
            let text = format!("---\naliases: [same, a{i}]\n---\n[[N{}]] [[N7]] #t{}", (i * 7) % 60, i % 5);
            crate::vault::write_note(&path, &text).expect("note");
            notes.push(path);
        }
        notes.sort();
        for path in &notes {
            one_by_one.add_note(path.clone(), &std::fs::read_to_string(path).expect("read"));
        }
        let same = |graph: &KnowledgeGraph, other: &KnowledgeGraph| {
            assert_eq!(graph.forward, other.forward);
            assert_eq!(graph.backlinks, other.backlinks);
            assert_eq!(graph.tags, other.tags);
            assert_eq!(graph.aliases, other.aliases);
        };
        same(&KnowledgeGraph::from_files(&notes), &one_by_one);

        let mut cache = LinkCache::default();
        let stamps = || crate::vault::scan_stamps(dir.path()).expect("scan");
        same(cache.refresh(stamps()), &one_by_one);
        crate::vault::write_note(&notes[3], "[[N9]] longer than before, with another size and time").expect("change");
        std::fs::remove_file(&notes[5]).expect("delete");
        let gone = notes.remove(5);
        let graph = cache.refresh(stamps());
        assert!(!graph.forward.contains_key(&gone));
        assert_eq!(graph.forward[&notes[3]], ["n9"]);
        same(graph, &KnowledgeGraph::from_files(&notes));
        // A note the user hides from AI tools disappears too.
        assert_eq!(cache.refresh(stamps()[..2].to_vec()).forward.len(), 2);
    }
}
