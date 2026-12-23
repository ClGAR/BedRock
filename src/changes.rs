//! What changed in a note, line by line: green for new lines, red for those that are gone.

use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{merge, snapshots, vault_config};

/// Lines kept to be shown.
const SHOWN: usize = 8;
const MAX_LETTERS: usize = 60;
/// What was written within this time is one change.
const ONE_CHANGE: i64 = 86_400;
/// Vault path of the list of deleted notes.
const REMOVED: &str = ".bedrock/removed.txt";
/// Deleted notes that are remembered.
const MAX_REMOVED: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub is_new: bool,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub added: usize,
    pub removed: usize,
    /// The first of these lines, in the order of the note.
    pub lines: Vec<Line>,
}

impl Changes {
    fn count(&mut self, line: &str, is_new: bool) {
        // An empty line says nothing.
        if line.trim().is_empty() {
            return;
        }
        *(if is_new { &mut self.added } else { &mut self.removed }) += 1;
        if self.lines.len() < SHOWN {
            let mut text: String = line.trim().chars().take(MAX_LETTERS).collect();
            if line.trim().chars().count() > MAX_LETTERS {
                text.push('…');
            }
            self.lines.push(Line { is_new, text });
        }
    }
}

pub fn between(old: &str, new: &str) -> Changes {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let mut changes = Changes::default();
    let (mut a, mut b) = (0, 0);
    for (same_a, same_b) in merge::matches(&old, &new).into_iter().chain([(old.len(), new.len())]) {
        old[a..same_a].iter().for_each(|line| changes.count(line, false));
        new[b..same_b].iter().for_each(|line| changes.count(line, true));
        (a, b) = (same_a + 1, same_b + 1);
    }
    changes
}

/// The last change of a note, compared with its history. `None` if nothing is known about it.
pub fn latest(vault_root: &Path, note: &Path, made: i64, changed: i64) -> Option<Changes> {
    let history = snapshots::list_snapshots(vault_root, note).unwrap_or_default();
    // A version is saved before a change, so the oldest one of that day is what was there.
    let is_recent = |version: &&snapshots::SnapshotInfo| (version.timestamp_ms / 1000) as i64 >= changed - ONE_CHANGE;
    let before = history.iter().take_while(is_recent).last();
    let is_new = changed - made < ONE_CHANGE;
    let old = match before {
        Some(version) if !is_new => std::fs::read_to_string(&version.path).ok()?,
        None if !is_new => return None,
        _ => String::new(),
    };
    Some(between(&old, &std::fs::read_to_string(note).ok()?))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub unix_secs: i64,
    pub lines: usize,
    /// From the vault, with `/`.
    pub path: String,
}

/// Remembers that a note is about to be deleted.
pub fn log_removed(vault_root: &Path, note: &Path) -> io::Result<()> {
    let lines = std::fs::read_to_string(note)?.lines().filter(|line| !line.trim().is_empty()).count();
    let path = vault_root.join(REMOVED);
    std::fs::create_dir_all(path.parent().unwrap_or(vault_root))?;
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    let mut file = std::fs::File::create(path)?;
    let known: Vec<&str> = old.lines().collect();
    for line in &known[known.len().saturating_sub(MAX_REMOVED - 1)..] {
        writeln!(file, "{line}")?;
    }
    writeln!(file, "{time}\t{lines}\t{}", vault_config::relative(vault_root, note))
}

/// Deleted notes that did not come back, oldest first.
pub fn removed(vault_root: &Path) -> Vec<Removed> {
    let log = std::fs::read_to_string(vault_root.join(REMOVED)).unwrap_or_default();
    let parse = |line: &str| {
        let mut parts = line.splitn(3, '\t');
        Some(Removed { unix_secs: parts.next()?.parse().ok()?, lines: parts.next()?.parse().ok()?, path: parts.next()?.to_string() })
    };
    log.lines().filter_map(parse).filter(|note| !vault_root.join(&note.path).exists()).collect()
}

/// Deleted notes that can come back, newest first.
pub fn recoverable(vault_root: &Path) -> Vec<Removed> {
    let mut notes: Vec<Removed> = Vec::new();
    for note in removed(vault_root).into_iter().rev() {
        let is_known = notes.iter().any(|known| known.path == note.path);
        if !is_known && is_inside(&note.path) && !versions(vault_root, &note.path).is_empty() {
            notes.push(note);
        }
    }
    notes
}

fn is_inside(path: &str) -> bool {
    !path.is_empty() && Path::new(path).components().all(|part| matches!(part, std::path::Component::Normal(_)))
}

fn versions(vault_root: &Path, path: &str) -> Vec<snapshots::SnapshotInfo> {
    snapshots::list_snapshots(vault_root, &vault_root.join(path)).unwrap_or_default()
}

/// Puts the last version of a deleted note back where it was.
pub fn bring_back(vault_root: &Path, path: &str) -> Result<std::path::PathBuf, String> {
    let versions = versions(vault_root, path);
    let last = versions.first().filter(|_| is_inside(path)).ok_or("No version of this note was kept")?;
    let note: std::path::PathBuf = vault_root.join(path).components().collect();
    if note.exists() {
        return Err("There is a note with this name again".to_string());
    }
    let folder = note.parent().unwrap_or(vault_root);
    std::fs::create_dir_all(folder).and_then(|()| std::fs::copy(&last.path, &note)).map_err(|err| err.to_string())?;
    Ok(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_lines_are_green_and_old_ones_red() {
        let changes = between("# A\n\none\ntwo\n", "# A\n\none\n2\nthree\n\n");
        assert_eq!((changes.added, changes.removed), (2, 1));
        let shown: Vec<(bool, &str)> = changes.lines.iter().map(|line| (line.is_new, line.text.as_str())).collect();
        assert_eq!(shown, [(false, "two"), (true, "2"), (true, "three")]);
        assert_eq!(between("a\r\nb", "a\nb"), Changes::default());
        let long = between("", &"word ".repeat(100).repeat(3));
        assert!(long.lines[0].text.chars().count() <= MAX_LETTERS + 1);
    }

    #[test]
    fn a_change_is_compared_with_the_version_before_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (root, note) = (dir.path(), dir.path().join("A.md"));
        std::fs::write(&note, "one\n").expect("note");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("time").as_secs() as i64;
        let old = now - 10 * ONE_CHANGE;
        assert_eq!(latest(root, &note, old, now), None, "nothing is known");
        assert_eq!(latest(root, &note, now, now).map(|new| new.added), Some(1));
        snapshots::create_snapshot(root, &note).expect("version");
        std::fs::write(&note, "two\nthree\n").expect("note");
        snapshots::create_snapshot(root, &note).expect("version");
        std::fs::write(&note, "two\nthree\nfour\n").expect("note");
        let changes = latest(root, &note, old, now).expect("changes");
        assert_eq!((changes.added, changes.removed), (3, 1));

        log_removed(root, &note).expect("log");
        assert!(removed(root).is_empty(), "still there");
        std::fs::remove_file(&note).expect("remove");
        let gone = removed(root);
        assert_eq!((gone[0].path.as_str(), gone[0].lines), ("A.md", 3));
    }

    #[test]
    fn a_deleted_note_comes_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let note = root.join("a").join("N.md");
        std::fs::create_dir(root.join("a")).expect("folder");
        for text in ["one", "two"] {
            std::fs::write(&note, text).expect("write");
            snapshots::create_snapshot(root, &note).expect("version");
            log_removed(root, &note).expect("log");
        }
        assert!(recoverable(root).is_empty(), "it is still there");
        std::fs::remove_dir_all(root.join("a")).expect("delete");
        let gone = recoverable(root);
        assert_eq!((gone.len(), gone[0].path.as_str()), (1, "a/N.md"));
        assert_eq!(bring_back(root, "a/N.md"), Ok(note.clone()));
        assert_eq!(std::fs::read_to_string(&note).expect("read"), "two");
        assert!(recoverable(root).is_empty() && bring_back(root, "a/N.md").is_err() && bring_back(root, "../x.md").is_err());
    }
}
