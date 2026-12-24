//! A ray-traced black hole.
//!
//! For every pixel a ray of light is followed backward through curved space. That is why the
//! far side of the glowing disk appears above and below the dark middle. The paths only
//! depend on the viewing angle, so they are traced once and reused while the disk turns.
//!
//! Lengths are in Schwarzschild radii: the horizon is at `1.0`.

use std::f32::consts::TAU;

use super::light::{Plate, Rgb, clouds};

/// Inner edge of the disk: the last stable orbit.
const DISK_INNER: f32 = 3.0;
const DISK_OUTER: f32 = 9.5;
/// Half size of the traced picture.
const HALF_WIDTH: f32 = 11.0;
const HALF_HEIGHT: f32 = 7.0;

/// Seen from above, the disk is as high as wide.
fn half_height(elevation: f32) -> f32 {
    HALF_HEIGHT.max(HALF_WIDTH * elevation.sin().abs() + 1.0).min(HALF_WIDTH)
}
/// The picture is traced with at most this many pixels and smoothed when shown larger.
const MAX_CELLS: f32 = 84_000.0;
const THREADS: usize = 4;
/// Rays per side of a pixel at the rim.
const RIM_RAYS: usize = 4;
/// Seconds after which the gas pattern starts over, hidden by a cross-fade.
const FLOW_PERIOD: f32 = 26.0;

/// Where a ray crosses the disk.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Crossing {
    radius: f32,
    angle: f32,
    /// Brightening from gas moving toward the viewer and from gravity.
    boost: f32,
    /// Turning speed of the gas.
    speed: f32,
    /// From `1.0` at the inner edge toward `0.0` far out.
    hotness: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Ray {
    crossings: [Crossing; 2],
    is_captured: bool,
}

impl Ray {
    /// Rays of different kinds next to each other make a hard edge.
    fn kind(&self) -> (bool, bool) {
        (self.is_captured, self.crossings[1].radius > 0.0)
    }
}

/// Traced rays for one size and viewing angle.
#[derive(Default)]
pub struct BlackHole {
    rays: Vec<Ray>,
    /// Pixels at the rim of the dark middle, where the light changes too fast for one ray.
    rim: Vec<(usize, [Ray; RIM_RAYS * RIM_RAYS])>,
    width: usize,
    height: usize,
    half_height: f32,
    key: (u32, u32),
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Follows the ray through picture position `(x, y)`, seen from `elevation` above the disk.
fn trace(x: f32, y: f32, elevation: f32) -> Ray {
    const START: f32 = 15.0;
    let (sin, cos) = elevation.sin_cos();
    // The viewer is far away in +y, looking down at the disk in the x-y plane.
    let mut at = [x, START * cos + y * sin, START * sin - y * cos];
    let mut toward = [0.0, -cos, -sin];
    let spin = cross(at, toward);
    let spin = dot(spin, spin);
    let mut ray = Ray::default();
    let mut found = 0;
    for _ in 0..400 {
        let distance_sq = dot(at, at);
        let distance = distance_sq.sqrt();
        if distance < 1.02 {
            ray.is_captured = true;
            break;
        }
        if distance > START + 4.0 && dot(at, toward) > 0.0 {
            break;
        }
        let step = (distance * 0.055).clamp(0.03, 0.6);
        // Exact light bending around a black hole that does not turn.
        let pull = -1.5 * spin / (distance_sq * distance_sq * distance);
        let before = at;
        for i in 0..3 {
            toward[i] += at[i] * pull * step;
            at[i] += toward[i] * step;
        }
        if before[2] * at[2] < 0.0 {
            let t = before[2] / (before[2] - at[2]);
            let (cx, cy) = (before[0] + (at[0] - before[0]) * t, before[1] + (at[1] - before[1]) * t);
            let radius = cx.hypot(cy);
            if (DISK_INNER..DISK_OUTER).contains(&radius) {
                ray.crossings[found] = Crossing {
                    radius,
                    angle: cy.atan2(cx),
                    boost: boost(radius, [cx, cy], toward),
                    speed: 7.5 / radius.powf(1.5),
                    hotness: (DISK_INNER / radius).powf(1.1),
                };
                found += 1;
                if found == ray.crossings.len() {
                    break;
                }
            }
        }
    }
    ray
}

fn boost(radius: f32, at: [f32; 2], toward: [f32; 3]) -> f32 {
    let speed = (0.5 / (radius - 1.0)).sqrt().min(0.7);
    let length = dot(toward, toward).sqrt();
    // Rays are followed backward, so light travels against `toward`.
    let along = (at[1] * toward[0] - at[0] * toward[1]) / (radius * length);
    let gravity = (1.0 - 1.5 / radius).max(0.05).sqrt();
    (gravity / (1.0 - speed * along)).powf(3.2)
}

/// Colors of the disk from its cool rim to its hot inner edge.
pub struct Heat {
    pub cool: Rgb,
    pub warm: Rgb,
    pub hot: Rgb,
}

impl Heat {
    fn at(&self, heat: f32) -> Rgb {
        let heat = heat.clamp(0.0, 1.0);
        let (from, to, t) = if heat < 0.5 {
            (self.cool, self.warm, heat * 2.0)
        } else {
            (self.warm, self.hot, heat * 2.0 - 1.0)
        };
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t)
    }
}

/// Density of the gas: long streaks along the orbits, broken up by clouds.
fn gas(crossing: &Crossing, time: f32) -> f32 {
    let Crossing { radius, angle, speed, .. } = *crossing;
    let mut density = 0.0;
    // Inner gas laps outer gas and would wind up into thin rings. Two patterns, half a
    // period apart, fade into each other before that happens.
    for shift in [0.0, 0.5] {
        let phase = (time / FLOW_PERIOD + shift).fract();
        let turned = (angle - speed * (phase - 0.5) * FLOW_PERIOD * 0.12) / TAU;
        let streaks = clouds(turned, radius * 0.31 + shift);
        let knots = clouds(turned * 3.0 + 0.2, radius * 0.13 + shift);
        let weight = 1.0 - (phase * 2.0 - 1.0).abs();
        density += (streaks * 0.7 + knots * 0.3) * weight;
    }
    density
}

impl BlackHole {
    /// Traces the rays again if the size or angle changed. `unit` is pixels per radius.
    pub fn prepare(&mut self, unit: f32, elevation: f32) {
        let half_height = half_height(elevation);
        let cells = 4.0 * HALF_WIDTH * half_height * unit * unit;
        let unit = unit * (MAX_CELLS / cells).sqrt().min(1.0);
        // Whole steps, so slow zooming does not trace on every frame.
        let unit = (unit * 4.0).round().max(8.0) / 4.0;
        let key = (unit.to_bits(), (elevation * 200.0).round().to_bits());
        if self.key == key {
            return;
        }
        self.key = key;
        self.width = (2.0 * HALF_WIDTH * unit) as usize;
        self.half_height = half_height;
        self.height = (2.0 * half_height * unit) as usize;
        self.rays.clear();
        self.rays.resize(self.width * self.height, Ray::default());
        let width = self.width;
        let rows = self.height.div_ceil(THREADS * 4);
        let mut parts: Vec<_> = self.rays.chunks_mut(rows * width).enumerate().collect();
        let mut work: Vec<Vec<_>> = (0..THREADS).map(|_| Vec::new()).collect();
        while let Some(part) = parts.pop() {
            work[part.0 % THREADS].push(part);
        }
        std::thread::scope(|scope| {
            for parts in work {
                scope.spawn(move || {
                    for (number, part) in parts {
                        for (i, ray) in part.iter_mut().enumerate() {
                            let (column, line) = (i % width, number * rows + i / width);
                            let x = (column as f32 + 0.5) / unit - HALF_WIDTH;
                            let y = (line as f32 + 0.5) / unit - half_height;
                            *ray = trace(x, y, elevation);
                        }
                    }
                });
            }
        });
        let (width, height) = (self.width, self.height);
        self.rim = (width..self.rays.len().saturating_sub(width))
            .filter(|i| i % width > 1 && i % width < width - 2 && *i / width < height - 1)
            .filter(|&i| {
                [i - 2, i - 1, i + 1, i + 2, i - width, i + width]
                    .iter()
                    .any(|&near| self.rays[near].kind() != self.rays[i].kind())
            })
            .map(|i| {
                let corner = |at: usize, part: usize, half: f32| {
                    (at as f32 + (part as f32 + 0.5) / RIM_RAYS as f32) / unit - half
                };
                let rays = std::array::from_fn(|part| {
                    let x = corner(i % width, part % RIM_RAYS, HALF_WIDTH);
                    let y = corner(i / width, part / RIM_RAYS, half_height);
                    trace(x, y, elevation)
                });
                (i, rays)
            })
            .collect();
    }

    /// Lights the disk for this moment. `middle` and `unit` place it in the picture.
    pub fn shine(&self, plate: &mut Plate, middle: [f32; 2], unit: f32, time: f32, heat: &Heat) {
        plate.width = self.width;
        plate.height = self.height;
        plate.scale = 2.0 * HALF_WIDTH * unit / self.width.max(1) as f32;
        plate.left = middle[0] - HALF_WIDTH * unit;
        plate.top = middle[1] - self.half_height * unit;
        plate.light.resize(self.rays.len(), [0.0; 4]);
        let part = self.rays.len().div_ceil(THREADS).max(1);
        std::thread::scope(|scope| {
            for (rays, light) in self.rays.chunks(part).zip(plate.light.chunks_mut(part)) {
                scope.spawn(move || {
                    for (ray, light) in rays.iter().zip(light) {
                        *light = ray_light(ray, time, heat);
                    }
                });
            }
        });
        // An even rim instead of a row of dots.
        for (i, rays) in &self.rim {
            let mut sum = [0.0; 4];
            for ray in rays {
                for (sum, part) in sum.iter_mut().zip(ray_light(ray, time, heat)) {
                    *sum += part / rays.len() as f32;
                }
            }
            plate.light[*i] = sum;
        }
    }
}

fn ray_light(ray: &Ray, time: f32, heat: &Heat) -> [f32; 4] {
    let mut light = [0.0; 4];
    let mut clear = 1.0;
    // Nearest crossing first; the gas in front dims what is behind it. A third one would be
    // a line thinner than a pixel.
    for crossing in ray.crossings.iter().filter(|c| c.radius > 0.0) {
        let radius = crossing.radius;
        let inner = ((radius - DISK_INNER) / 0.35).min(1.0);
        let outer = ((DISK_OUTER - radius) / 4.5).clamp(0.0, 1.0);
        let density = gas(crossing, time);
        let density = ((density - 0.22) * 2.1).clamp(0.0, 1.3);
        let edge = inner * outer * outer.sqrt();
        let hotness = crossing.hotness;
        let bright = edge * density * hotness * hotness * crossing.boost.min(6.0) * 3.4;
        let color = heat.at(hotness * 0.75 + (crossing.boost - 1.0) * 0.16);
        for i in 0..3 {
            light[i] += color[i] * bright * clear;
        }
        clear *= 1.0 - (edge * density * 0.75).min(0.9);
    }
    light[3] = if ray.is_captured { 1.0 } else { 1.0 - clear };
    light
}

/// Pushes the picture position of something behind the hole outward, as its gravity does.
/// `behind` is how far behind it is, everything in the same length.
pub fn bend(offset: [f32; 2], behind: f32, unit: f32) -> [f32; 2] {
    let distance = offset[0].hypot(offset[1]);
    if behind <= 0.0 || distance < 1e-3 {
        return offset;
    }
    let ring_sq = 2.0 * unit * behind;
    let seen = (distance + (distance * distance + 4.0 * ring_sq).sqrt()) * 0.5;
    [offset[0] * seen / distance, offset[1] * seen / distance]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ELEVATION: f32 = 0.3;

    #[test]
    fn rays_near_the_middle_are_captured_and_far_ones_escape() {
        assert!(trace(0.0, 0.0, ELEVATION).is_captured);
        // The shadow of a black hole is about 2.6 times its own size.
        assert!(trace(0.0, -2.3, 1.5).is_captured);
        assert!(!trace(0.0, -2.9, 1.5).is_captured);
        assert!(!trace(10.5, 6.0, ELEVATION).is_captured);
    }

    #[test]
    fn the_far_side_of_the_disk_is_bent_over_the_hole() {
        // Straight light would pass above the disk here; bent light hits its far side.
        let over = trace(0.0, -3.6, 0.15);
        assert!(!over.is_captured);
        assert!(over.crossings[0].radius >= DISK_INNER);
        assert!(over.crossings[0].angle < 0.0, "far side");
    }

    #[test]
    fn gas_moving_toward_the_viewer_is_brighter() {
        let find = |side: f32| trace(side * 5.0, 0.6, ELEVATION).crossings[0].boost;
        let (left, right) = (find(-1.0), find(1.0));
        assert!(left > 0.0 && right > 0.0);
        assert!(left / right > 1.5 || right / left > 1.5, "{left} {right}");
    }

    #[test]
    fn preparing_twice_does_not_trace_again_and_light_is_finite() {
        let mut hole = BlackHole::default();
        hole.prepare(4.0, ELEVATION);
        let size = hole.rays.len();
        hole.prepare(4.01, ELEVATION);
        assert_eq!(hole.rays.len(), size);
        let heat = Heat { cool: [0.4, 0.1, 0.0], warm: [1.0, 0.6, 0.2], hot: [1.0; 3] };
        let mut plate = Plate::default();
        for time in [0.0, 13.0, 1e5] {
            hole.shine(&mut plate, [50.0, 50.0], 4.0, time, &heat);
            assert!(plate.light.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));
            assert!(plate.light.iter().any(|l| l[0] > 0.5));
        }
    }

    #[test]
    fn bending_pushes_only_things_behind() {
        assert_eq!(bend([10.0, 0.0], -5.0, 4.0), [10.0, 0.0]);
        assert!(bend([10.0, 0.0], 50.0, 4.0)[0] > 20.0);
        assert!(bend([500.0, 0.0], 50.0, 4.0)[0] < 502.0);
    }
}
