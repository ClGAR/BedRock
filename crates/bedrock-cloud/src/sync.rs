//! Keeps a vault and a remote place the same. Compares three states: how it was after the last
//! sync, how it is here, and how it is there. No text is ever overwritten without a copy.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

use bedrock::vault_config::VaultConfig;
use bedrock::{merge, snapshots, vault};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::crypto;
use crate::events;
use crate::remote::{Committed, MARKER, Remote, RemoteFile, Result};
use crate::time;

/// The settings of the vault, the only hidden file that can be synced.
const SETTINGS: &str = ".bedrock/vault.txt";

/// What is synced. Notes, canvases and bases always are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub images: bool,
    pub pdf: bool,
    pub audio: bool,
    pub video: bool,
    pub other: bool,
    pub settings: bool,
    pub max_mb: u64,
    pub excluded: Vec<String>,
}

impl Default for Filter {
    fn default() -> Self {
        Self { images: true, pdf: true, audio: true, video: false, other: false, settings: true, max_mb: 25, excluded: Vec::new() }
    }
}

impl Filter {
    fn wants(&self, path: &str) -> bool {
        if path == SETTINGS {
            return self.settings;
        }
        if bedrock::vault_config::is_inside_any(path, &self.excluded) {
            return false;
        }
        let extension = path.rsplit_once('.').map(|(_, extension)| extension.to_lowercase()).unwrap_or_default();
        match extension.as_str() {
            "md" | "canvas" | "base" => true,
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "avif" | "heic" => self.images,
            "pdf" => self.pdf,
            "mp3" | "wav" | "m4a" | "ogg" | "flac" | "3gp" | "opus" => self.audio,
            "mp4" | "webm" | "mov" | "mkv" | "avi" | "ogv" => self.video,
            _ => self.other,
        }
    }
}

/// Whether a path from the cloud may become a file here.
fn is_safe(path: &str) -> bool {
    if path == SETTINGS {
        return true;
    }
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    path.len() < 2000
        && path.split('/').all(|part| {
            let stem = part.split('.').next().unwrap_or_default().trim_end().to_lowercase();
            let is_port = (stem.starts_with("com") || stem.starts_with("lpt")) && stem.chars().count() == 4;
            !part.is_empty()
                && part.len() <= 255
                && !vault::is_hidden_folder(part)
                && !part.ends_with(['.', ' '])
                && !part.starts_with(' ')
                && !part.chars().any(|c| c.is_control() || "<>:\"|?*\\".contains(c))
                && !RESERVED.contains(&stem.as_str())
                && !is_port
        })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Known {
    /// Hash of the content here.
    hash: String,
    /// The same content there.
    id: String,
}

/// What this device remembers of the last sync.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub head: Option<String>,
    files: BTreeMap<String, Known>,
    /// Hashes of unchanged files, by time and size.
    #[serde(default)]
    seen: HashMap<String, (u64, u64, String)>,
}

impl State {
    pub fn load(path: &Path) -> Self {
        // Without it, everything is compared again, which loses nothing.
        fs::read(path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let data = serde_json::to_vec(self).map_err(|err| err.to_string())?;
        vault::write_safely(path, &data).map_err(|err| format!("the sync state could not be saved: {err}"))
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    pub uploaded: Vec<String>,
    pub downloaded: Vec<String>,
    pub deleted_here: Vec<String>,
    pub deleted_there: Vec<String>,
    pub merged: Vec<String>,
    /// Copies with the version of the other device.
    pub conflicts: Vec<String>,
    pub skipped: Vec<String>,
}

impl Report {
    pub fn changes(&self) -> usize {
        self.uploaded.len() + self.downloaded.len() + self.deleted_here.len() + self.deleted_there.len() + self.merged.len()
    }
}

pub struct Sync<'a> {
    pub root: &'a Path,
    pub remote: &'a dyn Remote,
    pub filter: &'a Filter,
    pub device: &'a str,
    /// Deleted and replaced files go here.
    pub trash: &'a Path,
    pub state_file: &'a Path,
    pub allow_deletes: bool,
    pub is_dry_run: bool,
}

#[derive(Debug, PartialEq)]
enum Action {
    Upload,
    Download,
    DeleteHere,
    DeleteThere,
    /// Changed on both sides.
    Both,
    /// Gone on both sides.
    Forget,
}

fn decide(before: Option<&Known>, here: Option<&String>, there: Option<&String>) -> Option<Action> {
    let is_same_here = before.map(|known| &known.hash) == here;
    let is_same_there = before.map(|known| &known.id) == there;
    match (is_same_here, is_same_there) {
        (true, true) => None,
        (false, true) => Some(if here.is_some() { Action::Upload } else { Action::DeleteThere }),
        (true, false) => Some(if there.is_some() { Action::Download } else { Action::DeleteHere }),
        (false, false) => Some(match (here, there) {
            // A change is worth more than a deletion.
            (Some(_), None) => Action::Upload,
            (None, Some(_)) => Action::Download,
            (None, None) => Action::Forget,
            (Some(_), Some(_)) => Action::Both,
        }),
    }
}

fn planned<'a>(plan: &'a [(String, Action)], action: &'a Action) -> impl Iterator<Item = &'a String> {
    plan.iter().filter(move |(_, planned)| planned == action).map(|(path, _)| path)
}

/// How many files are gone and did not come back at another place, with the same content or,
/// as links can change on the way, with the same name. A file that comes back counts once.
fn still_gone(mut gone: Vec<(&String, Option<String>)>, mut new: Vec<(&String, Option<String>)>) -> usize {
    let name_of = |path: &str| path.rsplit('/').next().map(str::to_lowercase);
    for is_by_name in [false, true] {
        let key = |(path, content): &(&String, Option<String>)| if is_by_name { name_of(path) } else { content.clone() };
        let mut arrived: HashMap<Option<String>, usize> = HashMap::new();
        for file in &new {
            *arrived.entry(key(file)).or_default() += 1;
        }
        let mut used: HashMap<Option<String>, usize> = HashMap::new();
        gone.retain(|file| match arrived.get_mut(&key(file)) {
            Some(left) if *left > 0 => {
                *left -= 1;
                *used.entry(key(file)).or_default() += 1;
                false
            }
            _ => true,
        });
        new.retain(|file| match used.get_mut(&key(file)) {
            Some(left) if *left > 0 => {
                *left -= 1;
                false
            }
            _ => true,
        });
    }
    gone.len()
}

/// `a/Note.md` becomes `a/Note.conflict-20261231-235959.md`.
fn conflict_name(path: &str, time: i64, is_taken: impl Fn(&str) -> bool) -> String {
    let stamp = time::compact(time).replace('T', "-");
    let stamp = stamp.trim_end_matches('Z');
    let (folder, name) = path.rsplit_once('/').map_or(("", path), |(folder, name)| (folder, name));
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let slash = if folder.is_empty() { "" } else { "/" };
    let dot = if extension.is_empty() { "" } else { "." };
    (0..)
        .map(|number| if number == 0 { String::new() } else { format!("-{number}") })
        .map(|number| format!("{folder}{slash}{stem}.conflict-{stamp}{number}{dot}{extension}"))
        .find(|name| !is_taken(name))
        .unwrap_or_default()
}

/// Files that go up together. Each group is a finished state, so a long first sync can stop
/// and go on later.
const GROUP_FILES: usize = 400;
const GROUP_BYTES: usize = 24 * 1024 * 1024;
const READERS: usize = 6;

impl Sync<'_> {
    fn local(&self, path: &str) -> PathBuf {
        self.root.join(path.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    /// Refuses places that lead out of the vault through a linked folder.
    fn target(&self, path: &str) -> Result<PathBuf> {
        let target = self.local(path);
        let mut folder = target.parent();
        while let Some(inner) = folder.filter(|folder| *folder != self.root) {
            if !inner.starts_with(self.root) || fs::symlink_metadata(inner).is_ok_and(|file| file.file_type().is_symlink()) {
                return Err(format!("{path} is in a linked folder"));
            }
            folder = inner.parent();
        }
        Ok(target)
    }

    fn scan(&self, state: &mut State, report: &mut Report) -> Result<BTreeMap<String, String>> {
        let mut found = BTreeMap::new();
        let mut seen = HashMap::new();
        let is_open = |entry: &walkdir::DirEntry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0
                || !entry.file_type().is_dir()
                || !vault::is_hidden_folder(&name)
                || entry.depth() == 1 && name == ".bedrock"
        };
        let too_large = self.filter.max_mb.saturating_mul(1024 * 1024);
        for entry in WalkDir::new(self.root).into_iter().filter_entry(is_open) {
            // A folder that cannot be read must not look as if its files were deleted.
            let entry = entry.map_err(|err| format!("the vault could not be read completely: {err}"))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = bedrock::vault_config::relative(self.root, entry.path());
            if !is_safe(&path) || !self.filter.wants(&path) {
                continue;
            }
            let file = entry.metadata().map_err(|err| format!("{path} could not be read: {err}"))?;
            if file.len() > too_large {
                report.skipped.push(format!("{path}: larger than {} MB", self.filter.max_mb));
                continue;
            }
            let time = file.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            let time = time.map_or(0, |time| time.as_nanos() as u64);
            let hash = match state.seen.get(&path) {
                Some((known_time, size, hash)) if *known_time == time && *size == file.len() => hash.clone(),
                _ => {
                    let data = fs::read(entry.path()).map_err(|err| format!("{path} could not be read: {err}"))?;
                    crypto::hex(&crypto::sha256(&data))
                }
            };
            // A file changed in the last moments could change again within the same time stamp.
            let now = UNIX_EPOCH.elapsed().map_or(0, |time| time.as_nanos() as u64);
            if now.saturating_sub(time) > 2_000_000_000 {
                seen.insert(path.clone(), (time, file.len(), hash.clone()));
            }
            found.insert(path, hash);
        }
        state.seen = seen;
        Ok(found)
    }

    fn hash_here(&self, path: &str) -> Option<String> {
        fs::read(self.local(path)).ok().map(|data| crypto::hex(&crypto::sha256(&data)))
    }

    /// Keeps the current version before it is replaced or deleted.
    fn keep_copy(&self, path: &str) -> Result<()> {
        let file = self.local(path);
        if path.ends_with(".md") && snapshots::create_snapshot(self.root, &file).is_ok() {
            return Ok(());
        }
        let copy = self.trash.join(time::compact(time::now())).join(path.replace('/', std::path::MAIN_SEPARATOR_STR));
        let wrong = |err: std::io::Error| format!("no copy of {path} could be made: {err}");
        if let Some(folder) = copy.parent() {
            fs::create_dir_all(folder).map_err(wrong)?;
        }
        fs::copy(&file, &copy).map(|_| ()).map_err(wrong)
    }

    /// What may be written here of a file from the cloud.
    fn accepted(&self, path: &str, data: Vec<u8>) -> Result<Vec<u8>> {
        if path != SETTINGS || !self.local(path).exists() {
            return Ok(data);
        }
        let ours = VaultConfig::load(self.root).map_err(|err| format!("{path}: {err}"))?;
        Ok(ours.keep_ai_rules(&String::from_utf8_lossy(&data)).into_bytes())
    }

    /// Writes a file if it is still as it was when the vault was read.
    fn write_here(&self, path: &str, data: &[u8], expected: Option<&String>) -> Result<bool> {
        let target = self.target(path)?;
        if self.hash_here(path).as_ref() != expected {
            return Ok(false);
        }
        if expected.is_some() {
            self.keep_copy(path)?;
        }
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder).map_err(|err| format!("{path}: {err}"))?;
        }
        vault::write_safely(&target, data).map_err(|err| format!("{path} could not be written: {err}"))?;
        Ok(true)
    }

    fn delete_here(&self, path: &str, expected: Option<&String>) -> Result<bool> {
        let target = self.target(path)?;
        if self.hash_here(path).as_ref() != expected {
            return Ok(false);
        }
        self.keep_copy(path)?;
        if path.ends_with(".md") {
            let _ = bedrock::changes::log_removed(self.root, &target);
        }
        fs::remove_file(&target).map_err(|err| format!("{path} could not be deleted: {err}"))?;
        // Folders that are empty now came with the file.
        let mut folder = target.parent();
        while let Some(inner) = folder.filter(|folder| *folder != self.root && folder.starts_with(self.root)) {
            if fs::remove_dir(inner).is_err() {
                break;
            }
            folder = inner.parent();
        }
        Ok(true)
    }

    /// Reads several files at the same time, in the order they were asked for.
    fn read_all(&self, files: &[RemoteFile], text: &str, done_before: usize, all: usize) -> Result<Vec<Vec<u8>>> {
        let next = AtomicUsize::new(0);
        let read = || {
            let mut read = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(file) = files.get(i) else {
                    return Ok::<_, String>(read);
                };
                read.push((i, self.remote.read(file)?));
            }
        };
        let mut found = std::thread::scope(|scope| {
            let readers: Vec<_> = (0..READERS.min(files.len())).map(|_| scope.spawn(read)).collect();
            let mut found = Vec::with_capacity(files.len());
            for reader in readers {
                found.extend(reader.join().map_err(|_| "a download stopped".to_string())??);
            }
            Ok::<_, String>(found)
        })?;
        found.sort_by_key(|(i, _)| *i);
        events::progress(text, done_before + files.len(), all);
        Ok(found.into_iter().map(|(_, data)| data).collect())
    }

    pub fn run(&self, state: &mut State) -> Result<Report> {
        let mut report = Report::default();
        for _ in 0..6 {
            if self.run_once(state, &mut report)? {
                return Ok(report);
            }
            // Another device was faster: compare again with what it did.
        }
        Err("other devices are changing this vault all the time. Try again later".to_string())
    }

    /// Returns `false` if the remote changed in the meantime.
    fn run_once(&self, state: &mut State, report: &mut Report) -> Result<bool> {
        events::progress("Comparing", 0, 0);
        report.skipped.clear();
        let head = self.remote.head()?;
        if head.is_none() && state.head.is_some() {
            return Err("the notes in the cloud are gone. Connect this vault again to upload everything".to_string());
        }
        let here = self.scan(state, report)?;
        let mut there: BTreeMap<String, String> = BTreeMap::new();
        for file in head.as_deref().map(|head| self.remote.list(head)).transpose()?.unwrap_or_default() {
            if file.path == MARKER || !self.filter.wants(&file.path) {
                continue;
            }
            if is_safe(&file.path) {
                there.insert(file.path, file.id);
            } else {
                report.skipped.push(format!("{}: this name does not work on Windows", file.path));
            }
        }
        // Too large files are neither deleted nor downloaded again.
        let is_skipped = |path: &str| report.skipped.iter().any(|line| line.strip_prefix(path).is_some_and(|rest| rest.starts_with(':')));
        let skipped: BTreeSet<String> = there.keys().chain(state.files.keys()).filter(|path| is_skipped(path)).cloned().collect();

        let paths: BTreeSet<&String> = here.keys().chain(there.keys()).chain(state.files.keys()).collect();
        let mut plan: Vec<(String, Action)> = Vec::new();
        for path in paths {
            if skipped.contains(path) || !self.filter.wants(path) {
                continue;
            }
            if let Some(action) = decide(state.files.get(path), here.get(path), there.get(path)) {
                plan.push((path.clone(), action));
            }
        }
        // Windows cannot have `a.md` and `A.md` in one folder.
        let mut names: HashMap<String, &String> = HashMap::new();
        let mut twins = BTreeSet::new();
        let is_deletion = |action: &Action| matches!(action, Action::DeleteHere | Action::DeleteThere | Action::Forget);
        let leaving: BTreeSet<String> =
            plan.iter().filter(|(_, action)| is_deletion(action)).map(|(path, _)| path.clone()).collect();
        for path in here.keys().chain(there.keys()).filter(|path| !leaving.contains(*path)) {
            if let Some(other) = names.insert(path.to_lowercase(), path)
                && other != path
            {
                twins.insert(if here.contains_key(path) { other.clone() } else { path.clone() });
            }
        }
        for path in twins {
            plan.retain(|(other, _)| *other != path);
            report.skipped.push(format!("{path}: another file has the same name with other capital letters"));
        }
        self.check_deletions(&plan, state, &here, &there)?;
        if self.is_dry_run {
            for (path, action) in plan {
                match action {
                    Action::Upload => report.uploaded.push(path),
                    Action::Download => report.downloaded.push(path),
                    Action::DeleteHere => report.deleted_here.push(path),
                    Action::DeleteThere => report.deleted_there.push(path),
                    Action::Both => report.merged.push(path),
                    Action::Forget => {}
                }
            }
            return Ok(true);
        }

        let mut uploads: BTreeSet<String> = BTreeSet::new();
        let mut removals: Vec<String> = Vec::new();
        // Deletions first: a renamed file can come back with other capital letters.
        for (path, action) in &plan {
            match action {
                Action::Upload => {
                    uploads.insert(path.clone());
                }
                Action::DeleteThere => removals.push(path.clone()),
                Action::Forget => {
                    state.files.remove(path);
                }
                // The AI rules are in it. Ours goes back up.
                Action::DeleteHere if path == SETTINGS => {
                    state.files.remove(path);
                    uploads.insert(path.clone());
                }
                Action::DeleteHere if self.delete_here(path, here.get(path))? => {
                    state.files.remove(path);
                    report.deleted_here.push(path.clone());
                }
                _ => {}
            }
        }
        let incoming: Vec<(&String, bool)> = plan
            .iter()
            .filter(|(_, action)| matches!(action, Action::Download | Action::Both))
            .map(|(path, action)| (path, *action == Action::Both))
            .collect();
        for (number, group) in incoming.chunks(64).enumerate() {
            let files: Vec<RemoteFile> =
                group.iter().map(|(path, _)| RemoteFile { path: (*path).clone(), id: there[*path].clone() }).collect();
            let contents = self.read_all(&files, "Downloading", number * 64, incoming.len())?;
            for ((path, is_both), data) in group.iter().zip(contents) {
                let id = there[*path].clone();
                let data = if *is_both { data } else { self.accepted(path, data)? };
                if *is_both {
                    self.bring_together(path, &data, id, here.get(*path), state, &mut uploads, report)?;
                } else if self.write_here(path, &data, here.get(*path))? {
                    state.files.insert((*path).clone(), Known { hash: crypto::hex(&crypto::sha256(&data)), id });
                    report.downloaded.push((*path).clone());
                }
            }
            state.save(self.state_file)?;
        }
        state.save(self.state_file)?;
        self.send(head, uploads.into_iter().collect(), removals, state, report)
    }

    /// Many deletions at once are more often an accident than a wish.
    /// A note that only moved to another folder is not one of them.
    fn check_deletions(
        &self,
        plan: &[(String, Action)],
        state: &State,
        here: &BTreeMap<String, String>,
        there: &BTreeMap<String, String>,
    ) -> Result<()> {
        if self.allow_deletes || self.is_dry_run {
            return Ok(());
        }
        let known = state.files.len();
        let content_here = |known: &Known| known.hash.clone();
        let content_there = |known: &Known| known.id.clone();
        let sides: [(Action, Action, &BTreeMap<String, String>, &dyn Fn(&Known) -> String, &str); 2] = [
            (Action::DeleteThere, Action::Upload, here, &content_here, "in the cloud"),
            (Action::DeleteHere, Action::Download, there, &content_there, "on this computer"),
        ];
        for (deletion, arrival, files, content_of, place) in sides {
            let gone: Vec<(&String, Option<String>)> =
                planned(plan, &deletion).map(|path| (path, state.files.get(path).map(content_of))).collect();
            let new: Vec<(&String, Option<String>)> = planned(plan, &arrival)
                .filter(|path| !state.files.contains_key(*path))
                .map(|path| (path, files.get(path).cloned()))
                .collect();
            let count = still_gone(gone, new);
            if count > 20 && count * 4 > known {
                return Err(format!("NEEDS_CONFIRMATION {count} of {known} files would be deleted {place}"));
            }
        }
        Ok(())
    }

    /// Both sides changed a file.
    #[allow(clippy::too_many_arguments)]
    fn bring_together(
        &self,
        path: &str,
        theirs: &[u8],
        id: String,
        expected: Option<&String>,
        state: &mut State,
        uploads: &mut BTreeSet<String>,
        report: &mut Report,
    ) -> Result<()> {
        let hash = crypto::hex(&crypto::sha256(theirs));
        if expected == Some(&hash) {
            state.files.insert(path.to_string(), Known { hash, id });
            return Ok(());
        }
        let Ok(ours) = fs::read(self.local(path)) else {
            // Deleted in this moment. The next sync sees it.
            return Ok(());
        };
        if Some(&crypto::hex(&crypto::sha256(&ours))) != expected {
            return Ok(());
        }
        let merged = match (std::str::from_utf8(&ours), std::str::from_utf8(theirs)) {
            (Ok(ours), Ok(theirs)) if path.ends_with(".md") || path == SETTINGS => {
                let base = state.files.get(path).cloned().and_then(|known| {
                    let file = RemoteFile { path: path.to_string(), id: known.id };
                    String::from_utf8(self.remote.read(&file).ok()?).ok()
                });
                base.and_then(|base| merge::three_way(&base, ours, theirs))
            }
            _ => None,
        };
        match merged {
            Some(text) => {
                let text = self.accepted(path, text.into_bytes())?;
                if !self.write_here(path, &text, expected)? {
                    return Ok(());
                }
                report.merged.push(path.to_string());
            }
            None => {
                let name = conflict_name(path, time::now(), |name| self.local(name).exists());
                if !self.write_here(&name, theirs, None)? {
                    return Ok(());
                }
                uploads.insert(name.clone());
                report.conflicts.push(name);
            }
        }
        // Their version is known now, so ours goes up as a change of it.
        state.files.insert(path.to_string(), Known { hash, id });
        uploads.insert(path.to_string());
        Ok(())
    }

    fn send(
        &self,
        head: Option<String>,
        uploads: Vec<String>,
        removals: Vec<String>,
        state: &mut State,
        report: &mut Report,
    ) -> Result<bool> {
        let mut head = head;
        let mut uploads = uploads;
        // Notes first: they are small, and matter more than pictures.
        uploads.sort_by_key(|path| !path.to_lowercase().ends_with(".md"));
        let mut waiting = uploads.into_iter().peekable();
        let all = waiting.len();
        let mut removals = Some(removals).filter(|removals| !removals.is_empty());
        while waiting.peek().is_some() || removals.is_some() {
            let mut group: Vec<(String, Vec<u8>)> = Vec::new();
            let mut size = 0;
            events::progress("Uploading", all - waiting.len(), all);
            while group.len() < GROUP_FILES && size < GROUP_BYTES {
                let Some(path) = waiting.next() else {
                    break;
                };
                // Files that vanished since they were found are for the next sync.
                if let Ok(data) = fs::read(self.local(&path)) {
                    size += data.len();
                    group.push((path, data));
                }
            }
            let ids = self.remote.store(&group)?;
            let gone = removals.take().unwrap_or_default();
            let mut changes: Vec<(String, Option<String>)> =
                group.iter().map(|(path, _)| path.clone()).zip(ids.iter().cloned().map(Some)).collect();
            changes.extend(gone.iter().map(|path| (path.clone(), None)));
            if changes.is_empty() {
                continue;
            }
            match self.remote.commit(head.as_deref(), &changes, &message(self.device, &changes))? {
                Committed::Moved => return Ok(false),
                Committed::Done(new) => head = Some(new),
            }
            for ((path, data), id) in group.into_iter().zip(ids) {
                state.files.insert(path.clone(), Known { hash: crypto::hex(&crypto::sha256(&data)), id });
                if !report.merged.contains(&path) && !report.conflicts.contains(&path) {
                    report.uploaded.push(path);
                }
            }
            for path in gone {
                state.files.remove(&path);
                report.deleted_there.push(path);
            }
            state.head.clone_from(&head);
            state.save(self.state_file)?;
        }
        state.head = head;
        state.save(self.state_file)?;
        Ok(true)
    }
}

fn message(device: &str, changes: &[(String, Option<String>)]) -> String {
    match changes {
        [(path, Some(_))] => format!("{device}: {path}"),
        [(path, None)] => format!("{device}: deleted {path}"),
        changes => format!("{device}: {} files", changes.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::Keys;
    use crate::remote::Sealed;
    use crate::store::{Folder, Store};

    struct Device {
        dir: tempfile::TempDir,
        remote: Box<dyn Remote>,
        filter: Filter,
        state: State,
        name: &'static str,
    }

    impl Device {
        fn new(cloud: &Path, name: &'static str, is_sealed: bool) -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            fs::create_dir(dir.path().join("vault")).expect("vault");
            let store = Box::new(Store::new(Box::new(Folder(cloud.to_path_buf()))));
            let remote: Box<dyn Remote> =
                if is_sealed { Box::new(Sealed { inner: store, keys: Keys::new(&[3; 32]) }) } else { store };
            Self { dir, remote, filter: Filter::default(), state: State::default(), name }
        }

        fn sync_with(&mut self, allow_deletes: bool) -> Result<Report> {
            let (root, trash, state_file) =
                (self.dir.path().join("vault"), self.dir.path().join("trash"), self.dir.path().join("state.json"));
            let sync = Sync {
                root: &root,
                remote: &*self.remote,
                filter: &self.filter,
                device: self.name,
                trash: &trash,
                state_file: &state_file,
                allow_deletes,
                is_dry_run: false,
            };
            let report = sync.run(&mut self.state);
            // What is on the disk must be enough to go on.
            self.state = State::load(&state_file);
            report
        }

        fn sync(&mut self) -> Report {
            self.sync_with(true).expect("sync")
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join("vault").join(name)
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.path(name);
            fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            fs::write(path, text).expect("write");
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.path(name)).ok()
        }

        fn files(&self) -> BTreeMap<String, String> {
            let root = self.path("");
            let files = WalkDir::new(&root).into_iter().filter_map(|entry| entry.ok());
            files
                .filter(|entry| entry.file_type().is_file())
                .map(|entry| (bedrock::vault_config::relative(&root, entry.path()), entry.into_path()))
                // What each computer keeps for itself.
                .filter(|(name, _)| ![".bedrock/history", ".bedrock/snapshots", ".bedrock/removed.txt"].iter().any(|own| name.starts_with(own)))
                .map(|(name, path)| (name, fs::read_to_string(path).unwrap_or_default()))
                .collect()
        }
    }

    fn pair(is_sealed: bool) -> (tempfile::TempDir, Device, Device) {
        let cloud = tempfile::tempdir().expect("cloud");
        let (a, b) = (Device::new(cloud.path(), "a", is_sealed), Device::new(cloud.path(), "b", is_sealed));
        (cloud, a, b)
    }

    #[test]
    fn the_cloud_cannot_open_folders_to_ai_tools() {
        let (_cloud, mut a, mut b) = pair(false);
        let rules = |device: &Device| VaultConfig::load(&device.path("")).expect("settings");
        a.write("Note.md", "x");
        a.write(SETTINGS, "daily_folder=d\nai_read_only=true\nai_blocked=Private\n");
        a.sync();
        b.sync();
        assert_eq!(rules(&b).ai_blocked, ["Private"]);

        // Somebody with access to the cloud takes the rules away.
        b.write(SETTINGS, "daily_folder=e\nai_read_only=false\nai_blocked=Other\n");
        b.sync();
        a.sync();
        let now = rules(&a);
        assert!(now.ai_read_only && now.daily_folder == "e", "{now:?}");
        assert_eq!(now.ai_blocked, ["Other", "Private"]);
        assert_eq!((a.sync().changes(), b.sync().changes()), (0, 0), "each computer keeps its own rules");

        // Both changed something.
        a.write(SETTINGS, &format!("{}preset=Cook\n", a.read(SETTINGS).expect("file")));
        b.write(SETTINGS, "daily_folder=f\nai_read_only=false\n");
        b.sync();
        a.sync();
        assert!(rules(&a).ai_read_only && rules(&a).ai_blocked.contains(&"Private".to_string()));

        // Or the whole file is gone.
        fs::remove_file(b.path(SETTINGS)).expect("delete");
        b.sync();
        a.sync();
        assert!(rules(&a).ai_blocked.contains(&"Private".to_string()));
    }

    #[test]
    fn two_devices_stay_the_same() {
        for is_sealed in [false, true] {
            let (cloud, mut a, mut b) = pair(is_sealed);
            a.write("Note.md", "one\ntwo\nthree\n");
            a.write("x/y/Deep ü.md", "deep\r\n");
            a.write("pic.png", "\u{0}png");
            a.write("film.mp4", "not wanted");
            a.write(".obsidian/app.json", "{}");
            a.write(".bedrock/vault.txt", "daily_folder=d\n");
            a.write("web/node_modules/p/README.md", "package");
            assert_eq!(a.sync().uploaded.len(), 4);
            assert_eq!(b.sync().downloaded.len(), 4);
            assert_eq!(b.read("x/y/Deep ü.md").as_deref(), Some("deep\r\n"));
            assert_eq!(b.read("film.mp4"), None);
            assert_eq!((a.sync().changes(), b.sync().changes()), (0, 0), "nothing to do");

            // Changes in different places of one note.
            a.write("Note.md", "ONE\ntwo\nthree\n");
            b.write("Note.md", "one\ntwo\nthree\nfour\n");
            a.sync();
            assert_eq!(b.sync().merged, ["Note.md"]);
            a.sync();
            assert_eq!(a.read("Note.md").as_deref(), Some("ONE\ntwo\nthree\nfour\n"));

            // Changes in the same place.
            a.write("Note.md", "A\ntwo\nthree\nfour\n");
            b.write("Note.md", "B\ntwo\nthree\nfour\n");
            a.sync();
            let conflicts = b.sync().conflicts;
            assert_eq!(conflicts.len(), 1);
            assert_eq!(b.read(&conflicts[0]).as_deref(), Some("A\ntwo\nthree\nfour\n"));
            assert_eq!(b.read("Note.md").as_deref(), Some("B\ntwo\nthree\nfour\n"));
            a.sync();
            assert_eq!(a.files().get("Note.md"), b.files().get("Note.md"));
            assert!(a.read(&conflicts[0]).is_some());

            // Deleting, with folders that are empty then.
            fs::remove_file(a.path("x/y/Deep ü.md")).expect("delete");
            a.sync();
            assert_eq!(b.sync().deleted_here, ["x/y/Deep ü.md"]);
            assert!(!b.path("x").exists());

            // Deleted here, changed there: the change stays.
            fs::remove_file(a.path("pic.png")).expect("delete");
            b.write("pic.png", "new");
            b.sync();
            a.sync();
            assert_eq!(a.read("pic.png").as_deref(), Some("new"));

            // Another way of writing the same name.
            fs::rename(a.path("Note.md"), a.path("NOTE.md")).expect("rename");
            a.sync();
            b.sync();
            assert!(b.files().contains_key("NOTE.md") && !b.files().contains_key("Note.md"));

            let names: Vec<String> = WalkDir::new(cloud.path()).into_iter().filter_map(|entry| Some(entry.ok()?.into_path()))
                .filter_map(|path| fs::read(path).ok()).map(|data| String::from_utf8_lossy(&data).into_owned()).collect();
            let has = |text: &str| names.iter().any(|data| data.contains(text));
            assert_eq!(has("three") || has("NOTE"), !is_sealed, "the cloud must not see encrypted texts or names");
        }
    }

    #[test]
    fn a_vault_that_is_there_already_is_joined() {
        let (_cloud, mut a, mut b) = pair(false);
        for device in [&a, &b] {
            device.write("Same.md", "same");
        }
        a.write("Other.md", "a");
        b.write("Other.md", "b");
        b.write("Only b.md", "b");
        a.sync();
        let report = b.sync();
        assert_eq!((report.uploaded, report.conflicts.len()), (vec!["Only b.md".to_string(), "Other.md".to_string()], 1));
        a.sync();
        assert_eq!(a.files(), b.files());
        assert_eq!(a.files().len(), 4);
    }

    #[test]
    fn accidents_are_stopped() {
        let (cloud, mut a, mut b) = pair(false);
        for i in 0..60 {
            a.write(&format!("{i}.md"), &format!("{i}"));
        }
        a.sync();
        b.sync();
        for i in 0..30 {
            fs::remove_file(a.path(&format!("{i}.md"))).expect("delete");
        }
        assert!(a.sync_with(false).is_err_and(|err| err.starts_with("NEEDS_CONFIRMATION 30 of 60")));
        assert_eq!(b.sync().changes(), 0);
        assert_eq!(a.sync_with(true).expect("sync").deleted_there.len(), 30);
        assert!(b.sync_with(false).is_err());
        assert_eq!(b.sync().deleted_here.len(), 30);
        // Every deleted note is still in its history.
        assert!(snapshots::list_snapshots(&b.path(""), &b.path("3.md")).is_ok_and(|list| !list.is_empty()));
        assert_eq!(bedrock::changes::recoverable(&b.path("")).len(), 30, "and can be brought back");

        // A cloud that is empty suddenly does not delete anything.
        fs::remove_dir_all(cloud.path()).expect("gone");
        assert!(b.sync_with(true).is_err());
        assert_eq!(b.files().len(), 30);

        // Too large now: neither deleted there nor here.
        let (_cloud, mut a, mut b) = pair(false);
        a.write("big.png", &"x".repeat(1_500_000));
        a.sync();
        b.sync();
        a.filter.max_mb = 1;
        assert_eq!(a.sync().skipped.len(), 1);
        a.filter.images = false;
        a.sync();
        assert_eq!(b.sync().changes(), 0);
        assert!(b.path("big.png").exists());
    }

    #[test]
    fn sorting_notes_into_folders_is_not_deleting_them() {
        for is_sealed in [false, true] {
            let (_cloud, mut a, mut b) = pair(is_sealed);
            for i in 0..60 {
                a.write(&format!("old/{i}.md"), &format!("text {i}"));
            }
            a.sync();
            b.sync();
            for i in 0..60 {
                fs::remove_file(a.path(&format!("old/{i}.md"))).expect("move");
                // Some get a new name, and in some a link is changed on the way.
                let (name, text) = match i % 3 {
                    0 => (format!("new/{i}.md"), format!("text {i}")),
                    1 => (format!("new/named {i}.md"), format!("text {i}")),
                    _ => (format!("new/{i}.md"), format!("text {i} with a new link")),
                };
                a.write(&name, &text);
            }
            assert_eq!(a.sync_with(false).expect("moving needs no question").deleted_there.len(), 60);
            assert_eq!(b.sync_with(false).expect("nor on the other device").deleted_here.len(), 60);
            assert_eq!(a.files(), b.files());
        }

        // One note that arrives does not excuse many that are gone.
        let (_cloud, mut a, _b) = pair(false);
        for i in 0..60 {
            a.write(&format!("{i}/Note.md"), "the same");
        }
        a.sync();
        for i in 0..60 {
            fs::remove_file(a.path(&format!("{i}/Note.md"))).expect("delete");
        }
        a.write("new/Note.md", "the same");
        assert!(a.sync_with(false).is_err_and(|err| err.starts_with("NEEDS_CONFIRMATION 59 of 60")));
    }

    #[test]
    fn dangerous_names_from_the_cloud_are_refused() {
        for bad in [
            "../x.md", "a/../../x.md", "/x.md", "C:/x.md", "a\\b.md", ".git/config", "a/.hidden.md", "x.md:stream", "CON.md",
            "a/nul", "com1.md", "a//b.md", "a./b.md", "a /b.md", "node_modules/x.md", "", "a/\u{0}.md", ".bedrock/ai-log.tsv",
        ] {
            assert!(!is_safe(bad), "{bad:?}");
        }
        for good in ["a.md", "ü/b c.md", "common.md", "v1.2/x.md", SETTINGS] {
            assert!(is_safe(good), "{good}");
        }
        let (_cloud, a, mut b) = pair(false);
        let ids = a.remote.store(&[("x".into(), b"evil".to_vec())]).expect("store");
        let change = |path: &str| (path.to_string(), Some(ids[0].clone()));
        a.remote.commit(None, &[change("../evil.md"), change("ok.md"), change("OK.md")], "m").expect("commit");
        let report = b.sync();
        assert_eq!(report.skipped.len(), 2);
        assert_eq!(b.files().len(), 1);
        assert!(!b.dir.path().join("evil.md").exists());
    }

    /// Random edits on two devices. Every line that was typed and not deleted must be somewhere.
    #[test]
    fn no_text_is_ever_lost() {
        let mut seed = 99_u64;
        let mut random = move |limit: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % limit.max(1)
        };
        for is_sealed in [false, true] {
            let (_cloud, mut a, mut b) = pair(is_sealed);
            let mut typed: Vec<String> = Vec::new();
            let mut conflicts = 0;
            for step in 0..260 {
                let device = if random(2) == 0 { &mut a } else { &mut b };
                let name = format!("{}/N{}.md", ["x", "y"][random(2)], random(5));
                match random(12) {
                    0..=7 => {
                        let line = format!("line {step} from {}", device.name);
                        let old = device.read(&name).unwrap_or_default();
                        let mut lines: Vec<&str> = old.lines().collect();
                        lines.insert(random(lines.len() + 1), &line);
                        device.write(&name, &(lines.join("\n") + "\n"));
                        typed.push(line);
                    }
                    8 => {
                        // The deleted lines do not count anymore, wherever they are.
                        if let Some(old) = device.read(&name) {
                            typed.retain(|line| !old.contains(line.as_str()));
                            fs::remove_file(device.path(&name)).expect("delete");
                        }
                    }
                    9 => {
                        let to = format!("{name}.moved{step}.md");
                        let _ = fs::rename(device.path(&name), device.path(&to));
                    }
                    _ => conflicts += device.sync().conflicts.len(),
                }
            }
            for _ in 0..3 {
                a.sync();
                b.sync();
            }
            assert_eq!(a.files(), b.files(), "both are the same in the end");
            let all: String = a.files().into_values().collect();
            for line in &typed {
                assert!(all.contains(line.as_str()), "lost: {line}");
            }
            assert!(typed.len() > 60 && conflicts > 0, "{} {conflicts}", typed.len());
        }
    }
}
