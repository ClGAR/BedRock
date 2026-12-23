//! Markdown tables. A table keeps its source lines, and every edit changes only the cells it
//! is about, so tables that were lined up by hand stay as they are.

use std::ops::Range;

use super::blocks::{InlineSpan, parse_inline_spans};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

/// A change to the rows or columns around the open cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableEdit {
    AddRow,
    RemoveRow,
    AddColumn,
    RemoveColumn,
    Align(Align),
}

/// Where the cursor goes from the open cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellMove {
    Next,
    Previous,
    Below,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Table {
    lines: Vec<String>,
    /// Cell texts without padding and escapes. The first row is the header; every row has as
    /// many cells as the header.
    rows: Vec<Vec<String>>,
    aligns: Vec<Align>,
    /// Characters shown in the longest cell of each column.
    widths: Vec<usize>,
}

/// Bytes of each cell in a table line, with the padding.
fn cell_ranges(line: &str) -> Vec<Range<usize>> {
    let indent = line.len() - line.trim_start().len();
    let first = indent + usize::from(line[indent..].starts_with('|'));
    let mut start = first;
    let mut ranges = Vec::new();
    let mut is_escaped = false;
    for (i, c) in line.char_indices().skip_while(|(i, _)| *i < first) {
        if c == '|' && !is_escaped {
            ranges.push(start..i);
            start = i + 1;
        }
        is_escaped = c == '\\' && !is_escaped;
    }
    if !line[start..].trim().is_empty() {
        ranges.push(start..line.len());
    }
    ranges
}

fn parse_align(cell: &str) -> Option<Align> {
    let cell = cell.trim();
    let dashes = cell.trim_start_matches(':').trim_end_matches(':');
    let (left, right) = (cell.starts_with(':'), cell.ends_with(':'));
    let colons = usize::from(left) + usize::from(right);
    if dashes.is_empty() || dashes.len() + colons != cell.len() || !dashes.bytes().all(|b| b == b'-') {
        return None;
    }
    Some(match (left, right) {
        (false, false) => Align::None,
        (true, false) => Align::Left,
        (true, true) => Align::Center,
        (false, true) => Align::Right,
    })
}

/// Text as it can stand in a cell: one line, with escaped bars.
fn escape(text: &str) -> String {
    let line = text.split(['\r', '\n']).map(str::trim).filter(|part| !part.is_empty());
    let line = if text.contains(['\r', '\n']) {
        line.collect::<Vec<_>>().join(" ")
    } else {
        text.trim().to_string()
    };
    line.replace("\\|", "|").replace('|', "\\|")
}

/// Adds the bar before the first cell. Without it an empty first cell would not be seen.
fn open_line(line: &mut String) {
    let indent = line.len() - line.trim_start().len();
    if !line[indent..].starts_with('|') {
        line.insert_str(indent, "| ");
    }
}

/// Makes sure text can be added after the last cell of a line.
fn close_line(line: &mut String) {
    let end = line.trim_end().len();
    let is_closed = cell_ranges(line).last().is_none_or(|last| last.end < end);
    if !is_closed || end == 0 {
        line.truncate(end);
        line.push_str(" |");
    }
}

fn blank_cells(line: &mut String, count: usize) {
    while cell_ranges(line).len() < count {
        close_line(line);
        line.push_str("  |");
    }
}

fn insert_cell(line: &mut String, at: usize, cell: &str) {
    blank_cells(line, at);
    match cell_ranges(line).get(at) {
        Some(range) => line.insert_str(range.start, &format!("{cell}|")),
        None => {
            close_line(line);
            let end = line.trim_end().len();
            line.insert_str(end, &format!("{cell}|"));
        }
    }
}

fn remove_cell(line: &mut String, at: usize) {
    let Some(range) = cell_ranges(line).get(at).cloned() else {
        return;
    };
    if line[range.end..].starts_with('|') {
        line.replace_range(range.start..range.end + 1, "");
    } else {
        line.truncate(range.start.saturating_sub(1));
    }
}

impl Table {
    /// Reads the lines of a table: a header, a line of dashes and any number of rows.
    pub fn parse(lines: &[&str]) -> Option<Self> {
        let [header, dashes, ..] = lines else {
            return None;
        };
        if !Self::starts_with(header, dashes) {
            return None;
        }
        let mut table = Self {
            lines: lines.iter().map(ToString::to_string).collect(),
            rows: Vec::new(),
            aligns: Vec::new(),
            widths: Vec::new(),
        };
        table.refresh();
        Some(table)
    }

    /// Whether two lines are the header and the dashes of a table.
    pub fn starts_with(header: &str, dashes: &str) -> bool {
        if !header.contains('|') || !dashes.contains('|') {
            return false;
        }
        let cells = cell_ranges(dashes);
        !cells.is_empty()
            && cells.iter().all(|range| parse_align(&dashes[range.clone()]).is_some())
            && cells.len() == cell_ranges(header).len()
    }

    /// An empty table with two columns and one row.
    pub fn new() -> Self {
        let lines = ["|     |     |", "| --- | --- |", "|     |     |"];
        let mut table = Self {
            lines: lines.map(ToString::to_string).to_vec(),
            rows: Vec::new(),
            aligns: Vec::new(),
            widths: Vec::new(),
        };
        table.refresh();
        table
    }

    fn refresh(&mut self) {
        let dashes = &self.lines[1];
        self.aligns = cell_ranges(dashes)
            .into_iter()
            .map(|range| parse_align(&dashes[range]).unwrap_or_default())
            .collect();
        let columns = self.aligns.len();
        self.rows = self
            .lines
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 1)
            .map(|(_, line)| {
                let mut cells: Vec<String> = cell_ranges(line)
                    .into_iter()
                    .map(|range| line[range].trim().replace("\\|", "|"))
                    .collect();
                cells.resize(columns, String::new());
                cells
            })
            .collect();
        self.widths = (0..columns).map(|column| self.width_of(column)).collect();
    }

    fn width_of(&self, column: usize) -> usize {
        let shown = |cell: &String| {
            parse_inline_spans(cell)
                .iter()
                .map(|span| match span {
                    InlineSpan::Styled { text, .. } => text.chars().count(),
                    InlineSpan::Wikilink { display, .. } => display.chars().count(),
                    InlineSpan::Tag { tag, .. } => tag.chars().count() + 1,
                    InlineSpan::Link { text, .. } => text.chars().count(),
                })
                .sum::<usize>()
        };
        // Pictures stand below the text; about 26 characters are a good size for one.
        let needed = |cell: &String| match super::links::split_pictures(cell) {
            Some((text, pictures)) => {
                let picture = |size: Option<(u32, _)>| size.map_or(26, |(width, _)| width as usize / 8);
                pictures.iter().map(|p| picture(p.size)).chain([shown(&text)]).max().unwrap_or(0)
            }
            None => shown(cell),
        };
        self.rows.iter().map(|row| needed(&row[column])).max().unwrap_or(0)
    }

    pub fn source(&self) -> String {
        self.lines.join("\n")
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Number of rows with the header.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn column_count(&self) -> usize {
        self.aligns.len()
    }

    pub fn align(&self, column: usize) -> Align {
        self.aligns.get(column).copied().unwrap_or_default()
    }

    /// Text of a cell, empty for a cell that does not exist.
    pub fn cell(&self, (row, column): (usize, usize)) -> &str {
        self.rows.get(row).and_then(|row| row.get(column)).map_or("", String::as_str)
    }

    /// The nearest cell that exists.
    pub fn clamp(&self, (row, column): (usize, usize)) -> (usize, usize) {
        (row.min(self.row_count() - 1), column.min(self.column_count() - 1))
    }

    /// The source line of a row; the dashes stand between the header and the first row.
    fn line_of(row: usize) -> usize {
        if row == 0 { 0 } else { row + 1 }
    }

    /// Changes one cell and keeps its width in the source if the text fits.
    pub fn set_cell(&mut self, (row, column): (usize, usize), text: &str) {
        let align = self.align(column);
        let Some(line) = self.lines.get_mut(Self::line_of(row)) else {
            return;
        };
        if column >= self.aligns.len() {
            return;
        }
        if column == 0 && text.trim().is_empty() {
            open_line(line);
        }
        blank_cells(line, column + 1);
        let range = cell_ranges(line)[column].clone();
        let text = escape(text);
        let old = &line[range.clone()];
        if escape(old) == text {
            return;
        }
        let spare = old.chars().count().saturating_sub(text.chars().count());
        let left = match align {
            _ if spare < 2 => 1,
            Align::Right => spare - 1,
            Align::Center => spare / 2,
            Align::None | Align::Left => 1,
        };
        let right = spare.saturating_sub(left).max(1);
        line.replace_range(range, &format!("{}{text}{}", " ".repeat(left), " ".repeat(right)));
        self.refresh();
    }

    /// Adds an empty row below `row`.
    fn add_row(&mut self, row: usize) {
        let dashes = &self.lines[1];
        let indent = &dashes[..dashes.len() - dashes.trim_start().len()];
        let mut line = format!("{indent}|");
        for range in cell_ranges(dashes) {
            line.push_str(&" ".repeat(range.len().max(3)));
            line.push('|');
        }
        self.lines.insert(row + 2, line);
        self.refresh();
    }

    /// Applies a change around `cell`. Returns the cell to open next, or `None` if the change
    /// is not possible: a table keeps its header and one column.
    pub fn edit(&mut self, cell: (usize, usize), edit: TableEdit) -> Option<(usize, usize)> {
        let (row, column) = self.clamp(cell);
        match edit {
            TableEdit::AddRow => {
                self.add_row(row);
                return Some((row + 1, column));
            }
            TableEdit::RemoveRow if row > 0 => {
                self.lines.remove(Self::line_of(row));
            }
            TableEdit::AddColumn => {
                for (i, line) in self.lines.iter_mut().enumerate() {
                    open_line(line);
                    insert_cell(line, column + 1, if i == 1 { " --- " } else { "     " });
                }
                self.refresh();
                return Some((row, column + 1));
            }
            TableEdit::RemoveColumn if self.column_count() > 1 => {
                for line in &mut self.lines {
                    open_line(line);
                    remove_cell(line, column);
                }
            }
            TableEdit::Align(align) if align != self.align(column) => {
                let range = cell_ranges(&self.lines[1])[column].clone();
                let colon = |is_set: bool| if is_set { ":" } else { "" };
                let left = colon(matches!(align, Align::Left | Align::Center));
                let right = colon(matches!(align, Align::Right | Align::Center));
                let dashes = range.len().saturating_sub(2 + left.len() + right.len()).max(3);
                let cell = format!(" {left}{}{right} ", "-".repeat(dashes));
                self.lines[1].replace_range(range, &cell);
            }
            TableEdit::RemoveRow | TableEdit::RemoveColumn | TableEdit::Align(_) => return None,
        }
        self.refresh();
        Some(self.clamp((row, column)))
    }

    /// The cell to open after `cell`. Moving past the last row adds a row.
    pub fn step(&mut self, cell: (usize, usize), direction: CellMove) -> (usize, usize) {
        let (row, column) = self.clamp(cell);
        let next = match direction {
            CellMove::Next if column + 1 < self.column_count() => (row, column + 1),
            CellMove::Next => (row + 1, 0),
            CellMove::Previous if column > 0 => (row, column - 1),
            CellMove::Previous if row > 0 => (row - 1, self.column_count() - 1),
            CellMove::Previous => (0, 0),
            CellMove::Below => (row + 1, column),
        };
        if next.0 >= self.row_count() {
            self.add_row(row);
        }
        next
    }

    /// Widths for the columns and the whole table, in pixels.
    ///
    /// Short columns get the space they need and long ones share the rest of `available`.
    pub fn layout(&self, char_width: f32, padding: f32, available: f32) -> (Vec<f32>, f32) {
        let wanted: Vec<f32> =
            self.widths.iter().map(|w| (*w).max(3) as f32 * char_width + padding).collect();
        let total: f32 = wanted.iter().sum();
        if total <= available {
            return (wanted, total);
        }
        let mut widths = vec![0.0; wanted.len()];
        let (mut rest, mut open) = (available, wanted.len());
        loop {
            let share = rest / open.max(1) as f32;
            let mut is_done = true;
            for (width, wanted) in widths.iter_mut().zip(&wanted) {
                if *width == 0.0 && *wanted <= share {
                    *width = *wanted;
                    rest -= wanted;
                    open -= 1;
                    is_done = false;
                }
            }
            if is_done {
                break;
            }
        }
        // Among the long ones, twice the text gets a bit more space, but not twice as much.
        let weight = |wanted: f32| wanted.sqrt();
        let weights: f32 =
            widths.iter().zip(&wanted).filter(|(w, _)| **w == 0.0).map(|(_, w)| weight(*w)).sum();
        for (width, wanted) in widths.iter_mut().zip(&wanted) {
            if *width == 0.0 {
                *width = rest * weight(*wanted) / weights;
            }
        }
        (widths, f32::INFINITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(md: &str) -> Table {
        Table::parse(&md.lines().collect::<Vec<_>>()).expect("a table")
    }

    #[test]
    fn reads_cells_escapes_and_alignment() {
        let t = table("| Name | Note |\n|:--|:-:|\n| `a\\|b` | [[N\\|x]] |\n| short |\n| 1 | 2 | 3 |");
        assert_eq!((t.row_count(), t.column_count()), (4, 2));
        assert_eq!((t.align(0), t.align(1)), (Align::Left, Align::Center));
        assert_eq!((t.cell((1, 0)), t.cell((1, 1))), ("`a|b`", "[[N|x]]"));
        assert_eq!((t.cell((2, 0)), t.cell((2, 1))), ("short", ""));
        assert_eq!(t.cell((9, 9)), "");
        let t = table("a | b\n--|--:\n1 | 2");
        assert_eq!((t.cell((0, 1)), t.cell((1, 0)), t.align(1)), ("b", "1", Align::Right));
    }

    #[test]
    fn other_lines_are_not_tables() {
        for (header, dashes) in [
            ("| a | b |", "| 1 | 2 |"),
            ("| a | b |", "|---|"),
            ("a", "---"),
            ("| a |", "---"),
            ("| a |", "| :: |"),
            ("| a |", "|  |"),
            ("|", "|"),
        ] {
            assert!(!Table::starts_with(header, dashes), "{header} {dashes}");
        }
        assert!(Table::starts_with("| a |", "|-|"));
    }

    #[test]
    fn editing_a_cell_changes_only_that_cell() {
        let md = "| Name  | Score |\n| ----- | ----: |\n| Ann   |    12 |\n|x|y|\n| z |";
        let mut t = table(md);
        t.set_cell((1, 0), "Bob");
        t.set_cell((1, 1), "7");
        assert_eq!(t.source(), md.replace("Ann ", "Bob ").replace("   12", "    7"));
        t.set_cell((1, 0), "a|b\nc");
        assert_eq!(t.cell((1, 0)), "a|b c");
        assert!(t.source().contains("| a\\|b c |     7 |"));
        t.set_cell((3, 1), "new");
        assert!(t.source().ends_with("| z | new |"));
        t.set_cell((2, 0), "x ");
        assert!(t.source().contains("\n|x|y|\n"), "same text: nothing changes");
        let mut open = table("a | b\n--|--\n1 | 2");
        open.set_cell((1, 0), "");
        assert_eq!((open.cell((1, 0)), open.cell((1, 1))), ("", "2"));
        t.set_cell((2, 0), "");
        assert_eq!(t.cell((2, 0)), "");
        assert_eq!(t.cell((2, 1)), "y");
    }

    #[test]
    fn rows_and_columns_can_be_added_and_removed() {
        for md in ["| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 |", "a | b\n--- | ---\n1 | 2\n3 |"] {
            let mut t = table(md);
            assert_eq!(t.edit((1, 0), TableEdit::AddRow), Some((2, 0)));
            assert_eq!((t.row_count(), t.cell((2, 0)), t.cell((3, 0))), (4, "", "3"));
            assert_eq!(t.edit((2, 0), TableEdit::RemoveRow), Some((2, 0)));
            assert_eq!(t.source(), md);

            assert_eq!(t.edit((1, 1), TableEdit::AddColumn), Some((1, 2)));
            t.set_cell((1, 2), "new");
            assert_eq!(t.edit((1, 0), TableEdit::AddColumn), Some((1, 1)));
            let again = table(&t.source());
            assert_eq!(again, t);
            assert_eq!(t.column_count(), 4);
            let row: Vec<&str> = (0..4).map(|c| t.cell((1, c))).collect();
            assert_eq!(row, ["1", "", "2", "new"]);

            for _ in 0..3 {
                assert!(t.edit((0, 0), TableEdit::RemoveColumn).is_some());
                assert_eq!(table(&t.source()), t);
            }
            assert_eq!(t.cell((1, 0)), "new");
            assert_eq!(t.edit((0, 0), TableEdit::RemoveColumn), None, "one column stays");
            assert_eq!(t.edit((0, 0), TableEdit::RemoveRow), None, "the header stays");
        }
    }

    #[test]
    fn alignment_is_written_to_the_dashes() {
        let mut t = table("| a | b |\n|---|-------|");
        for align in [Align::Left, Align::Center, Align::Right, Align::None] {
            assert!(t.edit((0, 1), TableEdit::Align(align)).is_some());
            assert_eq!(table(&t.source()).align(1), align);
        }
        assert_eq!(t.edit((0, 1), TableEdit::Align(Align::None)), None);
        assert_eq!(t.source(), "| a | b |\n|---| ----- |");
    }

    #[test]
    fn steps_walk_through_the_cells_and_add_a_row_at_the_end() {
        let mut t = Table::new();
        let mut cell = (0, 0);
        for expected in [(0, 1), (1, 0), (1, 1), (2, 0)] {
            cell = t.step(cell, CellMove::Next);
            assert_eq!(cell, expected);
        }
        assert_eq!(t.row_count(), 3);
        assert_eq!(t.step((2, 0), CellMove::Previous), (1, 1));
        assert_eq!(t.step((0, 0), CellMove::Previous), (0, 0));
        assert_eq!(t.step((2, 1), CellMove::Below), (3, 1));
        assert_eq!(table(&t.source()), t);
    }

    #[test]
    fn short_columns_keep_their_width_next_to_long_ones() {
        let long = "x".repeat(300);
        let t = table(&format!("| Id | Text | More |\n|--|--|--|\n| 1 | {long} | {long} |"));
        let (widths, total) = t.layout(8.0, 20.0, 700.0);
        assert_eq!(widths[0], 44.0);
        assert!((widths.iter().sum::<f32>() - 700.0).abs() < 0.1 && total.is_infinite());
        let (widths, total) = table("| Id | Name |\n|--|--|").layout(8.0, 20.0, 700.0);
        assert_eq!((widths, total), (vec![44.0, 52.0], 96.0));
    }
}
