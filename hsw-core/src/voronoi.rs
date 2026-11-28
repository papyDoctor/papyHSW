//! The Voronoi decoration: a flat web of struts between scattered points.
//!
//! The wall is shared out between scattered points, each owning the part of
//! the wall nearer to it than to any other: its cell. The decoration is the
//! borders between cells, drawn as struts.
//!
//! It has no frame. A strut runs between two cells; along the edge of the
//! wall, and round a hole in it, there is a cell on one side only, so
//! nothing is drawn there, and the struts simply stop.
//!
//! Plates are groups of whole cells, so they join along struts: each plate
//! carries half the width of the struts on its edge, and two plates side by
//! side make them whole.

use crate::Point;
use crate::mesh::Mesh;
use crate::polygon::{self, Bounds};
use crate::solid::{self, Shape};
use crate::wall::{Voronoi, Wall};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use std::collections::BTreeMap;

/// A share of a cell smaller than this is rounding, not wall.
const NEGLIGIBLE: f64 = 1e-9;
/// How far from the edges of its square a point may be scattered, as a share
/// of the square. Keeping points off the edges keeps them apart, so that no
/// cell is a sliver.
const SCATTER: (f64, f64) = (0.12, 0.88);
/// How many squares away another point can still shape a cell.
const REACH: i32 = 3;

/// One point and the part of the plane nearest to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// Which square of the scattering grid the point is in.
    pub square: (i32, i32),
    pub point: Point,
    /// Counter-clockwise and convex. Not cut by the wall: a cell on the edge
    /// reaches beyond it.
    pub outline: Vec<Point>,
    /// The share of the cell that is on the wall, in (0, 1].
    pub covered: f64,
}

/// The cells with some of themselves on a wall, in order of square.
///
/// Meaningful for a wall without problems.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub cells: Vec<Cell>,
}

/// A number in [0, 1) that depends only on its arguments.
fn scattered(square: (i32, i32), seed: u32, which: u64) -> f64 {
    // SplitMix64 over the arguments packed together.
    let packed = (u64::from(square.0 as u32) << 32 | u64::from(square.1 as u32))
        ^ (u64::from(seed) << 17)
        ^ which.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut z = packed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// The point scattered in a square of the grid.
///
/// One point to a square, placed by the square's own position and the seed
/// alone: the points do not depend on the wall, so reshaping the wall moves
/// none of them.
fn point(square: (i32, i32), settings: &Voronoi, origin: Point) -> Point {
    let within =
        |which| SCATTER.0 + (SCATTER.1 - SCATTER.0) * scattered(square, settings.seed, which);
    Point::new(
        origin.x + (f64::from(square.0) + within(1)) * settings.cell_size,
        origin.y + (f64::from(square.1) + within(2)) * settings.cell_size,
    )
}

/// The part of the plane nearer to the point of `square` than to any other.
fn outline(square: (i32, i32), settings: &Voronoi, origin: Point) -> Vec<Point> {
    let own = point(square, settings, origin);
    let far = f64::from(REACH) * settings.cell_size;
    let mut outline = vec![
        Point::new(own.x - far, own.y - far),
        Point::new(own.x + far, own.y - far),
        Point::new(own.x + far, own.y + far),
        Point::new(own.x - far, own.y + far),
    ];
    for dx in -REACH..=REACH {
        for dy in -REACH..=REACH {
            if (dx, dy) == (0, 0) {
                continue;
            }
            let other = point((square.0 + dx, square.1 + dy), settings, origin);
            // The line midway between the two points, with `own` on its left.
            let middle = Point::new((own.x + other.x) / 2.0, (own.y + other.y) / 2.0);
            let along = Point::new(own.y - other.y, other.x - own.x);
            outline = polygon::keep_left_of(&outline, middle, middle + along, 0.0);
        }
    }
    outline
}

impl Pattern {
    /// The cells over a wall. The wall's lattice origin slides the scattering
    /// under the outline, as it does the honeycomb.
    pub fn of(wall: &Wall) -> Pattern {
        let settings = &wall.voronoi;
        let origin = wall.lattice_origin;
        let mut cells = Vec::new();
        let Some(bounds) = wall.bounds() else {
            return Pattern { cells };
        };
        let traced = wall.traced();
        let (wall_outline, holes) = traced.split_first().expect("a wall has an outline");
        let square_of = |v: f64, from: f64| ((v - from) / settings.cell_size).floor() as i32;
        let columns = square_of(bounds.min.x, origin.x) - 2..=square_of(bounds.max.x, origin.x) + 2;
        let rows = square_of(bounds.min.y, origin.y) - 2..=square_of(bounds.max.y, origin.y) + 2;
        for column in columns {
            for row in rows.clone() {
                let square = (column, row);
                let outline = outline(square, settings, origin);
                let area = polygon::signed_area(&outline);
                if outline.len() < 3 || area <= 0.0 {
                    continue;
                }
                let in_holes: f64 = holes
                    .iter()
                    .map(|hole| polygon::area_within(hole, &outline))
                    .sum();
                let covered = (polygon::area_within(wall_outline, &outline) - in_holes) / area;
                if covered > NEGLIGIBLE {
                    cells.push(Cell {
                        square,
                        point: point(square, settings, origin),
                        outline,
                        covered: covered.min(1.0),
                    });
                }
            }
        }
        Pattern { cells }
    }
}

/// One piece of the decoration to print.
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    /// Which block of squares this is: column then row.
    pub block: (i32, i32),
    /// Indices into the pattern's cells.
    pub cells: Vec<usize>,
    /// The struts, flat: what is raised to make the solid.
    pub material: Vec<Shape>,
    /// The box round the struts, on the wall. Never larger than the bed.
    pub bounds: Bounds,
    /// Somewhere in the middle of the plate, to write its number.
    pub middle: Point,
}

/// The struts of a group of cells: the cells as far as the wall goes, less
/// the inside of each.
fn material(wall: &Wall, pattern: &Pattern, cells: &[usize]) -> Vec<Shape> {
    let settings = &wall.voronoi;
    let pair = |p: &Point| [p.x, p.y];
    let outlines: Vec<Vec<[f64; 2]>> = cells
        .iter()
        .map(|&index| pattern.cells[index].outline.iter().map(pair).collect())
        .collect();
    // As for the honeycomb: a group the wall does not cut is not shown the
    // wall, which keeps the overlay's rounding as fine as it can be.
    let is_cut = cells
        .iter()
        .any(|&index| pattern.cells[index].covered < 1.0 - NEGLIGIBLE);
    let on_wall = if is_cut {
        let wall_rings: Vec<Vec<[f64; 2]>> = solid::material_on_left(wall)
            .iter()
            .map(|ring| ring.iter().map(pair).collect())
            .collect();
        outlines.overlay(&wall_rings, OverlayRule::Intersect, FillRule::NonZero)
    } else {
        outlines.overlay(
            &Vec::<Vec<[f64; 2]>>::new(),
            OverlayRule::Subject,
            FillRule::NonZero,
        )
    };
    // The inside of a cell is the cell drawn in by half a strut. It is not
    // cut by the wall, so where the wall cuts a cell its inside runs out
    // past the edge and no strut is left along it: no frame.
    let insides: Vec<Vec<[f64; 2]>> = cells
        .iter()
        .filter_map(|&index| {
            let outline = &pattern.cells[index].outline;
            let mut inside = outline.clone();
            for (a, b) in polygon::edges(outline) {
                if a.distance(b) > 0.0 {
                    inside = polygon::keep_left_of(&inside, a, b, settings.strut / 2.0);
                }
            }
            (inside.len() >= 3).then(|| inside.iter().map(pair).collect())
        })
        .collect();
    let whole: Vec<Vec<[f64; 2]>> = solid::shapes(on_wall, 0.0)
        .iter()
        .flat_map(|shape| shape.contours().collect::<Vec<_>>())
        .collect();
    // A bit of strut smaller than a square of its own width is a crumb left
    // where the wall clips the corner of a cell.
    let smallest = settings.strut * settings.strut;
    solid::shapes(
        whole.overlay(&insides, OverlayRule::Difference, FillRule::NonZero),
        smallest,
    )
}

/// Splits the decoration into plates that fit the wall's bed, or returns
/// `None` if the bed cannot hold even one cell.
///
/// Cells are grouped by blocks of squares of the scattering grid, as many
/// squares to a block as fit the bed.
pub fn split(wall: &Wall, pattern: &Pattern) -> Option<Vec<Plate>> {
    let squares = |side: f64| ((side / wall.voronoi.cell_size).floor() as i32).max(1);
    let (mut across, mut up) = (squares(wall.bed.width), squares(wall.bed.depth));
    let first_column = pattern.cells.iter().map(|c| c.square.0).min().unwrap_or(0);
    let first_row = pattern.cells.iter().map(|c| c.square.1).min().unwrap_or(0);
    loop {
        // Keyed by row then column, which is the order plates are numbered in.
        let mut blocks: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (index, cell) in pattern.cells.iter().enumerate() {
            let column = (cell.square.0 - first_column).div_euclid(across);
            let row = (cell.square.1 - first_row).div_euclid(up);
            blocks.entry((row, column)).or_default().push(index);
        }
        let mut plates = Vec::new();
        let (mut too_wide, mut too_deep) = (false, false);
        for ((row, column), cells) in blocks {
            let material = material(wall, pattern, &cells);
            let corners = material
                .iter()
                .flat_map(|shape| shape.outer.iter().copied());
            // No struts at all: a group that only grazes the wall.
            let Some(bounds) = Bounds::of(corners) else {
                continue;
            };
            too_wide |= bounds.width() > wall.bed.width;
            too_deep |= bounds.height() > wall.bed.depth;
            let weight: f64 = cells.iter().map(|&i| pattern.cells[i].covered).sum();
            let sum = cells.iter().fold((0.0, 0.0), |sum, &i| {
                let cell = &pattern.cells[i];
                (
                    sum.0 + cell.point.x * cell.covered,
                    sum.1 + cell.point.y * cell.covered,
                )
            });
            plates.push(Plate {
                block: (column, row),
                cells,
                material,
                bounds,
                middle: Point::new(sum.0 / weight, sum.1 / weight),
            });
        }
        if !too_wide && !too_deep {
            return Some(plates);
        }
        // Cells reach past their squares, so a block can come out larger
        // than its squares: try with one fewer.
        if (too_wide && across == 1) || (too_deep && up == 1) {
            return None;
        }
        across -= i32::from(too_wide);
        up -= i32::from(too_deep);
    }
}

/// The solid of one plate, where it is on the wall: z = 0 against the wall.
pub fn plate_mesh(wall: &Wall, plate: &Plate) -> Mesh {
    solid::extruded(&plate.material, wall.voronoi.thickness)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wall::{Fill, rectangle};
    use std::collections::HashSet;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn attic() -> Wall {
        let mut wall = Wall::new(
            vec![
                p(0.0, 0.0),
                p(900.0, 0.0),
                p(900.0, 300.0),
                p(450.0, 700.5),
                p(0.0, 300.0),
            ],
            vec![rectangle(p(380.0, 150.0), 140.0, 180.0)],
        );
        wall.fill = Fill::Voronoi;
        wall
    }

    /// Whether `q` is in the material of a plate.
    fn in_material(plate: &Plate, q: Point) -> bool {
        plate.material.iter().any(|shape| {
            polygon::contains(&shape.outer, q)
                && !shape.holes.iter().any(|h| polygon::contains(h, q))
        })
    }

    #[test]
    fn the_cells_account_for_the_whole_wall() {
        // Cells cover the plane without overlap, so what they each hold of
        // the wall adds up to the wall.
        for (seed, origin) in [(1, p(0.0, 0.0)), (2, p(13.0, -7.0)), (99, p(-400.0, 250.0))] {
            let mut wall = attic();
            wall.voronoi.seed = seed;
            wall.lattice_origin = origin;
            let pattern = Pattern::of(&wall);
            let held: f64 = pattern
                .cells
                .iter()
                .map(|c| c.covered * polygon::signed_area(&c.outline))
                .sum();
            assert!(
                (held - wall.area()).abs() < 1e-6 * wall.area(),
                "{seed}: {held}"
            );
        }
    }

    #[test]
    fn a_cell_is_convex_and_holds_its_own_point_and_no_other() {
        let pattern = Pattern::of(&attic());
        assert!(pattern.cells.len() > 100);
        for cell in &pattern.cells {
            assert!(polygon::contains(&cell.outline, cell.point));
            assert!(polygon::signed_area(&cell.outline) > 0.0);
            for i in 0..cell.outline.len() {
                assert!(polygon::interior_angle(&cell.outline, i) <= 180.0 + 1e-9);
            }
            let strangers = pattern.cells.iter().filter(|other| {
                other.square != cell.square && polygon::contains(&cell.outline, other.point)
            });
            assert_eq!(strangers.count(), 0);
        }
    }

    #[test]
    fn reshaping_the_wall_moves_no_point() {
        let before = Pattern::of(&attic());
        let mut reshaped = attic();
        reshaped.outline[3] = p(300.0, 900.0).into();
        reshaped.holes.clear();
        let after = Pattern::of(&reshaped);
        let mut shared = 0;
        for cell in &before.cells {
            if let Some(same) = after.cells.iter().find(|c| c.square == cell.square) {
                assert_eq!(same.point, cell.point);
                assert_eq!(same.outline, cell.outline);
                shared += 1;
            }
        }
        assert!(shared > 100);
    }

    #[test]
    fn the_seed_changes_the_scattering_and_nothing_else_does() {
        let wall = attic();
        assert_eq!(Pattern::of(&wall), Pattern::of(&wall.clone()));
        let mut other = attic();
        other.voronoi.seed = 2;
        assert_ne!(
            Pattern::of(&wall).cells[0].point,
            Pattern::of(&other).cells[0].point
        );
        // Points keep off the edges of their squares, so none are close.
        let pattern = Pattern::of(&wall);
        for a in &pattern.cells {
            for b in &pattern.cells {
                let neighbours =
                    (a.square.0 - b.square.0).abs() + (a.square.1 - b.square.1).abs() == 1;
                if neighbours {
                    assert!(a.point.distance(b.point) > 0.2 * wall.voronoi.cell_size);
                }
            }
        }
    }

    #[test]
    fn every_cell_is_on_one_plate_and_every_plate_fits_the_bed() {
        for (width, depth) in [(250.0, 250.0), (180.0, 300.0), (130.0, 130.0)] {
            let mut wall = attic();
            wall.bed.width = width;
            wall.bed.depth = depth;
            let pattern = Pattern::of(&wall);
            let plates = split(&wall, &pattern).expect("the bed holds a cell");
            let mut seen = HashSet::new();
            for plate in &plates {
                assert!(plate.bounds.width() <= width && plate.bounds.height() <= depth);
                assert!(!plate.material.is_empty());
                for &index in &plate.cells {
                    assert!(seen.insert(index), "cell {index} twice");
                }
            }
            assert!(plates.len() > 3);
            // Only groups that merely graze the wall are on no plate.
            let left_out = (0..pattern.cells.len()).filter(|i| !seen.contains(i));
            let scrap: f64 = left_out.map(|i| pattern.cells[i].covered).sum();
            assert!(scrap < 0.01 * pattern.cells.len() as f64, "{scrap}");
        }
    }

    #[test]
    fn a_bed_smaller_than_a_cell_takes_nothing() {
        let mut wall = attic();
        wall.bed.width = 40.0;
        wall.bed.depth = 40.0;
        assert_eq!(split(&wall, &Pattern::of(&wall)), None);
    }

    #[test]
    fn every_plate_is_a_closed_solid_of_the_set_thickness() {
        let mut wall = attic();
        wall.voronoi.thickness = 2.5;
        let pattern = Pattern::of(&wall);
        for (index, plate) in split(&wall, &pattern).unwrap().iter().enumerate() {
            let mesh = plate_mesh(&wall, plate);
            assert!(mesh.is_closed(), "plate {}", index + 1);
            let area: f64 = plate.material.iter().map(Shape::area).sum();
            assert!(
                (mesh.volume() - area * 2.5).abs() < 1e-6 * area,
                "plate {}",
                index + 1
            );
            let (low, high) = mesh.bounds().unwrap();
            assert_eq!((low[2], high[2]), (0.0, 2.5));
        }
    }

    #[test]
    fn struts_are_as_wide_as_set() {
        // Well inside the wall, the material is everything within half a
        // strut of the border between two cells.
        let mut wall = Wall::rectangle(1500.0, 1500.0);
        wall.fill = Fill::Voronoi;
        wall.voronoi.strut = 6.0;
        let pattern = Pattern::of(&wall);
        let plates = split(&wall, &pattern).unwrap();
        let material_at = |q: Point| plates.iter().any(|plate| in_material(plate, q));
        let mut checked = 0;
        for cell in pattern.cells.iter().filter(|c| c.covered == 1.0) {
            let near_middle = cell.point.distance(p(750.0, 750.0)) < 400.0;
            for (a, b) in
                polygon::edges(&cell.outline).filter(|(a, b)| near_middle && a.distance(*b) > 30.0)
            {
                let middle = p((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                // Step off the border toward the cell's own point.
                let toward = |by: f64| {
                    let reach = middle.distance(cell.point);
                    p(
                        middle.x + (cell.point.x - middle.x) * by / reach,
                        middle.y + (cell.point.y - middle.y) * by / reach,
                    )
                };
                assert!(material_at(toward(0.5)), "on the strut");
                // Not square to the border, so a step of 6 is more than 3 in.
                assert!(!material_at(toward(9.0)), "inside the cell");
                checked += 1;
            }
        }
        assert!(checked > 100, "{checked}");
    }

    #[test]
    fn there_is_no_frame_along_the_wall_or_round_a_hole() {
        let wall = attic();
        let pattern = Pattern::of(&wall);
        let plates = split(&wall, &pattern).unwrap();
        // Walk each ring a hair inside the wall. A frame would be material
        // all the way; struts that just stop are material only where one
        // of them arrives.
        for (ring, inward) in solid::material_on_left(&wall)
            .iter()
            .map(|ring| (ring, 0.05))
        {
            let (mut on_material, mut steps) = (0, 0);
            for (a, b) in polygon::edges(ring) {
                let length = a.distance(b);
                let normal = p(-(b.y - a.y) / length, (b.x - a.x) / length);
                let mut along = 2.0;
                while along < length - 2.0 {
                    let q = p(
                        a.x + (b.x - a.x) * along / length + normal.x * inward,
                        a.y + (b.y - a.y) * along / length + normal.y * inward,
                    );
                    on_material += usize::from(plates.iter().any(|plate| in_material(plate, q)));
                    steps += 1;
                    along += 1.0;
                }
            }
            let share = on_material as f64 / steps as f64;
            assert!(share > 0.02, "{share}: struts do reach the edge");
            assert!(share < 0.25, "{share}: that is a frame");
        }
    }

    #[test]
    fn two_plates_share_the_struts_between_them() {
        // The material of all the plates together covers the same ground as
        // the decoration cut in one piece: nothing doubled, nothing missing.
        let wall = Wall {
            fill: Fill::Voronoi,
            ..Wall::rectangle(700.0, 500.0)
        };
        let pattern = Pattern::of(&wall);
        let plates = split(&wall, &pattern).unwrap();
        assert!(plates.len() >= 4);
        let in_plates: f64 = plates
            .iter()
            .flat_map(|plate| &plate.material)
            .map(Shape::area)
            .sum();
        let everything: Vec<usize> = (0..pattern.cells.len()).collect();
        let in_one_piece: f64 = material(&wall, &pattern, &everything)
            .iter()
            .map(Shape::area)
            .sum();
        assert!(
            (in_plates - in_one_piece).abs() < 1e-3 * in_one_piece,
            "{in_plates} / {in_one_piece}"
        );
    }
}
