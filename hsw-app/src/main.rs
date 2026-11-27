//! The planner's two entry points: a desktop window, and a canvas in a page.

mod app;
mod canvas;
mod files;
mod history;
mod inspector;
mod photo;
mod selection;
mod view3d;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1200.0, 800.0]),
        // The 3D view needs one.
        depth_buffer: 24,
        ..Default::default()
    };
    eframe::run_native(
        "Honeycomb Wall",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;

    let canvas = eframe::web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id("canvas"))
        .and_then(|element| {
            element
                .dyn_into::<eframe::web_sys::HtmlCanvasElement>()
                .ok()
        })
        .expect("index.html has a <canvas id=\"canvas\">");
    wasm_bindgen_futures::spawn_local(async move {
        eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions {
                    depth_buffer: 24,
                    ..Default::default()
                },
                Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
            )
            .await
            .expect("the page can run WebGL");
    });
}
