//! Sync with places that only keep files: a folder, WebDAV, S3 and Google Drive. Contents are
//! stored once under their hash, and each state is a numbered list of all files, so there is
//! a history everywhere.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::crypto::{self, Secret};
use crate::drive::Drive;
use crate::http::{Http, escape, escape_path};
use crate::remote::{Committed, MARKER, Remote, RemoteFile, Result, Version};
use crate::time;

/// A place for files with names like `objects/ab/abcd`.
pub trait Place: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>>;
    fn put(&self, name: &str, data: &[u8]) -> Result<()>;
    /// Returns `false` if the name is taken.
    fn put_new(&self, name: &str, data: &[u8]) -> Result<bool>;
}

pub struct Store {
    place: Box<dyn Place>,
    /// Contents that are there already.
    known: Mutex<HashSet<String>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Commit {
    time: i64,
    message: String,
    files: BTreeMap<String, String>,
}

fn object(id: &str) -> String {
    format!("objects/{}/{id}", id.get(..2).unwrap_or("00"))
}

fn commit_name(number: u64) -> String {
    format!("commits/{number:08}.json")
}

impl Store {
    pub fn new(place: Box<dyn Place>) -> Self {
        Self { place, known: Mutex::default() }
    }

    fn load(&self, number: u64) -> Result<Option<Commit>> {
        let Some(data) = self.place.get(&commit_name(number))? else {
            return Ok(None);
        };
        serde_json::from_slice(&data).map(Some).map_err(|_| format!("the list of files number {number} is damaged"))
    }

    fn number(state: &str) -> Result<u64> {
        state.parse().map_err(|_| "this place was used by another program".to_string())
    }

    fn know(&self, ids: impl IntoIterator<Item = String>) {
        self.known.lock().unwrap_or_else(|lock| lock.into_inner()).extend(ids);
    }
}

impl Remote for Store {
    fn head(&self) -> Result<Option<String>> {
        // The hint can be old if a device stopped in the middle, so later ones are tried too.
        let hint = self.place.get("HEAD")?.and_then(|data| String::from_utf8(data).ok()?.trim().parse().ok());
        let mut number: u64 = hint.unwrap_or(0);
        while self.place.get(&commit_name(number + 1))?.is_some() {
            number += 1;
        }
        Ok((number > 0).then(|| number.to_string()))
    }

    fn list(&self, state: &str) -> Result<Vec<RemoteFile>> {
        let commit = self.load(Self::number(state)?)?.ok_or("the list of files is missing there")?;
        self.know(commit.files.values().cloned());
        Ok(commit.files.into_iter().map(|(path, id)| RemoteFile { path, id }).collect())
    }

    fn read(&self, file: &RemoteFile) -> Result<Vec<u8>> {
        let data = self.place.get(&object(&file.id))?.ok_or_else(|| format!("{} is missing there", file.path))?;
        if crypto::hex(&crypto::sha256(&data)) != file.id {
            return Err(format!("{} is damaged there", file.path));
        }
        Ok(data)
    }

    fn store(&self, files: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        let mut ids = Vec::with_capacity(files.len());
        for (_, data) in files {
            let id = crypto::hex(&crypto::sha256(data));
            let is_known = self.known.lock().unwrap_or_else(|lock| lock.into_inner()).contains(&id);
            if !is_known {
                self.place.put(&object(&id), data)?;
                self.know([id.clone()]);
            }
            ids.push(id);
        }
        Ok(ids)
    }

    fn commit(&self, parent: Option<&str>, changes: &[(String, Option<String>)], message: &str) -> Result<Committed> {
        let number = parent.map_or(Ok(0), Self::number)?;
        let mut commit = if number > 0 { self.load(number)?.ok_or("the list of files is missing there")? } else { Commit::default() };
        for (path, id) in changes {
            match id {
                Some(id) => commit.files.insert(path.clone(), id.clone()),
                None => commit.files.remove(path),
            };
        }
        commit.time = time::now();
        commit.message = message.to_string();
        let data = serde_json::to_vec(&commit).map_err(|err| err.to_string())?;
        if !self.place.put_new(&commit_name(number + 1), &data)? {
            return Ok(Committed::Moved);
        }
        // Only a hint, so a failure here loses nothing.
        let _ = self.place.put("HEAD", (number + 1).to_string().as_bytes());
        Ok(Committed::Done((number + 1).to_string()))
    }

    fn history(&self, path: &str, limit: usize) -> Result<Vec<Version>> {
        /// How many states are looked at.
        const DEPTH: u64 = 300;
        let Some(newest) = self.head()?.map(|state| Self::number(&state)).transpose()? else {
            return Ok(Vec::new());
        };
        let mut versions: Vec<Version> = Vec::new();
        let mut later: Option<(Option<String>, i64, String)> = None;
        for number in (newest.saturating_sub(DEPTH)..=newest).rev() {
            let commit = if number == 0 { None } else { self.load(number)? };
            let id = commit.as_ref().and_then(|commit| commit.files.get(path).cloned());
            if let Some((later_id, time, message)) = later.take()
                && later_id != id
            {
                versions.push(Version { time, message, id: later_id });
                if versions.len() == limit {
                    break;
                }
            }
            let Some(commit) = commit else {
                break;
            };
            later = Some((id, commit.time, commit.message));
        }
        Ok(versions)
    }
}

// ---- Folder

/// A folder on this computer, a USB drive, or one that another program syncs.
pub struct Folder(pub PathBuf);

impl Place for Folder {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match fs::read(self.0.join(name)) {
            Ok(data) => Ok(Some(data)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("the sync folder cannot be read: {err}")),
        }
    }

    fn put(&self, name: &str, data: &[u8]) -> Result<()> {
        let path = self.0.join(name);
        let wrong = |err: std::io::Error| format!("the sync folder cannot be written: {err}");
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(wrong)?;
        }
        let part = path.with_extension(format!("part{}", std::process::id()));
        fs::write(&part, data).and_then(|()| fs::rename(&part, &path)).map_err(wrong)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<bool> {
        let path = self.0.join(name);
        let wrong = |err: std::io::Error| format!("the sync folder cannot be written: {err}");
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(wrong)?;
        }
        // The file gets its name only when it is complete, and only if the name is free.
        let part = path.with_extension(format!("part{}-{}", std::process::id(), crypto::hex(&crypto::random::<4>()?)));
        fs::write(&part, data).map_err(wrong)?;
        let linked = fs::hard_link(&part, &path);
        let _ = fs::remove_file(&part);
        match linked {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            // Some drives know no second name for a file.
            Err(_) => match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => file.write_all(data).map(|()| true).map_err(wrong),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
                Err(err) => Err(wrong(err)),
            },
        }
    }
}

// ---- WebDAV

pub struct WebDav {
    http: Http,
    url: String,
    login: Secret,
    folders: Mutex<HashSet<String>>,
}

impl WebDav {
    pub fn new(url: &str, user: &str, password: &Secret) -> Self {
        let login = crypto::base64(format!("{user}:{}", password.expose()).as_bytes());
        Self {
            http: Http::default(),
            url: url.trim_end_matches('/').to_string(),
            login: Secret::new(format!("Basic {login}")),
            folders: Mutex::default(),
        }
    }

    fn make_folders(&self, name: &str) -> Result<()> {
        let mut known = self.folders.lock().unwrap_or_else(|lock| lock.into_inner());
        let parts: Vec<&str> = name.split('/').collect();
        for end in 0..parts.len() {
            let folder = parts[..end].join("/");
            if known.contains(&folder) {
                continue;
            }
            let url = format!("{}/{}", self.url, escape_path(&folder));
            let answer = self.http.send("MKCOL", &url, &[("Authorization", self.login.expose())], None)?;
            match answer.status {
                // It is there already.
                200..=299 | 405 | 301 => {}
                401 | 403 => return Err("the WebDAV server refused the name or password".to_string()),
                _ if end == 0 => {}
                _ => return Err(format!("WebDAV: {}", answer.problem())),
            }
            known.insert(folder);
        }
        Ok(())
    }

    fn write(&self, name: &str, data: &[u8], is_new: bool) -> Result<bool> {
        self.make_folders(name)?;
        let mut headers = vec![("Authorization", self.login.expose())];
        if is_new {
            headers.push(("If-None-Match", "*"));
        }
        let answer = self.http.send("PUT", &format!("{}/{}", self.url, escape_path(name)), &headers, Some(data))?;
        match answer.status {
            200..=299 => Ok(true),
            412 if is_new => Ok(false),
            _ => Err(format!("WebDAV: {}", answer.problem())),
        }
    }
}

impl Place for WebDav {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let url = format!("{}/{}", self.url, escape_path(name));
        let answer = self.http.send("GET", &url, &[("Authorization", self.login.expose())], None)?;
        match answer.status {
            200..=299 => Ok(Some(answer.body)),
            404 | 409 | 410 => Ok(None),
            401 | 403 => Err("the WebDAV server refused the name or password".to_string()),
            _ => Err(format!("WebDAV: {}", answer.problem())),
        }
    }

    fn put(&self, name: &str, data: &[u8]) -> Result<()> {
        self.write(name, data, false).map(|_| ())
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<bool> {
        // Not every server knows the condition, so the name is checked too.
        if self.get(name)?.is_some() { Ok(false) } else { self.write(name, data, true) }
    }
}

// ---- S3

pub struct S3 {
    http: Http,
    /// `https://host`, without the bucket.
    endpoint: String,
    region: String,
    /// `bucket/folder`
    root: String,
    key: String,
    secret: Secret,
}

impl S3 {
    pub fn new(endpoint: &str, region: &str, root: &str, key: &str, secret: &Secret) -> Self {
        Self {
            http: Http::default(),
            endpoint: endpoint.trim_end_matches('/').to_string(),
            region: if region.is_empty() { "auto".into() } else { region.into() },
            root: root.trim_matches('/').to_string(),
            key: key.to_string(),
            secret: secret.clone(),
        }
    }

    fn send(&self, method: &str, name: &str, body: Option<&[u8]>, is_new: bool) -> Result<crate::http::Answer> {
        let path = format!("/{}/{}", escape_path(&self.root), escape_path(name));
        let host = self.endpoint.split("://").nth(1).unwrap_or_default();
        let hash = crypto::hex(&crypto::sha256(body.unwrap_or_default()));
        let stamp = time::compact(time::now());
        let mut signed = vec![("host", host), ("x-amz-content-sha256", hash.as_str()), ("x-amz-date", stamp.as_str())];
        if is_new {
            signed.insert(1, ("if-none-match", "*"));
        }
        let login = sign(method, &path, &signed, &hash, &stamp, &self.region, &self.key, &self.secret);
        let mut headers: Vec<(&str, &str)> = signed.into_iter().filter(|(name, _)| *name != "host").collect();
        headers.push(("Authorization", &login));
        self.http.send(method, &format!("{}{path}", self.endpoint), &headers, body)
    }

    fn write(&self, name: &str, data: &[u8], is_new: bool) -> Result<bool> {
        let answer = self.send("PUT", name, Some(data), is_new)?;
        match answer.status {
            200..=299 => Ok(true),
            409 | 412 if is_new => Ok(false),
            _ => Err(s3_problem(&answer)),
        }
    }
}

fn s3_problem(answer: &crate::http::Answer) -> String {
    let text = String::from_utf8_lossy(&answer.body);
    let said = text.split("<Message>").nth(1).and_then(|rest| rest.split("</Message>").next());
    format!("S3: {} ({})", said.unwrap_or("request refused"), answer.status)
}

/// The `Authorization` header of AWS Signature Version 4.
#[allow(clippy::too_many_arguments)]
fn sign(
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    hash: &str,
    stamp: &str,
    region: &str,
    key: &str,
    secret: &Secret,
) -> String {
    let names = headers.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";");
    let lines: String = headers.iter().map(|(name, value)| format!("{name}:{value}\n")).collect();
    let request = format!("{method}\n{path}\n\n{lines}\n{names}\n{hash}");
    let day = &stamp[..8];
    let scope = format!("{day}/{region}/s3/aws4_request");
    let text = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", crypto::hex(&crypto::sha256(request.as_bytes())));
    let start = format!("AWS4{}", secret.expose());
    let signing = [day, region, "s3", "aws4_request"]
        .iter()
        .fold(start.into_bytes(), |key, part| crypto::hmac(&key, part.as_bytes()).to_vec());
    let signature = crypto::hex(&crypto::hmac(&signing, text.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={key}/{scope},SignedHeaders={names},Signature={signature}")
}

impl Place for S3 {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let answer = self.send("GET", name, None, false)?;
        match answer.status {
            200..=299 => Ok(Some(answer.body)),
            404 => Ok(None),
            _ => Err(s3_problem(&answer)),
        }
    }

    fn put(&self, name: &str, data: &[u8]) -> Result<()> {
        self.write(name, data, false).map(|_| ())
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<bool> {
        if self.get(name)?.is_some() { Ok(false) } else { self.write(name, data, true) }
    }
}

// ---- Google Drive

impl Place for Drive {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        self.find(name)?.first().map(|id| self.download(id)).transpose()
    }

    fn put(&self, name: &str, data: &[u8]) -> Result<()> {
        match self.find(name)?.first() {
            Some(id) => self.replace(id, data),
            None => self.create(name, data).map(|_| ()),
        }
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<bool> {
        if !self.find(name)?.is_empty() {
            return Ok(false);
        }
        let own = self.create(name, data)?;
        // Drive allows two files with one name. The one with the smaller id counts.
        let wins = self.find(name)?.iter().min().is_none_or(|first| *first == own);
        if !wins {
            self.delete(&own)?;
        }
        Ok(wins)
    }
}

/// Reads the marker of a place directly, without a list of files.
pub fn read_marker(place: &dyn Place) -> Result<Option<Vec<u8>>> {
    place.get(MARKER.trim_start_matches('.'))
}

pub fn write_marker(place: &dyn Place, data: &[u8]) -> Result<bool> {
    place.put_new(MARKER.trim_start_matches('.'), data)
}

/// Text for a query of Google Drive.
pub fn quoted(text: &str) -> String {
    escape(&format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_keep_states_and_history() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = || Store::new(Box::new(Folder(dir.path().join("sync"))));
        let a = store();
        assert_eq!(a.head(), Ok(None));
        let put = |store: &Store, parent: Option<&str>, path: &str, text: &str| {
            let ids = store.store(&[(path.into(), text.as_bytes().to_vec())]).expect("store");
            store.commit(parent, &[(path.into(), Some(ids[0].clone()))], "m").expect("commit")
        };
        assert_eq!(put(&a, None, "x.md", "1"), Committed::Done("1".into()));
        let b = store();
        assert_eq!(put(&b, Some("1"), "x.md", "2"), Committed::Done("2".into()));
        assert_eq!(put(&a, Some("1"), "y.md", "late"), Committed::Moved);
        assert_eq!(put(&a, Some("2"), "y.md", "now"), Committed::Done("3".into()));
        // The hint may be old.
        fs::write(dir.path().join("sync/HEAD"), "1").expect("hint");
        assert_eq!(b.head(), Ok(Some("3".into())));
        let files = b.list("3").expect("list");
        assert_eq!(files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["x.md", "y.md"]);
        assert_eq!(b.read(&files[0]), Ok(b"2".to_vec()));
        b.commit(Some("3"), &[("x.md".into(), None)], "m").expect("delete");
        let history = b.history("x.md", 10).expect("history");
        assert_eq!(history.iter().map(|version| version.id.is_some()).collect::<Vec<_>>(), [false, true, true]);
        assert_eq!(b.history("x.md", 1).expect("history").len(), 1);

        let id = &files[0].id;
        fs::write(dir.path().join("sync").join(object(id)), "damaged").expect("damage");
        assert!(b.read(&files[0]).is_err());
    }

    #[test]
    fn names_with_quotes_stay_one_value_in_a_query() {
        assert_eq!(quoted("a'b\\c"), "%27a%5C%27b%5C%5Cc%27");
    }

    #[test]
    fn s3_requests_are_signed_like_in_the_manual() {
        // The example "GET Object" of the AWS documentation, without its Range header.
        let empty = crypto::hex(&crypto::sha256(b""));
        let headers = [
            ("host", "examplebucket.s3.amazonaws.com"),
            ("range", "bytes=0-9"),
            ("x-amz-content-sha256", empty.as_str()),
            ("x-amz-date", "20130524T000000Z"),
        ];
        let secret = Secret::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY");
        let login = sign("GET", "/test.txt", &headers, &empty, "20130524T000000Z", "us-east-1", "AKIAIOSFODNN7EXAMPLE", &secret);
        assert!(login.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{login}");
    }
}
