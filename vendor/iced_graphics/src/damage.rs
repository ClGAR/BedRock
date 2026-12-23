//! Compute the damage between frames.
use crate::core::Rectangle;

/// Diffs the damage regions given some previous and current primitives.
pub fn diff<T>(
    previous: &[T],
    current: &[T],
    bounds: impl Fn(&T) -> Vec<Rectangle>,
    diff: impl Fn(&T, &T) -> Vec<Rectangle>,
) -> Vec<Rectangle> {
    let damage = previous.iter().zip(current).flat_map(|(a, b)| diff(a, b));

    if previous.len() == current.len() {
        damage.collect()
    } else {
        let (smaller, bigger) = if previous.len() < current.len() {
            (previous, current)
        } else {
            (current, previous)
        };

        // Extend damage by the added/removed primitives
        damage
            .chain(bigger[smaller.len()..].iter().flat_map(bounds))
            .collect()
    }
}

/// Computes the damage regions given some previous and current primitives.
pub fn list<T>(
    previous: &[T],
    current: &[T],
    bounds: impl Fn(&T) -> Vec<Rectangle>,
    are_equal: impl Fn(&T, &T) -> bool,
) -> Vec<Rectangle> {
    diff(previous, current, &bounds, |a, b| {
        if are_equal(a, b) {
            vec![]
        } else {
            bounds(a).into_iter().chain(bounds(b)).collect()
        }
    })
}

/// Groups the given damage regions that are close together inside the given
/// bounds.
///
/// BedRock change: a region is compared with all others, not only with the next one, so a
/// large picture and the many labels on it are drawn once instead of once per label.
pub fn group(damage: Vec<Rectangle>, bounds: Rectangle) -> Vec<Rectangle> {
    const AREA_THRESHOLD: f32 = 20_000.0;

    let mut damage: Vec<Rectangle> = damage
        .into_iter()
        .filter_map(|region| region.intersection(&bounds))
        .filter(|region| region.width >= 1.0 && region.height >= 1.0)
        .collect();

    // The largest first, because it takes in most of the others.
    damage.sort_by(|a, b| b.area().total_cmp(&a.area()));

    let mut output: Vec<Rectangle> = Vec::new();

    for mut region in damage {
        // A region that has grown may reach others now.
        while let Some(near) = output.iter().position(|other| {
            other.union(&region).area() - other.area() - region.area()
                <= AREA_THRESHOLD
        }) {
            region = output.swap_remove(near).union(&region);
        }

        output.push(region);
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle { x, y, width, height }
    }

    #[test]
    fn labels_on_a_picture_are_drawn_with_it() {
        let picture = area(300.0, 40.0, 1400.0, 670.0);
        let far = area(300.0, 900.0, 100.0, 20.0);
        let labels = (0..9).map(|i| {
            area(400.0 + i as f32 * 120.0, 60.0 + i as f32 * 60.0, 90.0, 16.0)
        });
        let damage = labels.chain([far, picture, picture]).collect();
        let groups = group(damage, area(0.0, 0.0, 1920.0, 1040.0));
        assert_eq!(groups.len(), 2);
        assert!(groups.contains(&picture) && groups.contains(&far));
    }
}
