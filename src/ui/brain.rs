//! The graph as part of another page: the brain map on Home, and the example in the settings.

use std::path::PathBuf;

use std::collections::HashSet;

use iced::widget::{Space, button, column, row, text, text_input};
use iced::{Alignment, Element, Length};

use super::graph_view::{self, GraphLayout, GraphStyle};
use super::space::{Inset, Place, SpaceView};
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, extras, motion};
use crate::{graph, search, templates, vault_config};

/// Rings on the map; more would hide it.
const MAX_MARKS: usize = 5;

/// A placed graph with what it was made for.
#[derive(Default)]
struct Scene {
    layout: GraphLayout,
    /// The notes that changed last.
    marks: Vec<usize>,
    key: u64,
}

/// Which notes the map on Home shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct Filter {
    typed: String,
    /// Only notes with a link to another note.
    is_linked: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    Typed(String),
    Linked,
}

#[derive(Default)]
pub struct Brain {
    filter: Filter,
    home: Scene,
    example: Scene,
}

impl Brain {
    /// Links or folder colors are different now.
    pub fn forget(&mut self) {
        (self.home.key, self.example.key) = (0, 0);
    }

    /// How many notes the map shows, if not all.
    pub fn shown(&self) -> Option<usize> {
        (self.filter != Filter::default()).then_some(self.home.layout.nodes.len())
    }
}

pub fn update(app: &mut App, event: Event) {
    let filter = &mut app.extra.brain.filter;
    match event {
        Event::Typed(typed) => filter.typed = typed,
        Event::Linked => filter.is_linked = !filter.is_linked,
    }
}

/// The notes a filter lets through: all words are in the name or folder.
fn filtered(app: &App, filter: &Filter) -> Vec<PathBuf> {
    let words: Vec<String> = filter.typed.split_whitespace().map(search::fold).collect();
    let keys: HashSet<String> = if filter.is_linked { app.notes.iter().filter_map(|note| graph::normalize_note_key(note)).collect() } else { HashSet::new() };
    let is_linked = |note: &PathBuf| {
        let own = graph::normalize_note_key(note);
        let is_other = |key: &String| keys.contains(key) && own.as_ref() != Some(key);
        app.graph.outgoing_links(note).iter().any(is_other) || app.graph.backlinks_for(note).iter().any(|other| other != note)
    };
    let is_named = |note: &PathBuf| {
        let path = search::fold(&vault_config::relative(&app.vault_root, &note.with_extension("")));
        words.iter().all(|word| path.contains(word))
    };
    app.notes.iter().filter(|note| is_named(note) && (!filter.is_linked || is_linked(note))).cloned().collect()
}

/// The filter of the map: a word, and only notes with links.
pub fn filter_row(app: &App, p: PaletteTokens) -> Element<'_, Message> {
    let filter = &app.extra.brain.filter;
    let field = text_input("Show only: name or folder", &filter.typed).on_input(|typed| Message::Brain(Event::Typed(typed))).size(12).padding([6, 9]).width(180).style(theme::framed_input);
    let color = if filter.is_linked { p.accent } else { p.text_muted };
    let style = if filter.is_linked { theme::ghost_button_active } else { theme::ghost_button };
    let linked = button(text("Only linked").size(12).color(color)).padding([6, 9]).style(style).on_press(Message::Brain(Event::Linked));
    let empty = (app.extra.brain.shown() == Some(0)).then(|| text("No note fits").size(12).color(p.text_quiet));
    column![row![field, linked].spacing(6).align_y(Alignment::Center)].push(empty).spacing(6).into()
}

fn place(app: &App, scene: &mut Scene, style: GraphStyle, filter: &Filter) {
    let newest: Vec<&PathBuf> = app.extra.activity.iter().flat_map(|activity| &activity.changed).filter(|note| !note.is_gone).map(|note| &note.path).take(MAX_MARKS).collect();
    // The solar rings have the open note in the middle.
    let center = app.selected_note.as_deref().filter(|_| style == GraphStyle::SolarRings);
    let key = motion::key((&app.vault_root, app.notes.len(), style.id(), &newest, center, filter, app.options.note_shape.id()));
    if scene.key == key {
        return;
    }
    let mut notes = if *filter == Filter::default() { app.notes.clone() } else { filtered(app, filter) };
    // Patterns for new notes are no thoughts.
    notes.retain(|note| !templates::is_template(&app.vault_root, note));
    let mut layout = graph_view::styled_layout(&notes, &app.graph, style, center);
    extras::color_graph(app, &mut layout);
    scene.marks = newest.iter().filter_map(|path| layout.nodes.iter().position(|node| node.path == **path)).collect();
    scene.layout = layout;
    scene.key = key;
}

/// Places the graphs that are shown, and drops those that are not.
pub fn follow(app: &mut App) {
    let mut brain = std::mem::take(&mut app.extra.brain);
    let is_example = app.settings_open && !app.settings_tab.is_own_page();
    if app.extra.loading.is_none() {
        if app.mode == ViewMode::Home && !app.settings_open {
            place(app, &mut brain.home, app.options.graph_style, &brain.filter);
        }
        if is_example {
            place(app, &mut brain.example, app.options.graph_style, &Filter::default());
        }
    }
    if app.mode != ViewMode::Home && brain.home.key != 0 {
        brain.home = Scene::default();
    }
    if !is_example && brain.example.key != 0 {
        brain.example = Scene::default();
    }
    app.extra.brain = brain;
}

fn view<'a>(app: &App, scene: &'a Scene, place: Place, inset: Inset, is_on_scrolled_page: bool, p: PaletteTokens) -> Element<'a, Message> {
    if scene.layout.nodes.is_empty() {
        return Space::new().width(Length::Fill).height(Length::Fill).into();
    }
    SpaceView {
        layout: &scene.layout,
        selected_path: None,
        marks: &scene.marks,
        palette: p,
        pixel_scale: extras::pixel_scale(app),
        motion: extras::motion(app),
        place,
        inset,
        is_on_scrolled_page,
    }
    .into()
}

/// All notes as a brain, behind the other parts of Home. A click opens a note.
pub fn home_map(app: &App, inset: Inset, is_on_scrolled_page: bool, p: PaletteTokens) -> Element<'_, Message> {
    view(app, &app.extra.brain.home, Place::Home, inset, is_on_scrolled_page, p)
}

/// The graph in the chosen style, without a frame, so that it is one with the page.
pub fn example(app: &App, p: PaletteTokens) -> Element<'_, Message> {
    view(app, &app.extra.brain.example, Place::Example, Inset::default(), true, p)
}
