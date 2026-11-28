//! The drawing: the wall seen flat, and editing it with the pointer.

use crate::photo::Photo;
use crate::selection::{self, Selection, pick};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Ui,
};
use hsw_core::Point;
use hsw_core::dims::{PITCH, PLATE_THICKNESS, bore_across_flats};
use hsw_core::hex;
use hsw_core::layout::{Kind, Layout};
use hsw_core::plates::Plates;
use hsw_core::polygon::{self, Bounds};
use hsw_core::ring::{self, Corner};
use hsw_core::wall::{RingId, Wall};

/// How near the pointer must come to a point or an edge to take it, in pixels.
const REACH: f64 = 8.0;
/// Room left round the wall when it is framed, in pixels.
const MARGIN: f32 = 70.0;
/// Edges shorter than this on screen are not labelled with their length,
/// and have no handle to bend them by.
const SHORTEST_LABELLED: f32 = 46.0;
/// Half the width of the handle in the middle of an edge, in pixels.
const HANDLE: f32 = 4.5;
/// Cells smaller than this on screen are not drawn: they would be a blur.
const SMALLEST_CELL: f32 = 2.5;
/// Cells at least this large on screen have the joints between plates drawn.
const JOINTED_CELL: f32 = 4.0;
/// Plates narrower than this on screen are not numbered.
const SMALLEST_NUMBERED: f32 = 36.0;
/// Cells at least this large on screen get the outline of their tile drawn
/// where the wall cuts them.
const OUTLINED_CELL: f32 = 8.0;

/// Which part of the wall the window shows.
///
/// The wall has y up and the screen has y down; this is the only place that
/// knows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The point of the wall at the middle of the canvas.
    pub centre: Point,
    /// Pixels per millimetre.
    pub scale: f64,
}

impl View {
    pub fn to_screen(self, rect: Rect, p: Point) -> Pos2 {
        let middle = rect.center();
        Pos2::new(
            middle.x + ((p.x - self.centre.x) * self.scale) as f32,
            middle.y - ((p.y - self.centre.y) * self.scale) as f32,
        )
    }

    pub fn to_wall(self, rect: Rect, pos: Pos2) -> Point {
        let middle = rect.center();
        Point::new(
            self.centre.x + f64::from(pos.x - middle.x) / self.scale,
            self.centre.y - f64::from(pos.y - middle.y) / self.scale,
        )
    }

    /// Shows all of `bounds`, as large as the canvas allows.
    pub fn frame(&mut self, rect: Rect, bounds: Bounds) {
        let room = (rect.size() - egui::Vec2::splat(2.0 * MARGIN)).max(egui::Vec2::splat(50.0));
        let scale = (f64::from(room.x) / bounds.width()).min(f64::from(room.y) / bounds.height());
        if scale.is_finite() && scale > 0.0 {
            self.scale = scale;
        }
        self.centre = bounds.centre();
    }

    /// Zooms by `factor`, keeping the wall still under `pos`.
    pub fn zoom_about(&mut self, rect: Rect, pos: Pos2, factor: f64) {
        let before = self.to_wall(rect, pos);
        self.scale = (self.scale * factor).clamp(0.005, 100.0);
        let after = self.to_wall(rect, pos);
        self.centre = self.centre + (before - after);
    }

    /// The spacing of the fine grid lines: the power of ten, in millimetres,
    /// that keeps them comfortably apart on screen.
    pub fn grid_step(self) -> f64 {
        let mut step = 1.0;
        while step * self.scale < 8.0 {
            step *= 10.0;
        }
        step
    }
}

enum Drag {
    /// Sliding the view.
    Pan,
    /// Moving the selection: where the pointer took it, and its ring as it
    /// was then.
    Move { press: Point, original: Vec<Corner> },
    /// Bending an edge by the handle in its middle.
    Bend { ring: RingId, edge: usize },
    /// Sliding the honeycomb under the wall: where the pointer took it, and
    /// the lattice origin as it was then.
    Slide { press: Point, original: Point },
}

/// A plate of the Voronoi decoration, ready to paint.
pub struct Drawn {
    /// Its struts, as triangles.
    pub triangles: Vec<[Point; 3]>,
    /// Where its number goes.
    pub middle: Point,
    pub bounds: Bounds,
    /// 0 or 1, alternating between neighbouring plates.
    pub shade: usize,
}

/// What is drawn besides the wall itself, and how it is edited.
pub struct Scene<'a> {
    /// The grid dragged points land on, in millimetres; zero for none.
    pub snap: f64,
    /// The rings to show as being in error.
    pub faulty: &'a [RingId],
    pub honeycomb: Option<&'a Layout>,
    /// Drawn only over a honeycomb.
    pub plates: Option<&'a Plates>,
    /// The Voronoi decoration, in place of a honeycomb.
    pub decoration: Option<&'a [Drawn]>,
    /// Whether the decoration's plates are told apart and numbered.
    pub numbered: bool,
    /// Whether sliding the pattern by one cell changes nothing, as is true
    /// of the honeycomb: the offset is then kept within one cell.
    pub periodic: bool,
    /// Drawn under everything.
    pub photo: Option<&'a Photo>,
}

pub struct Canvas {
    pub view: View,
    /// Set to have the wall framed on the next frame.
    pub frame_wall: bool,
    /// Where on the wall the pointer is, if it is over the canvas.
    pub pointer: Option<Point>,
    drag: Option<Drag>,
}

impl Canvas {
    pub fn new() -> Self {
        Self {
            view: View {
                centre: Point::new(0.0, 0.0),
                scale: 0.25,
            },
            frame_wall: true,
            pointer: None,
            drag: None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        wall: &mut Wall,
        selection: &mut Option<Selection>,
        scene: &Scene,
    ) {
        let snap = scene.snap;
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;

        if std::mem::take(&mut self.frame_wall)
            && let Some(bounds) = wall.bounds()
        {
            self.view.frame(rect, bounds);
        }
        if let Some(pos) = response.hover_pos() {
            let (pinch, wheel) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.y));
            let factor = f64::from(pinch) * (f64::from(wheel) * 0.004).exp();
            if factor != 1.0 {
                self.view.zoom_about(rect, pos, factor);
            }
        }

        let view = self.view;
        let reach = REACH / view.scale;
        self.pointer = response.hover_pos().map(|pos| view.to_wall(rect, pos));
        let under_pointer = self.pointer.and_then(|p| pick(wall, p, reach));
        // A point wins over the handle of an edge that ends there.
        let shortest = f64::from(SHORTEST_LABELLED) / view.scale;
        let handle_at = |wall: &Wall, p: Point| match pick(wall, p, reach) {
            Some(Selection::Vertex(..)) => None,
            _ => selection::bend_handle(wall, p, reach, shortest),
        };
        let handle = self.pointer.and_then(|p| handle_at(wall, p));

        if response.drag_started() {
            let press = ui
                .input(|i| i.pointer.press_origin())
                .map(|pos| view.to_wall(rect, pos))
                .filter(|_| response.drag_started_by(PointerButton::Primary));
            let taken = press.and_then(|p| pick(wall, p, reach).map(|s| (p, s)));
            let bent = press.and_then(|p| handle_at(wall, p));
            let shift = ui.input(|i| i.modifiers.shift);
            self.drag = Some(match (press, bent, taken) {
                (Some(press), _, _) if shift => Drag::Slide {
                    press,
                    original: wall.lattice_origin,
                },
                (_, Some((ring, edge)), _) => {
                    *selection = Some(Selection::Edge(ring, edge));
                    Drag::Bend { ring, edge }
                }
                (_, _, Some((press, taken))) => {
                    *selection = Some(taken);
                    Drag::Move {
                        press,
                        original: wall.ring(taken.ring()).to_vec(),
                    }
                }
                _ => Drag::Pan,
            });
        }
        if response.dragged() {
            match &self.drag {
                Some(Drag::Pan) => {
                    let moved = response.drag_delta();
                    self.view.centre.x -= f64::from(moved.x) / view.scale;
                    self.view.centre.y += f64::from(moved.y) / view.scale;
                }
                Some(Drag::Move { press, original }) => {
                    if let (Some(moving), Some(pos)) = (*selection, response.interact_pointer_pos())
                    {
                        let by = view.to_wall(rect, pos) - *press;
                        selection::move_from(wall, moving, original, by, snap);
                    }
                }
                Some(Drag::Bend { ring, edge }) => {
                    if let Some(pos) = response.interact_pointer_pos()
                        && *edge < wall.ring(*ring).len()
                    {
                        selection::bend_to(wall, *ring, *edge, view.to_wall(rect, pos), snap);
                    }
                }
                Some(Drag::Slide { press, original }) => {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let by = view.to_wall(rect, pos) - *press;
                        let slid = *original + by;
                        wall.lattice_origin = if scene.periodic {
                            hex::reduce(slid)
                        } else {
                            slid
                        };
                    }
                }
                None => {}
            }
        }
        if response.drag_stopped() {
            self.drag = None;
        }

        if response.double_clicked() {
            if let (Some(Selection::Edge(ring, i)), Some(p)) = (under_pointer, self.pointer) {
                let new = selection::split_edge(wall, ring, i, p, snap);
                *selection = Some(Selection::Vertex(ring, new));
            }
        } else if response.clicked() {
            *selection = under_pointer;
        }

        if self.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if under_pointer.is_some() || handle.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }

        let dragging = self.drag.is_some();
        let highlighted = under_pointer.filter(|_| !dragging);
        let handle = match self.drag {
            Some(Drag::Bend { ring, edge }) => Some((ring, edge)),
            _ => handle.filter(|_| !dragging),
        };
        Painting {
            painter: &painter,
            rect,
            view: self.view,
            palette: Palette::of(ui.visuals()),
        }
        .paint(wall, *selection, highlighted, handle, scene);
    }
}

struct Palette {
    background: Color32,
    ink: Color32,
    faint: Color32,
    accent: Color32,
    fault: Color32,
    cut: Color32,
}

impl Palette {
    fn of(visuals: &egui::Visuals) -> Self {
        Self {
            background: visuals.extreme_bg_color,
            ink: visuals.strong_text_color(),
            faint: visuals.text_color(),
            accent: visuals.hyperlink_color,
            fault: visuals.error_fg_color,
            cut: visuals.warn_fg_color,
        }
    }
}

struct Painting<'a> {
    painter: &'a egui::Painter,
    rect: Rect,
    view: View,
    palette: Palette,
}

impl Painting<'_> {
    fn paint(
        &self,
        wall: &Wall,
        selection: Option<Selection>,
        highlighted: Option<Selection>,
        handle: Option<(RingId, usize)>,
        scene: &Scene,
    ) {
        let faulty = scene.faulty;
        self.painter
            .rect_filled(self.rect, 0.0, self.palette.background);
        if let Some(photo) = scene.photo {
            let on_wall = photo.bounds();
            // The screen's top-left is the wall's top-left: least x, most y.
            let top_left = self.screen(Point::new(on_wall.min.x, on_wall.max.y));
            let bottom_right = self.screen(Point::new(on_wall.max.x, on_wall.min.y));
            let whole_picture = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            self.painter.image(
                photo.texture.id(),
                Rect::from_min_max(top_left, bottom_right),
                whole_picture,
                Color32::WHITE.gamma_multiply(photo.opacity),
            );
        }
        self.grid();
        if let Some(decoration) = scene.decoration {
            self.decoration(decoration, scene.numbered);
        }
        if let Some(layout) = scene.honeycomb {
            self.honeycomb(layout, scene.plates);
            if let Some(plates) = scene.plates {
                self.joints(layout, plates);
            }
        }
        let traced = wall.traced();
        for ((id, ring), traced) in wall.rings().zip(&traced) {
            let whole_ring = |s: Option<Selection>| s.is_some() && s == hole_selection(id);
            let colour = if faulty.contains(&id) {
                self.palette.fault
            } else if whole_ring(selection) {
                self.palette.accent
            } else {
                self.palette.ink
            };
            let width = match id {
                RingId::Outline => 2.0,
                RingId::Hole(_) if whole_ring(selection) || whole_ring(highlighted) => 2.5,
                RingId::Hole(_) => 1.5,
            };
            let points = traced.iter().map(|&p| self.screen(p)).collect();
            self.painter
                .add(egui::Shape::closed_line(points, Stroke::new(width, colour)));
            let material_on_left = (polygon::signed_area(traced) >= 0.0) == (id == RingId::Outline);
            self.lengths(id, ring, material_on_left, selection);
        }
        for (shown, emphasis) in [(highlighted, 0.6), (selection, 1.0)] {
            match shown {
                Some(Selection::Edge(ring, i)) => {
                    let side = ring::side(wall.ring(ring), i);
                    let mut points: Vec<Pos2> =
                        side.points().into_iter().map(|p| self.screen(p)).collect();
                    points.push(self.screen(side.b));
                    let stroke = Stroke::new(4.0, self.palette.accent.gamma_multiply(emphasis));
                    self.painter.add(egui::Shape::line(points, stroke));
                }
                Some(Selection::Vertex(ring, i)) => {
                    let colour = self.palette.accent.gamma_multiply(emphasis);
                    self.painter
                        .circle_filled(self.screen(wall.ring(ring)[i].at), 7.0, colour);
                }
                _ => {}
            }
        }
        for (id, ring) in wall.rings() {
            for (i, side) in ring::sides(ring).enumerate() {
                let at = self.screen(side.a);
                self.painter.circle_filled(at, 3.5, self.palette.background);
                self.painter
                    .circle_stroke(at, 3.5, Stroke::new(1.5, self.palette.ink));
                if side.length() * self.view.scale >= f64::from(SHORTEST_LABELLED) {
                    self.handle(self.screen(side.middle()), handle == Some((id, i)));
                }
            }
        }
        if let Some(Selection::Edge(ring, i)) = selection {
            let side = ring::side(wall.ring(ring), i);
            let (from, to) = (self.screen(side.a), self.screen(side.b));
            let along = (to - from).normalized() * 16.0;
            self.label(from - along, "A", self.palette.accent);
            self.label(to + along, "B", self.palette.accent);
        }
    }

    fn screen(&self, p: Point) -> Pos2 {
        self.view.to_screen(self.rect, p)
    }

    /// The handle an edge is bent by: a small diamond in its middle.
    fn handle(&self, at: Pos2, taken: bool) {
        let corners = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)]
            .map(|(x, y)| at + egui::Vec2::new(x, y) * HANDLE)
            .to_vec();
        let (fill, line) = if taken {
            (self.palette.accent, self.palette.accent)
        } else {
            (self.palette.background, self.palette.faint)
        };
        self.painter.add(egui::Shape::convex_polygon(
            corners,
            fill,
            Stroke::new(1.0, line),
        ));
    }

    fn label(&self, at: Pos2, text: impl ToString, colour: Color32) {
        let font = FontId::proportional(12.0);
        self.painter
            .text(at, Align2::CENTER_CENTER, text, font, colour);
    }

    /// Grid lines every step, stronger every ten steps, strongest through the
    /// origin.
    fn grid(&self) {
        let step = self.view.grid_step();
        let low = self.view.to_wall(self.rect, self.rect.left_bottom());
        let high = self.view.to_wall(self.rect, self.rect.right_top());
        let lines = |from: f64, to: f64| (from / step).ceil() as i64..=(to / step).floor() as i64;
        let strength = |n: i64| match n {
            0 => 0.45,
            n if n % 10 == 0 => 0.22,
            _ => 0.11,
        };
        let stroke = |n: i64| Stroke::new(1.0, self.palette.faint.gamma_multiply(strength(n)));
        for n in lines(low.x, high.x) {
            let x = self.screen(Point::new(n as f64 * step, 0.0)).x;
            self.painter.vline(x, self.rect.y_range(), stroke(n));
        }
        for n in lines(low.y, high.y) {
            let y = self.screen(Point::new(0.0, n as f64 * step)).y;
            self.painter.hline(self.rect.x_range(), y, stroke(n));
        }
    }

    /// Each cell as the opening an insert goes into, seen from the room.
    /// Cells the wall cuts are in another colour and, close up, show the
    /// outline of the whole tile, so that what is lost to the cut can be seen.
    ///
    /// With plates, neighbouring plates alternate between two shades.
    fn honeycomb(&self, layout: &Layout, plates: Option<&Plates>) {
        let size = (PITCH * self.view.scale) as f32;
        if size < SMALLEST_CELL {
            return;
        }
        let visible = self.rect.expand(size);
        let opening = bore_across_flats(PLATE_THICKNESS);
        let whole = [0.45, 0.25].map(|shade| self.palette.accent.gamma_multiply(shade));
        let cut = self.palette.cut.gamma_multiply(0.45);
        let shade = |placed: &hsw_core::layout::Placed| {
            let plate = plates.and_then(|plates| {
                let index = plates.plate_of(placed.cell)?;
                Some(plates.plates[index].block)
            });
            plate.map_or(0, |(column, row)| (column + row).rem_euclid(2) as usize)
        };
        let mut openings = egui::Mesh::default();
        for placed in &layout.cells {
            let centre = layout.centre(placed.cell);
            if !visible.contains(self.screen(centre)) {
                continue;
            }
            let colour = match placed.kind {
                Kind::Whole => whole[shade(placed)],
                Kind::Cut => cut,
            };
            let first = openings.vertices.len() as u32;
            for corner in hex::regular_hexagon(centre, opening) {
                openings.colored_vertex(self.screen(corner), colour);
            }
            for k in 1..5 {
                openings.add_triangle(first, first + k, first + k + 1);
            }
            if placed.kind == Kind::Cut && size >= OUTLINED_CELL {
                let tile = layout.tile(placed.cell).map(|p| self.screen(p));
                let stroke = Stroke::new(1.0, self.palette.cut);
                self.painter
                    .add(egui::Shape::closed_line(tile.to_vec(), stroke));
            }
        }
        self.painter.add(openings);
    }

    /// The struts of the Voronoi decoration. With `numbered`, neighbouring
    /// plates alternate between two shades and each carries its number.
    fn decoration(&self, plates: &[Drawn], numbered: bool) {
        let shades = [0.85, 0.5].map(|shade| self.palette.accent.gamma_multiply(shade));
        let mut struts = egui::Mesh::default();
        for plate in plates {
            let (low, high) = (self.screen(plate.bounds.min), self.screen(plate.bounds.max));
            if !self.rect.intersects(Rect::from_two_pos(low, high)) {
                continue;
            }
            let colour = shades[if numbered { plate.shade } else { 0 }];
            for triangle in &plate.triangles {
                let first = struts.vertices.len() as u32;
                for &corner in triangle {
                    struts.colored_vertex(self.screen(corner), colour);
                }
                struts.add_triangle(first, first + 1, first + 2);
            }
        }
        self.painter.add(struts);
        if !numbered {
            return;
        }
        for (index, plate) in plates.iter().enumerate() {
            let (low, high) = (self.screen(plate.bounds.min), self.screen(plate.bounds.max));
            if high.x - low.x >= SMALLEST_NUMBERED && low.y - high.y >= SMALLEST_NUMBERED {
                let font = FontId::proportional(15.0);
                let number = (index + 1).to_string();
                let at = self.screen(plate.middle);
                self.painter
                    .text(at, Align2::CENTER_CENTER, number, font, self.palette.ink);
            }
        }
    }

    /// The zigzag where one plate ends and the next begins, and each plate's
    /// number.
    fn joints(&self, layout: &Layout, plates: &Plates) {
        let size = (PITCH * self.view.scale) as f32;
        if size < JOINTED_CELL {
            return;
        }
        let visible = self.rect.expand(size);
        let stroke = Stroke::new(2.0, self.palette.ink);
        for (index, plate) in plates.plates.iter().enumerate() {
            for placed in &plate.cells {
                if !visible.contains(self.screen(layout.centre(placed.cell))) {
                    continue;
                }
                let tile = layout.tile(placed.cell);
                // Each joint from one side only: the first three neighbours.
                for (k, neighbour) in placed.cell.neighbours().into_iter().take(3).enumerate() {
                    if plates
                        .plate_of(neighbour)
                        .is_some_and(|other| other != index)
                    {
                        let ends = [self.screen(tile[k]), self.screen(tile[k + 1])];
                        self.painter.line_segment(ends, stroke);
                    }
                }
            }
            let (low, high) = (self.screen(plate.bounds.min), self.screen(plate.bounds.max));
            if high.x - low.x >= SMALLEST_NUMBERED && low.y - high.y >= SMALLEST_NUMBERED {
                let font = FontId::proportional(15.0);
                let middle = self.screen(plate.middle(layout));
                let number = (index + 1).to_string();
                self.painter.text(
                    middle,
                    Align2::CENTER_CENTER,
                    number,
                    font,
                    self.palette.ink,
                );
            }
        }
    }

    /// The length of each edge from end to end, and the radius of one that
    /// is an arc, written beside its middle on the side away from the wall's
    /// material.
    fn lengths(
        &self,
        id: RingId,
        ring: &[Corner],
        material_on_left: bool,
        selection: Option<Selection>,
    ) {
        let circle = ring::as_circle(ring);
        for (i, side) in ring::sides(ring).enumerate() {
            let (from, to) = (self.screen(side.a), self.screen(side.b));
            // A circle is labelled once, with its diameter.
            if from.distance(to) < SHORTEST_LABELLED || (circle.is_some() && i > 0) {
                continue;
            }
            // On screen y runs down, so `rot90` of the edge points to the
            // right of its direction on the wall.
            let right = (to - from).normalized().rot90();
            let away = if material_on_left { -right } else { right };
            let colour = if selection == Some(Selection::Edge(id, i)) {
                self.palette.accent
            } else {
                self.palette.faint
            };
            // Anchored by the side facing the edge, so that a long number
            // grows away from the line instead of across it.
            let facing = |away: f32| match away {
                a if a > 0.4 => egui::Align::Min,
                a if a < -0.4 => egui::Align::Max,
                _ => egui::Align::Center,
            };
            let text = match (circle, side.radius()) {
                (Some((_, diameter)), _) => format!("Ø {}", millimetres(diameter)),
                (None, Some(radius)) => {
                    format!("{}  R {}", millimetres(side.chord()), millimetres(radius))
                }
                (None, None) => millimetres(side.chord()),
            };
            self.painter.text(
                self.screen(side.middle()) + away * (HANDLE + 6.0),
                Align2([facing(away.x), facing(away.y)]),
                text,
                FontId::proportional(12.0),
                colour,
            );
        }
    }
}

/// The selection that means "this ring as a whole", which only a hole has.
fn hole_selection(id: RingId) -> Option<Selection> {
    match id {
        RingId::Outline => None,
        RingId::Hole(index) => Some(Selection::Hole(index)),
    }
}

/// A length to the tenth of a millimetre, without a needless `.0`.
pub fn millimetres(length: f64) -> String {
    let tenths = (length * 10.0).round() / 10.0;
    if tenths.fract() == 0.0 {
        format!("{tenths:.0}")
    } else {
        format!("{tenths:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::from_min_size(Pos2::new(100.0, 50.0), egui::Vec2::new(800.0, 600.0))
    }

    fn close(a: Point, b: Point) -> bool {
        a.distance(b) < 1e-3
    }

    #[test]
    fn up_on_the_wall_is_up_on_the_screen() {
        let view = View {
            centre: Point::new(1000.0, 500.0),
            scale: 0.5,
        };
        assert_eq!(view.to_screen(rect(), view.centre), rect().center());
        let above = view.to_screen(rect(), Point::new(1000.0, 700.0));
        assert_eq!(above, rect().center() - egui::Vec2::new(0.0, 100.0));
        let right = view.to_screen(rect(), Point::new(1200.0, 500.0));
        assert_eq!(right, rect().center() + egui::Vec2::new(100.0, 0.0));
    }

    #[test]
    fn to_wall_inverts_to_screen() {
        let view = View {
            centre: Point::new(-300.0, 120.0),
            scale: 0.37,
        };
        for p in [Point::new(0.0, 0.0), Point::new(1234.5, -678.9)] {
            assert!(close(view.to_wall(rect(), view.to_screen(rect(), p)), p));
        }
    }

    #[test]
    fn framing_fits_the_wall_inside_the_margin() {
        let mut view = Canvas::new().view;
        let bounds = Bounds {
            min: Point::new(0.0, 0.0),
            max: Point::new(4000.0, 1000.0),
        };
        view.frame(rect(), bounds);
        assert_eq!(view.centre, Point::new(2000.0, 500.0));
        let left = view.to_screen(rect(), bounds.min);
        let right = view.to_screen(rect(), bounds.max);
        assert!((left.x - (rect().left() + MARGIN)).abs() < 0.01);
        assert!((right.x - (rect().right() - MARGIN)).abs() < 0.01);
        assert!(rect().contains(left) && rect().contains(right));
    }

    #[test]
    fn zooming_keeps_the_wall_still_under_the_pointer() {
        let mut view = Canvas::new().view;
        let pos = Pos2::new(250.0, 480.0);
        let before = view.to_wall(rect(), pos);
        view.zoom_about(rect(), pos, 3.0);
        assert_eq!(view.scale, 0.75);
        assert!(close(view.to_wall(rect(), pos), before));
    }

    #[test]
    fn the_grid_keeps_its_lines_apart() {
        let step = |scale: f64| {
            View {
                centre: Point::new(0.0, 0.0),
                scale,
            }
            .grid_step()
        };
        assert_eq!(step(10.0), 1.0);
        assert_eq!(step(1.0), 10.0);
        assert_eq!(step(0.25), 100.0);
        assert_eq!(step(0.05), 1000.0);
    }

    /// The canvas alone in an 800 × 600 window, driven by pointer events.
    struct Rig {
        ctx: egui::Context,
        canvas: Canvas,
        wall: Wall,
        selection: Option<Selection>,
        modifiers: egui::Modifiers,
        frames: u32,
    }

    const WINDOW: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 600.0));

    impl Rig {
        fn new() -> Self {
            let mut rig = Self {
                ctx: egui::Context::default(),
                canvas: Canvas::new(),
                wall: Wall::rectangle(2400.0, 1200.0),
                selection: None,
                modifiers: egui::Modifiers::NONE,
                frames: 0,
            };
            rig.frame(vec![]);
            rig
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let input = egui::RawInput {
                screen_rect: Some(WINDOW),
                time: Some(f64::from(self.frames) / 60.0),
                modifiers: self.modifiers,
                events,
                ..Default::default()
            };
            self.frames += 1;
            let _ = self.ctx.run_ui(input, |ui| {
                let scene = Scene {
                    snap: 10.0,
                    faulty: &[],
                    honeycomb: None,
                    plates: None,
                    decoration: None,
                    numbered: false,
                    periodic: true,
                    photo: None,
                };
                self.canvas
                    .show(ui, &mut self.wall, &mut self.selection, &scene);
            });
        }

        /// Where a point of the wall is in the window.
        fn at(&self, x: f64, y: f64) -> Pos2 {
            self.canvas.view.to_screen(WINDOW, Point::new(x, y))
        }

        fn hover(&mut self, pos: Pos2) {
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![]);
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: self.modifiers,
            }]);
        }

        fn click(&mut self, pos: Pos2) {
            self.hover(pos);
            self.button(pos, true);
            self.button(pos, false);
        }

        fn drag(&mut self, from: Pos2, by: egui::Vec2) {
            self.hover(from);
            self.button(from, true);
            for step in 1..=4 {
                self.frame(vec![egui::Event::PointerMoved(
                    from + by * (step as f32 / 4.0),
                )]);
            }
            self.button(from + by, false);
        }
    }

    #[test]
    fn the_wall_is_framed_when_first_shown() {
        let rig = Rig::new();
        assert_eq!(rig.canvas.view.centre, Point::new(1200.0, 600.0));
        assert!((rig.at(0.0, 0.0).x - MARGIN).abs() < 0.01);
    }

    #[test]
    fn dragging_a_point_moves_it_onto_the_grid() {
        let mut rig = Rig::new();
        let scale = rig.canvas.view.scale;
        // 204 mm left and 96 mm up, which the 10 mm grid makes 200 and 100.
        let by = egui::Vec2::new((-204.0 * scale) as f32, (-96.0 * scale) as f32);
        rig.drag(rig.at(2400.0, 1200.0), by);
        assert_eq!(rig.wall.outline[2], Point::new(2200.0, 1300.0));
        assert_eq!(rig.selection, Some(Selection::Vertex(RingId::Outline, 2)));
        let mut rest = rig.wall.outline.clone();
        rest.remove(2);
        assert_eq!(
            rest,
            [
                Point::new(0.0, 0.0),
                Point::new(2400.0, 0.0),
                Point::new(0.0, 1200.0)
            ]
        );
    }

    #[test]
    fn dragging_an_edge_moves_both_its_ends() {
        let mut rig = Rig::new();
        // A pixel of sideways wobble is under half a grid step: it is ignored.
        let by = egui::Vec2::new(1.0, (-300.0 * rig.canvas.view.scale) as f32);
        rig.drag(rig.at(1000.0, 1200.0), by);
        assert_eq!(rig.wall.outline[2], Point::new(2400.0, 1500.0));
        assert_eq!(rig.wall.outline[3], Point::new(0.0, 1500.0));
        assert_eq!(rig.selection, Some(Selection::Edge(RingId::Outline, 2)));
    }

    #[test]
    fn dragging_bare_canvas_slides_the_view_and_nothing_else() {
        let mut rig = Rig::new();
        let before = rig.canvas.view;
        rig.drag(rig.at(1200.0, 600.0), egui::Vec2::new(55.0, 0.0));
        assert_eq!(rig.wall, Wall::rectangle(2400.0, 1200.0));
        assert_eq!(rig.selection, None);
        let slid = before.centre.x - rig.canvas.view.centre.x;
        assert!((slid - 55.0 / before.scale).abs() < 1e-6, "{slid}");
        assert_eq!(rig.canvas.view.centre.y, before.centre.y);
    }

    #[test]
    fn dragging_with_shift_slides_the_honeycomb_and_nothing_else() {
        let mut rig = Rig::new();
        rig.modifiers = egui::Modifiers::SHIFT;
        let before = rig.canvas.view;
        // From a corner of the wall, which without shift would move it.
        let by = egui::Vec2::new((5.0 * before.scale) as f32, (-30.0 * before.scale) as f32);
        rig.drag(rig.at(2400.0, 1200.0), by);
        // 30 mm up is more than a cell: it comes back as the equivalent 6.4.
        let origin = rig.wall.lattice_origin;
        assert!(
            origin.distance(Point::new(5.0, 30.0 - PITCH)) < 1e-3,
            "{origin:?}"
        );
        assert_eq!(rig.wall.outline, Wall::rectangle(2400.0, 1200.0).outline);
        assert_eq!(rig.selection, None);
        assert_eq!(rig.canvas.view, before);
    }

    #[test]
    fn a_click_selects_and_a_click_elsewhere_deselects() {
        let mut rig = Rig::new();
        rig.click(rig.at(2400.0, 500.0));
        assert_eq!(rig.selection, Some(Selection::Edge(RingId::Outline, 1)));
        rig.click(rig.at(0.0, 0.0));
        assert_eq!(rig.selection, Some(Selection::Vertex(RingId::Outline, 0)));
        rig.click(rig.at(1200.0, 600.0));
        assert_eq!(rig.selection, None);
        assert_eq!(rig.wall, Wall::rectangle(2400.0, 1200.0));
    }

    #[test]
    fn a_double_click_on_an_edge_adds_a_point_there() {
        let mut rig = Rig::new();
        let pos = rig.at(803.0, 0.0);
        rig.click(pos);
        rig.button(pos, true);
        rig.button(pos, false);
        assert_eq!(rig.wall.outline.len(), 5);
        assert!(rig.wall.outline[1].at.distance(Point::new(800.0, 0.0)) < 1e-9);
        assert_eq!(rig.selection, Some(Selection::Vertex(RingId::Outline, 1)));
    }

    #[test]
    fn dragging_the_middle_of_an_edge_bends_it() {
        let mut rig = Rig::new();
        let scale = rig.canvas.view.scale;
        // The top edge runs right to left; 204 mm up is to its right, and
        // the 10 mm grid makes it 200. Sideways movement changes nothing.
        let by = egui::Vec2::new(30.0, (-204.0 * scale) as f32);
        rig.drag(rig.at(1200.0, 1200.0), by);
        assert_eq!(rig.wall.outline[2].bend, 200.0);
        assert_eq!(rig.selection, Some(Selection::Edge(RingId::Outline, 2)));
        let mut straightened = rig.wall.clone();
        straightened.outline[2].bend = 0.0;
        assert_eq!(straightened, Wall::rectangle(2400.0, 1200.0));
        // The handle has moved with the bulge, and is taken from there.
        rig.drag(
            rig.at(1200.0, 1400.0),
            egui::Vec2::new(0.0, (500.0 * scale) as f32),
        );
        assert_eq!(rig.wall.outline[2].bend, -300.0);
        // Away from the handle the edge is moved, bend and all.
        rig.drag(
            rig.at(0.0, 300.0),
            egui::Vec2::new((-100.0 * scale) as f32, 0.0),
        );
        assert_eq!(rig.wall.outline[3], Point::new(-100.0, 1200.0));
        assert_eq!(rig.wall.outline[2].bend, -300.0);
    }

    #[test]
    fn dragging_a_point_of_a_round_hole_resizes_it() {
        let mut rig = Rig::new();
        rig.wall
            .holes
            .push(ring::circle(Point::new(1200.0, 600.0), 400.0));
        let scale = rig.canvas.view.scale;
        rig.drag(
            rig.at(1400.0, 600.0),
            egui::Vec2::new((200.0 * scale) as f32, 0.0),
        );
        assert_eq!(
            ring::as_circle(&rig.wall.holes[0]),
            Some((Point::new(1300.0, 600.0), 600.0))
        );
        // Taken by its inside, the hole moves whole.
        rig.drag(
            rig.at(1300.0, 600.0),
            egui::Vec2::new(0.0, (-100.0 * scale) as f32),
        );
        assert_eq!(
            ring::as_circle(&rig.wall.holes[0]),
            Some((Point::new(1300.0, 700.0), 600.0))
        );
        assert_eq!(rig.selection, Some(Selection::Hole(0)));
    }

    #[test]
    fn lengths_drop_a_needless_decimal() {
        assert_eq!(millimetres(1200.0), "1200");
        assert_eq!(millimetres(1200.04), "1200");
        assert_eq!(millimetres(2500.25), "2500.3");
        assert_eq!(millimetres(0.5), "0.5");
    }
}
