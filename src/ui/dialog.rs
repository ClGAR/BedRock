//! A card in the middle of the window, for the small questions of other modules.

use iced::widget::{Space, container, mouse_area, opaque, stack};
use iced::{Element, Length};

use super::{Message, theme};

/// `close` is sent by a click beside the card.
pub fn view<'a>(content: impl Into<Element<'a, Message>>, width: f32, close: Message) -> Element<'a, Message> {
    let card = container(content).padding(18).max_width(width).max_height(620.0).style(theme::floating_popover_container);
    let backdrop = container(Space::new().width(Length::Fill).height(Length::Fill)).style(theme::modal_backdrop_container);
    let placed = container(mouse_area(card).on_press(Message::Noop)).center_x(Length::Fill).center_y(Length::Fill).padding(24);
    stack![opaque(mouse_area(backdrop).on_press(close)), placed].into()
}
