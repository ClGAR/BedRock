//! Background pictures and note covers.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};
use iced_tiny_skia::Picture;

use super::platform;

pub const COVER_HEIGHT: f32 = 180.0;
/// Part of a cover, from the bottom, that fades into the page.
const COVER_FADE: f32 = 0.55;

/// What a picture should look like, so a change can be noticed.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub finish: Finish,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finish {
    /// Mixed with a color, `dim` percent of it.
    Dimmed { color: Color, dim: u8 },
    /// Fading out toward the bottom.
    Faded,
}

/// A picture that is loaded in the background and replaced when its request changes.
#[derive(Default)]
pub struct Slot {
    wanted: Option<Request>,
    loading: Option<Receiver<Result<Picture, String>>>,
    picture: Option<Picture>,
}

impl Slot {
    pub fn picture(&self) -> Option<&Picture> {
        self.picture.as_ref()
    }

    /// Asks for a picture, or for none. Loading happens on its own thread.
    pub fn request(&mut self, wanted: Option<Request>) {
        if self.wanted == wanted {
            return;
        }
        let is_same_file = matches!(
            (&self.wanted, &wanted),
            (Some(old), Some(new)) if old.path == new.path
        );
        if !is_same_file {
            self.picture = None;
        }
        self.loading = wanted.clone().and_then(|request| {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("picture".to_string())
                .spawn(move || {
                    // Nobody listens anymore if a newer request replaced this one.
                    let _ = tx.send(load(&request));
                })
                .ok()
                .map(|_| rx)
        });
        self.wanted = wanted;
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    /// Takes over a finished picture. Returns the reason if loading failed.
    pub fn poll(&mut self) -> Option<String> {
        let result = self.loading.as_ref()?.try_recv().ok()?;
        self.loading = None;
        match result {
            Ok(picture) => {
                self.picture = Some(picture);
                None
            }
            Err(reason) => {
                self.picture = None;
                Some(reason)
            }
        }
    }
}

fn load(request: &Request) -> Result<Picture, String> {
    let mut pixels = platform::load_picture(&request.path, request.width, request.height)?;
    match request.finish {
        Finish::Dimmed { color, dim } => dim_pixels(&mut pixels.data, color, dim),
        Finish::Faded => fade_pixels(&mut pixels.data, pixels.width as usize),
    }
    Ok(Picture::new(pixels.width, pixels.height, pixels.data))
}

fn channels(pixel: u32) -> [u32; 4] {
    [pixel >> 24, (pixel >> 16) & 0xFF, (pixel >> 8) & 0xFF, pixel & 0xFF]
}

fn pack([a, r, g, b]: [u32; 4]) -> u32 {
    a << 24 | r << 16 | g << 8 | b
}

fn dim_pixels(data: &mut [u32], color: Color, dim: u8) {
    let dim = u32::from(dim.min(100));
    let [r, g, b, _] = color.into_rgba8().map(u32::from);
    for pixel in data {
        let [a, pr, pg, pb] = channels(*pixel);
        // See-through parts show the color too, so the result is always solid.
        let mix = |p: u32, c: u32| ((p + c * (255 - a) / 255) * (100 - dim) + c * dim) / 100;
        *pixel = pack([255, mix(pr, r).min(255), mix(pg, g).min(255), mix(pb, b).min(255)]);
    }
}

fn fade_pixels(data: &mut [u32], width: usize) {
    let rows = data.len() / width.max(1);
    for (y, row) in data.chunks_mut(width.max(1)).enumerate() {
        let from_bottom = 1.0 - (y as f32 + 1.0) / rows.max(1) as f32;
        let shown = (from_bottom / COVER_FADE).min(1.0);
        // Ease in, so the edge of the fade is not visible.
        let shown = (shown * shown * (3.0 - 2.0 * shown) * 256.0) as u32;
        for pixel in row {
            *pixel = pack(channels(*pixel).map(|c| c * shown / 256));
        }
    }
}

/// The picture file a note's `cover` property points to.
pub fn cover_path(vault_root: &Path, note: &Path, value: &str) -> Option<PathBuf> {
    let name = value
        .trim()
        .trim_matches(['"', '\''])
        .trim_start_matches("![[")
        .trim_start_matches("[[")
        .trim_end_matches("]]")
        .trim();
    if name.is_empty() || name.contains("://") || super::links::is_on_network(name) {
        return None;
    }
    let typed = PathBuf::from(name);
    let candidates = [
        vault_root.join(&typed),
        note.parent().unwrap_or(vault_root).join(&typed),
        vault_root.join("attachments").join(&typed),
    ];
    candidates
        .into_iter()
        .find(|path| platform::is_picture(path) && path.is_file())
}

/// Draws a picture behind `content`, or alone as a fixed-height banner.
pub struct PictureView<'a, Message> {
    picture: &'a Picture,
    content: Option<Element<'a, Message>>,
}

pub fn behind<'a, Message: 'a>(
    picture: &'a Picture,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(PictureView {
        picture,
        content: Some(content.into()),
    })
}

pub fn banner<'a, Message: 'a>(picture: &'a Picture) -> Element<'a, Message> {
    Element::new(PictureView {
        picture,
        content: None,
    })
}

impl<Message> Widget<Message, Theme, Renderer> for PictureView<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(self.content.as_slice());
    }

    fn size(&self) -> Size<Length> {
        match &self.content {
            Some(content) => content.as_widget().size(),
            None => Size::new(Length::Fill, Length::Fixed(COVER_HEIGHT)),
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        match &mut self.content {
            Some(content) => {
                let child = content
                    .as_widget_mut()
                    .layout(&mut tree.children[0], renderer, limits);
                layout::Node::with_children(child.size(), vec![child])
            }
            None => layout::atomic(limits, Length::Fill, Length::Fixed(COVER_HEIGHT)),
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let (Some(content), Some(child)) = (&mut self.content, layout.children().next()) {
            content
                .as_widget_mut()
                .operate(&mut tree.children[0], child, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let (Some(content), Some(child)) = (&mut self.content, layout.children().next()) {
            content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        match (&self.content, layout.children().next()) {
            (Some(content), Some(child)) => content.as_widget().mouse_interaction(
                &tree.children[0],
                child,
                cursor,
                viewport,
                renderer,
            ),
            _ => mouse::Interaction::None,
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        renderer.draw_picture(self.picture, layout.bounds());
        if let (Some(content), Some(child)) = (&self.content, layout.children().next()) {
            // A layer draws its boxes before its pictures, so the content needs its own.
            renderer.with_layer(layout.bounds(), |renderer| {
                content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    child,
                    cursor,
                    viewport,
                );
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let content = self.content.as_mut()?;
        content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next()?,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimming_mixes_with_the_theme_color() {
        let mut data = vec![0xFFFF_FFFF, 0x0000_0000];
        dim_pixels(&mut data, Color::BLACK, 80);
        assert_eq!(data[0], 0xFF33_3333);
        assert_eq!(data[1], 0xFF00_0000);
        let mut data = vec![0xFF12_3456];
        dim_pixels(&mut data, Color::WHITE, 100);
        assert_eq!(data[0], 0xFFFF_FFFF);
    }

    #[test]
    fn covers_fade_out_at_the_bottom_only() {
        let mut data = vec![0xFFFF_FFFF; 2 * 100];
        fade_pixels(&mut data, 2);
        assert_eq!(data[0], 0xFFFF_FFFF);
        assert_eq!(data[199], 0);
        assert!(data[2 * 75] >> 24 < 0xFF);
    }

    #[test]
    fn cover_paths_resolve_inside_the_vault() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("attachments")).expect("dir");
        std::fs::create_dir_all(root.join("sub")).expect("dir");
        for file in ["attachments/a.png", "sub/b.jpg", "c.txt"] {
            std::fs::write(root.join(file), "x").expect("file");
        }
        let note = root.join("sub").join("Note.md");
        let find = |value| cover_path(root, &note, value);
        assert_eq!(find("[[a.png]]"), Some(root.join("attachments").join("a.png")));
        assert!(find("attachments/a.png").is_some());
        assert!(find("b.jpg").is_some());
        // Another name of this computer, so the test needs no server.
        let shared = format!(r"\\localhost\{}", root.join("attachments").join("a.png").display().to_string().replacen(':', "$", 1));
        for bad in ["", "c.txt", "gone.png", "https://x.y/a.png", &shared, &shared.replace('\\', "/")] {
            assert_eq!(find(bad), None, "{bad}");
        }
    }
}
