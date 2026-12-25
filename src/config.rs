//! 설정 저장: %APPDATA%\rhex\settings.ini (key=value), 실행 파일 옆에 rhex.ini가 있으면 포터블 모드로 그 파일 사용.

use crate::encoding::Encoding;
use crate::hexview::{DisplayMode, OffsetBase, ViewSettings};
use crate::options::{default_insp_items, insp_parse, insp_to_string, InspItem, Palette};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub view: ViewSettings,
    pub recent: Vec<PathBuf>,
    pub make_backup: bool,
    pub confirm_resize: bool,
    pub dark: bool,
    pub export: crate::export::Opts,
    pub disk_write_warn: bool,
    pub disk_ro_default: bool,
    pub ram_fold: bool,
    pub recent_images: Vec<(PathBuf, u32)>,
    /// UI language; None = follow Windows
    pub lang: Option<crate::i18n::Lang>,
    pub pal_light: Palette,
    pub pal_dark: Palette,
    /// Editor font family; empty = Cascadia Mono (or Consolas without it)
    pub font_name: String,
    pub insp_items: Vec<InspItem>,
    pub warn_filtered_clip: bool,
    pub warn_filtered_sel: bool,
    /// Open the first editor window maximized (tabbed); otherwise cascade
    pub first_maximized: bool,
    /// Allow several running copies; otherwise files open in the running one
    pub multi_instance: bool,
    pub show_std_toolbar: bool,
    pub show_fmt_toolbar: bool,
    /// Standard toolbar buttons in order ("open,save,...")
    pub toolbar_items: String,
    /// Dock side of the tool panels: "left" / "right" / "bottom" / "float"
    pub dock_inspector: String,
    pub dock_results: String,
    pub dock_sections: String,
    pub dock_structure: String,
    /// Tint the parts of a recognised file format
    pub structure_marks: bool,
    /// The Structure panel is open; for files whose format is not recognised it stays away
    pub show_structure: bool,
    /// It shows the fields beside the rows they are in, instead of the table
    pub structure_notes: bool,
    pub show_inspector: bool,
    /// Sizes the user gave the tool panels
    pub tool_sizes: std::collections::BTreeMap<String, f32>,
    /// Main window's restored rectangle (left, top, right, bottom; Windows placement units) and maximized state
    pub window: Option<[i32; 4]>,
    pub window_max: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { view: ViewSettings::default(), recent: Vec::new(), make_backup: false, confirm_resize: false, dark: false, export: crate::export::Opts::default(), disk_write_warn: true, disk_ro_default: true, ram_fold: true, recent_images: Vec::new(), lang: None, pal_light: Palette::light(), pal_dark: Palette::dark(), font_name: String::new(), insp_items: default_insp_items(), warn_filtered_clip: true, warn_filtered_sel: true, first_maximized: true, multi_instance: false, show_std_toolbar: true, show_fmt_toolbar: false, toolbar_items: String::new(), dock_inspector: "right".into(), dock_results: "bottom".into(), dock_sections: "left".into(), dock_structure: "right".into(), structure_marks: true, show_structure: true, structure_notes: false, show_inspector: true, tool_sizes: Default::default(), window: None, window_max: false }
    }
}

fn portable_path() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|e| e.with_file_name("rhex.ini"))
}

fn user_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("rhex").join("settings.ini"))
}

fn path() -> Option<PathBuf> {
    match portable_path() {
        Some(p) if p.exists() => Some(p),
        _ => user_path(),
    }
}

/// Settings are kept next to rhex.exe (portable) instead of in %APPDATA%.
pub fn is_portable() -> bool {
    portable_path().is_some_and(|p| p.exists())
}

/// Where the settings file is now.
pub fn location() -> Option<PathBuf> {
    path()
}

impl Config {
    pub fn load() -> Self {
        let mut c = Config::default();
        let Some(p) = path() else { return c };
        let Ok(text) = std::fs::read_to_string(p) else { return c };
        let map: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect();
        let v = &mut c.view;
        if let Some(x) = map.get("bytes_per_row").and_then(|s| s.parse().ok()) {
            v.bytes_per_row = x;
        }
        if let Some(x) = map.get("fit_to_window") {
            v.fit_to_window = *x == "1";
        }
        if let Some(x) = map.get("group").and_then(|s| s.parse().ok()) {
            v.group = x;
        }
        if let Some(x) = map.get("offset_base") {
            v.offset_base = match *x {
                "dec" => OffsetBase::Dec,
                "oct" => OffsetBase::Oct,
                _ => OffsetBase::Hex,
            };
        }
        if let Some(x) = map.get("mode") {
            v.mode = match *x {
                "hex" => DisplayMode::Hex,
                "text" => DisplayMode::Text,
                _ => DisplayMode::HexAndText,
            };
        }
        if let Some(e) = map.get("encoding").and_then(|s| Encoding::from_key(s)) {
            v.encoding = e;
        }
        if let Some(x) = map.get("upper_hex") {
            v.upper_hex = *x == "1";
        }
        if let Some(x) = map.get("font_size").and_then(|s| s.parse().ok()) {
            v.font_size = x;
        }
        if let Some(x) = map.get("line_spacing").and_then(|s| s.parse::<f32>().ok()) {
            v.line_spacing = x.clamp(1.2, 2.5);
        }
        c.make_backup = map.get("make_backup") == Some(&"1");
        c.confirm_resize = map.get("confirm_resize") == Some(&"1");
        c.dark = map.get("dark") == Some(&"1");
        let num = |k: &str, d: usize| map.get(k).and_then(|s| s.parse::<usize>().ok()).unwrap_or(d);
        let e = crate::export::Opts::default();
        c.export = crate::export::Opts {
            src_bytes_per_line: num("export_src_bytes", e.src_bytes_per_line).max(1),
            src_chars_per_line: num("export_src_chars", e.src_chars_per_line).max(10),
            src_wrap_by_chars: map.get("export_src_wrap_chars") == Some(&"1"),
            srec_bytes_per_line: num("export_srec_bytes", e.srec_bytes_per_line).clamp(1, 250),
            ihex_bytes_per_line: num("export_ihex_bytes", e.ihex_bytes_per_line).clamp(1, 255),
        };
        for i in 0..10 {
            if let Some(p) = map.get(format!("recent{i}").as_str()) {
                c.recent.push(PathBuf::from(p));
            }
            if let Some((sz, p)) = map.get(format!("recent_image{i}").as_str()).and_then(|v| v.split_once('|')) {
                if let Ok(sz) = sz.parse() {
                    c.recent_images.push((PathBuf::from(p), sz));
                }
            }
        }
        c.disk_write_warn = map.get("disk_write_warn") != Some(&"0");
        c.disk_ro_default = map.get("disk_ro_default") != Some(&"0");
        c.ram_fold = map.get("ram_fold") != Some(&"0");
        c.lang = map.get("lang").and_then(|s| crate::i18n::Lang::from_key(s));
        if let Some(p) = map.get("colors_light") {
            c.pal_light = Palette::parse(p, Palette::light()).upgrade(false);
        }
        if let Some(p) = map.get("colors_dark") {
            c.pal_dark = Palette::parse(p, Palette::dark()).upgrade(true);
        }
        c.font_name = map.get("font").map(|s| s.to_string()).unwrap_or_default();
        if let Some(s) = map.get("inspector_types") {
            c.insp_items = insp_parse(s);
        }
        c.warn_filtered_clip = map.get("warn_filtered_clip") != Some(&"0");
        c.warn_filtered_sel = map.get("warn_filtered_sel") != Some(&"0");
        let st = |k: &str| map.get(k).map(|s| s.to_string());
        c.first_maximized = map.get("first_maximized") != Some(&"0");
        c.multi_instance = map.get("multi_instance") == Some(&"1");
        c.window = map.get("window").and_then(|s| {
            let v: Vec<i32> = s.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            (v.len() == 4 && v[2] > v[0] && v[3] > v[1]).then(|| [v[0], v[1], v[2], v[3]])
        });
        c.window_max = map.get("window_max") == Some(&"1");
        c.show_std_toolbar = map.get("toolbar_standard") != Some(&"0");
        // The view settings moved to the status bar, so the Format toolbar starts hidden (new key: the old one was always saved as 1)
        c.show_fmt_toolbar = map.get("toolbar_view") == Some(&"1");
        c.toolbar_items = st("toolbar_items").unwrap_or_default();
        let dock = |k: &str, d: &str| st(k).filter(|s| ["left", "right", "bottom", "float"].contains(&s.as_str())).unwrap_or_else(|| d.into());
        c.dock_inspector = dock("dock_inspector", "right");
        c.dock_results = dock("dock_results", "bottom");
        c.dock_sections = dock("dock_sections", "left");
        // The structure view moved next to the data inspector (new key: the old one was always saved as left)
        c.dock_structure = dock("structure_dock", "right");
        c.structure_marks = map.get("structure_marks") != Some(&"0");
        c.show_structure = map.get("show_structure") != Some(&"0");
        c.structure_notes = map.get("structure_notes") == Some(&"1");
        c.show_inspector = map.get("show_inspector") != Some(&"0");
        if let Some(s) = map.get("tool_sizes") {
            c.tool_sizes = s.split(',').filter_map(|p| p.split_once(':')).filter_map(|(k, v)| Some((k.to_string(), v.parse::<f32>().ok().filter(|v| (50.0..10_000.0).contains(v))?))).collect();
        }
        c    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let v = &self.view;
        let b = |x: bool| if x { "1" } else { "0" };
        let mut s = String::new();
        s += &format!("bytes_per_row={}\n", v.bytes_per_row);
        s += &format!("fit_to_window={}\n", b(v.fit_to_window));
        s += &format!("group={}\n", v.group);
        s += &format!(
            "offset_base={}\n",
            match v.offset_base {
                OffsetBase::Hex => "hex",
                OffsetBase::Dec => "dec",
                OffsetBase::Oct => "oct",
            }
        );
        s += &format!(
            "mode={}\n",
            match v.mode {
                DisplayMode::HexAndText => "both",
                DisplayMode::Hex => "hex",
                DisplayMode::Text => "text",
            }
        );
        s += &format!("encoding={}\n", v.encoding.key());
        s += &format!("upper_hex={}\n", b(v.upper_hex));
        s += &format!("font_size={}\nline_spacing={}\n", v.font_size, v.line_spacing);
        s += &format!("make_backup={}\n", b(self.make_backup));
        s += &format!("confirm_resize={}\n", b(self.confirm_resize));
        s += &format!("dark={}\n", b(self.dark));
        let e = &self.export;
        s += &format!("export_src_bytes={}\nexport_src_chars={}\nexport_src_wrap_chars={}\nexport_srec_bytes={}\nexport_ihex_bytes={}\n", e.src_bytes_per_line, e.src_chars_per_line, b(e.src_wrap_by_chars), e.srec_bytes_per_line, e.ihex_bytes_per_line);
        for (i, r) in self.recent.iter().take(10).enumerate() {
            s += &format!("recent{i}={}\n", r.display());
        }
        for (i, (r, sz)) in self.recent_images.iter().take(10).enumerate() {
            s += &format!("recent_image{i}={sz}|{}\n", r.display());
        }
        s += &format!("disk_write_warn={}\ndisk_ro_default={}\nram_fold={}\n", b(self.disk_write_warn), b(self.disk_ro_default), b(self.ram_fold));
        s += &format!("lang={}\n", self.lang.map(|l| l.key()).unwrap_or("auto"));
        s += &format!("colors_light={}\ncolors_dark={}\nfont={}\n", self.pal_light.to_string(), self.pal_dark.to_string(), self.font_name);
        s += &format!("inspector_types={}\n", insp_to_string(&self.insp_items));
        s += &format!("warn_filtered_clip={}\nwarn_filtered_sel={}\n", b(self.warn_filtered_clip), b(self.warn_filtered_sel));
        s += &format!("first_maximized={}\nmulti_instance={}\n", b(self.first_maximized), b(self.multi_instance));
        s += &format!("toolbar_standard={}\ntoolbar_view={}\ntoolbar_items={}\n", b(self.show_std_toolbar), b(self.show_fmt_toolbar), self.toolbar_items);
        s += &format!("dock_inspector={}\ndock_results={}\ndock_sections={}\nstructure_dock={}\nstructure_marks={}\n", self.dock_inspector, self.dock_results, self.dock_sections, self.dock_structure, self.structure_marks as u8);
        s += &format!("show_structure={}\nstructure_notes={}\nshow_inspector={}\n", self.show_structure as u8, self.structure_notes as u8, self.show_inspector as u8);
        s += &format!("tool_sizes={}\n", self.tool_sizes.iter().map(|(k, v)| format!("{k}:{v:.0}")).collect::<Vec<_>>().join(","));
        if let Some([l, t, r, bt]) = self.window {
            s += &format!("window={l},{t},{r},{bt}\nwindow_max={}\n", b(self.window_max));
        }
        let _ = std::fs::write(p, s);
    }

    /// Moves the settings between %APPDATA% (per user) and rhex.ini next to rhex.exe (portable).
    pub fn set_portable(&self, portable: bool) -> std::io::Result<()> {
        let Some(pp) = portable_path() else { return Ok(()) };
        if portable == is_portable() {
            return Ok(());
        }
        if portable {
            // 폴더에 쓸 수 있는지 먼저 확인 (Program Files 등)
            std::fs::write(&pp, "")?;
            self.save();
        } else {
            std::fs::remove_file(&pp)?;
            self.save();
        }
        Ok(())
    }

    /// Apply the configured language (or the Windows UI language).
    pub fn apply_lang(&self) {
        crate::i18n::set(self.lang.unwrap_or_else(crate::i18n::system_default));
    }

    /// Editor colors of the current theme.
    pub fn palette(&self) -> &Palette {
        if self.dark { &self.pal_dark } else { &self.pal_light }
    }

    pub fn push_recent_image(&mut self, p: PathBuf, sector: u32) {
        self.recent_images.retain(|x| x.0 != p);
        self.recent_images.insert(0, (p, sector));
        self.recent_images.truncate(10);
    }

    pub fn push_recent(&mut self, p: PathBuf) {
        self.recent.retain(|x| x != &p);
        self.recent.insert(0, p);
        self.recent.truncate(10);
    }
}
