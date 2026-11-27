//! Opening and saving a file, on the desktop and in a browser.
//!
//! A browser only answers a file dialog later, so opening is asynchronous for
//! both: ask with [`Files::open`], and collect the answer with
//! [`Files::arrived`] on a later frame.

use eframe::egui;
use std::sync::mpsc::{Receiver, Sender, channel};

/// What a file is being opened as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A wall saved by this program.
    Wall,
    /// A drawing of a wall's outline made elsewhere.
    Outline,
    /// A photograph to draw over.
    Photo,
}

impl Kind {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Kind::Wall => &["json"],
            Kind::Outline => &["svg", "dxf"],
            Kind::Photo => &["jpg", "jpeg", "png"],
        }
    }
}

/// A file the user chose to open.
pub struct Opened {
    pub kind: Kind,
    pub name: String,
    pub bytes: Vec<u8>,
}

pub struct Files {
    sender: Sender<Result<Opened, String>>,
    receiver: Receiver<Result<Opened, String>>,
}

impl Files {
    pub fn new() -> Self {
        let (sender, receiver) = channel();
        Self { sender, receiver }
    }

    /// A file the user chose to open, or the reason an open or a save failed.
    pub fn arrived(&self) -> Option<Result<Opened, String>> {
        self.receiver.try_recv().ok()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Files {
    pub fn open(&self, _ctx: &egui::Context, kind: Kind) {
        let dialog = rfd::FileDialog::new().add_filter("", kind.extensions());
        if let Some(path) = dialog.pick_file() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let opened = std::fs::read(&path)
                .map(|bytes| Opened {
                    kind,
                    name: name.into_owned(),
                    bytes,
                })
                .map_err(|e| e.to_string());
            let _ = self.sender.send(opened);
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
    pub fn open(&self, ctx: &egui::Context, kind: Kind) {
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let dialog = rfd::AsyncFileDialog::new().add_filter("", kind.extensions());
            if let Some(file) = dialog.pick_file().await {
                let opened = Opened {
                    kind,
                    name: file.file_name(),
                    bytes: file.read().await,
                };
                let _ = sender.send(Ok(opened));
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
