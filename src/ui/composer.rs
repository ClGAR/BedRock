//! Merges one note into another, and moves a part of a note to a note of its own.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use iced::widget::{button, column, operation, row, text, text_input};
use iced::{Alignment, Element, Length, Task};

use super::blocks::{self, Block};
use super::settings::SEMIBOLD;
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, connect, dialog, extras, file_menu, folders};
use crate::{frontmatter, graph, search, snapshots, vault, vault_config};

const SHOWN: usize = 8;
const MAX_NAME: usize = 60;

#[derive(Debug, Clone)]
pub enum Event {
    /// Asks where the open note goes.
    AskMerge,
    Close,
    Typed(String),
    /// Enter: the first note of the list, or yes.
    Submit,
    Pick(PathBuf),
    Back,
    Merge,
}

pub struct Merge {
    source: PathBuf,
    typed: String,
    target: Option<PathBuf>,
    problem: Option<String>,
}

fn send(event: Event) -> Message {
    Message::Composer(event)
}

fn input_id() -> iced::widget::Id {
    iced::widget::Id::new("merge-target")
}

/// Notes that fit what was typed, best first.
fn targets(app: &App, state: &Merge) -> Vec<PathBuf> {
    let query = search::fold(state.typed.trim());
    let others = app.notes.iter().filter(|note| **note != state.source);
    if query.is_empty() {
        return others.take(SHOWN).cloned().collect();
    }
    let mut found: Vec<(usize, usize, &PathBuf)> = others
        .filter_map(|note| {
            let name = search::fold(&super::note_title(note));
            Some((super::match_rank(&query, &name)?, name.len(), note))
        })
        .collect();
    found.sort();
    found.into_iter().take(SHOWN).map(|(.., note)| note.clone()).collect()
}

/// Puts the text of `source` at the end of `target`, points links there and deletes `source`.
/// Returns how many other notes were changed.
fn merge(app: &mut App, source: &Path, target: &Path) -> Result<usize, String> {
    super::loading::wait(app)?;
    super::flush_all_pending_saves(app);
    if app.is_dirty {
        return Err("The open note could not be saved".to_string());
    }
    let read = |note: &Path| vault::read_note(note).map_err(|err| format!("{} could not be read: {err}", super::note_title(note)));
    let (from, into) = (read(source)?, read(target)?);
    let root = app.vault_root.clone();
    let folder = |note: &Path| note.parent().unwrap_or(&root).to_path_buf();
    let known: HashSet<PathBuf> = app.notes.iter().chain(app.assets.iter().map(|(asset, _)| asset)).cloned().collect();
    let moved = |file: &Path| (file == source).then(|| target.to_path_buf());
    let existed = |file: &Path| known.contains(file);

    let (_, body) = frontmatter::parse_frontmatter(&from);
    let moves = graph::Moves { vault_root: &root, moved: &moved, existed: &existed };
    let body = graph::retarget_files(&body, &folder(source), &folder(target), &moves).unwrap_or(body);
    let text = [into.trim_end(), body.trim()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join("\n\n") + "\n";
    let without_extension = |note: &Path| vault_config::relative(&root, &note.with_extension(""));
    let text = graph::rewrite_links(&text, &without_extension(source), &without_extension(target)).filter(|_| app.options.update_links).unwrap_or(text);
    let text = vault::keep_line_endings(&into, &text);
    snapshots::create_snapshot(&root, target).map_err(|err| format!("No copy of the old text could be kept: {err}"))?;
    vault::write_note(target, &text).map_err(|err| err.to_string())?;
    super::upsert_note_in_state(app, target.to_path_buf(), &text);

    app.notes.retain(|note| note != source);
    let mut changed = extras::update_links(app, source, target);
    if app.options.update_links {
        let names: Vec<String> = graph::normalize_note_key(source).into_iter().collect();
        changed.extend(folders::update_file_links(app, &names, &HashMap::new(), &moved, &existed));
    }
    changed.remove(target);
    changed.remove(source);
    if let Err(problem) = file_menu::delete(app, source) {
        super::upsert_note_in_state(app, source.to_path_buf(), &from);
        return Err(format!("The text was added, but {} could not be deleted: {problem}", super::note_title(source)));
    }
    Ok(changed.len())
}

/// The part that belongs to a block: a heading with everything under it, or the lines around it.
fn section(blocks: &[Block], idx: usize) -> Option<Range<usize>> {
    let is_edge = |block: &Block| matches!(block, Block::Blank | Block::Heading { .. } | Block::Frontmatter(_));
    match blocks.get(idx)? {
        Block::Blank | Block::Frontmatter(_) => None,
        Block::Heading { level, .. } => {
            let ends = |block: &Block| matches!(block, Block::Heading { level: other, .. } if other <= level);
            let end = blocks[idx + 1..].iter().position(ends).map_or(blocks.len(), |at| idx + 1 + at);
            let used = blocks[idx..end].iter().rposition(|block| *block != Block::Blank)?;
            Some(idx..idx + used + 1)
        }
        _ => {
            let start = blocks[..idx].iter().rposition(is_edge).map_or(0, |at| at + 1);
            let end = blocks[idx..].iter().position(is_edge).map_or(blocks.len(), |at| idx + at);
            Some(start..end)
        }
    }
}

/// A file name made of the first words of a text.
fn name_for(text: &str) -> String {
    let line = text.lines().map(|line| line.trim_start_matches(['#', '-', '>', ' ', '+'])).find(|line| !line.trim().is_empty()).unwrap_or_default();
    let line = line.trim_start_matches("[ ] ").trim_start_matches("[x] ");
    let plain: String = line.chars().filter(|c| !c.is_control() && !"\\/:*?\"<>|#^[]`~=".contains(*c)).collect();
    let mut name = String::new();
    for word in plain.split_whitespace() {
        if name.chars().count() + word.chars().count() >= MAX_NAME {
            break;
        }
        name = format!("{name} {word}").trim_start().to_string();
    }
    let name = name.trim_matches(['.', ' ', ',']);
    if name.is_empty() { "New note".to_string() } else { name.to_string() }
}

/// Moves the part of a block to a new note beside this one and leaves a link.
pub fn extract(app: &mut App, idx: Option<usize>) -> Result<(), String> {
    super::loading::wait(app)?;
    let note = app.selected_note.clone().ok_or("Open a note first")?;
    let range = idx.and_then(|idx| section(&app.blocks, idx)).ok_or("There is no text here")?;
    let part = blocks::serialize_blocks(&app.blocks[range.clone()]);
    let is_heading = matches!(app.blocks[range.start], Block::Heading { .. });
    let name = name_for(&part);
    let file = (1..100)
        .map(|number| if number == 1 { name.clone() } else { format!("{name} {number}") })
        .filter_map(|name| super::sanitize_note_filename(&name).ok())
        .map(|name| note.with_file_name(name))
        .find(|path| !path.exists())
        .ok_or("No free name")?;
    let title = super::note_title(&file);
    let text = if is_heading { format!("{}\n", part.trim_end()) } else { format!("# {title}\n\n{}\n", part.trim_end()) };
    vault::write_note(&file, &text).map_err(|err| err.to_string())?;
    super::upsert_note_in_state(app, file.clone(), &text);
    super::push_undo_snapshot(app);
    app.editing_block = None;
    let link = file_menu::link_to(app, &file);
    app.blocks.splice(range, [Block::Paragraph(link)]);
    super::sync_editor_from_blocks(app);
    super::flush_all_pending_saves(app);
    file_menu::refresh(app);
    app.status = format!("Moved to {title}");
    Ok(())
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    if matches!(event, Event::AskMerge) {
        super::close_transient_overlays(app);
        if let Some(source) = app.selected_note.clone() {
            app.extra.merge = Some(Merge { source, typed: String::new(), target: None, problem: None });
        }
        return operation::focus(input_id());
    }
    let Some(mut state) = app.extra.merge.take() else {
        return Task::none();
    };
    match event {
        Event::AskMerge | Event::Close => return Task::none(),
        Event::Typed(typed) => state.typed = typed,
        Event::Pick(target) => state.target = Some(target),
        Event::Submit => state.target = targets(app, &state).into_iter().next(),
        Event::Back => (state.target, state.problem) = (None, None),
        Event::Merge => {
            let Some(target) = state.target.clone() else {
                return Task::none();
            };
            let is_hidden = |app: &App, note: &Path| vault_config::is_inside_any(&vault_config::relative(&app.vault_root, note), &app.vault_config.ai_blocked);
            let is_shown_now = is_hidden(app, &state.source) && !is_hidden(app, &target);
            match merge(app, &state.source, &target) {
                Ok(changed) => {
                    app.mode = ViewMode::Note;
                    app.last_content_mode = ViewMode::Note;
                    super::open_note_in_tab(app, target.clone(), true);
                    let opened = if is_shown_now { " · AI tools can see it now" } else { "" };
                    app.status = format!("Merged into {}{}{opened}", super::note_title(&target), super::relinked_note(changed));
                    return Task::none();
                }
                Err(problem) => state.problem = Some(problem),
            }
        }
    }
    app.extra.merge = Some(state);
    Task::none()
}

pub fn view(app: &App, p: PaletteTokens) -> Option<Element<'_, Message>> {
    let state = app.extra.merge.as_ref()?;
    let source = super::note_title(&state.source);
    let title = |label: String| text(label).size(18).font(SEMIBOLD).color(p.text_primary);
    let content = if let Some(target) = &state.target {
        let place = if app.options.recycle_bin { "to the Recycle Bin" } else { "away for good" };
        let links = match app.graph.backlinks_for(&state.source).len() {
            0 => String::new(),
            1 => " 1 note that links to it will link to the other one.".to_string(),
            n => format!(" {n} notes that link to it will link to the other one."),
        };
        column![
            title(format!("Merge into {}?", super::note_title(target))),
            text(format!("The text of {source} goes to the end of that note, and {source} goes {place}.{links}")).size(13).color(p.text_muted),
        ]
        .push(state.problem.as_ref().map(|problem| text(problem.as_str()).size(12).color(p.danger)))
        .push(row![connect::action("Back", false, Some(send(Event::Back))), connect::action("Merge", true, Some(send(Event::Merge)))].spacing(8))
    } else {
        let mut list = column![].spacing(2).width(Length::Fill);
        for note in targets(app, state) {
            let place = vault_config::relative(&app.vault_root, note.parent().unwrap_or(&note));
            let label = row![text(super::note_title(&note)).size(13).color(p.text_primary).width(Length::Fill), text(place).size(11).color(p.text_quiet)].spacing(8).align_y(Alignment::Center);
            list = list.push(button(label).width(Length::Fill).padding([7, 10]).style(theme::ghost_button).on_press(send(Event::Pick(note))));
        }
        column![
            title(format!("Merge {source} into…")),
            text_input("Name of the other note", &state.typed)
                .id(input_id())
                .on_input(|typed| send(Event::Typed(typed)))
                .on_submit(send(Event::Submit))
                .size(13)
                .padding([8, 10])
                .style(theme::framed_input),
            list,
        ]
    };
    Some(dialog::view(content.spacing(12), 480.0, send(Event::Close)))
}

#[cfg(test)]
mod tests {
    use super::super::{loading, tests::test_app, update as send_to};
    use super::*;

    fn vault(files: &[(&str, &str)]) -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().expect("tempdir");
        for (name, text) in files {
            vault::write_note(&dir.path().join(name), text).expect("note");
        }
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        let _ = loading::start(&mut app, true);
        (dir, app)
    }

    #[test]
    fn merging_moves_text_and_links() {
        let (dir, mut app) = vault(&[
            ("Trips/Rome.md", "---\ntags: [a]\n---\n# Rome\n[pic](pic.png) [[Italy]]\n"),
            ("Trips/pic.png", "x"),
            ("Italy.md", "---\nb: 1\n---\r\n# Italy\r\nSee [[Rome#Food|food]]\r\n"),
            ("Other.md", "[[Rome]] and [it](Trips/Rome.md)\n"),
        ]);
        let path = |name: &str| -> PathBuf { dir.path().join(name).components().collect() };
        let _ = send_to(&mut app, Message::SelectNote(path("Trips/Rome.md")));
        let _ = send_to(&mut app, send(Event::AskMerge));
        assert!(view(&app, theme::current()).is_some());
        let _ = send_to(&mut app, send(Event::Typed("ital".into())));
        let _ = send_to(&mut app, send(Event::Submit));
        assert_eq!(app.extra.merge.as_ref().and_then(|state| state.target.clone()), Some(path("Italy.md")));
        assert!(view(&app, theme::current()).is_some() && path("Trips/Rome.md").exists(), "asks first");
        let _ = send_to(&mut app, send(Event::Merge));
        let read = |name: &str| std::fs::read_to_string(path(name)).expect("read");
        assert_eq!(read("Italy.md"), "---\nb: 1\n---\r\n# Italy\r\nSee [[Italy#Food|food]]\r\n\r\n# Rome\r\n[pic](Trips/pic.png) [[Italy]]\r\n");
        assert_eq!(read("Other.md"), "[[Italy]] and [it](Italy.md)\n");
        assert!(!path("Trips/Rome.md").exists());
        assert_eq!((app.selected_note.clone(), app.extra.merge.is_none()), (Some(path("Italy.md")), true));
        assert_eq!(app.open_tabs, [path("Italy.md")]);
        assert!(app.status.contains("Italy"));
    }

    #[test]
    fn a_section_becomes_its_own_note() {
        let (dir, mut app) = vault(&[("Plan.md", "# Plan\n\n## Food: list\n\n- a\n- b\n\n### More\nx\n\n## Next\none\ntwo\n"), ("Food list.md", "old\n")]);
        let note = dir.path().join("Plan.md");
        let _ = send_to(&mut app, Message::SelectNote(note.clone()));
        let at = |app: &App, wanted: &str| app.blocks.iter().position(|block| blocks::serialize_blocks(std::slice::from_ref(block)).contains(wanted));
        let heading = at(&app, "Food");
        extract(&mut app, heading).expect("moved");
        assert_eq!(std::fs::read_to_string(dir.path().join("Food list 2.md")).expect("read"), "## Food: list\n\n- a\n- b\n\n### More\nx\n");
        assert_eq!(std::fs::read_to_string(&note).expect("read"), "# Plan\n\n[[Food list 2]]\n\n## Next\none\ntwo\n");
        let line = at(&app, "two");
        extract(&mut app, line).expect("moved");
        assert_eq!(std::fs::read_to_string(dir.path().join("one.md")).expect("read"), "# one\n\none\ntwo\n");
        assert!(extract(&mut app, None).is_err());
        let _ = send_to(&mut app, Message::Undo);
        assert!(app.editor.as_str().contains("one\ntwo"));
        assert_eq!(name_for("- [ ] **a/b** ..."), "ab");
        assert_eq!(name_for("***"), "New note");
    }
}
