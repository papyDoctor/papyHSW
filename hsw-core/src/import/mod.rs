//! A wall's outline from a drawing made elsewhere: SVG or DXF.
//!
//! Either way the drawing is reduced to closed rings of straight sides and
//! arcs of a circle. The largest ring becomes the outline and the rings
//! inside it its holes.

mod dxf;
mod svg;

use crate::Point;
use crate::polygon::{self, Bounds};
use crate::ring::{self, Corner};
use crate::wall::Wall;

/// Why a drawing could not be made into a wall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// Not a file of the kind its name says. Carries the parser's message.
    Unreadable(String),
    /// The drawing uses something this reader does not handle. Carries its
    /// name, as written in the file.
    Unsupported(String),
    /// Nothing in the drawing closes into a shape.
    NoShape,
}

/// The outline drawn in an SVG file. See [`svg`](self) for what is read.
pub fn from_svg(text: &str) -> Result<Wall, ImportError> {
    wall_from(svg::rings(text)?)
}

/// The outline drawn in a DXF file.
pub fn from_dxf(text: &str) -> Result<Wall, ImportError> {
    wall_from(dxf::rings(text)?)
}

/// A ring of distinct corners that encloses some area, without the repeated
/// closing point drawings often carry, and the polygon it traces.
fn tidy(ring: Vec<Corner>) -> Option<(Vec<Corner>, Vec<Point>)> {
    let mut ring = ring;
    ring.dedup_by(|later, earlier| {
        let same = later.at.distance(earlier.at) < 1e-6;
        if same {
            // The side that goes on from here is the later corner's.
            earlier.bend = later.bend;
        }
        same
    });
    while ring.len() > 1 && ring[0].at.distance(ring[ring.len() - 1].at) < 1e-6 {
        ring.pop();
    }
    let traced = ring::trace(&ring);
    (traced.len() >= 3 && polygon::signed_area(&traced).abs() > 1e-6).then_some((ring, traced))
}

fn wall_from(rings: Vec<Vec<Corner>>) -> Result<Wall, ImportError> {
    let mut rings: Vec<(Vec<Corner>, Vec<Point>)> = rings.into_iter().filter_map(tidy).collect();
    let area = |ring: &(Vec<Corner>, Vec<Point>)| polygon::signed_area(&ring.1).abs();
    rings.sort_by(|a, b| area(b).total_cmp(&area(a)));
    let mut rings = rings.into_iter();
    let (outline, traced) = rings.next().ok_or(ImportError::NoShape)?;
    let holes: Vec<Vec<Corner>> = rings
        .filter(|(_, hole)| polygon::contains(&traced, hole[0]))
        .map(|(hole, _)| hole)
        .collect();
    // Wherever the drawing was on its sheet, the wall starts at the origin.
    let corner = Bounds::of(traced).expect("an outline has points").min;
    let to_origin = Point::new(-corner.x, -corner.y);
    let moved = |mut ring: Vec<Corner>| {
        ring::shift(&mut ring, to_origin);
        ring
    };
    Ok(Wall::new(
        moved(outline),
        holes.into_iter().map(moved).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn the_largest_ring_is_the_outline_and_those_inside_are_holes() {
        let square = |x: f64, y: f64, size: f64| {
            ring::straight([
                p(x, y),
                p(x + size, y),
                p(x + size, y + size),
                p(x, y + size),
            ])
        };
        let wall = wall_from(vec![
            square(120.0, 130.0, 10.0),
            square(100.0, 100.0, 500.0),
            square(900.0, 100.0, 50.0),
            ring::straight([p(0.0, 0.0), p(1.0, 1.0)]),
        ])
        .unwrap();
        assert_eq!(wall.outline, square(0.0, 0.0, 500.0));
        assert_eq!(wall.holes, [square(20.0, 30.0, 10.0)]);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn a_repeated_closing_point_is_dropped() {
        let ring = ring::straight([
            p(0.0, 0.0),
            p(4.0, 0.0),
            p(4.0, 0.0),
            p(0.0, 3.0),
            p(0.0, 0.0),
        ]);
        let tidied = tidy(ring).map(|(ring, _)| ring);
        assert_eq!(
            tidied,
            Some(ring::straight([p(0.0, 0.0), p(4.0, 0.0), p(0.0, 3.0)]))
        );
        let flat = ring::straight([p(0.0, 0.0), p(4.0, 0.0), p(8.0, 0.0)]);
        assert!(tidy(flat).is_none(), "no area");
        assert_eq!(wall_from(vec![]), Err(ImportError::NoShape));
    }

    #[test]
    fn two_corners_are_a_shape_if_an_arc_joins_them() {
        let (ring, traced) = tidy(ring::circle(p(0.0, 0.0), 10.0)).unwrap();
        assert_eq!(ring.len(), 2);
        assert!(traced.len() > 8);
        assert!(tidy(ring::straight([p(0.0, 0.0), p(4.0, 0.0)])).is_none());
        // Of two corners in one place, the side going on is the later one's.
        let mut doubled = ring::straight([p(0.0, 0.0), p(4.0, 0.0), p(4.0, 0.0), p(0.0, 3.0)]);
        doubled[2].bend = 1.0;
        let (ring, _) = tidy(doubled).unwrap();
        assert_eq!((ring.len(), ring[1].bend), (3, 1.0));
    }
}
