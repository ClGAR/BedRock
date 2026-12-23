//! Pinned tabs, the menu of a tab, and workspaces: named sets of tabs and open sidebars.

use std::path::{Path, PathBuf};

use iced::widget::{Space, button, column, container, mouse_area, opaque, operation, row, scrollable, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding, Point, Task};

use super::icons::{self, IconKind};
use super::settings::SEMIBOLD;
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, connect, dialog, launch, split, stacks};
use crate::vault_config;

const MENU: iced::Size = iced::Size::new(190.0, 178.0);

#[derive(Debug, Clone)]
pub enum Event {
    TabMenu(usize),
    CloseMenu,
    /// Pins the tab or lets it go.
    Pin(usize),
    PinOpenNote,
    CloseOthers(usize),
    NewWindow(PathBuf),
    Workspaces,
    CloseWorkspaces,
    Typed(String),
    Save,
    Open(usize),
    Delete(usize),
}

/// Paths are inside the vault, with `/`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Workspace {
    name: String,
    tabs: Vec<String>,
    /// The open note, on the left if there are two.
    active: String,
    beside: String,
    has_sidebar: bool,
    has_inspector: bool,
}

#[derive(Default)]
pub struct Layouts {
    pub pins: Vec<PathBuf>,
    pub menu: Option<(usize, Point)>,
    /// The list of workspaces with the name being typed, while it is open.
    pub list: Option<(Vec<Workspace>, String)>,
}

fn send(event: Event) -> Message {
    Message::Layouts(event)
}

fn input_id() -> iced::widget::Id {
    iced::widget::Id::new("workspace-name")
}

fn file(root: &Path, name: &str) -> PathBuf {
    root.join(".bedrock").join(name)
}

fn write(root: &Path, name: &str, text: &str) -> Result<(), String> {
    let path = file(root, name);
    std::fs::create_dir_all(root.join(".bedrock")).and_then(|()| std::fs::write(path, text)).map_err(|err| err.to_string())
}

/// A stored path, if it is a note inside the vault that still exists.
fn stored(root: &Path, line: &str) -> Option<PathBuf> {
    let is_plain = Path::new(line).components().all(|part| matches!(part, std::path::Component::Normal(_)));
    let path: PathBuf = root.join(line).components().collect();
    (is_plain && !line.is_empty() && path.is_file()).then_some(path)
}

fn save_pins(app: &mut App) {
    let lines: String = app.extra.layouts.pins.iter().map(|pin| vault_config::relative(&app.vault_root, pin) + "\n").collect();
    if let Err(problem) = write(&app.vault_root, "pinned.txt", &lines) {
        app.status = format!("The pinned tabs could not be saved: {problem}");
    }
}

pub fn is_pinned(app: &App, note: &Path) -> bool {
    app.extra.layouts.pins.iter().any(|pin| super::same_note(&app.vault_root, pin, note))
}

/// Puts the pinned tabs first, in their order. The open note stays open.
fn arrange(app: &mut App) {
    let open = app.open_tabs.get(app.active_tab).cloned();
    let mut tabs = app.extra.layouts.pins.clone();
    let others: Vec<PathBuf> = std::mem::take(&mut app.open_tabs).into_iter().filter(|tab| !is_pinned(app, tab)).collect();
    tabs.extend(others);
    app.active_tab = open.and_then(|open| tabs.iter().position(|tab| super::same_note(&app.vault_root, tab, &open))).unwrap_or(0);
    app.open_tabs = tabs;
}

/// Opens the pinned tabs of a vault that was just opened.
pub fn start(app: &mut App) {
    let lines = std::fs::read_to_string(file(&app.vault_root, "pinned.txt")).unwrap_or_default();
    let mut pins: Vec<PathBuf> = Vec::new();
    for pin in lines.lines().filter_map(|line| stored(&app.vault_root, line.trim())) {
        if !pins.contains(&pin) {
            pins.push(pin);
        }
    }
    app.extra.layouts = Layouts { pins, ..Layouts::default() };
    arrange(app);
}

pub fn note_moved(app: &mut App, old: &Path, new: &Path) {
    let root = app.vault_root.clone();
    let pin = app.extra.layouts.pins.iter_mut().find(|pin| super::same_note(&root, pin, old));
    if let Some(pin) = pin {
        *pin = new.to_path_buf();
        save_pins(app);
    }
}

pub fn note_gone(app: &mut App, note: &Path) {
    if is_pinned(app, note) {
        let root = app.vault_root.clone();
        app.extra.layouts.pins.retain(|pin| !super::same_note(&root, pin, note));
        save_pins(app);
    }
}

fn pin(app: &mut App, note: &Path) {
    if is_pinned(app, note) {
        note_gone(app, note);
    } else {
        app.extra.layouts.pins.push(note.to_path_buf());
        save_pins(app);
    }
    arrange(app);
}

fn parse(text: &str) -> Vec<Workspace> {
    let mut found: Vec<Workspace> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("# ") {
            found.push(Workspace { name: name.trim().to_string(), ..Workspace::default() });
        } else if let (Some(space), Some((key, value))) = (found.last_mut(), line.split_once('=')) {
            match key {
                "tab" => space.tabs.push(value.to_string()),
                "active" => space.active = value.to_string(),
                "beside" => space.beside = value.to_string(),
                "sidebar" => space.has_sidebar = value == "true",
                "inspector" => space.has_inspector = value == "true",
                _ => {}
            }
        }
    }
    found
}

fn serialize(spaces: &[Workspace]) -> String {
    let mut out = String::new();
    for space in spaces {
        out += &format!("# {}\nsidebar={}\ninspector={}\nactive={}\nbeside={}\n", space.name, space.has_sidebar, space.has_inspector, space.active, space.beside);
        out.extend(space.tabs.iter().map(|tab| format!("tab={tab}\n")));
    }
    out
}

/// What is open now.
fn current(app: &App, name: &str) -> Workspace {
    let relative = |note: &PathBuf| vault_config::relative(&app.vault_root, note);
    let open = app.selected_note.as_ref().map(relative).unwrap_or_default();
    let (active, beside) = match &app.extra.split {
        Some(split) if split.is_left => (relative(&split.path), open),
        Some(split) => (open, relative(&split.path)),
        None => (open, String::new()),
    };
    Workspace {
        name: name.to_string(),
        tabs: app.open_tabs.iter().map(relative).collect(),
        active,
        beside,
        has_sidebar: app.sidebar_open,
        has_inspector: app.inspector_open,
    }
}

fn open(app: &mut App, space: &Workspace) {
    super::flush_all_pending_saves(app);
    if app.is_dirty {
        // The status says why it could not be saved.
        return;
    }
    app.extra.split = None;
    app.open_tabs = space.tabs.iter().filter_map(|tab| stored(&app.vault_root, tab)).collect();
    app.active_tab = 0;
    arrange(app);
    app.sidebar_open = space.has_sidebar;
    app.inspector_open = space.has_inspector;
    let note = stored(&app.vault_root, &space.active).or_else(|| app.open_tabs.first().cloned());
    if let Some(note) = note {
        app.mode = ViewMode::Note;
        app.last_content_mode = ViewMode::Note;
        super::open_note_in_tab(app, note, true);
        if let Some(beside) = stored(&app.vault_root, &space.beside) {
            split::open(app, Some(beside));
        }
    }
    app.status = format!("Workspace {}", space.name);
}

/// Changes the stored workspaces and the list on the screen.
fn store(app: &mut App, change: impl FnOnce(&mut Vec<Workspace>)) {
    let Some((spaces, _)) = &mut app.extra.layouts.list else {
        return;
    };
    change(spaces);
    let text = serialize(spaces);
    if let Err(problem) = write(&app.vault_root, "workspaces.txt", &text) {
        app.status = format!("The workspaces could not be saved: {problem}");
    }
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    app.extra.layouts.menu = None;
    match event {
        Event::TabMenu(idx) => {
            super::close_transient_overlays(app);
            app.extra.layouts.menu = Some((idx, super::last_cursor_pos().unwrap_or(app.cursor_pos)));
        }
        Event::CloseMenu => {}
        Event::Pin(idx) => {
            if let Some(note) = app.open_tabs.get(idx).cloned() {
                pin(app, &note);
            }
        }
        Event::PinOpenNote => {
            if let Some(note) = app.selected_note.clone() {
                pin(app, &note);
                app.status = if is_pinned(app, &note) { "Pinned" } else { "Not pinned anymore" }.to_string();
            }
        }
        Event::CloseOthers(idx) => {
            let Some(kept) = app.open_tabs.get(idx).cloned() else {
                return Task::none();
            };
            let (stay, gone): (Vec<_>, Vec<_>) = app.open_tabs.iter().cloned().partition(|tab| *tab == kept || is_pinned(app, tab));
            app.extra.closed_tabs.retain(|tab| !gone.contains(tab));
            app.extra.closed_tabs.extend(gone);
            app.open_tabs = stay;
            app.mode = ViewMode::Note;
            super::open_note_in_tab(app, kept, true);
        }
        Event::NewWindow(note) => {
            super::flush_all_pending_saves(app);
            app.menu_open = false;
            app.status = match launch::open_window(&app.vault_root, &note) {
                Ok(()) => format!("{} opens in its own window", super::note_title(&note)),
                Err(problem) => format!("The window could not be opened: {problem}"),
            };
        }
        Event::Workspaces => {
            super::close_transient_overlays(app);
            let text = std::fs::read_to_string(file(&app.vault_root, "workspaces.txt")).unwrap_or_default();
            app.extra.layouts.list = Some((parse(&text), String::new()));
            return operation::focus(input_id());
        }
        Event::CloseWorkspaces => app.extra.layouts.list = None,
        Event::Typed(name) => {
            if let Some((_, typed)) = &mut app.extra.layouts.list {
                *typed = name;
            }
        }
        Event::Save => {
            let name = app.extra.layouts.list.as_ref().map(|(_, typed)| typed.trim().to_string()).unwrap_or_default();
            if name.is_empty() {
                return Task::none();
            }
            let space = current(app, &name);
            store(app, |spaces| {
                spaces.retain(|other| other.name.to_lowercase() != name.to_lowercase());
                spaces.insert(0, space);
            });
            if let Some((_, typed)) = &mut app.extra.layouts.list {
                typed.clear();
            }
        }
        Event::Open(idx) => {
            let space = app.extra.layouts.list.take().and_then(|(spaces, _)| spaces.into_iter().nth(idx));
            if let Some(space) = space {
                open(app, &space);
            }
        }
        Event::Delete(idx) => store(app, |spaces| {
            if idx < spaces.len() {
                spaces.remove(idx);
            }
        }),
    }
    Task::none()
}

fn view_menu(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let (idx, at) = app.extra.layouts.menu?;
    let note = app.open_tabs.get(idx)?;
    let item = |icon: IconKind, label: &'static str, message: Option<Message>| {
        button(row![icons::icon(icon, 13.0, p.text_muted), text(label).size(12)].spacing(9).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding([5, 8])
            .style(theme::ghost_button)
            .on_press_maybe(message)
    };
    let is_pinned = is_pinned(app, note);
    let items = column![
        item(IconKind::Pin, if is_pinned { "Unpin" } else { "Pin" }, Some(send(Event::Pin(idx)))),
        item(IconKind::ExternalLink, "Open in new window", Some(send(Event::NewWindow(note.clone())))),
        item(IconKind::PanelRight, if app.options.stacked_tabs { "Tabs on top" } else { "Stack tabs" }, Some(stacks::toggle())),
        super::menu_divider(),
        item(IconKind::Close, "Close", (!is_pinned).then_some(Message::CloseTab(idx))),
        item(IconKind::FoldVertical, "Close others", (app.open_tabs.len() > 1).then_some(send(Event::CloseOthers(idx)))),
    ];
    let card = container(items).width(MENU.width).padding(5).style(theme::floating_popover_container);
    let at = super::clamp_popup_pos(at, MENU.width, MENU.height, app.window_size);
    let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(send(Event::CloseMenu)).on_right_press(send(Event::CloseMenu));
    Some(stack![opaque(backdrop), container(card).padding(Padding::ZERO.top(at.y).left(at.x))].into())
}

pub fn view(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let Some((spaces, typed)) = &app.extra.layouts.list else {
        return view_menu(app, p);
    };
    let mut list = column![].spacing(4).width(Length::Fill);
    for (idx, space) in spaces.iter().enumerate() {
        let count = if space.tabs.len() == 1 { "1 tab".to_string() } else { format!("{} tabs", space.tabs.len()) };
        let label = row![text(&space.name).size(13).color(p.text_primary).width(Length::Fill), text(count).size(11).color(p.text_quiet)].align_y(Alignment::Center);
        let remove = button(icons::icon(IconKind::Close, 12.0, p.text_quiet)).padding(6).style(theme::ghost_button).on_press(send(Event::Delete(idx)));
        list = list.push(
            row![
                button(label).width(Length::Fill).padding([8, 10]).style(theme::ghost_button).on_press(send(Event::Open(idx))),
                super::hint(remove, "Forget this workspace. The notes stay", iced::widget::tooltip::Position::Left),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    let about = if spaces.is_empty() { "Nothing saved yet. Open the notes you need together, then give them a name." } else { "Click one to open its tabs again." };
    let name = text_input("Name, like Work or School", typed)
        .id(input_id())
        .on_input(|typed| send(Event::Typed(typed)))
        .on_submit(send(Event::Save))
        .size(13)
        .padding([8, 10])
        .style(theme::framed_input);
    let content = column![
        text("Workspaces").size(18).font(SEMIBOLD).color(p.text_primary),
        text(about).size(12).color(p.text_muted),
        scrollable(list).direction(theme::scrollbar()).style(theme::subtle_scrollable),
        row![name, connect::action("Save what is open", true, (!typed.trim().is_empty()).then_some(send(Event::Save)))].spacing(8).align_y(Alignment::Center),
    ]
    .spacing(12);
    Some(dialog::view(content, 480.0, send(Event::CloseWorkspaces)))
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update as send_to};
    use super::*;

    fn vault() -> (tempfile::TempDir, App, Vec<PathBuf>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let notes: Vec<PathBuf> = ["A", "B", "C"].iter().map(|name| dir.path().join(format!("{name}.md"))).collect();
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = notes.clone();
        for note in &notes {
            std::fs::write(note, "x").expect("note");
            let _ = send_to(&mut app, Message::SelectNote(note.clone()));
        }
        (dir, app, notes)
    }

    #[test]
    fn pinned_tabs_come_first_stay_open_and_return() {
        let (_dir, mut app, notes) = vault();
        let [a, b, c] = [&notes[0], &notes[1], &notes[2]].map(Clone::clone);
        let _ = send_to(&mut app, send(Event::Pin(2)));
        assert_eq!((&app.open_tabs, app.active_tab), (&vec![c.clone(), a.clone(), b.clone()], 0));
        let _ = send_to(&mut app, Message::CloseTab(0));
        assert_eq!(app.open_tabs.len(), 3, "a pinned tab does not close");
        let _ = send_to(&mut app, send(Event::TabMenu(1)));
        assert!(view(&app, theme::current()).is_some());
        let _ = send_to(&mut app, send(Event::CloseOthers(1)));
        assert_eq!((&app.open_tabs, &app.selected_note), (&vec![c.clone(), a.clone()], &Some(a.clone())));
        assert_eq!(app.extra.closed_tabs, [b.clone()]);

        app.open_tabs = vec![a.clone()];
        app.active_tab = 0;
        start(&mut app);
        assert_eq!((&app.open_tabs, app.active_tab), (&vec![c.clone(), a.clone()], 1), "after a restart");
        let moved = c.with_file_name("D.md");
        file_menu_rename(&mut app, &c, &moved);
        assert!(is_pinned(&app, &moved) && !is_pinned(&app, &c));
        std::fs::write(file(&app.vault_root, "pinned.txt"), "../x.md\nD.md\nD.md\ngone.md\n").expect("write");
        start(&mut app);
        assert_eq!(app.extra.layouts.pins, [moved]);
        let _ = send_to(&mut app, send(Event::Pin(0)));
        assert!(app.extra.layouts.pins.is_empty());
    }

    fn file_menu_rename(app: &mut App, old: &Path, new: &Path) {
        super::super::file_menu::relocate(app, old, new).expect("renamed");
    }

    #[test]
    fn a_workspace_brings_its_tabs_and_panes_back() {
        let (_dir, mut app, notes) = vault();
        app.inspector_open = true;
        split::open(&mut app, Some(notes[0].clone()));
        let _ = send_to(&mut app, send(Event::Workspaces));
        let _ = send_to(&mut app, send(Event::Save));
        let _ = send_to(&mut app, send(Event::Typed("Work = a".into())));
        let _ = send_to(&mut app, send(Event::Save));
        assert!(view(&app, theme::current()).is_some());
        let _ = send_to(&mut app, send(Event::CloseWorkspaces));

        app.extra.split = None;
        app.inspector_open = false;
        app.open_tabs = vec![notes[1].clone()];
        std::fs::remove_file(&notes[1]).expect("gone");
        let _ = send_to(&mut app, send(Event::Workspaces));
        let _ = send_to(&mut app, send(Event::Open(0)));
        assert_eq!(app.open_tabs, [notes[0].clone(), notes[2].clone()], "without the deleted note");
        assert_eq!(app.selected_note.as_ref(), Some(&notes[0]));
        assert_eq!(app.extra.split.as_ref().map(|split| &split.path), Some(&notes[2]));
        assert!(app.inspector_open && app.extra.layouts.list.is_none());
        let _ = send_to(&mut app, send(Event::Workspaces));
        let _ = send_to(&mut app, send(Event::Delete(0)));
        assert_eq!(std::fs::read_to_string(file(&app.vault_root, "workspaces.txt")).expect("read"), "");
    }
}
