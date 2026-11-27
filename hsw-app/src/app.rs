//! The planner's window: toolbar, drawing, inspector.

use crate::canvas::{Canvas, Scene, millimetres};
use crate::files::{Files, Kind};
use crate::history::History;
use crate::inspector::{Facts, Inspector};
use crate::photo::Photo;
use crate::selection::{self, Selection};
use crate::view3d::View3d;
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use hsw_core::Point;
use hsw_core::import::{self, ImportError};
use hsw_core::layout::Layout;
use hsw_core::plates::{self, Plates};
use hsw_core::polygon::Bounds;
use hsw_core::solid::{self, Part};
use hsw_core::{export, wall};
use wall::{LoadError, Problem, RingId, Wall, rectangle};

/// Where the wall is kept between sessions.
const STORAGE_KEY: &str = "wall";
const FILE_NAME: &str = "mur.json";
const THREE_MF_NAME: &str = "mur-3mf.zip";
const STL_NAME: &str = "mur-stl.zip";
const PLAN_NAME: &str = "plan-de-montage.svg";
/// The snap steps on offer, in millimetres. Zero is no snapping.
const SNAP_STEPS: [f64; 6] = [0.0, 1.0, 5.0, 10.0, 50.0, 100.0];
/// The side of a newly added hole.
const NEW_HOLE: f64 = 300.0;

const UNDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
const REDO: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);

/// What the middle of the window shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// The drawing, to edit.
    Plan,
    /// The plates as solids, to look at.
    Solid,
}

pub struct App {
    mode: Mode,
    view3d: View3d,
    wall: Wall,
    history: History<Wall>,
    selection: Option<Selection>,
    canvas: Canvas,
    inspector: Inspector,
    files: Files,
    snap: f64,
    /// The honeycomb over `laid_out`, which is the wall as it was when the
    /// cells were last worked out, and the plates it is split into.
    layout: Layout,
    plates: Option<Plates>,
    laid_out: Wall,
    show_honeycomb: bool,
    show_plates: bool,
    /// A photograph under the drawing. It lasts as long as the window: it is
    /// neither saved with the wall nor kept between sessions.
    photo: Option<Photo>,
    /// The last thing that went wrong with a file.
    complaint: Option<String>,
}

fn blank_wall() -> Wall {
    Wall::rectangle(2400.0, 1200.0)
}

fn snap_name(step: f64) -> String {
    if step == 0.0 {
        "aucune".to_owned()
    } else {
        format!("{step} mm")
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let stored = cc
            .storage
            .and_then(|storage| storage.get_string(STORAGE_KEY));
        let wall = stored
            .and_then(|json| Wall::from_json(&json).ok())
            .unwrap_or_else(blank_wall);
        let layout = Layout::of(&wall);
        Self {
            mode: Mode::Plan,
            view3d: View3d::new(cc.gl.as_deref()),
            history: History::new(&wall),
            plates: plates::split(&wall, &layout),
            layout,
            laid_out: wall.clone(),
            show_honeycomb: true,
            show_plates: true,
            wall,
            selection: None,
            canvas: Canvas::new(),
            inspector: Inspector::default(),
            files: Files::new(),
            snap: 10.0,
            photo: None,
            complaint: None,
        }
    }

    fn replace_wall(&mut self, wall: Wall) {
        self.wall = wall;
        self.canvas.frame_wall = true;
        self.complaint = None;
    }

    fn undo(&mut self) {
        self.history.undo(&mut self.wall);
    }

    fn redo(&mut self) {
        self.history.redo(&mut self.wall);
    }

    fn add_hole(&mut self) {
        let centre = self.canvas.view.centre;
        let corner = |centre: f64| selection::snap(centre - NEW_HOLE / 2.0, self.snap);
        let corner = Point::new(corner(centre.x), corner(centre.y));
        self.wall.holes.push(rectangle(corner, NEW_HOLE, NEW_HOLE));
        self.selection = Some(Selection::Hole(self.wall.holes.len() - 1));
    }

    /// The plates of the wall as it is this instant, ready to print.
    fn parts(&self) -> Vec<Part> {
        let layout = Layout::of(&self.wall);
        plates::split(&self.wall, &layout)
            .map(|plates| solid::parts(&self.wall, &layout, &plates))
            .unwrap_or_default()
    }

    fn receive_file(&mut self, ctx: &egui::Context) {
        let opened = match self.files.arrived() {
            Some(Ok(opened)) => opened,
            Some(Err(error)) => return self.complaint = Some(error),
            None => return,
        };
        let text = || String::from_utf8_lossy(&opened.bytes);
        let result = match opened.kind {
            Kind::Wall => Wall::from_json(&text())
                .map(|wall| self.replace_wall(wall))
                .map_err(|error| explain(&error)),
            Kind::Outline => {
                let is_dxf = opened.name.to_lowercase().ends_with(".dxf");
                let drawn = if is_dxf {
                    import::from_dxf(&text())
                } else {
                    import::from_svg(&text())
                };
                drawn
                    .map(|mut wall| {
                        // A drawing says nothing of the printer or the cells.
                        wall.bed = self.wall.bed;
                        wall.lattice_origin = self.wall.lattice_origin;
                        self.replace_wall(wall);
                    })
                    .map_err(|error| explain_import(&error))
            }
            Kind::Photo => {
                let wall = Bounds::of(self.wall.outline.iter().copied());
                let wall = wall.expect("a wall has an outline");
                Photo::load(ctx, &opened.bytes, wall)
                    .map(|photo| self.photo = Some(photo))
                    .map_err(|error| format!("Image illisible : {error}"))
            }
        };
        self.complaint = result.err();
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        // A number being typed owns the keyboard, its own undo included.
        if ctx.text_edit_focused() {
            return;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&REDO)) {
            self.redo();
        } else if ctx.input_mut(|i| i.consume_shortcut(&UNDO)) {
            self.undo();
        }
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        if pressed(Key::Escape) {
            self.selection = None;
        }
        let Some(selected) = self.selection.filter(|s| s.exists_in(&self.wall)) else {
            return;
        };
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            if selection::can_delete(&self.wall, selected) {
                selection::delete(&mut self.wall, selected);
                self.selection = None;
            }
            return;
        }
        let step = if self.snap > 0.0 { self.snap } else { 1.0 };
        for (key, x, y) in [
            (Key::ArrowLeft, -step, 0.0),
            (Key::ArrowRight, step, 0.0),
            (Key::ArrowUp, 0.0, step),
            (Key::ArrowDown, 0.0, -step),
        ] {
            if pressed(key) {
                let original = self.wall.ring(selected.ring()).to_vec();
                selection::move_from(&mut self.wall, selected, &original, Point::new(x, y), 0.0);
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let printable = self.plates.as_ref().is_some_and(|p| !p.plates.is_empty())
                && self.wall.problems().is_empty();
            ui.menu_button("Fichier", |ui| {
                if ui.button("Nouveau").clicked() {
                    self.replace_wall(blank_wall());
                }
                if ui.button("Ouvrir…").clicked() {
                    self.files.open(ui.ctx(), Kind::Wall);
                }
                if ui.button("Enregistrer…").clicked() {
                    let json = self.wall.to_json().into_bytes();
                    self.files.save(ui.ctx(), FILE_NAME, json);
                }
                ui.separator();
                if ui.button("Importer un contour (SVG, DXF)…").clicked() {
                    self.files.open(ui.ctx(), Kind::Outline);
                }
                if ui.button("Photo de fond (JPEG, PNG)…").clicked() {
                    self.files.open(ui.ctx(), Kind::Photo);
                }
            });
            ui.add_enabled_ui(printable, |ui| {
                ui.menu_button("Exporter", |ui| {
                    if ui
                        .button("3MF : un fichier par plaque, dans un zip…")
                        .clicked()
                    {
                        let file = export::three_mf_archive(&self.parts());
                        self.files.save(ui.ctx(), THREE_MF_NAME, file);
                    }
                    if ui
                        .button("STL : un fichier par plaque, dans un zip…")
                        .clicked()
                    {
                        let file = export::stl_archive(&self.parts());
                        self.files.save(ui.ctx(), STL_NAME, file);
                    }
                    if ui.button("Plan de montage numéroté (SVG)…").clicked() {
                        let layout = Layout::of(&self.wall);
                        if let Some(plates) = plates::split(&self.wall, &layout) {
                            let plan = export::assembly_plan(&self.wall, &layout, &plates);
                            self.files.save(ui.ctx(), PLAN_NAME, plan.into_bytes());
                        }
                    }
                });
            });
            ui.separator();
            let undo = ui.add_enabled(self.history.can_undo(), egui::Button::new("Annuler"));
            if undo.clicked() {
                self.undo();
            }
            let redo = ui.add_enabled(self.history.can_redo(), egui::Button::new("Rétablir"));
            if redo.clicked() {
                self.redo();
            }
            ui.separator();
            if ui.button("Ajouter un trou").clicked() {
                self.add_hole();
            }
            if ui.button("Cadrer").clicked() {
                self.canvas.frame_wall = true;
                self.view3d.face_wall();
            }
            ui.separator();
            ui.selectable_value(&mut self.mode, Mode::Plan, "2D");
            ui.selectable_value(&mut self.mode, Mode::Solid, "3D");
            ui.checkbox(&mut self.show_honeycomb, "Nid d'abeille");
            ui.add_enabled_ui(self.show_honeycomb, |ui| {
                ui.checkbox(&mut self.show_plates, "Plaques");
            });
            ui.separator();
            ui.label("Aimantation");
            egui::ComboBox::from_id_salt("snap")
                .selected_text(snap_name(self.snap))
                .show_ui(ui, |ui| {
                    for step in SNAP_STEPS {
                        ui.selectable_value(&mut self.snap, step, snap_name(step));
                    }
                });
        });
    }

    fn status(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(complaint) = &self.complaint {
                ui.colored_label(ui.visuals().error_fg_color, complaint);
            } else if let Some(p) = self.canvas.pointer {
                ui.monospace(format!("x {}   y {}", millimetres(p.x), millimetres(p.y)));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(format!("grille {} mm", self.canvas.view.grid_step()));
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive_file(&ctx);
        self.keyboard(&ctx);

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status(ui));

        // Anything above may have swapped the wall for another.
        self.selection = self.selection.filter(|s| s.exists_in(&self.wall));
        let problems = self.wall.problems();
        if self.wall != self.laid_out {
            self.layout = Layout::of(&self.wall);
            self.plates = plates::split(&self.wall, &self.layout);
            self.laid_out = self.wall.clone();
        }
        // A wall that crosses itself has no inside to put cells in.
        let honeycomb = problems.is_empty().then_some(&self.layout);
        let plates = self.plates.as_ref().filter(|_| honeycomb.is_some());
        egui::Panel::right("inspector")
            .resizable(false)
            .exact_size(250.0)
            .show(ui, |ui| {
                ui.add_space(6.0);
                let facts = Facts {
                    problems: &problems,
                    honeycomb,
                    plates,
                };
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.inspector.show(
                        ui,
                        &mut self.wall,
                        &mut self.selection,
                        &mut self.photo,
                        &facts,
                    );
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| match (self.mode, plates) {
                (Mode::Solid, Some(plates)) => {
                    self.view3d.show(ui, &self.wall, &self.layout, plates);
                }
                (Mode::Solid, None) => {
                    ui.centered_and_justified(|ui| {
                        ui.label("Rien à montrer en 3D tant que le mur n'a pas de plaques.");
                    });
                }
                (Mode::Plan, _) => {
                    let faulty: Vec<RingId> = problems.iter().flat_map(rings_of).collect();
                    let scene = Scene {
                        snap: self.snap,
                        faulty: &faulty,
                        honeycomb: honeycomb.filter(|_| self.show_honeycomb),
                        plates: plates.filter(|_| self.show_plates),
                        photo: self.photo.as_ref(),
                    };
                    self.canvas
                        .show(ui, &mut self.wall, &mut self.selection, &scene);
                }
            });
        if self.wall != self.laid_out {
            // What was drawn is already out of date.
            ctx.request_repaint();
        }

        let at_rest = !ctx.input(|i| i.pointer.any_down()) && !ctx.text_edit_focused();
        if at_rest {
            self.history.settle(&self.wall);
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            self.view3d.destroy(gl);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(STORAGE_KEY, self.wall.to_json());
    }
}

/// The rings a problem is about.
fn rings_of(problem: &Problem) -> Vec<RingId> {
    match *problem {
        Problem::RepeatedPoint(ring) | Problem::SelfTouching(ring) => vec![ring],
        Problem::HoleNotInside(index) => vec![RingId::Hole(index)],
        Problem::HolesTouch(first, second) => vec![RingId::Hole(first), RingId::Hole(second)],
    }
}

fn explain_import(error: &ImportError) -> String {
    match error {
        ImportError::Unreadable(detail) => format!("Dessin illisible : {detail}"),
        ImportError::Unsupported(what) => {
            format!("Ce dessin utilise ce que l'import ne sait pas lire : {what}.")
        }
        ImportError::NoShape => {
            "Ce dessin ne contient aucune forme fermée faite de segments.".to_owned()
        }
    }
}

fn explain(error: &LoadError) -> String {
    match error {
        LoadError::Unreadable(detail) => format!("Fichier illisible : {detail}"),
        LoadError::NotAWall => "Ce fichier n'est pas un mur Honeycomb Wall.".to_owned(),
        LoadError::NewerVersion(version) => {
            format!("Ce fichier vient d'une version plus récente du programme (format {version}).")
        }
        LoadError::BadBed => {
            "Ce fichier décrit un plateau d'impression sans dimensions.".to_owned()
        }
        LoadError::BadRing => "Ce fichier contient un contour de moins de trois points.".to_owned(),
    }
}
