//! The automatic backup: once a day, in the background, only when a note changed.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::futures::channel::oneshot;
use iced::widget::{column, row, text};
use iced::{Alignment, Element, Length, Task};

use super::options::Flag;
use super::settings::{small_button, toggle_switch};
use super::{App, Message, extras::Change, platform, theme};
use crate::backup::{self, Backup};

/// The start of the app comes first.
const FIRST: Duration = Duration::from_secs(60);
const NEXT: Duration = Duration::from_secs(60 * 60);

pub struct Backups {
    next: Instant,
    is_running: bool,
    /// Day of the latest one, for the settings.
    latest: Option<String>,
    problem: String,
}

impl Default for Backups {
    fn default() -> Self {
        Self { next: Instant::now() + FIRST, is_running: false, latest: None, problem: String::new() }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    Done(Result<Option<Backup>, String>),
    Choose,
    Chosen(Option<PathBuf>),
    /// Selects a file or folder in the Explorer.
    Show(PathBuf),
}

/// Where the backups go, and whether that is on this computer without being chosen.
fn place(app: &App) -> Option<(PathBuf, bool)> {
    if let Some(folder) = &app.options.backup_folder {
        return Some((folder.join("BedRock backups"), false));
    }
    let here = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("BedRock").join("backups");
    Some((here, true))
}

/// Finds the latest backup for the settings.
pub fn look(app: &mut App) {
    app.extra.backups.latest = place(app).and_then(|(place, _)| backup::latest(&app.vault_root, &place));
}

fn make(vault: &Path, chosen: Option<&Path>, place: &Path) -> Result<Option<Backup>, String> {
    if let Some(chosen) = chosen.filter(|chosen| !chosen.is_dir()) {
        return Err(format!("{} is not there. Is the drive connected?", chosen.display()));
    }
    std::fs::create_dir_all(place).map_err(|err| format!("{}: {err}", place.display()))?;
    let most = if chosen.is_some() { u64::MAX } else { backup::MOST_HERE };
    backup::daily(vault, place, &crate::templates::today(), most)
}

/// Called twice a second. Makes a backup when it is time for that.
pub fn tick(app: &mut App) -> Task<Message> {
    let backups = &app.extra.backups;
    let is_ready = app.extra.loading.is_none() && app.extra.welcome.is_none() && app.vault_root.is_dir();
    if !app.options.auto_backup || backups.is_running || Instant::now() < backups.next || !is_ready {
        return Task::none();
    }
    let Some((place, _)) = place(app) else { return Task::none() };
    super::flush_all_pending_saves(app);
    app.extra.backups.is_running = true;
    if cfg!(test) {
        return Task::none();
    }
    let (send, done) = oneshot::channel();
    let (vault, chosen) = (app.vault_root.clone(), app.options.backup_folder.clone());
    let _ = std::thread::Builder::new().name("backup".to_string()).spawn(move || {
        // Nobody listens anymore if the app is closing.
        let _ = send.send(make(&vault, chosen.as_deref(), &place));
    });
    Task::perform(done, |done| Message::Backups(Event::Done(done.unwrap_or_else(|_| Err("it stopped".to_string())))))
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Done(done) => {
            app.extra.backups.is_running = false;
            app.extra.backups.next = Instant::now() + NEXT;
            let problem = match done {
                Ok(Some(backup)) if !backup.missed.is_empty() => {
                    format!("{} files could not be read, like {}", backup.missed.len(), backup.missed[0].display())
                }
                Ok(_) => String::new(),
                Err(problem) => problem,
            };
            // Said once, not every hour.
            if !problem.is_empty() && problem != app.extra.backups.problem {
                app.status = format!("Automatic backup: {problem}");
            }
            app.extra.backups.problem = problem;
            look(app);
        }
        Event::Choose => {
            let (send, chosen) = oneshot::channel();
            // The dialog waits for the user, so it gets its own thread.
            let _ = std::thread::Builder::new().spawn(move || send.send(platform::pick_folder("Choose the folder for the backups")));
            return Task::perform(chosen, |chosen| Message::Backups(Event::Chosen(chosen.unwrap_or_default())));
        }
        Event::Chosen(None) => {}
        Event::Chosen(Some(folder)) => {
            let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            if real(&folder).starts_with(real(&app.vault_root)) {
                app.extra.backups.problem = "This folder belongs to your notes. Choose one outside of them".to_string();
                return Task::none();
            }
            app.options.backup_folder = Some(folder);
            app.extra.backups.problem.clear();
            app.extra.backups.next = Instant::now();
            super::persist_app_prefs(app);
            look(app);
        }
        Event::Show(path) => super::show_in_explorer(app, &path),
    }
    Task::none()
}

/// The place of the backups with what can be done about it.
pub fn view(app: &App, p: theme::PaletteTokens) -> Element<'_, Message> {
    let (backups, is_on) = (&app.extra.backups, app.options.auto_backup);
    let Some((place, is_here)) = place(app) else { return text("").into() };
    let place_name = if is_here { "On this computer".to_string() } else { place.display().to_string() };
    let when = match &backups.latest {
        _ if !is_on => "off".to_string(),
        _ if backups.is_running => "working…".to_string(),
        Some(day) => format!("last one {day}"),
        None => "the first one comes soon".to_string(),
    };
    let mut line = row![text(format!("{place_name}, {when}")).size(12).color(p.text_muted).width(Length::Fill)].spacing(8).align_y(Alignment::Center);
    if backups.latest.is_some() {
        line = line.push(small_button("Show", Message::Backups(Event::Show(place))));
    }
    line = line.push(small_button("Choose a folder…", Message::Backups(Event::Choose)));
    line = line.push(toggle_switch(is_on, p, Message::Extra(Change::Flag(Flag::AutoBackup))));
    let mut lines = column![line].spacing(6);
    if !backups.problem.is_empty() {
        lines = lines.push(text(backups.problem.as_str()).size(12).color(p.text_primary));
    } else if is_here && is_on {
        lines = lines.push(text("Choose a folder on another drive, so your notes are safe even if this computer breaks.").size(12).color(p.text_quiet));
    }
    lines.into()
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    #[test]
    fn a_backup_runs_when_it_is_time_and_says_a_problem_once() {
        let mut app = test_app("");
        let dir = tempfile::tempdir().expect("tempdir");
        app.vault_root = dir.path().to_path_buf();
        app.extra.loading = None;
        let _ = tick(&mut app);
        assert!(!app.extra.backups.is_running, "not at the start");
        app.extra.backups.next = Instant::now();
        app.options.auto_backup = false;
        let _ = tick(&mut app);
        assert!(!app.extra.backups.is_running, "turned off");
        app.options.auto_backup = true;
        let _ = tick(&mut app);
        assert!(app.extra.backups.is_running);
        let _ = update(&mut app, Event::Done(Err("no drive".to_string())));
        assert!(!app.extra.backups.is_running && app.status.contains("no drive"));
        app.status.clear();
        let _ = update(&mut app, Event::Done(Err("no drive".to_string())));
        assert!(app.status.is_empty());
        let _ = view(&app, theme::current());

        let inside = app.vault_root.clone();
        let _ = update(&mut app, Event::Chosen(Some(inside)));
        assert!(app.options.backup_folder.is_none(), "never into the notes");
        let gone = dir.path().join("gone");
        assert!(make(&app.vault_root, Some(&gone), &gone.join("BedRock backups")).is_err());
        assert!(!gone.exists());
    }
}
