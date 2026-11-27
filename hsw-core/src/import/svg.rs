//! Rings from an SVG drawing.
//!
//! Read: `polygon`, `polyline`, `rect`, and `path` made of lines and Bézier
//! curves (which are cut into short straight edges), with the `transform` of
//! each shape and of the groups it is in. Not read: arcs, circles, ellipses,
//! text, and anything inside `defs`.
//!
//! Lengths come out in millimetres. A drawing that states its size in a real
//! unit (`width="400mm"` with a `viewBox`) is scaled by it; otherwise one
//! unit of the drawing is taken as one millimetre. SVG counts y downward,
//! so the drawing is turned the right way up.

use super::ImportError;
use crate::Point;

/// Straight edges per curve.
const EDGES_PER_CURVE: usize = 16;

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

pub fn rings(text: &str) -> Result<Vec<Vec<Point>>, ImportError> {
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
        let drawn: Vec<Vec<Point>> = match node.tag_name().name() {
            "polygon" | "polyline" => {
                let n = numbers(node.attribute("points").unwrap_or(""))?;
                vec![
                    n.chunks_exact(2)
                        .map(|xy| Point::new(xy[0], xy[1]))
                        .collect(),
                ]
            }
            "rect" => {
                let (x, y) = (number("x")?, number("y")?);
                let (w, h) = (number("width")?, number("height")?);
                vec![vec![
                    Point::new(x, y),
                    Point::new(x + w, y),
                    Point::new(x + w, y + h),
                    Point::new(x, y + h),
                ]]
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
        for ring in drawn {
            let on_wall = |p: Point| {
                let p = apply(placed, p);
                Point::new(p.x * scale, -p.y * scale)
            };
            rings.push(ring.into_iter().map(on_wall).collect());
        }
    }
    Ok(rings)
}

/// The subpaths of a path's `d`, each as the points it passes through.
fn path(d: &str) -> Result<Vec<Vec<Point>>, ImportError> {
    let mut rings: Vec<Vec<Point>> = Vec::new();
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
        let n = numbers(&after[..end])?;
        rest = &after[end..];
        let relative = command.is_ascii_lowercase();
        let from = |at: Point, x: f64, y: f64| {
            if relative {
                Point::new(at.x + x, at.y + y)
            } else {
                Point::new(x, y)
            }
        };
        let line_to = |rings: &mut Vec<Vec<Point>>, to: Point| {
            if let Some(ring) = rings.last_mut() {
                ring.push(to);
            }
        };
        let per = match command.to_ascii_uppercase() {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'Z' => 0,
            'A' => return Err(unsupported("arcs in a path")),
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
                    rings.push(vec![at]);
                }
                'M' | 'L' => {
                    at = from(at, v[0], v[1]);
                    line_to(&mut rings, at);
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
    use crate::polygon;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn svg(body: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{body}</svg>"#)
    }

    fn close(a: &[Point], b: &[Point]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.distance(*b) < 1e-9)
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
        assert_eq!(polygon::signed_area(&wall.outline).abs(), 120_000.0);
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
        assert!(ring[EDGES_PER_CURVE].distance(p(100.0, 0.0)) < 1e-9);
        assert!(ring[2 * EDGES_PER_CURVE].distance(p(0.0, 0.0)) < 1e-9);
        // The top of the first curve: three quarters of the way to its
        // control points.
        assert!(ring[EDGES_PER_CURVE / 2].distance(p(50.0, 37.5)) < 1e-9);
    }

    #[test]
    fn transforms_of_groups_and_shapes_apply_innermost_first() {
        let wall = from_svg(&svg(
            r#"<g transform="translate(1000 0)"><g transform="scale(2)">
               <rect transform="rotate(90)" width="30" height="10"/></g></g>"#,
        ))
        .unwrap();
        // Turned a quarter, then doubled: 20 wide and 60 high.
        let size = crate::polygon::Bounds::of(wall.outline.iter().copied()).unwrap();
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
        let size = crate::polygon::Bounds::of(wall.outline.iter().copied()).unwrap();
        assert_eq!((size.width(), size.height()), (400.0, 200.0));
    }

    #[test]
    fn what_cannot_be_read_is_said() {
        assert!(matches!(from_svg("<svg"), Err(ImportError::Unreadable(_))));
        assert!(matches!(
            from_svg("<html/>"),
            Err(ImportError::Unreadable(_))
        ));
        assert_eq!(from_svg(&svg("<circle r='5'/>")), Err(ImportError::NoShape));
        assert_eq!(
            from_svg(&svg(r#"<path d="M0 0 A 5 5 0 0 0 10 10 Z"/>"#)),
            Err(ImportError::Unsupported("arcs in a path".to_owned()))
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
