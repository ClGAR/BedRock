//! Notices a newer BedRock and starts it: one that replaced this program on this computer, or a
//! release on GitHub. `bedrock-cloud.exe` asks for that, downloads and installs it.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use iced::Task;
use iced::futures::channel::oneshot;

use super::data::{Value, parse_json};
use super::{App, Message, cloud, flush_all_pending_saves, persist_app_prefs};

const EVERY: Duration = Duration::from_secs(5);
/// The start of the app comes first.
const FIRST_QUESTION: Duration = Duration::from_secs(10);
const NEXT_QUESTION: Duration = Duration::from_secs(6 * 60 * 60);
/// Without a network.
const AGAIN: Duration = Duration::from_secs(30 * 60);

/// Time and size of the program file.
type Stamp = (SystemTime, u64);

pub struct Updates {
    /// Where this program was started from.
    program: Option<PathBuf>,
    started: Option<Stamp>,
    last: Option<Stamp>,
    checked: Instant,
    /// The newer version is on this computer and only has to be started.
    pub is_ready: bool,
    /// A newer version on GitHub.
    online: String,
    /// When GitHub is asked next.
    next: Instant,
    pub is_installing: bool,
    problem: String,
}

#[derive(Debug, Clone)]
pub enum Event {
    Found(Result<String, String>),
    Installed(Result<(), String>),
}

impl Default for Updates {
    fn default() -> Self {
        let now = Instant::now();
        let mut updates = Self {
            program: std::env::current_exe().ok(),
            started: None,
            last: None,
            checked: now,
            is_ready: false,
            online: String::new(),
            next: now + FIRST_QUESTION,
            is_installing: false,
            problem: String::new(),
        };
        updates.started = updates.stamp();
        updates.last = updates.started;
        updates
    }
}

impl Updates {
    fn stamp(&self) -> Option<Stamp> {
        let about = std::fs::metadata(self.program.as_ref()?).ok()?;
        Some((about.modified().ok()?, about.len()))
    }

    pub fn has_newer(&self) -> bool {
        self.is_ready || !self.online.is_empty()
    }

    /// What the button does, or why it did not work.
    pub fn about(&self) -> String {
        if self.is_installing {
            "Downloads the new version. You can go on writing".to_string()
        } else if !self.problem.is_empty() {
            format!("The update did not work: {}. Click to try again", self.problem)
        } else if self.is_ready {
            "A newer BedRock is ready. Saves your notes and restarts".to_string()
        } else {
            format!("BedRock {} is out. Downloads it, saves your notes and restarts", self.online)
        }
    }

    /// Only a copy from the setup file can be replaced by a newer setup file.
    fn is_installed(&self) -> bool {
        let folder = self.program.as_deref().and_then(|program| program.parent());
        folder.is_some() && folder == crate::install::folder().as_deref()
    }

    /// Looks at the file now and then.
    pub fn poll(&mut self) {
        if self.checked.elapsed() >= EVERY {
            self.checked = Instant::now();
            self.look();
        }
    }

    /// A new file counts once it looks the same twice, so it is not one still being copied.
    fn look(&mut self) {
        let now = self.stamp();
        self.is_ready = now.is_some() && self.started.is_some() && now != self.started && now == self.last;
        self.last = now;
    }
}

/// What `bedrock-cloud update` says last.
fn ask(word: &str) -> Result<Value, String> {
    let program = cloud::program().ok_or("bedrock-cloud.exe is missing beside BedRock")?;
    let mut command = Command::new(program);
    command.args(["update", word]).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    let output = command.output().map_err(|err| err.to_string())?;
    let said = String::from_utf8_lossy(&output.stdout).lines().last().and_then(parse_json).unwrap_or_default();
    if output.status.success() {
        return Ok(said);
    }
    let problem = said.text("text");
    Err(if problem.is_empty() { "it stopped".to_string() } else { problem.to_string() })
}

fn in_background(word: &'static str, then: impl Fn(Result<Value, String>) -> Event + Send + 'static) -> Task<Message> {
    if cfg!(test) {
        return Task::none();
    }
    let (send, said) = oneshot::channel();
    let _ = std::thread::Builder::new().name("update".to_string()).spawn(move || {
        // Nobody listens anymore if the app is closing.
        let _ = send.send(ask(word));
    });
    Task::perform(said, move |said| Message::Updates(then(said.unwrap_or_else(|_| Err("it stopped".to_string())))))
}

/// Called twice a second. Asks GitHub when it is time for that.
pub fn tick(app: &mut App) -> Task<Message> {
    let is_wanted = app.options.check_updates;
    let updates = &mut app.extra.updates;
    if !is_wanted || updates.has_newer() || Instant::now() < updates.next || !updates.is_installed() {
        return Task::none();
    }
    updates.next = Instant::now() + NEXT_QUESTION;
    in_background("check", |said| Event::Found(said.map(|said| said.text("version").to_string())))
}

/// The Update button.
pub fn start(app: &mut App) -> Task<Message> {
    let updates = &mut app.extra.updates;
    if updates.is_installing {
        return Task::none();
    }
    if updates.is_ready {
        return restart(app);
    }
    updates.is_installing = true;
    updates.problem.clear();
    in_background("install", |said| Event::Installed(said.map(drop)))
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let updates = &mut app.extra.updates;
    match event {
        Event::Found(Ok(version)) => updates.online = version,
        Event::Found(Err(_)) => updates.next = Instant::now() + AGAIN,
        Event::Installed(done) => {
            updates.is_installing = false;
            match done {
                Ok(()) => {
                    updates.is_ready = true;
                    return restart(app);
                }
                Err(problem) => {
                    app.status = format!("The update did not work: {problem}");
                    updates.problem = problem;
                }
            }
        }
    }
    Task::none()
}

/// Saves everything, starts the new version with the same vault and closes this one.
fn restart(app: &mut App) -> Task<Message> {
    super::recorder::close(app);
    flush_all_pending_saves(app);
    if app.is_dirty {
        // The status says why it could not be saved.
        return Task::none();
    }
    app.extra.usage.save();
    app.options.last_note = app.selected_note.clone();
    persist_app_prefs(app);
    let Some(program) = &app.extra.updates.program else {
        return Task::none();
    };
    match Command::new(program).arg(&app.vault_root).spawn() {
        Ok(_) => iced::window::oldest().and_then(iced::window::close),
        Err(err) => {
            app.status = format!("The new version could not be started: {err}");
            Task::none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    #[test]
    fn a_release_is_offered_and_a_failed_update_can_be_tried_again() {
        let mut app = test_app("");
        let _ = super::super::update(&mut app, Message::Updates(Event::Found(Ok(String::new()))));
        assert!(!app.extra.updates.has_newer());
        let _ = super::super::update(&mut app, Message::Updates(Event::Found(Ok("9.0.0".to_string()))));
        assert!(app.extra.updates.has_newer() && app.extra.updates.about().contains("9.0.0"));
        let _ = super::super::update(&mut app, Message::Update);
        assert!(app.extra.updates.is_installing);
        let _ = super::super::view(&app);
        let _ = super::super::update(&mut app, Message::Updates(Event::Installed(Err("offline".to_string()))));
        assert!(!app.extra.updates.is_installing && app.extra.updates.has_newer());
        assert!(app.extra.updates.about().contains("offline"));
    }

    #[test]
    fn only_an_installed_copy_asks_and_only_if_wanted() {
        let mut app = test_app("");
        let is_asked = |app: &mut App| {
            let early = Instant::now();
            app.extra.updates.next = early;
            let _ = tick(app);
            app.extra.updates.next > early
        };
        assert!(!is_asked(&mut app), "a copy that is being built");
        app.extra.updates.program = crate::install::folder().map(|folder| folder.join("bedrock.exe"));
        assert!(is_asked(&mut app));
        app.options.check_updates = false;
        assert!(!is_asked(&mut app));
    }

    #[test]
    fn a_replaced_program_is_noticed_once_it_is_complete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let program = dir.path().join("app.exe");
        std::fs::write(&program, "one").expect("write");
        let mut updates = Updates { program: Some(program.clone()), ..Updates::default() };
        updates.started = updates.stamp();
        updates.last = updates.started;
        let mut look = || {
            updates.look();
            updates.is_ready
        };
        assert!(!look());
        std::fs::remove_file(&program).expect("remove");
        assert!(!look(), "missing for a moment");
        std::fs::write(&program, "newer").expect("write");
        assert!(!look(), "maybe still being copied");
        assert!(look() && look());
        std::fs::write(&program, "newer still").expect("write");
        assert!(!look() && look());
    }
}
