//! Home behind the BedRock icon: all notes as a brain to turn and fly into, what is new, this
//! week and the whole year.

use std::path::PathBuf;

use iced::widget::{Space, button, column, container, opaque, responsive, row, scrollable, stack, text, tooltip};
use iced::{Alignment, Element, Length, Task};

use super::icons::{self, IconKind};
use super::theme::{self, PaletteTokens};
use super::extras::Change;
use super::options::Flag;
use super::settings::{SEMIBOLD, SettingsTab};
use super::space::Inset;
use super::{App, Message, ViewMode, activity, brain, connect, motion, organizer, tour};
use super::skill_goals::GOALS;
use crate::changes::Changes;
use crate::{starter, templates};

/// From this size on, the map is between the cards instead of in a list with them.
const MAP_PAGE: iced::Size = iced::Size::new(700.0, 540.0);
const GAP: f32 = 14.0;
const EDGE: f32 = 24.0;
const CARD_PADDING: f32 = 16.0;
const SHOWN_NOTES: usize = 5;
const NOTE_ROW: f32 = 27.0;
const SHOWN_GOALS: usize = 5;
const GOAL_ROW: f32 = 27.0;
/// The card of the skills without any goals.
const SKILLS_HEAD: f32 = 84.0;
/// About the width of a letter in the name of a note.
const LETTER: f32 = 6.8;
/// How long the mouse rests on a note before its lines are shown.
const REST: std::time::Duration = std::time::Duration::from_millis(250);
/// The brain gives up the middle of the page before it gets narrower than this.
const BRAIN_WIDTH: f32 = 460.0;

/// Shows the dashboard. What was typed is saved first.
pub fn open(app: &mut App) {
    super::leave_note(app);
    app.settings_open = false;
    app.settings_query.clear();
    app.mode = ViewMode::Home;
    app.last_content_mode = ViewMode::Home;
    app.extra.is_activity_old = true;
}

/// Counts the activity again while Home is shown and the notes are known.
pub fn refresh(app: &mut App) -> Task<Message> {
    if app.mode != ViewMode::Home || !app.extra.is_activity_old || app.extra.loading.is_some() {
        return Task::none();
    }
    app.extra.is_activity_old = false;
    let (root, notes) = (app.vault_root.clone(), app.notes.clone());
    Task::perform(
        async move {
            let activity = activity::collect(&root, &notes);
            (root, activity)
        },
        |(root, activity)| Message::ActivityLoaded(root, activity),
    )
}

/// A part of the dashboard with its name, and something small on the right.
fn card<'a>(title: &'a str, side: Option<Element<'a, Message>>, body: impl Into<Element<'a, Message>>, p: PaletteTokens) -> container::Container<'a, Message> {
    let name = text(title).size(14).font(SEMIBOLD).color(p.text_primary).width(Length::Fill);
    container(column![row![name].push(side).align_y(Alignment::Center), body.into()].spacing(12))
        .padding(CARD_PADDING)
        .width(Length::Fill)
        .style(theme::glass_card)
}

/// How many notes there are.
fn numbers<'a>(app: &App, p: PaletteTokens) -> Element<'a, Message> {
    let count = templates::count_own(&app.vault_root, &app.notes);
    let about = if count == 1 { "note in your brain" } else { "notes in your brain" };
    let about = match app.extra.brain.shown() {
        Some(shown) => format!("{about}, {} shown", super::format_with_commas(shown)),
        None => about.to_string(),
    };
    column![
        text(super::format_with_commas(count)).size(50).line_height(1.0).font(SEMIBOLD).color(p.text_primary),
        text(about).size(13).color(p.text_muted),
    ]
    .spacing(4)
    .into()
}

/// The first steps of a new user, until they hide them.
fn guide<'a>(app: &App, p: PaletteTokens) -> Element<'a, Message> {
    let state = &app.extra.connect;
    let about_me: PathBuf = app.vault_root.join(starter::ABOUT_ME).components().collect();
    let write = if app.notes.contains(&about_me) {
        ("Tell your AI who you are", "Fill in the note About me. A few words are enough.", "Open it", Message::SelectNote(about_me))
    } else {
        ("Write a note", "What are you working on? A few words are enough.", "New note", Message::StartCreateNote)
    };
    let folders = ("Choose your folders", "Say what you do, and get only the folders you need.", "Choose", Message::Organizer(organizer::Event::Open));
    let connect = ("Connect your AI", "Claude, Codex or Antigravity can then read your notes.", "Connect", Message::OpenSettingsAt(SettingsTab::AiMcp));
    let ask = ("Ask it something", "Paste this question into your AI.", "Copy the question", Message::Connect(connect::Event::CopyQuestion));
    let skill = ("Give it a skill", "Choose what it should be good at. Skills work with every AI.", "See skills", Message::OpenSkills(None));
    let has_skill = app.notes.iter().any(|note| note.ends_with(crate::skills::FILE));
    let steps = [
        (folders, !app.vault_config.presets.is_empty()),
        (write, state.has_written),
        (connect, state.has_any()),
        (skill, has_skill),
        (ask, state.has_asked),
    ];
    let next = steps.iter().position(|(_, is_done)| !is_done);
    let hide = connect::action(if next.is_none() { "Done, hide this" } else { "Hide" }, next.is_none(), Some(Message::Extra(Change::Flag(Flag::Guide))));
    let mut list = column![].spacing(12);
    for (at, ((name, about, label, message), is_done)) in steps.into_iter().enumerate() {
        let mark = if is_done { text("✓").color(p.success) } else { text((at + 1).to_string()).color(p.text_muted) };
        let words = column![
            text(name).size(13).color(if is_done { p.text_quiet } else { p.text_primary }),
            text(about).size(12).color(p.text_quiet),
        ]
        .push((!is_done).then(|| container(connect::action(label, next == Some(at), Some(message))).padding(iced::Padding::ZERO.top(4))))
        .spacing(2)
        .width(Length::Fill);
        list = list.push(row![mark.size(14).width(18), words].spacing(8));
    }
    let tour = container(connect::action("Take the tour", false, Some(Message::Tour(tour::Event::Start)))).padding(iced::Padding::ZERO.left(26));
    card("First steps", Some(hide), list.push(tour), p).into()
}

/// The lines that came in green and those that went in red.
fn view_lines<'a>(lines: &Changes, p: PaletteTokens) -> Element<'a, Message> {
    let mut list = column![].spacing(2);
    for line in &lines.lines {
        let (sign, color) = if line.is_new { ("+", p.success) } else { ("−", p.danger) };
        let words = row![text(sign).size(12).width(12), text(line.text.clone()).size(12).wrapping(text::Wrapping::None)].width(400);
        list = list.push(container(words).padding([2, 8]).style(theme::changed_line(color)));
    }
    let left = lines.added + lines.removed - lines.lines.len();
    let more = (left > 0).then(|| text(if left == 1 { "and 1 more line".to_string() } else { format!("and {left} more lines") }).size(11).color(p.text_quiet));
    container(list.push(more)).padding(8).style(theme::floating_popover_container).into()
}

/// A changed note to click: how many lines came and went, its age and whether an AI did it.
fn note_row<'a>(note: &activity::Changed, room: f32, p: PaletteTokens) -> Element<'a, Message> {
    let line = |content: String| text(content).wrapping(text::Wrapping::None);
    let age = activity::how_long_ago(note.unix_secs);
    let (came, went) = note.lines.as_ref().map_or((0, 0), |lines| (lines.added, lines.removed));
    let came = (came > 0).then(|| format!("+{}", super::format_with_commas(came)));
    let went = (went > 0).then(|| format!("−{}", super::format_with_commas(went)));
    let taken: f32 = [Some(&age), came.as_ref(), went.as_ref()].into_iter().flatten().map(|part| part.chars().count() as f32 * LETTER + 6.0).sum();
    let letters = ((room - taken - 12.0 - if note.is_by_ai { 30.0 } else { 0.0 }) / LETTER) as usize;
    let name = super::truncate_ellipsis(&super::note_title(&note.path), letters.max(6));
    let mark = note.is_by_ai.then(|| container(text("AI").size(9).font(SEMIBOLD)).padding([1, 5]).style(theme::icon_tile(p.series[6])));
    let content = row![container(line(name).size(12).color(if note.is_gone { p.danger } else { p.text_primary })).width(Length::Fill).clip(true)]
        .push(mark)
        .push(came.map(|count| line(count).size(11).font(SEMIBOLD).color(p.success)))
        .push(went.map(|count| line(count).size(11).font(SEMIBOLD).color(p.danger)))
        .push(line(if note.is_gone { "deleted".to_string() } else { age }).size(11).color(p.text_quiet))
        .spacing(6)
        .align_y(Alignment::Center);
    let row = button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(NOTE_ROW)
        .padding([0, 6])
        .style(theme::ghost_button)
        .on_press_maybe((!note.is_gone).then(|| Message::SelectNote(note.path.clone())));
    match note.lines.as_ref().filter(|lines| !lines.lines.is_empty()) {
        Some(lines) => tooltip(row, view_lines(lines, p), tooltip::Position::Left).gap(8).delay(REST).into(),
        None => row.into(),
    }
}

/// What changed last in the vault.
fn new_notes<'a>(app: &App, room: f32, shown: usize, p: PaletteTokens) -> Element<'a, Message> {
    let hint = |content: &'static str| text(content).size(12).color(p.text_muted).into();
    let Some(activity) = &app.extra.activity else {
        return hint("Looking…");
    };
    if activity.changed.is_empty() {
        return hint("Notes you or your AI add appear here.");
    }
    let mut list = column![];
    for note in activity.changed.iter().take(shown) {
        list = list.push(note_row(note, room, p));
    }
    list.into()
}

/// The way to the skills: some things an AI can learn, each a click away.
fn skills<'a>(shown: usize, p: PaletteTokens) -> container::Container<'a, Message> {
    let line = |label: &'a str, goal: Option<usize>| {
        let style = move |_: &iced::Theme, status| button::Style {
            text_color: if status == button::Status::Active { p.text_muted } else { p.text_primary },
            ..button::Style::default()
        };
        button(text(label).size(13).wrapping(text::Wrapping::None)).style(style).on_press(Message::OpenSkills(goal))
    };
    let all = line("See all", None).padding(0);
    let goals = GOALS.iter().enumerate().take(shown);
    let goals = column(goals.map(|(at, goal)| line(goal.title, Some(at)).padding([5, 0]).width(Length::Fill).into()));
    let about = text("What do you want your AI to do?").size(12).color(p.text_quiet);
    card("Skills for your AI", Some(all.into()), column![about, goals].spacing(4), p)
}

fn actions<'a>(app: &App, p: PaletteTokens) -> Element<'a, Message> {
    let action = |icon: IconKind, label: &'a str, message: Message| {
        let content = row![icons::icon(icon, 14.0, p.text_muted), text(label).size(13).wrapping(text::Wrapping::None)].spacing(8).align_y(Alignment::Center);
        button(content).padding([8, 12]).style(theme::outlined_button).on_press(message)
    };
    row![]
        .push(app.feat_daily_notes.then(|| action(IconKind::Calendar, "Today's note", Message::OpenDailyNote)))
        .push(container(action(IconKind::Edit, "New note", Message::StartCreateNote)).id(tour::id(tour::Spot::NewNote)))
        .spacing(8)
        .into()
}

fn week(app: &App, height: f32, p: PaletteTokens) -> Element<'_, Message> {
    match &app.extra.activity {
        Some(activity) => activity::week_chart(activity, height, p),
        None => text("Counting…").size(12).color(p.text_muted).into(),
    }
}

/// The year for a width, and on how many days there were notes.
fn year(app: &App, width: f32, p: PaletteTokens) -> (Option<Element<'_, Message>>, Element<'_, Message>) {
    match &app.extra.activity {
        Some(activity) => {
            let days = activity::figures(activity).active_days;
            let about = format!("{days} {} with notes", if days == 1 { "day" } else { "days" });
            (Some(text(about).size(12).color(p.text_muted).into()), activity::year_grid(activity, width, p))
        }
        None => (None, Space::new().height(activity::year_height(width)).into()),
    }
}

/// The map in the middle, with the numbers on it, the new notes beside it and the year below.
fn view_map_page(app: &App, size: iced::Size, p: PaletteTokens) -> Element<'_, Message> {
    let side = if app.options.show_guide { 290.0 } else { 264.0 };
    let inner = size.width - 2.0 * EDGE - 2.0 * CARD_PADDING;
    let week_width = (inner * 0.27).clamp(190.0, 340.0);
    let year_width = inner - week_width - 28.0;
    let grid = activity::year_height(year_width);
    let strip_height = grid + 2.0 * CARD_PADDING + 26.0;

    let title = |name: &'static str| text(name).size(14).font(SEMIBOLD).color(p.text_primary).width(Length::Fill);
    let (days, squares) = year(app, year_width, p);
    let strip = row![
        column![title("This week"), week(app, grid, p)].spacing(8).width(week_width),
        column![row![title("Your year")].push(days).align_y(Alignment::Center), squares].spacing(8).width(year_width),
    ]
    .spacing(28);
    let strip = container(strip).padding(CARD_PADDING).width(Length::Fill).height(strip_height).style(theme::glass_card);

    let news: Element<'_, Message> = if app.options.show_guide {
        scrollable(guide(app, p)).direction(theme::scrollbar()).style(theme::subtle_scrollable).into()
    } else {
        card("New in your brain", None, new_notes(app, side - 2.0 * CARD_PADDING - 12.0, SHOWN_NOTES, p), p).into()
    };
    // The skills take what the new notes leave free. The first steps lead to them by themselves.
    let room = size.height - strip_height - 2.0 * EDGE - 36.0 - 2.0 * GAP - (61.0 + SHOWN_NOTES as f32 * NOTE_ROW);
    let shown = ((room - SKILLS_HEAD) / GOAL_ROW).clamp(0.0, SHOWN_GOALS as f32) as usize;
    let skills = (!app.options.show_guide && room >= SKILLS_HEAD).then(|| opaque(skills(shown, p)));
    let right = column![container(actions(app, p)).align_right(Length::Fill)].push(skills).push(opaque(news)).spacing(GAP).width(side);
    let hint = text("Drag to spin · Scroll to zoom").size(11).color(p.text_quiet);
    let left = column![numbers(app, p), Space::new().height(Length::Fill), brain::filter_row(app, p), hint].spacing(8).width(Length::Fill);

    // The brain starts in the room beside the cards, in the middle of the page: as much is left
    // free on its left as the cards take on the right. Moved or zoomed, it goes on behind them.
    let beside = side + EDGE + GAP;
    let inset = Inset { top: 10.0, right: beside, bottom: 6.0, left: beside.min(size.width - beside - BRAIN_WIDTH).max(0.0) };
    let left = container(left).padding(iced::Padding::from(EDGE).right(beside));
    let right = container(right).padding(EDGE).align_right(Length::Fill);
    let top = stack![container(brain::home_map(app, inset, false, p)).id(tour::id(tour::Spot::Map)), left, right].width(Length::Fill).height(Length::Fill);
    column![top, container(strip).padding(iced::Padding::from(EDGE).top(0))].into()
}

/// For a small window: the same parts below each other.
fn view_narrow(app: &App, width: f32, p: PaletteTokens) -> Element<'_, Message> {
    let inner = width - 2.0 * EDGE;
    let (days, squares) = year(app, inner - 2.0 * CARD_PADDING, p);
    let page = column![
        row![numbers(app, p), container(actions(app, p)).align_right(Length::Fill)].spacing(GAP).wrap(),
        container(brain::home_map(app, Inset::default(), true, p)).id(tour::id(tour::Spot::Map)).height((inner * 0.85).min(380.0)),
        brain::filter_row(app, p),
    ]
    .push(app.options.show_guide.then(|| guide(app, p)))
    .push(skills(SHOWN_GOALS, p))
    .push(card("New in your brain", None, new_notes(app, inner - 2.0 * CARD_PADDING - 12.0, SHOWN_NOTES, p), p))
    .push(card("This week", Some(activity::legend(p)), week(app, 150.0, p), p))
    .push(card("Your year", days, squares, p))
    .spacing(GAP);
    scrollable(container(page).padding(EDGE)).direction(theme::scrollbar()).style(theme::subtle_scrollable).width(Length::Fill).height(Length::Fill).into()
}

pub fn view(app: &App, p: PaletteTokens) -> Element<'_, Message> {
    let page = responsive(move |size| {
        if size.width >= MAP_PAGE.width && size.height >= MAP_PAGE.height {
            view_map_page(app, size, p)
        } else {
            view_narrow(app, size.width, p)
        }
    });
    motion::rise(page, 0, 0, p.page)
}

#[cfg(test)]
mod tests {
    use super::super::{tests::test_app, update};
    use super::*;

    #[test]
    fn first_steps_are_ticked_off_and_can_be_hidden() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app("");
        app.vault_root = dir.path().to_path_buf();
        app.notes = starter::write(dir.path()).expect("notes");
        app.options.show_guide = true;
        let _ = update(&mut app, Message::GoHome);
        assert!(!app.extra.connect.has_written && !app.extra.connect.has_any());
        let _ = super::super::view(&app);
        let mine = dir.path().join(starter::ABOUT_ME);
        std::fs::write(&mine, "# About me\nI bake.").expect("note");
        let _ = update(&mut app, Message::SelectNote(mine));
        let _ = update(&mut app, Message::GoHome);
        assert!(app.extra.connect.has_written);
        let _ = update(&mut app, Message::Connect(connect::Event::CopyQuestion));
        assert!(app.extra.connect.has_asked);
        let _ = super::super::view(&app);
        let _ = update(&mut app, Message::Extra(Change::Flag(Flag::Guide)));
        assert!(!app.options.show_guide);
    }

    #[test]
    fn home_shows_the_dashboard_and_a_note_leaves_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let note = dir.path().join("A.md");
        std::fs::write(&note, "# A\n").expect("note");
        let mut app = test_app("# A\n");
        app.vault_root = dir.path().to_path_buf();
        app.notes = vec![note.clone()];
        app.settings_open = true;
        app.palette_open = true;
        let _ = update(&mut app, Message::GoHome);
        assert_eq!(app.mode, ViewMode::Home);
        assert!(!app.settings_open && !app.palette_open);
        assert!(!app.extra.is_activity_old, "it is being counted");

        let old = Message::ActivityLoaded(PathBuf::from("other"), activity::Activity::default());
        let _ = update(&mut app, old);
        assert!(app.extra.activity.is_none(), "from another vault");
        let counted = activity::collect(dir.path(), &app.notes);
        let _ = update(&mut app, Message::ActivityLoaded(dir.path().to_path_buf(), counted));
        assert!(app.extra.activity.is_some());
        let _ = super::super::view(&app);

        let _ = update(&mut app, Message::SelectNote(note.clone()));
        assert_eq!(app.mode, ViewMode::Note);
    }
}
