//! Where the notes are in each graph look. All of them are scenes to turn and fly into.
//!
//! Every layout is deterministic: the same vault always gives the same picture.

use std::collections::{BTreeMap, VecDeque};
use std::f32::consts::TAU;
use std::path::Path;

use iced::Point;

use super::graph_view::{GraphLayout, LARGE_LAYOUT_THRESHOLD, golden_spiral, pack_circles, relax};
use super::space::clouds;

const GALAXY_ARMS: usize = 4;
/// How far an arm turns while its distance grows by a factor of e.
pub const ARM_WINDING: f32 = 2.35;
/// Distance where the arms start.
const ARM_START: f32 = 0.12;
/// Most stars joined in one constellation.
const MAX_JOINED: usize = 18;
/// Ring distances of the solar style. The last one holds everything not linked nearby.
const RING_RADII: [f32; 5] = [0.26, 0.46, 0.66, 0.84, 1.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphStyle {
    /// Folders as globes with their notes on them.
    #[default]
    FolderMap,
    /// A brain in which every folder is a region.
    BrainMap,
    Galaxy,
    StarMap,
    SolarRings,
    BlackHole,
}

impl GraphStyle {
    pub const ALL: [GraphStyle; 6] = [
        GraphStyle::BrainMap,
        GraphStyle::FolderMap,
        GraphStyle::Galaxy,
        GraphStyle::StarMap,
        GraphStyle::SolarRings,
        GraphStyle::BlackHole,
    ];

    pub fn id(self) -> &'static str {
        match self {
            GraphStyle::BrainMap => "brain_map",
            GraphStyle::FolderMap => "folder_map",
            GraphStyle::Galaxy => "galaxy",
            GraphStyle::StarMap => "star_map",
            GraphStyle::SolarRings => "solar_rings",
            GraphStyle::BlackHole => "black_hole",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|style| style.id() == id)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            GraphStyle::BrainMap => "Brain map",
            GraphStyle::FolderMap => "Folder map",
            GraphStyle::Galaxy => "Galaxy",
            GraphStyle::StarMap => "Star map",
            GraphStyle::SolarRings => "Solar rings",
            GraphStyle::BlackHole => "Black hole",
        }
    }
}

/// Stable pseudo-random value in `-1.0..=1.0` for note `idx`.
pub fn noise(idx: usize, salt: u32) -> f32 {
    let mut x = (idx as u32).wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Notes of each group, best-connected first.
fn members_by_degree(layout: &GraphLayout) -> Vec<Vec<usize>> {
    let mut members = vec![Vec::new(); layout.groups.len()];
    for (idx, &group) in layout.group_of.iter().enumerate() {
        members[group].push(idx);
    }
    for list in &mut members {
        list.sort_by(|&a, &b| layout.degrees[b].cmp(&layout.degrees[a]).then(a.cmp(&b)));
    }
    members
}

fn best_connected(layout: &GraphLayout) -> Option<usize> {
    (0..layout.nodes.len()).max_by(|&a, &b| layout.degrees[a].cmp(&layout.degrees[b]).then(b.cmp(&a)))
}

pub fn arrange(mut layout: GraphLayout, style: GraphStyle, center: Option<&Path>) -> GraphLayout {
    layout.style = style;
    let center = center.and_then(|path| layout.nodes.iter().position(|n| n.path == path));
    match style {
        GraphStyle::FolderMap => folder_map(&mut layout),
        GraphStyle::BrainMap => brain_map(&mut layout),
        GraphStyle::Galaxy => galaxy(&mut layout),
        GraphStyle::StarMap => star_map(&mut layout),
        GraphStyle::SolarRings => solar_rings(&mut layout, center),
        GraphStyle::BlackHole => black_hole(&mut layout),
    }
    layout
}

/// A random place on the folds of a brain. Front is `+x`, up is `+z`; it is `2.0` long.
pub fn brain_spot(number: usize, salt: u32) -> [f32; 3] {
    const TRIES: usize = 10;
    let mut spot = [0.0; 3];
    for attempt in 0..TRIES {
        let random = |which: u32| noise(number * TRIES + attempt, salt * 16 + which);
        let part = random(0) * 0.5 + 0.5;
        let (up, around) = (random(1), random(2) * TAU * 0.5);
        let flat = (1.0 - up * up).max(0.0).sqrt();
        let (x, y, z) = (flat * around.cos(), flat * around.sin(), up);
        let side = if y < 0.0 { -1.0 } else { 1.0 };
        // Most of it is the surface, some lies below.
        let deep = 1.0 - 0.30 * (random(3) * 0.5 + 0.5).powi(4);
        let is_fold = |x: f32, y: f32, z: f32| {
            let height = clouds(x * 0.30 + y * 0.13 + 0.3, z * 0.36 - y * 0.21 + 0.1);
            (height * TAU * 5.0).sin() > 0.15
        };
        let is_good;
        if part < 0.78 {
            // The two halves, with a gap between them and flat below.
            let low = if z < 0.0 { 0.50 } else { 1.0 - 0.10 * x };
            spot = [x * deep, y * 0.66 * deep + side * 0.045, z * low * 0.64 * deep + 0.10];
            is_good = is_fold(spot[0], spot[1], spot[2]);
        } else if part < 0.87 {
            spot = [0.16 + x * 0.50 * deep, side * 0.40 + y * 0.22 * deep, -0.25 + z * 0.20 * deep];
            is_good = is_fold(spot[0], spot[1], spot[2]);
        } else if part < 0.975 {
            // The small brain at the back has fine level folds.
            spot = [-0.62 + x * 0.33 * deep, side * 0.20 + y * 0.28 * deep, -0.36 + z * 0.21 * deep];
            is_good = (spot[2] * 62.0).sin() > -0.1;
        } else {
            let along = up * 0.5 + 0.5;
            spot = [-0.30 - 0.14 * along + 0.075 * around.cos(), 0.075 * around.sin(), -0.30 - 0.52 * along];
            is_good = true;
        }
        if is_good {
            break;
        }
    }
    spot
}

/// Gives every folder a region of its size, by cutting the brain in two again and again.
fn share_out(spots: &mut [[f32; 3]], folders: &[(usize, usize)], regions: &mut [Vec<[f32; 3]>]) {
    let [first, rest @ ..] = folders else {
        return;
    };
    if rest.is_empty() {
        regions[first.0] = spots.to_vec();
        return;
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let (mut in_left, mut in_right) = (0, 0);
    for &(group, count) in folders {
        if in_left <= in_right {
            left.push((group, count));
            in_left += count;
        } else {
            right.push((group, count));
            in_right += count;
        }
    }
    let length = |axis: usize| {
        let ends = spots.iter().fold((f32::MAX, f32::MIN), |(low, high), spot| (low.min(spot[axis]), high.max(spot[axis])));
        ends.1 - ends.0
    };
    let axis = (0..3).max_by(|&a, &b| length(a).total_cmp(&length(b))).unwrap_or(0);
    spots.sort_by(|a, b| b[axis].total_cmp(&a[axis]));
    let (front, back) = spots.split_at_mut(in_left);
    share_out(front, &left, regions);
    share_out(back, &right, regions);
}

/// Every folder is a region of a brain, with its best-connected notes in the middle.
fn brain_map(layout: &mut GraphLayout) {
    let members = members_by_degree(layout);
    let mut spots: Vec<[f32; 3]> = (0..layout.nodes.len()).map(|number| brain_spot(number, 21)).collect();
    let folders: Vec<(usize, usize)> = members.iter().map(Vec::len).enumerate().collect();
    let mut regions = vec![Vec::new(); members.len()];
    share_out(&mut spots, &folders, &mut regions);
    for (list, mut region) in members.iter().zip(regions) {
        let count = region.len().max(1) as f32;
        let middle: [f32; 3] = std::array::from_fn(|i| region.iter().map(|spot| spot[i]).sum::<f32>() / count);
        let far = |spot: &[f32; 3]| (0..3).map(|i| (spot[i] - middle[i]).powi(2)).sum::<f32>();
        region.sort_by(|a, b| far(a).total_cmp(&far(b)));
        for (&idx, spot) in list.iter().zip(region) {
            let node = &mut layout.nodes[idx];
            [node.x, node.y, node.z] = spot;
        }
    }
}

/// Even places on a ball of radius `1.0`.
fn on_ball(rank: usize, count: usize) -> [f32; 3] {
    let up = 1.0 - 2.0 * (rank as f32 + 0.5) / count.max(1) as f32;
    let flat = (1.0 - up * up).max(0.0).sqrt();
    let around = rank as f32 * TAU * 0.381_966;
    [flat * around.cos(), flat * around.sin(), up]
}

/// Places balls of the given radii (largest first) close around the middle without overlap.
fn pack_balls(radii: &[f32]) -> Vec<[f32; 3]> {
    const GAP: f32 = 1.3;
    const DIRECTIONS: usize = 72;
    let mut placed: Vec<[f32; 3]> = Vec::with_capacity(radii.len());
    for (i, &radius) in radii.iter().enumerate() {
        let mut step = 0;
        let spot = loop {
            let far = step as f32 * 0.4;
            // Wider than high, like the page.
            let free = (0..DIRECTIONS).map(|n| on_ball(n, DIRECTIONS)).map(|to| [to[0] * far, to[1] * far, to[2] * far * 0.6]).find(|at| {
                placed.iter().zip(radii).all(|(other, other_radius)| {
                    let distance = (0..3).map(|k| (at[k] - other[k]).powi(2)).sum::<f32>().sqrt();
                    distance >= radius + other_radius + GAP
                })
            });
            if let Some(at) = free {
                break at;
            }
            step += 1;
        };
        debug_assert_eq!(placed.len(), i);
        placed.push(spot);
    }
    placed
}

/// Folders become globes with their notes all around them. A few notes become a net of links.
fn folder_map(layout: &mut GraphLayout) {
    if layout.nodes.len() < 2 {
        return;
    }
    if layout.nodes.len() <= LARGE_LAYOUT_THRESHOLD {
        relax(layout);
        for (idx, node) in layout.nodes.iter_mut().enumerate() {
            // The net lies upright, so it is seen from the front.
            node.z = -node.y;
            node.y = noise(idx, 22) * 0.38;
        }
        return;
    }
    let members = members_by_degree(layout);
    let radii: Vec<f32> = members.iter().map(|list| (list.len() as f32).sqrt() * 0.62 + 0.8).collect();
    let centers = pack_balls(&radii);
    let far = |at: &[f32; 3]| (at[0] * at[0] + at[1] * at[1] + at[2] * at[2]).sqrt();
    let extent = centers.iter().zip(&radii).fold(1.0_f32, |most, (at, radius)| most.max(far(at) + radius));
    layout.globes = centers.iter().zip(&radii).map(|(at, radius)| (at.map(|v| v / extent), radius / extent)).collect();
    for (list, (center, radius)) in members.iter().zip(&layout.globes) {
        for (rank, &idx) in list.iter().enumerate() {
            let to = on_ball(rank, list.len());
            let node = &mut layout.nodes[idx];
            [node.x, node.y, node.z] = std::array::from_fn(|i| center[i] + to[i] * radius);
        }
    }
    let mut counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for &(u, v) in &layout.edges {
        let (a, b) = (layout.group_of[u], layout.group_of[v]);
        if a != b {
            *counts.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    layout.bundles = counts.into_iter().map(|((a, b), n)| (a, b, n)).collect();
    layout.bundles.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| (a.0, a.1).cmp(&(b.0, b.1))));
}

/// Folders become spiral arms around the best-connected note.
fn galaxy(layout: &mut GraphLayout) {
    let members = members_by_degree(layout);
    let arm_count = members.len().clamp(1, GALAXY_ARMS);
    // Large folders start an arm each; smaller ones continue the shortest arm.
    let mut arms: Vec<Vec<usize>> = vec![Vec::new(); arm_count];
    for list in members {
        if let Some(arm) = arms.iter_mut().min_by_key(|arm| arm.len()) {
            arm.extend(list);
        }
    }
    let longest = arms.iter().map(Vec::len).max().unwrap_or(1).max(1) as f32;
    for (number, arm) in arms.iter().enumerate() {
        let start = TAU * number as f32 / arm_count as f32;
        let reach = 0.5 + 0.5 * (arm.len() as f32 / longest).sqrt();
        for (rank, &idx) in arm.iter().enumerate() {
            // More notes near the middle, fewer toward the end, as in real galaxies.
            let along = ((rank as f32 + 0.5) / arm.len() as f32).powf(0.95) * reach;
            let radius = ARM_START + (1.0 - ARM_START) * along;
            // Most notes keep close to the arm, some have wandered off.
            let is_stray = noise(idx, 11) > 0.62;
            let spread = (0.020 + 0.060 * along) * if is_stray { 3.4 } else { 1.0 };
            let angle = start + ARM_WINDING * (radius / ARM_START).ln();
            let across = (noise(idx, 1) + noise(idx, 2)) * spread;
            let ahead = (noise(idx, 3) + noise(idx, 4)) * spread;
            layout.nodes[idx].x = (radius + across) * angle.cos() - ahead * angle.sin();
            layout.nodes[idx].y = (radius + across) * angle.sin() + ahead * angle.cos();
        }
    }
    layout.core = best_connected(layout);
    if let Some(core) = layout.core {
        layout.nodes[core].x = 0.0;
        layout.nodes[core].y = 0.0;
    }
}

/// Folders become constellations: scattered stars with the main notes joined by lines.
fn star_map(layout: &mut GraphLayout) {
    let members = members_by_degree(layout);
    let radii: Vec<f32> = members.iter().map(|m| (m.len() as f32).sqrt() * 1.1 + 1.0).collect();
    let centers = pack_circles(&radii);
    let extent = centers.iter().zip(&radii).fold(1.0_f32, |acc, (c, r)| {
        acc.max(c.x.abs() + r).max(c.y.abs() + r)
    });
    layout.star_unit = 1.0 / extent;
    for (center, list) in centers.iter().zip(&members) {
        let reach = (list.len() as f32).sqrt();
        for (rank, &idx) in list.iter().enumerate() {
            let spot = golden_spiral(rank, list.len());
            // Dense in the middle and loose outside, as in a real star cluster.
            let pull = (spot.x.hypot(spot.y) / reach).powf(0.45) * 1.15;
            let stray = 0.7 + 0.10 * reach;
            layout.nodes[idx].x = (center.x + spot.x * pull + noise(idx, 5) * stray) / extent;
            layout.nodes[idx].y = (center.y + spot.y * pull + noise(idx, 6) * stray) / extent;
        }
    }
    // Every constellation is at its own distance.
    for (group, list) in members.iter().enumerate() {
        let depth = if group == 0 { 0.0 } else { noise(group, 23) * 0.34 };
        for &idx in list {
            layout.nodes[idx].z = depth + noise(idx, 24) * 0.07;
        }
    }
    for list in &members {
        let joined = ((list.len() as f32).sqrt() * 1.3).ceil() as usize;
        let joined = joined.clamp(3, MAX_JOINED).min(list.len());
        // Evenly through the ranks, so the figure reaches from the middle to the edge.
        let stars: Vec<usize> = (0..joined).map(|i| list[i * list.len() / joined]).collect();
        let points: Vec<Point> = stars
            .iter()
            .map(|&idx| Point::new(layout.nodes[idx].x, layout.nodes[idx].y))
            .collect();
        for (a, b) in shortest_tree(&points) {
            layout.star_links.push((stars[a], stars[b]));
        }
    }
}

/// Joins all points with the least total line length (Prim's algorithm).
fn shortest_tree(points: &[Point]) -> Vec<(usize, usize)> {
    let mut links = Vec::new();
    // Closest already joined point and its distance, per point still outside.
    let mut outside: Vec<(usize, usize, f32)> = (1..points.len())
        .map(|i| (i, 0, points[i].distance(points[0])))
        .collect();
    while let Some(next) = (0..outside.len()).min_by(|&a, &b| outside[a].2.total_cmp(&outside[b].2)) {
        let (joined, from, _) = outside.swap_remove(next);
        links.push((from, joined));
        for (i, closest, dist) in &mut outside {
            let new_dist = points[*i].distance(points[joined]);
            if new_dist < *dist {
                (*closest, *dist) = (joined, new_dist);
            }
        }
    }
    links
}

/// Number of links from `start` to every note, `None` when not connected.
fn link_distances(layout: &GraphLayout, start: usize) -> Vec<Option<usize>> {
    let mut linked = vec![Vec::new(); layout.nodes.len()];
    for &(u, v) in &layout.edges {
        linked[u].push(v);
        linked[v].push(u);
    }
    let mut distances = vec![None; layout.nodes.len()];
    distances[start] = Some(0);
    let mut queue = VecDeque::from([(start, 0)]);
    while let Some((idx, distance)) = queue.pop_front() {
        for &next in &linked[idx] {
            if distances[next].is_none() {
                distances[next] = Some(distance + 1);
                queue.push_back((next, distance + 1));
            }
        }
    }
    distances
}

/// The open note is the sun; notes sit on rings by how many links away they are.
fn solar_rings(layout: &mut GraphLayout, center: Option<usize>) {
    // A note without links would leave the rings empty.
    let linked = center.filter(|&idx| layout.degrees[idx] > 0);
    let Some(sun) = linked.or_else(|| best_connected(layout)) else {
        return;
    };
    let distances = link_distances(layout, sun);
    let mut rings: Vec<Vec<usize>> = vec![Vec::new(); RING_RADII.len()];
    for (idx, distance) in distances.iter().enumerate() {
        match distance {
            Some(0) => {}
            Some(d) => rings[(d - 1).min(RING_RADII.len() - 2)].push(idx),
            None => rings[RING_RADII.len() - 1].push(idx),
        }
    }
    for (number, ring) in rings.iter_mut().enumerate() {
        if ring.is_empty() {
            continue;
        }
        layout.rings.push(RING_RADII[number]);
        ring.sort_by_key(|&idx| (layout.group_of[idx], idx));
        // A full ring widens into a belt so its notes stay apart.
        let crowding = (ring.len() as f32 / (RING_RADII[number] * 180.0)).min(1.0);
        let width = 0.075 * crowding;
        for (place, &idx) in ring.iter().enumerate() {
            let angle = TAU * place as f32 / ring.len() as f32 + number as f32 * 0.7;
            let radius = RING_RADII[number] + (noise(idx, 7) + noise(idx, 8)) * 0.5 * width;
            layout.nodes[idx].x = radius * angle.cos();
            layout.nodes[idx].y = radius * angle.sin();
        }
    }
    layout.nodes[sun].x = 0.0;
    layout.nodes[sun].y = 0.0;
    layout.core = Some(sun);
}

/// Notes swirl in a disk around a dark center, folder by folder.
fn black_hole(layout: &mut GraphLayout) {
    let members = members_by_degree(layout);
    let total = layout.nodes.len().max(1) as f32;
    let mut turned = 0.0;
    for list in &members {
        let share = TAU * list.len() as f32 / total;
        for (rank, &idx) in list.iter().enumerate() {
            let out = ((rank as f32 + 0.5) / list.len() as f32).sqrt();
            // Outside the glowing gas, whose edge is at about 0.4.
            let radius = 0.47 + 0.60 * out + noise(idx, 9) * 0.02;
            // Inner notes have turned further, which bends each folder into a streak.
            let within = (noise(idx, 10) * 0.5 + 0.5) * share.max(0.35);
            let angle = turned + within + 1.6 * (1.0 - out);
            layout.nodes[idx].x = radius * angle.cos();
            layout.nodes[idx].y = radius * angle.sin();
        }
        turned += share;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::KnowledgeGraph;
    use crate::ui::graph_view;
    use std::path::PathBuf;

    fn vault(count: usize) -> (Vec<PathBuf>, KnowledgeGraph) {
        let contents: Vec<(PathBuf, String)> = (0..count)
            .map(|i| {
                let path = PathBuf::from(format!("v/F{}/N{i}.md", i % 9));
                (path, format!("[[N0]] [[N{}]]", (i * 3) % count))
            })
            .collect();
        let mut graph = KnowledgeGraph::new();
        graph.rebuild(&contents);
        (contents.into_iter().map(|(p, _)| p).collect(), graph)
    }

    #[test]
    fn every_style_places_all_notes_inside_the_picture() {
        for count in [0, 1, 2, 40, 700] {
            let (notes, graph) = vault(count);
            for style in GraphStyle::ALL {
                let layout = graph_view::styled_layout(&notes, &graph, style, None);
                assert_eq!(layout.nodes.len(), count, "{style:?} {count}");
                assert_eq!(layout.group_of.len(), count);
                for node in &layout.nodes {
                    let reach = node.x.hypot(node.y).hypot(node.z);
                    assert!(reach.is_finite() && reach < 1.5, "{style:?} {count}: {reach}");
                }
                for &(a, b) in &layout.star_links {
                    assert!(a < count && b < count && a != b);
                }
            }
        }
    }

    #[test]
    fn folders_are_regions_of_the_brain() {
        let (notes, graph) = vault(900);
        let layout = graph_view::styled_layout(&notes, &graph, GraphStyle::BrainMap, None);
        let of = |idx: usize| [layout.nodes[idx].x, layout.nodes[idx].y, layout.nodes[idx].z];
        // The closest other note is nearly always one of the same folder.
        let is_home = |idx: usize| {
            let far = |other: &usize| (0..3).map(|i| (of(idx)[i] - of(*other)[i]).powi(2)).sum::<f32>();
            let near = (0..900).filter(|other| *other != idx).min_by(|a, b| far(a).total_cmp(&far(b)));
            near.is_some_and(|near| layout.group_of[near] == layout.group_of[idx])
        };
        assert!((0..900).filter(|&idx| is_home(idx)).count() > 760);
    }

    #[test]
    fn layouts_are_repeatable() {
        let (notes, graph) = vault(300);
        for style in GraphStyle::ALL {
            let place = || {
                graph_view::styled_layout(&notes, &graph, style, None)
                    .nodes
                    .iter()
                    .map(|n| (n.x, n.y, n.z))
                    .collect::<Vec<_>>()
            };
            assert_eq!(place(), place());
        }
    }

    #[test]
    fn solar_rings_put_the_open_note_in_the_middle_and_links_closest() {
        let (notes, graph) = vault(60);
        let layout = graph_view::styled_layout(&notes, &graph, GraphStyle::SolarRings, Some(&notes[5]));
        assert_eq!(layout.core, Some(5));
        assert_eq!((layout.nodes[5].x, layout.nodes[5].y), (0.0, 0.0));
        let hub = &layout.nodes[0];
        assert!(hub.x.hypot(hub.y) < 0.35, "direct link belongs on the first ring");
        assert!(!layout.rings.is_empty());
    }

    #[test]
    fn shortest_tree_joins_every_point_once() {
        let points: Vec<Point> = (0..10).map(|i| Point::new(noise(i, 1), noise(i, 2))).collect();
        let links = shortest_tree(&points);
        assert_eq!(links.len(), 9);
        assert!(shortest_tree(&[]).is_empty());
        assert!(shortest_tree(&points[..1]).is_empty());
    }

    #[test]
    fn style_ids_roundtrip() {
        for style in GraphStyle::ALL {
            assert_eq!(GraphStyle::from_id(style.id()), style);
        }
        assert_eq!(GraphStyle::from_id("nope"), GraphStyle::FolderMap);
    }
}
