//! A wall's outline from a drawing made elsewhere: SVG or DXF.
//!
//! Either way the drawing is reduced to closed rings of straight edges. The
//! largest ring becomes the outline and the rings inside it its holes.

mod dxf;
mod svg;

use crate::Point;
use crate::polygon::{self, Bounds};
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

/// Rings of at least three distinct points and some area, without the
/// repeated closing point drawings often carry.
fn tidy(ring: Vec<Point>) -> Option<Vec<Point>> {
    let mut ring = ring;
    ring.dedup_by(|a, b| a.distance(*b) < 1e-6);
    while ring.len() > 1 && ring[0].distance(ring[ring.len() - 1]) < 1e-6 {
        ring.pop();
    }
    (ring.len() >= 3 && polygon::signed_area(&ring).abs() > 1e-6).then_some(ring)
}

fn wall_from(rings: Vec<Vec<Point>>) -> Result<Wall, ImportError> {
    let mut rings: Vec<Vec<Point>> = rings.into_iter().filter_map(tidy).collect();
    let area = |ring: &Vec<Point>| polygon::signed_area(ring).abs();
    rings.sort_by(|a, b| area(b).total_cmp(&area(a)));
    let mut rings = rings.into_iter();
    let outline = rings.next().ok_or(ImportError::NoShape)?;
    let holes: Vec<Vec<Point>> = rings
        .filter(|ring| polygon::contains(&outline, ring[0]))
        .collect();
    // Wherever the drawing was on its sheet, the wall starts at the origin.
    let corner = Bounds::of(outline.iter().copied())
        .expect("an outline has points")
        .min;
    let moved = |ring: Vec<Point>| ring.into_iter().map(|p| p - corner).collect();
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
            vec![
                p(x, y),
                p(x + size, y),
                p(x + size, y + size),
                p(x, y + size),
            ]
        };
        let wall = wall_from(vec![
            square(120.0, 130.0, 10.0),
            square(100.0, 100.0, 500.0),
            square(900.0, 100.0, 50.0),
            vec![p(0.0, 0.0), p(1.0, 1.0)],
        ])
        .unwrap();
        assert_eq!(wall.outline, square(0.0, 0.0, 500.0));
        assert_eq!(wall.holes, [square(20.0, 30.0, 10.0)]);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn a_repeated_closing_point_is_dropped() {
        let ring = vec![
            p(0.0, 0.0),
            p(4.0, 0.0),
            p(4.0, 0.0),
            p(0.0, 3.0),
            p(0.0, 0.0),
        ];
        assert_eq!(
            tidy(ring),
            Some(vec![p(0.0, 0.0), p(4.0, 0.0), p(0.0, 3.0)])
        );
        assert_eq!(
            tidy(vec![p(0.0, 0.0), p(4.0, 0.0), p(8.0, 0.0)]),
            None,
            "no area"
        );
        assert_eq!(wall_from(vec![]), Err(ImportError::NoShape));
    }
}
