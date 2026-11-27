//! Honeycomb Storage Wall geometry.
//!
//! Everything is in millimetres. The wall frame is 2D, x to the right and y up,
//! seen from the room. Where a third axis appears, z = 0 is the face against
//! the wall and z grows toward the room.

pub mod dims;
pub mod hex;
pub mod stl;

/// A point (or a displacement) in the wall plane, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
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
