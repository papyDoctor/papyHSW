//! The honeycomb laid over a wall: which cells the wall has, and which of
//! them its edges cut.

use crate::Point;
use crate::hex::Cell;
use crate::polygon::{self, Bounds};
use crate::wall::Wall;

/// A share of a tile smaller than this is rounding, not wall.
const NEGLIGIBLE: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The whole tile is on the wall.
    Whole,
    /// An edge of the wall, or of a hole in it, passes through the tile.
    Cut,
}

/// A cell that has some of its tile on the wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub cell: Cell,
    pub kind: Kind,
    /// The share of the tile that is on the wall, in (0, 1].
    pub covered: f64,
}

/// Every cell with some of its tile on a wall, in order of column then row.
///
/// Meaningful for a wall without problems.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Where on the wall the centre of cell (0, 0) is.
    pub origin: Point,
    pub cells: Vec<Placed>,
}

impl Layout {
    pub fn of(wall: &Wall) -> Layout {
        let origin = wall.lattice_origin;
        // Work where the lattice is at rest: move the wall, not the cells.
        let rings: Vec<Vec<Point>> = wall
            .rings()
            .map(|(_, ring)| ring.iter().map(|&p| p - origin).collect())
            .collect();
        let mut cells = Vec::new();
        let Some(bounds) = Bounds::of(rings[0].iter().copied()) else {
            return Layout { origin, cells };
        };
        let tile_area = polygon::signed_area(&Cell::new(0, 0).tile());
        // The cells at two opposite corners of the box, then one more all
        // round, cover every cell whose tile reaches into it.
        let (low, high) = (Cell::at(bounds.min), Cell::at(bounds.max));
        for q in low.q - 1..=high.q + 1 {
            let bottom = Cell::at(Point::new(Cell::new(q, 0).centre().x, bounds.min.y));
            let top = Cell::at(Point::new(Cell::new(q, 0).centre().x, bounds.max.y));
            for r in bottom.r - 1..=top.r + 1 {
                let cell = Cell::new(q, r);
                let tile = cell.tile();
                let (outline, holes) = rings.split_first().expect("a wall has an outline");
                let in_holes: f64 = holes.iter().map(|h| polygon::area_within(h, &tile)).sum();
                let covered = (polygon::area_within(outline, &tile) - in_holes) / tile_area;
                if covered > NEGLIGIBLE {
                    let whole = covered >= 1.0 - NEGLIGIBLE;
                    cells.push(Placed {
                        cell,
                        kind: if whole { Kind::Whole } else { Kind::Cut },
                        covered: if whole { 1.0 } else { covered },
                    });
                }
            }
        }
        Layout { origin, cells }
    }

    /// Where on the wall the centre of `cell` is.
    pub fn centre(&self, cell: Cell) -> Point {
        cell.centre() + self.origin
    }

    /// The tile of `cell`, on the wall.
    pub fn tile(&self, cell: Cell) -> [Point; 6] {
        cell.tile().map(|corner| corner + self.origin)
    }

    pub fn count(&self, kind: Kind) -> usize {
        self.cells.iter().filter(|c| c.kind == kind).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dims::{COLUMN_STEP, PITCH};
    use crate::wall::rectangle;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    const TILE_AREA: f64 = COLUMN_STEP * PITCH;

    fn attic() -> Wall {
        Wall::new(
            vec![
                p(0.0, 0.0),
                p(900.0, 0.0),
                p(900.0, 300.0),
                p(450.0, 700.5),
                p(0.0, 300.0),
            ],
            vec![rectangle(p(380.0, 150.0), 140.0, 180.0)],
        )
    }

    fn kind_of(layout: &Layout, cell: Cell) -> Option<Kind> {
        layout.cells.iter().find(|c| c.cell == cell).map(|c| c.kind)
    }

    #[test]
    fn the_cells_account_for_the_whole_wall() {
        // Tiles cover the plane without overlap, so what they each hold of
        // the wall must add up to the wall, wherever the lattice sits.
        for origin in [p(0.0, 0.0), p(7.3, 11.1), p(-400.0, 250.0)] {
            let mut wall = attic();
            wall.lattice_origin = origin;
            let layout = Layout::of(&wall);
            let held: f64 = layout.cells.iter().map(|c| c.covered * TILE_AREA).sum();
            assert!((held - wall.area()).abs() < 1e-6, "{origin:?}: {held}");
        }
    }

    #[test]
    fn whole_cells_are_inside_and_cut_cells_straddle() {
        let wall = attic();
        let layout = Layout::of(&wall);
        let on_wall =
            |q: Point| polygon::contains(&wall.outline, q) && !polygon::contains(&wall.holes[0], q);
        assert!(layout.count(Kind::Whole) > 500);
        assert!(layout.count(Kind::Cut) > 100);
        for placed in &layout.cells {
            let centre = layout.centre(placed.cell);
            // Corners pulled a hair toward the centre, off the tile's edge.
            let corners = layout.tile(placed.cell).map(|c| {
                p(
                    centre.x + (c.x - centre.x) * 0.999,
                    centre.y + (c.y - centre.y) * 0.999,
                )
            });
            match placed.kind {
                Kind::Whole => {
                    assert_eq!(placed.covered, 1.0);
                    assert!(corners.iter().all(|&c| on_wall(c)), "{placed:?}");
                }
                Kind::Cut => assert!(placed.covered < 1.0, "{placed:?}"),
            }
        }
    }

    #[test]
    fn cells_come_in_order_and_once_each() {
        let layout = Layout::of(&attic());
        assert!(layout.cells.windows(2).all(|w| w[0].cell < w[1].cell));
    }

    #[test]
    fn a_wall_that_follows_the_tiles_cuts_none() {
        // A wall the exact shape of three tiles in a column: its edges run
        // along tile edges, which must not count as cutting anything.
        let column = [Cell::new(0, 0), Cell::new(0, 1), Cell::new(0, 2)];
        let (bottom, middle, top) = (column[0].tile(), column[1].tile(), column[2].tile());
        let outline = vec![
            bottom[4], bottom[5], bottom[0], bottom[1], middle[0], middle[1], top[0], top[1],
            top[2], top[3], middle[2], middle[3], bottom[2], bottom[3],
        ];
        let wall = Wall::new(outline, vec![]);
        assert_eq!(wall.problems(), []);
        let layout = Layout::of(&wall);
        let cells: Vec<Cell> = layout.cells.iter().map(|c| c.cell).collect();
        assert_eq!(cells, column);
        assert_eq!(layout.count(Kind::Whole), 3);
    }

    #[test]
    fn a_hole_removes_cells_and_cuts_those_round_it() {
        let mut wall = Wall::rectangle(600.0, 400.0);
        wall.lattice_origin = p(300.0, 200.0);
        let before = Layout::of(&wall);
        assert_eq!(kind_of(&before, Cell::new(0, 0)), Some(Kind::Whole));
        // A hole the size of a cell and a bit, centred on cell (0, 0).
        wall.holes.push(rectangle(p(285.0, 185.0), 30.0, 30.0));
        let after = Layout::of(&wall);
        assert_eq!(kind_of(&after, Cell::new(0, 0)), None);
        for neighbour in Cell::new(0, 0).neighbours() {
            assert_eq!(kind_of(&after, neighbour), Some(Kind::Cut));
        }
        assert_eq!(kind_of(&after, Cell::new(0, 3)), Some(Kind::Whole));
        assert_eq!(after.count(Kind::Whole), before.count(Kind::Whole) - 7);
    }

    #[test]
    fn sliding_wall_and_lattice_together_changes_nothing() {
        let wall = attic();
        let by = p(123.4, -56.7);
        let moved = Wall {
            outline: wall.outline.iter().map(|&q| q + by).collect(),
            holes: vec![wall.holes[0].iter().map(|&q| q + by).collect()],
            lattice_origin: wall.lattice_origin + by,
            ..wall.clone()
        };
        let (here, there) = (Layout::of(&wall), Layout::of(&moved));
        assert_eq!(here.cells.len(), there.cells.len());
        for (a, b) in here.cells.iter().zip(&there.cells) {
            assert_eq!((a.cell, a.kind), (b.cell, b.kind));
            assert!((a.covered - b.covered).abs() < 1e-9);
        }
    }

    #[test]
    fn sliding_the_lattice_alone_changes_what_is_cut() {
        // A wall exactly ten cells tall. Columns alternate half a cell up and
        // down, so at best every other column stands on the floor and fits
        // ten whole cells, while the columns between fit nine.
        let mut wall = Wall::rectangle(COLUMN_STEP * 40.0, PITCH * 10.0);
        let whole_in_column = |layout: &Layout, q: i32| {
            let column = layout.cells.iter().filter(|c| c.cell.q == q);
            column.filter(|c| c.kind == Kind::Whole).count()
        };
        let standing = Layout::of(&wall);
        assert_eq!(whole_in_column(&standing, 10), 9);
        assert_eq!(whole_in_column(&standing, 11), 10);
        // A quarter of a cell higher, no column stands on the floor.
        wall.lattice_origin = p(0.0, PITCH / 4.0);
        let raised = Layout::of(&wall);
        assert_eq!(whole_in_column(&raised, 10), 9);
        assert_eq!(whole_in_column(&raised, 11), 9);
        assert!(raised.count(Kind::Whole) < standing.count(Kind::Whole));
    }
}
