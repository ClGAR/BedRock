//! Folder scanner, UTF-8 note read/write, and filesystem watcher.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Picture,
    Base,
    Canvas,
    /// Something another program opens, like a PDF or a text file.
    Document,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultEvent {
    Created(PathBuf),
    Modified(PathBuf),
    Removed(PathBuf),
    /// A folder or a file that is not a note came, went or got another name.
    Other(PathBuf),
}

/// Types that only hold content. Windows never runs them.
const DOCUMENTS: [&str; 15] =
    ["txt", "pdf", "docx", "xlsx", "pptx", "csv", "mp3", "wav", "m4a", "ogg", "flac", "mp4", "mov", "webm", "mkv"];

fn asset_kind(path: &Path) -> Option<AssetKind> {
    let ext = path.extension()?.to_str()?;
    let pictures = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "svg"];
    if pictures.iter().any(|known| ext.eq_ignore_ascii_case(known)) {
        Some(AssetKind::Picture)
    } else if ext.eq_ignore_ascii_case("base") {
        Some(AssetKind::Base)
    } else if ext.eq_ignore_ascii_case("canvas") {
        Some(AssetKind::Canvas)
    } else if DOCUMENTS.iter().any(|known| ext.eq_ignore_ascii_case(known)) {
        Some(AssetKind::Document)
    } else {
        None
    }
}

/// Whether the sidebar lists this file.
pub fn is_asset(path: &Path) -> bool {
    asset_kind(path).is_some()
}

fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

/// Folders of code projects that hold downloaded packages. Their texts are nobody's notes.
const PACKAGE_FOLDERS: [&str; 4] = ["node_modules", "bower_components", "site-packages", "__pycache__"];

/// Whether a folder with this name is left out everywhere, with all that is in it.
pub fn is_hidden_folder(name: &str) -> bool {
    name.starts_with('.') || PACKAGE_FOLDERS.iter().any(|known| name.eq_ignore_ascii_case(known))
}

fn is_hidden_dir(entry: &walkdir::DirEntry) -> bool {
    entry.depth() != 0
        && entry.file_type().is_dir()
        && entry.file_name().to_str().is_some_and(is_hidden_folder)
}

/// What a vault holds, each list sorted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Files {
    pub notes: Vec<PathBuf>,
    pub assets: Vec<(PathBuf, AssetKind)>,
    pub folders: Vec<PathBuf>,
}

/// Finds all notes, other files and folders in one go.
pub fn scan_all(root: &Path) -> io::Result<Files> {
    let mut found = Files::default();
    for entry in WalkDir::new(root).into_iter().filter_entry(|entry| !is_hidden_dir(entry)) {
        let entry = match entry {
            Ok(entry) => entry,
            // Skip an unreadable subfolder; only fail when the vault itself is unreadable.
            Err(err) if err.depth() > 0 => continue,
            Err(err) => return Err(err.into()),
        };
        if entry.file_type().is_dir() {
            if entry.depth() > 0 {
                found.folders.push(entry.into_path());
            }
        } else if is_forgotten(&entry) {
            let _ = fs::remove_file(entry.path());
        } else if entry.file_type().is_file() {
            if is_markdown_path(entry.path()) {
                found.notes.push(entry.into_path());
            } else if let Some(kind) = asset_kind(entry.path()).filter(|kind| *kind != AssetKind::Document || !is_of_skill(root, entry.path())) {
                found.assets.push((entry.into_path(), kind));
            }
        }
    }
    found.notes.sort();
    found.assets.sort_by(|a, b| a.0.cmp(&b.0));
    found.folders.sort();
    Ok(found)
}

/// Licenses and data that came with a skill would only fill the sidebar.
fn is_of_skill(root: &Path, file: &Path) -> bool {
    file.strip_prefix(root).is_ok_and(|path| path.starts_with(crate::skills::FOLDER))
}

/// Time of the last change and size of a file.
pub type Stamp = (SystemTime, u64);

/// All notes with their stamps. The walk knows them already, so this asks for no file twice.
pub fn scan_stamps(root: &Path) -> io::Result<Vec<(PathBuf, Stamp)>> {
    let mut notes = Vec::new();
    for entry in WalkDir::new(root).into_iter().filter_entry(|entry| !is_hidden_dir(entry)) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) if err.depth() > 0 => continue,
            Err(err) => return Err(err.into()),
        };
        if entry.file_type().is_file()
            && is_markdown_path(entry.path())
            && let Ok(file) = entry.metadata()
        {
            let changed = file.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            notes.push((entry.into_path(), (changed, file.len())));
        }
    }
    notes.sort();
    Ok(notes)
}

pub fn scan_vault(root: &Path) -> io::Result<Vec<PathBuf>> {
    scan_all(root).map(|found| found.notes)
}

#[cfg(windows)]
pub fn open_external_path(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new(crate::install::windows_program("explorer.exe"));
    cmd.arg(path).creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map(|_| ())
}

#[cfg(not(windows))]
pub fn open_external_path(path: &Path) -> io::Result<()> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
}

pub fn read_note(path: &Path) -> io::Result<String> {
    let content = fs::read_to_string(path)?;
    Ok(content
        .strip_prefix('\u{FEFF}')
        .map(ToOwned::to_owned)
        .unwrap_or(content))
}

/// Gives `after` the line endings of `before`, so an edit changes only the edited lines.
/// A missing newline at the end stays missing.
pub fn keep_line_endings(before: &str, after: &str) -> String {
    let mut after = after.replace("\r\n", "\n");
    if !before.is_empty() && !before.ends_with('\n') && after.ends_with('\n') {
        after.pop();
    }
    let windows = before.matches("\r\n").count();
    if windows == 0 {
        return after;
    }
    let usual = if windows * 2 >= before.matches('\n').count() { "\r\n" } else { "\n" };
    let old: Vec<(&str, &str)> = before
        .split_inclusive('\n')
        .map(|line| match line.strip_suffix("\r\n") {
            Some(text) => (text, "\r\n"),
            None => (line.strip_suffix('\n').unwrap_or(line), "\n"),
        })
        .collect();
    let new: Vec<&str> = after.split_inclusive('\n').collect();
    let text = |line: &'_ str| line.strip_suffix('\n').unwrap_or(line).to_string();
    let same = |a: &(&str, &str), b: &str| a.0 == text(b);
    let start = old.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
    let shorter = old.len().min(new.len()) - start;
    let end = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(shorter)
        .take_while(|(a, b)| same(a, b))
        .count();
    let mut out = String::with_capacity(after.len() + new.len());
    for (i, line) in new.iter().enumerate() {
        let Some(text) = line.strip_suffix('\n') else {
            out.push_str(line);
            continue;
        };
        let ending = if i < start {
            old[i].1
        } else if i >= new.len() - end {
            old[old.len() - (new.len() - i)].1
        } else {
            usual
        };
        out.push_str(text);
        out.push_str(ending);
    }
    out
}

pub fn write_note(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    write_safely(path, content.as_bytes())
}

/// Writes a file so that a crash or power cut leaves the old or the new text, never half of
/// one: the text goes to a second file first, which then takes the place of the old one.
pub fn write_safely(path: &Path, data: &[u8]) -> io::Result<()> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    // A new file has nothing to lose, and a link must not be replaced by a file.
    if !fs::symlink_metadata(path).is_ok_and(|file| file.is_file()) {
        return fs::write(path, data);
    }
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(".bedrock-{}-{number}.tmp", std::process::id()));
    let written = fs::File::create(&temporary).and_then(|mut file| {
        file.write_all(data)?;
        file.sync_all()
    });
    if written.is_ok() && replace_file(path, &temporary).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&temporary);
    // Without space on the disk the old text stays.
    written?;
    // Another program, such as a sync service, holds the file open.
    fs::write(path, data)
}

/// A file of [`write_safely`] that is still there long after a crash.
fn is_forgotten(entry: &walkdir::DirEntry) -> bool {
    let name = entry.file_name().to_string_lossy();
    name.starts_with(".bedrock-")
        && name.ends_with(".tmp")
        && entry
            .metadata()
            .ok()
            .and_then(|file| file.modified().ok()?.elapsed().ok())
            .is_some_and(|age| age.as_secs() > 60 * 60)
}

/// Puts `new` in the place of `old`, which keeps its creation date and permissions.
#[cfg(windows)]
fn replace_file(old: &Path, new: &Path) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ReplaceFileW(
            old: *const u16,
            new: *const u16,
            backup: *const u16,
            flags: u32,
            exclude: *mut c_void,
            reserved: *mut c_void,
        ) -> i32;
    }
    const IGNORE_MERGE_ERRORS: u32 = 2;
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (old, new) = (wide(old), wide(new));
    let null = std::ptr::null_mut();
    // SAFETY: the documented signature; both names are null-terminated and outlive the call.
    let result = unsafe {
        ReplaceFileW(old.as_ptr(), new.as_ptr(), std::ptr::null(), IGNORE_MERGE_ERRORS, null, null)
    };
    if result != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(not(windows))]
fn replace_file(old: &Path, new: &Path) -> io::Result<()> {
    fs::rename(new, old)
}

fn emit_event(tx: &Sender<VaultEvent>, event: Event) {
    let is_about_names = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    );
    if is_about_names {
        for path in event.paths.iter().filter(|path| !is_markdown_path(path)) {
            let _ = tx.send(VaultEvent::Other(path.clone()));
        }
    }
    match event.kind {
        EventKind::Create(_) => {
            for path in event.paths {
                if is_markdown_path(&path) {
                    let _ = tx.send(VaultEvent::Created(path));
                }
            }
        }
        EventKind::Remove(_) => {
            for path in event.paths {
                if is_markdown_path(&path) {
                    let _ = tx.send(VaultEvent::Removed(path));
                }
            }
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            for path in event.paths {
                if is_markdown_path(&path) {
                    let _ = tx.send(VaultEvent::Removed(path));
                }
            }
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
            for path in event.paths {
                if is_markdown_path(&path) {
                    let _ = tx.send(VaultEvent::Created(path));
                }
            }
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
            if event.paths.len() >= 2 {
                let from = &event.paths[0];
                let to = &event.paths[1];
                if is_markdown_path(from) {
                    let _ = tx.send(VaultEvent::Removed(from.clone()));
                }
                if is_markdown_path(to) {
                    let _ = tx.send(VaultEvent::Created(to.clone()));
                }
            }
        }
        EventKind::Modify(ModifyKind::Name(_)) => {
            for path in event.paths {
                if is_markdown_path(&path) {
                    let ev = if path.exists() {
                        VaultEvent::Created(path)
                    } else {
                        VaultEvent::Removed(path)
                    };
                    let _ = tx.send(ev);
                }
            }
        }
        EventKind::Modify(_) => {
            for path in event.paths {
                if is_markdown_path(&path) {
                    let _ = tx.send(VaultEvent::Modified(path));
                }
            }
        }
        _ => {}
    }
}

/// Set when a file of the watched vault changed.
static HAS_NEWS: AtomicBool = AtomicBool::new(false);

/// Whether files changed since the last question.
pub fn take_news() -> bool {
    HAS_NEWS.swap(false, Ordering::Acquire)
}

pub fn watch_vault(root: &Path) -> notify::Result<(RecommendedWatcher, Receiver<VaultEvent>)> {
    let (tx, rx) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        if let Ok(event) = res {
            emit_event(&tx, event);
            HAS_NEWS.store(true, Ordering::Release);
        }
    })?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok((watcher, rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn collect_until(
        rx: &Receiver<VaultEvent>,
        deadline: Instant,
        mut done: impl FnMut(&[VaultEvent]) -> bool,
    ) -> Vec<VaultEvent> {
        let mut events = Vec::new();
        while Instant::now() < deadline {
            if done(&events) {
                break;
            }
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(ev) => events.push(ev),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        events
    }

    fn event_path(ev: &VaultEvent) -> &Path {
        match ev {
            VaultEvent::Created(p) | VaultEvent::Modified(p) | VaultEvent::Removed(p) | VaultEvent::Other(p) => p,
        }
    }

    #[test]
    fn scan_vault_skips_dot_dirs_and_non_md_and_sorts() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let root = dir.path();

        let alpha = root.join("alpha.md");
        let nested_upper = root.join("sub").join("BETA.MD");
        let nested_deep = root.join("a").join("b").join("note.md");
        let text = root.join("notes.txt");
        let ignored_git = root.join(".git").join("a.md");
        let ignored_bedrock = root.join(".bedrock").join("b.md");

        write_note(&alpha, "alpha").expect("write alpha");
        write_note(&nested_upper, "beta").expect("write beta");
        write_note(&nested_deep, "deep").expect("write deep");
        write_note(&text, "txt").expect("write txt");
        write_note(&ignored_git, "git").expect("write git");
        write_note(&ignored_bedrock, "vv").expect("write vv");

        for package in ["node_modules", "Node_Modules/x", "a/__pycache__"] {
            write_note(&root.join(package).join("README.md"), "package").expect("write package");
        }
        write_note(&root.join("my node_modules notes").join("kept.md"), "kept").expect("write kept");

        let kept = root.join("my node_modules notes").join("kept.md");
        let mut expected = vec![alpha, nested_upper, nested_deep, kept];
        expected.sort();

        let found = scan_vault(root).expect("scan vault");
        assert_eq!(found, expected);

        // Root directory whose own name starts with '.' must still be scanned.
        let dot_root = root.join(".vault-root");
        let inside_dot_root = dot_root.join("visible.md");
        let skipped_child_dot = dot_root.join(".hidden").join("skip.md");
        write_note(&inside_dot_root, "ok").expect("write inside dot root");
        write_note(&skipped_child_dot, "skip").expect("write skipped child dot");

        let dot_found = scan_vault(&dot_root).expect("scan dot root");
        assert_eq!(dot_found, vec![inside_dot_root]);
    }

    #[test]
    fn scan_vault_assets_filters_png_and_base_and_skips_dot_dirs() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let root = dir.path();

        let img = root.join("diagram.png");
        let img_upper = root.join("media").join("SHOT.PNG");
        let base = root.join("data").join("table.base");
        let base_mixed = root.join("Roadmap.BaSe");
        let ignored_md = root.join("note.md");
        let text = root.join("readme.txt");
        let ignored_license = root.join("skills").join("a").join("LICENSE.txt");
        let photo = root.join("photo.JPG");
        let ignored_hidden_png = root.join(".bedrock").join("cache.png");
        let ignored_hidden_base = root.join(".git").join("repo.base");

        for p in [
            &img,
            &img_upper,
            &photo,
            &base,
            &base_mixed,
            &ignored_md,
            &text,
            &ignored_license,
            &ignored_hidden_png,
            &ignored_hidden_base,
        ] {
            write_note(p, "data").expect("write file");
        }

        let mut expected = vec![
            (img, AssetKind::Picture),
            (img_upper, AssetKind::Picture),
            (photo, AssetKind::Picture),
            (base, AssetKind::Base),
            (base_mixed, AssetKind::Base),
            (text, AssetKind::Document),
        ];
        expected.sort_by(|a, b| a.0.cmp(&b.0));

        let found = scan_all(root).expect("scan assets").assets;
        assert_eq!(found, expected);
    }

    #[test]
    fn read_and_write_note_creates_parents_and_roundtrips() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let note_path = dir.path().join("deep").join("nested").join("utf8.md");
        let content = "# Heading\nBody with UTF-8: café 日本語 🚀\n";

        write_note(&note_path, content).expect("write note");
        let read_back = read_note(&note_path).expect("read note");
        assert_eq!(read_back, content);
    }

    #[test]
    fn saving_replaces_the_text_and_leaves_no_other_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let note = dir.path().join("Ä note.md");
        write_note(&note, "one").expect("new");
        let created = fs::metadata(&note).and_then(|m| m.created()).ok();
        for text in ["two", "", "three"] {
            write_note(&note, text).expect("replace");
            assert_eq!(fs::read_to_string(&note).expect("read"), text);
        }
        assert_eq!(fs::metadata(&note).and_then(|m| m.created()).ok(), created);
        // Open in another program that allows reading only.
        let open = fs::File::open(&note).expect("open");
        write_note(&note, "four").expect("while open");
        drop(open);
        assert_eq!(fs::read_to_string(&note).expect("read"), "four");
        assert_eq!(fs::read_dir(dir.path()).expect("dir").count(), 1);
        // What a crash left behind goes away later, and only that.
        let (old, new) = (dir.path().join(".bedrock-1-0.tmp"), dir.path().join(".bedrock-2-0.tmp"));
        for file in [&old, &new] {
            fs::write(file, "x").expect("write");
        }
        let hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        let file = fs::File::options().write(true).open(&old).expect("open");
        file.set_modified(hours_ago).expect("time");
        drop(file);
        scan_all(dir.path()).expect("scan");
        assert!(!old.exists() && new.exists() && note.exists());
        assert!(write_note(dir.path(), "x").is_err());
    }

    #[test]
    fn line_endings_of_untouched_lines_stay() {
        assert_eq!(keep_line_endings("a\r\nb\r\n", "a\nB\nc\n"), "a\r\nB\r\nc\r\n");
        assert_eq!(keep_line_endings("a\nb\r\nc\n", "a\nX\nb\nc\n"), "a\nX\nb\r\nc\n");
        assert_eq!(keep_line_endings("a\nb", "a\nB\n"), "a\nB");
        assert_eq!(keep_line_endings("a\r\nb", "a\nb\n"), "a\r\nb");
        assert_eq!(keep_line_endings("", "a\n"), "a\n");
        assert_eq!(keep_line_endings("a\r\n", ""), "");
        assert_eq!(keep_line_endings("a\r\na\r\n", "a\n"), "a\r\n");
    }

    #[test]
    fn read_note_strips_utf8_bom() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let note_path = dir.path().join("bom.md");
        let content = "# Hello\nBody\n";

        write_note(&note_path, &format!("\u{FEFF}{content}")).expect("write bom note");
        let read_back = read_note(&note_path).expect("read bom note");
        assert_eq!(read_back, content);
    }

    #[test]
    fn watch_vault_emits_created_and_modified_for_md() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let root = dir.path();
        let (_watcher, rx) = watch_vault(root).expect("start watcher");

        let md_path = root.join("live.md");
        let txt_path = root.join("ignore.txt");
        let tmp_path = root.join("atomic.tmp");
        let renamed_md = root.join("atomic.md");
        let moved_md = root.join("moved.md");

        // Write non-markdown file and a new markdown file.
        write_note(&txt_path, "ignored").expect("write txt");
        write_note(&md_path, "v1").expect("write live.md");

        let create_events = collect_until(&rx, Instant::now() + Duration::from_secs(5), |evs| {
            evs.iter().any(|e| {
                matches!(e, VaultEvent::Created(p) | VaultEvent::Modified(p) if p.file_name() == md_path.file_name())
            })
        });
        assert!(
            create_events.iter().any(|e| {
                matches!(e, VaultEvent::Created(p) | VaultEvent::Modified(p) if p.file_name() == md_path.file_name())
            }),
            "expected Created/Modified for live.md, got: {create_events:?}"
        );
        assert!(
            create_events
                .iter()
                .filter(|e| event_path(e).file_name() == txt_path.file_name())
                .all(|e| matches!(e, VaultEvent::Other(_))),
            "unexpected event for non-md file: {create_events:?}"
        );

        // Modify markdown file.
        write_note(&md_path, "v2 updated").expect("modify live.md");
        let mod_events = collect_until(&rx, Instant::now() + Duration::from_secs(5), |evs| {
            evs.iter().any(|e| {
                matches!(e, VaultEvent::Modified(p) if p.file_name() == md_path.file_name())
            })
        });
        assert!(
            mod_events.iter().any(|e| {
                matches!(e, VaultEvent::Modified(p) if p.file_name() == md_path.file_name())
            }),
            "expected Modified for live.md, got: {mod_events:?}"
        );

        // Atomic-style rename: .tmp -> .md emits Created for .md.
        write_note(&tmp_path, "atomic").expect("write tmp");
        fs::rename(&tmp_path, &renamed_md).expect("rename tmp to md");
        let rename_in_events =
            collect_until(&rx, Instant::now() + Duration::from_secs(5), |evs| {
                evs.iter().any(|e| {
                    matches!(e, VaultEvent::Created(p) if p.file_name() == renamed_md.file_name())
                })
            });
        assert!(
            rename_in_events.iter().any(|e| {
                matches!(e, VaultEvent::Created(p) if p.file_name() == renamed_md.file_name())
            }),
            "expected Created for atomic.md, got: {rename_in_events:?}"
        );
        assert!(
            rename_in_events
                .iter()
                .all(|e| matches!(e, VaultEvent::Other(_)) || event_path(e).file_name() != tmp_path.file_name()),
            "unexpected event for .tmp file: {rename_in_events:?}"
        );

        // Rename .md -> .md emits Removed for old and Created for new.
        fs::rename(&renamed_md, &moved_md).expect("rename md to md");
        let rename_md_events =
            collect_until(&rx, Instant::now() + Duration::from_secs(5), |evs| {
                let saw_removed = evs.iter().any(|e| {
                    matches!(e, VaultEvent::Removed(p) if p.file_name() == renamed_md.file_name())
                });
                let saw_created = evs.iter().any(|e| {
                    matches!(e, VaultEvent::Created(p) if p.file_name() == moved_md.file_name())
                });
                saw_removed && saw_created
            });
        assert!(
            rename_md_events.iter().any(|e| {
                matches!(e, VaultEvent::Removed(p) if p.file_name() == renamed_md.file_name())
            }),
            "expected Removed for atomic.md, got: {rename_md_events:?}"
        );
        assert!(
            rename_md_events.iter().any(|e| {
                matches!(e, VaultEvent::Created(p) if p.file_name() == moved_md.file_name())
            }),
            "expected Created for moved.md, got: {rename_md_events:?}"
        );
    }
}
