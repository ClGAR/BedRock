//! The page a new user sees first: where the notes are, how the app looks, and signing in for
//! those who want to sync. Settings can show it again.

use std::path::PathBuf;

use iced::futures::channel::oneshot;
use iced::widget::{Space, button, column, container, mouse_area, opaque, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Task};

use super::icons::{self, IconKind};
use super::settings::{self, SettingsTab};
use super::theme::{self, PaletteTokens, ThemePreset};
use super::{App, Message, cloud, home, platform, tour};

const WIDTH: f32 = 560.0;

#[derive(Debug, Clone)]
pub enum Event {
    Open,
    PickFolder,
    Picked(Option<PathBuf>),
    /// Opens the vault, and then the sign-in page if wanted.
    Start { sign_in: Option<cloud::SignIn> },
}

#[derive(Debug, Default)]
pub struct Welcome {
    problem: Option<String>,
}

/// The folder offered to new users.
pub fn suggested_vault() -> PathBuf {
    platform::documents().unwrap_or_else(|| PathBuf::from(".")).join("BedRock")
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Open => {
            app.settings_open = false;
            app.vault_input = app.vault_root.to_string_lossy().into_owned();
            app.extra.welcome = Some(Welcome::default());
        }
        Event::PickFolder => {
            let (send, chosen) = oneshot::channel();
            // The dialog blocks, so it gets its own thread.
            let _ = std::thread::Builder::new().spawn(move || send.send(platform::pick_folder("Choose the folder for your notes")));
            return Task::perform(chosen, |folder| Message::Welcome(Event::Picked(folder.ok().flatten())));
        }
        Event::Picked(Some(folder)) => app.vault_input = folder.to_string_lossy().into_owned(),
        Event::Picked(None) => {}
        Event::Start { sign_in } => {
            let ready = super::validate_vault_path(&app.vault_input).map_err(str::to_string).and_then(|folder| {
                let made = std::fs::create_dir_all(&folder);
                made.map(|()| folder).map_err(|err| format!("This folder cannot be used: {err}"))
            });
            let folder = match ready {
                Ok(folder) => folder,
                Err(problem) => {
                    app.extra.welcome = Some(Welcome { problem: Some(problem) });
                    return Task::none();
                }
            };
            app.extra.welcome = None;
            app.options.show_guide = true;
            super::persist_app_prefs(app);
            // Without a watcher no vault was opened yet.
            let is_open = app._watcher.is_some() && folder == app.vault_root;
            let opened = if is_open { Task::none() } else { super::update(app, Message::SwitchVault) };
            home::open(app);
            if let Some(way) = sign_in {
                let page = super::update(app, Message::OpenSettingsAt(SettingsTab::Sync));
                return Task::batch([opened, page, super::update(app, Message::Cloud(cloud::Event::Open(way)))]);
            }
            // Only for new users, not for those who came back to this page.
            if !is_open {
                tour::update(app, tour::Event::Start);
            }
            return opened;
        }
    }
    Task::none()
}

fn part<'a>(title: &'a str, about: &'a str, content: impl Into<Element<'a, Message>>, p: PaletteTokens) -> Element<'a, Message> {
    column![
        text(title).size(14).color(p.text_primary),
        text(about).size(12).color(p.text_quiet),
        Space::new().height(4),
        content.into(),
    ]
    .spacing(4)
    .into()
}

pub fn view(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let state = app.extra.welcome.as_ref()?;
    let send = |event| Message::Welcome(event);
    let window_button = |icon, message| button(icons::icon(icon, 12.0, p.text_muted)).padding([10, 16]).style(theme::ghost_button).on_press(message);
    let bar = row![
        mouse_area(Space::new().width(Length::Fill).height(super::TAB_BAR_HEIGHT)).on_press(Message::TitlebarPress),
        window_button(IconKind::WindowMinimize, Message::WindowMinimize),
        window_button(IconKind::Close, Message::WindowClose),
    ]
    .align_y(Alignment::Center);

    let title = column![
        super::view_home_icon(&app.home_icon_cache, 48.0),
        text("Welcome to BedRock").size(28).color(p.text_primary),
        text("Your notes, as plain files on your own computer.").size(14).color(p.text_muted),
    ]
    .spacing(10)
    .align_x(Alignment::Center);

    let folder = row![
        text_input("Folder for your notes", &app.vault_input)
            .on_input(Message::VaultInputChanged)
            .on_submit(send(Event::Start { sign_in: None }))
            .size(13)
            .padding([8, 10])
            .style(theme::framed_input),
        button(text("Browse…").size(13)).padding([8, 14]).style(theme::choice_card(p, false)).on_press(send(Event::PickFolder)),
    ]
    .spacing(8);
    let folder = column![folder].push(state.problem.as_ref().map(|problem| text(problem).size(12).color(p.danger))).spacing(6);

    let themes = ThemePreset::ALL.chunks(4).map(|line| {
        row(line.iter().map(|preset| settings::theme_card(app, *preset, p))).spacing(12).into()
    });
    let begin = button(container(text("Start").size(15).font(settings::SEMIBOLD)).center_x(Length::Fill))
        .width(Length::Fill)
        .padding([12, 16])
        .style(theme::primary_button)
        .on_press(send(Event::Start { sign_in: None }));
    // Only what works is offered. Settings has the same.
    let ways = [("GitHub", cloud::SignIn::GitHubCode), ("Google", cloud::SignIn::Google)];
    let ways = ways.into_iter().filter(|(_, way)| app.extra.cloud.knows_app(*way)).map(|(name, way)| {
        let words = text(format!("Sign in with {name}")).size(12);
        button(words).padding([6, 10]).style(theme::choice_card(p, false)).on_press(send(Event::Start { sign_in: Some(way) })).into()
    });
    let sync = text("Notes on other computers too? You can also do this later in Settings.").size(12).color(p.text_muted).width(Length::Fill);
    let page = column![
        container(title).center_x(Length::Fill),
        part("Where should your notes be?", "Leave it like this, or choose a folder that has notes already.", folder, p),
        part("How should it look?", "You can change this later in Settings.", column(themes).spacing(12), p),
        column![
            begin,
            container(text("No account and no internet needed.").size(12).color(p.text_quiet)).center_x(Length::Fill),
            row![sync, row(ways).spacing(8)].spacing(12).align_y(Alignment::Center),
        ]
        .spacing(10),
    ]
    .spacing(24)
    .max_width(WIDTH);
    let page = scrollable(container(page).center_x(Length::Fill).padding(iced::Padding::from([12, 24]).bottom(32.0)))
        .direction(theme::scrollbar()).style(theme::subtle_scrollable)
        .height(Length::Fill);
    let all = container(column![bar, page]).width(Length::Fill).height(Length::Fill).style(theme::modal_content_container);
    Some(opaque(all))
}

#[cfg(test)]
mod tests {
    use super::super::{ViewMode, tests::test_app, update as send_to};
    use super::*;

    #[test]
    fn a_new_user_chooses_a_folder_and_lands_on_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "x").expect("file");
        let mut app = test_app("");
        app.extra.welcome = Some(Welcome::default());
        let p = theme::current();
        app.vault_input = file.to_string_lossy().into_owned();
        let _ = send_to(&mut app, Message::Welcome(Event::Start { sign_in: None }));
        assert!(app.extra.welcome.as_ref().is_some_and(|state| state.problem.is_some()));
        assert!(view(&app, p).is_some());

        let vault = dir.path().join("My notes");
        let _ = send_to(&mut app, Message::Welcome(Event::Picked(Some(vault.clone()))));
        let _ = send_to(&mut app, Message::Welcome(Event::Picked(None)));
        let _ = send_to(&mut app, Message::Welcome(Event::Start { sign_in: Some(cloud::SignIn::GitHubCode) }));
        assert!(view(&app, p).is_none());
        assert_eq!((app.vault_root.as_path(), app.mode), (vault.as_path(), ViewMode::Home));
        assert!(!app.notes.is_empty(), "two notes to start with");
        assert!(app.settings_open && app.settings_tab == SettingsTab::Sync);
    }
}
