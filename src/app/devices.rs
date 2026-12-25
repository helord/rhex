//! 4단계 화면: 디스크 열기, 디스크 이미지 열기, 메인 메모리(RAM) 열기, 섹터 도구 모음, 메모리 섹션 목록, 디스크 복제.

use super::App;
use super::tools::Job;
use crate::disk::{self, CloneJob, DiskInfo, DiskKind, DiskSource};
use crate::document::Document;
use crate::ram::{self, ProcessInfo, RamSource};
use egui::RichText;
use std::path::PathBuf;

#[derive(Default)]
pub struct DiskOpenUi {
    pub open: bool,
    pub list: Vec<DiskInfo>,
    pub sel: Option<usize>,
    pub readonly: bool,
}

#[derive(Default)]
pub struct RamOpenUi {
    pub open: bool,
    pub list: Vec<ProcessInfo>,
    pub sel: Option<u32>,
    pub filter: String,
    pub sort: u8,
    pub desc: bool,
}

pub struct SectorUi {
    pub open: bool,
    pub path: Option<PathBuf>,
    pub text: String,
}

impl Default for SectorUi {
    fn default() -> Self {
        Self { open: false, path: None, text: "512".into() }
    }
}

#[derive(Default)]
pub struct CloneUi {
    pub open: bool,
    pub list: Vec<DiskInfo>,
    /// None = 이미지 파일
    pub src: Option<usize>,
    pub dst: Option<usize>,
    pub src_file: String,
    pub dst_file: String,
    pub confirm: bool,
}

#[derive(Default)]
pub struct DevicesUi {
    pub disk: DiskOpenUi,
    pub ram: RamOpenUi,
    pub sector: SectorUi,
    pub clone: CloneUi,
    /// 쓰기 권한으로 열기 전 확인: (경로, 이름)
    pub write_warn: Option<(String, String)>,
    pub sector_text: String,
    pub show_sections: bool,
}

impl DevicesUi {
    pub fn any_open(&self) -> bool {
        self.disk.open || self.ram.open || self.sector.open || self.clone.open || self.write_warn.is_some()
    }
    pub fn close_all(&mut self) {
        self.disk.open = false;
        self.ram.open = false;
        self.sector.open = false;
        self.clone.open = false;
        self.clone.confirm = false;
        self.write_warn = None;
    }
}

pub fn sector_presets() -> [(u32, &'static str); 4] {
    [(512, t!("512 (하드 디스크·플로피)", "512 (hard disks, floppies)")), (2048, "2048 (CD·DVD)"), (4096, t!("4096 (고급 포맷 디스크)", "4096 (Advanced Format disks)")), (256, "256")]
}

pub fn human_size(n: u64) -> String {
    let units: [&str; 6] = [t!("바이트", "bytes"), "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < units.len() {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { tf!("{n} 바이트", "{n} bytes") } else { format!("{v:.1} {}", units[i]) }
}

fn admin_hint(ui: &mut egui::Ui) -> bool {
    if disk::is_admin() {
        return false;
    }
    let restart = crate::theme::callout(ui, true, |ui| {
        ui.horizontal(|ui| {
            ui.label(t!("관리자 권한이 아니어서 일부 항목은 열 수 없습니다.", "Not running as administrator, so some items cannot be opened."));
            ui.add(egui::Button::new(t!("관리자 권한으로 다시 시작", "Restart as administrator")).min_size(egui::vec2(0.0, 26.0))).clicked()
        })
        .inner
    });
    ui.add_space(4.0);
    restart
}

impl App {
    // ── 디스크 열기 ───────────────────────────────

    pub(super) fn open_disk_dialog(&mut self) {
        let d = &mut self.tools.dev.disk;
        d.list = disk::list();
        d.sel = None;
        d.readonly = self.cfg.disk_ro_default;
        d.open = true;
    }

    /// 실제로 디스크를 연다 (확인 끝난 뒤).
    fn open_disk_now(&mut self, path: &str, name: &str, readonly: bool) {
        if let Some(i) = self.docs.iter().position(|d| d.device.as_deref() == Some(path)) {
            self.active = i;
            return;
        }
        match DiskSource::open(path, readonly) {
            Ok(src) => {
                let doc = Document::open_device(Box::new(src), path.to_string(), name.to_string());
                self.docs.push(doc);
                self.active = self.docs.len() - 1;
            }
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    fn request_open_disk(&mut self, info: &DiskInfo, readonly: bool) {
        // Windows가 설치된 디스크는 항상 읽기 전용
        let readonly = readonly || info.system;
        if !readonly && self.cfg.disk_write_warn {
            self.tools.dev.write_warn = Some((info.path.clone(), info.name.clone()));
        } else {
            self.open_disk_now(&info.path.clone(), &info.name.clone(), readonly);
        }
    }

    fn disk_open_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.dev.disk.open {
            return;
        }
        let mut open = true;
        let mut chosen: Option<(DiskInfo, bool)> = None;
        let mut restart = false;
        let mut cancel = false;
        crate::theme::dialog(t!("디스크 열기", "Open disk")).open(&mut open).collapsible(false).default_size([620.0, 380.0]).show(ctx, |ui| {
            restart = admin_hint(ui);
            let d = &mut self.tools.dev.disk;
            crate::theme::label(ui, t!("디스크", "Disks"));
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_size(egui::vec2(580.0, 240.0));
                let right = ui.min_rect().left() + 572.0;
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    egui::Grid::new("disks").num_columns(4).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                        ui.strong(t!("이름", "Name"));
                        ui.strong(t!("종류", "Type"));
                        ui.strong(t!("크기", "Size"));
                        ui.strong(t!("하드웨어 ID · 파일 시스템", "Hardware ID · File system"));
                        // Widen the last column so the row stripes span the whole list
                        let gap = right - ui.min_rect().right();
                        if gap > 0.0 {
                            ui.allocate_space(egui::vec2(gap, 0.0));
                        }
                        ui.end_row();
                        let mut last_kind_physical = None;
                        for (i, info) in d.list.iter().enumerate() {
                            let phys = info.kind == DiskKind::Physical;
                            if last_kind_physical != Some(phys) {
                                last_kind_physical = Some(phys);
                                ui.label(RichText::new(if phys { t!("물리 디스크", "Physical disks") } else { t!("논리 디스크", "Logical disks") }).italics().weak());
                                ui.end_row();
                            }
                            let mut name = format!("  {}", info.name);
                            if info.system {
                                name += t!("  (시스템)", "  (system)");
                            }
                            let r = ui.selectable_label(d.sel == Some(i), name);
                            if r.clicked() {
                                d.sel = Some(i);
                            }
                            if r.double_clicked() {
                                chosen = Some((info.clone(), d.readonly));
                            }
                            ui.label(info.kind.label());
                            ui.label(info.size.map(human_size).unwrap_or_else(|| "?".into()));
                            let mut extra = info.hw.clone();
                            if !info.fs.is_empty() {
                                if !extra.is_empty() {
                                    extra += " · ";
                                }
                                extra += &info.fs;
                            }
                            ui.label(extra);
                            ui.end_row();
                        }
                    });
                });
            });
            let sys_sel = d.sel.and_then(|i| d.list.get(i)).is_some_and(|x| x.system);
            ui.horizontal(|ui| {
                if sys_sel {
                    let mut t = true;
                    ui.add_enabled(false, egui::Checkbox::new(&mut t, t!("읽기 전용으로 열기", "Open as read-only")));
                    ui.colored_label(ui.visuals().warn_fg_color, t!("Windows가 설치된 디스크는 읽기 전용으로만 엽니다.", "The disk Windows is installed on is always opened read-only."));
                } else {
                    ui.checkbox(&mut d.readonly, t!("읽기 전용으로 열기", "Open as read-only"));
                }
            });
            crate::theme::footer(ui, |ui| {
                if ui.add_enabled(d.sel.is_some(), crate::theme::primary(ui, t!("열기", "Open"))).clicked() {
                    if let Some(info) = d.sel.and_then(|i| d.list.get(i)) {
                        chosen = Some((info.clone(), d.readonly));
                    }
                }
                if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                    cancel = true;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if ui.add(crate::theme::secondary(t!("새로 고침", "Refresh"))).clicked() {
                        d.list = disk::list();
                        d.sel = None;
                    }
                });
            });
        });
        if cancel {
            open = false;
        }
        if restart {
            self.restart_as_admin();
        }
        if let Some((info, ro)) = chosen {
            self.tools.dev.disk.open = false;
            self.request_open_disk(&info, ro);
        } else if !open {
            self.tools.dev.disk.open = false;
        }
    }

    fn write_warn_dialog(&mut self, ctx: &egui::Context) {
        let Some((path, name)) = self.tools.dev.write_warn.clone() else { return };
        let mut answer = None;
        crate::theme::modal(ctx, "disk_write_warn").show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label(egui::RichText::new(t!("디스크 쓰기 경고", "Disk write warning")).size(16.0).strong());
            ui.add_space(8.0);
            ui.label(tf!("{name} ({path})을(를) 쓰기 권한으로 엽니다.", "Opening {name} ({path}) with write access."));
            crate::theme::callout(ui, true, |ui| {
                ui.label(t!("잘못 고치면 데이터가 손상되거나 시스템이 시작되지 않을 수 있습니다. 저장하기 전에는 디스크에 아무것도 쓰지 않습니다.", "Careless changes can destroy data or make the system unbootable. Nothing is written to the disk until you save."));
            });
            ui.checkbox(&mut self.cfg.disk_write_warn, t!("쓰기 권한으로 디스크 열 때 알리기", "Warn when opening a disk with write access"));
            crate::theme::footer(ui, |ui| {
                if ui.add(crate::theme::primary(ui, t!("읽기 전용으로 열기", "Open read-only"))).clicked() {
                    answer = Some(true);
                }
                if ui.add(crate::theme::secondary(t!("쓰기 권한으로 열기", "Open with write access"))).clicked() {
                    answer = Some(false);
                }
                if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                    self.tools.dev.write_warn = None;
                }
            });
        });
        if let Some(ro) = answer {
            self.tools.dev.write_warn = None;
            self.cfg.save();
            self.open_disk_now(&path, &name, ro);
        }
    }

    // ── 디스크 이미지 ─────────────────────────────

    pub(super) fn open_image_dialog(&mut self) {
        if let Some(p) = crate::filedlg::new().set_title(t!("디스크 이미지 열기", "Open disk image")).add_filter(t!("디스크 이미지", "Disk images"), &["img", "ima", "iso", "bin", "dd", "raw", "vhd"]).add_filter(t!("모든 파일", "All files"), &["*"]).pick_file() {
            let s = &mut self.tools.dev.sector;
            s.path = Some(p);
            s.open = true;
        }
    }

    pub(super) fn open_image_path(&mut self, p: PathBuf, sector: u32) {
        if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&p)) {
            self.active = i;
            return;
        }
        match Document::open_image(&p, sector) {
            Ok(d) => {
                self.docs.push(d);
                self.active = self.docs.len() - 1;
                self.cfg.push_recent_image(p, sector);
                self.cfg.save();
            }
            Err(e) => self.message = Some(tf!("디스크 이미지를 열 수 없습니다.\n{}\n\n{e}", "Cannot open the disk image.\n{}\n\n{e}", p.display())),
        }
    }

    fn sector_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.dev.sector.open {
            return;
        }
        let mut open = true;
        let mut ok = None;
        let mut cancel = false;
        crate::theme::dialog(t!("섹터 크기", "Sector size")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            let s = &mut self.tools.dev.sector;
            crate::theme::form(ui, "sector_form", |ui| {
                crate::theme::label(ui, t!("흔한 크기", "Preset"));
                egui::ComboBox::from_id_salt("sector_size").selected_text(s.text.clone()).width(240.0).show_ui(ui, |ui| {
                    for (n, label) in sector_presets() {
                        if ui.selectable_label(s.text == n.to_string(), label).clicked() {
                            s.text = n.to_string();
                        }
                    }
                });
                ui.end_row();
                crate::theme::label(ui, t!("직접 입력", "Custom"));
                ui.horizontal(|ui| {
                    ui.add(crate::theme::field(&mut s.text).desired_width(100.0));
                    crate::theme::note(ui, t!("바이트", "bytes"));
                });
                ui.end_row();
            });
            let v: Option<u32> = s.text.trim().parse().ok().filter(|&v: &u32| v > 0 && v <= 1 << 20);
            crate::theme::error_line(ui, v.is_none().then_some(t!("1 ~ 1048576 사이의 숫자를 입력하세요.", "Enter a number between 1 and 1048576.")));
            crate::theme::footer(ui, |ui| {
                if ui.add_enabled(v.is_some(), crate::theme::primary(ui, t!("확인", "OK"))).clicked() {
                    ok = v;
                }
                if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            open = false;
        }
        if let Some(sz) = ok {
            let s = &mut self.tools.dev.sector;
            s.open = false;
            if let Some(p) = s.path.take() {
                self.open_image_path(p, sz);
            } else if let Some(d) = self.docs.get_mut(self.active) {
                // 열린 이미지의 섹터 크기 바꾸기
                if let Some(p) = d.path.clone() {
                    let modified = d.is_modified();
                    if modified {
                        self.message = Some(t!("변경 내용을 먼저 저장하세요.", "Save your changes first.").into());
                    } else {
                        match Document::open_image(&p, sz) {
                            Ok(nd) => {
                                self.docs[self.active] = nd;
                                self.cfg.push_recent_image(p, sz);
                                self.cfg.save();
                            }
                            Err(e) => self.message = Some(e.to_string()),
                        }
                    }
                }
            }
        } else if !open {
            self.tools.dev.sector.open = false;
        }
    }

    // ── 메인 메모리 ───────────────────────────────

    pub(super) fn open_ram_dialog(&mut self) {
        if disk::is_admin() {
            ram::enable_debug_privilege();
        }
        let r = &mut self.tools.dev.ram;
        r.list = ram::processes();
        r.sel = None;
        r.open = true;
    }

    fn open_ram_now(&mut self, pid: u32, name: &str) {
        let dev = format!("ram:{pid}");
        if let Some(i) = self.docs.iter().position(|d| d.device.as_deref() == Some(dev.as_str())) {
            self.active = i;
            return;
        }
        match RamSource::open(pid) {
            Ok(src) => {
                let ro = !src.writable();
                let mut doc = Document::open_device(Box::new(src), dev, format!("{name} (PID {pid})"));
                if !self.cfg.ram_fold {
                    doc.folds.clear();
                }
                // 처음 읽을 수 있는 곳으로
                if let Some(&(s, _)) = doc.buf.source.data_ranges().and_then(|r| r.first()) {
                    doc.set_caret(s, false);
                }
                self.docs.push(doc);
                self.active = self.docs.len() - 1;
                self.tools.dev.show_sections = true;
                if ro {
                    self.status = t!("쓰기 권한 없이 열었습니다(읽기 전용).", "Opened without write access (read-only).").into();
                }
            }
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    fn ram_open_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.dev.ram.open {
            return;
        }
        let mut open = true;
        let mut chosen: Option<(u32, String)> = None;
        let mut restart = false;
        let mut cancel = false;
        crate::theme::dialog(t!("메인 메모리 열기", "Open main memory")).open(&mut open).collapsible(false).default_size([520.0, 460.0]).show(ctx, |ui| {
            restart = admin_hint(ui);
            let r = &mut self.tools.dev.ram;
            ui.horizontal(|ui| {
                ui.add(crate::theme::field(&mut r.filter).desired_width(260.0).hint_text(t!("이름이나 PID로 찾기", "Search by name or PID")));
                if ui.add(crate::theme::secondary(t!("새로 고침", "Refresh"))).clicked() {
                    r.list = ram::processes();
                }
            });
            let f = r.filter.to_lowercase();
            let mut rows: Vec<&ProcessInfo> = r.list.iter().filter(|p| f.is_empty() || p.name.to_lowercase().contains(&f) || p.pid.to_string().contains(&f)).collect();
            match r.sort {
                1 => rows.sort_by_key(|p| p.pid),
                2 => rows.sort_by_key(|p| p.bits),
                _ => rows.sort_by_key(|p| p.name.to_lowercase()),
            }
            if r.desc {
                rows.reverse();
            }
            let mut sort_click = None;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_size(egui::vec2(480.0, 300.0));
                ui.horizontal(|ui| {
                    for (k, (label, w)) in [(t!("이름", "Name"), 260.0), ("PID", 80.0), (t!("종류", "Type"), 80.0)].into_iter().enumerate() {
                        let arrow = if r.sort == k as u8 { if r.desc { " ▼" } else { " ▲" } } else { "" };
                        let b = egui::Button::new(RichText::new(format!("{label}{arrow}")).strong()).frame(false);
                        // The name column is left-aligned like its rows; numbers stay centered
                        let r = if k == 0 { left_cell(ui, w, 18.0, b) } else { ui.add_sized([w, 18.0], b) };
                        if r.clicked() {
                            sort_click = Some(k as u8);
                        }
                    }
                });
                let h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical().max_height(300.0).show_rows(ui, h, rows.len(), |ui, range| {
                    for p in &rows[range] {
                        ui.horizontal(|ui| {
                            let resp = left_cell(ui, 260.0, h, egui::Button::selectable(r.sel == Some(p.pid), p.name.as_str()).truncate());
                            ui.add_sized([80.0, h], egui::Label::new(p.pid.to_string()));
                            ui.add_sized([80.0, h], egui::Label::new(match p.bits {
                                32 => t!("32비트", "32-bit"),
                                64 => t!("64비트", "64-bit"),
                                _ => "?",
                            }));
                            if resp.clicked() {
                                r.sel = Some(p.pid);
                            }
                            if resp.double_clicked() {
                                chosen = Some((p.pid, p.name.clone()));
                            }
                        });
                    }
                });
            });
            if let Some(k) = sort_click {
                if r.sort == k {
                    r.desc = !r.desc;
                } else {
                    r.sort = k;
                    r.desc = false;
                }
            }
            if ui.checkbox(&mut self.cfg.ram_fold, t!("접근할 수 없는 메모리 영역 숨기기", "Hide inaccessible memory regions")).changed() {
                self.cfg.save();
            }
            let r = &mut self.tools.dev.ram;
            crate::theme::footer(ui, |ui| {
                if ui.add_enabled(r.sel.is_some(), crate::theme::primary(ui, t!("열기", "Open"))).clicked() {
                    if let Some(p) = r.list.iter().find(|p| Some(p.pid) == r.sel) {
                        chosen = Some((p.pid, p.name.clone()));
                    }
                }
                if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            open = false;
        }
        if restart {
            self.restart_as_admin();
        }
        if let Some((pid, name)) = chosen {
            self.tools.dev.ram.open = false;
            self.open_ram_now(pid, &name);
        } else if !open {
            self.tools.dev.ram.open = false;
        }
    }

    // ── 관리자 권한 ───────────────────────────────

    pub(super) fn restart_as_admin(&mut self) {
        if self.docs.iter().any(|d| d.is_modified()) {
            self.message = Some(t!("저장하지 않은 문서가 있습니다. 먼저 저장하거나 닫은 뒤 다시 시도하세요.", "There are unsaved documents. Save or close them first, then try again.").into());
            return;
        }
        let files: Vec<String> = self.docs.iter().filter_map(|d| d.path.as_ref()).map(|p| p.display().to_string()).collect();
        if disk::restart_elevated(&files) {
            self.quit_now = true;
        } else {
            self.status = t!("관리자 권한으로 다시 시작하지 못했습니다(취소됨).", "Could not restart as administrator (cancelled).").into();
        }
    }

    // ── 섹터 도구 모음 ─────────────────────────────

    pub(super) fn sector_toolbar(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let Some(ss) = d.buf.source.sector_size() else { return };
        let ss = ss as u64;
        let count = d.len().div_ceil(ss).max(1);
        let cur = (d.caret / ss).min(count - 1);
        let text = &mut self.tools.dev.sector_text;
        ui.horizontal(|ui| {
            let mut go = None;
            if ui.button("|◀").on_hover_text(t!("첫 섹터", "First sector")).clicked() {
                go = Some(0);
            }
            if ui.button("◀").on_hover_text(t!("이전 섹터", "Previous sector")).clicked() {
                go = Some(cur.saturating_sub(1));
            }
            ui.label(t!("섹터", "Sector"));
            let resp = ui.add(egui::TextEdit::singleline(text).desired_width(110.0).hint_text(cur.to_string()));
            if !resp.has_focus() && !resp.lost_focus() {
                *text = cur.to_string();
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Ok(n) = text.trim().parse::<u64>() {
                    go = Some(n.min(count - 1));
                }
            }
            ui.label(format!("/ {}", count - 1));
            if ui.button("▶").on_hover_text(t!("다음 섹터", "Next sector")).clicked() {
                go = Some((cur + 1).min(count - 1));
            }
            if ui.button("▶|").on_hover_text(t!("마지막 섹터", "Last sector")).clicked() {
                go = Some(count - 1);
            }
            ui.separator();
            ui.label(tf!("섹터 크기: {ss} 바이트", "Sector size: {ss} bytes"));
            if d.device.is_none() && ui.small_button(t!("변경...", "Change...")).clicked() {
                self.tools.dev.sector.path = None;
                self.tools.dev.sector.text = ss.to_string();
                self.tools.dev.sector.open = true;
            }
            if let Some(s) = go {
                d.set_caret(s * ss, false);
                d.caret_to_top = true;
            }
        });
    }

    // ── 메모리 섹션 목록 ───────────────────────────

    pub(super) fn has_sections(&self) -> bool {
        self.docs.get(self.active).is_some_and(|d| !d.buf.source.regions().is_empty())
    }

    pub(super) fn sections_panel(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let regions = d.buf.source.regions().to_vec();
        let caret = d.caret;
        ui.horizontal(|ui| {
            if ui.small_button(t!("새로 고침 (F5)", "Refresh (F5)")).clicked() && !d.is_modified() {
                d.reload();
            }
        });
        let only = ui.memory(|m| m.data.get_temp::<bool>(egui::Id::unique("sections_only_committed"))).unwrap_or(true);
        let mut only2 = only;
        ui.checkbox(&mut only2, t!("커밋된 영역만", "Committed only"));
        if only2 != only {
            ui.memory_mut(|m| m.data.insert_temp(egui::Id::unique("sections_only_committed"), only2));
        }
        let rows: Vec<&ram::Region> = regions.iter().filter(|r| !only2 || r.state == 0x1000).collect();
        let h = ui.text_style_height(&egui::TextStyle::Monospace) + 6.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut jump = None;
        // Columns as wide as their widest text: the names are not in the fixed-width font
        // everywhere (Korean), so padding with spaces would not line them up
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let cells = |r: &ram::Region| [format!("{:012X}", r.base), human_size(r.size), r.kind_name().to_string(), r.protect_name(), r.state_name().to_string(), r.module.clone()];
        let width = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::WHITE).size().x;
        let mut widths = [width("000000000000"), width("1023.9 MB"), 0.0, 0.0, 0.0, 0.0];
        // Few different texts among many rows: each is measured once
        let mut names = std::collections::HashSet::new();
        let mut protects = std::collections::HashSet::new();
        for r in &rows {
            for (k, s) in [(2, r.kind_name()), (4, r.state_name()), (5, r.module.as_str())] {
                if names.insert((k, s)) {
                    widths[k] = widths[k].max(width(s));
                }
            }
            if protects.insert((r.state, r.protect)) {
                widths[3] = widths[3].max(width(&r.protect_name()));
            }
        }
        const GAP: f32 = 12.0;
        const PAD: f32 = 6.0;
        let total = widths.iter().sum::<f32>() + GAP * 5.0 + PAD * 2.0;
        egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, h, rows.len(), |ui, range| {
            for r in &rows[range] {
                let inside = caret >= r.base && caret < r.base + r.size;
                let color = if r.readable() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
                let resp = ui.add_sized([ui.available_width().max(total), h], egui::Button::selectable(inside, RichText::new(" ").monospace()));
                let text = cells(r);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, inside, text.join(" ")));
                let mut x = resp.rect.left() + PAD;
                for (k, s) in text.iter().enumerate() {
                    // The size is a number: right-aligned
                    let (at, align) = if k == 1 { (x + widths[k], egui::Align2::RIGHT_CENTER) } else { (x, egui::Align2::LEFT_CENTER) };
                    ui.painter().text(egui::pos2(at, resp.rect.center().y), align, s, font.clone(), color);
                    x += widths[k] + GAP;
                }
                if resp.clicked() {
                    jump = Some(r.base);
                }
            }
        });
        if let Some(a) = jump {
            d.set_caret(a, false);
        }
    }

    // ── 디스크 복제 ───────────────────────────────

    pub(super) fn open_clone_dialog(&mut self) {
        let c = &mut self.tools.dev.clone;
        c.list = disk::list();
        c.src = None;
        c.dst = None;
        c.confirm = false;
        c.open = true;
    }

    fn clone_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.dev.clone.open {
            return;
        }
        let mut open = true;
        let mut start = false;
        let mut restart = false;
        let mut cancel = false;
        crate::theme::dialog(t!("디스크 복제", "Disk clone")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            restart = admin_hint(ui);
            let c = &mut self.tools.dev.clone;
            let name = |sel: Option<usize>, list: &[DiskInfo]| match sel.and_then(|i| list.get(i)) {
                Some(d) => format!("{} ({}, {})", d.name, d.kind.label(), d.size.map(human_size).unwrap_or_default()),
                None => t!("디스크 이미지 파일", "Disk image file").into(),
            };
            for (k, label) in [t!("소스 디스크(&S)", "Source disk(&S)"), t!("목표 디스크(&T)", "Target disk(&T)")].into_iter().enumerate() {
                crate::theme::label(ui, &label.replace("(&S)", "").replace("(&T)", ""));
                let sel = if k == 0 { &mut c.src } else { &mut c.dst };
                egui::ComboBox::from_id_salt(("clone", k)).width(420.0).selected_text(name(*sel, &c.list)).show_ui(ui, |ui| {
                    ui.selectable_value(sel, None, t!("디스크 이미지 파일", "Disk image file"));
                    for (i, d) in c.list.iter().enumerate() {
                        if k == 1 && d.system {
                            continue; // 시스템 디스크에는 쓰지 않는다
                        }
                        ui.selectable_value(sel, Some(i), name(Some(i), &c.list));
                    }
                });
                if sel.is_none() {
                    let file = if k == 0 { &mut c.src_file } else { &mut c.dst_file };
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(file).desired_width(340.0));
                        if ui.button(t!("찾아보기...", "Browse...")).clicked() {
                            let dlg = crate::filedlg::new().add_filter(t!("디스크 이미지", "Disk images"), &["img", "iso", "bin", "dd", "raw"]).add_filter(t!("모든 파일", "All files"), &["*"]);
                            let p = if k == 0 { dlg.pick_file() } else { dlg.save_file() };
                            if let Some(p) = p {
                                *file = p.display().to_string();
                            }
                        }
                    });
                }
                ui.add_space(6.0);
            }
            let src = c.src.map(|i| c.list[i].path.clone()).unwrap_or(c.src_file.clone());
            let dst = c.dst.map(|i| c.list[i].path.clone()).unwrap_or(c.dst_file.clone());
            let valid = !src.trim().is_empty() && !dst.trim().is_empty() && src != dst;
            if c.dst.is_some() {
                crate::theme::callout(ui, true, |ui| ui.label(t!("목표 디스크의 모든 데이터를 덮어씁니다.", "All data on the target disk will be overwritten.")));
            }
            crate::theme::footer(ui, |ui| {
                if ui.add_enabled(valid, crate::theme::danger(ui, t!("복제...", "Clone..."))).clicked() {
                    c.confirm = true;
                }
                if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            open = false;
        }
        if restart {
            self.restart_as_admin();
        }
        if self.tools.dev.clone.confirm {
            let c = &self.tools.dev.clone;
            let dst_name = c.dst.map(|i| c.list[i].name.clone()).unwrap_or(c.dst_file.clone());
            let m = crate::theme::modal(ctx, "clone_confirm").show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.label(egui::RichText::new(t!("디스크 복제", "Disk clone")).size(16.0).strong());
                ui.add_space(8.0);
                ui.add(egui::Label::new(tf!("{dst_name}의 내용을 모두 덮어씁니다. 되돌릴 수 없습니다. 계속할까요?", "Everything on {dst_name} will be overwritten. This cannot be undone. Continue?")).wrap());
                crate::theme::footer(ui, |ui| {
                    if ui.add(crate::theme::danger(ui, t!("복제 시작", "Start cloning"))).clicked() {
                        start = true;
                    }
                    if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                        self.tools.dev.clone.confirm = false;
                    }
                });
            });
            if m.should_close() {
                self.tools.dev.clone.confirm = false;
            }
        }
        if start {
            let c = &mut self.tools.dev.clone;
            c.confirm = false;
            let src = c.src.map(|i| c.list[i].path.clone()).unwrap_or(c.src_file.clone());
            let dst = c.dst.map(|i| c.list[i].path.clone()).unwrap_or(c.dst_file.clone());
            if self.tools.job.is_some() {
                self.message = Some(t!("다른 작업이 진행 중입니다.", "Another task is running.").into());
                return;
            }
            // 목표 디스크가 열려 있으면 닫아야 한다
            if self.docs.iter().any(|d| d.device.as_deref() == Some(dst.as_str()) || d.path.as_ref().is_some_and(|p| p.display().to_string() == dst)) {
                self.message = Some(t!("목표가 열려 있습니다. 먼저 닫으세요.", "The target is open. Close it first.").into());
                return;
            }
            match CloneJob::new(&src, &dst) {
                Ok(j) => {
                    c.open = false;
                    self.tools.job = Some(Job::Clone(Box::new(j)));
                }
                Err(e) => self.message = Some(tf!("복제를 시작할 수 없습니다: {e}", "Cannot start cloning: {e}")),
            }
        }
        if !open {
            self.tools.dev.clone.open = false;
        }
    }

    pub(super) fn device_dialogs(&mut self, ctx: &egui::Context) {
        self.disk_open_dialog(ctx);
        self.write_warn_dialog(ctx);
        self.sector_dialog(ctx);
        self.ram_open_dialog(ctx);
        self.clone_dialog(ctx);
    }
}

/// A fixed-size cell whose button text is left-aligned (a horizontal layout centers button text).
fn left_cell(ui: &mut egui::Ui, w: f32, h: f32, b: egui::Button<'_>) -> egui::Response {
    ui.allocate_ui_with_layout(egui::vec2(w, h), egui::Layout::top_down(egui::Align::Min), |ui| ui.add(b.min_size(egui::vec2(w, h)))).inner
}