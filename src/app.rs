//! 메인 창: 메뉴, 탭, 상태 표시줄, 대화상자.

use crate::config::Config;
use crate::document::{parse_hex, Column, Document};
use crate::encoding::{CharTable, Encoding};
use crate::hexview::{self, DisplayMode, MenuCmd, OffsetBase, ViewAction};
use egui::{Button, Key, KeyboardShortcut, Modifiers, Ui};
use std::path::PathBuf;

mod devices;
mod options;
mod toolwin;
mod layout;
mod toolbar;
use layout::WinLayout;
mod fill;
use fill::FillDlg;
mod fileio;
mod tools;
use tools::Tools;

fn parse_num(s: &str, base: OffsetBase) -> Option<u64> {
    let s = s.trim().replace(['_', ' '], "");
    if s.is_empty() {
        return None;
    }
    let (s, radix) = if let Some(rest) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        (rest.to_string(), 16)
    } else {
        (s, base.radix())
    };
    u64::from_str_radix(&s, radix).ok()
}

#[derive(Default)]
struct GotoDlg {
    open: bool,
    text: String,
    base: Option<OffsetBase>,
    /// 0 = 처음부터, 1 = 현재 위치에서 앞으로, 2 = 현재 위치에서 뒤로, 3 = 끝에서 뒤로
    rel: u8,
    error: Option<String>,
    focus: bool,
}

#[derive(Default)]
struct BlockDlg {
    open: bool,
    start: String,
    end: String,
    use_length: bool,
    base: Option<OffsetBase>,
    error: Option<String>,
}

#[derive(Default)]
struct BprDlg {
    open: bool,
    text: String,
}

#[derive(Default)]
struct InsertDlg {
    open: bool,
    count: String,
    base: Option<OffsetBase>,
    pattern: String,
    error: Option<String>,
}


enum Pending {
    Close(usize),
    Exit,
}

pub struct App {
    docs: Vec<Document>,
    active: usize,
    cfg: Config,
    table: CharTable,
    table_enc: Encoding,
    untitled: usize,
    clip_internal: Option<(String, Vec<u8>)>,
    /// Large copy kept in a temporary file, valid while the system clipboard sequence number is unchanged
    clip_ext: Option<(u32, std::sync::Arc<crate::extfile::ExtFile>)>,
    goto: GotoDlg,
    block: BlockDlg,
    bpr: BprDlg,
    insert: InsertDlg,
    fill: FillDlg,
    pending: Option<Pending>,
    allow_exit: bool,
    about: bool,
    message: Option<String>,
    /// Filtered-text notice to show: Some(true) = clipboard copy, Some(false) = selection used as text
    filter_note: Option<bool>,
    status: String,
    tools: Tools,
    quit_now: bool,
    layout: WinLayout,
    /// Re-arrange cascaded windows on the next frame
    relayout: bool,
    /// Editor area size the cascade was last arranged for
    cascade_size: egui::Vec2,
    /// Files handed over by later launches (single instance)
    open_rx: Option<std::sync::mpsc::Receiver<crate::instance::OpenRequest>>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, req: crate::instance::OpenRequest) -> Self {
        let cfg = Config::load();
        cfg.apply_lang();
        crate::setup_fonts(&cc.egui_ctx, &cfg.font_name);
       cc.egui_ctx.set_visuals(if cfg.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
        let layout = if cfg.first_maximized { WinLayout::Maximized } else { WinLayout::Cascade };
        let mut app = Self {
            layout,
            relayout: false,
            cascade_size: egui::Vec2::ZERO,
            docs: Vec::new(),
            active: 0,
            table: CharTable::new(cfg.view.encoding),
            table_enc: cfg.view.encoding,
            cfg,
            untitled: 0,
            clip_internal: None,
            clip_ext: None,
            filter_note: None,
            goto: GotoDlg::default(),
            block: BlockDlg::default(),
            bpr: BprDlg::default(),
            insert: InsertDlg::default(),
            fill: FillDlg::default(),
            pending: None,
            allow_exit: false,
            about: false,
            message: None,
            status: String::new(),
            tools: Tools::default(),
            quit_now: false,
            open_rx: None,
        };
        if !app.cfg.multi_instance {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = cc.egui_ctx.clone();
            crate::instance::listen(tx, move || ctx.request_repaint());
            app.open_rx = Some(rx);
        }
        app.open_request(req);
        app
    }

    fn open_request(&mut self, req: crate::instance::OpenRequest) {
        for f in req.files {
            self.open_path(f);
            if req.readonly {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.readonly = true;
                }
            }
        }
    }

    /// Files sent by another launch: open them and bring this window to the front.
    fn poll_open_requests(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.open_rx else { return };
        let reqs: Vec<_> = rx.try_iter().collect();
        for r in reqs {
            self.open_request(r);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn device_menu_items(&mut self, ui: &mut Ui) {
        if ui.add(Button::new(t!("디스크 열기...", "Open disk...")).shortcut_text("Ctrl+Shift+D")).clicked() {
            ui.close();
            self.open_disk_dialog();
        }
        if ui.button(t!("디스크 이미지 열기...", "Open disk image...")).clicked() {
            ui.close();
            self.open_image_dialog();
        }
        if ui.add(Button::new(t!("메인 메모리 열기...", "Open main memory...")).shortcut_text("Ctrl+Shift+M")).clicked() {
            ui.close();
            self.open_ram_dialog();
        }
    }

    fn doc(&mut self) -> Option<&mut Document> {
        self.docs.get_mut(self.active)
    }

    fn open_path(&mut self, p: PathBuf) {
        if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&p)) {
            self.active = i;
            return;
        }
        match Document::open_file(&p) {
            Ok(d) => {
                self.docs.push(d);
                self.active = self.docs.len() - 1;
                self.cfg.push_recent(p);
                self.cfg.save();
            }
            Err(e) => self.message = Some(tf!("파일을 열 수 없습니다.\n{}\n\n{e}", "Cannot open the file.\n{}\n\n{e}", p.display())),
        }
    }

    fn new_doc(&mut self) {
        self.untitled += 1;
        self.docs.push(Document::new_untitled(self.untitled));
        self.active = self.docs.len() - 1;
    }

    fn open_dialog(&mut self) {
        if let Some(files) = rfd::FileDialog::new().set_title(t!("열기", "Open")).pick_files() {
            for f in files {
                self.open_path(f);
            }
        }
    }

    fn save(&mut self, idx: usize) -> bool {
        let Some(d) = self.docs.get_mut(idx) else { return false };
        if d.device.is_some() {
            return match d.save_device() {
                Ok(()) => {
                    self.status = tf!("저장함: {}", "Saved: {}", d.title);
                    true
                }
                Err(e) => {
                    self.message = Some(tf!("저장하지 못했습니다.\n{}\n\n{e}", "Could not save.\n{}\n\n{e}", d.title));
                    false
                }
            };
        }
        match d.path.clone() {
            Some(p) => self.save_as_path(idx, p),
            None => self.save_as(idx),
        }
    }

    fn save_as(&mut self, idx: usize) -> bool {
        let Some(d) = self.docs.get(idx) else { return false };
        let mut dlg = rfd::FileDialog::new().set_title(t!("다른 이름으로 저장", "Save as")).set_file_name(&d.title);
        if let Some(dir) = d.path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        match dlg.save_file() {
            Some(p) => self.save_as_path(idx, p),
            None => false,
        }
    }

    fn save_as_path(&mut self, idx: usize, p: PathBuf) -> bool {
        let backup = self.cfg.make_backup;
        let d = &mut self.docs[idx];
        if d.device.is_some() {
            // 디스크·메모리 문서: 내용을 이미지 파일로 저장 (문서는 그대로)
            return match d.write_all_to(&p) {
                Ok(()) => {
                    self.status = tf!("이미지로 저장함: {}", "Saved as image: {}", p.display());
                    true
                }
                Err(e) => {
                    self.message = Some(tf!("저장하지 못했습니다.\n{}\n\n{e}", "Could not save.\n{}\n\n{e}", p.display()));
                    false
                }
            };
        }
        match d.save_to(&p, backup) {
            Ok(()) => {
                self.status = tf!("저장함: {}", "Saved: {}", p.display());
                self.cfg.push_recent(p);
                self.cfg.save();
                true
            }
            Err(e) => {
                self.message = Some(tf!("저장하지 못했습니다.\n{}\n\n{e}", "Could not save.\n{}\n\n{e}", p.display()));
                false
            }
        }
    }

    fn save_selection(&mut self) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let Some((s, e)) = d.selection() else { return };
        if let Some(p) = rfd::FileDialog::new().set_title(t!("선택한 부분만 저장", "Save selection")).save_file() {
            let r = std::fs::File::create(&p).and_then(|mut f| d.write_range_to(&mut f, s, e));
            if let Err(e) = r {
                self.message = Some(tf!("저장하지 못했습니다.\n{e}", "Could not save.\n{e}"));
            }
        }
    }

    fn request_close(&mut self, idx: usize) {
        if self.docs.get(idx).is_some_and(|d| d.is_modified()) {
            self.active = idx;
            self.pending = Some(Pending::Close(idx));
        } else {
            self.close_now(idx);
        }
    }

    fn close_now(&mut self, idx: usize) {
        if idx < self.docs.len() {
            self.tools.on_doc_closed(idx);
            self.docs.remove(idx);
            if self.active >= self.docs.len() {
                self.active = self.docs.len().saturating_sub(1);
            }
        }
    }

    // ── 클립보드 ─────────────────────────────────────

    fn copy(&mut self) {
        self.copy_or_cut(false);
    }

    /// Copies the selection (and deletes it for cut). Selections over 16 MB go to a temporary file
    /// in a background job; the selection is deleted when that job has finished.
    fn copy_or_cut(&mut self, cut: bool) {
        const BIG: u64 = 16 << 20;
        let upper = self.cfg.view.upper_hex;
        let active = self.active;
        let Some(d) = self.docs.get_mut(active) else { return };
        let Some((s, e)) = d.selection() else { return };
        if e - s > BIG {
            if self.tools.job.is_some() {
                self.message = Some(t!("다른 작업이 진행 중입니다.", "Another task is running.").into());
                return;
            }
            match crate::extfile::ExtWriter::create() {
                Ok(w) => {
                    let version = d.buf.version();
                    self.tools.job = Some(tools::Job::ClipCopy(Box::new(tools::ClipCopy { doc: active, start: s, pos: s, end: e, version, writer: w, cut })));
                }
                Err(e) => self.message = Some(tf!("임시 파일을 만들 수 없습니다: {e}", "Cannot create a temporary file: {e}")),
            }
            return;
        }
        let Ok(bytes) = d.read_range(s, e) else { return };
        let text = match d.column {
            Column::Hex => bytes
                .iter()
                .map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") })
                .collect::<Vec<_>>()
                .join(" "),
            Column::Text => {
                let (t, filtered) = self.table.to_text(&bytes);
                if filtered && self.cfg.warn_filtered_clip {
                    self.filter_note = Some(true);
                }
                t
            }
        };
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text.clone());
        }
        self.clip_internal = Some((text, bytes));
        self.clip_ext = None;
        if cut {
            if let Some(d) = self.docs.get_mut(active) {
                d.delete_selection();
            }
        }
    }

    /// Puts a large copy on the internal clipboard; the system clipboard gets a short note.
    pub(super) fn set_clip_ext(&mut self, ext: crate::extfile::ExtFile) {
        let note = tf!(
            "[rhex] 바이너리 데이터 {} 바이트 - rhex에서 붙여넣으세요.",
            "[rhex] {} bytes of binary data - paste it in rhex.",
            ext.len()
        );
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(note);
        }
        self.clip_internal = None;
        self.clip_ext = Some((clipboard_seq(), std::sync::Arc::new(ext)));
    }

    /// The large internal copy, if nothing else was copied to the system clipboard since.
    fn current_clip_ext(&self) -> Option<std::sync::Arc<crate::extfile::ExtFile>> {
        self.clip_ext.as_ref().filter(|(seq, _)| *seq == clipboard_seq()).map(|(_, e)| e.clone())
    }

    fn clipboard_text() -> Option<String> {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }

    /// 클립보드 문자열을 바이트로: 우리가 복사한 것이면 원래 바이트, 16진 열이면 16진 해석, 아니면 텍스트 인코딩.
    fn clip_bytes(&self, text: &str, column: Column) -> Vec<u8> {
        if let Some((t, b)) = &self.clip_internal {
            if t == text {
                return b.clone();
            }
        }
        if column == Column::Hex {
            if let Some(b) = parse_hex(text) {
                return b;
            }
        }
        let mut out = Vec::with_capacity(text.len());
        for ch in text.chars() {
            let b = self.table.encode(ch).or_else(|| {
                (self.table_enc != Encoding::Ebcdic && (ch as u32) < 0x80).then_some(ch as u8)
            });
            out.push(b.unwrap_or(b'?'));
        }
        out
    }

    fn paste(&mut self, text: Option<String>, overwrite: bool) {
        if let Some(ext) = self.current_clip_ext() {
            if let Some(d) = self.doc() {
                d.paste_ext(&ext, overwrite);
            }
            return;
        }
        self.clip_ext = None;
        let Some(text) = text.or_else(Self::clipboard_text) else { return };
        let Some(col) = self.docs.get(self.active).map(|d| d.column) else { return };
        let bytes = self.clip_bytes(&text, col);
        if let Some(d) = self.doc() {
            if overwrite {
                d.paste_overwrite(&bytes);
            } else {
                d.paste_insert(&bytes);
            }
        }
    }

    fn copy_offset(&mut self, ctx: &egui::Context) {
        let base = self.cfg.view.offset_base;
        if let Some(d) = self.docs.get(self.active) {
            ctx.copy_text(base.format(d.caret, 1));
        }
    }

    fn run_menu_cmd(&mut self, cmd: MenuCmd, ctx: &egui::Context) {
        match cmd {
            MenuCmd::Cut => {
                if self.doc().is_some() {
                    self.copy_or_cut(true);
                }
            }
            MenuCmd::Copy => self.copy(),
            MenuCmd::PasteInsert => self.paste(None, false),
            MenuCmd::PasteOverwrite => self.paste(None, true),
            MenuCmd::Delete => {
                if let Some(d) = self.doc() {
                    d.delete_forward();
                }
            }
            MenuCmd::SelectAll => {
                if let Some(d) = self.doc() {
                    d.select_all();
                }
            }
            MenuCmd::SelectBlock => self.open_block_dlg(),
            MenuCmd::FillSelection => self.fill.open = true,
            MenuCmd::InsertBytes => self.insert.open = true,
            MenuCmd::CopyOffset => self.copy_offset(ctx),
        }
    }

    fn open_block_dlg(&mut self) {
        let base = self.cfg.view.offset_base;
        if let Some(d) = self.docs.get(self.active) {
            let (s, e) = d.selection().unwrap_or((d.caret, d.caret));
            self.block.start = base.format(s, 1);
            self.block.end = base.format(e.saturating_sub(1).max(s), 1);
            self.block.base.get_or_insert(base);
            self.block.error = None;
            self.block.open = true;
        }
    }

    fn set_encoding(&mut self, e: Encoding) {
        self.cfg.view.encoding = e;
        self.cfg.save();
    }

    // ── 단축키 ─────────────────────────────────────

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let sc = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        let ctrl = Modifiers::COMMAND;
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        if sc(ctrl, Key::N) {
            self.new_doc();
        }
        if sc(ctrl, Key::O) {
            self.open_dialog();
        }
        if sc(ctrl_shift, Key::S) {
            for i in 0..self.docs.len() {
                if self.docs[i].is_modified() {
                    self.save(i);
                }
            }
        } else if sc(ctrl, Key::S) {
            self.save(self.active);
        }
        if sc(ctrl, Key::F4) || sc(ctrl, Key::W) {
            self.request_close(self.active);
        }
        if sc(ctrl_shift, Key::Z) || sc(ctrl, Key::Y) {
            if let Some(d) = self.doc() {
                d.redo();
            }
        } else if sc(ctrl, Key::Z) {
            if let Some(d) = self.doc() {
                d.undo();
            }
        }
        if sc(ctrl, Key::A) {
            if let Some(d) = self.doc() {
                d.select_all();
            }
        }
        if sc(ctrl, Key::B) {
            self.paste(None, true);
        }
        if sc(ctrl, Key::E) {
            self.open_block_dlg();
        }
        if sc(ctrl, Key::G) {
            self.goto.open = true;
            self.goto.focus = true;
            self.goto.error = None;
        }
        if sc(Modifiers::NONE, Key::F5) {
            let fold = self.cfg.ram_fold;
            if let Some(d) = self.doc() {
                if !d.is_modified() {
                    d.reload();
                    if !fold && d.device.is_some() {
                        d.folds.clear();
                    }
                }
            }
        }
        if sc(ctrl_shift, Key::D) {
            self.open_disk_dialog();
        }
        if sc(ctrl_shift, Key::M) {
            self.open_ram_dialog();
        }
        if sc(Modifiers::CTRL, Key::Tab) && !self.docs.is_empty() {
            self.active = (self.active + 1) % self.docs.len();
        }
        if sc(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) && !self.docs.is_empty() {
            self.active = (self.active + self.docs.len() - 1) % self.docs.len();
        }
        // 북마크: Ctrl+Shift+숫자 = 설정, Ctrl+숫자 = 이동
        const NUMS: [Key; 10] = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (n, k) in NUMS.iter().enumerate() {
            if sc(ctrl_shift, *k) {
                if let Some(d) = self.doc() {
                    d.bookmarks[n] = Some(d.caret);
                    self.status = tf!("북마크 {n} 설정", "Bookmark {n} set");
                }
            } else if sc(ctrl, *k) {
                if let Some(d) = self.doc() {
                    if let Some(p) = d.bookmarks[n] {
                        d.set_caret(p, false);
                    }
                }
            }
        }
    }

    // ── 메뉴 ─────────────────────────────────────

    fn menu_bar(&mut self, ui: &mut Ui) {
        let has_doc = !self.docs.is_empty();
        let (has_sel, can_edit, can_undo, can_redo, modified) = match self.docs.get(self.active) {
            Some(d) => (d.selection().is_some(), d.can_edit(), d.buf.can_undo(), d.buf.can_redo(), d.is_modified()),
            None => (false, false, false, false, false),
        };
        let ctx = ui.ctx().clone();

        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t!("파일", "File"), |ui| {
                if ui.add(Button::new(t!("새로 만들기", "New")).shortcut_text("Ctrl+N")).clicked() {
                    self.new_doc();
                    ui.close();
                }
                if ui.add(Button::new(t!("열기...", "Open...")).shortcut_text("Ctrl+O")).clicked() {
                    ui.close();
                    self.open_dialog();
                }
                ui.menu_button(t!("최근에 사용한 파일", "Recent files"), |ui| {
                    if self.cfg.recent.is_empty() {
                        ui.add_enabled(false, Button::new(t!("(없음)", "(none)")));
                    }
                    for p in self.cfg.recent.clone() {
                        if ui.button(p.display().to_string()).clicked() {
                            ui.close();
                            self.open_path(p);
                        }
                    }
                });
                ui.menu_button(t!("최근에 사용한 디스크 이미지", "Recent disk images"), |ui| {
                    if self.cfg.recent_images.is_empty() {
                        ui.add_enabled(false, Button::new(t!("(없음)", "(none)")));
                    }
                    for (p, sz) in self.cfg.recent_images.clone() {
                        if ui.button(tf!("{}  ({sz} 바이트 섹터)", "{}  ({sz}-byte sectors)", p.display())).clicked() {
                            ui.close();
                            self.open_image_path(p, sz);
                        }
                    }
                });
                ui.separator();
                self.device_menu_items(ui);
                ui.separator();
                if ui.add_enabled(has_doc, Button::new(t!("저장", "Save")).shortcut_text("Ctrl+S")).clicked() {
                    ui.close();
                    self.save(self.active);
                }
                if ui.add_enabled(has_doc, Button::new(t!("다른 이름으로 저장...", "Save as..."))).clicked() {
                    ui.close();
                    self.save_as(self.active);
                }
                if ui.add_enabled(has_doc, Button::new(t!("모두 저장", "Save all")).shortcut_text("Ctrl+Shift+S")).clicked() {
                    ui.close();
                    for i in 0..self.docs.len() {
                        if self.docs[i].is_modified() {
                            self.save(i);
                        }
                    }
                }
                if ui.add_enabled(has_sel, Button::new(t!("선택한 부분만 저장...", "Save selection..."))).clicked() {
                    ui.close();
                    self.save_selection();
                }
                ui.separator();
                ui.menu_button(t!("가져오기", "Import"), |ui| {
                    use crate::export::ImportFormat;
                    for f in [ImportFormat::IntelHex, ImportFormat::SRecord, ImportFormat::TekExtended] {
                        if ui.button(f.label()).clicked() {
                            ui.close();
                            self.import_file(f);
                        }
                    }
                });
                ui.add_enabled_ui(has_doc, |ui| {
                    ui.menu_button(t!("내보내기", "Export"), |ui| {
                        use crate::export::Format;
                        for group in [&Format::SOURCE[..], &Format::FORMATTED[..], &Format::RECORDS[..], &Format::PLAIN[..]] {
                            for &f in group {
                                if ui.button(f.label()).clicked() {
                                    ui.close();
                                    self.export_to_file(f);
                                }
                            }
                            ui.separator();
                        }
                        if ui.button(t!("내보내기 설정...", "Export settings...")).clicked() {
                            ui.close();
                            self.tools.io.export_settings = true;
                        }
                    });
                });
                ui.separator();
                if ui.add_enabled(has_doc, Button::new(t!("닫기", "Close")).shortcut_text("Ctrl+F4")).clicked() {
                    ui.close();
                    self.request_close(self.active);
                }
                if ui.add_enabled(has_doc, Button::new(t!("모두 닫기", "Close all"))).clicked() {
                    ui.close();
                    for i in (0..self.docs.len()).rev() {
                        if !self.docs[i].is_modified() {
                            self.close_now(i);
                        }
                    }
                    if let Some(i) = self.docs.iter().position(|d| d.is_modified()) {
                        self.request_close(i);
                    }
                }
                ui.separator();
                if ui.add_enabled(has_doc, Button::new(t!("인쇄...", "Print...")).shortcut_text("Ctrl+P")).clicked() {
                    ui.close();
                    self.print_doc();
                }
                ui.separator();
                if ui.button(t!("끝내기", "Exit")).clicked() {
                    ui.close();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });

            ui.menu_button(t!("편집", "Edit"), |ui| {
                let mut cmd = None;
                if ui.add_enabled(can_undo, Button::new(t!("되돌리기", "Undo")).shortcut_text("Ctrl+Z")).clicked() {
                    if let Some(d) = self.doc() {
                        d.undo();
                    }
                    ui.close();
                }
                if ui.add_enabled(can_redo, Button::new(t!("다시 실행", "Redo")).shortcut_text("Ctrl+Shift+Z")).clicked() {
                    if let Some(d) = self.doc() {
                        d.redo();
                    }
                    ui.close();
                }
                ui.separator();
                if ui.add_enabled(has_sel && can_edit, Button::new(t!("잘라내기", "Cut")).shortcut_text("Ctrl+X")).clicked() {
                    cmd = Some(MenuCmd::Cut);
                }
                if ui.add_enabled(has_sel, Button::new(t!("복사", "Copy")).shortcut_text("Ctrl+C")).clicked() {
                    cmd = Some(MenuCmd::Copy);
                }
                ui.add_enabled_ui(has_sel, |ui| {
                    ui.menu_button(t!("다른 형식으로 복사", "Copy as"), |ui| {
                        use crate::export::Format;
                        for group in [&Format::SOURCE[..], &Format::FORMATTED[..]] {
                            for &f in group {
                                if ui.button(f.label()).clicked() {
                                    ui.close();
                                    self.copy_as(f);
                                }
                            }
                            ui.separator();
                        }
                        for f in [Format::HexValues, Format::Text] {
                            if ui.button(f.label()).clicked() {
                                ui.close();
                                self.copy_as(f);
                            }
                        }
                    });
                });
                if ui.add_enabled(can_edit, Button::new(t!("붙여넣기 삽입", "Paste insert")).shortcut_text("Ctrl+V")).clicked() {
                    cmd = Some(MenuCmd::PasteInsert);
                }
                if ui.add_enabled(can_edit, Button::new(t!("붙여넣기 덮어쓰기", "Paste overwrite")).shortcut_text("Ctrl+B")).clicked() {
                    cmd = Some(MenuCmd::PasteOverwrite);
                }
                if ui.add_enabled(can_edit, Button::new(t!("삭제", "Delete")).shortcut_text("Del")).clicked() {
                    cmd = Some(MenuCmd::Delete);
                }
                if ui.add_enabled(has_doc, Button::new(t!("현재 오프셋 복사", "Copy offset"))).clicked() {
                    cmd = Some(MenuCmd::CopyOffset);
                }
                ui.separator();
                if ui.add_enabled(has_doc, Button::new(t!("전체 선택", "Select all")).shortcut_text("Ctrl+A")).clicked() {
                    cmd = Some(MenuCmd::SelectAll);
                }
                if ui.add_enabled(has_doc, Button::new(t!("블록 선택...", "Select block...")).shortcut_text("Ctrl+E")).clicked() {
                    cmd = Some(MenuCmd::SelectBlock);
                }
                ui.separator();
                if ui.add_enabled(can_edit, Button::new(t!("바이트 삽입...", "Insert bytes..."))).clicked() {
                    cmd = Some(MenuCmd::InsertBytes);
                }
                if ui.add_enabled(has_sel && can_edit, Button::new(t!("선택 영역 채우기...", "Fill selection..."))).clicked() {
                    cmd = Some(MenuCmd::FillSelection);
                }
                ui.separator();
                if let Some(d) = self.doc() {
                    ui.checkbox(&mut d.insert_mode, t!("삽입 모드 (Insert)", "Insert mode (Insert)"));
                    ui.checkbox(&mut d.readonly, t!("읽기 전용", "Read-only"));
                }
                if let Some(c) = cmd {
                    ui.close();
                    self.run_menu_cmd(c, &ctx);
                }
            });

            ui.menu_button(t!("찾기", "Find"), |ui| {
                if ui.add_enabled(has_doc, Button::new(t!("찾기...", "Find...")).shortcut_text("Ctrl+F")).clicked() {
                    ui.close();
                    self.open_search(false);
                }
                if ui.add_enabled(has_doc, Button::new(t!("다음 찾기", "Find next")).shortcut_text("F3")).clicked() {
                    ui.close();
                    self.find_again(true);
                }
                if ui.add_enabled(has_doc, Button::new(t!("뒤로 다시 찾기", "Find previous")).shortcut_text("Shift+F3")).clicked() {
                    ui.close();
                    self.find_again(false);
                }
                if ui.add_enabled(has_doc, Button::new(t!("바꾸기...", "Replace...")).shortcut_text("Ctrl+R")).clicked() {
                    ui.close();
                    self.open_search(true);
                }
                ui.separator();
                if ui.add_enabled(has_doc, Button::new(t!("이동...", "Go to...")).shortcut_text("Ctrl+G")).clicked() {
                    self.goto.open = true;
            self.goto.focus = true;
                    self.goto.error = None;
                    ui.close();
                }
            });

            ui.menu_button(t!("보기", "View"), |ui| {
                let v = &mut self.cfg.view;
                let mut changed = false;
                changed |= ui.radio_value(&mut v.mode, DisplayMode::HexAndText, t!("16진수와 텍스트", "Hex and text")).clicked();
                changed |= ui.radio_value(&mut v.mode, DisplayMode::Hex, t!("16진수만", "Hex only")).clicked();
                changed |= ui.radio_value(&mut v.mode, DisplayMode::Text, t!("텍스트만", "Text only")).clicked();
                ui.separator();
                if ui.button(t!("행당 바이트...", "Bytes per row...")).clicked() {
                    self.bpr.text = v.bytes_per_row.to_string();
                    self.bpr.open = true;
                    ui.close();
                }
                changed |= ui.checkbox(&mut v.fit_to_window, t!("창 너비에 맞추기", "Fit to window width")).changed();
                ui.menu_button(t!("바이트 그룹 크기", "Byte grouping"), |ui| {
                    for g in [1usize, 2, 4, 8, 16] {
                        changed |= ui.radio_value(&mut v.group, g, g.to_string()).clicked();
                    }
                });
                ui.menu_button(t!("텍스트 인코딩", "Character set"), |ui| {
                    for e in Encoding::ALL {
                        changed |= ui.radio_value(&mut v.encoding, e, e.label()).clicked();
                    }
                });
                ui.menu_button(t!("오프셋 표시 진법", "Offset base"), |ui| {
                    changed |= ui.radio_value(&mut v.offset_base, OffsetBase::Hex, t!("16진수", "Hexadecimal")).clicked();
                    changed |= ui.radio_value(&mut v.offset_base, OffsetBase::Dec, t!("10진수", "Decimal")).clicked();
                    changed |= ui.radio_value(&mut v.offset_base, OffsetBase::Oct, t!("8진수", "Octal")).clicked();
                });
                changed |= ui.checkbox(&mut v.upper_hex, t!("16진수 대문자", "Uppercase hex")).changed();
                ui.horizontal(|ui| {
                    ui.label(t!("글꼴 크기", "Font size"));
                    changed |= ui.add(egui::DragValue::new(&mut v.font_size).range(8.0..=40.0).speed(0.2)).changed();
                });
                if ui.checkbox(&mut self.cfg.dark, t!("어두운 테마", "Dark theme")).changed() {
                    ctx.set_visuals(if self.cfg.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
                    changed = true;
                }
                ui.separator();
                if ui.add_enabled(has_doc && !modified, Button::new(t!("새로 고침", "Refresh")).shortcut_text("F5")).clicked() {
                    if let Some(d) = self.docs.get_mut(self.active) {
                        d.reload();
                    }
                    ui.close();
                }
                ui.menu_button("Language / 언어", |ui| {
                    let mut pick = |ui: &mut Ui, l: Option<crate::i18n::Lang>, label: &str, cfg: &mut Config| {
                        if ui.radio(cfg.lang == l, label).clicked() {
                            cfg.lang = l;
                            cfg.apply_lang();
                            cfg.save();
                            ui.close();
                        }
                    };
                    pick(ui, None, t!("Windows 설정 따르기", "Same as Windows"), &mut self.cfg);
                    for l in crate::i18n::Lang::ALL {
                        pick(ui, Some(l), l.native_name(), &mut self.cfg);
                    }
                });
                ui.separator();
                ui.menu_button(t!("도구 모음", "Toolbars"), |ui| {
                    changed |= ui.checkbox(&mut self.cfg.show_std_toolbar, t!("표준", "Standard")).changed();
                    changed |= ui.checkbox(&mut self.cfg.show_fmt_toolbar, t!("형식", "Format")).changed();
                    ui.separator();
                    if ui.button(t!("사용자 지정...", "Customize...")).clicked() {
                        ui.close();
                        self.open_toolbar_customize();
                    }
                });
                ui.checkbox(&mut self.tools.show_inspector, t!("데이터 변환기", "Data inspector"));
                ui.checkbox(&mut self.tools.dev.show_sections, t!("메모리 섹션 목록", "Memory sections"));
                if ui.checkbox(&mut self.tools.show_results, t!("결과 (체크섬 · 검색 결과)", "Results (checksums · search results)")).clicked() {
                    ui.close();
                }
                if changed {
                    self.cfg.save();
                }
            });

            ui.menu_button(t!("분석", "Analysis"), |ui| {
                if ui.add_enabled(has_doc, Button::new(t!("체크섬...", "Checksums..."))).clicked() {
                    ui.close();
                    self.tools.checksum.open = true;
                }
                if ui.add_enabled(has_doc, Button::new(t!("통계", "Statistics"))).clicked() {
                    ui.close();
                    self.start_stats();
                }
                ui.menu_button(t!("파일 비교", "File compare"), |ui| {
                    if ui.add_enabled(has_doc, Button::new(t!("비교...", "Compare...")).shortcut_text("Ctrl+K")).clicked() {
                        ui.close();
                        self.open_compare();
                    }
                    let cmp = self.tools.compare.active.is_some();
                    if ui.add_enabled(cmp, Button::new(t!("다음 차이", "Next difference")).shortcut_text("F6")).clicked() {
                        ui.close();
                        self.compare_step(true);
                    }
                    if ui.add_enabled(cmp, Button::new(t!("이전 차이", "Previous difference")).shortcut_text("Shift+F6")).clicked() {
                        ui.close();
                        self.compare_step(false);
                    }
                    if ui.add_enabled(cmp, Button::new(t!("비교 끝내기", "Stop comparing"))).clicked() {
                        ui.close();
                        self.tools.compare.active = None;
                    }
                });
            });

            ui.menu_button(t!("도구", "Tools"), |ui| {
                self.device_menu_items(ui);
                ui.separator();
                ui.menu_button(t!("파일 도구", "File tools"), |ui| {
                    if ui.button(t!("분할...", "Split...")).clicked() {
                        ui.close();
                        self.open_split();
                    }
                    if ui.button(t!("연결...", "Concatenate...")).clicked() {
                        ui.close();
                        self.tools.io.concat.open = true;
                    }
                    if ui.button(t!("안전하게 삭제 (Shredder)...", "Shred files (secure delete)...")).clicked() {
                        ui.close();
                        self.tools.io.shred.open = true;
                    }
                });
                if ui.button(t!("디스크 복제...", "Disk clone...")).clicked() {
                    ui.close();
                    self.open_clone_dialog();
                }
                ui.separator();
                if ui.checkbox(&mut self.cfg.disk_ro_default, t!("기본적으로 디스크를 읽기 전용으로 열기", "Open disks read-only by default")).changed() {
                    self.cfg.save();
                }
                if ui.checkbox(&mut self.cfg.disk_write_warn, t!("쓰기 권한으로 디스크 열 때 알리기", "Warn when opening a disk with write access")).changed() {
                    self.cfg.save();
                }
                if !crate::disk::is_admin() && ui.button(t!("관리자 권한으로 다시 시작", "Restart as administrator")).clicked() {
                    ui.close();
                    self.restart_as_admin();
                }
                ui.separator();
                if ui.checkbox(&mut self.cfg.make_backup, t!("저장할 때 백업 파일(.bak) 만들기", "Create backup (.bak) when saving")).changed() {
                    self.cfg.save();
                }
                ui.separator();
                if ui.button(t!("설정...", "Options...")).clicked() {
                    ui.close();
                    self.open_options(None);
                }
            });

            ui.menu_button(t!("창", "Window"), |ui| {
                for l in [WinLayout::Maximized, WinLayout::Cascade, WinLayout::TileHorizontal, WinLayout::TileVertical] {
                    if ui.radio(self.layout == l, l.label()).clicked() {
                        self.set_layout(l);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.add_enabled(!self.docs.is_empty(), Button::new(t!("모두 닫기", "Close all"))).clicked() {
                    ui.close();
                    for i in (0..self.docs.len()).rev() {
                        self.request_close(i);
                        if self.pending.is_some() {
                            break;
                        }
                    }
                }
                ui.separator();
                for i in 0..self.docs.len() {
                    let d = &self.docs[i];
                    let label = format!("{}{}", d.title, if d.is_modified() { " *" } else { "" });
                    if ui.radio(self.active == i, label).clicked() {
                        self.active = i;
                        ui.close();
                    }
                }
                if self.docs.is_empty() {
                    ui.add_enabled(false, Button::new(t!("(열린 창 없음)", "(no open windows)")));
                }
            });

            ui.menu_button(t!("도움말", "Help"), |ui| {
                if ui.button(t!("정보", "About")).clicked() {
                    self.about = true;
                    ui.close();
                }
            });
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let mut close = None;
        ui.horizontal_wrapped(|ui| {
            for i in 0..self.docs.len() {
                let d = &self.docs[i];
                let label = format!("{}{}", d.title, if d.is_modified() { " *" } else { "" });
                let r = ui.selectable_label(self.active == i, label);
                if r.clicked() {
                    self.active = i;
                }
                if r.middle_clicked() {
                    close = Some(i);
                }
                if let Some(p) = &d.path {
                    r.on_hover_text(p.display().to_string());
                }
                if ui.small_button("×").on_hover_text(t!("닫기", "Close")).clicked() {
                    close = Some(i);
                }
                ui.separator();
            }
        });
        if let Some(i) = close {
            self.request_close(i);
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let base = self.cfg.view.offset_base;
        ui.horizontal(|ui| {
            if let Some(d) = self.docs.get(self.active) {
                ui.label(tf!("오프셋({}): {}", "Offset({}): {}", base.suffix(), base.format(d.caret, 1)));
                ui.separator();
                if let Some((s, e)) = d.selection() {
                    ui.label(tf!("블록({}): {}-{}  길이({}): {}", "Block({}): {}-{}  Length({}): {}", base.suffix(), base.format(s, 1), base.format(e - 1, 1), base.suffix(), base.format(e - s, 1)));
                    ui.separator();
                }
                ui.label(tf!("크기: {} 바이트", "Size: {} bytes", d.len()));
                ui.separator();
                ui.label(if d.readonly { t!("읽기 전용", "Read-only") } else if d.insert_mode { t!("삽입", "Insert") } else { t!("덮어쓰기", "Overwrite") });
            }
            if !self.status.is_empty() {
                ui.separator();
                ui.label(&self.status);
            }
        });
    }

    // ── 대화상자 ─────────────────────────────────────

    fn base_radio(ui: &mut Ui, base: &mut OffsetBase) {
        ui.horizontal(|ui| {
            ui.radio_value(base, OffsetBase::Hex, t!("16진수", "Hexadecimal"));
            ui.radio_value(base, OffsetBase::Dec, t!("10진수", "Decimal"));
            ui.radio_value(base, OffsetBase::Oct, t!("8진수", "Octal"));
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let view_base = self.cfg.view.offset_base;

        // Esc: 열린 대화상자 닫기
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.goto.open = false;
            self.block.open = false;
            self.bpr.open = false;
            self.insert.open = false;
            self.fill.close();
            self.about = false;
        }

        // 이동
        if self.goto.open {
            let mut open = true;
            let mut go = false;
            egui::Window::new(t!("이동", "Go")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                let base = self.goto.base.get_or_insert(view_base);
                ui.horizontal(|ui| {
                    ui.label(t!("오프셋:", "Offset:"));
                    let r = ui.text_edit_singleline(&mut self.goto.text);
                    if std::mem::take(&mut self.goto.focus) {
                        r.request_focus();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        go = true;
                    }
                });
                Self::base_radio(ui, base);
                ui.label(t!("기준:", "Relative to:"));
                ui.radio_value(&mut self.goto.rel, 0, t!("처음부터", "Beginning"));
                ui.radio_value(&mut self.goto.rel, 1, t!("현재 위치에서 앞으로", "Current position, forward"));
                ui.radio_value(&mut self.goto.rel, 2, t!("현재 위치에서 뒤로", "Current position, backward"));
                ui.radio_value(&mut self.goto.rel, 3, t!("끝에서 뒤로", "End, backward"));
                if let Some(e) = &self.goto.error {
                    ui.colored_label(egui::Color32::RED, e);
                }
                if ui.button(t!("확인", "OK")).clicked() {
                    go = true;
                }
            });
            if go {
                let base = self.goto.base.unwrap_or(view_base);
                let mut text = self.goto.text.trim().to_string();
                let mut rel = self.goto.rel;
                if let Some(t) = text.strip_prefix('+') {
                    text = t.to_string();
                    rel = 1;
                } else if let Some(t) = text.strip_prefix('-') {
                    text = t.to_string();
                    rel = 2;
                }
                match (parse_num(&text, base), self.docs.get_mut(self.active)) {
                    (Some(n), Some(d)) => {
                        let len = d.len();
                        let target = match rel {
                            0 => Some(n),
                            1 => d.caret.checked_add(n),
                            2 => d.caret.checked_sub(n),
                            _ => len.checked_sub(n),
                        };
                        match target {
                            Some(t) if t <= len => {
                                d.set_caret(t, false);
                                open = false;
                            }
                            _ => self.goto.error = Some(tf!("오프셋이 범위를 벗어났습니다 (0 - {}).", "Offset out of range (0 - {}).", base.format(len, 1))),
                        }
                    }
                    _ => self.goto.error = Some(t!("올바른 숫자가 아닙니다.", "Not a valid number.").into()),
                }
            }
            self.goto.open = open;
        }

        // 블록 선택
        if self.block.open {
            let mut open = true;
            let mut ok = false;
            egui::Window::new(t!("블록 선택", "Select block")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                let base = self.block.base.get_or_insert(view_base);
                egui::Grid::new("blk").show(ui, |ui| {
                    ui.label(t!("시작 오프셋:", "Start offset:"));
                    ui.text_edit_singleline(&mut self.block.start);
                    ui.end_row();
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.block.use_length, false, t!("끝 오프셋", "End offset"));
                        ui.radio_value(&mut self.block.use_length, true, t!("길이", "Length"));
                    });
                    ui.text_edit_singleline(&mut self.block.end);
                    ui.end_row();
                });
                Self::base_radio(ui, base);
                if let Some(e) = &self.block.error {
                    ui.colored_label(egui::Color32::RED, e);
                }
                ok = ui.button(t!("확인", "OK")).clicked();
            });
            if ok {
                let base = self.block.base.unwrap_or(view_base);
                let s = parse_num(&self.block.start, base);
                let e = parse_num(&self.block.end, base);
                if let (Some(s), Some(e), Some(d)) = (s, e, self.docs.get_mut(self.active)) {
                    let end = if self.block.use_length { s.checked_add(e) } else { e.checked_add(1) };
                    match end {
                        Some(end) if end > s && end <= d.len() => {
                            d.select(s, end);
                            open = false;
                        }
                        _ => self.block.error = Some(t!("범위가 올바르지 않습니다.", "Invalid range.").into()),
                    }
                } else {
                    self.block.error = Some(t!("올바른 숫자가 아닙니다.", "Not a valid number.").into());
                }
            }
            self.block.open = open;
        }

        // 행당 바이트
        if self.bpr.open {
            let mut open = true;
            let mut ok = false;
            egui::Window::new(t!("행당 바이트", "Bytes per row")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t!("행당 바이트:", "Bytes per row:"));
                    ui.text_edit_singleline(&mut self.bpr.text);
                });
                ok = ui.button(t!("확인", "OK")).clicked();
            });
            if ok {
                if let Ok(n) = self.bpr.text.trim().parse::<usize>() {
                    if (1..=1024).contains(&n) {
                        self.cfg.view.bytes_per_row = n;
                        self.cfg.view.fit_to_window = false;
                        self.cfg.save();
                        open = false;
                    }
                }
            }
            self.bpr.open = open;
        }

        // 바이트 삽입
        if self.insert.open {
            let mut open = true;
            let mut ok = false;
            egui::Window::new(t!("바이트 삽입", "Insert bytes")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                let base = self.insert.base.get_or_insert(OffsetBase::Dec);
                ui.horizontal(|ui| {
                    ui.label(t!("바이트 수:", "Byte count:"));
                    ui.text_edit_singleline(&mut self.insert.count);
                });
                Self::base_radio(ui, base);
                ui.horizontal(|ui| {
                    ui.label(t!("채우기 패턴 (16진):", "Fill pattern (hex):"));
                    ui.text_edit_singleline(&mut self.insert.pattern);
                });
                ui.label(t!("패턴을 비우면 00으로 채웁니다. 캐럿 위치에 삽입합니다.", "An empty pattern fills with 00. Bytes are inserted at the caret."));
                if let Some(e) = &self.insert.error {
                    ui.colored_label(egui::Color32::RED, e);
                }
                ok = ui.button(t!("확인", "OK")).clicked();
            });
            if ok {
                let base = self.insert.base.unwrap_or(OffsetBase::Dec);
                let pat = if self.insert.pattern.trim().is_empty() { Some(vec![0u8]) } else { parse_hex(&self.insert.pattern) };
                match (parse_num(&self.insert.count, base), pat) {
                    (Some(n), Some(pat)) if n > 0 && n <= 1 << 30 => {
                        let data: Vec<u8> = pat.iter().copied().cycle().take(n as usize).collect();
                        if let Some(d) = self.doc() {
                            let p = d.caret;
                            d.insert_at(p, &data);
                        }
                        open = false;
                    }
                    (_, None) => self.insert.error = Some(t!("패턴이 올바른 16진수가 아닙니다.", "The pattern is not valid hex.").into()),
                    _ => self.insert.error = Some(t!("바이트 수가 올바르지 않습니다 (1 - 1GB).", "Invalid byte count (1 - 1 GB).").into()),
                }
            }
            self.insert.open = open;
        }

        self.fill_dialog(ctx);

        // 정보
        if self.about {
            egui::Window::new(t!("정보", "About")).open(&mut self.about).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.heading("rhex");
                ui.label(tf!("버전 {}", "Version {}", env!("CARGO_PKG_VERSION")));
                ui.label(t!("Rust로 작성한 Windows용 헥스 편집기", "Hex editor for Windows written in Rust"));
            });
        }

        // 오류·알림 메시지
        if let Some(msg) = self.message.clone() {
            let m = egui::Modal::new(egui::Id::unique("msg")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(msg);
                ui.add_space(8.0);
                if ui.button(t!("확인", "OK")).clicked() {
                    ui.close();
                }
            });
            if m.should_close() {
                self.message = None;
            }
        }

        // 텍스트에 NUL이 있어 U+FFFD로 바꿨다는 알림 (HxD와 같은 내용, '다시 보지 않기' 가능)
        if let Some(clip) = self.filter_note {
            let mut hide = false;
            let m = egui::Modal::new(egui::Id::new("filter_note")).show(ctx, |ui| {
                ui.set_max_width(460.0);
                if clip {
                    ui.label(t!(
                        "클립보드에 복사한 텍스트가 필터링되었습니다. Windows 클립보드에서는 Null 문자가 문자열의 끝으로 해석되므로 �로 바꿨습니다.\n\nrhex 안에서 붙여넣을 때는 필터링되지 않은 원래 바이트를 쓰므로, 다른 프로그램과 데이터를 주고받을 때만 영향이 있습니다.",
                        "The text copied to the clipboard was filtered. Null characters end a string on the Windows clipboard, so they were replaced with �.\n\nPasting inside rhex uses the original, unfiltered bytes, so this only matters when exchanging data with other programs."
                    ));
                } else {
                    ui.label(t!(
                        "선택한 텍스트가 필터링되었습니다. Null 문자는 텍스트 입력란에서 문자열의 끝으로 해석되므로 �로 바꿨습니다.",
                        "The selected text was filtered. Null characters end a string in a text field, so they were replaced with �."
                    ));
                }
                ui.add_space(6.0);
                ui.checkbox(&mut hide, t!("이 알림을 다시 표시하지 않기", "Don't show this message again"));
                ui.add_space(4.0);
                if ui.button(t!("확인", "OK")).clicked() {
                    ui.close();
                }
            });
            if hide {
                if clip {
                    self.cfg.warn_filtered_clip = false;
                } else {
                    self.cfg.warn_filtered_sel = false;
                }
                self.cfg.save();
            }
            if m.should_close() {
                self.filter_note = None;
            }
        }

        // 저장 안 된 변경 확인
        if let Some(p) = &self.pending {
            let idx = match p {
                Pending::Close(i) => Some(*i),
                Pending::Exit => self.docs.iter().position(|d| d.is_modified()),
            };
            match idx {
                None => {
                    // 닫을 때 확인할 문서가 더 없음 → 종료 진행
                    self.pending = None;
                    self.allow_exit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Some(idx) => {
                    let title = self.docs[idx].title.clone();
                    let mut choice = None;
                    egui::Modal::new(egui::Id::unique("unsaved")).show(ctx, |ui| {
                        ui.label(tf!("\"{title}\"의 변경 내용을 저장할까요?", "Save changes to \"{title}\"?"));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button(t!("저장", "Save")).clicked() {
                                choice = Some(0);
                            }
                            if ui.button(t!("저장 안 함", "Don't save")).clicked() {
                                choice = Some(1);
                            }
                            if ui.button(t!("취소", "Cancel")).clicked() {
                                choice = Some(2);
                            }
                        });
                    });
                    let exiting = matches!(self.pending, Some(Pending::Exit));
                    match choice {
                        Some(0) => {
                            if self.save(idx) {
                                if exiting {
                                    // 다음 수정된 문서로
                                } else {
                                    self.close_now(idx);
                                    self.pending = None;
                                }
                            } else {
                                self.pending = None;
                            }
                        }
                        Some(1) => {
                            self.close_now(idx);
                            if !exiting {
                                self.pending = None;
                            }
                        }
                        Some(_) => self.pending = None,
                        None => {}
                    }
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // 창 닫기 요청: 저장 안 된 문서가 있으면 확인
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit {
            if self.docs.iter().any(|d| d.is_modified()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending = Some(Pending::Exit);
            }
        }

        // 끌어다 놓은 파일 열기
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for p in dropped {
            self.open_path(p);
        }

        // 제목 표시줄
        let title = match self.docs.get(self.active) {
            Some(d) => format!("rhex - [{}{}]", d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| d.title.clone()), if d.is_modified() { " *" } else { "" }),
            None => "rhex".to_string(),
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));

        if self.table_enc != self.cfg.view.encoding {
            self.table = CharTable::new(self.cfg.view.encoding);
            self.table_enc = self.cfg.view.encoding;
        }

        // 쓰지 않는 파일 핸들은 닫아 둔다(다른 프로그램이 파일을 바꾸거나 지울 수 있게)
        if self.tools.job.is_none() {
            for d in &mut self.docs {
                d.buf.source.release_idle(std::time::Duration::from_secs(3));
            }
            if !self.docs.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_secs(4));
            }
        }

        let modal_open = self.pending.is_some() || self.message.is_some() || self.filter_note.is_some();
        if !modal_open && self.tools.prompt.is_none() && !self.tools.opts.is_open() {
            self.tool_window_keys(&ctx);
            self.shortcuts(&ctx);
            self.tools_shortcuts(&ctx);
        }
        self.run_job(&ctx);
        self.poll_open_requests(&ctx);

        egui::Panel::top("menu").show(ui, |ui| {
            self.menu_bar(ui);
        });
        if self.cfg.show_std_toolbar || self.cfg.show_fmt_toolbar {
            egui::Panel::top("toolbars").show(ui, |ui| {
                if self.cfg.show_std_toolbar {
                    self.standard_toolbar(ui);
                }
                if self.cfg.show_fmt_toolbar {
                    self.format_toolbar(ui);
                }
            });
        }
        if !self.docs.is_empty() {
            egui::Panel::top("tabs").show(ui, |ui| self.tabs(ui));
        }
        if self.docs.get(self.active).is_some_and(|d| d.buf.source.sector_size().is_some()) {
            egui::Panel::top("sector_bar").show(ui, |ui| self.sector_toolbar(ui));
        }
        let mut tool_rects: Vec<(Option<toolwin::ToolWin>, egui::Rect)> = Vec::new();
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                self.status_bar(ui);
                self.job_status(ui);
            });
        });
        let shown = [
            (toolwin::ToolWin::Sections, self.tools.dev.show_sections && self.has_sections()),
            (toolwin::ToolWin::Results, self.tools.show_results),
            (toolwin::ToolWin::Inspector, self.tools.show_inspector && !self.docs.is_empty()),
        ];
        for (t, on) in shown {
            if on {
                if let Some(r) = self.show_tool(ui, t) {
                    tool_rects.push((Some(t), r));
                }
            }
        }
        for (t, r) in &tool_rects {
            toolwin::mark_active(ui, *r, self.tools.active_tool == *t);
        }

        let dialogs_open = self.goto.open || self.block.open || self.bpr.open || self.insert.open || self.fill.open || modal_open || self.tools.any_dialog_open();
        let mut actions = Vec::new();
        let editor_keys = !dialogs_open && self.tools.active_tool.is_none();
        let mut cascade_area = None;
        let central = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if let Some(acts) = self.compare_view(ui, editor_keys) {
                actions = acts;
            } else if !self.docs.is_empty() && self.layout == WinLayout::Cascade {
                let r = ui.available_rect_before_wrap();
                ui.allocate_rect(r, egui::Sense::hover());
                cascade_area = Some(r);
            } else if !self.docs.is_empty() && matches!(self.layout, WinLayout::TileHorizontal | WinLayout::TileVertical) {
                actions = self.tiled_view(ui, editor_keys, self.layout == WinLayout::TileHorizontal);
            } else if let Some(d) = self.docs.get_mut(self.active) {
                actions = hexview::show(ui, d, &self.cfg.view, self.cfg.palette(), &self.table, editor_keys);
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(t!("파일을 열거나 여기로 끌어다 놓으세요.  (Ctrl+O 열기, Ctrl+N 새로 만들기)", "Open a file or drop it here.  (Ctrl+O open, Ctrl+N new)"));
                });
            }
        });
        if let Some(area) = cascade_area {
            actions = self.cascade_view(&ctx, area, editor_keys);
        }
        if !dialogs_open {
            tool_rects.push((None, central.response.rect));
            self.tool_window_clicks(&ctx, &tool_rects);
        }

        for a in actions {
            match a {
                ViewAction::Copy => self.copy(),
                ViewAction::Cut => self.run_menu_cmd(MenuCmd::Cut, &ctx),
                ViewAction::Paste(s) => self.paste(Some(s), false),
                ViewAction::ContextMenu(c) => self.run_menu_cmd(c, &ctx),
            }
        }

        self.dialogs(&ctx);
        self.tool_dialogs(&ctx);
        self.fileio_dialogs(&ctx);
        self.device_dialogs(&ctx);
        self.options_dialog(&ctx);
        self.toolbar_customize_dialog(&ctx);
        if self.quit_now {
            self.allow_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn clipboard_seq() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}
