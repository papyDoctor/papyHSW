//! Binary STL, as bytes in and triangles out.

/// One triangle, three vertices of `[x, y, z]`.
pub type Triangle = [[f32; 3]; 3];

#[derive(Debug, PartialEq, Eq)]
pub enum StlError {
    /// Shorter than the 84-byte header.
    TooShort,
    /// The declared triangle count does not match the length of the data.
    /// This is also what an ASCII STL looks like, which is not supported.
    LengthMismatch { declared: u32, bytes: usize },
}

impl std::fmt::Display for StlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StlError::TooShort => write!(f, "not a binary STL: shorter than its header"),
            StlError::LengthMismatch { declared, bytes } => write!(
                f,
                "not a binary STL: header declares {declared} triangles but the file is {bytes} bytes"
            ),
        }
    }
}

impl std::error::Error for StlError {}

const HEADER: usize = 80;
const RECORD: usize = 50;

pub fn parse(bytes: &[u8]) -> Result<Vec<Triangle>, StlError> {
    if bytes.len() < HEADER + 4 {
        return Err(StlError::TooShort);
    }
    let declared = u32::from_le_bytes(bytes[HEADER..HEADER + 4].try_into().unwrap());
    let body = &bytes[HEADER + 4..];
    if body.len() as u64 != u64::from(declared) * RECORD as u64 {
        return Err(StlError::LengthMismatch {
            declared,
            bytes: bytes.len(),
        });
    }
    let float = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
    Ok(body
        .chunks_exact(RECORD)
        .map(|record| {
            // 12 bytes of normal (ignored: winding is the truth), then 3 vertices.
            std::array::from_fn(|v| {
                std::array::from_fn(|axis| {
                    let at = 12 + v * 12 + axis * 4;
                    float(&record[at..at + 4])
                })
            })
        })
        .collect())
}

/// A mesh as a binary STL. Coordinates are rounded to `f32`, as the format
/// requires; each facet carries its normal.
pub fn write(mesh: &crate::mesh::Mesh) -> Vec<u8> {
    let mut bytes = vec![0u8; HEADER];
    bytes.extend((mesh.triangles.len() as u32).to_le_bytes());
    for &triangle in &mesh.triangles {
        let [a, b, c] = mesh.corners(triangle);
        let (u, v): ([f64; 3], [f64; 3]) = (
            std::array::from_fn(|axis| b[axis] - a[axis]),
            std::array::from_fn(|axis| c[axis] - a[axis]),
        );
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let length = normal.iter().map(|n| n * n).sum::<f64>().sqrt();
        let normal = normal.map(|n| if length > 0.0 { n / length } else { 0.0 });
        for value in [normal, a, b, c].into_iter().flatten() {
            bytes.extend((value as f32).to_le_bytes());
        }
        bytes.extend([0u8, 0]);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_triangle() -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER];
        bytes.extend(1u32.to_le_bytes());
        for value in [
            0.0f32, 0.0, 1.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0,
        ] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0u8, 0]);
        bytes
    }

    #[test]
    fn reads_vertices_in_order() {
        let triangles = parse(&one_triangle()).unwrap();
        assert_eq!(
            triangles,
            vec![[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]]
        );
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        assert_eq!(parse(b"solid"), Err(StlError::TooShort));
        let mut truncated = one_triangle();
        truncated.pop();
        assert!(matches!(
            parse(&truncated),
            Err(StlError::LengthMismatch { declared: 1, .. })
        ));
    }

    #[test]
    fn what_is_written_reads_back() {
        let mesh = crate::mesh::Mesh {
            vertices: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.5]],
            triangles: vec![[0, 1, 2], [2, 1, 0]],
        };
        let bytes = write(&mesh);
        assert_eq!(bytes.len(), HEADER + 4 + 2 * RECORD);
        let triangles = parse(&bytes).unwrap();
        assert_eq!(
            triangles[0],
            [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.5]]
        );
        assert_eq!(
            triangles[1],
            [[0.0, 3.0, 0.5], [2.0, 0.0, 0.0], [0.0, 0.0, 0.0]]
        );
        // The first facet's normal: unit length, and square to the x axis.
        let float = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let normal = [float(84), float(88), float(92)];
        assert_eq!(normal[0], 0.0);
        assert!((normal.iter().map(|n| n * n).sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(normal[2] > 0.0);
    }
}
