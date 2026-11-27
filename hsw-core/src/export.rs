//! Parts as files: STL and 3MF, as bytes.

use crate::Point;
use crate::layout::Layout;
use crate::mesh::Mesh;
use crate::plates::Plates;
use crate::polygon::Bounds;
use crate::solid::{self, Part};
use crate::stl;
use crate::wall::Wall;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>
"#;

const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>
"#;

fn zipped(files: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    // Writing into memory cannot fail.
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, contents) in files {
        zip.start_file(name, options)
            .expect("a file in a new archive");
        zip.write_all(&contents).expect("room in memory");
    }
    zip.finish().expect("an archive in memory").into_inner()
}

/// One binary STL per part, in a zip archive: `plate-001.stl` and so on.
///
/// STL has no units; like every slicer, these files mean millimetres.
pub fn stl_archive(parts: &[Part]) -> Vec<u8> {
    let files = parts
        .iter()
        .map(|part| (format!("{}.stl", part.name), stl::write(&part.mesh)));
    zipped(files.collect())
}

/// One 3MF file per part, in a zip archive: `plate-001.3mf` and so on.
///
/// A plate fills most of a bed, so each is a print of its own, and a file of
/// its own is what a slicer wants.
pub fn three_mf_archive(parts: &[Part]) -> Vec<u8> {
    let files = parts
        .iter()
        .map(|part| (format!("{}.3mf", part.name), three_mf(part)));
    zipped(files.collect())
}

/// One part as a 3MF file. Unlike STL, it says its units: millimetres.
pub fn three_mf(part: &Part) -> Vec<u8> {
    let Mesh {
        vertices,
        triangles,
    } = &part.mesh;
    let mut model = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
<resources>
"#,
    );
    let _ = writeln!(
        model,
        r#"<object id="1" type="model" name="{}"><mesh><vertices>"#,
        part.name
    );
    for [x, y, z] in vertices {
        let _ = writeln!(model, r#"<vertex x="{x:.6}" y="{y:.6}" z="{z:.6}"/>"#);
    }
    model.push_str("</vertices><triangles>\n");
    for [a, b, c] in triangles {
        let _ = writeln!(model, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
    }
    model.push_str("</triangles></mesh></object>\n</resources>\n");
    model.push_str("<build>\n<item objectid=\"1\"/>\n</build>\n</model>\n");
    zipped(vec![
        ("[Content_Types].xml".to_owned(), CONTENT_TYPES.into()),
        ("_rels/.rels".to_owned(), RELATIONSHIPS.into()),
        ("3D/3dmodel.model".to_owned(), model.into_bytes()),
    ])
}

/// The wall with its plates numbered, as an SVG drawing: what to have in
/// hand when hanging them. The numbers are those of the exported files.
///
/// Drawn in millimetres and sized to an A4 sheet laid sideways.
pub fn assembly_plan(wall: &Wall, layout: &Layout, plates: &Plates) -> String {
    let bounds = Bounds::of(wall.outline.iter().copied()).unwrap_or(Bounds {
        min: Point::default(),
        max: Point::default(),
    });
    let margin = 0.04 * bounds.width().max(bounds.height());
    let (width, height) = (
        bounds.width() + 2.0 * margin,
        bounds.height() + 2.0 * margin,
    );
    // SVG counts y downward from the top.
    let x = |p: Point| p.x - bounds.min.x + margin;
    let y = |p: Point| bounds.max.y - p.y + margin;
    let path = |rings: &[Vec<Point>]| {
        let mut d = String::new();
        for ring in rings {
            for (i, &p) in ring.iter().enumerate() {
                let command = if i == 0 { 'M' } else { 'L' };
                let _ = write!(d, "{command}{:.2} {:.2} ", x(p), y(p));
            }
            d.push('Z');
        }
        d
    };
    let thin = width / 1500.0;
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="297mm" height="{:.1}mm" viewBox="0 0 {width:.2} {height:.2}">"#,
        297.0 * height / width
    );
    let _ = writeln!(
        svg,
        r#"<title>{} plates for a {:.0} × {:.0} mm bed</title>"#,
        plates.plates.len(),
        wall.bed.width,
        wall.bed.depth
    );
    for (index, plate) in plates.plates.iter().enumerate() {
        let shade = if (plate.block.0 + plate.block.1).rem_euclid(2) == 0 {
            "#d5e3fa"
        } else {
            "#f1f5fd"
        };
        let outline = solid::plate_outline(wall, layout, plate);
        let _ = writeln!(
            svg,
            r##"<path d="{}" fill="{shade}" fill-rule="evenodd" stroke="#24426e" stroke-width="{thin:.2}"/>"##,
            path(&outline)
        );
        let middle = plate.middle(layout);
        let size = 0.3 * plate.bounds.width().min(plate.bounds.height()).max(40.0);
        let _ = writeln!(
            svg,
            r##"<text x="{:.2}" y="{:.2}" font-family="sans-serif" font-size="{size:.1}" text-anchor="middle" dominant-baseline="central" fill="#111">{}</text>"##,
            x(middle),
            y(middle),
            index + 1
        );
    }
    let rings: Vec<Vec<Point>> = wall.rings().map(|(_, ring)| ring.to_vec()).collect();
    let _ = writeln!(
        svg,
        r##"<path d="{}" fill="none" stroke="#000" stroke-width="{:.2}"/>"##,
        path(&rings),
        2.5 * thin
    );
    svg.push_str("</svg>\n");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;
    use zip::ZipArchive;

    fn tetrahedron(name: &str, size: f64) -> Part {
        Part {
            name: name.to_owned(),
            mesh: Mesh {
                vertices: vec![
                    [0.0, 0.0, 0.0],
                    [size, 0.0, 0.0],
                    [0.0, size, 0.0],
                    [0.0, 0.0, size],
                ],
                triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
            },
        }
    }

    fn parts() -> Vec<Part> {
        vec![
            tetrahedron("plate-001", 30.0),
            tetrahedron("plate-002", 40.5),
            tetrahedron("plate-003", 20.0),
        ]
    }

    fn unzip(bytes: Vec<u8>) -> Vec<(String, Vec<u8>)> {
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..archive.len())
            .map(|index| {
                let mut file = archive.by_index(index).unwrap();
                let mut contents = Vec::new();
                file.read_to_end(&mut contents).unwrap();
                (file.name().expect("a readable name").into_owned(), contents)
            })
            .collect()
    }

    #[test]
    fn the_stl_archive_holds_each_part_as_written() {
        let parts = parts();
        let files = unzip(stl_archive(&parts));
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["plate-001.stl", "plate-002.stl", "plate-003.stl"]);
        for ((_, contents), part) in files.iter().zip(&parts) {
            assert_eq!(*contents, stl::write(&part.mesh));
            assert_eq!(stl::parse(contents).unwrap().len(), 4);
        }
    }

    #[test]
    fn a_3mf_is_a_package_holding_the_part_in_millimetres() {
        let files = unzip(three_mf(&parts()[1]));
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]
        );
        let model = String::from_utf8(files[2].1.clone()).unwrap();
        assert!(model.contains(r#"unit="millimeter""#));
        assert_eq!(model.matches("<object ").count(), 1);
        assert_eq!(model.matches("<vertex ").count(), 4);
        assert_eq!(model.matches("<triangle ").count(), 4);
        assert!(model.contains(r#"<object id="1" type="model" name="plate-002">"#));
        assert!(model.contains(r#"<vertex x="40.500000" y="0.000000" z="0.000000"/>"#));
        assert!(model.contains(r#"<triangle v1="0" v2="2" v3="1"/>"#));
        assert!(model.contains(r#"<item objectid="1"/>"#));
    }

    #[test]
    fn the_3mf_archive_holds_one_file_per_part() {
        let parts = parts();
        let files = unzip(three_mf_archive(&parts));
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["plate-001.3mf", "plate-002.3mf", "plate-003.3mf"]);
        for ((_, contents), part) in files.iter().zip(&parts) {
            let inner = unzip(contents.clone());
            let model = String::from_utf8(inner[2].1.clone()).unwrap();
            assert!(model.contains(&format!(r#"name="{}""#, part.name)));
        }
    }

    #[test]
    fn a_plate_read_back_from_its_stl_is_still_closed() {
        // STL has no shared vertices and rounds to f32: a slicer joins the
        // triangles back up by where their corners are. Do the same.
        use crate::Point;
        use crate::layout::Layout;
        use crate::wall::{Wall, rectangle};
        use std::collections::HashMap;

        let p = Point::new;
        let wall = Wall::new(
            vec![
                p(0.0, 0.0),
                p(900.0, 0.0),
                p(900.0, 300.0),
                p(450.0, 700.5),
                p(0.0, 300.0),
            ],
            vec![rectangle(p(380.0, 150.0), 140.0, 180.0)],
        );
        let layout = Layout::of(&wall);
        let plates = crate::plates::split(&wall, &layout).unwrap();
        for part in crate::solid::parts(&wall, &layout, &plates) {
            let mut index_of: HashMap<[u32; 3], u32> = HashMap::new();
            let mut mesh = Mesh::default();
            for triangle in stl::parse(&stl::write(&part.mesh)).unwrap() {
                let corners = triangle.map(|corner| {
                    let next = index_of.len() as u32;
                    *index_of.entry(corner.map(f32::to_bits)).or_insert_with(|| {
                        mesh.vertices.push(corner.map(f64::from));
                        next
                    })
                });
                // Corners that rounding has brought together leave a
                // triangle with no extent; a slicer drops it.
                let [a, b, c] = corners;
                if a != b && b != c && c != a {
                    mesh.triangles.push(corners);
                }
            }
            assert!(mesh.is_closed(), "{}", part.name);
            // Rounding to f32 moves each corner by a few millionths.
            let (read, written) = (mesh.volume(), part.mesh.volume());
            assert!((read - written).abs() < 1e-5 * written, "{}", part.name);
        }
    }

    #[test]
    fn the_assembly_plan_numbers_every_plate() {
        use crate::wall::rectangle;
        let p = Point::new;
        let mut wall = Wall::rectangle(1000.0, 650.0);
        wall.holes.push(rectangle(p(400.0, 200.0), 150.0, 150.0));
        let layout = Layout::of(&wall);
        let plates = crate::plates::split(&wall, &layout).unwrap();
        let svg = assembly_plan(&wall, &layout, &plates);
        let document = roxmltree::Document::parse(&svg).expect("well-formed SVG");
        let texts: Vec<&str> = document
            .descendants()
            .filter(|node| node.has_tag_name("text"))
            .filter_map(|node| node.text())
            .collect();
        let expected: Vec<String> = (1..=plates.plates.len()).map(|n| n.to_string()).collect();
        assert_eq!(texts, expected);
        // One shape per plate, and the wall drawn over them.
        let paths = document
            .descendants()
            .filter(|node| node.has_tag_name("path"));
        assert_eq!(paths.count(), plates.plates.len() + 1);
        // 1000 × 650 with a margin of 40 all round, sized to an A4 width.
        let root = document.root_element();
        assert_eq!(root.attribute("viewBox"), Some("0 0 1080.00 730.00"));
        assert_eq!(root.attribute("width"), Some("297mm"));
        // The wall's bottom-left corner is drawn at the bottom left: y is flipped.
        assert!(svg.contains("M40.00 690.00 L1040.00 690.00 L1040.00 40.00 L40.00 40.00 Z"));
    }
}
