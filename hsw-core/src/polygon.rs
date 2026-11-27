//! Closed polygons, as slices of points with the last joined back to the first.
//!
//! Nothing here assumes a winding direction. Angles are in degrees,
//! counter-clockwise from the x axis.

use crate::Point;

fn cross(a: Point, b: Point) -> f64 {
    a.x * b.y - a.y * b.x
}

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

/// Edge `i`, from point `i` to the next one round the ring.
pub fn edge(ring: &[Point], i: usize) -> (Point, Point) {
    (ring[i], ring[(i + 1) % ring.len()])
}

pub fn edges(ring: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    (0..ring.len()).map(|i| edge(ring, i))
}

/// Positive when the ring runs counter-clockwise.
pub fn signed_area(ring: &[Point]) -> f64 {
    edges(ring).map(|(a, b)| cross(a, b)).sum::<f64>() / 2.0
}

pub fn perimeter(ring: &[Point]) -> f64 {
    edges(ring).map(|(a, b)| a.distance(b)).sum()
}

/// An axis-aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Point,
    pub max: Point,
}

impl Bounds {
    /// The smallest box round `points`, or `None` if there are none.
    pub fn of(points: impl IntoIterator<Item = Point>) -> Option<Bounds> {
        points.into_iter().fold(None, |bounds, p| {
            let Bounds { min, max } = bounds.unwrap_or(Bounds { min: p, max: p });
            Some(Bounds {
                min: Point::new(min.x.min(p.x), min.y.min(p.y)),
                max: Point::new(max.x.max(p.x), max.y.max(p.y)),
            })
        })
    }

    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }

    pub fn centre(&self) -> Point {
        Point::new(
            (self.min.x + self.max.x) / 2.0,
            (self.min.y + self.max.y) / 2.0,
        )
    }
}

/// The part of `ring` at least `inset` to the left of the line from `a` to
/// `b`.
///
/// Exact for a convex ring. A concave one can come out with edges doubled
/// back along the cut; those enclose nothing, so its area is still right.
pub fn keep_left_of(ring: &[Point], a: Point, b: Point, inset: f64) -> Vec<Point> {
    let length = a.distance(b);
    let side = |p: Point| cross(b - a, p - a) / length - inset;
    let mut kept = Vec::with_capacity(ring.len() + 4);
    for (p, q) in edges(ring) {
        let (p_side, q_side) = (side(p), side(q));
        if p_side >= 0.0 {
            kept.push(p);
        }
        if p_side * q_side < 0.0 {
            let t = p_side / (p_side - q_side);
            kept.push(Point::new(p.x + t * (q.x - p.x), p.y + t * (q.y - p.y)));
        }
    }
    kept
}

/// The area of the part of `ring` that lies inside `window`, a convex polygon
/// running counter-clockwise. `ring` may be any simple polygon, either way
/// round.
pub fn area_within(ring: &[Point], window: &[Point]) -> f64 {
    // Sutherland–Hodgman: cut the ring down by each side of the window in turn.
    let mut kept = ring.to_vec();
    for (a, b) in edges(window) {
        kept = keep_left_of(&kept, a, b, 0.0);
        if kept.len() < 3 {
            return 0.0;
        }
    }
    signed_area(&kept).abs()
}

/// The distance from `p` to the segment `a`–`b`.
pub fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    p.distance(closest_on_segment(p, a, b))
}

/// Whether `p` is inside the ring. Unspecified for a point exactly on an edge.
pub fn contains(ring: &[Point], p: Point) -> bool {
    let mut inside = false;
    for (a, b) in edges(ring) {
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

/// The point of segment `a`–`b` nearest to `p`.
pub fn closest_on_segment(p: Point, a: Point, b: Point) -> Point {
    let along = b - a;
    let length_squared = dot(along, along);
    if length_squared == 0.0 {
        return a;
    }
    let t = (dot(p - a, along) / length_squared).clamp(0.0, 1.0);
    Point::new(a.x + t * along.x, a.y + t * along.y)
}

/// The direction from `a` to `b`, in (-180, 180].
pub fn direction(a: Point, b: Point) -> f64 {
    let degrees = (b.y - a.y).atan2(b.x - a.x).to_degrees();
    if degrees == -180.0 { 180.0 } else { degrees }
}

/// The point `length` away from `from` in direction `degrees`.
///
/// Exact along the axes: a typed 90° gives a truly vertical edge.
pub fn polar(from: Point, length: f64, degrees: f64) -> Point {
    let turn = degrees.rem_euclid(360.0);
    let (sin, cos) = if turn == 0.0 {
        (0.0, 1.0)
    } else if turn == 90.0 {
        (1.0, 0.0)
    } else if turn == 180.0 {
        (0.0, -1.0)
    } else if turn == 270.0 {
        (-1.0, 0.0)
    } else {
        turn.to_radians().sin_cos()
    };
    Point::new(from.x + length * cos, from.y + length * sin)
}

/// The angle inside the ring at point `i`, in [0, 360].
pub fn interior_angle(ring: &[Point], i: usize) -> f64 {
    let n = ring.len();
    let (before, at, after) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
    let (arriving, leaving) = (at - before, after - at);
    let left_turn = cross(arriving, leaving)
        .atan2(dot(arriving, leaving))
        .to_degrees();
    if signed_area(ring) >= 0.0 {
        180.0 - left_turn
    } else {
        180.0 + left_turn
    }
}

/// Whether segments `a`–`b` and `c`–`d` have any point in common, ends included.
pub fn segments_touch(a: Point, b: Point, c: Point, d: Point) -> bool {
    let side = |p: Point, q: Point, r: Point| cross(q - p, r - p);
    // For `r` known to be on the line through `p` and `q`.
    let within = |p: Point, q: Point, r: Point| {
        r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y)
    };
    let (a_side, b_side) = (side(c, d, a), side(c, d, b));
    let (c_side, d_side) = (side(a, b, c), side(a, b, d));
    if a_side * b_side < 0.0 && c_side * d_side < 0.0 {
        return true;
    }
    (a_side == 0.0 && within(c, d, a))
        || (b_side == 0.0 && within(c, d, b))
        || (c_side == 0.0 && within(a, b, c))
        || (d_side == 0.0 && within(a, b, d))
}

/// Whether the ring crosses or touches itself anywhere other than at the
/// points where consecutive edges meet.
pub fn touches_itself(ring: &[Point]) -> bool {
    let n = ring.len();
    for i in 0..n {
        let (a, b) = edge(ring, i);
        for j in i + 1..n {
            let (c, d) = edge(ring, j);
            let touching = if j == i + 1 {
                folds_back(a, b, d)
            } else if i == 0 && j == n - 1 {
                folds_back(c, d, b)
            } else {
                segments_touch(a, b, c, d)
            };
            if touching {
                return true;
            }
        }
    }
    false
}

/// Whether the edge `b`–`c` runs back along the edge `a`–`b` it follows.
fn folds_back(a: Point, b: Point, c: Point) -> bool {
    cross(b - a, c - b) == 0.0 && dot(b - a, c - b) < 0.0
}

/// Whether any edge of one ring crosses or touches any edge of the other.
pub fn rings_touch(first: &[Point], second: &[Point]) -> bool {
    edges(first).any(|(a, b)| edges(second).any(|(c, d)| segments_touch(a, b, c, d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn square() -> Vec<Point> {
        vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)]
    }

    /// An L: a 10 × 10 square with its top-right quarter removed.
    fn ell() -> Vec<Point> {
        vec![
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(10.0, 5.0),
            p(5.0, 5.0),
            p(5.0, 10.0),
            p(0.0, 10.0),
        ]
    }

    fn reversed(mut ring: Vec<Point>) -> Vec<Point> {
        ring.reverse();
        ring
    }

    #[test]
    fn area_is_signed_by_winding() {
        assert_eq!(signed_area(&square()), 100.0);
        assert_eq!(signed_area(&reversed(square())), -100.0);
        assert_eq!(signed_area(&ell()), 75.0);
        assert_eq!(perimeter(&ell()), 40.0);
    }

    #[test]
    fn bounds_wrap_the_points() {
        let b = Bounds::of(ell()).unwrap();
        assert_eq!((b.min, b.max), (p(0.0, 0.0), p(10.0, 10.0)));
        assert_eq!(
            (b.width(), b.height(), b.centre()),
            (10.0, 10.0, p(5.0, 5.0))
        );
        assert_eq!(Bounds::of([]), None);
    }

    #[test]
    fn contains_follows_the_notch() {
        for ring in [ell(), reversed(ell())] {
            assert!(contains(&ring, p(2.0, 8.0)));
            assert!(contains(&ring, p(8.0, 2.0)));
            assert!(!contains(&ring, p(8.0, 8.0)));
            assert!(!contains(&ring, p(-1.0, 5.0)));
            assert!(!contains(&ring, p(11.0, 2.0)));
        }
    }

    #[test]
    fn area_within_a_window() {
        let window = |x: f64, y: f64, size: f64| {
            vec![
                p(x, y),
                p(x + size, y),
                p(x + size, y + size),
                p(x, y + size),
            ]
        };
        for ring in [ell(), reversed(ell())] {
            assert_eq!(
                area_within(&ring, &window(-5.0, -5.0, 30.0)),
                75.0,
                "all of it"
            );
            assert_eq!(
                area_within(&ring, &window(1.0, 1.0, 2.0)),
                4.0,
                "window inside"
            );
            assert_eq!(area_within(&ring, &window(20.0, 0.0, 5.0)), 0.0, "apart");
            assert_eq!(
                area_within(&ring, &window(6.0, 6.0, 3.0)),
                0.0,
                "in the notch"
            );
            assert_eq!(
                area_within(&ring, &window(4.0, 4.0, 2.0)),
                3.0,
                "over the corner"
            );
            assert_eq!(
                area_within(&ring, &window(10.0, 0.0, 5.0)),
                0.0,
                "sharing an edge"
            );
            // Across both arms of the L: the cut-down ring doubles back.
            assert_eq!(
                area_within(&ring, &window(3.0, 3.0, 10.0)),
                2.0 * 7.0 + 2.0 * 5.0
            );
        }
        let triangle = [p(0.0, 0.0), p(4.0, 0.0), p(0.0, 4.0)];
        assert!((area_within(&square(), &triangle) - 8.0).abs() < 1e-12);
    }

    #[test]
    fn keeping_left_of_a_line_cuts_a_convex_ring_exactly() {
        let (a, b) = (p(0.0, 20.0), p(0.0, -20.0));
        // Left of a line running down the y axis is x >= 0; inset 4, x >= 4.
        let kept = keep_left_of(&square(), a, b, 4.0);
        assert_eq!(
            kept,
            [p(4.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(4.0, 10.0)]
        );
        assert_eq!(keep_left_of(&square(), a, b, -1.0), square());
        assert!(keep_left_of(&square(), a, b, 11.0).is_empty());
        assert_eq!(
            distance_to_segment(p(3.0, 25.0), a, b),
            (9.0f64 + 25.0).sqrt()
        );
    }

    #[test]
    fn closest_point_stays_on_the_segment() {
        let (a, b) = (p(0.0, 0.0), p(10.0, 0.0));
        assert_eq!(closest_on_segment(p(4.0, 3.0), a, b), p(4.0, 0.0));
        assert_eq!(closest_on_segment(p(-5.0, 3.0), a, b), a);
        assert_eq!(closest_on_segment(p(50.0, -3.0), a, b), b);
        assert_eq!(closest_on_segment(p(1.0, 1.0), a, a), a);
    }

    #[test]
    fn polar_inverts_direction() {
        let from = p(3.0, -2.0);
        for degrees in [0.0, 30.0, 90.0, 135.0, 180.0, -90.0, -45.5] {
            let to = polar(from, 250.0, degrees);
            assert!((from.distance(to) - 250.0).abs() < 1e-9);
            assert!((direction(from, to) - degrees).abs() < 1e-9, "{degrees}");
        }
    }

    #[test]
    fn polar_is_exact_along_the_axes() {
        let o = p(0.0, 0.0);
        assert_eq!(polar(o, 1200.0, 90.0), p(0.0, 1200.0));
        assert_eq!(polar(o, 1200.0, 180.0), p(-1200.0, 0.0));
        assert_eq!(polar(o, 1200.0, -90.0), p(0.0, -1200.0));
        assert_eq!(polar(o, 1200.0, 360.0), p(1200.0, 0.0));
        assert_eq!(direction(o, p(-1.0, -0.0)), 180.0);
    }

    #[test]
    fn interior_angles_ignore_winding() {
        for ring in [ell(), reversed(ell())] {
            let mut angles: Vec<f64> = (0..6).map(|i| interior_angle(&ring, i)).collect();
            assert!((angles.iter().sum::<f64>() - 720.0).abs() < 1e-9);
            angles.sort_by(f64::total_cmp);
            assert_eq!(angles, [90.0, 90.0, 90.0, 90.0, 90.0, 270.0]);
        }
    }

    #[test]
    fn segments_touch_when_they_cross_or_meet() {
        let (a, b) = (p(0.0, 0.0), p(10.0, 10.0));
        assert!(segments_touch(a, b, p(0.0, 10.0), p(10.0, 0.0)));
        assert!(segments_touch(a, b, p(5.0, 5.0), p(9.0, 0.0)), "T junction");
        assert!(
            segments_touch(a, b, p(10.0, 10.0), p(20.0, 0.0)),
            "shared end"
        );
        assert!(segments_touch(a, b, p(5.0, 5.0), p(20.0, 20.0)), "overlap");
        assert!(
            !segments_touch(a, b, p(11.0, 11.0), p(20.0, 20.0)),
            "same line, apart"
        );
        assert!(!segments_touch(a, b, p(0.0, 1.0), p(5.0, 6.0)), "parallel");
        assert!(!segments_touch(a, b, p(6.0, 5.0), p(9.0, 0.0)));
    }

    #[test]
    fn simple_rings_do_not_touch_themselves() {
        assert!(!touches_itself(&square()));
        assert!(!touches_itself(&ell()));
        assert!(!touches_itself(&reversed(ell())));
        assert!(!touches_itself(&[p(0.0, 0.0), p(4.0, 0.0), p(0.0, 3.0)]));
    }

    #[test]
    fn a_bow_tie_touches_itself() {
        let bow_tie = [p(0.0, 0.0), p(10.0, 10.0), p(10.0, 0.0), p(0.0, 10.0)];
        assert!(touches_itself(&bow_tie));
    }

    #[test]
    fn a_point_dragged_onto_a_far_edge_touches() {
        let mut ring = ell();
        ring[3] = p(5.0, 0.0);
        assert!(touches_itself(&ring));
    }

    #[test]
    fn a_spike_folded_flat_touches_itself() {
        // The last point of the square pulled back onto the edge before it.
        let spike = [p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(10.0, 4.0)];
        assert!(touches_itself(&spike));
        // The same fold between the first two edges, and across the seam
        // between the last edge and the first.
        assert!(touches_itself(&[
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(4.0, 0.0),
            p(5.0, 5.0)
        ]));
        assert!(touches_itself(&[
            p(10.0, 0.0),
            p(4.0, 0.0),
            p(5.0, 5.0),
            p(0.0, 0.0)
        ]));
    }

    #[test]
    fn rings_touch_only_where_edges_meet() {
        let inner: Vec<Point> = square()
            .iter()
            .map(|q| p(q.x / 2.0 + 2.0, q.y / 2.0 + 2.0))
            .collect();
        assert!(!rings_touch(&square(), &inner), "nested");
        let shifted: Vec<Point> = square().iter().map(|q| p(q.x + 5.0, q.y + 5.0)).collect();
        assert!(rings_touch(&square(), &shifted), "overlapping");
        let beside: Vec<Point> = square().iter().map(|q| p(q.x + 10.0, q.y)).collect();
        assert!(rings_touch(&square(), &beside), "sharing an edge");
        let apart: Vec<Point> = square().iter().map(|q| p(q.x + 11.0, q.y)).collect();
        assert!(!rings_touch(&square(), &apart));
    }
}
