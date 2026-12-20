pub mod app;
pub mod config;
pub mod game;
pub mod import;
pub mod merge;
pub mod scan;
pub mod thumbs;
pub mod ue;
pub mod update;

/// The app icon (assets/icon.svg rendered at 256 px).
pub fn icon() -> eframe::egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("valid icon.png")
}
