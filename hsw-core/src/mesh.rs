//! A solid as a surface of triangles.

use std::collections::HashMap;

/// Triangles over shared vertices, wound counter-clockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    /// The three corners of a triangle.
    pub fn corners(&self, triangle: [u32; 3]) -> [[f64; 3]; 3] {
        triangle.map(|index| self.vertices[index as usize])
    }

    /// The volume enclosed. Positive when the triangles face outward.
    pub fn volume(&self) -> f64 {
        let six_times: f64 = self
            .triangles
            .iter()
            .map(|&triangle| {
                let [a, b, c] = self.corners(triangle);
                a[0] * (b[1] * c[2] - b[2] * c[1])
                    + a[1] * (b[2] * c[0] - b[0] * c[2])
                    + a[2] * (b[0] * c[1] - b[1] * c[0])
            })
            .sum();
        six_times / 6.0
    }

    /// The lowest and highest corner of the box round the mesh.
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        let first = *self.vertices.first()?;
        Some(self.vertices.iter().fold((first, first), |(low, high), v| {
            (
                std::array::from_fn(|axis| low[axis].min(v[axis])),
                std::array::from_fn(|axis| high[axis].max(v[axis])),
            )
        }))
    }

    /// Whether the surface is closed and consistently wound: every edge of
    /// every triangle is shared with exactly one other triangle, which runs
    /// along it the other way. This is what a slicer needs of a solid.
    pub fn is_closed(&self) -> bool {
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        for &[a, b, c] in &self.triangles {
            if a == b || b == c || c == a {
                return false;
            }
            for edge in [(a, b), (b, c), (c, a)] {
                *edges.entry(edge).or_default() += 1;
            }
        }
        !edges.is_empty()
            && edges
                .iter()
                .all(|(&(a, b), &count)| count == 1 && edges.get(&(b, a)) == Some(&1))
    }

    /// Closes cracks of no width.
    ///
    /// Where three or more vertices lie in a line, one surface can run
    /// straight from the first to the last while its neighbour stops at the
    /// ones between. Nothing shows, but the two do not share their edges, and
    /// the surface is not closed. This adds the flat triangles that join
    /// them. A real opening, with any area to it, is left alone.
    pub fn close_flat_cracks(&mut self) {
        let mut unmatched: HashMap<(u32, u32), i32> = HashMap::new();
        for &[a, b, c] in &self.triangles {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                *unmatched.entry((from, to)).or_default() += 1;
                *unmatched.entry((to, from)).or_default() -= 1;
            }
        }
        // Each edge lacking its opposite, by where it starts.
        let mut onward: HashMap<u32, u32> = unmatched
            .into_iter()
            .filter(|&(_, excess)| excess > 0)
            .map(|((from, to), _)| (from, to))
            .collect();
        while let Some(&start) = onward.keys().min() {
            let mut loop_ = vec![start];
            while let Some(next) = onward.remove(&loop_[loop_.len() - 1]) {
                if next == start {
                    break;
                }
                loop_.push(next);
            }
            if loop_.len() >= 3 && self.is_flat(&loop_) {
                for i in 1..loop_.len() - 1 {
                    self.triangles.push([loop_[0], loop_[i + 1], loop_[i]]);
                }
            }
        }
    }

    /// Whether the vertices all lie on one line, to within rounding.
    fn is_flat(&self, vertices: &[u32]) -> bool {
        let at = |index: u32| self.vertices[index as usize];
        let (first, mut far) = (at(vertices[0]), at(vertices[0]));
        let distance = |a: [f64; 3], b: [f64; 3]| {
            (0..3)
                .map(|axis| (a[axis] - b[axis]).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        for &index in vertices {
            if distance(first, at(index)) > distance(first, far) {
                far = at(index);
            }
        }
        let length = distance(first, far);
        vertices.iter().all(|&index| {
            let p = at(index);
            let (u, v): ([f64; 3], [f64; 3]) = (
                std::array::from_fn(|axis| far[axis] - first[axis]),
                std::array::from_fn(|axis| p[axis] - first[axis]),
            );
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let off_line = cross.iter().map(|c| c * c).sum::<f64>().sqrt();
            length > 0.0 && off_line / length < 1e-9
        })
    }

    /// The mesh as it should lie on the printer: turned over so that the face
    /// that was on top is on the bed, optionally turned a quarter flat on the
    /// bed, and moved so that its box starts at the origin.
    ///
    /// Turning over is a half turn about the x axis, not a mirror: the part
    /// stays the same part.
    pub fn laid_on_bed(&self, quarter_turn: bool) -> Mesh {
        let mut vertices: Vec<[f64; 3]> = self
            .vertices
            .iter()
            .map(|&[x, y, z]| {
                if quarter_turn {
                    [y, x, -z]
                } else {
                    [x, -y, -z]
                }
            })
            .collect();
        if let Some((low, _)) = (Mesh {
            vertices: vertices.clone(),
            triangles: Vec::new(),
        })
        .bounds()
        {
            for vertex in &mut vertices {
                for axis in 0..3 {
                    vertex[axis] -= low[axis];
                }
            }
        }
        Mesh {
            vertices,
            triangles: self.triangles.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from the origin, 2 × 3 × 4, with a mark: vertex 6 is its far
    /// top corner.
    pub fn cuboid() -> Mesh {
        let vertices = vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 3.0, 0.0],
            [0.0, 3.0, 0.0],
            [0.0, 0.0, 4.0],
            [2.0, 0.0, 4.0],
            [2.0, 3.0, 4.0],
            [0.0, 3.0, 4.0],
        ];
        let quads = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        let triangles = quads
            .iter()
            .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
            .collect();
        Mesh {
            vertices,
            triangles,
        }
    }

    #[test]
    fn a_box_is_closed_and_has_its_volume() {
        let mesh = cuboid();
        assert!(mesh.is_closed());
        assert_eq!(mesh.volume(), 24.0);
        assert_eq!(mesh.bounds(), Some(([0.0, 0.0, 0.0], [2.0, 3.0, 4.0])));
    }

    #[test]
    fn a_missing_or_flipped_triangle_is_noticed() {
        let mut open = cuboid();
        open.triangles.pop();
        assert!(!open.is_closed());
        let mut flipped = cuboid();
        flipped.triangles[0].swap(0, 1);
        assert!(!flipped.is_closed());
        let mut doubled = cuboid();
        doubled.triangles.push(doubled.triangles[0]);
        assert!(!doubled.is_closed());
        assert!(!Mesh::default().is_closed());
    }

    #[test]
    fn a_crack_of_no_width_is_closed() {
        // The box's bottom, re-cut so that it stops at a new vertex in the
        // middle of an edge that the side next to it runs straight past.
        let mut mesh = cuboid();
        mesh.vertices.push([1.0, 0.0, 0.0]);
        mesh.triangles
            .retain(|t| *t != [0, 3, 2] && *t != [0, 2, 1]);
        mesh.triangles.extend([[0, 3, 8], [3, 2, 8], [2, 1, 8]]);
        assert!(!mesh.is_closed());
        mesh.close_flat_cracks();
        assert!(mesh.is_closed());
        assert_eq!(mesh.volume(), 24.0);
        assert_eq!(mesh.triangles.len(), 12 + 1 + 1);
    }

    #[test]
    fn a_real_opening_is_not_papered_over() {
        let mut open = cuboid();
        open.triangles.truncate(10);
        let before = open.clone();
        open.close_flat_cracks();
        assert_eq!(open, before);
    }

    #[test]
    fn laying_on_the_bed_turns_over_without_mirroring() {
        for quarter_turn in [false, true] {
            let laid = cuboid().laid_on_bed(quarter_turn);
            assert!(laid.is_closed());
            assert_eq!(laid.volume(), 24.0, "a mirror would make this negative");
            let size = if quarter_turn {
                [3.0, 2.0, 4.0]
            } else {
                [2.0, 3.0, 4.0]
            };
            assert_eq!(laid.bounds(), Some(([0.0, 0.0, 0.0], size)));
            assert_eq!(laid.vertices[6][2], 0.0, "what was on top is on the bed");
        }
    }
}
