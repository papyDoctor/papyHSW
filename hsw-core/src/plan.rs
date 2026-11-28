//! What a wall becomes, whatever it is covered with: plates to print.
//!
//! The honeycomb and the Voronoi decoration are worked out differently, but
//! what is done with the result is the same: draw it, show it in 3D, export
//! it, number it.

use crate::Point;
use crate::dims::PLATE_THICKNESS;
use crate::layout::Layout;
use crate::mesh::Mesh;
use crate::plates::{self, Plates};
use crate::polygon::Bounds;
use crate::solid::{self, Part};
use crate::voronoi;
use crate::wall::{Fill, Wall};

/// A wall's cells and plates.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Honeycomb {
        layout: Layout,
        /// `None` if the bed is too small for a cell.
        plates: Option<Plates>,
    },
    Voronoi {
        pattern: voronoi::Pattern,
        /// `None` if the bed is too small for a cell.
        plates: Option<Vec<voronoi::Plate>>,
    },
}

/// A plate as it is drawn flat.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Every ring of its material. Drawn together with the even-odd rule
    /// they fill it.
    pub outline: Vec<Vec<Point>>,
    /// Where to write its number.
    pub middle: Point,
    pub bounds: Bounds,
    /// 0 or 1, alternating between neighbouring plates.
    pub shade: usize,
}

fn shade(block: (i32, i32)) -> usize {
    (block.0 + block.1).rem_euclid(2) as usize
}

impl Plan {
    /// Meaningful for a wall without problems.
    pub fn of(wall: &Wall) -> Plan {
        match wall.fill {
            Fill::Honeycomb => {
                let layout = Layout::of(wall);
                Plan::Honeycomb {
                    plates: plates::split(wall, &layout),
                    layout,
                }
            }
            Fill::Voronoi => {
                let pattern = voronoi::Pattern::of(wall);
                Plan::Voronoi {
                    plates: voronoi::split(wall, &pattern),
                    pattern,
                }
            }
        }
    }

    /// How many plates there are, or `None` if the bed is too small.
    pub fn plate_count(&self) -> Option<usize> {
        match self {
            Plan::Honeycomb { plates, .. } => plates.as_ref().map(|p| p.plates.len()),
            Plan::Voronoi { plates, .. } => plates.as_ref().map(Vec::len),
        }
    }

    /// The plates as they are drawn flat, in the order they are numbered.
    pub fn pieces(&self, wall: &Wall) -> Vec<Piece> {
        match self {
            Plan::Honeycomb { layout, plates } => plates
                .iter()
                .flat_map(|plates| &plates.plates)
                .map(|plate| Piece {
                    outline: solid::plate_outline(wall, layout, plate),
                    middle: plate.middle(layout),
                    bounds: plate.bounds,
                    shade: shade(plate.block),
                })
                .collect(),
            Plan::Voronoi { plates, .. } => plates
                .iter()
                .flatten()
                .map(|plate| Piece {
                    outline: plate
                        .material
                        .iter()
                        .flat_map(|shape| std::iter::once(&shape.outer).chain(&shape.holes))
                        .cloned()
                        .collect(),
                    middle: plate.middle,
                    bounds: plate.bounds,
                    shade: shade(plate.block),
                })
                .collect(),
        }
    }

    /// The solid of every plate where it is on the wall, with its shade.
    pub fn solids(&self, wall: &Wall) -> Vec<(Mesh, usize)> {
        match self {
            Plan::Honeycomb { layout, plates } => plates
                .iter()
                .flat_map(|plates| &plates.plates)
                .map(|plate| (solid::plate_mesh(wall, layout, plate), shade(plate.block)))
                .collect(),
            Plan::Voronoi { plates, .. } => plates
                .iter()
                .flatten()
                .map(|plate| (voronoi::plate_mesh(wall, plate), shade(plate.block)))
                .collect(),
        }
    }

    /// Every plate ready to print: lying on the bed, named `plate-001` on.
    pub fn parts(&self, wall: &Wall) -> Vec<Part> {
        // A honeycomb plate may need a quarter turn to fit the bed.
        let turned = match self {
            Plan::Honeycomb { plates, .. } => plates.as_ref().is_some_and(|p| p.block.turned),
            Plan::Voronoi { .. } => false,
        };
        self.solids(wall)
            .into_iter()
            .enumerate()
            .map(|(index, (mesh, _))| Part {
                name: format!("plate-{:03}", index + 1),
                mesh: mesh.laid_on_bed(turned),
            })
            .collect()
    }

    /// How thick the plates are.
    pub fn thickness(&self, wall: &Wall) -> f64 {
        match self {
            Plan::Honeycomb { .. } => PLATE_THICKNESS,
            Plan::Voronoi { .. } => wall.voronoi.thickness,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wall::rectangle;

    fn wall(fill: Fill) -> Wall {
        let mut wall = Wall::rectangle(1000.0, 650.0);
        wall.holes
            .push(rectangle(Point::new(400.0, 200.0), 150.0, 150.0));
        wall.fill = fill;
        wall
    }

    #[test]
    fn either_fill_gives_pieces_solids_and_parts_that_agree() {
        for fill in [Fill::Honeycomb, Fill::Voronoi] {
            let wall = wall(fill);
            let plan = Plan::of(&wall);
            let count = plan.plate_count().expect("the bed holds a cell");
            assert!(count > 5, "{fill:?}");
            let (pieces, solids, parts) =
                (plan.pieces(&wall), plan.solids(&wall), plan.parts(&wall));
            assert_eq!(
                (pieces.len(), solids.len(), parts.len()),
                (count, count, count)
            );
            for ((piece, (solid, shade)), part) in pieces.iter().zip(&solids).zip(&parts) {
                assert!(solid.is_closed() && part.mesh.is_closed(), "{fill:?}");
                assert_eq!(piece.shade, *shade);
                let (low, high) = solid.bounds().unwrap();
                assert_eq!((low[2], high[2]), (0.0, plan.thickness(&wall)));
                // The solid stands on the piece.
                assert!((low[0] - piece.bounds.min.x).abs() < 1e-3, "{fill:?}");
                assert!((high[1] - piece.bounds.max.y).abs() < 1e-3, "{fill:?}");
                let (_, size) = part.mesh.bounds().unwrap();
                assert!(size[0] <= wall.bed.width && size[1] <= wall.bed.depth);
            }
            assert_eq!(parts[0].name, "plate-001");
        }
    }

    /// A wall with a bowed top, a side bowed inward, and a round hole.
    fn curved(fill: Fill) -> Wall {
        let mut wall = Wall::rectangle(900.0, 600.0);
        // Counter-clockwise: a positive bend bulges out of the wall.
        wall.outline[2].bend = 120.0;
        wall.outline[1].bend = -60.0;
        wall.holes
            .push(crate::ring::circle(Point::new(350.0, 300.0), 130.0));
        wall.holes
            .push(crate::ring::circle(Point::new(650.0, 200.0), 12.0));
        wall.fill = fill;
        wall
    }

    #[test]
    fn arcs_and_round_holes_give_closed_solids_that_follow_them() {
        for fill in [Fill::Honeycomb, Fill::Voronoi] {
            let wall = curved(fill);
            assert_eq!(wall.problems(), [], "{fill:?}");
            let traced = wall.traced();
            let plan = Plan::of(&wall);
            let (pieces, solids) = (plan.pieces(&wall), plan.solids(&wall));
            assert!(solids.len() > 5, "{fill:?}");
            let top = solids
                .iter()
                .filter_map(|(solid, _)| solid.bounds())
                .map(|(_, high)| high[1])
                .fold(0.0, f64::max);
            assert!(
                (top - 720.0).abs() < 1.0,
                "{fill:?}: the bow is covered, {top}"
            );
            for (solid, _) in &solids {
                assert!(solid.is_closed(), "{fill:?}");
                assert!(solid.volume() > 0.0, "{fill:?}");
            }
            // Nothing is built off the wall or in a hole.
            for piece in &pieces {
                for &corner in piece.outline.iter().flatten() {
                    let near = |ring: &Vec<Point>| {
                        crate::polygon::edges(ring)
                            .any(|(a, b)| crate::polygon::distance_to_segment(corner, a, b) < 1e-3)
                    };
                    let on_wall = crate::polygon::contains(&traced[0], corner)
                        && !traced[1..]
                            .iter()
                            .any(|hole| crate::polygon::contains(hole, corner));
                    assert!(on_wall || traced.iter().any(near), "{fill:?}: {corner:?}");
                }
            }
        }
    }

    #[test]
    fn the_honeycomb_accounts_for_a_curved_wall() {
        let wall = curved(Fill::Honeycomb);
        let layout = Layout::of(&wall);
        let tile = crate::dims::COLUMN_STEP * crate::dims::PITCH;
        let held: f64 = layout.cells.iter().map(|c| c.covered * tile).sum();
        assert!((held - wall.area()).abs() < 1e-6, "{held}");
        // The bow adds wall above the corners, the bowed side takes some away.
        assert!(wall.area() > 900.0 * 600.0);
        let above = layout
            .cells
            .iter()
            .filter(|c| layout.centre(c.cell).y > 620.0)
            .count();
        assert!(above > 50, "{above}");
    }

    #[test]
    fn the_honeycomb_is_the_default_and_is_unchanged() {
        let wall = Wall::rectangle(1000.0, 650.0);
        let Plan::Honeycomb { layout, plates } = Plan::of(&wall) else {
            panic!("a new wall is a honeycomb");
        };
        assert_eq!(layout, Layout::of(&wall));
        assert_eq!(plates, plates::split(&wall, &layout));
        let plan = Plan::of(&wall);
        assert_eq!(
            plan.parts(&wall),
            solid::parts(&wall, &layout, plates.as_ref().unwrap())
        );
    }

    #[test]
    fn a_bed_too_small_gives_no_plates() {
        for fill in [Fill::Honeycomb, Fill::Voronoi] {
            let mut wall = wall(fill);
            wall.bed.width = 15.0;
            wall.bed.depth = 15.0;
            let plan = Plan::of(&wall);
            assert_eq!(plan.plate_count(), None);
            assert!(plan.pieces(&wall).is_empty() && plan.parts(&wall).is_empty());
        }
    }
}
