//! Sorts the notes of a vault into categories such as Projects, Planning, Decisions and Skills,
//! by fixed rules. Nothing is moved for this. Also writes the index notes, one per category.
//! Shared by the app and the server for AI tools.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::vault_config::{self, VaultConfig, is_inside_any};
use crate::{frontmatter, presets, skills, templates, vault};

/// Notes that fit nowhere.
pub const OTHER: &str = "Other";
/// The folder with the index notes.
pub const INDEX_FOLDER: &str = "Categories";
/// First lines of an index note. The graph leaves its links out.
pub const INDEX_MARK: &str = "---\nbedrock: index\n";
/// The list is all below this line.
const LIST_START: &str = "\n## Notes\n";
/// Notes listed in one index note.
const MAX_LISTED: usize = 500;
/// Only the start of a note is read.
const HEAD_BYTES: u64 = 4096;
const MAX_DESCRIPTION: usize = 140;
/// Notes from other folders that are worth a new one.
const FEWEST_NEW: usize = 3;

const SKILLS: &str = "Skills";
const DAILY: &str = "Daily notes";

/// Name, folder in a new vault, and the words that lead to it.
const BUILT_IN: [(&str, &str, &[&str]); 6] = [
    ("Projects", "Projects", &["project", "projects"]),
    ("Planning", "Planning", &["planning", "plan", "plans", "roadmap", "roadmaps", "todo", "todos", "backlog"]),
    ("Decisions", "Decisions", &["decision", "decisions", "adr", "adrs"]),
    (SKILLS, skills::FOLDER, &["skill", "skills"]),
    ("Knowledge", "Knowledge", &["knowledge", "research", "learning", "reference", "references", "guide", "guides", "wiki"]),
    (DAILY, "daily", &["daily", "journal"]),
];

/// Files other programs or people look for at their place.
const STAYS: [&str; 16] = [
    "readme", "agents", "claude", "gemini", "license", "changelog", "requirements", "robots", "llms", "cmakelists", "home", "index",
    "welcome", "start", "bedrock", "todo",
];
/// A folder with one of these is a program or another vault, so nothing is taken out of it.
const PROJECT_FILES: [&str; 10] =
    [".git", ".obsidian", "package.json", "Cargo.toml", "pyproject.toml", "go.mod", "index.html", "default.project.json", "pubspec.yaml", "composer.json"];
/// First pages. Below the top, the notes of a folder with one belong together.
const FIRST_PAGES: [&str; 4] = ["readme", "start here", "index", "vault map"];
/// Vault path of the list of what was moved by itself.
const MOVED: &str = ".bedrock/organized.txt";
/// A larger text file is no note.
const MAX_TEXT: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub name: String,
    pub folder: String,
    pub words: Vec<String>,
    /// Made by the user.
    pub is_own: bool,
    /// Comes with the chosen presets.
    pub is_preset: bool,
    /// Notes may move there. Of the usual categories only a few are left when presets are chosen.
    pub is_wanted: bool,
}

impl Category {
    /// Not chosen and without notes, so there is nothing to show.
    pub fn is_hidden(&self, notes: usize) -> bool {
        !self.is_wanted && notes == 0
    }
}

/// What put a note into its category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Property,
    Folder,
    Name,
    /// A tag or the first heading.
    Words,
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// From the vault, with `/`.
    pub path: String,
    pub title: String,
    pub description: String,
    /// Place in the list of [`all`], or its length for [`OTHER`].
    pub category: usize,
    pub rule: Rule,
    /// The kind of a skill, such as `Design & UI`.
    pub group: String,
}

/// The folders of the chosen presets, each one once.
fn chosen(config: &VaultConfig) -> Vec<Category> {
    let mut chosen: Vec<Category> = Vec::new();
    for mut category in config.presets.iter().filter_map(|name| presets::find(name)).flat_map(|preset| preset.folders()) {
        let plurals: Vec<String> = category.words.iter().filter(|word| !word.ends_with('s')).map(|word| format!("{word}s")).collect();
        category.words.extend(plurals);
        match chosen.iter_mut().find(|known| known.name.eq_ignore_ascii_case(&category.name)) {
            Some(known) => known.words.append(&mut category.words),
            None => chosen.push(Category { is_own: false, is_preset: true, ..category }),
        }
    }
    chosen
}

/// The categories of a vault. Those of the user come first, also when words fit to several,
/// then those of the presets.
pub fn all(config: &VaultConfig) -> Vec<Category> {
    let own: Vec<Category> = config.categories.iter().filter_map(|line| parse(line)).collect();
    let mut chosen = chosen(config);
    let has_presets = !chosen.is_empty();
    chosen.retain(|category| own.iter().all(|other| !other.name.eq_ignore_ascii_case(&category.name)));
    let mut usual = Vec::new();
    for (name, folder, words) in BUILT_IN {
        let mut words: Vec<String> = words.iter().map(ToString::to_string).collect();
        let is_daily = name == DAILY;
        if is_daily {
            words.push(plain(&config.daily_folder));
        }
        let folder = if is_daily { config.daily_folder.clone() } else { folder.to_string() };
        let mut is_wanted = !has_presets || is_daily || name == SKILLS;
        if let Some(at) = chosen.iter().position(|category| category.name == name) {
            words.append(&mut chosen.remove(at).words);
            is_wanted = true;
        }
        usual.push(Category { name: name.to_string(), folder, words, is_own: false, is_preset: false, is_wanted });
    }
    own.into_iter().chain(chosen).chain(usual).collect()
}

/// A category as typed: `Recipes` or `Recipes: cooking, food`.
pub fn parse(typed: &str) -> Option<Category> {
    let (name, words) = typed.split_once(':').unwrap_or((typed, ""));
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let folder = vault_config::clean_folder(&name).filter(|folder| !folder.is_empty() && !folder.contains('/'))?;
    let words = [name.as_str()].into_iter().chain(words.split(',')).map(plain).filter(|word| !word.is_empty()).collect::<Vec<_>>();
    (!words.is_empty()).then_some(Category { name, folder, words, is_own: true, is_preset: false, is_wanted: true })
}

/// Lowercase words with one space between them.
fn plain(text: &str) -> String {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

/// The first category with a word in `text`.
fn named_in(categories: &[Category], text: &str) -> Option<usize> {
    let text = format!(" {} ", plain(text));
    categories.iter().position(|category| category.words.iter().any(|word| text.contains(&format!(" {word} "))))
}

/// The category a property names. `type` often says something else, like `reference` or
/// `migration-plan`, so there only the whole value counts.
fn named_by(categories: &[Category], key: &str, value: &str) -> Option<usize> {
    if key == "category" {
        return named_in(categories, value);
    }
    let value = plain(value);
    let is_vague = value.starts_with("reference");
    categories.iter().position(|category| !(is_vague && category.is_preset) && category.words.contains(&value))
}

/// The innermost folder that says the category, as the length of its path.
fn folder_of(categories: &[Category], path: &str) -> Option<(usize, usize)> {
    let mut rest = path;
    while let Some((folder, _)) = rest.rsplit_once('/') {
        let name = folder.rsplit('/').next().unwrap_or(folder);
        if let Some(category) = named_in(categories, name) {
            return Some((category, folder.len()));
        }
        rest = folder;
    }
    None
}

/// One line about a note.
pub fn about(path: &Path) -> String {
    let text = head(path);
    let (properties, body) = frontmatter::parse_frontmatter(&text);
    describe(properties.and_then(|properties| properties.get_property("description")), &body)
}

/// Whether a folder is a program or another vault.
pub fn is_project(folder: &Path) -> bool {
    PROJECT_FILES.iter().any(|name| folder.join(name).exists())
}

fn head(path: &Path) -> String {
    let mut bytes = Vec::new();
    let _ = std::fs::File::open(path).and_then(|file| file.take(HEAD_BYTES).read_to_end(&mut bytes));
    let text = String::from_utf8_lossy(&bytes);
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

/// The property `description`, or the first line of text.
fn describe(description: Option<String>, body: &str) -> String {
    let is_text = |line: &&str| line.chars().next().is_some_and(|c| c.is_alphanumeric() || matches!(c, '*' | '_' | '"' | '['));
    let text = description.unwrap_or_else(|| body.lines().map(str::trim).find(is_text).unwrap_or_default().to_string());
    // Links and formatting would mean something else in the list.
    let text: String = text.chars().filter(|c| !matches!(c, '[' | ']' | '*' | '`' | '<' | '>' | '\u{fffd}')).collect();
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= MAX_DESCRIPTION {
        return words;
    }
    let short: String = words.chars().take(MAX_DESCRIPTION).collect();
    format!("{}…", short.trim_end())
}

pub fn is_index(content: &str) -> bool {
    content.starts_with(INDEX_MARK) || content.starts_with("---\r\nbedrock: index\r\n")
}

/// Sorts all notes. Index notes and the inner files of skills are left out.
pub fn sort(vault_root: &Path, notes: &[PathBuf], config: &VaultConfig) -> Vec<Entry> {
    let categories = all(config);
    let built_in = |name: &str| categories.iter().position(|category| category.name == name && !category.is_own && !category.is_preset);
    let (of_skills, daily) = (built_in(SKILLS), built_in(DAILY));
    let (projects, planning, decisions) = (built_in("Projects"), built_in("Planning"), built_in("Decisions"));
    let skill_folders: Vec<String> = notes
        .iter()
        .filter(|note| note.file_name().is_some_and(|name| name == skills::FILE))
        .filter_map(|note| Some(format!("{}/", vault_config::relative(vault_root, note.parent()?))))
        .collect();
    let mut entries = Vec::new();
    for note in notes {
        let path = vault_config::relative(vault_root, note);
        let is_skill = path.ends_with("/SKILL.md");
        if !is_skill && skill_folders.iter().any(|folder| path.starts_with(folder.as_str())) {
            continue;
        }
        let text = head(note);
        if is_index(&text) {
            continue;
        }
        let (properties, body) = frontmatter::parse_frontmatter(&text);
        let get = |key: &str| {
            let value = properties.as_ref()?.get_property(key)?;
            (!value.trim().is_empty()).then_some(value)
        };
        let stem = note.file_stem().unwrap_or_default().to_string_lossy();
        let folder = || folder_of(&categories, &path).map(|(category, _)| category);
        let by_name = || if templates::is_valid_date(&stem) { daily } else { named_in(&categories, &stem) };
        let by_property = || ["category", "type"].iter().find_map(|key| named_by(&categories, key, &get(key)?));
        let (category, rule) = if is_skill {
            (of_skills, Rule::Folder)
        } else {
            let (folder, name) = (folder(), by_name());
            // A plan or a decision is one inside of a project folder, too.
            let is_wanted = |at: usize| categories[at].is_wanted;
            // The folder has the name of a category that was not chosen.
            let is_left_out = folder.is_some_and(|folder| !is_wanted(folder));
            let is_exact = is_left_out && name.is_some_and(is_wanted) || folder.is_some() && folder == projects && name.is_some_and(|name| categories[name].is_own || categories[name].is_preset || Some(name) == planning || Some(name) == decisions);
            let by_words = || {
                let tags = properties.as_ref().map(|properties| properties.tags().join(" ")).unwrap_or_default();
                let heading = body.lines().find_map(|line| line.strip_prefix("# ")).unwrap_or_default();
                named_in(&categories, &tags).or_else(|| named_in(&categories, heading))
            };
            match (by_property(), folder, name) {
                (Some(found), ..) => (Some(found), Rule::Property),
                (None, _, Some(name)) if is_exact => (Some(name), Rule::Name),
                (None, Some(folder), _) => match by_words().filter(|found| is_left_out && is_wanted(*found)) {
                    Some(found) => (Some(found), Rule::Words),
                    None => (Some(folder), Rule::Folder),
                },
                (None, None, Some(name)) => (Some(name), Rule::Name),
                (None, None, None) => by_words().map_or((None, Rule::Nothing), |found| (Some(found), Rule::Words)),
            }
        };
        let (title, group) = if is_skill {
            let parts: Vec<&str> = path.split('/').collect();
            let kind = parts.len().checked_sub(3).filter(|at| *at > 0).map_or("", |at| parts[at]);
            let label = skills::CATEGORIES.iter().find(|(id, _)| *id == kind).map_or(kind, |(_, label)| label);
            (get("name").unwrap_or_else(|| parts[parts.len() - 2].to_string()), label.to_string())
        } else {
            (stem.into_owned(), String::new())
        };
        entries.push(Entry {
            path,
            title,
            description: describe(get("description"), &body),
            category: category.unwrap_or(categories.len()),
            rule,
            group,
        });
    }
    entries.sort_by_cached_key(|entry| (entry.category, entry.group.to_lowercase(), entry.title.to_lowercase(), entry.path.clone()));
    entries
}

/// Whether a folder has the name of a category, like `01-Shopping` for the word shopping.
fn is_named(category: &Category, folder: &str) -> bool {
    let name = plain(folder.rsplit('/').next().unwrap_or(folder));
    let name = name.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start();
    category.words.iter().any(|word| word == name)
}

/// Where new notes of a category go: the folder most of its notes are in, or its own one. The
/// words of presets are common ones, so there only a folder with that very name counts. A
/// folder deep inside belongs to something else.
pub fn folder_for(categories: &[Category], entries: &[Entry], category: usize) -> String {
    let Some(wanted) = categories.get(category) else {
        return String::new();
    };
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for entry in entries.iter().filter(|entry| entry.category == category && entry.rule == Rule::Folder) {
        if let Some((_, end)) = folder_of(categories, &entry.path).filter(|(_, end)| entry.path[..*end].matches('/').count() < 2 && (!wanted.is_preset || is_named(wanted, &entry.path[..*end]))) {
            *counts.entry(&entry.path[..end]).or_default() += 1;
        }
    }
    let most = counts.into_iter().max_by_key(|(folder, count)| (*count, std::cmp::Reverse(folder.len())));
    most.map_or_else(|| wanted.folder.clone(), |(folder, _)| folder.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub from: String,
    pub to: String,
}

/// Whether a note is part of something that stays together, by the folders it is in.
fn is_together(vault_root: &Path, first_pages: &HashSet<&str>, known: &mut HashMap<String, bool>, path: &str) -> bool {
    path.match_indices('/').any(|(end, _)| {
        let folder = &path[..end];
        if folder.contains('/') && first_pages.contains(folder) {
            return true;
        }
        if let Some(is_project) = known.get(folder) {
            return *is_project;
        }
        let is_project = is_project(&vault_root.join(folder));
        known.insert(folder.to_string(), is_project);
        is_project
    })
}

/// Notes with a known category that are in no folder of a chosen category, and where they
/// could go. Programs and folders with a first page stay as they are.
pub fn tidy(vault_root: &Path, config: &VaultConfig, entries: &[Entry]) -> Vec<Move> {
    let categories = all(config);
    let wanted: Vec<Category> = categories.iter().filter(|category| category.is_wanted).cloned().collect();
    let first_pages: HashSet<&str> =
        entries.iter().filter(|entry| FIRST_PAGES.contains(&plain(&entry.title).as_str())).filter_map(|entry| Some(entry.path.rsplit_once('/')?.0)).collect();
    let mut known = HashMap::new();
    let mut folders: HashMap<usize, String> = HashMap::new();
    let mut moves: Vec<Move> = Vec::new();
    let mut taken = HashSet::new();
    for entry in entries.iter().filter(|entry| matches!(entry.rule, Rule::Property | Rule::Name | Rule::Words)) {
        let name = entry.path.rsplit('/').next().unwrap_or(&entry.path);
        // Outside of a folder hidden from AI tools, a note would be open to them.
        let is_hidden = is_inside_any(&entry.path, &config.ai_blocked);
        let is_wanted = categories.get(entry.category).is_some_and(|category| category.is_wanted);
        let stays = STAYS.contains(&entry.title.to_lowercase().as_str()) || FIRST_PAGES.contains(&plain(&entry.title).as_str());
        if is_hidden || !is_wanted || stays || folder_of(&wanted, &entry.path).is_some() || is_together(vault_root, &first_pages, &mut known, &entry.path) {
            continue;
        }
        let folder = folders.entry(entry.category).or_insert_with(|| folder_for(&categories, entries, entry.category));
        let to = format!("{folder}/{name}");
        let is_free = !vault_root.join(&to).exists() && !is_inside_any(&to, &config.excluded) && taken.insert(to.to_lowercase());
        if is_free {
            moves.push(Move { from: entry.path.clone(), to });
        }
    }
    // A new folder for one or two notes that had a place is no help.
    let mut counts: HashMap<String, usize> = HashMap::new();
    let folder = |step: &Move| step.to.rsplit_once('/').map_or(String::new(), |(folder, _)| folder.to_string());
    moves.iter().for_each(|step| *counts.entry(folder(step)).or_default() += 1);
    moves.retain(|step| is_loose(&step.from) || counts[&folder(step)] >= FEWEST_NEW || vault_root.join(folder(step)).is_dir());
    moves
}

/// Folders without any file, from the vault, with `/`. Of folders in each other only the
/// outermost is named. Programs, hidden folders and those closed to AI tools are left alone.
pub fn empty_folders(vault_root: &Path, config: &VaultConfig) -> Vec<String> {
    fn look(vault_root: &Path, folder: &Path, config: &VaultConfig, found: &mut Vec<String>) -> bool {
        let Ok(items) = std::fs::read_dir(folder) else {
            return false;
        };
        let path = vault_config::relative(vault_root, folder);
        let is_top = folder == vault_root;
        if !is_top && (is_inside_any(&path, &config.ai_blocked) || is_inside_any(&path, &config.excluded)) {
            return false;
        }
        let before = found.len();
        let mut is_empty = true;
        for item in items {
            let Ok(item) = item else {
                is_empty = false;
                continue;
            };
            if !is_top && PROJECT_FILES.iter().any(|name| item.file_name() == *name) {
                found.truncate(before);
                return false;
            }
            // A link to a folder elsewhere is no folder here.
            let is_folder = item.file_type().is_ok_and(|kind| kind.is_dir()) && !item.file_name().to_string_lossy().starts_with('.');
            is_empty &= is_folder && look(vault_root, &item.path(), config, found);
        }
        if is_empty && !is_top {
            found.truncate(before);
            found.push(path);
        }
        is_empty
    }
    let mut found = Vec::new();
    look(vault_root, vault_root, config, &mut found);
    found.sort_by_key(|folder| folder.to_lowercase());
    found
}

/// Takes a folder away with the folders in it. Fails when there is any file.
pub fn remove_empty(folder: &Path) -> io::Result<()> {
    for item in std::fs::read_dir(folder)? {
        let item = item?;
        if !item.file_type()?.is_dir() {
            return Err(io::Error::new(io::ErrorKind::DirectoryNotEmpty, "it is not empty anymore"));
        }
        remove_empty(&item.path())?;
    }
    std::fs::remove_dir(folder)
}

/// Takes away the folders a note left, up to the first with something in it.
pub fn remove_left(vault_root: &Path, path: &str) -> Vec<String> {
    let mut gone = Vec::new();
    let mut rest = path;
    while let Some((folder, _)) = rest.rsplit_once('/') {
        // Fails for a folder with something in it, and that is good.
        if std::fs::remove_dir(vault_root.join(folder)).is_err() {
            break;
        }
        gone.push(folder.to_string());
        rest = folder;
    }
    gone
}

/// Whether a file lies in the vault itself, not in a folder.
pub fn is_loose(path: &str) -> bool {
    !path.contains('/')
}

fn is_text_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("txt"))
}

/// Loose text files that could be notes, and where they would go. Those without a clear
/// category become a note where they are. A text in an old encoding is left alone.
pub fn tidy_texts(vault_root: &Path, config: &VaultConfig, notes: &[Entry], files: &[PathBuf]) -> Vec<Move> {
    let is_readable = |file: &Path| {
        file.metadata().is_ok_and(|file| file.len() <= MAX_TEXT) && std::fs::read(file).is_ok_and(|data| std::str::from_utf8(&data).is_ok_and(|text| !text.contains('\0')))
    };
    let texts: Vec<PathBuf> = files.iter().filter(|file| is_text_file(file) && file.parent() == Some(vault_root)).cloned().collect();
    let categories = all(config);
    let mut moves: Vec<Move> = Vec::new();
    for entry in sort(vault_root, &texts, config) {
        let name = entry.path.rsplit_once('.').map_or(entry.path.as_str(), |(name, _)| name);
        if STAYS.contains(&entry.title.to_lowercase().as_str()) || !is_readable(&vault_root.join(&entry.path)) {
            continue;
        }
        let is_wanted = categories.get(entry.category).is_some_and(|category| category.is_wanted);
        let folder = if is_wanted { folder_for(&categories, notes, entry.category) } else { String::new() };
        let to = if folder.is_empty() { format!("{name}.md") } else { format!("{folder}/{name}.md") };
        if !vault_root.join(&to).exists() && !is_inside_any(&to, &config.excluded) {
            moves.push(Move { from: entry.path.clone(), to });
        }
    }
    moves
}

/// What may be moved without asking: loose notes and text files with a clear category. What was
/// moved once and is back stays, because somebody wanted it there.
pub fn automatic(vault_root: &Path, config: &VaultConfig, entries: &[Entry], files: &[PathBuf]) -> Vec<Move> {
    let log = std::fs::read_to_string(vault_root.join(MOVED)).unwrap_or_default();
    let known: HashSet<&str> = log.lines().filter_map(|line| line.split('\t').nth(1)).collect();
    let mut moves = tidy(vault_root, config, entries);
    moves.extend(tidy_texts(vault_root, config, entries, files));
    moves.retain(|step| is_loose(&step.from) && !is_loose(&step.to) && !known.contains(step.from.as_str()));
    moves.retain(|step| !crate::starter::is_starter(&step.from));
    moves
}

/// Remembers a move that nobody asked for.
pub fn log_move(vault_root: &Path, step: &Move) -> io::Result<()> {
    use std::io::Write;
    let path = vault_root.join(MOVED);
    std::fs::create_dir_all(path.parent().unwrap_or(vault_root))?;
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs());
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{time}\t{}\t{}", step.from, step.to)
}

/// The vault path of the index note of a category.
pub fn index_path(name: &str) -> String {
    format!("{INDEX_FOLDER}/{name} index.md")
}

fn list(entries: &[&Entry]) -> String {
    let mut out = String::new();
    let mut group = "";
    for entry in entries.iter().take(MAX_LISTED) {
        if entry.group != group {
            group = &entry.group;
            out.push_str(&format!("\n### {group}\n\n"));
        }
        let target = entry.path.strip_suffix(".md").unwrap_or(&entry.path);
        let is_plain = |text: &str| !text.contains(['[', ']', '|', '#', '^']);
        let title: String = entry.title.chars().filter(|c| !matches!(c, '[' | ']' | '|')).collect();
        out.push_str(&if is_plain(target) { format!("- [[{target}|{title}]]") } else { format!("- {title}") });
        if !entry.description.is_empty() {
            out.push_str(&format!(" – {}", entry.description));
        }
        out.push('\n');
    }
    if entries.len() > MAX_LISTED {
        out.push_str(&format!("\n{} more are under Categories in the sidebar.\n", entries.len() - MAX_LISTED));
    }
    out
}

/// Writes the index notes whose list changed and returns their paths. What the user wrote
/// above the list stays. A note without the marks is never touched, and neither is `busy`.
pub fn write_indexes(vault_root: &Path, config: &VaultConfig, entries: &[Entry], busy: Option<&Path>) -> io::Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for (at, category) in all(config).iter().enumerate() {
        // AI tools read these notes, so nothing hidden from them may be in there.
        let shown: Vec<&Entry> =
            entries.iter().filter(|entry| entry.category == at && !is_inside_any(&entry.path, &config.ai_blocked)).collect();
        let path: PathBuf = vault_root.join(index_path(&category.name)).components().collect();
        if busy == Some(path.as_path()) {
            continue;
        }
        let list = format!("{LIST_START}\n{}\n", list(&shown).trim());
        let old = match vault::read_note(&path) {
            Ok(old) => Some(old),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let new = match &old {
            None if shown.is_empty() => continue,
            None => format!(
                "{INDEX_MARK}tags: [index]\n---\n# {} index\n\nBedRock keeps the list below up to date. What you write above it stays.\n{list}",
                category.name
            ),
            Some(old) => {
                let text = old.replace("\r\n", "\n");
                match text.find(LIST_START).filter(|_| is_index(old)) {
                    Some(start) => vault::keep_line_endings(old, &format!("{}{list}", &text[..start])),
                    None => continue,
                }
            }
        };
        if old.as_ref() != Some(&new) {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            vault::write_note(&path, &new)?;
            written.push(path);
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut notes = Vec::new();
        for (path, text) in files {
            let path: PathBuf = dir.path().join(path).components().collect();
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(&path, text).expect("write");
            notes.push(path);
        }
        (dir, notes)
    }

    #[test]
    fn presets_bring_only_their_own_folders() {
        let (dir, notes) = vault_with(&[
            ("Tomato recipes.md", "x"), ("Launch plan.md", "x"), ("App/01-Shopping/List.md", "x"), ("Groceries June.md", "x"), ("Travel/Flights.md", "x"), ("Old/Hotel photos/A.md", "x"),
        ]);
        let cook = VaultConfig { presets: vec!["Cook".into(), "Traveler".into()], ..VaultConfig::default() };
        let entries = sort(dir.path(), &notes, &cook);
        let moves: Vec<(String, String)> = tidy(dir.path(), &cook, &entries).into_iter().map(|step| (step.from, step.to)).collect();
        let is_move = |from: &str, to: &str| moves.contains(&(from.to_string(), to.to_string()));
        assert!(is_move("Tomato recipes.md", "Recipes/Tomato recipes.md") && is_move("Groceries June.md", "App/01-Shopping/Groceries June.md"), "{moves:?}");
        assert!(moves.iter().all(|(from, _)| from != "Launch plan.md"), "nobody wants a folder for plans");

        // The same name as a usual category is that category.
        let engineer = VaultConfig { presets: vec!["Software engineer".into()], ..VaultConfig::default() };
        let names: Vec<String> = all(&engineer).into_iter().filter(|category| category.is_wanted).map(|category| category.name).collect();
        assert!(!dir.path().join("Recipes").exists(), "a folder comes with its first note");
        assert_eq!(names, ["Architecture", "Bugs", "Code notes", "Tasks", "Releases", "Projects", "Skills", "Daily notes"]);
    }

    #[test]
    fn folders_that_were_not_chosen_are_emptied_but_programs_stay_together() {
        let (dir, notes) = vault_with(&[
            ("Old/Knowledge/Exam in May.md", "x"),
            ("Old/Knowledge/Rust.md", "---\ntags: [homework]\n---\n"),
            ("Old/Knowledge/Facts.md", "x"),
            ("Old/INBOX.md", "---\ntype: reference\n---\n"),
            ("Old/MOVE.md", "---\ntype: migration-plan\n---\n"),
            ("Pack/Team/README.md", "x"), ("Pack/Team/deep/Exam guide.md", "x"),
            ("app/package.json", "{}"), ("app/docs/Exam notes.md", "x"),
            ("Exams/Mine.md", "x"), ("Homework/Mine.md", "x"), ("Old/Knowledge/Essay one.md", "x"),
        ]);
        let notes: Vec<PathBuf> = notes.into_iter().filter(|note| note.extension().is_some_and(|kind| kind == "md")).collect();
        let config = VaultConfig { presets: vec!["Student".into(), "Designer".into()], ..VaultConfig::default() };
        let moves = tidy(dir.path(), &config, &sort(dir.path(), &notes, &config));
        let mut moves: Vec<_> = moves.iter().map(|step| (step.from.as_str(), step.to.as_str())).collect();
        moves.sort_unstable();
        assert_eq!(moves, [("Old/Knowledge/Exam in May.md", "Exams/Exam in May.md"), ("Old/Knowledge/Rust.md", "Homework/Rust.md")]);
    }

    #[test]
    fn only_folders_without_files_are_empty() {
        let (dir, _) = vault_with(&[("Kept/a.md", "x"), ("app/package.json", "{}"), ("Hidden/.keep", "x"), ("Left/Deep/b.md", "x")]);
        for folder in ["Kept/Gone", "Old/One/Two", "Old/Three", "app/src", "Secret/In", ".tool/x"] {
            std::fs::create_dir_all(dir.path().join(folder)).expect("folder");
        }
        let config = VaultConfig { ai_blocked: vec!["Secret".into()], ..VaultConfig::default() };
        assert_eq!(empty_folders(dir.path(), &config), ["Kept/Gone", "Old"]);
        remove_empty(&dir.path().join("Old")).expect("removed");
        assert!(!dir.path().join("Old").exists() && remove_empty(&dir.path().join("Left")).is_err());
        assert!(dir.path().join("Left/Deep/b.md").is_file());
        std::fs::remove_file(dir.path().join("Left/Deep/b.md")).expect("file");
        assert_eq!(remove_left(dir.path(), "Left/Deep/b.md"), ["Left/Deep", "Left"]);
    }

    /// Shows what would happen to the notes in `BEDROCK_TRY`. Changes nothing.
    #[test]
    #[ignore = "needs a vault"]
    fn moves_of_a_vault() {
        let Ok(root) = std::env::var("BEDROCK_TRY") else { return };
        let root = Path::new(&root);
        let config = VaultConfig::load(root).expect("config");
        let notes = vault::scan_vault(root).expect("notes");
        for step in tidy(root, &config, &sort(root, &notes, &config)) {
            println!("{} -> {}", step.from, step.to);
        }
        println!("EMPTY {:?}", empty_folders(root, &config));
    }

    const FILES: [(&str, &str); 12] = [
        ("01-PROJECTS/Shop/Launch plan.md", "# Launch\n\nHow we **launch**.\n"),
        ("Notes/Use Rust.md", "---\ntype: decision\n---\n# Rust\n"),
        ("Roadmap 2027.md", "First, second"),
        ("Planet facts.md", "Not a plan"),
        ("2026-12-22.md", "x"),
        ("02-BRAIN/Decisions/Neon.md", "Neon it is"),
        ("skills/design-ui/colors/SKILL.md", "---\nname: colors\ndescription: Picks colors\n---\n"),
        ("skills/design-ui/colors/references/plan.md", "inner"),
        ("Secret/Decision A.md", "hidden"),
        ("Soup.md", "---\r\ncategory: cooking\r\n---\r\nHot\r\n"),
        ("01-PROJECTS/Shop/Shop.md", "x"),
        ("AGENTS.md", "---\ntype: reference\n---\n"),
    ];

    #[test]
    fn notes_are_sorted_by_property_folder_and_name() {
        let (dir, notes) = vault_with(&FILES);
        let config = VaultConfig { categories: vec!["Recipes: cooking, food".into()], ..VaultConfig::default() };
        let categories = all(&config);
        let entries = sort(dir.path(), &notes, &config);
        let of = |path: &str| {
            let entry = entries.iter().find(|entry| entry.path == path)?;
            Some((categories.get(entry.category).map_or(OTHER, |category| category.name.as_str()), entry.rule))
        };
        assert_eq!(of("01-PROJECTS/Shop/Launch plan.md"), Some(("Planning", Rule::Name)));
        assert_eq!(of("01-PROJECTS/Shop/Shop.md"), Some(("Projects", Rule::Folder)));
        assert_eq!(of("Notes/Use Rust.md"), Some(("Decisions", Rule::Property)));
        assert_eq!(of("Roadmap 2027.md"), Some(("Planning", Rule::Name)));
        assert_eq!(of("Planet facts.md"), Some((OTHER, Rule::Nothing)));
        assert_eq!(of("2026-12-22.md"), Some((DAILY, Rule::Name)));
        assert_eq!(of("Soup.md"), Some(("Recipes", Rule::Property)));
        assert_eq!(of("skills/design-ui/colors/references/plan.md"), None);
        let skill = entries.iter().find(|entry| entry.title == "colors").expect("skill");
        assert_eq!((skill.group.as_str(), skill.description.as_str()), ("Design & UI", "Picks colors"));
        assert_eq!(entries.iter().find(|e| e.title == "Launch plan").expect("plan").description, "How we launch.");

        let moves = tidy(dir.path(), &config, &entries);
        let moves: Vec<_> = moves.iter().map(|m| (m.from.as_str(), m.to.as_str())).collect();
        assert_eq!(
            moves,
            [
                ("Soup.md", "Recipes/Soup.md"),
                ("Roadmap 2027.md", "Planning/Roadmap 2027.md"),
                ("Secret/Decision A.md", "02-BRAIN/Decisions/Decision A.md"),
                ("Notes/Use Rust.md", "02-BRAIN/Decisions/Use Rust.md"),
                ("2026-12-22.md", "daily/2026-12-22.md"),
            ]
        );
    }

    #[test]
    fn index_notes_keep_the_text_of_the_user() {
        let (dir, mut notes) = vault_with(&FILES);
        let config = VaultConfig { ai_blocked: vec!["Secret".into()], ..VaultConfig::default() };
        let write = |notes: &[PathBuf]| {
            write_indexes(dir.path(), &config, &sort(dir.path(), notes, &config), None).expect("written")
        };
        assert_eq!(write(&notes).len(), 6);
        let path: PathBuf = dir.path().join(index_path("Decisions")).components().collect();
        let text = std::fs::read_to_string(&path).expect("index");
        assert!(text.contains("- [[02-BRAIN/Decisions/Neon|Neon]] – Neon it is"), "{text}");
        assert!(!text.contains("Decision A"), "hidden from AI tools");
        let skills = std::fs::read_to_string(dir.path().join(index_path(SKILLS))).expect("index");
        assert!(skills.contains("### Design & UI\n\n- [[skills/design-ui/colors/SKILL|colors]] – Picks colors"), "{skills}");
        assert!(crate::graph::extract_wikilinks(&text).is_empty(), "not a hub in the graph");

        notes.push(path.clone());
        assert!(write(&notes).is_empty(), "nothing changed");
        std::fs::write(&path, text.replace("\n## Notes\n", "\nMine\n\n## Notes\n")).expect("write");
        notes.retain(|note| !note.ends_with("Neon.md"));
        assert_eq!(write(&notes), [path.clone()]);
        let text = std::fs::read_to_string(&path).expect("index");
        assert!(text.contains("\nMine\n\n## Notes\n\n- ") && !text.contains("Neon") && text.contains("Use Rust"));
        // A note of the user with this name.
        std::fs::write(&path, "# Mine\n").expect("write");
        assert!(write(&notes).is_empty());
    }

    #[test]
    fn typed_categories_are_checked() {
        assert_eq!(parse(" My  Recipes : Food, ").map(|c| (c.name, c.words)), Some(("My Recipes".into(), vec!["my recipes".into(), "food".into()])));
        for bad in ["", " : x", "a/b", "..", "<x>"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
