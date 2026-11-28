//! A plate as a solid: the mesh that gets printed.
//!
//! A plate is its footprint (its tiles, as far as the wall goes) raised to
//! the plate's thickness, with one opening through it per cell:
//!
//! - a whole cell gets the standard stepped bore, so that it takes the
//!   standard inserts;
//! - a cell the wall cuts cannot take an insert whatever is done, so it gets
//!   a plain straight opening instead: the outline a whole cell shows from
//!   the room, cut back to leave a wall of [`EDGE_WALL`] along the edge of
//!   the wall.
//!
//! Every opening is strictly inside its own tile and inside the wall, so no
//! opening meets another or the edge of the plate. The solid is therefore
//! the footprint's two faces, its sides, and one separate tube per opening,
//! and it is watertight by construction: the faces are triangulated on the
//! very vertices the sides and the tubes stand on.

use crate::Point;
use crate::dims::{BORE_PROFILE, PITCH, PLATE_THICKNESS, bore_across_flats};
use crate::hex::regular_hexagon;
use crate::layout::{Kind, Layout};
use crate::mesh::Mesh;
use crate::plates::{Plate, Plates, SMALLEST_PLATE};
use crate::polygon;
use crate::wall::Wall;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;

/// The wall left between the opening of a cut cell and the edge of the wall:
/// as thick as the wall between two cells at their mouths.
pub const EDGE_WALL: f64 = PITCH - BORE_PROFILE[0].1;
/// A cut cell whose opening would be smaller than this, in mm², is left
/// solid: it would be a slit.
const SMALLEST_OPENING: f64 = 10.0;

/// A piece of footprint: a boundary running counter-clockwise, and holes in
/// it running clockwise. Either way the material is on the left.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub outer: Vec<Point>,
    pub holes: Vec<Vec<Point>>,
}

impl Shape {
    pub fn area(&self) -> f64 {
        polygon::signed_area(&self.outer)
            + self
                .holes
                .iter()
                .map(|h| polygon::signed_area(h))
                .sum::<f64>()
    }

    /// Its rings as the overlay takes them.
    pub(crate) fn contours(&self) -> impl Iterator<Item = Vec<[f64; 2]>> + '_ {
        std::iter::once(&self.outer)
            .chain(&self.holes)
            .map(|ring| ring.iter().map(|p| [p.x, p.y]).collect())
    }
}

/// What an overlay returns, as shapes wound the way the rest expects, less
/// those smaller than `smallest`.
pub(crate) fn shapes(overlaid: Vec<Vec<Vec<[f64; 2]>>>, smallest: f64) -> Vec<Shape> {
    overlaid
        .into_iter()
        .filter_map(|contours| {
            let mut rings = contours
                .into_iter()
                .map(|ring| ring.into_iter().map(Point::from).collect::<Vec<Point>>());
            let mut outer = rings.next()?;
            if polygon::signed_area(&outer) < 0.0 {
                outer.reverse();
            }
            let shape = Shape {
                outer,
                holes: rings.map(clockwise).collect(),
            };
            (shape.area() >= smallest).then_some(shape)
        })
        .collect()
}

/// A shape cut into triangles, to paint it flat.
pub fn triangles(shape: &Shape) -> Vec<[Point; 3]> {
    let rings = || std::iter::once(&shape.outer).chain(&shape.holes);
    let points: Vec<Point> = rings().flatten().copied().collect();
    let flat: Vec<f64> = points.iter().flat_map(|p| [p.x, p.y]).collect();
    let mut hole_starts = Vec::new();
    let mut count = 0;
    for ring in rings() {
        if count > 0 {
            hole_starts.push(count);
        }
        count += ring.len();
    }
    earcutr::earcut(&flat, &hole_starts, 2)
        .unwrap_or_default()
        .chunks_exact(3)
        .map(|t| [points[t[0]], points[t[1]], points[t[2]]])
        .collect()
}

/// Flat shapes raised to `thickness`: a closed surface for each.
pub(crate) fn extruded(shapes: &[Shape], thickness: f64) -> Mesh {
    let mut builder = Builder {
        mesh: Mesh::default(),
        thickness,
    };
    for shape in shapes {
        builder.shape(shape, &[]);
    }
    builder.mesh.close_flat_cracks();
    builder.mesh
}

/// An opening through the plate: its outline at each of a series of heights,
/// from the wall face to the room face. Clockwise, so that the material is on
/// the left here too.
struct Opening {
    levels: Vec<(f64, Vec<Point>)>,
}

/// The rings of `wall` turned so that the wall's material is on their left.
pub(crate) fn material_on_left(wall: &Wall) -> Vec<Vec<Point>> {
    wall.traced()
        .into_iter()
        .enumerate()
        .map(|(index, mut ring)| {
            let is_outline = index == 0;
            if (polygon::signed_area(&ring) > 0.0) != is_outline {
                ring.reverse();
            }
            ring
        })
        .collect()
}

fn clockwise(mut ring: Vec<Point>) -> Vec<Point> {
    if polygon::signed_area(&ring) > 0.0 {
        ring.reverse();
    }
    ring
}

/// The plate's tiles as far as the wall goes.
fn footprint(layout: &Layout, plate: &Plate, wall_rings: &[Vec<Point>]) -> Vec<Shape> {
    let pair = |p: Point| [p.x, p.y];
    let tiles: Vec<Vec<[f64; 2]>> = plate
        .cells
        .iter()
        .map(|placed| layout.tile(placed.cell).map(pair).to_vec())
        .collect();
    let wall: Vec<Vec<[f64; 2]>> = wall_rings
        .iter()
        .map(|ring| ring.iter().copied().map(pair).collect())
        .collect();
    let tile_area = polygon::signed_area(&layout.tile(plate.cells[0].cell));
    // The overlay rounds to a grid as fine as the extent of what it is given
    // allows, so a plate the wall does not cut is not shown the wall.
    let is_cut = plate.cells.iter().any(|placed| placed.kind == Kind::Cut);
    let (wall, rule) = if is_cut {
        (wall, OverlayRule::Intersect)
    } else {
        (Vec::new(), OverlayRule::Subject)
    };
    // The same rule as for plates, for a piece only the true geometry shows
    // to be separate.
    shapes(
        tiles.overlay(&wall, rule, FillRule::NonZero),
        SMALLEST_PLATE * tile_area,
    )
}

/// The opening of a cell the wall cuts, or `None` if it would be a slit.
///
/// Each edge of the wall that comes near takes away everything within
/// [`EDGE_WALL`] of its whole line. Round a corner that points into the wall
/// that removes a little more than needed, never less: the opening always
/// keeps its distance from the edge.
fn cut_opening(centre: Point, wall_rings: &[Vec<Point>]) -> Option<Opening> {
    let across = bore_across_flats(PLATE_THICKNESS);
    let mut outline = regular_hexagon(centre, across).to_vec();
    let reach = across / 3f64.sqrt() + EDGE_WALL;
    for ring in wall_rings {
        for (a, b) in polygon::edges(ring) {
            if a != b && polygon::distance_to_segment(centre, a, b) <= reach {
                outline = polygon::keep_left_of(&outline, a, b, EDGE_WALL);
                if outline.len() < 3 {
                    return None;
                }
            }
        }
    }
    outline.dedup_by(|a, b| a.distance(*b) < 1e-9);
    if outline.len() > 1 && outline[0].distance(outline[outline.len() - 1]) < 1e-9 {
        outline.pop();
    }
    if outline.len() < 3 || polygon::signed_area(&outline) < SMALLEST_OPENING {
        return None;
    }
    let outline = clockwise(outline);
    Some(Opening {
        levels: vec![(0.0, outline.clone()), (PLATE_THICKNESS, outline)],
    })
}

/// The standard bore.
fn bore(centre: Point) -> Opening {
    let levels = BORE_PROFILE
        .iter()
        .map(|&(z, across)| (z, clockwise(regular_hexagon(centre, across).to_vec())))
        .collect();
    Opening { levels }
}

struct Builder {
    mesh: Mesh,
    /// How far the footprint is raised.
    thickness: f64,
}

impl Builder {
    /// Adds the points of a ring at height `z` and returns their indices.
    fn ring(&mut self, points: &[Point], z: f64) -> Vec<u32> {
        let first = self.mesh.vertices.len() as u32;
        self.mesh
            .vertices
            .extend(points.iter().map(|p| [p.x, p.y, z]));
        (first..first + points.len() as u32).collect()
    }

    /// A band of surface between a ring and the same ring higher up, facing
    /// away from the material on the rings' left.
    fn band(&mut self, lower: &[u32], upper: &[u32]) {
        let n = lower.len();
        for i in 0..n {
            let j = (i + 1) % n;
            self.mesh.triangles.push([lower[i], lower[j], upper[j]]);
            self.mesh.triangles.push([lower[i], upper[j], upper[i]]);
        }
    }

    /// A flat face bounded by `rings`, the first being its outside and the
    /// rest holes in it, facing up or down.
    fn face(&mut self, rings: &[Vec<u32>], up: bool) {
        let mut indices = Vec::new();
        let mut hole_starts = Vec::new();
        for ring in rings {
            if !indices.is_empty() {
                hole_starts.push(indices.len());
            }
            indices.extend_from_slice(ring);
        }
        let flat: Vec<f64> = indices
            .iter()
            .flat_map(|&index| {
                let [x, y, _] = self.mesh.vertices[index as usize];
                [x, y]
            })
            .collect();
        let triangles = earcutr::earcut(&flat, &hole_starts, 2).unwrap_or_default();
        // The triangulation winds all its triangles the same way, including
        // the flat ones it makes of three points in a line, which have no
        // way of their own. So judge the way of the whole, not of each.
        let doubled_area: f64 = triangles
            .chunks_exact(3)
            .map(|t| {
                let [p, q, r] = [t[0], t[1], t[2]].map(|i| [flat[2 * i], flat[2 * i + 1]]);
                (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
            })
            .sum();
        // Seen from above, a face that looks up runs counter-clockwise.
        let keep = (doubled_area > 0.0) == up;
        for t in triangles.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| indices[i]);
            self.mesh
                .triangles
                .push(if keep { [a, b, c] } else { [a, c, b] });
        }
    }

    fn shape(&mut self, shape: &Shape, openings: &[&Opening]) {
        let mut bottom: Vec<Vec<u32>> = Vec::new();
        let mut top: Vec<Vec<u32>> = Vec::new();
        for ring in std::iter::once(&shape.outer).chain(&shape.holes) {
            let (low, high) = (self.ring(ring, 0.0), self.ring(ring, self.thickness));
            self.band(&low, &high);
            bottom.push(low);
            top.push(high);
        }
        for opening in openings {
            let rings: Vec<Vec<u32>> = opening
                .levels
                .iter()
                .map(|(z, outline)| self.ring(outline, *z))
                .collect();
            for pair in rings.windows(2) {
                self.band(&pair[0], &pair[1]);
            }
            bottom.push(rings[0].clone());
            top.push(rings[rings.len() - 1].clone());
        }
        self.face(&bottom, false);
        self.face(&top, true);
    }
}

/// The solid of one plate, where it is on the wall: z = 0 against the wall,
/// z = [`PLATE_THICKNESS`] toward the room.
///
/// Normally one closed surface. A plate the wall turns out to cut into
/// separate pieces gives one closed surface per piece.
pub fn plate_mesh(wall: &Wall, layout: &Layout, plate: &Plate) -> Mesh {
    let wall_rings = material_on_left(wall);
    let shapes = footprint(layout, plate, &wall_rings);
    let openings: Vec<(Point, Opening)> = plate
        .cells
        .iter()
        .filter_map(|placed| {
            let centre = layout.centre(placed.cell);
            let opening = match placed.kind {
                Kind::Whole => Some(bore(centre)),
                Kind::Cut => cut_opening(centre, &wall_rings),
            }?;
            // Any point of the opening tells which piece it is in.
            Some((opening.levels[0].1[0], opening))
        })
        .collect();
    let mut builder = Builder {
        mesh: Mesh::default(),
        thickness: PLATE_THICKNESS,
    };
    for shape in &shapes {
        // An opening on a scrap too small to keep goes with the scrap.
        let inside: Vec<&Opening> = openings
            .iter()
            .filter(|(at, _)| polygon::contains(&shape.outer, *at))
            .map(|(_, opening)| opening)
            .collect();
        builder.shape(shape, &inside);
    }
    // A corner of an opening is level with the middle of its cell, and so
    // are the flat edges of the tiles in the next column: three points in a
    // line, which the triangulation of a face answers with a crack.
    builder.mesh.close_flat_cracks();
    builder.mesh
}

/// The outline of a plate on the wall: every ring of its footprint, the
/// outside of each piece and any hole in it. Drawn together with the
/// even-odd rule they fill the plate.
pub fn plate_outline(wall: &Wall, layout: &Layout, plate: &Plate) -> Vec<Vec<Point>> {
    footprint(layout, plate, &material_on_left(wall))
        .into_iter()
        .flat_map(|shape| std::iter::once(shape.outer).chain(shape.holes))
        .collect()
}

/// A plate ready to print.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// `plate-001` and so on, numbered as the plates are.
    pub name: String,
    /// Lying on the bed, room face down as the original plates are printed,
    /// with its box starting at the origin.
    pub mesh: Mesh,
}

/// Every plate of a wall, ready to print.
pub fn parts(wall: &Wall, layout: &Layout, plates: &Plates) -> Vec<Part> {
    plates
        .plates
        .iter()
        .enumerate()
        .map(|(index, plate)| Part {
            name: format!("plate-{:03}", index + 1),
            mesh: plate_mesh(wall, layout, plate).laid_on_bed(plates.block.turned),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dims::COLUMN_STEP;
    use crate::hex::Cell;
    use crate::layout::Placed;
    use crate::plates::split;
    use crate::wall::rectangle;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    const TILE_AREA: f64 = COLUMN_STEP * PITCH;

    fn hexagon_area(across: f64) -> f64 {
        3f64.sqrt() / 2.0 * across * across
    }

    /// The volume of one standard bore: a stack of prisms and frustums.
    fn bore_volume() -> f64 {
        BORE_PROFILE
            .windows(2)
            .map(|pair| {
                let (low, high) = (hexagon_area(pair[0].1), hexagon_area(pair[1].1));
                (pair[1].0 - pair[0].0) / 3.0 * (low + high + (low * high).sqrt())
            })
            .sum()
    }

    /// A wall far larger than anything laid on it.
    fn open_ground() -> Wall {
        Wall::new(rectangle(p(-5000.0, -5000.0), 10000.0, 10000.0), vec![])
    }

    /// A block of whole cells, as an original plate is.
    fn block(columns: i32, rows: i32) -> Layout {
        let mut cells = Vec::new();
        for q in 0..columns {
            for row in 0..rows {
                let cell = Cell::new(q, row - q.div_euclid(2));
                cells.push(Placed {
                    cell,
                    kind: Kind::Whole,
                    covered: 1.0,
                });
            }
        }
        cells.sort_by_key(|placed| placed.cell);
        Layout {
            origin: p(0.0, 0.0),
            cells,
        }
    }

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

    #[test]
    fn a_single_cell_is_a_closed_hexagonal_ring() {
        let layout = block(1, 1);
        let plates = split(&open_ground(), &layout).unwrap();
        let mesh = plate_mesh(&open_ground(), &layout, &plates.plates[0]);
        assert!(mesh.is_closed());
        let expected = TILE_AREA * PLATE_THICKNESS - bore_volume();
        assert!(
            (mesh.volume() - expected).abs() < 1e-4,
            "{} / {expected}",
            mesh.volume()
        );
        let (low, high) = mesh.bounds().unwrap();
        assert_eq!((low[2], high[2]), (0.0, PLATE_THICKNESS));
        assert!((high[1] - low[1] - PITCH).abs() < 1e-6);
    }

    #[test]
    fn a_block_of_whole_cells_has_the_volume_of_its_cells() {
        let layout = block(8, 7);
        let plates = split(&open_ground(), &layout).unwrap();
        assert_eq!(plates.plates.len(), 1);
        let mesh = plate_mesh(&open_ground(), &layout, &plates.plates[0]);
        assert!(mesh.is_closed());
        let expected = 56.0 * (TILE_AREA * PLATE_THICKNESS - bore_volume());
        assert!(
            (mesh.volume() - expected).abs() < 1e-4,
            "{} / {expected}",
            mesh.volume()
        );
    }

    #[test]
    fn every_plate_of_a_cut_wall_is_closed() {
        let wall = attic();
        let layout = Layout::of(&wall);
        let plates = split(&wall, &layout).unwrap();
        assert!(plates.plates.len() > 10);
        for (index, plate) in plates.plates.iter().enumerate() {
            let mesh = plate_mesh(&wall, &layout, plate);
            assert!(mesh.is_closed(), "plate {}", index + 1);
            assert!(mesh.volume() > 0.0, "plate {}", index + 1);
            // Nothing sticks out of the box worked out when splitting.
            let (low, high) = mesh.bounds().unwrap();
            let slack = 1e-6;
            assert!(low[0] >= plate.bounds.min.x - slack && high[0] <= plate.bounds.max.x + slack);
            assert!(low[1] >= plate.bounds.min.y - slack && high[1] <= plate.bounds.max.y + slack);
        }
    }

    #[test]
    fn the_plates_hold_the_wall_less_its_openings_and_scraps() {
        let wall = attic();
        let layout = Layout::of(&wall);
        let plates = split(&wall, &layout).unwrap();
        let wall_rings = material_on_left(&wall);
        let mut expected = 0.0;
        for plate in &plates.plates {
            for placed in &plate.cells {
                expected += placed.covered * TILE_AREA * PLATE_THICKNESS;
                expected -= match placed.kind {
                    Kind::Whole => bore_volume(),
                    Kind::Cut => cut_opening(layout.centre(placed.cell), &wall_rings)
                        .map_or(0.0, |opening| {
                            -polygon::signed_area(&opening.levels[0].1) * PLATE_THICKNESS
                        }),
                };
            }
        }
        let built: f64 = plates
            .plates
            .iter()
            .map(|plate| plate_mesh(&wall, &layout, plate).volume())
            .sum();
        assert!(
            (built - expected).abs() < 1e-6 * expected,
            "{built} / {expected}"
        );
    }

    #[test]
    fn a_cut_opening_keeps_its_distance_from_the_wall_edge() {
        let wall = attic();
        let layout = Layout::of(&wall);
        let wall_rings = material_on_left(&wall);
        let traced = wall.traced();
        let (mut opened, mut solid) = (0, 0);
        for placed in layout.cells.iter().filter(|c| c.kind == Kind::Cut) {
            let centre = layout.centre(placed.cell);
            let Some(opening) = cut_opening(centre, &wall_rings) else {
                solid += 1;
                continue;
            };
            opened += 1;
            let outline = &opening.levels[0].1;
            assert!(-polygon::signed_area(outline) >= SMALLEST_OPENING);
            for &corner in outline {
                assert!(polygon::contains(&traced[0], corner));
                assert!(!polygon::contains(&traced[1], corner));
                for ring in &wall_rings {
                    for (a, b) in polygon::edges(ring) {
                        let gap = polygon::distance_to_segment(corner, a, b);
                        assert!(gap >= EDGE_WALL - 1e-9, "{corner:?} is {gap} from the edge");
                    }
                }
                // And it stays inside its own tile, clear of the neighbours.
                assert!(
                    corner.distance(centre)
                        <= bore_across_flats(PLATE_THICKNESS) / 3f64.sqrt() + 1e-9
                );
            }
        }
        assert!(opened > 50 && solid > 10, "{opened} opened, {solid} solid");
    }

    #[test]
    fn a_whole_cell_keeps_the_standard_bore_beside_a_cut_one() {
        // The cut cells get plain openings; the whole ones must not change.
        let wall = attic();
        let layout = Layout::of(&wall);
        let plates = split(&wall, &layout).unwrap();
        let plate = plates.plates.iter().find(|plate| {
            let kinds = |kind| plate.cells.iter().any(|c| c.kind == kind);
            kinds(Kind::Whole) && kinds(Kind::Cut)
        });
        let plate = plate.expect("a plate on the edge");
        let mesh = plate_mesh(&wall, &layout, plate);
        let whole = plate.cells.iter().find(|c| c.kind == Kind::Whole).unwrap();
        let centre = layout.centre(whole.cell);
        for &(z, across) in &BORE_PROFILE {
            let ring = mesh.vertices.iter().filter(|v| {
                v[2] == z && (p(v[0], v[1]).distance(centre) - across / 3f64.sqrt()).abs() < 1e-9
            });
            assert_eq!(ring.count(), 6, "at height {z}");
        }
    }

    #[test]
    fn parts_lie_on_the_bed_room_face_down() {
        let wall = attic();
        let layout = Layout::of(&wall);
        let plates = split(&wall, &layout).unwrap();
        let parts = parts(&wall, &layout, &plates);
        assert_eq!(parts.len(), plates.plates.len());
        assert_eq!(parts[0].name, "plate-001");
        for part in &parts {
            assert!(part.mesh.is_closed());
            let (low, high) = part.mesh.bounds().unwrap();
            assert_eq!(low, [0.0, 0.0, 0.0]);
            assert!(
                high[0] <= wall.bed.width && high[1] <= wall.bed.depth,
                "{high:?}"
            );
            assert!((high[2] - PLATE_THICKNESS).abs() < 1e-12);
        }
        // Room face down: on the bed, a whole cell's opening is the flare's
        // 20.8, and the 22.0 mouth is on top.
        let flat = parts.iter().find(|part| {
            let on_bed = part.mesh.vertices.iter().filter(|v| v[2] == 0.0).count();
            let on_top = part
                .mesh
                .vertices
                .iter()
                .filter(|v| v[2] == PLATE_THICKNESS)
                .count();
            on_bed == on_top
        });
        assert!(flat.is_some());
    }

    #[test]
    fn the_triangles_of_a_shape_cover_it_exactly() {
        let shape = Shape {
            outer: crate::ring::trace(&rectangle(p(0.0, 0.0), 10.0, 8.0)),
            holes: vec![clockwise(crate::ring::trace(&rectangle(
                p(2.0, 2.0),
                3.0,
                4.0,
            )))],
        };
        assert_eq!(shape.area(), 80.0 - 12.0);
        let covered: f64 = triangles(&shape)
            .iter()
            .map(|t| polygon::signed_area(t).abs())
            .sum();
        assert!((covered - shape.area()).abs() < 1e-9);
    }
}
