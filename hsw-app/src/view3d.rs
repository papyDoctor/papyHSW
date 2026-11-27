//! The wall as it will hang: every plate as a solid, to look at.
//!
//! Display only. The triangles are the ones the export writes.

use eframe::egui::mutex::Mutex;
use eframe::egui::{self, Align2, FontId, PointerButton, Sense, Ui};
use eframe::glow::{self, HasContext as _};
use hsw_core::dims::PLATE_THICKNESS;
use hsw_core::layout::Layout;
use hsw_core::plates::Plates;
use hsw_core::polygon::Bounds;
use hsw_core::solid;
use hsw_core::wall::Wall;
use std::sync::Arc;

type Vec3 = [f32; 3];
/// Column-major, as OpenGL takes it.
type Mat4 = [f32; 16];

/// The camera's vertical field of view.
const FIELD_OF_VIEW: f32 = 0.6;
/// Radians turned per point dragged.
const TURN: f32 = 0.008;
/// How near to straight up or down the camera may look.
const STEEPEST: f32 = 1.5;

fn add_scaled(a: Vec3, b: Vec3, by: f32) -> Vec3 {
    [a[0] + b[0] * by, a[1] + b[1] * by, a[2] + b[2] * by]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: Vec3) -> Vec3 {
    let length = dot(a, a).sqrt();
    a.map(|c| c / length)
}

fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    std::array::from_fn(|i| {
        let (column, row) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + row] * b[column * 4 + k]).sum()
    })
}

/// A camera that circles a point of the wall.
///
/// The wall's frame is kept: x to the right, y up, z out of the wall toward
/// the room. With no turn the camera is in the room, facing the wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    pub distance: f32,
    /// Turn about the vertical: positive moves the camera to the right.
    pub yaw: f32,
    /// Positive raises the camera.
    pub pitch: f32,
}

impl Camera {
    /// Facing a wall of the given size square on, far enough to see all of
    /// it in a view of the given width over height.
    pub fn facing(width: f32, height: f32, aspect: f32) -> Camera {
        let half_view = (FIELD_OF_VIEW / 2.0).tan();
        let to_fit_height = height / 2.0 / half_view;
        let to_fit_width = width / 2.0 / (half_view * aspect);
        Camera {
            target: [0.0, 0.0, 0.0],
            distance: 1.15 * to_fit_height.max(to_fit_width),
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    /// From the target toward the camera.
    fn back(&self) -> Vec3 {
        [
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        ]
    }

    fn right(&self) -> Vec3 {
        unit(cross([0.0, 1.0, 0.0], self.back()))
    }

    fn up(&self) -> Vec3 {
        cross(self.back(), self.right())
    }

    pub fn eye(&self) -> Vec3 {
        add_scaled(self.target, self.back(), self.distance)
    }

    pub fn orbit(&mut self, dragged: egui::Vec2) {
        self.yaw -= dragged.x * TURN;
        self.pitch = (self.pitch + dragged.y * TURN).clamp(-STEEPEST, STEEPEST);
    }

    /// Slides the target so that the wall follows the pointer, in a view
    /// `view_height` points high.
    pub fn pan(&mut self, dragged: egui::Vec2, view_height: f32) {
        let per_point = 2.0 * self.distance * (FIELD_OF_VIEW / 2.0).tan() / view_height;
        self.target = add_scaled(self.target, self.right(), -dragged.x * per_point);
        self.target = add_scaled(self.target, self.up(), dragged.y * per_point);
    }

    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance / factor).clamp(20.0, 100_000.0);
    }

    /// World to clip space, for a view of the given width over height.
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let (right, up, back) = (self.right(), self.up(), self.back());
        let eye = self.eye();
        let view: Mat4 = [
            right[0],
            up[0],
            back[0],
            0.0,
            right[1],
            up[1],
            back[1],
            0.0,
            right[2],
            up[2],
            back[2],
            0.0,
            -dot(right, eye),
            -dot(up, eye),
            -dot(back, eye),
            1.0,
        ];
        let (near, far) = (self.distance * 0.02, self.distance * 20.0);
        let focal = 1.0 / (FIELD_OF_VIEW / 2.0).tan();
        let projection: Mat4 = [
            focal / aspect,
            0.0,
            0.0,
            0.0,
            0.0,
            focal,
            0.0,
            0.0,
            0.0,
            0.0,
            (far + near) / (near - far),
            -1.0,
            0.0,
            0.0,
            2.0 * far * near / (near - far),
            0.0,
        ];
        multiply(&projection, &view)
    }

    /// Where the light comes from: over the viewer's shoulder, so that the
    /// faces of a bore are each lit differently.
    fn light(&self) -> Vec3 {
        let over_shoulder = add_scaled(self.back(), self.right(), 0.35);
        unit(add_scaled(over_shoulder, self.up(), 0.55))
    }
}

/// What the graphics card is given: positions with a shade each, and the
/// triangles over them.
#[derive(Default, PartialEq, Debug)]
pub struct Geometry {
    /// x, y, z, shade for each vertex. The shade is 0 or 1, alternating
    /// between neighbouring plates.
    vertices: Vec<f32>,
    triangles: Vec<u32>,
}

impl Geometry {
    /// Every plate where it is on the wall, moved so that `centre` is the
    /// origin: a wall metres from its own origin would lose precision in the
    /// 32-bit numbers a graphics card works in.
    pub fn of(wall: &Wall, layout: &Layout, plates: &Plates, centre: [f64; 3]) -> Geometry {
        let mut geometry = Geometry::default();
        for plate in &plates.plates {
            let mesh = solid::plate_mesh(wall, layout, plate);
            let first = (geometry.vertices.len() / 4) as u32;
            let shade = (plate.block.0 + plate.block.1).rem_euclid(2) as f32;
            for vertex in &mesh.vertices {
                let moved: [f32; 3] =
                    std::array::from_fn(|axis| (vertex[axis] - centre[axis]) as f32);
                geometry.vertices.extend(moved);
                geometry.vertices.push(shade);
            }
            let indices = mesh.triangles.iter().flatten().map(|index| first + index);
            geometry.triangles.extend(indices);
        }
        geometry
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len() / 3
    }
}

const VERTEX_SHADER: &str = r#"
    in vec3 a_position;
    in float a_shade;
    uniform mat4 u_matrix;
    out vec3 v_position;
    out float v_shade;
    void main() {
        v_position = a_position;
        v_shade = a_shade;
        gl_Position = u_matrix * vec4(a_position, 1.0);
    }
"#;

/// Flat shading without storing normals: a face's normal is worked out from
/// how the position changes across the screen.
const FRAGMENT_SHADER: &str = r#"
    precision highp float;
    in vec3 v_position;
    in float v_shade;
    uniform vec3 u_light;
    out vec4 out_colour;
    void main() {
        vec3 normal = normalize(cross(dFdx(v_position), dFdy(v_position)));
        float lit = 0.22 + 0.78 * abs(dot(normal, u_light));
        vec3 base = mix(vec3(0.34, 0.54, 0.88), vec3(0.66, 0.78, 0.95), v_shade);
        out_colour = vec4(base * lit, 1.0);
    }
"#;

/// The OpenGL side: the program and the buffers.
struct Renderer {
    program: glow::Program,
    vertex_array: glow::VertexArray,
    vertices: glow::Buffer,
    triangles: glow::Buffer,
    index_count: i32,
    /// Geometry to send to the card when next painting.
    waiting: Option<Geometry>,
}

fn bytes<T: Copy, const N: usize>(values: &[T], to_bytes: impl Fn(T) -> [u8; N]) -> Vec<u8> {
    values.iter().flat_map(|&value| to_bytes(value)).collect()
}

impl Renderer {
    fn new(gl: &glow::Context) -> Result<Renderer, String> {
        let version = if cfg!(target_arch = "wasm32") {
            "#version 300 es"
        } else {
            "#version 330"
        };
        // SAFETY: plain OpenGL calls on the context eframe gave us, which is
        // current while the app is being created.
        unsafe {
            let program = gl.create_program()?;
            let sources = [
                (glow::VERTEX_SHADER, VERTEX_SHADER),
                (glow::FRAGMENT_SHADER, FRAGMENT_SHADER),
            ];
            for (kind, source) in sources {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{version}\n{source}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.bind_attrib_location(program, 0, "a_position");
            gl.bind_attrib_location(program, 1, "a_shade");
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let vertex_array = gl.create_vertex_array()?;
            let (vertices, triangles) = (gl.create_buffer()?, gl.create_buffer()?);
            gl.bind_vertex_array(Some(vertex_array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(triangles));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 16, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 1, glow::FLOAT, false, 16, 12);
            gl.bind_vertex_array(None);
            Ok(Renderer {
                program,
                vertex_array,
                vertices,
                triangles,
                index_count: 0,
                waiting: None,
            })
        }
    }

    fn paint(&mut self, gl: &glow::Context, matrix: &Mat4, light: Vec3) {
        // SAFETY: called by egui's painter with its context current. The
        // painter restores its own state afterwards.
        unsafe {
            gl.bind_vertex_array(Some(self.vertex_array));
            if let Some(geometry) = self.waiting.take() {
                let vertices = bytes(&geometry.vertices, f32::to_ne_bytes);
                let triangles = bytes(&geometry.triangles, u32::to_ne_bytes);
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vertices));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &vertices, glow::STATIC_DRAW);
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.triangles));
                gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &triangles, glow::STATIC_DRAW);
                self.index_count = geometry.triangles.len() as i32;
            }
            gl.use_program(Some(self.program));
            let matrix_at = gl.get_uniform_location(self.program, "u_matrix");
            gl.uniform_matrix_4_f32_slice(matrix_at.as_ref(), false, matrix);
            let light_at = gl.get_uniform_location(self.program, "u_light");
            gl.uniform_3_f32(light_at.as_ref(), light[0], light[1], light[2]);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            // The scissor is on the view's rectangle: only its depth clears.
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.draw_elements(glow::TRIANGLES, self.index_count, glow::UNSIGNED_INT, 0);
            gl.disable(glow::DEPTH_TEST);
            gl.bind_vertex_array(None);
        }
    }

    fn destroy(&self, gl: &glow::Context) {
        // SAFETY: these are ours, and are not used again.
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.vertex_array);
            gl.delete_buffer(self.vertices);
            gl.delete_buffer(self.triangles);
        }
    }
}

pub struct View3d {
    camera: Camera,
    /// `Err` with the reason if the graphics card would not take the shaders.
    renderer: Result<Arc<Mutex<Renderer>>, String>,
    /// The wall the card's geometry was built from.
    shown: Option<Wall>,
    triangle_count: usize,
    /// Set to have the wall faced square on at the next frame.
    face_wall: bool,
}

impl View3d {
    pub fn new(gl: Option<&glow::Context>) -> Self {
        let renderer = match gl {
            Some(gl) => Renderer::new(gl).map(|renderer| Arc::new(Mutex::new(renderer))),
            None => Err("pas de contexte OpenGL".to_owned()),
        };
        Self {
            camera: Camera::facing(1000.0, 1000.0, 1.0),
            renderer,
            shown: None,
            triangle_count: 0,
            face_wall: true,
        }
    }

    pub fn destroy(&self, gl: &glow::Context) {
        if let Ok(renderer) = &self.renderer {
            renderer.lock().destroy(gl);
        }
    }

    /// Looks at the wall square on again.
    pub fn face_wall(&mut self) {
        self.face_wall = true;
    }

    pub fn show(&mut self, ui: &mut Ui, wall: &Wall, layout: &Layout, plates: &Plates) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;
        painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
        let renderer = match &self.renderer {
            Ok(renderer) => renderer.clone(),
            Err(reason) => {
                let text = format!("La vue 3D n'est pas disponible : {reason}");
                let colour = ui.visuals().error_fg_color;
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::default(),
                    colour,
                );
                return;
            }
        };
        let Some(bounds) = Bounds::of(wall.outline.iter().copied()) else {
            return;
        };
        let aspect = rect.width() / rect.height().max(1.0);
        if self.shown.as_ref() != Some(wall) {
            let centre = bounds.centre();
            let centre = [centre.x, centre.y, PLATE_THICKNESS / 2.0];
            let geometry = Geometry::of(wall, layout, plates, centre);
            self.triangle_count = geometry.triangle_count();
            renderer.lock().waiting = Some(geometry);
            // A wall of another size is a wall not yet looked at.
            let resized = self
                .shown
                .as_ref()
                .is_none_or(|shown| Bounds::of(shown.outline.iter().copied()) != Some(bounds));
            self.face_wall |= resized;
            self.shown = Some(wall.clone());
        }
        if std::mem::take(&mut self.face_wall) {
            self.camera = Camera::facing(bounds.width() as f32, bounds.height() as f32, aspect);
        }

        let sliding = ui.input(|i| i.modifiers.shift)
            || response.dragged_by(PointerButton::Secondary)
            || response.dragged_by(PointerButton::Middle);
        if response.dragged() {
            if sliding {
                self.camera.pan(response.drag_delta(), rect.height());
            } else {
                self.camera.orbit(response.drag_delta());
            }
        }
        if response.double_clicked() {
            self.face_wall = true;
            ui.ctx().request_repaint();
        }
        if response.hovered() {
            let (pinch, wheel) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.y));
            self.camera.zoom(pinch * (wheel * 0.004).exp());
        }

        let (matrix, light) = (self.camera.matrix(aspect), self.camera.light());
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |_info, painter| {
                renderer.lock().paint(painter.gl(), &matrix, light);
            })),
        });
        let hint = format!(
            "{} plaques, {} triangles.  Glisser : tourner.  Maj + glisser : déplacer.  \
             Molette : zoom.  Double-clic : revenir de face.",
            plates.plates.len(),
            self.triangle_count
        );
        let at = rect.left_bottom() + egui::vec2(8.0, -8.0);
        let colour = ui.visuals().text_color();
        painter.text(
            at,
            Align2::LEFT_BOTTOM,
            hint,
            FontId::proportional(12.0),
            colour,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hsw_core::plates::split;

    /// Where a point of the world lands in the view: x and y from -1 to 1,
    /// and its depth.
    fn seen(camera: &Camera, aspect: f32, p: Vec3) -> Vec3 {
        let m = camera.matrix(aspect);
        let clip: [f32; 4] = std::array::from_fn(|row| {
            m[row] * p[0] + m[4 + row] * p[1] + m[8 + row] * p[2] + m[12 + row]
        });
        [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]]
    }

    #[test]
    fn facing_the_wall_shows_it_the_way_it_is_drawn() {
        let camera = Camera::facing(4000.0, 2000.0, 1.5);
        let middle = seen(&camera, 1.5, [0.0, 0.0, 0.0]);
        assert!(middle[0].abs() < 1e-6 && middle[1].abs() < 1e-6);
        // Right is right and up is up, as in the 2D drawing.
        assert!(seen(&camera, 1.5, [100.0, 0.0, 0.0])[0] > 0.0);
        assert!(seen(&camera, 1.5, [0.0, 100.0, 0.0])[1] > 0.0);
        // The room side of a plate is nearer than its wall side.
        assert!(seen(&camera, 1.5, [0.0, 0.0, 8.0])[2] < seen(&camera, 1.5, [0.0, 0.0, 0.0])[2]);
        assert_eq!(camera.eye()[0], 0.0);
        assert!(camera.eye()[2] > 0.0, "the camera is in the room");
    }

    #[test]
    fn facing_fits_the_whole_wall_in_view() {
        for (width, height, aspect) in [
            (4000.0, 2000.0, 1.5),
            (500.0, 3000.0, 1.5),
            (3000.0, 500.0, 0.8),
        ] {
            let camera = Camera::facing(width, height, aspect);
            let corner = seen(&camera, aspect, [width / 2.0, height / 2.0, 0.0]);
            assert!(corner[0] < 0.9 && corner[1] < 0.9, "{corner:?}");
            assert!(
                corner[0] > 0.8 || corner[1] > 0.8,
                "{corner:?}: it could be nearer"
            );
            assert!((-1.0..1.0).contains(&corner[2]), "inside the depth range");
        }
    }

    #[test]
    fn dragging_right_brings_the_left_side_round() {
        let mut camera = Camera::facing(1000.0, 1000.0, 1.0);
        camera.orbit(egui::Vec2::new(100.0, 0.0));
        // The wall follows the pointer, so the camera goes left.
        assert!(camera.eye()[0] < 0.0);
        assert!(
            (seen(&camera, 1.0, camera.target)[0]).abs() < 1e-6,
            "still centred"
        );
        camera.orbit(egui::Vec2::new(0.0, 1e6));
        assert_eq!(camera.pitch, STEEPEST);
        assert!(camera.matrix(1.0).iter().all(|value| value.is_finite()));
    }

    #[test]
    fn panning_keeps_the_wall_under_the_pointer() {
        let mut camera = Camera::facing(1000.0, 1000.0, 1.0);
        let view_height = 600.0;
        camera.pan(egui::Vec2::new(60.0, 0.0), view_height);
        // A tenth of the view's height to the right: 0.2 in a view 2 high.
        let moved = seen(&camera, 1.0, [0.0, 0.0, 0.0]);
        assert!(
            (moved[0] - 0.2).abs() < 1e-5 && moved[1].abs() < 1e-6,
            "{moved:?}"
        );
        camera.pan(egui::Vec2::new(0.0, 60.0), view_height);
        // Down on the screen is down in the view.
        assert!((seen(&camera, 1.0, [0.0, 0.0, 0.0])[1] + 0.2).abs() < 1e-5);
    }

    #[test]
    fn zooming_in_comes_nearer_within_limits() {
        let mut camera = Camera::facing(1000.0, 1000.0, 1.0);
        let before = camera.distance;
        camera.zoom(2.0);
        assert_eq!(camera.distance, before / 2.0);
        camera.zoom(1e9);
        assert_eq!(camera.distance, 20.0);
    }

    #[test]
    fn the_geometry_is_every_plate_centred() {
        let wall = Wall::rectangle(700.0, 500.0);
        let layout = Layout::of(&wall);
        let plates = split(&wall, &layout).unwrap();
        let geometry = Geometry::of(&wall, &layout, &plates, [350.0, 250.0, 4.0]);
        let meshes: Vec<_> = plates
            .plates
            .iter()
            .map(|plate| solid::plate_mesh(&wall, &layout, plate))
            .collect();
        let triangles: usize = meshes.iter().map(|mesh| mesh.triangles.len()).sum();
        let vertices: usize = meshes.iter().map(|mesh| mesh.vertices.len()).sum();
        assert_eq!(geometry.triangle_count(), triangles);
        assert_eq!(geometry.vertices.len(), 4 * vertices);
        assert!(
            geometry
                .triangles
                .iter()
                .all(|&index| (index as usize) < vertices)
        );
        let xs = geometry.vertices.chunks_exact(4).map(|v| v[0]);
        let zs = geometry.vertices.chunks_exact(4).map(|v| v[2]);
        assert!(xs.clone().fold(f32::MAX, f32::min) >= -350.001);
        assert!(xs.fold(f32::MIN, f32::max) <= 350.001);
        assert_eq!(zs.clone().fold(f32::MAX, f32::min), -4.0);
        assert_eq!(zs.fold(f32::MIN, f32::max), 4.0);
        // Neighbouring plates are told apart.
        let shades: std::collections::HashSet<u32> = geometry
            .vertices
            .chunks_exact(4)
            .map(|v| v[3] as u32)
            .collect();
        assert_eq!(shades.len(), 2);
    }
}
