//! Rings whose sides may be arcs of a circle.
//!
//! A ring is a slice of corners, the last joined back to the first. Each
//! corner says how the side that leaves it is bent. The honeycomb, the plates
//! and the solids never see an arc: they work on the ring as [`trace`] draws
//! it, in straight steps too short to tell from the curve.

use crate::Point;
use crate::polygon;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// How far a traced arc may stray from the true one, in millimetres.
pub const TOLERANCE: f64 = 0.05;
/// A bend or a chord smaller than this is none at all.
const FLAT: f64 = 1e-9;
/// However small the circle, a full turn of it is traced in at least this
/// many steps, so that it keeps some area.
const FEWEST_STEPS_PER_TURN: f64 = 12.0;
/// No arc is traced in more steps than this.
const MOST_STEPS: f64 = 2000.0;

/// A corner of a ring, and the bend of the side from it to the next corner.
///
/// Written to files as `[x, y]`, or `[x, y, bend]` when the side is an arc.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub struct Corner {
    pub at: Point,
    /// How far the middle of the side stands off the straight line between
    /// its ends, in millimetres: zero for a straight side, positive for an
    /// arc that bulges to the right of the way round the ring, negative to
    /// the left.
    pub bend: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Written {
    Straight([f64; 2]),
    Bent([f64; 3]),
}

impl From<Written> for Corner {
    fn from(written: Written) -> Corner {
        let (Written::Straight([x, y]) | Written::Bent([x, y, _])) = written;
        let bend = match written {
            Written::Straight(_) => 0.0,
            Written::Bent([_, _, bend]) => bend,
        };
        Corner {
            at: Point::new(x, y),
            bend,
        }
    }
}

impl From<Corner> for Written {
    fn from(corner: Corner) -> Written {
        let Point { x, y } = corner.at;
        if corner.bend == 0.0 {
            Written::Straight([x, y])
        } else {
            Written::Bent([x, y, corner.bend])
        }
    }
}

impl From<Point> for Corner {
    fn from(at: Point) -> Corner {
        Corner { at, bend: 0.0 }
    }
}

/// A corner with a straight side is no more than the point it is at.
impl PartialEq<Point> for Corner {
    fn eq(&self, point: &Point) -> bool {
        self.at == *point && self.bend == 0.0
    }
}

/// One side of a ring: from `a` to `b`, bent as [`Corner::bend`] says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub a: Point,
    pub b: Point,
    pub bend: f64,
}

/// The circle a bent side is part of, and the part it is.
struct Arc {
    centre: Point,
    radius: f64,
    /// The direction from the centre to the side's start, in radians.
    start: f64,
    /// The angle turned from start to end: positive counter-clockwise.
    sweep: f64,
}

impl Arc {
    fn at(&self, share: f64) -> Point {
        let (sin, cos) = (self.start + share * self.sweep).sin_cos();
        Point::new(
            self.centre.x + self.radius * cos,
            self.centre.y + self.radius * sin,
        )
    }

    /// How far round the arc the direction from the centre to `p` is, as a
    /// share of the sweep; more than one when `p` is beside the arc.
    fn share(&self, p: Point) -> f64 {
        let angle = (p.y - self.centre.y).atan2(p.x - self.centre.x);
        let turned = ((angle - self.start) * self.sweep.signum()).rem_euclid(TAU);
        turned / self.sweep.abs()
    }

    /// The bend of the part of this arc that turns through `share` of it.
    fn bend_of(&self, share: f64) -> f64 {
        let half = share * self.sweep.abs() / 2.0;
        (self.radius * (1.0 - half.cos())).copysign(self.sweep)
    }
}

impl Side {
    /// The distance between the ends, straight across.
    pub fn chord(&self) -> f64 {
        self.a.distance(self.b)
    }

    pub fn is_straight(&self) -> bool {
        self.bend.abs() < FLAT || self.chord() < FLAT
    }

    /// The unit vector pointing to the right of the way from `a` to `b`.
    fn right(&self) -> Point {
        let chord = self.chord();
        Point::new(
            (self.b.y - self.a.y) / chord,
            -(self.b.x - self.a.x) / chord,
        )
    }

    fn halfway(&self) -> Point {
        Point::new((self.a.x + self.b.x) / 2.0, (self.a.y + self.b.y) / 2.0)
    }

    /// The radius of the arc; `None` for a straight side.
    pub fn radius(&self) -> Option<f64> {
        let (chord, bend) = (self.chord(), self.bend.abs());
        (!self.is_straight()).then(|| (chord * chord / 4.0 + bend * bend) / (2.0 * bend))
    }

    fn arc(&self) -> Option<Arc> {
        let radius = self.radius()?;
        let (halfway, right) = (self.halfway(), self.right());
        // From the middle of the chord, the centre is on the side away from
        // the bulge, unless the arc is more than half a circle.
        let off = (self.bend.abs() - radius) * self.bend.signum();
        let centre = Point::new(halfway.x + off * right.x, halfway.y + off * right.y);
        Some(Arc {
            centre,
            radius,
            start: (self.a.y - centre.y).atan2(self.a.x - centre.x),
            sweep: (4.0 * (2.0 * self.bend.abs() / self.chord()).atan()).copysign(self.bend),
        })
    }

    /// The point of the side midway between its ends: on an arc, the top of
    /// the bulge.
    pub fn middle(&self) -> Point {
        if self.is_straight() {
            return self.halfway();
        }
        let (halfway, right) = (self.halfway(), self.right());
        Point::new(
            halfway.x + self.bend * right.x,
            halfway.y + self.bend * right.y,
        )
    }

    /// The length along the side.
    pub fn length(&self) -> f64 {
        match self.arc() {
            Some(arc) => arc.radius * arc.sweep.abs(),
            None => self.chord(),
        }
    }

    /// The side in straight steps: from `a`, up to but leaving out `b`.
    pub fn points(&self) -> Vec<Point> {
        let Some(arc) = self.arc() else {
            return vec![self.a];
        };
        let within_tolerance = 2.0 * (1.0 - TOLERANCE / arc.radius).clamp(-1.0, 1.0).acos();
        let step = within_tolerance.min(TAU / FEWEST_STEPS_PER_TURN);
        let steps = (arc.sweep.abs() / step).ceil().clamp(1.0, MOST_STEPS);
        let mut points = vec![self.a];
        points.extend((1..steps as usize).map(|k| arc.at(k as f64 / steps)));
        points
    }

    /// The point of the side nearest to `p`.
    pub fn closest(&self, p: Point) -> Point {
        self.at(self.share(p))
    }

    /// How far along the side its point nearest to `p` is: 0 at `a`, 1 at `b`.
    pub fn share(&self, p: Point) -> f64 {
        let Some(arc) = self.arc() else {
            let chord = self.chord();
            if chord < FLAT {
                return 0.0;
            }
            return self
                .a
                .distance(polygon::closest_on_segment(p, self.a, self.b))
                / chord;
        };
        if p == arc.centre {
            return 0.0;
        }
        let share = arc.share(p);
        if share <= 1.0 {
            share
        } else if p.distance(self.a) <= p.distance(self.b) {
            0.0
        } else {
            1.0
        }
    }

    /// The point `share` of the way along the side.
    pub fn at(&self, share: f64) -> Point {
        if share <= 0.0 {
            return self.a;
        }
        if share >= 1.0 {
            return self.b;
        }
        match self.arc() {
            Some(arc) => arc.at(share),
            None => Point::new(
                self.a.x + share * (self.b.x - self.a.x),
                self.a.y + share * (self.b.y - self.a.y),
            ),
        }
    }

    /// The bends of the two sides this one becomes when a corner is put on
    /// it `share` of the way along: both stay on the same arc.
    pub fn split(&self, share: f64) -> (f64, f64) {
        match self.arc() {
            Some(arc) => (arc.bend_of(share), arc.bend_of(1.0 - share)),
            None => (0.0, 0.0),
        }
    }

    /// The bend that puts the middle of the side as far off the straight
    /// line between its ends as `p` is, on the side `p` is.
    pub fn bend_toward(&self, p: Point) -> f64 {
        if self.chord() < FLAT {
            return 0.0;
        }
        let (halfway, right) = (self.halfway(), self.right());
        (p.x - halfway.x) * right.x + (p.y - halfway.y) * right.y
    }

    /// The bend of the arc of that radius that is less than half a circle,
    /// bulging the way the side already does, or to the right if it is
    /// straight. A radius too short to span the ends gives the half circle.
    pub fn bend_for_radius(&self, radius: f64) -> f64 {
        let half = self.chord() / 2.0;
        let radius = radius.max(half);
        let bend = radius - (radius * radius - half * half).sqrt();
        if self.bend < 0.0 { -bend } else { bend }
    }
}

/// Side `i`, from corner `i` to the next one round the ring.
pub fn side(ring: &[Corner], i: usize) -> Side {
    Side {
        a: ring[i].at,
        b: ring[(i + 1) % ring.len()].at,
        bend: ring[i].bend,
    }
}

pub fn sides(ring: &[Corner]) -> impl Iterator<Item = Side> + '_ {
    (0..ring.len()).map(|i| side(ring, i))
}

/// The ring as a polygon: its corners, and along each arc the points that
/// keep the polygon within [`TOLERANCE`] of it.
pub fn trace(ring: &[Corner]) -> Vec<Point> {
    sides(ring).flat_map(|side| side.points()).collect()
}

/// A ring of straight sides through `points`.
pub fn straight(points: impl IntoIterator<Item = Point>) -> Vec<Corner> {
    points.into_iter().map(Corner::from).collect()
}

/// A circle, counter-clockwise: two corners level with its centre and a half
/// circle from each to the other.
pub fn circle(centre: Point, diameter: f64) -> Vec<Corner> {
    let radius = diameter / 2.0;
    [-radius, radius]
        .map(|x| Corner {
            at: Point::new(centre.x + x, centre.y),
            bend: radius,
        })
        .to_vec()
}

/// The centre and the diameter of a ring that is a circle made as
/// [`circle`] makes one, wherever its two corners have since gone.
pub fn as_circle(ring: &[Corner]) -> Option<(Point, f64)> {
    let [first, second] = ring else {
        return None;
    };
    let across = side(ring, 0);
    let diameter = across.chord();
    let half_circle = |bend: f64| (bend.abs() - diameter / 2.0).abs() < 1e-6 * diameter.max(1.0);
    let round = half_circle(first.bend)
        && half_circle(second.bend)
        && first.bend.signum() == second.bend.signum();
    (round && diameter >= FLAT).then(|| (across.halfway(), diameter))
}

/// Moves corner `i` to `to`. A circle stays a circle: moving one of its two
/// corners changes its size.
pub fn move_corner(ring: &mut [Corner], i: usize, to: Point) {
    let was_circle = as_circle(ring).is_some();
    ring[i].at = to;
    if was_circle {
        let radius = side(ring, 0).chord() / 2.0;
        for corner in ring {
            corner.bend = radius.copysign(corner.bend);
        }
    }
}

/// Moves the whole ring by `by`.
pub fn shift(ring: &mut [Corner], by: Point) {
    for corner in ring {
        corner.at = corner.at + by;
    }
}

/// The length round the ring.
pub fn perimeter(ring: &[Corner]) -> f64 {
    sides(ring).map(|side| side.length()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn bent(a: Point, b: Point, bend: f64) -> Side {
        Side { a, b, bend }
    }

    fn close(a: Point, b: Point) -> bool {
        a.distance(b) < 1e-9
    }

    #[test]
    fn a_positive_bend_bulges_to_the_right_of_the_way_round() {
        let side = bent(p(0.0, 0.0), p(100.0, 0.0), 20.0);
        assert!(close(side.middle(), p(50.0, -20.0)));
        assert!(close(bent(side.a, side.b, -20.0).middle(), p(50.0, 20.0)));
        // Going up, the right is toward +x.
        let up = bent(p(0.0, 0.0), p(0.0, 100.0), 20.0);
        assert!(close(up.middle(), p(20.0, 50.0)));
    }

    #[test]
    fn the_radius_follows_from_the_chord_and_the_bend() {
        let half_circle = bent(p(0.0, 0.0), p(100.0, 0.0), 50.0);
        assert_eq!(half_circle.radius(), Some(50.0));
        assert!((half_circle.length() - 50.0 * PI).abs() < 1e-9);
        // A 3-4-5 triangle: chord 80, radius 50, so the bend is 50 - 30.
        let shallow = bent(p(0.0, 0.0), p(80.0, 0.0), 20.0);
        assert!((shallow.radius().unwrap() - 50.0).abs() < 1e-9);
        // The rest of that circle, from the same ends.
        let deep = bent(p(0.0, 0.0), p(80.0, 0.0), 80.0);
        assert!((deep.radius().unwrap() - 50.0).abs() < 1e-9);
        assert!((shallow.length() + deep.length() - 100.0 * PI).abs() < 1e-9);
        assert_eq!(bent(p(0.0, 0.0), p(80.0, 0.0), 0.0).radius(), None);
    }

    #[test]
    fn every_traced_point_is_on_the_circle_and_no_chord_strays() {
        for bend in [3.0, 20.0, 80.0, -20.0, -200.0] {
            let side = bent(p(10.0, 5.0), p(90.0, 65.0), bend);
            let arc = side.arc().unwrap();
            let mut points = side.points();
            assert_eq!(points[0], side.a);
            points.push(side.b);
            for pair in points.windows(2) {
                for end in pair {
                    let off = (end.distance(arc.centre) - arc.radius).abs();
                    assert!(off < 1e-9, "bend {bend}: {off}");
                }
                // A chord is farthest from its arc at its middle.
                let middle = p((pair[0].x + pair[1].x) / 2.0, (pair[0].y + pair[1].y) / 2.0);
                let sag = arc.radius - middle.distance(arc.centre);
                assert!(
                    (0.0..=TOLERANCE + 1e-9).contains(&sag),
                    "bend {bend}: {sag}"
                );
            }
            // The top of the bulge is on the circle, on the traced side.
            assert!((side.middle().distance(arc.centre) - arc.radius).abs() < 1e-9);
            assert!((arc.share(side.middle()) - 0.5).abs() < 1e-9);
        }
    }

    #[test]
    fn a_straight_side_is_traced_as_its_start() {
        let side = bent(p(0.0, 0.0), p(80.0, 0.0), 0.0);
        assert_eq!(side.points(), [p(0.0, 0.0)]);
        assert_eq!(side.middle(), p(40.0, 0.0));
        assert_eq!(side.length(), 80.0);
        let ring = straight([p(0.0, 0.0), p(4.0, 0.0), p(0.0, 3.0)]);
        assert_eq!(trace(&ring), [p(0.0, 0.0), p(4.0, 0.0), p(0.0, 3.0)]);
    }

    #[test]
    fn a_traced_circle_has_the_area_of_the_circle() {
        for diameter in [10.0, 100.0, 1500.0] {
            let ring = circle(p(300.0, -40.0), diameter);
            let traced = trace(&ring);
            let area = polygon::signed_area(&traced);
            let true_area = PI * diameter * diameter / 4.0;
            // Counter-clockwise, and inside the circle by a sliver.
            assert!(area > 0.0 && area < true_area, "{diameter}: {area}");
            assert!(area > true_area - TOLERANCE * PI * diameter, "{diameter}");
            assert_eq!(as_circle(&ring), Some((p(300.0, -40.0), diameter)));
            assert!((perimeter(&ring) - PI * diameter).abs() < 1e-9);
        }
        // The smallest circle is still a shape.
        assert!(trace(&circle(p(0.0, 0.0), 0.01)).len() >= 12);
    }

    #[test]
    fn the_nearest_point_of_an_arc_is_on_it_or_at_an_end() {
        // The lower half of a circle of radius 50 about (50, 0).
        let side = bent(p(0.0, 0.0), p(100.0, 0.0), 50.0);
        assert!(close(side.closest(p(50.0, -80.0)), p(50.0, -50.0)));
        assert!(close(side.closest(p(50.0, -10.0)), p(50.0, -50.0)));
        // Above the chord the arc is not there: an end is nearer.
        assert_eq!(side.closest(p(20.0, 30.0)), p(0.0, 0.0));
        assert_eq!(side.closest(p(70.0, 30.0)), p(100.0, 0.0));
        assert!((side.share(p(50.0, -80.0)) - 0.5).abs() < 1e-9);
        let flat = bent(p(0.0, 0.0), p(100.0, 0.0), 0.0);
        assert_eq!(flat.closest(p(30.0, 12.0)), p(30.0, 0.0));
        assert_eq!(flat.closest(p(-5.0, 12.0)), p(0.0, 0.0));
    }

    #[test]
    fn a_split_arc_stays_on_its_circle() {
        let side = bent(p(0.0, 0.0), p(80.0, 0.0), -20.0);
        for share in [0.5, 0.2, 0.9] {
            let at = side.at(share);
            let (first, second) = side.split(share);
            let halves = [bent(side.a, at, first), bent(at, side.b, second)];
            for half in halves {
                assert!((half.radius().unwrap() - 50.0).abs() < 1e-9);
                assert!(half.bend < 0.0);
            }
            let length: f64 = halves.iter().map(Side::length).sum();
            assert!((length - side.length()).abs() < 1e-9);
        }
        assert_eq!(bent(p(0.0, 0.0), p(80.0, 0.0), 0.0).split(0.3), (0.0, 0.0));
    }

    #[test]
    fn a_bend_can_be_set_by_a_point_or_by_a_radius() {
        let side = bent(p(0.0, 0.0), p(80.0, 0.0), 0.0);
        assert_eq!(side.bend_toward(p(10.0, -25.0)), 25.0);
        assert_eq!(side.bend_toward(p(70.0, 5.0)), -5.0);
        assert!((side.bend_for_radius(50.0) - 20.0).abs() < 1e-9);
        let leftward = bent(side.a, side.b, -1.0);
        assert!((leftward.bend_for_radius(50.0) + 20.0).abs() < 1e-9);
        assert_eq!(side.bend_for_radius(10.0), 40.0, "too short: half a circle");
    }

    #[test]
    fn moving_a_corner_of_a_circle_resizes_it() {
        let mut ring = circle(p(100.0, 100.0), 60.0);
        move_corner(&mut ring, 1, p(170.0, 100.0));
        assert_eq!(as_circle(&ring), Some((p(120.0, 100.0), 100.0)));
        // Any other ring just has its corner moved.
        let mut ring = straight([p(0.0, 0.0), p(4.0, 0.0), p(0.0, 3.0)]);
        ring[0].bend = 1.0;
        move_corner(&mut ring, 1, p(5.0, 0.0));
        assert_eq!((ring[1].at, ring[0].bend), (p(5.0, 0.0), 1.0));
        // A lens is not a circle.
        let mut lens = circle(p(0.0, 0.0), 60.0);
        lens[0].bend = 10.0;
        assert_eq!(as_circle(&lens), None);
    }

    #[test]
    fn corners_are_written_as_pairs_unless_bent() {
        let ring = vec![
            Corner::from(p(0.0, 0.5)),
            Corner {
                at: p(2.0, 0.0),
                bend: -0.25,
            },
        ];
        let json = serde_json::to_string(&ring).unwrap();
        assert_eq!(json, "[[0.0,0.5],[2.0,0.0,-0.25]]");
        assert_eq!(serde_json::from_str::<Vec<Corner>>(&json).unwrap(), ring);
        assert!(serde_json::from_str::<Vec<Corner>>("[[1.0]]").is_err());
        assert!(serde_json::from_str::<Vec<Corner>>("[[1,2,3,4]]").is_err());
    }
}
