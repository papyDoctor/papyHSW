//! The side panel: the selection in numbers, to be typed.

use crate::canvas::millimetres;
use crate::photo::Photo;
use crate::selection::{self, Selection};
use eframe::egui::{DragValue, Grid, Slider, Ui};
use hsw_core::Point;
use hsw_core::hex;
use hsw_core::layout::Kind;
use hsw_core::plan::Plan;
use hsw_core::polygon::{self, Bounds};
use hsw_core::ring::{self, Corner, Side};
use hsw_core::wall::{Fill, Problem, RingId, Wall};

/// What is known about the wall, to show beside it.
pub struct Facts<'a> {
    pub problems: &'a [Problem],
    /// `None` for a wall with problems.
    pub plan: Option<&'a Plan>,
}

/// What the inspector remembers between frames.
#[derive(Default)]
pub struct Inspector {
    /// For an edge whose length or angle is typed: whether its end B stays
    /// put and A moves, rather than the reverse.
    b_is_fixed: bool,
}

fn length(value: &mut f64) -> DragValue<'_> {
    DragValue::new(value)
        .speed(1.0)
        .max_decimals(2)
        .suffix(" mm")
}

fn ring_name(ring: RingId) -> String {
    match ring {
        RingId::Outline => "Outline".to_owned(),
        RingId::Hole(index) => format!("Hole {}", index + 1),
    }
}

impl Inspector {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        wall: &mut Wall,
        selection: &mut Option<Selection>,
        photo: &mut Option<Photo>,
        facts: &Facts,
    ) {
        let problems = facts.problems;
        match *selection {
            None => {
                whole_wall(ui, wall);
                pattern(ui, wall, facts.plan);
                printer(ui, wall, facts.plan);
                background(ui, photo);
                hints(ui);
            }
            Some(Selection::Vertex(ring, i)) => vertex(ui, wall, ring, i),
            Some(Selection::Edge(ring, i)) => {
                if let Some(new) = self.edge(ui, wall, ring, i) {
                    *selection = Some(new);
                }
            }
            Some(Selection::Hole(index)) => hole(ui, wall, index),
        }
        if let Some(selected) = *selection
            && selection::can_delete(wall, selected)
        {
            ui.add_space(8.0);
            if ui.button("Delete").clicked() {
                selection::delete(wall, selected);
                *selection = None;
            }
        }
        if !problems.is_empty() {
            ui.separator();
            ui.strong("To fix");
            for problem in problems {
                ui.colored_label(ui.visuals().error_fg_color, describe(*problem));
            }
        }
    }

    /// Returns a new selection if the edge was split.
    fn edge(&mut self, ui: &mut Ui, wall: &mut Wall, ring: RingId, i: usize) -> Option<Selection> {
        ui.heading("Edge");
        ui.weak(ring_name(ring));
        ui.add_space(8.0);
        let points = wall.ring_mut(ring);
        let (a, b) = (i, (i + 1) % points.len());
        let (fixed, moving) = if self.b_is_fixed { (b, a) } else { (a, b) };
        let mut span = points[fixed].at.distance(points[moving].at);
        let mut angle = polygon::direction(points[fixed].at, points[moving].at);
        // Shown so that a positive bulge grows the shape the ring encloses,
        // whichever way round the ring runs.
        let outward = if polygon::signed_area(&ring::trace(points)) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let side = ring::side(points, i);
        let mut bulge = side.bend * outward;
        let mut radius = side.radius().unwrap_or(0.0);
        let (mut moved, mut bulged, mut rounded) = (false, false, false);
        Grid::new("edge").num_columns(2).show(ui, |ui| {
            ui.label("Length");
            moved |= ui
                .add(length(&mut span).range(0.1..=f64::MAX))
                .on_hover_text("From A straight to B.")
                .changed();
            ui.end_row();
            ui.label("Angle");
            let degrees = DragValue::new(&mut angle).speed(0.5).max_decimals(2);
            moved |= ui
                .add(degrees.suffix("°"))
                .on_hover_text("From the horizontal: 0° points right, 90° points up.")
                .changed();
            ui.end_row();
            ui.label("Fixed end");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.b_is_fixed, false, "A");
                ui.selectable_value(&mut self.b_is_fixed, true, "B");
            });
            ui.end_row();
            ui.label("Bulge");
            bulged = ui
                .add(length(&mut bulge))
                .on_hover_text(
                    "How far the middle of the edge stands off the straight line from A to B. \
                     Positive bulges outward, negative inward, 0 is straight.",
                )
                .changed();
            ui.end_row();
            ui.label("Radius");
            let straight_or_length = |value: f64, _| {
                if value == 0.0 {
                    "straight".to_owned()
                } else {
                    format!("{} mm", millimetres(value))
                }
            };
            rounded = ui
                .add(
                    DragValue::new(&mut radius)
                        .speed(1.0)
                        .range(0.0..=f64::MAX)
                        .custom_formatter(straight_or_length),
                )
                .on_hover_text(
                    "The radius of the arc. No less than half the length, which gives a half \
                     circle; 0 is straight.",
                )
                .changed();
            ui.end_row();
        });
        if moved {
            let to = polygon::polar(points[fixed].at, span, angle);
            ring::move_corner(points, moving, to);
        }
        if bulged {
            points[i].bend = bulge * outward;
        }
        if rounded {
            points[i].bend = if radius > 0.0 {
                // A straight edge is given an outward bulge.
                let from = Side {
                    bend: if side.bend == 0.0 { outward } else { side.bend },
                    ..side
                };
                from.bend_for_radius(radius)
            } else {
                0.0
            };
        }
        ui.add_space(8.0);
        let split = ui.button("Add a point in the middle").clicked();
        split.then(|| Selection::Vertex(ring, selection::split_at(points, a, 0.5)))
    }
}

fn whole_wall(ui: &mut Ui, wall: &Wall) {
    ui.heading("Wall");
    ui.add_space(8.0);
    Grid::new("wall").num_columns(2).show(ui, |ui| {
        if let Some(bounds) = wall.bounds() {
            ui.label("Width");
            ui.label(format!("{} mm", millimetres(bounds.width())));
            ui.end_row();
            ui.label("Height");
            ui.label(format!("{} mm", millimetres(bounds.height())));
            ui.end_row();
        }
        ui.label("Area");
        ui.label(format!("{:.2} m²", wall.area() / 1e6));
        ui.end_row();
        ui.label("Perimeter");
        ui.label(format!(
            "{} mm",
            millimetres(ring::perimeter(&wall.outline))
        ));
        ui.end_row();
        ui.label("Points");
        ui.label(wall.outline.len().to_string());
        ui.end_row();
        ui.label("Holes");
        ui.label(wall.holes.len().to_string());
        ui.end_row();
    });
}

fn offset(value: &mut f64) -> DragValue<'_> {
    DragValue::new(value)
        .speed(0.1)
        .max_decimals(2)
        .suffix(" mm")
}

/// What covers the wall, and its settings.
fn pattern(ui: &mut Ui, wall: &mut Wall, plan: Option<&Plan>) {
    ui.add_space(12.0);
    ui.heading("Pattern");
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut wall.fill, Fill::Honeycomb, "Honeycomb")
            .on_hover_text("The storage wall: cells that take the standard inserts.");
        ui.selectable_value(&mut wall.fill, Fill::Voronoi, "Voronoi")
            .on_hover_text("A flat decoration: a web of struts, with no frame.");
    });
    ui.add_space(4.0);
    let mut origin = wall.lattice_origin;
    let slides = "Slides the whole pattern under the outline.";
    Grid::new("pattern").num_columns(2).show(ui, |ui| {
        if wall.fill == Fill::Voronoi {
            let settings = &mut wall.voronoi;
            ui.label("Cell size");
            ui.add(length(&mut settings.cell_size).range(15.0..=500.0))
                .on_hover_text("The typical distance across a cell.");
            ui.end_row();
            ui.label("Strut width");
            ui.add(length(&mut settings.strut).speed(0.1).range(0.8..=50.0));
            ui.end_row();
            ui.label("Thickness");
            ui.add(length(&mut settings.thickness).speed(0.1).range(0.4..=50.0));
            ui.end_row();
            ui.label("Seed");
            ui.horizontal(|ui| {
                ui.add(DragValue::new(&mut settings.seed).speed(0.1))
                    .on_hover_text("Each number is another scattering of the cells.");
                if ui.button("Shuffle").clicked() {
                    settings.seed = settings.seed.wrapping_add(1);
                }
            });
            ui.end_row();
        }
        ui.label("Offset X");
        ui.add(offset(&mut origin.x)).on_hover_text(slides);
        ui.end_row();
        ui.label("Offset Y");
        ui.add(offset(&mut origin.y)).on_hover_text(slides);
        ui.end_row();
        match plan {
            Some(Plan::Honeycomb { layout, .. }) => {
                ui.label("Whole cells");
                ui.label(layout.count(Kind::Whole).to_string());
                ui.end_row();
                ui.label("Cut cells");
                ui.label(layout.count(Kind::Cut).to_string());
                ui.end_row();
            }
            Some(Plan::Voronoi { pattern, .. }) => {
                ui.label("Cells");
                ui.label(pattern.cells.len().to_string());
                ui.end_row();
            }
            None => {}
        }
    });
    if origin != wall.lattice_origin {
        // One cell along, a honeycomb looks the same: keep within one cell.
        wall.lattice_origin = match wall.fill {
            Fill::Honeycomb => hex::reduce(origin),
            Fill::Voronoi => origin,
        };
    }
}

/// The printer's bed and the plates the wall is split into.
fn printer(ui: &mut Ui, wall: &mut Wall, plan: Option<&Plan>) {
    ui.add_space(12.0);
    ui.heading("Printer plate");
    ui.add_space(8.0);
    Grid::new("plates").num_columns(2).show(ui, |ui| {
        let usable = "The usable area of the printer bed.";
        ui.label("Bed width");
        ui.add(length(&mut wall.bed.width).range(1.0..=2000.0))
            .on_hover_text(usable);
        ui.end_row();
        ui.label("Bed depth");
        ui.add(length(&mut wall.bed.depth).range(1.0..=2000.0))
            .on_hover_text(usable);
        ui.end_row();
        if let Some(count) = plan.and_then(Plan::plate_count) {
            ui.label("Printer plates");
            ui.label(count.to_string());
            ui.end_row();
        }
        if let Some(Plan::Honeycomb {
            plates: Some(plates),
            ..
        }) = plan
        {
            let block = plates.block;
            if let Some(smallest) = plates.plates.iter().map(|p| p.cells.len()).min() {
                ui.label("Smallest");
                ui.label(format!("{smallest} cells"))
                    .on_hover_text("Whole and cut cells together.");
                ui.end_row();
            }
            ui.label("Full plate");
            ui.label(format!("{} × {} cells", block.columns, block.rows));
            ui.end_row();
            ui.label("");
            ui.label(format!(
                "{} × {} mm",
                millimetres(block.width()),
                millimetres(block.height())
            ));
            ui.end_row();
        }
    });
    match plan {
        Some(Plan::Honeycomb {
            plates: Some(plates),
            ..
        }) if plates.block.turned => {
            ui.weak("Plates print turned a quarter turn.");
        }
        Some(plan) if plan.plate_count().is_none() => {
            let warning = "The bed is too small for a single cell.";
            ui.colored_label(ui.visuals().error_fg_color, warning);
        }
        _ => {}
    }
}

/// The photograph under the drawing: where it is and how large.
fn background(ui: &mut Ui, photo: &mut Option<Photo>) {
    let Some(shown) = photo else {
        return;
    };
    ui.add_space(12.0);
    ui.heading("Background photo");
    ui.add_space(8.0);
    Grid::new("photo").num_columns(2).show(ui, |ui| {
        ui.label("Width");
        ui.add(length(&mut shown.width).range(1.0..=100_000.0))
            .on_hover_text("How wide the photo is on the wall: this is its scale.");
        ui.end_row();
        ui.label("X");
        ui.add(length(&mut shown.corner.x))
            .on_hover_text("Left edge of the photo.");
        ui.end_row();
        ui.label("Y");
        ui.add(length(&mut shown.corner.y))
            .on_hover_text("Bottom edge of the photo.");
        ui.end_row();
        ui.label("Opacity");
        ui.add(Slider::new(&mut shown.opacity, 0.0..=1.0).show_value(false));
        ui.end_row();
    });
    ui.add_space(8.0);
    if ui.button("Remove the photo").clicked() {
        *photo = None;
    }
}

fn hints(ui: &mut Ui) {
    ui.add_space(12.0);
    for hint in [
        "Drag a point, an edge or a hole to move it.",
        "Drag the diamond in the middle of an edge to bend it into an arc.",
        "Double-click an edge to add a point to it.",
        "Click a point or an edge to type its dimensions.",
        "Arrows nudge the selection. Delete removes it.",
        "Shift + drag slides the pattern.",
        "Wheel zooms. Drag empty space to move the view.",
    ] {
        ui.weak(hint);
    }
}

fn vertex(ui: &mut Ui, wall: &mut Wall, ring: RingId, i: usize) {
    ui.heading("Point");
    ui.weak(ring_name(ring));
    ui.add_space(8.0);
    let points = wall.ring_mut(ring);
    let mut at = points[i].at;
    let before = (i + points.len() - 1) % points.len();
    let between_straight_edges = points[i].bend == 0.0 && points[before].bend == 0.0;
    Grid::new("vertex").num_columns(2).show(ui, |ui| {
        ui.label("X");
        ui.add(length(&mut at.x));
        ui.end_row();
        ui.label("Y");
        ui.add(length(&mut at.y));
        ui.end_row();
        if between_straight_edges {
            let corners: Vec<Point> = points.iter().map(|corner| corner.at).collect();
            ui.label("Interior angle");
            ui.label(format!("{:.1}°", polygon::interior_angle(&corners, i)));
            ui.end_row();
        }
    });
    if at != points[i].at {
        ring::move_corner(points, i, at);
    }
}

fn hole(ui: &mut Ui, wall: &mut Wall, index: usize) {
    ui.heading(ring_name(RingId::Hole(index)));
    ui.add_space(8.0);
    let points = &mut wall.holes[index];
    if let Some((centre, diameter)) = ring::as_circle(points) {
        return round_hole(ui, points, centre, diameter);
    }
    let Some(bounds) = Bounds::of(ring::trace(points)) else {
        return;
    };
    let mut corner = bounds.min;
    Grid::new("hole").num_columns(2).show(ui, |ui| {
        ui.label("X");
        ui.add(length(&mut corner.x))
            .on_hover_text("Left edge of the hole.");
        ui.end_row();
        ui.label("Y");
        ui.add(length(&mut corner.y))
            .on_hover_text("Bottom edge of the hole.");
        ui.end_row();
        ui.label("Width");
        ui.label(format!("{} mm", millimetres(bounds.width())));
        ui.end_row();
        ui.label("Height");
        ui.label(format!("{} mm", millimetres(bounds.height())));
        ui.end_row();
    });
    ring::shift(points, corner - bounds.min);
}

/// A hole that is a circle, by its centre and its diameter.
fn round_hole(ui: &mut Ui, points: &mut Vec<Corner>, centre: Point, diameter: f64) {
    let (mut new_centre, mut new_diameter) = (centre, diameter);
    Grid::new("round hole").num_columns(2).show(ui, |ui| {
        ui.label("Centre X");
        ui.add(length(&mut new_centre.x));
        ui.end_row();
        ui.label("Centre Y");
        ui.add(length(&mut new_centre.y));
        ui.end_row();
        ui.label("Diameter");
        ui.add(length(&mut new_diameter).range(1.0..=f64::MAX));
        ui.end_row();
    });
    if new_diameter != diameter {
        // Clockwise or not, it stays the way round it was.
        let clockwise = points[0].bend < 0.0;
        *points = ring::circle(new_centre, new_diameter);
        if clockwise {
            for corner in points.iter_mut() {
                corner.bend = -corner.bend;
            }
            points.reverse();
        }
    } else {
        ring::shift(points, new_centre - centre);
    }
}

fn describe(problem: Problem) -> String {
    match problem {
        Problem::RepeatedPoint(ring) => {
            format!("{}: two neighbouring points coincide.", ring_name(ring))
        }
        Problem::SelfTouching(ring) => {
            format!(
                "{}: the outline crosses or touches itself.",
                ring_name(ring)
            )
        }
        Problem::HoleNotInside(index) => {
            format!("Hole {}: it is not wholly inside the wall.", index + 1)
        }
        Problem::HolesTouch(first, second) => format!(
            "Holes {} and {}: they overlap or touch.",
            first + 1,
            second + 1
        ),
    }
}
