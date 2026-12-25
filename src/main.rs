#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod app;
mod buffer;
mod checksum;
mod compare;
mod config;
mod disk;
mod document;
mod encoding;
mod export;
mod extfile;
mod filedlg;
mod fileops;
mod outfile;
mod instance;
mod plugin;
mod shell;
mod template;
mod fill;
mod print;
mod ram;
mod hexview;
mod inspector;
mod options;
mod search;
mod theme;
mod winplace;
mod source;

use std::path::PathBuf;
use std::sync::Arc;

/// Editor font used when the setting is empty.
pub fn default_editor_font() -> &'static str {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    if dir.join("CascadiaMono.ttf").exists() { "Cascadia Mono" } else { "Consolas" }
}

/// Windows 글꼴 폴더에서 UI 글꼴(Segoe UI + 한글은 맑은 고딕)과 고정폭 글꼴(기본 Cascadia Mono, 없으면 Consolas, 설정에서 고른 글꼴)을 불러온다.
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
    // UI: Segoe UI (the Windows UI font) for Latin text, Malgun Gothic for Korean
    let segoe = load("segoe-ui", "segoeui.ttf");
    let malgun = load("malgun", "malgun.ttf");
    // Editor default: Cascadia Mono (Windows 11), else Consolas
    let cascadia = load("cascadia", "CascadiaMono.ttf");
    let consolas = load("consolas", "consola.ttf");
    // Toolbar icons: the Windows icon font (Segoe Fluent Icons on Windows 11, Segoe MDL2 Assets on Windows 10)
    let _ = load("segoe-icons", "SegoeIcons.ttf") || load("segoe-icons", "segmdl2.ttf");
    let mut icons: Vec<String> = ["segoe-icons", "egui-icons", "emoji-icon-font", "NotoEmoji-Regular"].iter().filter(|n| fonts.font_data.contains_key(**n)).map(|n| n.to_string()).collect();
    icons.extend(fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
    if malgun {
        icons.push("malgun".to_owned());
    }
    fonts.families.insert(egui::FontFamily::Name("icons".into()), icons);
    if malgun {
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "malgun".to_owned());
        fonts.families.entry(egui::FontFamily::Monospace).or_default().push("malgun".to_owned());
    }
    if segoe {
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "segoe-ui".to_owned());
    }
    if consolas {
        fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "consolas".to_owned());
    }
    if cascadia {
        fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "cascadia".to_owned());
    }
    if !editor_font.is_empty() && editor_font != default_editor_font() {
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
    let req = instance::OpenRequest::from_args(std::env::args_os().skip(1));
    let cfg = config::Config::load();
    if !req.new_instance && !cfg.multi_instance && instance::forward(&req).unwrap_or(false) {
        return Ok(());
    }
    extfile::cleanup_stale();
    #[allow(unused_mut)]
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([1000.0, 700.0]).with_min_inner_size([480.0, 360.0]).with_drag_and_drop(true).with_maximized(cfg.window.is_some() && cfg.window_max);
    // Title bar and taskbar icon (the .exe icon comes from build.rs)
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/rhex.png")) {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    // Screenshot runs (debug builds) must not take the keyboard from whatever the user is typing in
    #[cfg(debug_assertions)]
    if std::env::var_os("RHEX_SHOT").is_some() {
        viewport = viewport.with_active(false);
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    // Debug builds: RHEX_FORCE_WARP=<log file> draws with Windows' software renderer only, as on a
    // PC or VM without a usable GPU, and writes the adapters seen to the log file
    #[cfg(debug_assertions)]
    if let Some(log) = std::env::var_os("RHEX_FORCE_WARP") {
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(c) = &mut options.wgpu_options.wgpu_setup {
            c.native_adapter_selector = Some(std::sync::Arc::new(move |ads: &[wgpu::Adapter], _s: Option<&wgpu::Surface<'_>>| {
                let mut s = String::new();
                for a in ads {
                    s += &format!("adapter: {:?}\n", a.get_info());
                }
                let pick = ads.iter().find(|a| a.get_info().device_type == wgpu::DeviceType::Cpu).cloned();
                s += &format!("chosen: {:?}\n", pick.as_ref().map(|a| a.get_info().name));
                let _ = std::fs::write(&log, s);
                pick.ok_or_else(|| "no software adapter".to_string())
            }));
        }
    }
    eframe::run_native(
        "rhex",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(cc, req)))
        }),
    )
}
