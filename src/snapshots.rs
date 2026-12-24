//! Rolling per-note snapshots stored under `<vault_root>/.bedrock/snapshots/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_SNAPSHOTS_PER_NOTE: usize = 20;
/// While someone types, a version is kept this often.
const TYPING_PAUSE_MS: u128 = 10 * 60 * 1000;
/// Shorter notes have nothing worth a version of its own when text goes away.
const SMALL_NOTE: usize = 200;

static SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub id: String,
    pub timestamp_ms: u128,
    pub path: PathBuf,
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn snapshot_dir(vault_root: &Path, note_path: &Path) -> PathBuf {
    let rel = note_path.strip_prefix(vault_root).unwrap_or(note_path);
    // `a/b` and `a\b` are the same path on Windows and must have the same history.
    let rel: PathBuf = rel.components().collect();
    let rel_str = rel.to_string_lossy();
    let hash = fnv1a_64(rel_str.as_bytes());
    let sanitized: String = rel_str
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Folder names are limited to 255 characters; the hash keeps cut names unique.
    let readable = &sanitized[..sanitized.len().min(200)];
    let key = format!("{readable}-{hash:016x}");
    vault_root.join(".bedrock").join("snapshots").join(key)
}

/// Keeps the history of a note that got another path. Without this it would be lost, because
/// it is stored under the path.
pub fn move_history(vault_root: &Path, old: &Path, new: &Path) {
    let (from, to) = (snapshot_dir(vault_root, old), snapshot_dir(vault_root, new));
    if from == to || !from.is_dir() || fs::rename(&from, &to).is_ok() {
        return;
    }
    // Another note had this path before: put both histories together.
    for entry in fs::read_dir(&from).into_iter().flatten().flatten() {
        let _ = fs::rename(entry.path(), to.join(entry.file_name()));
    }
    let _ = fs::remove_dir(&from);
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn parse_snapshot_id(stem: &str) -> Option<u128> {
    let (ts_str, _) = stem.split_once('-')?;
    ts_str.parse::<u128>().ok()
}

/// Deletes versions until `kept` are left. The first one of a day is how the note was the day
/// before, so it stays longer than the others. The newest half always stays.
fn prune(vault_root: &Path, note_path: &Path, kept: usize) -> io::Result<()> {
    let mut versions = list_snapshots(vault_root, note_path)?;
    if versions.len() <= kept {
        return Ok(());
    }
    let offset = i128::from(crate::templates::utc_offset_seconds()) * 1000;
    let day = |version: &SnapshotInfo| (version.timestamp_ms as i128 + offset).div_euclid(86_400_000);
    while versions.len() > kept {
        let last = versions.len() - 1;
        // Newest first, so the first one of a day has another day behind it.
        let is_first = |at: usize| at == last || day(&versions[at]) != day(&versions[at + 1]);
        let victim = (kept / 2..=last).rev().find(|at| !is_first(*at)).unwrap_or(last);
        let _ = fs::remove_file(&versions.remove(victim).path);
    }
    Ok(())
}

/// Keeps the saved text of a note before typed text takes its place: every ten minutes, and
/// when half of the note goes away at once. Returns whether a version was made.
pub fn keep_before_typing(vault_root: &Path, note_path: &Path, new: &str) -> io::Result<bool> {
    let Ok(file) = fs::metadata(note_path) else {
        return Ok(false);
    };
    let old_len = usize::try_from(file.len()).unwrap_or(usize::MAX);
    let is_cut = old_len >= SMALL_NOTE && new.len() < old_len / 2;
    let newest = list_snapshots(vault_root, note_path)?.into_iter().next();
    // The first words of a new note are not a version yet.
    let made = file.created().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| time.as_millis());
    let last = newest.as_ref().map_or(made, |version| version.timestamp_ms.max(made));
    if !is_cut && now_ms().saturating_sub(last) < TYPING_PAUSE_MS {
        return Ok(false);
    }
    let old = fs::read(note_path)?;
    let is_known = newest.is_some_and(|version| fs::read(version.path).is_ok_and(|text| text == old));
    if is_known || old == new.as_bytes() || old.trim_ascii().is_empty() {
        return Ok(false);
    }
    create_snapshot(vault_root, note_path).map(|version| version.is_some())
}

/// Creates a snapshot copy of `note_path` and deletes versions beyond the number to keep.
/// Returns `Ok(None)` if `note_path` does not exist.
pub fn create_snapshot(vault_root: &Path, note_path: &Path) -> io::Result<Option<SnapshotInfo>> {
    if !note_path.exists() {
        return Ok(None);
    }

    let dir = snapshot_dir(vault_root, note_path);
    fs::create_dir_all(&dir)?;

    let ts = now_ms();
    let seq = SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!("{ts}-{seq:04}");
    let path = dir.join(format!("{id}.md"));

    let data = fs::read(note_path)?;
    fs::write(&path, data)?;

    let kept = crate::vault_config::VaultConfig::load(vault_root)
        .map_or(MAX_SNAPSHOTS_PER_NOTE, |config| config.snapshots_kept);
    prune(vault_root, note_path, kept)?;

    Ok(Some(SnapshotInfo {
        id,
        timestamp_ms: ts,
        path,
    }))
}

/// Lists snapshots for `note_path`, newest first (descending by `id`).
pub fn list_snapshots(vault_root: &Path, note_path: &Path) -> io::Result<Vec<SnapshotInfo>> {
    let dir = snapshot_dir(vault_root, note_path);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_md = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md"));
        if !is_md {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(timestamp_ms) = parse_snapshot_id(stem) else {
            continue;
        };
        out.push(SnapshotInfo {
            id: stem.to_string(),
            timestamp_ms,
            path,
        });
    }

    out.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(out)
}

/// Restores a snapshot to `note_path` after backing up the current note content.
pub fn restore_snapshot(
    vault_root: &Path,
    note_path: &Path,
    snapshot_id: &str,
) -> io::Result<String> {
    if snapshot_id.is_empty()
        || snapshot_id.contains('/')
        || snapshot_id.contains('\\')
        || snapshot_id.contains("..")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid snapshot id",
        ));
    }

    let snap_path = snapshot_dir(vault_root, note_path).join(format!("{snapshot_id}.md"));
    let content = crate::vault::read_note(&snap_path)?;
    create_snapshot(vault_root, note_path)?;
    crate::vault::write_note(note_path, &content)?;
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{read_note, write_note};

    #[test]
    fn create_and_list_snapshots_newest_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let note = root.join("notes").join("demo.md");

        assert!(create_snapshot(root, &note).expect("missing note").is_none());

        write_note(&note, "v1").expect("write v1");
        let s1 = create_snapshot(root, &note)
            .expect("snap 1")
            .expect("some s1");

        write_note(&note, "v2").expect("write v2");
        let s2 = create_snapshot(root, &note)
            .expect("snap 2")
            .expect("some s2");

        let list = list_snapshots(root, &note).expect("list");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, s2.id);
        assert_eq!(list[1].id, s1.id);
    }

    #[test]
    fn typing_keeps_a_version_now_and_then() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let note = root.join("a.md");
        let keep = |new: &str| keep_before_typing(root, &note, new).expect("keep");
        assert!(!keep("x"), "there is no note yet");
        write_note(&note, "h").expect("write");
        assert!(!keep("he"), "a new note");

        let long = "one line\n".repeat(50);
        write_note(&note, &long).expect("write");
        assert!(!keep(&format!("{long}more")));
        assert!(keep("one"), "most of the text goes away");
        write_note(&note, "one").expect("write");
        assert!(!keep("on"));

        // The last version is from an hour ago.
        let old = list_snapshots(root, &note).expect("list").remove(0);
        fs::rename(&old.path, old.path.with_file_name(format!("{}-0000.md", now_ms() - 3_600_000))).expect("rename");
        let made = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        set_created(&note, made);
        assert!(keep("one two"));
        assert!(!keep("one two three"), "only every ten minutes");
        let list = list_snapshots(root, &note).expect("list");
        assert_eq!(list.len(), 2);
        assert_eq!(read_note(&list[0].path).expect("version"), "one");
        assert_eq!(read_note(&list[1].path).expect("version"), long);
    }

    #[cfg(windows)]
    fn set_created(note: &Path, time: SystemTime) {
        use std::os::windows::fs::FileTimesExt;
        let file = fs::File::options().write(true).open(note).expect("open");
        file.set_times(fs::FileTimes::new().set_created(time)).expect("time");
    }

    #[test]
    fn the_first_version_of_a_day_stays_longer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let note = root.join("a.md");
        let folder = snapshot_dir(root, &note);
        fs::create_dir_all(&folder).expect("folder");
        const DAY: u128 = 86_400_000;
        let today = now_ms() / DAY * DAY;
        // Three days with ten versions each, a minute apart, around noon here.
        let noon = 43_200_000 - crate::templates::utc_offset_seconds() as i128 * 1000;
        for day in 1..=3 {
            for minute in 0..10 {
                let time = (today - day * DAY) as i128 + noon + minute * 60_000;
                fs::write(folder.join(format!("{time}-0000.md")), "x").expect("version");
            }
        }
        prune(root, &note, 10).expect("prune");
        let left: Vec<i128> = list_snapshots(root, &note).expect("list").iter().map(|version| version.timestamp_ms as i128).collect();
        assert_eq!(left.len(), 10);
        for day in 1..=3 {
            assert!(left.contains(&((today - day * DAY) as i128 + noon)), "the first one of day {day}");
        }
        assert_eq!(left[0], (today - DAY) as i128 + noon + 9 * 60_000);
        prune(root, &note, 0).expect("prune");
        assert!(list_snapshots(root, &note).expect("list").is_empty());
    }

    #[test]
    fn rolling_cap_prunes_oldest_at_20() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let note = root.join("cap.md");

        let mut ids = Vec::new();
        for i in 0..25 {
            write_note(&note, &format!("version {i}")).expect("write version");
            let info = create_snapshot(root, &note)
                .expect("create snap")
                .expect("some info");
            ids.push(info.id);
        }

        let list = list_snapshots(root, &note).expect("list");
        assert_eq!(list.len(), MAX_SNAPSHOTS_PER_NOTE);
        assert_eq!(list[0].id, ids[24]);
        assert_eq!(list[MAX_SNAPSHOTS_PER_NOTE - 1].id, ids[0], "how the note was before today");
    }

    #[test]
    fn restore_snapshot_recovers_content_and_backs_up_current() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let note = root.join("restore.md");

        write_note(&note, "original").expect("write original");
        let s1 = create_snapshot(root, &note)
            .expect("snap 1")
            .expect("some s1");

        write_note(&note, "edited").expect("write edited");
        let restored = restore_snapshot(root, &note, &s1.id).expect("restore");
        assert_eq!(restored, "original");
        assert_eq!(read_note(&note).expect("read restored"), "original");

        let list = list_snapshots(root, &note).expect("list");
        assert_eq!(list.len(), 2);
        let backup = read_note(&list[0].path).expect("read backup");
        assert_eq!(backup, "edited");

        assert!(restore_snapshot(root, &note, "../evil").is_err());
    }

    #[test]
    fn history_follows_a_note_to_its_new_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let (a, b) = (root.join("a.md"), root.join("sub").join("b.md"));
        fs::create_dir_all(root.join("sub")).expect("folder");
        for (note, text) in [(&a, "one"), (&b, "two")] {
            fs::write(note, text).expect("note");
            create_snapshot(root, note).expect("snapshot");
        }
        let c = root.join("c.md");
        move_history(root, &a, &c);
        fs::rename(&a, &c).expect("rename");
        assert_eq!(list_snapshots(root, &c).expect("list").len(), 1);
        assert!(list_snapshots(root, &a).expect("list").is_empty());
        move_history(root, &c, &b);
        assert_eq!(list_snapshots(root, &b).expect("list").len(), 2);
        move_history(root, &root.join("none.md"), &b);
    }
}
