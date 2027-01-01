//! The rules of a keyboard ring over the things on a surface (LINK-089, DRAW-069): where an arrow goes and the order Tab
//! walks. Plain numbers, so that any view can use them; a place is asked for when it is needed, nothing is copied.

/// The item the arrow `dir` (a unit vector along an axis, `x` to the right and `y` down) goes to from `from`: of the `n`
/// items those in the quarter of the plane that way, the nearest; none when there is none.
pub fn nearest_towards(n: usize, place: impl Fn(usize) -> (f32, f32), from: usize, dir: (f32, f32)) -> Option<usize> {
    if from >= n {
        return None;
    }
    let here = place(from);
    // how far that way and how far to the side, and the square of the distance
    let measure = |i: usize| {
        let p = place(i);
        let (x, y) = (p.0 - here.0, p.1 - here.1);
        (x * dir.0 + y * dir.1, (x * dir.1 - y * dir.0).abs(), x * x + y * y)
    };
    let ahead = |i: &usize| {
        let (along, across, _) = measure(*i);
        *i != from && along > 0.0 && across <= along
    };
    (0..n).filter(ahead).min_by(|a, b| measure(*a).2.total_cmp(&measure(*b).2))
}

/// The order Tab goes through the `n` items: the hits of a search first, else `from`, its neighbours, their neighbours
/// and so on; then every item that is left, in its own order, so that each one is reached.
pub fn walk_order(n: usize, edges: &[(usize, usize)], hits: &[bool], from: usize) -> Vec<usize> {
    let mut seen = vec![false; n];
    let mut order: Vec<usize> = (0..n).filter(|i| hits.get(*i) == Some(&true)).collect();
    order.iter().for_each(|i| seen[*i] = true);
    if order.is_empty() {
        let mut near: Vec<Vec<usize>> = vec![Vec::new(); n];
        for &(a, b) in edges {
            near[a].push(b);
            near[b].push(a);
        }
        if from < n {
            seen[from] = true;
            order.push(from);
        }
        let mut next = 0;
        while let Some(&i) = order.get(next) {
            for &j in &near[i] {
                if !std::mem::replace(&mut seen[j], true) {
                    order.push(j);
                }
            }
            next += 1;
        }
    }
    order.extend((0..n).filter(|i| !seen[*i]));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: (f32, f32) = (-1.0, 0.0);
    const RIGHT: (f32, f32) = (1.0, 0.0);
    const UP: (f32, f32) = (0.0, -1.0);
    const DOWN: (f32, f32) = (0.0, 1.0);

    // spec: LINK-089
    #[test]
    fn link_089_an_arrow_goes_to_the_nearest_node_that_way_and_stays_when_there_is_none() {
        let pos = [(0.0, 0.0), (10.0, 2.0), (30.0, 0.0), (5.0, 40.0), (-8.0, -8.0)];
        let go = |from: usize, dir| nearest_towards(pos.len(), |i| pos[i], from, dir);
        assert_eq!(go(0, RIGHT), Some(1), "right: the nearer of the two");
        assert_eq!(go(0, DOWN), Some(3), "down");
        assert_eq!(go(0, LEFT), Some(4), "left: on the diagonal counts");
        assert_eq!(go(0, UP), Some(4), "up");
        assert_eq!(go(2, RIGHT), None, "nothing right of the last");
        assert_eq!(go(9, RIGHT), None);
    }

    // spec: LINK-089
    #[test]
    fn link_089_tab_walks_neighbours_or_hits_first_and_reaches_every_node() {
        let edges = [(0, 2), (2, 3), (4, 5)];
        assert_eq!(walk_order(6, &edges, &[], 2), [2, 0, 3, 1, 4, 5]);
        assert_eq!(walk_order(4, &edges[..2], &[false, true, false, true], 0), [1, 3, 0, 2]);
        assert!(walk_order(0, &[], &[], 0).is_empty());
    }
}
