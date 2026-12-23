//! GitHub over its REST API, without a git program.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::crypto::{self, Secret};
use crate::events;
use crate::http::{Answer, Http, escape, escape_path};
use crate::remote::{Committed, MARKER, Remote, RemoteFile, Result, Version};
use crate::time;

pub const API: &str = "https://api.github.com";

/// GitHub allows about 80 writing requests in a minute.
const WRITES_PER_MINUTE: usize = 70;
/// Text that goes with one request.
const BATCH_BYTES: usize = 3 * 1024 * 1024;
const BATCH_FILES: usize = 200;
/// Files in one request that makes a list of files.
const TREE_FILES: usize = 1500;
/// Pictures and other files that go up at the same time.
const UPLOADS: usize = 4;
/// Longest wait for a limit before the sync gives up.
const LONGEST_WAIT: u64 = 900;

pub struct GitHub {
    http: Http,
    api: String,
    token: Secret,
    writes: Mutex<Vec<Instant>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Repo {
    pub name: String,
    pub is_private: bool,
    pub can_write: bool,
}

impl GitHub {
    pub fn new(api: &str, token: Secret) -> Self {
        Self { http: Http::default(), api: api.trim_end_matches('/').to_string(), token, writes: Mutex::default() }
    }

    /// Waits if there were many writing requests in the last minute.
    fn pace(&self) {
        let mut writes = self.writes.lock().unwrap_or_else(|lock| lock.into_inner());
        let minute = Duration::from_secs(60);
        writes.retain(|time| time.elapsed() < minute);
        if writes.len() >= WRITES_PER_MINUTE {
            let wait = minute.saturating_sub(writes[0].elapsed());
            events::waiting(wait.as_secs().max(1), "GitHub allows only a number of uploads per minute");
            sleep(wait);
            writes.clear();
        }
        writes.push(Instant::now());
    }

    fn send(&self, method: &str, path: &str, accept: &str, body: Option<&Value>) -> Result<Answer> {
        let url = format!("{}{path}", self.api);
        let login = format!("Bearer {}", self.token.expose());
        let headers = [("Authorization", login.as_str()), ("Accept", accept), ("X-GitHub-Api-Version", "2022-11-28")];
        for attempt in 0..4 {
            if method != "GET" {
                self.pace();
            }
            let answer = match body {
                Some(body) => self.http.send_json(method, &url, &headers, body)?,
                None => self.http.send(method, &url, &headers, None)?,
            };
            let number = |name: &str| answer.header(name).and_then(|value| value.parse::<i64>().ok());
            let is_limited = matches!(answer.status, 403 | 429)
                && (number("retry-after").is_some() || number("x-ratelimit-remaining") == Some(0));
            let wait = if is_limited {
                let until = number("x-ratelimit-reset").map(|reset| reset - time::now());
                number("retry-after").or(until).unwrap_or(60).clamp(1, 3600) as u64
            } else if matches!(answer.status, 500 | 502 | 503 | 504) {
                2 << attempt
            } else {
                return Ok(answer);
            };
            if attempt == 3 || wait > LONGEST_WAIT {
                return Err(format!("GitHub asks for a pause of {} minutes", wait.div_ceil(60)));
            }
            events::waiting(wait, "GitHub asks for a pause");
            sleep(Duration::from_secs(wait));
        }
        Err("GitHub does not answer".to_string())
    }

    pub fn ask(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Answer> {
        self.send(method, path, "application/vnd.github+json", body)
    }

    fn checked(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        let answer = self.ask(method, path, body)?;
        if answer.is_ok() { Ok(answer.json()) } else { Err(problem(&answer)) }
    }

    /// Login name of the user, and what the token may do if GitHub tells.
    pub fn user(&self) -> Result<(String, String)> {
        let answer = self.ask("GET", "/user", None)?;
        if !answer.is_ok() {
            return Err(problem(&answer));
        }
        let login = answer.json()["login"].as_str().map(ToString::to_string).ok_or("GitHub gave no user name")?;
        Ok((login, answer.header("x-oauth-scopes").unwrap_or_default().to_string()))
    }

    pub fn repo(&self, name: &str) -> Result<Option<Repo>> {
        check_name(name)?;
        let answer = self.ask("GET", &format!("/repos/{name}"), None)?;
        if answer.status == 404 {
            return Ok(None);
        }
        if !answer.is_ok() {
            return Err(problem(&answer));
        }
        let repo = answer.json();
        Ok(Some(Repo {
            name: repo["full_name"].as_str().unwrap_or(name).to_string(),
            is_private: repo["private"].as_bool().unwrap_or(false),
            can_write: repo["permissions"]["push"].as_bool().unwrap_or(true),
        }))
    }

    /// Private repositories that the user allowed BedRock's GitHub App to write to.
    pub fn allowed_repos(&self) -> Result<Vec<String>> {
        const MOST_PAGES: usize = 5;
        let mut names = Vec::new();
        let installed = self.checked("GET", "/user/installations?per_page=100", None)?;
        for id in installed["installations"].as_array().into_iter().flatten().filter_map(|installed| installed["id"].as_u64()) {
            for page in 1..=MOST_PAGES {
                let part = self.checked("GET", &format!("/user/installations/{id}/repositories?per_page=100&page={page}"), None)?;
                let repos = part["repositories"].as_array().map_or(&[][..], Vec::as_slice);
                let is_fit = |repo: &&Value| repo["private"] == true && repo["archived"] != true && repo["permissions"]["push"] != false;
                names.extend(repos.iter().filter(is_fit).filter_map(|repo| repo["full_name"].as_str()).map(ToString::to_string));
                if repos.len() < 100 {
                    break;
                }
            }
        }
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        Ok(names)
    }

    pub fn create_repo(&self, name: &str, is_private: bool, about: &str) -> Result<()> {
        let name = name.rsplit('/').next().unwrap_or(name);
        let body = json!({ "name": name, "private": is_private, "description": about, "auto_init": false });
        let answer = self.ask("POST", "/user/repos", Some(&body))?;
        match answer.status {
            200..=299 => Ok(()),
            403 | 404 => Err(format!(
                "this token may not make repositories. Make an empty {} repository \"{name}\" on github.com and add it to the token",
                if is_private { "private" } else { "public" }
            )),
            _ => Err(problem(&answer)),
        }
    }

    /// Serves the branch as a website and returns its address.
    pub fn enable_pages(&self, name: &str, branch: &str) -> Result<String> {
        let path = format!("/repos/{name}/pages");
        let site = self.ask("GET", &path, None)?;
        let source = json!({ "source": { "branch": branch, "path": "/" } });
        if site.status == 404 {
            let answer = self.ask("POST", &path, Some(&source))?;
            if !answer.is_ok() && answer.status != 409 {
                return Err(format!("the website could not be switched on: {}", problem(&answer)));
            }
        }
        let site = self.checked("GET", &path, None)?;
        Ok(site["html_url"].as_str().unwrap_or_default().to_string())
    }
}

fn problem(answer: &Answer) -> String {
    match answer.status {
        401 => "GitHub does not accept this sign-in anymore. Sign out and in again in Settings".to_string(),
        403 => format!("GitHub refused: {}", answer.problem()),
        404 => "GitHub finds no such repository, or the token may not see it".to_string(),
        _ => format!("GitHub: {}", answer.problem()),
    }
}

/// Checks a name like `owner/repository`, which becomes part of addresses.
pub fn check_name(name: &str) -> Result<()> {
    let is_part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match name.split_once('/') {
        Some((owner, repo)) if is_part(owner) && is_part(repo) => Ok(()),
        _ => Err("a repository is written like owner/name".to_string()),
    }
}

/// One branch of a repository.
pub struct Branch {
    pub github: GitHub,
    pub repo: String,
    pub branch: String,
}

impl Branch {
    fn path(&self, rest: &str) -> String {
        format!("/repos/{}/{rest}", self.repo)
    }

    fn tree_of(&self, commit: &str) -> Result<String> {
        let commit = self.github.checked("GET", &self.path(&format!("git/commits/{commit}")), None)?;
        text(&commit["tree"]["sha"])
    }

    /// GitHub needs a first file before anything else works in an empty repository.
    pub fn write_first_file(&self, name: &str, data: &[u8]) -> Result<()> {
        // Without a branch, GitHub uses the one the user chose as the default.
        let body = json!({ "message": "BedRock", "content": crypto::base64(data) });
        self.github.checked("PUT", &self.path(&format!("contents/{}", escape_path(name))), Some(&body))?;
        if self.head()?.is_none() {
            let ids = self.store(&[(name.to_string(), data.to_vec())])?;
            let tree = self.make_tree(None, &[(name.to_string(), ids.into_iter().next())])?;
            self.make_commit(None, &tree, "BedRock")?;
        }
        Ok(())
    }

    fn upload_text(&self, batch: &mut Vec<(usize, String)>, ids: &mut [String]) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        // A list with these contents makes GitHub store them. Nobody uses the list itself.
        let entry = |(i, content): &(usize, String)| json!({ "path": format!("{i}"), "mode": "100644", "type": "blob", "content": content });
        let body = json!({ "tree": batch.iter().map(entry).collect::<Vec<_>>() });
        let tree = self.github.checked("POST", &self.path("git/trees"), Some(&body))?;
        for file in tree["tree"].as_array().into_iter().flatten() {
            if let Some(i) = file["path"].as_str().and_then(|path| path.parse::<usize>().ok())
                && let Some(id) = ids.get_mut(i)
            {
                *id = text(&file["sha"])?;
            }
        }
        if batch.iter().any(|(i, _)| ids[*i].is_empty()) {
            return Err("GitHub did not store every file".to_string());
        }
        events::step(batch.len());
        batch.clear();
        Ok(())
    }

    /// Makes a state that has only these files, whatever was there before.
    pub fn replace_all(&self, files: &[(String, Vec<u8>)], message: &str) -> Result<()> {
        let head = self.head()?;
        let ids = self.store(files)?;
        let changes: Vec<(String, Option<String>)> =
            files.iter().map(|(path, _)| path.clone()).zip(ids.into_iter().map(Some)).collect();
        let tree = self.make_tree(None, &changes)?;
        match self.make_commit(head.as_deref(), &tree, message)? {
            Committed::Done(_) => Ok(()),
            Committed::Moved => Err("the website was changed by another device, try again".to_string()),
        }
    }

    fn make_tree(&self, base: Option<String>, changes: &[(String, Option<String>)]) -> Result<String> {
        let mut tree = base;
        for part in changes.chunks(TREE_FILES) {
            let entry = |(path, id): &(String, Option<String>)| json!({ "path": path, "mode": "100644", "type": "blob", "sha": id });
            let mut body = json!({ "tree": part.iter().map(entry).collect::<Vec<_>>() });
            if let Some(base) = &tree {
                body["base_tree"] = json!(base);
            }
            tree = Some(text(&self.github.checked("POST", &self.path("git/trees"), Some(&body))?["sha"])?);
        }
        tree.ok_or_else(|| "there is nothing to upload".to_string())
    }

    fn make_commit(&self, parent: Option<&str>, tree: &str, message: &str) -> Result<Committed> {
        let parents: Vec<&str> = parent.into_iter().collect();
        let body = json!({ "message": message, "tree": tree, "parents": parents });
        let commit = text(&self.github.checked("POST", &self.path("git/commits"), Some(&body))?["sha"])?;
        let answer = if parent.is_some() {
            let path = self.path(&format!("git/refs/heads/{}", escape(&self.branch)));
            self.github.ask("PATCH", &path, Some(&json!({ "sha": commit, "force": false })))?
        } else {
            let body = json!({ "ref": format!("refs/heads/{}", self.branch), "sha": commit });
            self.github.ask("POST", &self.path("git/refs"), Some(&body))?
        };
        match answer.status {
            200..=299 => Ok(Committed::Done(commit)),
            // Not a continuation of what is there now.
            409 | 422 => Ok(Committed::Moved),
            _ => Err(problem(&answer)),
        }
    }
}

fn text(value: &Value) -> Result<String> {
    value.as_str().map(ToString::to_string).ok_or_else(|| "GitHub answered in an unknown way".to_string())
}

impl Remote for Branch {
    fn head(&self) -> Result<Option<String>> {
        let answer = self.github.ask("GET", &self.path(&format!("git/ref/heads/{}", escape(&self.branch))), None)?;
        match answer.status {
            200..=299 => text(&answer.json()["object"]["sha"]).map(Some),
            // No such branch, or an empty repository.
            404 | 409 => Ok(None),
            _ => Err(problem(&answer)),
        }
    }

    fn list(&self, state: &str) -> Result<Vec<RemoteFile>> {
        let tree = self.tree_of(state)?;
        let tree = self.github.checked("GET", &self.path(&format!("git/trees/{tree}?recursive=1")), None)?;
        if tree["truncated"].as_bool() == Some(true) {
            return Err("there are too many files in this repository".to_string());
        }
        let files = tree["tree"].as_array().into_iter().flatten();
        files
            .filter(|file| file["type"] == "blob")
            .map(|file| Ok(RemoteFile { path: text(&file["path"])?, id: text(&file["sha"])? }))
            .collect()
    }

    fn read(&self, file: &RemoteFile) -> Result<Vec<u8>> {
        let answer = self.github.send("GET", &self.path(&format!("git/blobs/{}", file.id)), "application/vnd.github.raw+json", None)?;
        if answer.is_ok() { Ok(answer.body) } else { Err(problem(&answer)) }
    }

    fn store(&self, files: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        let mut ids = vec![String::new(); files.len()];
        let mut batch: Vec<(usize, String)> = Vec::new();
        let mut size = 0;
        let mut single = Vec::new();
        for (i, (_, data)) in files.iter().enumerate() {
            match std::str::from_utf8(data) {
                Ok(content) if data.len() <= BATCH_BYTES && !data.contains(&0) => {
                    if size + data.len() > BATCH_BYTES || batch.len() == BATCH_FILES {
                        self.upload_text(&mut batch, &mut ids)?;
                        size = 0;
                    }
                    size += data.len();
                    batch.push((i, content.to_string()));
                }
                _ => single.push(i),
            }
        }
        self.upload_text(&mut batch, &mut ids)?;
        let next = AtomicUsize::new(0);
        let upload = || {
            let mut done = Vec::new();
            while let Some(i) = single.get(next.fetch_add(1, Ordering::Relaxed)).copied() {
                let body = json!({ "content": crypto::base64(&files[i].1), "encoding": "base64" });
                let sent = self.github.checked("POST", &self.path("git/blobs"), Some(&body)).and_then(|blob| text(&blob["sha"]));
                if sent.is_err() {
                    // The others stop too.
                    next.store(single.len(), Ordering::Relaxed);
                }
                done.push((i, sent?));
                events::step(1);
            }
            Ok::<_, String>(done)
        };
        std::thread::scope(|scope| {
            let uploads: Vec<_> = (0..UPLOADS.min(single.len())).map(|_| scope.spawn(upload)).collect();
            for part in uploads {
                for (i, id) in part.join().map_err(|_| "an upload stopped".to_string())?? {
                    ids[i] = id;
                }
            }
            Ok::<_, String>(())
        })?;
        Ok(ids)
    }

    fn commit(&self, parent: Option<&str>, changes: &[(String, Option<String>)], message: &str) -> Result<Committed> {
        let base = parent.map(|parent| self.tree_of(parent)).transpose()?;
        let tree = self.make_tree(base, changes)?;
        self.make_commit(parent, &tree, message)
    }

    fn history(&self, path: &str, limit: usize) -> Result<Vec<Version>> {
        let query = format!("commits?sha={}&per_page={}&path={}", escape(&self.branch), limit.clamp(1, 100), escape(path));
        let commits = self.github.checked("GET", &self.path(&query), None)?;
        let mut versions = Vec::new();
        for commit in commits.as_array().into_iter().flatten() {
            let id = text(&commit["sha"])?;
            let file = self.github.ask("GET", &self.path(&format!("contents/{}?ref={id}", escape_path(path))), None)?;
            versions.push(Version {
                time: commit["commit"]["committer"]["date"].as_str().and_then(time::from_iso).unwrap_or(0),
                message: commit["commit"]["message"].as_str().unwrap_or_default().to_string(),
                id: file.json()["sha"].as_str().map(ToString::to_string),
            });
        }
        Ok(versions)
    }

    fn wants_text(&self) -> bool {
        true
    }
}

/// Whether a repository without a marker can be used: nothing but files GitHub adds itself.
pub fn is_unused(files: &[RemoteFile]) -> bool {
    files.iter().all(|file| matches!(file.path.as_str(), "README.md" | "LICENSE" | ".gitignore" | ".gitattributes" | MARKER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_names_cannot_leave_their_place_in_an_address() {
        for good in ["me/notes", "a-b/c.d_e"] {
            assert!(check_name(good).is_ok());
        }
        for bad in ["notes", "a/b/c", "a/..", "../x", "a/b?x", "a/b c", "/b", "a/"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
