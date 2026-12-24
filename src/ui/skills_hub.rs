//! The Skills Hub, a page of the settings: finds Agent Skills, shows what is in them, and puts them into the vault.
//! `bedrock-cloud.exe` does the downloading and checking. Nothing is kept while this is closed.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use iced::widget::{Space, button, column, container, operation, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Font, Length, Task};

use super::data::Value;
use super::motion;
use super::settings;
use super::skill_goals::{GOALS, Pick};
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, cloud, menu_divider, platform};
use crate::skills::CATEGORIES;
use crate::{guides, suggest};

/// Skills shown at once, and added with "Show more".
const STEP: usize = 50;
/// Letters of a `SKILL.md` that are shown.
const SHOWN_TEXT: usize = 24_000;
const SHOWN_FILES: usize = 60;
const RAIL_WIDTH: f32 = 196.0;
const LIST_WIDTH: f32 = 340.0;
/// The least room for the text beside the list.
const PREVIEW_WIDTH: f32 = 440.0;
/// From this width on, goals are in two columns.
const TWO_COLUMNS: f32 = 860.0;
/// Skills of a goal on the first page.
const IN_GOAL: usize = 4;
/// Skills suggested for the notes.
const SUGGESTED: usize = 30;
const JOB: &str = "skills";
/// Name of the commands that download skills one after another.
pub const DOWNLOADS: &str = "skill-downloads";
/// Skills per command. Syncing and other work gets its turn in between.
const AT_ONCE: usize = 10;
/// The most skills of a list that are downloaded with one click.
const MOST: usize = 300;
/// After so many problems in a row there is probably no internet.
const GIVE_UP: usize = 4;

/// Names of the filter and their bits in the list. No bit is made for every tool.
const TOOLS: [(&str, u8); 4] = [("Universal", 0), ("Claude Code", 1), ("Antigravity", 2), ("Codex", 4)];
/// Where a skill can be copied to.
const TARGETS: [(&str, &str); 3] = [
    ("Claude Code", "claude"),
    ("Antigravity", "antigravity"),
    ("Universal (Codex, Antigravity)", "universal"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The first page: what the AI should do.
    Goals,
    /// The skills for one of the goals.
    Goal(usize),
    Featured,
    /// Skills that fit to the notes.
    Suggested,
    All,
    Installed,
    Category(usize),
    Source(usize),
}

#[derive(Debug, Clone)]
pub enum Event {
    Go(Place),
    Search(String),
    /// Shows the first skill that was found.
    First,
    Tools(Option<u8>),
    More,
    /// Opens a goal with one of its skills.
    LookInGoal(usize, String),
    /// Shows a skill, and loads it to memory to see what is in it.
    Look(String),
    /// Checks a skill and puts it into the vault if it is safe.
    Get(String),
    /// Everything in the list, or everything of a goal.
    AskAll(Option<usize>),
    GetAll(Option<usize>),
    Stop,
    Back,
    /// `(accept dangers, replace changed files)`
    Install(bool, bool),
    AskUninstall(usize),
    Uninstall(String),
    CheckUpdates,
    Refresh,
    ToggleAdd,
    Address(String),
    Add,
    RemoveSource(String),
    /// Shows the targets for an installed skill.
    ChooseTarget(String),
    /// Folder, target, `true` to replace another skill there.
    LookExport(String, &'static str),
    Export(String, String, bool),
    Dismiss,
}

struct Origin {
    repo: String,
    title: String,
    license: String,
    is_own: bool,
}

struct Entry {
    source: usize,
    path: String,
    name: String,
    about: String,
    category: usize,
    tools: u8,
    is_featured: bool,
}

struct Installed {
    name: String,
    about: String,
    category: String,
    path: String,
    /// Empty for skills that were not installed by BedRock.
    id: String,
    is_edited: bool,
    has_update: bool,
}

struct Finding {
    level: String,
    text: String,
    detail: String,
}

/// A skill that was looked at.
struct Audit {
    id: String,
    url: String,
    commit: String,
    name: String,
    about: String,
    license: String,
    text: String,
    files: Vec<(String, f64)>,
    findings: Vec<Finding>,
    is_blocked: bool,
    is_dangerous: bool,
}

struct Ask {
    text: String,
    yes: &'static str,
    event: Event,
}

/// Skills on their way to the vault.
#[derive(Default)]
pub struct Downloads {
    root: PathBuf,
    /// Id and category.
    waiting: VecDeque<(String, String)>,
    running: Vec<String>,
    done: usize,
    all: usize,
    /// Ids that need a look first.
    is_unsafe: Vec<String>,
    /// Those that could not be loaded.
    failed: usize,
    failed_in_a_row: usize,
    problem: Option<String>,
}

impl Downloads {
    fn is_active(&self) -> bool {
        !self.running.is_empty() || !self.waiting.is_empty()
    }

    fn has(&self, id: &str) -> bool {
        self.running.iter().any(|running| running == id) || self.waiting.iter().any(|(waiting, _)| waiting == id)
    }

    /// What came of it.
    fn sum(&self) -> String {
        let count = |count: usize| if count == 1 { "1 skill".to_string() } else { format!("{count} skills") };
        let mut words = vec![format!("Downloaded {}.", count(self.done))];
        if !self.is_unsafe.is_empty() {
            words.push(format!("{} left out by the safety check.", count(self.is_unsafe.len())));
        }
        if self.failed > 0 {
            words.push(format!("{} could not be loaded.", count(self.failed)));
        }
        words.extend(self.problem.clone());
        words.join(" ")
    }
}

/// Brings the notes AI tools read first up to date with the skills.
pub fn write_guides(app: &mut App) {
    let busy = app.selected_note.clone().filter(|_| app.is_dirty || app.editing || app.editing_block.is_some());
    if let Err(err) = guides::write(&app.vault_root, &app.vault_config, busy.as_deref()) {
        app.status = format!("The guides for your AI could not be written: {err}");
    }
}

/// Puts skills in the line of downloads.
fn download(app: &mut App, wanted: Vec<(String, String)>) -> Task<Message> {
    if wanted.is_empty() {
        return Task::none();
    }
    let root = app.vault_root.clone();
    let downloads = app.extra.downloads.get_or_insert_default();
    if !downloads.is_active() || downloads.root != root {
        *downloads = Downloads { root, ..Downloads::default() };
    }
    let is_alone = wanted.len() == 1;
    for skill in wanted {
        if downloads.has(&skill.0) {
            continue;
        }
        downloads.all += 1;
        // One chosen skill does not wait for a long list.
        if is_alone { downloads.waiting.push_front(skill) } else { downloads.waiting.push_back(skill) }
    }
    if downloads.running.is_empty() { download_more(app) } else { Task::none() }
}

/// Starts the next few downloads, or says how it went.
pub fn download_more(app: &mut App) -> Task<Message> {
    let Some(downloads) = app.extra.downloads.as_mut() else {
        return Task::none();
    };
    // Those without an answer: the command ended before their turn.
    let lost = std::mem::take(&mut downloads.running).len();
    downloads.failed += lost;
    if downloads.root != app.vault_root {
        app.extra.downloads = None;
        return Task::none();
    }
    let next: Vec<(String, String)> = (0..AT_ONCE).map_while(|_| downloads.waiting.pop_front()).collect();
    if next.is_empty() {
        let sum = downloads.sum();
        app.extra.has_new_files = true;
        app.status = sum.clone();
        if let Some(hub) = app.extra.skills.as_mut() {
            if downloads.done == 0 { hub.problem = Some(sum) } else { hub.note = Some(sum) }
        }
        return Task::none();
    }
    downloads.running = next.iter().map(|(id, _)| id.clone()).collect();
    let entry = |(id, category): &(String, String)| {
        Value::Map(vec![("id".to_string(), Value::Text(id.clone())), ("category".to_string(), Value::Text(category.clone()))])
    };
    let input = super::data::write_json(&Value::List(next.iter().map(entry).collect()));
    let root = app.vault_root.to_string_lossy().into_owned();
    cloud::run_as(app, DOWNLOADS, JOB, &["install-many", "--vault", &root], input)
}

/// One line about the downloads from `bedrock-cloud`.
pub fn listen_downloads(app: &mut App, said: &Value) {
    let Some(downloads) = app.extra.downloads.as_mut() else {
        return;
    };
    let id = said.text("id");
    match said.text("event") {
        "skill-got" => {
            downloads.running.retain(|running| running != id);
            downloads.done += 1;
            downloads.failed_in_a_row = 0;
        }
        "skill-refused" => {
            downloads.running.retain(|running| running != id);
            if is_on(said, "is_unsafe") {
                downloads.is_unsafe.push(id.to_string());
                downloads.failed_in_a_row = 0;
            } else {
                downloads.failed += 1;
                downloads.failed_in_a_row += 1;
                if downloads.all == 1 || downloads.failed_in_a_row >= GIVE_UP {
                    downloads.problem = Some(format!("{}.", said.text("text")));
                    downloads.waiting.clear();
                }
            }
        }
        "error" => {
            downloads.problem = Some(format!("{}.", said.text("text")));
            downloads.waiting.clear();
        }
        "skills-installed" => {
            if let Some(hub) = app.extra.skills.as_mut() {
                hub.read_installed(said);
            }
        }
        _ => {}
    }
}

pub struct Hub {
    sources: Vec<Origin>,
    entries: Vec<Entry>,
    installed: Vec<Installed>,
    /// What the notes are about.
    topics: HashMap<String, usize>,
    /// The best entries for these topics, and the words that fit.
    suggested: Vec<(usize, String)>,
    /// Entries for every goal.
    goals: Vec<Vec<(usize, &'static Pick)>>,
    place: Place,
    query: String,
    tools: Option<u8>,
    /// Numbers of the entries that fit.
    found: Vec<usize>,
    limit: usize,
    /// The address being typed.
    address: Option<String>,
    /// Id of the skill that is shown.
    chosen: Option<String>,
    /// Id of the skill that was loaded last, or is being loaded.
    tried: Option<String>,
    audit: Option<Audit>,
    choosing: Option<String>,
    ask: Option<Ask>,
    /// Commands that have not ended yet.
    jobs: usize,
    progress: String,
    problem: Option<String>,
    note: Option<String>,
}

impl Hub {
    fn new(topics: HashMap<String, usize>) -> Self {
        Self {
            sources: Vec::new(),
            entries: Vec::new(),
            installed: Vec::new(),
            topics,
            suggested: Vec::new(),
            goals: Vec::new(),
            place: Place::Goals,
            query: String::new(),
            tools: None,
            found: Vec::new(),
            limit: STEP,
            address: None,
            chosen: None,
            tried: None,
            audit: None,
            choosing: None,
            ask: None,
            jobs: 0,
            progress: String::new(),
            problem: None,
            note: None,
        }
    }

    fn id(&self, entry: &Entry) -> String {
        let repo = self.sources.get(entry.source).map_or("", |source| &source.repo);
        if entry.path.is_empty() { repo.to_string() } else { format!("{repo}/{}", entry.path) }
    }

    fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| {
            let rest = self.sources.get(entry.source).and_then(|source| id.strip_prefix(source.repo.as_str()));
            rest.is_some_and(|rest| rest.strip_prefix('/').unwrap_or(rest) == entry.path)
        })
    }

    fn is_searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// The first page is shown, not a list.
    fn is_home(&self) -> bool {
        self.place == Place::Goals && !self.is_searching()
    }

    /// The goal that is shown. A search leaves it.
    fn goal(&self) -> Option<usize> {
        if let Place::Goal(at) = self.place { Some(at).filter(|_| !self.is_searching()) } else { None }
    }

    fn has_rail(&self) -> bool {
        self.place != Place::Installed && !self.is_home() && self.goal().is_none()
    }

    /// How a goal calls this entry.
    fn pick(&self, at: usize) -> Option<&'static Pick> {
        self.goals.iter().flatten().find(|(known, _)| *known == at).map(|(_, pick)| *pick)
    }

    /// The skills of the list or of a goal that are not in the vault yet, with their categories.
    fn missing(&self, goal: Option<usize>) -> Vec<(String, String)> {
        let of_goal = |goal: usize| self.goals.get(goal).into_iter().flatten().map(|(at, _)| *at).collect();
        let list: Vec<usize> = goal.map_or_else(|| self.found.clone(), of_goal);
        let entries = list.into_iter().filter_map(|at| self.entries.get(at));
        let slug = |entry: &Entry| CATEGORIES.get(entry.category).map_or("", |(slug, _)| *slug).to_string();
        let known: std::collections::HashSet<&str> = self.installed.iter().map(|skill| skill.id.as_str()).collect();
        entries.map(|entry| (self.id(entry), slug(entry))).filter(|(id, _)| !known.contains(id.as_str())).collect()
    }

    fn installed_as(&self, id: &str) -> Option<&Installed> {
        self.installed.iter().find(|skill| skill.id == id)
    }

    /// Finds the entries again. Names that start with the words come first.
    fn filter(&mut self) {
        if let (Place::Goals | Place::Goal(_), false) = (self.place, self.is_searching()) {
            let goal = if let Place::Goal(at) = self.place { self.goals.get(at) } else { None };
            self.found = goal.into_iter().flatten().map(|(at, _)| *at).collect();
            return;
        }
        if self.place == Place::Suggested && self.query.trim().is_empty() {
            let fits = |at: &usize| match self.tools {
                None => true,
                Some(0) => self.entries[*at].tools == 0,
                Some(bit) => self.entries[*at].tools & bit != 0,
            };
            self.found = self.suggested.iter().map(|(at, _)| *at).filter(fits).collect();
            return;
        }
        let words: Vec<String> = self.query.to_lowercase().split_whitespace().map(ToString::to_string).collect();
        let mut found: Vec<(usize, usize)> = Vec::new();
        for (i, entry) in self.entries.iter().enumerate() {
            let is_here = match self.place {
                // A search looks everywhere, not only at the featured ones.
                Place::Featured => entry.is_featured || !words.is_empty(),
                Place::Goals | Place::Goal(_) | Place::Suggested | Place::All => true,
                Place::Installed => false,
                Place::Category(category) => entry.category == category,
                Place::Source(source) => entry.source == source,
            };
            let is_for = match self.tools {
                None => true,
                Some(0) => entry.tools == 0,
                Some(bit) => entry.tools & bit != 0,
            };
            if !is_here || !is_for {
                continue;
            }
            let name = entry.name.to_lowercase();
            let Some(first) = words.first() else {
                found.push((0, i));
                continue;
            };
            let source = self.sources.get(entry.source).map_or("", |source| &source.title);
            let rest = format!("{} {}", entry.about, source).to_lowercase();
            if words.iter().all(|word| name.contains(word) || rest.contains(word)) {
                let in_name = words.iter().all(|word| name.contains(word));
                let rank = if name.starts_with(first.as_str()) && in_name { 0 } else if in_name { 1 } else { 2 };
                found.push((rank, i));
            }
        }
        found.sort_by_key(|(rank, _)| *rank);
        self.found = found.into_iter().map(|(_, i)| i).collect();
    }

    fn read_catalog(&mut self, said: &Value) {
        let text_at = |items: &[Value], at: usize| match items.get(at) {
            Some(Value::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let number_at = |items: &[Value], at: usize| match items.get(at) {
            Some(Value::Number(number)) => *number as usize,
            _ => 0,
        };
        self.sources = said
            .list("sources")
            .iter()
            .map(|source| Origin {
                repo: source.text("repo").to_string(),
                title: source.text("title").to_string(),
                license: source.text("license").to_string(),
                is_own: is_on(source, "is_own"),
            })
            .collect();
        self.entries = said
            .list("skills")
            .iter()
            .filter_map(|entry| if let Value::List(items) = entry { Some(items) } else { None })
            .map(|items| Entry {
                source: number_at(items, 0),
                path: text_at(items, 1),
                name: text_at(items, 2),
                about: text_at(items, 3),
                category: number_at(items, 4),
                tools: number_at(items, 5) as u8,
                is_featured: items.get(6) == Some(&Value::Bool(true)),
            })
            .collect();
        let all = self.entries.iter().map(|entry| (entry.name.as_str(), entry.about.as_str()));
        let ranked = suggest::rank(all, &self.topics).into_iter().take(SUGGESTED);
        self.suggested = ranked.map(|fit| (fit.at, fit.because.join(", "))).collect();
        let find = |pick: &'static Pick| {
            let is_it = |entry: &Entry| entry.name == pick.1 && self.sources.get(entry.source).is_some_and(|source| source.repo == pick.0);
            self.entries.iter().position(is_it).map(|at| (at, pick))
        };
        self.goals = GOALS.iter().map(|goal| goal.picks.iter().filter_map(find).collect()).collect();
        if matches!(self.place, Place::Source(at) if at >= self.sources.len()) {
            self.place = Place::All;
        }
        self.filter();
    }

    fn read_installed(&mut self, said: &Value) {
        self.installed = said
            .list("skills")
            .iter()
            .map(|skill| Installed {
                name: skill.text("name").to_string(),
                about: super::truncate_ellipsis(skill.text("description"), 200),
                category: skill.text("category").to_string(),
                path: skill.text("path").to_string(),
                id: skill.text("id").to_string(),
                is_edited: is_on(skill, "is_edited"),
                has_update: is_on(skill, "has_update"),
            })
            .collect();
    }

    fn show(&mut self, id: Option<String>) {
        (self.chosen, self.tried) = (id, None);
        self.audit = None;
    }

    /// Forgets the chosen skill when it is not in the list any more.
    fn drop_lost(&mut self) {
        let is_here = |id: &String| self.found.iter().filter_map(|at| self.entries.get(*at)).any(|entry| self.id(entry) == *id);
        if self.chosen.as_ref().is_some_and(|id| !is_here(id)) {
            self.show(None);
        }
    }

    fn close_messages(&mut self) {
        self.ask = None;
        self.problem = None;
        self.note = None;
    }
}

fn is_on(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

fn read_audit(said: &Value) -> Audit {
    let finding = |finding: &Value| {
        let (file, line) = (finding.text("file"), finding.number("line"));
        let place = if line > 0.0 { format!("{file}, line {line}") } else { file.to_string() };
        let detail = [place.as_str(), finding.text("text")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": ");
        Finding { level: finding.text("level").to_string(), text: finding.text("what").to_string(), detail }
    };
    let get = |key: &str| said.text(key).to_string();
    Audit {
        id: get("id"),
        url: get("url"),
        commit: get("commit"),
        name: get("name"),
        about: get("description"),
        license: get("license"),
        text: get("text"),
        files: said.list("files").iter().map(|file| (file.text("path").to_string(), file.number("size"))).collect(),
        findings: said.list("findings").iter().map(finding).collect(),
        is_blocked: is_on(said, "is_blocked"),
        is_dangerous: is_on(said, "is_dangerous"),
    }
}

/// Starts `bedrock-cloud skills …`.
fn run(app: &mut App, args: &[&str], for_vault: bool) -> Task<Message> {
    if let Some(hub) = app.extra.skills.as_mut() {
        hub.jobs += 1;
    }
    let root = app.vault_root.to_string_lossy().into_owned();
    let vault: &[&str] = if for_vault { &["--vault", &root] } else { &[] };
    cloud::run(app, JOB, &[args, vault].concat(), String::new())
}

fn is_link(address: &str) -> bool {
    let path = address.trim().trim_start_matches("https://").trim_start_matches("github.com/").trim_matches('/');
    path.split('/').count() > 2
}

fn search_id() -> iced::widget::Id {
    iced::widget::Id::new("skills-search")
}

/// Loads the lists when the page is shown, and drops them when it is left.
pub fn follow(app: &mut App) -> Task<Message> {
    let is_shown = app.mode == ViewMode::Skills;
    if !is_shown {
        app.extra.skills = None;
    } else if app.extra.skills.is_none() {
        app.extra.skills = Some(Box::new(Hub::new(suggest::topics(&app.vault_root, &app.notes))));
        let catalog = run(app, &["catalog"], false);
        return Task::batch([catalog, run(app, &["installed"], true), operation::focus(search_id())]);
    }
    Task::none()
}

/// Shows the page, at one of the goals or where it starts.
pub fn open(app: &mut App, goal: Option<usize>) -> Task<Message> {
    if app.mode != ViewMode::Skills {
        super::leave_note(app);
        app.mode = ViewMode::Skills;
        app.last_content_mode = ViewMode::Skills;
    }
    app.settings_open = false;
    app.settings_query.clear();
    let shown = follow(app);
    let place = goal.map_or(Place::Goals, Place::Goal);
    shown.chain(update(app, Event::Go(place)))
}

/// Room beside the menus.
fn page_width(app: &App, hub: &Hub) -> f32 {
    let ribbon = if app.ribbon_hidden { 0.0 } else { super::RIBBON_WIDTH + 1.0 };
    let rail = if hub.has_rail() { RAIL_WIDTH } else { 0.0 };
    let left = if app.sidebar_open { app.left_sidebar_width } else { 0.0 };
    let right = if app.inspector_open { app.right_sidebar_width } else { 0.0 };
    app.window_size.width - ribbon - left - right - rail
}

/// There is room for the text of a skill beside the list.
fn is_wide(app: &App, hub: &Hub) -> bool {
    hub.place != Place::Installed && page_width(app, hub) >= LIST_WIDTH + PREVIEW_WIDTH
}

/// Shows the first skill of a list when its text has room beside it.
fn choose_first(app: &mut App) -> Task<Message> {
    let first = app.extra.skills.as_deref().filter(|hub| hub.chosen.is_none() && is_wide(app, hub));
    let first = first.and_then(|hub| hub.entries.get(*hub.found.first()?).map(|entry| hub.id(entry)));
    if let (Some(hub), Some(id)) = (app.extra.skills.as_mut(), first) {
        hub.show(Some(id));
    }
    load_chosen(app)
}

/// Loads what is in the chosen skill. One at a time: after quick clicks only the last one is loaded.
fn load_chosen(app: &mut App) -> Task<Message> {
    let Some(hub) = app.extra.skills.as_mut().filter(|hub| hub.jobs == 0 && hub.chosen != hub.tried) else {
        return Task::none();
    };
    let Some(id) = hub.chosen.clone() else {
        return Task::none();
    };
    hub.tried = Some(id.clone());
    run(app, &["inspect", &id], false)
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let Some(hub) = app.extra.skills.as_mut() else {
        return Task::none();
    };
    match event {
        Event::Go(place) => {
            hub.close_messages();
            (hub.place, hub.limit, hub.choosing) = (place, STEP, None);
            if matches!(place, Place::Goals | Place::Goal(_) | Place::Installed) {
                hub.query.clear();
            }
            hub.show(None);
            hub.filter();
            return choose_first(app);
        }
        Event::Search(query) => {
            (hub.query, hub.limit) = (query, STEP);
            hub.filter();
            hub.drop_lost();
        }
        Event::First => {
            let first = hub.found.first().and_then(|at| hub.entries.get(*at)).map(|entry| hub.id(entry));
            if first.is_some() && first != hub.chosen {
                hub.show(first);
            }
            return load_chosen(app);
        }
        Event::Tools(tools) => {
            (hub.tools, hub.limit) = (tools, STEP);
            hub.filter();
            hub.drop_lost();
            return choose_first(app);
        }
        Event::More => hub.limit += STEP,
        Event::Look(id) => {
            hub.close_messages();
            hub.show(Some(id));
            return load_chosen(app);
        }
        Event::LookInGoal(goal, id) => {
            hub.close_messages();
            (hub.place, hub.limit) = (Place::Goal(goal), STEP);
            hub.show(Some(id));
            hub.filter();
            return load_chosen(app);
        }
        Event::Get(id) => {
            hub.close_messages();
            let known = hub.find(&id);
            let category = known.and_then(|entry| CATEGORIES.get(entry.category)).map_or("", |(slug, _)| *slug);
            return download(app, vec![(id, category.to_string())]);
        }
        Event::AskAll(goal) => {
            hub.close_messages();
            let count = hub.missing(goal).len().min(MOST);
            let text = format!("Download {count} skills to your vault? Each one is checked first. Those with dangers are left out.");
            hub.ask = Some(Ask { text, yes: "Download", event: Event::GetAll(goal) });
        }
        Event::GetAll(goal) => {
            hub.close_messages();
            let mut wanted = hub.missing(goal);
            wanted.truncate(MOST);
            return download(app, wanted);
        }
        Event::Stop => {
            if let Some(downloads) = app.extra.downloads.as_mut() {
                downloads.waiting.clear();
            }
        }
        Event::Back => {
            hub.close_messages();
            hub.show(None);
        }
        Event::Install(accept, replace) => {
            let Some(audit) = hub.audit.as_ref() else {
                return Task::none();
            };
            let (id, commit) = (audit.id.clone(), audit.commit.clone());
            if audit.is_dangerous && !accept {
                let text = "The safety check found something dangerous in this skill. Put it into your vault anyway?";
                hub.ask = Some(Ask { text: text.to_string(), yes: "Download anyway", event: Event::Install(true, replace) });
                return Task::none();
            }
            hub.close_messages();
            let known = hub.find(&id);
            let category = known.and_then(|entry| CATEGORIES.get(entry.category)).map_or("", |(slug, _)| *slug);
            let mut args = vec!["install", &id, "--commit", &commit, "--category", category];
            args.extend(accept.then_some("--accept"));
            args.extend(replace.then_some("--replace"));
            return run(app, &args, true);
        }
        Event::AskUninstall(at) => {
            let Some(skill) = hub.installed.get(at) else {
                return Task::none();
            };
            let edited = if skill.is_edited { " You changed its files." } else { "" };
            hub.ask = Some(Ask {
                text: format!("Uninstall {}? The folder {} goes to the Recycle Bin.{edited}", skill.name, skill.path),
                yes: "Uninstall",
                event: Event::Uninstall(skill.path.clone()),
            });
        }
        Event::Uninstall(path) => {
            hub.close_messages();
            let is_known = hub.installed.iter().any(|skill| skill.path == path) && path.starts_with("skills/");
            if !is_known {
                return Task::none();
            }
            let folder: std::path::PathBuf = app.vault_root.join(&path).components().collect();
            super::flush_all_pending_saves(app);
            let result = platform::recycle(&folder);
            app.extra.has_new_files = true;
            if let Some(hub) = app.extra.skills.as_mut() {
                match result {
                    Ok(()) => hub.note = Some("Uninstalled. It is in the Recycle Bin".to_string()),
                    Err(problem) => hub.problem = Some(problem),
                }
            }
            return run(app, &["installed"], true);
        }
        Event::CheckUpdates => {
            hub.close_messages();
            return run(app, &["installed", "--check"], true);
        }
        Event::Refresh => {
            hub.close_messages();
            return run(app, &["catalog", "--refresh"], false);
        }
        Event::ToggleAdd => hub.address = if hub.address.is_some() { None } else { Some(String::new()) },
        Event::Address(address) => hub.address = Some(address),
        Event::Add => {
            let Some(address) = hub.address.clone().filter(|address| !address.trim().is_empty()) else {
                return Task::none();
            };
            hub.close_messages();
            hub.show(None);
            // The address of one skill shows it, the address of a repository joins the list.
            let args = if is_link(&address) { ["inspect", address.trim()].to_vec() } else { vec!["catalog", "--add", address.trim()] };
            return run(app, &args, false);
        }
        Event::RemoveSource(repo) => {
            hub.close_messages();
            hub.place = Place::All;
            return run(app, &["catalog", "--remove", &repo], false);
        }
        Event::ChooseTarget(path) => {
            hub.close_messages();
            hub.choosing = if hub.choosing.as_ref() == Some(&path) { None } else { Some(path) };
        }
        Event::LookExport(path, target) => {
            hub.close_messages();
            return run(app, &["export", &path, "--target", target, "--look"], true);
        }
        Event::Export(path, target, replace) => {
            hub.close_messages();
            let mut args = vec!["export", path.as_str(), "--target", target.as_str()];
            args.extend(replace.then_some("--replace"));
            return run(app, &args, true);
        }
        Event::Dismiss => hub.close_messages(),
    }
    Task::none()
}

/// One line from `bedrock-cloud`.
pub fn listen(app: &mut App, said: &Value) -> Task<Message> {
    let is_new = said.text("event") == "skills-installed" && !said.text("installed").is_empty();
    if is_new {
        app.extra.has_new_files = true;
    }
    let Some(hub) = app.extra.skills.as_mut() else {
        return Task::none();
    };
    let words = said.text("text").to_string();
    match said.text("event") {
        "progress" => {
            let (done, all) = (said.number("done"), said.number("all"));
            hub.progress = if all > 0.0 { format!("{words} · {done} of {all}") } else { words };
        }
        "note" => hub.note = Some(words),
        "error" => hub.problem = Some(words),
        "confirm" => {
            // Only installing and copying ask, and copying is asked for before.
            hub.ask = Some(Ask { text: words, yes: "Replace", event: Event::Install(true, true) });
        }
        "skills-catalog" => {
            let old: Vec<String> = hub.sources.iter().map(|source| source.repo.clone()).collect();
            hub.read_catalog(said);
            // Show what was just added.
            if !old.is_empty()
                && let Some(at) = hub.sources.iter().position(|source| source.is_own && !old.contains(&source.repo))
            {
                hub.address = None;
                (hub.place, hub.query, hub.tools, hub.limit) = (Place::Source(at), String::new(), None, STEP);
                hub.show(None);
                hub.filter();
                return choose_first(app);
            }
        }
        "skills-installed" => {
            hub.read_installed(said);
            if is_new {
                let folder = said.text("installed");
                let kind = folder.split('/').nth(1).unwrap_or_default();
                hub.note = Some(format!("Downloaded to {folder}. Your AI finds it in the guide for {}", guides::names_for(kind)));
            } else if is_on(said, "is_checked") {
                let updates = hub.installed.iter().filter(|skill| skill.has_update).count();
                hub.note = Some(match updates {
                    0 => "All skills are up to date".to_string(),
                    1 => "1 update found".to_string(),
                    many => format!("{many} updates found"),
                });
            }
            if !said.text("problem").is_empty() {
                hub.problem = Some(said.text("problem").to_string());
            }
        }
        "skill-audit" => {
            // Another one was chosen while this one was loading.
            if hub.chosen.is_some() && hub.chosen != hub.tried {
                return Task::none();
            }
            // From an address.
            if hub.chosen.is_none() && hub.place == Place::Goals {
                hub.place = Place::All;
                hub.filter();
            }
            hub.address = None;
            let audit = read_audit(said);
            (hub.chosen, hub.tried) = (Some(audit.id.clone()), Some(audit.id.clone()));
            hub.audit = Some(audit);
        }
        "skill-choice" => hub.problem = Some("This repository has several skills. Add its address to choose one".to_string()),
        "skill-export" => {
            let (name, folder) = (said.text("name"), said.text("folder"));
            if is_on(said, "is_same") || is_on(said, "is_done") {
                hub.choosing = None;
                hub.note = Some(format!("{name} is in {folder}"));
            } else {
                let replace = is_on(said, "exists");
                let text = if replace {
                    format!("{folder} already has a different version. Replace it? The old one is kept beside the skills folder.")
                } else {
                    format!("Copy {name} to {folder}? The AI tool can use it from then on.")
                };
                let event = Event::Export(said.text("skill").to_string(), said.text("target").to_string(), replace);
                hub.ask = Some(Ask { text, yes: if replace { "Replace" } else { "Copy" }, event });
            }
        }
        _ => {}
    }
    Task::none()
}

/// A command ended.
pub fn ended(app: &mut App, is_ok: bool) -> Task<Message> {
    if let Some(hub) = app.extra.skills.as_mut() {
        hub.jobs = hub.jobs.saturating_sub(1);
        hub.progress.clear();
        if !is_ok && hub.problem.is_none() && hub.ask.is_none() {
            hub.problem = Some("This stopped without an answer".to_string());
        }
    }
    load_chosen(app)
}

/// `bedrock-cloud.exe` could not be started.
pub fn failed(app: &mut App, problem: &str) {
    app.extra.downloads = None;
    if let Some(hub) = app.extra.skills.as_mut() {
        hub.jobs = 0;
        hub.problem = Some(problem.to_string());
    }
}

// ---- Views

fn send(event: Event) -> Message {
    Message::Skills(event)
}

fn small<'a>(label: impl Into<String>, color: Color) -> text::Text<'a> {
    text(label.into()).size(11).color(color)
}

fn action<'a>(label: impl Into<String>, event: Option<Event>) -> Element<'a, Message> {
    button(text(label.into()).size(12).wrapping(text::Wrapping::None))
        .padding([5, 10])
        .style(theme::ghost_button)
        .on_press_maybe(event.map(send))
        .into()
}

fn card_action<'a>(label: impl Into<String>, event: Option<Event>) -> Element<'a, Message> {
    button(text(label.into()).size(12).wrapping(text::Wrapping::None))
        .padding([6, 12])
        .style(theme::outlined_button)
        .on_press_maybe(event.map(send))
        .into()
}

fn main_action<'a>(label: impl Into<String>, event: Option<Event>) -> Element<'a, Message> {
    button(text(label.into()).size(12).wrapping(text::Wrapping::None))
        .padding([6, 12])
        .style(theme::ghost_button_active)
        .on_press_maybe(event.map(send))
        .into()
}

fn primary_action<'a>(label: &'a str, event: Option<Event>) -> Element<'a, Message> {
    button(text(label).size(13).font(settings::SEMIBOLD).wrapping(text::Wrapping::None))
        .padding([8, 18])
        .style(theme::primary_button)
        .on_press_maybe(event.map(send))
        .into()
}

fn rail_item<'a>(hub: &Hub, label: &str, count: usize, place: Place, p: PaletteTokens) -> Element<'a, Message> {
    let label = text(label.to_string()).size(12).wrapping(text::Wrapping::None).width(Length::Fill);
    button(row![label, small(count.to_string(), p.text_quiet)].spacing(6).align_y(Alignment::Center))
        .width(Length::Fill)
        .padding([6, 10])
        .style(theme::gliding_item(hub.place == place))
        .on_press(send(Event::Go(place)))
        .into()
}

fn view_rail(hub: &Hub, p: PaletteTokens) -> Element<'_, Message> {
    let count = |test: &dyn Fn(&Entry) -> bool| hub.entries.iter().filter(|entry| test(entry)).count();
    let item = |label: &str, count, place| rail_item(hub, label, count, place, p);
    let heading = |label: &'static str| container(small(label, p.text_quiet)).padding(iced::Padding::from([4, 10]).top(12.0));
    let mut places = vec![
        (Place::All, item("All", hub.entries.len(), Place::All)),
        (Place::Featured, item("Featured", count(&|entry| entry.is_featured), Place::Featured)),
        (Place::Suggested, item("For your notes", hub.suggested.len(), Place::Suggested)),
    ];
    for (at, (_, label)) in CATEGORIES.iter().enumerate() {
        places.push((Place::Category(at), item(label, count(&|entry| entry.category == at), Place::Category(at))));
    }
    for at in (0..hub.sources.len()).filter(|at| hub.sources[*at].is_own) {
        let title = super::truncate_ellipsis(&hub.sources[at].title, 20);
        places.push((Place::Source(at), item(&title, count(&|entry| entry.source == at), Place::Source(at))));
    }
    // One column with the headings, so that the highlight can move everywhere.
    let (mut list, mut lines, mut chosen, mut has_sources) = (column![].spacing(1), 0, None, false);
    for (place, item) in places {
        let title = match place {
            Place::Category(0) => Some("Categories"),
            Place::Source(_) if !std::mem::replace(&mut has_sources, true) => Some("Your sources"),
            _ => None,
        };
        if let Some(title) = title {
            list = list.push(heading(title));
            lines += 1;
        }
        if place == hub.place {
            chosen = Some(lines);
        }
        list = list.push(item);
        lines += 1;
    }
    let list = motion::glide(list, chosen, p.active, theme::RADIUS_MD);
    let list = scrollable(container(list).padding(10)).direction(theme::slim_scrollbar()).style(theme::subtle_scrollable).height(Length::Fill);
    container(list).width(RAIL_WIDTH).height(Length::Fill).into()
}

fn tool_names(tools: u8) -> String {
    let names: Vec<&str> = TOOLS.iter().filter(|(_, bit)| *bit != 0 && tools & bit != 0).map(|(name, _)| *name).collect();
    if names.is_empty() { "Universal".to_string() } else { names.join(", ") }
}

fn category_label(slug: &str) -> &str {
    CATEGORIES.iter().find(|(known, _)| *known == slug).map_or(slug, |(_, label)| label)
}

/// Name, description and a line of facts, with actions on the right.
fn skill_row<'a>(name: &str, about: &str, facts: String, actions: Element<'a, Message>, p: PaletteTokens) -> Element<'a, Message> {
    let words = column![
        text(name.to_string()).size(14).font(settings::SEMIBOLD).color(p.text_primary),
        text(about.to_string()).size(12).color(p.text_muted),
        small(facts, p.text_quiet),
    ]
    .spacing(4)
    .width(Length::Fill);
    container(row![words, actions].spacing(14).align_y(Alignment::Center)).padding([12, 14]).width(Length::Fill).style(theme::raised_card).into()
}

/// The name of a folder as people would write it.
fn nice_name(name: &str) -> String {
    let words = name.rsplit(':').next().unwrap_or(name).replace(['-', '_'], " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// Text on one line of this width.
fn one_line(words: &str, width: f32) -> String {
    super::truncate_ellipsis(words, (width / 6.0).max(8.0) as usize)
}

/// Where a skill is on its way, if there is something to say.
fn state<'a>(hub: &Hub, downloads: Option<&Downloads>, id: &str, p: PaletteTokens) -> Option<text::Text<'a>> {
    if let Some(skill) = hub.installed_as(id) {
        Some(if skill.has_update { small("Update", p.accent) } else { small("Installed", p.success) })
    } else if downloads.is_some_and(|downloads| downloads.has(id)) {
        Some(small("Downloading…", p.text_muted))
    } else if downloads.is_some_and(|downloads| downloads.is_unsafe.iter().any(|known| known == id)) {
        Some(small("Needs a look", p.warning))
    } else {
        None
    }
}

/// "Download all" of a list or a goal.
fn download_all<'a>(hub: &Hub, downloads: Option<&Downloads>, goal: Option<usize>, p: PaletteTokens) -> Element<'a, Message> {
    let is_free = !downloads.is_some_and(Downloads::is_active);
    match hub.missing(goal).len() {
        0 => small(if goal.is_some() { "All installed" } else { "" }, p.success).into(),
        missing => {
            let label = if missing > MOST { format!("Download the first {MOST}") } else { format!("Download all {missing}") };
            card_action(label, Some(Event::AskAll(goal)).filter(|_| is_free))
        }
    }
}

/// The first page: jobs instead of names.
fn view_goals<'a>(hub: &'a Hub, downloads: Option<&Downloads>, width: f32, p: PaletteTokens) -> Element<'a, Message> {
    const NAME: f32 = 168.0;
    let width = width - 2.0 * 28.0;
    let columns = if width >= TWO_COLUMNS { 2 } else { 1 };
    let each = (width - 44.0 * (columns - 1) as f32) / columns as f32;
    let block = |at: usize| -> Element<'a, Message> {
        let picks = &hub.goals[at];
        let title = text(GOALS[at].title).size(17).font(settings::SEMIBOLD).color(p.text_primary).width(Length::Fill);
        let title = row![title, download_all(hub, downloads, Some(at), p)].spacing(12).height(34).align_y(Alignment::Center);
        let mut list = column![menu_divider(), container(title).padding(iced::Padding::from([0, 8]).top(14.0).bottom(6.0))];
        for (entry, pick) in picks.iter().take(IN_GOAL) {
            let id = hub.id(&hub.entries[*entry]);
            let name = text(pick.2).size(13).font(settings::SEMIBOLD).color(p.text_primary).wrapping(text::Wrapping::None).width(NAME);
            let state = state(hub, downloads, &id, p);
            let used = NAME + if state.is_some() { 110.0 } else { 34.0 };
            let about = text(one_line(pick.3, each - used)).size(13).color(p.text_muted).wrapping(text::Wrapping::None).width(Length::Fill);
            let line = row![name, about].push(state).spacing(10).align_y(Alignment::Center);
            list = list.push(button(line).width(Length::Fill).padding([7, 8]).style(theme::ghost_button).on_press(send(Event::LookInGoal(at, id))));
        }
        if picks.len() > IN_GOAL {
            let all = button(text(format!("See all {}", picks.len())).size(13)).padding([6, 8]).style(theme::link_button);
            list = list.push(all.on_press(send(Event::Go(Place::Goal(at)))));
        }
        list.width(Length::Fill).into()
    };
    let title = text("What do you want your AI to do?").size(24).font(settings::SEMIBOLD).color(p.text_primary);
    let mut page = column![container(title).padding(iced::Padding::from([14, 8]).bottom(0.0))].spacing(26);
    let shown: Vec<usize> = (0..hub.goals.len()).filter(|at| !hub.goals[*at].is_empty()).collect();
    for pair in shown.chunks(columns) {
        let mut line = row![].spacing(44);
        for at in pair {
            line = line.push(block(*at));
        }
        if pair.len() < columns {
            line = line.push(Space::new().width(Length::Fill));
        }
        page = page.push(line);
    }
    container(page).padding(iced::Padding::from([0, 12]).bottom(24.0)).into()
}

fn view_installed<'a>(hub: &'a Hub, p: PaletteTokens) -> Element<'a, Message> {
    let query = hub.query.trim().to_lowercase();
    let is_idle = hub.jobs == 0;
    let mut list = column![].spacing(8);
    let mut count = 0;
    for (at, skill) in hub.installed.iter().enumerate() {
        if !format!("{} {}", skill.name, skill.about).to_lowercase().contains(&query) {
            continue;
        }
        count += 1;
        let mut facts = vec![category_label(&skill.category).to_string()];
        facts.push(if skill.id.is_empty() { "Your own".to_string() } else { skill.id.split('/').take(2).collect::<Vec<_>>().join("/") });
        facts.extend(skill.is_edited.then(|| "Changed by you".to_string()));
        facts.retain(|fact| !fact.is_empty());
        let mut actions = row![].spacing(2).align_y(Alignment::Center);
        if skill.has_update {
            actions = actions.push(main_action("Update", Some(Event::Look(skill.id.clone())).filter(|_| is_idle)));
        }
        let actions = actions
            .push(action("Export to Agent…", Some(Event::ChooseTarget(skill.path.clone()))))
            .push(action("Uninstall", Some(Event::AskUninstall(at)).filter(|_| is_idle)));
        list = list.push(skill_row(&skill.name, &skill.about, facts.join(" · "), actions.into(), p));
        if hub.choosing.as_ref() == Some(&skill.path) {
            let mut targets = row![small("Copy to", p.text_quiet)].spacing(4).align_y(Alignment::Center);
            for (label, target) in TARGETS {
                targets = targets.push(action(label, Some(Event::LookExport(skill.path.clone(), target)).filter(|_| is_idle)));
            }
            list = list.push(container(targets).padding(iced::Padding::from([0, 4]).bottom(10.0)));
        }
    }
    if count == 0 && is_idle {
        let words = if query.is_empty() { "No skills in this vault yet. Pick one from Goals." } else { "No installed skill fits." };
        list = list.push(container(text(words).size(12).color(p.text_muted)).padding([24, 4]));
    }
    list.into()
}

/// Names one below the other. The chosen one is marked.
fn view_list<'a>(hub: &'a Hub, downloads: Option<&Downloads>, width: f32, p: PaletteTokens) -> Element<'a, Message> {
    let (mut list, mut chosen) = (column![], None);
    for (line, at) in hub.found.iter().take(hub.limit).enumerate() {
        let Some(entry) = hub.entries.get(*at) else {
            continue;
        };
        let id = hub.id(entry);
        let is_chosen = hub.chosen.as_ref() == Some(&id);
        if is_chosen {
            chosen = Some(line);
        }
        let (name, about) = match hub.pick(*at).filter(|_| hub.goal().is_some()) {
            Some(pick) => (pick.2.to_string(), pick.3),
            None => (nice_name(&entry.name), entry.about.as_str()),
        };
        let name = text(one_line(&name, width - 130.0)).size(13).font(settings::SEMIBOLD).color(p.text_primary).wrapping(text::Wrapping::None);
        let words = column![
            row![name.width(Length::Fill)].push(state(hub, downloads, &id, p)).spacing(8).align_y(Alignment::Center),
            text(one_line(about, width - 50.0)).size(12).color(p.text_muted).wrapping(text::Wrapping::None),
        ];
        let item = button(words.spacing(2)).width(Length::Fill).padding([9, 14]).style(theme::gliding_item(is_chosen));
        list = list.push(item.on_press(send(Event::Look(id))));
    }
    let mut list = column![motion::glide(list, chosen, p.active, theme::RADIUS_MD)];
    if hub.found.len() > hub.limit {
        let label = format!("Show more ({} left)", hub.found.len() - hub.limit);
        list = list.push(container(action(label, Some(Event::More))).center_x(Length::Fill).padding(10));
    }
    if hub.found.is_empty() && !hub.entries.is_empty() {
        let words = match hub.tools {
            None if hub.place == Place::Suggested && hub.query.is_empty() => "Nothing yet. Once you have a few notes, skills that fit to them are here.",
            Some(bit) if bit != 0 => "Nothing made only for this tool fits. Universal skills work in it too.",
            _ => "No skill fits. Try fewer words, or add a GitHub repository.",
        };
        list = list.push(container(text(words).size(12).color(p.text_muted)).padding([24, 14]));
    }
    list.into()
}

fn size(bytes: f64) -> String {
    if bytes < 1024.0 { format!("{bytes} B") } else { format!("{:.0} KB", bytes / 1024.0) }
}

/// Everything about the chosen skill. What the list knows is there at once, the rest when it is loaded.
fn view_skill<'a>(hub: &'a Hub, downloads: Option<&Downloads>, id: &'a str, is_alone: bool, p: PaletteTokens) -> Element<'a, Message> {
    let heading = |label: String| container(text(label).size(14).font(settings::SEMIBOLD).color(p.text_primary)).padding(iced::Padding::ZERO.top(6.0));
    let part = || container(menu_divider()).padding(iced::Padding::ZERO.top(14.0));
    let entry = hub.find(id);
    let audit = hub.audit.as_ref().filter(|audit| audit.id == id);
    let at = entry.and_then(|entry| hub.entries.iter().position(|known| std::ptr::eq(known, entry)));
    let pick = at.and_then(|at| hub.pick(at));
    let known = hub.installed.iter().position(|skill| skill.id == id);
    let is_idle = hub.jobs == 0;

    let name = match (pick, entry, audit) {
        (Some(pick), ..) => pick.2.to_string(),
        (None, Some(entry), _) => nice_name(&entry.name),
        (None, None, Some(audit)) => nice_name(&audit.name),
        _ => nice_name(id.rsplit('/').next().unwrap_or(id)),
    };
    // What was read is what is downloaded. Before that, the skill is checked on its way.
    let is_coming = downloads.is_some_and(|downloads| downloads.has(id));
    let get = match audit {
        Some(audit) => Some(Event::Install(false, false)).filter(|_| is_idle && !audit.is_blocked),
        None => Some(Event::Get(id.to_string())),
    };
    let actions = match known {
        _ if is_coming => row![small("Downloading…", p.text_muted)],
        Some(known) if hub.installed[known].has_update => row![
            action("Uninstall", Some(Event::AskUninstall(known)).filter(|_| is_idle)),
            primary_action("Update", get.filter(|_| audit.is_some())),
        ],
        Some(known) => row![small("Installed", p.success), action("Uninstall", Some(Event::AskUninstall(known)).filter(|_| is_idle))],
        None => row![primary_action("Download", get)],
    };
    let title = text(name).size(22).font(settings::SEMIBOLD).color(p.text_primary).width(Length::Fill);
    let mut facts = Vec::new();
    if let Some(entry) = entry {
        facts.push(format!("Made by {}", hub.sources.get(entry.source).map_or("", |source| &source.title)));
        facts.push(if entry.tools == 0 { "works with every AI tool".to_string() } else { format!("made for {}", tool_names(entry.tools)) });
        facts.extend(CATEGORIES.get(entry.category).map(|(_, label)| (*label).to_string()));
    }
    let mut page = column![].spacing(6);
    if is_alone {
        page = page.push(row![action("‹ Back", Some(Event::Back))]);
    }
    page = page.push(row![title, actions.spacing(8).align_y(Alignment::Center)].spacing(14).align_y(Alignment::Center));
    page = page.push(text(facts.join(" · ")).size(12).color(p.text_quiet));
    let about = entry.map(|entry| entry.about.as_str()).or(audit.map(|audit| audit.about.as_str())).unwrap_or_default();
    if let Some(pick) = pick {
        page = page.push(container(text(pick.3).size(16).color(p.text_primary)).padding(iced::Padding::ZERO.top(12.0)));
        page = page.push(text(about).size(13).color(p.text_muted));
    } else {
        page = page.push(container(text(about).size(14).color(p.text_muted)).padding(iced::Padding::ZERO.top(12.0)));
    }
    if let Some((_, because)) = hub.suggested.iter().find(|(known, _)| Some(*known) == at) {
        page = page.push(text(format!("Fits your notes about {because}")).size(12).color(p.text_quiet));
    }

    page = page.push(part()).push(heading("Safety check".to_string()));
    let Some(audit) = audit else {
        let is_loading = hub.jobs > 0 || hub.tried.as_deref() != Some(id);
        return if is_loading {
            page.push(text("Looking inside…").size(13).color(p.text_muted)).into()
        } else {
            let again = action("Try again", Some(Event::Look(id.to_string())));
            page.push(row![text("This could not be loaded.").size(13).color(p.text_muted), again].spacing(8).align_y(Alignment::Center)).into()
        };
    };
    if !audit.is_blocked && !audit.is_dangerous {
        page = page.push(text("No known dangers found").size(13).color(p.success));
    }
    for finding in &audit.findings {
        let (word, color) = match finding.level.as_str() {
            "blocked" => ("Blocked", p.danger),
            "danger" => ("Danger", p.danger),
            "warning" => ("Warning", p.warning),
            _ => ("Note", p.text_quiet),
        };
        let words = column![text(&finding.text).size(12).color(p.text_primary), small(finding.detail.clone(), p.text_muted)].spacing(2);
        page = page.push(row![container(small(word, color)).width(56), words.width(Length::Fill)].spacing(8));
    }
    page = page.push(small("The check finds known dangers, not all of them. BedRock never runs files of a skill.", p.text_quiet));

    page = page.push(part()).push(heading("What the AI reads".to_string()));
    let shown = audit.text.char_indices().nth(SHOWN_TEXT).map_or(audit.text.as_str(), |(end, _)| &audit.text[..end]);
    page = page.push(text(shown).size(12).font(Font::MONOSPACE).color(p.text_muted).width(Length::Fill));
    if shown.len() < audit.text.len() {
        page = page.push(small("The rest is on GitHub", p.text_quiet));
    }

    let bytes: f64 = audit.files.iter().map(|(_, bytes)| bytes).sum();
    page = page.push(part()).push(heading(format!("Files ({}, {})", audit.files.len(), size(bytes))));
    for (path, bytes) in audit.files.iter().take(SHOWN_FILES) {
        page = page.push(row![small(path.clone(), p.text_muted).width(Length::Fill), small(size(*bytes), p.text_quiet)]);
    }
    if audit.files.len() > SHOWN_FILES {
        page = page.push(small(format!("and {} more", audit.files.len() - SHOWN_FILES), p.text_quiet));
    }
    let license = if audit.license.is_empty() { "No license found, so you may only read it" } else { &audit.license };
    page = page.push(small(format!("{} · License: {license} · Version {}", audit.id, audit.commit.chars().take(7).collect::<String>()), p.text_quiet));
    page.push(button(text("Open on GitHub").size(12)).padding([4, 0]).style(theme::link_button).on_press(Message::OpenLink(audit.url.clone()))).into()
}

fn view_bar<'a>(hub: &'a Hub, downloads: Option<&Downloads>, p: PaletteTokens) -> Option<Element<'a, Message>> {
    let line = |words: &'a str, color| text(words).size(12).color(color).width(Length::Fill);
    let bar = if let Some(ask) = &hub.ask {
        row![
            line(&ask.text, p.text_primary),
            action("Cancel", Some(Event::Dismiss)),
            main_action(ask.yes, Some(ask.event.clone()).filter(|_| hub.jobs == 0)),
        ]
    } else if let Some(problem) = &hub.problem {
        row![line(problem, p.danger), action("Close", Some(Event::Dismiss))]
    } else if let Some(downloads) = downloads.filter(|downloads| downloads.is_active()) {
        let done = downloads.done + downloads.failed + downloads.is_unsafe.len();
        let words = format!("Downloading and checking skills · {done} of {}. You can go on working.", downloads.all);
        let stop = action("Stop", Some(Event::Stop).filter(|_| !downloads.waiting.is_empty()));
        row![text(words).size(12).color(p.text_muted).width(Length::Fill), stop]
    } else if hub.jobs > 0 && hub.chosen.is_some() && hub.audit.is_none() {
        // The page of the skill says so itself.
        return None;
    } else if hub.jobs > 0 {
        row![line(if hub.progress.is_empty() { "Loading…" } else { &hub.progress }, p.text_muted)]
    } else {
        row![line(hub.note.as_ref()?, p.success), action("Close", Some(Event::Dismiss))]
    };
    let bar = container(bar.spacing(8).align_y(Alignment::Center)).padding([8, 16]).width(Length::Fill);
    Some(column![menu_divider(), bar].into())
}

pub fn view<'a>(app: &'a App, p: PaletteTokens) -> Element<'a, Message> {
    let Some(hub) = app.extra.skills.as_deref() else {
        return Space::new().into();
    };
    let downloads = app.extra.downloads.as_ref().filter(|downloads| downloads.root == app.vault_root);
    let is_idle = hub.jobs == 0;
    let header = row![
        container(settings::page_header("Skills Hub", "Skills teach AI tools how to do a job.", p)).width(Length::Fill),
        action("Refresh list", Some(Event::Refresh).filter(|_| is_idle)),
        card_action("Add from GitHub", Some(Event::ToggleAdd)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let header = container(header).padding([18, 20]).width(Length::Fill);

    let mut top = column![].spacing(8);
    if let Some(address) = &hub.address {
        let input = text_input("https://github.com/owner/repository", address)
            .on_input(|typed| send(Event::Address(typed)))
            .on_submit(send(Event::Add))
            .size(12)
            .padding([7, 10])
            .style(theme::framed_input);
        top = top.push(row![input, main_action("Add", Some(Event::Add).filter(|_| is_idle))].spacing(8).align_y(Alignment::Center));
    }
    let search = text_input(&format!("Search {} skills…", hub.entries.len()), &hub.query)
        .id(search_id())
        .on_input(|typed| send(Event::Search(typed)))
        .on_submit(send(Event::First))
        .size(13)
        .padding([7, 10])
        .width(Length::Fill)
        .style(theme::framed_input);
    let is_wide = is_wide(app, hub);
    let is_in_goals = matches!(hub.place, Place::Goals | Place::Goal(_)) && !hub.is_searching();
    let tab = |label: String, is_open: bool, place: Place| {
        button(text(label).size(13).wrapping(text::Wrapping::None)).padding([6, 12]).style(theme::nav_pill_button(is_open)).on_press(send(Event::Go(place)))
    };
    let tabs = row![
        tab("Goals".to_string(), is_in_goals, Place::Goals),
        tab("All skills".to_string(), !is_in_goals && hub.place != Place::Installed, Place::All),
        tab(format!("Installed {}", hub.installed.len()), hub.place == Place::Installed, Place::Installed),
    ]
    .spacing(4);
    top = top.push(row![tabs, Space::new().width(Length::Fill), container(search).max_width(340)].spacing(12).align_y(Alignment::Center));

    let alone = hub.chosen.as_deref().filter(|_| !is_wide && !hub.is_home());
    let is_list = !hub.is_home() && alone.is_none();
    if is_list {
        let mut line = row![].spacing(4).align_y(Alignment::Center);
        if hub.place == Place::Installed {
            line = line.push(Space::new().width(Length::Fill)).push(action("Check for updates", Some(Event::CheckUpdates).filter(|_| is_idle)));
        } else if let Some(goal) = hub.goal() {
            let title = text(GOALS[goal].title).size(17).font(settings::SEMIBOLD).color(p.text_primary).width(Length::Fill);
            line = line.push(action("‹ Goals", Some(Event::Go(Place::Goals)))).push(title).push(download_all(hub, downloads, Some(goal), p));
        } else {
            let pill = |label: &'static str, tools: Option<u8>| {
                button(text(label).size(12)).padding([4, 10]).style(theme::nav_pill_button(hub.tools == tools)).on_press(send(Event::Tools(tools)))
            };
            line = line.push(pill("Any AI", None));
            for (label, bit) in TOOLS {
                line = line.push(pill(label, Some(bit)));
            }
            line = line.push(Space::new().width(Length::Fill)).push(small(format!("{} skills", hub.found.len()), p.text_quiet));
            line = line.push(Space::new().width(8)).push(download_all(hub, downloads, None, p));
        }
        top = top.push(line);
        if let Place::Source(at) = hub.place
            && let Some(source) = hub.sources.get(at)
        {
            let facts = format!("{} · License: {}", source.repo, source.license);
            let remove = action("Remove source", Some(Event::RemoveSource(source.repo.clone())).filter(|_| is_idle));
            top = top.push(row![small(facts, p.text_quiet).width(Length::Fill), remove].align_y(Alignment::Center));
        }
    }

    // Its own scroll position for every list and for every skill.
    let scroll = |content: Element<'a, Message>, id: String, padding: iced::Padding| {
        let body = scrollable(container(content).padding(padding).width(Length::Fill));
        body.id(iced::widget::Id::from(id)).direction(theme::scrollbar()).style(theme::subtle_scrollable).width(Length::Fill).height(Length::Fill)
    };
    let edge = || container(Space::new()).width(1).height(Length::Fill).style(theme::pane_edge_container);
    let place = format!("{:?}{:?}", hub.place, hub.tools);
    let list_id = format!("skills-{place}-{}", hub.query);
    let room = page_width(app, hub);
    let skill = |id: &'a str, is_alone: bool| {
        let padding = if is_alone { iced::Padding::from([10, 28]) } else { iced::Padding::from([24, 32]) };
        let page = container(view_skill(hub, downloads, id, is_alone, p)).max_width(760);
        motion::rise(scroll(page.into(), format!("skills-one-{id}"), padding.bottom(28.0)), motion::key(id), 0, p.canvas)
    };
    let body: Element<'_, Message> = if hub.is_home() {
        motion::rise(scroll(view_goals(hub, downloads, room, p), list_id, iced::Padding::from([0, 16])), motion::key(place), 0, p.canvas)
    } else if let Some(id) = alone {
        skill(id, true)
    } else if hub.place == Place::Installed {
        motion::rise(scroll(view_installed(hub, p), list_id, iced::Padding::from([4, 16]).bottom(16.0)), motion::key(place), 0, p.canvas)
    } else {
        let width = if is_wide { LIST_WIDTH } else { room };
        let list = scroll(view_list(hub, downloads, width, p), list_id, iced::Padding::from([8, 14]).left(8.0));
        let list = container(motion::rise(list, motion::key(place), 0, p.canvas)).width(if is_wide { Length::Fixed(LIST_WIDTH) } else { Length::Fill });
        let list = if hub.has_rail() { row![view_rail(hub, p), edge(), list] } else { row![list] };
        let beside = is_wide.then(|| match hub.chosen.as_deref() {
            Some(id) => skill(id, false),
            None => container(text("Choose a skill to read about it").size(13).color(p.text_quiet)).center(Length::Fill).into(),
        });
        list.push(is_wide.then(edge)).push(beside).height(Length::Fill).into()
    };
    let top = container(top).padding(iced::Padding::from([10, 16]).bottom(8.0));
    let line = (!hub.is_home()).then(menu_divider);
    let page = column![header, menu_divider(), top].push(line).push(body).push(view_bar(hub, downloads, p));
    container(page).width(Length::Fill).height(Length::Fill).style(theme::canvas_container).into()
}

#[cfg(test)]
mod tests {
    use super::super::data::parse_json;
    use super::super::{tests::test_app, update as send_to};
    use super::*;

    const CATALOG: &str = r#"{"event":"skills-catalog","sources":[{"repo":"a/b","title":"Alpha","license":"MIT","is_own":false},{"repo":"me/x","title":"me/x","license":"","is_own":true}],
        "skills":[[0,"skills/tidy","tidy","Keeps React notes tidy",5,0,true],[0,"react","react","Components",1,1,false],[1,"","mine","My own",7,0,false]]}"#;

    fn say(app: &mut App, line: &str) {
        let _ = listen(app, &parse_json(line).expect("json"));
        let _ = view(app, theme::current());
    }

    fn open() -> App {
        let mut app = test_app("# A\n");
        let _ = send_to(&mut app, Message::OpenSkills(None));
        app.window_size.width = 900.0;
        say(&mut app, CATALOG);
        for _ in 0..2 {
            let _ = ended(&mut app, true);
        }
        app.extra.cloud.started.clear();
        app
    }

    fn hub(app: &App) -> &Hub {
        app.extra.skills.as_deref().expect("open")
    }

    fn names(app: &App) -> Vec<&str> {
        hub(app).found.iter().map(|at| hub(app).entries[*at].name.as_str()).collect()
    }

    fn commands(app: &mut App) -> Vec<String> {
        std::mem::take(&mut app.extra.cloud.started).into_iter().map(|(args, _)| args.join(" ")).collect()
    }

    #[test]
    fn lists_are_filtered_and_searched() {
        let mut app = open();
        assert!(names(&app).is_empty() && hub(&app).is_home(), "goals first");
        let mut after = |event| {
            let _ = send_to(&mut app, send(event));
            let _ = view(&app, theme::current());
            names(&app).join(" ")
        };
        assert_eq!(after(Event::Search("react".into())), "react tidy", "names first, and everything is searched");
        assert_eq!(after(Event::Search(String::new())), "");
        assert_eq!(after(Event::Go(Place::Featured)), "tidy");
        assert_eq!(after(Event::Go(Place::All)), "tidy react mine");
        assert_eq!(after(Event::Tools(Some(1))), "react");
        assert_eq!(after(Event::Tools(Some(0))), "tidy mine");
        assert_eq!(after(Event::Go(Place::Category(1))), "");
        assert_eq!(after(Event::Go(Place::Source(1))), "mine");
        let _ = send_to(&mut app, Message::GoHome);
        assert!(app.extra.skills.is_none(), "nothing is kept");
        app.settings_open = true;
        let _ = send_to(&mut app, Message::OpenSkills(Some(2)));
        assert!(!app.settings_open && hub(&app).place == Place::Goal(2), "a goal opens straight away");
        let _ = send_to(&mut app, Message::OpenSkills(None));
        assert!(hub(&app).is_home());
    }

    #[test]
    fn skills_that_fit_to_the_notes_are_suggested() {
        let mut app = test_app("");
        app.notes = vec![app.vault_root.join("React components.md")];
        let _ = send_to(&mut app, Message::OpenSkills(None));
        say(&mut app, CATALOG);
        let _ = send_to(&mut app, send(Event::Go(Place::Suggested)));
        assert_eq!(names(&app), ["react", "tidy"]);
        assert_eq!(hub(&app).suggested[0].1, "react, components");
        let _ = send_to(&mut app, send(Event::Tools(Some(1))));
        assert_eq!(names(&app), ["react"]);
        let _ = send_to(&mut app, send(Event::Tools(None)));
        let _ = send_to(&mut app, send(Event::Search("own".into())));
        assert_eq!(names(&app), ["mine"], "a search looks everywhere");
        let _ = view(&app, theme::current());
    }

    #[test]
    fn a_skill_is_looked_at_before_it_is_downloaded() {
        let mut app = open();
        let _ = send_to(&mut app, send(Event::Install(true, true)));
        assert!(commands(&mut app).is_empty(), "nothing was looked at");
        let _ = send_to(&mut app, send(Event::Look("a/b/skills/tidy".into())));
        assert_eq!(commands(&mut app), ["skills inspect a/b/skills/tidy"]);
        say(&mut app, r#"{"event":"skill-audit","id":"a/b/skills/tidy","commit":"c1","name":"tidy","text":"x","files":[{"path":"SKILL.md","size":3}],
            "findings":[{"level":"danger","what":"Deletes whole folders","file":"a.sh","line":2,"text":"rm -rf /"}],"is_dangerous":true}"#);
        let _ = ended(&mut app, true);
        let _ = send_to(&mut app, send(Event::Install(false, false)));
        assert!(commands(&mut app).is_empty() && hub(&app).ask.is_some(), "dangers need a second yes");
        let _ = send_to(&mut app, send(Event::Install(true, false)));
        let root = app.vault_root.to_string_lossy().into_owned();
        assert_eq!(commands(&mut app), [format!("skills install a/b/skills/tidy --commit c1 --category writing-docs --accept --vault {root}")]);
        say(&mut app, r#"{"event":"skills-installed","installed":"skills/writing-docs/tidy","skills":[{"name":"tidy","path":"skills/writing-docs/tidy","category":"writing-docs","id":"a/b/skills/tidy"}]}"#);
        let _ = ended(&mut app, true);
        assert!(app.extra.has_new_files && hub(&app).installed_as("a/b/skills/tidy").is_some());
    }

    #[test]
    fn skills_are_downloaded_with_one_click_or_all_at_once() {
        let mut app = open();
        let _ = commands(&mut app);
        let _ = send_to(&mut app, send(Event::Get("a/b/skills/tidy".into())));
        assert!(commands(&mut app)[0].starts_with("skills install-many --vault"));
        assert!(app.extra.cloud.started.is_empty());
        let _ = view(&app, theme::current());
        let told = |app: &mut App, line: &str| listen_downloads(app, &parse_json(line).expect("json"));
        told(&mut app, r#"{"event":"skill-refused","id":"a/b/skills/tidy","is_unsafe":true,"text":"x"}"#);
        let _ = download_more(&mut app);
        assert!(hub(&app).problem.as_deref().is_some_and(|problem| problem.contains("safety check")));
        let _ = view(&app, theme::current());

        let _ = send_to(&mut app, send(Event::Go(Place::All)));
        let _ = send_to(&mut app, send(Event::AskAll(None)));
        assert!(commands(&mut app).is_empty(), "asks first");
        let _ = send_to(&mut app, send(Event::GetAll(None)));
        assert_eq!(app.extra.downloads.as_ref().expect("downloads").running.len(), 3);
        let _ = send_to(&mut app, Message::GoHome);
        assert!(app.extra.skills.is_none());
        told(&mut app, r#"{"event":"skill-got","id":"me/x"}"#);
        told(&mut app, r#"{"event":"error","text":"No internet"}"#);
        let _ = download_more(&mut app);
        assert_eq!(app.status, "Downloaded 1 skill. 2 skills could not be loaded. No internet.");
    }

    #[test]
    fn copying_to_an_ai_tool_is_asked_for_with_the_folder() {
        let mut app = open();
        say(&mut app, r#"{"event":"skills-installed","skills":[{"name":"tidy","path":"skills/x/tidy"}]}"#);
        let _ = send_to(&mut app, send(Event::Go(Place::Installed)));
        let _ = send_to(&mut app, send(Event::ChooseTarget("skills/x/tidy".into())));
        let _ = view(&app, theme::current());
        let _ = send_to(&mut app, send(Event::LookExport("skills/x/tidy".into(), "claude")));
        assert!(commands(&mut app)[0].contains("--target claude --look"));
        say(&mut app, r#"{"event":"skill-export","skill":"skills/x/tidy","name":"tidy","target":"claude","folder":"C:/u/.claude/skills/tidy","exists":false,"is_same":false,"is_done":false}"#);
        let _ = ended(&mut app, true);
        let ask = hub(&app).ask.as_ref().expect("asks");
        assert!(ask.text.contains("C:/u/.claude/skills/tidy"));
        let yes = ask.event.clone();
        assert!(commands(&mut app).is_empty(), "nothing is copied without a yes");
        let _ = send_to(&mut app, send(yes));
        assert!(!commands(&mut app)[0].contains("--look"));
        let _ = send_to(&mut app, send(Event::Uninstall("Notes".into())));
        assert!(commands(&mut app).is_empty(), "only skills can be uninstalled");
    }

    #[test]
    fn addresses_of_skills_and_repositories_differ() {
        assert!(!is_link("https://github.com/a/b/") && !is_link("a/b"));
        assert!(is_link("https://github.com/a/b/tree/main/x") && is_link("a/b/x"));
        let mut app = open();
        let _ = send_to(&mut app, send(Event::Address(" a/new ".into())));
        let _ = send_to(&mut app, send(Event::Add));
        assert_eq!(commands(&mut app), ["skills catalog --add a/new"]);
        failed(&mut app, "missing");
        assert!(hub(&app).jobs == 0);
        let _ = view(&app, theme::current());
    }

    const GOAL: &str = r#"{"event":"skills-catalog","sources":[{"repo":"anthropics/skills","title":"Anthropic","license":"MIT","is_own":false}],
        "skills":[[0,"skills/pdf","pdf","Use this for PDF",5,0,true],[0,"skills/docx","docx","Use this for Word",5,0,true],[0,"skills/other","other","x",5,0,true]]}"#;

    fn audit_of(id: &str) -> String {
        format!(r#"{{"event":"skill-audit","id":"{id}","commit":"c","name":"x","text":"x","files":[],"findings":[]}}"#)
    }

    #[test]
    fn a_goal_opens_its_skills_beside_their_text() {
        let mut app = open();
        app.window_size.width = 1500.0;
        say(&mut app, GOAL);
        let _ = send_to(&mut app, send(Event::Go(Place::Goal(1))));
        assert_eq!(names(&app), ["docx", "pdf"], "in the order of the goal");
        assert_eq!(commands(&mut app), ["skills inspect anthropics/skills/skills/docx"], "the first one is shown");
        let _ = view(&app, theme::current());

        // Quick clicks: only the last one is loaded, and an old answer is not shown.
        let _ = send_to(&mut app, send(Event::Look("x/y".into())));
        let _ = send_to(&mut app, send(Event::Look("anthropics/skills/skills/pdf".into())));
        assert!(commands(&mut app).is_empty());
        say(&mut app, &audit_of("anthropics/skills/skills/docx"));
        assert!(hub(&app).audit.is_none());
        let _ = ended(&mut app, true);
        assert_eq!(commands(&mut app), ["skills inspect anthropics/skills/skills/pdf"]);
        say(&mut app, &audit_of("anthropics/skills/skills/pdf"));
        let _ = ended(&mut app, true);
        assert!(hub(&app).audit.is_some() && commands(&mut app).is_empty(), "loaded once");

        let _ = send_to(&mut app, send(Event::Search("word".into())));
        assert!(names(&app) == ["docx"] && hub(&app).chosen.is_none(), "the text of another skill is not beside the results");
        let _ = send_to(&mut app, send(Event::First));
        assert_eq!(commands(&mut app), ["skills inspect anthropics/skills/skills/docx"]);
        let _ = ended(&mut app, true);

        let _ = send_to(&mut app, send(Event::Go(Place::Goals)));
        assert!(hub(&app).chosen.is_none());
        let _ = view(&app, theme::current());
        let _ = send_to(&mut app, send(Event::AskAll(Some(1))));
        assert!(hub(&app).ask.as_ref().is_some_and(|ask| ask.text.contains("Download 2 skills")));
        let _ = send_to(&mut app, send(Event::GetAll(Some(1))));
        assert_eq!(app.extra.downloads.as_ref().expect("downloads").all, 2);
        let _ = view(&app, theme::current());
    }

    #[test]
    fn a_skill_that_cannot_be_loaded_is_not_tried_forever() {
        let mut app = open();
        let _ = send_to(&mut app, send(Event::Look("a/b/skills/tidy".into())));
        let _ = commands(&mut app);
        let _ = ended(&mut app, false);
        assert!(commands(&mut app).is_empty());
        let _ = view(&app, theme::current());
        let _ = send_to(&mut app, send(Event::Look("a/b/skills/tidy".into())));
        assert_eq!(commands(&mut app).len(), 1, "again on a click");
    }

    #[test]
    fn names_are_written_for_people() {
        assert_eq!(nice_name("stitch::react-components"), "React components");
        assert_eq!(nice_name(""), "");
        let app = open();
        assert_eq!(hub(&app).find("me/x").map(|entry| entry.name.as_str()), Some("mine"));
        assert!(hub(&app).find("a/bc").is_none() && hub(&app).find("a/b/react").is_some());
    }
}
