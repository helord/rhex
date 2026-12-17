#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod app;
mod buffer;
mod checksum;
mod config;
mod disk;
mod document;
mod encoding;
mod export;
mod fileops;
mod print;
mod ram;
mod hexview;
mod inspector;
mod search;
mod source;

use std::path::PathBuf;
use std::sync::Arc;

/// Windows 글꼴 폴더에서 한글 UI 글꼴(맑은 고딕)과 고정폭 글꼴(Consolas)을 불러온다.
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut load = |name: &str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(data) => {
                fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(data)));
                true
            }
            Err(_) => false,
        }
    };
    let malgun = load("malgun", "malgun.ttf");
    let consolas = load("consolas", "consola.ttf");
    if malgun {
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "malgun".to_owned());
        fonts.families.entry(egui::FontFamily::Monospace).or_default().push("malgun".to_owned());
    }
    if consolas {
        fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "consolas".to_owned());
    }
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1000.0, 700.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "rhex",
        options,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc, files)))
        }),
    )
}
