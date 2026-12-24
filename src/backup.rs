//! Plain copies of all notes in another folder. Each can be opened as a vault like any other.
//! The automatic ones share the files that did not change, so they need little space.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backup {
    pub folder: PathBuf,
    pub files: usize,
    /// Files that could not be read, from the vault.
    pub missed: Vec<PathBuf>,
}

/// How many automatic backups stay: the latest ones, and the last one of each month before.
const LATEST: usize = 7;
const MONTHS: usize = 3;
/// Says which vault the backups beside it belong to.
const OWNER: &str = "backup of.txt";
/// Backups on the computer itself stop at this size. Another drive has no limit.
pub const MOST_HERE: u64 = 2 * 1024 * 1024 * 1024;

struct Entry {
    path: PathBuf,
    len: u64,
    changed: SystemTime,
}

/// All files of a folder, by path. What cannot be read goes to `missed`.
fn files(root: &Path, folder: &Path, found: &mut Vec<Entry>, missed: &mut Vec<PathBuf>) {
    let relative = |path: &Path| path.strip_prefix(root).unwrap_or(path).to_path_buf();
    let Ok(entries) = std::fs::read_dir(folder) else {
        missed.push(relative(folder));
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(about) = entry.metadata() else {
            missed.push(relative(&path));
            continue;
        };
        if about.is_symlink() || entry.file_name() == ".git" {
            continue;
        }
        if about.is_dir() {
            files(root, &path, found, missed);
        } else {
            let changed = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            found.push(Entry { path: relative(&path), len: about.len(), changed });
        }
    }
}

/// USB drives often keep times only to two seconds.
fn is_same(note: &Entry, kept: &Entry) -> bool {
    let apart = note.changed.duration_since(kept.changed).unwrap_or_else(|err| err.duration());
    let is_rounded = kept.changed.duration_since(SystemTime::UNIX_EPOCH).is_ok_and(|time| time.subsec_nanos() % 10_000_000 == 0);
    note.len == kept.len && (apart.is_zero() || is_rounded && apart <= Duration::from_secs(2))
}

/// The folder in `place` with the backups of this vault, also when others have the same name.
fn folder_of(place: &Path, vault: &Path) -> Option<PathBuf> {
    let name = vault.file_name().map_or_else(|| "Notes".to_string(), |name| name.to_string_lossy().into_owned());
    let owner = vault.to_string_lossy();
    for number in 1..100 {
        let folder = place.join(if number == 1 { name.clone() } else { format!("{name} ({number})") });
        if !folder.exists() || std::fs::read_to_string(folder.join(OWNER)).is_ok_and(|text| text.trim() == owner) {
            return Some(folder);
        }
    }
    None
}

/// Days with a finished backup, the oldest first.
fn days(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let names = entries.filter(|entry| entry.path().is_dir()).map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut days: Vec<String> = names.filter(|name| crate::templates::is_valid_date(name)).collect();
    days.sort();
    days
}

/// The day of the latest automatic backup.
pub fn latest(vault: &Path, place: &Path) -> Option<String> {
    days(&folder_of(place, &vault.canonicalize().ok()?)?).pop()
}

/// Backups that are not needed anymore.
fn extra(days: &[String]) -> Vec<&String> {
    let older = days.len().saturating_sub(LATEST);
    let mut months: Vec<&str> = Vec::new();
    let mut extra = Vec::new();
    for day in days[..older].iter().rev() {
        let month = &day[..7];
        if months.contains(&month) || months.len() == MONTHS {
            extra.push(day);
        } else {
            months.push(month);
        }
    }
    extra
}

/// Makes the backup of a day in `place`, or nothing if it is there or no file changed since the
/// last one. A half-finished one never looks like a real one.
pub fn daily(vault: &Path, place: &Path, today: &str, most_bytes: u64) -> Result<Option<Backup>, String> {
    let problem = |err: io::Error| format!("The backup is not complete: {err}");
    let real = |path: &Path| path.canonicalize().map_err(|err| format!("{}: {err}", path.display()));
    let vault = real(vault)?;
    if real(place)?.starts_with(&vault) {
        return Err("The folder for backups belongs to your notes. Choose one outside of them".to_string());
    }
    let folder = folder_of(place, &vault).ok_or("There are too many backups with this name")?;
    let days = days(&folder);
    if days.iter().any(|day| day == today) {
        return Ok(None);
    }
    let (mut notes, mut missed) = (Vec::new(), Vec::new());
    files(&vault, &vault, &mut notes, &mut missed);
    if notes.is_empty() {
        return Ok(None);
    }
    let last = days.last().map(|day| folder.join(day));
    let mut kept = Vec::new();
    if let Some(last) = &last {
        files(last, last, &mut kept, &mut Vec::new());
    }
    let kept: std::collections::HashMap<&Path, &Entry> = kept.iter().map(|entry| (entry.path.as_path(), entry)).collect();
    let old = |note: &Entry| kept.get(note.path.as_path()).is_some_and(|kept| is_same(note, kept));
    if last.is_some() && missed.is_empty() && notes.len() == kept.len() && notes.iter().all(old) {
        return Ok(None);
    }
    if notes.iter().filter(|note| !old(note)).map(|note| note.len).sum::<u64>() > most_bytes {
        return Err("Your notes are too large for a backup on this computer. Choose a folder on another drive".to_string());
    }
    std::fs::create_dir_all(&folder).map_err(problem)?;
    std::fs::write(folder.join(OWNER), vault.to_string_lossy().as_bytes()).map_err(problem)?;
    let part = folder.join("unfinished");
    if part.exists() {
        std::fs::remove_dir_all(&part).map_err(problem)?;
    }
    let mut backup = Backup { folder: folder.join(today), files: 0, missed };
    let done = notes.iter().try_for_each(|note| {
        let (from, to) = (vault.join(&note.path), part.join(&note.path));
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let kept = last.as_ref().map(|last| last.join(&note.path));
        // Not every drive can share files between folders.
        let is_shared = old(note) && kept.as_ref().is_some_and(|kept| std::fs::hard_link(kept, &to).is_ok());
        if !is_shared {
            if std::fs::File::open(&from).is_err() {
                // Better the version of the last backup than none.
                if let Some(kept) = kept {
                    let _ = std::fs::hard_link(&kept, &to).or_else(|_| std::fs::copy(&kept, &to).map(drop));
                }
                backup.missed.push(note.path.clone());
                return Ok(());
            }
            std::fs::copy(&from, &to)?;
        }
        backup.files += 1;
        Ok(())
    });
    if let Err(err) = done.and_then(|()| std::fs::rename(&part, &backup.folder)) {
        let _ = std::fs::remove_dir_all(&part);
        return Err(problem(err));
    }
    let days = self::days(&folder);
    for day in extra(&days) {
        let _ = std::fs::remove_dir_all(folder.join(day));
    }
    Ok(Some(backup))
}

/// Copies the vault into a new folder called `name` in `place`. Nothing there is replaced.
pub fn copy(vault: &Path, place: &Path, name: &str) -> Result<Backup, String> {
    let real = |path: &Path| path.canonicalize().map_err(|err| format!("{}: {err}", path.display()));
    let (vault, inside) = (real(vault)?, real(place)?);
    if inside.starts_with(&vault) {
        return Err("This folder belongs to your notes. Choose one outside of them, like on a USB drive".to_string());
    }
    let mut folder = place.join(name);
    let mut number = 2;
    while folder.exists() {
        folder = place.join(format!("{name} ({number})"));
        number += 1;
    }
    let mut backup = Backup { folder: folder.clone(), ..Backup::default() };
    copy_folder(&vault, &vault, &folder, &mut backup).map_err(|err| format!("The backup is not complete: {err}"))?;
    Ok(backup)
}

/// Fails when nothing can be written, for example because the drive is full.
fn copy_folder(vault: &Path, from: &Path, to: &Path, backup: &mut Backup) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    let Ok(entries) = std::fs::read_dir(from) else {
        backup.missed.push(from.strip_prefix(vault).unwrap_or(from).to_path_buf());
        return Ok(());
    };
    for entry in entries.flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        let Ok(kind) = entry.file_type() else { continue };
        // A link could lead anywhere, and the history of Git is not part of the notes.
        if kind.is_symlink() || entry.file_name() == ".git" {
            continue;
        }
        if kind.is_dir() {
            copy_folder(vault, &path, &target, backup)?;
        } else if std::fs::File::open(&path).is_err() {
            backup.missed.push(path.strip_prefix(vault).unwrap_or(&path).to_path_buf());
        } else {
            std::fs::copy(&path, &target)?;
            backup.files += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daily_backup_is_made_only_when_something_changed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (vault, place) = (dir.path().join("Notes"), dir.path().join("Backups"));
        std::fs::create_dir_all(vault.join("a")).expect("vault");
        std::fs::create_dir(&place).expect("place");
        let daily = |day: &str| daily(&vault, &place, day, 1000);
        assert_eq!(daily("2026-01-01"), Ok(None), "nothing to keep");
        std::fs::write(vault.join("one.md"), "one").expect("note");
        std::fs::write(vault.join("a/two.md"), "two").expect("note");
        std::fs::create_dir_all(place.join("Notes/unfinished/old")).expect("stopped before");
        std::fs::write(place.join("Notes").join(OWNER), vault.canonicalize().expect("vault").to_string_lossy().as_bytes()).expect("owner");
        let first = daily("2026-01-01").expect("works").expect("made");
        assert_eq!((first.files, first.missed.len()), (2, 0));
        assert!(!place.join("Notes/unfinished").exists());
        assert_eq!(daily("2026-01-01"), Ok(None));
        assert_eq!(daily("2026-01-02"), Ok(None), "nothing changed");
        std::fs::write(vault.join("one.md"), "one more").expect("note");
        let second = daily("2026-01-03").expect("works").expect("made");
        let read = |backup: &Backup, name: &str| std::fs::read_to_string(backup.folder.join(name)).expect("file");
        assert_eq!([read(&first, "one.md"), read(&second, "one.md"), read(&second, "a/two.md")], ["one", "one more", "two"]);
        std::fs::remove_file(vault.join("a/two.md")).expect("remove");
        let third = daily("2026-01-04").expect("works").expect("made");
        assert!(!third.folder.join("a/two.md").exists() && second.folder.join("a/two.md").exists());
        assert_eq!(latest(&vault, &place).as_deref(), Some("2026-01-04"));

        // Another vault of the same name gets its own folder.
        let other = dir.path().join("x/Notes");
        std::fs::create_dir_all(&other).expect("vault");
        std::fs::write(other.join("mine.md"), "mine").expect("note");
        let made = super::daily(&other, &place, "2026-01-04", 1000).expect("works").expect("made");
        assert!(made.folder.starts_with(place.join("Notes (2)")));

        std::fs::write(vault.join("big.md"), "x".repeat(2000)).expect("note");
        assert!(daily("2026-01-05").is_err(), "too large");
        assert!(super::daily(&vault, &vault.join("a"), "2026-01-05", 1000).is_err(), "never into the notes");
        assert!(super::daily(&vault, &dir.path().join("unplugged"), "2026-01-05", 1000).is_err());
    }

    #[test]
    fn a_week_and_three_months_are_kept() {
        let mut days = Vec::new();
        for month in 1..=6 {
            days.extend((1..=28).map(|day| format!("2026-{month:02}-{day:02}")));
        }
        let gone = extra(&days);
        let kept: Vec<&str> = days.iter().filter(|day| !gone.contains(day)).map(String::as_str).collect();
        assert_eq!(kept[..4], ["2026-04-28", "2026-05-28", "2026-06-21", "2026-06-22"]);
        assert_eq!(kept.len(), LATEST + MONTHS);
        assert!(extra(&days[..LATEST]).is_empty());
    }

    #[test]
    fn everything_is_copied_and_nothing_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (vault, place) = (dir.path().join("Notes"), dir.path().join("Drive"));
        for (file, text) in [("Ä note.md", "one"), ("a/b/c.md", "two"), (".bedrock/vault.txt", "x"), (".git/config", "no")] {
            let file = vault.join(file);
            std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
            std::fs::write(file, text).expect("file");
        }
        std::fs::create_dir(&place).expect("place");
        let first = copy(&vault, &place, "Backup").expect("first");
        assert_eq!((first.files, first.missed.len()), (3, 0));
        assert_eq!(std::fs::read_to_string(first.folder.join("a/b/c.md")).expect("copy"), "two");
        assert!(first.folder.join("Ä note.md").is_file() && !first.folder.join(".git").exists());
        let second = copy(&vault, &place, "Backup").expect("second");
        assert_eq!(second.folder, place.join("Backup (2)"));
        assert!(copy(&vault, &vault.join("a"), "Backup").is_err(), "never into the notes");
        assert!(!vault.join("a").join("Backup").exists());
    }
}
