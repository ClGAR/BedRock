//! Notes, links and folders of a graph, and the parts all graph looks share.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use iced::{Point, Rectangle, Size};

use crate::graph::{self, KnowledgeGraph};
pub use crate::ui::graph_styles::GraphStyle;
use crate::ui::graph_styles;

/// Folder maps up to this size show links instead of globes.
pub(super) const LARGE_LAYOUT_THRESHOLD: usize = 250;

const INITIAL_RADIUS: f32 = 0.7;
const RELAX_ITERATIONS: usize = 60;
const REPULSION_K: f32 = 0.04;
const SPRING_K: f32 = 0.08;
const SPRING_REST_LEN: f32 = 0.35;
const CENTER_PULL: f32 = 0.02;
const MAX_STEP: f32 = 0.08;
const NORMALIZE_BOUND: f32 = 0.85;
const MIN_DIST: f32 = 0.001;
/// Folders need this many notes, or 1 in `MIN_CLUSTER_SHARE` of the vault if that is more,
/// to get their own cluster on the vault map.
const MIN_CLUSTER_NOTES: usize = 8;
const MIN_CLUSTER_SHARE: usize = 70;
/// Folders above this share of the vault are split into their subfolders.
const MAX_CLUSTER_SHARE: usize = 8;
/// Space between two packed circles.
const CLUSTER_GAP: f32 = 5.0;
/// Single node in the normalized graph layout.
#[derive(Debug, Clone)]
pub struct GraphNode {
    pub path: PathBuf,
    pub label: String,
    pub x: f32,
    pub y: f32,
    /// Height above the plane of the scene.
    pub z: f32,
}

/// Cached layout of nodes and deduplicated edges in normalized coordinates `[-1.0, 1.0]`.
#[derive(Debug, Clone, Default)]
pub struct GraphLayout {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<(usize, usize)>,
    pub degrees: Vec<usize>,
    /// Links between two folders as `(folder, folder, link count)`, strongest first.
    pub bundles: Vec<(usize, usize, usize)>,
    pub style: GraphStyle,
    /// Folders the notes belong to, largest first.
    pub groups: Vec<GraphGroup>,
    /// Group of each note.
    pub group_of: Vec<usize>,
    /// Note in the middle of the galaxy or solar style.
    pub core: Option<usize>,
    /// Folders of the folder map as `(middle, radius)`, in the order of `groups`. Empty for
    /// small graphs, which show their links instead.
    pub globes: Vec<([f32; 3], f32)>,
    /// Lines of the star map.
    pub star_links: Vec<(usize, usize)>,
    /// Ring distances of the solar style.
    pub rings: Vec<f32>,
    pub show_folder_colors: bool,
    /// What notes look like.
    pub shape: super::space::NoteShape,
    /// Scene size of one star map unit.
    pub star_unit: f32,
    /// Different for every computed layout.
    pub id: u64,
}

/// A folder in the graph with its index into the theme's series colors.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphGroup {
    pub dir: PathBuf,
    pub label: String,
    pub count: usize,
    pub color: usize,
}

fn common_parent(notes: &[PathBuf]) -> PathBuf {
    let mut parents = notes.iter().filter_map(|p| p.parent());
    let mut root = parents.next().map(Path::to_path_buf).unwrap_or_default();
    for parent in parents {
        while !parent.starts_with(&root) {
            if !root.pop() {
                return PathBuf::new();
            }
        }
    }
    root
}

/// Groups note indices by folder: top-level folders first, splitting crowded folders into
/// their subfolders. Small folders stay with their parent. Deterministic, largest first.
fn group_by_folder(notes: &[PathBuf]) -> Vec<(PathBuf, Vec<usize>)> {
    let limit = (notes.len() / MAX_CLUSTER_SHARE).max(MIN_CLUSTER_NOTES);
    let min_notes = (notes.len() / MIN_CLUSTER_SHARE).max(MIN_CLUSTER_NOTES);
    let mut pending = vec![(common_parent(notes), (0..notes.len()).collect::<Vec<_>>())];
    let mut groups = Vec::new();
    while let Some((dir, members)) = pending.pop() {
        if members.len() <= limit {
            groups.push((dir, members));
            continue;
        }
        let mut children: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
        let mut rest = Vec::new();
        for idx in members {
            let relative = notes[idx].strip_prefix(&dir).unwrap_or(&notes[idx]);
            let mut parts = relative.components();
            match (parts.next(), parts.next()) {
                (Some(child), Some(_)) => {
                    children.entry(dir.join(child)).or_default().push(idx);
                }
                _ => rest.push(idx),
            }
        }
        for (child, members) in children {
            if members.len() < min_notes {
                rest.extend(members);
            } else {
                pending.push((child, members));
            }
        }
        if !rest.is_empty() {
            rest.sort_unstable();
            groups.push((dir, rest));
        }
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    groups
}

/// Places circles of the given radii (largest first) around the origin without overlap.
pub(super) fn pack_circles(radii: &[f32]) -> Vec<Point> {
    let mut placed: Vec<Point> = Vec::with_capacity(radii.len());
    for (i, &radius) in radii.iter().enumerate() {
        let mut step = 0.0_f32;
        let spot = loop {
            let angle = step * 0.35;
            let dist = step * 0.12;
            let spot = Point::new(dist * angle.cos(), dist * angle.sin());
            let is_free = placed.iter().zip(&radii[..i]).all(|(other, other_radius)| {
                spot.distance(*other) >= radius + other_radius + CLUSTER_GAP
            });
            if is_free {
                break spot;
            }
            step += 1.0;
        };
        placed.push(spot);
    }
    placed
}

/// Even sunflower placement of item `rank` out of `count`, about one unit apart.
pub(super) fn golden_spiral(rank: usize, count: usize) -> Point {
    let radius = if count == 1 { 0.0 } else { (rank as f32 + 0.5).sqrt() };
    let angle = rank as f32 * PI * (3.0 - 5.0_f32.sqrt());
    Point::new(radius * angle.cos(), radius * angle.sin())
}

/// Places the notes for a style. `center` is the open note.
pub fn styled_layout(
    notes: &[PathBuf],
    graph: &KnowledgeGraph,
    style: GraphStyle,
    center: Option<&Path>,
) -> GraphLayout {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let mut layout = graph_styles::arrange(connect_notes(notes, graph), style, center);
    layout.id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    layout
}

/// Notes, links and folders without a placement yet.
fn connect_notes(notes: &[PathBuf], graph: &KnowledgeGraph) -> GraphLayout {
    let n = notes.len();
    if n == 0 {
        return GraphLayout::default();
    }

    let mut stem_to_idx: HashMap<String, usize> = HashMap::with_capacity(n);
    let mut nodes: Vec<GraphNode> = Vec::with_capacity(n);
    for (idx, path) in notes.iter().enumerate() {
        if let Some(key) = graph::normalize_note_key(path) {
            stem_to_idx.entry(key).or_insert(idx);
        }
        let angle = TAU * (idx as f32) / (n as f32);
        nodes.push(GraphNode {
            path: path.clone(),
            label: node_label(path),
            x: INITIAL_RADIUS * angle.cos(),
            y: INITIAL_RADIUS * angle.sin(),
            z: 0.0,
        });
    }

    let mut edge_set: HashSet<(usize, usize)> = HashSet::new();
    for (src, path) in notes.iter().enumerate() {
        for target_key in graph.outgoing_links(path) {
            if let Some(&dst) = stem_to_idx.get(target_key) {
                if dst != src {
                    let edge = if src < dst { (src, dst) } else { (dst, src) };
                    edge_set.insert(edge);
                }
            }
        }
    }
    let mut edges: Vec<(usize, usize)> = edge_set.into_iter().collect();
    edges.sort_unstable();

    let mut degrees = vec![0_usize; n];
    for &(u, v) in &edges {
        degrees[u] += 1;
        degrees[v] += 1;
    }

    let mut group_of = vec![0; n];
    let mut groups = Vec::new();
    for (dir, members) in group_by_folder(notes) {
        for &idx in &members {
            group_of[idx] = groups.len();
        }
        groups.push(GraphGroup {
            label: node_label(&dir),
            count: members.len(),
            color: groups.len(),
            dir,
        });
    }
    if n == 1 {
        nodes[0].x = 0.0;
        nodes[0].y = 0.0;
    }

    GraphLayout {
        nodes,
        edges,
        degrees,
        groups,
        group_of,
        ..GraphLayout::default()
    }
}

/// Force-directed placement for small graphs.
pub(super) fn relax(layout: &mut GraphLayout) {
    let n = layout.nodes.len();
    let nodes = &mut layout.nodes;
    let edges = &layout.edges;
    let mut disp_x = vec![0.0_f32; n];
    let mut disp_y = vec![0.0_f32; n];

    for _ in 0..RELAX_ITERATIONS {
        disp_x.fill(0.0);
        disp_y.fill(0.0);

        for i in 0..n {
            for j in (i + 1)..n {
                let mut dx = nodes[i].x - nodes[j].x;
                let mut dy = nodes[i].y - nodes[j].y;
                let dist_sq = dx * dx + dy * dy;
                let dist = dist_sq.sqrt();
                let safe_dist = if dist < MIN_DIST {
                    dx = MIN_DIST;
                    dy = 0.0;
                    MIN_DIST
                } else {
                    dist
                };
                let force = REPULSION_K / (safe_dist * safe_dist);
                let fx = (dx / safe_dist) * force;
                let fy = (dy / safe_dist) * force;
                disp_x[i] += fx;
                disp_y[i] += fy;
                disp_x[j] -= fx;
                disp_y[j] -= fy;
            }
        }

        for &(u, v) in edges {
            let dx = nodes[v].x - nodes[u].x;
            let dy = nodes[v].y - nodes[u].y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < MIN_DIST {
                continue;
            }
            let force = SPRING_K * (dist - SPRING_REST_LEN);
            let fx = (dx / dist) * force;
            let fy = (dy / dist) * force;
            disp_x[u] += fx;
            disp_y[u] += fy;
            disp_x[v] -= fx;
            disp_y[v] -= fy;
        }

        for i in 0..n {
            let fx = disp_x[i] - CENTER_PULL * nodes[i].x;
            let fy = disp_y[i] - CENTER_PULL * nodes[i].y;
            let mag = (fx * fx + fy * fy).sqrt();
            if mag > MIN_DIST {
                let step = mag.min(MAX_STEP);
                nodes[i].x += (fx / mag) * step;
                nodes[i].y += (fy / mag) * step;
            }
        }
    }

    let max_abs = nodes
        .iter()
        .fold(0.0_f32, |acc, node| acc.max(node.x.abs()).max(node.y.abs()));
    if max_abs > MIN_DIST {
        let scale = NORMALIZE_BOUND / max_abs;
        for node in nodes.iter_mut() {
            node.x *= scale;
            node.y *= scale;
        }
    }
}

fn node_label(path: &Path) -> String {
    super::note_title(path)
}

pub(super) fn truncate_label(label: &str, max_chars: usize) -> String {
    let mut chars = label.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

/// Screen areas already taken by labels, so later (less important) ones are skipped.
#[derive(Default)]
pub(super) struct LabelAreas(Vec<Rectangle>);

impl LabelAreas {
    pub(super) fn claim(&mut self, center_x: f32, top: f32, text: &str, size: f32) -> Option<Rectangle> {
        // Estimated text width: close enough to keep labels apart.
        let width = text.chars().count() as f32 * size * 0.6 + 8.0;
        let area = Rectangle::new(
            Point::new(center_x - width * 0.5, top),
            Size::new(width, size * 1.35),
        );
        if self.0.iter().any(|other| other.intersects(&area)) {
            return None;
        }
        self.0.push(area);
        Some(area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folder map of `notes`: folders as globes, or a net of links for a few notes.
    fn compute_layout(notes: &[PathBuf], graph: &KnowledgeGraph) -> GraphLayout {
        styled_layout(notes, graph, GraphStyle::FolderMap, None)
    }

    #[test]
    fn layout_handles_zero_and_one_node_without_nan() {
        let graph = KnowledgeGraph::new();

        let empty = compute_layout(&[], &graph);
        assert!(empty.nodes.is_empty());
        assert!(empty.edges.is_empty());
        assert!(empty.degrees.is_empty());

        let single_path = PathBuf::from("vault/Only.md");
        let single = compute_layout(std::slice::from_ref(&single_path), &graph);
        assert_eq!(single.nodes.len(), 1);
        assert!(single.edges.is_empty());
        assert_eq!(single.degrees, vec![0]);
        assert_eq!(single.nodes[0].x, 0.0);
        assert_eq!(single.nodes[0].y, 0.0);
        assert!(single.nodes[0].x.is_finite());
        assert!(single.nodes[0].y.is_finite());
    }

    #[test]
    fn layout_places_connected_nodes_with_finite_coords_and_deduped_edges() {
        let a = PathBuf::from("vault/Alpha.md");
        let b = PathBuf::from("vault/Beta.md");
        let c = PathBuf::from("vault/Gamma.md");
        let notes = vec![a.clone(), b.clone(), c.clone()];

        let mut graph = KnowledgeGraph::new();
        graph.rebuild(&[
            (a, "[[Beta]] [[Beta]] [[Alpha]]".to_string()),
            (b, "[[Alpha]] [[Gamma]]".to_string()),
            (c, "[[Missing]]".to_string()),
        ]);

        let layout = compute_layout(&notes, &graph);
        assert_eq!(layout.nodes.len(), 3);
        assert_eq!(layout.edges, vec![(0, 1), (1, 2)]);
        assert_eq!(layout.degrees, vec![1, 2, 1]);
        for node in &layout.nodes {
            assert!(node.x.is_finite());
            assert!(node.y.is_finite());
            assert!(node.x.abs() <= 1.0);
            assert!(node.y.abs() <= 1.0);
        }
    }

    fn folder_vault() -> (Vec<PathBuf>, KnowledgeGraph) {
        let mut contents = Vec::new();
        for i in 0..200 {
            contents.push((format!("v/Big/Sub{}/B{i}.md", i % 4), "[[S0]]".to_string()));
        }
        for i in 0..60 {
            contents.push((format!("v/Small/S{i}.md"), String::new()));
        }
        for i in 0..3 {
            contents.push((format!("v/Tiny/T{i}.md"), String::new()));
        }
        contents.push(("v/Root.md".to_string(), String::new()));
        let contents: Vec<(PathBuf, String)> =
            contents.into_iter().map(|(p, c)| (PathBuf::from(p), c)).collect();
        let mut graph = KnowledgeGraph::new();
        graph.rebuild(&contents);
        (contents.into_iter().map(|(p, _)| p).collect(), graph)
    }

    #[test]
    fn folder_map_groups_notes_and_keeps_clusters_apart() {
        let (notes, graph) = folder_vault();
        let layout = compute_layout(&notes, &graph);

        let total: usize = layout.groups.iter().map(|group| group.count).sum();
        assert_eq!(total, notes.len());
        assert_eq!(layout.globes.len(), layout.groups.len());
        let count = |name: &str| layout.groups.iter().find(|group| group.label == name).map(|group| group.count);
        assert_eq!(count("Sub0"), Some(50));
        assert_eq!(count("Small"), Some(60));
        // Folders that are too small stay with the vault root.
        assert_eq!(count("Tiny"), None);
        assert_eq!(count("v"), Some(4));

        let distance = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        for (i, &(a, radius)) in layout.globes.iter().enumerate() {
            assert!(distance(a, [0.0; 3]) + radius <= 1.001);
            for &(b, other) in &layout.globes[i + 1..] {
                assert!(distance(a, b) > radius + other, "folder {i} overlaps");
            }
        }
        for (node, &group) in layout.nodes.iter().zip(&layout.group_of) {
            let (center, radius) = layout.globes[group];
            assert!((distance([node.x, node.y, node.z], center) - radius).abs() < 1e-3);
        }
    }

    #[test]
    fn folder_map_bundles_links_between_clusters() {
        let (notes, graph) = folder_vault();
        let layout = compute_layout(&notes, &graph);
        let small = layout.groups.iter().position(|group| group.label == "Small");
        assert_eq!(layout.bundles.len(), 4);
        assert!(layout.bundles.iter().all(|&(a, b, count)| {
            count == 50 && (Some(a) == small || Some(b) == small)
        }));
    }

    #[test]
    fn labels_never_overlap() {
        let mut labels = LabelAreas::default();
        assert!(labels.claim(100.0, 50.0, "First note", 11.0).is_some());
        assert!(labels.claim(110.0, 55.0, "Second", 11.0).is_none());
        assert!(labels.claim(300.0, 50.0, "Third", 11.0).is_some());
    }

    #[test]
    fn compute_layout_large_vault_finishes_fast_without_nan() {
        let count = 500;
        let mut notes = Vec::with_capacity(count);
        let mut contents = Vec::with_capacity(count);
        for i in 0..count {
            let p = PathBuf::from(format!("vault/Note{i}.md"));
            let next = (i + 1) % count;
            let skip = (i + 7) % count;
            let body = format!("[[Note{next}]] [[Note{skip}]]");
            notes.push(p.clone());
            contents.push((p, body));
        }
        let mut graph = KnowledgeGraph::new();
        graph.rebuild(&contents);

        let start = std::time::Instant::now();
        let layout = compute_layout(&notes, &graph);
        let elapsed = start.elapsed();

        assert_eq!(layout.nodes.len(), count);
        assert_eq!(layout.degrees.len(), count);
        assert!(elapsed.as_secs() < 2, "large layout took too long: {elapsed:?}");
        for node in &layout.nodes {
            assert!(node.x.is_finite());
            assert!(node.y.is_finite());
            assert!(node.x.abs() <= 1.0);
            assert!(node.y.abs() <= 1.0);
        }
    }
}
