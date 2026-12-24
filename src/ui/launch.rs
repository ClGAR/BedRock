//! How BedRock was started: with a vault, for one note in its own window, or by a `bedrock://`
//! link. Links only open a note that exists or search; they never write anything.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use iced::Task;

use super::{App, Message, ViewMode, finder, links, platform};
use crate::vault_config;

const SCHEME: &str = "bedrock:";
const MAX_LINK: usize = 4000;
/// The running app looks twice a second.
const ANSWER_TIME: Duration = Duration::from_millis(1600);

#[derive(Debug, Default, PartialEq)]
pub struct Start {
    pub vault: Option<PathBuf>,
    /// The one note to show in a window of its own.
    pub note: Option<PathBuf>,
    pub link: Option<String>,
}

fn read(args: impl IntoIterator<Item = OsString>) -> Start {
    let mut args = args.into_iter();
    let mut start = Start::default();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if text == crate::install::INSTALLED {
            // Done already, see set_up.
        } else if is_link(&text) {
            start.link = Some(text.into_owned());
        } else if text == "--note" {
            start.note = args.next().map(PathBuf::from);
        } else if start.vault.is_none() {
            start.vault = Some(PathBuf::from(arg));
        }
    }
    // Links come from websites. Nothing else counts beside one, or a website could name a vault too.
    if start.link.is_some() { Start { link: start.link, ..Start::default() } } else { start }
}

pub fn start() -> Start {
    if cfg!(test) { Start::default() } else { read(std::env::args_os().skip(1)) }
}

pub use super::platform::set_up;

fn is_link(text: &str) -> bool {
    text.get(..SCHEME.len()).is_some_and(|start| start.eq_ignore_ascii_case(SCHEME))
}

fn letter_box() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("BedRock").join("open-link.txt"))
}

/// Whether another start of BedRock left a link.
pub fn has_link() -> bool {
    letter_box().is_some_and(|file| file.exists())
}

/// Gives a link to a BedRock that is open already. False if there is none.
pub fn hand_over(start: &Start) -> bool {
    let (Some(link), Some(file)) = (&start.link, letter_box()) else {
        return false;
    };
    platform::allow_others_in_front();
    give(&file, link, ANSWER_TIME)
}

fn give(file: &Path, link: &str, time: Duration) -> bool {
    let draft = file.with_extension("new");
    let folder = file.parent().unwrap_or(file);
    let written = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&draft, link)).and_then(|()| std::fs::rename(&draft, file));
    if written.is_err() {
        return false;
    }
    let since = Instant::now();
    while since.elapsed() < time {
        if !file.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Nobody took it. If it is gone after all, somebody did in this moment.
    std::fs::remove_file(file).is_err()
}

fn take(file: &Path) -> Option<String> {
    let link = std::fs::read_to_string(file).ok()?;
    // Only one of several windows can delete it.
    std::fs::remove_file(file).ok()?;
    Some(link)
}

#[derive(Debug, PartialEq)]
enum Wish {
    Open(String),
    Search(String),
}

/// Reads `bedrock://open?file=Folder/Note` and `bedrock://search?query=words`, with an
/// optional `vault=Name`.
fn parse(link: &str) -> Option<(Wish, Option<String>)> {
    if link.len() > MAX_LINK || !is_link(link) {
        return None;
    }
    let rest = link[SCHEME.len()..].trim().trim_start_matches('/');
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    let value = |wanted: &str| {
        let found = query.split('&').filter_map(|part| part.split_once('=')).find(|(key, _)| *key == wanted);
        found.map(|(_, value)| links::percent_decode(value)).filter(|value| !value.is_empty())
    };
    let wish = match action.trim_end_matches('/').to_lowercase().as_str() {
        "open" => Wish::Open(value("file")?),
        "search" => Wish::Search(value("query")?),
        _ => return None,
    };
    Some((wish, value("vault")))
}

/// The link to a note, for other apps.
pub fn link_for(app: &App, note: &Path) -> String {
    let encode = |text: &str| {
        text.bytes().fold(String::new(), |mut out, byte| {
            if byte.is_ascii_alphanumeric() || b"-_./~".contains(&byte) { out.push(char::from(byte)) } else { out += &format!("%{byte:02X}") }
            out
        })
    };
    let path = vault_config::relative(&app.vault_root, note);
    let path = path.strip_suffix(".md").unwrap_or(&path);
    format!("bedrock://open?vault={}&file={}", encode(&super::vault_folder_name(&app.vault_root)), encode(path))
}

fn follow(app: &mut App, link: &str) -> Task<Message> {
    let Some((wish, vault)) = parse(link) else {
        app.status = "This BedRock link does not work".to_string();
        return Task::none();
    };
    let open = super::vault_folder_name(&app.vault_root);
    if let Some(vault) = vault.filter(|vault| vault.to_lowercase() != open.to_lowercase()) {
        app.status = format!("This link is for the vault {vault}. Open that vault first");
        return Task::none();
    }
    app.settings_open = false;
    super::close_transient_overlays(app);
    match wish {
        Wish::Search(words) => {
            app.search_query = words;
            app.finder.restart();
            finder::open(app)
        }
        Wish::Open(name) => {
            let name = name.replace('\\', "/");
            let name = name.strip_suffix(".md").unwrap_or(&name);
            let is_it = |note: &&PathBuf| vault_config::relative(&app.vault_root, note).to_lowercase() == format!("{}.md", name.to_lowercase());
            let Some(note) = app.notes.iter().find(is_it).cloned().or_else(|| super::resolve_note(app, name)) else {
                app.status = format!("{name} is not in this vault");
                return Task::none();
            };
            app.mode = ViewMode::Note;
            app.last_content_mode = ViewMode::Note;
            super::open_note_in_tab(app, note, true);
            Task::none()
        }
    }
}

/// Follows a link another start of BedRock left here, once the notes are known.
pub fn poll(app: &mut App) -> Task<Message> {
    if app.extra.is_extra_window || cfg!(test) {
        return Task::none();
    }
    if let Some(link) = letter_box().and_then(|file| take(&file)) {
        app.extra.link = Some(link);
    }
    if app.extra.loading.is_some() || app.extra.welcome.is_some() {
        return Task::none();
    }
    let Some(link) = app.extra.link.take() else {
        return Task::none();
    };
    let task = follow(app, &link);
    let to_front = iced::window::oldest().and_then(|id| Task::batch([iced::window::minimize(id, false), iced::window::gain_focus(id)]));
    Task::batch([task, to_front])
}

/// Shows a note in a window of its own. That is another BedRock without the bars.
pub fn open_window(vault: &Path, note: &Path) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    let program = std::env::current_exe().map_err(|err| err.to_string())?;
    Command::new(program).arg(vault).arg("--note").arg(note).spawn().map(drop).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    #[test]
    fn arguments_and_links_are_read() {
        let start = |args: &[&str]| read(args.iter().map(OsString::from));
        // A website could put a quote into its link and add more arguments that way.
        let link = "bedrock://open?file=A";
        assert_eq!(start(&[link, "--note", r"\\srv\s\a.md", r"\\srv\s"]), Start { link: Some(link.into()), ..Start::default() });
        assert_eq!(start(&["C:/v"]), Start { vault: Some("C:/v".into()), ..Start::default() });
        assert_eq!(start(&["C:/v", "--note", "C:/v/a.md"]).note, Some("C:/v/a.md".into()));
        assert_eq!(start(&["BedRock://open?file=a"]), Start { link: Some("BedRock://open?file=a".into()), ..Start::default() });
        assert_eq!(start(&["--note"]), Start::default());

        assert_eq!(parse("bedrock://open/?file=a%2Fb%20c&vault=V"), Some((Wish::Open("a/b c".into()), Some("V".into()))));
        assert_eq!(parse("bedrock://search?query=x%26y"), Some((Wish::Search("x&y".into()), None)));
        for bad in ["bedrock://new?file=a", "bedrock://open", "bedrock://open?file=", "http://open?file=a", "bedrock:", "é"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_link_opens_only_notes_that_exist() {
        let dir = tempfile::tempdir().expect("tempdir");
        let note = dir.path().join("Trips").join("São & co.md");
        std::fs::create_dir(dir.path().join("Trips")).expect("folder");
        std::fs::write(&note, "x").expect("note");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![note.clone()];
        let link = link_for(&app, &note);
        assert!(link.is_ascii());
        let _ = follow(&mut app, &link);
        assert_eq!(app.selected_note, Some(note));
        for bad in ["bedrock://open?file=New", "bedrock://open?file=../x", "bedrock://open?file=C:/Windows/win.ini", "bedrock://open?vault=Other&file=Trips"] {
            app.selected_note = None;
            let _ = follow(&mut app, bad);
            assert_eq!((&app.selected_note, app.notes.len()), (&None, 1), "{bad}");
        }
        let _ = follow(&mut app, "bedrock://search?query=co");
        assert_eq!(app.search_query, "co");
    }

    #[test]
    fn the_open_app_takes_the_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("x").join("open-link.txt");
        assert!(!give(&file, "a", Duration::from_millis(60)) && !file.exists(), "nobody is there");
        let other = file.clone();
        let reader = std::thread::spawn(move || {
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(5) {
                if let Some(link) = take(&other) {
                    return Some(link);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        });
        assert!(give(&file, "b", Duration::from_secs(5)));
        assert_eq!(reader.join().expect("reader").as_deref(), Some("b"));
    }
}
