//! Opening and saving a file, on the desktop and in a browser.
//!
//! A browser only answers a file dialog later, so opening is asynchronous for
//! both: ask with [`Files::open`], and collect the answer with
//! [`Files::arrived`] on a later frame.

use eframe::egui;
use std::sync::mpsc::{Receiver, Sender, channel};

const FILTER: (&str, &[&str]) = ("Honeycomb Wall", &["json"]);

pub struct Files {
    sender: Sender<Result<String, String>>,
    receiver: Receiver<Result<String, String>>,
}

impl Files {
    pub fn new() -> Self {
        let (sender, receiver) = channel();
        Self { sender, receiver }
    }

    /// The text of a file the user chose to open, or the reason an open or a
    /// save failed.
    pub fn arrived(&self) -> Option<Result<String, String>> {
        self.receiver.try_recv().ok()
    }

    fn text(bytes: Vec<u8>) -> Result<String, String> {
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Files {
    pub fn open(&self, _ctx: &egui::Context) {
        let dialog = rfd::FileDialog::new().add_filter(FILTER.0, FILTER.1);
        if let Some(path) = dialog.pick_file() {
            let read = std::fs::read(&path).map_err(|e| e.to_string());
            let _ = self.sender.send(read.and_then(Self::text));
        }
    }

    pub fn save(&self, _ctx: &egui::Context, name: &str, contents: Vec<u8>) {
        let extension = name.rsplit('.').next().unwrap_or_default();
        let dialog = rfd::FileDialog::new()
            .add_filter(extension, &[extension])
            .set_file_name(name);
        if let Some(path) = dialog.save_file()
            && let Err(error) = std::fs::write(&path, contents)
        {
            let _ = self.sender.send(Err(error.to_string()));
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Files {
    pub fn open(&self, ctx: &egui::Context) {
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let dialog = rfd::AsyncFileDialog::new().add_filter(FILTER.0, FILTER.1);
            if let Some(file) = dialog.pick_file().await {
                let _ = sender.send(Self::text(file.read().await));
                ctx.request_repaint();
            }
        });
    }

    /// In a browser this is a download.
    pub fn save(&self, ctx: &egui::Context, name: &str, contents: Vec<u8>) {
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        let dialog = rfd::AsyncFileDialog::new().set_file_name(name);
        wasm_bindgen_futures::spawn_local(async move {
            if let Some(file) = dialog.save_file().await
                && let Err(error) = file.write(&contents).await
            {
                let _ = sender.send(Err(error.to_string()));
                ctx.request_repaint();
            }
        });
    }
}
