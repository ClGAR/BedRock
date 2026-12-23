//! A year of squares showing on which days notes were written, by you or by AI tools.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use iced::widget::canvas::{self, Geometry, Text};
use iced::widget::{Space, container, row, text};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

use super::{Message, theme};
use crate::changes::{self, Changes};
use crate::frontmatter;
use crate::templates;
use crate::vault;
use crate::vault_config::{self, AiChange};

const WEEKS: usize = 53;
/// Largest and smallest distance between two squares.
const STEP: f32 = 15.0;
const MIN_STEP: f32 = 8.0;
const LEFT: f32 = 34.0;
const TOP: f32 = 20.0;
const RECENT_CHANGES: usize = 5;
/// Latest changes that are remembered.
const NEWEST: usize = 7;
/// Seconds between a change of a file and the line about it in the AI log.
const SAME_TIME: i64 = 120;
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Notes written on one day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Day {
    pub notes: usize,
    pub by_ai: usize,
}

/// A note that was written or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: PathBuf,
    pub unix_secs: i64,
    /// By an AI tool through BedRock.
    pub is_by_ai: bool,
    pub is_gone: bool,
    /// Which lines came and went, if that is known.
    pub lines: Option<Changes>,
}

#[derive(Debug, Clone, Default)]
pub struct Activity {
    /// Days since 1970 in local time.
    pub today: i64,
    pub days: BTreeMap<i64, Day>,
    pub recent_ai: Vec<AiChange>,
    /// The latest changes, newest first.
    pub changed: Vec<Changed>,
}

/// Collects the days notes were written: their dated properties, the day the file last
/// changed, and the AI change log.
pub fn collect(vault_root: &Path, notes: &[PathBuf]) -> Activity {
    let offset = templates::utc_offset_secs();
    let mut touched: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    let mut by_ai = touched.clone();
    let mut files = Vec::new();
    for note in notes.iter().filter(|note| !templates::is_template(vault_root, note)) {
        let name = vault_config::relative(vault_root, note);
        let mut days = BTreeSet::new();
        let secs = |time: std::io::Result<SystemTime>| {
            time.ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|time| time.as_secs() as i64)
        };
        if let Ok(meta) = std::fs::metadata(note)
            && let Some(changed) = secs(meta.modified())
        {
            days.insert((changed + offset).div_euclid(86_400));
            // A copied file is "created" when it was copied, but keeps when it was changed.
            let made = secs(meta.created()).map_or(changed, |created| created.min(changed));
            files.push((changed, made, note.clone()));
        }
        if let Some(properties) = vault::read_note(note)
            .ok()
            .and_then(|content| frontmatter::parse_frontmatter(&content).0)
        {
            for key in ["date", "created", "updated"] {
                let value = properties.get_property(key).unwrap_or_default();
                days.extend(value.get(..10).and_then(templates::day_number));
            }
        }
        for day in days {
            touched.entry(day).or_default().insert(name.clone());
        }
    }
    let log = vault_config::read_ai_log(vault_root);
    for change in &log {
        let day = (change.unix_secs + offset).div_euclid(86_400);
        touched.entry(day).or_default().insert(change.path.clone());
        by_ai.entry(day).or_default().insert(change.path.clone());
    }
    let days = touched
        .into_iter()
        .map(|(day, notes)| {
            let by_ai = by_ai.get(&day).map_or(0, BTreeSet::len);
            (day, Day { notes: notes.len(), by_ai })
        })
        .collect();
    let today = templates::day_number(&templates::today_date()).unwrap_or_default();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    let is_by_ai = |path: &str, time: i64| log.iter().any(|change| change.path == path && (change.unix_secs - time).abs() <= SAME_TIME);
    let written = files.into_iter().take(NEWEST).map(|(unix_secs, made, path)| Changed {
        unix_secs,
        is_by_ai: is_by_ai(&vault_config::relative(vault_root, &path), unix_secs),
        is_gone: false,
        lines: changes::latest(vault_root, &path, made, unix_secs),
        path,
    });
    let gone = changes::removed(vault_root).into_iter().map(|note| Changed {
        unix_secs: note.unix_secs,
        is_by_ai: false,
        is_gone: true,
        lines: Some(Changes { removed: note.lines, ..Changes::default() }),
        path: vault_root.join(&note.path).components().collect(),
    });
    let mut changed: Vec<Changed> = written.chain(gone).collect();
    changed.sort_by_key(|note| std::cmp::Reverse(note.unix_secs));
    changed.truncate(NEWEST);
    Activity {
        today,
        days,
        changed,
        recent_ai: log.into_iter().rev().take(RECENT_CHANGES).collect(),
    }
}

/// The Monday of the week with this day.
fn monday_of(day: i64) -> i64 {
    // Day 0 (1970-01-01) was a Thursday, three days after a Monday.
    day - (day + 3).rem_euclid(7)
}

/// `1` to `4` for the strength of a day's color, `0` for none.
fn level(notes: usize) -> usize {
    match notes {
        0 => 0,
        1..=2 => 1,
        3..=6 => 2,
        7..=15 => 3,
        _ => 4,
    }
}

impl Activity {
    /// First day shown: a Sunday, so every column is one week.
    fn first_day(&self, weeks: usize) -> i64 {
        // Day 0 (1970-01-01) was a Thursday, four days after a Sunday.
        let sunday = self.today - (self.today + 4).rem_euclid(7);
        sunday - (weeks as i64 - 1) * 7
    }

    /// Monday to Sunday, `back` weeks ago. Days to come are empty.
    fn week(&self, back: i64) -> [Day; 7] {
        let monday = monday_of(self.today) - back * 7;
        std::array::from_fn(|at| self.days.get(&(monday + at as i64)).copied().unwrap_or_default())
    }

    fn year(&self) -> impl Iterator<Item = (i64, Day)> + '_ {
        self.days
            .range(self.first_day(WEEKS)..=self.today)
            .map(|(day, count)| (*day, *count))
    }

    /// Days in a row with notes, ending today or yesterday.
    fn streak(&self) -> usize {
        let has = |day: i64| self.days.get(&day).is_some_and(|d| d.notes > 0);
        let end = if has(self.today) { self.today } else { self.today - 1 };
        (0..).take_while(|back| has(end - back)).count()
    }
}

/// A chart that is only drawn again when it shows something else.
#[derive(Default)]
struct Kept {
    drawing: canvas::Cache,
    shown: std::cell::Cell<Option<u64>>,
}

impl Kept {
    fn draw(&self, content: impl std::hash::Hash, p: &theme::PaletteTokens, renderer: &Renderer, size: Size, draw: impl FnOnce(&mut canvas::Frame)) -> Vec<Geometry> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        content.hash(&mut hasher);
        for color in [p.accent, p.hover, p.card, p.text_primary, p.text_quiet, p.text_muted, p.series[6]] {
            color.into_rgba8().hash(&mut hasher);
        }
        if self.shown.replace(Some(hasher.finish())) != Some(hasher.finish()) {
            self.drawing.clear();
        }
        vec![self.drawing.draw(renderer, size, draw)]
    }
}

struct YearGrid<'a> {
    activity: &'a Activity,
    palette: theme::PaletteTokens,
}

/// Distance between the squares, so that a whole year fits if possible.
fn step_in(width: f32) -> f32 {
    ((width - LEFT) / WEEKS as f32).clamp(MIN_STEP, STEP)
}

/// The weeks that fit, up to a year.
fn weeks_in(width: f32) -> usize {
    (((width - LEFT) / step_in(width) + 0.01) as usize).clamp(1, WEEKS)
}

/// Height of the year for a width.
pub fn year_height(width: f32) -> f32 {
    TOP + 7.0 * step_in(width)
}

impl YearGrid<'_> {
    fn day_at(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<i64> {
        let at = cursor.position_in(bounds)?;
        let step = step_in(bounds.width);
        let (column, line) = ((at.x - LEFT) / step, (at.y - TOP) / step);
        if column < 0.0 || line < 0.0 || line >= 7.0 {
            return None;
        }
        let day = self.activity.first_day(weeks_in(bounds.width)) + column as i64 * 7 + line as i64;
        (day <= self.activity.today).then_some(day)
    }
}

impl canvas::Program<Message> for YearGrid<'_> {
    /// The day under the pointer.
    type State = (Option<i64>, Kept);

    fn update(
        &self,
        (hovered, _): &mut Self::State,
        _event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let day = self.day_at(bounds, cursor);
        (day != *hovered).then(|| {
            *hovered = day;
            canvas::Action::request_redraw()
        })
    }

    fn draw(
        &self,
        (hovered, kept): &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let p = self.palette;
        let days: Vec<(i64, Day)> = self.activity.year().collect();
        kept.draw((hovered, self.activity.today, days), &p, renderer, bounds.size(), |frame| {
            let step = step_in(bounds.width);
            let cell = Size::new(step * 0.8, step * 0.8);
            let label = |frame: &mut canvas::Frame, content: String, x: f32, y: f32, color: Color| {
                frame.fill_text(Text {
                    content,
                    position: Point::new(x, y),
                    color,
                    size: 11.0.into(),
                    ..Text::default()
                });
            };
            for (line, name) in [(1, "Mon"), (3, "Wed"), (5, "Fri")] {
                label(&mut *frame, name.to_string(), 0.0, TOP + line as f32 * step + step * 0.5 - 8.0, p.text_quiet);
            }

            let first = self.activity.first_day(weeks_in(bounds.width));
            let mut last_month = 0;
            for day in first..=self.activity.today {
                let (column, line) = ((day - first) / 7, (day - first) % 7);
                let at = Point::new(LEFT + column as f32 * step, TOP + line as f32 * step);
                let (_, month, _) = templates::date_of_day(day);
                if line == 0 && month != last_month {
                    // The first column may be a leftover week, too narrow for its month name.
                    let is_cut_off = column == 0 && templates::date_of_day(day + 14).1 != month;
                    // The day under the pointer is written there instead.
                    if !is_cut_off && hovered.is_none() {
                        let name = MONTHS[(month as usize - 1) % 12].to_string();
                        label(&mut *frame, name, at.x, 0.0, p.text_quiet);
                    }
                    last_month = month;
                }
                let count = self.activity.days.get(&day).copied().unwrap_or_default();
                let color = match level(count.notes) {
                    0 => p.hover,
                    strength => {
                        let base = if count.by_ai * 2 > count.notes { p.series[6] } else { p.accent };
                        Color { a: 0.25 * strength as f32, ..base }
                    }
                };
                if *hovered == Some(day) {
                    let around = Point::new(at.x - 1.5, at.y - 1.5);
                    frame.fill_rectangle(around, Size::new(cell.width + 3.0, cell.height + 3.0), p.text_primary);
                    frame.fill_rectangle(at, cell, p.card);
                }
                frame.fill_rectangle(at, cell, color);
            }

            if let Some(day) = hovered {
                let count = self.activity.days.get(day).copied().unwrap_or_default();
                let by_ai = match count.by_ai {
                    0 => String::new(),
                    n => format!(", {n} by AI"),
                };
                let caption = format!("{}: {}{by_ai}", long_date(*day), super::format_note_count(count.notes));
                label(&mut *frame, caption, LEFT, 0.0, p.text_primary);
            }
        })
    }
}

/// Bars for Monday to Sunday, the part by AI in its own color.
struct WeekBars {
    days: [Day; 7],
    today: usize,
    palette: theme::PaletteTokens,
}

impl canvas::Program<Message> for WeekBars {
    type State = Kept;

    fn draw(&self, kept: &Kept, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        const NUMBER: f32 = 18.0;
        const NAME: f32 = 22.0;
        let p = self.palette;
        kept.draw((self.days, self.today), &p, renderer, bounds.size(), |frame| {
            let most = self.days.iter().map(|day| day.notes).max().unwrap_or(0).max(1) as f32;
            let (space, width) = (bounds.height - NUMBER - NAME, bounds.width / 7.0);
            let bar = (width * 0.56).min(44.0);
            for (at, day) in self.days.iter().enumerate() {
                let middle = width * (at as f32 + 0.5);
                let is_today = at == self.today;
                let mut write = |content: String, y: f32, color: Color| {
                    frame.fill_text(Text {
                        content,
                        position: Point::new(middle, y),
                        color,
                        size: 11.0.into(),
                        align_x: iced::advanced::text::Alignment::Center,
                        ..Text::default()
                    });
                };
                write(DAYS[at].to_string(), bounds.height - NAME + 7.0, if is_today { p.text_primary } else { p.text_quiet });
                let height = if day.notes == 0 { 3.0 } else { (space * day.notes as f32 / most).max(6.0) };
                let top = NUMBER + space - height;
                if day.notes > 0 {
                    write(day.notes.to_string(), top - 16.0, if is_today { p.text_primary } else { p.text_muted });
                }
                let by_ai = height * day.by_ai as f32 / day.notes.max(1) as f32;
                let mut fill = |y: f32, height: f32, color: Color| {
                    let shape = canvas::Path::rounded_rectangle(Point::new(middle - bar / 2.0, y), Size::new(bar, height), 4.0_f32.min(height / 2.0).into());
                    frame.fill(&shape, color);
                };
                let own = if day.notes == 0 { p.hover } else { Color { a: if is_today { 1.0 } else { 0.55 }, ..p.accent } };
                fill(top, height, own);
                if by_ai > 0.0 {
                    fill(NUMBER + space - by_ai, by_ai, p.series[6]);
                }
            }
        })
    }
}

/// Monday to Sunday of this week.
pub fn week_chart<'a>(activity: &Activity, height: f32, p: theme::PaletteTokens) -> Element<'a, Message> {
    let today = (activity.today - monday_of(activity.today)) as usize;
    canvas::Canvas::new(WeekBars { days: activity.week(0), today, palette: p }).width(Length::Fill).height(height).into()
}

/// What the numbers at the top of Home say.
pub struct Figures {
    pub this_week: usize,
    pub last_week: usize,
    pub by_ai: usize,
    pub streak: usize,
    pub year: usize,
    pub active_days: usize,
}

pub fn figures(activity: &Activity) -> Figures {
    let sum = |week: [Day; 7]| week.iter().map(|day| day.notes).sum();
    Figures {
        this_week: sum(activity.week(0)),
        last_week: sum(activity.week(1)),
        by_ai: activity.week(0).iter().map(|day| day.by_ai).sum(),
        streak: activity.streak(),
        year: activity.year().map(|(_, day)| day.notes).sum(),
        active_days: activity.year().filter(|(_, day)| day.notes > 0).count(),
    }
}

/// "5 min", or the date when it is longer ago.
pub fn how_long_ago(unix_secs: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64);
    match (now - unix_secs).max(0) {
        0..60 => "now".to_string(),
        passed @ 60..3_600 => format!("{} min", passed / 60),
        passed @ 3_600..86_400 => format!("{} h", passed / 3_600),
        passed @ 86_400..604_800 => format!("{} d", passed / 86_400),
        _ => {
            let (_, month, day) = templates::date_of_day((unix_secs + templates::utc_offset_secs()).div_euclid(86_400));
            format!("{} {day}", MONTHS[(month as usize - 1) % 12])
        }
    }
}

/// Like "Tuesday, Dec 22".
pub fn long_date(today: i64) -> String {
    const NAMES: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let (_, month, day) = templates::date_of_day(today);
    format!("{}, {} {day}", NAMES[(today - monday_of(today)) as usize % 7], MONTHS[(month as usize - 1) % 12])
}

fn swatch<'a>(color: Color, name: &'a str, p: theme::PaletteTokens) -> Element<'a, Message> {
    row![
        container(Space::new().width(10).height(10)).style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            ..container::Style::default()
        }),
        text(name).size(11).color(p.text_quiet),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

/// Which color is whose.
pub fn legend<'a>(p: theme::PaletteTokens) -> Element<'a, Message> {
    row![swatch(p.accent, "You", p), swatch(p.series[6], "AI", p)].spacing(14).into()
}

/// A square for every day of the last year.
pub fn year_grid(activity: &Activity, width: f32, p: theme::PaletteTokens) -> Element<'_, Message> {
    canvas::Canvas::new(YearGrid { activity, palette: p })
        .width(Length::Fill)
        .height(year_height(width))
        .into()
}

/// One line of the AI change log: when, what and which note.
/// `12-31 10:20` in the time of this computer.
pub fn short_time(unix_secs: i64) -> String {
    let local = unix_secs + templates::utc_offset_secs();
    let (_, month, date) = templates::date_of_day(local.div_euclid(86_400));
    let minutes = local.rem_euclid(86_400) / 60;
    format!("{month:02}-{date:02} {:02}:{:02}", minutes / 60, minutes % 60)
}

pub fn ai_change_row<'a>(change: &AiChange, p: theme::PaletteTokens) -> Element<'a, Message> {
    let when = short_time(change.unix_secs);
    let what = change
        .tool
        .trim_start_matches("vault_")
        .replace('_', " ");
    row![
        text(when).size(12).color(p.text_quiet).width(84),
        text(what).size(12).color(p.text_muted).width(130),
        text(change.path.clone())
            .size(12)
            .color(p.text_primary)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(8)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_dated_notes_and_ai_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let note = root.join("A.md");
        vault::write_note(&note, "---\ndate: 2026-01-05\nupdated: 2026-01-07T10:00\n---\nx\n")
            .expect("note");
        vault_config::log_ai_change(root, "vault_write_note", "A.md").expect("log");
        let activity = collect(root, &[note]);

        let on = |date| activity.days.get(&templates::day_number(date).expect("date")).copied();
        assert_eq!(on("2026-01-05"), Some(Day { notes: 1, by_ai: 0 }));
        assert_eq!(on("2026-01-07"), Some(Day { notes: 1, by_ai: 0 }));
        // Written and logged today: still one note.
        assert_eq!(activity.days.get(&activity.today), Some(&Day { notes: 1, by_ai: 1 }));
        assert_eq!(activity.streak(), 1);
        assert_eq!(activity.recent_ai.len(), 1);
        assert!(activity.changed[0].is_by_ai && !activity.changed[0].is_gone);
        assert_eq!(activity.changed[0].lines.as_ref().map(|lines| (lines.added, lines.removed)), Some((5, 0)));
        assert_eq!(how_long_ago(activity.changed[0].unix_secs), "now");

        changes::log_removed(root, &root.join("A.md")).expect("log");
        std::fs::remove_file(root.join("A.md")).expect("remove");
        let gone = &collect(root, &[]).changed[0];
        assert!(gone.is_gone && gone.lines.as_ref().is_some_and(|lines| lines.removed == 5));
    }

    #[test]
    fn the_grid_starts_on_a_sunday_and_ends_today() {
        for today in 20_000..20_010 {
            let activity = Activity { today, ..Activity::default() };
            let first = activity.first_day(WEEKS);
            assert_eq!((first + 4).rem_euclid(7), 0);
            let shown = today - first + 1;
            assert!(shown > 52 * 7 && shown <= 53 * 7);
        }
    }

    #[test]
    fn weeks_start_on_monday() {
        let monday = templates::day_number("2026-12-21").expect("date");
        for day in 0..7 {
            assert_eq!(monday_of(monday + day), monday);
        }
        assert_eq!(long_date(monday + 1), "Tuesday, Dec 22");
        let day = |notes, by_ai| Day { notes, by_ai };
        let days = BTreeMap::from([(monday - 1, day(5, 0)), (monday, day(3, 1)), (monday + 1, day(4, 0))]);
        let activity = Activity { today: monday + 1, days, ..Activity::default() };
        assert_eq!(activity.week(0)[..3], [day(3, 1), day(4, 0), Day::default()]);
        let figures = figures(&activity);
        assert_eq!((figures.this_week, figures.last_week, figures.by_ai, figures.streak), (7, 5, 1, 3));
    }

    #[test]
    fn streaks_may_end_yesterday() {
        let one = Day { notes: 1, by_ai: 0 };
        let activity = Activity {
            today: 100,
            days: BTreeMap::from([(99, one), (98, one), (96, one)]),
            ..Activity::default()
        };
        assert_eq!(activity.streak(), 2);
        assert_eq!([0, 1, 5, 10, 99].map(level), [0, 1, 2, 3, 4]);
    }
}
