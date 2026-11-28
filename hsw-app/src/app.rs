//! The planner's window: toolbar, drawing, inspector.

use crate::canvas::{Canvas, Drawn, Scene, millimetres};
use crate::files::{Files, Kind};
use crate::history::History;
use crate::inspector::{Facts, Inspector};
use crate::photo::Photo;
use crate::selection::{self, Selection};
use crate::view3d::View3d;
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use hsw_core::Point;
use hsw_core::import::{self, ImportError};
use hsw_core::plan::Plan;
use hsw_core::ring;
use hsw_core::solid::{self, Part};
use hsw_core::{export, wall};
use wall::{Fill, LoadError, Problem, RingId, Wall, rectangle};

/// Where the wall is kept between sessions.
const STORAGE_KEY: &str = "wall";
const FILE_NAME: &str = "wall.json";
const THREE_MF_NAME: &str = "wall-3mf.zip";
const STL_NAME: &str = "wall-stl.zip";
const PLAN_NAME: &str = "assembly-plan.svg";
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
    /// The cells and plates of `laid_out`, which is the wall as it was when
    /// they were last worked out.
    plan: Plan,
    /// The Voronoi decoration cut into triangles to paint; empty for a
    /// honeycomb, whose cells are painted one by one.
    decoration: Vec<Drawn>,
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
        "none".to_owned()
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
        let plan = Plan::of(&wall);
        Self {
            mode: Mode::Plan,
            view3d: View3d::new(cc.gl.as_deref()),
            history: History::new(&wall),
            decoration: decoration(&plan),
            plan,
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

    /// A new hole in the middle of what the drawing shows: square, or round.
    fn add_hole(&mut self, round: bool) {
        let centre = self.canvas.view.centre;
        let corner = |centre: f64| selection::snap(centre - NEW_HOLE / 2.0, self.snap);
        let corner = Point::new(corner(centre.x), corner(centre.y));
        self.wall.holes.push(if round {
            let half = Point::new(NEW_HOLE / 2.0, NEW_HOLE / 2.0);
            ring::circle(corner + half, NEW_HOLE)
        } else {
            rectangle(corner, NEW_HOLE, NEW_HOLE)
        });
        self.selection = Some(Selection::Hole(self.wall.holes.len() - 1));
    }

    /// The plates of the wall as it is this instant, ready to print.
    fn parts(&self) -> Vec<Part> {
        Plan::of(&self.wall).parts(&self.wall)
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
                let wall = self.wall.bounds().expect("a wall has an outline");
                Photo::load(ctx, &opened.bytes, wall)
                    .map(|photo| self.photo = Some(photo))
                    .map_err(|error| format!("Unreadable picture: {error}"))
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
            let printable = self.plan.plate_count().is_some_and(|count| count > 0)
                && self.wall.problems().is_empty();
            ui.menu_button("File", |ui| {
                if ui.button("New").clicked() {
                    self.replace_wall(blank_wall());
                }
                if ui.button("Open…").clicked() {
                    self.files.open(ui.ctx(), Kind::Wall);
                }
                if ui.button("Save…").clicked() {
                    let json = self.wall.to_json().into_bytes();
                    self.files.save(ui.ctx(), FILE_NAME, json);
                }
                ui.separator();
                if ui.button("Import an outline (SVG, DXF)…").clicked() {
                    self.files.open(ui.ctx(), Kind::Outline);
                }
                if ui.button("Background photo (JPEG, PNG)…").clicked() {
                    self.files.open(ui.ctx(), Kind::Photo);
                }
            });
            ui.add_enabled_ui(printable, |ui| {
                ui.menu_button("Export", |ui| {
                    if ui.button("3MF: one file per plate, in a zip…").clicked() {
                        let file = export::three_mf_archive(&self.parts());
                        self.files.save(ui.ctx(), THREE_MF_NAME, file);
                    }
                    if ui.button("STL: one file per plate, in a zip…").clicked() {
                        let file = export::stl_archive(&self.parts());
                        self.files.save(ui.ctx(), STL_NAME, file);
                    }
                    if ui.button("Numbered assembly plan (SVG)…").clicked() {
                        let pieces = Plan::of(&self.wall).pieces(&self.wall);
                        let plan = export::assembly_plan(&self.wall, &pieces);
                        self.files.save(ui.ctx(), PLAN_NAME, plan.into_bytes());
                    }
                });
            });
            ui.separator();
            let undo = ui.add_enabled(self.history.can_undo(), egui::Button::new("Undo"));
            if undo.clicked() {
                self.undo();
            }
            let redo = ui.add_enabled(self.history.can_redo(), egui::Button::new("Redo"));
            if redo.clicked() {
                self.redo();
            }
            ui.separator();
            if ui.button("Add a hole").clicked() {
                self.add_hole(false);
            }
            if ui.button("Add a round hole").clicked() {
                self.add_hole(true);
            }
            if ui.button("Fit").clicked() {
                self.canvas.frame_wall = true;
                self.view3d.face_wall();
            }
            ui.separator();
            ui.selectable_value(&mut self.mode, Mode::Plan, "2D");
            ui.selectable_value(&mut self.mode, Mode::Solid, "3D");
            let pattern = match self.wall.fill {
                Fill::Honeycomb => "Honeycomb",
                Fill::Voronoi => "Voronoi",
            };
            ui.checkbox(&mut self.show_honeycomb, pattern);
            ui.add_enabled_ui(self.show_honeycomb, |ui| {
                ui.checkbox(&mut self.show_plates, "Printer plate");
            });
            ui.separator();
            ui.label("Snap");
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
                ui.weak(format!("grid {} mm", self.canvas.view.grid_step()));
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
            self.plan = Plan::of(&self.wall);
            self.decoration = decoration(&self.plan);
            self.laid_out = self.wall.clone();
        }
        // A wall that crosses itself has no inside to put cells in.
        let plan = problems.is_empty().then_some(&self.plan);
        egui::Panel::right("inspector")
            .resizable(false)
            .exact_size(250.0)
            .show(ui, |ui| {
                ui.add_space(6.0);
                let facts = Facts {
                    problems: &problems,
                    plan,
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
            .show(ui, |ui| {
                let has_plates = plan.is_some_and(|plan| plan.plate_count().unwrap_or(0) > 0);
                match (self.mode, plan) {
                    (Mode::Solid, Some(plan)) if has_plates => {
                        // The wall the plan is of: the side panel may just
                        // have changed the wall itself, and the plan follows
                        // on the next frame.
                        self.view3d.show(ui, &self.laid_out, plan);
                    }
                    (Mode::Solid, _) => {
                        ui.centered_and_justified(|ui| {
                            ui.label("Nothing to show in 3D until the wall has plates.");
                        });
                    }
                    (Mode::Plan, _) => {
                        let faulty: Vec<RingId> = problems.iter().flat_map(rings_of).collect();
                        let shown = plan.filter(|_| self.show_honeycomb);
                        let (honeycomb, plates) = match shown {
                            Some(Plan::Honeycomb { layout, plates }) => {
                                (Some(layout), plates.as_ref().filter(|_| self.show_plates))
                            }
                            _ => (None, None),
                        };
                        let is_voronoi = matches!(shown, Some(Plan::Voronoi { .. }));
                        let scene = Scene {
                            snap: self.snap,
                            faulty: &faulty,
                            honeycomb,
                            plates,
                            decoration: is_voronoi.then_some(self.decoration.as_slice()),
                            numbered: self.show_plates,
                            periodic: self.wall.fill == Fill::Honeycomb,
                            photo: self.photo.as_ref(),
                        };
                        self.canvas
                            .show(ui, &mut self.wall, &mut self.selection, &scene);
                    }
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

/// The plates of a Voronoi decoration cut into triangles to paint.
fn decoration(plan: &Plan) -> Vec<Drawn> {
    let Plan::Voronoi {
        plates: Some(plates),
        ..
    } = plan
    else {
        return Vec::new();
    };
    plates
        .iter()
        .map(|plate| Drawn {
            triangles: plate.material.iter().flat_map(solid::triangles).collect(),
            middle: plate.middle,
            bounds: plate.bounds,
            shade: (plate.block.0 + plate.block.1).rem_euclid(2) as usize,
        })
        .collect()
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
        ImportError::Unreadable(detail) => format!("Unreadable drawing: {detail}"),
        ImportError::Unsupported(what) => {
            format!("This drawing uses something the import cannot read: {what}.")
        }
        ImportError::NoShape => {
            "This drawing has no closed shape made of straight segments.".to_owned()
        }
    }
}

fn explain(error: &LoadError) -> String {
    match error {
        LoadError::Unreadable(detail) => format!("Unreadable file: {detail}"),
        LoadError::NotAWall => "This file is not a Honeycomb Wall wall.".to_owned(),
        LoadError::NewerVersion(version) => {
            format!("This file comes from a newer version of the program (format {version}).")
        }
        LoadError::BadVoronoi => {
            "This file describes a Voronoi decoration with a size missing.".to_owned()
        }
        LoadError::BadBed => "This file describes a printer bed with no size.".to_owned(),
        LoadError::BadRing => "This file has an outline of fewer than three points.".to_owned(),
    }
}
