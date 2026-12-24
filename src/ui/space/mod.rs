//! The graph: notes in a moving 3D scene to turn, fly into and click.
//!
//! The scene only moves while someone can enjoy it. It slows to a stop under the pointer so
//! stars can be read and clicked, and pauses when the window is not in use.

mod black_hole;
mod light;

use std::cell::RefCell;
use std::f32::consts::{PI, TAU};
use std::path::Path;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::{
    Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse,
    window,
};
use iced_tiny_skia::Picture;

use self::black_hole::{BlackHole, Heat};
pub use self::light::NoteShape;
pub(super) use self::light::clouds;
use self::light::{Ball, Bead, Globe, HAZE_SCALE, Haze, Rgb, Scene, Star, Sun, hash};
use super::graph_styles::{ARM_WINDING, GraphStyle, brain_spot, noise};
use super::graph_view::{GraphLayout, LabelAreas, truncate_label};
use super::{Message, theme};

const MIN_ZOOM: f32 = 0.4;
const MAX_ZOOM: f32 = 12.0;
const CLICK_DISTANCE: f32 = 5.0;
const HIT_DISTANCE: f32 = 13.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// The scene rests after this long without any input. Home is often left open.
const REST_AFTER: Duration = Duration::from_secs(20);
/// How fast a thrown scene slows down, per second.
const DRAG: f32 = 2.4;
/// Links that are always shown, as nerves of the brain or as the net of a few notes.
const MAX_FIBERS: usize = 420;
/// Links between the globes of the folder map.
const MAX_BRIDGES: usize = 60;
const ENTRANCE_SECS: f32 = 1.5;
const MORPH_SECS: f32 = 1.3;
const SMALL_GRAPH: usize = 150;
const FAR_STARS: usize = 620;
/// Size of a note with many links and of the others, when they are cut from stone.
const BLOCK: f32 = 10.0;
const GRAIN: f32 = 1.5;
const MOTES: usize = 2600;
const TRAIL_PARTS: usize = 5;
const MAX_LINKS: usize = 160;
/// Larger pictures are drawn at this many pixels and smoothly enlarged.
const MAX_PIXELS: f32 = 1_300_000.0;
/// Names keep clear of the number of notes on Home.
const HOME_NUMBER: Size = Size::new(200.0, 112.0);
const PLANETS_PER_RING: usize = 4;
/// Milliseconds between frames while the scene drifts by itself.
const DRIFT_FRAME: u64 = 55;
/// Pixels of one Schwarzschild radius per scene size.
const HOLE_UNIT: f32 = 0.041;
const SUN_RADIUS: f32 = 0.062;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Motion {
    /// Everything moves.
    #[default]
    Full,
    /// Only answers to input move.
    Calm,
    Off,
}

impl Motion {
    pub const ALL: [Motion; 3] = [Motion::Full, Motion::Calm, Motion::Off];

    pub fn id(self) -> &'static str {
        match self {
            Motion::Full => "full",
            Motion::Calm => "calm",
            Motion::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Motion::Full => "Full",
            Motion::Calm => "Calm",
            Motion::Off => "Off",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|m| m.id() == id).unwrap_or_default()
    }
}

/// Where the graph is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Behind the parts of Home.
    Home,
    /// Between the settings, where notes do not open.
    Example,
}

/// How far the scene keeps clear of what lies on top of it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Inset {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// A note in the scene, in a disk of radius `1.0`.
#[derive(Debug, Clone, Copy)]
struct Body {
    radius: f32,
    angle: f32,
    height: f32,
    /// How fast it circles compared to the scene.
    speed: f32,
    /// `0.0` for the least and `1.0` for the most linked note.
    rank: f32,
    color: Color,
    /// Size order among the planets of the solar system.
    planet: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Camera {
    zoom: f32,
    pan: [f32; 2],
    yaw: f32,
    /// Angle above the disk; a quarter turn looks straight down.
    pitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Move,
    Turn,
}

struct Space {
    layout_id: u64,
    style: GraphStyle,
    bodies: Vec<Body>,
    /// Small stars around the notes, only for looks.
    motes: Vec<(Body, f32)>,
    /// Where the notes were before the layout changed.
    start: Option<Vec<[f32; 3]>>,
    entrance: f32,
    screen: Vec<[f32; 2]>,
    depth: Vec<f32>,
    before: Vec<[f32; 2]>,
    camera: Camera,
    target: Camera,
    time: f32,
    spin: f32,
    /// `1.0` at full speed, `0.0` at rest.
    flow: f32,
    /// How far other notes are dimmed for the one under the pointer.
    spotlight: f32,
    hovered: Option<usize>,
    links: Vec<usize>,
    pressed: Option<usize>,
    drag: Option<Drag>,
    drag_start: Point,
    drag_last: Point,
    last_press: Option<Instant>,
    /// When the scene was turned last, and how fast it turns by itself after that.
    last_turn: Option<Instant>,
    whirl: [f32; 2],
    /// Was clicked, so the wheel zooms instead of scrolling the page around it.
    is_grabbed: bool,
    inset: Inset,
    last_frame: Option<Instant>,
    last_input: Option<Instant>,
    is_focused: bool,
    size: Size,
    needs_frame: bool,
    /// When the next picture is due. Other parts of the window may be drawn more often.
    due: Option<Instant>,
    look: Option<theme::PaletteTokens>,
    scene: Scene,
    hole: BlackHole,
    picture: Option<Picture>,
}

impl Default for Space {
    fn default() -> Self {
        let camera = home(GraphStyle::Galaxy);
        Self {
            layout_id: 0,
            style: GraphStyle::Galaxy,
            bodies: Vec::new(),
            motes: Vec::new(),
            start: None,
            entrance: 0.0,
            screen: Vec::new(),
            depth: Vec::new(),
            before: Vec::new(),
            camera,
            target: camera,
            time: 0.0,
            spin: 0.0,
            flow: 0.0,
            spotlight: 0.0,
            hovered: None,
            links: Vec::new(),
            pressed: None,
            drag: None,
            drag_start: Point::ORIGIN,
            drag_last: Point::ORIGIN,
            last_press: None,
            last_turn: None,
            whirl: [0.0; 2],
            is_grabbed: false,
            inset: Inset::default(),
            last_frame: None,
            last_input: None,
            is_focused: true,
            size: Size::ZERO,
            needs_frame: true,
            due: None,
            look: None,
            scene: Scene::default(),
            hole: BlackHole::default(),
            picture: None,
        }
    }
}

/// The view a style starts with.
fn home(style: GraphStyle) -> Camera {
    let pitch = match style {
        GraphStyle::Galaxy => 0.92,
        GraphStyle::SolarRings => 0.70,
        GraphStyle::BlackHole => 0.27,
        GraphStyle::StarMap => 1.18,
        GraphStyle::FolderMap => 0.24,
        GraphStyle::BrainMap => 0.20,
    };
    let yaw = if style == GraphStyle::BrainMap { -0.45 } else { 0.0 };
    Camera { zoom: 1.0, pan: [0.0; 2], yaw, pitch }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::from_rgba(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        1.0,
    )
}

/// Whether notes are small balls in space instead of stars in a disk.
fn has_beads(style: GraphStyle) -> bool {
    matches!(style, GraphStyle::FolderMap | GraphStyle::BrainMap)
}

/// How much larger near things are.
fn perspective(style: GraphStyle) -> f32 {
    match style {
        // The traced hole has none, so its notes have little.
        GraphStyle::BlackHole => 0.17,
        GraphStyle::SolarRings | GraphStyle::Galaxy => 0.24,
        GraphStyle::StarMap => 0.30,
        GraphStyle::FolderMap | GraphStyle::BrainMap => 0.32,
    }
}

/// How well something at this depth is seen, from the far side to the near one.
fn clearness(depth: f32) -> f32 {
    let near = ((depth + 0.9) / 1.6).clamp(0.0, 1.0);
    0.20 + 0.95 * near * near * (3.0 - 2.0 * near)
}

/// Slows down toward the end.
fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(4)
}

fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 { 8.0 * t.powi(4) } else { 1.0 - (-2.0 * t + 2.0).powi(4) / 2.0 }
}

/// Everything the scene needs from the app for one frame.
#[derive(Clone, Copy)]
struct Look<'a> {
    layout: &'a GraphLayout,
    selected: Option<usize>,
    palette: theme::PaletteTokens,
    pixel_scale: f32,
    motion: Motion,
    place: Place,
    /// Notes with a ring and their name.
    marks: &'a [usize],
}

impl Look<'_> {
    fn is_paper(&self) -> bool {
        let c = self.palette.canvas;
        c.r + c.g + c.b > 1.5
    }

    fn folder_color(&self, group: usize) -> Color {
        if !self.layout.show_folder_colors {
            return mix(self.palette.accent, self.palette.text_muted, 0.35);
        }
        let color = self.layout.groups.get(group).map_or(0, |group| group.color);
        self.palette.series[color % self.palette.series.len()]
    }

    /// Light of a color. On paper it is the ink that leaves this color.
    fn light(&self, color: Color, strength: f32) -> Rgb {
        let paper = self.is_paper();
        [color.r, color.g, color.b].map(|c| if paper { 1.0 - c } else { c } * strength)
    }
}

impl Space {
    fn sync(&mut self, look: &Look<'_>) {
        if self.look != Some(look.palette) {
            self.look = Some(look.palette);
            self.needs_frame = true;
            self.layout_id = u64::MAX;
        }
        if self.layout_id == look.layout.id {
            return;
        }
        let layout = look.layout;
        let is_same_picture = self.style == layout.style && self.bodies.len() == layout.nodes.len();
        let is_first = self.bodies.is_empty();
        if !is_same_picture {
            // Notes fly from their old places when only the style changed.
            let can_morph = !is_first && self.bodies.len() == layout.nodes.len();
            self.start = can_morph.then(|| (0..self.bodies.len()).map(|i| self.place(i)).collect());
            self.entrance = if look.motion == Motion::Off { 1.0 } else { 0.0 };
            self.target = home(layout.style);
            if is_first || !can_morph {
                self.camera = self.target;
            }
            self.set_hovered(None, layout);
        }
        self.layout_id = layout.id;
        self.style = layout.style;
        self.build(look);
        self.needs_frame = true;
    }

    fn build(&mut self, look: &Look<'_>) {
        let layout = look.layout;
        let p = look.palette;
        let most = layout.degrees.iter().copied().max().unwrap_or(1).max(1) as f32;
        let speed = |radius: f32| match layout.style {
            GraphStyle::SolarRings | GraphStyle::BlackHole => radius.max(0.12).powf(-1.5),
            _ => 1.0,
        };
        self.bodies.clear();
        for (idx, node) in layout.nodes.iter().enumerate() {
            let radius = node.x.hypot(node.y);
            let folder = look.folder_color(layout.group_of[idx]);
            let thickness = match layout.style {
                GraphStyle::Galaxy => 0.02 + 0.13 * (1.0 - radius).max(0.0).powi(3),
                GraphStyle::BlackHole => 0.02,
                GraphStyle::SolarRings => 0.012,
                _ => 0.0,
            };
            // Slightly different star temperatures keep one folder from looking flat.
            let tone = noise(idx, 31) * 0.5 + 0.5;
            let color = if look.is_paper() {
                mix(folder, p.text_primary, 0.12 * tone)
            } else {
                mix(folder, Color::WHITE, 0.24 * tone * tone)
            };
            self.bodies.push(Body {
                radius,
                angle: node.y.atan2(node.x),
                // The middle note stays exactly in the middle.
                height: if radius < 1e-4 {
                    node.z
                } else {
                    node.z + (noise(idx, 32) + noise(idx, 33)) * thickness
                },
                speed: speed(radius),
                rank: (layout.degrees[idx] as f32 / most).sqrt(),
                color,
                planet: None,
            });
        }
        match layout.style {
            GraphStyle::StarMap => {
                // The joined stars carry the figure, so they are the bright ones.
                for &(a, b) in &layout.star_links {
                    for idx in [a, b] {
                        self.bodies[idx].rank = self.bodies[idx].rank.max(0.5);
                    }
                }
            }
            GraphStyle::SolarRings => {
                let mut order: Vec<usize> =
                    (0..self.bodies.len()).filter(|&i| Some(i) != layout.core).collect();
                order.sort_by_key(|&i| (std::cmp::Reverse(layout.degrees[i]), i));
                // The best linked notes of every ring, spread around it.
                for (number, ring) in layout.rings.iter().enumerate() {
                    let on_ring: Vec<usize> = order
                        .iter()
                        .copied()
                        .filter(|&i| {
                            let body = &self.bodies[i];
                            body.planet.is_none() && (body.radius - ring).abs() < 0.08
                        })
                        .take(PLANETS_PER_RING)
                        .collect();
                    for (place, idx) in on_ring.into_iter().enumerate() {
                        let body = &mut self.bodies[idx];
                        body.planet = Some(place);
                        body.radius = *ring;
                        body.angle = place as f32 * 2.4 + number as f32 * 1.9 + 0.5;
                        body.speed = speed(*ring);
                        body.height = 0.0;
                    }
                }
            }
            _ => {}
        }
        self.motes.clear();
        let count = self.bodies.len();
        if layout.style == GraphStyle::BrainMap && count > 0 {
            self.add_brain_motes();
        }
        let motes = match layout.style {
            GraphStyle::Galaxy => MOTES,
            GraphStyle::BlackHole => MOTES / 2,
            GraphStyle::SolarRings => MOTES / 3,
            _ => 0,
        };
        if count > SMALL_GRAPH {
            for i in 0..motes {
                let near = self.bodies[(hash(i as i32, 0, 41) * count as f32) as usize % count];
                let spread = 0.03 + 0.06 * near.radius;
                self.motes.push((
                    Body {
                        radius: (near.radius + noise(i, 42) * spread).abs(),
                        angle: near.angle + noise(i, 43) * spread / near.radius.max(0.15),
                        height: near.height * 1.6,
                        ..near
                    },
                    0.10 + 0.30 * (noise(i, 44) * 0.5 + 0.5).powi(3),
                ));
            }
        }
        self.screen.resize(count, [0.0; 2]);
        self.before.resize(count, [f32::NAN; 2]);
        self.depth.resize(count, 0.0);
    }

    /// The shape of the brain in fine points, colored like the note next to each.
    fn add_brain_motes(&mut self) {
        let place = |body: &Body| [body.radius * body.angle.cos(), body.radius * body.angle.sin(), body.height];
        let notes: Vec<[f32; 3]> = self.bodies.iter().map(place).collect();
        for i in 0..MOTES {
            let at = brain_spot(i, 45);
            let far = |note: &[f32; 3]| (0..3).map(|k| (note[k] - at[k]).powi(2)).sum::<f32>();
            let near = (0..notes.len()).min_by(|&a, &b| far(&notes[a]).total_cmp(&far(&notes[b]))).unwrap_or(0);
            let body = Body { radius: at[0].hypot(at[1]), angle: at[1].atan2(at[0]), height: at[2], ..self.bodies[near] };
            self.motes.push((body, 0.16 + 0.22 * (noise(i, 44) * 0.5 + 0.5)));
        }
    }

    fn orbit(&self, body: &Body, back: f32) -> [f32; 3] {
        let angle = body.angle + self.spin * body.speed - back;
        [body.radius * angle.cos(), body.radius * angle.sin(), body.height]
    }

    /// Position of a note in the scene, on its way in or in its orbit.
    fn place(&self, idx: usize) -> [f32; 3] {
        let body = &self.bodies[idx];
        if self.entrance >= 1.0 {
            return self.orbit(body, 0.0);
        }
        match self.start.as_ref().and_then(|start| start.get(idx)) {
            Some(from) => {
                let to = self.orbit(body, 0.0);
                // Not all at once: outer notes arrive a little later.
                let t = ((self.entrance * 1.25) - body.radius * 0.25).clamp(0.0, 1.0);
                let t = ease_in_out(t);
                std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t)
            }
            None => {
                let t = ease_out(((self.entrance * 1.3) - body.radius * 0.3).clamp(0.0, 1.0));
                let born = Body { radius: body.radius * t, height: body.height * t, ..*body };
                self.orbit(&born, (1.0 - t) * 2.4)
            }
        }
    }

    /// Pixels per scene unit.
    fn scale(&self, camera: &Camera) -> f32 {
        let ps = self.pixel_scale();
        let width = self.scene.width as f32 - (self.inset.left + self.inset.right) * ps;
        let height = self.scene.height as f32 - (self.inset.top + self.inset.bottom) * ps;
        let flat = camera.pitch.sin().abs().max(0.5);
        // Half the size a scene needs, with room for its near side.
        let (wide, high) = match self.style {
            GraphStyle::BrainMap => (1.16, 0.98),
            GraphStyle::FolderMap => (1.02, 0.70),
            GraphStyle::Galaxy | GraphStyle::StarMap => (1.18, 1.26 * flat),
            GraphStyle::SolarRings | GraphStyle::BlackHole => (1.20, 1.24 * flat),
        };
        (width * 0.5 / wide).min(height * 0.5 / high).max(1.0) * camera.zoom
    }

    fn pixel_scale(&self) -> f32 {
        self.scene.width as f32 / self.size.width.max(1.0)
    }

    fn middle(&self, camera: &Camera) -> [f32; 2] {
        let ps = self.pixel_scale();
        [
            self.scene.width as f32 * 0.5 + (self.inset.left - self.inset.right) * 0.5 * ps + camera.pan[0],
            self.scene.height as f32 * 0.5 + (self.inset.top - self.inset.bottom) * 0.5 * ps + camera.pan[1],
        ]
    }

    /// Picture position and nearness of a point in the scene.
    fn project(&self, at: [f32; 3]) -> ([f32; 2], f32) {
        let camera = &self.camera;
        let (sin, cos) = camera.yaw.sin_cos();
        let (x, y) = (at[0] * cos - at[1] * sin, at[0] * sin + at[1] * cos);
        let (rise, along) = camera.pitch.sin_cos();
        let down = y * rise - at[2] * along;
        let depth = y * along + at[2] * rise;
        let scale = self.scale(camera);
        let near = 1.0 / (1.0 - depth * perspective(self.style)).max(0.2);
        let mut offset = [x * scale * near, down * scale * near];
        if self.style == GraphStyle::BlackHole {
            offset = black_hole::bend(offset, -depth * scale, HOLE_UNIT * scale);
        }
        let middle = self.middle(camera);
        ([middle[0] + offset[0], middle[1] + offset[1]], depth)
    }

    fn set_hovered(&mut self, next: Option<usize>, layout: &GraphLayout) {
        if self.hovered == next {
            return;
        }
        self.hovered = next;
        self.needs_frame = true;
        if let Some(active) = next {
            self.links = layout
                .edges
                .iter()
                .filter_map(|&(u, v)| match active {
                    a if a == u => Some(v),
                    a if a == v => Some(u),
                    _ => None,
                })
                .collect();
        }
    }

    /// The note closest to a position in the widget.
    fn note_at(&self, at: Point, pixel_scale: f32) -> Option<usize> {
        let at = [at.x * pixel_scale, at.y * pixel_scale];
        let reach = HIT_DISTANCE * pixel_scale;
        (0..self.screen.len())
            .map(|i| (i, (self.screen[i][0] - at[0]).hypot(self.screen[i][1] - at[1])))
            .filter(|(_, distance)| *distance <= reach)
            // Well-linked notes are easier to hit, and so are those in front.
            .min_by(|a, b| {
                let weigh = |(i, d): &(usize, f32)| {
                    let nearness = if has_beads(self.style) { self.depth[*i] * 8.0 } else { 0.0 };
                    d - (self.bodies[*i].rank * 5.0 + nearness) * pixel_scale
                };
                weigh(a).total_cmp(&weigh(b))
            })
            .map(|(i, _)| i)
    }

    /// Moves everything forward. Returns when the next frame is due.
    fn advance(&mut self, now: Instant, look: &Look<'_>) -> Option<Instant> {
        let elapsed = self.last_frame.map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        self.last_frame = Some(now);
        // After a pause the scene continues instead of jumping ahead.
        let dt = elapsed.min(0.05);
        let is_awake = now.saturating_duration_since(*self.last_input.get_or_insert(now)) < REST_AFTER;
        let is_busy = self.hovered.is_some() || self.drag.is_some();
        let may_flow = look.motion == Motion::Full && self.is_focused && is_awake;

        let approach = |value: f32, goal: f32, rate: f32| {
            let next = value + (goal - value) * (1.0 - (-rate * dt).exp());
            if (next - goal).abs() < 0.002 { goal } else { next }
        };
        self.flow = approach(self.flow, f32::from(may_flow && !is_busy), 3.0);
        let spotlight_goal = f32::from(self.hovered.is_some());
        self.spotlight = if look.motion == Motion::Off {
            spotlight_goal
        } else {
            approach(self.spotlight, spotlight_goal, 10.0)
        };
        let rate = match self.style {
            GraphStyle::StarMap => 0.007,
            GraphStyle::Galaxy => 0.042,
            GraphStyle::BrainMap => 0.075,
            GraphStyle::FolderMap => 0.055,
            _ => 0.034,
        };
        self.spin += dt * self.flow * rate;
        self.time += dt * if may_flow { self.flow.max(0.25) } else { self.flow };

        // A scene that was thrown keeps turning for a moment.
        if self.drag.is_none() && self.whirl != [0.0; 2] {
            self.target.yaw += self.whirl[0] * dt;
            self.target.pitch = (self.target.pitch + self.whirl[1] * dt).clamp(-PI / 2.0, PI / 2.0);
            let slower = (-DRAG * dt).exp();
            self.whirl = self.whirl.map(|speed| speed * slower);
            if self.whirl[0].hypot(self.whirl[1]) < 0.02 || look.motion == Motion::Off {
                self.whirl = [0.0; 2];
            }
        }
        let is_entering = self.entrance < 1.0;
        if is_entering {
            let duration = if self.start.is_some() { MORPH_SECS } else { ENTRANCE_SECS };
            self.entrance = (self.entrance + dt / duration).min(1.0);
        } else {
            self.start = None;
        }
        let is_camera_moving = self.camera != self.target;
        if is_camera_moving {
            let (now, goal) = (&mut self.camera, &self.target);
            let speed = if look.motion == Motion::Off { 1e6 } else { 11.0 };
            let step = 1.0 - (-speed * dt.max(0.001)).exp();
            let ease = |a: &mut f32, b: f32| *a += (b - *a) * step;
            ease(&mut now.zoom, goal.zoom);
            ease(&mut now.yaw, goal.yaw);
            ease(&mut now.pitch, goal.pitch);
            ease(&mut now.pan[0], goal.pan[0]);
            ease(&mut now.pan[1], goal.pan[1]);
            let is_close = (now.zoom - goal.zoom).abs() < 1e-3 * goal.zoom
                && (now.yaw - goal.yaw).abs() < 1e-3
                && (now.pitch - goal.pitch).abs() < 1e-3
                && (now.pan[0] - goal.pan[0]).hypot(now.pan[1] - goal.pan[1]) < 0.2;
            if is_close {
                *now = *goal;
            }
        }

        let is_fast = is_entering
            || is_camera_moving
            || self.whirl != [0.0; 2]
            || (self.spotlight > 0.0 && self.spotlight < 1.0);
        // Light travels along the links of the note under the pointer.
        let has_pulse = self.hovered.is_some() && may_flow;
        let wait = if is_fast {
            Some(if look.place == Place::Example { 25 } else { 16 })
        } else if self.flow > 0.0 || has_pulse || (may_flow && !is_busy) {
            Some(DRIFT_FRAME)
        } else {
            None
        };
        let next = wait.map(|ms| now + Duration::from_millis(ms));
        self.due = next.map(|next| match self.due {
            Some(due) if due > now + Duration::from_millis(2) => due.min(next),
            _ => {
                self.needs_frame = true;
                next
            }
        });
        self.due
    }

    fn draw_frame(&mut self, look: &Look<'_>) {
        let ps = look.pixel_scale;
        let (width, height) = (
            (self.size.width * ps).round().max(1.0) as usize,
            (self.size.height * ps).round().max(1.0) as usize,
        );
        self.scene.width = width;
        self.scene.height = height;
        self.scene.is_paper = look.is_paper();
        self.scene.shape = look.layout.shape;
        let back = look.palette.canvas;
        self.scene.background = [back.r, back.g, back.b];
        self.scene.stars.clear();
        self.scene.balls.clear();
        self.scene.beads.clear();
        self.scene.globes.clear();
        self.scene.sun = None;
        self.scene.plate.light.clear();
        self.scene.haze.reset(width, height);

        for idx in 0..self.bodies.len() {
            let (at, depth) = self.project(self.place(idx));
            self.screen[idx] = at;
            self.depth[idx] = depth;
        }
        let scale = self.scale(&self.camera);
        self.add_far_stars(look);
        match self.style {
            GraphStyle::Galaxy => self.add_galaxy(look, scale),
            GraphStyle::StarMap => self.add_sky(look, scale),
            GraphStyle::SolarRings => self.add_orbits(look, scale),
            GraphStyle::BlackHole => self.add_hole(look, scale),
            GraphStyle::FolderMap => self.add_globes(look, scale),
            GraphStyle::BrainMap => self.add_brain(look, scale),
        }
        self.add_motes(look);
        if has_beads(self.style) {
            self.add_beads(look);
        } else {
            self.add_notes(look);
        }
        self.add_links(look);
        self.add_marks(look);
        self.add_marker(look);
        self.before.copy_from_slice(&self.screen);
        let mut pixels = self.scene.render();
        match look.place {
            Place::Home => fade_edges(&mut pixels, width, back, 34.0 * ps),
            Place::Example => fade_edges(&mut pixels, width, back, 60.0 * ps),
        }
        self.picture = Some(Picture::new(width as u32, height as u32, pixels));
        self.needs_frame = false;
    }

    fn push_dot(&mut self, at: [f32; 2], sigma: f32, light: Rgb) {
        self.scene.stars.push(Star { from: at, to: at, sigma, light });
    }

    /// Quiet stars far behind the scene, in three layers that move at different speeds.
    fn add_far_stars(&mut self, look: &Look<'_>) {
        let ps = look.pixel_scale;
        let (width, height) = (self.scene.width as f32, self.scene.height as f32);
        let middle = self.middle(&self.camera);
        let scale = self.scale(&self.camera);
        let strength = if look.is_paper() { 0.35 } else { 1.0 };
        for i in 0..FAR_STARS {
            let n = i as i32;
            let layer = 0.06 + 0.10 * (i % 3) as f32;
            let x = hash(n, 1, 51) * width + self.camera.pan[0] * layer + self.camera.yaw * width * layer * 0.6;
            let y = hash(n, 2, 51) * height + self.camera.pan[1] * layer - self.camera.pitch * height * layer * 0.6;
            let mut at = [x.rem_euclid(width), y.rem_euclid(height)];
            if self.style == GraphStyle::BlackHole {
                let offset = [at[0] - middle[0], at[1] - middle[1]];
                let bent = black_hole::bend(offset, scale * 1.2, HOLE_UNIT * scale);
                at = [middle[0] + bent[0], middle[1] + bent[1]];
            }
            let size = hash(n, 3, 51).powi(6);
            let twinkle = 0.82 + 0.18 * (self.time * (0.7 + hash(n, 4, 51) * 1.9) + n as f32).sin();
            let warm = hash(n, 5, 51);
            let color = mix(look.palette.series[0], look.palette.warning, warm);
            let color = mix(color, look.palette.text_primary, 0.65);
            let light = look.light(color, (0.10 + 0.75 * size) * twinkle * strength);
            self.push_dot(at, (0.5 + 0.35 * size) * ps, light);
        }
    }

    /// Size of a note's star in pixels.
    fn sigma(&self, idx: usize, ps: f32) -> f32 {
        if has_beads(self.style) || self.has_stones() {
            return self.bead(idx, ps) / 2.2;
        }
        let rank = self.bodies[idx].rank;
        let zoom = self.camera.zoom.powf(0.45);
        let base = if self.bodies.len() <= SMALL_GRAPH {
            1.35 + 2.1 * rank
        } else {
            0.62 + 1.75 * rank.powf(1.5)
        };
        base * zoom * ps
    }

    /// Whether notes are cut from stone instead of being lights.
    fn has_stones(&self) -> bool {
        self.scene.shape != NoteShape::Circle
    }

    /// Whether a note is only a dot of stone.
    fn is_grain(&self, idx: usize) -> bool {
        if self.style == GraphStyle::SolarRings {
            // Only the planets have a shape there.
            return self.has_stones() && self.bodies[idx].planet.is_none();
        }
        self.has_stones() && self.bodies.len() > SMALL_GRAPH && self.bodies[idx].rank <= 0.42
    }

    /// Radius of a note's ball in pixels.
    fn bead(&self, idx: usize, ps: f32) -> f32 {
        if self.has_stones() {
            // One size for all of them in every graph. Only the zoom and small windows change it.
            let base = if self.is_grain(idx) { GRAIN } else { BLOCK * self.scene.shape.reach() };
            let room = (self.size.width.min(self.size.height) / 700.0).clamp(0.6, 1.2);
            return (base * room * self.camera.zoom.powf(0.6) * ps).max(0.8);
        }
        let rank = self.bodies[idx].rank;
        let base = if self.bodies.len() <= SMALL_GRAPH { 3.4 + 4.6 * rank } else { 1.25 + 4.0 * rank };
        let near = 1.0 / (1.0 - self.depth[idx] * perspective(self.style)).max(0.2);
        let room = (self.scale(&self.camera) / (self.camera.zoom * 330.0 * ps)).clamp(0.55, 1.5);
        (base * near * room.sqrt() * self.camera.zoom.powf(0.6) * ps).max(0.8)
    }

    /// Which notes keep their light while one is under the pointer.
    fn lit(&self) -> Vec<bool> {
        let mut is_lit = vec![false; self.bodies.len()];
        if let Some(active) = self.hovered {
            is_lit[active] = true;
            for &idx in &self.links {
                is_lit[idx] = true;
            }
        }
        is_lit
    }

    /// Notes as small things, the near ones in front of the far ones.
    fn add_beads(&mut self, look: &Look<'_>) {
        let ps = look.pixel_scale;
        let is_lit = self.lit();
        let fade_in = ease_out(self.entrance.min(1.0));
        let globes: Vec<(f32, f32)> = look.layout.globes.iter().map(|&(at, radius)| (self.project(self.turned(at)).1, radius)).collect();
        let mut order: Vec<usize> = (0..self.bodies.len()).collect();
        order.sort_by(|&a, &b| self.depth[a].total_cmp(&self.depth[b]));
        for idx in order {
            let (at, depth, body) = (self.screen[idx], self.depth[idx], self.bodies[idx]);
            let margin = 30.0 * ps;
            if at[0] < -margin || at[1] < -margin || at[0] > self.scene.width as f32 + margin || at[1] > self.scene.height as f32 + margin {
                continue;
            }
            let mut clear = clearness(depth);
            if let Some((middle, radius)) = globes.get(look.layout.group_of[idx]) {
                // The far side of its own globe is behind glass.
                clear = clear.max(0.45) * clearness((depth - middle) / radius * 0.9);
            }
            let dimmed = if is_lit[idx] { 1.0 } else { 1.0 - 0.80 * self.spotlight };
            let strength = clear * dimmed * fade_in;
            let radius = self.bead(idx, ps);
            self.scene.beads.push(Bead {
                at,
                radius,
                color: look.light(body.color, 0.95 * strength),
                is_grain: self.is_grain(idx),
            });
            if body.rank > 0.42 {
                self.scene.haze.add(at, radius * 2.6 + 3.0 * ps, look.light(body.color, 0.10 * strength));
            }
        }
    }

    /// A place of the layout after the turning of the scene.
    fn turned(&self, at: [f32; 3]) -> [f32; 3] {
        let (sin, cos) = self.spin.sin_cos();
        [at[0] * cos - at[1] * sin, at[0] * sin + at[1] * cos, at[2]]
    }

    /// Light along a bent line in space, with a spark that travels on it now and then.
    fn add_fiber(&mut self, look: &Look<'_>, from: [f32; 3], to: [f32; 3], pull: f32, color: Color, strength: f32, number: usize) {
        let ps = look.pixel_scale;
        let bend: [f32; 3] = std::array::from_fn(|i| (from[i] + to[i]) * 0.5 * (1.0 - pull));
        let ((a, near_a), (b, _), (c, near_c)) = (self.project(from), self.project(bend), self.project(to));
        let length = (c[0] - a[0]).hypot(c[1] - a[1]) + 1.0;
        let steps = (length / (1.5 * ps)).clamp(2.0, 900.0) as usize;
        let light = look.light(color, strength);
        // Only some of them carry a spark at a time.
        let phase = self.time * 0.16 + hash(number as i32, 0, 62) * 4.0;
        let spark = (phase.rem_euclid(4.0)).min(1.2) * 1.2 - 0.1;
        let is_sparking = look.motion == Motion::Full && phase.rem_euclid(4.0) < 1.0;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let u = 1.0 - t;
            let at = std::array::from_fn(|i| u * u * a[i] + 2.0 * u * t * b[i] + t * t * c[i]);
            let mut shown = clearness(near_a + (near_c - near_a) * t);
            if is_sparking {
                shown *= 1.0 + 7.0 * (-((t - spark) * 11.0).powi(2)).exp();
            }
            self.push_dot(at, 0.5 * ps, light.map(|channel| channel * shown));
        }
    }

    /// The links of the notes, thinned out evenly when there are many.
    fn add_net(&mut self, look: &Look<'_>, pull: f32, strength: f32) {
        let links = &look.layout.edges;
        let step = links.len().div_ceil(MAX_FIBERS).max(1);
        let shown = ((self.entrance - 0.5) * 2.0).clamp(0.0, 1.0) * (1.0 - 0.75 * self.spotlight);
        if shown <= 0.0 {
            return;
        }
        for (number, &(u, v)) in links.iter().step_by(step).enumerate() {
            let color = mix(self.bodies[u].color, self.bodies[v].color, 0.5);
            self.add_fiber(look, self.place(u), self.place(v), pull, color, strength * shown, number);
        }
    }

    fn add_brain(&mut self, look: &Look<'_>, scale: f32) {
        let shown = ease_out(self.entrance);
        // Every region glows softly in its color.
        const MOST: usize = 400;
        let step = self.bodies.len().div_ceil(MOST).max(1);
        let crowd = (1602.0 / self.bodies.len().max(1) as f32).clamp(0.4, 6.0) * step as f32;
        for idx in (0..self.bodies.len()).step_by(step) {
            let light = look.light(self.bodies[idx].color, 0.0075 * crowd * shown * clearness(self.depth[idx]));
            self.scene.haze.add(self.screen[idx], 0.075 * scale, light);
        }
        let is_small = self.bodies.len() <= SMALL_GRAPH;
        self.add_net(look, 0.35, if is_small { 0.42 } else { 0.17 });
    }

    fn add_globes(&mut self, look: &Look<'_>, scale: f32) {
        let shown = ease_out(self.entrance);
        if look.layout.globes.is_empty() {
            self.add_net(look, 0.06, 0.40);
            return;
        }
        for (group, &(center, radius)) in look.layout.globes.iter().enumerate() {
            let (at, depth) = self.project(self.turned(center));
            let near = 1.0 / (1.0 - depth * perspective(self.style)).max(0.2);
            let radius = radius * scale * near * shown;
            let color = look.folder_color(group);
            let light = clearness(depth) * shown * (1.0 - 0.5 * self.spotlight);
            self.scene.globes.push(Globe { at, radius, color: look.light(color, light) });
            self.scene.haze.add(at, radius * 0.62, look.light(color, 0.10 * light));
        }
        let most = look.layout.bundles.first().map_or(1, |bundle| bundle.2).max(1) as f32;
        let dim = 1.0 - 0.7 * self.spotlight;
        for (number, &(a, b, count)) in look.layout.bundles.iter().take(MAX_BRIDGES).enumerate() {
            let ends = [a, b].map(|group| look.layout.globes[group]);
            let along: [f32; 3] = std::array::from_fn(|i| ends[1].0[i] - ends[0].0[i]);
            let length = (along[0] * along[0] + along[1] * along[1] + along[2] * along[2]).sqrt().max(1e-4);
            // From surface to surface.
            let from = std::array::from_fn(|i| ends[0].0[i] + along[i] / length * ends[0].1);
            let to = std::array::from_fn(|i| ends[1].0[i] - along[i] / length * ends[1].1);
            let strength = (0.20 + 0.55 * (count as f32 / most).sqrt()) * shown * dim;
            let color = mix(look.folder_color(a), look.folder_color(b), 0.5);
            self.add_fiber(look, self.turned(from), self.turned(to), -0.18, color, strength, number);
        }
    }

    /// The fine points around the notes.
    fn add_motes(&mut self, look: &Look<'_>) {
        let ps = look.pixel_scale;
        let shown = ease_out(self.entrance);
        let dim = 1.0 - 0.6 * self.spotlight;
        let is_deep = has_beads(self.style);
        for i in 0..self.motes.len() {
            let (body, strength) = self.motes[i];
            let grown = Body { radius: body.radius * shown, ..body };
            let (at, depth) = self.project(self.orbit(&grown, (1.0 - shown) * 2.4));
            let clear = if is_deep { clearness(depth) } else { 1.0 };
            self.push_dot(at, 0.52 * ps, look.light(body.color, strength * dim * shown * clear));
        }
    }

    fn planet_radius(&self, idx: usize, place: usize, ps: f32) -> f32 {
        if self.has_stones() {
            return self.bead(idx, ps);
        }
        let share = 1.0 - place as f32 / PLANETS_PER_RING as f32;
        (2.6 + 5.4 * share.powi(2)) * self.camera.zoom.powf(0.6) * ps
    }

    fn add_notes(&mut self, look: &Look<'_>) {
        let ps = look.pixel_scale;
        let has_trails = matches!(self.style, GraphStyle::SolarRings | GraphStyle::BlackHole)
            && look.motion != Motion::Off;
        let fade_in = ease_out(self.entrance.min(1.0));
        let is_blurred = look.motion != Motion::Off;
        let is_lit = self.lit();
        // The sun is the note in the middle of the solar system.
        let sun = look.layout.core.filter(|_| self.style == GraphStyle::SolarRings);
        let mut order: Vec<usize> = (0..self.bodies.len()).filter(|&i| Some(i) != sun).collect();
        if self.has_stones() {
            // Stones cover each other, lights do not.
            order.sort_by(|&a, &b| self.depth[a].total_cmp(&self.depth[b]));
        }
        for idx in order {
            let body = self.bodies[idx];
            let at = self.screen[idx];
            let margin = 80.0 * ps;
            let is_near = at[0] > -margin
                && at[1] > -margin
                && at[0] < self.scene.width as f32 + margin
                && at[1] < self.scene.height as f32 + margin;
            if !is_near {
                continue;
            }
            let dimmed = if is_lit[idx] { 1.0 } else { 1.0 - 0.72 * self.spotlight };
            // Nearer notes are a little brighter, which makes the depth readable.
            let nearness = 1.0 + self.depth[idx] * 0.35;
            let strength = (0.72 + 3.0 * body.rank.powi(2)) * dimmed * nearness * fade_in;
            let sigma = self.sigma(idx, ps);
            let light = look.light(body.color, strength);

            if has_trails && self.entrance >= 1.0 {
                self.add_trail(&body, sigma, look.light(body.color, strength * 0.30));
            }
            if self.has_stones() {
                let clear = (0.55 + 0.45 * clearness(self.depth[idx])) * dimmed * fade_in;
                self.scene.beads.push(Bead {
                    at,
                    radius: self.bead(idx, ps),
                    color: look.light(body.color, 0.95 * clear),
                    is_grain: self.is_grain(idx),
                });
                if body.rank > 0.42 && self.style != GraphStyle::SolarRings {
                    self.scene.haze.add(at, sigma * 5.5 + 3.0 * ps, look.light(body.color, 0.10 * clear));
                }
                continue;
            }
            if let Some(place) = body.planet {
                let distance = body.radius.max(0.01);
                let to_sun = self.toward_middle(idx, distance);
                self.scene.balls.push(Ball {
                    at,
                    radius: self.planet_radius(idx, place, ps),
                    color: look.light(body.color, dimmed * fade_in),
                    toward_light: to_sun,
                    ring: if place == 1 { self.camera.pitch.sin().abs() * 0.6 } else { 0.0 },
                });
                continue;
            }
            let before = self.before[idx];
            let moved = (at[0] - before[0]).hypot(at[1] - before[1]);
            let from = if is_blurred && moved < 260.0 * ps { before } else { at };
            self.scene.stars.push(Star { from, to: at, sigma, light });
            if body.rank > 0.42 && self.style != GraphStyle::SolarRings {
                // The glare of a bright star: a wide soft halo.
                self.scene.haze.add(at, sigma * 5.5 + 3.0 * ps, look.light(body.color, strength * 0.045));
            }
        }
        self.add_glints(look, &is_lit);
    }

    /// Unit direction from a note to the middle: right, down, toward the viewer.
    fn toward_middle(&self, idx: usize, distance: f32) -> [f32; 3] {
        let middle = self.middle(&self.camera);
        let scale = self.scale(&self.camera) * distance;
        let at = self.screen[idx];
        let raw = [
            (middle[0] - at[0]) / scale,
            (middle[1] - at[1]) / scale,
            // Partly from the front, so the lit side stays in view.
            0.75 - self.depth[idx] / distance,
        ];
        let length = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt().max(1e-3);
        raw.map(|v| v / length)
    }

    /// The path a note just took, like on a photo with a long exposure.
    fn add_trail(&mut self, body: &Body, sigma: f32, light: Rgb) {
        let length = 0.30 / body.radius.max(0.2).sqrt();
        let mut newer = self.project(self.orbit(body, 0.0)).0;
        for part in 1..=TRAIL_PARTS {
            let share = part as f32 / TRAIL_PARTS as f32;
            let older = self.project(self.orbit(body, length * share)).0;
            let fade = (1.0 - share + 0.06).powf(1.7);
            self.scene.stars.push(Star {
                from: older,
                to: newer,
                sigma: (sigma * (1.0 - share * 0.55)).max(0.5),
                light: light.map(|c| c * fade),
            });
            newer = older;
        }
    }

    /// Fine rays on the few brightest stars, as a telescope shows them.
    fn add_glints(&mut self, look: &Look<'_>, is_lit: &[bool]) {
        if !matches!(self.style, GraphStyle::Galaxy | GraphStyle::StarMap) || look.is_paper() || self.has_stones() {
            return;
        }
        let ps = look.pixel_scale;
        let mut brightest: Vec<usize> = (0..self.bodies.len())
            .filter(|&i| self.bodies[i].rank > 0.5)
            .collect();
        brightest.sort_by(|&a, &b| self.bodies[b].rank.total_cmp(&self.bodies[a].rank));
        for &idx in brightest.iter().take(14) {
            let body = self.bodies[idx];
            let dimmed = if is_lit[idx] { 1.0 } else { 1.0 - 0.8 * self.spotlight };
            let shimmer = 0.85 + 0.15 * (self.time * 1.3 + idx as f32).sin();
            let reach = (5.0 + 13.0 * body.rank) * ps * self.camera.zoom.powf(0.3) * shimmer;
            let light = look.light(body.color, 0.5 * body.rank * dimmed * ease_out(self.entrance));
            let at = self.screen[idx];
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let steps = (reach / 1.1) as usize;
                for step in 1..=steps {
                    let far = step as f32 / steps as f32;
                    let spot = [at[0] + dx * reach * far, at[1] + dy * reach * far];
                    self.push_dot(spot, 0.55 * ps, light.map(|c| c * (1.0 - far).powi(2)));
                }
            }
        }
    }

    fn add_galaxy(&mut self, look: &Look<'_>, scale: f32) {
        let p = look.palette;
        let shown = ease_out(self.entrance);
        // The light of all the stars too faint to see, gathered from the real notes.
        let crowd = (1602.0 / self.bodies.len().max(1) as f32).clamp(0.4, 5.0);
        for idx in 0..self.bodies.len() {
            let body = self.bodies[idx];
            let light = look.light(body.color, 0.017 * crowd * shown);
            self.scene.haze.add(self.screen[idx], 0.050 * scale, light);
        }
        self.add_dust_lanes(scale, look.is_paper());

        // Old warm stars crowd in the middle.
        let middle = self.middle(&self.camera);
        let core = if look.is_paper() { p.warning } else { mix(p.warning, Color::WHITE, 0.52) };
        for (size, strength) in [(0.018, 1.5), (0.045, 0.62), (0.10, 0.26), (0.21, 0.10)] {
            let light = look.light(core, strength * shown);
            self.scene.haze.add(middle, (size * scale).max(HAZE_SCALE as f32), light);
        }
    }

    /// Dark clouds along the inner side of the arms, turning with them.
    fn add_dust_lanes(&mut self, scale: f32, is_paper: bool) {
        let camera = self.camera;
        let middle = self.middle(&camera);
        let (rise, _) = camera.pitch.sin_cos();
        let turn = camera.yaw + self.spin;
        let Haze { width, light, .. } = &mut self.scene.haze;
        let depth = if is_paper { 0.35 } else { 0.62 };
        for (i, pixel) in light.iter_mut().enumerate() {
            if pixel[0] + pixel[1] + pixel[2] < 0.004 {
                continue;
            }
            let x = ((i % *width) as f32 * HAZE_SCALE as f32 - middle[0]) / scale;
            let y = ((i / *width) as f32 * HAZE_SCALE as f32 - middle[1]) / (scale * if rise < 0.0 { rise.min(-0.1) } else { rise.max(0.1) });
            let radius = x.hypot(y).max(0.02);
            let angle = y.atan2(x) - turn;
            let wind = angle - ARM_WINDING * (radius / 0.12).ln();
            // Clouds are stretched along the arms, so they are looked up along the winding.
            let thick = clouds(wind / TAU, radius * 1.1 + 0.3);
            let fine = clouds(angle / TAU * 3.0, radius * 3.0);
            let cloud = ((thick * 0.62 + fine * 0.38 - 0.40) * 4.2).clamp(0.0, 1.0);
            let clear = 1.0 - cloud * depth * (radius * 5.0).min(1.0);
            for channel in &mut pixel[..3] {
                *channel *= clear;
            }
        }
    }

    fn add_sky(&mut self, look: &Look<'_>, scale: f32) {
        let ps = look.pixel_scale;
        let p = look.palette;
        let shown = ease_out(self.entrance);
        // The Milky Way crosses the sky behind the constellations.
        let middle = self.middle(&self.camera);
        let band = mix(p.series[0], p.text_primary, 0.35);
        for i in 0..150 {
            let along = i as f32 / 75.0 - 1.0;
            let across = noise(i, 71) * 0.16 + (along * 2.4).sin() * 0.10;
            let turn = self.spin + self.camera.yaw - 0.62;
            let (sin, cos) = turn.sin_cos();
            let reach = scale * 1.5;
            let at = [
                middle[0] + (along * cos - across * sin) * reach,
                middle[1] + (along * sin + across * cos) * reach,
            ];
            let thick = clouds(along * 0.8, across * 1.7 + 0.2);
            let light = look.light(band, 0.030 * thick * (1.0 - 0.5 * along.abs()) * shown);
            self.scene.haze.add(at, (0.05 + 0.07 * hash(i as i32, 0, 72)) * scale, light);
        }
        // The fine net of a sky chart.
        let net = look.light(p.text_quiet, 0.16 * shown);
        for ring in [0.36, 0.72, 1.08] {
            self.add_circle(ring, 0.5 * ps, net, 1.0);
        }
        for ray in 0..12 {
            let angle = TAU * ray as f32 / 12.0;
            let points = (scale * 0.96 / (3.2 * ps)) as usize;
            for step in 0..points {
                let radius = 0.12 + 0.96 * step as f32 / points as f32;
                let body = Body { radius, angle, height: 0.0, speed: 1.0, rank: 0.0, color: p.text_quiet, planet: None };
                let at = self.project(self.orbit(&body, 0.0)).0;
                self.push_dot(at, 0.45 * ps, net);
            }
        }
        for idx in 0..self.bodies.len() {
            let body = self.bodies[idx];
            let light = look.light(body.color, 0.0050 * shown);
            self.scene.haze.add(self.screen[idx], 0.055 * scale, light);
        }
        // Lines grow out of the first star when the map opens.
        let drawn = ((self.entrance - 0.45) / 0.55).clamp(0.0, 1.0);
        let dim = 1.0 - 0.65 * self.spotlight;
        for link in 0..look.layout.star_links.len() {
            let (a, b) = look.layout.star_links[link];
            let (from, to) = (self.screen[a], self.screen[b]);
            let light = look.light(self.bodies[a].color, 0.85 * dim);
            self.add_line(from, to, drawn, 0.6 * ps, light);
        }
    }

    /// A thin line that stops short of the stars it joins.
    fn add_line(&mut self, from: [f32; 2], to: [f32; 2], drawn: f32, sigma: f32, light: Rgb) {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = dx.hypot(dy);
        let gap = 5.0 * sigma / 0.55;
        if length < gap * 2.5 || drawn <= 0.0 {
            return;
        }
        let steps = ((length - gap * 2.0) / (sigma * 1.8)).ceil() as usize;
        for step in 0..=steps {
            let t = step as f32 / steps.max(1) as f32;
            if t > drawn {
                break;
            }
            let at = (gap + (length - gap * 2.0) * t) / length;
            self.push_dot([from[0] + dx * at, from[1] + dy * at], sigma, light);
        }
    }

    /// A circle in the plane of the scene. `spacing` thins it out into dots.
    fn add_circle(&mut self, radius: f32, sigma: f32, light: Rgb, spacing: f32) {
        let around = TAU * radius * self.scale(&self.camera);
        let points = (around / (sigma * 2.2 * spacing)).clamp(24.0, 3600.0) as usize;
        for i in 0..points {
            let angle = TAU * i as f32 / points as f32;
            let (at, depth) = self.project([radius * angle.cos(), radius * angle.sin(), 0.0]);
            let near = 1.0 + depth * 0.5;
            self.push_dot(at, sigma, light.map(|c| c * near));
        }
    }

    fn add_orbits(&mut self, look: &Look<'_>, scale: f32) {
        let ps = look.pixel_scale;
        let p = look.palette;
        let shown = ease_out(self.entrance);
        for ring in look.layout.rings.clone() {
            self.add_circle(ring * shown, 0.5 * ps, look.light(p.text_quiet, 0.24 * shown), 1.0);
        }
        let middle = self.middle(&self.camera);
        let color = mix(p.warning, p.danger, 0.18);
        let breathe = 1.0 + 0.05 * (self.time * 0.8).sin();
        for (size, strength) in [(1.25, 0.60), (2.3, 0.20), (4.6, 0.05), (9.0, 0.014)] {
            let light = look.light(color, strength * shown * breathe);
            self.scene.haze.add(middle, size * SUN_RADIUS * scale, light);
        }
        self.scene.sun = Some(Sun {
            at: middle,
            radius: SUN_RADIUS * scale * shown,
            color: look.light(color, 1.0),
            time: self.time,
        });
    }

    fn add_hole(&mut self, look: &Look<'_>, scale: f32) {
        let p = look.palette;
        let shown = ease_out(self.entrance);
        let unit = HOLE_UNIT * scale;
        let heat = if look.is_paper() {
            Heat {
                cool: look.light(p.warning, 0.6),
                warm: look.light(p.warning, 1.0),
                hot: look.light(p.danger, 1.2),
            }
        } else {
            Heat {
                cool: look.light(mix(p.danger, p.warning, 0.35), 0.62),
                warm: look.light(p.warning, 1.0),
                hot: look.light(mix(p.warning, Color::WHITE, 0.72), 1.25),
            }
        };
        self.hole.prepare(unit, self.camera.pitch);
        let middle = self.middle(&self.camera);
        self.hole.shine(&mut self.scene.plate, middle, unit, self.time, &heat);
        for light in &mut self.scene.plate.light {
            for channel in &mut light[..3] {
                *channel *= shown;
            }
        }
        // Light of the disk spilling into the lens. Wider than tall, like the disk.
        for i in -4..=4 {
            let side = i as f32 / 4.0;
            let at = [middle[0] + side * 7.0 * unit, middle[1] + 0.4 * unit];
            let strength = 0.10 * (1.0 - side * side * 0.7) * shown;
            self.scene.haze.add(at, 2.6 * unit, look.light(p.warning, strength));
        }
    }

    /// Curved light from the note under the pointer to the notes it links to.
    fn add_links(&mut self, look: &Look<'_>) {
        let Some(active) = self.hovered else {
            return;
        };
        let ps = look.pixel_scale;
        let from = self.screen[active];
        let middle = self.middle(&self.camera);
        let few = (24.0 / self.links.len().max(1) as f32).clamp(0.32, 1.0);
        let accent = mix(look.palette.accent, look.palette.text_primary, 0.2);
        for number in 0..self.links.len().min(MAX_LINKS) {
            let to = self.screen[self.links[number]];
            let half = [(from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5];
            // Bent toward the middle, so many links gather into strands.
            let bend = [
                half[0] + (middle[0] - half[0]) * 0.28,
                half[1] + (middle[1] - half[1]) * 0.28,
            ];
            let length = (to[0] - from[0]).hypot(to[1] - from[1]);
            let steps = (length / (1.25 * ps)).clamp(2.0, 700.0) as usize;
            let pulse = (self.time * 0.55 + hash(number as i32, 0, 61)).fract() * 1.3 - 0.15;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let u = 1.0 - t;
                let at = [
                    u * u * from[0] + 2.0 * u * t * bend[0] + t * t * to[0],
                    u * u * from[1] + 2.0 * u * t * bend[1] + t * t * to[1],
                ];
                let glow = if look.motion == Motion::Full {
                    1.5 * (-((t - pulse) * 13.0).powi(2)).exp()
                } else {
                    0.0
                };
                let strength = (0.34 + glow) * few * self.spotlight;
                self.push_dot(at, 0.6 * ps, look.light(accent, strength));
            }
        }
    }

    /// Rings around the newest notes, which breathe slowly.
    fn add_marks(&mut self, look: &Look<'_>) {
        let ps = look.pixel_scale;
        let count = self.bodies.len();
        for (number, &idx) in look.marks.iter().enumerate().filter(|(_, idx)| **idx < count) {
            let wave = if look.motion == Motion::Full { (self.time * 1.6 + number as f32).sin() } else { 0.0 };
            let radius = self.sigma(idx, ps) * 2.2 + (5.0 + 1.6 * wave) * ps;
            let strength = clearness(self.depth[idx]) * ease_out(self.entrance) * (1.0 - 0.6 * self.spotlight);
            let light = look.light(look.palette.text_primary, 1.1 * strength);
            let at = self.screen[idx];
            for i in 0..60 {
                let angle = TAU * i as f32 / 60.0;
                self.push_dot([at[0] + radius * angle.cos(), at[1] + radius * angle.sin()], 0.55 * ps, light);
            }
        }
    }

    /// A thin ring around the open note and the one under the pointer.
    fn add_marker(&mut self, look: &Look<'_>) {
        let ps = look.pixel_scale;
        let accent = look.palette.accent;
        for (idx, strength) in [(look.selected, 1.0), (self.hovered, 1.5)] {
            let Some(idx) = idx.filter(|&i| i < self.bodies.len()) else {
                continue;
            };
            let at = self.screen[idx];
            let planet = self.bodies[idx].planet.map(|place| self.planet_radius(idx, place, ps));
            let radius = planet.unwrap_or(self.sigma(idx, ps) * 2.2) + 5.0 * ps;
            for i in 0..56 {
                let angle = TAU * i as f32 / 56.0;
                let spot = [at[0] + radius * angle.cos(), at[1] + radius * angle.sin()];
                self.push_dot(spot, 0.6 * ps, look.light(accent, strength));
            }
            if planet.is_none() && !has_beads(self.style) {
                self.push_dot(at, self.sigma(idx, ps), look.light(accent, strength));
            }
        }
    }
}

/// The moving graph.
pub struct SpaceView<'a> {
    pub layout: &'a GraphLayout,
    pub selected_path: Option<&'a Path>,
    pub marks: &'a [usize],
    pub palette: theme::PaletteTokens,
    pub pixel_scale: f32,
    pub motion: Motion,
    pub place: Place,
    pub inset: Inset,
    /// On a page that scrolls, the wheel zooms only after a click on the graph.
    pub is_on_scrolled_page: bool,
}

/// Lets a picture end in the color of the page instead of at an edge.
fn fade_edges(pixels: &mut [u32], width: usize, page: Color, reach: f32) {
    let height = pixels.len() / width.max(1);
    let page = [page.b, page.g, page.r, 1.0].map(|part| part * 255.0);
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

impl<'a> From<SpaceView<'a>> for Element<'a, Message> {
    fn from(view: SpaceView<'a>) -> Self {
        Element::new(view)
    }
}

impl SpaceView<'_> {
    /// Picture pixels per logical one.
    fn picture_scale(&self, size: Size) -> f32 {
        let pixels = size.width * size.height * self.pixel_scale * self.pixel_scale;
        self.pixel_scale * (MAX_PIXELS / pixels.max(1.0)).sqrt().min(1.0)
    }

    fn look(&self, size: Size) -> Look<'_> {
        Look {
            layout: self.layout,
            selected: self
                .selected_path
                .and_then(|path| self.layout.nodes.iter().position(|n| n.path == path)),
            palette: self.palette,
            pixel_scale: self.picture_scale(size),
            motion: self.motion,
            place: self.place,
            marks: self.marks,
        }
    }

    /// Names to show, most important first: `(text, position, size, color)`.
    fn labels(&self, space: &Space) -> Vec<(String, Rectangle, f32, Color)> {
        let p = self.palette;
        let look = self.look(space.size);
        let ps = look.pixel_scale;
        let mut taken = LabelAreas::default();
        let mut labels = Vec::new();
        let mut add = |text: String, x: f32, y: f32, size: f32, color: Color| {
            // Names near the edge move in. Those of notes out of sight are left out, because
            // text outside the graph would stay behind on the panels next to it.
            let half = text.chars().count() as f32 * size * 0.3 + 6.0;
            let (x, top) = (x / ps, y / ps);
            let is_free = match self.place {
                Place::Home => x + half <= space.size.width - self.inset.right && (x - half > HOME_NUMBER.width || top > HOME_NUMBER.height) && top >= 4.0,
                Place::Example => top >= 0.0,
            };
            let is_visible = is_free
                && (0.0..=space.size.width).contains(&x)
                && top + size * 1.5 <= space.size.height;
            if !is_visible || half * 2.0 > space.size.width {
                return;
            }
            let x = x.clamp(half, space.size.width - half);
            if let Some(area) = taken.claim(x, top, &text, size) {
                labels.push((text, area, size, color));
            }
        };
        let below = |idx: usize| {
            let at = space.screen[idx];
            let size = match space.bodies[idx].planet {
                Some(place) => space.planet_radius(idx, place, ps),
                None => space.sigma(idx, ps) * 2.2,
            };
            (at[0], at[1] + size + 8.0 * ps)
        };
        let name = |idx: usize, max: usize| truncate_label(&self.layout.nodes[idx].label, max);
        let is_small = space.bodies.len() <= SMALL_GRAPH;

        if let Some(active) = space.hovered {
            let (x, y) = below(active);
            add(name(active, 48), x, y, 13.0, p.text_primary);
            if space.links.len() <= 14 || space.camera.zoom > 2.0 {
                for &idx in space.links.iter().take(30) {
                    let (x, y) = below(idx);
                    add(name(idx, 26), x, y, 11.0, p.text_primary);
                }
            }
            return labels;
        }
        if space.entrance < 0.8 {
            return labels;
        }
        if let Some(open) = look.selected {
            let (x, y) = below(open);
            add(name(open, 40), x, y, 12.0, p.text_primary);
        }
        for &idx in self.marks.iter().filter(|&&idx| idx < space.bodies.len() && space.depth[idx] > -0.35) {
            let (x, y) = below(idx);
            add(name(idx, 26), x, y, 11.0, p.text_primary);
        }
        if let Some(core) = self.layout.core {
            let middle = space.middle(&space.camera);
            let gap = if self.layout.style == GraphStyle::SolarRings {
                SUN_RADIUS * space.scale(&space.camera) + 8.0 * ps
            } else {
                15.0 * ps
            };
            add(name(core, 32), middle[0], middle[1] + gap, 12.0, p.text_primary);
        }
        if self.layout.style == GraphStyle::SolarRings {
            // Folders circle the sun here, so the planets carry the names.
            for place in 0..2 {
                for idx in (0..space.bodies.len()).filter(|&i| space.bodies[i].planet == Some(place)) {
                    let (x, y) = below(idx);
                    add(name(idx, 24), x, y, 11.0, mix(p.text_muted, p.text_primary, 0.5));
                }
            }
        } else if !self.layout.globes.is_empty() {
            for (group, &(center, radius)) in self.layout.groups.iter().zip(&self.layout.globes) {
                let (at, depth) = space.project(space.turned(center));
                let near = 1.0 / (1.0 - depth * perspective(space.style)).max(0.2);
                let radius = radius * space.scale(&space.camera) * near;
                let text = format!("{} · {}", truncate_label(&group.label, 24), group.count);
                let color = mix(p.text_quiet, p.text_primary, clearness(depth).min(1.0));
                add(text, at[0], at[1] - radius - 19.0 * ps, 12.0, color);
            }
        } else if !is_small {
            let mut sums = vec![[0.0_f32; 2]; self.layout.groups.len()];
            let mut depths = vec![0.0_f32; self.layout.groups.len()];
            let mut labelled = 0;
            for ((at, depth), &group) in space.screen.iter().zip(&space.depth).zip(&self.layout.group_of) {
                depths[group] += depth;
                sums[group][0] += at[0];
                sums[group][1] += at[1];
            }
            let shown = if self.layout.style == GraphStyle::StarMap { 24 } else { 7 };
            for (group, sum) in self.layout.groups.iter().zip(&sums).take(shown) {
                let count = group.count.max(1) as f32;
                let number = labelled;
                labelled += 1;
                if self.layout.style == GraphStyle::BrainMap && depths[number] / count < -0.15 {
                    continue;
                }
                let mut at = [sum[0] / count, sum[1] / count];
                if self.layout.style == GraphStyle::StarMap {
                    // Under the constellation instead of across it.
                    at[1] += (count.sqrt() * 1.1 + 1.5) * self.layout.star_unit * space.scale(&space.camera);
                } else {
                    at[1] -= 8.0 * ps;
                }
                add(truncate_label(&group.label, 24), at[0], at[1], 12.0, mix(p.text_muted, p.text_primary, 0.6));
            }
        }
        if is_small || space.camera.zoom > 2.4 {
            let mut order: Vec<usize> = (0..space.bodies.len())
                .filter(|&i| {
                    let at = space.screen[i];
                    at[0] > 0.0
                        && at[1] > 0.0
                        && at[0] < space.scene.width as f32
                        && at[1] < space.scene.height as f32
                })
                .collect();
            order.sort_by(|&a, &b| {
                space.bodies[b].rank.total_cmp(&space.bodies[a].rank).then(a.cmp(&b))
            });
            for idx in order.into_iter().take(36) {
                let (x, y) = below(idx);
                add(name(idx, 22), x, y, 11.0, p.text_muted);
            }
        }
        labels
    }
}

impl Widget<Message, Theme, Renderer> for SpaceView<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RefCell<Space>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(RefCell::new(Space::default()))
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        // Scrolled out of sight, nothing has to move.
        if !bounds.intersects(viewport) {
            return;
        }
        let look = self.look(bounds.size());
        let ps = look.pixel_scale;
        let space = tree.state.downcast_mut::<RefCell<Space>>().get_mut();
        if space.size != bounds.size() || space.inset != self.inset {
            space.size = bounds.size();
            space.inset = self.inset;
            space.before.iter_mut().for_each(|at| *at = [f32::NAN; 2]);
            space.needs_frame = true;
        }
        let relative = cursor.position().map(|at| Point::new(at.x - bounds.x, at.y - bounds.y));
        let inside = cursor.position_in(bounds);

        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                space.sync(&look);
                let next = space.advance(*now, &look);
                if space.needs_frame && space.size.width >= 1.0 && space.size.height >= 1.0 {
                    space.draw_frame(&look);
                }
                if let Some(next) = next {
                    shell.request_redraw_at(next);
                }
                return;
            }
            Event::Window(window::Event::Focused) => space.is_focused = true,
            Event::Window(window::Event::Unfocused) => space.is_focused = false,
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if !self.is_on_scrolled_page || space.is_grabbed => {
                let Some(at) = inside else {
                    return;
                };
                let lines = match *delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 50.0,
                };
                let zoom = (space.target.zoom * 1.16_f32.powf(lines)).clamp(MIN_ZOOM, MAX_ZOOM);
                // The point under the pointer stays where it is.
                let ratio = zoom / space.target.zoom;
                let middle = space.middle(&Camera { pan: [0.0; 2], ..space.target });
                let from_middle = [at.x * ps - middle[0], at.y * ps - middle[1]];
                for i in 0..2 {
                    let pan = &mut space.target.pan[i];
                    *pan = from_middle[i] - (from_middle[i] - *pan) * ratio;
                }
                space.target.zoom = zoom;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let Some(at) = inside else {
                    return;
                };
                space.drag = Some(match button {
                    mouse::Button::Left => Drag::Turn,
                    mouse::Button::Right | mouse::Button::Middle => Drag::Move,
                    _ => return,
                });
                space.is_grabbed = true;
                space.whirl = [0.0; 2];
                space.last_turn = None;
                space.pressed = (*button == mouse::Button::Left)
                    .then(|| space.note_at(at, ps))
                    .flatten();
                let now = Instant::now();
                let is_double = space.last_press.replace(now).is_some_and(|last| now.duration_since(last) < DOUBLE_CLICK);
                if is_double && *button == mouse::Button::Left && space.pressed.is_none() {
                    // Back to the first view, the short way around.
                    let first = home(space.style);
                    let turns = ((space.target.yaw - first.yaw) / TAU).round();
                    space.target = Camera { yaw: first.yaw + turns * TAU, ..first };
                }
                space.drag_start = at;
                space.drag_last = at;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle,
            )) => {
                if space.drag.take().is_none() {
                    return;
                }
                // Held still before it was let go: no throw.
                if space.last_turn.is_none_or(|last| last.elapsed() > Duration::from_millis(80)) {
                    space.whirl = [0.0; 2];
                }
                if let (Some(idx), Some(at)) = (space.pressed.take(), relative)
                    && self.place != Place::Example
                    && at.distance(space.drag_start) < CLICK_DISTANCE
                    && let Some(node) = self.layout.nodes.get(idx)
                {
                    shell.publish(Message::OpenGraphNode(node.path.clone()));
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => match (space.drag, relative) {
                (Some(drag), Some(at)) => {
                    let (dx, dy) = (at.x - space.drag_last.x, at.y - space.drag_last.y);
                    space.drag_last = at;
                    if space.pressed.is_some() && at.distance(space.drag_start) < CLICK_DISTANCE {
                        return;
                    }
                    match drag {
                        Drag::Move => {
                            space.target.pan[0] += dx * ps;
                            space.target.pan[1] += dy * ps;
                        }
                        Drag::Turn => {
                            let turn = [-dx * 0.006, dy * 0.005];
                            space.target.yaw += turn[0];
                            space.target.pitch = (space.target.pitch + turn[1]).clamp(-PI / 2.0, PI / 2.0);
                            let now = Instant::now();
                            let secs = space.last_turn.replace(now).map_or(0.016, |last| now.duration_since(last).as_secs_f32()).clamp(0.004, 0.1);
                            for (speed, turn) in space.whirl.iter_mut().zip(turn) {
                                *speed = (*speed * 0.6 + turn / secs * 0.4).clamp(-6.0, 6.0);
                            }
                        }
                    }
                    space.set_hovered(None, self.layout);
                }
                _ => {
                    if inside.is_none() {
                        space.is_grabbed = false;
                    }
                    let next = inside.and_then(|at| space.note_at(at, ps));
                    if next == space.hovered && inside.is_none() {
                        return;
                    }
                    space.set_hovered(next, self.layout);
                }
            },
            Event::Mouse(mouse::Event::CursorLeft) => space.set_hovered(None, self.layout),
            _ => return,
        }
        space.last_input = Some(Instant::now());
        shell.request_redraw();
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let space = tree.state.downcast_ref::<RefCell<Space>>().borrow();
        if space.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if !cursor.is_over(layout.bounds()) {
            mouse::Interaction::None
        } else if space.hovered.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::Grab
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        // A layer has to stay inside the part of the page that is scrolled into sight.
        let Some(shown) = bounds.intersection(viewport) else {
            return;
        };
        let space = tree.state.downcast_ref::<RefCell<Space>>().borrow();
        let Some(picture) = &space.picture else {
            return;
        };
        renderer.draw_picture(picture, bounds);
        renderer.with_layer(shown, |renderer| {
            for (content, area, size, color) in self.labels(&space) {
                // A dark twin just below keeps names readable on bright stars.
                let shade = Color { a: 0.85, ..self.palette.canvas };
                for (offset, color) in [(1.0, shade), (0.0, color)] {
                    let text = text::Text {
                        content: content.clone(),
                        bounds: Size::new(f32::INFINITY, size * 1.4),
                        size: Pixels(size),
                        line_height: text::LineHeight::default(),
                        font: Font::DEFAULT,
                        align_x: text::Alignment::Center,
                        align_y: iced::alignment::Vertical::Top,
                        shaping: text::Shaping::Advanced,
                        wrapping: text::Wrapping::None,
                    };
                    let at = Point::new(
                        bounds.x + area.center_x() + offset * 0.6,
                        bounds.y + area.y + offset,
                    );
                    renderer.fill_text(text, at, color, shown);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::KnowledgeGraph;
    use crate::ui::graph_view;
    use std::path::PathBuf;

    const STYLES: [GraphStyle; 6] = GraphStyle::ALL;

    fn layout(count: usize, style: GraphStyle) -> GraphLayout {
        let contents: Vec<(PathBuf, String)> = (0..count)
            .map(|i| (PathBuf::from(format!("v/F{}/N{i}.md", i % 5)), "[[N0]] [[N1]]".to_string()))
            .collect();
        let mut graph = KnowledgeGraph::new();
        graph.rebuild(&contents);
        let notes: Vec<PathBuf> = contents.into_iter().map(|(p, _)| p).collect();
        graph_view::styled_layout(&notes, &graph, style, None)
    }

    fn look(layout: &GraphLayout, motion: Motion) -> Look<'_> {
        Look {
            layout,
            selected: Some(0).filter(|_| !layout.nodes.is_empty()),
            palette: theme::palette(theme::ThemePreset::ObsidianDark),
            pixel_scale: 1.0,
            motion,
            place: Place::Example,
            marks: &[0],
        }
    }

    fn run(space: &mut Space, look: &Look<'_>, from: Instant, secs: f32) -> Instant {
        let mut now = from;
        for _ in 0..(secs / 0.033) as usize {
            now += Duration::from_millis(33);
            space.sync(look);
            space.advance(now, look);
        }
        now
    }

    #[test]
    fn every_style_draws_at_any_size() {
        for style in STYLES {
            for count in [1, 30, 400] {
                let layout = layout(count, style);
                let look = look(&layout, Motion::Full);
                let mut space = Space { size: Size::new(220.0, 160.0), ..Space::default() };
                for at in [0.1, 0.6, 1.4] {
                    run(&mut space, &look, Instant::now(), at);
                    space.set_hovered(Some(0), &layout);
                    space.draw_frame(&look);
                    assert!(space.picture.is_some());
                    assert!(space.screen.iter().flatten().all(|v| v.is_finite()), "{style:?}");
                    space.set_hovered(None, &layout);
                }
            }
        }
    }

    #[test]
    fn the_scene_rests_when_nobody_watches() {
        let layout = layout(40, GraphStyle::Galaxy);
        let look = look(&layout, Motion::Full);
        let mut space = Space { size: Size::new(100.0, 100.0), ..Space::default() };
        let now = run(&mut space, &look, Instant::now(), 4.0);
        assert!(space.spin > 0.0 && space.flow > 0.9);

        space.is_focused = false;
        let now = run(&mut space, &look, now, 4.0);
        let spin = space.spin;
        assert_eq!(space.advance(now + Duration::from_millis(33), &look), None, "no more frames");
        assert_eq!(space.spin, spin);

        space.is_focused = true;
        space.last_input = Some(now);
        let later = now + REST_AFTER + Duration::from_secs(1);
        let later = run(&mut space, &look, later, 4.0);
        assert_eq!(space.advance(later + Duration::from_millis(33), &look), None);
    }

    #[test]
    fn pointing_at_a_note_stops_the_orbits() {
        let layout = layout(40, GraphStyle::SolarRings);
        let look = look(&layout, Motion::Full);
        let mut space = Space { size: Size::new(100.0, 100.0), ..Space::default() };
        let now = run(&mut space, &look, Instant::now(), 3.0);
        space.set_hovered(Some(1), &layout);
        let now = run(&mut space, &look, now, 4.0);
        let spin = space.spin;
        run(&mut space, &look, now, 1.0);
        assert_eq!(space.spin, spin);
    }

    #[test]
    fn motion_off_is_still_and_calm_only_answers() {
        let layout = layout(40, GraphStyle::BlackHole);
        for motion in [Motion::Off, Motion::Calm] {
            let look = look(&layout, motion);
            let mut space = Space { size: Size::new(100.0, 100.0), ..Space::default() };
            space.sync(&look);
            assert_eq!(space.entrance == 1.0, motion == Motion::Off);
            let now = run(&mut space, &look, Instant::now(), 3.0);
            assert_eq!(space.spin, 0.0);
            assert_eq!(space.advance(now + Duration::from_millis(33), &look), None);
        }
    }

    #[test]
    fn switching_the_style_keeps_notes_where_they_were_at_first() {
        let (galaxy, map) = (layout(60, GraphStyle::Galaxy), layout(60, GraphStyle::StarMap));
        let mut space = Space { size: Size::new(100.0, 100.0), ..Space::default() };
        let look_a = look(&galaxy, Motion::Full);
        run(&mut space, &look_a, Instant::now(), 3.0);
        let before: Vec<_> = (0..60).map(|i| space.place(i)).collect();
        space.sync(&look(&map, Motion::Full));
        let after: Vec<_> = (0..60).map(|i| space.place(i)).collect();
        for (a, b) in before.iter().zip(&after) {
            assert!((a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4);
        }
    }

    #[test]
    fn names_stay_inside_the_graph() {
        for style in STYLES {
            let layout = layout(400, style);
            let view = SpaceView {
                layout: &layout,
                selected_path: None,
                palette: theme::palette(theme::ThemePreset::ObsidianDark),
                pixel_scale: 1.0,
                motion: Motion::Off,
                place: Place::Example,
                inset: Inset::default(),
                marks: &[0],
                is_on_scrolled_page: false,
            };
            let size = Size::new(600.0, 500.0);
            let mut space = Space { size, ..Space::default() };
            space.sync(&view.look(size));
            for (zoom, pan) in [(1.0, [0.0, 0.0]), (4.0, [900.0, -300.0]), (9.0, [-700.0, 800.0])] {
                space.camera = Camera { zoom, pan, ..home(style) };
                space.draw_frame(&view.look(size));
                for (text, area, _, _) in view.labels(&space) {
                    let is_inside = area.x >= -1.0
                        && area.y >= 0.0
                        && area.x + area.width <= size.width + 1.0
                        && area.y + area.height <= size.height;
                    assert!(is_inside, "{style:?} {text} {area:?}");
                }
            }
        }
    }

    #[test]
    fn the_scene_keeps_clear_of_what_lies_on_it() {
        let layout = layout(400, GraphStyle::BrainMap);
        let inset = Inset { right: 300.0, ..Inset::default() };
        let look = Look { place: Place::Home, ..look(&layout, Motion::Off) };
        let mut space = Space { size: Size::new(1000.0, 600.0), inset, ..Space::default() };
        space.sync(&look);
        space.draw_frame(&look);
        assert!(space.screen.iter().all(|at| at[0] > 0.0 && at[0] < 710.0 && at[1] > 0.0 && at[1] < 600.0));
    }

    #[test]
    fn a_thrown_scene_turns_on_and_stops() {
        let layout = layout(40, GraphStyle::BrainMap);
        let look = look(&layout, Motion::Calm);
        let mut space = Space { size: Size::new(100.0, 100.0), ..Space::default() };
        let now = run(&mut space, &look, Instant::now(), 3.0);
        space.whirl = [2.0, 9.0];
        let before = space.camera.yaw;
        let now = run(&mut space, &look, now, 5.0);
        assert!(space.camera.yaw > before + 0.4 && space.camera.pitch <= PI / 2.0);
        assert_eq!(space.advance(now + Duration::from_millis(33), &look), None);
    }

    #[test]
    fn motion_ids_roundtrip() {
        for motion in Motion::ALL {
            assert_eq!(Motion::from_id(motion.id()), motion);
        }
        assert_eq!(Motion::from_id("x"), Motion::Full);
    }
}
