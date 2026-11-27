//! Rings from a DXF drawing (the text form, not the binary one).
//!
//! Read: `LWPOLYLINE`, `POLYLINE` with its `VERTEX` entities, and `LINE`.
//! Pieces that are not closed are joined end to end where their ends meet.
//! Not read: arcs, circles, splines, blocks, and the bulge that rounds a
//! polyline's edge, which is taken as straight.
//!
//! Lengths come out in millimetres, converted from the unit the file states
//! in `$INSUNITS`; a file that states none is taken to be in millimetres.

use super::ImportError;
use crate::Point;

/// Ends closer than this are the same point.
const SAME_POINT: f64 = 1e-3;

/// A run of points, and whether the file says it closes on itself.
struct Piece {
    points: Vec<Point>,
    closed: bool,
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

pub fn rings(text: &str) -> Result<Vec<Vec<Point>>, ImportError> {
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
            if entity == "LINE" {
                let [x1, y1, x2, y2] = line;
                pieces.push(Piece {
                    points: vec![Point::new(x1, y1), Point::new(x2, y2)],
                    closed: false,
                });
                line = [0.0; 4];
            }
            if (value != "VERTEX" && entity == "VERTEX") || value == "SEQEND" {
                pieces.extend(open_polyline.take());
            }
            entity = value;
            match entity {
                "LWPOLYLINE" => pieces.push(Piece {
                    points: Vec::new(),
                    closed: false,
                }),
                "POLYLINE" => {
                    open_polyline = Some(Piece {
                        points: Vec::new(),
                        closed: false,
                    })
                }
                _ => {}
            }
            continue;
        }
        let closes = |value: &str| value.parse::<i32>().is_ok_and(|flags| flags & 1 == 1);
        match (entity, code) {
            ("LWPOLYLINE", 10) => {
                let piece = pieces.last_mut().expect("pushed when the entity began");
                piece.points.push(Point::new(number(value)?, 0.0));
            }
            ("LWPOLYLINE", 20) => {
                let piece = pieces.last_mut().expect("pushed when the entity began");
                if let Some(point) = piece.points.last_mut() {
                    point.y = number(value)?;
                }
            }
            ("LWPOLYLINE", 70) => {
                pieces
                    .last_mut()
                    .expect("pushed when the entity began")
                    .closed = closes(value);
            }
            ("POLYLINE", 70) => {
                if let Some(polyline) = &mut open_polyline {
                    polyline.closed = closes(value);
                }
            }
            ("VERTEX", 10) => {
                if let Some(polyline) = &mut open_polyline {
                    polyline.points.push(Point::new(number(value)?, 0.0));
                }
            }
            ("VERTEX", 20) => {
                if let Some(point) = open_polyline.as_mut().and_then(|p| p.points.last_mut()) {
                    point.y = number(value)?;
                }
            }
            ("LINE", 10) => line[0] = number(value)?,
            ("LINE", 20) => line[1] = number(value)?,
            ("LINE", 11) => line[2] = number(value)?,
            ("LINE", 21) => line[3] = number(value)?,
            _ => {}
        }
    }
    let scaled = |piece: Piece| Piece {
        points: piece
            .points
            .iter()
            .map(|p| Point::new(p.x * scale, p.y * scale))
            .collect(),
        closed: piece.closed,
    };
    Ok(joined(pieces.into_iter().map(scaled).collect()))
}

/// Closed pieces as they are, and open ones chained end to end into rings.
/// A chain that never gets back to its start is dropped.
fn joined(pieces: Vec<Piece>) -> Vec<Vec<Point>> {
    let mut rings = Vec::new();
    let mut open: Vec<Vec<Point>> = Vec::new();
    for piece in pieces {
        if piece.points.len() < 2 {
            continue;
        }
        if piece.closed {
            rings.push(piece.points);
        } else {
            open.push(piece.points);
        }
    }
    while let Some(mut chain) = open.pop() {
        loop {
            let end = chain[chain.len() - 1];
            if chain.len() > 2 && end.distance(chain[0]) < SAME_POINT {
                rings.push(chain);
                break;
            }
            // The next piece starts, or backwards ends, where the chain ends.
            let next = open.iter().position(|piece| {
                piece[0].distance(end) < SAME_POINT
                    || piece[piece.len() - 1].distance(end) < SAME_POINT
            });
            let Some(next) = next else {
                break;
            };
            let mut piece = open.swap_remove(next);
            if piece[0].distance(end) >= SAME_POINT {
                piece.reverse();
            }
            chain.extend(piece.into_iter().skip(1));
        }
    }
    rings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::from_dxf;
    use crate::polygon;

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
        assert_eq!(polygon::signed_area(&wall.outline).abs(), 60_000.0);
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
        let circle = dxf("", "0 CIRCLE|10 0|20 0|40 5|");
        assert_eq!(from_dxf(&circle), Err(ImportError::NoShape));
    }
}
