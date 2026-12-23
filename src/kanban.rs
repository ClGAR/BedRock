use serde::{Deserialize, Serialize};

/// A task line. Also carries its exact source, so writing a board back only changes
/// the lines that were edited.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Card {
    pub text: String,
    pub done: bool,
    /// Source line, empty for new cards.
    #[serde(skip)]
    source: String,
    /// Indented lines right below the card. They move with it.
    #[serde(skip)]
    details: Vec<String>,
    /// Other text between this card and the next one. It stays in place.
    #[serde(skip)]
    after: Vec<String>,
}

/// Cards compare by what they say, not by how they were written.
impl PartialEq for Card {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text && self.done == other.done
    }
}

impl Eq for Card {}

impl Card {
    pub fn new(text: impl Into<String>, done: bool) -> Self {
        Self {
            text: text.into(),
            done,
            ..Self::default()
        }
    }

    /// The source line if the card still matches it, otherwise the edited line with the
    /// original indent and bullet.
    fn to_line(&self) -> String {
        let task = self.source.trim_start();
        if parse_card_line(task).is_some_and(|original| original == *self) {
            return self.source.clone();
        }
        let prefix = self.source.split('[').next().filter(|p| !p.is_empty()).unwrap_or("- ");
        let mark = if self.done { 'x' } else { ' ' };
        format!("{prefix}[{mark}] {}", self.text)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub title: String,
    pub cards: Vec<Card>,
    /// Source heading line, empty for new columns.
    #[serde(skip)]
    source: String,
    /// Text between the heading and the first card.
    #[serde(skip)]
    lead: Vec<String>,
    /// Tasks above the first heading. They have no heading until the column gets another name.
    #[serde(skip)]
    is_loose: bool,
}

impl Column {
    fn to_line(&self) -> String {
        match self.source.strip_prefix("## ") {
            Some(title) if title.trim() == self.title => self.source.clone(),
            _ => format!("## {}", self.title),
        }
    }

    fn push_card(&mut self, mut card: Card) {
        card.after = match self.cards.last_mut() {
            Some(last) => std::mem::take(&mut last.after),
            None => {
                let text_len = self
                    .lead
                    .iter()
                    .rposition(|line| !line.trim().is_empty())
                    .map_or(0, |last| last + 1);
                let blanks = self.lead.split_off(text_len);
                if text_len > 0 {
                    self.lead.push(String::new());
                }
                blanks
            }
        };
        self.cards.push(card);
    }

    fn take_card(&mut self, idx: usize) -> Option<Card> {
        if idx >= self.cards.len() {
            return None;
        }
        let mut card = self.cards.remove(idx);
        let after = std::mem::take(&mut card.after);
        match idx.checked_sub(1).and_then(|prev| self.cards.get_mut(prev)) {
            Some(prev) => prev.after.extend(after),
            None => self.lead.extend(after),
        }
        Some(card)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub preamble: String,
    pub columns: Vec<Column>,
    /// Blank lines after the preamble.
    #[serde(skip)]
    preamble_gap: Vec<String>,
}

/// Name of the column for tasks that stand under no heading.
const LOOSE: &str = "Tasks";

/// The columns under headings. Tasks above them stay in the text before the board.
pub fn parse_board(md: &str) -> Board {
    parse(md, false)
}

/// Like [`parse_board`], with one more column for the tasks above the first heading.
pub fn parse_all_tasks(md: &str) -> Board {
    parse(md, true)
}

fn parse(md: &str, has_loose: bool) -> Board {
    let mut preamble: Vec<&str> = Vec::new();
    let mut columns: Vec<Column> = Vec::new();
    let mut fence: Option<(char, usize)> = None;

    for line in md.lines() {
        let trimmed = line.trim_start();
        let mut is_text = false;

        if let Some((fence_char, fence_len)) = fence {
            if is_closing_fence(trimmed, fence_char, fence_len) {
                fence = None;
            }
            is_text = true;
        } else if let Some(opening) = opening_fence(trimmed) {
            fence = Some(opening);
            is_text = true;
        }

        if !is_text
            && let Some(title) = line.strip_prefix("## ").map(str::trim)
            && !title.is_empty()
        {
            columns.push(Column {
                title: title.to_string(),
                source: line.to_string(),
                ..Column::default()
            });
            continue;
        }

        if has_loose && columns.is_empty() && !is_text && parse_card_line(trimmed).is_some() {
            columns.push(Column { title: LOOSE.to_string(), is_loose: true, ..Column::default() });
        }
        let Some(column) = columns.last_mut() else {
            preamble.push(line);
            continue;
        };
        if !is_text && let Some(mut card) = parse_card_line(trimmed) {
            card.source = line.to_string();
            column.cards.push(card);
            continue;
        }
        match column.cards.last_mut() {
            Some(card)
                if card.after.is_empty()
                    && !trimmed.is_empty()
                    && line.starts_with([' ', '\t']) =>
            {
                card.details.push(line.to_string());
            }
            Some(card) => card.after.push(line.to_string()),
            None => column.lead.push(line.to_string()),
        }
    }

    let text_len = preamble
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(0, |last| last + 1);
    let gap = preamble.split_off(text_len);
    Board {
        preamble: preamble.join("\n"),
        columns,
        preamble_gap: gap.into_iter().map(ToOwned::to_owned).collect(),
    }
}

/// Writes a [`Board`] back to Markdown. Everything that was not edited keeps its exact
/// text, including prose, tables, code and nested lists inside columns.
pub fn serialize_board(board: &Board) -> String {
    if board.preamble.is_empty() && board.columns.is_empty() {
        return String::new();
    }

    let mut lines: Vec<String> = Vec::new();
    if !board.preamble.is_empty() {
        lines.push(board.preamble.clone());
    }
    lines.extend(board.preamble_gap.iter().cloned());

    for col in &board.columns {
        let is_new = col.source.is_empty() && !col.is_loose;
        if is_new && lines.last().is_some_and(|line| !line.trim().is_empty()) {
            lines.push(String::new());
        }
        if !col.is_loose {
            lines.push(col.to_line());
        }
        lines.extend(col.lead.iter().cloned());
        for card in &col.cards {
            lines.push(card.to_line());
            lines.extend(card.details.iter().cloned());
            lines.extend(card.after.iter().cloned());
        }
    }

    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Card and column names are one line; a line break would start new Markdown structure.
fn single_line(text: &str) -> String {
    text.split(['\r', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Priority {
    None,
    Low,
    Med,
    High,
    Urgent,
}

impl Priority {
    pub fn cycle(self) -> Self {
        match self {
            Priority::None => Priority::Low,
            Priority::Low => Priority::Med,
            Priority::Med => Priority::High,
            Priority::High => Priority::Urgent,
            Priority::Urgent => Priority::None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Priority::None => "",
            Priority::Low => "Low",
            Priority::Med => "Med",
            Priority::High => "High",
            Priority::Urgent => "Urgent",
        }
    }

    pub fn token(self) -> Option<&'static str> {
        match self {
            Priority::None => None,
            Priority::Low => Some("!low"),
            Priority::Med => Some("!med"),
            Priority::High => Some("!high"),
            Priority::Urgent => Some("!urgent"),
        }
    }
}

fn match_priority_token(token: &str) -> Option<Priority> {
    if token.eq_ignore_ascii_case("!urgent") {
        Some(Priority::Urgent)
    } else if token.eq_ignore_ascii_case("!high") {
        Some(Priority::High)
    } else if token.eq_ignore_ascii_case("!med") {
        Some(Priority::Med)
    } else if token.eq_ignore_ascii_case("!low") {
        Some(Priority::Low)
    } else {
        None
    }
}

pub fn parse_card_priority(text: &str) -> Priority {
    for word in text.split_whitespace() {
        if let Some(p) = match_priority_token(word) {
            return p;
        }
    }
    Priority::None
}

pub fn card_display_text(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| match_priority_token(word).is_none())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn extract_card_tags(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for word in text.split_whitespace() {
        let Some(rest) = word.strip_prefix('#') else {
            continue;
        };
        let tag: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if tag.is_empty() || tag.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        tags.push(tag.to_ascii_lowercase());
    }
    tags.sort();
    tags.dedup();
    tags
}

pub fn set_card_priority(
    board: &mut Board,
    col_idx: usize,
    card_idx: usize,
    priority: Priority,
) -> bool {
    let Some(card) = board
        .columns
        .get_mut(col_idx)
        .and_then(|col| col.cards.get_mut(card_idx))
    else {
        return false;
    };
    let mut cleaned = card_display_text(&card.text);
    if let Some(tok) = priority.token() {
        if !cleaned.is_empty() {
            cleaned.push(' ');
        }
        cleaned.push_str(tok);
    }
    card.text = cleaned;
    true
}

pub fn reorder_card(board: &mut Board, col_idx: usize, card_idx: usize, delta: isize) -> bool {
    if delta == 0 {
        return false;
    }
    let Some(col) = board.columns.get_mut(col_idx) else {
        return false;
    };
    if card_idx >= col.cards.len() {
        return false;
    }
    let Some(target) = card_idx.checked_add_signed(delta) else {
        return false;
    };
    if target >= col.cards.len() {
        return false;
    }
    col.cards.swap(card_idx, target);
    // Text between cards keeps its place.
    let after = std::mem::take(&mut col.cards[card_idx].after);
    col.cards[card_idx].after = std::mem::replace(&mut col.cards[target].after, after);
    true
}

pub fn add_column(board: &mut Board, title: String) -> bool {
    let trimmed = single_line(&title);
    if trimmed.is_empty() {
        return false;
    }
    board.columns.push(Column {
        title: trimmed,
        ..Column::default()
    });
    true
}

pub fn rename_column(board: &mut Board, col_idx: usize, title: String) -> bool {
    let trimmed = single_line(&title);
    if trimmed.is_empty() {
        return false;
    }
    let Some(col) = board.columns.get_mut(col_idx) else {
        return false;
    };
    col.is_loose &= col.title == trimmed;
    col.title = trimmed;
    true
}

pub fn edit_card_text(board: &mut Board, col_idx: usize, card_idx: usize, text: String) -> bool {
    let trimmed = single_line(&text);
    if trimmed.is_empty() {
        return false;
    }
    let Some(card) = board
        .columns
        .get_mut(col_idx)
        .and_then(|col| col.cards.get_mut(card_idx))
    else {
        return false;
    };
    card.text = trimmed;
    true
}

pub fn toggle_card(board: &mut Board, col_idx: usize, card_idx: usize) -> bool {
    let Some(card) = board
        .columns
        .get_mut(col_idx)
        .and_then(|col| col.cards.get_mut(card_idx))
    else {
        return false;
    };
    card.done = !card.done;
    true
}

pub fn move_card(board: &mut Board, from_col: usize, card_idx: usize, to_col: usize) -> bool {
    if from_col == to_col
        || from_col >= board.columns.len()
        || to_col >= board.columns.len()
        || card_idx >= board.columns[from_col].cards.len()
    {
        return false;
    }

    let Some(mut card) = board.columns[from_col].take_card(card_idx) else {
        return false;
    };
    // A nested task becomes a top-level card in its new column.
    let indent = card.source.len() - card.source.trim_start().len();
    card.source.drain(..indent);
    board.columns[to_col].push_card(card);
    true
}

pub fn add_card(board: &mut Board, col_idx: usize, text: String) -> bool {
    let trimmed = single_line(&text);
    if trimmed.is_empty() {
        return false;
    }
    let Some(col) = board.columns.get_mut(col_idx) else {
        return false;
    };
    col.push_card(Card::new(trimmed, false));
    true
}

pub fn remove_card(board: &mut Board, col_idx: usize, card_idx: usize) -> Option<Card> {
    board.columns.get_mut(col_idx)?.take_card(card_idx)
}

fn opening_fence(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

fn is_closing_fence(trimmed: &str, fence_char: char, fence_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    if count < fence_len {
        return false;
    }
    trimmed[count..].trim().is_empty()
}

fn parse_card_line(trimmed: &str) -> Option<Card> {
    let (done, rest) = if let Some(rest) = trimmed
        .strip_prefix("- [ ] ")
        .or_else(|| trimmed.strip_prefix("* [ ] "))
    {
        (false, rest)
    } else if let Some(rest) = trimmed
        .strip_prefix("- [x] ")
        .or_else(|| trimmed.strip_prefix("- [X] "))
        .or_else(|| trimmed.strip_prefix("* [x] "))
        .or_else(|| trimmed.strip_prefix("* [X] "))
    {
        (true, rest)
    } else {
        return None;
    };

    let text = rest.trim();
    if text.is_empty() {
        return None;
    }

    Some(Card::new(text, done))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_tasks_are_a_column_without_a_heading() {
        let text = "# Trip\nTo pack:\n\n- [ ] hotel\n  - by phone\n- [x] flight\n\nSee you\n";
        assert!(parse_board(text).columns.is_empty());
        let mut board = parse_all_tasks(text);
        assert_eq!((board.columns.len(), board.columns[0].cards.len()), (1, 2));
        assert_eq!(serialize_board(&board), text);
        assert!(add_column(&mut board, "Done".to_string()));
        assert!(move_card(&mut board, 0, 1, 1));
        let moved = "# Trip\nTo pack:\n\n- [ ] hotel\n  - by phone\n\nSee you\n\n## Done\n- [x] flight\n";
        assert_eq!(serialize_board(&board), moved);
        assert!(rename_column(&mut board, 0, "Now".to_string()));
        assert!(serialize_board(&board).contains("To pack:\n\n## Now\n- [ ] hotel\n"));
    }

    #[test]
    fn roundtrips_canonical_board_with_preamble_and_crlf() {
        let canonical = "\
# Sprint Board
Notes before columns.

## Todo
- [ ] Write parser
- [ ] Add tests

## Done
- [x] Lock crates
";
        let board = parse_board(canonical);
        assert_eq!(board.preamble, "# Sprint Board\nNotes before columns.");
        assert_eq!(board.columns.len(), 2);
        assert_eq!(board.columns[0].title, "Todo");
        assert_eq!(
            board.columns[0].cards,
            vec![
                Card::new("Write parser", false),
                Card::new("Add tests", false),
            ]
        );
        assert_eq!(board.columns[1].title, "Done");
        assert_eq!(
            board.columns[1].cards,
            vec![Card::new("Lock crates", true)]
        );
        assert_eq!(serialize_board(&board), canonical);

        let crlf = canonical.replace('\n', "\r\n");
        let crlf_board = parse_board(&crlf);
        assert_eq!(crlf_board, board);
        assert_eq!(serialize_board(&crlf_board), canonical);
    }

    #[test]
    fn reads_uppercase_x_and_asterisk_bullets_and_keeps_them() {
        let input = "\
## Backlog
* [ ] Task A
* [X] Task B
- [X] Task C
  * [x] Indented D
- [ ]    
";
        let board = parse_board(input);
        assert_eq!(
            board.columns[0].cards,
            vec![
                Card::new("Task A", false),
                Card::new("Task B", true),
                Card::new("Task C", true),
                Card::new("Indented D", true),
            ]
        );

        assert_eq!(serialize_board(&board), input);
    }

    #[test]
    fn ignores_fenced_code_blocks_and_non_h2_headings() {
        let input = "\
# Top Title
```md
## Fake Preamble Column
- [ ] Not a card
```
~~~
## Another Fake Column
~~~

## Real Column
Non-task prose line.
### Subheading
# Another H1
```
## Fake Inside Column
- [ ] Still not a card
```
~~~
## Also Fake Inside Column
- [x] Nope
~~~
- [ ] Actual Card
";
        let board = parse_board(input);
        assert_eq!(
            board.preamble,
            "# Top Title\n```md\n## Fake Preamble Column\n- [ ] Not a card\n```\n~~~\n## Another Fake Column\n~~~"
        );
        assert_eq!(board.columns.len(), 1);
        assert_eq!(board.columns[0].title, "Real Column");
        assert_eq!(
            board.columns[0].cards,
            vec![Card::new("Actual Card", false)]
        );
    }

    #[test]
    fn empty_board_and_empty_columns_serialize_cleanly() {
        assert_eq!(parse_board(""), Board::default());
        assert_eq!(serialize_board(&parse_board("")), "");
        assert_eq!(serialize_board(&parse_board("   \n\n\t\n")), "");

        let preamble_only = parse_board("# Title\n\n");
        assert_eq!(preamble_only.preamble, "# Title");
        assert!(preamble_only.columns.is_empty());
        assert_eq!(serialize_board(&preamble_only), "# Title\n\n");

        let mixed = "\
## Empty

## Populated
- [ ] One
";
        let board = parse_board(mixed);
        assert_eq!(board.columns.len(), 2);
        assert!(board.columns[0].cards.is_empty());
        assert_eq!(board.columns[1].cards.len(), 1);
        assert_eq!(serialize_board(&board), mixed);
    }

    #[test]
    fn helpers_enforce_bounds_and_no_drop_on_invalid_move() {
        let mut board = parse_board(
            "\
## Todo
- [ ] First
- [ ] Second

## Done
",
        );

        assert!(toggle_card(&mut board, 0, 0));
        assert!(board.columns[0].cards[0].done);
        assert!(!toggle_card(&mut board, 0, 5));
        assert!(!toggle_card(&mut board, 5, 0));

        assert!(!add_card(&mut board, 0, "   ".to_string()));
        assert!(!add_card(&mut board, 9, "Valid".to_string()));
        assert!(add_card(&mut board, 0, "  Third  ".to_string()));
        assert_eq!(board.columns[0].cards[2].text, "Third");
        assert!(!board.columns[0].cards[2].done);

        // Same column move must fail without altering order.
        let before = board.columns[0].cards.clone();
        assert!(!move_card(&mut board, 0, 0, 0));
        assert_eq!(board.columns[0].cards, before);

        // Invalid destination must fail and NOT drop source card.
        assert!(!move_card(&mut board, 0, 0, 99));
        assert_eq!(board.columns[0].cards, before);

        // Invalid source / card index.
        assert!(!move_card(&mut board, 99, 0, 1));
        assert!(!move_card(&mut board, 0, 99, 1));

        // Valid move.
        assert!(move_card(&mut board, 0, 1, 1));
        assert_eq!(board.columns[0].cards.len(), 2);
        assert_eq!(board.columns[1].cards.len(), 1);
        assert_eq!(board.columns[1].cards[0].text, "Second");

        // Remove valid and out-of-bounds.
        let removed = remove_card(&mut board, 1, 0);
        assert_eq!(
            removed,
            Some(Card::new("Second", false))
        );
        assert_eq!(remove_card(&mut board, 1, 0), None);
        assert_eq!(remove_card(&mut board, 99, 0), None);
    }

    #[test]
    fn priority_parse_cycle_and_set_preserve_tags() {
        assert_eq!(Priority::None.cycle(), Priority::Low);
        assert_eq!(Priority::Low.cycle(), Priority::Med);
        assert_eq!(Priority::Med.cycle(), Priority::High);
        assert_eq!(Priority::High.cycle(), Priority::Urgent);
        assert_eq!(Priority::Urgent.cycle(), Priority::None);

        assert_eq!(Priority::None.label(), "");
        assert_eq!(Priority::Low.label(), "Low");
        assert_eq!(Priority::Med.label(), "Med");
        assert_eq!(Priority::High.label(), "High");
        assert_eq!(Priority::Urgent.label(), "Urgent");

        assert_eq!(Priority::None.token(), None);
        assert_eq!(Priority::Low.token(), Some("!low"));
        assert_eq!(Priority::Med.token(), Some("!med"));
        assert_eq!(Priority::High.token(), Some("!high"));
        assert_eq!(Priority::Urgent.token(), Some("!urgent"));

        assert_eq!(parse_card_priority("Fix bug"), Priority::None);
        assert_eq!(parse_card_priority("Fix !URGENT bug #core"), Priority::Urgent);
        assert_eq!(parse_card_priority("Ship !High"), Priority::High);
        assert_eq!(parse_card_priority("!med refactor"), Priority::Med);
        assert_eq!(parse_card_priority("cleanup !LOW"), Priority::Low);
        assert_eq!(parse_card_priority("not!urgent"), Priority::None);

        assert_eq!(
            card_display_text("Fix  !HIGH  bug #core #ui"),
            "Fix bug #core #ui"
        );
        assert_eq!(card_display_text("!urgent"), "");

        let mut board = parse_board("## Todo\n- [ ] Ship feature #ui !low #rust\n");
        assert!(set_card_priority(&mut board, 0, 0, Priority::Urgent));
        assert_eq!(
            board.columns[0].cards[0].text,
            "Ship feature #ui #rust !urgent"
        );
        assert!(set_card_priority(&mut board, 0, 0, Priority::None));
        assert_eq!(board.columns[0].cards[0].text, "Ship feature #ui #rust");
        assert!(!set_card_priority(&mut board, 5, 0, Priority::High));
        assert!(!set_card_priority(&mut board, 0, 5, Priority::High));
    }

    #[test]
    fn extract_card_tags_skips_numeric_and_sorts() {
        let tags = extract_card_tags("Fix #UI #1984 #backend #ui, #007 #alpha_1 #beta-2 !high");
        assert_eq!(tags, vec!["alpha_1", "backend", "beta-2", "ui"]);
        assert!(extract_card_tags("No tags #123 #").is_empty());
    }

    #[test]
    fn reorder_add_rename_and_edit_helpers_enforce_bounds() {
        let mut board = parse_board(
            "\
## Todo
- [ ] A
- [ ] B
- [ ] C
",
        );

        assert!(!reorder_card(&mut board, 0, 0, -1));
        assert!(!reorder_card(&mut board, 0, 2, 1));
        assert!(!reorder_card(&mut board, 0, 1, 0));
        assert!(!reorder_card(&mut board, 9, 0, 1));
        assert!(!reorder_card(&mut board, 0, 9, -1));

        assert!(reorder_card(&mut board, 0, 0, 1));
        assert_eq!(
            board.columns[0]
                .cards
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            vec!["B", "A", "C"]
        );
        assert!(reorder_card(&mut board, 0, 2, -1));
        assert_eq!(
            board.columns[0]
                .cards
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            vec!["B", "C", "A"]
        );

        assert!(!add_column(&mut board, "   ".to_string()));
        assert!(add_column(&mut board, "  Done  ".to_string()));
        assert_eq!(board.columns.len(), 2);
        assert_eq!(board.columns[1].title, "Done");

        assert!(!rename_column(&mut board, 1, "  ".to_string()));
        assert!(!rename_column(&mut board, 9, "Nope".to_string()));
        assert!(rename_column(&mut board, 1, "  Shipped  ".to_string()));
        assert_eq!(board.columns[1].title, "Shipped");

        assert!(!edit_card_text(&mut board, 0, 0, "  ".to_string()));
        assert!(!edit_card_text(&mut board, 9, 0, "Valid".to_string()));
        assert!(!edit_card_text(&mut board, 0, 9, "Valid".to_string()));
        assert!(edit_card_text(&mut board, 0, 0, "  Updated B  ".to_string()));
        assert_eq!(board.columns[0].cards[0].text, "Updated B");
    }

    const MIXED: &str = "\
---
title: T
---

# Plan
intro

##  Notes
Some prose here.

- plain bullet
  - nested

| a | b |
|---|---|

### Sub
```js
## not a column
- [ ] not a card
```

## Todo
* [X] one
  detail line
  - [ ] nested task

Middle prose.
- [ ] two  


## Done
tail prose
";

    #[test]
    fn unedited_board_is_written_back_exactly() {
        assert_eq!(serialize_board(&parse_board(MIXED)), MIXED);
    }

    #[test]
    fn edits_change_only_their_own_lines() {
        let edit = |f: &dyn Fn(&mut Board) -> bool| {
            let mut board = parse_board(MIXED);
            assert!(f(&mut board));
            serialize_board(&board)
        };

        assert_eq!(edit(&|b| toggle_card(b, 1, 0)), MIXED.replace("* [X] one", "* [ ] one"));
        assert_eq!(
            edit(&|b| edit_card_text(b, 1, 1, "sub".to_string())),
            MIXED.replace("  - [ ] nested task", "  - [ ] sub")
        );
        assert_eq!(
            edit(&|b| rename_column(b, 1, "Next".to_string())),
            MIXED.replace("## Todo", "## Next")
        );
        // Column with only prose: the card goes below it, set off by a blank line.
        assert_eq!(
            edit(&|b| add_card(b, 0, "new".to_string())),
            MIXED.replace("```\n\n## Todo", "```\n\n- [ ] new\n\n## Todo")
        );
        assert_eq!(
            edit(&|b| add_card(b, 1, "new".to_string())),
            MIXED.replace("- [ ] two  \n", "- [ ] two  \n- [ ] new\n")
        );
        assert_eq!(edit(&|b| add_column(b, "Later".to_string())), format!("{MIXED}\n## Later\n"));
        assert_eq!(
            edit(&|b| remove_card(b, 1, 0).is_some()),
            MIXED.replace("* [X] one\n  detail line\n", "")
        );
        // Details move with their card, text between cards stays.
        assert_eq!(
            edit(&|b| move_card(b, 1, 0, 2)),
            MIXED
                .replace("* [X] one\n  detail line\n", "")
                .replace("tail prose\n", "tail prose\n\n* [X] one\n  detail line\n")
        );
        assert_eq!(
            edit(&|b| reorder_card(b, 1, 1, 1)),
            MIXED
                .replace("  - [ ] nested task\n", "- [ ] two  \n")
                .replace("Middle prose.\n- [ ] two  \n", "Middle prose.\n  - [ ] nested task\n")
        );
    }

    #[test]
    fn card_and_column_names_cannot_inject_lines() {
        let mut board = parse_board("## Todo\n");
        assert!(add_card(&mut board, 0, "a\n## Fake\r\n- [ ] b".to_string()));
        assert!(add_column(&mut board, "x\n## y".to_string()));
        assert_eq!(
            serialize_board(&board),
            "## Todo\n- [ ] a ## Fake - [ ] b\n\n## x ## y\n"
        );
    }
}
