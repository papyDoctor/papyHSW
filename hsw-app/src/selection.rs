//! What the pointer is on, and moving it.

use hsw_core::Point;
use hsw_core::polygon;
use hsw_core::ring::{self, Corner};
use hsw_core::wall::{RingId, Wall};

/// The part of the wall being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    /// A point of a ring.
    Vertex(RingId, usize),
    /// The edge from that point to the next.
    Edge(RingId, usize),
    /// A hole as a whole.
    Hole(usize),
}

impl Selection {
    pub fn ring(self) -> RingId {
        match self {
            Selection::Vertex(ring, _) | Selection::Edge(ring, _) => ring,
            Selection::Hole(index) => RingId::Hole(index),
        }
    }

    /// Whether `wall` still has what this names: after an undo it may not.
    pub fn exists_in(self, wall: &Wall) -> bool {
        let ring_exists = match self.ring() {
            RingId::Outline => true,
            RingId::Hole(index) => index < wall.holes.len(),
        };
        ring_exists
            && match self {
                Selection::Vertex(ring, i) | Selection::Edge(ring, i) => i < wall.ring(ring).len(),
                Selection::Hole(_) => true,
            }
    }

    /// Which points of a ring of `len` points move with this selection.
    fn points(self, len: usize) -> Vec<usize> {
        match self {
            Selection::Vertex(_, i) => vec![i],
            Selection::Edge(_, i) => vec![i, (i + 1) % len],
            Selection::Hole(_) => (0..len).collect(),
        }
    }
}

/// What lies within `reach` of `p`: a point if there is one, failing that an
/// edge, failing that the hole `p` is in.
pub fn pick(wall: &Wall, p: Point, reach: f64) -> Option<Selection> {
    let nearest = |candidates: Vec<(f64, Selection)>| {
        candidates
            .into_iter()
            .filter(|(distance, _)| *distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, selection)| selection)
    };
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    for (id, ring) in wall.rings() {
        for (i, side) in ring::sides(ring).enumerate() {
            vertices.push((p.distance(side.a), Selection::Vertex(id, i)));
            edges.push((p.distance(side.closest(p)), Selection::Edge(id, i)));
        }
    }
    nearest(vertices).or_else(|| nearest(edges)).or_else(|| {
        let inside = |hole: &Vec<Corner>| polygon::contains(&ring::trace(hole), p);
        wall.holes.iter().rposition(inside).map(Selection::Hole)
    })
}

/// The side whose middle is within `reach` of `p`: the handle that bends it.
/// Sides shorter than `shortest` have none: their middle is too near their
/// ends to be told from them.
pub fn bend_handle(wall: &Wall, p: Point, reach: f64, shortest: f64) -> Option<(RingId, usize)> {
    let mut handles = Vec::new();
    for (id, ring) in wall.rings() {
        for (i, side) in ring::sides(ring).enumerate() {
            let distance = p.distance(side.middle());
            if distance <= reach && side.length() >= shortest {
                handles.push((distance, (id, i)));
            }
        }
    }
    handles
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, handle)| handle)
}

/// Bends side `i` of `ring` so that its middle comes level with `p`, at a
/// snapped distance from the straight line between its ends.
pub fn bend_to(wall: &mut Wall, ring: RingId, i: usize, p: Point, step: f64) {
    let corners = wall.ring_mut(ring);
    corners[i].bend = snap(ring::side(corners, i).bend_toward(p), step);
}

/// `value` rounded to a multiple of `step`; unchanged if `step` is zero.
pub fn snap(value: f64, step: f64) -> f64 {
    if step > 0.0 {
        (value / step).round() * step
    } else {
        value
    }
}

/// Moves the selection by `by` from where it was in `original`, a copy of its
/// ring taken when the move began.
///
/// A lone point lands on the snap grid. An edge or a hole moves by a snapped
/// distance instead, so that it keeps its shape.
///
/// A circle whose point is dragged stays a circle and changes size.
pub fn move_from(wall: &mut Wall, selection: Selection, original: &[Corner], by: Point, step: f64) {
    let corners = wall.ring_mut(selection.ring());
    if corners.len() != original.len() {
        return;
    }
    corners.clone_from_slice(original);
    if let Selection::Vertex(_, i) = selection {
        let moved = original[i].at + by;
        let landed = Point::new(snap(moved.x, step), snap(moved.y, step));
        ring::move_corner(corners, i, landed);
        return;
    }
    let by = Point::new(snap(by.x, step), snap(by.y, step));
    for i in selection.points(original.len()) {
        corners[i].at = original[i].at + by;
    }
}

/// Whether [`delete`] would remove anything.
pub fn can_delete(wall: &Wall, selection: Selection) -> bool {
    match selection {
        Selection::Vertex(ring, _) => wall.ring(ring).len() > 3,
        Selection::Edge(..) => false,
        Selection::Hole(_) => true,
    }
}

/// Removes the selected point or hole. A ring keeps at least three points,
/// and an edge is not something that can be removed.
pub fn delete(wall: &mut Wall, selection: Selection) {
    if !can_delete(wall, selection) {
        return;
    }
    match selection {
        Selection::Vertex(ring, i) => {
            wall.ring_mut(ring).remove(i);
        }
        Selection::Hole(index) => {
            wall.holes.remove(index);
        }
        Selection::Edge(..) => {}
    }
}

/// Splits edge `i` of `ring` at the point of it nearest to `p`, and returns
/// the index of the new point.
///
/// The new point stays on the edge, at a snapped distance along it from the
/// edge's start where that is possible. An arc stays the same arc, in two
/// parts.
pub fn split_edge(wall: &mut Wall, ring: RingId, i: usize, p: Point, step: f64) -> usize {
    let corners = wall.ring_mut(ring);
    let side = ring::side(corners, i);
    let length = side.length();
    let mut along = side.share(p) * length;
    let snapped = snap(along, step);
    if snapped > 0.0 && snapped < length {
        along = snapped;
    }
    if along <= 0.0 || along >= length {
        along = length / 2.0;
    }
    split_at(corners, i, along / length)
}

/// Puts a corner on side `i`, `share` of the way along it, and returns its
/// index.
pub fn split_at(corners: &mut Vec<Corner>, i: usize, share: f64) -> usize {
    let side = ring::side(corners, i);
    let (before, after) = side.split(share);
    corners[i].bend = before;
    let new = Corner {
        at: side.at(share),
        bend: after,
    };
    corners.insert(i + 1, new);
    i + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use hsw_core::wall::rectangle;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn wall() -> Wall {
        let mut wall = Wall::rectangle(2000.0, 1000.0);
        wall.holes.push(rectangle(p(500.0, 300.0), 400.0, 300.0));
        wall
    }

    #[test]
    fn a_point_wins_over_the_edges_that_meet_there() {
        let pick = |x, y| pick(&wall(), p(x, y), 10.0);
        assert_eq!(
            pick(2003.0, 4.0),
            Some(Selection::Vertex(RingId::Outline, 1))
        );
        assert_eq!(
            pick(1000.0, -6.0),
            Some(Selection::Edge(RingId::Outline, 0))
        );
        assert_eq!(
            pick(1997.0, 500.0),
            Some(Selection::Edge(RingId::Outline, 1))
        );
        assert_eq!(pick(1000.0, -11.0), None);
        assert_eq!(pick(1500.0, 800.0), None, "bare wall");
    }

    #[test]
    fn holes_are_picked_by_point_edge_or_inside() {
        let pick = |x, y| pick(&wall(), p(x, y), 10.0);
        let hole = RingId::Hole(0);
        assert_eq!(pick(502.0, 298.0), Some(Selection::Vertex(hole, 0)));
        assert_eq!(pick(905.0, 450.0), Some(Selection::Edge(hole, 1)));
        assert_eq!(pick(700.0, 450.0), Some(Selection::Hole(0)));
    }

    #[test]
    fn the_nearer_of_two_points_is_picked() {
        let mut wall = wall();
        wall.outline.insert(1, p(1990.0, 0.0).into());
        let picked = pick(&wall, p(1994.0, 0.0), 10.0);
        assert_eq!(picked, Some(Selection::Vertex(RingId::Outline, 1)));
    }

    #[test]
    fn a_selection_can_outlive_what_it_named() {
        let wall = wall();
        assert!(Selection::Vertex(RingId::Outline, 3).exists_in(&wall));
        assert!(!Selection::Vertex(RingId::Outline, 4).exists_in(&wall));
        assert!(Selection::Hole(0).exists_in(&wall));
        assert!(!Selection::Hole(1).exists_in(&wall));
        assert!(!Selection::Edge(RingId::Hole(1), 0).exists_in(&wall));
    }

    #[test]
    fn a_dragged_point_lands_on_the_grid() {
        let mut wall = wall();
        let original = wall.outline.clone();
        let corner = Selection::Vertex(RingId::Outline, 2);
        move_from(&mut wall, corner, &original, p(-203.0, 48.0), 10.0);
        assert_eq!(wall.outline[2], p(1800.0, 1050.0));
        // Always from the original, so a drag does not accumulate rounding.
        move_from(&mut wall, corner, &original, p(-204.0, 44.0), 10.0);
        assert_eq!(wall.outline[2], p(1800.0, 1040.0));
        move_from(&mut wall, corner, &original, p(0.4, 0.3), 0.0);
        assert_eq!(wall.outline[2], p(2000.4, 1000.3));
        assert_eq!(wall.outline[1], original[1]);
    }

    #[test]
    fn a_dragged_edge_or_hole_keeps_its_shape() {
        let mut wall = wall();
        wall.outline[2] = p(1700.5, 1000.0).into();
        let original = wall.outline.clone();
        let top = Selection::Edge(RingId::Outline, 2);
        move_from(&mut wall, top, &original, p(2.0, 96.0), 50.0);
        assert_eq!(wall.outline[2], p(1700.5, 1100.0));
        assert_eq!(wall.outline[3], p(0.0, 1100.0));
        // The last edge wraps round to the first point.
        let left = Selection::Edge(RingId::Outline, 3);
        move_from(&mut wall, left, &original, p(-100.0, 0.0), 50.0);
        assert_eq!(
            (wall.outline[3].at, wall.outline[0].at),
            (p(-100.0, 1000.0), p(-100.0, 0.0))
        );

        let original = wall.holes[0].clone();
        move_from(
            &mut wall,
            Selection::Hole(0),
            &original,
            p(26.0, -24.0),
            50.0,
        );
        assert_eq!(wall.holes[0], rectangle(p(550.0, 300.0), 400.0, 300.0));
    }

    #[test]
    fn deleting_leaves_a_ring_its_three_points() {
        let mut wall = wall();
        delete(&mut wall, Selection::Edge(RingId::Outline, 0));
        assert_eq!(wall, self::wall());
        delete(&mut wall, Selection::Vertex(RingId::Outline, 1));
        assert_eq!(
            wall.outline,
            [p(0.0, 0.0), p(2000.0, 1000.0), p(0.0, 1000.0)]
        );
        assert!(!can_delete(&wall, Selection::Vertex(RingId::Outline, 1)));
        delete(&mut wall, Selection::Vertex(RingId::Outline, 1));
        assert_eq!(wall.outline.len(), 3);
        delete(&mut wall, Selection::Hole(0));
        assert!(wall.holes.is_empty());
    }

    #[test]
    fn splitting_an_edge_puts_a_point_on_it() {
        let mut wall = wall();
        let new = split_edge(&mut wall, RingId::Outline, 0, p(803.0, 40.0), 10.0);
        assert_eq!((new, wall.outline[1].at), (1, p(800.0, 0.0)));
        assert_eq!(wall.outline.len(), 5);
        // A slope: the point stays on the line, 500 from the edge's start.
        let mut wall = Wall::new(vec![p(0.0, 0.0), p(3000.0, 4000.0), p(0.0, 4000.0)], vec![]);
        split_edge(&mut wall, RingId::Outline, 0, p(310.0, 390.0), 100.0);
        assert!(wall.outline[1].at.distance(p(300.0, 400.0)) < 1e-9);
        // The last edge: the new point goes at the end of the ring.
        let new = split_edge(&mut wall, RingId::Outline, 3, p(0.0, 1000.0), 100.0);
        assert_eq!((new, wall.outline[4].at), (4, p(0.0, 1000.0)));
    }

    #[test]
    fn an_arc_is_picked_along_its_curve_and_bent_by_its_middle() {
        let mut wall = wall();
        // The bottom edge, bowed 200 out of the wall.
        wall.outline[0].bend = 200.0;
        let edge = Some(Selection::Edge(RingId::Outline, 0));
        assert_eq!(pick(&wall, p(1000.0, -195.0), 10.0), edge);
        assert_eq!(pick(&wall, p(1000.0, 0.0), 10.0), None, "the chord is bare");
        let handle = |x, y| bend_handle(&wall, p(x, y), 10.0, 60.0);
        assert_eq!(handle(1004.0, -203.0), Some((RingId::Outline, 0)));
        assert_eq!(handle(1300.0, -190.0), None, "on the edge, off its middle");
        assert_eq!(handle(700.0, 303.0), Some((RingId::Hole(0), 0)));
        // An edge too short has no handle.
        assert_eq!(bend_handle(&wall, p(700.0, 303.0), 10.0, 500.0), None);

        bend_to(&mut wall, RingId::Outline, 0, p(400.0, -148.0), 10.0);
        assert_eq!(wall.outline[0].bend, 150.0);
        bend_to(&mut wall, RingId::Outline, 0, p(400.0, 62.0), 10.0);
        assert_eq!(wall.outline[0].bend, -60.0);
        bend_to(&mut wall, RingId::Outline, 0, p(400.0, 3.0), 10.0);
        assert_eq!(wall, self::wall(), "back on the line: straight again");
    }

    #[test]
    fn a_round_hole_is_picked_resized_and_moved() {
        let mut wall = wall();
        wall.holes[0] = ring::circle(p(700.0, 450.0), 300.0);
        assert_eq!(pick(&wall, p(700.0, 450.0), 10.0), Some(Selection::Hole(0)));
        assert_eq!(
            pick(&wall, p(820.0, 570.0), 10.0),
            None,
            "outside the round"
        );
        let original = wall.holes[0].clone();
        let right = Selection::Vertex(RingId::Hole(0), 1);
        assert_eq!(pick(&wall, p(852.0, 449.0), 10.0), Some(right));
        move_from(&mut wall, right, &original, p(98.0, 0.0), 50.0);
        assert_eq!(
            ring::as_circle(&wall.holes[0]),
            Some((p(750.0, 450.0), 400.0))
        );
        let original = wall.holes[0].clone();
        move_from(&mut wall, Selection::Hole(0), &original, p(0.0, 52.0), 50.0);
        assert_eq!(
            ring::as_circle(&wall.holes[0]),
            Some((p(750.0, 500.0), 400.0))
        );
        assert!(!can_delete(&wall, right));
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn splitting_an_arc_leaves_it_the_same_arc() {
        let mut wall = Wall::rectangle(80.0, 500.0);
        // Chord 80 and bend 20: a radius of 50, centred 30 above the floor.
        wall.outline[0].bend = 20.0;
        let traced = wall.area();
        let new = split_edge(&mut wall, RingId::Outline, 0, p(40.0, -30.0), 0.0);
        assert_eq!(new, 1);
        assert!(wall.outline[1].at.distance(p(40.0, -20.0)) < 1e-9);
        for side in ring::sides(&wall.outline).take(2) {
            assert!((side.radius().unwrap() - 50.0).abs() < 1e-9);
            assert!(side.bend > 0.0);
        }
        assert!((wall.area() - traced).abs() < 1.0);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn splitting_never_repeats_an_end() {
        let mut wall = Wall::rectangle(30.0, 30.0);
        split_edge(&mut wall, RingId::Outline, 0, p(1.0, 0.0), 50.0);
        assert_eq!(
            wall.outline[1],
            p(1.0, 0.0),
            "the grid has no room: unsnapped"
        );
        let mut wall = Wall::rectangle(30.0, 30.0);
        split_edge(&mut wall, RingId::Outline, 0, p(-9.0, 0.0), 50.0);
        assert_eq!(wall.outline[1], p(15.0, 0.0), "beyond the end: the middle");
        assert_eq!(wall.problems(), []);
    }
}
