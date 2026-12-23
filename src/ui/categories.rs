//! The Categories list of the sidebar: all notes sorted by what they are, with their files
//! left where they are. Moving them is a step of its own, shown before and undone in one go.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::widget::tooltip::Position;
use iced::widget::{Column, Space, button, checkbox, column, container, mouse_area, operation, row, scrollable, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding, Task};

use super::icons::{self, IconKind};
use super::theme::{self, PaletteTokens};
use super::{App, Message, SidebarTab, file_menu, folders, hint};
use crate::categories::{self, Category, Entry, Move, OTHER};
use crate::{plan, presets};
use crate::vault_config::VaultConfig;

/// Notes shown per category before "Show more".
const STEP: usize = 100;
/// Sorting waits for this long after a change.
const AFTER_LIST: Duration = Duration::from_millis(800);
const AFTER_SAVE: Duration = Duration::from_secs(5);
const MAX_MOVES: usize = 500;
/// Notes moved by themselves in one go, so that the window never waits long.
const AT_ONCE: usize = 10;
/// A note that was just written is left alone, somebody may still work on it.
const QUIET: Duration = Duration::from_secs(60);
const TRY_AGAIN: Duration = Duration::from_secs(15);
const LOOK_FOR_PLAN: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub enum Event {
    /// The entries, what may move by itself, and how writing the index notes went.
    Sorted(PathBuf, Vec<Entry>, Vec<Move>, Result<usize, String>),
    Toggle(String),
    More,
    /// Starts typing a note for a category, by its place in the list.
    AddNote(usize),
    AddCategory,
    Typed(String),
    Submit,
    CloseInput,
    Remove(String),
    Indexes(bool),
    /// Loose notes move by themselves.
    Automatic(bool),
    UndoAutomatic,
    HideMoved,
    Tidy,
    Pick(usize, bool),
    PickFolder(usize, bool),
    PickAll(bool),
    MoveNow,
    UndoMoves,
    CloseTidy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    Note(usize),
    Category,
}

#[derive(Default)]
struct Tidy {
    moves: Vec<(Move, bool)>,
    /// Empty folders that may go.
    folders: Vec<(String, bool)>,
    /// What was moved, to undo it.
    done: Vec<Move>,
    /// Folders that went, to undo it.
    gone: Vec<String>,
    problems: Vec<String>,
    /// An AI tool made this list.
    is_plan: bool,
}

#[derive(Default)]
pub struct Sidebar {
    entries: Vec<Entry>,
    names: Vec<Category>,
    is_ready: bool,
    is_busy: bool,
    open: HashSet<String>,
    limit: usize,
    /// Of the list of notes that was sorted.
    key: u64,
    seen_tree: Option<u64>,
    due: Option<Instant>,
    input: Option<Input>,
    typed: String,
    problem: Option<String>,
    tidy: Option<Tidy>,
    /// To be moved by themselves, and when to look at them.
    waiting: Vec<Move>,
    next_move: Option<Instant>,
    /// What was moved by itself since the start.
    moved: Vec<Move>,
    /// Loose notes somebody saw in the list and left where they are.
    refused: Vec<Move>,
    /// When the list of an AI tool that was shown was written, and when to look again.
    seen_plan: Option<std::time::SystemTime>,
    next_plan: Option<Instant>,
}

impl Sidebar {
    pub fn is_asking(&self) -> bool {
        self.tidy.is_some()
    }

    pub fn close(&mut self) {
        let left = self.tidy.take().filter(|tidy| !tidy.is_plan).map(|tidy| tidy.moves).unwrap_or_default();
        self.refuse(left.into_iter().map(|(step, _)| step));
    }

    fn refuse(&mut self, steps: impl Iterator<Item = Move>) {
        self.refused.extend(steps.filter(|step| categories::is_loose(&step.from)));
        self.waiting.retain(|step| !self.refused.iter().any(|other| other.from == step.from));
    }

    /// A note was saved, so its category or description may be another one.
    pub fn touch(&mut self) {
        self.due = Some(Instant::now() + AFTER_SAVE);
    }
}

fn send(event: Event) -> Message {
    Message::Categories(event)
}

fn is_shown(app: &App) -> bool {
    app.sidebar_open && app.sidebar_tab == SidebarTab::Categories
}

/// Moves some of the waiting notes, but none that is open or was just written.
fn organize(app: &mut App) {
    for step in std::mem::take(&mut app.extra.categories.refused).into_iter().filter(|_| app.vault_config.auto_organize) {
        let _ = categories::log_move(&app.vault_root, &Move { to: step.from.clone(), ..step });
    }
    let state = &app.extra.categories;
    let is_due = !state.waiting.is_empty() && state.next_move.is_none_or(|time| Instant::now() >= time);
    if !is_due || state.is_asking() || app.is_dirty || app.editing || app.editing_block.is_some() {
        return;
    }
    let waiting = std::mem::take(&mut app.extra.categories.waiting);
    let (mut ready, mut later) = (Vec::new(), Vec::new());
    for step in waiting {
        let path: PathBuf = app.vault_root.join(&step.from).components().collect();
        let Ok(file) = path.metadata() else {
            continue;
        };
        let is_quiet = cfg!(test) || file.modified().ok().and_then(|time| time.elapsed().ok()).is_some_and(|age| age >= QUIET);
        let is_open = app.selected_note.as_ref() == Some(&path) || app.extra.split.as_ref().is_some_and(|split| split.path == path);
        if is_quiet && !is_open && ready.len() < AT_ONCE { ready.push(step) } else { later.push(step) }
    }
    let state = &mut app.extra.categories;
    state.waiting = later;
    state.next_move = Some(Instant::now() + TRY_AGAIN);
    // Written before, so that a problem in the middle cannot move a note twice.
    ready.retain(|step| categories::log_move(&app.vault_root, step).is_ok());
    if ready.is_empty() {
        return;
    }
    let (done, problems) = relocate(app, ready);
    if let Some(problem) = problems.into_iter().next() {
        app.extra.categories.problem = Some(problem);
    }
    if let Some(step) = done.first() {
        let folder = step.to.rsplit_once('/').map_or("", |(folder, _)| folder);
        app.status = if done.len() == 1 { format!("Moved {} to {folder}", step.from) } else { format!("Moved {} notes to their folders", done.len()) };
    }
    app.extra.categories.moved.extend(done);
}

/// Shows the list of an AI tool as soon as it is there.
fn look_for_plan(app: &mut App) {
    let state = &mut app.extra.categories;
    if state.next_plan.is_some_and(|time| Instant::now() < time) && !cfg!(test) {
        return;
    }
    state.next_plan = Some(Instant::now() + LOOK_FOR_PLAN);
    let written = plan::path(&app.vault_root).metadata().and_then(|file| file.modified()).ok();
    let is_new = written.is_some() && written != state.seen_plan;
    if is_new && !state.is_asking() && !app.is_dirty && !app.editing && app.editing_block.is_none() {
        state.seen_plan = written;
        app.extra.organizer = None;
        show_plan(app);
    }
}

/// Whether notes went to most of the few big folders.
fn uses_few(done: &[Move]) -> bool {
    let folders: Vec<Category> = presets::find(presets::FEW).into_iter().flat_map(|preset| preset.folders()).collect();
    let is_used = |folder: &&Category| done.iter().any(|step| step.to.split('/').next() == Some(folder.name.as_str()));
    folders.iter().filter(is_used).count() * 2 > folders.len()
}

pub fn has_plan(app: &App) -> bool {
    plan::path(&app.vault_root).is_file()
}

pub fn show_plan(app: &mut App) {
    super::flush_all_pending_saves(app);
    let moves = match plan::load(&app.vault_root, &app.vault_config) {
        Ok(moves) => moves,
        Err(err) => {
            app.status = format!("The list of your AI could not be read: {err}");
            return;
        }
    };
    if moves.is_empty() {
        app.status = "Nothing in the list of your AI is left to move".to_string();
        let _ = std::fs::remove_file(plan::path(&app.vault_root));
        return;
    }
    let folders = categories::empty_folders(&app.vault_root, &app.vault_config).into_iter().map(|folder| (folder, true)).collect();
    app.extra.categories.tidy = Some(Tidy { moves: moves.into_iter().map(|step| (step, true)).collect(), folders, is_plan: true, ..Tidy::default() });
}

/// Sorts again in the background when the notes changed and somebody needs the result.
pub fn refresh(app: &mut App) -> Task<Message> {
    // The folder on the welcome page is only a suggestion.
    if app.extra.welcome.is_some() {
        return Task::none();
    }
    if !app.extra.is_extra_window && app.extra.loading.is_none() {
        look_for_plan(app);
    }
    // The window with everything does this already.
    if app.extra.is_extra_window || app.extra.loading.is_some() || !(is_shown(app) || app.vault_config.has_indexes || app.vault_config.auto_organize) {
        return Task::none();
    }
    organize(app);
    let state = &mut app.extra.categories;
    if state.seen_tree != app.tree_key {
        state.seen_tree = app.tree_key;
        let mut hasher = DefaultHasher::new();
        for note in app.notes.iter().chain(app.assets.iter().map(|(file, _)| file)) {
            hasher.write(note.as_os_str().as_encoded_bytes());
            hasher.write_u8(0xFF);
        }
        let key = hasher.finish();
        if state.key != key {
            state.key = key;
            state.due = Some(Instant::now() + if state.is_ready { AFTER_LIST } else { Duration::ZERO });
        }
    }
    if state.is_busy || state.due.is_none_or(|due| Instant::now() < due) {
        return Task::none();
    }
    state.due = None;
    state.is_busy = true;
    let files: Vec<PathBuf> = app.assets.iter().map(|(file, _)| file.clone()).collect();
    let (root, notes, config) = (app.vault_root.clone(), app.notes.clone(), app.vault_config.clone());
    let busy = app.selected_note.clone().filter(|_| app.is_dirty || app.editing || app.editing_block.is_some());
    Task::perform(
        async move {
            let (entries, moves, written) = sort(&root, &notes, &files, &config, busy.as_deref());
            (root, entries, moves, written)
        },
        |(root, entries, moves, written)| send(Event::Sorted(root, entries, moves, written)),
    )
}

type Sorted = (Vec<Entry>, Vec<Move>, Result<usize, String>);

fn sort(root: &Path, notes: &[PathBuf], files: &[PathBuf], config: &VaultConfig, busy: Option<&Path>) -> Sorted {
    let entries = categories::sort(root, notes, config);
    let moves = if config.auto_organize { categories::automatic(root, config, &entries, files) } else { Vec::new() };
    let written = if config.has_indexes {
        categories::write_indexes(root, config, &entries, busy).map(|paths| paths.len()).map_err(|err| format!("The index notes could not be written: {err}"))
    } else {
        Ok(0)
    };
    (entries, moves, written)
}

fn sort_now(app: &mut App) {
    app.extra.categories.due = Some(Instant::now());
}

fn save(app: &mut App) {
    if let Err(err) = app.vault_config.save(&app.vault_root) {
        app.extra.categories.problem = Some(format!("Could not save the vault settings: {err}"));
    }
    sort_now(app);
}

fn input_id() -> iced::widget::Id {
    iced::widget::Id::new("category-input")
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let state = &mut app.extra.categories;
    match event {
        Event::Sorted(root, entries, moves, written) => {
            state.is_busy = false;
            if root != app.vault_root {
                (state.waiting, state.moved) = (Vec::new(), Vec::new());
                state.is_ready = false;
                state.due = Some(Instant::now());
                return Task::none();
            }
            state.names = categories::all(&app.vault_config);
            state.entries = entries;
            state.is_ready = true;
            state.waiting = moves;
            if let Err(problem) = written {
                state.problem = Some(problem);
            }
        }
        Event::Toggle(name) => {
            state.limit = STEP;
            if !state.open.remove(&name) {
                state.open.insert(name);
            }
        }
        Event::More => state.limit += STEP * 5,
        Event::AddNote(category) => return ask(state, Input::Note(category)),
        Event::AddCategory => return ask(state, Input::Category),
        Event::Typed(typed) => state.typed = typed,
        Event::CloseInput => {
            state.input = None;
            state.problem = None;
        }
        Event::Submit => {
            if let Err(problem) = submit(app) {
                app.extra.categories.problem = Some(problem);
            }
        }
        Event::Remove(name) => {
            app.vault_config.categories.retain(|line| categories::parse(line).is_none_or(|category| category.name != name));
            save(app);
        }
        Event::Indexes(is_on) => {
            app.vault_config.has_indexes = is_on;
            save(app);
        }
        Event::Automatic(is_on) => {
            app.vault_config.auto_organize = is_on;
            state.waiting.clear();
            save(app);
        }
        Event::UndoAutomatic => {
            let back = std::mem::take(&mut state.moved).into_iter().rev().map(|step| Move { from: step.to, to: step.from }).collect();
            let (done, problems) = relocate(app, back);
            app.status = format!("{} notes are back where they were and stay there", done.len());
            app.extra.categories.problem = problems.into_iter().next();
        }
        Event::HideMoved => state.moved.clear(),
        Event::Tidy => app.extra.categories.tidy = Some(look(app)),
        Event::Pick(at, is_on) => {
            if let Some((_, picked)) = state.tidy.as_mut().and_then(|tidy| tidy.moves.get_mut(at)) {
                *picked = is_on;
            }
        }
        Event::PickFolder(at, is_on) => {
            if let Some((_, picked)) = state.tidy.as_mut().and_then(|tidy| tidy.folders.get_mut(at)) {
                *picked = is_on;
            }
        }
        Event::PickAll(is_on) => {
            if let Some(tidy) = &mut state.tidy {
                let moves = tidy.moves.iter_mut().map(|(_, picked)| picked);
                moves.chain(tidy.folders.iter_mut().map(|(_, picked)| picked)).for_each(|picked| *picked = is_on);
            }
        }
        Event::MoveNow => {
            let Some(tidy) = &mut state.tidy else {
                return Task::none();
            };
            let (wanted, left): (Vec<_>, Vec<_>) = std::mem::take(&mut tidy.moves).into_iter().partition(|(_, picked)| *picked);
            let folders: Vec<String> = std::mem::take(&mut tidy.folders).into_iter().filter(|(_, picked)| *picked).map(|(folder, _)| folder).collect();
            let is_plan = tidy.is_plan;
            if is_plan {
                let _ = std::fs::remove_file(plan::path(&app.vault_root));
            }
            state.refuse(left.into_iter().map(|(step, _)| step));
            let wanted = wanted.into_iter().map(|(step, _)| step).collect();
            let (done, mut problems) = relocate(app, wanted);
            if is_plan && uses_few(&done) && app.vault_config.presets != [presets::FEW] {
                // Else the next new note would get one of the many small folders again.
                app.vault_config.presets = vec![presets::FEW.to_string()];
                save(app);
            }
            let mut gone = Vec::new();
            for folder in folders {
                match categories::remove_empty(&app.vault_root.join(&folder)) {
                    Ok(()) => {
                        gone.extend(categories::remove_left(&app.vault_root, &folder));
                        gone.push(folder);
                    }
                    // It went with the note that was in it.
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => gone.push(folder),
                    Err(err) => problems.push(format!("{folder}: {err}")),
                }
            }
            folders::rescan(app);
            if is_plan {
                // Only the few big folders are to be seen at first.
                app.collapsed_dirs.extend(app.extra.folders.iter().cloned());
            }
            app.extra.categories.tidy = Some(Tidy { done, gone, problems, is_plan, ..Tidy::default() });
        }
        Event::UndoMoves => {
            let (done, gone) = state.tidy.take().map(|tidy| (tidy.done, tidy.gone)).unwrap_or_default();
            state.refuse(done.iter().cloned());
            let back = done.into_iter().rev().map(|step| Move { from: step.to, to: step.from }).collect();
            let (_, mut problems) = relocate(app, back);
            for folder in gone {
                if let Err(err) = std::fs::create_dir_all(app.vault_root.join(&folder)) {
                    problems.push(format!("{folder}: {err}"));
                }
            }
            folders::rescan(app);
            if problems.is_empty() {
                app.status = "The notes are back where they were".to_string();
            } else {
                app.extra.categories.tidy = Some(Tidy { problems, ..Tidy::default() });
            }
        }
        Event::CloseTidy => state.close(),
    }
    Task::none()
}

/// What could move, read fresh so that the preview shows what is on the disk now.
fn look(app: &mut App) -> Tidy {
    super::flush_all_pending_saves(app);
    let entries = categories::sort(&app.vault_root, &app.notes, &app.vault_config);
    let moves = categories::tidy(&app.vault_root, &app.vault_config, &entries);
    let files: Vec<PathBuf> = app.assets.iter().map(|(file, _)| file.clone()).collect();
    let texts = categories::tidy_texts(&app.vault_root, &app.vault_config, &entries, &files);
    let moves = moves.into_iter().chain(texts).take(MAX_MOVES);
    // A text without a clear category would only get another ending.
    let is_picked = |step: &Move| !categories::is_loose(&step.to);
    let mut moves: Vec<(Move, bool)> = moves.map(|step| { let is_on = is_picked(&step); (step, is_on) }).collect();
    moves.sort_by_key(|(_, is_on)| !is_on);
    let folders = categories::empty_folders(&app.vault_root, &app.vault_config).into_iter().map(|folder| (folder, true)).collect();
    Tidy { moves, folders, ..Tidy::default() }
}

/// Shows what could move into the folders that were just chosen.
pub fn offer(app: &mut App) -> Task<Message> {
    sort_now(app);
    let tidy = look(app);
    app.extra.categories.tidy = Some(tidy);
    Task::none()
}

fn ask(state: &mut Sidebar, input: Input) -> Task<Message> {
    if state.input == Some(input) {
        state.input = None;
        return Task::none();
    }
    state.input = Some(input);
    state.typed.clear();
    state.problem = None;
    operation::focus(input_id())
}

fn submit(app: &mut App) -> Result<(), String> {
    let state = &app.extra.categories;
    let typed = state.typed.clone();
    match state.input {
        Some(Input::Note(at)) => {
            let folder = if at < state.names.len() {
                categories::folder_for(&state.names, &state.entries, at)
            } else {
                app.vault_config.new_note_folder.clone()
            };
            let folder: PathBuf = app.vault_root.join(folder).components().collect();
            super::sanitize_note_filename(&typed)?;
            std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
            folders::create_note(app, &folder, &typed)?;
            folders::rescan(app);
        }
        Some(Input::Category) => {
            let new = categories::parse(&typed).ok_or("This name does not work. Write it like: Recipes: cooking, food")?;
            let is_known = |name: &str| name.eq_ignore_ascii_case(&new.name);
            if is_known(OTHER) || categories::all(&app.vault_config).iter().any(|category| is_known(&category.name)) {
                return Err("There is already a category with this name".to_string());
            }
            app.vault_config.categories.push(typed.trim().to_string());
            save(app);
        }
        None => {}
    }
    app.extra.categories.input = None;
    app.extra.categories.problem = None;
    Ok(())
}

/// Moves notes one after another. Links to them are changed like for any other move.
fn relocate(app: &mut App, moves: Vec<Move>) -> (Vec<Move>, Vec<String>) {
    let (mut done, mut problems) = (Vec::new(), Vec::new());
    let mut waiting: std::collections::VecDeque<Move> = moves.into();
    while let Some(step) = waiting.pop_front() {
        let full = |path: &str| -> PathBuf { app.vault_root.join(path).components().collect() };
        let (from, to) = (full(&step.from), full(&step.to));
        let is_note = step.from.to_lowercase().ends_with(".md") || step.to.to_lowercase().ends_with(".md");
        if from.is_dir() && to.is_dir() {
            // What is in it joins what is there already.
            let inside = std::fs::read_dir(&from).into_iter().flatten().flatten().map(|item| item.file_name().to_string_lossy().into_owned());
            let mut inside: Vec<Move> = inside.map(|name| Move { from: format!("{}/{name}", step.from), to: format!("{}/{name}", step.to) }).collect();
            inside.sort_by(|a, b| b.from.cmp(&a.from));
            inside.into_iter().for_each(|step| waiting.push_front(step));
            continue;
        }
        let moved = if to.exists() {
            Err("there is already something with this name".to_string())
        } else if is_note && from.is_file() {
            file_menu::relocate(app, &from, &to)
        } else {
            folders::relocate(app, &from, &to)
        };
        match moved {
            Ok(_) => done.push(step),
            Err(problem) => problems.push(format!("{}: {problem}", step.from)),
        }
    }
    // A text file that is no note anymore after an undo.
    for step in done.iter().filter(|step| step.from.to_lowercase().ends_with(".md") && !step.to.to_lowercase().ends_with(".md")) {
        let path: PathBuf = app.vault_root.join(&step.to).components().collect();
        app.notes.retain(|note| *note != path);
        app.graph.remove_note(&path);
    }
    for step in &done {
        categories::remove_left(&app.vault_root, &step.from);
    }
    folders::rescan(app);
    sort_now(app);
    (done, problems)
}

fn small_button<'a>(icon: IconKind, name: &str, is_on: bool, event: Event, p: PaletteTokens) -> Element<'a, Message> {
    let color = if is_on { p.accent } else { p.text_muted };
    let look = if is_on { theme::ghost_button_active } else { theme::ghost_button };
    hint(button(icons::icon(icon, 14.0, color)).padding([3, 4]).style(look).on_press(send(event)), name.to_string(), Position::Bottom)
}

pub fn view(app: &App, p: PaletteTokens) -> Element<'_, Message> {
    let state = &app.extra.categories;
    let has_indexes = app.vault_config.has_indexes;
    let header = row![
        text("CATEGORIES").size(11).color(p.text_quiet),
        Space::new().width(Length::Fill),
        small_button(
            IconKind::ListOutline,
            if has_indexes { "Index notes are kept up to date. Click to stop" } else { "Keep an index note for each category" },
            has_indexes,
            Event::Indexes(!has_indexes),
            p,
        ),
        super::organizer::open_button(app, p),
        small_button(IconKind::Files, "Tidy up: move loose notes into folders", false, Event::Tidy, p),
        small_button(IconKind::Plus, "New category", state.input == Some(Input::Category), Event::AddCategory, p),
    ]
    .spacing(2)
    .align_y(Alignment::Center)
    .padding([0, 4]);

    let input = |placeholder: &'static str| -> Element<'_, Message> {
        let field = text_input(placeholder, &state.typed)
            .id(input_id())
            .on_input(|typed| send(Event::Typed(typed)))
            .on_submit(send(Event::Submit))
            .padding([5, 8])
            .size(12)
            .style(theme::borderless_input);
        let close = button(icons::icon(IconKind::Close, 13.0, p.text_muted)).padding([4, 5]).style(theme::ghost_button).on_press(send(Event::CloseInput));
        row![field, close].spacing(4).align_y(Alignment::Center).into()
    };
    let mut list = column![].spacing(2).width(Length::Fill);
    if !state.is_ready {
        list = list.push(container(text("Sorting the notes…").size(12).color(p.text_quiet)).padding([6, 8]));
    }
    let names = state.names.iter().map(|category| (category.name.as_str(), category.is_own)).chain([(OTHER, false)]);
    for (at, (name, is_own)) in names.enumerate().filter(|_| state.is_ready) {
        let start = state.entries.partition_point(|entry| entry.category < at);
        let entries = &state.entries[start..];
        let entries = &entries[..entries.partition_point(|entry| entry.category == at)];
        if state.names.get(at).is_some_and(|category| category.is_hidden(entries.len())) {
            continue;
        }
        let is_open = state.open.contains(name);
        list = list.push(section(app, at, name, is_own, entries.len(), p));
        if state.input == Some(Input::Note(at)) {
            list = list.push(input("Note title..."));
        }
        if is_open {
            list = notes(app, list, entries, p);
        }
    }
    let list = scrollable(list)
        .direction(theme::slim_scrollbar()).style(theme::subtle_scrollable)
        .width(Length::Fill)
        .height(Length::Fill);
    let is_on = app.vault_config.auto_organize;
    let words = if is_on { "Loose notes and text files go to their folder by themselves." } else { "BedRock can put loose notes and text files into their folders." };
    let automatic = row![
        column![text("Organize automatically").size(12).color(p.text_primary), text(words).size(11).color(p.text_muted)].spacing(2).width(Length::Fill),
        super::motion::switch(is_on, p, send(Event::Automatic(!is_on))),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let act = |label: &'static str, event: Event| button(text(label).size(11)).padding([3, 6]).style(theme::ghost_button).on_press(send(event));
    let moved = (!state.moved.is_empty()).then(|| {
        let count = state.moved.len();
        let words = if count == 1 { "1 note was moved".to_string() } else { format!("{count} notes were moved") };
        row![text(words).size(11).color(p.text_muted).width(Length::Fill), act("Undo", Event::UndoAutomatic), act("OK", Event::HideMoved)].align_y(Alignment::Center)
    });
    let automatic = container(column![automatic].push(moved).spacing(6)).padding([8, 10]).width(Length::Fill).style(theme::raised_card);
    column![header, automatic]
        .push((state.input == Some(Input::Category)).then(|| input("Name, or Name: word, word")))
        .push(state.problem.as_ref().map(|problem| container(text(problem.as_str()).size(11).color(p.danger)).padding([0, 8])))
        .push(list)
        .spacing(10)
        .into()
}

fn section<'a>(app: &App, at: usize, name: &str, is_own: bool, count: usize, p: PaletteTokens) -> Element<'a, Message> {
    let is_open = app.extra.categories.open.contains(name);
    let chevron = if is_open { IconKind::ChevronDown } else { IconKind::ChevronRight };
    let title = button(
        row![
            icons::icon(chevron, 12.0, p.text_quiet),
            text(name.to_string()).size(12).color(p.text_primary).wrapping(text::Wrapping::None),
            text(super::format_with_commas(count)).size(11).color(p.text_quiet),
        ]
        .spacing(6)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(26.0))
    .padding([0, 8])
    .style(theme::ghost_button)
    .on_press(send(Event::Toggle(name.to_string())));
    let mut line = row![title].align_y(Alignment::Center);
    let index: PathBuf = app.vault_root.join(categories::index_path(name)).components().collect();
    if app.vault_config.has_indexes && app.notes.contains(&index) {
        let open = button(icons::icon(IconKind::ListOutline, 13.0, p.text_quiet)).padding([4, 5]).style(theme::ghost_button);
        line = line.push(hint(open.on_press(Message::SelectNote(index)), format!("Open {name} index"), Position::Bottom));
    }
    if is_own {
        let remove = button(icons::icon(IconKind::Close, 12.0, p.text_quiet)).padding([4, 5]).style(theme::ghost_button);
        line = line.push(hint(remove.on_press(send(Event::Remove(name.to_string()))), "Remove this category, its notes stay".to_string(), Position::Bottom));
    }
    // A skill is a folder and comes from the Skills Hub.
    let is_skills = app.extra.categories.names.get(at).is_some_and(|category| category.folder == crate::skills::FOLDER);
    if is_skills {
        let hub = button(icons::icon(IconKind::Skills, 13.0, p.text_quiet)).padding([4, 5]).style(theme::ghost_button);
        line = line.push(hint(hub.on_press(Message::OpenSettingsAt(super::settings::SettingsTab::Skills)), "Skills Hub".to_string(), Position::Bottom));
    } else {
        let add = button(icons::icon(IconKind::Plus, 13.0, p.text_quiet)).padding([4, 5]).style(theme::ghost_button);
        line = line.push(hint(add.on_press(send(Event::AddNote(at))), format!("New note in {name}"), Position::Bottom));
    }
    line.into()
}

fn notes<'a>(app: &'a App, mut list: Column<'a, Message>, entries: &'a [Entry], p: PaletteTokens) -> Column<'a, Message> {
    let limit = app.extra.categories.limit;
    let max_chars = super::sidebar_max_chars(app.left_sidebar_width, 1, 0.0);
    let mut group = "";
    for entry in entries.iter().take(limit) {
        if entry.group != group {
            group = &entry.group;
            list = list.push(container(text(group).size(11).color(p.text_quiet)).padding(Padding::from([6, 8]).left(22.0)));
        }
        let path: PathBuf = app.vault_root.join(&entry.path).components().collect();
        let is_active = app.selected_note.as_ref() == Some(&path);
        let label = text(super::truncate_ellipsis(&entry.title, max_chars)).size(13).wrapping(text::Wrapping::None);
        let note = button(container(label).height(Length::Fill).align_y(Alignment::Center))
            .width(Length::Fill)
            .height(Length::Fixed(26.0))
            .padding(Padding::from([0, 8]).left(22.0))
            .style(theme::nav_pill_button(is_active))
            .on_press(Message::SelectNote(path.clone()));
        list = list.push(file_menu::with_menu(note, &path));
    }
    if entries.is_empty() {
        list = list.push(container(text("Nothing here yet").size(12).color(p.text_quiet)).padding(Padding::from([4, 8]).left(22.0)));
    }
    if entries.len() > limit {
        let more = button(text(format!("Show more ({} left)", entries.len() - limit)).size(12)).padding(Padding::from([4, 8]).left(22.0));
        list = list.push(more.style(theme::link_button).on_press(send(Event::More)));
    }
    list
}

/// The preview of the moves, and what came of them.
pub fn view_tidy(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let tidy = app.extra.categories.tidy.as_ref()?;
    let act = |label: String, event: Option<Event>| button(text(label).size(12)).padding([6, 14]).style(theme::ghost_button_active).on_press_maybe(event.map(send));
    let picked = tidy.moves.iter().filter(|(_, picked)| *picked).count();
    let picked_folders = tidy.folders.iter().filter(|(_, picked)| *picked).count();
    let is_done = !tidy.done.is_empty() || !tidy.gone.is_empty() || !tidy.problems.is_empty();
    let is_asking = !tidy.moves.is_empty() || !tidy.folders.is_empty();
    let folders = |count: usize| if count == 1 { "1 empty folder".to_string() } else { format!("{count} empty folders") };
    let (one, many) = if tidy.is_plan { ("item", "items") } else { ("note", "notes") };
    let count = |count: usize| if count == 1 { format!("1 {one}") } else { format!("{count} {many}") };
    let (title, about) = if is_done {
        let gone = if tidy.gone.is_empty() { String::new() } else { format!(", {} gone", folders(tidy.gone.len())) };
        (format!("Moved {}{gone}", count(tidy.done.len())), "Links to the notes were changed as well.")
    } else if !is_asking {
        ("Everything is tidy".to_string(), "Every note with a clear category is in its folder, and no folder is empty.")
    } else if tidy.is_plan {
        ("Your AI sorted your notes".to_string(), "Nothing has moved yet. Untick what should stay. A folder moves with everything in it, and links are changed as well.")
    } else {
        ("Tidy up".to_string(), "This is what would change. Untick what should stay. Projects with code and folders with a first page stay together. Text files become notes.")
    };
    let mut lines = column![].spacing(2).width(Length::Fill);
    // The big folders of a plan are last in line, but matter most to the reader.
    let order: Vec<usize> = if tidy.is_plan { (0..tidy.moves.len()).rev().collect() } else { (0..tidy.moves.len()).collect() };
    for at in order {
        let (step, is_picked) = &tidy.moves[at];
        let folder = step.to.rsplit_once('/').map_or("", |(folder, _)| folder);
        let is_renamed = tidy.is_plan && step.to.rsplit('/').next() != step.from.rsplit('/').next();
        let words = column![
            text(step.from.as_str()).size(12).color(p.text_primary),
            text(if folder.is_empty() || is_renamed { format!("becomes {}", step.to) } else { format!("to {folder}") }).size(11).color(p.text_muted),
        ];
        let tick = checkbox(*is_picked).size(15).on_toggle(move |is_on| send(Event::Pick(at, is_on)));
        lines = lines.push(row![tick, words].spacing(10).padding([4, 0]).align_y(Alignment::Center));
    }
    if !tidy.folders.is_empty() {
        lines = lines.push(container(text("Empty folders to remove").size(12).color(p.text_quiet)).padding(Padding::ZERO.top(8).bottom(2)));
    }
    for (at, (folder, is_picked)) in tidy.folders.iter().enumerate() {
        let tick = checkbox(*is_picked).size(15).on_toggle(move |is_on| send(Event::PickFolder(at, is_on)));
        lines = lines.push(row![tick, text(folder.as_str()).size(12).color(p.text_primary)].spacing(10).padding([4, 0]).align_y(Alignment::Center));
    }
    for step in &tidy.done {
        lines = lines.push(text(step.to.as_str()).size(12).color(p.text_primary));
    }
    for problem in &tidy.problems {
        lines = lines.push(text(problem.as_str()).size(12).color(p.danger));
    }
    let mut actions = row![].spacing(8).align_y(Alignment::Center);
    if is_asking {
        let is_all = picked == tidy.moves.len() && picked_folders == tidy.folders.len();
        actions = actions.push(act(if is_all { "Choose none" } else { "Choose all" }.to_string(), Some(Event::PickAll(!is_all))));
    }
    actions = actions.push(Space::new().width(Length::Fill));
    if !tidy.done.is_empty() || !tidy.gone.is_empty() {
        actions = actions.push(act("Undo".to_string(), Some(Event::UndoMoves)));
    }
    actions = actions.push(act(if is_asking { "Cancel" } else { "Close" }.to_string(), Some(Event::CloseTidy)));
    if is_asking {
        actions = actions.push(act(
            match (picked, picked_folders) {
                (0, gone) => format!("Remove {}", folders(gone)),
                (moved, 0) => format!("Move {}", count(moved)),
                (moved, gone) => format!("Move {}, remove {}", count(moved), folders(gone)),
            },
            (picked + picked_folders > 0).then_some(Event::MoveNow),
        ));
    }
    let content = column![
        text(title).size(18).color(p.text_primary),
        text(about).size(12).color(p.text_muted),
        container(scrollable(lines).direction(theme::scrollbar()).style(theme::subtle_scrollable)).max_height(360.0),
        actions,
    ]
    .spacing(14);
    let card = mouse_area(container(content).padding(20).width(560).style(theme::floating_popover_container)).on_press(Message::Noop);
    let backdrop = mouse_area(container(Space::new().width(Length::Fill).height(Length::Fill)).style(theme::modal_backdrop_container)).on_press(send(Event::CloseTidy));
    let placed = container(card).center_x(Length::Fill).center_y(Length::Fill).padding(20);
    Some(stack![iced::widget::opaque(backdrop), placed].into())
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::super::{loading, update as send_to};
    use super::*;

    fn opened(files: &[(&str, &str)]) -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().expect("tempdir");
        for (path, content) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(path, content).expect("write");
        }
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        let _ = loading::start(&mut app, true);
        app.sidebar_open = true;
        let _ = send_to(&mut app, Message::SetSidebarTab(SidebarTab::Categories));
        (dir, app)
    }

    /// What the background job does.
    fn settle(app: &mut App) {
        let files: Vec<PathBuf> = app.assets.iter().map(|(file, _)| file.clone()).collect();
        let (entries, moves, written) = sort(&app.vault_root, &app.notes, &files, &app.vault_config, None);
        let _ = send_to(app, send(Event::Sorted(app.vault_root.clone(), entries, moves, written)));
    }

    #[test]
    fn notes_are_tidied_only_after_a_yes_and_can_go_back() {
        let (dir, mut app) = opened(&[("Launch plan.md", "Go"), ("Start.md", "[[Launch plan]] and [it](Launch%20plan.md)"), ("Old decision.md", "x")]);
        assert!(app.extra.categories.is_busy, "sorted in the background");
        settle(&mut app);
        let p = theme::current();
        let _ = send_to(&mut app, send(Event::Toggle("Planning".into())));
        let _ = view(&app, p);
        let _ = send_to(&mut app, send(Event::Tidy));
        assert!(view_tidy(&app, p).is_some());
        assert!(dir.path().join("Launch plan.md").is_file(), "only a preview");
        let at = app.extra.categories.tidy.as_ref().expect("tidy").moves.iter().position(|(step, _)| step.from.starts_with("Old")).expect("old");
        let _ = send_to(&mut app, send(Event::Pick(at, false)));
        let _ = send_to(&mut app, send(Event::MoveNow));
        assert!(dir.path().join("Planning/Launch plan.md").is_file() && dir.path().join("Old decision.md").is_file());
        let start = || std::fs::read_to_string(dir.path().join("Start.md")).expect("start");
        assert!(start().contains("(Planning/Launch%20plan.md)"), "{}", start());
        assert!(view_tidy(&app, p).is_some());
        let _ = send_to(&mut app, send(Event::UndoMoves));
        assert!(dir.path().join("Launch plan.md").is_file() && start().contains("(Launch%20plan.md)"));
        assert!(view_tidy(&app, p).is_none());
    }

    #[test]
    fn the_list_of_an_ai_moves_whole_folders_after_a_yes() {
        let (dir, mut app) = opened(&[
            ("01-PROJECTS/Shop/Shop.md", "[[Tasks/Plan]] ![[Loose.png]]"), ("01-PROJECTS/README.md", "[shop](Shop/Shop.md)"), ("Tasks/Plan.md", "[[01-PROJECTS/Shop/Shop]]"),
            ("Projects/Mine.md", "x"), ("app/package.json", "{}"), ("app/src/main.js", "1"), ("Loose.png", "x"), ("Chats/Private.md", "p"),
            ("Other/README.md", "[[01-PROJECTS/README]] [[README]]"),
        ]);
        let step = |from: &str, to: &str| Move { from: from.into(), to: to.into() };
        let steps = [step("01-PROJECTS", "Projects"), step("Tasks/Plan.md", "Projects/Shop/Plan.md"), step("app", "Projects/app"), step("Loose.png", "Projects/Loose.png")];
        plan::save(dir.path(), &plan::sorted(dir.path(), &app.vault_config, &steps).0).expect("plan");
        let is_at = |path: &str| dir.path().join(path).is_file();
        app.extra.welcome = Some(super::super::welcome::Welcome::default());
        let _ = send_to(&mut app, Message::Noop);
        assert!(!app.extra.categories.is_asking(), "not before a folder is chosen");
        app.extra.welcome = None;
        let _ = send_to(&mut app, Message::Noop);
        assert!(app.extra.categories.is_asking() && view_tidy(&app, theme::current()).is_some() && is_at("Tasks/Plan.md"));
        let _ = send_to(&mut app, send(Event::CloseTidy));
        let _ = send_to(&mut app, Message::Noop);
        assert!(!app.extra.categories.is_asking() && has_plan(&app), "it waits in Organize");
        show_plan(&mut app);
        let _ = send_to(&mut app, send(Event::MoveNow));
        let problems = &app.extra.categories.tidy.as_ref().expect("result").problems;
        assert!(problems.is_empty(), "{problems:?}");
        for path in ["Projects/Shop/Shop.md", "Projects/README.md", "Projects/Shop/Plan.md", "Projects/Mine.md", "Projects/app/src/main.js", "Projects/Loose.png", "Chats/Private.md"] {
            assert!(is_at(path), "{path}");
        }
        assert!(app.collapsed_dirs.contains(&app.vault_root.join("Projects")), "closed, so that few folders are in sight");
        assert!(!dir.path().join("01-PROJECTS").exists() && !dir.path().join("Tasks").exists() && !has_plan(&app));
        let read = |path: &str| std::fs::read_to_string(dir.path().join(path)).expect("note");
        assert!(read("Projects/Shop/Plan.md").contains("[[Projects/Shop/Shop]]") && read("Projects/Shop/Shop.md").contains("[[Projects/Shop/Plan]]"), "{}", read("Projects/Shop/Shop.md"));
        assert_eq!(read("Other/README.md"), "[[Projects/README]] [[README]]", "a path means one note, a name may mean two");
        assert_eq!(app.notes.len(), 6);
        assert!(!uses_few(&steps) && uses_few(&["Projects/a", "AI/b", "Design/c", "Coding/d.md"].map(|to| step("x", to))));
        let _ = send_to(&mut app, send(Event::UndoMoves));
        for path in ["01-PROJECTS/Shop/Shop.md", "01-PROJECTS/README.md", "Tasks/Plan.md", "Projects/Mine.md", "app/package.json", "Loose.png"] {
            assert!(is_at(path), "{path} is back");
        }
    }

    #[test]
    fn loose_notes_and_text_files_move_by_themselves() {
        let (dir, mut app) = opened(&[
            ("Launch plan.md", "Go"), ("Open plan.md", "x"), ("Start.md", "[[Launch plan]]"), ("README.md", "# Project"),
            ("Kitchen.txt", "# Decision about the kitchen\r\n\r\nBlue"), ("shopping.txt", "milk"), ("Deep/Old plan.md", "x"),
        ]);
        std::fs::write(dir.path().join("Old roadmap.txt"), b"caf\xe9 plan").expect("write");
        folders::rescan(&mut app);
        let is_at = |path: &str| dir.path().join(path).is_file();
        settle(&mut app);
        assert!(is_at("Launch plan.md"), "off until somebody wants it");
        let open = app.vault_root.join("Open plan.md");
        let _ = send_to(&mut app, Message::SelectNote(open));
        let _ = send_to(&mut app, send(Event::Automatic(true)));
        assert!(VaultConfig::load(dir.path()).expect("config").auto_organize);
        settle(&mut app);
        let _ = send_to(&mut app, Message::Noop);
        assert!(is_at("Planning/Launch plan.md") && is_at("Decisions/Kitchen.md") && !is_at("Kitchen.txt"));
        assert_eq!(std::fs::read_to_string(dir.path().join("Decisions/Kitchen.md")).expect("note"), "# Decision about the kitchen\r\n\r\nBlue");
        for path in ["Open plan.md", "README.md", "shopping.txt", "Old roadmap.txt", "Deep/Old plan.md"] {
            assert!(is_at(path), "{path} stays");
        }
        let _ = view(&app, theme::current());

        let _ = send_to(&mut app, send(Event::UndoAutomatic));
        assert!(is_at("Launch plan.md") && is_at("Kitchen.txt") && !is_at("Decisions/Kitchen.md"));
        assert!(app.notes.iter().all(|note| note.extension().is_some_and(|extension| extension == "md")));
        app.extra.categories.next_move = None;
        settle(&mut app);
        let _ = send_to(&mut app, Message::Noop);
        assert!(is_at("Launch plan.md") && is_at("Kitchen.txt"), "what was put back stays");

        // What was not picked from the list stays as well.
        std::fs::write(dir.path().join("Second plan.md"), "x").expect("write");
        app.notes.push(dir.path().join("Second plan.md"));
        let _ = send_to(&mut app, send(Event::Tidy));
        let _ = send_to(&mut app, send(Event::CloseTidy));
        let _ = send_to(&mut app, Message::Noop);
        app.extra.categories.next_move = None;
        settle(&mut app);
        let _ = send_to(&mut app, Message::Noop);
        assert!(is_at("Second plan.md"));
    }

    #[test]
    fn users_add_categories_and_notes() {
        let (dir, mut app) = opened(&[("Soup.md", "---\ncategory: food\n---\n"), ("Brain/Decisions/A.md", "a")]);
        settle(&mut app);
        for (typed, is_good) in [("skills", false), ("Recipes: food", true)] {
            app.extra.categories.input = None;
            let _ = send_to(&mut app, send(Event::AddCategory));
            let _ = send_to(&mut app, send(Event::Typed(typed.into())));
            let _ = view(&app, theme::current());
            let _ = send_to(&mut app, send(Event::Submit));
            assert_eq!(app.extra.categories.problem.is_none(), is_good, "{typed}");
        }
        assert_eq!(VaultConfig::load(dir.path()).expect("config").categories, ["Recipes: food"]);
        settle(&mut app);
        assert_eq!((app.extra.categories.names[0].name.as_str(), app.extra.categories.entries[0].title.as_str()), ("Recipes", "Soup"));

        let at = app.extra.categories.names.iter().position(|category| category.name == "Decisions").expect("decisions");
        let _ = send_to(&mut app, send(Event::AddNote(at)));
        let _ = send_to(&mut app, send(Event::Typed("Use Neon".into())));
        let _ = send_to(&mut app, send(Event::Submit));
        assert!(dir.path().join("Brain/Decisions/Use Neon.md").is_file());

        let _ = send_to(&mut app, send(Event::Indexes(true)));
        settle(&mut app);
        assert!(dir.path().join("Categories/Decisions index.md").is_file());
        let _ = send_to(&mut app, send(Event::Remove("Recipes".into())));
        assert!(app.vault_config.categories.is_empty() && dir.path().join("Soup.md").is_file());
    }
}
