//! Reads skills from public repositories on GitHub, always from one exact commit.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use bedrock::skills;
use bedrock::vault::write_safely;
use serde::{Deserialize, Serialize};

use crate::accounts::{Accounts, Kind, address};
use crate::crypto::Secret;
use crate::github::{self, check_name};
use crate::http::{Http, escape_path};
use crate::remote::Result;
use crate::{events, time};

const RAW: &str = "https://raw.githubusercontent.com";
const MOST_FILES: usize = 400;
const MOST_FILE_BYTES: u64 = 5 * 1024 * 1024;
const MOST_BYTES: u64 = 30 * 1024 * 1024;
/// How long the newest commit of a repository is taken as known.
const FRESH: i64 = 3600;
/// Start of the problem when the limit of GitHub is reached.
pub const NO_MORE: &str = "GitHub allows no more requests";
const LINK: &str = "120000";

/// A folder in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// `owner/repository`
    pub repo: String,
    /// The folder, or nothing for the whole repository.
    pub path: String,
    /// A commit or a branch. Nothing is the newest version.
    pub at: String,
}

impl Place {
    /// Reads `owner/repository/folder` or an address on github.com.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        let rest = ["https://github.com/", "http://github.com/", "https://www.github.com/", "github.com/"];
        let rest = rest.iter().find_map(|start| text.strip_prefix(start)).unwrap_or(text);
        if rest.contains("://") {
            return Err("only repositories on github.com are supported".to_string());
        }
        let rest = rest.split(['?', '#']).next().unwrap_or_default().trim_matches('/');
        let mut parts = rest.split('/');
        let mut next = || parts.next().unwrap_or_default();
        let (owner, name) = (next(), next().trim_end_matches(".git"));
        let repo = format!("{owner}/{name}");
        check_name(&repo).map_err(|_| "write it like owner/repository or as an address on github.com".to_string())?;
        let mut parts: Vec<&str> = parts.collect();
        let mut at = String::new();
        if matches!(parts.first(), Some(&"tree" | &"blob")) && parts.len() > 1 && text.contains("github.com/") {
            at = parts[1].to_string();
            parts.drain(..2);
        }
        if parts.last() == Some(&skills::FILE) {
            parts.pop();
        }
        let path = parts.join("/");
        if !path.is_empty() && super::scan::wrong_path(&path).is_some() || !is_reference(&at) {
            return Err("this is not a folder in a repository".to_string());
        }
        Ok(Self { repo, path, at })
    }

    /// The same place at a commit, unless that is empty.
    pub fn at(self, commit: &str) -> Self {
        if commit.is_empty() { self } else { Self { at: commit.to_string(), ..self } }
    }

    pub fn id(&self) -> String {
        if self.path.is_empty() { self.repo.clone() } else { format!("{}/{}", self.repo, self.path) }
    }

    pub fn name(&self) -> &str {
        let whole = if self.path.is_empty() { &self.repo } else { &self.path };
        whole.rsplit('/').next().unwrap_or(whole)
    }

    pub fn url(&self, commit: &str) -> String {
        format!("https://github.com/{}/tree/{commit}/{}", self.repo, escape_path(&self.path)).trim_end_matches('/').to_string()
    }
}

/// A branch without slashes or a commit. It becomes part of an address.
fn is_reference(text: &str) -> bool {
    text.len() < 100 && !text.contains("..") && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub struct Skill {
    pub place: Place,
    pub commit: String,
    pub tree: String,
    pub license: String,
    pub files: Vec<(String, Vec<u8>)>,
    /// Links and other things that are not files.
    pub left_out: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Item {
    path: String,
    #[serde(default)]
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    #[serde(default)]
    size: u64,
}

/// All files of a repository at a commit.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Listing {
    commit: String,
    /// When this was the newest commit.
    time: i64,
    items: Vec<Item>,
}

impl Listing {
    fn folder(&self, path: &str) -> Vec<(&str, &Item)> {
        let start = if path.is_empty() { String::new() } else { format!("{path}/") };
        self.items.iter().filter(|item| item.kind != "tree").filter_map(|item| Some((item.path.strip_prefix(&start)?, item))).collect()
    }

    /// The id of a folder's content.
    fn tree(&self, path: &str) -> Option<String> {
        if !path.is_empty() {
            return self.items.iter().find(|item| item.kind == "tree" && item.path == path).map(|item| item.sha.clone());
        }
        let all: String = self.items.iter().filter(|item| item.kind != "tree").map(|item| format!("{} {}\n", item.path, item.sha)).collect();
        Some(super::hash(all.as_bytes()))
    }
}

pub struct Source {
    http: Http,
    /// Of a signed-in GitHub account. It raises the number of allowed requests.
    token: Option<Secret>,
    /// Where the lists of files are kept.
    cache: Option<PathBuf>,
}

/// Folder for things that can be downloaded again.
pub fn cache_folder() -> Option<PathBuf> {
    match std::env::var_os("BEDROCK_CLOUD_HOME").filter(|home| !home.is_empty()) {
        Some(home) => Some(PathBuf::from(home)),
        None => Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("BedRock")),
    }
}

impl Source {
    pub fn new(accounts: &mut Accounts) -> Self {
        let account = accounts.list.iter().find(|account| account.kind == Kind::GitHub).map(|account| account.id.clone());
        let token = account.and_then(|id| accounts.token(&id).ok()).filter(|token| !token.is_empty());
        Self { http: Http::default(), token, cache: cache_folder().map(|folder| folder.join("skills-cache")) }
    }

    /// Without an account GitHub allows 60 requests per hour.
    pub fn has_account(&self) -> bool {
        self.token.is_some()
    }

    fn ask(&self, path: &str, accept: &str) -> Result<crate::http::Answer> {
        let url = format!("{}{path}", address(github::API));
        let plain = [("Accept", accept), ("X-GitHub-Api-Version", "2022-11-28")];
        let mut answer = None;
        if let Some(token) = &self.token {
            let login = format!("Bearer {}", token.expose());
            let answered = self.http.send("GET", &url, &[&plain[..], &[("Authorization", login.as_str())]].concat(), None)?;
            // Some organizations refuse tokens for what everybody may read.
            if !matches!(answered.status, 401 | 403 | 404) {
                answer = Some(answered);
            }
        }
        let answer = match answer {
            Some(answer) => answer,
            None => self.http.send("GET", &url, &plain, None)?,
        };
        if answer.is_ok() {
            return Ok(answer);
        }
        let number = |name: &str| answer.header(name).and_then(|value| value.parse::<i64>().ok());
        Err(match answer.status {
            403 | 429 if number("x-ratelimit-remaining") == Some(0) || number("retry-after").is_some() => {
                let wait = number("x-ratelimit-reset").map(|reset| reset - time::now()).or(number("retry-after")).unwrap_or(3600);
                let more = if self.token.is_some() { "" } else { ". With a GitHub account in the settings you get more" };
                format!("{NO_MORE} for {} minutes{more}", (wait.max(1) as u64).div_ceil(60))
            }
            404 | 409 | 422 => "GitHub has no such public repository or version".to_string(),
            _ => format!("GitHub: {}", answer.problem()),
        })
    }

    fn listing(&self, place: &Place) -> Result<Listing> {
        let file = self.cache.as_ref().map(|folder| folder.join(format!("{}.json", place.repo.to_lowercase().replace('/', "~"))));
        let known: Option<Listing> = file.as_ref().and_then(|file| serde_json::from_slice(&fs::read(file).ok()?).ok());
        if let Some(known) = known.as_ref().filter(|known| {
            if place.at.is_empty() { (0..FRESH).contains(&(time::now() - known.time)) } else { known.commit == place.at }
        }) {
            return Ok(known.clone());
        }
        let commit = if is_commit(&place.at) {
            place.at.clone()
        } else {
            let at = if place.at.is_empty() { "HEAD" } else { &place.at };
            let answer = self.ask(&format!("/repos/{}/commits/{at}", place.repo), "application/vnd.github.sha")?;
            String::from_utf8_lossy(&answer.body).trim().to_string()
        };
        if !is_commit(&commit) {
            return Err("GitHub gave no commit".to_string());
        }
        let items = match known.filter(|known| known.commit == commit) {
            Some(known) => known.items,
            None => {
                let answer = self.ask(&format!("/repos/{}/git/trees/{commit}?recursive=1", place.repo), "application/vnd.github+json")?.json();
                if answer["truncated"] == true {
                    return Err("this repository has too many files".to_string());
                }
                serde_json::from_value(answer["tree"].clone()).map_err(|_| "GitHub gave no list of files".to_string())?
            }
        };
        let listing = Listing { commit, time: time::now(), items };
        // Only the newest version is kept. Without a cache it is just slower.
        if place.at.is_empty()
            && let Some(file) = file
            && let Some(folder) = file.parent()
            && fs::create_dir_all(folder).is_ok()
            && let Ok(data) = serde_json::to_vec(&listing)
        {
            let _ = write_safely(&file, &data);
        }
        Ok(listing)
    }

    fn file(&self, repo: &str, commit: &str, path: &str) -> Result<Vec<u8>> {
        let url = format!("{}/{repo}/{commit}/{}", address(RAW), escape_path(path));
        let answer = self.http.send("GET", &url, &[], None)?;
        if answer.is_ok() { Ok(answer.body) } else { Err(format!("{path} could not be loaded: {}", answer.problem())) }
    }

    /// Loads several files at the same time, in the same order.
    pub fn files(&self, repo: &str, commit: &str, paths: &[String]) -> Result<Vec<Vec<u8>>> {
        let waiting = Mutex::new(paths.iter().enumerate());
        let done = Mutex::new(BTreeMap::new());
        let problem = Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..paths.len().min(8) {
                scope.spawn(|| {
                    loop {
                        let next = waiting.lock().unwrap_or_else(|lock| lock.into_inner()).next();
                        let Some((i, path)) = next else { return };
                        if problem.lock().unwrap_or_else(|lock| lock.into_inner()).is_some() {
                            return;
                        }
                        match self.file(repo, commit, path) {
                            Ok(data) => {
                                let mut done = done.lock().unwrap_or_else(|lock| lock.into_inner());
                                done.insert(i, data);
                                if paths.len() > 8 {
                                    events::progress("Loading files", done.len(), paths.len());
                                }
                            }
                            Err(err) => *problem.lock().unwrap_or_else(|lock| lock.into_inner()) = Some(err),
                        }
                    }
                });
            }
        });
        match problem.into_inner().unwrap_or_else(|lock| lock.into_inner()) {
            Some(problem) => Err(problem),
            None => Ok(done.into_inner().unwrap_or_else(|lock| lock.into_inner()).into_values().collect()),
        }
    }

    /// Folders with a skill. An empty name is the repository itself.
    pub fn skills_in(&self, place: &Place) -> Result<Vec<String>> {
        let listing = self.listing(place)?;
        let mut found: Vec<String> = skill_folders(listing.folder(&place.path).into_iter().map(|(path, _)| path));
        found.sort();
        if found.is_empty() { Err("there is no SKILL.md in this repository".to_string()) } else { Ok(found) }
    }

    /// The same for the newest version, with one request and without keeping the list.
    pub fn newest_skills(&self, repo: &str) -> Result<Vec<String>> {
        let answer = self.ask(&format!("/repos/{repo}/git/trees/HEAD?recursive=1"), "application/vnd.github+json")?.json();
        if answer["truncated"] == true {
            return Err("this repository has too many files".to_string());
        }
        let paths = answer["tree"].as_array().into_iter().flatten().filter(|item| item["type"] == "blob" && item["mode"] != LINK);
        let found = skill_folders(paths.filter_map(|item| item["path"].as_str()));
        if found.is_empty() { Err(format!("there is no SKILL.md in {repo}")) } else { Ok(found) }
    }

    /// Changes when something in the folder changes. Nothing if it is gone.
    pub fn tree_id(&self, place: &Place) -> Result<Option<String>> {
        self.listing(place).map(|listing| listing.tree(&place.path))
    }

    pub fn load(&self, place: &Place) -> Result<Skill> {
        let listing = self.listing(place)?;
        let folder = listing.folder(&place.path);
        if !folder.iter().any(|(path, _)| *path == skills::FILE) {
            return Err("there is no SKILL.md in this folder".to_string());
        }
        let (mut paths, mut left_out, mut bytes) = (Vec::new(), Vec::new(), 0);
        // Of a whole repository only the parts the standard knows belong to the skill.
        let is_part = |path: &str| {
            let first = path.split('/').next().unwrap_or_default();
            !place.path.is_empty() || first == path || matches!(first, "scripts" | "references" | "assets" | "resources" | "examples" | "templates")
        };
        for (path, item) in folder {
            if !is_part(path) {
                continue;
            }
            if super::scan::wrong_path(path).is_some() {
                return Err(format!("this skill cannot be installed: {path} is not a safe file name"));
            }
            if path.starts_with('.') {
                left_out.push(path.to_string());
                continue;
            }
            if item.kind != "blob" || item.mode == LINK {
                if item.mode == LINK {
                    let to = self.file(&place.repo, &listing.commit, &item.path)?;
                    if leaves(path, &String::from_utf8_lossy(&to)) {
                        return Err(format!("this skill cannot be installed: {path} is a link to a place outside of it"));
                    }
                }
                left_out.push(path.to_string());
                continue;
            }
            if item.size > MOST_FILE_BYTES {
                return Err(format!("{path} is too large for a skill"));
            }
            bytes += item.size;
            paths.push(path.to_string());
        }
        if paths.len() > MOST_FILES || bytes > MOST_BYTES {
            return Err(format!("this skill is too large: {} files with {} MB", paths.len(), bytes / 1024 / 1024));
        }
        let start = if place.path.is_empty() { String::new() } else { format!("{}/", place.path) };
        let mut full: Vec<String> = paths.iter().map(|path| format!("{start}{path}")).collect();
        let is_license = |path: &&str| {
            let name = path.to_lowercase();
            let name = name.split('.').next().unwrap_or_default();
            matches!(name, "license" | "licence" | "copying")
        };
        // Most licenses want their text to stay with the files.
        let own = paths.iter().map(String::as_str).find(is_license).map(ToString::to_string);
        let general = listing.items.iter().map(|item| item.path.as_str()).find(is_license).filter(|_| own.is_none());
        if let Some(general) = general {
            full.push(general.to_string());
            paths.push("LICENSE.txt".to_string());
        }
        let loaded = self.files(&place.repo, &listing.commit, &full)?;
        let files: Vec<(String, Vec<u8>)> = paths.into_iter().zip(loaded).collect();
        let text = |name: &str| files.iter().find(|(path, _)| path == name).map(|(_, data)| String::from_utf8_lossy(data).into_owned());
        let said = text(skills::FILE).and_then(|text| bedrock::frontmatter::parse_frontmatter(&text).0?.get_property("license"));
        let license = own.or(general.map(|_| "LICENSE.txt".to_string())).and_then(|file| text(&file)).map(|text| license_name(&text).to_string());
        let license = match license {
            Some(license) if license.is_empty() => said.unwrap_or_else(|| "Own license, read it first".to_string()),
            Some(license) => license,
            None => said.unwrap_or_default(),
        };
        Ok(Skill {
            place: Place { at: String::new(), ..place.clone() },
            tree: listing.tree(&place.path).unwrap_or_default(),
            commit: listing.commit,
            license: license.chars().take(80).collect(),
            files,
            left_out,
        })
    }
}

/// Folders that have a `SKILL.md`, without the ones for tests and copies for single tools.
pub fn skill_folders<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    const COPIES: [&str; 10] = ["assets", "test", "tests", "fixtures", "evals", "eval", "template", "templates", "node_modules", "dist"];
    let mut found: Vec<String> = paths
        .filter_map(|path| path.strip_suffix(skills::FILE))
        .map(|folder| folder.trim_end_matches('/'))
        .filter(|folder| !folder.split('/').any(|part| COPIES.contains(&part)))
        .map(ToString::to_string)
        .collect();
    // `.claude/skills` and others are mostly copies of the real ones.
    if found.iter().any(|folder| !folder.starts_with('.') && !folder.contains("/.")) {
        found.retain(|folder| !folder.starts_with('.') && !folder.contains("/.") || folder.starts_with(".github/plugins/"));
    }
    found
}

/// Whether a link in the skill leads out of it.
fn leaves(link: &str, to: &str) -> bool {
    if to.starts_with(['/', '\\', '~']) || to.contains([':', '\\']) {
        return true;
    }
    let mut depth = link.split('/').count() - 1;
    to.split('/').any(|part| match part {
        ".." if depth == 0 => true,
        ".." => {
            depth -= 1;
            false
        }
        "" | "." => false,
        _ => {
            depth += 1;
            false
        }
    })
}

/// The short name of a known license, or nothing.
pub fn license_name(text: &str) -> &'static str {
    let start: String = text.chars().take(3000).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let has = |part: &str| start.contains(part);
    if has("additional restrictions") || has("may not") && has("anthropic") {
        ""
    } else if has("apache license") && has("2.0") {
        "Apache-2.0"
    } else if has("attribution-sharealike 4.0") {
        "CC-BY-SA-4.0"
    } else if has("attribution-noncommercial") {
        "CC-BY-NC"
    } else if has("attribution 4.0") {
        "CC-BY-4.0"
    } else if has("affero") {
        "AGPL-3.0"
    } else if has("gnu general public") {
        "GPL"
    } else if has("mozilla public") {
        "MPL-2.0"
    } else if has("permission is hereby granted, free of charge") {
        "MIT"
    } else if has("redistribution and use in source and binary forms") {
        "BSD"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_read_from_ids_and_addresses() {
        let read = |text: &str| Place::parse(text).map(|place| (place.id(), place.at));
        let ok = |id: &str, at: &str| Ok((id.to_string(), at.to_string()));
        assert_eq!(read("a/b/skills/x"), ok("a/b/skills/x", ""));
        assert_eq!(read(" https://github.com/a/b.git "), ok("a/b", ""));
        assert_eq!(read("https://github.com/a/b/tree/main/skills/x/?tab=1#y"), ok("a/b/skills/x", "main"));
        assert_eq!(read("https://github.com/a/b/blob/v1.0/x/SKILL.md"), ok("a/b/x", "v1.0"));
        assert_eq!(read("a/b/tree/x"), ok("a/b/tree/x", ""), "only addresses have a branch");
        for wrong in ["", "a", "https://evil.com/a/b", "a/b/../../c", "../x", "a/b/c:d", "https://github.com/a/b/tree/..%2f/x", "https://github.com/a/b/tree/../x"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
        let place = Place::parse("a/b/skills/x y").expect("place");
        assert_eq!((place.name(), place.url("c1").as_str()), ("x y", "https://github.com/a/b/tree/c1/skills/x%20y"));
    }

    #[test]
    fn links_out_of_a_skill_are_noticed() {
        for (link, to) in [("a", "../b"), ("x/a", "../../b"), ("a", "/etc/passwd"), ("a", "C:/x"), ("a", "b/../../c"), ("a", "~/x")] {
            assert!(leaves(link, to), "{link} {to}");
        }
        for (link, to) in [("a", "b"), ("x/a", "../b"), ("a", "./b/../c")] {
            assert!(!leaves(link, to), "{link} {to}");
        }
    }

    #[test]
    fn copies_for_single_tools_are_not_listed() {
        let list = |paths: &[&str]| skill_folders(paths.iter().copied());
        assert_eq!(list(&["skills/a/SKILL.md", ".claude/skills/a/SKILL.md", "tests/b/SKILL.md", "README.md"]), ["skills/a"]);
        assert_eq!(list(&[".claude/skills/a/SKILL.md"]), [".claude/skills/a"]);
        assert_eq!(list(&["cli/assets/skills/a/SKILL.md", ".claude/skills/a/SKILL.md"]), [".claude/skills/a"]);
        assert_eq!(list(&["SKILL.md"]), [""]);
        assert_eq!(license_name("MIT License\n\nPermission is hereby granted, free of charge, to any"), "MIT");
        assert_eq!(license_name("All rights reserved"), "");
    }
}
