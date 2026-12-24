#![cfg_attr(all(target_os = "windows", not(debug_assertions), not(test)), windows_subsystem = "windows")]

use bedrock::{crash, perf, ui};

const BEDROCK_ICON_RGBA: &[u8] = include_bytes!("../assets/bedrock-32.rgba");

fn update(app: &mut ui::App, message: ui::Message) -> iced::Task<ui::Message> {
    let name = perf::variant_name(&message);
    perf::time("update", &name, || ui::update(app, message))
}

fn view(app: &ui::App) -> iced::Element<'_, ui::Message> {
    perf::time("view", "", || ui::view(app))
}

fn main() -> iced::Result {
    crash::watch("bedrock");
    if ui::launch::set_up() {
        return Ok(());
    }
    let start = ui::launch::start();
    if ui::launch::hand_over(&start) {
        return Ok(());
    }
    // A window for one note can be small.
    let size = if start.note.is_some() { iced::Size::new(760.0, 820.0) } else { iced::window::Settings::default().size };
    perf::init();
    let icon = iced::window::icon::from_rgba(BEDROCK_ICON_RGBA.to_vec(), 32, 32).ok();
    iced::application(|| perf::time("boot", "", ui::boot), update, view)
        .title(ui::title)
        .scale_factor(ui::zoom)
        .theme(ui::theme)
        .subscription(ui::subscription)
        .window(iced::window::Settings {
            icon,
            size,
            decorations: false,
            ..Default::default()
        })
        .exit_on_close_request(false)
        .run()
}
