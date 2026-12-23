//! The Tags list of the sidebar: all tags of the vault with their notes counted. A click searches
//! for the tag.

use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

use super::theme::{self, PaletteTokens};
use super::{App, Message};

/// Tags shown at once. The rest is found with the search.
const SHOWN: usize = 300;

/// Tags with the number of their notes, the most used first.
fn counted(app: &App) -> Vec<(&str, usize)> {
    let mut tags: Vec<(&str, usize)> = app.graph.tags.iter().map(|(tag, notes)| (tag.as_str(), notes.len())).filter(|(_, count)| *count > 0).collect();
    tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    tags
}

pub fn view(app: &App, p: PaletteTokens) -> Element<'_, Message> {
    let tags = counted(app);
    let header = row![text("TAGS").size(11).color(p.text_quiet), Space::new().width(Length::Fill), text(tags.len().to_string()).size(11).color(p.text_quiet)].padding([0, 8]);
    let max_chars = super::sidebar_max_chars(app.left_sidebar_width, 0, 40.0);
    let mut list = column![].spacing(2).width(Length::Fill);
    for (tag, count) in tags.iter().take(SHOWN) {
        let label = text(super::truncate_ellipsis(&format!("#{tag}"), max_chars)).size(13).wrapping(text::Wrapping::None).width(Length::Fill);
        let line = row![label, text(count.to_string()).size(11).color(p.text_quiet)].spacing(6).height(Length::Fill).align_y(Alignment::Center);
        list = list.push(
            button(line).width(Length::Fill).height(Length::Fixed(26.0)).padding([0, 8]).style(theme::ghost_button).on_press(Message::SearchChanged(format!("tag:#{tag}"))),
        );
    }
    let hint = if tags.is_empty() {
        Some("Write #tag in a note and it appears here.".to_string())
    } else {
        (tags.len() > SHOWN).then(|| format!("{} more. Search for tag:name to find them.", tags.len() - SHOWN))
    };
    list = list.push(hint.map(|hint| container(text(hint).size(12).color(p.text_quiet)).padding([6, 8])));
    let list = scrollable(list).direction(theme::slim_scrollbar()).style(theme::subtle_scrollable).width(Length::Fill).height(Length::Fill);
    column![header, list].spacing(10).into()
}
