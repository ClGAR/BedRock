//! Pictures in the open note. They are loaded on a worker thread when they come near the
//! screen and dropped when they leave it, so a note full of pictures needs little memory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Tree, Widget};
use iced::futures::channel::oneshot;
use iced::widget::{Space, container, sensor, text};
use iced::{Element, Length, Rectangle, Renderer, Size, Task, Theme, mouse};
use iced_tiny_skia::Picture;

use super::links::{self, PictureRef};
use super::{Message, platform, theme};

/// Tallest picture in a note. It must fit in [`NEAR`], or its middle would count as hidden.
const MAX_HEIGHT: f32 = 900.0;
/// Pictures this far outside the visible part are kept ready.
const NEAR: f32 = 600.0;

/// A picture on its way from the worker thread.
#[derive(Debug, Clone)]
pub struct Loaded {
    picture: Picture,
    /// Size of the file in pixels.
    source: (u32, u32),
    /// Size in the note.
    size: Size,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// Came near the screen or got another width to fill.
    Shown(PictureRef, Size),
    Hidden(PictureRef),
    Loaded(PictureRef, u64, Result<Box<Loaded>, String>),
}

#[derive(Default)]
struct Entry {
    picture: Option<Picture>,
    source: Option<(u32, u32)>,
    /// Kept after the picture is dropped, so the text around it does not jump.
    size: Option<Size>,
    problem: Option<String>,
    /// The load this entry waits for; answers to older ones are ignored.
    ticket: u64,
}

#[derive(Default)]
pub struct Gallery {
    note: Option<PathBuf>,
    entries: HashMap<PictureRef, Entry>,
    last_ticket: u64,
}

/// Size of a picture in the note: as asked for, but never wider than the text or too tall.
fn fit(source: (u32, u32), asked: Option<(u32, Option<u32>)>, available: f32) -> Size {
    let (width, height) = (source.0.max(1) as f32, source.1.max(1) as f32);
    let (width, height) = match asked {
        Some((w, Some(h))) => (w as f32, h as f32),
        Some((w, None)) => (w as f32, height * w as f32 / width),
        None => (width, height),
    };
    let shrink = (available.max(16.0) / width).min(MAX_HEIGHT / height).min(1.0);
    Size::new((width * shrink).max(1.0), (height * shrink).max(1.0))
}

/// Pixels on the screen for a size in the note.
fn on_screen(size: Size, pixel_scale: f32) -> (u32, u32) {
    let pixels = |length: f32| (length * pixel_scale).round().max(1.0) as u32;
    (pixels(size.width), pixels(size.height))
}

impl Gallery {
    /// Forgets all pictures when another note is open.
    pub fn follow(&mut self, note: Option<&Path>) {
        if self.note.as_deref() != note {
            self.note = note.map(Path::to_path_buf);
            self.entries.clear();
        }
    }

    pub fn update(&mut self, event: Event, vault_root: &Path, pixel_scale: f32) -> Task<Message> {
        match event {
            Event::Shown(wanted, area) => {
                let Some(note) = self.note.clone() else {
                    return Task::none();
                };
                let entry = self.entries.entry(wanted.clone()).or_default();
                let target = entry
                    .source
                    .map(|source| on_screen(fit(source, wanted.size, area.width), pixel_scale));
                if entry.picture.as_ref().is_some_and(|p| Some(p.size()) == target)
                    || entry.problem.is_some()
                {
                    return Task::none();
                }
                self.last_ticket += 1;
                let ticket = self.last_ticket;
                entry.ticket = ticket;
                let (tx, rx) = oneshot::channel();
                let (root, asked) = (vault_root.to_path_buf(), wanted.clone());
                let worker = std::thread::Builder::new().name("picture".to_string());
                let started = worker.spawn(move || {
                    // Nobody listens anymore if the app is closing.
                    let _ = tx.send(load(&root, &note, &asked, area.width, pixel_scale));
                });
                if let Err(err) = started {
                    entry.problem = Some(err.to_string());
                    return Task::none();
                }
                Task::perform(rx, move |answer| {
                    let result = answer.unwrap_or_else(|_| Err("could not be opened".to_string()));
                    Message::Gallery(Event::Loaded(wanted.clone(), ticket, result))
                })
            }
            Event::Hidden(wanted) => {
                if let Some(entry) = self.entries.get_mut(&wanted) {
                    entry.picture = None;
                    entry.ticket = 0;
                }
                Task::none()
            }
            Event::Loaded(wanted, ticket, result) => {
                if let Some(entry) = self.entries.get_mut(&wanted).filter(|e| e.ticket == ticket) {
                    match result {
                        Ok(loaded) => {
                            entry.source = Some(loaded.source);
                            entry.size = Some(loaded.size);
                            entry.picture = Some(loaded.picture);
                        }
                        Err(problem) => entry.problem = Some(problem),
                    }
                }
                Task::none()
            }
        }
    }

    /// The picture, or its name while it is not there.
    pub fn view<'a>(&'a self, wanted: PictureRef, p: theme::PaletteTokens) -> Element<'a, Message> {
        let entry = self.entries.get(&wanted);
        let note = |content: String| text(content).size(12).color(p.text_quiet);
        let content: Element<'a, Message> = match entry {
            Some(Entry { problem: Some(problem), .. }) => {
                note(format!("{}: {problem}", wanted.label)).into()
            }
            Some(Entry { picture: Some(picture), size: Some(size), .. }) => {
                Element::new(Still { picture, size: *size })
            }
            Some(Entry { size: Some(size), .. }) => {
                Space::new().width(size.width).height(size.height).into()
            }
            _ => note(wanted.label.clone()).into(),
        };
        let (shown, resized) = (wanted.clone(), wanted.clone());
        sensor(container(content).width(Length::Fill).padding([4, 0]))
            .key((self.note.clone(), wanted.clone()))
            .anticipate(NEAR)
            .on_show(move |area| Message::Gallery(Event::Shown(shown.clone(), area)))
            .on_resize(move |area| Message::Gallery(Event::Shown(resized.clone(), area)))
            .on_hide(Message::Gallery(Event::Hidden(wanted)))
            .into()
    }
}

fn load(
    vault_root: &Path,
    note: &Path,
    wanted: &PictureRef,
    available: f32,
    pixel_scale: f32,
) -> Result<Box<Loaded>, String> {
    let path = links::find_picture(vault_root, note, &wanted.target).ok_or("not found in this vault")?;
    if !platform::is_picture(&path) {
        return Err("this type of picture is not supported yet".to_string());
    }
    let (mut source, mut size) = ((0, 0), Size::ZERO);
    let pixels = platform::load_picture_sized(&path, |found| {
        source = found;
        size = fit(found, wanted.size, available);
        on_screen(size, pixel_scale)
    })
    .map_err(|_| "could not be opened".to_string())?;
    let picture = Picture::new(pixels.width, pixels.height, pixels.data);
    Ok(Box::new(Loaded { picture, source, size }))
}

/// Draws a picture at its size.
struct Still<'a> {
    picture: &'a Picture,
    size: Size,
}

impl<Message> Widget<Message, Theme, Renderer> for Still<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size.width), Length::Fixed(self.size.height))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        // Narrower than expected until the picture is loaded again for the new width.
        let shrink = (limits.max().width / self.size.width).min(1.0);
        layout::Node::new(Size::new(self.size.width * shrink, self.size.height * shrink))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        renderer.draw_picture(self.picture, layout.bounds());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted() -> PictureRef {
        PictureRef { target: "a.png".into(), label: "a.png".into(), size: None }
    }

    fn loaded(width: u32) -> Result<Box<Loaded>, String> {
        let picture = Picture::new(width, 10, vec![0; width as usize * 10]);
        let size = Size::new(width as f32, 10.0);
        Ok(Box::new(Loaded { picture, source: (width, 10), size }))
    }

    #[test]
    fn pictures_fit_the_text_and_keep_their_form() {
        assert_eq!(fit((400, 200), None, 700.0), Size::new(400.0, 200.0));
        assert_eq!(fit((1400, 700), None, 700.0), Size::new(700.0, 350.0));
        assert_eq!(fit((400, 200), Some((100, None)), 700.0), Size::new(100.0, 50.0));
        assert_eq!(fit((400, 200), Some((100, Some(80))), 700.0), Size::new(100.0, 80.0));
        assert_eq!(fit((400, 200), Some((1400, None)), 700.0), Size::new(700.0, 350.0));
        assert_eq!(fit((100, 9000), None, 700.0).height, MAX_HEIGHT);
        assert_eq!(on_screen(Size::new(100.0, 50.4), 1.25), (125, 63));
    }

    #[test]
    fn pictures_are_dropped_off_screen_and_old_answers_are_ignored() {
        let mut gallery = Gallery::default();
        gallery.follow(Some(Path::new("v/N.md")));
        let mut send = |event| drop(gallery.update(event, Path::new("v"), 1.0));
        let area = Size::new(300.0, 20.0);
        send(Event::Shown(wanted(), area));
        send(Event::Loaded(wanted(), 1, loaded(30)));
        // Hidden while a second load is on its way.
        send(Event::Shown(wanted(), Size::new(10.0, 20.0)));
        send(Event::Hidden(wanted()));
        send(Event::Loaded(wanted(), 2, loaded(10)));
        let entry = &gallery.entries[&wanted()];
        assert!(entry.picture.is_none());
        assert_eq!(entry.size, Some(Size::new(30.0, 10.0)), "the space stays");

        gallery.follow(Some(Path::new("v/N.md")));
        assert_eq!(gallery.entries.len(), 1);
        gallery.follow(Some(Path::new("v/Other.md")));
        assert!(gallery.entries.is_empty());
    }

    #[test]
    fn a_picture_of_the_right_size_is_not_loaded_again() {
        let mut gallery = Gallery::default();
        gallery.follow(Some(Path::new("v/N.md")));
        let area = Size::new(300.0, 20.0);
        for event in [
            Event::Shown(wanted(), area),
            Event::Loaded(wanted(), 1, loaded(30)),
            Event::Shown(wanted(), Size::new(200.0, 10.0)),
        ] {
            drop(gallery.update(event, Path::new("v"), 1.0));
        }
        assert_eq!(gallery.last_ticket, 1);
    }

    #[test]
    fn missing_pictures_say_so() {
        let dir = tempfile::tempdir().expect("tempdir");
        let note = dir.path().join("N.md");
        let reason = load(dir.path(), &note, &wanted(), 100.0, 1.0).expect_err("missing");
        assert_eq!(reason, "not found in this vault");
        std::fs::write(dir.path().join("a.png"), "no picture").expect("file");
        let reason = load(dir.path(), &note, &wanted(), 100.0, 1.0).expect_err("broken");
        assert_eq!(reason, "could not be opened");
    }
}
