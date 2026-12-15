//! 3단계 화면: 가져오기·내보내기·다른 형식으로 복사, 인쇄, 파일 분할·연결·안전 삭제.

use super::App;
use super::tools::Job;
use crate::document::Document;
use crate::export::{Exporter, Format, ImportFormat, Meta};
use crate::fileops::{FileOp, NamePattern, ShredMethod, SIZE_PRESETS};
use egui::{Button, Color32, RichText};
use std::io::Write;
use std::path::PathBuf;

/// 내보내기 작업: 파일로 쓰거나(out) 클립보드로 모은다(clip).
pub struct ExportJob {
    pub doc: usize,
    pub fmt: Format,
    pub exp: Exporter,
    pub out: Option<(std::io::BufWriter<std::fs::File>, PathBuf)>,
    pub clip: Vec<u8>,
}

const CLIP_LIMIT: usize = 256 << 20;

pub struct SplitUi {
    pub open: bool,
    pub src: String,
    pub base: String,
    pub preset: Option<usize>,
    pub size: u64,
    pub unit: usize,
    pub pattern: NamePattern,
}

impl Default for SplitUi {
    fn default() -> Self {
        Self { open: false, src: String::new(), base: String::new(), preset: Some(0), size: 1, unit: 2, pattern: NamePattern::Ext000 }
    }
}

#[derive(Default)]
pub struct ConcatUi {
    pub open: bool,
    pub files: Vec<PathBuf>,
    pub sel: Option<usize>,
    pub out: String,
}

pub struct ShredUi {
    pub open: bool,
    pub files: Vec<PathBuf>,
    pub method: usize,
    pub random_passes: u32,
    pub confirm: bool,
}

impl Default for ShredUi {
    fn default() -> Self {
        Self { open: false, files: Vec::new(), method: 1, random_passes: 3, confirm: false }
    }
}

#[derive(Default)]
pub struct FileIoUi {
    pub split: SplitUi,
    pub concat: ConcatUi,
    pub shred: ShredUi,
    pub export_settings: bool,
}

const UNITS: [(&str, u64); 4] = [("바이트", 1), ("KB", 1 << 10), ("MB", 1 << 20), ("GB", 1 << 30)];

impl App {
    // ── 가져오기 ──────────────────────────────────

    pub(super) fn import_file(&mut self, fmt: ImportFormat) {
        let Some(p) = rfd::FileDialog::new().set_title(format!("{} 가져오기", fmt.label())).add_filter(fmt.label(), fmt.extensions()).add_filter("모든 파일", &["*"]).pick_file() else {
            return;
        };
        let text = match std::fs::read(&p) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                self.message = Some(format!("{}을(를) 읽을 수 없습니다: {e}", p.display()));
                return;
            }
        };
        match crate::export::import(fmt, &text) {
            Ok(segs) => {
                let buf = crate::buffer::PieceTable::from_segments(&segs);
                let title = format!("{} ({})", p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), fmt.label());
                let mut d = Document::from_table(buf, title);
                d.set_caret(segs[0].0, false);
                self.docs.push(d);
                self.active = self.docs.len() - 1;
                let bytes: u64 = segs.iter().map(|s| s.1.len() as u64).sum();
                self.status = format!("{} 구간, {} 바이트를 가져왔습니다. 빈틈은 정의되지 않은 구간으로 표시됩니다.", segs.len(), bytes);
            }
            Err(e) => self.message = Some(format!("{} 가져오기 실패\n{e}", fmt.label())),
        }
    }

    // ── 내보내기·복사 ─────────────────────────────

    fn export_meta(&self, d: &Document, whole_if_no_sel: bool) -> Option<Meta> {
        let (start, end) = match d.selection() {
            Some(s) => s,
            None if whole_if_no_sel => (0, d.len()),
            None => return None,
        };
        let v = &self.cfg.view;
        Some(Meta {
            name: d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| d.title.clone()),
            date: crate::print::local_time_string(),
            start,
            end,
            base: v.offset_base,
            bytes_per_row: v.bytes_per_row.max(1),
            group: v.group.max(1),
            mode: v.mode,
            upper: v.upper_hex,
        })
    }

    pub(super) fn export_to_file(&mut self, fmt: Format) {
        let Some(d) = self.docs.get(self.active) else { return };
        let Some(meta) = self.export_meta(d, true) else { return };
        let (fname, exts) = fmt.filter();
        let stem = d.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
        let Some(path) = rfd::FileDialog::new().set_title(format!("{} (으)로 내보내기", fmt.label())).add_filter(fname, exts).set_file_name(format!("{stem}.{}", exts[0])).save_file() else {
            return;
        };
        if d.path.as_ref() == Some(&path) {
            self.message = Some("편집 중인 파일 자신에게는 내보낼 수 없습니다.".into());
            return;
        }
        let exp = match Exporter::new(fmt, meta, self.cfg.export, self.table.clone(), &d.buf) {
            Ok(e) => e,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let file = match std::fs::File::create(&path) {
            Ok(f) => f,
            Err(e) => {
                self.message = Some(format!("{}을(를) 만들 수 없습니다: {e}", path.display()));
                return;
            }
        };
        self.tools.job = Some(Job::Export(Box::new(ExportJob { doc: self.active, fmt, exp, out: Some((std::io::BufWriter::new(file), path)), clip: Vec::new() })));
    }

    pub(super) fn copy_as(&mut self, fmt: Format) {
        let Some(d) = self.docs.get(self.active) else { return };
        let Some(meta) = self.export_meta(d, false) else { return };
        match Exporter::new(fmt, meta, self.cfg.export, self.table.clone(), &d.buf) {
            Ok(exp) => self.tools.job = Some(Job::Export(Box::new(ExportJob { doc: self.active, fmt, exp, out: None, clip: Vec::new() }))),
            Err(e) => self.message = Some(e),
        }
    }

    /// 내보내기 작업을 한 번 진행한다. 끝났거나 실패하면 true.
    pub(super) fn step_export(&mut self, j: &mut ExportJob) -> bool {
        let Some(d) = self.docs.get_mut(j.doc) else { return true };
        let mut chunk = Vec::new();
        if let Err(e) = j.exp.step(&mut d.buf, &mut chunk, 4 << 20) {
            self.message = Some(format!("내보내기 실패: {e}"));
            j.out = None;
            return true;
        }
        match &mut j.out {
            Some((w, p)) => {
                if let Err(e) = w.write_all(&chunk) {
                    self.message = Some(format!("{}에 쓸 수 없습니다: {e}", p.display()));
                    return true;
                }
            }
            None => {
                j.clip.extend_from_slice(&chunk);
                if j.clip.len() > CLIP_LIMIT {
                    self.message = Some("결과가 너무 커서(256 MB 초과) 클립보드에 넣을 수 없습니다. 내보내기를 사용하세요.".into());
                    return true;
                }
            }
        }
        if j.exp.done {
            self.finish_export(j);
            return true;
        }
        false
    }

    fn finish_export(&mut self, j: &mut ExportJob) {
        match j.out.take() {
            Some((mut w, p)) => match w.flush() {
                Ok(()) => self.status = format!("{}(으)로 내보냈습니다: {}", j.fmt.label(), p.display()),
                Err(e) => self.message = Some(format!("{}에 쓸 수 없습니다: {e}", p.display())),
            },
            None => {
                let text = String::from_utf8_lossy(&j.clip).into_owned();
                let ok = match arboard::Clipboard::new() {
                    Ok(mut cb) => {
                        if j.fmt == Format::Html {
                            cb.set_html(text.clone(), Some(text)).is_ok()
                        } else {
                            cb.set_text(text).is_ok()
                        }
                    }
                    Err(_) => false,
                };
                if ok {
                    self.status = format!("{} 형식으로 복사했습니다.", j.fmt.label());
                } else {
                    self.message = Some("클립보드를 열 수 없습니다.".into());
                }
            }
        }
    }

    // ── 인쇄 ──────────────────────────────────────

    pub(super) fn print_doc(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let has_sel = d.selection().is_some();
        let printer = match crate::print::choose(has_sel) {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let d = &self.docs[self.active];
        let Some(mut meta) = self.export_meta(d, true) else { return };
        if !printer.selection_only {
            meta.start = 0;
            meta.end = d.len();
        }
        if meta.end - meta.start > 16 << 20 {
            self.message = Some("인쇄 범위가 너무 큽니다 (최대 16 MB). 일부를 선택한 뒤 '선택 영역'으로 인쇄하세요.".into());
            return;
        }
        let title = meta.name.clone();
        let mut exp = match Exporter::new(Format::Editor, meta, self.cfg.export, self.table.clone(), &d.buf) {
            Ok(e) => e,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let d = &mut self.docs[self.active];
        let text = match exp.run_all(&mut d.buf) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let header = if lines.is_empty() { String::new() } else { lines.remove(0) };
        let offset_chars = lines.first().and_then(|l| l.find(' ')).unwrap_or(8);
        match printer.print(&crate::print::Content { title: &title, header: &header, lines: &lines, offset_chars }) {
            Ok(n) => self.status = format!("{n}쪽을 인쇄했습니다."),
            Err(e) => self.message = Some(e),
        }
    }

    // ── 파일 작업 대화상자 ─────────────────────────

    pub(super) fn open_split(&mut self) {
        let s = &mut self.tools.io.split;
        s.open = true;
        if s.src.is_empty() {
            if let Some(p) = self.docs.get(self.active).and_then(|d| d.path.clone()) {
                s.src = p.display().to_string();
                s.base = s.src.clone();
            }
        }
    }

    pub(super) fn fileio_dialogs(&mut self, ctx: &egui::Context) {
        self.split_dialog(ctx);
        self.concat_dialog(ctx);
        self.shred_dialog(ctx);
        self.export_settings_dialog(ctx);
    }

    fn split_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.io.split.open {
            return;
        }
        let mut open = true;
        let mut go = false;
        egui::Window::new("파일 분할").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            let s = &mut self.tools.io.split;
            ui.label("분할할 파일:");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut s.src).desired_width(380.0));
                if ui.button("...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_title("분할할 파일").pick_file() {
                        s.src = p.display().to_string();
                        s.base = s.src.clone();
                    }
                }
            });
            ui.label("부분 파일의 기본 이름(경로 포함):");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut s.base).desired_width(380.0));
                if ui.button("...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_title("부분 파일 이름").save_file() {
                        s.base = p.display().to_string();
                    }
                }
            });
            ui.group(|ui| {
                ui.label("부분 파일 크기");
                egui::ComboBox::from_id_salt("split_preset")
                    .width(260.0)
                    .selected_text(s.preset.map(|i| SIZE_PRESETS[i].0).unwrap_or("사용자 정의"))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.preset, None, "사용자 정의");
                        for (i, (n, _)) in SIZE_PRESETS.iter().enumerate() {
                            ui.selectable_value(&mut s.preset, Some(i), *n);
                        }
                    });
                ui.add_enabled_ui(s.preset.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut s.size).range(1..=u64::MAX / (1 << 30)));
                        egui::ComboBox::from_id_salt("split_unit").selected_text(UNITS[s.unit].0).show_ui(ui, |ui| {
                            for (i, (n, _)) in UNITS.iter().enumerate() {
                                ui.selectable_value(&mut s.unit, i, *n);
                            }
                        });
                    });
                });
            });
            ui.label("부분 파일의 이름 패턴:");
            for p in NamePattern::ALL {
                ui.radio_value(&mut s.pattern, p, p.label());
            }
            let base = PathBuf::from(&s.base);
            if !s.base.is_empty() {
                ui.label(RichText::new(format!("예: {}", s.pattern.path(&base, 0).display())).weak());
            }
            go = ui.add_enabled(!s.src.is_empty() && !s.base.is_empty(), Button::new("확인")).clicked();
        });
        self.tools.io.split.open &= open;
        if go {
            let s = &self.tools.io.split;
            let size = match s.preset {
                Some(i) => SIZE_PRESETS[i].1,
                None => s.size.saturating_mul(UNITS[s.unit].1),
            };
            match FileOp::split(&PathBuf::from(&s.src), &PathBuf::from(&s.base), s.pattern, size) {
                Ok(op) => {
                    self.tools.io.split.open = false;
                    self.tools.job = Some(Job::FileOp(Box::new(op)));
                }
                Err(e) => self.message = Some(format!("분할할 수 없습니다: {e}")),
            }
        }
    }

    fn concat_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.io.concat.open {
            return;
        }
        let mut open = true;
        let mut go = false;
        egui::Window::new("파일 연결").open(&mut open).collapsible(false).default_width(520.0).show(ctx, |ui| {
            let c = &mut self.tools.io.concat;
            ui.label("파일 목록(연결 순서):");
            ui.horizontal(|ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_size(egui::vec2(400.0, 180.0));
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for (i, f) in c.files.iter().enumerate() {
                            if ui.selectable_label(c.sel == Some(i), f.display().to_string()).clicked() {
                                c.sel = Some(i);
                            }
                        }
                    });
                });
                ui.vertical(|ui| {
                    if ui.button("추가...").clicked() {
                        if let Some(ps) = rfd::FileDialog::new().set_title("파일 추가").pick_files() {
                            c.files.extend(ps);
                        }
                    }
                    let has = c.sel.is_some_and(|i| i < c.files.len());
                    if ui.add_enabled(has, Button::new("삭제")).clicked() {
                        c.files.remove(c.sel.unwrap());
                        c.sel = None;
                    }
                    if ui.add_enabled(!c.files.is_empty(), Button::new("전체 삭제")).clicked() {
                        c.files.clear();
                        c.sel = None;
                    }
                    if ui.add_enabled(has && c.sel != Some(0), Button::new("▲ 위로")).clicked() {
                        let i = c.sel.unwrap();
                        c.files.swap(i, i - 1);
                        c.sel = Some(i - 1);
                    }
                    if ui.add_enabled(has && c.sel.is_some_and(|i| i + 1 < c.files.len()), Button::new("▼ 아래로")).clicked() {
                        let i = c.sel.unwrap();
                        c.files.swap(i, i + 1);
                        c.sel = Some(i + 1);
                    }
                });
            });
            ui.label("출력 파일 이름:");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.out).desired_width(400.0));
                if ui.button("...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_title("출력 파일 선택").save_file() {
                        c.out = p.display().to_string();
                    }
                }
            });
            go = ui.add_enabled(!c.files.is_empty() && !c.out.is_empty(), Button::new("확인")).clicked();
        });
        self.tools.io.concat.open &= open;
        if go {
            let c = &self.tools.io.concat;
            match FileOp::concat(c.files.clone(), &PathBuf::from(&c.out)) {
                Ok(op) => {
                    self.tools.io.concat.open = false;
                    self.tools.job = Some(Job::FileOp(Box::new(op)));
                }
                Err(e) => self.message = Some(format!("연결할 수 없습니다: {e}")),
            }
        }
    }

    fn shred_method(&self) -> ShredMethod {
        match self.tools.io.shred.method {
            0 => ShredMethod::Zeros,
            1 => ShredMethod::Dod,
            _ => ShredMethod::Random(self.tools.io.shred.random_passes),
        }
    }

    fn shred_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.io.shred.open {
            return;
        }
        let mut open = true;
        let mut go = false;
        let open_docs: Vec<PathBuf> = self.docs.iter().filter_map(|d| d.path.clone()).collect();
        egui::Window::new("안전하게 삭제 (Shredder)").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            let s = &mut self.tools.io.shred;
            ui.label("삭제할 파일:");
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_size(egui::vec2(420.0, 100.0));
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    let mut remove = None;
                    for (i, f) in s.files.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button("×").clicked() {
                                remove = Some(i);
                            }
                            ui.label(f.display().to_string());
                            if open_docs.contains(f) {
                                ui.colored_label(Color32::from_rgb(200, 120, 0), "(열려 있음)");
                            }
                        });
                    }
                    if let Some(i) = remove {
                        s.files.remove(i);
                    }
                });
            });
            if ui.button("파일 추가...").clicked() {
                if let Some(ps) = rfd::FileDialog::new().set_title("파일 삭제 (변경 불가능)").pick_files() {
                    for p in ps {
                        if !s.files.contains(&p) {
                            s.files.push(p);
                        }
                    }
                }
            }
            ui.group(|ui| {
                ui.label("삭제 방법:");
                ui.radio_value(&mut s.method, 0, "0으로 채우기 (1 패스)");
                ui.radio_value(&mut s.method, 1, "DoD 5220.22-M: 0x00, 0xFF, 무작위 (3 패스)");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut s.method, 2, "의사 난수:");
                    ui.add_enabled(s.method == 2, egui::DragValue::new(&mut s.random_passes).range(1..=35).suffix(" 패스"));
                });
            });
            ui.colored_label(Color32::RED, "삭제한 파일은 휴지통을 거치지 않으며 되돌릴 수 없습니다.");
            go = ui.add_enabled(!s.files.is_empty(), Button::new("삭제")).clicked();
        });
        self.tools.io.shred.open &= open;
        if go {
            self.tools.io.shred.confirm = true;
        }
        if self.tools.io.shred.confirm {
            let n = self.tools.io.shred.files.len();
            let opened = self.tools.io.shred.files.iter().filter(|f| open_docs.contains(f)).count();
            let mut choice = None;
            let m = egui::Modal::new(egui::Id::unique("shred_confirm")).show(ctx, |ui| {
                ui.heading("안전하게 삭제");
                ui.label(format!("{n}개 파일을 덮어쓴 뒤 삭제합니다. 되돌릴 수 없습니다. 계속할까요?"));
                if opened > 0 {
                    ui.colored_label(Color32::from_rgb(200, 120, 0), format!("이 중 {opened}개는 열려 있습니다. 저장하지 않은 변경 내용과 함께 먼저 닫습니다."));
                }
                ui.horizontal(|ui| {
                    if ui.button("삭제").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("취소").clicked() {
                        choice = Some(false);
                    }
                });
            });
            if m.should_close() && choice.is_none() {
                choice = Some(false);
            }
            if let Some(yes) = choice {
                self.tools.io.shred.confirm = false;
                if yes {
                    let files = self.tools.io.shred.files.clone();
                    // 열린 문서 먼저 닫기
                    for i in (0..self.docs.len()).rev() {
                        if self.docs[i].path.as_ref().is_some_and(|p| files.contains(p)) {
                            self.close_now(i);
                        }
                    }
                    match FileOp::shred(files, self.shred_method()) {
                        Ok(op) => {
                            self.tools.io.shred.open = false;
                            self.tools.io.shred.files.clear();
                            self.tools.job = Some(Job::FileOp(Box::new(op)));
                        }
                        Err(e) => self.message = Some(format!("삭제할 수 없습니다: {e}")),
                    }
                }
            }
        }
    }

    fn export_settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.tools.io.export_settings {
            return;
        }
        let mut open = true;
        let before = self.cfg.export;
        egui::Window::new("내보내기 설정").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            let e = &mut self.cfg.export;
            ui.group(|ui| {
                ui.label("소스 코드");
                ui.horizontal(|ui| {
                    ui.label("줄당 바이트 수:");
                    ui.add(egui::DragValue::new(&mut e.src_bytes_per_line).range(1..=4096));
                });
                ui.horizontal(|ui| {
                    ui.label("줄당 문자 수:");
                    ui.add(egui::DragValue::new(&mut e.src_chars_per_line).range(10..=4096));
                });
                ui.horizontal(|ui| {
                    ui.label("줄바꿈 기준:");
                    ui.radio_value(&mut e.src_wrap_by_chars, false, "바이트 수");
                    ui.radio_value(&mut e.src_wrap_by_chars, true, "문자 수");
                });
            });
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label("Motorola S-Record 줄당 바이트 수:");
                    ui.add(egui::DragValue::new(&mut e.srec_bytes_per_line).range(1..=250));
                });
            });
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label("Intel Hex 줄당 바이트 수:");
                    ui.add(egui::DragValue::new(&mut e.ihex_bytes_per_line).range(1..=255));
                });
            });
            if ui.button("기본값으로").clicked() {
                *e = crate::export::Opts::default();
            }
        });
        self.tools.io.export_settings &= open;
        if self.cfg.export != before {
            self.cfg.save();
        }
    }

    /// 파일 작업이 끝났을 때: 지운 파일은 최근 목록에서 뺀다.
    pub(super) fn finish_fileop(&mut self, op: &FileOp, msg: String) {
        let deleted = op.deleted();
        if !deleted.is_empty() {
            self.cfg.recent.retain(|r| !deleted.contains(r));
            self.cfg.save();
        }
        self.status = msg;
    }
}
