//! Brings two changed versions of a text together, line by line.

/// More work than this for one comparison, and the texts count as completely different.
const MAX_STEPS: usize = 4_000;

/// Pairs of equal lines in both texts, in order (Myers' algorithm).
pub(crate) fn matches(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (inner_a, inner_b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut pairs: Vec<(usize, usize)> = (0..start).map(|i| (i, i)).collect();
    pairs.extend(shortest_edit(inner_a, inner_b).into_iter().map(|(x, y)| (x + start, y + start)));
    pairs.extend((0..end).rev().map(|i| (a.len() - 1 - i, b.len() - 1 - i)));
    pairs
}

fn shortest_edit(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let most = ((n + m) as usize).min(MAX_STEPS);
    let offset = most as isize + 1;
    let mut far = vec![0_isize; 2 * most + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=most as isize {
        trace.push(far[(offset - d - 1) as usize..=(offset + d + 1) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let at = (offset + k) as usize;
            let mut x = if k == -d || (k != d && far[at - 1] < far[at + 1]) { far[at + 1] } else { far[at - 1] + 1 };
            while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            far[at] = x;
            if x >= n && x - k >= m {
                return walk_back(&trace, n, m);
            }
        }
    }
    Vec::new()
}

fn walk_back(trace: &[Vec<isize>], n: isize, m: isize) -> Vec<(usize, usize)> {
    let (mut x, mut y) = (n, m);
    let mut pairs = Vec::new();
    for (d, far) in trace.iter().enumerate().rev() {
        let d = d as isize;
        let at = |k: isize| far[(k + d + 1) as usize];
        let k = x - y;
        let before = if k == -d || (k != d && at(k - 1) < at(k + 1)) { k + 1 } else { k - 1 };
        let (from_x, from_y) = if d == 0 { (0, 0) } else { (at(before), at(before) - before) };
        while x > from_x && y > from_y {
            x -= 1;
            y -= 1;
            pairs.push((x as usize, y as usize));
        }
        (x, y) = (from_x, from_y);
    }
    pairs.reverse();
    pairs
}

/// Brings `ours` and `theirs` together, which both come from `base`. `None` if both changed
/// the same place in different ways.
pub fn three_way(base: &str, ours: &str, theirs: &str) -> Option<String> {
    if ours == theirs || theirs == base {
        return Some(ours.to_string());
    }
    if ours == base {
        return Some(theirs.to_string());
    }
    let lines = |text| str::split_inclusive(text, '\n').collect::<Vec<&str>>();
    let (base, ours, theirs) = (lines(base), lines(ours), lines(theirs));
    let place = |pairs: Vec<(usize, usize)>| {
        let mut places = vec![None; base.len()];
        for (at, other) in pairs {
            places[at] = Some(other);
        }
        places
    };
    let (in_ours, in_theirs) = (place(matches(&base, &ours)), place(matches(&base, &theirs)));

    let mut out = String::new();
    let (mut b, mut o, mut t) = (0, 0, 0);
    loop {
        // The next line that is the same in all three.
        let next = (b..base.len()).find_map(|at| Some((at, in_ours[at]?, in_theirs[at]?)));
        let (next_b, next_o, next_t) = next.unwrap_or((base.len(), ours.len(), theirs.len()));
        let (old, mine, other) = (&base[b..next_b], &ours[o..next_o], &theirs[t..next_t]);
        let chosen = if mine == other || other == old {
            mine
        } else if mine == old {
            other
        } else {
            return None;
        };
        chosen.iter().for_each(|line| out.push_str(line));
        if next.is_none() {
            return Some(out);
        }
        out.push_str(base[next_b]);
        (b, o, t) = (next_b + 1, next_o + 1, next_t + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_in_different_places_come_together() {
        let base = "a\nb\nc\nd\ne\n";
        assert_eq!(three_way(base, "a\nB\nc\nd\ne\n", "a\nb\nc\nd\nE\nf\n").as_deref(), Some("a\nB\nc\nd\nE\nf\n"));
        assert_eq!(three_way(base, "a\nc\nd\ne\n", "x\na\nb\nc\nd\ne\n").as_deref(), Some("x\na\nc\nd\ne\n"));
        assert_eq!(three_way(base, "a\nX\nc\nd\ne\n", "a\nX\nc\nd\ne\ny\n").as_deref(), Some("a\nX\nc\nd\ne\ny\n"));
        assert_eq!(three_way(base, base, "z").as_deref(), Some("z"));
        assert_eq!(three_way("", "a\n", "").as_deref(), Some("a\n"));
    }

    #[test]
    fn changes_in_the_same_place_are_refused() {
        assert_eq!(three_way("a\nb\nc\n", "a\nX\nc\n", "a\nY\nc\n"), None);
        assert_eq!(three_way("a\n", "a\nx\n", "a\ny\n"), None);
        assert_eq!(three_way("", "x", "y"), None);
        assert_eq!(three_way("a\nb\n", "a\n", "a\nB\n"), None, "deleted here, changed there");
    }

    #[test]
    fn nothing_is_lost_in_random_edits() {
        let mut seed = 7_u64;
        let mut random = move |limit: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % limit.max(1)
        };
        let mut merged = 0;
        for round in 0..400 {
            let base: Vec<String> = (0..random(30)).map(|i| format!("line {}\n", i % 11)).collect();
            let mut edit = |who: &str| {
                let mut lines = base.clone();
                let mut added = Vec::new();
                for i in 0..=random(3) {
                    let at = random(lines.len() + 1);
                    let line = format!("{who} {round} {i}\n");
                    if random(3) == 0 && at < lines.len() && !lines[at].starts_with(who) {
                        lines[at] = line.clone();
                    } else {
                        lines.insert(at, line.clone());
                    }
                    added.push(line);
                }
                (lines.concat(), added)
            };
            let ((ours, mine), (theirs, other)) = (edit("ours"), edit("theirs"));
            if let Some(text) = three_way(&base.concat(), &ours, &theirs) {
                merged += 1;
                for line in mine.iter().chain(&other) {
                    assert_eq!(text.matches(line.as_str()).count(), 1, "{line}");
                }
            }
        }
        assert!(merged > 150, "{merged}");
    }

    #[test]
    fn very_different_texts_do_not_take_forever() {
        let text = |word: &str| (0..9000).map(|i| format!("{word} {i}\n")).collect::<String>();
        assert_eq!(three_way(&text("a"), &text("b"), &text("c")), None);
    }
}
