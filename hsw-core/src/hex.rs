//! The cell lattice.
//!
//! Cells are flat-top hexagons: a flat faces up, corners point left and right.
//! A cell is addressed by its column `q` and its position `r` along the axis
//! that runs straight up a column:
//!
//! ```text
//! x = COLUMN_STEP * q
//! y = PITCH * (r + q / 2)
//! ```
//!
//! Every lattice point (centres and tile corners alike) sits on a fine grid of
//! `COLUMN_STEP / 3` by `PITCH / 2`. Positions are computed from integer grid
//! indices, so a corner shared by three cells is bit-identical whichever cell
//! computes it. That is what lets tiles be compared and stitched exactly.

use crate::Point;
use crate::dims::{COLUMN_STEP, PITCH};

const SQRT_3: f64 = 1.732_050_807_568_877_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Cell {
    pub q: i32,
    pub r: i32,
}

/// Steps to the six neighbours, counter-clockwise starting up and to the right.
/// Neighbour `k` lies across the edge from corner `k` to corner `k + 1`.
const NEIGHBOURS: [(i32, i32); 6] = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)];

/// Corner offsets on the fine grid, counter-clockwise starting at the right.
const CORNERS: [(i32, i32); 6] = [(2, 0), (1, 1), (-1, 1), (-2, 0), (-1, -1), (1, -1)];

fn grid_point(i: i32, j: i32) -> Point {
    Point::new(COLUMN_STEP * f64::from(i) / 3.0, PITCH * f64::from(j) / 2.0)
}

impl Cell {
    pub const fn new(q: i32, r: i32) -> Self {
        Self { q, r }
    }

    fn grid_index(self) -> (i32, i32) {
        (3 * self.q, 2 * self.r + self.q)
    }

    pub fn centre(self) -> Point {
        let (i, j) = self.grid_index();
        grid_point(i, j)
    }

    /// The cell whose tile contains `p`.
    pub fn at(p: Point) -> Cell {
        // Fractional axial coordinates, then the standard cube rounding.
        let q = p.x / COLUMN_STEP;
        let r = p.y / PITCH - q / 2.0;
        let s = -q - r;
        let (mut rq, mut rr, rs) = (q.round(), r.round(), s.round());
        let (dq, dr, ds) = ((rq - q).abs(), (rr - r).abs(), (rs - s).abs());
        if dq > dr && dq > ds {
            rq = -rr - rs;
        } else if dr > ds {
            rr = -rq - rs;
        }
        Cell::new(rq as i32, rr as i32)
    }

    pub fn neighbours(self) -> [Cell; 6] {
        NEIGHBOURS.map(|(dq, dr)| Cell::new(self.q + dq, self.r + dr))
    }

    /// The tile: the region of the wall this cell owns, counter-clockwise from
    /// the right-hand corner. Tiles of neighbouring cells share their corners
    /// exactly and cover the plane without gaps.
    ///
    /// Not quite a regular hexagon (see [`COLUMN_STEP`]): it is 0.0003 mm
    /// narrower than one. The bores, which are what parts mate with, are
    /// regular; see [`regular_hexagon`].
    pub fn tile(self) -> [Point; 6] {
        let (i, j) = self.grid_index();
        CORNERS.map(|(di, dj)| grid_point(i + di, j + dj))
    }
}

/// The lattice looks the same shifted by any whole number of cells. This
/// brings a shift back to its smallest equivalent: x in [0, `COLUMN_STEP`)
/// and y in [0, `PITCH`).
pub fn reduce(shift: Point) -> Point {
    let columns = (shift.x / COLUMN_STEP).floor();
    let x = shift.x - columns * COLUMN_STEP;
    let y = (shift.y - columns * PITCH / 2.0).rem_euclid(PITCH);
    // Rounding can land a value just under a period exactly on it.
    Point::new(
        if x < COLUMN_STEP { x.max(0.0) } else { 0.0 },
        if y < PITCH { y } else { 0.0 },
    )
}

/// A regular flat-top hexagon of the given width across flats, counter-clockwise
/// from the right-hand corner. This is the shape of a bore at one height.
pub fn regular_hexagon(centre: Point, across_flats: f64) -> [Point; 6] {
    let half = across_flats / 2.0;
    let radius = across_flats / SQRT_3;
    [
        (radius, 0.0),
        (radius / 2.0, half),
        (-radius / 2.0, half),
        (-radius, 0.0),
        (-radius / 2.0, -half),
        (radius / 2.0, -half),
    ]
    .map(|(dx, dy)| Point::new(centre.x + dx, centre.y + dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells() -> impl Iterator<Item = Cell> {
        (-6..=6).flat_map(|q| (-6..=6).map(move |r| Cell::new(q, r)))
    }

    #[test]
    fn centres_follow_the_two_steps() {
        let o = Cell::new(0, 0).centre();
        assert_eq!(o, Point::new(0.0, 0.0));
        assert_eq!(Cell::new(0, 1).centre(), Point::new(0.0, PITCH));
        assert_eq!(
            Cell::new(1, 0).centre(),
            Point::new(COLUMN_STEP, PITCH / 2.0)
        );
        assert_eq!(
            Cell::new(2, -1).centre(),
            Point::new(2.0 * COLUMN_STEP, 0.0)
        );
    }

    #[test]
    fn at_inverts_centre() {
        for c in cells() {
            assert_eq!(Cell::at(c.centre()), c);
        }
    }

    #[test]
    fn at_picks_the_tile_a_point_is_in() {
        // Just inside each corner and each edge midpoint of the tile.
        for c in cells() {
            let centre = c.centre();
            let tile = c.tile();
            for k in 0..6 {
                let (a, b) = (tile[k], tile[(k + 1) % 6]);
                for target in [a, Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)] {
                    let inside = Point::new(
                        centre.x + (target.x - centre.x) * 0.999,
                        centre.y + (target.y - centre.y) * 0.999,
                    );
                    assert_eq!(Cell::at(inside), c);
                }
            }
        }
    }

    #[test]
    fn neighbour_k_is_across_edge_k() {
        // The midpoint of edge k is exactly halfway to neighbour k.
        for c in cells() {
            let (centre, tile, around) = (c.centre(), c.tile(), c.neighbours());
            for k in 0..6 {
                let (a, b) = (tile[k], tile[(k + 1) % 6]);
                let other = around[k].centre();
                let edge_mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                let half_way = Point::new((centre.x + other.x) / 2.0, (centre.y + other.y) / 2.0);
                assert!(edge_mid.distance(half_way) < 1e-9, "{c:?} edge {k}");
            }
        }
    }

    #[test]
    fn neighbouring_tiles_share_corners_bit_for_bit() {
        for c in cells() {
            let tile = c.tile();
            for (k, n) in c.neighbours().into_iter().enumerate() {
                let theirs = n.tile();
                for corner in [tile[k], tile[(k + 1) % 6]] {
                    assert!(theirs.contains(&corner), "{c:?} / {n:?}");
                }
            }
        }
    }

    #[test]
    fn tile_is_counter_clockwise_and_nearly_regular() {
        let tile = Cell::new(0, 0).tile();
        let area: f64 = (0..6)
            .map(|k| {
                let (a, b) = (tile[k], tile[(k + 1) % 6]);
                (a.x * b.y - b.x * a.y) / 2.0
            })
            .sum();
        assert!((area - COLUMN_STEP * PITCH).abs() < 1e-9);
        let regular = regular_hexagon(Point::new(0.0, 0.0), PITCH);
        for k in 0..6 {
            assert!(tile[k].distance(regular[k]) < 2e-4);
        }
    }

    #[test]
    fn a_reduced_shift_is_small_and_equivalent() {
        for (x, y) in [
            (0.0, 0.0),
            (5.0, 7.0),
            (25.0, 3.0),
            (-1.0, -1.0),
            (1234.5, -678.9),
        ] {
            let shift = Point::new(x, y);
            let reduced = reduce(shift);
            assert!((0.0..COLUMN_STEP).contains(&reduced.x), "{reduced:?}");
            assert!((0.0..PITCH).contains(&reduced.y), "{reduced:?}");
            // Equivalent: what was dropped is the centre of some cell.
            let dropped = Point::new(shift.x - reduced.x, shift.y - reduced.y);
            assert!(
                Cell::at(dropped).centre().distance(dropped) < 1e-9,
                "{shift:?}"
            );
        }
        assert_eq!(reduce(Point::new(3.0, 4.0)), Point::new(3.0, 4.0));
        assert!(reduce(Cell::new(2, 5).centre()).distance(Point::new(0.0, 0.0)) < 1e-9);
    }

    #[test]
    fn regular_hexagon_measures_what_it_says() {
        let h = regular_hexagon(Point::new(5.0, -3.0), 20.0);
        assert!((h[1].y - h[5].y - 20.0).abs() < 1e-12);
        for k in 0..6 {
            // Side length equals the corner radius in a regular hexagon.
            let side = h[k].distance(h[(k + 1) % 6]);
            assert!((side - 20.0 / SQRT_3).abs() < 1e-12);
        }
    }
}
