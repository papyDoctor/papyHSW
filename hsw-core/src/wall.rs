//! The wall being planned: an outline and the openings in it.

use crate::Point;
use crate::polygon::{self, Bounds};
use crate::ring::{self, Corner};
use serde::{Deserialize, Serialize};

/// A wall of any shape with straight or arced sides, with holes for whatever
/// the plates must go round: a window, a beam, a socket, a pipe.
///
/// Rings may run in either direction. A wall can be held in a state that makes
/// no sense (see [`Wall::problems`]), because an editor passes through such
/// states while a point is being dragged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub outline: Vec<Corner>,
    pub holes: Vec<Vec<Corner>>,
    /// Where on the wall the centre of cell (0, 0) sits. Sliding it slides
    /// the whole honeycomb under the outline, which changes which cells the
    /// edges cut.
    #[serde(default)]
    pub lattice_origin: Point,
    /// The printer the plates must fit.
    #[serde(default)]
    pub bed: Bed,
    /// What the wall is covered with.
    #[serde(default)]
    pub fill: Fill,
    /// How the Voronoi decoration is drawn. Kept while the wall is in
    /// honeycomb, so that switching back and forth loses nothing.
    #[serde(default)]
    pub voronoi: Voronoi,
}

/// What a wall is covered with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fill {
    /// The storage wall: cells that take the standard inserts.
    #[default]
    Honeycomb,
    /// A flat decoration: a web of struts between scattered points.
    Voronoi,
}

/// The settings of the Voronoi decoration, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Voronoi {
    /// The typical distance across a cell.
    pub cell_size: f64,
    /// The width of the struts between cells.
    pub strut: f64,
    /// How thick the decoration is.
    pub thickness: f64,
    /// Which of the endless possible scatterings of points this is.
    pub seed: u32,
}

impl Default for Voronoi {
    fn default() -> Self {
        Voronoi {
            cell_size: 60.0,
            strut: 4.0,
            thickness: 4.0,
            seed: 1,
        }
    }
}

/// The usable area of a printer's bed, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bed {
    pub width: f64,
    pub depth: f64,
}

impl Default for Bed {
    fn default() -> Self {
        Bed {
            width: 250.0,
            depth: 250.0,
        }
    }
}

/// Names one ring of a wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingId {
    Outline,
    Hole(usize),
}

/// A reason a wall cannot be turned into plates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Two consecutive points of the ring coincide.
    RepeatedPoint(RingId),
    /// The ring crosses or touches itself.
    SelfTouching(RingId),
    /// The hole is not wholly inside the outline.
    HoleNotInside(usize),
    /// Two holes overlap or touch.
    HolesTouch(usize, usize),
}

/// Why a file could not be read as a wall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Not JSON, or not shaped like a wall file. Carries the parser's message.
    Unreadable(String),
    /// JSON, but written by something else.
    NotAWall,
    /// Written by a later version of this program.
    NewerVersion(u32),
    /// A ring has too few points to enclose anything, or a number in it is
    /// not finite.
    BadRing,
    /// The printer bed has no size.
    BadBed,
    /// A setting of the Voronoi decoration is not a positive length.
    BadVoronoi,
}

const FORMAT: &str = "honeycomb-wall";
const VERSION: u32 = 1;

#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
}

#[derive(Serialize)]
struct FileOut<'a> {
    format: &'a str,
    version: u32,
    #[serde(flatten)]
    wall: &'a Wall,
}

impl Wall {
    /// A wall with the honeycomb's cell (0, 0) centred on the origin. The
    /// outline is given by its corners, or by plain points for straight sides.
    pub fn new<C: Into<Corner>>(
        outline: impl IntoIterator<Item = C>,
        holes: Vec<Vec<Corner>>,
    ) -> Wall {
        Wall {
            outline: outline.into_iter().map(Into::into).collect(),
            holes,
            lattice_origin: Point::default(),
            bed: Bed::default(),
            fill: Fill::default(),
            voronoi: Voronoi::default(),
        }
    }

    /// A rectangular wall with its bottom-left corner at the origin.
    pub fn rectangle(width: f64, height: f64) -> Wall {
        Wall::new(rectangle(Point::new(0.0, 0.0), width, height), Vec::new())
    }

    /// Panics if `id` names a hole the wall does not have.
    pub fn ring(&self, id: RingId) -> &[Corner] {
        match id {
            RingId::Outline => &self.outline,
            RingId::Hole(index) => &self.holes[index],
        }
    }

    /// Panics if `id` names a hole the wall does not have.
    pub fn ring_mut(&mut self, id: RingId) -> &mut Vec<Corner> {
        match id {
            RingId::Outline => &mut self.outline,
            RingId::Hole(index) => &mut self.holes[index],
        }
    }

    /// The outline, then each hole.
    pub fn rings(&self) -> impl Iterator<Item = (RingId, &[Corner])> {
        let holes = self.holes.iter().enumerate();
        std::iter::once((RingId::Outline, self.outline.as_slice()))
            .chain(holes.map(|(index, hole)| (RingId::Hole(index), hole.as_slice())))
    }

    /// Every ring as a polygon, its arcs in short straight steps: the
    /// outline, then each hole. This is the wall everything is built on.
    pub fn traced(&self) -> Vec<Vec<Point>> {
        self.rings().map(|(_, ring)| ring::trace(ring)).collect()
    }

    /// The box round the outline, bulges included.
    pub fn bounds(&self) -> Option<Bounds> {
        Bounds::of(ring::trace(&self.outline))
    }

    /// The area to cover: the outline less its holes. Meaningful only for a
    /// wall without problems.
    pub fn area(&self) -> f64 {
        let traced = self.traced();
        let area = |ring: &Vec<Point>| polygon::signed_area(ring).abs();
        area(&traced[0]) - traced[1..].iter().map(area).sum::<f64>()
    }

    /// Everything that stops this wall from being a region of the plane.
    /// Empty for a wall that can be planned.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        let traced = self.traced();
        for ((id, ring), traced) in self.rings().zip(&traced) {
            if ring.len() > 1 && ring::sides(ring).any(|side| side.a == side.b) {
                problems.push(Problem::RepeatedPoint(id));
            } else if traced.len() < 3 || polygon::touches_itself(traced) {
                problems.push(Problem::SelfTouching(id));
            }
        }
        let (outline, holes) = traced.split_first().expect("a wall has an outline");
        for (index, hole) in holes.iter().enumerate() {
            // With no edge touching, the hole is wholly inside or wholly
            // outside, and one point tells which.
            if polygon::rings_touch(hole, outline) || !polygon::contains(outline, hole[0]) {
                problems.push(Problem::HoleNotInside(index));
            }
        }
        for (first, a) in holes.iter().enumerate() {
            for (second, b) in holes.iter().enumerate().skip(first + 1) {
                if polygon::rings_touch(a, b)
                    || polygon::contains(a, b[0])
                    || polygon::contains(b, a[0])
                {
                    problems.push(Problem::HolesTouch(first, second));
                }
            }
        }
        problems
    }

    pub fn to_json(&self) -> String {
        let file = FileOut {
            format: FORMAT,
            version: VERSION,
            wall: self,
        };
        serde_json::to_string_pretty(&file).expect("a wall is plain numbers")
    }

    pub fn from_json(json: &str) -> Result<Wall, LoadError> {
        let unreadable = |e: serde_json::Error| LoadError::Unreadable(e.to_string());
        let header: Header = serde_json::from_str(json).map_err(unreadable)?;
        if header.format != FORMAT {
            return Err(LoadError::NotAWall);
        }
        if header.version > VERSION {
            return Err(LoadError::NewerVersion(header.version));
        }
        let wall: Wall = serde_json::from_str(json).map_err(unreadable)?;
        // Two corners make a shape only if an arc joins them.
        let sound = |ring: &[Corner]| {
            let encloses =
                ring.len() >= 3 || (ring.len() == 2 && ring.iter().any(|c| c.bend != 0.0));
            encloses && ring.iter().all(|c| finite(c.at) && c.bend.is_finite())
        };
        let bed = wall.bed;
        let sized = |side: f64| side.is_finite() && side > 0.0;
        if !(sized(bed.width) && sized(bed.depth)) {
            return Err(LoadError::BadBed);
        }
        let v = wall.voronoi;
        if !(sized(v.cell_size) && sized(v.strut) && sized(v.thickness)) {
            return Err(LoadError::BadVoronoi);
        }
        if wall.rings().all(|(_, ring)| sound(ring)) && finite(wall.lattice_origin) {
            Ok(wall)
        } else {
            Err(LoadError::BadRing)
        }
    }
}

fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

/// A counter-clockwise rectangle from its bottom-left corner.
pub fn rectangle(corner: Point, width: f64, height: f64) -> Vec<Corner> {
    ring::straight([
        corner,
        Point::new(corner.x + width, corner.y),
        Point::new(corner.x + width, corner.y + height),
        Point::new(corner.x, corner.y + height),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// A gable: a wall under a two-sided roof, with a window in it.
    fn attic() -> Wall {
        Wall::new(
            vec![
                p(0.0, 0.0),
                p(4000.0, 0.0),
                p(4000.0, 900.0),
                p(2000.0, 2400.5),
                p(0.0, 900.0),
            ],
            vec![rectangle(p(1700.0, 800.0), 600.0, 700.0)],
        )
    }

    #[test]
    fn a_sound_wall_has_no_problems() {
        assert_eq!(attic().problems(), []);
        assert_eq!(Wall::rectangle(2000.0, 1000.0).problems(), []);
    }

    #[test]
    fn winding_does_not_matter() {
        let mut wall = attic();
        wall.outline.reverse();
        assert_eq!(wall.problems(), []);
        wall.holes[0].reverse();
        assert_eq!(wall.problems(), []);
        assert_eq!(wall.area(), attic().area());
    }

    #[test]
    fn area_leaves_out_the_holes() {
        let mut wall = Wall::rectangle(2000.0, 1000.0);
        wall.holes.push(rectangle(p(100.0, 100.0), 300.0, 200.0));
        assert_eq!(wall.area(), 2_000_000.0 - 60_000.0);
    }

    #[test]
    fn rings_are_addressed_outline_first() {
        let mut wall = attic();
        let ids: Vec<RingId> = wall.rings().map(|(id, _)| id).collect();
        assert_eq!(ids, [RingId::Outline, RingId::Hole(0)]);
        assert_eq!(wall.ring(RingId::Hole(0))[0], p(1700.0, 800.0));
        wall.ring_mut(RingId::Outline)[0] = p(-5.0, 0.0).into();
        assert_eq!(wall.outline[0], p(-5.0, 0.0));
    }

    #[test]
    fn a_crossed_outline_is_reported() {
        let mut wall = attic();
        wall.holes.clear();
        wall.outline.swap(1, 2);
        assert_eq!(wall.problems(), [Problem::SelfTouching(RingId::Outline)]);
    }

    #[test]
    fn a_repeated_point_is_reported_as_such() {
        let mut wall = Wall::rectangle(2000.0, 1000.0);
        wall.outline[1] = wall.outline[2];
        assert_eq!(wall.problems(), [Problem::RepeatedPoint(RingId::Outline)]);
    }

    #[test]
    fn a_hole_must_be_wholly_inside() {
        let place = |x: f64, y: f64| {
            let mut wall = attic();
            wall.holes[0] = rectangle(p(x, y), 600.0, 700.0);
            wall.problems()
        };
        assert_eq!(place(100.0, 100.0), []);
        assert_eq!(
            place(-300.0, 100.0),
            [Problem::HoleNotInside(0)],
            "across the edge"
        );
        assert_eq!(place(5000.0, 100.0), [Problem::HoleNotInside(0)], "outside");
        assert_eq!(
            place(0.0, 100.0),
            [Problem::HoleNotInside(0)],
            "on the edge"
        );
        // Inside the bounding box but above the slope of the roof.
        assert_eq!(place(100.0, 1500.0), [Problem::HoleNotInside(0)]);
    }

    #[test]
    fn holes_must_keep_apart() {
        let second = |x: f64, y: f64, size: f64| {
            let mut wall = attic();
            wall.holes.push(rectangle(p(x, y), size, size));
            wall.problems()
        };
        assert_eq!(second(500.0, 100.0, 300.0), []);
        assert_eq!(
            second(1500.0, 700.0, 300.0),
            [Problem::HolesTouch(0, 1)],
            "overlapping"
        );
        assert_eq!(
            second(1400.0, 800.0, 300.0),
            [Problem::HolesTouch(0, 1)],
            "abutting"
        );
        assert_eq!(
            second(1800.0, 900.0, 100.0),
            [Problem::HolesTouch(0, 1)],
            "nested"
        );
    }

    #[test]
    fn an_arc_counts_in_the_area_and_in_the_problems() {
        // Counter-clockwise, so a positive bend bulges out of the wall.
        let mut wall = Wall::rectangle(2000.0, 1000.0);
        wall.outline[2].bend = 1000.0;
        // The top is now a half circle of radius 1000, traced a little inside.
        let cap = std::f64::consts::PI * 1000.0 * 1000.0 / 2.0;
        let short = 2_000_000.0 + cap - wall.area();
        assert!((0.0..200.0).contains(&short), "{short}");
        let size = wall.bounds().unwrap();
        assert!((size.max.y - 2000.0).abs() < 0.1 && size.min == p(0.0, 0.0));
        assert_eq!(wall.problems(), []);
        // Bowed inward as far as the floor, the top crosses it.
        wall.outline[2].bend = -1001.0;
        assert_eq!(wall.problems(), [Problem::SelfTouching(RingId::Outline)]);
        // A hole the straight sides would clear, which the bow reaches.
        let mut wall = Wall::rectangle(2000.0, 1000.0);
        wall.holes.push(rectangle(p(900.0, 700.0), 200.0, 200.0));
        assert_eq!(wall.problems(), []);
        wall.outline[2].bend = -150.0;
        assert_eq!(wall.problems(), [Problem::HoleNotInside(0)]);
    }

    #[test]
    fn a_round_hole_is_a_hole_like_any_other() {
        let mut wall = Wall::rectangle(2000.0, 1000.0);
        wall.holes.push(ring::circle(p(500.0, 500.0), 400.0));
        assert_eq!(wall.problems(), []);
        let hole = std::f64::consts::PI * 200.0 * 200.0;
        assert!((wall.area() - (2_000_000.0 - hole)).abs() < 0.001 * hole);
        wall.holes.push(ring::circle(p(850.0, 500.0), 400.0));
        assert_eq!(wall.problems(), [Problem::HolesTouch(0, 1)]);
        wall.holes[1] = ring::circle(p(100.0, 500.0), 400.0);
        assert_eq!(
            wall.problems(),
            [Problem::HoleNotInside(1), Problem::HolesTouch(0, 1)]
        );
        // Two corners with nothing but straight lines between them.
        wall.holes = vec![ring::straight([p(500.0, 500.0), p(700.0, 500.0)])];
        assert_eq!(wall.problems(), [Problem::SelfTouching(RingId::Hole(0))]);
    }

    #[test]
    fn arcs_are_saved_with_the_wall() {
        let mut wall = attic();
        wall.outline[3].bend = -35.5;
        wall.holes[0] = ring::circle(p(2000.0, 1100.0), 600.0);
        let json = wall.to_json();
        assert_eq!(Wall::from_json(&json), Ok(wall));
        let load = |outline: &str, holes: &str| {
            Wall::from_json(&format!(
                r#"{{"format":"honeycomb-wall","version":1,"outline":{outline},"holes":{holes}}}"#
            ))
        };
        let triangle = "[[0,0],[9,0,-1.5],[0,9]]";
        let wall = load(triangle, "[[[2,2,1],[4,2,1]]]").unwrap();
        assert_eq!(wall.outline[1].bend, -1.5);
        assert_eq!(ring::as_circle(&wall.holes[0]), Some((p(3.0, 2.0), 2.0)));
        assert_eq!(load(triangle, "[[[2,2],[4,2]]]"), Err(LoadError::BadRing));
        assert_eq!(load("[[0,0,3]]", "[]"), Err(LoadError::BadRing));
    }

    #[test]
    fn json_round_trips_exactly() {
        let mut wall = attic();
        wall.lattice_origin = p(3.25, -7.5);
        wall.bed.depth = 210.0;
        wall.fill = Fill::Voronoi;
        wall.voronoi.seed = 42;
        let json = wall.to_json();
        assert_eq!(Wall::from_json(&json), Ok(wall));
        assert!(json.contains("\"format\": \"honeycomb-wall\""));
        assert!(json.contains("2400.5"));
    }

    #[test]
    fn points_are_written_as_pairs() {
        let json = serde_json::to_string(&Wall::rectangle(2.0, 1.0)).unwrap();
        assert_eq!(
            json,
            r#"{"outline":[[0.0,0.0],[2.0,0.0],[2.0,1.0],[0.0,1.0]],"holes":[],"lattice_origin":[0.0,0.0],"bed":{"width":250.0,"depth":250.0},"fill":"honeycomb","voronoi":{"cell_size":60.0,"strut":4.0,"thickness":4.0,"seed":1}}"#
        );
    }

    #[test]
    fn a_file_from_before_a_setting_existed_gets_its_default() {
        let json =
            r#"{"format":"honeycomb-wall","version":1,"outline":[[0,0],[2,0],[0,1]],"holes":[]}"#;
        let wall = Wall::from_json(json).unwrap();
        assert_eq!(wall.lattice_origin, p(0.0, 0.0));
        assert_eq!((wall.bed.width, wall.bed.depth), (250.0, 250.0));
        assert_eq!(wall.fill, Fill::Honeycomb);
        assert_eq!(wall.voronoi, Voronoi::default());
    }

    #[test]
    fn a_bed_without_a_size_is_refused() {
        let json = r#"{"format":"honeycomb-wall","version":1,"outline":[[0,0],[2,0],[0,1]],"holes":[],"bed":{"width":0,"depth":250}}"#;
        assert_eq!(Wall::from_json(json), Err(LoadError::BadBed));
    }

    #[test]
    fn refuses_what_is_not_a_wall() {
        let load = Wall::from_json;
        assert!(matches!(load("not json"), Err(LoadError::Unreadable(_))));
        assert!(matches!(load("{}"), Err(LoadError::Unreadable(_))));
        assert_eq!(
            load(r#"{"format":"something-else","version":1}"#),
            Err(LoadError::NotAWall)
        );
        assert_eq!(
            load(r#"{"format":"honeycomb-wall","version":2,"shape":"unknown"}"#),
            Err(LoadError::NewerVersion(2))
        );
        assert!(matches!(
            load(r#"{"format":"honeycomb-wall","version":1}"#),
            Err(LoadError::Unreadable(_))
        ));
        assert_eq!(
            load(r#"{"format":"honeycomb-wall","version":1,"outline":[[0,0],[1,1]],"holes":[]}"#),
            Err(LoadError::BadRing)
        );
        assert_eq!(
            load(
                r#"{"format":"honeycomb-wall","version":1,"outline":[[0,0],[1,0],[0,1]],"holes":[[]]}"#
            ),
            Err(LoadError::BadRing)
        );
    }
}
