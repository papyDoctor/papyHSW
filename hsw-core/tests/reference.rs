//! `dims` and `hex` held against the original designer's meshes.
//!
//! Nothing here trusts a written dimension: each test cuts a published STL
//! with a plane and measures what it finds. Two plates are used, one drawn
//! flat-top and one drawn turned a quarter, plus the plain clip-in insert.

mod support;

use hsw_core::Point;
use hsw_core::dims::{BORE_PROFILE, COLUMN_STEP, PITCH, PLATE_THICKNESS, bore_across_flats};
use hsw_core::hex::Cell;
use hsw_core::stl::Triangle;
use std::collections::HashSet;
use support::*;

/// (file, columns, rows) of each reference plate.
const PLATES: [(&str, usize, usize); 2] = [
    ("wall-honeycomb-part.stl", 8, 7),
    ("375x389-fixed.stl", 18, 16),
];

/// Coordinates are f32 in the files; at 390 mm that is 3e-5 mm of grain.
const TOLERANCE: f64 = 2e-4;

/// The outlines of the bores at `height` above the plate's printed face.
fn bores(mesh: &[Triangle], height: f64) -> Vec<Vec<Segment>> {
    let floor = z_range(mesh).0;
    let mut all = outlines(&slice(mesh, floor + height));
    // The one outline that is not a bore is the plate's own edge.
    all.retain(|outline| Bounds::of(outline).size()[0] < 2.0 * PITCH);
    all
}

/// The plates are printed room face down, so heights in the file run the
/// other way from `dims`, which counts from the wall.
fn from_wall(height_in_file: f64) -> f64 {
    PLATE_THICKNESS - height_in_file
}

#[test]
fn plates_are_as_thick_as_dims_says() {
    for (name, ..) in PLATES {
        let (low, high) = z_range(&fixture(name));
        assert!((high - low - PLATE_THICKNESS).abs() < 1e-6, "{name}");
    }
}

#[test]
fn bore_steps_sit_at_the_profile_breakpoints() {
    let mut expected: Vec<f64> = BORE_PROFILE.iter().map(|&(z, _)| from_wall(z)).collect();
    expected.reverse();
    for (name, ..) in PLATES {
        let mesh = fixture(name);
        let floor = z_range(&mesh).0;
        let heights = distinct(
            mesh.iter()
                .flatten()
                .map(|v| f64::from(v[2]) - floor)
                .collect(),
            1e-6,
        );
        assert_eq!(heights.len(), expected.len(), "{name}: {heights:?}");
        for (measured, expected) in heights.iter().zip(&expected) {
            assert!((measured - expected).abs() < 1e-6, "{name}: {heights:?}");
        }
    }
}

#[test]
fn every_bore_follows_the_profile_at_every_height() {
    for (name, columns, rows) in PLATES {
        let mesh = fixture(name);
        // 0.0137 is an arbitrary phase that keeps the plane off every vertex.
        for step in 0..80 {
            let height = 0.0137 + 0.1 * f64::from(step);
            let expected = bore_across_flats(from_wall(height));
            let bores = bores(&mesh, height);
            assert_eq!(bores.len(), columns * rows, "{name} at {height}");
            for bore in &bores {
                let across_flats = narrowest_width(bore);
                assert!(
                    (across_flats - expected).abs() < TOLERANCE,
                    "{name} at {height}: measured {across_flats}, profile says {expected}"
                );
                // A regular hexagon: corner to corner is 2/sqrt(3) of flat to flat.
                let size = Bounds::of(bore).size();
                let across_corners = size[0].max(size[1]);
                assert!(
                    (across_corners - across_flats * 2.0 / 3f64.sqrt()).abs() < TOLERANCE,
                    "{name} at {height}: not a regular hexagon"
                );
            }
        }
    }
}

/// Bore centres in the wall frame, whichever way the file was drawn.
fn centres(mesh: &[Triangle]) -> (Vec<Point>, f64, f64) {
    let centres: Vec<P> = bores(mesh, 2.8)
        .iter()
        .map(|b| Bounds::of(b).centre())
        .collect();
    let step_along = |axis: usize| {
        let lines = distinct(centres.iter().map(|c| c[axis]).collect(), 1e-2);
        (lines[lines.len() - 1] - lines[0]) / (lines.len() - 1) as f64
    };
    // Lines of centres are a column step apart one way and half a pitch apart
    // the other. The wider spacing tells which file axis the columns run along.
    let (x, y) = (step_along(0), step_along(1));
    let drawn_flat_top = x > y;
    let wall = centres
        .iter()
        .map(|&[x, y]| {
            if drawn_flat_top {
                Point::new(x, y)
            } else {
                Point::new(y, -x)
            }
        })
        .collect();
    (wall, x.max(y), x.min(y))
}

#[test]
fn lattice_steps_are_the_typed_constants() {
    let closed_form = PITCH * 3f64.sqrt() / 2.0;
    for (name, ..) in PLATES {
        let (_, column_step, half_pitch) = centres(&fixture(name));
        assert!(
            (half_pitch * 2.0 - PITCH).abs() < 1e-5,
            "{name}: pitch {}",
            half_pitch * 2.0
        );
        assert!(
            (column_step - COLUMN_STEP).abs() < 5e-5,
            "{name}: column step {column_step}"
        );
        // The measurement is fine enough to rule the exact hexagon out.
        assert!(
            (column_step - closed_form).abs() > 1.5e-4,
            "{name}: column step {column_step}"
        );
    }
}

#[test]
fn every_bore_is_centred_on_a_cell() {
    for (name, columns, rows) in PLATES {
        let (centres, ..) = centres(&fixture(name));
        let origin = centres[0];
        let mut cells = HashSet::new();
        for centre in &centres {
            let relative = Point::new(centre.x - origin.x, centre.y - origin.y);
            let cell = Cell::at(relative);
            let off = cell.centre().distance(relative);
            // Looser than TOLERANCE: the smaller plate drifts 0.0002 mm from the
            // lattice across its eight columns, which is in the file, not in f32.
            assert!(off < 5e-4, "{name}: bore {off} mm off {cell:?}");
            cells.insert(cell);
        }
        assert_eq!(cells.len(), columns * rows, "{name}");
        let qs: HashSet<i32> = cells.iter().map(|c| c.q).collect();
        assert_eq!(qs.len(), columns, "{name}");
    }
}

/// Which face goes against the wall is decided by the insert, not the plate.
///
/// The insert's flange is wider than any part of the bore, so it stops on the
/// room face and the rest reaches a known depth into the plate. Its barbs are
/// wider than the throat. Entering through the flare they come to rest exactly
/// where the bore opens out behind the throat; entering through the mouth they
/// would have to sit inside the throat, which they cannot.
#[test]
fn the_insert_enters_through_the_flare() {
    const FLANGE_THICKNESS: f64 = 2.5;
    let insert = fixture("insert-empty.stl");
    let (low, high) = z_range(&insert);
    assert_eq!(low, 0.0);
    let reach = high - FLANGE_THICKNESS;
    assert!(reach < PLATE_THICKNESS, "the insert would touch the wall");

    let width_at = |z: f64| narrowest_width(&slice(&insert, z));
    let widest_bore = BORE_PROFILE.iter().map(|p| p.1).fold(0.0, f64::max);
    assert!(
        width_at(1.2513) > widest_bore,
        "the flange must not enter the bore"
    );

    let mut barbs_wider_than_throat = false;
    let mut jams_if_reversed = false;
    let mut tightest = f64::MAX;
    for step in 0..(reach / 0.05) as u32 {
        let depth = 0.0263 + 0.05 * f64::from(step); // below the room face
        let width = width_at(FLANGE_THICKNESS + depth);
        // As modelled: room face at z = PLATE_THICKNESS.
        tightest = tightest.min(bore_across_flats(PLATE_THICKNESS - depth) - width);
        // Turned over: room face at z = 0.
        jams_if_reversed |= width > bore_across_flats(depth) + 0.5;
        barbs_wider_than_throat |= width > 20.5;
    }
    assert!(
        barbs_wider_than_throat,
        "no barbs found: is this the right insert?"
    );
    assert!(
        tightest > 0.0,
        "the insert does not fit the modelled bore ({tightest})"
    );
    assert!(
        tightest < 0.1,
        "the barbs should come to rest just behind the throat ({tightest})"
    );
    assert!(
        jams_if_reversed,
        "the insert fits either way: orientation not proven"
    );
}

/// The volume a mesh encloses.
fn volume(mesh: &[Triangle]) -> f64 {
    let six_times: f64 = mesh
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|v| v.map(f64::from));
            a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    six_times.abs() / 6.0
}

#[test]
fn a_generated_plate_is_the_designer_s_plate() {
    use hsw_core::layout::{Kind, Layout, Placed};
    use hsw_core::plates::split;
    use hsw_core::solid::plate_mesh;
    use hsw_core::wall::{Wall, rectangle};

    // The same block of whole cells as each original plate, on a wall far
    // larger than it, so that nothing is cut.
    let ground = Wall::new(
        rectangle(Point::new(-1000.0, -1000.0), 3000.0, 3000.0),
        vec![],
    );
    for (name, columns, rows) in PLATES {
        let original = fixture(name);
        let mut cells = Vec::new();
        for q in 0..columns as i32 {
            for row in 0..rows as i32 {
                let cell = Cell::new(q, row - q.div_euclid(2));
                cells.push(Placed {
                    cell,
                    kind: Kind::Whole,
                    covered: 1.0,
                });
            }
        }
        cells.sort_by_key(|placed| placed.cell);
        let layout = Layout {
            origin: Point::new(0.0, 0.0),
            cells,
        };
        let mut wall = ground.clone();
        wall.bed.width = 1000.0;
        wall.bed.depth = 1000.0;
        let plates = split(&wall, &layout).unwrap();
        assert_eq!(plates.plates.len(), 1, "{name}");
        let ours = plate_mesh(&wall, &layout, &plates.plates[0]);
        assert!(ours.is_closed(), "{name}");

        // Same material, to five parts in a hundred thousand. What is left
        // is the original's edge: drawn with regular hexagons, which are
        // 0.0003 mm wider than the tiles of a lattice squashed to 20.438.
        let (theirs, built) = (volume(&original), ours.volume());
        assert!(
            (built - theirs).abs() < 5e-5 * theirs,
            "{name}: {built} / {theirs}"
        );

        // Same size. The larger original is drawn turned a quarter.
        let (low, high) = ours.bounds().unwrap();
        let mut size = [high[0] - low[0], high[1] - low[1]];
        let xs = || original.iter().flatten().map(|v| f64::from(v[0]));
        let ys = || original.iter().flatten().map(|v| f64::from(v[1]));
        let span = |values: &dyn Fn() -> Box<dyn Iterator<Item = f64>>| {
            values().fold(f64::MIN, f64::max) - values().fold(f64::MAX, f64::min)
        };
        let mut their_size = [
            span(&|| Box::new(xs()) as Box<dyn Iterator<Item = f64>>),
            span(&|| Box::new(ys()) as Box<dyn Iterator<Item = f64>>),
        ];
        size.sort_by(f64::total_cmp);
        their_size.sort_by(f64::total_cmp);
        for axis in 0..2 {
            assert!(
                (size[axis] - their_size[axis]).abs() < 1e-3,
                "{name}: {size:?} / {their_size:?}"
            );
        }
    }
}
