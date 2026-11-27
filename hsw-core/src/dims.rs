//! The dimensions of the Honeycomb Storage Wall standard.
//!
//! These are not design choices: they are what makes a plate accept the
//! published inserts, hooks and shelves. Every value here is re-measured from
//! the original designer's meshes by `tests/reference.rs`.

/// Centre-to-centre distance between two cells stacked in a column.
pub const PITCH: f64 = 23.6;

/// Centre-to-centre distance between adjacent columns.
///
/// Deliberately the literal 20.438 and not `PITCH * sqrt(3) / 2` (20.43820…):
/// the original plates are built on the rounded value, so the lattice is very
/// slightly squashed. The reference test tells the two apart.
pub const COLUMN_STEP: f64 = 20.438;

/// Vertical offset between one column and the next.
pub const STAGGER: f64 = PITCH / 2.0;

/// Plate thickness.
pub const PLATE_THICKNESS: f64 = 8.0;

/// The stepped hexagonal bore through every cell, as `(z, across flats)`
/// breakpoints from the wall face (z = 0) to the room face. Linear in between.
///
/// An insert enters from the room: through the short flare, through the
/// throat that retains it, and its barbs spring out where the bore widens
/// behind the throat. The wide mouth is therefore against the wall.
pub const BORE_PROFILE: [(f64, f64); 5] = [
    (0.0, 22.0), // mouth…
    (2.0, 22.0), // …2.0 deep
    (2.9, 20.0), // lead-in chamfer, 0.9 deep
    (7.5, 20.0), // throat, 4.6 deep
    (8.0, 20.8), // entry flare, 0.5 deep
];

/// Bore width across flats at height `z` above the wall face.
///
/// `z` is clamped to the plate, so the faces themselves are well defined.
pub fn bore_across_flats(z: f64) -> f64 {
    let z = z.clamp(0.0, PLATE_THICKNESS);
    for pair in BORE_PROFILE.windows(2) {
        let ((z0, w0), (z1, w1)) = (pair[0], pair[1]);
        if z <= z1 {
            return w0 + (w1 - w0) * (z - z0) / (z1 - z0);
        }
    }
    BORE_PROFILE[BORE_PROFILE.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_spans_the_plate() {
        assert_eq!(BORE_PROFILE[0].0, 0.0);
        assert_eq!(BORE_PROFILE[BORE_PROFILE.len() - 1].0, PLATE_THICKNESS);
        assert!(BORE_PROFILE.windows(2).all(|p| p[0].0 < p[1].0));
    }

    #[test]
    fn interpolates_inside_a_taper() {
        assert_eq!(bore_across_flats(1.0), 22.0);
        assert!((bore_across_flats(2.45) - 21.0).abs() < 1e-12);
        assert_eq!(bore_across_flats(5.0), 20.0);
        assert!((bore_across_flats(7.75) - 20.4).abs() < 1e-12);
        assert_eq!(bore_across_flats(-1.0), 22.0);
        assert_eq!(bore_across_flats(99.0), 20.8);
    }
}
