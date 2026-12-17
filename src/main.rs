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
mod extfile;
mod fileops;
mod fill;
mod print;
mod ram;
mod hexview;
mod inspector;
mod options;
mod search;
mod source;

use std::path::PathBuf;
use std::sync::Arc;

/// Windows 글꼴 폴더에서 한글 UI 글꼴(맑은 고딕)과 고정폭 글꼴(기본 Consolas, 설정에서 고른 글꼴)을 불러온다.
pub fn setup_fonts(ctx: &egui::Context, editor_font: &str) {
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
    if !editor_font.is_empty() && editor_font != "Consolas" {
        if let Some(f) = options::monospace_fonts().into_iter().find(|f| f.family == editor_font) {
            if let Ok(data) = std::fs::read(&f.path) {
                let mut fd = egui::FontData::from_owned(data);
                fd.index = f.index;
                fonts.font_data.insert("editor".to_owned(), Arc::new(fd));
                fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "editor".to_owned());
            }
        }
    }
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    extfile::cleanup_stale();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1000.0, 700.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "rhex",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(cc, files)))
        }),
    )
}
