//! The one search box: note names at once, then matching lines from a search in the
//! background, then commands.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iced::futures::channel::oneshot;
use iced::widget::{button, column, container, rich_text, row, scrollable, span, text, text_input};
use iced::{Alignment, Element, Length, Padding, Task};

use super::{App, Message, SidebarTab, ViewMode, blocks, commands, file_menu, open_note_in_tab, rank_notes, search_input_id, theme};
use crate::search::{self, Hit, HitLine, Query, Results, Sort};

/// Notes kept from a search.
const MAX_HITS: usize = 200;
/// Notes added to the list at a time. Laid out text needs far more memory than the results.
const PAGE: usize = 30;
/// Lines shown for a note before it is opened up.
const FEW_LINES: usize = 3;
/// Notes listed by name.
const NAMES: usize = 6;
/// The text is searched once no key was pressed for this long.
const TYPING_PAUSE: Duration = Duration::from_millis(150);

/// Filters offered while the search field is empty.
const FILTERS: [(&str, &str); 8] = [
    ("\"", "exact words"),
    ("-", "without a word"),
    ("tag:", "notes with a tag"),
    ("path:", "folder or file"),
    ("line:(", "words on one line"),
    ("task-todo:\"\"", "open tasks"),
    ("[", "a property"),
    ("/", "a pattern"),
];

#[derive(Debug, Clone)]
pub enum Event {
    Done(u64, Option<Box<Results>>),
    NextSort,
    /// Shows all lines of a note, or few again.
    Expand(PathBuf),
    MoreNotes,
    /// Opens a note, at a line if there is one.
    Open(PathBuf, Option<usize>),
    /// Enter: the first name, else the first text match, else the first command.
    OpenFirst,
}

#[derive(Default)]
pub struct Finder {
    /// Notes whose name fits, as title, folder and file.
    pub names: Vec<(String, String, PathBuf)>,
    pub results: Results,
    problem: Option<String>,
    sort: Sort,
    expanded: HashSet<PathBuf>,
    /// Pages of [`PAGE`] notes shown after the first.
    more_pages: usize,
    /// The notes or the query changed since the last search.
    is_stale: bool,
    ticket: u64,
    /// Stops the search that is running.
    running: Option<Arc<AtomicBool>>,
}

impl Finder {
    pub fn mark_stale(&mut self) {
        self.is_stale = true;
    }

    /// Starts at the top of the list again, for a new query.
    pub fn restart(&mut self) {
        self.is_stale = true;
        self.more_pages = 0;
        self.expanded.clear();
    }

    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.store(true, Ordering::Relaxed);
        }
    }

    pub fn clear(&mut self) {
        self.stop();
        self.results = Results::default();
        self.expanded.clear();
        self.problem = None;
    }
}

/// Shows the search box. What was typed last is selected, so typing replaces it.
pub fn open(app: &mut App) -> Task<Message> {
    app.sidebar_open = true;
    app.sidebar_tab = SidebarTab::Search;
    app.settings_open = false;
    app.ribbon_menu_open = false;
    super::close_context_menu(app);
    find_names(app);
    Task::batch([
        iced::widget::operation::focus(search_input_id()),
        iced::widget::operation::select_all(search_input_id()),
    ])
}

fn find_names(app: &mut App) {
    let query = app.search_query.trim();
    // Filters like `tag:` and patterns are about the text.
    let is_filter = query.starts_with(['"', '-', '/', '[']) || query.contains(':');
    app.finder.names = if is_filter {
        Vec::new()
    } else {
        rank_notes(&app.vault_root, &app.notes, &app.extra.usage, query, NAMES)
            .into_iter()
            .map(|(title, _, path)| (title, folder_of(app, path), path.clone()))
            .collect()
    };
}

fn folder_of(app: &App, path: &Path) -> String {
    path.strip_prefix(&app.vault_root)
        .ok()
        .and_then(|path| path.parent())
        .map(|folder| folder.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

/// Commands with the query in their name, all of them for an empty one.
fn matching_commands(app: &App) -> impl Iterator<Item = (&'static str, &'static str, Message)> {
    let query = app.search_query.trim().to_lowercase();
    commands(app).into_iter().filter(move |(name, ..)| name.to_lowercase().contains(&query))
}

/// Searches again if something changed and the results can be seen.
pub fn refresh(app: &mut App) -> Task<Message> {
    let is_visible = app.sidebar_open && app.sidebar_tab == SidebarTab::Search;
    if !app.finder.is_stale || !is_visible {
        return Task::none();
    }
    start(app)
}

pub fn start(app: &mut App) -> Task<Message> {
    find_names(app);
    let finder = &mut app.finder;
    finder.is_stale = false;
    finder.stop();
    finder.problem = None;
    let query = match Query::parse(&app.search_query) {
        Ok(Some(query)) => query,
        Ok(None) => {
            finder.clear();
            if !app.search_query.trim().is_empty() {
                finder.problem = Some("Type what to look for after the filter".to_string());
            }
            return Task::none();
        }
        Err(problem) => {
            finder.clear();
            finder.problem = Some(problem);
            return Task::none();
        }
    };
    finder.ticket += 1;
    let ticket = finder.ticket;
    let cancel = Arc::new(AtomicBool::new(false));
    finder.running = Some(cancel.clone());
    let sort = finder.sort;
    let (root, notes) = (app.vault_root.clone(), app.notes.clone());
    let open = app
        .selected_note
        .clone()
        .filter(|_| app.is_dirty)
        .map(|note| (note, app.editor.text()));
    let work = move || search::run(&query, &root, &notes, open.as_ref(), sort, MAX_HITS, &cancel);
    if cfg!(test) {
        let results = work().map(Box::new);
        return update(app, Event::Done(ticket, results));
    }
    let (tx, rx) = oneshot::channel();
    let started = std::thread::Builder::new().name("search".to_string()).spawn(move || {
        // The next key cancels this search before it reads any note.
        std::thread::sleep(TYPING_PAUSE);
        // Nobody listens anymore if the app is closing.
        let _ = tx.send(work());
    });
    if let Err(err) = started {
        app.finder.problem = Some(err.to_string());
        return Task::none();
    }
    Task::perform(rx, move |results| {
        Message::Search(Event::Done(ticket, results.ok().flatten().map(Box::new)))
    })
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Done(ticket, results) => {
            if ticket == app.finder.ticket
                && let Some(results) = results
            {
                app.finder.results = *results;
                app.finder.running = None;
            }
        }
        Event::NextSort => {
            app.finder.sort = match app.finder.sort {
                Sort::Relevance => Sort::Name,
                Sort::Name => Sort::Recent,
                Sort::Recent => Sort::Relevance,
            };
            app.finder.restart();
        }
        Event::MoreNotes => app.finder.more_pages += 1,
        Event::Expand(path) => {
            if !app.finder.expanded.remove(&path) {
                app.finder.expanded.insert(path);
            }
        }
        Event::OpenFirst => {
            let finder = &app.finder;
            let message = if app.search_query.trim().is_empty() {
                return Task::none();
            } else if let Some((_, _, path)) = finder.names.first() {
                Message::SelectNote(path.clone())
            } else if finder.running.is_some() {
                // The matches on screen are still those of the last query.
                return Task::none();
            } else if let Some(hit) = finder.results.hits.first() {
                Message::Search(Event::Open(hit.path.clone(), hit.lines.first().map(|line| line.number)))
            } else if let Some((_, _, message)) = matching_commands(app).next() {
                message
            } else {
                return Task::none();
            };
            return super::update(app, message);
        }
        Event::Open(path, line) => {
            app.mode = ViewMode::Note;
            app.last_content_mode = ViewMode::Note;
            if app.selected_note.as_ref() != Some(&path) {
                open_note_in_tab(app, path, true);
            }
            let Some(line) = line else {
                return Task::none();
            };
            if app.raw_mode {
                app.editor.move_to(iced::widget::text_editor::Cursor {
                    position: iced::widget::text_editor::Position { line, column: 0 },
                    selection: None,
                });
                return iced::widget::operation::focus(super::editor_id());
            }
            app.editing_block = None;
            app.extra.found_block = blocks::block_at_line(&app.blocks, line);
            return blocks::scroll_to_found(super::split::is_right(app));
        }
    }
    Task::none()
}

fn sort_name(sort: Sort) -> &'static str {
    match sort {
        Sort::Relevance => "Best first",
        Sort::Name => "By name",
        Sort::Recent => "Newest first",
    }
}

fn section<'a>(name: String, p: theme::PaletteTokens) -> Element<'a, Message> {
    container(text(name).size(11).color(p.text_quiet)).padding([2, 8]).into()
}

/// A note as title above its folder.
fn view_name<'a>(app: &App, title: &'a str, folder: &'a str, path: &Path, p: theme::PaletteTokens) -> Element<'a, Message> {
    let mut name = column![text(title).size(13)].spacing(1);
    if !folder.is_empty() {
        name = name.push(text(folder).size(10).color(p.text_quiet));
    }
    let is_open = app.selected_note.as_deref() == Some(path);
    let name = button(name)
        .width(Length::Fill)
        .padding([4, 8])
        .style(if is_open { theme::ghost_button_active } else { theme::ghost_button })
        .on_press(Message::SelectNote(path.to_path_buf()));
    file_menu::with_menu(name, path)
}

pub fn view(app: &App) -> Element<'_, Message> {
    let p = theme::current();
    let field = container(
        row![
            text_input("Search notes and commands...", &app.search_query)
                .id(search_input_id())
                .on_input(Message::SearchChanged)
                .on_submit(Message::Search(Event::OpenFirst))
                .padding([6, 8])
                .size(12)
                .style(theme::borderless_input)
                .width(Length::Fill),
            text("Ctrl+K").size(10).color(p.text_quiet),
        ]
        .align_y(Alignment::Center)
        .padding([0, 6]),
    )
    .style(theme::search_box_container);

    let finder = &app.finder;
    let results = &finder.results;
    let is_empty = app.search_query.trim().is_empty();
    let mut list = column![].spacing(6).width(Length::Fill);

    if !finder.names.is_empty() {
        let names = finder.names.iter().map(|(title, folder, path)| view_name(app, title, folder, path, p));
        list = list
            .push(section(if is_empty { "Go to" } else { "Notes" }.to_string(), p))
            .push(iced::widget::Column::with_children(names).width(Length::Fill));
    }

    // A note found only by its name is listed above already.
    let is_listed = |hit: &&Hit| !hit.lines.is_empty() || !finder.names.iter().any(|(_, _, path)| *path == hit.path);
    let listed = results.hits.iter().filter(is_listed).count();
    if let Some(problem) = &finder.problem {
        list = list.push(container(text(problem).size(12).color(p.text_muted)).padding([4, 8]));
    } else if is_empty {
        list = list.push(view_filters(p));
    } else if listed > 0 {
        let total = results.total - (results.hits.len() - listed);
        let count = match total {
            1 => "In the text of 1 note".to_string(),
            total if total > listed => {
                let which = if finder.sort == Sort::Relevance { "best" } else { "first" };
                format!("In the text: {which} {listed} of {total}")
            }
            total => format!("In the text of {total} notes"),
        };
        list = list.push(
            row![
                text(count).size(11).color(p.text_quiet).width(Length::Fill),
                button(text(sort_name(finder.sort)).size(11))
                    .padding([2, 6])
                    .style(theme::ghost_button)
                    .on_press(Message::Search(Event::NextSort)),
            ]
            .align_y(Alignment::Center)
            .padding([2, 8]),
        );
        let shown = PAGE * (finder.more_pages + 1);
        for hit in results.hits.iter().filter(is_listed).take(shown) {
            list = list.push(view_hit(app, hit, p));
        }
        if listed > shown {
            list = list.push(
                button(text("Show more notes").size(11).color(p.text_muted))
                    .padding([6, 8])
                    .style(theme::ghost_button)
                    .on_press(Message::Search(Event::MoreNotes)),
            );
        }
    } else if finder.running.is_some() {
        list = list.push(section("Searching the text…".to_string(), p));
    } else {
        list = list.push(section("Not in the text of any note".to_string(), p));
    }

    let mut commands = matching_commands(app).peekable();
    if commands.peek().is_some() {
        let mut found = column![].width(Length::Fill);
        for (name, keys, message) in commands {
            found = found.push(
                button(
                    row![
                        text(name).size(12).width(Length::Fill),
                        text(keys).size(10).color(p.text_quiet),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([4, 8])
                .style(theme::ghost_button)
                .on_press(message),
            );
        }
        list = list.push(section("Commands".to_string(), p)).push(found);
    }
    let body = scrollable(list)
        .direction(theme::slim_scrollbar()).style(theme::subtle_scrollable)
        .width(Length::Fill)
        .height(Length::Fill);
    column![field, body].spacing(8).width(Length::Fill).height(Length::Fill).into()
}

fn view_filters<'a>(p: theme::PaletteTokens) -> Element<'a, Message> {
    let mut list = column![text("Finds all your words. Filters:").size(11).color(p.text_quiet)]
        .spacing(2)
        .padding([4, 8]);
    for (filter, meaning) in FILTERS {
        list = list.push(
            button(
                row![
                    text(filter).size(12).color(p.accent).width(Length::Fixed(74.0)),
                    text(meaning).size(12).color(p.text_muted),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([3, 4])
            .style(theme::ghost_button)
            .on_press(Message::SearchFilter(filter)),
        );
    }
    list.into()
}

fn view_hit<'a>(app: &'a App, hit: &'a Hit, p: theme::PaletteTokens) -> Element<'a, Message> {
    let is_open = app.selected_note.as_ref() == Some(&hit.path);
    let folder = folder_of(app, &hit.path);
    let mut head = column![
        row![
            text(&hit.title).size(13).width(Length::Fill),
            text(hit.line_count.to_string()).size(10).color(p.text_quiet),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(1);
    if !folder.is_empty() {
        head = head.push(text(folder).size(10).color(p.text_quiet));
    }
    let first = hit.lines.first().map(|line| line.number);
    let head = button(head)
        .width(Length::Fill)
        .padding([4, 8])
        .style(if is_open { theme::ghost_button_active } else { theme::ghost_button })
        .on_press(Message::Search(Event::Open(hit.path.clone(), first)));
    let mut content = column![file_menu::with_menu(head, &hit.path)]
    .width(Length::Fill);
    let is_expanded = app.finder.expanded.contains(&hit.path);
    let shown = if is_expanded { hit.lines.len() } else { FEW_LINES };
    for line in hit.lines.iter().take(shown) {
        content = content.push(
            button(view_line(line, p))
                .width(Length::Fill)
                .padding(Padding::from([3, 8]).left(16.0))
                .style(theme::ghost_button)
                .on_press(Message::Search(Event::Open(hit.path.clone(), Some(line.number)))),
        );
    }
    let hidden = hit.line_count.saturating_sub(shown.min(hit.lines.len()));
    let label = if is_expanded { "Show fewer".to_string() } else { format!("{hidden} more") };
    if hit.lines.len() > FEW_LINES {
        content = content.push(
            button(text(label).size(10).color(p.text_quiet))
                .padding(Padding::from([1, 8]).left(16.0))
                .style(theme::ghost_button)
                .on_press(Message::Search(Event::Expand(hit.path.clone()))),
        );
    }
    content.into()
}

/// A matching line with the matches on a colored background.
fn view_line<'a>(line: &'a HitLine, p: theme::PaletteTokens) -> Element<'a, Message> {
    let mut spans: Vec<iced::widget::text::Span<'a, ()>> = Vec::new();
    let mut at = 0;
    for mark in &line.marks {
        if at < mark.start {
            spans.push(span(&line.text[at..mark.start]).color(p.text_muted));
        }
        spans.push(
            span(&line.text[mark.clone()])
                .color(p.text_primary)
                .background(theme::mark_color(blocks::Mark::Yellow, p)),
        );
        at = mark.end;
    }
    if at < line.text.len() {
        spans.push(span(&line.text[at..]).color(p.text_muted));
    }
    rich_text(spans)
        .size(11)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        .width(Length::Fill)
        .into()
}
