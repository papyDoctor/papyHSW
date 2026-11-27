//! The side panel: the selection in numbers, to be typed.

use crate::canvas::millimetres;
use crate::photo::Photo;
use crate::selection::{self, Selection};
use eframe::egui::{DragValue, Grid, Slider, Ui};
use hsw_core::Point;
use hsw_core::hex;
use hsw_core::layout::{Kind, Layout};
use hsw_core::plates::Plates;
use hsw_core::polygon::{self, Bounds};
use hsw_core::wall::{Problem, RingId, Wall};

/// What is known about the wall, to show beside it.
pub struct Facts<'a> {
    pub problems: &'a [Problem],
    /// `None` for a wall with problems.
    pub honeycomb: Option<&'a Layout>,
    /// `None` too if the bed is too small for a cell.
    pub plates: Option<&'a Plates>,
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
        RingId::Outline => "Contour".to_owned(),
        RingId::Hole(index) => format!("Trou {}", index + 1),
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
                whole_wall(ui, wall, facts.honeycomb, facts.plates);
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
            if ui.button("Supprimer").clicked() {
                selection::delete(wall, selected);
                *selection = None;
            }
        }
        if !problems.is_empty() {
            ui.separator();
            ui.strong("À corriger");
            for problem in problems {
                ui.colored_label(ui.visuals().error_fg_color, describe(*problem));
            }
        }
    }

    /// Returns a new selection if the edge was split.
    fn edge(&mut self, ui: &mut Ui, wall: &mut Wall, ring: RingId, i: usize) -> Option<Selection> {
        ui.heading("Arête");
        ui.weak(ring_name(ring));
        ui.add_space(8.0);
        let points = wall.ring_mut(ring);
        let (a, b) = (i, (i + 1) % points.len());
        let (fixed, moving) = if self.b_is_fixed { (b, a) } else { (a, b) };
        let mut span = points[fixed].distance(points[moving]);
        let mut angle = polygon::direction(points[fixed], points[moving]);
        let mut edited = false;
        Grid::new("edge").num_columns(2).show(ui, |ui| {
            ui.label("Longueur");
            edited |= ui.add(length(&mut span).range(0.1..=f64::MAX)).changed();
            ui.end_row();
            ui.label("Angle");
            let degrees = DragValue::new(&mut angle).speed(0.5).max_decimals(2);
            edited |= ui
                .add(degrees.suffix("°"))
                .on_hover_text("Par rapport à l'horizontale : 0° vers la droite, 90° vers le haut.")
                .changed();
            ui.end_row();
            ui.label("Extrémité fixe");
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
        ui.button("Ajouter un sommet au milieu").clicked().then(|| {
            let (start, end) = (points[a], points[b]);
            let middle = Point::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0);
            points.insert(a + 1, middle);
            Selection::Vertex(ring, a + 1)
        })
    }
}

fn whole_wall(ui: &mut Ui, wall: &mut Wall, honeycomb: Option<&Layout>, plates: Option<&Plates>) {
    ui.heading("Mur");
    ui.add_space(8.0);
    Grid::new("wall").num_columns(2).show(ui, |ui| {
        if let Some(bounds) = Bounds::of(wall.outline.iter().copied()) {
            ui.label("Largeur");
            ui.label(format!("{} mm", millimetres(bounds.width())));
            ui.end_row();
            ui.label("Hauteur");
            ui.label(format!("{} mm", millimetres(bounds.height())));
            ui.end_row();
        }
        ui.label("Surface");
        ui.label(format!("{:.2} m²", wall.area() / 1e6));
        ui.end_row();
        ui.label("Périmètre");
        ui.label(format!(
            "{} mm",
            millimetres(polygon::perimeter(&wall.outline))
        ));
        ui.end_row();
        ui.label("Sommets");
        ui.label(wall.outline.len().to_string());
        ui.end_row();
        ui.label("Trous");
        ui.label(wall.holes.len().to_string());
        ui.end_row();
    });
    ui.add_space(12.0);
    ui.heading("Nid d'abeille");
    ui.add_space(8.0);
    let mut origin = wall.lattice_origin;
    let shift = |value| {
        DragValue::new(value)
            .speed(0.1)
            .max_decimals(2)
            .suffix(" mm")
    };
    Grid::new("honeycomb").num_columns(2).show(ui, |ui| {
        let slides = "Fait glisser tout le nid d'abeille sous le contour.";
        ui.label("Décalage X");
        ui.add(shift(&mut origin.x)).on_hover_text(slides);
        ui.end_row();
        ui.label("Décalage Y");
        ui.add(shift(&mut origin.y)).on_hover_text(slides);
        ui.end_row();
        let count = |kind| match honeycomb {
            Some(layout) => layout.count(kind).to_string(),
            None => "—".to_owned(),
        };
        ui.label("Cellules entières");
        ui.label(count(Kind::Whole));
        ui.end_row();
        ui.label("Cellules coupées");
        ui.label(count(Kind::Cut));
        ui.end_row();
    });
    if origin != wall.lattice_origin {
        wall.lattice_origin = hex::reduce(origin);
    }
    ui.add_space(12.0);
    ui.heading("Plaques");
    ui.add_space(8.0);
    Grid::new("plates").num_columns(2).show(ui, |ui| {
        let usable = "Surface utile du plateau d'impression.";
        ui.label("Plateau, largeur");
        ui.add(length(&mut wall.bed.width).range(1.0..=2000.0))
            .on_hover_text(usable);
        ui.end_row();
        ui.label("Plateau, profondeur");
        ui.add(length(&mut wall.bed.depth).range(1.0..=2000.0))
            .on_hover_text(usable);
        ui.end_row();
        if let Some(plates) = plates {
            let block = plates.block;
            ui.label("Plaques");
            ui.label(plates.plates.len().to_string());
            ui.end_row();
            if let Some(smallest) = plates.plates.iter().map(|p| p.cells.len()).min() {
                ui.label("La plus petite");
                ui.label(format!("{smallest} cellules"))
                    .on_hover_text("Cellules entières et coupées confondues.");
                ui.end_row();
            }
            ui.label("Plaque entière");
            ui.label(format!("{} × {} cellules", block.columns, block.rows));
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
    match plates {
        Some(plates) if plates.block.turned => {
            ui.weak("Les plaques s'impriment tournées d'un quart de tour.");
        }
        None if honeycomb.is_some() => {
            let warning = "Le plateau est trop petit pour une seule cellule.";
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
    ui.heading("Photo de fond");
    ui.add_space(8.0);
    Grid::new("photo").num_columns(2).show(ui, |ui| {
        ui.label("Largeur");
        ui.add(length(&mut shown.width).range(1.0..=100_000.0))
            .on_hover_text("Largeur de la photo sur le mur : c'est son échelle.");
        ui.end_row();
        ui.label("X");
        ui.add(length(&mut shown.corner.x))
            .on_hover_text("Bord gauche de la photo.");
        ui.end_row();
        ui.label("Y");
        ui.add(length(&mut shown.corner.y))
            .on_hover_text("Bord bas de la photo.");
        ui.end_row();
        ui.label("Opacité");
        ui.add(Slider::new(&mut shown.opacity, 0.0..=1.0).show_value(false));
        ui.end_row();
    });
    ui.add_space(8.0);
    if ui.button("Retirer la photo").clicked() {
        *photo = None;
    }
}

fn hints(ui: &mut Ui) {
    ui.add_space(12.0);
    for hint in [
        "Glisser un sommet, une arête ou un trou pour le déplacer.",
        "Double-clic sur une arête : y ajouter un sommet.",
        "Cliquer un sommet ou une arête pour saisir ses cotes.",
        "Flèches : décaler la sélection. Suppr : la supprimer.",
        "Maj + glisser : faire glisser le nid d'abeille.",
        "Molette : zoom. Glisser dans le vide : déplacer la vue.",
    ] {
        ui.weak(hint);
    }
}

fn vertex(ui: &mut Ui, wall: &mut Wall, ring: RingId, i: usize) {
    ui.heading("Sommet");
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
        ui.label("Angle intérieur");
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
            .on_hover_text("Bord gauche du trou.");
        ui.end_row();
        ui.label("Y");
        ui.add(length(&mut corner.y))
            .on_hover_text("Bord bas du trou.");
        ui.end_row();
        ui.label("Largeur");
        ui.label(format!("{} mm", millimetres(bounds.width())));
        ui.end_row();
        ui.label("Hauteur");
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
            format!("{} : deux sommets voisins sont confondus.", ring_name(ring))
        }
        Problem::SelfTouching(ring) => {
            format!("{} : le tracé se croise ou se touche.", ring_name(ring))
        }
        Problem::HoleNotInside(index) => format!("Trou {} : il sort du mur.", index + 1),
        Problem::HolesTouch(first, second) => format!(
            "Trous {} et {} : ils se chevauchent ou se touchent.",
            first + 1,
            second + 1
        ),
    }
}
