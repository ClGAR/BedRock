//! Which place a vault is synced with, and doing it: settings, lock, log and history.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use bedrock::sync_info;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::{Account, Accounts, Kind, address};
use crate::crypto::{Keys, Secret};
use crate::drive::Drive;
use crate::events;
use crate::github::{self, Branch, GitHub};
use crate::remote::{Committed, MARKER, Marker, Remote, RemoteFile, Result, Sealed, Version};
use crate::store::{self, Folder, Place, S3, Store, WebDav};
use crate::sync::{Filter, Report, State, Sync};
use crate::time;

/// The connection of one vault on this device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    /// `folder`, or the id of an account.
    pub account: String,
    /// Repository, folder or bucket.
    pub target: String,
    pub encrypted: bool,
    pub device: String,
    #[serde(default)]
    pub filter: Filter,
    /// The app syncs by itself.
    #[serde(default = "yes")]
    pub auto: bool,
}

fn yes() -> bool {
    true
}

pub struct Vault {
    pub root: PathBuf,
    /// Folder of this vault's sync files, outside of the vault.
    dir: PathBuf,
}

const BRANCH: &str = "main";
const MAX_LOG_LINES: usize = 1000;

impl Vault {
    pub fn new(root: &Path) -> Result<Self> {
        let root = root.canonicalize().map_err(|_| format!("there is no vault at {}", root.display()))?;
        // `\\?\C:\…` is the same folder as `C:\…`, which the app uses.
        let text = root.to_string_lossy();
        let root = text.strip_prefix(r"\\?\").filter(|rest| rest.get(1..2) == Some(":")).map_or(root.clone(), PathBuf::from);
        let dir = sync_info::vault_dir(&root).ok_or("Windows has no folder for app settings")?;
        Ok(Self { root, dir })
    }

    pub fn id(&self) -> String {
        self.dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn state_file(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    pub fn connection(&self) -> Option<Connection> {
        serde_json::from_slice(&fs::read(self.dir.join("sync.json")).ok()?).ok()
    }

    pub fn save_connection(&self, connection: &Connection) -> Result<()> {
        let data = serde_json::to_vec_pretty(connection).map_err(|err| err.to_string())?;
        self.write_file("sync.json", &data)
    }

    /// A vault whose settings are in another folder.
    #[cfg(test)]
    pub fn for_tests(root: &Path, dir: &Path) -> Self {
        Self { root: root.to_path_buf(), dir: dir.to_path_buf() }
    }

    pub fn read_file(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.join(name)).ok()
    }

    pub fn write_file(&self, name: &str, data: &[u8]) -> Result<()> {
        let wrong = |err: std::io::Error| format!("the sync settings could not be saved: {err}");
        fs::create_dir_all(&self.dir).map_err(wrong)?;
        bedrock::vault::write_safely(&self.dir.join(name), data).map_err(wrong)
    }

    /// Makes other syncs of this vault wait for another time.
    fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.dir).map_err(|err| err.to_string())?;
        let file = File::create(self.dir.join("lock")).map_err(|err| err.to_string())?;
        file.try_lock().map_err(|_| "this vault is being synced already".to_string())?;
        Ok(file)
    }

    pub fn log(&self, kind: &str, text: &str) {
        let line = json!({ "time": time::now(), "kind": kind, "text": text }).to_string();
        let path = self.dir.join("log.jsonl");
        let _ = fs::create_dir_all(&self.dir);
        let file = fs::OpenOptions::new().create(true).append(true).open(&path);
        let _ = file.and_then(|mut file| writeln!(file, "{line}"));
        if let Ok(log) = fs::read_to_string(&path)
            && log.lines().count() > MAX_LOG_LINES * 2
        {
            let lines: Vec<&str> = log.lines().collect();
            let _ = fs::write(&path, lines[lines.len() - MAX_LOG_LINES..].join("\n") + "\n");
        }
    }

    fn read_log(&self, limit: usize) -> Vec<Value> {
        let log = fs::read_to_string(self.dir.join("log.jsonl")).unwrap_or_default();
        log.lines().rev().filter_map(|line| serde_json::from_str(line).ok()).take(limit).collect()
    }

    /// Everything the app shows about this vault.
    pub fn status(&self) -> Value {
        let last: Value = fs::read(self.dir.join("status.json")).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        json!({ "event": "status", "connection": self.connection(), "last": last, "log": self.read_log(200) })
    }

    /// Connects the vault with a place, and makes or opens the encryption.
    pub fn connect(&self, accounts: &mut Accounts, connection: Connection, passphrase: Option<Secret>) -> Result<()> {
        let _lock = self.lock()?;
        let passphrase = passphrase.filter(|text| !text.is_empty());
        let place = open(&self.root, accounts, &connection)?;
        let marker = match place.read_marker()? {
            Some(marker) => marker,
            None => {
                place.check_unused()?;
                let (marker, _) = match (&passphrase, connection.encrypted) {
                    (Some(text), true) if text.expose().chars().count() < 12 => {
                        return Err("the passphrase needs at least 12 characters".to_string());
                    }
                    (Some(text), true) => Marker::encrypted(text.expose()).map(|(marker, key)| (marker, Some(key)))?,
                    (None, true) => return Err("a passphrase is needed for the encryption".to_string()),
                    (_, false) => (Marker::plain(), None),
                };
                place.write_marker(&marker)?;
                marker
            }
        };
        if marker.bedrock != 1 {
            return Err("this place was made by a newer BedRock. Update the app first".to_string());
        }
        let key = match (marker.encrypted, &passphrase) {
            (true, Some(text)) => Some(marker.unlock(text.expose())?),
            (true, None) => return Err("the notes there are encrypted. Enter the passphrase".to_string()),
            (false, _) if connection.encrypted => {
                return Err("the notes there are not encrypted. Choose another place for an encrypted vault".to_string());
            }
            (false, _) => None,
        };
        accounts.set_key(&self.id(), key.as_ref());
        accounts.save()?;
        // What was known about another place does not fit this one.
        let _ = fs::remove_file(self.state_file());
        self.save_connection(&connection)?;
        self.log("general", &format!("Connected with {}", connection.target));
        Ok(())
    }

    /// Forgets the place. The notes stay on both sides.
    pub fn disconnect(&self, accounts: &mut Accounts) -> Result<()> {
        let _lock = self.lock()?;
        accounts.set_key(&self.id(), None);
        accounts.save()?;
        for name in ["sync.json", "state.json", "status.json"] {
            let _ = fs::remove_file(self.dir.join(name));
        }
        self.log("general", "Disconnected");
        Ok(())
    }

    fn remote(&self, accounts: &mut Accounts) -> Result<(Connection, Box<dyn Remote>)> {
        let connection = self.connection().ok_or("this vault is not connected")?;
        let remote = open(&self.root, accounts, &connection)?.into_remote();
        if !connection.encrypted {
            return Ok((connection, remote));
        }
        let key = accounts.key(&self.id()).ok_or("the key of this vault is missing. Connect it again")?;
        Ok((connection, Box::new(Sealed { inner: remote, keys: Keys::new(&key) })))
    }

    pub fn sync(&self, accounts: &mut Accounts, allow_deletes: bool, is_dry_run: bool) -> Result<Report> {
        let _lock = self.lock()?;
        let started = time::now();
        let mut run = || {
            let (connection, remote) = self.remote(accounts)?;
            let mut state = State::load(&self.state_file());
            let sync = Sync {
                root: &self.root,
                remote: &*remote,
                filter: &connection.filter,
                device: &connection.device,
                trash: &self.dir.join("trash"),
                state_file: &self.state_file(),
                allow_deletes,
                is_dry_run,
            };
            let report = sync.run(&mut state)?;
            Ok((report, state.file_count()))
        };
        let result: Result<(Report, usize)> = run();
        if is_dry_run {
            return result.map(|(report, _)| report);
        }
        let last = match &result {
            Ok((report, files)) => {
                self.log_report(report);
                json!({ "ok": true, "time": started, "files": files, "changes": report.changes(), "conflicts": report.conflicts.len() })
            }
            Err(problem) => {
                let is_offline = problem.starts_with("offline");
                match problem.strip_prefix("NEEDS_CONFIRMATION ") {
                    Some(question) => self.log("conflict", &format!("Waiting for your answer: {question}")),
                    None => self.log(if is_offline { "general" } else { "error" }, problem),
                }
                json!({ "ok": false, "time": started, "offline": is_offline, "problem": problem })
            }
        };
        self.write_file("status.json", last.to_string().as_bytes())?;
        self.empty_trash();
        result.map(|(report, _)| report)
    }

    fn log_report(&self, report: &Report) {
        for (what, files) in [
            ("Uploaded", &report.uploaded),
            ("Downloaded", &report.downloaded),
            ("Merged", &report.merged),
            ("Deleted here", &report.deleted_here),
            ("Deleted in the cloud", &report.deleted_there),
        ] {
            match files.len() {
                0 => {}
                1..=20 => files.iter().for_each(|file| self.log("general", &format!("{what}: {file}"))),
                count => self.log("general", &format!("{what}: {count} files")),
            }
        }
        report.conflicts.iter().for_each(|file| self.log("conflict", &format!("Both sides changed the same lines. The other version is in {file}")));
        report.skipped.iter().take(50).for_each(|line| self.log("skipped", line));
    }

    /// Copies of deleted files are kept for 30 days.
    fn empty_trash(&self) {
        let old = time::compact(time::now() - 30 * 86_400);
        for folder in fs::read_dir(self.dir.join("trash")).into_iter().flatten().flatten() {
            let name = folder.file_name().to_string_lossy().into_owned();
            if name.len() == old.len() && name < old {
                let _ = fs::remove_dir_all(folder.path());
            }
        }
    }

    pub fn history(&self, accounts: &mut Accounts, path: &str) -> Result<Vec<Version>> {
        self.remote(accounts)?.1.history(path, 50)
    }

    pub fn read_version(&self, accounts: &mut Accounts, path: &str, id: &str) -> Result<Vec<u8>> {
        self.remote(accounts)?.1.read(&RemoteFile { path: path.to_string(), id: id.to_string() })
    }
}

/// An opened place, before it is known whether it is encrypted.
enum Opened {
    GitHub(Box<Branch>),
    Place(Box<dyn Place>),
}

fn open(vault: &Path, accounts: &mut Accounts, connection: &Connection) -> Result<Opened> {
    let target = connection.target.trim();
    if connection.account == "folder" {
        let folder = PathBuf::from(target);
        if !folder.is_absolute() {
            return Err("write the whole path of the folder".to_string());
        }
        if folder.starts_with(vault) || vault.starts_with(&folder) {
            return Err("the sync folder must not be in the vault, or the vault in it".to_string());
        }
        return Ok(Opened::Place(Box::new(Folder(folder))));
    }
    let token = accounts.token(&connection.account)?;
    let account: &Account = accounts.find(&connection.account)?;
    Ok(match account.kind {
        Kind::GitHub => {
            github::check_name(target)?;
            let github = GitHub::new(&address(github::API), token);
            Opened::GitHub(Box::new(Branch { github, repo: target.to_string(), branch: BRANCH.to_string() }))
        }
        Kind::Google => {
            let name = if target.is_empty() { "BedRock Sync" } else { target };
            Opened::Place(Box::new(Drive::new(&address("https://www.googleapis.com"), token, name)))
        }
        Kind::WebDav => {
            let url = format!("{}/{}", account.value("url"), crate::http::escape_path(target.trim_matches('/')));
            Opened::Place(Box::new(WebDav::new(&url, account.value("user"), &account.secret("password"))))
        }
        Kind::S3 => {
            let root = format!("{}/{}", account.value("bucket"), target.trim_matches('/'));
            let secret = account.secret("secret");
            Opened::Place(Box::new(S3::new(account.value("endpoint"), account.value("region"), &root, account.value("key"), &secret)))
        }
    })
}

impl Opened {
    fn read_marker(&self) -> Result<Option<Marker>> {
        let data = match self {
            Opened::GitHub(branch) => {
                let repo = branch.github.repo(&branch.repo)?.ok_or(
                    "GitHub finds no such repository, or the token may not see it. Make it first, or let BedRock make it",
                )?;
                if !repo.is_private {
                    return Err("this repository is public, so everybody could read your notes. Choose a private one".to_string());
                }
                if !repo.can_write {
                    return Err("the token may only read this repository. It needs \"Contents: Read and write\"".to_string());
                }
                let files = branch.head()?.map(|head| branch.list(&head)).transpose()?.unwrap_or_default();
                files.iter().find(|file| file.path == MARKER).map(|file| branch.read(file)).transpose()?
            }
            Opened::Place(place) => store::read_marker(&**place)?,
        };
        data.map(|data| serde_json::from_slice(&data).map_err(|_| "the BedRock file there is damaged".to_string())).transpose()
    }

    /// Refuses places with files of other programs.
    fn check_unused(&self) -> Result<()> {
        if let Opened::GitHub(branch) = self
            && let Some(head) = branch.head()?
            && !github::is_unused(&branch.list(&head)?)
        {
            return Err("this repository has other files in it. Use an empty one, so that nothing gets mixed up".to_string());
        }
        Ok(())
    }

    fn write_marker(&self, marker: &Marker) -> Result<()> {
        let data = serde_json::to_vec_pretty(marker).map_err(|err| err.to_string())?;
        match self {
            Opened::GitHub(branch) => match branch.head()? {
                None => branch.write_first_file(MARKER, &data),
                Some(head) => {
                    let ids = branch.store(&[(MARKER.to_string(), data)])?;
                    let change = (MARKER.to_string(), ids.into_iter().next());
                    match branch.commit(Some(&head), &[change], "BedRock")? {
                        Committed::Done(_) => Ok(()),
                        Committed::Moved => Err("the repository changed in this moment. Try again".to_string()),
                    }
                }
            },
            Opened::Place(place) => match store::write_marker(&**place, &data)? {
                true => Ok(()),
                false => Err("another device connects in this moment. Try again".to_string()),
            },
        }
    }

    fn into_remote(self) -> Box<dyn Remote> {
        match self {
            Opened::GitHub(branch) => branch,
            Opened::Place(place) => Box::new(Store::new(place)),
        }
    }
}

/// Makes a repository for notes or a website.
/// Says which private repositories of this account BedRock may use.
pub fn show_repos(accounts: &mut Accounts, account: &str) -> Result<()> {
    let token = accounts.token(account)?;
    let repos = GitHub::new(&address(github::API), token).allowed_repos()?;
    events::emit(json!({ "event": "repositories", "account": account, "repos": repos }));
    Ok(())
}

pub fn create_repo(accounts: &mut Accounts, account: &str, name: &str, is_private: bool) -> Result<()> {
    let token = accounts.token(account)?;
    let about = if is_private { "Notes synced by BedRock" } else { "Website made with BedRock" };
    GitHub::new(&address(github::API), token).create_repo(name, is_private, about)?;
    events::emit(json!({ "event": "done", "text": format!("Made {name}") }));
    Ok(())
}
