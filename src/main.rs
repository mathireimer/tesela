mod app;
mod colors;
mod dupes;
mod forgotten;
mod junk;
mod query;
mod snapshot;
#[cfg(test)]
mod tests;
mod theme;
mod thumbs;
mod tree;
mod util;
mod view;
mod watch;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<PathBuf> = None;
    let mut open_path: Option<PathBuf> = None;
    let mut panel: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" && i + 1 < args.len() {
            screenshot = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else if args[i] == "--panel" && i + 1 < args.len() {
            panel = Some(args[i + 1].clone());
            i += 2;
        } else {
            if !args[i].starts_with('-') {
                open_path = Some(PathBuf::from(&args[i]));
            }
            i += 1;
        }
    }

    // Original's default view window size: 1168 x 688.
    let mut viewport =
        egui::ViewportBuilder::default().with_inner_size([1168.0, 760.0]).with_min_inner_size([560.0, 400.0]).with_title("Tesela");
    // Without this, eframe puts its own "e" icon in the Dock over the app's.
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/branding/icono-1024.png")) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    if screenshot.is_some() {
        options.run_and_return = true;
        #[cfg(target_os = "macos")]
        {
            options.event_loop_builder = Some(Box::new(|builder| {
                use winit::platform::macos::EventLoopBuilderExtMacOS;
                builder.with_activate_ignoring_other_apps(false);
            }));
        }
    }

    eframe::run_native("Tesela", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, screenshot, open_path, panel)))))
}
