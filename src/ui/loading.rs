//! Reads the vault while the window is open already: first the names of all files, then the
//! links between the notes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use iced::Task;
use iced::futures::channel::oneshot;

use super::{App, Message};
use crate::graph::KnowledgeGraph;
use crate::vault_config::VaultConfig;
use crate::{guides, perf, starter, vault};

#[derive(Debug, Clone)]
pub enum Event {
    Files(u64, Box<Files>),
    Links(u64, Box<KnowledgeGraph>),
}

#[derive(Debug, Clone, Default)]
pub struct Files {
    pub found: vault::Files,
    /// The folder was empty, so it got the folders and notes to start with.
    is_new: bool,
    problem: Option<String>,
}

pub struct Loading {
    /// Answers with another number belong to a vault that is not open anymore.
    number: u64,
    /// The vault was just opened, so nothing of it is on the screen.
    is_first: bool,
    pub has_files: bool,
    since: SystemTime,
}

/// Names of all files the settings do not hide. An empty vault gets two notes to start with.
fn read_files(root: &Path, config: &VaultConfig) -> Files {
    let scan = perf::time("boot", "scan", || vault::scan_all(root));
    // Only for a vault that is really empty, not one that failed to load.
    let is_empty = scan.as_ref().is_ok_and(|found| found.notes.is_empty());
    let is_new = is_empty && scan.as_ref().is_ok_and(|found| found.assets.is_empty() && found.folders.is_empty());
    let mut problem = None;
    let mut found = scan.unwrap_or_else(|err| {
        problem = Some(format!("Scan error: {err}"));
        vault::Files::default()
    });
    if is_new {
        match starter::write(root) {
            Ok(notes) => found.notes.extend(notes),
            Err(err) => problem = Some(format!("The first notes could not be written: {err}")),
        }
        found.notes.sort();
        // They came with the notes.
        found.folders = found.notes.iter().filter_map(|note| note.parent()).filter(|folder| *folder != root).map(Path::to_path_buf).collect();
        found.folders.sort();
        found.folders.dedup();
    } else if is_empty {
        for (name, content) in
            [("BedRock.md", super::STARTER_WELCOME), ("Projects.md", super::STARTER_PROJECTS)]
        {
            let path = root.join(name);
            if !path.exists() && vault::write_note(&path, content).is_ok() {
                found.notes.push(path);
            }
        }
    }
    found.notes.retain(|note| !config.is_excluded(root, note));
    found.assets.retain(|(file, _)| !config.is_excluded(root, file));
    found.folders.retain(|folder| !config.is_excluded(root, folder));
    super::remove_old_index(root);
    Files { found, is_new, problem }
}

/// Starts reading the vault again. What is on the screen stays until the answers come.
pub fn start(app: &mut App, is_first: bool) -> Task<Message> {
    app.extra.loads += 1;
    let number = app.extra.loads;
    app.extra.loading =
        Some(Loading { number, is_first, has_files: false, since: SystemTime::now() });
    let (root, config) = (app.vault_root.clone(), app.vault_config.clone());
    // Tests look at the result right away.
    if cfg!(test) {
        let files = read_files(&root, &config);
        let notes = files.found.notes.clone();
        update(app, Event::Files(number, Box::new(files)));
        update(app, Event::Links(number, Box::new(KnowledgeGraph::from_files(&notes))));
        return Task::none();
    }
    let (send_files, files) = oneshot::channel();
    let (send_links, links) = oneshot::channel();
    let thread = std::thread::Builder::new().name("vault".to_string());
    let started = thread.spawn(move || {
        let files = read_files(&root, &config);
        let notes = files.found.notes.clone();
        // Nobody listens anymore if the app is closing.
        let _ = send_files.send(files);
        let _ = send_links.send(perf::time("boot", "graph", || KnowledgeGraph::from_files(&notes)));
        // Skills may have come from an AI tool or a sync.
        let _ = guides::write(&root, &config, None);
    });
    if let Err(err) = started {
        app.extra.loading = None;
        app.extra.is_activity_old = true;
        app.status = format!("The vault could not be read: {err}");
        return Task::none();
    }
    let lost = || Files { problem: Some("The vault could not be read".into()), ..Files::default() };
    Task::batch([
        Task::perform(files, move |files| {
            Message::Loading(Event::Files(number, Box::new(files.unwrap_or_else(|_| lost()))))
        }),
        Task::perform(links, move |links| {
            Message::Loading(Event::Links(number, Box::new(links.unwrap_or_default())))
        }),
    ])
}

/// The reason to wait with changes that need all links, such as moving a note.
pub fn wait(app: &App) -> Result<(), String> {
    match app.extra.loading {
        Some(_) => Err("Still loading the vault, try again in a moment".to_string()),
        None => Ok(()),
    }
}

pub fn update(app: &mut App, event: Event) {
    let Some(loading) = &mut app.extra.loading else {
        return;
    };
    let (is_first, since) = (loading.is_first, loading.since);
    match event {
        Event::Files(number, files) if number == loading.number => {
            loading.has_files = true;
            take_files(app, *files, is_first);
        }
        Event::Links(number, graph) if number == loading.number => {
            app.extra.loading = None;
            app.extra.is_activity_old = true;
            take_links(app, *graph, since);
        }
        _ => {}
    }
}

fn take_files(app: &mut App, files: Files, is_first: bool) {
    let Files { found, is_new, problem } = files;
    if is_new {
        app.vault_config.auto_organize = true;
        let _ = app.vault_config.save(&app.vault_root);
    }
    let known: HashSet<&PathBuf> = found.notes.iter().collect();
    // Notes that were made while the vault was read.
    let added: Vec<PathBuf> = std::mem::take(&mut app.notes)
        .into_iter()
        .filter(|note| !known.contains(note) && note.is_file())
        .filter(|note| !app.vault_config.is_excluded(&app.vault_root, note))
        .collect();
    drop(known);
    app.notes = found.notes;
    if !added.is_empty() {
        app.notes.extend(added);
        app.notes.sort();
    }
    app.assets = found.assets;
    app.extra.folders = found.folders;
    app.finder.mark_stale();
    if is_first {
        app.collapsed_dirs = app.extra.folders.iter().cloned().collect();
        // Until something is chosen, the dashboard is the first page. Opening a note leaves it.
        if app.selected_note.is_none() {
            if let Some(note) = super::start_note(app) {
                let status = app.status.clone();
                super::open_note_in_tab(app, note, true);
                app.status = status;
            }
            if !app.extra.is_extra_window {
                super::home::open(app);
                if app.status.is_empty() && !cfg!(test) && crate::crash::take_new() {
                    app.status = "BedRock closed by itself last time. Why is in Settings, Advanced, Crash file".to_string();
                }
            }
        }
    }
    if let Some(problem) = problem {
        app.status = problem;
    }
}

fn take_links(app: &mut App, graph: KnowledgeGraph, since: SystemTime) {
    app.graph = graph;
    let notes: HashSet<&PathBuf> = app.notes.iter().collect();
    let gone: HashSet<PathBuf> =
        app.graph.forward.keys().filter(|note| !notes.contains(note)).cloned().collect();
    if !gone.is_empty() {
        app.graph.remove_notes(&gone);
    }
    // Notes that were added or changed while the links were read.
    let since = since.checked_sub(Duration::from_secs(1)).unwrap_or(since);
    let is_new = |note: &&PathBuf| {
        !app.graph.forward.contains_key(*note)
            || std::fs::metadata(note).and_then(|file| file.modified()).is_ok_and(|time| time >= since)
    };
    let changed: Vec<PathBuf> = app.notes.iter().filter(is_new).cloned().collect();
    app.graph.reread(&changed);
    super::invalidate_unlinked_cache(app);
    super::refresh_backlinks_data_if_needed(app);
    app.extra.brain.forget();
    app.extra.previews.clear();
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    #[test]
    fn changes_during_loading_are_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let note = |name: &str, text: &str| {
            let path = root.join(name);
            vault::write_note(&path, text).expect("note");
            path
        };
        let (a, b) = (note("A.md", "[[Old]]"), note("B.md", "x"));
        let package = note("web/node_modules/p/README.md", "[[A]]");
        let mut app = test_app("");
        app.vault_root = root.clone();
        app.extra.loads = 4;
        let since = SystemTime::now();
        app.extra.loading = Some(Loading { number: 4, is_first: true, has_files: false, since });
        assert!(wait(&app).is_err());
        let files = read_files(&root, &app.vault_config);
        assert_eq!(files.found.notes, [a.clone(), b.clone()]);
        let graph = KnowledgeGraph::from_files(&files.found.notes);

        // Until the answers come, one note is changed, one made and one deleted.
        vault::write_note(&a, "[[New]]").expect("change");
        let c = note("C.md", "[[A]]");
        app.notes = vec![c.clone()];
        update(&mut app, Event::Files(3, Box::new(Files::default())));
        assert_eq!(app.notes, [c.clone()], "answers for another vault do not count");
        update(&mut app, Event::Files(4, Box::new(files)));
        assert_eq!(app.notes, [a.clone(), b.clone(), c.clone()]);
        assert_eq!(app.selected_note, Some(a.clone()));
        assert_eq!(app.mode, super::super::ViewMode::Home);
        assert_eq!(app.extra.folders, [root.join("web")]);
        std::fs::remove_file(&b).expect("delete");
        app.notes.retain(|note| *note != b);
        update(&mut app, Event::Links(4, Box::new(graph)));
        assert!(wait(&app).is_ok());
        assert_eq!(app.graph.forward[&a], ["new"]);
        assert_eq!(app.graph.backlinks_for(&a), [c]);
        assert!(!app.graph.forward.contains_key(&b) && !app.graph.forward.contains_key(&package));
    }

    #[test]
    fn an_empty_vault_gets_starter_notes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        let _ = start(&mut app, true);
        assert_eq!(app.notes.len(), 7);
        assert_eq!(app.graph.forward.len(), 7);
        assert!(app.selected_note.is_some() && app.extra.loading.is_none());
        assert!(dir.path().join("Decisions").is_dir() && app.vault_config.auto_organize && !dir.path().join("Categories").exists());
    }
}
