//! Honeycomb Storage Wall geometry.
//!
//! Everything is in millimetres. The wall frame is 2D, x to the right and y up,
//! seen from the room. Where a third axis appears, z = 0 is the face against
//! the wall and z grows toward the room.

pub mod dims;
pub mod export;
pub mod hex;
pub mod import;
pub mod layout;
pub mod mesh;
pub mod plan;
pub mod plates;
pub mod polygon;
pub mod ring;
pub mod solid;
pub mod stl;
pub mod voronoi;
pub mod wall;

use serde::{Deserialize, Serialize};
use std::ops::{Add, Sub};

/// A point (or a displacement) in the wall plane, in millimetres.
///
/// Written to files as `[x, y]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f64; 2]", into = "[f64; 2]")]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Point) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, other: Point) -> Point {
        Point::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Point {
    type Output = Point;
    fn sub(self, other: Point) -> Point {
        Point::new(self.x - other.x, self.y - other.y)
    }
}

impl From<[f64; 2]> for Point {
    fn from([x, y]: [f64; 2]) -> Self {
        Self { x, y }
    }
}

impl From<Point> for [f64; 2] {
    fn from(p: Point) -> Self {
        [p.x, p.y]
    }
}
