//! The wall being planned: an outline and the openings in it.

use crate::Point;
use crate::polygon;
use serde::{Deserialize, Serialize};

/// A wall of any polygonal shape, with polygonal holes for whatever the plates
/// must go round: a window, a beam, a socket.
///
/// Rings may run in either direction. A wall can be held in a state that makes
/// no sense (see [`Wall::problems`]), because an editor passes through such
/// states while a point is being dragged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub outline: Vec<Point>,
    pub holes: Vec<Vec<Point>>,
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
    /// A ring has fewer than three points, or a coordinate is not finite.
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
    /// A wall with the honeycomb's cell (0, 0) centred on the origin.
    pub fn new(outline: Vec<Point>, holes: Vec<Vec<Point>>) -> Wall {
        Wall {
            outline,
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
    pub fn ring(&self, id: RingId) -> &[Point] {
        match id {
            RingId::Outline => &self.outline,
            RingId::Hole(index) => &self.holes[index],
        }
    }

    /// Panics if `id` names a hole the wall does not have.
    pub fn ring_mut(&mut self, id: RingId) -> &mut Vec<Point> {
        match id {
            RingId::Outline => &mut self.outline,
            RingId::Hole(index) => &mut self.holes[index],
        }
    }

    /// The outline, then each hole.
    pub fn rings(&self) -> impl Iterator<Item = (RingId, &[Point])> {
        let holes = self.holes.iter().enumerate();
        std::iter::once((RingId::Outline, self.outline.as_slice()))
            .chain(holes.map(|(index, hole)| (RingId::Hole(index), hole.as_slice())))
    }

    /// The area to cover: the outline less its holes. Meaningful only for a
    /// wall without problems.
    pub fn area(&self) -> f64 {
        let holes: f64 = self
            .holes
            .iter()
            .map(|h| polygon::signed_area(h).abs())
            .sum();
        polygon::signed_area(&self.outline).abs() - holes
    }

    /// Everything that stops this wall from being a region of the plane.
    /// Empty for a wall that can be planned.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (id, ring) in self.rings() {
            if polygon::edges(ring).any(|(a, b)| a == b) {
                problems.push(Problem::RepeatedPoint(id));
            } else if polygon::touches_itself(ring) {
                problems.push(Problem::SelfTouching(id));
            }
        }
        for (index, hole) in self.holes.iter().enumerate() {
            // With no edge touching, the hole is wholly inside or wholly
            // outside, and one point tells which.
            if polygon::rings_touch(hole, &self.outline)
                || !polygon::contains(&self.outline, hole[0])
            {
                problems.push(Problem::HoleNotInside(index));
            }
        }
        for (first, a) in self.holes.iter().enumerate() {
            for (second, b) in self.holes.iter().enumerate().skip(first + 1) {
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
        let sound = |ring: &[Point]| ring.len() >= 3 && ring.iter().all(|p| finite(*p));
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
pub fn rectangle(corner: Point, width: f64, height: f64) -> Vec<Point> {
    vec![
        corner,
        Point::new(corner.x + width, corner.y),
        Point::new(corner.x + width, corner.y + height),
        Point::new(corner.x, corner.y + height),
    ]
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
        wall.ring_mut(RingId::Outline)[0] = p(-5.0, 0.0);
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
