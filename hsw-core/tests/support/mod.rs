//! Measuring a mesh by cutting it with a horizontal plane.

use hsw_core::stl::{self, Triangle};
use std::collections::HashMap;

pub fn fixture(name: &str) -> Vec<Triangle> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    stl::parse(&bytes).unwrap_or_else(|e| panic!("{path}: {e}"))
}

pub type P = [f64; 2];
pub type Segment = [P; 2];

/// Lowest and highest z of the mesh.
pub fn z_range(mesh: &[Triangle]) -> (f64, f64) {
    let zs = || mesh.iter().flatten().map(|v| f64::from(v[2]));
    (zs().fold(f64::MAX, f64::min), zs().fold(f64::MIN, f64::max))
}

/// The outline of the mesh at height `z`, as unordered segments.
///
/// `z` must not be the height of any vertex. A point where the plane crosses
/// a mesh edge is computed from that edge's two ends in a fixed order, so both
/// triangles sharing the edge produce the identical point.
pub fn slice(mesh: &[Triangle], z: f64) -> Vec<Segment> {
    let mut segments = Vec::new();
    for triangle in mesh {
        let mut points = Vec::with_capacity(2);
        for k in 0..3 {
            let (mut a, mut b) = (triangle[k], triangle[(k + 1) % 3]);
            let (za, zb) = (f64::from(a[2]), f64::from(b[2]));
            assert!(
                za != z && zb != z,
                "slice height {z} passes through a vertex"
            );
            if (za < z) == (zb < z) {
                continue;
            }
            if a.map(f32::to_bits) > b.map(f32::to_bits) {
                std::mem::swap(&mut a, &mut b);
            }
            let (a, b) = (a.map(f64::from), b.map(f64::from));
            let t = (z - a[2]) / (b[2] - a[2]);
            points.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        }
        if let [p, q] = points[..] {
            segments.push([p, q]);
        }
    }
    segments
}

/// Groups segments into connected outlines (exact shared endpoints).
pub fn outlines(segments: &[Segment]) -> Vec<Vec<Segment>> {
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut parent: Vec<usize> = (0..segments.len()).collect();
    let mut seen: HashMap<[u64; 2], usize> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        for point in segment {
            let key = point.map(f64::to_bits);
            if let Some(&other) = seen.get(&key) {
                let (a, b) = (find(&mut parent, index), find(&mut parent, other));
                parent[a] = b;
            } else {
                seen.insert(key, index);
            }
        }
    }
    let mut groups: HashMap<usize, Vec<Segment>> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        groups
            .entry(find(&mut parent, index))
            .or_default()
            .push(*segment);
    }
    groups.into_values().collect()
}

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: P,
    pub max: P,
}

impl Bounds {
    pub fn of(segments: &[Segment]) -> Bounds {
        let mut b = Bounds {
            min: [f64::MAX; 2],
            max: [f64::MIN; 2],
        };
        for point in segments.iter().flatten() {
            for (axis, &value) in point.iter().enumerate() {
                b.min[axis] = b.min[axis].min(value);
                b.max[axis] = b.max[axis].max(value);
            }
        }
        b
    }
    pub fn size(&self) -> P {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }
    pub fn centre(&self) -> P {
        [
            (self.min[0] + self.max[0]) / 2.0,
            (self.min[1] + self.max[1]) / 2.0,
        ]
    }
}

/// The narrowest width of an outline: the smallest extent measured square to
/// any of its own segments. For a hexagon that is its width across flats, at
/// whatever angle the hexagon was drawn.
pub fn narrowest_width(segments: &[Segment]) -> f64 {
    let mut narrowest = f64::MAX;
    for [a, b] in segments {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if length < 1e-6 {
            continue;
        }
        let normal = [-dy / length, dx / length];
        let along = |p: &P| p[0] * normal[0] + p[1] * normal[1];
        let all = || segments.iter().flatten().map(along);
        let width = all().fold(f64::MIN, f64::max) - all().fold(f64::MAX, f64::min);
        narrowest = narrowest.min(width);
    }
    narrowest
}

/// Sorted distinct values, merging those closer than `tolerance`.
pub fn distinct(mut values: Vec<f64>, tolerance: f64) -> Vec<f64> {
    values.sort_by(f64::total_cmp);
    let mut out: Vec<f64> = Vec::new();
    for value in values {
        if out.last().is_none_or(|last| value - last > tolerance) {
            out.push(value);
        }
    }
    out
}
