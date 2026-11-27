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
}
