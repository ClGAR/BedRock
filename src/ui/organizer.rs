//! "What do you do?": the user picks sets of folders made for them. A folder is made when its
//! first note comes. What would move, and which empty folders would go, is shown before.

use iced::widget::tooltip::Position;
use iced::widget::{Space, button, column, container, mouse_area, opaque, operation, row, scrollable, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding, Task};

use super::icons::{self, IconKind};
use super::settings::SEMIBOLD;
use super::theme::{self, PaletteTokens};
use super::{App, Message, connect, folders, hint, motion};
use crate::presets::{self, Preset};
use crate::vault_config::VaultConfig;
use crate::{categories, starter};

const COLUMNS: usize = 3;
const WIDTH: f32 = 860.0;
/// What the user pastes into the chat with an AI tool.
const FOR_AI: &str = "Sort my BedRock notes into a few big folders. Use the BedRock tools: first vault_organize_look, then vault_organize_propose. Move nothing yourself, I say yes to the list in BedRock.";

#[derive(Debug, Clone)]
pub enum Event {
    Open,
    Close,
    Typed(String),
    Pick(&'static str),
    Automatic(bool),
    Apply,
    /// Copies what to tell the AI, which then makes a list of moves.
    AskAi,
    ShowPlan,
}

#[derive(Default)]
pub struct Organizer {
    typed: String,
    picked: Vec<String>,
    is_automatic: bool,
    /// The text for the AI is copied, and its list is awaited.
    is_waiting: bool,
    problem: Option<String>,
}

fn send(event: Event) -> Message {
    Message::Organizer(event)
}

fn input_id() -> iced::widget::Id {
    iced::widget::Id::new("organizer-search")
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    if matches!(event, Event::Open) {
        super::close_transient_overlays(app);
        // Somebody who wants folders also wants new notes in them, but can say no.
        let picked = if app.vault_config.presets.is_empty() { vec![presets::FEW.to_string()] } else { app.vault_config.presets.clone() };
        let is_automatic = app.vault_config.auto_organize || app.vault_config.presets.is_empty();
        app.extra.organizer = Some(Organizer { picked, is_automatic, ..Organizer::default() });
        return operation::focus(input_id());
    }
    let Some(state) = &mut app.extra.organizer else {
        return Task::none();
    };
    match event {
        Event::Open => {}
        Event::Close => app.extra.organizer = None,
        Event::Typed(typed) => state.typed = typed,
        Event::Automatic(is_on) => state.is_automatic = is_on,
        Event::Pick(name) => {
            let before = state.picked.len();
            state.picked.retain(|picked| picked != name);
            if state.picked.len() == before {
                // Few folders and many of them at once make no sense.
                state.picked.retain(|picked| (picked == presets::FEW) == (name == presets::FEW));
                state.picked.push(name.to_string());
            }
        }
        Event::ShowPlan => match save(app) {
            Ok(()) => {
                app.extra.organizer = None;
                super::categories::show_plan(app);
            }
            Err(problem) => {
                if let Some(state) = &mut app.extra.organizer {
                    state.problem = Some(problem);
                }
            }
        },
        Event::AskAi => match save(app) {
            Ok(()) => {
                if let Some(state) = &mut app.extra.organizer {
                    (state.is_waiting, state.problem) = (true, None);
                }
                return iced::clipboard::write(FOR_AI.to_string());
            }
            Err(problem) => {
                if let Some(state) = &mut app.extra.organizer {
                    state.problem = Some(problem);
                }
            }
        },
        Event::Apply => match save(app) {
            Ok(()) => {
                app.extra.organizer = None;
                return super::categories::offer(app);
            }
            Err(problem) => {
                if let Some(state) = &mut app.extra.organizer {
                    state.problem = Some(problem);
                }
            }
        },
    }
    Task::none()
}

/// The folders of the presets with what goes there, for the welcome note.
fn described(config: &VaultConfig) -> Vec<(String, String)> {
    let picked = config.presets.iter().filter_map(|name| presets::find(name)).flat_map(Preset::folders);
    picked.map(|category| (category.folder, category.words.iter().skip(1).take(4).cloned().collect::<Vec<_>>().join(", "))).collect()
}

/// Keeps what was picked. Moves nothing.
fn save(app: &mut App) -> Result<(), String> {
    super::loading::wait(app)?;
    super::flush_all_pending_saves(app);
    let Some(state) = &app.extra.organizer else {
        return Ok(());
    };
    let before = app.vault_config.clone();
    let config = VaultConfig { presets: state.picked.clone(), auto_organize: state.is_automatic, ..before.clone() };
    config.save(&app.vault_root).map_err(|err| format!("Could not save the vault settings: {err}"))?;
    app.vault_config = config;
    let gone = starter::follow(&app.vault_root, &described(&before), &described(&app.vault_config)).map_err(|err| err.to_string())?;
    for note in &gone {
        super::remove_path_from_tabs_and_history(app, note);
    }
    app.notes.retain(|note| !gone.contains(note));
    folders::rescan(app);
    app.status = "Saved. A folder comes with its first note".to_string();
    Ok(())
}

/// The button over the list of files.
pub fn open_button<'a>(app: &App, p: PaletteTokens) -> Element<'a, Message> {
    let label = row![icons::icon(IconKind::SortLines, 13.0, p.accent), text("Organize").size(11).color(p.text_primary)].spacing(5).align_y(Alignment::Center);
    let about = if app.vault_config.presets.is_empty() { "Choose folders that fit what you do".to_string() } else { format!("Folders for: {}", app.vault_config.presets.join(", ")) };
    hint(button(label).padding([3, 7]).style(theme::ghost_button).on_press(send(Event::Open)), about, Position::Bottom)
}

fn choice<'a>(preset: &'static Preset, is_picked: bool, p: PaletteTokens) -> Element<'a, Message> {
    let folders: Vec<String> = preset.folders().map(|folder| folder.name).collect();
    let mark = is_picked.then(|| text("✓").size(13).color(p.accent));
    let content = column![
        row![text(preset.name).size(13).font(SEMIBOLD).color(p.text_primary).width(Length::Fill)].push(mark),
        text(folders.join(", ")).size(11).color(p.text_muted),
    ]
    .spacing(4);
    button(content)
        .width(Length::Fill)
        .height(74)
        .padding([9, 12])
        .style(theme::choice_card(p, is_picked))
        .on_press(send(Event::Pick(preset.name)))
        .into()
}

pub fn view(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let state = app.extra.organizer.as_ref()?;
    if state.is_waiting {
        return Some(view_waiting(p));
    }
    let is_picked = |preset: &Preset| state.picked.iter().any(|name| name == preset.name);
    let shown: Vec<&'static Preset> = presets::ALL.iter().filter(|preset| preset.fits(&state.typed)).collect();
    let mut list = column![].spacing(10).width(Length::Fill);
    for group in shown.chunk_by(|a, b| a.group == b.group) {
        list = list.push(container(text(group[0].group).size(12).color(p.text_quiet)).padding(Padding::ZERO.top(6)));
        for line in group.chunks(COLUMNS) {
            let empty = (line.len()..COLUMNS).map(|_| Space::new().width(Length::Fill).into());
            list = list.push(row(line.iter().map(|preset| choice(preset, is_picked(preset), p)).chain(empty)).spacing(10));
        }
    }
    if shown.is_empty() {
        list = list.push(text("Nothing with this word. Try a job or a hobby, like teacher or music.").size(12).color(p.text_muted));
    }

    let config = VaultConfig { presets: state.picked.clone(), ..app.vault_config.clone() };
    let names: Vec<String> = categories::all(&config).into_iter().filter(|category| category.is_wanted).map(|category| category.name).collect();
    let about = if state.picked.is_empty() { "Nothing picked: the usual folders. " } else { "Your folders: " };
    let automatic = row![
        column![
            text("Keep it organized").size(13).color(p.text_primary),
            text("New loose notes and text files go to their folder by themselves.").size(11).color(p.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        motion::switch(state.is_automatic, p, send(Event::Automatic(!state.is_automatic))),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let content = column![
        text("What do you do?").size(20).font(SEMIBOLD).color(p.text_primary),
        text("Pick everything that fits you. A folder appears when its first note comes, never empty.").size(12).color(p.text_muted),
        text_input("Search: student, shop, music…", &state.typed)
            .id(input_id())
            .on_input(|typed| send(Event::Typed(typed)))
            .size(13)
            .padding([8, 10])
            .style(theme::framed_input),
        container(scrollable(container(list).padding(Padding::ZERO.right(12))).direction(theme::scrollbar()).style(theme::subtle_scrollable)).height(Length::Fill),
        text(format!("{about}{}", names.join(", "))).size(12).color(p.text_primary),
        automatic,
    ]
    .push(state.problem.as_ref().map(|problem| text(problem.as_str()).size(12).color(p.danger)))
    .push(row![
        text("Nothing moves or goes away before you have seen the list.").size(11).color(p.text_quiet).width(Length::Fill),
        connect::action("Cancel", false, Some(send(Event::Close))),
        connect::action("Sort by names only", false, Some(send(Event::Apply))),
        if super::categories::has_plan(app) { connect::action("Show the list of my AI", true, Some(send(Event::ShowPlan))) } else { connect::action("Let my AI sort", true, Some(send(Event::AskAi))) },
    ].spacing(8).align_y(Alignment::Center))
    .spacing(12);
    Some(over(content.into(), WIDTH))
}

/// What to do while the AI works.
fn view_waiting<'a>(p: PaletteTokens) -> Element<'a, Message> {
    let step = |words: &'a str| text(words).size(13).color(p.text_primary);
    let content = column![
        text("Now ask your AI").size(20).font(SEMIBOLD).color(p.text_primary),
        step("1. Open a new chat in Claude, Codex or Antigravity."),
        step("2. Paste (Ctrl+V) and send. The text is already copied."),
        step("3. Come back here. Its list opens by itself, and you say yes or no."),
        text("Your AI cannot move anything. It needs to be connected: Settings, Connect your AI.").size(12).color(p.text_muted),
        row![Space::new().width(Length::Fill), connect::action("Copy again", false, Some(send(Event::AskAi))), connect::action("Close", true, Some(send(Event::Close)))].spacing(8),
    ]
    .spacing(14);
    over(content.into(), 520.0)
}

fn over(content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    let card = mouse_area(container(content).padding(20).max_width(width).max_height(760.0).style(theme::floating_popover_container)).on_press(Message::Noop);
    let backdrop = mouse_area(container(Space::new().width(Length::Fill).height(Length::Fill)).style(theme::modal_backdrop_container)).on_press(send(Event::Close));
    let placed = container(card).center_x(Length::Fill).center_y(Length::Fill).padding(24);
    stack![opaque(backdrop), placed].into()
}

#[cfg(test)]
mod tests {
    use super::super::{loading, tests::test_app, update as send_to};
    use super::*;

    #[test]
    fn a_cook_gets_folders_for_cooking_and_sees_the_moves_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        let _ = loading::start(&mut app, true);
        assert!(dir.path().join("Projects/Example project.md").is_file() && !dir.path().join("Planning").exists());
        std::fs::create_dir_all(dir.path().join("Old/Empty")).expect("folder");
        std::fs::write(dir.path().join("Soup recipe.md"), "Hot").expect("note");
        app.notes.push(dir.path().join("Soup recipe.md"));

        let _ = send_to(&mut app, send(Event::Open));
        assert!(view(&app, theme::current()).is_some());
        assert_eq!(app.extra.organizer.as_ref().map(|state| state.picked.clone()).as_deref(), Some(&[presets::FEW.to_string()][..]), "a good start");
        let _ = send_to(&mut app, send(Event::Typed("dessert".into())));
        assert!(view(&app, theme::current()).is_some());
        for name in ["Cook", "Student", "Student", "Traveler", "Fitness", "Planner"] {
            let _ = send_to(&mut app, send(Event::Pick(name)));
        }
        let picked = app.extra.organizer.as_ref().map(|state| state.picked.clone());
        assert_eq!(picked.as_deref(), Some(&["Cook", "Traveler", "Fitness", "Planner"].map(String::from)[..]), "as many as you like");
        for name in ["Fitness", "Planner"] {
            let _ = send_to(&mut app, send(Event::Pick(name)));
        }
        let _ = send_to(&mut app, send(Event::AskAi));
        assert!(app.extra.organizer.as_ref().is_some_and(|state| state.is_waiting) && view(&app, theme::current()).is_some());
        let _ = send_to(&mut app, send(Event::Open));
        let _ = send_to(&mut app, send(Event::Apply));
        assert!(app.extra.organizer.is_none());
        let is_there = |path: &str| dir.path().join(path).exists();
        assert!(!is_there("Recipes") && !is_there("Trips") && is_there("Old/Empty"), "nothing before a yes");
        assert!(is_there("Soup recipe.md") && app.extra.categories.is_asking(), "moved only after a yes");
        let _ = send_to(&mut app, Message::Categories(super::super::categories::Event::MoveNow));
        assert!(is_there("Recipes/Soup recipe.md") && !is_there("Trips") && !is_there("Old") && !is_there("Projects") && !is_there("Decisions"));
        let _ = send_to(&mut app, Message::Categories(super::super::categories::Event::UndoMoves));
        assert!(is_there("Soup recipe.md") && is_there("Old") && !is_there("Recipes"));
        assert_eq!(VaultConfig::load(dir.path()).expect("config").presets, ["Cook", "Traveler"]);
    }
}
