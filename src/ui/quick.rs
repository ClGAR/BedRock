//! Fast ways to things: the menus after `/` and `[[` in a line, and which notes are used most.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use iced::widget::{button, column, container, operation, row, text, text_editor};
use iced::{Alignment, Element, Length, Task};

use super::blocks::Block;
use super::context_menu::ContextAction as Action;
use super::theme::{self, PaletteTokens};
use super::{App, Message};
use crate::{search, sync_info, templates, vault_config};

const SLASH: [(&str, &str, Action); 13] = [
    ("Heading 1", "# large title h1", Action::ParaH1),
    ("Heading 2", "## h2", Action::ParaH2),
    ("Heading 3", "### h3", Action::ParaH3),
    ("Bullet list", "- list item", Action::ParaBullet),
    ("Checklist", "- [ ] task todo", Action::ParaChecklist),
    ("Quote", "> text of others", Action::ParaQuote),
    ("Code block", "``` program", Action::ParaCodeBlock),
    ("Table", "| rows and columns", Action::InsertTable),
    ("Callout", "> [!note] box", Action::InsertCallout),
    ("Line", "--- divider rule", Action::InsertHr),
    ("Template", "insert a template", Action::InsertTemplate),
    ("Link to today", "[[daily note]] date", Action::InsertDailyLink),
    ("Link", "[[note]]", Action::AddLink),
];

/// What fits the text after the slash. Empty if the line is no command.
pub fn slash_items(line: &str) -> Vec<(&'static str, &'static str, Action)> {
    // `/home/me` and `/ 2` are text.
    let Some(typed) = line.strip_prefix('/').filter(|typed| !typed.starts_with(' ') && !typed.contains('/')) else {
        return Vec::new();
    };
    let typed = search::fold(typed);
    let fits = |text: &str| search::fold(text).split(' ').any(|word| word.starts_with(&typed)) || search::fold(text).starts_with(&typed);
    let mut found: Vec<_> = SLASH.into_iter().filter(|(label, _, _)| fits(label)).collect();
    found.extend(SLASH.into_iter().filter(|(label, about, _)| !fits(label) && fits(about)));
    found
}

/// Entries a menu shows.
const SHOWN: usize = 7;

/// The menu below the line that is written.
#[derive(Default)]
pub struct Picks {
    /// Notes that fit an unfinished link, with their name and folder.
    links: Vec<(PathBuf, String, String)>,
    /// The entry Enter takes.
    at: usize,
    /// Closed with Escape, until something else is started.
    is_closed: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    Next,
    Back,
    Link(PathBuf),
}

/// The link the cursor is in: where its name starts, where the link ends, and what was typed.
fn open_link(line: &str, cursor: usize) -> Option<(usize, usize, &str)> {
    let (before, after) = line.split_at_checked(cursor)?;
    let start = before.rfind("[[")? + 2;
    let typed = &before[start..];
    // A heading or another text for the link is written by hand.
    if typed.contains(['[', ']', '|', '#']) {
        return None;
    }
    let end = match (after.find("]]"), after.find("[[")) {
        (Some(end), next) if next.is_none_or(|next| end < next) => cursor + end + 2,
        _ => cursor,
    };
    Some((start, end, typed))
}

/// Notes for an unfinished link, best first. Without a word, the ones used most.
fn notes_for(app: &App, typed: &str) -> Vec<(PathBuf, String, String)> {
    let typed = search::fold(typed.trim());
    let usage = &app.extra.usage;
    let mut found: Vec<_> = app
        .notes
        .iter()
        .filter(|note| app.selected_note.as_ref() != Some(note) && !templates::is_template(&app.vault_root, note))
        .filter_map(|note| {
            let name = super::note_title(note);
            let rank = if typed.is_empty() { 0 } else { super::match_rank(&typed, &search::fold(&name))? };
            Some((rank, std::cmp::Reverse(usage.points(&app.vault_root, note)), name, note))
        })
        .collect();
    found.sort();
    let folder = |note: &Path| note.parent().map(|folder| vault_config::relative(&app.vault_root, folder)).unwrap_or_default();
    found.into_iter().take(SHOWN).map(|(.., name, note)| (note.clone(), name, folder(note))).collect()
}

/// After the line or the cursor changed.
pub fn follow(app: &mut App, is_edit: bool) {
    let is_line = app.editing_block.and_then(|idx| app.blocks.get(idx)).is_some_and(super::blocks::is_line_block);
    let line = if is_line { super::block_editor_text(app) } else { String::new() };
    let link = open_link(&line, app.block_code_editor.cursor().position.column);
    let links = link.filter(|_| is_edit).map(|(.., typed)| notes_for(app, typed)).unwrap_or_default();
    let is_open = !links.is_empty() || !slash_items(&line).is_empty();
    app.extra.picks = Picks { links, at: 0, is_closed: app.extra.picks.is_closed && is_open };
}

/// Closes the menu. `false` if there was none.
pub fn close(app: &mut App) -> bool {
    let is_line = app.editing_block.and_then(|idx| app.blocks.get(idx)).is_some_and(super::blocks::is_line_block);
    let has_menu = is_line && app.extra.picks.count(&super::block_editor_text(app)) > 0;
    app.extra.picks.is_closed |= has_menu;
    has_menu
}

/// What Enter does with a menu or inside a link. `None` starts a new line.
pub fn enter(app: &mut App) -> Option<Task<Message>> {
    let line = super::block_editor_text(app);
    let picks = &app.extra.picks;
    if !picks.is_closed {
        if let Some((note, ..)) = picks.links.get(picks.at) {
            let note = note.clone();
            return Some(link(app, &note));
        }
        if let Some((.., action)) = slash_items(&line).get(picks.at) {
            return Some(run_slash(app, *action));
        }
    }
    // Enter at the end of a name leaves the link instead of cutting it in two.
    let cursor = app.block_code_editor.cursor().position.column;
    let (_, end, typed) = open_link(&line, cursor)?;
    (end == cursor + 2 && !typed.is_empty()).then(|| {
        for _ in 0..2 {
            app.block_code_editor.perform(text_editor::Action::Move(text_editor::Motion::Right));
        }
        Task::none()
    })
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let count = app.extra.picks.count(&super::block_editor_text(app)).max(1);
    let at = &mut app.extra.picks.at;
    match event {
        Event::Next => *at = (*at + 1) % count,
        Event::Back => *at = (*at + count - 1) % count,
        Event::Link(note) => return link(app, &note),
    }
    Task::none()
}

/// Finishes the link the cursor is in.
fn link(app: &mut App, note: &Path) -> Task<Message> {
    let line = super::block_editor_text(app);
    let cursor = app.block_code_editor.cursor().position.column;
    let (Some(idx), Some((start, end, _))) = (app.editing_block, open_link(&line, cursor)) else {
        return Task::none();
    };
    let link = super::file_menu::link_to(app, note);
    let before = format!("{}{link}", &line[..start - 2]);
    let column = before.len();
    let Some(block) = app.blocks.get_mut(idx) else {
        return Task::none();
    };
    super::set_block_text(block, before + &line[end..]);
    app.history.push(app.editor.text());
    app.last_typing_snapshot_at = None;
    super::load_code_editor_for_block(app, idx);
    app.block_code_editor.move_to(text_editor::Cursor { position: text_editor::Position { line: 0, column }, selection: None });
    super::sync_editor_from_blocks(app);
    operation::focus(super::blocks::block_input_id(idx))
}

impl Picks {
    fn count(&self, line: &str) -> usize {
        match (self.is_closed, self.links.len()) {
            (true, _) => 0,
            (_, 0) => slash_items(line).len().min(SHOWN),
            (_, links) => links,
        }
    }
}

/// The menu below the line that is written.
pub fn view_menu<'a>(picks: &'a Picks, line: &str, p: PaletteTokens) -> Option<Element<'a, Message>> {
    if picks.count(line) == 0 {
        return None;
    }
    let entry = |i: usize, label: &'a str, hint: &'a str, message: Message| {
        let is_next = i == picks.at;
        let hint = if is_next { "Enter" } else { hint };
        button(
            row![
                text(label).size(13).color(p.text_primary).width(Length::Fill),
                text(hint).size(11).color(p.text_quiet),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([5, 10])
        .style(if is_next { theme::ghost_button_active } else { theme::ghost_button })
        .on_press(message)
        .into()
    };
    let rows: Vec<Element<'a, Message>> = if picks.links.is_empty() {
        let items = slash_items(line).into_iter().take(SHOWN).enumerate();
        items.map(|(i, (label, about, action))| entry(i, label, about.split(' ').next().unwrap_or_default(), Message::Slash(action))).collect()
    } else {
        let links = picks.links.iter().enumerate();
        links.map(|(i, (note, name, folder))| entry(i, name, folder, Message::Picks(Event::Link(note.clone())))).collect()
    };
    let menu = column(rows).spacing(1);
    Some(container(menu).width(300).padding(4).style(theme::floating_popover_container).into())
}

/// Replaces the line with the command by what it stands for.
pub fn run_slash(app: &mut App, action: Action) -> Task<Message> {
    let Some(idx) = app.editing_block.filter(|idx| *idx < app.blocks.len()) else {
        return Task::none();
    };
    let is_new_block = matches!(action, Action::InsertTable | Action::InsertCallout | Action::InsertHr);
    app.blocks[idx] = if is_new_block { Block::Blank } else { Block::Paragraph(String::new()) };
    super::load_code_editor_for_block(app, idx);
    super::sync_editor_from_blocks(app);
    super::mark_dirty(app);
    app.context_menu.target_block = Some(idx);
    let task = super::apply_context_action(app, action);
    // The cursor stays where the text was.
    if app.editing_block == Some(idx) && app.blocks.get(idx).is_some_and(super::blocks::is_line_block) {
        let focus = iced::widget::operation::focus(super::blocks::block_input_id(idx));
        return Task::batch([task, focus]);
    }
    task
}

/// How often and when notes were opened on this device.
#[derive(Default)]
pub struct Usage {
    notes: HashMap<String, (u32, u64)>,
    /// The vault this belongs to.
    vault: Option<PathBuf>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

impl Usage {
    /// Notes that are remembered.
    const MOST: usize = 500;

    fn file(vault: &Path) -> Option<PathBuf> {
        // Tests must not write into the folders of the user.
        if cfg!(test) { None } else { Some(sync_info::vault_dir(vault)?.join("usage.tsv")) }
    }

    pub fn load(&mut self, vault: &Path) {
        if self.vault.as_deref() == Some(vault) {
            return;
        }
        let saved = Self::file(vault).and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_default();
        self.notes = Self::parse(&saved);
        self.vault = Some(vault.to_path_buf());
    }

    fn parse(saved: &str) -> HashMap<String, (u32, u64)> {
        let read = |line: &str| {
            let mut parts = line.splitn(3, '\t');
            let (count, time) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            Some((parts.next()?.to_string(), (count, time)))
        };
        saved.lines().filter_map(read).collect()
    }

    fn write(&self) -> String {
        let mut notes: Vec<_> = self.notes.iter().collect();
        notes.sort_by_key(|(_, (_, time))| std::cmp::Reverse(*time));
        notes.iter().take(Self::MOST).map(|(note, (count, time))| format!("{count}\t{time}\t{note}\n")).collect()
    }

    pub fn opened(&mut self, vault: &Path, note: &Path) {
        self.load(vault);
        let entry = self.notes.entry(vault_config::relative(vault, note)).or_default();
        *entry = (entry.0.saturating_add(1), now());
    }

    pub fn save(&self) {
        let Some(file) = self.vault.as_deref().and_then(Self::file) else {
            return;
        };
        // Only a comfort, so nothing depends on this working.
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, self.write());
    }

    /// Names of the notes, the one opened last first.
    pub fn latest(&self) -> impl Iterator<Item = &str> {
        let mut notes: Vec<_> = self.notes.iter().map(|(note, (_, time))| (*time, note.as_str())).collect();
        notes.sort_unstable_by(|a, b| b.cmp(a));
        notes.into_iter().map(|(_, note)| note)
    }

    /// Often and lately opened notes have more points.
    pub fn points(&self, vault: &Path, note: &Path) -> u32 {
        let Some((count, time)) = self.notes.get(&vault_config::relative(vault, note)) else {
            return 0;
        };
        let weight = match now().saturating_sub(*time) / 3600 {
            0..4 => 100,
            4..24 => 80,
            24..72 => 60,
            72..168 => 40,
            168..720 => 20,
            _ => 10,
        };
        weight * (*count).min(20)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update};
    use super::*;

    #[test]
    fn commands_are_found_and_texts_are_not() {
        let labels = |line: &str| slash_items(line).into_iter().map(|(label, ..)| label).collect::<Vec<_>>();
        assert_eq!(labels("/").len(), SLASH.len());
        assert_eq!(labels("/ta")[0], "Table");
        assert_eq!(labels("/h2"), ["Heading 2"]);
        assert_eq!(labels("/todo"), ["Checklist"]);
        for text in ["", "a /", "/ 2", "/home/me", "/xyz"] {
            assert!(labels(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn enter_runs_the_first_command() {
        let mut app = test_app("before\n\nafter\n");
        app.selected_note = Some(PathBuf::from("x.md"));
        let mut run = |line: &str| {
            app.blocks = super::super::blocks::parse_blocks(&format!("before\n{line}\nafter\n"));
            let _ = update(&mut app, Message::EditBlock(1));
            let _ = update(&mut app, Message::BlockSubmit(1));
            app.editor.text()
        };
        assert_eq!(run("/h2"), "before\n## \nafter\n");
        assert_eq!(run("/check"), "before\n- [ ] \nafter\n");
        assert_eq!(run("/line"), "before\n---\nafter\n");
        assert!(run("/table").contains("|"));
        assert!(!run("/callout").contains("/callout"));
        assert_eq!(run("/nothing"), "before\n/nothing\n\nafter\n");
    }

    #[test]
    fn links_are_suggested_and_finished() {
        let mut app = test_app("See \n");
        app.vault_root = PathBuf::from("v");
        app.selected_note = Some(PathBuf::from("v/x.md"));
        app.options.auto_pair = true;
        app.notes = ["v/Shop.md", "v/lists/Shopping list.md", "v/templates/Shop plan.md", "v/x.md"].map(PathBuf::from).to_vec();
        let _ = update(&mut app, Message::EditBlock(0));
        let write = |app: &mut App, typed: &str| {
            for typed in typed.chars() {
                let edit = text_editor::Edit::Insert(typed);
                let _ = update(app, Message::BlockCodeAction(text_editor::Action::Edit(edit)));
            }
        };
        let names = |app: &App| app.extra.picks.links.iter().map(|(_, name, _)| name.clone()).collect::<Vec<_>>();
        write(&mut app, "[[");
        assert_eq!(names(&app).len(), 2, "no template and not the note itself");
        write(&mut app, "shop");
        assert_eq!(names(&app), ["Shop", "Shopping list"]);
        let _ = super::super::view(&app);
        let _ = update(&mut app, Message::Picks(Event::Next));
        let _ = update(&mut app, Message::BlockSubmit(0));
        write(&mut app, " now");
        assert_eq!(app.editor.text(), "See [[Shopping list]] now\n");
        // A name no note has: Enter leaves the link.
        write(&mut app, " [[Cebu");
        assert!(names(&app).is_empty());
        let _ = update(&mut app, Message::BlockSubmit(0));
        write(&mut app, "!");
        assert_eq!(app.editor.text(), "See [[Shopping list]] now [[Cebu]]!\n");
        // Escape closes the menu and the line stays open.
        write(&mut app, " [[sh");
        let _ = update(&mut app, Message::DismissTransient);
        assert!(app.editing_block == Some(0) && app.extra.picks.count("") == 0);
        write(&mut app, "o");
        assert_eq!(app.extra.picks.count(""), 0);
    }

    #[test]
    fn unfinished_links_are_found() {
        assert_eq!(open_link("a [[Sh]] b", 6), Some((4, 8, "Sh")));
        assert_eq!(open_link("[[Sh and [[Other]]", 4), Some((2, 4, "Sh")));
        for (line, cursor) in [("[[a]] b", 7), ("a", 1), ("[[a|b", 5), ("[[a#b", 5), ("[a", 2)] {
            assert_eq!(open_link(line, cursor), None, "{line}");
        }
    }

    #[test]
    fn used_notes_have_points() {
        let vault = Path::new("v");
        let mut usage = Usage::default();
        for note in ["v/a.md", "v/b.md", "v/a.md"] {
            usage.opened(vault, Path::new(note));
        }
        let points = |usage: &Usage, note: &str| usage.points(vault, Path::new(note));
        assert!(points(&usage, "v/a.md") > points(&usage, "v/b.md") && points(&usage, "v/c.md") == 0);
        let mut read = Usage { notes: Usage::parse(&usage.write()), vault: Some(vault.into()) };
        assert_eq!(read.notes, usage.notes);
        read.notes.insert("old.md".into(), (3, 5));
        assert!(points(&read, "v/old.md") < points(&read, "v/b.md"));
        assert!(Usage::parse("nonsense\n1\t2\n").is_empty());
    }
}
