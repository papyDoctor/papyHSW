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
        let mut span = points[fixed].distance(points[moving]);
        let mut angle = polygon::direction(points[fixed], points[moving]);
        let mut edited = false;
        Grid::new("edge").num_columns(2).show(ui, |ui| {
            ui.label("Length");
            edited |= ui.add(length(&mut span).range(0.1..=f64::MAX)).changed();
            ui.end_row();
            ui.label("Angle");
            let degrees = DragValue::new(&mut angle).speed(0.5).max_decimals(2);
            edited |= ui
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
        });
        if edited {
            points[moving] = polygon::polar(points[fixed], span, angle);
        }
        ui.add_space(8.0);
        ui.button("Add a point in the middle").clicked().then(|| {
            let (start, end) = (points[a], points[b]);
            let middle = Point::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0);
            points.insert(a + 1, middle);
            Selection::Vertex(ring, a + 1)
        })
    }
}

fn whole_wall(ui: &mut Ui, wall: &Wall) {
    ui.heading("Wall");
    ui.add_space(8.0);
    Grid::new("wall").num_columns(2).show(ui, |ui| {
        if let Some(bounds) = Bounds::of(wall.outline.iter().copied()) {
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
            millimetres(polygon::perimeter(&wall.outline))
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
    Grid::new("vertex").num_columns(2).show(ui, |ui| {
        ui.label("X");
        ui.add(length(&mut points[i].x));
        ui.end_row();
        ui.label("Y");
        ui.add(length(&mut points[i].y));
        ui.end_row();
        ui.label("Interior angle");
        ui.label(format!("{:.1}°", polygon::interior_angle(points, i)));
        ui.end_row();
    });
}

fn hole(ui: &mut Ui, wall: &mut Wall, index: usize) {
    ui.heading(ring_name(RingId::Hole(index)));
    ui.add_space(8.0);
    let points = &mut wall.holes[index];
    let Some(bounds) = Bounds::of(points.iter().copied()) else {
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
    let by = corner - bounds.min;
    if by != Point::new(0.0, 0.0) {
        for p in points {
            *p = *p + by;
        }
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
