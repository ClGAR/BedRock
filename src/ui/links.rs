//! Links and pictures in Markdown text: `[text](target)`, `<https://…>`, plain addresses,
//! `![[picture.png|300]]` and `![text](picture.png)`, and what opening one does.

use std::path::{Component, Path, PathBuf};

use super::platform;

/// Longest link text or target that is looked for, so odd lines stay fast to read.
const MAX_PART: usize = 2000;

/// A picture in a note, as written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PictureRef {
    pub target: String,
    /// The text to show in place of the picture.
    pub label: String,
    /// Width, or width and height, in the note.
    pub size: Option<(u32, Option<u32>)>,
}

/// A link found at the start of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link<'a> {
    pub text: &'a str,
    pub target: String,
    /// Bytes of the whole link.
    pub len: usize,
}

/// The end of a bracket that opened at byte `0`, with nested ones inside.
fn closing(text: &str, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0;
    let mut is_escaped = false;
    for (i, byte) in text.bytes().enumerate().take(MAX_PART) {
        match byte {
            _ if is_escaped => is_escaped = false,
            b'\\' => is_escaped = true,
            b if b == open => depth += 1,
            b if b == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Reads `[text](target "title")` at the start of `text`.
pub fn parse_link(text: &str) -> Option<Link<'_>> {
    let end = text.starts_with('[').then(|| closing(text, b'[', b']')).flatten()?;
    let rest = &text[end + 1..];
    let close = rest.starts_with('(').then(|| closing(rest, b'(', b')')).flatten()?;
    let inside = rest[1..close].trim();
    let target = match inside.strip_prefix('<') {
        Some(inside) => inside.split_once('>')?.0,
        // A title follows after a space, in quotes.
        None => match inside.find([' ', '\t']) {
            Some(space) if inside[space..].trim_start().starts_with(['"', '\'']) => &inside[..space],
            _ => inside,
        },
    };
    (!target.is_empty()).then(|| Link {
        text: &text[1..end],
        target: target.to_string(),
        len: end + 1 + close + 1,
    })
}

/// Reads `<https://…>` or a plain address at the start of `text`.
pub fn parse_address(text: &str) -> Option<Link<'_>> {
    let is_address = |text: &str| {
        let start = text.get(..8).unwrap_or(text).to_ascii_lowercase();
        ["https://", "http://"].iter().any(|scheme| {
            start.starts_with(scheme) && text.len() > scheme.len()
        })
    };
    if let Some(inside) = text.strip_prefix('<') {
        let end = inside.find('>')?;
        let address = &inside[..end];
        let is_valid = is_address(address) && !address.contains(char::is_whitespace);
        return is_valid.then(|| Link { text: address, target: address.to_string(), len: end + 2 });
    }
    if !is_address(text) {
        return None;
    }
    let end = text
        .find(|c: char| c.is_whitespace() || c.is_control() || "<>\"`|".contains(c))
        .unwrap_or(text.len());
    let mut address = &text[..end];
    // Punctuation at the end belongs to the sentence, and so does a bracket that was opened
    // before the address.
    while let Some(last) = address.chars().next_back() {
        let is_extra = match last {
            ')' => address.matches(')').count() > address.matches('(').count(),
            ']' => address.matches(']').count() > address.matches('[').count(),
            _ => ".,;:!?'*_~=".contains(last),
        };
        if !is_extra {
            break;
        }
        address = &address[..address.len() - last.len_utf8()];
    }
    is_address(address).then(|| Link {
        text: address,
        target: address.to_string(),
        len: address.len(),
    })
}

fn parse_size(text: &str) -> Option<(u32, Option<u32>)> {
    let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| (1..=10_000).contains(n));
    match text.split_once(['x', 'X']) {
        Some((width, height)) => Some((number(width)?, Some(number(height)?))),
        None => Some((number(text)?, None)),
    }
}

/// Reads a picture at the start of `text`. Returns it with its length in bytes.
pub fn parse_picture(text: &str) -> Option<(PictureRef, usize)> {
    let link = text.strip_prefix('!')?;
    if let Some(inside) = link.strip_prefix("[[") {
        let end = inside.find("]]")?;
        let mut parts = inside[..end].split('|');
        let target = parts.next().unwrap_or_default().split('#').next().unwrap_or_default().trim();
        if !is_picture_name(target) {
            return None;
        }
        // `\|` inside tables leaves the backslash at the end of the name.
        let target = target.trim_end_matches('\\');
        let size = parts.next_back().and_then(parse_size);
        let label = target.rsplit('/').next().unwrap_or(target).to_string();
        return Some((PictureRef { target: target.to_string(), label, size }, end + 5));
    }
    let Link { text: label, target, len } = parse_link(link)?;
    let is_online = matches!(resolve_target(&target), Target::Web(_));
    if !is_online && !is_picture_name(&target) {
        return None;
    }
    let (label, size) = match label.rsplit_once('|') {
        Some((label, size)) if parse_size(size).is_some() => (label, parse_size(size)),
        _ if parse_size(label).is_some() => ("", parse_size(label)),
        _ => (label, None),
    };
    let label = match label.trim() {
        "" => target.rsplit('/').next().unwrap_or(&target),
        label => label,
    };
    let picture = PictureRef { label: label.to_string(), target, size };
    Some((picture, len + 1))
}

fn is_picture_name(name: &str) -> bool {
    let name = name.trim_end_matches('\\');
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    ["avif"].iter().any(|known| extension.eq_ignore_ascii_case(known))
        || platform::is_picture(Path::new(name))
}

/// Takes the pictures of the vault out of a line. Returns the text without them, or `None`
/// if there are none.
pub fn split_pictures(line: &str) -> Option<(String, Vec<PictureRef>)> {
    if !line.contains("![") {
        return None;
    }
    let (mut text, mut pictures) = (String::with_capacity(line.len()), Vec::new());
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let code = rest
            .strip_prefix('`')
            .and_then(|inside| inside.find('`'))
            .map(|end| end + 2);
        let picture = parse_picture(rest)
            .filter(|(picture, _)| !matches!(resolve_target(&picture.target), Target::Web(_)));
        let taken = match (code, picture) {
            (Some(len), _) => len,
            (None, Some((picture, len))) => {
                pictures.push(picture);
                rest = &rest[len..];
                continue;
            }
            _ => c.len_utf8(),
        };
        text.push_str(&rest[..taken]);
        rest = &rest[taken..];
    }
    (!pictures.is_empty()).then_some((text, pictures))
}

/// What a link points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// An address for the browser or mail program.
    Web(String),
    /// A note, without the part after `#`.
    Note(String),
    /// Another file on this computer.
    File(String),
    /// A kind of link that is not opened.
    Unsupported,
}

pub use crate::graph::percent_decode;

/// Whether a path is on another computer. Even looking for `\\server\share` would send the
/// Windows sign-in to that server. Windows takes both slashes, also mixed.
pub fn is_on_network(path: &str) -> bool {
    path.trim_start().replace('\\', "/").starts_with("//")
}

pub fn resolve_target(target: &str) -> Target {
    let target = target.trim();
    let scheme = target
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .filter(|scheme| {
            // One letter is a drive, as in `C:/`.
            scheme.len() > 1
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        });
    let path = match scheme.as_deref() {
        Some("http" | "https" | "mailto") => {
            let is_clean = !target.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"');
            return if is_clean { Target::Web(target.to_string()) } else { Target::Unsupported };
        }
        Some("file") => target["file:".len()..].strip_prefix("///").unwrap_or("//"),
        Some(_) => return Target::Unsupported,
        None => target,
    };
    let path = percent_decode(path);
    if is_on_network(&path) || path.contains(char::is_control) {
        return Target::Unsupported;
    }
    let bare = path.split('#').next().unwrap_or_default();
    let name = bare.rsplit(['/', '\\']).next().unwrap_or(bare);
    match name.rsplit_once('.') {
        _ if bare.is_empty() => Target::Unsupported,
        Some((_, extension)) if extension.eq_ignore_ascii_case("md") => Target::Note(bare.to_string()),
        Some(_) => Target::File(path),
        None => Target::Note(bare.to_string()),
    }
}

/// Joins a relative path without touching the disk. `None` for a path with a drive or root,
/// and for one that leaves `base` more often than it is deep.
fn join_relative(base: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = base.to_path_buf();
    for part in Path::new(relative).components() {
        match part {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !path.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(path)
}

/// Places a relative link can point to: next to the note, then from the vault folder.
pub fn candidates(vault_root: &Path, note: &Path, target: &str) -> Vec<PathBuf> {
    let folder = note.parent().unwrap_or(vault_root);
    [folder, vault_root].iter().filter_map(|base| join_relative(base, target)).collect()
}

/// The picture file for a link. Only files inside the vault are used. A name alone is found
/// in any folder, like Obsidian does. Reads the disk, so call it on a worker thread.
pub fn find_picture(vault_root: &Path, note: &Path, target: &str) -> Option<PathBuf> {
    let (Target::File(target) | Target::Note(target)) = resolve_target(target) else {
        return None;
    };
    let mut places = candidates(vault_root, note, &target);
    places.extend(join_relative(&vault_root.join("attachments"), &target));
    let is_inside = |path: &PathBuf| path.starts_with(vault_root) && path.is_file();
    if let Some(found) = places.into_iter().find(is_inside) {
        return Some(found);
    }
    let wanted = target.replace('\\', "/").to_lowercase();
    let name = wanted.rsplit('/').next()?;
    let mut found: Vec<PathBuf> = walkdir::WalkDir::new(vault_root)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || !entry.file_type().is_dir()
                || !crate::vault::is_hidden_folder(&entry.file_name().to_string_lossy())
        })
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file() && entry.file_name().to_string_lossy().to_lowercase() == name
        })
        .map(walkdir::DirEntry::into_path)
        .collect();
    // A folder in the link must fit; among several, the one closest to the vault folder wins.
    found.retain(|path| path.to_string_lossy().replace('\\', "/").to_lowercase().ends_with(&wanted));
    found.sort_by_key(|path| (path.components().count(), path.clone()));
    found.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_never_asks_another_computer() {
        for bad in ["//srv/s/a.txt", r"\\srv\s\a.txt", r"/\srv\s\a.txt", r"\/srv/s/a.txt", "file:///%5C/srv/s/a.txt", "%2F%5Csrv/s/a.txt", "file://srv/s/a.txt"] {
            assert_eq!(resolve_target(bad), Target::Unsupported, "{bad}");
        }
    }

    #[test]
    fn links_are_read_with_titles_brackets_and_spaces() {
        let read = |text: &'static str| parse_link(text).map(|l| (l.text, l.target, l.len));
        assert_eq!(read("[a](https://x.y) b"), Some(("a", "https://x.y".into(), 16)));
        assert_eq!(read("[a [b]](u(1)) c"), Some(("a [b]", "u(1)".into(), 13)));
        assert_eq!(read("[a](u \"T\")"), Some(("a", "u".into(), 10)));
        assert_eq!(read("[a](<b c.md>)"), Some(("a", "b c.md".into(), 13)));
        assert_eq!(read("[a](My note.md)"), Some(("a", "My note.md".into(), 15)));
        for text in ["[a]", "[a] (b)", "[a](", "[a]()", "[ ] task", "[[N]]", "a"] {
            assert_eq!(read(text), None, "{text}");
        }
        let long = "[".repeat(100_000);
        assert_eq!(parse_link(&long), None);
    }

    #[test]
    fn addresses_end_before_the_punctuation_of_the_sentence() {
        for (text, address) in [
            ("https://a.b/c.", "https://a.b/c"),
            ("https://a.b/c): x", "https://a.b/c"),
            ("https://a.b/x_(y) z", "https://a.b/x_(y)"),
            ("https://a.b?q=1&r=2, z", "https://a.b?q=1&r=2"),
            ("HTTP://A.b|c", "HTTP://A.b"),
            ("https://a.b**", "https://a.b"),
            ("<https://a.b/c.> x", "https://a.b/c."),
        ] {
            assert_eq!(parse_address(text).map(|l| l.target).as_deref(), Some(address), "{text}");
        }
        for text in ["https://", "http", "httpsx://a", "<br>", "<https://a b>", "ftp://a.b", "é"] {
            assert_eq!(parse_address(text), None, "{text}");
        }
    }

    #[test]
    fn pictures_are_read_in_both_forms() {
        let read = |text: &str| parse_picture(text).map(|(p, len)| (p.target, p.label, p.size, len));
        assert_eq!(read("![[a b.png]] x"), Some(("a b.png".into(), "a b.png".into(), None, 12)));
        assert_eq!(
            read("![[f/a.jpg|T|300x20]]"),
            Some(("f/a.jpg".into(), "a.jpg".into(), Some((300, Some(20))), 21))
        );
        assert_eq!(read("![[a.png\\|50]]"), Some(("a.png".into(), "a.png".into(), Some((50, None)), 14)));
        assert_eq!(read("![Hi|90](a.png)"), Some(("a.png".into(), "Hi".into(), Some((90, None)), 15)));
        assert_eq!(read("![](d/a.webp)"), Some(("d/a.webp".into(), "a.webp".into(), None, 13)));
        assert!(read("![b](https://img.shields.io/x)").is_some());
        for text in ["![[Note]]", "![[a.pdf]]", "![a](b.md)", "[[a.png]]", "!", "![["] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn pictures_are_taken_out_of_a_line() {
        let (text, pictures) = split_pictures("A ![[a.png]] é `![[no.png]]` ![](b.jpg)").expect("two");
        assert_eq!(text, "A  é `![[no.png]]` ");
        assert_eq!(pictures.iter().map(|p| p.target.as_str()).collect::<Vec<_>>(), ["a.png", "b.jpg"]);
        assert_eq!(split_pictures("![b](https://x.y/a.png) ![[Note]]"), None);
    }

    #[test]
    fn only_harmless_targets_are_opened() {
        let web = |t: &str| Target::Web(t.to_string());
        assert_eq!(resolve_target("https://a.b/c?d=%20"), web("https://a.b/c?d=%20"));
        assert_eq!(resolve_target("MAILTO:a@b.c"), web("MAILTO:a@b.c"));
        assert_eq!(resolve_target("My%20note.md#Part"), Target::Note("My note.md".into()));
        assert_eq!(resolve_target("folder/Note"), Target::Note("folder/Note".into()));
        assert_eq!(resolve_target("C:/a%20b.mp4"), Target::File("C:/a b.mp4".into()));
        assert_eq!(resolve_target("file:///C:/a.mp4"), Target::File("C:/a.mp4".into()));
        for bad in [
            "javascript:alert(1)", "ms-settings:x", "obsidian://open", "file://server/a", "",
            "\\\\server\\a.png", "//server/a.png", "%5c%5cserver/a.png", "#part", "https://a b", "a\nb.md",
        ] {
            assert_eq!(resolve_target(bad), Target::Unsupported, "{bad}");
        }
        assert_eq!(percent_decode("100% %zz %C3%A9 %"), "100% %zz é %");
        assert_eq!(percent_decode("%é"), "%é");
    }

    #[test]
    fn pictures_are_found_only_inside_the_vault() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("vault");
        for folder in ["sub/deep", "attachments", ".hidden"] {
            std::fs::create_dir_all(root.join(folder)).expect("folder");
        }
        for file in ["../out.png", "sub/a b.png", "sub/deep/Name.PNG", "attachments/c.png", ".hidden/h.png"] {
            std::fs::write(root.join(file), "x").expect("file");
        }
        let note = root.join("sub").join("Note.md");
        let find = |target: &str| {
            find_picture(&root, &note, target).map(|p| p.strip_prefix(&root).expect("inside").to_path_buf())
        };
        assert_eq!(find("a%20b.png"), Some(PathBuf::from("sub/a b.png")));
        assert_eq!(find("../attachments/c.png"), Some(PathBuf::from("attachments/c.png")));
        assert_eq!(find("c.png"), Some(PathBuf::from("attachments/c.png")));
        assert_eq!(find("name.png"), Some(PathBuf::from("sub/deep/Name.PNG")));
        assert_eq!(find("deep/Name.PNG"), Some(PathBuf::from("sub/deep/Name.PNG")));
        let outside = dir.path().join("out.png").to_string_lossy().into_owned();
        for bad in ["../../out.png", "out.png", "h.png", "other/name.png", &outside, "https://a.b/c.png"] {
            assert_eq!(find(bad), None, "{bad}");
        }
    }
}
