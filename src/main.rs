#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod capture;
mod document;
mod library;
mod ocr;
mod render;
mod settings;
mod system;
mod ui;
mod video;

use app::SnagShotApp;
use egui::ViewportBuilder;
use system::build_app_icon_rgba;

fn main() -> eframe::Result<()> {
    env_logger::init();

    // If launched from a Windows Taskbar Jump List task while SnagShot is already running,
    // forward the command to the active window and exit immediately.
    let initial_action = system::jumplist::parse_cli_action();
    if let Some(act) = initial_action {
        if system::jumplist::try_forward_to_running_instance(act) {
            return Ok(());
        }
    }

    // Register Windows Taskbar Jump List tasks ("Capture Region", "Record Video", "Open Library", etc.)
    system::jumplist::register_taskbar_jump_list();

    let icon_rgba = build_app_icon_rgba(64);
    let icon_data = egui::IconData {
        rgba: icon_rgba,
        width: 64,
        height: 64,
    };

    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("SnagShot")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([860.0, 560.0])
            .with_icon(icon_data),
        ..Default::default()
    };

    eframe::run_native(
        "SnagShot",
        options,
        Box::new(move |cc| Ok(Box::new(SnagShotApp::new(cc, initial_action)))),
    )
}
