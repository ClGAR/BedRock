use crate::core::Rectangle;

use std::cell::RefCell;
use std::sync::Arc;

/// BedRock addition: a ready-to-show picture in window pixel order (premultiplied BGRA).
#[derive(Debug, Clone)]
pub struct Picture {
    pixels: Arc<PicturePixels>,
    /// The primitive for the last bounds, reused so an unchanged picture causes no damage.
    placed: RefCell<Option<(Rectangle, Arc<[Primitive]>)>>,
}

/// Pixels shared by all primitives of one [`Picture`].
#[derive(Debug)]
pub struct PicturePixels {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: Vec<u32>,
    pub(crate) is_opaque: bool,
}

impl Picture {
    /// Creates a picture. Missing pixels are transparent.
    pub fn new(width: u32, height: u32, mut data: Vec<u32>) -> Self {
        data.resize(width as usize * height as usize, 0);
        // In pieces the processor can take many pixels of at once.
        let is_opaque = data
            .chunks(4096)
            .all(|part| part.iter().fold(u32::MAX, |all, pixel| all & pixel) >> 24 == 0xFF);
        Self {
            pixels: Arc::new(PicturePixels { width, height, data, is_opaque }),
            placed: RefCell::new(None),
        }
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.pixels.width, self.pixels.height)
    }

    pub(crate) fn place(&self, bounds: Rectangle) -> Arc<[Primitive]> {
        let mut placed = self.placed.borrow_mut();
        if let Some((_, primitives)) = placed.as_ref().filter(|(last, _)| *last == bounds) {
            return primitives.clone();
        }
        let primitives: Arc<[Primitive]> = Arc::new([Primitive::Picture {
            pixels: self.pixels.clone(),
            bounds,
        }]);
        *placed = Some((bounds, primitives.clone()));
        primitives
    }
}

#[derive(Debug, Clone)]
pub enum Primitive {
    /// A path filled with some paint.
    Fill {
        /// The path to fill.
        path: tiny_skia::Path,
        /// The paint to use.
        paint: tiny_skia::Paint<'static>,
        /// The fill rule to follow.
        rule: tiny_skia::FillRule,
    },
    /// A path stroked with some paint.
    Stroke {
        /// The path to stroke.
        path: tiny_skia::Path,
        /// The paint to use.
        paint: tiny_skia::Paint<'static>,
        /// The stroke settings.
        stroke: tiny_skia::Stroke,
    },
    /// BedRock addition: a picture that fills `bounds`.
    Picture {
        /// The pixels to show.
        pixels: Arc<PicturePixels>,
        /// Where to show them.
        bounds: Rectangle,
    },
}

impl Primitive {
    /// Returns the visible bounds of the [`Primitive`].
    pub fn visible_bounds(&self) -> Rectangle {
        let bounds = match self {
            Primitive::Picture { bounds, .. } => return *bounds,
            Primitive::Fill { path, .. } => path.bounds(),
            Primitive::Stroke { path, .. } => path.bounds(),
        };

        Rectangle {
            x: bounds.x(),
            y: bounds.y(),
            width: bounds.width(),
            height: bounds.height(),
        }
    }
}
