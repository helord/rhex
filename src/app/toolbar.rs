//! Toolbars (View > Toolbars): Standard (file, edit, find, devices) and Format (view settings).
//! The Standard toolbar's buttons can be chosen and reordered in "Customize...".

use super::App;
use crate::encoding::Encoding;
use crate::hexview::{DisplayMode, MenuCmd, OffsetBase};
use egui::{Button, RichText, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tb {
    New,
    Open,
    Save,
    SaveAll,
    Cut,
    Copy,
    Paste,
    Undo,
    Redo,
    Find,
    Replace,
    Goto,
    OpenDisk,
    OpenRam,
    Checksums,
    Compare,
    Options,
    Sep,
}

impl Tb {
    const ALL: [Tb; 17] = [Tb::New, Tb::Open, Tb::Save, Tb::SaveAll, Tb::Cut, Tb::Copy, Tb::Paste, Tb::Undo, Tb::Redo, Tb::Find, Tb::Replace, Tb::Goto, Tb::OpenDisk, Tb::OpenRam, Tb::Checksums, Tb::Compare, Tb::Options];

    fn key(self) -> &'static str {
        match self {
            Tb::New => "new",
            Tb::Open => "open",
            Tb::Save => "save",
            Tb::SaveAll => "save_all",
            Tb::Cut => "cut",
            Tb::Copy => "copy",
            Tb::Paste => "paste",
            Tb::Undo => "undo",
            Tb::Redo => "redo",
            Tb::Find => "find",
            Tb::Replace => "replace",
            Tb::Goto => "goto",
            Tb::OpenDisk => "disk",
            Tb::OpenRam => "ram",
            Tb::Checksums => "checksums",
            Tb::Compare => "compare",
            Tb::Options => "options",
            Tb::Sep => "|",
        }
    }

    fn from_key(s: &str) -> Option<Tb> {
        Tb::ALL.into_iter().chain([Tb::Sep]).find(|t| t.key() == s)
    }

    /// Short symbol shown on the button.
    fn icon(self) -> &'static str {
        match self {
            Tb::New => "\u{E8A5}",
            Tb::Open => "\u{E838}",
            Tb::Save => "\u{E74E}",
            Tb::SaveAll => "\u{E78C}",
            Tb::Cut => "\u{E8C6}",
            Tb::Copy => "\u{E8C8}",
            Tb::Paste => "\u{E77F}",
            Tb::Undo => "\u{E7A7}",
            Tb::Redo => "\u{E7A6}",
            Tb::Find => "\u{E721}",
            Tb::Replace => "\u{E895}",
            Tb::Goto => "\u{E8AD}",
            Tb::OpenDisk => "\u{EDA2}",
            Tb::OpenRam => "\u{E950}",
            Tb::Checksums => "\u{E8EF}",
            Tb::Compare => "\u{E8AB}",
            Tb::Options => "\u{E713}",
            Tb::Sep => "|",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tb::New => t!("새로 만들기 (Ctrl+N)", "New (Ctrl+N)"),
            Tb::Open => t!("열기 (Ctrl+O)", "Open (Ctrl+O)"),
            Tb::Save => t!("저장 (Ctrl+S)", "Save (Ctrl+S)"),
            Tb::SaveAll => t!("모두 저장 (Ctrl+Shift+S)", "Save all (Ctrl+Shift+S)"),
            Tb::Cut => t!("잘라내기 (Ctrl+X)", "Cut (Ctrl+X)"),
            Tb::Copy => t!("복사 (Ctrl+C)", "Copy (Ctrl+C)"),
            Tb::Paste => t!("붙여넣기 (Ctrl+V)", "Paste (Ctrl+V)"),
            Tb::Undo => t!("실행 취소 (Ctrl+Z)", "Undo (Ctrl+Z)"),
            Tb::Redo => t!("다시 실행 (Ctrl+Y)", "Redo (Ctrl+Y)"),
            Tb::Find => t!("찾기 (Ctrl+F)", "Find (Ctrl+F)"),
            Tb::Replace => t!("바꾸기 (Ctrl+R)", "Replace (Ctrl+R)"),
            Tb::Goto => t!("이동 (Ctrl+G)", "Go to (Ctrl+G)"),
            Tb::OpenDisk => t!("디스크 열기 (Ctrl+Shift+D)", "Open disk (Ctrl+Shift+D)"),
            Tb::OpenRam => t!("메인 메모리 열기 (Ctrl+Shift+M)", "Open main memory (Ctrl+Shift+M)"),
            Tb::Checksums => t!("체크섬", "Checksums"),
            Tb::Compare => t!("파일 비교 (Ctrl+K)", "File compare (Ctrl+K)"),
            Tb::Options => t!("설정", "Options"),
            Tb::Sep => t!("── 구분선 ──", "── separator ──"),
        }
    }
}

pub fn default_items() -> Vec<Tb> {
    use Tb::*;
    // 자주 쓰는 것만: 나머지는 메뉴와 단축키에 있고, '툴바 사용자 지정'으로 더할 수 있다
    vec![New, Open, Save, Sep, Undo, Redo, Sep, Find, Goto]
}

pub fn parse_items(s: &str) -> Vec<Tb> {
    if s.trim().is_empty() {
        return default_items();
    }
    s.split(',').filter_map(|k| Tb::from_key(k.trim())).collect()
}

pub fn items_to_string(v: &[Tb]) -> String {
    v.iter().map(|t| t.key()).collect::<Vec<_>>().join(",")
}

/// State of the Customize dialog.
#[derive(Default)]
pub struct CustomizeUi {
    pub items: Option<Vec<Tb>>,
    /// Selected row in the toolbar list
    sel: Option<usize>,
    /// Selected button in the available list
    avail: Option<Tb>,
}

impl App {
    fn run_tb(&mut self, t: Tb, ctx: &egui::Context) {
        match t {
            Tb::New => self.new_doc(),
            Tb::Open => self.open_dialog(),
            Tb::Save => {
                self.save(self.active);
            }
            Tb::SaveAll => {
                for i in 0..self.docs.len() {
                    if self.docs[i].is_modified() {
                        self.save(i);
                    }
                }
            }
            Tb::Cut => self.run_menu_cmd(MenuCmd::Cut, ctx),
            Tb::Copy => self.run_menu_cmd(MenuCmd::Copy, ctx),
            Tb::Paste => self.run_menu_cmd(MenuCmd::PasteInsert, ctx),
            Tb::Undo => {
                if let Some(d) = self.doc() {
                    d.undo();
                }
            }
            Tb::Redo => {
                if let Some(d) = self.doc() {
                    d.redo();
                }
            }
            Tb::Find => self.open_search(false),
            Tb::Replace => self.open_search(true),
            Tb::Goto => {
                self.goto.open = true;
                self.goto.focus = true;
                self.goto.error = None;
            }
            Tb::OpenDisk => self.open_disk_dialog(),
            Tb::OpenRam => self.open_ram_dialog(),
            Tb::Checksums => self.tools.checksum.open = true,
            Tb::Compare => self.open_compare(),
            Tb::Options => self.open_options(None),
            Tb::Sep => {}
        }
    }

    fn tb_enabled(&self, t: Tb) -> bool {
        let d = self.docs.get(self.active);
        let has = d.is_some();
        match t {
            Tb::New | Tb::Open | Tb::OpenDisk | Tb::OpenRam | Tb::Options | Tb::Sep => true,
            Tb::Save => d.is_some_and(|d| d.is_modified()),
            Tb::SaveAll => self.docs.iter().any(|d| d.is_modified()),
            Tb::Cut => d.is_some_and(|d| d.can_edit() && d.selection().is_some()),
            Tb::Copy => d.is_some_and(|d| d.selection().is_some()),
            Tb::Paste => d.is_some_and(|d| d.can_edit()),
            Tb::Undo => d.is_some_and(|d| d.buf.can_undo()),
            Tb::Redo => d.is_some_and(|d| d.buf.can_redo()),
            Tb::Find | Tb::Replace | Tb::Goto | Tb::Checksums => has,
            Tb::Compare => self.docs.len() >= 2,
        }
    }

    /// Width of the standard toolbar's buttons in one row.
    pub(super) fn toolbar_width(&self) -> f32 {
        let items = parse_items(&self.cfg.toolbar_items);
        items.iter().map(|&t| if t == Tb::Sep { 15.0 } else { 34.0 }).sum::<f32>() + 2.0 * 34.0 + 24.0
    }

    pub(super) fn standard_toolbar(&mut self, ui: &mut Ui) {
        let items = parse_items(&self.cfg.toolbar_items);
        let ctx = ui.ctx().clone();
        let mut run = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(4.0);
            for t in items {
                if t == Tb::Sep {
                    // 짧은 세로 가는 선 (단추 높이의 절반쯤)
                    let (r, _) = ui.allocate_exact_size(egui::vec2(13.0, 28.0), egui::Sense::hover());
                    let col = crate::theme::tokens(ui.visuals().dark_mode).border;
                    ui.painter().vline(r.center().x.round() + 0.5, egui::Rangef::new(r.center().y - 8.0, r.center().y + 8.0), egui::Stroke::new(1.0, col));
                    continue;
                }
                let b = Button::new(RichText::new(t.icon()).size(16.0).family(egui::FontFamily::Name("icons".into()))).frame_when_inactive(false).min_size(egui::vec2(32.0, 28.0));
                if ui.add_enabled(self.tb_enabled(t), b).on_hover_text(t.label()).on_disabled_hover_text(t.label()).clicked() {
                    run = Some(t);
                }
            }
            // 오른쪽 끝: 구조 패널 켜고 끄기, 설정
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                let icon = |g: &str| Button::new(RichText::new(g).size(16.0).family(egui::FontFamily::Name("icons".into()))).frame_when_inactive(false).min_size(egui::vec2(32.0, 28.0));
                if ui.add(icon("\u{E713}")).on_hover_text(t!("설정", "Options")).clicked() {
                    run = Some(Tb::Options);
                }
                let on = self.structure_visible();
                if ui.add(icon("\u{E8A0}").selected(on)).on_hover_text(t!("구조 패널", "Structure panel")).clicked() {
                    self.show_structure(!on);
                }
            });
        });
        if let Some(t) = run {
            self.run_tb(t, &ctx);
        }
    }

    pub(super) fn format_toolbar(&mut self, ui: &mut Ui) {
        let v = &mut self.cfg.view;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(t!("행당 바이트", "Bytes per row"));
            let mut bpr = v.bytes_per_row;
            egui::ComboBox::from_id_salt("tb_bpr").width(56.0).selected_text(if v.fit_to_window { t!("맞춤", "fit").to_string() } else { bpr.to_string() }).show_ui(ui, |ui| {
                for n in [8usize, 16, 24, 32, 48, 64] {
                    if ui.selectable_label(!v.fit_to_window && bpr == n, n.to_string()).clicked() {
                        bpr = n;
                        v.fit_to_window = false;
                        changed = true;
                    }
                }
                if ui.selectable_label(v.fit_to_window, t!("창에 맞춤", "Fit to window")).clicked() {
                    v.fit_to_window = true;
                    changed = true;
                }
            });
            v.bytes_per_row = bpr;
            ui.separator();
            ui.label(t!("그룹", "Group"));
            egui::ComboBox::from_id_salt("tb_group").width(40.0).selected_text(v.group.to_string()).show_ui(ui, |ui| {
                for g in [1usize, 2, 4, 8, 16] {
                    changed |= ui.selectable_value(&mut v.group, g, g.to_string()).clicked();
                }
            });
            ui.separator();
            egui::ComboBox::from_id_salt("tb_mode").selected_text(match v.mode {
                DisplayMode::HexAndText => t!("16진수와 텍스트", "Hex and text"),
                DisplayMode::Hex => t!("16진수만", "Hex only"),
                DisplayMode::Text => t!("텍스트만", "Text only"),
            })
            .show_ui(ui, |ui| {
                changed |= ui.selectable_value(&mut v.mode, DisplayMode::HexAndText, t!("16진수와 텍스트", "Hex and text")).clicked();
                changed |= ui.selectable_value(&mut v.mode, DisplayMode::Hex, t!("16진수만", "Hex only")).clicked();
                changed |= ui.selectable_value(&mut v.mode, DisplayMode::Text, t!("텍스트만", "Text only")).clicked();
            });
            ui.separator();
            egui::ComboBox::from_id_salt("tb_enc").selected_text(v.encoding.label()).show_ui(ui, |ui| {
                for e in Encoding::ALL {
                    changed |= ui.selectable_value(&mut v.encoding, e, e.label()).clicked();
                }
            });
            ui.separator();
            ui.label(t!("오프셋", "Offset"));
            for (b, l) in [(OffsetBase::Hex, "hex"), (OffsetBase::Dec, "dec"), (OffsetBase::Oct, "oct")] {
                changed |= ui.selectable_value(&mut v.offset_base, b, l).clicked();
            }
        });
        if changed {
            self.cfg.save();
        }
    }

    pub(super) fn open_toolbar_customize(&mut self) {
        self.tools.tb_custom.items = Some(parse_items(&self.cfg.toolbar_items));
    }

    pub(super) fn toolbar_customize_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut items) = self.tools.tb_custom.items.take() else { return };
        let mut sel = self.tools.tb_custom.sel.filter(|&i| i < items.len());
        let mut avail = self.tools.tb_custom.avail;
        let (mut add, mut remove, mut up, mut down, mut reset, mut ok, mut cancel) = (false, false, false, false, false, false, false);
        let mut open = true;
        let col = egui::vec2(250.0, 330.0);
        crate::theme::dialog(t!("도구 모음 사용자 지정", "Customize toolbar"))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    // 왼쪽: 사용할 수 있는 버튼 (이미 있는 것은 흐리게)
                    ui.allocate_ui_with_layout(col, egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_min_size(col);
                        ui.label(RichText::new(t!("사용할 수 있는 버튼", "Available buttons")).strong());
                        egui::ScrollArea::vertical().id_salt("tb_avail").auto_shrink(false).show(ui, |ui| {
                            for t in Tb::ALL.into_iter().chain([Tb::Sep]) {
                                let used = t != Tb::Sep && items.contains(&t);
                                let text = if used { format!("✓ {}", t.label()) } else { format!("    {}", t.label()) };
                                let r = ui.selectable_label(avail == Some(t), text);
                                if r.clicked() {
                                    avail = Some(t);
                                }
                                if r.double_clicked() {
                                    add = true;
                                }
                            }
                        });
                    });
                    ui.vertical(|ui| {
                        ui.add_space(120.0);
                        add |= ui.button(t!("추가 →", "Add →")).clicked();
                        remove |= ui.button(t!("← 빼기", "← Remove")).clicked();
                    });
                    // 오른쪽: 도구 모음에 있는 버튼 (순서대로)
                    ui.allocate_ui_with_layout(col, egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_min_size(col);
                        ui.label(RichText::new(t!("도구 모음 버튼", "Toolbar buttons")).strong());
                        egui::ScrollArea::vertical().id_salt("tb_used").auto_shrink(false).show(ui, |ui| {
                            for (i, t) in items.iter().enumerate() {
                                let r = ui.selectable_label(sel == Some(i), t.label());
                                if r.clicked() {
                                    sel = Some(i);
                                }
                                if r.double_clicked() {
                                    remove = true;
                                }
                            }
                        });
                    });
                });
                crate::theme::note(ui, t!("두 번 클릭해도 추가/빼기가 됩니다. ✓ 표시는 이미 도구 모음에 있는 버튼입니다.", "Double-click also adds or removes. ✓ marks buttons already on the toolbar."));
                crate::theme::footer(ui, |ui| {
                    ok = ui.add(crate::theme::primary(ui, t!("확인", "OK"))).clicked();
                    cancel = ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked();
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        up = ui.button(t!("위로", "Move up")).clicked();
                        down = ui.button(t!("아래로", "Move down")).clicked();
                        reset = ui.button(t!("기본값", "Reset")).clicked();
                    });
                });
            });
        if add {
            if let Some(t) = avail.filter(|&t| t == Tb::Sep || !items.contains(&t)) {
                let at = sel.map(|i| i + 1).unwrap_or(items.len()).min(items.len());
                items.insert(at, t);
                sel = Some(at);
            }
        }
        if remove {
            if let Some(i) = sel.filter(|&i| i < items.len()) {
                items.remove(i);
                sel = if items.is_empty() { None } else { Some(i.min(items.len() - 1)) };
            }
        }
        if let Some(i) = sel.filter(|&i| i < items.len()) {
            if up && i > 0 {
                items.swap(i, i - 1);
                sel = Some(i - 1);
            } else if down && i + 1 < items.len() {
                items.swap(i, i + 1);
                sel = Some(i + 1);
            }
        }
        if reset {
            items = default_items();
            sel = None;
        }
        self.tools.tb_custom.sel = sel;
        self.tools.tb_custom.avail = avail;
        if ok {
            self.cfg.toolbar_items = items_to_string(&items);
            self.cfg.save();
        } else if open && !cancel {
            self.tools.tb_custom.items = Some(items);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_roundtrip() {
        let d = default_items();
        assert_eq!(parse_items(&items_to_string(&d)), d);
        assert_eq!(parse_items(""), d);
        assert_eq!(parse_items("open,bogus,|,save"), vec![Tb::Open, Tb::Sep, Tb::Save]);
    }
}
