//! Rings from a DXF drawing (the text form, not the binary one).
//!
//! Read: `LWPOLYLINE`, `POLYLINE` with its `VERTEX` entities, with the bulge
//! that rounds a side into an arc; `LINE`, `ARC` and `CIRCLE`. Pieces that
//! are not closed are joined end to end where their ends meet.
//! Not read: ellipses, splines and blocks.
//!
//! Lengths come out in millimetres, converted from the unit the file states
//! in `$INSUNITS`; a file that states none is taken to be in millimetres.

use super::ImportError;
use crate::Point;
use crate::ring::Corner;

/// Ends closer than this are the same point.
const SAME_POINT: f64 = 1e-3;

/// A point of a piece, and the bulge of the side that leaves it as DXF
/// states it: the tangent of a quarter of the angle the arc turns through,
/// positive counter-clockwise.
#[derive(Clone, Copy, Default)]
struct Vertex {
    x: f64,
    y: f64,
    bulge: f64,
}

/// A run of points, and whether the file says it closes on itself.
#[derive(Default)]
struct Piece {
    vertices: Vec<Vertex>,
    closed: bool,
}

/// The numbers of an arc or a circle as they arrive.
#[derive(Clone, Copy, Default)]
struct Round {
    centre: Point,
    radius: f64,
    /// Degrees, counter-clockwise from the x axis.
    start: f64,
    end: f64,
}

impl Round {
    fn at(&self, degrees: f64, bulge: f64) -> Vertex {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Vertex {
            x: self.centre.x + self.radius * cos,
            y: self.centre.y + self.radius * sin,
            bulge,
        }
    }

    /// From the start angle counter-clockwise to the end angle.
    fn arc(&self) -> Piece {
        let turned = (self.end - self.start).rem_euclid(360.0);
        let bulge = (turned.to_radians() / 4.0).tan();
        Piece {
            vertices: vec![self.at(self.start, bulge), self.at(self.end, 0.0)],
            closed: false,
        }
    }

    /// Two half circles.
    fn circle(&self) -> Piece {
        Piece {
            vertices: vec![self.at(180.0, 1.0), self.at(0.0, 1.0)],
            closed: true,
        }
    }
}

/// The file as its pairs of a group code and a value.
fn pairs(text: &str) -> Result<Vec<(i32, &str)>, ImportError> {
    let mut lines = text.lines();
    let mut pairs = Vec::new();
    while let Some(code) = lines.next() {
        if code.trim().is_empty() {
            continue;
        }
        let code = code
            .trim()
            .parse()
            .map_err(|_| ImportError::Unreadable(format!("not a group code: {}", code.trim())))?;
        pairs.push((code, lines.next().unwrap_or("").trim()));
    }
    Ok(pairs)
}

pub fn rings(text: &str) -> Result<Vec<Vec<Corner>>, ImportError> {
    let pairs = pairs(text)?;
    if !pairs
        .iter()
        .any(|&(code, value)| code == 0 && value == "SECTION")
    {
        return Err(ImportError::Unreadable("not a DXF drawing".to_owned()));
    }
    let number = |value: &str| -> Result<f64, ImportError> {
        value
            .parse()
            .map_err(|_| ImportError::Unreadable(format!("not a number: {value}")))
    };
    let mut scale = 1.0;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut entity = "";
    let mut in_entities = false;
    // The polyline whose vertices are arriving as separate entities.
    let mut open_polyline: Option<Piece> = None;
    // The ends of the line being read.
    let mut line = [0.0; 4];
    // The arc or the circle being read.
    let mut round = Round::default();
    for (index, &(code, value)) in pairs.iter().enumerate() {
        if code == 9 && value == "$INSUNITS" {
            scale = match pairs.get(index + 1).map(|pair| pair.1) {
                Some("1") => 25.4,
                Some("2") => 304.8,
                Some("5") => 10.0,
                Some("6") => 1000.0,
                _ => 1.0,
            };
        }
        if code == 2 && index > 0 && pairs[index - 1] == (0, "SECTION") {
            in_entities = value == "ENTITIES";
        }
        if !in_entities {
            continue;
        }
        if code == 0 {
            // The entity that was being read is complete.
            match entity {
                "LINE" => {
                    let [x1, y1, x2, y2] = line;
                    let end = |x, y| Vertex { x, y, bulge: 0.0 };
                    pieces.push(Piece {
                        vertices: vec![end(x1, y1), end(x2, y2)],
                        closed: false,
                    });
                    line = [0.0; 4];
                }
                "ARC" if round.radius > 0.0 => pieces.push(round.arc()),
                "CIRCLE" if round.radius > 0.0 => pieces.push(round.circle()),
                _ => {}
            }
            round = Round::default();
            if (value != "VERTEX" && entity == "VERTEX") || value == "SEQEND" {
                pieces.extend(open_polyline.take());
            }
            entity = value;
            match entity {
                "LWPOLYLINE" => pieces.push(Piece::default()),
                "POLYLINE" => open_polyline = Some(Piece::default()),
                _ => {}
            }
            continue;
        }
        let closes = |value: &str| value.parse::<i32>().is_ok_and(|flags| flags & 1 == 1);
        // The polyline the pair belongs to, and its vertex being read.
        let polyline = match entity {
            "LWPOLYLINE" => pieces.last_mut(),
            "POLYLINE" | "VERTEX" => open_polyline.as_mut(),
            _ => None,
        };
        match (entity, code, polyline) {
            ("LWPOLYLINE" | "VERTEX", 10, Some(polyline)) => polyline.vertices.push(Vertex {
                x: number(value)?,
                ..Vertex::default()
            }),
            ("LWPOLYLINE" | "VERTEX", 20 | 42, Some(polyline)) => {
                if let Some(vertex) = polyline.vertices.last_mut() {
                    let field = if code == 20 {
                        &mut vertex.y
                    } else {
                        &mut vertex.bulge
                    };
                    *field = number(value)?;
                }
            }
            ("LWPOLYLINE" | "POLYLINE", 70, Some(polyline)) => polyline.closed = closes(value),
            ("LINE", 10, _) => line[0] = number(value)?,
            ("LINE", 20, _) => line[1] = number(value)?,
            ("LINE", 11, _) => line[2] = number(value)?,
            ("LINE", 21, _) => line[3] = number(value)?,
            ("ARC" | "CIRCLE", 10, _) => round.centre.x = number(value)?,
            ("ARC" | "CIRCLE", 20, _) => round.centre.y = number(value)?,
            ("ARC" | "CIRCLE", 40, _) => round.radius = number(value)?,
            ("ARC", 50, _) => round.start = number(value)?,
            ("ARC", 51, _) => round.end = number(value)?,
            _ => {}
        }
    }
    Ok(joined(pieces, scale))
}

/// The piece's vertices as corners, in millimetres. The last corner of an
/// open piece has no side of its own.
fn corners(piece: &Piece, scale: f64) -> Vec<Corner> {
    let count = piece.vertices.len();
    let at = |vertex: &Vertex| Point::new(vertex.x * scale, vertex.y * scale);
    (0..count)
        .map(|i| {
            let (from, to) = (&piece.vertices[i], &piece.vertices[(i + 1) % count]);
            let has_side = piece.closed || i + 1 < count;
            // The bulge is the bend as a share of half the chord.
            let bend = from.bulge * at(from).distance(at(to)) / 2.0;
            Corner {
                at: at(from),
                bend: if has_side { bend } else { 0.0 },
            }
        })
        .collect()
}

/// An open run of corners gone through the other way: every side keeps its
/// arc, which is now on its other hand.
fn reversed(piece: Vec<Corner>) -> Vec<Corner> {
    let count = piece.len();
    (0..count)
        .map(|i| Corner {
            at: piece[count - 1 - i].at,
            bend: if i + 1 < count {
                -piece[count - 2 - i].bend
            } else {
                0.0
            },
        })
        .collect()
}

/// Closed pieces as they are, and open ones chained end to end into rings.
/// A chain that never gets back to its start is dropped.
fn joined(pieces: Vec<Piece>, scale: f64) -> Vec<Vec<Corner>> {
    let mut rings = Vec::new();
    let mut open: Vec<Vec<Corner>> = Vec::new();
    for piece in pieces {
        if piece.vertices.len() < 2 {
            continue;
        }
        if piece.closed {
            rings.push(corners(&piece, scale));
        } else {
            open.push(corners(&piece, scale));
        }
    }
    while let Some(mut chain) = open.pop() {
        loop {
            let end = chain[chain.len() - 1].at;
            if chain.len() > 2 && end.distance(chain[0].at) < SAME_POINT {
                rings.push(chain);
                break;
            }
            // The next piece starts, or backwards ends, where the chain ends.
            let next = open.iter().position(|piece| {
                piece[0].at.distance(end) < SAME_POINT
                    || piece[piece.len() - 1].at.distance(end) < SAME_POINT
            });
            let Some(next) = next else {
                break;
            };
            let mut piece = open.swap_remove(next);
            if piece[0].at.distance(end) >= SAME_POINT {
                piece = reversed(piece);
            }
            // The chain's last corner and the piece's first are one corner,
            // and the side that leaves it is the piece's.
            chain.pop();
            chain.extend(piece);
        }
    }
    rings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::from_dxf;
    use crate::ring;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// A DXF file from its pairs, as `code value` separated by `|`.
    fn dxf(header: &str, entities: &str) -> String {
        let text = format!(
            "0 SECTION|2 HEADER|{header}0 ENDSEC|0 SECTION|2 ENTITIES|{entities}0 ENDSEC|0 EOF|"
        );
        text.split('|')
            .filter(|pair| !pair.is_empty())
            .map(|pair| pair.trim().replacen(' ', "\n", 1) + "\n")
            .collect()
    }

    #[test]
    fn a_closed_lwpolyline_is_a_ring() {
        let file = dxf(
            "",
            "0 LWPOLYLINE|90 5|70 1|10 0|20 0|10 4000|20 0|10 4000|20 900|10 2000|20 2400|10 0|20 900|",
        );
        let wall = from_dxf(&file).unwrap();
        assert_eq!(
            wall.outline,
            [
                p(0.0, 0.0),
                p(4000.0, 0.0),
                p(4000.0, 900.0),
                p(2000.0, 2400.0),
                p(0.0, 900.0)
            ]
        );
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn lines_drawn_in_any_order_and_direction_are_joined() {
        let file = dxf(
            "",
            "0 LINE|10 300|20 0|11 300|21 200|0 LINE|10 0|20 0|11 300|21 0|\
             0 LINE|10 0|20 200|11 300|21 200|0 LINE|10 0|20 200|11 0|21 0|",
        );
        let wall = from_dxf(&file).unwrap();
        assert_eq!(wall.outline.len(), 4);
        assert_eq!(wall.area(), 60_000.0);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn an_old_style_polyline_and_a_hole_are_read() {
        let file = dxf(
            "",
            "0 POLYLINE|70 1|0 VERTEX|10 0|20 0|0 VERTEX|10 500|20 0|0 VERTEX|10 500|20 400|0 VERTEX|10 0|20 400|0 SEQEND|\
             0 LWPOLYLINE|70 1|10 100|20 100|10 200|20 100|10 200|20 150|10 100|20 150|",
        );
        let wall = from_dxf(&file).unwrap();
        assert_eq!(
            wall.outline,
            [p(0.0, 0.0), p(500.0, 0.0), p(500.0, 400.0), p(0.0, 400.0)]
        );
        assert_eq!(wall.holes.len(), 1);
        assert_eq!(wall.holes[0][0], p(100.0, 100.0));
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn a_bulge_rounds_a_side_of_a_polyline() {
        // A 200 x 100 slot: two straight sides and a half circle at each end.
        let file = dxf(
            "",
            "0 LWPOLYLINE|70 1|10 0|20 0|10 200|20 0|42 1|10 200|20 100|10 0|20 100|42 1|",
        );
        let wall = from_dxf(&file).unwrap();
        // The left half circle reaches 50 beyond the corners: the wall is
        // moved so that its box starts at the origin.
        assert_eq!(wall.outline[0], p(50.0, 0.0));
        let bends: Vec<f64> = wall.outline.iter().map(|c| c.bend).collect();
        assert_eq!(bends, [0.0, 50.0, 0.0, 50.0]);
        let size = wall.bounds().unwrap();
        assert!((size.width() - 300.0).abs() < 1e-9 && (size.height() - 100.0).abs() < 1e-9);
        let full = 200.0 * 100.0 + std::f64::consts::PI * 50.0 * 50.0;
        assert!((wall.area() - full).abs() < 0.01 * full);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn arcs_and_lines_are_joined_whichever_way_they_run() {
        // A doorway with a round top: the arc runs counter-clockwise from
        // the right jamb to the left, the lines in no particular order.
        let file = dxf(
            "",
            "0 LINE|10 0|20 200|11 0|21 0|0 ARC|10 50|20 200|40 50|50 0|51 180|\
             0 LINE|10 0|20 0|11 100|21 0|0 LINE|10 100|20 200|11 100|21 0|",
        );
        let wall = from_dxf(&file).unwrap();
        assert_eq!(wall.outline.len(), 4);
        let bent: Vec<&Corner> = wall.outline.iter().filter(|c| c.bend != 0.0).collect();
        assert_eq!(bent.len(), 1);
        assert!((bent[0].bend.abs() - 50.0).abs() < 1e-9);
        let size = wall.bounds().unwrap();
        assert!((size.height() - 250.0).abs() < 1e-9, "{size:?}");
        let full = 100.0 * 200.0 + std::f64::consts::PI * 50.0 * 50.0 / 2.0;
        assert!((wall.area() - full).abs() < 0.01 * full);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn a_circle_is_a_round_hole() {
        let file = dxf(
            "9 $INSUNITS|70 5|",
            "0 LWPOLYLINE|70 1|10 0|20 0|10 50|20 0|10 50|20 40|10 0|20 40|\
             0 CIRCLE|10 20|20 25|40 5|",
        );
        let wall = from_dxf(&file).unwrap();
        assert_eq!(wall.holes.len(), 1);
        let (centre, diameter) = ring::as_circle(&wall.holes[0]).unwrap();
        assert!(centre.distance(p(200.0, 250.0)) < 1e-9);
        assert!((diameter - 100.0).abs() < 1e-9);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn the_stated_unit_is_converted_to_millimetres() {
        let square = "0 LWPOLYLINE|70 1|10 0|20 0|10 2|20 0|10 2|20 1|10 0|20 1|";
        let metres = from_dxf(&dxf("9 $INSUNITS|70 6|", square)).unwrap();
        assert_eq!(metres.outline[2], p(2000.0, 1000.0));
        let inches = from_dxf(&dxf("9 $INSUNITS|70 1|", square)).unwrap();
        assert_eq!(inches.outline[2], p(50.8, 25.4));
        let unstated = from_dxf(&dxf("", square)).unwrap();
        assert_eq!(unstated.outline[2], p(2.0, 1.0));
    }

    #[test]
    fn what_cannot_be_read_is_said() {
        assert!(matches!(
            from_dxf("hello\nworld\n"),
            Err(ImportError::Unreadable(_))
        ));
        assert!(matches!(
            from_dxf("0\nEOF\n"),
            Err(ImportError::Unreadable(_))
        ));
        // Three sides of a square never close.
        let open = dxf(
            "",
            "0 LWPOLYLINE|70 0|10 0|20 0|10 2|20 0|10 2|20 1|10 0|20 1|",
        );
        assert_eq!(from_dxf(&open), Err(ImportError::NoShape));
        let spline = dxf("", "0 SPLINE|10 0|20 0|10 5|20 5|");
        assert_eq!(from_dxf(&spline), Err(ImportError::NoShape));
    }
}
