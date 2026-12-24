//! Small software renderer for light on a dark (or paper) background.
//!
//! Everything adds up like real light and is only turned into colors at the end, so bright
//! places glow instead of becoming flat dots. The picture is made in rows of bands on a few
//! threads, which keeps the memory for the light values small.

use std::sync::OnceLock;

/// Red, green, blue; `1.0` is about as bright as the screen gets.
pub type Rgb = [f32; 3];

/// Rows per band. Each thread only holds the light of one band at a time, and a small band
/// stays in the fast memory of the processor.
const BAND: usize = 16;
/// The haze is this much smaller than the picture and smoothed when shown.
pub const HAZE_SCALE: usize = 4;
const THREADS: usize = 6;
const NOISE_SIZE: usize = 256;

/// A soft point of light, stretched from where it was to where it is.
#[derive(Debug, Clone, Copy)]
pub struct Star {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Size of the soft edge in pixels.
    pub sigma: f32,
    pub light: Rgb,
}

/// A lit sphere.
#[derive(Debug, Clone, Copy)]
pub struct Ball {
    pub at: [f32; 2],
    pub radius: f32,
    pub color: Rgb,
    /// Direction to the light: right, down, toward the viewer.
    pub toward_light: [f32; 3],
    /// How open the planet's rings appear, from `0.0` (no rings) to `1.0` (seen from above).
    pub ring: f32,
}

/// What a note looks like in the graphs that show notes as things instead of lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteShape {
    #[default]
    Cube,
    Circle,
    Gem,
    Heart,
    Star,
}

impl NoteShape {
    pub const ALL: [NoteShape; 5] = [NoteShape::Cube, NoteShape::Circle, NoteShape::Gem, NoteShape::Heart, NoteShape::Star];

    pub fn id(self) -> &'static str {
        match self {
            NoteShape::Cube => "cube",
            NoteShape::Circle => "circle",
            NoteShape::Gem => "gem",
            NoteShape::Heart => "heart",
            NoteShape::Star => "star",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|shape| shape.id() == id).unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            NoteShape::Cube => "Cubes",
            NoteShape::Circle => "Circles",
            NoteShape::Gem => "Gems",
            NoteShape::Heart => "Hearts",
            NoteShape::Star => "Stars",
        }
    }

    /// How far it reaches compared to the circle. Corners need room to be seen.
    pub fn reach(self) -> f32 {
        match self {
            NoteShape::Circle => 1.0,
            NoteShape::Cube => 1.28,
            NoteShape::Gem => 1.45,
            NoteShape::Heart => 1.40,
            NoteShape::Star => 1.55,
        }
    }

    /// Where the light of small notes comes from: right, down, toward the viewer.
    fn light(self) -> [f32; 3] {
        match self {
            // Light top, darker left side, as on the BedRock block.
            NoteShape::Cube => [0.226, -0.441, 1.11],
            _ => [-0.42, -0.55, 0.72],
        }
    }

    /// The surface at a place, where `1.0` is the reach and `radius` its size in pixels.
    fn surface(self, x: f32, y: f32, radius: f32) -> Surface {
        const SLOPE: f32 = 0.577_350_3;
        let side = x.abs();
        let cover = |distance: f32| (0.5 - distance * radius).clamp(0.0, 1.0);
        // The outline is lit, so the shape is seen in the dark.
        let outline = |distance: f32| (1.0 + (distance * radius + 0.9).min(0.0)).max(0.0);
        let round = |distance: f32| Surface { cover: cover(distance), normal: [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()], edge: outline(distance), skin: [x, y] };
        match self {
            NoteShape::Circle => round(x.hypot(y) - 1.0),
            NoteShape::Cube => {
                let half = 0.866_025_4;
                let distance = side.max(side * 0.5 + y.abs() * half) - half;
                // Three faces that meet in the middle.
                let below = (y + side * SLOPE) * half;
                let (top, right) = (cover(below), cover(-x));
                let across = (right * 2.0 - 1.0) * 0.707;
                let normal = [across * (1.0 - top), 0.408 - 1.224 * top, SLOPE];
                let is_large = ((radius - 4.0) * 0.5).clamp(0.0, 1.0);
                let edge = (1.0 - below.abs() * radius).max(0.0) * is_large;
                let skin = if below < 0.0 {
                    [(x + y * 1.7) * 0.6, (y * 1.7 - x) * 0.6]
                } else {
                    [x + 4.0 * x.signum(), y + side * SLOPE]
                };
                Surface { cover: cover(distance), normal, edge, skin }
            }
            NoteShape::Gem => {
                let distance = (side / 0.74 + y.abs() - 1.0) * 0.595;
                let (right, down) = (cover(-x) * 2.0 - 1.0, cover(-y - 0.18 + side * 0.24) * 2.0 - 1.0);
                Surface { cover: cover(distance), normal: [right * 0.5, down * 0.5, 0.707], edge: outline(distance), skin: [x + right * 2.0, y + down * 2.0] }
            }
            NoteShape::Heart => {
                let scale = 0.60;
                let (px, py) = (side * scale, 0.56 - y * scale);
                let distance = if px + py > 1.0 {
                    (px - 0.25).hypot(py - 0.75) - 0.353_553_4
                } else {
                    let along = 0.5 * (px + py).max(0.0);
                    px.hypot(py - 1.0).min((px - along).hypot(py - along)) * (px - py).signum()
                };
                round(distance / scale)
            }
            NoteShape::Star => {
                // Folded until only one half of one point is left.
                let (k1, k2) = ([0.809_017, -0.587_785_25], [-0.809_017, -0.587_785_25]);
                let (mut px, mut py) = (side, -y);
                for k in [k1, k2] {
                    let over = 2.0 * (k[0] * px + k[1] * py).max(0.0);
                    px -= over * k[0];
                    py -= over * k[1];
                }
                let (px, py) = (px.abs(), py - 0.96);
                let (ax, ay) = (0.52 * 0.587_785_25, 0.52 * 0.809_017 - 1.0);
                let along = ((px * ax + py * ay) / (ax * ax + ay * ay)).clamp(0.0, 1.0);
                let distance = (px - ax * along).hypot(py - ay * along) * (py * ax - px * ay).signum();
                round(distance - 0.04)
            }
        }
    }
}

/// A point on a note.
struct Surface {
    cover: f32,
    /// Right, down, toward the viewer.
    normal: [f32; 3],
    /// How close it is to a lit edge.
    edge: f32,
    /// Place on the marble.
    skin: [f32; 2],
}

/// A small thing that stands for a note.
#[derive(Debug, Clone, Copy)]
pub struct Bead {
    pub at: [f32; 2],
    pub radius: f32,
    pub color: Rgb,
    /// Too small for a shape: one square dot of stone.
    pub is_grain: bool,
}

/// A clear globe, of which mostly the edge is seen.
#[derive(Debug, Clone, Copy)]
pub struct Globe {
    pub at: [f32; 2],
    pub radius: f32,
    pub color: Rgb,
}

/// A glowing sphere with a moving surface.
#[derive(Debug, Clone, Copy)]
pub struct Sun {
    pub at: [f32; 2],
    pub radius: f32,
    pub color: Rgb,
    pub time: f32,
}

/// Low-resolution light, plus how much of it a dark object hides.
#[derive(Default)]
pub struct Haze {
    pub width: usize,
    pub height: usize,
    pub light: Vec<[f32; 4]>,
}

/// Light with its own size, placed in the picture. The fourth channel hides what is behind.
#[derive(Default)]
pub struct Plate {
    pub left: f32,
    pub top: f32,
    /// Picture pixels per plate pixel.
    pub scale: f32,
    pub width: usize,
    pub height: usize,
    pub light: Vec<[f32; 4]>,
}

/// Everything in one picture.
#[derive(Default)]
pub struct Scene {
    pub width: usize,
    pub height: usize,
    pub stars: Vec<Star>,
    pub balls: Vec<Ball>,
    /// The last ones are in front.
    pub beads: Vec<Bead>,
    pub globes: Vec<Globe>,
    pub sun: Option<Sun>,
    pub haze: Haze,
    pub plate: Plate,
    /// What `beads` look like.
    pub shape: NoteShape,
    pub background: Rgb,
    /// Light theme: light becomes ink.
    pub is_paper: bool,
}

/// Repeatable value in `0.0..1.0` for a grid point.
pub fn hash(x: i32, y: i32, salt: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B9) ^ (y as u32).wrapping_mul(0x85EB_CA6B);
    h = (h ^ salt.wrapping_mul(0xC2B2_AE35)).wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    (h >> 8) as f32 / (1 << 24) as f32
}

/// `e` to the power of `x`, for `x` up to `0.0`. Much faster and close enough for light.
fn fast_exp(x: f32) -> f32 {
    // Below -16 the power would grow again.
    let t = (1.0 + x * (1.0 / 16.0)).max(0.0);
    let t = t * t;
    let t = t * t;
    let t = t * t;
    t * t
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Cloudy noise in `0.0..1.0` that repeats every `1.0` in both directions.
pub fn clouds(x: f32, y: f32) -> f32 {
    static TILE: OnceLock<Vec<f32>> = OnceLock::new();
    let tile = TILE.get_or_init(|| {
        let mut tile = Vec::with_capacity(NOISE_SIZE * NOISE_SIZE);
        for py in 0..NOISE_SIZE {
            for px in 0..NOISE_SIZE {
                let (mut sum, mut weight, mut cells) = (0.0, 0.5, 4);
                for octave in 0..6 {
                    let fx = px as f32 / NOISE_SIZE as f32 * cells as f32;
                    let fy = py as f32 / NOISE_SIZE as f32 * cells as f32;
                    let (ix, iy) = (fx as i32, fy as i32);
                    let (tx, ty) = (smooth(fx.fract()), smooth(fy.fract()));
                    let at = |dx, dy| hash((ix + dx) % cells, (iy + dy) % cells, octave);
                    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * tx;
                    let bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * tx;
                    sum += (top + (bottom - top) * ty) * weight;
                    weight *= 0.5;
                    cells *= 2;
                }
                tile.push(sum);
            }
        }
        tile
    });
    let size = NOISE_SIZE as f32;
    let (fx, fy) = (x.rem_euclid(1.0) * size, y.rem_euclid(1.0) * size);
    let (ix, iy) = (fx as usize % NOISE_SIZE, fy as usize % NOISE_SIZE);
    let (tx, ty) = (fx.fract(), fy.fract());
    let (jx, jy) = ((ix + 1) % NOISE_SIZE, (iy + 1) % NOISE_SIZE);
    let top = tile[iy * NOISE_SIZE + ix] * (1.0 - tx) + tile[iy * NOISE_SIZE + jx] * tx;
    let bottom = tile[jy * NOISE_SIZE + ix] * (1.0 - tx) + tile[jy * NOISE_SIZE + jx] * tx;
    top * (1.0 - ty) + bottom * ty
}

impl Haze {
    /// Empties the haze and fits it to a picture.
    pub fn reset(&mut self, width: usize, height: usize) {
        self.width = width.div_ceil(HAZE_SCALE) + 1;
        self.height = height.div_ceil(HAZE_SCALE) + 1;
        self.light.clear();
        self.light.resize(self.width * self.height, [0.0; 4]);
    }

    /// Adds a wide soft light. Position and size are in picture pixels.
    pub fn add(&mut self, at: [f32; 2], sigma: f32, light: Rgb) {
        let scale = HAZE_SCALE as f32;
        let at = [at[0] / scale, at[1] / scale];
        add_spot(&mut self.light, self.width, 0..self.height, at, sigma / scale, light);
    }
}

impl Haze {
    /// Writes one row of the picture. `row` is a buffer as wide as the haze.
    fn fill_row(&self, y: f32, row: &mut [[f32; 4]], line: &mut [[f32; 4]]) {
        let at = (y / HAZE_SCALE as f32 - 0.5).clamp(0.0, self.height as f32 - 1.001);
        let (above, down) = (at as usize * self.width, at.fract());
        let upper = &self.light[above..above + self.width];
        let lower = &self.light[above + self.width..above + self.width * 2];
        for (out, (a, b)) in row.iter_mut().zip(upper.iter().zip(lower)) {
            *out = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * down);
        }
        // The first pixels lie left of the middle of the first cell.
        const FIRST: usize = HAZE_SCALE / 2;
        let (start, rest) = line.split_at_mut(FIRST.min(line.len()));
        start.fill(row[0]);
        for (pixels, cells) in rest.chunks_mut(HAZE_SCALE).zip(row.windows(2)) {
            let (a, b) = (cells[0], cells[1]);
            if a == [0.0; 4] && b == [0.0; 4] {
                pixels.fill([0.0; 4]);
                continue;
            }
            let step: [f32; 4] = std::array::from_fn(|i| (b[i] - a[i]) / HAZE_SCALE as f32);
            for (number, pixel) in pixels.iter_mut().enumerate() {
                let right = number as f32 + 0.5;
                *pixel = std::array::from_fn(|i| a[i] + step[i] * right);
            }
        }
    }
}

/// Adds a soft round spot to the rows `rows` of a light buffer.
fn add_spot(
    buffer: &mut [[f32; 4]],
    width: usize,
    rows: std::ops::Range<usize>,
    at: [f32; 2],
    sigma: f32,
    light: Rgb,
) {
    const SMALL: usize = 48;
    /// What is left of the light at the cut-off. Taken away, so no edge shows there.
    const REST: f32 = 0.026;
    // Only pixels whose middle is within reach. Most lights are tiny, so every one counts.
    let reach = sigma * 2.7;
    let (x0, x1) = ((at[0] - reach - 0.5).ceil(), (at[0] + reach - 0.5).floor());
    let (y0, y1) = ((at[1] - reach - 0.5).ceil(), (at[1] + reach - 0.5).floor());
    if x1 < 0.0 || x0 >= width as f32 || y1 < rows.start as f32 || y0 >= rows.end as f32 {
        return;
    }
    let (x0, x1) = (x0.max(0.0) as usize, (x1 as usize + 1).min(width));
    let (y0, y1) = ((y0.max(rows.start as f32)) as usize, (y1 as usize + 1).min(rows.end));
    let falloff = -0.5 / (sigma * sigma);
    let count = x1.saturating_sub(x0);
    let (mut few, mut many) = ([0.0_f32; SMALL], Vec::new());
    let across = if count <= SMALL {
        &mut few[..count]
    } else {
        many.resize(count, 0.0);
        &mut many[..]
    };
    for (i, weight) in across.iter_mut().enumerate() {
        let dx = (x0 + i) as f32 + 0.5 - at[0];
        *weight = (fast_exp(dx * dx * falloff) - REST).max(0.0);
    }
    let light = [light[0], light[1], light[2], 0.0];
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - at[1];
        let down = (fast_exp(dy * dy * falloff) - REST).max(0.0);
        let start = (y - rows.start) * width + x0;
        let line = &mut buffer[start..start + count];
        for (pixel, weight) in line.iter_mut().zip(across.iter()) {
            let w = weight * down;
            // All four at once is one step for the processor.
            *pixel = std::array::from_fn(|i| pixel[i] + light[i] * w);
        }
    }
}

fn add_star(buffer: &mut [[f32; 4]], width: usize, rows: std::ops::Range<usize>, star: &Star) {
    // Smaller than this a star would flicker as it moves from pixel to pixel.
    let sigma = star.sigma.max(0.5);
    let reach = sigma * 2.7 + 1.0;
    let (top, bottom) = (star.from[1].min(star.to[1]), star.from[1].max(star.to[1]));
    if bottom + reach < rows.start as f32 || top - reach > rows.end as f32 {
        return;
    }
    let (dx, dy) = (star.to[0] - star.from[0], star.to[1] - star.from[1]);
    let length = dx.hypot(dy);
    // Spots two sigmas apart still look like one even line.
    let steps = (length / (sigma * 2.0)).ceil().clamp(1.0, 40.0);
    // The same light spread over the streak, but never so thin that fast stars vanish.
    let share = (1.0 / steps).max(0.05 + 0.25 / steps);
    let light = star.light.map(|c| c * share);
    for step in 0..steps as usize {
        let t = (step as f32 + 1.0) / steps;
        let at = [star.from[0] + dx * t, star.from[1] + dy * t];
        add_spot(buffer, width, rows.clone(), at, sigma, light);
    }
}

/// Smoothly reads a light buffer between its pixels.
fn sample(light: &[[f32; 4]], width: usize, height: usize, x: f32, y: f32) -> [f32; 4] {
    let x = x.clamp(0.0, width as f32 - 1.001);
    let y = y.clamp(0.0, height as f32 - 1.001);
    let (ix, iy) = (x as usize, y as usize);
    let (tx, ty) = (x - ix as f32, y - iy as f32);
    let row = iy * width + ix;
    let (a, b) = (light[row], light[row + 1]);
    let (c, d) = (light[row + width], light[row + width + 1]);
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * tx;
        let bottom = c[i] + (d[i] - c[i]) * tx;
        top + (bottom - top) * ty
    })
}

impl Scene {
    /// Which stars light which band, so no band looks at all of them.
    fn stars_by_band(&self) -> Vec<Vec<u32>> {
        /// Less light than this changes no pixel.
        const UNSEEN: f32 = 0.0012;
        let mut bands = vec![Vec::new(); self.height.div_ceil(BAND)];
        for (number, star) in self.stars.iter().enumerate() {
            let reach = star.sigma.max(0.5) * 2.7 + 1.0;
            let (top, bottom) = (star.from[1].min(star.to[1]) - reach, star.from[1].max(star.to[1]) + reach);
            let (left, right) = (star.from[0].min(star.to[0]) - reach, star.from[0].max(star.to[0]) + reach);
            let is_dark = star.light.iter().all(|&part| part < UNSEEN);
            if is_dark || bottom < 0.0 || top >= self.height as f32 || right < 0.0 || left > self.width as f32 {
                continue;
            }
            let first = top.max(0.0) as usize / BAND;
            let last = (bottom as usize / BAND).min(bands.len() - 1);
            for band in &mut bands[first..=last] {
                band.push(number as u32);
            }
        }
        bands
    }

    fn light_band(&self, first: usize, rows: usize, stars: &[u32], light: &mut [[f32; 4]]) {
        let width = self.width;
        let mut haze_row = vec![[0.0; 4]; self.haze.width];
        let has_plate = !self.plate.light.is_empty();
        let plate_right = self.plate.left + self.plate.width as f32 * self.plate.scale;
        let plate_bottom = self.plate.top + self.plate.height as f32 * self.plate.scale;
        for row in 0..rows {
            let y = (first + row) as f32 + 0.5;
            let line = &mut light[row * width..(row + 1) * width];
            self.haze.fill_row(y, &mut haze_row, line);
            if !has_plate || y < self.plate.top || y >= plate_bottom {
                continue;
            }
            let (from, to) = (self.plate.left.max(0.0), plate_right.clamp(0.0, width as f32));
            for x in from as usize..(to as usize).max(from as usize) {
                let px = (x as f32 + 0.5 - self.plate.left) / self.plate.scale - 0.5;
                let py = (y - self.plate.top) / self.plate.scale - 0.5;
                let over = sample(&self.plate.light, self.plate.width, self.plate.height, px, py);
                let shown = 1.0 - over[3].clamp(0.0, 1.0);
                for i in 0..3 {
                    line[x][i] = line[x][i] * shown + over[i];
                }
            }
        }
        if let Some(sun) = &self.sun {
            draw_sun(sun, width, first..first + rows, light);
        }
        for globe in &self.globes {
            draw_globe(globe, width, first..first + rows, light);
        }
        for &number in stars {
            add_star(light, width, first..first + rows, &self.stars[number as usize]);
        }
        for ball in &self.balls {
            draw_ball(ball, width, first..first + rows, light);
        }
        for bead in &self.beads {
            draw_bead(bead, self.shape, self.is_paper, width, first..first + rows, light);
        }
    }

    /// Turns light into screen colors (`0xAARRGGBB`).
    fn develop(&self, first: usize, light: &[[f32; 4]], out: &mut [u32]) {
        let back = self.background;
        // Most of space is empty.
        const EMPTY: f32 = 0.0004;
        let empty = (0..3).fold(0xFF00_0000, |color, i| color | ((back[i] * 255.0 + 0.5) as u32) << (16 - 8 * i));
        // Tiny grain hides the steps between dark shades.
        static GRAIN: OnceLock<Vec<f32>> = OnceLock::new();
        const GRAIN_SIZE: usize = 128;
        let grains = GRAIN.get_or_init(|| {
            (0..GRAIN_SIZE * GRAIN_SIZE).map(|i| hash(i as i32, 3, 7) - 0.5).collect()
        });
        // Light takes the page toward white, on paper toward black.
        let from: [f32; 4] = std::array::from_fn(|i| if i < 3 { back[i] * 255.0 + 0.5 } else { 0.0 });
        let way: [f32; 4] = std::array::from_fn(|i| match i {
            3 => 0.0,
            _ if self.is_paper => -back[i] * 255.0,
            _ => (1.0 - back[i]) * 255.0,
        });
        for (row, (lights, pixels)) in light
            .chunks(self.width)
            .zip(out.chunks_mut(self.width))
            .enumerate()
        {
            let grains = &grains[(first + row) % GRAIN_SIZE * GRAIN_SIZE..][..GRAIN_SIZE];
            for (x, (light, pixel)) in lights.iter().zip(pixels).enumerate() {
                if light[0] + light[1] + light[2] < EMPTY {
                    *pixel = empty;
                    continue;
                }
                // A little of each color spills into the others, so bright light turns white.
                let spill = (light[0] + light[1] + light[2]) * 0.06;
                let grain = grains[x % GRAIN_SIZE];
                let bytes: [f32; 4] = std::array::from_fn(|i| {
                    let value = light[i] + spill * spill;
                    let shown = (value * (1.0 + value * 0.22) / (1.0 + value)).min(1.0);
                    (from[i] + way[i] * shown + grain).clamp(0.0, 255.0)
                });
                let [red, green, blue, _] = bytes.map(|part| part as i32 as u32);
                *pixel = 0xFF00_0000 | red << 16 | green << 8 | blue;
            }
        }
    }

    /// Draws the picture.
    pub fn render(&self) -> Vec<u32> {
        let mut out = vec![0_u32; self.width * self.height];
        if out.is_empty() || self.haze.light.is_empty() {
            return out;
        }
        let bands: Vec<(usize, &mut [u32])> =
            out.chunks_mut(BAND * self.width).enumerate().collect();
        // Neighboring bands go to different threads, because the middle has the most light.
        let mut work: Vec<Vec<(usize, &mut [u32])>> = (0..THREADS).map(|_| Vec::new()).collect();
        for (number, band) in bands {
            work[number % THREADS].push((number, band));
        }
        let stars = &self.stars_by_band();
        std::thread::scope(|scope| {
            for bands in work {
                scope.spawn(move || {
                    let mut light = vec![[0.0; 4]; BAND * self.width];
                    for (number, pixels) in bands {
                        let rows = pixels.len() / self.width;
                        let light = &mut light[..rows * self.width];
                        self.light_band(number * BAND, rows, &stars[number], light);
                        self.develop(number * BAND, light, pixels);
                    }
                });
            }
        });
        out
    }
}

/// Calls `paint` with the light, the unit-circle position and the edge coverage of every
/// pixel of a disk.
fn for_disk(
    at: [f32; 2],
    radius: f32,
    width: usize,
    rows: std::ops::Range<usize>,
    light: &mut [[f32; 4]],
    mut paint: impl FnMut(&mut [f32; 4], f32, f32, f32),
) {
    let y0 = (at[1] - radius - 1.0).max(rows.start as f32) as usize;
    let y1 = ((at[1] + radius + 2.0).max(0.0) as usize).min(rows.end);
    let x0 = (at[0] - radius - 1.0).max(0.0) as usize;
    let x1 = ((at[0] + radius + 2.0).max(0.0) as usize).min(width);
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f32 + 0.5 - at[0], y as f32 + 0.5 - at[1]);
            let cover = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            if cover > 0.0 {
                let pixel = &mut light[(y - rows.start) * width + x];
                paint(pixel, dx / radius, dy / radius, cover);
            }
        }
    }
}

/// Place in the marble that every stone is cut from, so all of them look the same.
const VEINS: [f32; 2] = [0.29, 0.13];

/// How much light a dot needs to be lit. Spreads the lit dots evenly.
fn threshold(x: i32, y: i32) -> f32 {
    let step = |shift: i32| [0.0, 0.5, 0.75, 0.25][(((y >> shift) & 1) * 2 + ((x >> shift) & 1)) as usize];
    step(2) * 0.0625 + step(1) * 0.25 + step(0) + 0.0078
}

/// A note cut from marble and drawn in dots, like the brain of the website.
fn draw_stone(bead: &Bead, shape: NoteShape, is_paper: bool, width: usize, rows: std::ops::Range<usize>, light: &mut [[f32; 4]]) {
    let Bead { at, radius, color, .. } = *bead;
    let from = shape.light();
    // Large stones get larger dots.
    let dot = (radius / 14.0).round().max(1.0);
    let sum = color[0] + color[1] + color[2];
    let [lit, dark] = if is_paper {
        [color.map(|c| c * 0.35), color.map(|c| c * 1.7)]
    } else {
        [color.map(|c| c * 1.7 + 0.10 * sum), color.map(|c| c * 0.10)]
    };
    let y0 = (at[1] - radius - 1.0).max(rows.start as f32) as usize;
    let y1 = ((at[1] + radius + 2.0).max(0.0) as usize).min(rows.end);
    let x0 = (at[0] - radius - 1.0).max(0.0) as usize;
    let x1 = ((at[0] + radius + 2.0).max(0.0) as usize).min(width);
    for y in y0..y1 {
        let row = ((y as f32 + 0.5 - at[1]) / dot).floor();
        for x in x0..x1 {
            let column = ((x as f32 + 0.5 - at[0]) / dot).floor();
            let place = [(column + 0.5) * dot / radius, (row + 0.5) * dot / radius];
            let Surface { cover, normal, edge, skin } = shape.surface(place[0], place[1], radius / dot);
            if cover < 0.5 {
                continue;
            }
            let facing = (normal[0] * from[0] + normal[1] * from[1] + normal[2] * from[2]).max(0.0);
            let marble = clouds(skin[0] * 0.055 + VEINS[0], skin[1] * 0.055 + VEINS[1]);
            let vein = smooth((((marble * 5.0).fract() - 0.5).abs() * 5.0).min(1.0));
            let bright = (facing * (0.7 + 0.3 * vein)).max(edge * 1.4);
            let shown = if bright > threshold(column as i32, row as i32) { lit } else { dark };
            let pixel = &mut light[(y - rows.start) * width + x];
            pixel[..3].copy_from_slice(&shown);
        }
    }
}

/// A tiny one of the same shape, a little lighter on top. A cube of a few pixels is a square.
fn draw_grain(bead: &Bead, shape: NoteShape, width: usize, rows: std::ops::Range<usize>, light: &mut [[f32; 4]]) {
    let is_square = shape == NoteShape::Cube && bead.radius < 4.0;
    let (at, radius) = (bead.at, if is_square { bead.radius } else { bead.radius * shape.reach() });
    let y0 = (at[1] - radius - 1.0).max(rows.start as f32) as usize;
    let y1 = ((at[1] + radius + 2.0).max(0.0) as usize).min(rows.end);
    let x0 = (at[0] - radius - 1.0).max(0.0) as usize;
    let x1 = ((at[0] + radius + 2.0).max(0.0) as usize).min(width);
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - at[1];
        let bright = if dy < 0.0 { 1.9 } else { 1.25 };
        for x in x0..x1 {
            let dx = x as f32 + 0.5 - at[0];
            let cover = if is_square {
                (radius + 0.5 - dx.abs()).clamp(0.0, 1.0) * (radius + 0.5 - dy.abs()).clamp(0.0, 1.0)
            } else {
                shape.surface(dx / radius, dy / radius, radius).cover
            };
            let pixel = &mut light[(y - rows.start) * width + x];
            for i in 0..3 {
                pixel[i] = pixel[i] * (1.0 - cover) + bead.color[i] * bright * cover;
            }
        }
    }
}

fn draw_ball(ball: &Ball, width: usize, rows: std::ops::Range<usize>, light: &mut [[f32; 4]]) {
    let to_light = ball.toward_light;
    for_disk(ball.at, ball.radius, width, rows.clone(), light, |pixel, nx, ny, cover| {
        let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
        let facing = nx * to_light[0] + ny * to_light[1] + nz * to_light[2];
        // Soft edge between day and night, and a faint rim from the light behind it.
        let day = ((facing + 0.12) / 1.12).max(0.0);
        let rim = (1.0 - nz).powi(3) * (facing + 0.6).max(0.0) * 0.5;
        // Cloud bands, as on a gas planet.
        let bands = 0.80 + 0.30 * (ny * 9.0 + nx * 1.2 + ball.radius).sin();
        for i in 0..3 {
            let own = ball.color[i] * (day * 2.1 * bands + rim + 0.12);
            pixel[i] = pixel[i] * (1.0 - cover) + own * cover;
        }
    });
    draw_ring(ball, width, rows, light);
}

fn draw_ring(ball: &Ball, width: usize, rows: std::ops::Range<usize>, light: &mut [[f32; 4]]) {
    if ball.ring <= 0.0 {
        return;
    }
    let open = ball.ring.max(0.08);
    for_disk(ball.at, ball.radius * 2.35, width, rows, light, |pixel, nx, ny, _| {
        let (x, y) = (nx * 2.35, ny * 2.35);
        let distance = x.hypot(y / open);
        let is_hidden = y < 0.0 && x.hypot(y) < 1.0;
        if is_hidden || !(1.35..2.3).contains(&distance) {
            return;
        }
        // Two rings with a gap between them.
        let edge = ((distance - 1.35) * 8.0).min((2.3 - distance) * 8.0).min(1.0);
        let gap = ((distance - 1.85).abs() * 14.0).min(1.0);
        let shown = edge * gap * 0.62;
        for i in 0..3 {
            pixel[i] = pixel[i] * (1.0 - shown * 0.6) + (ball.color[i] * 0.7 + 0.25) * shown;
        }
    });
}

fn draw_bead(bead: &Bead, shape: NoteShape, is_paper: bool, width: usize, rows: std::ops::Range<usize>, light: &mut [[f32; 4]]) {
    if bead.is_grain {
        return draw_grain(bead, shape, width, rows, light);
    }
    if shape != NoteShape::Circle {
        return draw_stone(bead, shape, is_paper, width, rows, light);
    }
    for_disk(bead.at, bead.radius, width, rows, light, |pixel, nx, ny, cover| {
        let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
        let facing = (nz * 0.72 - nx * 0.42 - ny * 0.55).max(0.0);
        let shine = facing.powi(10) * 0.7;
        for i in 0..3 {
            let own = bead.color[i] * (0.45 + 1.75 * facing) + shine * (bead.color[i] + 0.35);
            pixel[i] = pixel[i] * (1.0 - cover) + own * cover;
        }
    });
}

fn draw_globe(globe: &Globe, width: usize, rows: std::ops::Range<usize>, light: &mut [[f32; 4]]) {
    for_disk(globe.at, globe.radius, width, rows, light, |pixel, nx, ny, cover| {
        let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
        let side = (0.55 - nx * 0.42 - ny * 0.55).max(0.1);
        let shown = (0.035 + 0.75 * (1.0 - nz).powi(3) * side) * cover;
        for i in 0..3 {
            pixel[i] += globe.color[i] * shown;
        }
    });
}

fn draw_sun(sun: &Sun, width: usize, rows: std::ops::Range<usize>, light: &mut [[f32; 4]]) {
    for_disk(sun.at, sun.radius, width, rows, light, |pixel, nx, ny, cover| {
        let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
        // The surface pattern is wrapped around the sphere and drifts with it.
        let (u, v) = (nx / (nz + 0.6) * 0.3 + sun.time * 0.006, ny / (nz + 0.6) * 0.3);
        let grain = clouds(u, v) * 0.6 + clouds(u * 2.3 - sun.time * 0.011, v * 2.3 + 0.4) * 0.4;
        let edge = 0.55 + 0.45 * nz;
        let bright = edge * (0.70 + 4.2 * grain.powi(3)) * 2.9;
        for i in 0..3 {
            pixel[i] = pixel[i] * (1.0 - cover) + sun.color[i] * bright * cover;
        }
    });
}

/// Lets a picture end in the color of the page instead of at an edge.
pub fn fade_edges(pixels: &mut [u32], width: usize, page: Rgb, reach: f32) {
    let height = pixels.len() / width.max(1);
    let page = [page[2], page[1], page[0], 1.0].map(|part| part * 255.0);
    // Most of the edge is empty space, which has this color already.
    let empty = u32::from_le_bytes(page.map(|part| (part + 0.5) as u8));
    let near = |at: usize, size: usize| (at.min(size - 1 - at) as f32 / reach).min(1.0);
    for (y, line) in pixels.chunks_exact_mut(width.max(1)).enumerate() {
        let down = near(y, height);
        // Only the sides, where the line itself is not near an edge.
        let side = if down < 1.0 { width } else { (reach.ceil() as usize + 1).min(width) };
        let (left, rest) = line.split_at_mut(side);
        let start = side + rest.len().saturating_sub(side);
        let right = rest.iter_mut().skip(start - side).enumerate().map(|(i, pixel)| (start + i, pixel));
        for (x, pixel) in left.iter_mut().enumerate().chain(right) {
            if *pixel == empty {
                continue;
            }
            let part = down * near(x, width);
            if part < 1.0 {
                let part = part * part * (3.0 - 2.0 * part);
                let old = pixel.to_le_bytes();
                *pixel = u32::from_le_bytes(std::array::from_fn(|i| (page[i] + (f32::from(old[i]) - page[i]) * part + 0.5) as u8));
            }
        }
    }
}

/// Takes the page out of a picture, so that something else can be behind it. What is left is
/// only as solid as it has to be to look the same over the page. The colors are premultiplied.
pub fn take_page_out(pixels: &mut [u32], page: Rgb) {
    let page = [page[2], page[1], page[0]].map(|part| (part * 255.0 + 0.5) as u8);
    let empty = u32::from_le_bytes([page[0], page[1], page[2], 255]);
    for pixel in pixels {
        if *pixel == empty {
            *pixel = 0;
            continue;
        }
        let old = pixel.to_le_bytes();
        let solid = (0..3).fold(0_u32, |most, i| {
            let (now, page) = (u32::from(old[i]), u32::from(page[i]));
            let part = if now > page { ((now - page) * 255).div_ceil(255 - page) } else if page > 0 { ((page - now) * 255).div_ceil(page) } else { 0 };
            most.max(part)
        });
        let left = |i: usize| (u32::from(old[i]).saturating_sub(u32::from(page[i]) * (255 - solid) / 255)).min(solid) as u8;
        *pixel = u32::from_le_bytes([left(0), left(1), left(2), solid as u8]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_its_page_a_picture_looks_the_same_over_it() {
        for page in [[0.0, 0.0, 0.0], [0.05, 0.06, 0.09], [0.97, 0.96, 0.92], [1.0, 1.0, 1.0]] {
            let back = [page[2], page[1], page[0]].map(|part: f32| (part * 255.0 + 0.5) as u32);
            let mut pixels = vec![u32::from_le_bytes([back[0] as u8, back[1] as u8, back[2] as u8, 255])];
            pixels.extend([[0, 0, 0], [255, 255, 255], [200, 90, 10], [13, 14, 20], [250, 240, 230]].map(|[b, g, r]| u32::from_le_bytes([b, g, r, 255])));
            let before = pixels.clone();
            take_page_out(&mut pixels, page);
            assert_eq!(pixels[0], 0, "the page itself is gone");
            for (was, now) in before.iter().zip(&pixels) {
                let (was, now) = (was.to_le_bytes(), now.to_le_bytes());
                for i in 0..3 {
                    assert!(now[i] <= now[3], "premultiplied");
                    let shown = u32::from(now[i]) + back[i] * (255 - u32::from(now[3])) / 255;
                    assert!(shown.abs_diff(u32::from(was[i])) <= 1, "{was:?} became {shown} over {back:?}");
                }
            }
        }
    }

    fn scene(width: usize, height: usize) -> Scene {
        let mut scene = Scene { width, height, ..Scene::default() };
        scene.haze.reset(width, height);
        scene
    }

    #[test]
    fn every_shape_is_solid_inside_and_ends_at_its_reach() {
        for shape in NoteShape::ALL {
            assert_eq!(NoteShape::from_id(shape.id()), shape);
            for radius in [0.8, 3.0, 12.0, 60.0] {
                assert!(shape.surface(0.0, 0.0, radius).cover > 0.4, "{shape:?} {radius}");
                for step in 0..64 {
                    let angle = std::f32::consts::TAU * step as f32 / 64.0;
                    let far = 1.1 + 1.5 / radius;
                    let surface = shape.surface(angle.cos() * far, angle.sin() * far, radius);
                    assert_eq!(surface.cover, 0.0, "{shape:?} {radius} {angle}");
                }
            }
        }
        assert_eq!(NoteShape::from_id("nope"), NoteShape::Cube);
    }

    fn brightness(pixel: u32) -> u32 {
        (pixel & 0xFF) + ((pixel >> 8) & 0xFF) + ((pixel >> 16) & 0xFF)
    }

    #[test]
    fn stars_glow_and_streaks_cover_their_path() {
        let mut scene = scene(120, 100);
        let star = Star { from: [20.0, 50.0], to: [100.0, 50.0], sigma: 1.2, light: [3.0; 3] };
        scene.stars.push(star);
        let picture = scene.render();
        let at = |x: usize, y: usize| brightness(picture[y * 120 + x]);
        for x in [25, 60, 98] {
            assert!(at(x, 50) > 60, "streak is missing at {x}");
        }
        assert!(at(60, 20) < 8);
        assert!(picture.iter().all(|p| p >> 24 == 0xFF));
    }

    #[test]
    fn small_stars_stay_soft_and_small() {
        for x in [-1e6, -40.0, -17.0, -16.0, -5.0, -1.0, -0.1, 0.0_f32] {
            assert!((fast_exp(x) - x.exp()).abs() < 0.03, "{x}");
        }
        // Between four pixels, where a small star is spread the most.
        for sigma in [0.2, 0.38, 0.6] {
            let mut scene = scene(20, 20);
            let at = [10.0, 10.0];
            scene.stars.push(Star { from: at, to: at, sigma, light: [1.0; 3] });
            let picture = scene.render();
            let middle = brightness(picture[10 * 20 + 10]);
            for (i, pixel) in picture.iter().enumerate() {
                let far = (i % 20).abs_diff(10).max((i / 20).abs_diff(10));
                assert!(brightness(*pixel) <= middle + 3, "{sigma}");
                assert!(far < 3 || brightness(*pixel) < 8, "{sigma}");
            }
        }
    }

    #[test]
    fn bands_join_without_a_seam() {
        let mut scene = scene(60, 150);
        let center = BAND as f32;
        scene.stars.push(Star { from: [30.0, center], to: [30.0, center], sigma: 6.0, light: [1.0; 3] });
        let picture = scene.render();
        let at = |y: usize| brightness(picture[y * 60 + 30]) as i32;
        assert!((at(BAND - 1) - at(BAND)).abs() <= 6);
    }

    #[test]
    fn paper_gets_darker_where_there_is_light() {
        let mut scene = scene(40, 40);
        scene.background = [1.0; 3];
        scene.is_paper = true;
        scene.stars.push(Star { from: [20.0; 2], to: [20.0; 2], sigma: 2.0, light: [2.0; 3] });
        let picture = scene.render();
        assert!(brightness(picture[20 * 40 + 20]) < brightness(picture[2 * 40 + 2]) / 2);
    }

    #[test]
    fn anything_outside_the_picture_is_ignored() {
        for (width, height) in [(1, 1), (3, 200), (200, 3), (0, 10)] {
            let mut scene = scene(width, height);
            for at in [[-50.0, 5.0], [500.0, 1.0], [1.0, -90.0], [f32::MAX, 0.0], [0.5, 0.5]] {
                scene.stars.push(Star { from: at, to: at, sigma: 3.0, light: [1.0; 3] });
                scene.haze.add(at, 30.0, [0.1; 3]);
                scene.beads.push(Bead { at, radius: 3.0, color: [1.0; 3], is_grain: false });
                scene.globes.push(Globe { at, radius: 9.0, color: [1.0; 3] });
                scene.balls.push(Ball { at, radius: 4.0, color: [1.0; 3], toward_light: [0.0, 0.0, 1.0], ring: 0.5 });
            }
            scene.sun = Some(Sun { at: [-3.0, 2.0], radius: 9.0, color: [1.0; 3], time: 1.0 });
            assert_eq!(scene.render().len(), width * height);
        }
    }

    #[test]
    fn clouds_repeat_and_stay_in_range() {
        for i in 0..200 {
            let (x, y) = (i as f32 * 0.137, i as f32 * -0.071);
            let value = clouds(x, y);
            assert!((0.0..=1.0).contains(&value));
            assert!((value - clouds(x + 1.0, y - 2.0)).abs() < 0.02);
        }
    }
}
