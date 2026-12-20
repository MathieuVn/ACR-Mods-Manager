#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("ACR Mods Manager")
            .with_icon(acr_mods_manager::icon())
            .with_inner_size([1150.0, 680.0])
            .with_min_inner_size([760.0, 420.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "ACR Mods Manager",
        options,
        Box::new(|cc| Ok(Box::new(acr_mods_manager::app::App::new(&cc.egui_ctx)))),
    )
}
