//! Rings from an SVG drawing.
//!
//! Read: `polygon`, `polyline`, `rect`, `circle`, `ellipse`, and `path`,
//! with the `transform` of each shape and of the groups it is in. Arcs of a
//! circle stay arcs; Bézier curves and arcs of an ellipse are cut into short
//! straight edges, and so is any arc a transform stretches out of round.
//! Not read: text, and anything inside `defs`.
//!
//! Lengths come out in millimetres. A drawing that states its size in a real
//! unit (`width="400mm"` with a `viewBox`) is scaled by it; otherwise one
//! unit of the drawing is taken as one millimetre. SVG counts y downward,
//! so the drawing is turned the right way up.

use super::ImportError;
use crate::Point;
use crate::ring::{self, Corner};

/// Straight edges per curve.
const EDGES_PER_CURVE: usize = 16;
/// Straight edges per full turn of an ellipse.
const EDGES_PER_ELLIPSE: f64 = 72.0;

/// x' = a·x + c·y + e, y' = b·x + d·y + f: the six numbers of an SVG matrix.
type Transform = [f64; 6];

const IDENTITY: Transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `outer` applied after `inner`.
fn compose(outer: Transform, inner: Transform) -> Transform {
    let [a, b, c, d, e, f] = outer;
    let [g, h, i, j, k, l] = inner;
    [
        a * g + c * h,
        b * g + d * h,
        a * i + c * j,
        b * i + d * j,
        a * k + c * l + e,
        b * k + d * l + f,
    ]
}

fn apply(t: Transform, p: Point) -> Point {
    Point::new(
        t[0] * p.x + t[2] * p.y + t[4],
        t[1] * p.x + t[3] * p.y + t[5],
    )
}

/// A ring as `t` places it. A transform that only moves, turns, mirrors and
/// scales evenly keeps circles round, so arcs stay arcs; under any other
/// they are first cut into straight edges.
fn place(t: Transform, ring: Vec<Corner>) -> Vec<Corner> {
    let [a, b, c, d, _, _] = t;
    let (along, across) = (a * a + b * b, c * c + d * d);
    let slack = 1e-9 * along.max(across);
    let keeps_round = (along - across).abs() <= slack && (a * c + b * d).abs() <= slack;
    if !keeps_round {
        return ring::straight(ring::trace(&ring).into_iter().map(|p| apply(t, p)));
    }
    // A mirror image bulges on the other hand.
    let grown = along.sqrt().copysign(a * d - b * c);
    let placed = |corner: Corner| Corner {
        at: apply(t, corner.at),
        bend: corner.bend * grown,
    };
    ring.into_iter().map(placed).collect()
}

fn unsupported(what: &str) -> ImportError {
    ImportError::Unsupported(what.to_owned())
}

/// The numbers in a list separated by spaces or commas, where a sign or a
/// second decimal point also starts a new number, as SVG allows.
fn numbers(text: &str) -> Result<Vec<f64>, ImportError> {
    let mut numbers = Vec::new();
    let mut start = None;
    let bytes = text.as_bytes();
    let mut flush = |start: &mut Option<usize>, end: usize| -> Result<(), ImportError> {
        if let Some(from) = start.take() {
            let number = text[from..end].parse().map_err(|_| {
                ImportError::Unreadable(format!("not a number: {}", &text[from..end]))
            })?;
            numbers.push(number);
        }
        Ok(())
    };
    let mut seen_point = false;
    for (i, &byte) in bytes.iter().enumerate() {
        let after_exponent = i > 0 && matches!(bytes[i - 1], b'e' | b'E');
        let starts_new = match byte {
            b'-' | b'+' => !after_exponent,
            b'.' => seen_point,
            _ => false,
        };
        let part_of_number =
            byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'+' | b'e' | b'E');
        if !part_of_number || (starts_new && start.is_some()) {
            flush(&mut start, i)?;
            seen_point = false;
        }
        if part_of_number {
            start.get_or_insert(i);
            seen_point |= byte == b'.';
        }
    }
    flush(&mut start, text.len())?;
    Ok(numbers)
}

fn transform(text: &str) -> Result<Transform, ImportError> {
    let mut result = IDENTITY;
    for part in text.split(')') {
        let Some((name, arguments)) = part.split_once('(') else {
            continue;
        };
        let name = name.trim_matches(|c: char| c.is_whitespace() || c == ',');
        let n = numbers(arguments)?;
        let one = match (name, n.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => [a, b, c, d, e, f],
            ("translate", &[x]) => [1.0, 0.0, 0.0, 1.0, x, 0.0],
            ("translate", &[x, y]) => [1.0, 0.0, 0.0, 1.0, x, y],
            ("scale", &[s]) => [s, 0.0, 0.0, s, 0.0, 0.0],
            ("scale", &[x, y]) => [x, 0.0, 0.0, y, 0.0, 0.0],
            ("rotate", &[degrees]) => rotation(degrees, 0.0, 0.0),
            ("rotate", &[degrees, x, y]) => rotation(degrees, x, y),
            _ => return Err(unsupported(&format!("transform {name}"))),
        };
        result = compose(result, one);
    }
    Ok(result)
}

fn rotation(degrees: f64, x: f64, y: f64) -> Transform {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let about_origin = [cos, sin, -sin, cos, 0.0, 0.0];
    let there = [1.0, 0.0, 0.0, 1.0, x, y];
    let back = [1.0, 0.0, 0.0, 1.0, -x, -y];
    compose(there, compose(about_origin, back))
}

/// Millimetres per unit of the drawing.
fn scale(root: roxmltree::Node) -> f64 {
    let stated = || {
        let width = root.attribute("width")?.trim();
        let view_box = numbers(root.attribute("viewBox")?).ok()?;
        let split = width.find(|c: char| c.is_ascii_alphabetic())?;
        let per_unit = match &width[split..] {
            "mm" => 1.0,
            "cm" => 10.0,
            "in" => 25.4,
            "pt" => 25.4 / 72.0,
            _ => return None,
        };
        let drawn: f64 = width[..split].trim().parse().ok()?;
        (view_box.len() == 4 && view_box[2] > 0.0).then(|| drawn * per_unit / view_box[2])
    };
    stated().unwrap_or(1.0)
}

pub fn rings(text: &str) -> Result<Vec<Vec<Corner>>, ImportError> {
    let document =
        roxmltree::Document::parse(text).map_err(|e| ImportError::Unreadable(e.to_string()))?;
    let root = document.root_element();
    if !root.has_tag_name("svg") {
        return Err(ImportError::Unreadable("not an SVG drawing".to_owned()));
    }
    let scale = scale(root);
    let mut rings = Vec::new();
    for node in root.descendants().filter(|node| node.is_element()) {
        let hidden = |n: roxmltree::Node| {
            ["defs", "clipPath", "mask", "symbol", "pattern"]
                .iter()
                .any(|tag| n.has_tag_name(*tag))
        };
        if node.ancestors().any(hidden) {
            continue;
        }
        let number = |name: &str| -> Result<f64, ImportError> {
            Ok(numbers(node.attribute(name).unwrap_or("0"))?
                .first()
                .copied()
                .unwrap_or(0.0))
        };
        let drawn: Vec<Vec<Corner>> = match node.tag_name().name() {
            "polygon" | "polyline" => {
                let n = numbers(node.attribute("points").unwrap_or(""))?;
                let points = n.chunks_exact(2).map(|xy| Point::new(xy[0], xy[1]));
                vec![ring::straight(points)]
            }
            "rect" => {
                let (x, y) = (number("x")?, number("y")?);
                let (w, h) = (number("width")?, number("height")?);
                // Either radius stands for the other when only one is given.
                let radius = |name: &str, other: &str| {
                    let stated = node.attribute(name).or(node.attribute(other));
                    Ok::<f64, ImportError>(match stated {
                        Some(text) => numbers(text)?.first().copied().unwrap_or(0.0),
                        None => 0.0,
                    })
                };
                let (rx, ry) = (radius("rx", "ry")?, radius("ry", "rx")?);
                vec![rect(x, y, w, h, rx.min(w / 2.0), ry.min(h / 2.0))]
            }
            "circle" => {
                let centre = Point::new(number("cx")?, number("cy")?);
                vec![ring::circle(centre, 2.0 * number("r")?)]
            }
            "ellipse" => {
                let centre = Point::new(number("cx")?, number("cy")?);
                let (rx, ry) = (number("rx")?, number("ry")?);
                if rx <= 0.0 || ry <= 0.0 {
                    continue;
                }
                // An ellipse is a circle stretched one way.
                let stretched = [1.0, 0.0, 0.0, ry / rx, 0.0, centre.y * (1.0 - ry / rx)];
                vec![place(stretched, ring::circle(centre, 2.0 * rx))]
            }
            "path" => path(node.attribute("d").unwrap_or(""))?,
            _ => continue,
        };
        // From the root down to the shape itself; the innermost applies first.
        let mut placed = IDENTITY;
        for ancestor in node.ancestors() {
            if let Some(text) = ancestor.attribute("transform") {
                placed = compose(transform(text)?, placed);
            }
        }
        // To millimetres, and the right way up.
        let on_wall = compose([scale, 0.0, 0.0, -scale, 0.0, 0.0], placed);
        rings.extend(drawn.into_iter().map(|ring| place(on_wall, ring)));
    }
    Ok(rings)
}

/// A rectangle, its corners rounded by quarter circles if `rx` and `ry` are
/// one radius. Corners rounded by quarter ellipses are left square.
fn rect(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Vec<Corner> {
    let square = [
        Point::new(x, y),
        Point::new(x + w, y),
        Point::new(x + w, y + h),
        Point::new(x, y + h),
    ];
    if rx <= 0.0 || (rx - ry).abs() > 1e-9 * rx {
        return ring::straight(square);
    }
    // Each corner becomes the two ends of its quarter circle, which stands
    // off its chord by the radius less the radius times the cosine of 45°.
    let bend = rx * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
    let mut corners = Vec::new();
    for (i, corner) in square.into_iter().enumerate() {
        let toward = |other: Point| {
            let reach = rx / corner.distance(other);
            Point::new(
                corner.x + reach * (other.x - corner.x),
                corner.y + reach * (other.y - corner.y),
            )
        };
        let arc_start = toward(square[(i + 3) % 4]);
        corners.push(Corner {
            at: arc_start,
            bend,
        });
        corners.push(Corner::from(toward(square[(i + 1) % 4])));
    }
    corners
}

/// The numbers of a path's arcs. Each arc has seven, of which the fourth and
/// the fifth are flags: a single 0 or 1 that may be written right against
/// what follows.
fn arc_numbers(text: &str) -> Result<Vec<f64>, ImportError> {
    let bytes = text.as_bytes();
    let separates = |byte: u8| byte.is_ascii_whitespace() || byte == b',';
    let mut found = Vec::new();
    let mut i = 0;
    loop {
        while i < bytes.len() && separates(bytes[i]) {
            i += 1;
        }
        if i == bytes.len() {
            return Ok(found);
        }
        let is_flag = matches!(found.len() % 7, 3 | 4);
        let start = i;
        if is_flag {
            i += 1;
        } else {
            let mut seen_point = false;
            while i < bytes.len() {
                let after_exponent = i > start && matches!(bytes[i - 1], b'e' | b'E');
                let goes_on = match bytes[i] {
                    b'-' | b'+' => i == start || after_exponent,
                    b'.' => !std::mem::replace(&mut seen_point, true),
                    b'e' | b'E' => i > start,
                    byte => byte.is_ascii_digit(),
                };
                if !goes_on {
                    break;
                }
                i += 1;
            }
        }
        i = i.max(start + 1);
        let written = text.get(start..i).unwrap_or("");
        let number = written
            .parse()
            .map_err(|_| ImportError::Unreadable(format!("not a number: {written}")))?;
        found.push(number);
    }
}

/// An arc of a path from `from` to `to`, as SVG states it: the corners to
/// add after `from`, and the bend of the side that leaves `from`.
///
/// An arc of a circle is one side. An arc of an ellipse is cut into straight
/// edges.
fn arc(from: Point, to: Point, v: &[f64]) -> (f64, Vec<Point>) {
    let (mut rx, mut ry) = (v[0].abs(), v[1].abs());
    let (large, sweep) = (v[3] != 0.0, v[4] != 0.0);
    let chord = from.distance(to);
    if chord == 0.0 {
        return (0.0, Vec::new());
    }
    if rx == 0.0 || ry == 0.0 {
        return (0.0, vec![to]);
    }
    if (rx - ry).abs() <= 1e-9 * rx {
        // A radius too short to span the ends is stretched until it does.
        let radius = rx.max(chord / 2.0);
        let height = (radius * radius - chord * chord / 4.0).max(0.0).sqrt();
        let bend = if large {
            radius + height
        } else {
            radius - height
        };
        // The sweep flag asks for growing angles, which is the way a
        // positive bend turns.
        return (if sweep { bend } else { -bend }, vec![to]);
    }
    // The centre of the ellipse from its ends, as the SVG specification
    // works it out, in the frame where the ellipse lies along the axes.
    let (sin, cos) = v[2].to_radians().sin_cos();
    let half = Point::new((from.x - to.x) / 2.0, (from.y - to.y) / 2.0);
    let (x, y) = (cos * half.x + sin * half.y, -sin * half.x + cos * half.y);
    let short = (x * x / (rx * rx) + y * y / (ry * ry)).sqrt();
    if short > 1.0 {
        rx *= short;
        ry *= short;
    }
    let below = rx * rx * y * y + ry * ry * x * x;
    let above = (rx * rx * ry * ry - below).max(0.0);
    let side = if large == sweep { -1.0 } else { 1.0 };
    let factor = side * (above / below).sqrt();
    let (cx, cy) = (factor * rx * y / ry, -factor * ry * x / rx);
    let start = ((y - cy) / ry).atan2((x - cx) / rx);
    let end = ((-y - cy) / ry).atan2((-x - cx) / rx);
    let turn = std::f64::consts::TAU;
    let turned = if sweep {
        (end - start).rem_euclid(turn)
    } else {
        -(start - end).rem_euclid(turn)
    };
    let middle = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
    let steps = (turned.abs() / turn * EDGES_PER_ELLIPSE).ceil().max(1.0) as usize;
    let mut points: Vec<Point> = (1..steps)
        .map(|step| {
            let angle = start + turned * step as f64 / steps as f64;
            let (px, py) = (cx + rx * angle.cos(), cy + ry * angle.sin());
            Point::new(
                cos * px - sin * py + middle.x,
                sin * px + cos * py + middle.y,
            )
        })
        .collect();
    points.push(to);
    (0.0, points)
}

/// The subpaths of a path's `d`, each as the corners it passes through.
fn path(d: &str) -> Result<Vec<Vec<Corner>>, ImportError> {
    let mut rings: Vec<Vec<Corner>> = Vec::new();
    let mut at = Point::new(0.0, 0.0);
    let mut start = at;
    // The last control point, for the smooth curves that mirror it.
    let mut control: Option<Point> = None;
    let mut rest = d;
    while let Some(position) = rest.find(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E')
    {
        let command = rest.as_bytes()[position] as char;
        let after = &rest[position + 1..];
        let end = after
            .find(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E')
            .unwrap_or(after.len());
        let n = if command.eq_ignore_ascii_case(&'A') {
            arc_numbers(&after[..end])?
        } else {
            numbers(&after[..end])?
        };
        rest = &after[end..];
        let relative = command.is_ascii_lowercase();
        let from = |at: Point, x: f64, y: f64| {
            if relative {
                Point::new(at.x + x, at.y + y)
            } else {
                Point::new(x, y)
            }
        };
        let line_to = |rings: &mut Vec<Vec<Corner>>, to: Point| {
            if let Some(ring) = rings.last_mut() {
                ring.push(Corner::from(to));
            }
        };
        let per = match command.to_ascii_uppercase() {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'Z' => 0,
            'A' => 7,
            other => return Err(unsupported(&format!("path command {other}"))),
        };
        if per == 0 {
            at = start;
            control = None;
            continue;
        }
        for (index, v) in n.chunks_exact(per).enumerate() {
            let mut curve: Option<[Point; 4]> = None;
            match command.to_ascii_uppercase() {
                'M' if index == 0 => {
                    at = from(at, v[0], v[1]);
                    start = at;
                    rings.push(vec![Corner::from(at)]);
                }
                'M' | 'L' => {
                    at = from(at, v[0], v[1]);
                    line_to(&mut rings, at);
                }
                'A' => {
                    let to = from(at, v[5], v[6]);
                    let (bend, points) = arc(at, to, v);
                    if let Some(corner) = rings.last_mut().and_then(|ring| ring.last_mut()) {
                        corner.bend = bend;
                    }
                    for point in points {
                        line_to(&mut rings, point);
                    }
                    at = to;
                }
                'H' => {
                    at = Point::new(if relative { at.x + v[0] } else { v[0] }, at.y);
                    line_to(&mut rings, at);
                }
                'V' => {
                    at = Point::new(at.x, if relative { at.y + v[0] } else { v[0] });
                    line_to(&mut rings, at);
                }
                'C' => {
                    let (c1, c2, to) = (
                        from(at, v[0], v[1]),
                        from(at, v[2], v[3]),
                        from(at, v[4], v[5]),
                    );
                    curve = Some([at, c1, c2, to]);
                }
                'S' => {
                    let c1 = control.map_or(at, |c| Point::new(2.0 * at.x - c.x, 2.0 * at.y - c.y));
                    curve = Some([at, c1, from(at, v[0], v[1]), from(at, v[2], v[3])]);
                }
                'Q' | 'T' => {
                    let (q, to) = if per == 4 {
                        (from(at, v[0], v[1]), from(at, v[2], v[3]))
                    } else {
                        let mirrored =
                            control.map_or(at, |c| Point::new(2.0 * at.x - c.x, 2.0 * at.y - c.y));
                        (mirrored, from(at, v[0], v[1]))
                    };
                    // A quadratic curve as the cubic it equals; `q` is kept
                    // for a following T to mirror.
                    let third = |a: Point, b: Point| {
                        Point::new(a.x + 2.0 / 3.0 * (b.x - a.x), a.y + 2.0 / 3.0 * (b.y - a.y))
                    };
                    for step in 1..=EDGES_PER_CURVE {
                        line_to(
                            &mut rings,
                            cubic([at, third(at, q), third(to, q), to], step),
                        );
                    }
                    at = to;
                    control = Some(q);
                    continue;
                }
                _ => unreachable!("every command with numbers is listed"),
            }
            if let Some(points) = curve {
                for step in 1..=EDGES_PER_CURVE {
                    line_to(&mut rings, cubic(points, step));
                }
                at = points[3];
                control = Some(points[2]);
            } else {
                control = None;
            }
        }
    }
    Ok(rings)
}

/// The point of a cubic Bézier curve `step` edges along it.
fn cubic([a, b, c, d]: [Point; 4], step: usize) -> Point {
    let t = step as f64 / EDGES_PER_CURVE as f64;
    let u = 1.0 - t;
    let blend = |a: f64, b: f64, c: f64, d: f64| {
        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
    };
    Point::new(blend(a.x, b.x, c.x, d.x), blend(a.y, b.y, c.y, d.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::from_svg;
    use crate::polygon::Bounds;
    use crate::ring;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn svg(body: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{body}</svg>"#)
    }

    fn close(a: &[Corner], b: &[Point]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| a.bend == 0.0 && a.at.distance(*b) < 1e-9)
    }

    #[test]
    fn numbers_are_split_the_way_svg_allows() {
        assert_eq!(numbers("10,20 30").unwrap(), [10.0, 20.0, 30.0]);
        assert_eq!(
            numbers("1-2.5.5 1e-3-4E2").unwrap(),
            [1.0, -2.5, 0.5, 0.001, -400.0]
        );
        assert!(numbers("  ").unwrap().is_empty());
        assert!(numbers("1.2.3e").is_err());
    }

    #[test]
    fn a_polygon_comes_out_the_right_way_up() {
        // An attic gable drawn in SVG, where y grows downward: floor at
        // y = 240, ridge at y = 0.
        let wall = from_svg(&svg(
            r#"<polygon points="0,240 400,240 400,150 200,0 0,150"/>"#,
        ))
        .unwrap();
        let expected = [
            p(0.0, 0.0),
            p(400.0, 0.0),
            p(400.0, 90.0),
            p(200.0, 240.0),
            p(0.0, 90.0),
        ];
        assert!(close(&wall.outline, &expected), "{:?}", wall.outline);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn a_rect_inside_a_path_is_a_hole() {
        let wall = from_svg(&svg(
            r#"<path d="M 0 0 H 400 V 300 H 0 Z"/><rect x="100" y="50" width="80" height="60"/>"#,
        ))
        .unwrap();
        assert_eq!(wall.outline.len(), 4);
        assert_eq!(wall.area(), 120_000.0 - 80.0 * 60.0);
        // 50 from the top of a drawing 300 high: its bottom edge is at 190.
        let expected = [
            p(100.0, 250.0),
            p(180.0, 250.0),
            p(180.0, 190.0),
            p(100.0, 190.0),
        ];
        assert!(close(&wall.holes[0], &expected), "{:?}", wall.holes);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn relative_commands_and_repeats_are_followed() {
        let rings = path("m 10 10 l 30 0 0 20 h -30 z m 100 0 20 0 0 20").unwrap();
        assert_eq!(
            rings[0],
            [p(10.0, 10.0), p(40.0, 10.0), p(40.0, 30.0), p(10.0, 30.0)]
        );
        // After z the pen is back at the start of the first subpath.
        assert_eq!(rings[1], [p(110.0, 10.0), p(130.0, 10.0), p(130.0, 30.0)]);
    }

    #[test]
    fn curves_become_short_edges_that_end_where_the_curve_does() {
        let rings = path("M 0 0 C 0 50 100 50 100 0 Q 50 -80 0 0 Z").unwrap();
        let ring = &rings[0];
        assert_eq!(ring.len(), 1 + 2 * EDGES_PER_CURVE);
        assert!(ring[EDGES_PER_CURVE].at.distance(p(100.0, 0.0)) < 1e-9);
        assert!(ring[2 * EDGES_PER_CURVE].at.distance(p(0.0, 0.0)) < 1e-9);
        // The top of the first curve: three quarters of the way to its
        // control points.
        assert!(ring[EDGES_PER_CURVE / 2].at.distance(p(50.0, 37.5)) < 1e-9);
    }

    #[test]
    fn an_arc_of_a_circle_stays_an_arc_the_right_way_up() {
        // A doorway 100 wide with a round top, drawn with y downward: the
        // arc goes over the top from the left jamb to the right.
        let wall = from_svg(&svg(
            r#"<path d="M 0 250 V 50 A 50 50 0 0 1 100 50 V 250 Z"/>"#,
        ))
        .unwrap();
        assert_eq!(wall.outline.len(), 4);
        let bends: Vec<f64> = wall.outline.iter().map(|c| c.bend).collect();
        // On the wall the path runs clockwise, and the top bulges outward:
        // to the left of the way round.
        assert_eq!(bends, [0.0, -50.0, 0.0, 0.0]);
        let size = wall.bounds().unwrap();
        assert!((size.height() - 250.0).abs() < 1e-9, "{size:?}");
        let full = 100.0 * 200.0 + std::f64::consts::PI * 50.0 * 50.0 / 2.0;
        assert!((wall.area() - full).abs() < 0.01 * full);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn the_flags_of_an_arc_pick_which_of_the_four_it_is() {
        let bend = |flags: &str| {
            let rings = path(&format!("M 0 0 A 50 50 0 {flags} 80 0")).unwrap();
            rings[0][0].bend
        };
        // Radius 50 over a chord of 80: 20 off the chord, or the other 80.
        assert!((bend("0 1") - 20.0).abs() < 1e-9);
        assert!((bend("0 0") + 20.0).abs() < 1e-9);
        assert!((bend("1 1") - 80.0).abs() < 1e-9);
        assert!((bend("1 0") + 80.0).abs() < 1e-9);
        // Flags written right against what follows, as tidied files do.
        let rings = path("M0 0a50 50 0 0180 0").unwrap();
        assert!((rings[0][0].bend - 20.0).abs() < 1e-9);
        assert_eq!(rings[0][1], p(80.0, 0.0));
        // A radius too short for the chord gives the half circle.
        let rings = path("M 0 0 A 10 10 0 0 1 80 0").unwrap();
        assert!((rings[0][0].bend - 40.0).abs() < 1e-9);
    }

    #[test]
    fn circles_are_round_holes_and_ellipses_are_cut_into_edges() {
        let wall = from_svg(&svg(
            r#"<rect width="400" height="300"/><circle cx="100" cy="80" r="30"/>
               <ellipse cx="280" cy="150" rx="60" ry="30"/>"#,
        ))
        .unwrap();
        assert_eq!(wall.holes.len(), 2);
        let ellipse = &wall.holes[0];
        assert!(ellipse.len() > 20 && ellipse.iter().all(|c| c.bend == 0.0));
        let size = Bounds::of(ellipse.iter().map(|c| c.at)).unwrap();
        assert!((size.width() - 120.0).abs() < 0.2 && (size.height() - 60.0).abs() < 0.2);
        assert!(size.centre().distance(p(280.0, 150.0)) < 0.1);
        let (centre, diameter) = ring::as_circle(&wall.holes[1]).unwrap();
        assert!(centre.distance(p(100.0, 220.0)) < 1e-9);
        assert!((diameter - 60.0).abs() < 1e-9);
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn an_arc_of_an_ellipse_ends_where_it_says_and_bulges_the_right_way() {
        // The upper half, on screen, of an ellipse 200 wide and 100 high.
        let rings = path("M 0 0 A 100 50 0 0 1 200 0 Z").unwrap();
        let ring = &rings[0];
        assert!(ring.iter().all(|c| c.bend == 0.0));
        assert!(ring[ring.len() - 1].at.distance(p(200.0, 0.0)) < 1e-9);
        let top = ring.iter().map(|c| c.at.y).fold(0.0, f64::min);
        assert!((top + 50.0).abs() < 0.1, "{top}");
        for corner in ring {
            let (x, y) = ((corner.at.x - 100.0) / 100.0, corner.at.y / 50.0);
            assert!((x * x + y * y - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_rounded_rect_has_a_quarter_circle_at_each_corner() {
        let wall = from_svg(&svg(r#"<rect width="400" height="300" rx="50"/>"#)).unwrap();
        assert_eq!(wall.outline.len(), 8);
        for side in ring::sides(&wall.outline) {
            if let Some(radius) = side.radius() {
                assert!((radius - 50.0).abs() < 1e-9);
            }
        }
        let full = 400.0 * 300.0 - (4.0 - std::f64::consts::PI) * 50.0 * 50.0;
        assert!((wall.area() - full).abs() < 0.001 * full);
        assert_eq!(
            wall.bounds().map(|b| (b.width(), b.height())),
            Some((400.0, 300.0))
        );
        assert_eq!(wall.problems(), []);
    }

    #[test]
    fn a_stretched_arc_is_cut_into_edges() {
        let wall = from_svg(&svg(
            r#"<circle transform="scale(2 1)" cx="100" cy="100" r="50"/>"#,
        ))
        .unwrap();
        assert!(wall.outline.len() > 20 && wall.outline.iter().all(|c| c.bend == 0.0));
        let size = wall.bounds().unwrap();
        assert!((size.width() - 200.0).abs() < 0.2 && (size.height() - 100.0).abs() < 0.2);
        // Scaled evenly it stays a circle, twice the size.
        let wall = from_svg(&svg(r#"<circle transform="scale(2)" r="50"/>"#)).unwrap();
        assert_eq!(ring::as_circle(&wall.outline).map(|c| c.1), Some(200.0));
    }

    #[test]
    fn transforms_of_groups_and_shapes_apply_innermost_first() {
        let wall = from_svg(&svg(
            r#"<g transform="translate(1000 0)"><g transform="scale(2)">
               <rect transform="rotate(90)" width="30" height="10"/></g></g>"#,
        ))
        .unwrap();
        // Turned a quarter, then doubled: 20 wide and 60 high.
        let size = wall.bounds().unwrap();
        assert!((size.width() - 20.0).abs() < 1e-9 && (size.height() - 60.0).abs() < 1e-9);
        assert_eq!(
            transform("matrix(1 2 3 4 5 6)").unwrap(),
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        );
        let moved = apply(transform("translate(10,20) scale(2)").unwrap(), p(1.0, 1.0));
        assert_eq!(moved, p(12.0, 22.0));
    }

    #[test]
    fn a_stated_size_gives_the_scale() {
        let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40cm" viewBox="0 0 100 50">
            <rect width="100" height="50"/></svg>"#;
        let wall = from_svg(drawing).unwrap();
        let size = wall.bounds().unwrap();
        assert_eq!((size.width(), size.height()), (400.0, 200.0));
    }

    #[test]
    fn what_cannot_be_read_is_said() {
        assert!(matches!(from_svg("<svg"), Err(ImportError::Unreadable(_))));
        assert!(matches!(
            from_svg("<html/>"),
            Err(ImportError::Unreadable(_))
        ));
        assert_eq!(from_svg(&svg("<text>5</text>")), Err(ImportError::NoShape));
        assert_eq!(from_svg(&svg("<circle r='0'/>")), Err(ImportError::NoShape));
        assert_eq!(
            from_svg(&svg(r#"<path d="M0 0 B 5 5 Z"/>"#)),
            Err(ImportError::Unsupported("path command B".to_owned()))
        );
        assert_eq!(
            from_svg(&svg(
                r#"<rect transform="skewX(10)" width="5" height="5"/>"#
            )),
            Err(ImportError::Unsupported("transform skewX".to_owned()))
        );
        // What is only defined, not drawn, is not a shape.
        assert_eq!(
            from_svg(&svg(r#"<defs><rect width="5" height="5"/></defs>"#)),
            Err(ImportError::NoShape)
        );
    }
}
