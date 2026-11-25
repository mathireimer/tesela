//! Small pictures of big files, made by Quick Look (`qlmanage -t`) on
//! helper threads, for photos, videos and PDFs drawn as large blocks.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::tree::Entry;

/// File types Quick Look can picture well.
const EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "heic", "heif", "tif", "tiff", "bmp", "webp", "psd", "raw", "cr2", "nef", "dng", "mov", "mp4", "m4v",
    "avi", "mkv", "pdf", "key", "pages", "numbers",
];

/// Longest wait for one picture.
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub fn wants(e: &Entry) -> bool {
    !e.is_dir && EXTS.contains(&e.extension().as_str())
}

pub struct Thumbs {
    ask: Sender<(u32, PathBuf)>,
    done: Receiver<(u32, Option<egui::ColorImage>)>,
    asked: HashSet<u32>,
    pub ready: HashMap<u32, egui::TextureHandle>,
}

impl Thumbs {
    pub fn new() -> Thumbs {
        let (ask, jobs) = channel::<(u32, PathBuf)>();
        let jobs = Arc::new(Mutex::new(jobs));
        let (tx, done) = channel();
        for _ in 0..2 {
            let jobs = jobs.clone();
            let tx = tx.clone();
            std::thread::spawn(move || loop {
                let job = match jobs.lock() {
                    Ok(j) => j.recv(),
                    Err(_) => return,
                };
                let Ok((id, path)) = job else { return };
                if tx.send((id, make(id, &path))).is_err() {
                    return;
                }
            });
        }
        Thumbs { ask, done, asked: HashSet::new(), ready: HashMap::new() }
    }

    /// Ask for a picture of `id` once (later calls do nothing).
    pub fn request(&mut self, id: u32, path: PathBuf) {
        if self.asked.insert(id) {
            let _ = self.ask.send((id, path));
        }
    }

    /// Turn finished pictures into textures; true when any arrived.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        let mut any = false;
        while let Ok((id, img)) = self.done.try_recv() {
            if let Some(img) = img {
                let tex = ctx.load_texture(format!("miniatura-{}", id), img, egui::TextureOptions::LINEAR);
                self.ready.insert(id, tex);
                any = true;
            }
        }
        any
    }

    pub fn waiting(&self) -> bool {
        self.asked.len() > self.ready.len()
    }
}

fn make(id: u32, path: &Path) -> Option<egui::ColorImage> {
    let dir = std::env::temp_dir().join("tesela-miniaturas").join(format!("{}-{}", std::process::id(), id));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok()?;
    let mut child = std::process::Command::new("qlmanage")
        .args(["-t", "-s", "400", "-o"])
        .arg(&dir)
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    // A file on a slow or frozen disk must not hold the helper forever.
    let start = std::time::Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(std::time::Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let png = std::fs::read_dir(&dir).ok()?.flatten().map(|d| d.path()).find(|p| p.extension().map(|e| e == "png").unwrap_or(false));
    let img = if ok { png.and_then(|p| image::open(p).ok()) } else { None };
    let _ = std::fs::remove_dir_all(&dir);
    let rgba = img?.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw()))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn quick_look_makes_a_picture() {
        let dir = std::env::temp_dir().join("tesela-miniatura-prueba");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("cuadro.png");
        let img = image::RgbaImage::from_fn(300, 200, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 120, 255]));
        img.save(&f).unwrap();
        let pic = super::make(999_999, &f).expect("a picture");
        assert!(pic.size[0] > 50 && pic.size[1] > 30, "{:?}", pic.size);
    }
}
