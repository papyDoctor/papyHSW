//! What the pointer is on, and moving it.

use hsw_core::Point;
use hsw_core::polygon;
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
        for (i, &vertex) in ring.iter().enumerate() {
            vertices.push((p.distance(vertex), Selection::Vertex(id, i)));
            let (a, b) = polygon::edge(ring, i);
            let on_edge = polygon::closest_on_segment(p, a, b);
            edges.push((p.distance(on_edge), Selection::Edge(id, i)));
        }
    }
    nearest(vertices).or_else(|| nearest(edges)).or_else(|| {
        let hole = wall.holes.iter().rposition(|h| polygon::contains(h, p));
        hole.map(Selection::Hole)
    })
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
pub fn move_from(wall: &mut Wall, selection: Selection, original: &[Point], by: Point, step: f64) {
    let ring = wall.ring_mut(selection.ring());
    let by = match selection {
        Selection::Vertex(..) => by,
        _ => Point::new(snap(by.x, step), snap(by.y, step)),
    };
    for i in selection.points(original.len()) {
        let moved = original[i] + by;
        ring[i] = match selection {
            Selection::Vertex(..) => Point::new(snap(moved.x, step), snap(moved.y, step)),
            _ => moved,
        };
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
/// The new point stays on the edge, at a snapped distance from the edge's
/// start where that is possible.
pub fn split_edge(wall: &mut Wall, ring: RingId, i: usize, p: Point, step: f64) -> usize {
    let points = wall.ring_mut(ring);
    let (a, b) = polygon::edge(points, i);
    let length = a.distance(b);
    let mut along = a.distance(polygon::closest_on_segment(p, a, b));
    let snapped = snap(along, step);
    if snapped > 0.0 && snapped < length {
        along = snapped;
    }
    if along <= 0.0 || along >= length {
        along = length / 2.0;
    }
    let t = along / length;
    let new = Point::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
    points.insert(i + 1, new);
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
        wall.outline.insert(1, p(1990.0, 0.0));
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
        wall.outline[2] = p(1700.5, 1000.0);
        let original = wall.outline.clone();
        let top = Selection::Edge(RingId::Outline, 2);
        move_from(&mut wall, top, &original, p(2.0, 96.0), 50.0);
        assert_eq!(wall.outline[2], p(1700.5, 1100.0));
        assert_eq!(wall.outline[3], p(0.0, 1100.0));
        // The last edge wraps round to the first point.
        let left = Selection::Edge(RingId::Outline, 3);
        move_from(&mut wall, left, &original, p(-100.0, 0.0), 50.0);
        assert_eq!(
            (wall.outline[3], wall.outline[0]),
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
        assert_eq!((new, wall.outline[1]), (1, p(800.0, 0.0)));
        assert_eq!(wall.outline.len(), 5);
        // A slope: the point stays on the line, 500 from the edge's start.
        let mut wall = Wall {
            outline: vec![p(0.0, 0.0), p(3000.0, 4000.0), p(0.0, 4000.0)],
            holes: vec![],
        };
        split_edge(&mut wall, RingId::Outline, 0, p(310.0, 390.0), 100.0);
        assert!(wall.outline[1].distance(p(300.0, 400.0)) < 1e-9);
        // The last edge: the new point goes at the end of the ring.
        let new = split_edge(&mut wall, RingId::Outline, 3, p(0.0, 1000.0), 100.0);
        assert_eq!((new, wall.outline[4]), (4, p(0.0, 1000.0)));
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
