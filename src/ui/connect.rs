//! "Connect your AI": tells Claude Code, Codex or Antigravity about BedRock's server, after the
//! user agreed to the change. `bedrock-cloud.exe` does the work.

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length, Task};

use super::data::Value;
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, cloud};
use crate::{starter, vault_config};

pub const JOB: &str = "ai";
/// Something to try right after connecting.
pub const FIRST_QUESTION: &str = "Use BedRock: read my notes, tell me in five lines what you know about me and my projects, and suggest skills that would help me.";

#[derive(Debug, Clone)]
pub enum Event {
    /// Asks before a tool is connected (`true`) or disconnected.
    Ask(String, bool),
    Yes,
    No,
    /// Puts the first question on the clipboard.
    CopyQuestion,
}

struct Tool {
    id: String,
    name: String,
    vault: String,
    place: String,
    problem: String,
    is_found: bool,
    is_connected: bool,
    is_current: bool,
}

#[derive(Default)]
pub struct Connect {
    tools: Vec<Tool>,
    /// The state was asked for since the page was opened.
    is_asked: bool,
    ask: Option<(String, bool)>,
    pub problem: Option<String>,
    note: Option<String>,
    /// The user wrote something in this vault.
    pub has_written: bool,
    /// The first question was copied.
    pub has_asked: bool,
}

impl Connect {
    pub fn has_any(&self) -> bool {
        self.tools.iter().any(|tool| tool.is_connected)
    }
}

/// Asks for the state while something shows it.
pub fn follow(app: &mut App) -> Task<Message> {
    let is_shown = app.settings_open && !app.settings_tab.is_own_page() || app.mode == ViewMode::Home && app.options.show_guide;
    let state = &mut app.extra.connect;
    if !is_shown {
        state.is_asked = false;
        state.ask = None;
        state.note = None;
        state.problem = None;
    } else if !state.is_asked && app.extra.loading.is_none() {
        state.is_asked = true;
        let names = app.notes.iter().map(|note| vault_config::relative(&app.vault_root, note));
        state.has_written = starter::has_written(&app.vault_root, names);
        return cloud::run(app, JOB, &["status"], String::new());
    }
    Task::none()
}

/// The state of the tools, from `bedrock-cloud`.
pub fn listen(app: &mut App, said: &Value) {
    let state = &mut app.extra.connect;
    match said.text("event") {
        "ai-tools" => {
            let is_on = |tool: &Value, key: &str| tool.get(key) == Some(&Value::Bool(true));
            let read = |tool: &Value| Tool {
                id: tool.text("id").to_string(),
                name: tool.text("name").to_string(),
                vault: tool.text("vault").to_string(),
                place: tool.text("place").to_string(),
                problem: tool.text("problem").to_string(),
                is_found: is_on(tool, "is_found"),
                is_connected: is_on(tool, "is_connected"),
                is_current: is_on(tool, "is_current"),
            };
            state.tools = said.list("tools").iter().map(read).collect();
        }
        "error" => {
            state.problem = Some(said.text("text").to_string());
            state.note = None;
        }
        _ => {}
    }
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let state = &mut app.extra.connect;
    match event {
        Event::Ask(tool, is_on) => {
            state.problem = None;
            state.note = None;
            state.ask = Some((tool, is_on));
        }
        Event::No => state.ask = None,
        Event::CopyQuestion => {
            state.has_asked = true;
            return iced::clipboard::write(FIRST_QUESTION.to_string());
        }
        Event::Yes => {
            let Some((id, is_on)) = state.ask.take() else {
                return Task::none();
            };
            let name = state.tools.iter().find(|tool| tool.id == id).map_or(id.as_str(), |tool| &tool.name);
            state.note = Some(if is_on {
                format!("Start {name} again, or open a new chat in it. Then ask it the question below.")
            } else {
                format!("{name} does not know BedRock anymore once it is started again.")
            });
            let root = app.vault_root.to_string_lossy().into_owned();
            let words = [if is_on { "connect" } else { "disconnect" }, id.as_str(), "--vault", root.as_str()];
            return cloud::run(app, JOB, if is_on { &words } else { &words[..2] }, String::new());
        }
    }
    Task::none()
}

pub fn action<'a>(label: &'a str, is_main: bool, message: Option<Message>) -> Element<'a, Message> {
    let look = if is_main { theme::ghost_button_active } else { theme::ghost_button };
    button(text(label).size(12).wrapping(text::Wrapping::None)).padding([5, 12]).style(look).on_press_maybe(message).into()
}

/// The first part of the page for AI tools.
pub fn rows<'a>(app: &'a App, p: PaletteTokens) -> Vec<Element<'a, Message>> {
    let state = &app.extra.connect;
    let is_busy = cloud::is_running(app, JOB);
    let root = app.vault_root.to_string_lossy();
    let send = |event| Message::Connect(event);
    let mut out: Vec<Element<'a, Message>> = vec![
        container(
            text("Your AI can then read and search the notes of this vault, write new ones, and suggest skills. It works on this computer, without an account.")
                .size(12)
                .color(p.text_muted),
        )
        .padding([10, 0])
        .into(),
    ];
    if state.tools.is_empty() {
        out.push(container(text(if is_busy { "Looking for AI tools…" } else { "No answer yet" }).size(12).color(p.text_quiet)).padding([8, 0]).into());
    }
    for tool in &state.tools {
        let is_here = tool.vault.eq_ignore_ascii_case(&root) && tool.is_current;
        let (state_text, color) = if !tool.problem.is_empty() {
            (tool.problem.clone(), p.danger)
        } else if is_here {
            ("Connected with this vault".to_string(), p.success)
        } else if tool.is_connected {
            (format!("Connected with {}", tool.vault), p.warning)
        } else if tool.is_found {
            ("Not connected".to_string(), p.text_muted)
        } else {
            ("Not found on this computer".to_string(), p.text_quiet)
        };
        let ask = |is_on| Some(send(Event::Ask(tool.id.clone(), is_on))).filter(|_| !is_busy);
        let mut actions = row![].spacing(6);
        if tool.is_connected {
            actions = actions.push(action("Disconnect", false, ask(false)));
        }
        if !is_here && tool.is_found && tool.problem.is_empty() {
            actions = actions.push(action(if tool.is_connected { "Use this vault" } else { "Connect" }, true, ask(true)));
        }
        let words = column![text(tool.name.as_str()).size(13).color(p.text_primary), text(state_text).size(12).color(color)].spacing(3).width(Length::Fill);
        out.push(container(row![words, actions].spacing(12).align_y(Alignment::Center)).padding([10, 0]).into());
        if let Some((_, is_on)) = state.ask.as_ref().filter(|(id, _)| *id == tool.id) {
            let question = if *is_on {
                format!("Allow {} to read and change the notes in {root}? This adds BedRock to {}. What it reads is sent to the company behind it.", tool.name, tool.place)
            } else {
                format!("Remove BedRock from {}? Your notes stay as they are.", tool.place)
            };
            let yes = action(if *is_on { "Yes, connect" } else { "Yes, disconnect" }, true, Some(send(Event::Yes)));
            let answers = row![yes, action("No", false, Some(send(Event::No)))].spacing(6);
            out.push(
                container(column![text(question).size(12).color(p.text_primary), answers].spacing(10))
                    .padding(12)
                    .width(Length::Fill)
                    .style(theme::callout_container)
                    .into(),
            );
        }
    }
    if let Some(problem) = &state.problem {
        out.push(container(text(problem.as_str()).size(12).color(p.danger)).padding([8, 0]).into());
    } else if let Some(note) = state.note.as_ref().filter(|_| !is_busy) {
        out.push(container(text(note.as_str()).size(12).color(p.success)).padding([8, 0]).into());
    }
    if state.has_any() {
        let copy = action("Copy", true, Some(send(Event::CopyQuestion)));
        let words = column![text("A first question for your AI").size(13).color(p.text_primary), text(FIRST_QUESTION).size(12).color(p.text_muted)].spacing(3).width(Length::Fill);
        out.push(container(row![words, copy].spacing(12).align_y(Alignment::Center)).padding([10, 0]).into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update as send_to};
    use super::super::settings::SettingsTab;
    use super::*;

    #[test]
    fn nothing_is_connected_without_a_yes() {
        let mut app = test_app("");
        let _ = send_to(&mut app, Message::OpenSettingsAt(SettingsTab::AiMcp));
        assert!(app.extra.cloud.started.iter().any(|job| job.0 == ["ai", "status"]));
        app.extra.cloud.started.clear();
        let said = r#"{"event":"ai-tools","tools":[
            {"id":"claude","name":"Claude Code","is_found":true,"is_connected":false,"is_current":false,"vault":"","place":"C:\\x"},
            {"id":"codex","name":"Codex","is_found":true,"is_connected":true,"is_current":true,"vault":"D:\\other","place":"C:\\y"}]}"#;
        listen(&mut app, &super::super::data::parse_json(said).expect("json"));
        let p = theme::current();
        assert!(app.extra.connect.has_any());
        let _ = send_to(&mut app, Message::Connect(Event::Ask("claude".into(), true)));
        assert!(rows(&app, p).len() > 4 && app.extra.cloud.started.is_empty(), "only a question");
        let _ = send_to(&mut app, Message::Connect(Event::No));
        let _ = send_to(&mut app, Message::Connect(Event::Yes));
        assert!(app.extra.cloud.started.is_empty(), "there is no question anymore");
        let _ = send_to(&mut app, Message::Connect(Event::Ask("claude".into(), true)));
        let _ = send_to(&mut app, Message::Connect(Event::Yes));
        let started = app.extra.cloud.started.pop().expect("connect").0;
        assert_eq!(started[..4], ["ai", "connect", "claude", "--vault"].map(String::from));
        let _ = send_to(&mut app, Message::Connect(Event::Ask("codex".into(), false)));
        let _ = send_to(&mut app, Message::Connect(Event::Yes));
        assert_eq!(app.extra.cloud.started.pop().expect("disconnect").0, ["ai", "disconnect", "codex"]);
    }
}
