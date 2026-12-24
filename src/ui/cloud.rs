//! Accounts, sync and publishing in the app. The work is done by `bedrock-cloud.exe`, which is
//! started when needed and says what it does as lines of JSON.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::futures::channel::{mpsc, oneshot};
use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Padding, Task};

use super::data::{self, Value};
use super::settings::{self, SettingsTab};
use super::{connect, skills_hub};
use super::theme::{self, PaletteTokens};
use super::{App, Message};
use crate::{sync_info, templates};

/// The public number of BedRock's own GitHub App. Not a secret.
pub const GITHUB_CLIENT_ID: &str = "Iv23liqXFIZYo7IMfTdW";
/// Where a user chooses the repositories that BedRock may use.
const GITHUB_REPOSITORIES: &str = "https://github.com/apps/bedrock-notes/installations/new";
/// So many repositories are shown at once.
const SHOWN_REPOSITORIES: usize = 6;
/// The command that lists repositories.
const REPOSITORIES: &str = "repositories";
/// Sync this long after the last change.
const AFTER_CHANGE: Duration = Duration::from_secs(30);
/// And at least this often, for changes of other devices.
const EVERY: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Handle,
    Token,
    GoogleId,
    GoogleSecret,
    DavUrl,
    DavUser,
    DavPassword,
    S3Endpoint,
    S3Region,
    S3Bucket,
    S3Key,
    S3Secret,
    /// The account of a new connection.
    Account,
    Target,
    Device,
    Passphrase,
    Excluded,
    SiteTitle,
    SiteAbout,
    SiteRepo,
    SiteDomain,
    SiteFolder,
    SiteOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    GitHubToken,
    GitHubCode,
    Google,
    WebDav,
    S3,
}

#[derive(Debug, Clone)]
pub enum Event {
    Said(u64, String),
    Ended(u64, bool),
    Typed(Field, String),
    SaveIdentity,
    SignIn(SignIn),
    /// Signs in with GitHub or Google in the browser.
    Open(SignIn),
    /// Looks which repositories BedRock may use.
    FindRepositories,
    /// Lets BedRock choose the folder for the sync.
    SuggestPlace,
    PickPlace,
    PickedPlace(Option<PathBuf>),
    ToggleAdvanced,
    SignOut(String),
    /// Stops what is running.
    Cancel,
    Encrypt(bool),
    Create(bool),
    Connect,
    Disconnect,
    /// `true` after the user agreed to many deletions.
    Sync(bool),
    /// Changes one setting of the sync, like `images`.
    Filter(&'static str, Value),
    Auto(bool),
    AddExcluded,
    RemoveExcluded(String),
    ToggleLog,
    /// A setting of the website.
    Site(&'static str, Value),
    AddSiteFolder,
    RemoveSiteFolder(String),
    ShowOverview,
    AskPublish(bool),
    Publish,
    Export,
    /// Versions of the open note in the cloud.
    History,
    Restore(String),
    CloseMessage,
}

struct Job {
    number: u64,
    /// The first word of the command.
    name: &'static str,
    child: Arc<Mutex<Option<Child>>>,
}

struct Waiting {
    name: &'static str,
    args: Vec<String>,
    input: String,
}

#[derive(Default)]
pub struct Cloud {
    typed: HashMap<Field, String>,
    accounts: Option<Value>,
    status: Option<Value>,
    overview: Option<Value>,
    versions: Option<(String, Value)>,
    job: Option<Job>,
    queue: VecDeque<Waiting>,
    jobs: u64,
    progress: String,
    /// The same as a part of 1, if it is known.
    part: Option<f32>,
    problem: Option<String>,
    note: Option<String>,
    /// Deletions the user must agree to.
    confirm: Option<String>,
    code: Option<(String, String)>,
    /// The private repositories an account allows, once they are known.
    repositories: Option<(String, Vec<String>)>,
    /// The chosen sync folder already has notes of BedRock.
    is_place_used: bool,
    /// WebDAV, S3 and tokens are shown.
    is_advanced: bool,
    encrypt: bool,
    create: bool,
    pub log_open: bool,
    is_asking: bool,
    last_change: Option<Instant>,
    last_sync: Option<Instant>,
    /// The vault whose status was asked for.
    asked: Option<PathBuf>,
    /// Commands a test would have started.
    #[cfg(test)]
    pub started: Vec<(Vec<String>, String)>,
}

impl Cloud {
    /// A note was saved or changed.
    pub fn touch(&mut self) {
        self.last_change = Some(Instant::now());
    }

    fn typed(&self, field: Field) -> &str {
        self.typed.get(&field).map_or("", String::as_str)
    }

    /// Takes a secret out, so that it is not kept longer than needed.
    fn take(&mut self, field: Field) -> String {
        self.typed.remove(&field).unwrap_or_default()
    }

    fn connection(&self) -> Option<&Value> {
        self.status.as_ref()?.get("connection").filter(|connection| **connection != Value::Null)
    }

    fn accounts(&self) -> &[Value] {
        self.accounts.as_ref().map_or(&[], |accounts| accounts.list("accounts"))
    }

    fn is_busy_with(&self, name: &str) -> bool {
        self.job.as_ref().is_some_and(|job| job.name == name)
    }
}

pub(super) fn program() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name("bedrock-cloud.exe");
    path.is_file().then_some(path)
}

fn is_on(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value.list(key).iter().map(super::base::show).collect()
}

/// Puts a command at the end of the line. One runs at a time.
pub fn run(app: &mut App, name: &'static str, args: &[&str], input: String) -> Task<Message> {
    run_as(app, name, name, args, input)
}

/// The same for a command that is known here by another name than its first word.
pub fn run_as(app: &mut App, name: &'static str, word: &str, args: &[&str], input: String) -> Task<Message> {
    let mut all = vec![word.to_string()];
    all.extend(args.iter().map(ToString::to_string));
    app.extra.cloud.queue.push_back(Waiting { name, args: all, input });
    start_next(app)
}

/// A command with this name is running.
pub fn is_running(app: &App, name: &str) -> bool {
    app.extra.cloud.is_busy_with(name)
}

fn run_for_vault(app: &mut App, name: &'static str, args: &[&str], input: String) -> Task<Message> {
    let root = app.vault_root.to_string_lossy().into_owned();
    run(app, name, &[&["--vault", root.as_str()], args].concat(), input)
}

fn start_next(app: &mut App) -> Task<Message> {
    let cloud = &mut app.extra.cloud;
    if cloud.job.is_some() {
        return Task::none();
    }
    let Some(waiting) = cloud.queue.pop_front() else {
        return Task::none();
    };
    #[cfg(test)]
    {
        cloud.started.push((waiting.args, waiting.input));
        let _ = waiting.name;
        Task::none()
    }
    #[cfg(not(test))]
    {
        let name = waiting.name;
        let task = start(cloud, waiting);
        if ["skills", skills_hub::DOWNLOADS, connect::JOB].contains(&name)
            && cloud.job.is_none()
            && let Some(problem) = cloud.problem.take()
        {
            if name == connect::JOB { app.extra.connect.problem = Some(problem) } else { skills_hub::failed(app, &problem) }
        }
        task
    }
}

#[cfg_attr(test, allow(dead_code))]
fn start(cloud: &mut Cloud, waiting: Waiting) -> Task<Message> {
    cloud.jobs += 1;
    let number = cloud.jobs;
    let Some(program) = program() else {
        cloud.problem = Some("bedrock-cloud.exe is missing beside BedRock".to_string());
        cloud.queue.clear();
        return Task::none();
    };
    let mut command = Command::new(program);
    command.args(&waiting.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            cloud.problem = Some(format!("bedrock-cloud.exe could not be started: {err}"));
            return Task::none();
        }
    };
    let (input, output) = (child.stdin.take(), child.stdout.take());
    let child = Arc::new(Mutex::new(Some(child)));
    cloud.job = Some(Job { number, name: waiting.name, child: child.clone() });
    cloud.progress.clear();
    cloud.part = None;
    let (tx, rx) = mpsc::unbounded();
    let _ = std::thread::Builder::new().name("cloud".into()).spawn(move || {
        if let Some(mut input) = input {
            let _ = input.write_all(waiting.input.as_bytes()).and_then(|()| input.write_all(b"\n"));
        }
        for line in output.into_iter().flat_map(|output| BufReader::new(output).lines()).map_while(Result::ok) {
            let _ = tx.unbounded_send(Event::Said(number, line));
        }
        // The lock is not held while waiting, so that the job can still be stopped.
        let child = child.lock().ok().and_then(|mut child| child.take());
        let is_ok = child.and_then(|mut child| child.wait().ok()).is_some_and(|status| status.success());
        let _ = tx.unbounded_send(Event::Ended(number, is_ok));
    });
    Task::run(rx, Message::Cloud)
}

/// Asks for the state of the accounts and the vault.
pub fn refresh(app: &mut App) -> Task<Message> {
    app.extra.cloud.asked = Some(app.vault_root.clone());
    Task::batch([
        run(app, "accounts", &[], String::new()),
        run_for_vault(app, "status", &[], String::new()),
    ])
}

/// Called twice a second. Starts a sync when it is time for one.
pub fn tick(app: &mut App) -> Task<Message> {
    if app.extra.cloud.asked.as_ref() != Some(&app.vault_root) {
        // Another vault: nothing of the last one counts.
        let keep = std::mem::take(&mut app.extra.cloud);
        app.extra.cloud.jobs = keep.jobs;
        app.extra.cloud.asked = Some(app.vault_root.clone());
        let is_connected = sync_info::vault_dir(&app.vault_root).is_some_and(|dir| dir.join("sync.json").is_file());
        return if is_connected { run_for_vault(app, "status", &[], String::new()) } else { Task::none() };
    }
    let cloud = &app.extra.cloud;
    let is_auto = cloud.connection().is_some_and(|connection| is_on(connection, "auto"));
    if !is_auto || cloud.job.is_some() || cloud.confirm.is_some() || app.extra.loading.is_some() {
        return Task::none();
    }
    let is_quiet = cloud.last_change.is_some_and(|time| time.elapsed() >= AFTER_CHANGE);
    let is_late = cloud.last_sync.is_none_or(|time| time.elapsed() >= EVERY);
    // Without a network, only the slow rhythm is used.
    let is_offline = cloud.status.as_ref().and_then(|status| status.get("last")).is_some_and(|last| is_on(last, "offline"));
    if is_late || is_quiet && !is_offline { sync(app, false) } else { Task::none() }
}

fn sync(app: &mut App, allow_deletes: bool) -> Task<Message> {
    if app.extra.cloud.is_busy_with("sync") {
        return Task::none();
    }
    super::flush_all_pending_saves(app);
    let cloud = &mut app.extra.cloud;
    cloud.confirm = None;
    cloud.last_change = None;
    cloud.last_sync = Some(Instant::now());
    let args: &[&str] = if allow_deletes { &["--allow-deletes"] } else { &[] };
    run_for_vault(app, "sync", args, String::new())
}

/// Syncs, or shows how to connect a vault that has no sync yet.
pub fn sync_message(app: &App) -> Message {
    match app.extra.cloud.connection() {
        Some(_) => send(Event::Sync(false)),
        None => Message::OpenSettingsAt(SettingsTab::Sync),
    }
}

fn json(value: &Value) -> String {
    data::write_json(value)
}

fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(entries.iter().map(|(key, value)| (key.to_string(), value.clone())).collect())
}

fn change_filter(app: &mut App, key: &str, value: Value) -> Task<Message> {
    let Some(mut filter) = app.extra.cloud.connection().and_then(|connection| connection.get("filter")).cloned() else {
        return Task::none();
    };
    filter.set(key, value);
    // Shown at once; the answer brings the saved settings.
    if let Some(Value::Map(entries)) = app.extra.cloud.status.as_mut()
        && let Some((_, connection)) = entries.iter_mut().find(|(key, _)| key == "connection")
    {
        connection.set("filter", filter.clone());
    }
    run_for_vault(app, "options", &[], json(&map(&[("filter", filter)])))
}

fn change_site(app: &mut App, key: &str, value: Value) -> Task<Message> {
    run_for_vault(app, "publish-options", &[], json(&map(&[(key, value)])))
}

/// The file that marks a place BedRock syncs with.
const PLACE_MARKER: &str = ".bedrock-sync.json";

/// The first folder that has room for this vault: `BedRock Sync` and the name of the vault.
fn suggested_place(vault: &Path, bases: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let name = vault.file_name()?;
    bases.map(|base| base.join("BedRock Sync").join(name)).find(|place| !place.starts_with(vault) && !vault.starts_with(place))
}

/// The chosen folder, or a new one in it if it has other files.
fn free_place(folder: PathBuf) -> PathBuf {
    let is_free = folder.join(PLACE_MARKER).is_file() || std::fs::read_dir(&folder).is_ok_and(|mut files| files.next().is_none());
    if is_free { folder } else { folder.join("BedRock Sync") }
}

impl Cloud {
    fn set_place(&mut self, place: PathBuf) {
        self.is_place_used = place.join(PLACE_MARKER).is_file();
        self.typed.insert(Field::Target, place.to_string_lossy().into_owned());
    }

    /// The ID that BedRock has or the user typed. Empty if the one used last is to be taken.
    fn app_id(&self, way: SignIn) -> String {
        match way {
            SignIn::Google => self.typed(Field::GoogleId).trim().to_string(),
            _ => GITHUB_CLIENT_ID.to_string(),
        }
    }

    /// Whether this account signed in through BedRock's GitHub App, not with a token.
    fn uses_app(&self, id: &str) -> bool {
        let has_app = |account: &Value| account.get("values").is_some_and(|values| !values.text("client_id").is_empty());
        id.starts_with("github:") && self.accounts().iter().any(|account| account.text("id") == id && has_app(account))
    }

    /// Takes the only repository, or the one with the usual name.
    fn found(&mut self, account: String, repositories: Vec<String>) {
        if account == self.typed(Field::Account) && !repositories.iter().any(|name| name == self.typed(Field::Target)) {
            let usual = repositories.iter().find(|name| name.ends_with("/bedrock-notes"));
            let chosen = if let [only] = repositories.as_slice() { Some(only) } else { usual };
            self.typed.insert(Field::Target, chosen.cloned().unwrap_or_default());
        }
        self.repositories = Some((account, repositories));
    }

    fn has_account(&self, kind: &str) -> bool {
        self.accounts().iter().any(|account| account.text("kind") == kind)
    }

    /// Whether the browser can be opened at once.
    pub fn knows_app(&self, way: SignIn) -> bool {
        let kind = if way == SignIn::Google { "google" } else { "github" };
        let is_saved = self.accounts.as_ref().is_some_and(|said| strings(said, "apps").iter().any(|app| app == kind));
        is_saved || !self.app_id(way).is_empty()
    }

    /// Opens a sign-in page. Only those of GitHub and Google.
    fn open_page(&mut self, url: &str) {
        let is_known = ["https://github.com/login/", "https://accounts.google.com/"].iter().any(|page| url.starts_with(page));
        if is_known && !cfg!(test) {
            super::platform::open_address(url).unwrap_or_else(|problem| self.problem = Some(problem));
        }
    }
}

fn sign_in(app: &mut App, way: SignIn) -> Task<Message> {
    let cloud = &mut app.extra.cloud;
    let get = |field| cloud.typed(field).trim().to_string();
    let (args, secret): (Vec<String>, Field) = match way {
        SignIn::GitHubToken => (vec!["github-token".into()], Field::Token),
        SignIn::GitHubCode | SignIn::Google => {
            let (name, secret) = if way == SignIn::Google { ("google", Field::GoogleSecret) } else { ("github", Field::Token) };
            let mut args = vec![name.to_string()];
            // Without an ID the one used last is taken.
            let id = cloud.app_id(way);
            if !id.is_empty() {
                args.extend(["--client-id".to_string(), id]);
            }
            (args, secret)
        }
        SignIn::WebDav => (
            vec!["webdav".into(), "--url".into(), get(Field::DavUrl), "--user".into(), get(Field::DavUser)],
            Field::DavPassword,
        ),
        SignIn::S3 => {
            let fields = [
                ("--endpoint", Field::S3Endpoint),
                ("--region", Field::S3Region),
                ("--bucket", Field::S3Bucket),
                ("--key", Field::S3Key),
            ];
            let fields = fields.into_iter().filter(|(_, field)| !get(*field).is_empty());
            let mut args = vec!["s3".to_string()];
            args.extend(fields.flat_map(|(name, field)| [name.to_string(), get(field)]));
            (args, Field::S3Secret)
        }
    };
    let secret = cloud.take(secret);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run(app, "sign-in", &args, secret)
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let cloud = &mut app.extra.cloud;
    match event {
        Event::Said(number, line) => {
            if cloud.job.as_ref().is_some_and(|job| job.number == number)
                && let Some(said) = data::parse_json(&line)
            {
                if cloud.is_busy_with("skills") {
                    return skills_hub::listen(app, &said);
                }
                if cloud.is_busy_with(skills_hub::DOWNLOADS) {
                    skills_hub::listen_downloads(app, &said);
                    return Task::none();
                }
                if cloud.is_busy_with(connect::JOB) {
                    connect::listen(app, &said);
                    return Task::none();
                }
                return listen(app, said);
            }
        }
        Event::Ended(number, is_ok) => {
            let Some(job) = cloud.job.take_if(|job| job.number == number) else {
                return Task::none();
            };
            cloud.progress.clear();
    cloud.part = None;
            cloud.code = None;
            if job.name == "skills" {
                let next = skills_hub::ended(app, is_ok);
                return Task::batch([next, start_next(app)]);
            }
            if job.name == skills_hub::DOWNLOADS {
                let next = skills_hub::download_more(app);
                return Task::batch([next, start_next(app)]);
            }
            if job.name == connect::JOB {
                if !is_ok {
                    app.extra.connect.problem.get_or_insert_with(|| "This stopped without an answer".to_string());
                }
                return start_next(app);
            }
            if !is_ok && cloud.problem.is_none() && cloud.confirm.is_none() {
                cloud.problem = Some("This stopped without an answer".to_string());
            }
            if job.name == "sign-in" && is_ok {
                // The next step is filled in by itself.
                let next = update(app, Event::FindRepositories);
                return Task::batch([next, start_next(app)]);
            }
            if job.name == "sync" {
                // Problems of a sync are in its status and log.
                cloud.problem = None;
                app.extra.has_new_files = true;
                let status = run_for_vault(app, "status", &[], String::new());
                return Task::batch([status, start_next(app)]);
            }
            return start_next(app);
        }
        Event::Typed(field, value) => {
            let is_new_account = field == Field::Account && cloud.typed(field) != value;
            cloud.typed.insert(field, value);
            if field == Field::Target || is_new_account {
                cloud.is_place_used = false;
            }
            // The name of a place means nothing in another account.
            if is_new_account {
                cloud.typed.remove(&Field::Target);
                let next = if cloud.typed(Field::Account) == "folder" { Event::SuggestPlace } else { Event::FindRepositories };
                return update(app, next);
            }
        }
        Event::FindRepositories => {
            let account = cloud.typed(Field::Account).to_string();
            if cloud.uses_app(&account) && !cloud.is_busy_with(REPOSITORIES) {
                return run(app, REPOSITORIES, &["--account", &account], String::new());
            }
        }
        Event::SuggestPlace => {
            let bases = [std::env::var_os("OneDrive").map(PathBuf::from), super::platform::documents()];
            let place = suggested_place(&app.vault_root, bases.into_iter().flatten());
            app.extra.cloud.set_place(place.unwrap_or_default());
        }
        Event::PickPlace => {
            let (send, chosen) = oneshot::channel();
            // The dialog blocks, so it gets its own thread.
            let _ = std::thread::Builder::new().spawn(move || send.send(super::platform::pick_folder("Choose the folder for your notes")));
            return Task::perform(chosen, |folder| Message::Cloud(Event::PickedPlace(folder.ok().flatten())));
        }
        Event::PickedPlace(None) => {}
        Event::PickedPlace(Some(folder)) => {
            let place = free_place(folder);
            cloud.problem = None;
            if place.starts_with(&app.vault_root) || app.vault_root.starts_with(&place) {
                cloud.problem = Some("This folder belongs to your notes. Choose one outside of them".to_string());
            } else {
                cloud.set_place(place);
            }
        }
        Event::SaveIdentity => {
            let (name, handle) = (cloud.typed(Field::Name).to_string(), cloud.typed(Field::Handle).to_string());
            return run(app, "identity", &["--name", &name, "--handle", &handle], String::new());
        }
        Event::ToggleAdvanced => cloud.is_advanced = !cloud.is_advanced,
        Event::Open(way) => {
            if !cloud.knows_app(way) {
                // Its ID is typed there.
                cloud.is_advanced = true;
                return Task::none();
            }
            return update(app, Event::SignIn(way));
        }
        Event::SignIn(way) => {
            cloud.problem = None;
            return sign_in(app, way);
        }
        Event::SignOut(id) => return run(app, "sign-out", &[&id], String::new()),
        Event::Cancel => {
            cloud.queue.clear();
            if let Some(job) = cloud.job.take()
                && let Some(mut child) = job.child.lock().ok().and_then(|mut child| child.take())
            {
                let _ = child.kill();
                let _ = child.wait();
            }
            cloud.code = None;
            cloud.progress.clear();
    cloud.part = None;
        }
        Event::Encrypt(is_on) => cloud.encrypt = is_on,
        Event::Create(is_on) => cloud.create = is_on,
        Event::Connect => {
            cloud.problem = None;
            let account = cloud.typed(Field::Account).to_string();
            if account.is_empty() {
                cloud.problem = Some("Choose where the notes should go first".to_string());
                return Task::none();
            }
            let (target, device) = (cloud.typed(Field::Target).trim().to_string(), cloud.typed(Field::Device).trim().to_string());
            let mut args = vec!["--account", account.as_str(), "--target", target.as_str()];
            if !device.is_empty() {
                args.extend(["--device", device.as_str()]);
            }
            if cloud.uses_app(&account) && target.is_empty() {
                cloud.problem = Some("Choose the repository for your notes first".to_string());
                return Task::none();
            }
            let is_github = account.starts_with("github:") && !cloud.uses_app(&account);
            args.extend(cloud.encrypt.then_some("--encrypt"));
            args.extend((cloud.create && is_github).then_some("--create"));
            let passphrase = cloud.take(Field::Passphrase);
            return run_for_vault(app, "connect", &args, passphrase);
        }
        Event::Disconnect => return run_for_vault(app, "disconnect", &[], String::new()),
        Event::Sync(allow_deletes) => {
            super::close_palette(app);
            return sync(app, allow_deletes);
        }
        Event::Filter(key, value) => return change_filter(app, key, value),
        Event::Auto(is_on) => return run_for_vault(app, "options", &[], json(&map(&[("auto", Value::Bool(is_on))]))),
        Event::AddExcluded | Event::AddSiteFolder => {
            let is_site = matches!(event, Event::AddSiteFolder);
            let typed = cloud.take(if is_site { Field::SiteFolder } else { Field::Excluded });
            let Some(folder) = crate::vault_config::clean_folder(&typed).filter(|folder| !folder.is_empty()) else {
                return Task::none();
            };
            let mut folders = if is_site { site_folders(cloud) } else { excluded(cloud) };
            if !folders.contains(&folder) {
                folders.push(folder);
            }
            return set_folders(app, is_site, folders);
        }
        Event::RemoveExcluded(folder) => {
            let folders = excluded(cloud).into_iter().filter(|known| *known != folder).collect();
            return set_folders(app, false, folders);
        }
        Event::RemoveSiteFolder(folder) => {
            let folders = site_folders(cloud).into_iter().filter(|known| *known != folder).collect();
            return set_folders(app, true, folders);
        }
        Event::ToggleLog => {
            cloud.log_open = !cloud.log_open;
            if cloud.log_open {
                return run_for_vault(app, "status", &[], String::new());
            }
        }
        Event::Site(key, value) => return change_site(app, key, value),
        Event::ShowOverview => {
            super::flush_all_pending_saves(app);
            return run_for_vault(app, "publish", &["--list"], String::new());
        }
        Event::AskPublish(is_asking) => cloud.is_asking = is_asking,
        Event::Publish => {
            cloud.is_asking = false;
            cloud.problem = None;
            super::flush_all_pending_saves(app);
            return run_for_vault(app, "publish", &["--deploy", "github-pages"], String::new());
        }
        Event::Export => {
            let out = cloud.typed(Field::SiteOut).trim().to_string();
            cloud.problem = None;
            super::flush_all_pending_saves(app);
            return run_for_vault(app, "publish", &["--out", &out], String::new());
        }
        Event::History => {
            cloud.versions = None;
            let Some(note) = app.selected_note.clone() else {
                return Task::none();
            };
            super::flush_all_pending_saves(app);
            let note = crate::vault_config::relative(&app.vault_root, &note);
            return run_for_vault(app, "history", &["--note", &note], String::new());
        }
        Event::Restore(id) => {
            let Some((note, _)) = cloud.versions.clone() else {
                return Task::none();
            };
            return run_for_vault(app, "version", &["--note", &note, "--id", &id], String::new());
        }
        Event::CloseMessage => {
            cloud.problem = None;
            cloud.note = None;
            cloud.confirm = None;
        }
    }
    Task::none()
}

fn excluded(cloud: &Cloud) -> Vec<String> {
    cloud.connection().and_then(|connection| connection.get("filter")).map(|filter| strings(filter, "excluded")).unwrap_or_default()
}

fn site_folders(cloud: &Cloud) -> Vec<String> {
    cloud.overview.as_ref().and_then(|overview| overview.get("options")).map(|options| strings(options, "included")).unwrap_or_default()
}

fn set_folders(app: &mut App, is_site: bool, folders: Vec<String>) -> Task<Message> {
    let folders = Value::List(folders.into_iter().map(Value::Text).collect());
    if is_site { change_site(app, "included", folders) } else { change_filter(app, "excluded", folders) }
}

/// One line from `bedrock-cloud`.
fn listen(app: &mut App, said: Value) -> Task<Message> {
    let cloud = &mut app.extra.cloud;
    let text_of = |key: &str| said.text(key).to_string();
    match said.text("event") {
        "accounts" => {
            let identity = said.get("identity").cloned().unwrap_or_default();
            for (field, key) in [(Field::Name, "name"), (Field::Handle, "handle")] {
                cloud.typed.entry(field).or_insert_with(|| identity.text(key).to_string());
            }
            // With one account there is nothing to choose.
            if let [only] = said.list("accounts")
                && !cloud.typed.contains_key(&Field::Account)
            {
                cloud.typed.insert(Field::Account, only.text("id").to_string());
            }
            cloud.accounts = Some(said);
        }
        "status" => {
            cloud.status = Some(said);
            let is_shown = app.settings_open && app.settings_tab == SettingsTab::Sync;
            if is_shown && cloud.connection().is_none() {
                return update(app, Event::FindRepositories);
            }
        }
        "repositories" => cloud.found(text_of("account"), strings(&said, "repos")),
        "overview" => {
            let options = said.get("options").cloned().unwrap_or_default();
            for (field, key) in [
                (Field::SiteTitle, "title"),
                (Field::SiteAbout, "description"),
                (Field::SiteRepo, "repo"),
                (Field::SiteDomain, "domain"),
            ] {
                cloud.typed.entry(field).or_insert_with(|| options.text(key).to_string());
            }
            cloud.overview = Some(said);
        }
        "progress" => {
            let (done, all) = (said.number("done"), said.number("all"));
            cloud.part = (all > 0.0).then(|| (done / all) as f32);
            cloud.progress = if all > 0.0 { format!("{} {done} of {all}", said.text("text")) } else { text_of("text") };
        }
        "waiting" => cloud.progress = format!("{}: {} s", said.text("text"), said.number("seconds")),
        "code" => {
            let code = text_of("code");
            cloud.code = Some((code.clone(), text_of("url")));
            cloud.open_page(said.text("url"));
            return iced::clipboard::write(code);
        }
        "browser" => cloud.open_page(said.text("url")),
        "error" => cloud.problem = Some(text_of("text")),
        "confirm" => cloud.confirm = Some(text_of("text")),
        "published" => {
            let place = [said.text("url"), said.text("folder")].into_iter().find(|place| !place.is_empty()).unwrap_or_default();
            cloud.note = Some(format!("Published {} notes: {place}", said.number("notes")));
            return run_for_vault(app, "publish", &["--list"], String::new());
        }
        "history" => cloud.versions = Some((text_of("note"), said)),
        "version" => {
            let path: PathBuf = app.vault_root.join(said.text("note")).components().collect();
            if app.selected_note.as_ref() == Some(&path) {
                super::restore_text(app, said.text("text"), "Restored the version from the cloud");
            }
        }
        _ => {}
    }
    Task::none()
}

// ---- Views

fn send(event: Event) -> Message {
    Message::Cloud(event)
}

fn input<'a>(app: &'a App, field: Field, hint: &'a str, width: f32) -> text_input::TextInput<'a, Message> {
    let is_secret = matches!(
        field,
        Field::Token | Field::GoogleSecret | Field::DavPassword | Field::S3Secret | Field::Passphrase
    );
    text_input(hint, app.extra.cloud.typed(field))
        .on_input(move |typed| send(Event::Typed(field, typed)))
        .secure(is_secret)
        .size(12)
        .padding([6, 8])
        .width(width)
        .style(theme::framed_input)
}

fn action<'a>(label: &'a str, event: Option<Event>) -> Element<'a, Message> {
    button(text(label).size(12)).padding([5, 12]).style(theme::ghost_button_active).on_press_maybe(event.map(send)).into()
}

/// The one button to press next.
fn main_action<'a>(label: &'a str, event: Option<Event>) -> Element<'a, Message> {
    button(text(label).size(13)).padding([8, 16]).style(theme::primary_button).on_press_maybe(event.map(send)).into()
}

fn danger<'a>(label: &'a str, event: Event) -> Element<'a, Message> {
    button(text(label).size(12)).padding([5, 12]).style(theme::ghost_destructive_button).on_press(send(event)).into()
}

fn link<'a>(label: &'a str, url: &str) -> Element<'a, Message> {
    button(text(label).size(12)).padding([5, 8]).style(theme::link_button).on_press(Message::OpenLink(url.to_string())).into()
}

/// What runs, what went wrong, and questions. The same on all three pages.
/// Sync waits for this answer when many files would be deleted.
fn deletion_question<'a>(question: &str, p: PaletteTokens) -> Element<'a, Message> {
    column![
        text(format!("Is this right? {question}.")).size(12).color(p.warning),
        text("Copies are kept for 30 days, notes also in their version history.").size(11).color(p.text_quiet),
        row![danger("Yes, delete them", Event::Sync(true)), action("No", Some(Event::CloseMessage))].spacing(6),
    ]
    .spacing(8)
    .into()
}

fn messages<'a>(app: &'a App, p: PaletteTokens) -> Vec<Element<'a, Message>> {
    let cloud = &app.extra.cloud;
    let mut out: Vec<Element<'a, Message>> = Vec::new();
    let mut card = |content: Element<'a, Message>| {
        out.push(container(content).padding(12).width(Length::Fill).style(theme::callout_container).into());
    };
    if let Some((code, url)) = &cloud.code {
        card(
            column![
                text("Paste this code on the GitHub page in your browser. It is already copied.").size(12).color(p.text_muted),
                text(code.as_str()).size(26).font(iced::Font::MONOSPACE).color(p.text_primary),
                row![
                    button(text("Copy the code").size(12))
                        .padding([5, 12])
                        .style(theme::ghost_button_active)
                        .on_press(Message::CopyText(code.clone())),
                    link("Open the page again", url),
                    danger("Cancel", Event::Cancel),
                ]
                .spacing(6),
            ]
            .spacing(8)
            .into(),
        );
    } else if let Some(job) = cloud.job.as_ref().filter(|job| matches!(job.name, "connect" | "sign-in" | "publish")) {
        let what = match job.name {
            "connect" => "Connecting",
            "sign-in" => "Waiting for the sign-in",
            _ => "Working on the website",
        };
        let label = if cloud.progress.is_empty() { format!("{what}…") } else { format!("{what}: {}", cloud.progress) };
        card(row![text(label).size(12).color(p.text_primary).width(Length::Fill), danger("Stop", Event::Cancel)].align_y(Alignment::Center).into());
    }
    if let Some(question) = &cloud.confirm {
        card(deletion_question(question, p));
    }
    for (message, color) in [(&cloud.problem, p.danger), (&cloud.note, p.success)] {
        if let Some(message) = message {
            card(
                row![text(message.as_str()).size(12).color(color).width(Length::Fill), action("OK", Some(Event::CloseMessage))]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .into(),
            );
        }
    }
    if program().is_none() && !cfg!(test) {
        card(text("bedrock-cloud.exe is missing beside BedRock, so this page does not work.").size(12).color(p.danger).into());
    }
    out
}

/// A row with fields below its text.
fn form<'a>(label: &'a str, about: &'a str, fields: Vec<Element<'a, Message>>, p: PaletteTokens) -> Element<'a, Message> {
    column![
        text(label).size(13).color(p.text_primary),
        text(about).size(12).color(p.text_muted),
        iced::widget::Row::with_children(fields).spacing(6).align_y(Alignment::Center).wrap(),
    ]
    .spacing(6)
    .padding([13, 0])
    .into()
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "github" => "GitHub",
        "google" => "Google Drive",
        "webdav" => "WebDAV",
        "s3" => "S3",
        _ => "Folder",
    }
}

/// The accounts that are signed in, and the name for the history.
fn account_rows<'a>(app: &'a App, p: PaletteTokens) -> Vec<Element<'a, Message>> {
    let account = |account: &'a Value| {
        let label = text(format!("Signed in: {} {}", kind_name(account.text("kind")), account.text("name"))).size(13).color(p.text_primary);
        let detail = text(account.text("detail")).size(12).color(p.text_quiet);
        let sign_out = danger("Sign out", Event::SignOut(account.text("id").to_string()));
        row![column![label, detail].spacing(2).width(Length::Fill), sign_out].align_y(Alignment::Center).padding([10, 0]).into()
    };
    let mut rows: Vec<Element<'a, Message>> = app.extra.cloud.accounts().iter().map(account).collect();
    let name = vec![
        input(app, Field::Name, "Name", 170.0).into(),
        input(app, Field::Handle, "Short name", 120.0).into(),
        action("Save", Some(Event::SaveIdentity)),
    ];
    rows.push(form("Your name", "Shown in the history of your notes.", name, p));
    rows
}

/// The fields for what Google knows BedRock by.
fn google_id_row<'a>(app: &'a App, p: PaletteTokens) -> Element<'a, Message> {
    let cloud = &app.extra.cloud;
    let sign_in = action("Sign in", Some(Event::Open(SignIn::Google)).filter(|_| cloud.job.is_none() && cloud.knows_app(SignIn::Google)));
    let fields = vec![
        input(app, Field::GoogleId, "Client ID", 230.0).into(),
        input(app, Field::GoogleSecret, "Client secret", 150.0).into(),
        sign_in,
        link("Google Cloud", "https://console.cloud.google.com/auth/clients"),
    ];
    form("Google ID", "Google Drive is another place for your notes. Its sign-in needs these two once, from Google Cloud.", fields, p)
}

/// Places for notes that need technical knowledge.
///
/// `first` are the options of the page itself.
fn advanced_rows<'a>(app: &'a App, first: Vec<Element<'a, Message>>, p: PaletteTokens) -> Vec<Element<'a, Message>> {
    let cloud = &app.extra.cloud;
    let can = |event| Some(event).filter(|_| cloud.job.is_none());
    let toggle = action(if cloud.is_advanced { "Hide" } else { "Show" }, Some(Event::ToggleAdvanced));
    let mut rows = vec![settings::setting_row("More options", "Encryption, accounts, which files to sync, and other places. Most people need none of this.", p, toggle)];
    if !cloud.is_advanced {
        return rows;
    }
    rows.extend(first);
    rows.extend(account_rows(app, p));
    rows.push(google_id_row(app, p));
    rows.push(form(
        "WebDAV",
        "Nextcloud and many other servers. Use an app password if the server offers one.",
        vec![
            input(app, Field::DavUrl, "https://…", 210.0).into(),
            input(app, Field::DavUser, "User", 110.0).into(),
            input(app, Field::DavPassword, "Password", 130.0).into(),
            action("Add", can(Event::SignIn(SignIn::WebDav))),
        ],
        p,
    ));
    rows.push(form(
        "S3 storage",
        "Cloudflare R2, Backblaze B2, MinIO, AWS and others.",
        vec![
            input(app, Field::S3Endpoint, "https://…", 210.0).into(),
            input(app, Field::S3Region, "Region", 90.0).into(),
            input(app, Field::S3Bucket, "Bucket", 110.0).into(),
            input(app, Field::S3Key, "Access key", 130.0).into(),
            input(app, Field::S3Secret, "Secret key", 130.0).into(),
            action("Add", can(Event::SignIn(SignIn::S3))),
        ],
        p,
    ));
    rows.push(form(
        "GitHub with a token",
        "Make a fine-grained token for one private repository, with \"Contents: Read and write\". For websites also \"Pages\" and \"Administration\".",
        vec![
            input(app, Field::Token, "github_pat_…", 230.0).into(),
            action("Sign in", can(Event::SignIn(SignIn::GitHubToken))),
            link("Make a token", "https://github.com/settings/personal-access-tokens/new"),
        ],
        p,
    ));
    rows
}

fn choice<'a>(label: String, is_active: bool, event: Event) -> Element<'a, Message> {
    button(text(label).size(12)).padding([5, 10]).style(theme::nav_pill_button(is_active)).on_press(send(event)).into()
}

/// `2026-12-31 10:20` in the time of this computer.
pub(super) fn when(seconds: f64) -> String {
    let seconds = seconds as i64 + templates::utc_offset_seconds();
    let (year, month, day) = templates::date_of_day(seconds.div_euclid(86_400));
    let clock = seconds.rem_euclid(86_400);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", clock / 3600, clock / 60 % 60)
}

pub fn sync_rows<'a>(app: &'a App, p: PaletteTokens, query: &str) -> Vec<Element<'a, Message>> {
    let cloud = &app.extra.cloud;
    if !query.is_empty() {
        // Only the way to the page is searched, because it looks different when connected.
        let is_found = settings::matches_query(query, SettingsTab::Sync.label(), "Sync", "Keep this vault the same on all devices, encrypted if you want, with GitHub, Google Drive, WebDAV, S3 storage or a token. Account, sign in, sign out, your name");
        let open = action_to("Open", SettingsTab::Sync);
        return if is_found { vec![settings::setting_row("Sync", "Keep this vault the same on all devices.", p, open)] } else { Vec::new() };
    }
    let mut rows = messages(app, p);
    let Some(connection) = cloud.connection() else {
        rows.extend(connect_rows(app, p));
        rows.extend(advanced_rows(app, connect_options(app, p), p));
        return rows;
    };
    let place = match connection.text("account") {
        "folder" => format!("Folder {}", connection.text("target")),
        account => format!("{}: {}", kind_name(account.split(':').next().unwrap_or_default()), connection.text("target")),
    };
    let place = if is_on(connection, "encrypted") { format!("{place} · encrypted") } else { place };
    let last = cloud.status.as_ref().and_then(|status| status.get("last")).filter(|last| **last != Value::Null);
    let is_syncing = cloud.is_busy_with("sync");
    let state = match last {
        _ if is_syncing => if cloud.progress.is_empty() { "Looking for changes…".to_string() } else { cloud.progress.clone() },
        None => "Not synced yet".to_string(),
        Some(last) if is_on(last, "ok") => format!("Synced {} · {} files", when(last.number("time")), last.number("files")),
        Some(last) => format!("{}: {}", when(last.number("time")), last.text("problem")),
    };
    let kind = connection.text("account").split(':').next().unwrap_or_default();
    let has_ended = !is_syncing && matches!(kind, "github" | "google") && last.is_some_and(|last| last.text("problem").contains("Sign in again"));
    let is_problem = !is_syncing && last.is_some_and(|last| !is_on(last, "ok"));
    rows.push(
        container(
            row![
                column![
                    text(place).size(13).color(p.text_primary),
                    text(state).size(12).color(if is_problem { p.warning } else { p.text_muted }),
                ]
                .push(cloud.part.filter(|_| is_syncing).map(|part| progress_line(part, 260.0, p)))
                .spacing(5)
                .width(Length::Fill),
                has_ended.then(|| sign_in_again(cloud, kind)).unwrap_or_else(|| Space::new().into()),
                if is_syncing { action("Stop", Some(Event::Cancel)) } else { action("Sync now", Some(Event::Sync(false)).filter(|_| cloud.job.is_none())) },
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([10, 0])
        .into(),
    );
    let switch = |label: &'static str, about: &'static str, is_active: bool, event: Event| {
        settings::setting_row(label, about, p, settings::toggle_switch(is_active, p, send(event)))
    };
    let auto = is_on(connection, "auto");
    rows.push(switch("Sync by itself", "Half a minute after you stop writing, and every five minutes.", auto, Event::Auto(!auto)));
    let filter = connection.get("filter").unwrap_or(&Value::Null);
    let mut options = vec![settings::setting_row("Turn off sync", "Your notes stay on both sides. Only the connection ends.", p, danger("Turn off", Event::Disconnect))];
    for (key, label, about) in [
        ("images", "Pictures", "PNG, JPG, GIF, WebP, SVG and others."),
        ("pdf", "PDF files", "Also scans and papers."),
        ("audio", "Audio", "MP3, WAV, M4A and others."),
        ("video", "Video", "Can be very large. GitHub is not made for it."),
        ("other", "All other files", "Everything that is not hidden and not in a package folder."),
        ("settings", "Vault settings", "Folder colors, hidden folders and rules for AI tools."),
    ] {
        options.push(switch(label, about, is_on(filter, key), Event::Filter(key, Value::Bool(!is_on(filter, key)))));
    }
    let size = filter.number("max_mb");
    let step = |to: f64| send(Event::Filter("max_mb", Value::Number(to.clamp(1.0, 95.0))));
    let stepper = settings::stepper(format!("{size} MB"), step(if size <= 5.0 { size - 1.0 } else { size - 5.0 }), step(if size < 5.0 { size + 1.0 } else { size + 5.0 }), p);
    options.push(settings::setting_row("Largest file", "Larger files stay on this device.", p, stepper));
    options.push(folder_form("Folders that stay here", "Not uploaded and not downloaded on this device.", app, Field::Excluded, Event::AddExcluded, excluded(cloud), Event::RemoveExcluded, p));
    rows.extend(advanced_rows(app, options, p));
    rows
}

#[allow(clippy::too_many_arguments)]
fn folder_form<'a>(
    label: &'a str,
    about: &'a str,
    app: &'a App,
    field: Field,
    add: Event,
    folders: Vec<String>,
    remove: impl Fn(String) -> Event,
    p: PaletteTokens,
) -> Element<'a, Message> {
    let mut fields: Vec<Element<'a, Message>> =
        vec![input(app, field, "Folder", 200.0).on_submit(send(add.clone())).into(), action("Add", Some(add))];
    for folder in folders {
        fields.push(
            button(text(format!("{folder}  ×")).size(12)).padding([4, 9]).style(theme::ghost_button_active).on_press(send(remove(folder))).into(),
        );
    }
    form(label, about, fields, p)
}

fn action_to<'a>(label: &'a str, tab: SettingsTab) -> Element<'a, Message> {
    button(text(label).size(12)).padding([5, 12]).style(theme::ghost_button_active).on_press(Message::SetSettingsTab(tab)).into()
}

fn encrypt_rows<'a>(app: &'a App, p: PaletteTokens) -> Vec<Element<'a, Message>> {
    let cloud = &app.extra.cloud;
    let switch = settings::toggle_switch(cloud.encrypt, p, send(Event::Encrypt(!cloud.encrypt)));
    let about = "Locks the copy of your notes, so that not even GitHub or Google can read it.";
    let mut rows = vec![settings::setting_row("Encrypt everything", about, p, switch)];
    if cloud.encrypt {
        rows.push(form(
            "Passphrase",
            "A password you make up for your notes, with at least 12 characters. Your other computers ask for it. Nobody can bring it back if you lose it.",
            vec![input(app, Field::Passphrase, "Passphrase", 330.0).into()],
            p,
        ));
    }
    rows
}

/// What can be chosen before connecting, but does not have to be.
fn connect_options<'a>(app: &'a App, p: PaletteTokens) -> Vec<Element<'a, Message>> {
    let mut rows = if app.extra.cloud.encrypt { Vec::new() } else { encrypt_rows(app, p) };
    rows.push(form(
        "Name of this computer",
        "Only a label in the history, to see which computer changed a note. Empty for its Windows name.",
        vec![input(app, Field::Device, "Name", 200.0).into()],
        p,
    ));
    rows
}

/// For a sign-in that has ended. The new one takes its place.
fn sign_in_again<'a>(cloud: &Cloud, kind: &str) -> Element<'a, Message> {
    let way = if kind == "google" { SignIn::Google } else { SignIn::GitHubCode };
    action("Sign in again", Some(Event::Open(way)).filter(|_| cloud.job.is_none()))
}

/// The repository for the notes. BedRock finds those the user allowed, so there is nothing to type.
fn repository_row<'a>(app: &'a App, p: PaletteTokens) -> Element<'a, Message> {
    let cloud = &app.extra.cloud;
    let again = || action("Check again", Some(Event::FindRepositories).filter(|_| cloud.job.is_none()));
    let known = cloud.repositories.as_ref().filter(|(account, _)| account == cloud.typed(Field::Account));
    let Some((_, repositories)) = known else {
        if cloud.is_busy_with(REPOSITORIES) {
            return form("Repository", "Looking for the repositories you allowed…", Vec::new(), p);
        }
        return form("Repository", "BedRock could not look for your repositories.", vec![again(), sign_in_again(cloud, "github")], p);
    };
    if repositories.is_empty() {
        let fields = vec![link("Allow a repository", GITHUB_REPOSITORIES), again()];
        return form("Repository", "BedRock needs one private repository of yours. Allow it on GitHub, then check again.", fields, p);
    }
    let target = cloud.typed(Field::Target);
    let mut fields: Vec<Element<'a, Message>> = Vec::new();
    let is_long = repositories.len() > SHOWN_REPOSITORIES;
    if is_long {
        fields.push(input(app, Field::Target, "Type to search", 330.0).into());
    }
    let search = target.to_lowercase();
    let shown = repositories.iter().filter(|name| !is_long || name.to_lowercase().contains(&search)).take(SHOWN_REPOSITORIES);
    fields.extend(shown.map(|name| choice(name.clone(), name == target, Event::Typed(Field::Target, name.clone()))));
    fields.push(link("Allow another", GITHUB_REPOSITORIES));
    fields.push(again());
    let about = if repositories.len() == 1 { "Your notes go here. BedRock found it by itself." } else { "Choose where your notes go." };
    form("Repository", about, fields, p)
}

fn connect_rows<'a>(app: &'a App, p: PaletteTokens) -> Vec<Element<'a, Message>> {
    let cloud = &app.extra.cloud;
    let chosen = cloud.typed(Field::Account);
    let can = |event| Some(event).filter(|_| cloud.job.is_none());
    if chosen.is_empty() {
        let mut places: Vec<Element<'a, Message>> = Vec::new();
        for (kind, label, way) in [("github", "Sign in with GitHub", SignIn::GitHubCode), ("google", "Sign in with Google", SignIn::Google)] {
            if !cloud.has_account(kind) && cloud.knows_app(way) {
                places.push(main_action(label, can(Event::Open(way))));
            }
        }
        for account in cloud.accounts() {
            let label = format!("{}: {}", kind_name(account.text("kind")), account.text("name"));
            places.push(choice(label, false, Event::Typed(Field::Account, account.text("id").to_string())));
        }
        places.push(choice("Use a folder instead".into(), false, Event::Typed(Field::Account, "folder".into())));
        return vec![form(
            "Step 1 of 2: where should the copy go?",
            "Your notes stay on this computer. A private copy brings them to your other computers. GitHub is free.",
            places,
            p,
        )];
    }
    let account = cloud.accounts().iter().find(|account| account.text("id") == chosen);
    let place = account.map_or("A folder", |account| kind_name(account.text("kind")));
    let place = account.map_or(place.to_string(), |account| format!("{place}: {}", account.text("name")));
    let other = action("Use something else", Some(Event::Typed(Field::Account, String::new())));
    let mut rows = vec![form("Step 2 of 2: turn it on", "The copy of your notes goes here:", vec![text(place).size(13).color(p.text_primary).into(), other], p)];
    let uses_app = cloud.uses_app(chosen);
    let (hint, about) = match chosen.split(':').next().unwrap_or_default() {
        "github" => ("owner/notes", "A private repository that is empty or already has a BedRock vault."),
        "folder" if cloud.is_place_used => ("Folder", "BedRock notes are already in this folder. They and the notes here will be put together."),
        "folder" => ("Folder", "BedRock chose this folder for a second copy of your notes. You can choose another, like one on a USB drive."),
        "webdav" | "s3" => ("Folder", "A folder for this vault on the server."),
        _ => ("BedRock Sync", "The name of the folder in your Google Drive."),
    };
    if uses_app {
        rows.push(repository_row(app, p));
    } else {
        let mut fields: Vec<Element<'a, Message>> = vec![input(app, Field::Target, hint, 330.0).into()];
        if chosen == "folder" {
            fields.push(action("Choose…", Some(Event::PickPlace)));
            fields.push(action("Automatic", Some(Event::SuggestPlace)));
        }
        rows.push(form("Place", about, fields, p));
    }
    if chosen.starts_with("github:") && !uses_app {
        let switch = settings::toggle_switch(cloud.create, p, send(Event::Create(!cloud.create)));
        rows.push(settings::setting_row("Make the repository", "Only works if the sign-in may make repositories.", p, switch));
    }
    // Not hidden while it is on, because the passphrase is needed.
    if cloud.encrypt {
        rows.extend(encrypt_rows(app, p));
    }
    // Without a repository there is nothing to turn on yet.
    if !uses_app || !cloud.typed(Field::Target).is_empty() {
        rows.push(container(main_action("Turn on sync", can(Event::Connect))).padding([10, 0]).into());
    }
    rows
}

pub fn publish_rows<'a>(app: &'a App, p: PaletteTokens, query: &str) -> Vec<Element<'a, Message>> {
    let cloud = &app.extra.cloud;
    if !query.is_empty() {
        let is_found = settings::matches_query(query, SettingsTab::Publish.label(), "Publish", "Make a website of chosen notes");
        let open = action_to("Open", SettingsTab::Publish);
        return if is_found { vec![settings::setting_row("Publish", "Make a website of chosen notes.", p, open)] } else { Vec::new() };
    }
    let mut rows = messages(app, p);
    let Some(overview) = &cloud.overview else {
        rows.push(form(
            "Website",
            "Makes a website of the notes with the property publish: true. Nothing leaves this computer before you press Publish.",
            vec![action("Show the notes", Some(Event::ShowOverview))],
            p,
        ));
        return rows;
    };
    let options = overview.get("options").unwrap_or(&Value::Null);
    let save = |field: Field, key: &'static str| Event::Site(key, Value::Text(cloud.typed(field).trim().to_string()));
    let field = |field: Field, key: &'static str, hint: &'a str, width: f32| -> Vec<Element<'a, Message>> {
        vec![input(app, field, hint, width).on_submit(send(save(field, key))).into(), action("Save", Some(save(field, key)))]
    };

    let notes = overview.list("notes");
    let count = |state: &str| notes.iter().filter(|note| note.text("state") == state).count();
    let removed = overview.list("removed").len();
    let summary = format!("{} notes: {} new, {} changed, {removed} to remove", notes.len(), count("new"), count("changed"));
    let mut list = column![].spacing(2);
    for note in notes.iter().take(200) {
        let (mark, color) = match note.text("state") {
            "new" => ("new", p.success),
            "changed" => ("changed", p.warning),
            _ => ("", p.text_quiet),
        };
        let lock = if is_on(note, "locked") { "password" } else { "" };
        list = list.push(
            row![
                text(note.text("path")).size(12).color(p.text_primary).width(Length::Fill),
                text(lock).size(11).color(p.text_quiet),
                text(mark).size(11).color(color).width(60),
            ]
            .spacing(8),
        );
    }
    for path in overview.list("removed") {
        list = list.push(row![text(super::base::show(path)).size(12).color(p.text_quiet).width(Length::Fill), text("remove").size(11).color(p.danger).width(60)].spacing(8));
    }
    let list = container(scrollable(list).direction(theme::scrollbar()).style(theme::subtle_scrollable)).max_height(220.0).padding(10).width(Length::Fill).style(theme::callout_container);
    let is_ready = !notes.is_empty() && !options.text("repo").is_empty() && !options.text("account").is_empty() && cloud.job.is_none();
    let buttons: Vec<Element<'a, Message>> = if cloud.is_asking {
        vec![
            text(format!("Everybody can read these {} notes then. Go on?", notes.len())).size(12).color(p.warning).into(),
            action("Yes, publish", Some(Event::Publish)),
            action("No", Some(Event::AskPublish(false))),
        ]
    } else {
        // Says what is missing instead of a button that does nothing.
        let missing = if notes.is_empty() {
            "No note is public yet"
        } else if !is_ready && cloud.job.is_none() {
            "Choose a GitHub account and a repository below, or save as a folder"
        } else {
            ""
        };
        let publish = missing.is_empty().then(|| action("Publish…", is_ready.then_some(Event::AskPublish(true))));
        let mut buttons: Vec<Element<'a, Message>> = publish.into_iter().collect();
        buttons.push(action("Look again", Some(Event::ShowOverview)));
        buttons.push(text(missing).size(12).color(p.text_quiet).into());
        buttons
    };
    rows.push(
        column![
            text("What will be public").size(13).color(p.text_primary),
            text(summary).size(12).color(p.text_muted),
            list,
            iced::widget::Row::with_children(buttons).spacing(6).align_y(Alignment::Center),
        ]
        .spacing(8)
        .padding([10, 0])
        .into(),
    );
    rows.push(folder_form(
        "Folders to publish",
        "All notes in them, except those with publish: false. Single notes only need the property publish: true.",
        app,
        Field::SiteFolder,
        Event::AddSiteFolder,
        site_folders(cloud),
        Event::RemoveSiteFolder,
        p,
    ));
    let mut accounts: Vec<Element<'a, Message>> = cloud
        .accounts()
        .iter()
        .filter(|account| account.text("kind") == "github")
        .map(|account| {
            let id = account.text("id");
            choice(id.to_string(), id == options.text("account"), Event::Site("account", Value::Text(id.to_string())))
        })
        .collect();
    if accounts.is_empty() {
        accounts.push(action_to("Sign in to GitHub…", SettingsTab::Sync));
    }
    rows.push(form("GitHub account", "GitHub Pages is free for public repositories. The repository only gets the finished website.", accounts, p));
    rows.push(form("Repository", "One of its own, not the one of your notes.", field(Field::SiteRepo, "repo", "owner/website", 250.0), p));
    rows.push(form("Title", "The name of the website.", field(Field::SiteTitle, "title", "My notes", 250.0), p));
    rows.push(form("About", "One sentence for search engines and link previews.", field(Field::SiteAbout, "description", "What it is about", 330.0), p));
    let home = options.text("home");
    let mut fields: Vec<Element<'a, Message>> = vec![text(if home.is_empty() { "A list of all pages" } else { home }).size(12).color(p.text_muted).into()];
    if let Some(note) = &app.selected_note {
        let note = crate::vault_config::relative(&app.vault_root, note);
        fields.push(action("Use the open note", Some(Event::Site("home", Value::Text(note)))));
    }
    rows.push(form("First page", "The note people see first. It must be public too.", fields, p));
    rows.push(form("Own domain", "Optional. Point its CNAME record to your-name.github.io.", field(Field::SiteDomain, "domain", "notes.example.com", 250.0), p));
    let themes = [("auto", "Like the visitor"), ("dark", "Dark"), ("light", "Light")]
        .map(|(id, label)| choice(label.to_string(), options.text("theme") == id, Event::Site("theme", Value::Text(id.to_string()))));
    rows.push(form("Colors", "Visitors can change it. Own rules go into publish.css in the vault.", themes.into(), p));
    for (key, label, about) in [
        ("navigation", "Navigation", "The folders with their pages."),
        ("search", "Search", "Full text, in the browser of the visitor."),
        ("graph", "Graph", "The pages and their links."),
        ("contents", "On this page", "The headings of the page."),
        ("backlinks", "Backlinks", "Pages that link to this one."),
        ("previews", "Previews", "A small window when the mouse rests on a link."),
        ("stacked", "Stacked pages", "Links open beside the page instead of replacing it."),
        ("indexed", "Search engines", "Google and others may list the website."),
    ] {
        let is_active = is_on(options, key);
        rows.push(settings::setting_row(label, about, p, settings::toggle_switch(is_active, p, send(Event::Site(key, Value::Bool(!is_active))))));
    }
    rows.push(form(
        "Save as a folder",
        "For Cloudflare Pages, Vercel or your own server.",
        vec![input(app, Field::SiteOut, "D:\\Website", 250.0).into(), action("Save there", Some(Event::Export).filter(|_| cloud.job.is_none()))],
        p,
    ));
    rows
}

/// A thin line that fills up.
fn progress_line<'a>(part: f32, width: f32, p: PaletteTokens) -> Element<'a, Message> {
    let line = |color: iced::Color, width: f32| {
        container(Space::new().width(width).height(4)).style(move |_: &iced::Theme| container::Style {
            background: Some(color.into()),
            border: iced::Border { radius: 2.0.into(), ..iced::Border::default() },
            ..container::Style::default()
        })
    };
    iced::widget::stack![line(p.border_input, width), line(p.accent, width * part.clamp(0.02, 1.0))].into()
}

/// The state of the sync for the bar at the bottom. Nothing for vaults without one.
pub fn status_button(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let cloud = &app.extra.cloud;
    cloud.connection()?;
    let last = cloud.status.as_ref().and_then(|status| status.get("last")).filter(|last| **last != Value::Null);
    let (label, color) = if cloud.confirm.is_some() {
        ("Sync needs you".to_string(), p.warning)
    } else if cloud.is_busy_with("sync") {
        (if cloud.progress.is_empty() { "Syncing…".to_string() } else { cloud.progress.clone() }, p.text_muted)
    } else {
        match last {
            None => ("Not synced".to_string(), p.text_quiet),
            Some(last) if is_on(last, "offline") => ("Offline".to_string(), p.text_quiet),
            Some(last) if !is_on(last, "ok") => ("Sync problem".to_string(), p.danger),
            Some(last) if last.number("conflicts") > 0.0 => (format!("{} conflicts", last.number("conflicts")), p.warning),
            Some(_) => ("Synced".to_string(), p.text_quiet),
        }
    };
    let bar = cloud.part.filter(|_| cloud.is_busy_with("sync")).map(|part| progress_line(part, 70.0, p));
    let label = row![].push(bar).push(text(label).size(11).color(color).wrapping(text::Wrapping::None));
    Some(button(label.spacing(8).align_y(Alignment::Center)).padding([2, 4]).style(theme::ghost_button).on_press(send(Event::ToggleLog)).into())
}

/// What the last syncs did, above the bar at the bottom.
pub fn view_log(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let cloud = &app.extra.cloud;
    let status = cloud.status.as_ref().filter(|_| cloud.log_open)?;
    let mut lines = column![].spacing(4);
    for line in status.list("log").iter().take(100) {
        let color = match line.text("kind") {
            "error" => p.danger,
            "conflict" => p.warning,
            "skipped" => p.text_quiet,
            _ => p.text_muted,
        };
        let time = text(when(line.number("time"))).size(11).color(p.text_quiet).width(104);
        lines = lines.push(row![time, text(line.text("text")).size(11).color(color).width(Length::Fill)].spacing(6));
    }
    if status.list("log").is_empty() {
        lines = lines.push(text("Nothing yet").size(11).color(p.text_quiet));
    }
    let mut card = column![
        row![
            text("Sync").size(12).color(p.text_primary).width(Length::Fill),
            // While a question waits, trying again would only ask it again.
            cloud.confirm.is_none().then(|| action("Sync now", Some(Event::Sync(false)).filter(|_| cloud.job.is_none()))),
            button(text("Settings").size(12)).padding([5, 10]).style(theme::ghost_button).on_press(Message::OpenSettingsAt(SettingsTab::Sync)),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    ]
    .spacing(8);
    if let Some(question) = &cloud.confirm {
        card = card.push(deletion_question(question, p));
    }
    card = card.push(scrollable(lines).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(220));
    let card = mouse_area(container(card).width(430).padding(12).style(theme::floating_popover_container)).on_press(Message::Noop);
    let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(send(Event::ToggleLog));
    let placed = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .padding(Padding::ZERO.right(12.0).bottom(super::STATUS_HEIGHT + 8.0));
    Some(iced::widget::stack![iced::widget::opaque(backdrop), placed].into())
}

/// Versions of the open note in the cloud, below the local ones.
pub fn view_versions(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let cloud = &app.extra.cloud;
    cloud.connection()?;
    let note = app.selected_note.as_ref().map(|note| crate::vault_config::relative(&app.vault_root, note));
    let Some((_, said)) = cloud.versions.as_ref().filter(|(of, _)| Some(of) == note.as_ref()) else {
        let is_busy = cloud.is_busy_with("history");
        return Some(action(if is_busy { "Loading…" } else { "Versions in the cloud" }, (!is_busy).then_some(Event::History)));
    };
    let mut list = column![text("In the cloud").size(11).color(p.text_quiet)].spacing(2);
    for version in said.list("versions") {
        let restore = version.get("id").filter(|id| **id != Value::Null).map(|_| Event::Restore(version.text("id").to_string()));
        let message: String = version.text("message").chars().take(30).collect();
        list = list.push(
            row![
                column![text(when(version.number("time"))).size(11).color(p.text_muted), text(message).size(10).color(p.text_quiet)].width(Length::Fill),
                action(if restore.is_some() { "Restore" } else { "Deleted" }, restore),
            ]
            .align_y(Alignment::Center),
        );
    }
    Some(scrollable(list).direction(theme::scrollbar()).style(theme::subtle_scrollable).height(180).into())
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update as send_app};
    use super::*;

    fn app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.extra.cloud.asked = Some(app.vault_root.clone());
        (dir, app)
    }

    fn say(app: &mut App, line: &str) {
        app.extra.cloud.job = Some(Job { number: 1, name: "x", child: Arc::default() });
        let _ = send_app(app, Message::Cloud(Event::Said(1, line.to_string())));
        app.extra.cloud.job = None;
    }

    const STATUS: &str = r#"{"event":"status","connection":{"account":"github:me","target":"me/notes","encrypted":true,"device":"PC","auto":true,"filter":{"images":true,"video":false,"max_mb":25,"excluded":["Private"]}},"last":{"ok":true,"time":1798761599,"files":3,"conflicts":0},"log":[{"time":1,"kind":"error","text":"x"}]}"#;

    #[test]
    fn secrets_go_to_the_input_and_are_forgotten() {
        let (_dir, mut app) = app();
        for (field, value) in [(Field::Token, "github_pat_1"), (Field::DavUrl, "https://x"), (Field::DavUser, "me"), (Field::DavPassword, "pw")] {
            let _ = update(&mut app, Event::Typed(field, value.into()));
        }
        let _ = update(&mut app, Event::SignIn(SignIn::GitHubToken));
        let _ = update(&mut app, Event::SignIn(SignIn::WebDav));
        let started = &app.extra.cloud.started;
        assert_eq!(started[0], (vec!["sign-in".into(), "github-token".into()], "github_pat_1".into()));
        assert_eq!(started[1].0.join(" "), "sign-in webdav --url https://x --user me");
        assert_eq!(started[1].1, "pw");
        assert!(app.extra.cloud.typed(Field::Token).is_empty() && app.extra.cloud.typed(Field::DavPassword).is_empty());
    }

    #[test]
    fn a_vault_is_connected_and_synced_by_itself() {
        let (_dir, mut app) = app();
        let _ = update(&mut app, Event::Connect);
        assert!(app.extra.cloud.problem.is_some() && app.extra.cloud.started.is_empty());
        say(&mut app, r#"{"event":"accounts","identity":{"name":"Me","handle":"m"},"accounts":[{"id":"github:me","kind":"github","name":"me","detail":"d"}]}"#);
        assert_eq!(app.extra.cloud.typed(Field::Account), "github:me");
        let _ = update(&mut app, Event::Typed(Field::Target, "me/notes".into()));
        let _ = update(&mut app, Event::Typed(Field::Passphrase, "long passphrase".into()));
        let _ = update(&mut app, Event::Encrypt(true));
        let _ = update(&mut app, Event::Connect);
        let (args, input) = app.extra.cloud.started.pop().expect("connect");
        assert!(args.join(" ").ends_with("--account github:me --target me/notes --encrypt") && input == "long passphrase");
        assert!(!args.join(" ").contains("passphrase"));

        assert!(status_button(&app, theme::current()).is_none());
        assert!(matches!(sync_message(&app), Message::OpenSettingsAt(SettingsTab::Sync)));
        say(&mut app, STATUS);
        assert!(status_button(&app, theme::current()).is_some());
        let _ = tick(&mut app);
        assert_eq!(app.extra.cloud.started.pop().expect("sync").0[0], "sync");
        let _ = tick(&mut app);
        assert!(app.extra.cloud.started.is_empty(), "not again right away");
        app.extra.cloud.last_change = Instant::now().checked_sub(AFTER_CHANGE);
        let _ = tick(&mut app);
        assert_eq!(app.extra.cloud.started.len(), 1);

        // Many deletions stop everything until the user decides.
        say(&mut app, r#"{"event":"confirm","text":"30 of 60 files would be deleted here"}"#);
        app.extra.cloud.last_sync = None;
        let _ = tick(&mut app);
        assert_eq!(app.extra.cloud.started.len(), 1);
        let _ = update(&mut app, Event::Sync(true));
        assert!(app.extra.cloud.started[1].0.contains(&"--allow-deletes".to_string()));
    }

    #[test]
    fn settings_are_changed_one_at_a_time() {
        let (_dir, mut app) = app();
        say(&mut app, STATUS);
        let _ = update(&mut app, Event::Filter("video", Value::Bool(true)));
        let _ = update(&mut app, Event::Typed(Field::Excluded, "a/b".into()));
        let _ = update(&mut app, Event::AddExcluded);
        let _ = update(&mut app, Event::RemoveExcluded("Private".into()));
        let last = app.extra.cloud.started.last().expect("options");
        let sent = data::parse_json(&last.1).expect("json");
        let filter = sent.get("filter").expect("filter");
        assert!(is_on(filter, "video") && is_on(filter, "images"));
        assert_eq!(strings(filter, "excluded"), ["a/b"]);
    }

    #[test]
    fn the_sync_folder_is_suggested_or_chosen() {
        let base = tempfile::tempdir().expect("tempdir");
        let base = base.path();
        let suggest = |vault: &Path| suggested_place(vault, [base.join("one"), base.join("two")].into_iter());
        assert_eq!(suggest(&base.join("one/Docs/Notes")), Some(base.join("one/BedRock Sync/Notes")));
        assert_eq!(suggest(&base.join("one")), Some(base.join("two/BedRock Sync/one")), "never in the vault");
        // An empty folder is taken as it is, one with other files gets a new folder.
        let empty = base.join("empty");
        std::fs::create_dir(&empty).expect("folder");
        assert_eq!(free_place(empty.clone()), empty);
        assert_eq!(free_place(base.to_path_buf()), base.join("BedRock Sync"));

        let (_dir, mut app) = app();
        let target = |app: &App| app.extra.cloud.typed(Field::Target).to_string();
        let _ = update(&mut app, Event::Typed(Field::Account, "folder".into()));
        std::fs::write(empty.join(PLACE_MARKER), "{}").expect("marker");
        let _ = update(&mut app, Event::PickedPlace(Some(empty.clone())));
        assert_eq!(target(&app), empty.to_string_lossy());
        assert!(app.extra.cloud.is_place_used);
        let inside = app.vault_root.join("sub");
        let _ = update(&mut app, Event::PickedPlace(Some(inside)));
        assert!(app.extra.cloud.problem.is_some() && target(&app) == empty.to_string_lossy());
        let _ = update(&mut app, Event::Typed(Field::Account, "google:me".into()));
        assert!(target(&app).is_empty() && !app.extra.cloud.is_place_used);
    }

    #[test]
    fn the_allowed_repository_is_found() {
        let (_dir, mut app) = app();
        let p = theme::current();
        (app.settings_open, app.settings_tab) = (true, SettingsTab::Sync);
        let target = |app: &App| app.extra.cloud.typed(Field::Target).to_string();
        let found = |repos: &str| format!(r#"{{"event":"repositories","account":"github:me","repos":{repos}}}"#);
        say(&mut app, r#"{"event":"accounts","identity":{},"accounts":[{"id":"github:me","kind":"github","name":"me","detail":"","values":{"client_id":"x"}}]}"#);
        // `say` pretends that a command runs, so the search waits in the line.
        say(&mut app, r#"{"event":"status","connection":null}"#);
        assert!(app.extra.cloud.queue.iter().any(|job| job.args == ["repositories", "--account", "github:me"]));
        app.extra.cloud.queue.clear();
        let _ = connect_rows(&app, p);
        say(&mut app, &found("[]"));
        let _ = connect_rows(&app, p);
        let _ = update(&mut app, Event::Connect);
        assert!(app.extra.cloud.started.is_empty() && app.extra.cloud.problem.is_some());
        say(&mut app, &found(r#"["me/only"]"#));
        assert_eq!(target(&app), "me/only");
        say(&mut app, &found(r#"["me/only","me/other"]"#));
        assert_eq!(target(&app), "me/only", "a choice stays");
        say(&mut app, &found(r#"["me/a","me/bedrock-notes"]"#));
        assert_eq!(target(&app), "me/bedrock-notes");
        say(&mut app, &found(r#"["me/a","me/b","me/c","me/d","me/e","me/f","me/g"]"#));
        assert!(target(&app).is_empty(), "several, so the user chooses");
        let _ = connect_rows(&app, p);
        let _ = update(&mut app, Event::Typed(Field::Target, "me/b".into()));
        let _ = update(&mut app, Event::Connect);
        assert_eq!(app.extra.cloud.started[0].0[3..], ["--account", "github:me", "--target", "me/b"]);
    }

    #[test]
    fn a_service_offers_its_sign_in_only_until_it_is_used() {
        let (_dir, mut app) = app();
        let rows = |app: &App| account_rows(app, theme::current()).len();
        say(&mut app, r#"{"event":"accounts","identity":{},"accounts":[]}"#);
        let before = rows(&app);
        say(&mut app, r#"{"event":"accounts","identity":{},"accounts":[{"id":"github:me","kind":"github","name":"me","detail":""}]}"#);
        assert!(app.extra.cloud.has_account("github") && !app.extra.cloud.has_account("google"));
        assert_eq!(rows(&app), before + 1, "it can be signed out");
        assert_eq!(app.extra.cloud.typed(Field::Account), "github:me", "the next step is shown at once");
        let _ = update(&mut app, Event::Typed(Field::Account, String::new()));
        say(&mut app, r#"{"event":"accounts","identity":{},"accounts":[{"id":"github:me","kind":"github","name":"me","detail":""}]}"#);
        assert!(app.extra.cloud.typed(Field::Account).is_empty(), "the user wants to choose again");
    }

    #[test]
    fn after_signing_in_the_repository_is_looked_for() {
        let (_dir, mut app) = app();
        say(&mut app, r#"{"event":"accounts","identity":{},"accounts":[{"id":"github:me","kind":"github","name":"me","detail":"","values":{"client_id":"x"}}]}"#);
        app.extra.cloud.job = Some(Job { number: 3, name: "sign-in", child: Arc::default() });
        let _ = update(&mut app, Event::Ended(3, true));
        assert_eq!(app.extra.cloud.started[0].0, ["repositories", "--account", "github:me"]);
        assert_eq!(app.extra.cloud.started.len(), 1);
    }

    #[test]
    fn github_needs_no_set_up() {
        let (_dir, mut app) = app();
        let _ = update(&mut app, Event::Open(SignIn::GitHubCode));
        assert_eq!(app.extra.cloud.started[0].0, ["sign-in", "github", "--client-id", GITHUB_CLIENT_ID]);
    }

    #[test]
    fn signing_in_opens_the_browser_once_the_app_is_known() {
        let (_dir, mut app) = app();
        let _ = update(&mut app, Event::Open(SignIn::Google));
        assert!(app.extra.cloud.started.is_empty() && app.extra.cloud.is_advanced);
        let _ = update(&mut app, Event::Typed(Field::GoogleId, " g1 ".into()));
        let _ = update(&mut app, Event::Typed(Field::GoogleSecret, "s".into()));
        let _ = update(&mut app, Event::Open(SignIn::Google));
        assert_eq!(app.extra.cloud.started[0].0, ["sign-in", "google", "--client-id", "g1"]);
        assert!(app.extra.cloud.started[0].1.starts_with('s') && app.extra.cloud.problem.is_none());
        // Used before.
        let _ = update(&mut app, Event::Typed(Field::GoogleId, String::new()));
        say(&mut app, r#"{"event":"accounts","identity":{},"accounts":[],"apps":["google"]}"#);
        let _ = update(&mut app, Event::Open(SignIn::Google));
        assert_eq!(app.extra.cloud.started[1].0, ["sign-in", "google"]);
    }

    #[test]
    fn pages_are_drawn_in_every_state() {
        let (_dir, mut app) = app();
        let _ = update(&mut app, Event::ToggleAdvanced);
        let p = theme::current();
        let draw = |app: &App| {
            for query in ["", "sync", "github"] {
                let _ = (sync_rows(app, p, query), publish_rows(app, p, query));
            }
            let _ = (status_button(app, p), view_log(app, p), view_versions(app, p));
        };
        draw(&app);
        app.extra.cloud.log_open = true;
        say(&mut app, STATUS);
        say(&mut app, r#"{"event":"code","code":"AB-12","url":"https://github.com/login/device"}"#);
        say(&mut app, r#"{"event":"overview","options":{"repo":"a/b","account":"github:me","included":["x"]},"notes":[{"path":"a.md","state":"new","locked":true}],"removed":["b.md"]}"#);
        say(&mut app, r#"{"event":"error","text":"bad"}"#);
        draw(&app);
        assert!(app.extra.cloud.problem.is_some());
        say(&mut app, &STATUS.replace(r#""ok":true"#, r#""ok":false,"problem":"the sign-in of me has ended. Sign in again in Settings""#));
        draw(&app);
        app.extra.cloud.job = Some(Job { number: 7, name: "sync", child: Arc::default() });
        draw(&app);
        let _ = update(&mut app, Event::Said(6, r#"{"event":"error","text":"old"}"#.into()));
        assert_eq!(app.extra.cloud.problem.as_deref(), Some("bad"), "answers of old jobs do not count");
        let _ = update(&mut app, Event::Ended(7, false));
        assert!(app.extra.cloud.job.is_none());
    }
}
