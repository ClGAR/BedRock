//! Creating, renaming, moving and deleting folders, with everything that knows their paths:
//! links, tabs, bookmarks, version history, folder looks and the rules for AI tools.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use super::{App, file_menu, platform};
use crate::vault_config::{self, clean_folder};
use crate::{graph, snapshots, vault};

/// Reads the folders and the files that are not notes again.
pub fn rescan(app: &mut App) {
    let found = vault::scan_all(&app.vault_root).unwrap_or_default();
    let is_shown = |path: &Path| !app.vault_config.is_excluded(&app.vault_root, path);
    app.assets = found.assets.into_iter().filter(|(file, _)| is_shown(file)).collect();
    app.extra.folders = found.folders.into_iter().filter(|folder| is_shown(folder)).collect();
}

/// A name for one folder.
fn checked_name(typed: &str) -> Result<String, String> {
    if typed.contains(['/', '\\']) {
        return Err("A folder name cannot contain / or \\".to_string());
    }
    match clean_folder(typed) {
        Some(name) if !name.is_empty() => Ok(name),
        Some(_) => Err("Type a name".to_string()),
        None => Err("This name does not work for a folder".to_string()),
    }
}

fn exists_already(path: &Path) -> Result<(), String> {
    if path.exists() { Err("There is already something with this name".to_string()) } else { Ok(()) }
}

/// Opens the folders down to `folder` in the sidebar.
fn reveal(app: &mut App, folder: &Path) {
    for folder in folder.ancestors().take_while(|folder| *folder != app.vault_root) {
        app.collapsed_dirs.remove(folder);
    }
}

pub fn create(app: &mut App, parent: &Path, typed: &str) -> Result<PathBuf, String> {
    let folder = parent.join(checked_name(typed)?);
    exists_already(&folder)?;
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    rescan(app);
    reveal(app, parent);
    Ok(folder)
}

/// Creates a note in a folder and opens it.
pub fn create_note(app: &mut App, folder: &Path, typed: &str) -> Result<(), String> {
    let note = folder.join(super::sanitize_note_filename(typed)?);
    exists_already(&note)?;
    let content = format!("# {}\n", super::note_title(&note));
    vault::write_note(&note, &content).map_err(|err| err.to_string())?;
    super::upsert_note_in_state(app, note.clone(), &content);
    app.finder.mark_stale();
    reveal(app, folder);
    app.mode = super::ViewMode::Note;
    app.last_content_mode = super::ViewMode::Note;
    super::open_note_in_tab(app, note, true);
    Ok(())
}

pub fn rename(app: &mut App, folder: &Path, typed: &str) -> Result<usize, String> {
    let new = folder.with_file_name(checked_name(typed)?);
    if new == folder {
        return Ok(0);
    }
    relocate(app, folder, &new)
}

/// Moves a folder into another one, `""` for the vault itself.
pub fn move_into(app: &mut App, folder: &Path, target: &str) -> Result<usize, String> {
    let target = clean_folder(target).ok_or("This folder name does not work")?;
    let parent = if target.is_empty() { app.vault_root.clone() } else { app.vault_root.join(target) };
    let new = parent.join(folder.file_name().ok_or("This folder cannot be moved")?);
    if new == folder {
        return Err("The folder is already there".to_string());
    }
    if parent.starts_with(folder) {
        return Err("A folder cannot be moved into itself".to_string());
    }
    relocate(app, folder, &new)
}

/// The path after `old` became `new`, or `None` if it is somewhere else.
fn moved(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;
    Some(if rest.as_os_str().is_empty() { new.to_path_buf() } else { new.join(rest) })
}

/// Gives a folder, or a file that is no note, another path. Returns how many notes had links that were changed.
pub fn relocate(app: &mut App, old: &Path, new: &Path) -> Result<usize, String> {
    super::loading::wait(app)?;
    let root = app.vault_root.clone();
    if old == root || !old.starts_with(&root) || !new.starts_with(&root) {
        return Err("This folder cannot be moved".to_string());
    }
    // Windows sees no difference between upper and lower case, so this is the same folder.
    let is_same = old.to_string_lossy().to_lowercase() == new.to_string_lossy().to_lowercase();
    if !is_same {
        exists_already(new)?;
    }
    super::flush_all_pending_saves(app);
    let (old_name, new_name) =
        (vault_config::relative(&root, old), vault_config::relative(&root, new));

    // AI tools read the rules at any time. Both places are closed to them while the folder
    // moves, so a private folder is never open under its new name.
    let before = app.vault_config.clone();
    let mut after = before.clone();
    after.move_folder(&old_name, &new_name);
    let mut during = after.clone();
    during.ai_blocked.extend(before.ai_blocked.iter().cloned());
    let has_new_rules = after != before;
    if has_new_rules {
        during.save(&root).map_err(|err| format!("The vault settings could not be saved: {err}"))?;
    }
    let result = new
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(old, new));
    if let Err(err) = result {
        if has_new_rules {
            let _ = before.save(&root);
        }
        return Err(format!("Windows did not allow it: {err}"));
    }
    if has_new_rules && let Err(err) = after.save(&root) {
        // The stricter rules from above stay in the file.
        app.status = format!("The vault settings could not be saved: {err}");
    }
    app.vault_config = after;

    let files = FileNames::new(app, old);
    let mut notes: HashMap<PathBuf, PathBuf> = HashMap::new();
    for note in &mut app.notes {
        if let Some(path) = moved(note, old, new) {
            snapshots::move_history(&root, note, &path);
            notes.insert(std::mem::replace(note, path.clone()), path);
        }
    }
    app.notes.sort();
    app.graph.rename_paths(&notes);
    let follow = |path: &mut PathBuf| {
        if let Some(path_after) = moved(path, old, new) {
            *path = path_after;
        }
    };
    app.assets.iter_mut().for_each(|(asset, _)| follow(asset));
    app.open_tabs.iter_mut().for_each(follow);
    app.nav_history.iter_mut().for_each(follow);
    app.selected_note.iter_mut().for_each(follow);
    app.last_written_note.iter_mut().for_each(|(note, _)| follow(note));
    app.collapsed_dirs = app
        .collapsed_dirs
        .drain()
        .map(|folder| moved(&folder, old, new).unwrap_or(folder))
        .collect();
    let keys: HashMap<String, String> = notes
        .iter()
        .map(|(a, b)| (super::normalized_search_key(&root, a), super::normalized_search_key(&root, b)))
        .collect();
    let mut has_bookmark = false;
    for bookmark in &mut app.bookmarks {
        if let Some(key) = keys.get(bookmark) {
            bookmark.clone_from(key);
            has_bookmark = true;
        }
    }
    if has_bookmark {
        super::save_bookmarks(&root, &app.bookmarks);
    }

    let mut relinked = BTreeSet::new();
    if app.options.update_links {
        relinked = files.update_links(app, old, new);
        let names: Vec<String> = files.moving.iter().cloned().collect();
        let existed = |file: &Path| files.has(&root, file);
        relinked.extend(update_file_links(app, &names, &notes, &|file| moved(file, old, new), &existed));
    }
    let relinked = relinked.len();
    if relinked > 0 {
        file_menu::reload_open_note(app);
    }
    rescan(app);
    if let Some(parent) = new.parent() {
        reveal(app, &parent.to_path_buf());
    }
    file_menu::refresh(app);
    Ok(relinked)
}

/// Where links led before a folder moved.
struct FileNames {
    /// Files by lowercase name, notes without `.md`: lowercase path in the vault and the file.
    by_name: HashMap<String, Vec<(String, PathBuf)>>,
    /// Names of the files in the folder.
    moving: BTreeSet<String>,
}

/// The path a link uses for a file: from the vault, notes without `.md`.
fn link_path(root: &Path, file: &Path) -> String {
    let path = vault_config::relative(root, file);
    let is_note = path.to_lowercase().ends_with(".md");
    if is_note { path[..path.len() - 3].to_string() } else { path }
}

/// Whether `path` is `end` or ends with `/end`.
fn ends_with_path(path: &str, end: &str) -> bool {
    path.strip_suffix(end).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'))
}

impl FileNames {
    fn new(app: &App, folder: &Path) -> Self {
        let mut names = Self { by_name: HashMap::new(), moving: BTreeSet::new() };
        for file in app.notes.iter().chain(app.assets.iter().map(|(asset, _)| asset)) {
            let path = link_path(&app.vault_root, file).to_lowercase();
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            if file.starts_with(folder) {
                names.moving.insert(name.clone());
            }
            names.by_name.entry(name).or_default().push((path, file.clone()));
        }
        names
    }

    fn has(&self, root: &Path, file: &Path) -> bool {
        let path = link_path(root, file).to_lowercase();
        let name = path.rsplit('/').next().unwrap_or(&path);
        self.by_name.get(name).is_some_and(|files| files.iter().any(|(known, _)| *known == path))
    }

    /// The new text for a link target with a folder in it, if its file moved and the old text
    /// would not lead there anymore.
    fn retarget(&self, root: &Path, target: &str, old: &Path, new: &Path) -> Option<String> {
        let wanted = target.trim_matches('/').to_lowercase();
        let depth = wanted.matches('/').count();
        if depth == 0 {
            return None;
        }
        let name = wanted.rsplit('/').next()?;
        let (_, file) = self.by_name.get(name)?.iter().find(|(path, _)| ends_with_path(path, &wanted))?;
        let path = link_path(root, &moved(file, old, new)?);
        if ends_with_path(&path.to_lowercase(), &wanted) {
            return None;
        }
        // As many folders as the link had before.
        let mut starts = path.rmatch_indices('/').map(|(i, _)| i + 1);
        let start = starts.nth(depth).unwrap_or(0);
        Some(path[start..].to_string())
    }

    fn update_links(&self, app: &mut App, old: &Path, new: &Path) -> BTreeSet<PathBuf> {
        let root = app.vault_root.clone();
        let linking: BTreeSet<PathBuf> = self
            .moving
            .iter()
            .filter_map(|name| app.graph.backlinks.get(name))
            .flatten()
            .cloned()
            .collect();
        let mut changed = BTreeSet::new();
        for note in linking {
            let Ok(content) = vault::read_note(&note) else {
                continue;
            };
            let retarget = |target: &str| self.retarget(&root, target, old, new);
            let Some(content) = graph::retarget_links(&content, retarget) else {
                continue;
            };
            if snapshots::create_snapshot(&root, &note).is_ok() && vault::write_note(&note, &content).is_ok() {
                super::upsert_note_in_state(app, note.clone(), &content);
                changed.insert(note);
            }
        }
        changed
    }
}

/// Changes `[text](path)` links and covers after files moved. `names` are the names of the
/// files, `notes` the notes among them with their new paths.
pub fn update_file_links(
    app: &mut App,
    names: &[String],
    notes: &HashMap<PathBuf, PathBuf>,
    moved: &dyn Fn(&Path) -> Option<PathBuf>,
    existed: &dyn Fn(&Path) -> bool,
) -> BTreeSet<PathBuf> {
    let root = app.vault_root.clone();
    let linking = names.iter().filter_map(|name| app.graph.backlinks.get(name)).flatten().cloned();
    // Moved notes are at another distance from everything they link to.
    let linking: BTreeSet<PathBuf> = linking.chain(notes.values().cloned()).collect();
    let before: HashMap<&PathBuf, &PathBuf> = notes.iter().map(|(old, new)| (new, old)).collect();
    let moves = graph::Moves { vault_root: &root, moved, existed };
    let mut changed = BTreeSet::new();
    for note in linking {
        let Ok(content) = vault::read_note(&note) else {
            continue;
        };
        let folder = |note: &Path| note.parent().unwrap_or(&root).to_path_buf();
        let old = folder(before.get(&note).copied().unwrap_or(&note));
        let Some(content) = graph::retarget_files(&content, &old, &folder(&note), &moves) else {
            continue;
        };
        if snapshots::create_snapshot(&root, &note).is_ok() && vault::write_note(&note, &content).is_ok() {
            super::upsert_note_in_state(app, note.clone(), &content);
            changed.insert(note);
        }
    }
    changed
}

/// Notes and other files in a folder, also those BedRock does not list.
pub fn count_files(folder: &Path) -> (usize, usize) {
    let files = WalkDir::new(folder).into_iter().filter_map(Result::ok);
    files.filter(|entry| entry.file_type().is_file()).fold((0, 0), |(notes, others), entry| {
        if entry.path().extension().is_some_and(|extension| extension.eq_ignore_ascii_case("md")) {
            (notes + 1, others)
        } else {
            (notes, others + 1)
        }
    })
}

/// Deletes a folder with everything in it, to the Recycle Bin if that is the setting.
pub fn delete(app: &mut App, folder: &Path) -> Result<(), String> {
    if folder == app.vault_root || !folder.starts_with(&app.vault_root) {
        return Err("This folder cannot be deleted".to_string());
    }
    super::flush_all_pending_saves(app);
    let gone: Vec<PathBuf> =
        app.notes.iter().filter(|note| note.starts_with(folder)).cloned().collect();
    // With these the notes can come back one by one, see the settings.
    for note in &gone {
        let _ = snapshots::create_snapshot(&app.vault_root, note);
        let _ = crate::changes::log_removed(&app.vault_root, note);
    }
    // Tests must not fill the real Recycle Bin.
    if app.options.recycle_bin && !cfg!(test) {
        platform::recycle(folder)?;
    } else {
        std::fs::remove_dir_all(folder).map_err(|err| err.to_string())?;
    }
    app.notes.retain(|note| !note.starts_with(folder));
    for note in &gone {
        super::remove_path_from_tabs_and_history(app, note);
    }
    app.graph.remove_notes(&gone.iter().cloned().collect());
    if app.selected_note.as_ref().is_some_and(|note| note.starts_with(folder)) {
        file_menu::close_deleted_note(app);
    }
    rescan(app);
    file_menu::refresh(app);
    Ok(())
}

/// Something about folders changed outside of BedRock. Reads the vault again if notes moved.
pub fn check_outside_change(app: &mut App, path: &Path) {
    let is_known = app.extra.folders.iter().any(|folder| folder == path);
    let exists = path.is_dir();
    let has_notes = app.notes.iter().any(|note| note.starts_with(path));
    if exists && !is_known {
        let has_new_notes = count_files(path).0 > 0 && !has_notes;
        if has_new_notes { super::reload_vault(app) } else { rescan(app) }
    } else if !exists && (is_known || has_notes) {
        if has_notes { super::reload_vault(app) } else { rescan(app) }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    const NOTES: [(&str, &str); 6] = [
        ("Start.md", "[[Plan]] [[Games/Plan|p]] [[Projects/Games/Plan#Goal]] ![[Games/pic.png|90]] [[Other/Plan]]\n"),
        ("Projects/Games/Plan.md", "[[Games/Sub/Deep]] [[Start]]\n"),
        ("Projects/Games/Sub/Deep.md", "deep\n"),
        ("Projects/Todo.md", "`[[Games/Plan]]` [[Todo]]\n"),
        ("Other/Plan.md", "other\n"),
        ("Private/Diary.md", "secret\n"),
    ];

    fn vault_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let mut app = test_app(NOTES[0].1);
        for (path, text) in NOTES {
            vault::write_note(&root.join(path), text).expect("note");
            app.graph.update_note(root.join(path), text);
            app.notes.push(root.join(path));
        }
        std::fs::write(root.join("Projects/Games/pic.png"), "x").expect("picture");
        app.notes.sort();
        app.selected_note = Some(root.join("Start.md"));
        app.vault_config.ai_blocked = vec!["Private".into(), "Projects/Games/Sub".into()];
        app.vault_config.save(&root).expect("config");
        app.vault_root = root;
        rescan(&mut app);
        (dir, app)
    }

    fn read(app: &App, path: &str) -> String {
        std::fs::read_to_string(app.vault_root.join(path)).unwrap_or_default()
    }

    #[test]
    fn renaming_a_folder_keeps_every_link_working() {
        let (_dir, mut app) = vault_app();
        let games = app.vault_root.join("Projects").join("Games");
        let old_plan = games.join("Plan.md");
        snapshots::create_snapshot(&app.vault_root, &old_plan).expect("history");
        app.bookmarks = vec!["projects/games/plan.md".into(), "start.md".into()];
        app.open_tabs = vec![app.vault_root.join("Start.md"), old_plan];
        app.collapsed_dirs.insert(games.join("Sub"));

        assert_eq!(rename(&mut app, &games, "Play"), Ok(2));
        let start = "[[Plan]] [[Play/Plan|p]] [[Projects/Play/Plan#Goal]] ![[Play/pic.png|90]] [[Other/Plan]]\n";
        assert_eq!(read(&app, "Start.md"), start);
        assert_eq!(app.editor.as_str(), start, "the open note shows it too");
        assert_eq!(read(&app, "Projects/Play/Plan.md"), "[[Play/Sub/Deep]] [[Start]]\n");
        assert_eq!(read(&app, "Projects/Todo.md"), NOTES[3].1);

        let new_plan = app.vault_root.join("Projects").join("Play").join("Plan.md");
        assert!(app.notes.contains(&new_plan) && app.notes.len() == 6 && app.notes.is_sorted());
        assert_eq!(app.open_tabs[1], new_plan);
        assert_eq!(app.bookmarks, ["projects/play/plan.md", "start.md"]);
        assert!(app.graph.backlinks_for(&app.vault_root.join("Start.md")).contains(&new_plan));
        assert!(app.collapsed_dirs.contains(&new_plan.with_file_name("Sub")));
        assert_eq!(snapshots::list_snapshots(&app.vault_root, &new_plan).expect("history").len(), 2);
        assert!(app.assets.iter().any(|(asset, _)| asset.ends_with("Play/pic.png")));
    }

    #[test]
    fn rules_for_ai_tools_follow_the_folder() {
        let (_dir, mut app) = vault_app();
        let root = app.vault_root.clone();
        rename(&mut app, &root.join("Private"), "Secret").expect("rename");
        rename(&mut app, &root.join("Projects"), "Work").expect("rename");
        let saved = vault_config::VaultConfig::load(&root).expect("config");
        assert_eq!(saved.ai_blocked, ["Secret", "Work/Games/Sub"]);
        assert_eq!(saved, app.vault_config);

        // Out of a blocked folder, it stays blocked by itself.
        create(&mut app, &root.join("Secret"), "Inner").expect("create");
        move_into(&mut app, &root.join("Secret").join("Inner"), "").expect("move");
        let saved = vault_config::VaultConfig::load(&root).expect("config");
        assert_eq!(saved.ai_blocked, ["Secret", "Work/Games/Sub", "Inner"]);
    }

    #[test]
    fn moves_that_make_no_sense_change_nothing() {
        let (_dir, mut app) = vault_app();
        let root = app.vault_root.clone();
        let games = root.join("Projects").join("Games");
        assert!(move_into(&mut app, &games, "Projects").is_err(), "already there");
        assert!(move_into(&mut app, &games, "Projects/Games/Sub").is_err(), "into itself");
        assert!(move_into(&mut app, &games, "../out").is_err());
        assert!(rename(&mut app, &root.join("Other"), "private").is_err(), "exists");
        for name in ["", "a/b", ".hidden", "x?", "end."] {
            assert!(rename(&mut app, &games, name).is_err(), "{name}");
        }
        assert!(relocate(&mut app, &root, &root.join("x")).is_err());
        assert!(delete(&mut app, &root).is_err());
        assert!(games.join("Plan.md").exists());
        // Only upper and lower case.
        rename(&mut app, &games, "GAMES").expect("case");
        assert!(app.notes.iter().any(|note| note.to_string_lossy().contains("GAMES")));
        assert_eq!(app.vault_config.ai_blocked[1], "Projects/GAMES/Sub");
    }

    #[test]
    fn moving_a_folder_shortens_or_lengthens_links_as_needed() {
        let (_dir, mut app) = vault_app();
        let root = app.vault_root.clone();
        assert_eq!(move_into(&mut app, &root.join("Projects").join("Games"), "Other/New"), Ok(1));
        // `Games/Plan` still leads to the note, the full path does not.
        assert_eq!(
            read(&app, "Start.md"),
            "[[Plan]] [[Games/Plan|p]] [[New/Games/Plan#Goal]] ![[Games/pic.png|90]] [[Other/Plan]]\n"
        );
        assert!(root.join("Other").join("New").join("Games").join("Sub").join("Deep.md").exists());
    }

    #[test]
    fn empty_folders_are_shown_and_folders_can_be_deleted() {
        let (_dir, mut app) = vault_app();
        let root = app.vault_root.clone();
        let empty = create(&mut app, &root.join("Other"), "Empty").expect("create");
        assert!(app.extra.folders.contains(&empty));
        assert!(create(&mut app, &root.join("Other"), "empty").is_err());
        create_note(&mut app, &empty, "First").expect("note");
        assert_eq!(app.selected_note, Some(empty.join("First.md")));
        assert_eq!(count_files(&root.join("Projects")), (3, 1));

        delete(&mut app, &root.join("Other")).expect("delete");
        assert!(!root.join("Other").exists());
        assert!(app.selected_note.is_none() && app.editor.as_str().is_empty());
        assert_eq!(app.notes.len(), 5);
        assert!(!app.graph.forward.keys().any(|note| note.starts_with(root.join("Other"))));
    }

    #[test]
    fn folders_renamed_by_other_programs_are_noticed() {
        let (_dir, mut app) = vault_app();
        let root = app.vault_root.clone();
        std::fs::rename(root.join("Private"), root.join("Moved")).expect("rename");
        check_outside_change(&mut app, &root.join("Private"));
        check_outside_change(&mut app, &root.join("Moved"));
        assert!(app.notes.contains(&root.join("Moved").join("Diary.md")));
        assert!(!app.notes.contains(&root.join("Private").join("Diary.md")));
        std::fs::create_dir(root.join("Later")).expect("folder");
        check_outside_change(&mut app, &root.join("Later"));
        assert!(app.extra.folders.contains(&root.join("Later")));
    }
}
