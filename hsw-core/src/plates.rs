//! Splitting the honeycomb into plates that fit a printer.
//!
//! Plates are cut the way the original ones are: along the edges between
//! tiles, in blocks of so many columns by so many rows. The joint between two
//! plates is therefore the same zigzag as the edge of an original plate, and
//! each side of it keeps half of the wall between two cells. Where a block
//! reaches the edge of the wall, the wall cuts it.

use crate::Point;
use crate::dims::{COLUMN_STEP, PITCH};
use crate::hex::Cell;
use crate::layout::{Layout, Placed};
use crate::polygon::Bounds;
use crate::wall::{Bed, Wall};
use std::collections::{BTreeMap, HashMap};

/// The width of one tile, corner to corner.
const TILE_WIDTH: f64 = COLUMN_STEP * 4.0 / 3.0;
/// The least wall a plate must hold, in cells: anything less is a scrap.
pub const SMALLEST_PLATE: f64 = 1.0;
/// Slack for a bed that is exactly the size of a block.
const EXACT_FIT: f64 = 1e-9;

/// The size of the blocks the honeycomb is cut into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub columns: i32,
    pub rows: i32,
    /// Whether a plate must be turned a quarter to lie on the bed, because
    /// more cells fit that way.
    pub turned: bool,
}

impl Block {
    /// The width of a full block.
    pub fn width(&self) -> f64 {
        f64::from(self.columns - 1) * COLUMN_STEP + TILE_WIDTH
    }

    /// The height of a full block. Columns alternate half a cell up and down,
    /// which adds half a cell to the rows.
    pub fn height(&self) -> f64 {
        f64::from(self.rows) * PITCH + PITCH / 2.0
    }

    /// The largest block that fits `bed`, or `None` if not even one cell does.
    pub fn for_bed(bed: Bed) -> Option<Block> {
        let fitting = |width: f64, height: f64, turned: bool| Block {
            columns: ((width - TILE_WIDTH + EXACT_FIT) / COLUMN_STEP).floor() as i32 + 1,
            rows: ((height - PITCH / 2.0 + EXACT_FIT) / PITCH).floor() as i32,
            turned,
        };
        let cells = |block: &Block| block.columns.max(0) * block.rows.max(0);
        let upright = fitting(bed.width, bed.depth, false);
        let turned = fitting(bed.depth, bed.width, true);
        let best = if cells(&turned) > cells(&upright) {
            turned
        } else {
            upright
        };
        (cells(&best) > 0).then_some(best)
    }
}

/// One piece to print.
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    /// Which block of the honeycomb this is, or is part of: column then row.
    /// Neighbouring plates differ by one in one of them.
    pub block: (i32, i32),
    /// In order of column then row.
    pub cells: Vec<Placed>,
    /// The box round the plate, on the wall. Never larger than the bed.
    pub bounds: Bounds,
}

impl Plate {
    /// The middle of the plate's material, on the wall of `layout`: where to
    /// write its number. Unlike the middle of its box, this is on the plate
    /// even when the wall cuts it to a triangle.
    pub fn middle(&self, layout: &Layout) -> Point {
        let mut sum = (0.0, 0.0, 0.0);
        for placed in &self.cells {
            let centre = layout.centre(placed.cell);
            sum.0 += centre.x * placed.covered;
            sum.1 += centre.y * placed.covered;
            sum.2 += placed.covered;
        }
        Point::new(sum.0 / sum.2, sum.1 / sum.2)
    }
}

/// A wall's honeycomb as plates, in order from the bottom row of blocks up
/// and from left to right along each row.
#[derive(Clone, Debug, PartialEq)]
pub struct Plates {
    pub block: Block,
    pub plates: Vec<Plate>,
    plate_of: HashMap<Cell, usize>,
}

impl Plates {
    /// The index in `plates` of the plate `cell` is part of.
    pub fn plate_of(&self, cell: Cell) -> Option<usize> {
        self.plate_of.get(&cell).copied()
    }
}

/// Rows that run level across the wall: a cell's row is its height in its
/// column, counted so that neighbours left and right are in the same row or
/// half a cell off it.
fn row(cell: Cell) -> i32 {
    cell.r + cell.q.div_euclid(2)
}

/// Splits the honeycomb of `wall` into plates that fit its bed, or returns
/// `None` if the bed is too small for a single cell.
///
/// Blocks could start at any column and row. They start where that gives the
/// fewest plates and, among those, where the smallest plate is largest, so
/// that the edge of the wall leaves as few scraps as possible.
///
/// A block that the wall separates into pieces (round a hole, across a
/// notch) gives one plate per piece. Pieces are told apart by which cells are
/// neighbours, which misses a cut narrower than a cell.
///
/// A piece holding less wall than one cell covers is a scrap: too small to
/// hold anything and too frail to print. It is left out, and that corner of
/// the wall stays bare.
pub fn split(wall: &Wall, layout: &Layout) -> Option<Plates> {
    let block = Block::for_bed(wall.bed)?;
    let wall_bounds = Bounds::of(wall.outline.iter().copied());
    let (start_column, start_row) = best_start(layout, block);
    let block_of = |cell: Cell| {
        (
            (cell.q - start_column).div_euclid(block.columns),
            (row(cell) - start_row).div_euclid(block.rows),
        )
    };
    // Keyed by row then column, which is the order plates are numbered in.
    let mut blocks: BTreeMap<(i32, i32), Vec<Placed>> = BTreeMap::new();
    for &placed in &layout.cells {
        let (column, row) = block_of(placed.cell);
        blocks.entry((row, column)).or_default().push(placed);
    }
    let mut plates = Vec::new();
    for ((row, column), cells) in blocks {
        for piece in pieces(cells) {
            if piece.iter().map(|placed| placed.covered).sum::<f64>() < SMALLEST_PLATE {
                continue;
            }
            let corners = piece.iter().flat_map(|placed| layout.tile(placed.cell));
            let mut bounds = Bounds::of(corners).expect("a piece has cells");
            if let Some(wall) = wall_bounds {
                // Tiles the wall cuts stop at the wall.
                bounds.min.x = bounds.min.x.max(wall.min.x);
                bounds.min.y = bounds.min.y.max(wall.min.y);
                bounds.max.x = bounds.max.x.min(wall.max.x);
                bounds.max.y = bounds.max.y.min(wall.max.y);
            }
            plates.push(Plate {
                block: (column, row),
                cells: piece,
                bounds,
            });
        }
    }
    let mut plate_of = HashMap::new();
    for (index, plate) in plates.iter().enumerate() {
        plate_of.extend(plate.cells.iter().map(|placed| (placed.cell, index)));
    }
    Some(Plates {
        block,
        plates,
        plate_of,
    })
}

/// The column and row at which to start a block: see [`split`].
fn best_start(layout: &Layout, block: Block) -> (i32, i32) {
    let columns = layout.cells.iter().map(|c| c.cell.q);
    let rows = layout.cells.iter().map(|c| row(c.cell));
    let (Some(first_column), Some(first_row)) = (columns.clone().min(), rows.clone().min()) else {
        return (0, 0);
    };
    let across = (columns.max().unwrap_or(first_column) - first_column) / block.columns + 2;
    let up = (rows.max().unwrap_or(first_row) - first_row) / block.rows + 2;
    let mut best: Option<((usize, f64), (i32, i32))> = None;
    let mut held = vec![0.0; (across * up) as usize];
    for start_column in 0..block.columns {
        for start_row in 0..block.rows {
            // How much wall each block holds. Starting at or before the
            // first cell keeps every index from zero up.
            held.fill(0.0);
            for placed in &layout.cells {
                let column = (placed.cell.q - first_column + start_column) / block.columns;
                let row = (row(placed.cell) - first_row + start_row) / block.rows;
                held[(row * across + column) as usize] += placed.covered;
            }
            let used = held.iter().filter(|&&h| h > 0.0);
            let count = used.clone().count();
            let smallest = used.fold(f64::MAX, |a, &b| a.min(b));
            let better = match best {
                None => true,
                Some(((best_count, best_smallest), _)) => {
                    count < best_count || (count == best_count && smallest > best_smallest)
                }
            };
            if better {
                let start = (first_column - start_column, first_row - start_row);
                best = Some(((count, smallest), start));
            }
        }
    }
    best.map_or((0, 0), |(_, start)| start)
}

/// Separates the cells of one block into groups of neighbours.
fn pieces(cells: Vec<Placed>) -> Vec<Vec<Placed>> {
    let mut piece_of: HashMap<Cell, Option<usize>> =
        cells.iter().map(|placed| (placed.cell, None)).collect();
    let mut count = 0;
    for placed in &cells {
        if piece_of[&placed.cell].is_some() {
            continue;
        }
        let mut reached = vec![placed.cell];
        piece_of.insert(placed.cell, Some(count));
        while let Some(cell) = reached.pop() {
            for neighbour in cell.neighbours() {
                if let Some(piece @ None) = piece_of.get_mut(&neighbour) {
                    *piece = Some(count);
                    reached.push(neighbour);
                }
            }
        }
        count += 1;
    }
    // Cells arrive in order, so each piece is in order, and so are the
    // pieces by their first cell.
    let mut pieces = vec![Vec::new(); count];
    for placed in cells {
        let piece = piece_of[&placed.cell].expect("every cell was reached");
        pieces[piece].push(placed);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Kind;
    use crate::wall::rectangle;
    use std::collections::HashSet;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn bed(width: f64, depth: f64) -> Bed {
        Bed { width, depth }
    }

    fn attic() -> Wall {
        Wall::new(
            vec![
                p(0.0, 0.0),
                p(1800.0, 0.0),
                p(1800.0, 500.0),
                p(900.0, 1300.5),
                p(0.0, 500.0),
            ],
            vec![rectangle(p(700.0, 300.0), 320.0, 380.0)],
        )
    }

    fn plates_of(wall: &Wall) -> (Layout, Plates) {
        let layout = Layout::of(wall);
        let plates = split(wall, &layout).expect("the bed holds a cell");
        (layout, plates)
    }

    #[test]
    fn a_block_is_the_size_of_an_original_plate() {
        // The designer's 8 × 7 plate measures 170.317 × 177.000.
        let block = Block {
            columns: 8,
            rows: 7,
            turned: false,
        };
        assert!((block.width() - 170.317).abs() < 1e-3);
        assert!((block.height() - 177.0).abs() < 1e-9);
        // And a bed of exactly that size takes exactly that block.
        let fitted = Block::for_bed(bed(block.width(), block.height()));
        assert_eq!(fitted, Some(block));
    }

    #[test]
    fn the_block_is_the_largest_the_bed_takes() {
        let block = Block::for_bed(bed(250.0, 250.0)).unwrap();
        assert_eq!((block.columns, block.rows, block.turned), (11, 10, false));
        assert!(block.width() <= 250.0 && block.height() <= 250.0);
        let wider = Block {
            columns: 12,
            ..block
        };
        let taller = Block { rows: 11, ..block };
        assert!(wider.width() > 250.0 && taller.height() > 250.0);
    }

    #[test]
    fn a_plate_is_turned_when_more_cells_fit_that_way() {
        let block = |width, depth| {
            let block = Block::for_bed(bed(width, depth)).unwrap();
            (block.columns, block.rows, block.turned)
        };
        // Upright 5 columns of 9 rows, against 11 of 4 turned.
        assert_eq!(block(120.0, 240.0), (5, 9, false));
        // Upright 2 columns of 10 rows, against 11 of 2 turned.
        assert_eq!(block(60.0, 250.0), (11, 2, true));
        assert_eq!(block(250.0, 60.0), (11, 2, false));
        // Too shallow for a row upright; turned, one column of 10.
        assert_eq!(block(250.0, 30.0), (1, 10, true));
        let shelf = Block::for_bed(bed(250.0, 30.0)).unwrap();
        assert!(shelf.width() <= 30.0 && shelf.height() <= 250.0);
    }

    #[test]
    fn a_bed_smaller_than_a_cell_takes_nothing() {
        assert_eq!(Block::for_bed(bed(20.0, 250.0)), None);
        assert_eq!(Block::for_bed(bed(250.0, 20.0)), None);
        let mut wall = attic();
        wall.bed = bed(20.0, 20.0);
        assert_eq!(split(&wall, &Layout::of(&wall)), None);
    }

    #[test]
    fn every_cell_is_on_one_plate_or_in_a_scrap() {
        let (layout, plates) = plates_of(&attic());
        let mut seen = HashSet::new();
        for (index, plate) in plates.plates.iter().enumerate() {
            assert!(!plate.cells.is_empty());
            for placed in &plate.cells {
                assert!(seen.insert(placed.cell), "{:?} twice", placed.cell);
                assert_eq!(plates.plate_of(placed.cell), Some(index));
            }
        }
        assert_eq!(plates.plate_of(Cell::new(-999, 0)), None);
        // What is on no plate is scraps: cut cells, and not much of them.
        let left_out = layout.cells.iter().filter(|c| !seen.contains(&c.cell));
        let scrap: f64 = left_out.clone().map(|c| c.covered).sum();
        assert!(left_out.clone().all(|c| c.kind == Kind::Cut));
        assert!(scrap < 0.002 * layout.cells.len() as f64, "{scrap}");
    }

    #[test]
    fn a_scrap_is_not_a_plate() {
        let cell = |q, r, covered| Placed {
            cell: Cell::new(q, r),
            kind: Kind::Cut,
            covered,
        };
        let wall = Wall::rectangle(1.0, 1.0);
        let scrap = Layout {
            origin: p(0.0, 0.0),
            cells: vec![cell(0, 0, 0.5), cell(0, 1, 0.4)],
        };
        assert!(split(&wall, &scrap).unwrap().plates.is_empty());
        let enough = Layout {
            origin: p(0.0, 0.0),
            cells: vec![cell(0, 0, 0.5), cell(0, 1, 0.5)],
        };
        assert_eq!(split(&wall, &enough).unwrap().plates.len(), 1);
    }

    #[test]
    fn every_plate_fits_the_bed() {
        for size in [
            bed(250.0, 250.0),
            bed(180.0, 180.0),
            bed(120.0, 300.0),
            bed(250.0, 30.0),
        ] {
            let mut wall = attic();
            wall.bed = size;
            let (_, plates) = plates_of(&wall);
            let (across, deep) = if plates.block.turned {
                (size.depth, size.width)
            } else {
                (size.width, size.depth)
            };
            for plate in &plates.plates {
                assert!(
                    plate.bounds.width() <= across + 1e-9,
                    "{size:?} {:?}",
                    plate.bounds
                );
                assert!(
                    plate.bounds.height() <= deep + 1e-9,
                    "{size:?} {:?}",
                    plate.bounds
                );
            }
        }
    }

    #[test]
    fn a_plate_is_in_one_piece() {
        let (_, plates) = plates_of(&attic());
        for plate in &plates.plates {
            let cells: Vec<Placed> = plate.cells.clone();
            assert_eq!(pieces(cells).len(), 1, "block {:?}", plate.block);
        }
    }

    #[test]
    fn plates_are_numbered_from_the_bottom_left() {
        let (_, plates) = plates_of(&Wall::rectangle(1000.0, 700.0));
        let blocks: Vec<(i32, i32)> = plates.plates.iter().map(|p| p.block).collect();
        let mut in_order = blocks.clone();
        in_order.sort_by_key(|&(column, row)| (row, column));
        assert_eq!(blocks, in_order);
        let first = plates.plates[0].bounds;
        assert_eq!((first.min.x, first.min.y), (0.0, 0.0));
    }

    #[test]
    fn the_middle_of_a_plate_is_on_the_plate() {
        let (layout, plates) = plates_of(&attic());
        let wall = attic();
        for plate in &plates.plates {
            let middle = plate.middle(&layout);
            assert!(
                crate::polygon::contains(&wall.outline, middle),
                "{:?}",
                plate.block
            );
            let b = plate.bounds;
            assert!(middle.x > b.min.x && middle.x < b.max.x);
            assert!(middle.y > b.min.y && middle.y < b.max.y);
        }
        // For a full block it is the middle of the box, give or take the
        // half cell by which its columns alternate.
        let full = (plates.block.columns * plates.block.rows) as usize;
        let whole = plates
            .plates
            .iter()
            .find(|p| p.cells.len() == full && p.cells.iter().all(|c| c.kind == Kind::Whole));
        let whole = whole.expect("a full plate");
        assert!(whole.middle(&layout).distance(whole.bounds.centre()) < PITCH / 2.0);
    }

    #[test]
    fn a_block_in_two_pieces_is_two_plates() {
        // Two clumps of cells, well apart but inside one block.
        let cell = |q, r| Placed {
            cell: Cell::new(q, r),
            kind: Kind::Whole,
            covered: 1.0,
        };
        let layout = Layout {
            origin: p(0.0, 0.0),
            cells: vec![cell(0, 0), cell(0, 1), cell(1, 0), cell(4, 0), cell(4, 1)],
        };
        let plates = split(&Wall::rectangle(1.0, 1.0), &layout).unwrap();
        assert_eq!(plates.plates.len(), 2);
        assert_eq!(plates.plates[0].block, plates.plates[1].block);
        assert_eq!(plates.plates[0].cells.len(), 3);
        assert_eq!(plates.plate_of(Cell::new(4, 1)), Some(1));
    }

    #[test]
    fn blocks_start_where_that_saves_plates() {
        // A wall exactly two blocks wide and one high, set on the lattice so
        // that the honeycomb fills it. Starting the blocks anywhere but at
        // its corner would need a third column of plates, or a second row.
        let block = Block::for_bed(Bed::default()).unwrap();
        let (columns, rows) = (2 * block.columns, block.rows);
        let mut cells = Vec::new();
        for q in 5..5 + columns {
            for level in -3..-3 + rows {
                let cell = Cell::new(q, level - q.div_euclid(2));
                cells.push(Placed {
                    cell,
                    kind: Kind::Whole,
                    covered: 1.0,
                });
            }
        }
        cells.sort_by_key(|c| c.cell);
        let layout = Layout {
            origin: p(0.0, 0.0),
            cells,
        };
        let plates = split(&Wall::rectangle(1.0, 1.0), &layout).unwrap();
        assert_eq!(plates.plates.len(), 2);
        let full = (block.columns * block.rows) as usize;
        assert!(plates.plates.iter().all(|plate| plate.cells.len() == full));
    }

    #[test]
    fn scraps_are_avoided_when_the_count_is_the_same() {
        // About 50 columns and 29 rows of cells, in blocks of 11 by 10:
        // five blocks across and three up, wherever they start.
        let (_, plates) = plates_of(&Wall::rectangle(1000.0, 650.0));
        assert_eq!(plates.plates.len(), 15);
        // Started at the corner, the last column of plates would be 6 cells
        // wide and the top row 9 high. Shared out between both ends, no
        // plate is left with less than half a block.
        let smallest = plates.plates.iter().map(|plate| plate.cells.len());
        assert!(
            smallest.clone().min().unwrap() >= 55,
            "{:?}",
            smallest.collect::<Vec<_>>()
        );
    }
}
