//! 메인 창: 메뉴, 탭, 상태 표시줄, 대화상자.

use crate::config::Config;
use crate::document::{parse_hex, Column, Document};
use crate::encoding::{CharTable, Encoding};
use crate::hexview::{self, DisplayMode, MenuCmd, OffsetBase, ViewAction};
use egui::{Key, KeyboardShortcut, Modifiers, Ui};
use std::path::PathBuf;

mod devices;
mod options;
mod insp;
mod toolwin;
mod layout;
mod toolbar;
use layout::WinLayout;
mod fill;
use fill::FillDlg;
mod fileio;
mod statusbar;
mod structure;
mod tools;
#[cfg(debug_assertions)]
mod shots;
use tools::Tools;

/// Installs rhex's themes (see `crate::theme`) and picks one from the setting.
pub(crate) fn apply_theme(ctx: &egui::Context, dark: bool) {
    crate::theme::apply(ctx, dark);
}

/// Green for "OK / match" that stays readable in both themes.
pub(crate) fn ok_color(v: &egui::Visuals) -> egui::Color32 {
    crate::theme::tokens(v.dark_mode).ok
}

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
    #[cfg(debug_assertions)]
    shot: Option<shots::Shot>,
    /// A document whose file another program changed or removed: (uid, what happened, it had edits, it shrank)
    disk_prompt: Option<(u64, crate::document::DiskChange, bool, bool)>,
    last_disk_check: std::time::Instant,
    /// The title last given to the window
    window_title: String,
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
    /// Main window handle, to remember its position (0 when unknown)
    hwnd: isize,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, req: crate::instance::OpenRequest) -> Self {
        let cfg = Config::load();
        cfg.apply_lang();
        crate::setup_fonts(&cc.egui_ctx, &cfg.font_name);
       apply_theme(&cc.egui_ctx, cfg.dark);
        // Ctrl+= / Ctrl+- 는 화면 전체가 아니라 헥스 글꼴 크기를 바꾼다 (shortcuts)
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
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
            #[cfg(debug_assertions)]
            shot: shots::Shot::from_env(),
            disk_prompt: None,
            last_disk_check: std::time::Instant::now(),
            window_title: String::new(),
            about: false,
            message: None,
            status: String::new(),
            tools: Tools::default(),
            quit_now: false,
            open_rx: None,
            hwnd: crate::winplace::hwnd_of(cc),
        };
        crate::filedlg::set_owner(app.hwnd);
        crate::winplace::restore(app.hwnd, app.cfg.window, app.cfg.window.is_some() && app.cfg.window_max);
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
        if ui.add(crate::theme::mi(t!("디스크 열기...", "Open disk...")).shortcut_text("Ctrl+Shift+D")).clicked() {
            ui.close();
            self.open_disk_dialog();
        }
        if ui.add(crate::theme::mi(t!("디스크 이미지 열기...", "Open disk image..."))).clicked() {
            ui.close();
            self.open_image_dialog();
        }
        if ui.add(crate::theme::mi(t!("메인 메모리 열기...", "Open main memory...")).shortcut_text("Ctrl+Shift+M")).clicked() {
            ui.close();
            self.open_ram_dialog();
        }
    }

    /// 헥스 화면 글꼴 크기 (8~40). 상태 표시줄에 알린다.
    fn set_font_size(&mut self, size: f32) {
        let size = size.round().clamp(8.0, 40.0);
        if size != self.cfg.view.font_size {
            self.cfg.view.font_size = size;
            self.cfg.save();
        }
        self.status = tf!("글꼴 크기 {}", "Font size {}", size);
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
        if let Some(files) = crate::filedlg::new().set_title(t!("열기", "Open")).pick_files() {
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
                    self.message = Some(save_error(&d.title, &e));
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
        let mut dlg = crate::filedlg::new().set_title(t!("다른 이름으로 저장", "Save as")).set_file_name(&d.title);
        if let Some(dir) = d.path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        match dlg.save_file() {
            Some(p) => self.save_as_path(idx, p),
            None => false,
        }
    }

    /// Looks for files that another program changed or removed (all documents, or just `only`).
    /// The view must show what a save would write, so a changed file is read again right away:
    /// without edits the document simply reloads; with edits they stay on top of the new data and
    /// the user is asked. Returns true when something was found.
    fn check_disk(&mut self, only: Option<usize>) -> bool {
        use crate::document::DiskChange;
        if self.disk_prompt.is_some() {
            return false;
        }
        for i in 0..self.docs.len() {
            if only.is_some_and(|o| o != i) {
                continue;
            }
            let d = &mut self.docs[i];
            let Some(change) = d.disk_change() else { continue };
            match change {
                DiskChange::Changed => {
                    let old_len = d.buf.source.len();
                    d.buf.source.invalidate();
                    let shrank = d.buf.source.len() < old_len;
                    if d.is_modified() {
                        d.buf.forget_history();
                        d.remember_disk();
                        self.disk_prompt = Some((d.uid, change, true, shrank));
                    } else {
                        d.reload();
                        self.status = tf!("다른 프로그램이 바꾼 파일을 다시 읽었습니다: {}", "Reloaded a file another program changed: {}", d.title);
                    }
                }
                DiskChange::Gone => {
                    d.disk_stamp = None;
                    self.disk_prompt = Some((d.uid, change, d.is_modified(), false));
                }
            }
            return true;
        }
        false
    }

    fn disk_prompt_ui(&mut self, ctx: &egui::Context) {
        use crate::document::DiskChange;
        let Some((uid, change, edited, shrank)) = self.disk_prompt else { return };
        let Some(idx) = self.docs.iter().position(|d| d.uid == uid) else {
            self.disk_prompt = None;
            return;
        };
        let title = self.docs[idx].title.clone();
        let mut choice = None;
        crate::theme::modal(ctx, "disk_change").show(ctx, |ui| {
            ui.set_max_width(460.0);
            match change {
                DiskChange::Changed => {
                    crate::theme::modal_title(ui, t!("다른 프로그램이 파일을 바꿨습니다", "Another program changed the file"));
                    ui.label(tf!(
                        "\"{title}\"이(가) 바깥에서 바뀌었습니다. 화면은 이제 새 내용 위에 저장하지 않은 변경을 보여 줍니다. 되돌리기 기록은 옛 내용을 가리키므로 지웠습니다.",
                        "\"{title}\" was changed outside rhex. The view now shows your unsaved changes on top of the new content. The undo history referred to the old content, so it was cleared."
                    ));
                    if shrank {
                        crate::theme::callout(ui, true, |ui| {
                            ui.label(t!("파일이 작아졌습니다. 새 파일 끝을 넘는 원래 부분은 읽을 수 없어 ??로 보이고, 이대로 저장하면 그 자리는 0으로 채워집니다.", "The file got smaller. Original parts past its new end cannot be read and show as ??; saving as is fills them with zeros."));
                        });
                    }
                    crate::theme::footer(ui, |ui| {
                        if ui.add(crate::theme::primary(ui, t!("다시 읽기 (변경 버림)", "Reload (discard changes)"))).clicked() {
                            choice = Some(0);
                        }
                        if ui.add(crate::theme::secondary(t!("변경 유지", "Keep changes"))).clicked() {
                            choice = Some(1);
                        }
                    });
                }
                DiskChange::Gone => {
                    crate::theme::modal_title(ui, t!("파일이 사라졌습니다", "The file is gone"));
                    ui.label(tf!(
                        "\"{title}\"이(가) 지워졌거나 옮겨졌습니다. 아직 읽어 두지 않은 부분은 더 읽을 수 없습니다. 내용을 남기려면 다른 이름으로 저장하세요.",
                        "\"{title}\" was deleted or moved. Parts not read yet can no longer be read. To keep the content, save it under another name."
                    ));
                    if edited {
                        crate::theme::note(ui, t!("저장하지 않은 변경이 있습니다.", "There are unsaved changes."));
                    }
                    crate::theme::footer(ui, |ui| {
                        if ui.add(crate::theme::primary(ui, t!("열어 두기", "Keep open"))).clicked() {
                            choice = Some(1);
                        }
                        if ui.add(crate::theme::secondary(t!("문서 닫기", "Close document"))).clicked() {
                            choice = Some(2);
                        }
                    });
                }
            }
        });
        match choice {
            Some(0) => {
                self.docs[idx].reload();
                self.disk_prompt = None;
            }
            Some(1) => self.disk_prompt = None,
            Some(2) => {
                self.disk_prompt = None;
                self.close_now(idx);
            }
            _ => {}
        }
    }

    fn save_as_path(&mut self, idx: usize, p: PathBuf) -> bool {
        // Saving over a file another program just changed: show the change first, save after
        if self.docs[idx].path.as_ref() == Some(&p) && self.docs[idx].device.is_none() && self.check_disk(Some(idx)) {
            return false;
        }
        let backup = self.cfg.make_backup;
        let d = &mut self.docs[idx];
        if d.device.is_some() {
            // 디스크·메모리 문서: 내용을 이미지 파일로 저장 (문서는 그대로)
            return match d.write_all_to_new(&p) {
                Ok(()) => {
                    self.status = tf!("이미지로 저장함: {}", "Saved as image: {}", p.display());
                    true
                }
                Err(e) => {
                    self.message = Some(save_error(&p.display().to_string(), &e));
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
                self.message = Some(save_error(&p.display().to_string(), &e));
                false
            }
        }
    }

    fn save_selection(&mut self) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let Some((s, e)) = d.selection() else { return };
        if let Some(p) = crate::filedlg::new().set_title(t!("선택한 부분만 저장", "Save selection")).save_file() {
            let r = crate::outfile::OutFile::create(&p).and_then(|mut f| {
                d.write_range_to(&mut f, s, e)?;
                f.commit()
            });
            if let Err(e) = r {
                self.message = Some(save_error("", &e));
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
            if self.active > idx {
                self.active -= 1; // 같은 문서가 계속 보이게
            } else if self.active >= self.docs.len() {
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
        // 확대·축소: Ctrl+= / Ctrl+- (Ctrl+휠은 헥스 화면에서)
        if sc(ctrl, Key::Equals) || sc(ctrl, Key::Plus) {
            self.set_font_size(self.cfg.view.font_size + 1.0);
        }
        if sc(ctrl, Key::Minus) {
            self.set_font_size(self.cfg.view.font_size - 1.0);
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

        egui::MenuBar::new().config(egui::containers::menu::MenuConfig::new().style(crate::theme::menu_style)).ui(ui, |ui| {
            ui.menu_button(t!("파일", "File"), |ui| {
                ui.set_min_width(crate::theme::MENU_MIN_W);
                if ui.add(crate::theme::mi(t!("새로 만들기", "New")).shortcut_text("Ctrl+N")).clicked() {
                    self.new_doc();
                    ui.close();
                }
                if ui.add(crate::theme::mi(t!("열기...", "Open...")).shortcut_text("Ctrl+O")).clicked() {
                    ui.close();
                    self.open_dialog();
                }
                ui.menu_button(crate::theme::sub(t!("최근에 사용한 파일", "Recent files")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    if self.cfg.recent.is_empty() {
                        ui.add_enabled(false, crate::theme::mi(t!("(없음)", "(none)")));
                    }
                    for p in self.cfg.recent.clone() {
                        if ui.add(crate::theme::mi(p.display().to_string())).clicked() {
                            ui.close();
                            self.open_path(p);
                        }
                    }
                });
                ui.menu_button(crate::theme::sub(t!("최근에 사용한 디스크 이미지", "Recent disk images")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    if self.cfg.recent_images.is_empty() {
                        ui.add_enabled(false, crate::theme::mi(t!("(없음)", "(none)")));
                    }
                    for (p, sz) in self.cfg.recent_images.clone() {
                        if ui.add(crate::theme::mi(tf!("{}  ({sz} 바이트 섹터)", "{}  ({sz}-byte sectors)", p.display()))).clicked() {
                            ui.close();
                            self.open_image_path(p, sz);
                        }
                    }
                });
                ui.separator();
                self.device_menu_items(ui);
                ui.separator();
                if ui.add_enabled(has_doc, crate::theme::mi(t!("저장", "Save")).shortcut_text("Ctrl+S")).clicked() {
                    ui.close();
                    self.save(self.active);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("다른 이름으로 저장...", "Save as..."))).clicked() {
                    ui.close();
                    self.save_as(self.active);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("모두 저장", "Save all")).shortcut_text("Ctrl+Shift+S")).clicked() {
                    ui.close();
                    for i in 0..self.docs.len() {
                        if self.docs[i].is_modified() {
                            self.save(i);
                        }
                    }
                }
                if ui.add_enabled(has_sel, crate::theme::mi(t!("선택한 부분만 저장...", "Save selection..."))).clicked() {
                    ui.close();
                    self.save_selection();
                }
                ui.separator();
                ui.menu_button(crate::theme::sub(t!("가져오기", "Import")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    use crate::export::ImportFormat;
                    for f in [ImportFormat::IntelHex, ImportFormat::SRecord, ImportFormat::TekExtended] {
                        if ui.add(crate::theme::mi(f.label())).clicked() {
                            ui.close();
                            self.import_file(f);
                        }
                    }
                });
                ui.add_enabled_ui(has_doc, |ui| {
                    ui.menu_button(crate::theme::sub(t!("내보내기", "Export")), |ui| {
                        ui.set_min_width(crate::theme::MENU_MIN_W);
                        use crate::export::Format;
                        for group in [&Format::SOURCE[..], &Format::FORMATTED[..], &Format::RECORDS[..], &Format::PLAIN[..]] {
                            for &f in group {
                                if ui.add(crate::theme::mi(f.label())).clicked() {
                                    ui.close();
                                    self.export_to_file(f);
                                }
                            }
                            ui.separator();
                        }
                        if ui.add(crate::theme::mi(t!("내보내기 설정...", "Export settings..."))).clicked() {
                            ui.close();
                            self.tools.io.export_settings = true;
                        }
                    });
                });
                ui.separator();
                if ui.add_enabled(has_doc, crate::theme::mi(t!("닫기", "Close")).shortcut_text("Ctrl+F4")).clicked() {
                    ui.close();
                    self.request_close(self.active);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("모두 닫기", "Close all"))).clicked() {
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
                if ui.add_enabled(has_doc, crate::theme::mi(t!("인쇄...", "Print...")).shortcut_text("Ctrl+P")).clicked() {
                    ui.close();
                    self.print_doc();
                }
                ui.separator();
                if ui.add(crate::theme::mi(t!("끝내기", "Exit"))).clicked() {
                    ui.close();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });

            ui.menu_button(t!("편집", "Edit"), |ui| {

                ui.set_min_width(crate::theme::MENU_MIN_W);
                let mut cmd = None;
                if ui.add_enabled(can_undo, crate::theme::mi(t!("되돌리기", "Undo")).shortcut_text("Ctrl+Z")).clicked() {
                    if let Some(d) = self.doc() {
                        d.undo();
                    }
                    ui.close();
                }
                if ui.add_enabled(can_redo, crate::theme::mi(t!("다시 실행", "Redo")).shortcut_text("Ctrl+Shift+Z")).clicked() {
                    if let Some(d) = self.doc() {
                        d.redo();
                    }
                    ui.close();
                }
                ui.separator();
                if ui.add_enabled(has_sel && can_edit, crate::theme::mi(t!("잘라내기", "Cut")).shortcut_text("Ctrl+X")).clicked() {
                    cmd = Some(MenuCmd::Cut);
                }
                if ui.add_enabled(has_sel, crate::theme::mi(t!("복사", "Copy")).shortcut_text("Ctrl+C")).clicked() {
                    cmd = Some(MenuCmd::Copy);
                }
                ui.add_enabled_ui(has_sel, |ui| {
                    ui.menu_button(crate::theme::sub(t!("다른 형식으로 복사", "Copy as")), |ui| {
                        ui.set_min_width(crate::theme::MENU_MIN_W);
                        use crate::export::Format;
                        for group in [&Format::SOURCE[..], &Format::FORMATTED[..]] {
                            for &f in group {
                                if ui.add(crate::theme::mi(f.label())).clicked() {
                                    ui.close();
                                    self.copy_as(f);
                                }
                            }
                            ui.separator();
                        }
                        for f in [Format::HexValues, Format::Text] {
                            if ui.add(crate::theme::mi(f.label())).clicked() {
                                ui.close();
                                self.copy_as(f);
                            }
                        }
                    });
                });
                if ui.add_enabled(can_edit, crate::theme::mi(t!("붙여넣기 삽입", "Paste insert")).shortcut_text("Ctrl+V")).clicked() {
                    cmd = Some(MenuCmd::PasteInsert);
                }
                if ui.add_enabled(can_edit, crate::theme::mi(t!("붙여넣기 덮어쓰기", "Paste overwrite")).shortcut_text("Ctrl+B")).clicked() {
                    cmd = Some(MenuCmd::PasteOverwrite);
                }
                if ui.add_enabled(can_edit, crate::theme::mi(t!("삭제", "Delete")).shortcut_text("Del")).clicked() {
                    cmd = Some(MenuCmd::Delete);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("현재 오프셋 복사", "Copy offset"))).clicked() {
                    cmd = Some(MenuCmd::CopyOffset);
                }
                ui.separator();
                if ui.add_enabled(has_doc, crate::theme::mi(t!("전체 선택", "Select all")).shortcut_text("Ctrl+A")).clicked() {
                    cmd = Some(MenuCmd::SelectAll);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("블록 선택...", "Select block...")).shortcut_text("Ctrl+E")).clicked() {
                    cmd = Some(MenuCmd::SelectBlock);
                }
                ui.separator();
                if ui.add_enabled(can_edit, crate::theme::mi(t!("바이트 삽입...", "Insert bytes..."))).clicked() {
                    cmd = Some(MenuCmd::InsertBytes);
                }
                if ui.add_enabled(has_sel && can_edit, crate::theme::mi(t!("선택 영역 채우기...", "Fill selection..."))).clicked() {
                    cmd = Some(MenuCmd::FillSelection);
                }
                ui.separator();
                if let Some(d) = self.doc() {
                    crate::theme::check(ui, &mut d.insert_mode, t!("삽입 모드 (Insert)", "Insert mode (Insert)"));
                    crate::theme::check(ui, &mut d.readonly, t!("읽기 전용", "Read-only"));
                }
                if let Some(c) = cmd {
                    ui.close();
                    self.run_menu_cmd(c, &ctx);
                }
            });

            ui.menu_button(t!("찾기", "Find"), |ui| {

                ui.set_min_width(crate::theme::MENU_MIN_W);
                if ui.add_enabled(has_doc, crate::theme::mi(t!("찾기...", "Find...")).shortcut_text("Ctrl+F")).clicked() {
                    ui.close();
                    self.open_search(false);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("다음 찾기", "Find next")).shortcut_text("F3")).clicked() {
                    ui.close();
                    self.find_again(true);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("뒤로 다시 찾기", "Find previous")).shortcut_text("Shift+F3")).clicked() {
                    ui.close();
                    self.find_again(false);
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("바꾸기...", "Replace...")).shortcut_text("Ctrl+R")).clicked() {
                    ui.close();
                    self.open_search(true);
                }
                ui.separator();
                if ui.add_enabled(has_doc, crate::theme::mi(t!("이동...", "Go to...")).shortcut_text("Ctrl+G")).clicked() {
                    self.goto.open = true;
            self.goto.focus = true;
                    self.goto.error = None;
                    ui.close();
                }
            });

            ui.menu_button(t!("보기", "View"), |ui| {

                ui.set_min_width(crate::theme::MENU_MIN_W);
                let v = &mut self.cfg.view;
                let mut changed = false;
                changed |= crate::theme::radio_value(ui, &mut v.mode, DisplayMode::HexAndText, t!("16진수와 텍스트", "Hex and text")).clicked();
                changed |= crate::theme::radio_value(ui, &mut v.mode, DisplayMode::Hex, t!("16진수만", "Hex only")).clicked();
                changed |= crate::theme::radio_value(ui, &mut v.mode, DisplayMode::Text, t!("텍스트만", "Text only")).clicked();
                ui.separator();
                if ui.add(crate::theme::mi(t!("행당 바이트...", "Bytes per row..."))).clicked() {
                    self.bpr.text = v.bytes_per_row.to_string();
                    self.bpr.open = true;
                    ui.close();
                }
                changed |= crate::theme::check(ui, &mut v.fit_to_window, t!("창 너비에 맞추기", "Fit to window width")).changed();
                ui.menu_button(crate::theme::sub(t!("바이트 그룹 크기", "Byte grouping")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    for g in [1usize, 2, 4, 8, 16] {
                        changed |= crate::theme::radio_value(ui, &mut v.group, g, g.to_string()).clicked();
                    }
                });
                ui.menu_button(crate::theme::sub(t!("텍스트 인코딩", "Character set")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    for e in Encoding::ALL {
                        changed |= crate::theme::radio_value(ui, &mut v.encoding, e, e.label()).clicked();
                    }
                });
                ui.menu_button(crate::theme::sub(t!("오프셋 표시 진법", "Offset base")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    changed |= crate::theme::radio_value(ui, &mut v.offset_base, OffsetBase::Hex, t!("16진수", "Hexadecimal")).clicked();
                    changed |= crate::theme::radio_value(ui, &mut v.offset_base, OffsetBase::Dec, t!("10진수", "Decimal")).clicked();
                    changed |= crate::theme::radio_value(ui, &mut v.offset_base, OffsetBase::Oct, t!("8진수", "Octal")).clicked();
                });
                changed |= crate::theme::check(ui, &mut v.upper_hex, t!("16진수 대문자", "Uppercase hex")).changed();
                ui.horizontal(|ui| {
                    ui.add_space(crate::theme::MENU_GUTTER + ui.spacing().button_padding.x + ui.spacing().icon_spacing);
                    ui.label(t!("글꼴 크기", "Font size"));
                    changed |= ui.add(egui::DragValue::new(&mut v.font_size).range(8.0..=40.0).speed(0.2)).changed();
                });
                ui.menu_button(crate::theme::sub(t!("줄 간격", "Line spacing")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    for (k, ko, en) in crate::hexview::LINE_SPACINGS {
                        let label = if crate::i18n::is_ko() { ko } else { en };
                        if crate::theme::radio(ui, (v.line_spacing - k).abs() < 0.01, label).clicked() {
                            v.line_spacing = k;
                            changed = true;
                        }
                    }
                });                if crate::theme::check(ui, &mut self.cfg.dark, t!("어두운 테마", "Dark theme")).changed() {
                    apply_theme(&ctx, self.cfg.dark);
                    changed = true;
                }
                ui.separator();
                if ui.add_enabled(has_doc && !modified, crate::theme::mi(t!("새로 고침", "Refresh")).shortcut_text("F5")).clicked() {
                    if let Some(d) = self.docs.get_mut(self.active) {
                        d.reload();
                    }
                    ui.close();
                }
                ui.menu_button(crate::theme::sub("Language / 언어"), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    let pick = |ui: &mut Ui, l: Option<crate::i18n::Lang>, label: &str, cfg: &mut Config| {
                        if crate::theme::radio(ui, cfg.lang == l, label).clicked() {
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
                ui.menu_button(crate::theme::sub(t!("도구 모음", "Toolbars")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    changed |= crate::theme::check(ui, &mut self.cfg.show_std_toolbar, t!("표준", "Standard")).changed();
                    changed |= crate::theme::check(ui, &mut self.cfg.show_fmt_toolbar, t!("형식", "Format")).changed();
                    ui.separator();
                    if ui.add(crate::theme::mi(t!("사용자 지정...", "Customize..."))).clicked() {
                        ui.close();
                        self.open_toolbar_customize();
                    }
                });
                if crate::theme::check(ui, &mut self.cfg.show_inspector, t!("데이터 변환기", "Data inspector")).changed() {
                    self.cfg.save();
                }
                let mut on = self.structure_visible();
                if crate::theme::check(ui, &mut on, t!("구조 (파일 형식 분석)", "Structure (file format)")).changed() {
                    self.show_structure(on);
                }
                if crate::theme::check(ui, &mut self.cfg.structure_marks, t!("구조를 색으로 구분", "Color the structure")).changed() {
                    self.cfg.save();
                }
                crate::theme::check(ui, &mut self.tools.dev.show_sections, t!("메모리 섹션 목록", "Memory sections"));
                if crate::theme::check(ui, &mut self.tools.show_results, t!("결과 (체크섬 · 검색 결과)", "Results (checksums · search results)")).clicked() {
                    ui.close();
                }
                if changed {
                    self.cfg.save();
                }
            });

            ui.menu_button(t!("분석", "Analysis"), |ui| {

                ui.set_min_width(crate::theme::MENU_MIN_W);
                if ui.add_enabled(has_doc, crate::theme::mi(t!("체크섬...", "Checksums..."))).clicked() {
                    ui.close();
                    self.tools.checksum.open = true;
                }
                if ui.add_enabled(has_doc, crate::theme::mi(t!("통계", "Statistics"))).clicked() {
                    ui.close();
                    self.start_stats();
                }
                ui.menu_button(crate::theme::sub(t!("파일 비교", "File compare")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    if ui.add_enabled(has_doc, crate::theme::mi(t!("비교...", "Compare...")).shortcut_text("Ctrl+K")).clicked() {
                        ui.close();
                        self.open_compare();
                    }
                    let cmp = self.tools.compare.active.is_some();
                    if ui.add_enabled(cmp, crate::theme::mi(t!("다음 차이", "Next difference")).shortcut_text("F6")).clicked() {
                        ui.close();
                        self.compare_step(true);
                    }
                    if ui.add_enabled(cmp, crate::theme::mi(t!("이전 차이", "Previous difference")).shortcut_text("Shift+F6")).clicked() {
                        ui.close();
                        self.compare_step(false);
                    }
                    if ui.add_enabled(cmp, crate::theme::mi(t!("비교 끝내기", "Stop comparing"))).clicked() {
                        ui.close();
                        self.tools.compare.active = None;
                    }
                });
            });

            ui.menu_button(t!("도구", "Tools"), |ui| {

                ui.set_min_width(crate::theme::MENU_MIN_W);
                self.device_menu_items(ui);
                ui.separator();
                ui.menu_button(crate::theme::sub(t!("파일 도구", "File tools")), |ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    if ui.add(crate::theme::mi(t!("분할...", "Split..."))).clicked() {
                        ui.close();
                        self.open_split();
                    }
                    if ui.add(crate::theme::mi(t!("연결...", "Concatenate..."))).clicked() {
                        ui.close();
                        self.tools.io.concat.open = true;
                    }
                    if ui.add(crate::theme::mi(t!("안전하게 삭제 (Shredder)...", "Shred files (secure delete)..."))).clicked() {
                        ui.close();
                        self.tools.io.shred.open = true;
                    }
                });
                if ui.add(crate::theme::mi(t!("디스크 복제...", "Disk clone..."))).clicked() {
                    ui.close();
                    self.open_clone_dialog();
                }
                ui.separator();
                if crate::theme::check(ui, &mut self.cfg.disk_ro_default, t!("기본적으로 디스크를 읽기 전용으로 열기", "Open disks read-only by default")).changed() {
                    self.cfg.save();
                }
                if crate::theme::check(ui, &mut self.cfg.disk_write_warn, t!("쓰기 권한으로 디스크 열 때 알리기", "Warn when opening a disk with write access")).changed() {
                    self.cfg.save();
                }
                if !crate::disk::is_admin() && ui.add(crate::theme::mi(t!("관리자 권한으로 다시 시작", "Restart as administrator"))).clicked() {
                    ui.close();
                    self.restart_as_admin();
                }
                ui.separator();
                if crate::theme::check(ui, &mut self.cfg.make_backup, t!("저장할 때 백업 파일(.bak) 만들기", "Create backup (.bak) when saving")).changed() {
                    self.cfg.save();
                }
                ui.separator();
                if ui.add(crate::theme::mi(t!("설정...", "Options..."))).clicked() {
                    ui.close();
                    self.open_options(None);
                }
            });

            ui.menu_button(t!("창", "Window"), |ui| {

                ui.set_min_width(crate::theme::MENU_MIN_W);
                for l in [WinLayout::Maximized, WinLayout::Cascade, WinLayout::TileHorizontal, WinLayout::TileVertical] {
                    if crate::theme::radio(ui, self.layout == l, l.label()).clicked() {
                        self.set_layout(l);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.add_enabled(!self.docs.is_empty(), crate::theme::mi(t!("모두 닫기", "Close all"))).clicked() {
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
                    if crate::theme::radio(ui, self.active == i, label).clicked() {
                        self.active = i;
                        ui.close();
                    }
                }
                if self.docs.is_empty() {
                    ui.add_enabled(false, crate::theme::mi(t!("(열린 창 없음)", "(no open windows)")));
                }
            });

            ui.menu_button(t!("도움말", "Help"), |ui| {

                ui.set_min_width(crate::theme::MENU_MIN_W);
                if ui.add(crate::theme::mi(t!("정보", "About"))).clicked() {
                    self.about = true;
                    ui.close();
                }
            });
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        // 편집기 탭: 활성 탭은 진한 글자 + 아래 파란 줄, 나머지는 흐린 글자, 탭 사이는 짧은 세로선.
        // 닫기 단추는 마우스가 올라간 탭에만, 고친 문서는 그 자리에 ● 표시. 줄 맨 아래에 가는 선 하나.
        let mut close = None;
        let tk = *crate::theme::tokens(ui.visuals().dark_mode);
        let font = egui::FontId::proportional(13.0);
        let h = 34.0;
        // 줄 맨 아래 가는 선은 탭 뒤에 깔리도록 자리를 먼저 잡는다
        let rule = ui.painter().add(egui::Shape::Noop);
        egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for i in 0..self.docs.len() {
                    let d = &self.docs[i];
                    let active = self.active == i;
                    let text_col = if active { tk.text } else { tk.text_weak };
                    let galley = ui.painter().layout_no_wrap(d.title.clone(), font.clone(), text_col);
                    let (pad, btn) = (14.0, 16.0);
                    let w = pad + galley.size().x + 8.0 + btn + 10.0;
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
                    let hovered = r.hovered();
                    let p = ui.painter();
                    if hovered && !active {
                        p.rect_filled(rect, egui::CornerRadius::ZERO, tk.faint);
                    }
                    // 탭 사이 세로 가는 선, 활성 탭은 아래에 파란 줄
                    p.vline(rect.right() - 0.5, egui::Rangef::new(rect.top() + 7.0, rect.bottom() - 7.0), egui::Stroke::new(1.0, tk.border));
                    if active {
                        p.hline(rect.x_range(), rect.bottom() - 1.0, egui::Stroke::new(2.0, tk.accent));
                    }
                    p.galley(egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0), galley, text_col);
                    let br = egui::Rect::from_center_size(egui::pos2(rect.right() - 10.0 - btn / 2.0, rect.center().y), egui::vec2(btn, btn));
                    let br_resp = ui.interact(br, egui::Id::unique(("tab_close", d.uid)), egui::Sense::click());
                    if br_resp.hovered() {
                        ui.painter().rect_filled(br, egui::CornerRadius::same(3), tk.control_hover);
                    }
                    if d.is_modified() && !br_resp.hovered() {
                        // 고친 문서: 닫기 단추 자리에 점 (단추에 마우스를 올리면 ×)
                        ui.painter().circle_filled(br.center(), 4.0, text_col);
                    } else if active || hovered || br_resp.hovered() {
                        ui.painter().text(br.center(), egui::Align2::CENTER_CENTER, crate::theme::ICON_CLOSE, egui::FontId::new(9.0, egui::FontFamily::Name("icons".into())), text_col);
                    }                    if br_resp.clicked() {
                        close = Some(i);
                    } else if r.clicked() {
                        self.active = i;
                    }
                    if r.middle_clicked() {
                        close = Some(i);
                    }
                    let tip = match &d.path {
                        Some(p) => p.display().to_string(),
                        None => d.title.clone(),
                    };
                    let tip = if d.is_modified() { format!("{tip}\n{}", t!("저장하지 않은 변경 있음", "Unsaved changes")) } else { tip };
                    r.on_hover_text(tip);
                    br_resp.on_hover_text(t!("닫기 (Ctrl+W)", "Close (Ctrl+W)"));
                }
            });
        });
        let full = ui.max_rect();
        ui.painter().set(rule, egui::Shape::hline(full.x_range(), full.bottom() - 0.5, egui::Stroke::new(1.0, tk.border)));
        if let Some(i) = close {
            self.request_close(i);
        }
    }

    // ── 대화상자 ─────────────────────────────────────

    fn base_radio(ui: &mut Ui, base: &mut OffsetBase) {
        crate::theme::segmented(ui, base, &[(OffsetBase::Hex, t!("16진수", "Hex")), (OffsetBase::Dec, t!("10진수", "Decimal")), (OffsetBase::Oct, t!("8진수", "Octal"))]);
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
            let mut cancel = false;
            crate::theme::dialog(t!("이동", "Go to")).open(&mut open).show(ctx, |ui| {
                let base = self.goto.base.get_or_insert(view_base);
                crate::theme::form(ui, "goto_form", |ui| {
                    crate::theme::label(ui, t!("오프셋", "Offset"));
                    let r = ui.add(crate::theme::field(&mut self.goto.text).hint_text(t!("예: 1A0, +20, -10", "e.g. 1A0, +20, -10")));
                    if std::mem::take(&mut self.goto.focus) {
                        r.request_focus();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        go = true;
                    }
                    ui.end_row();
                    crate::theme::label(ui, t!("진법", "Base"));
                    Self::base_radio(ui, base);
                    ui.end_row();
                    crate::theme::label(ui, t!("기준", "From"));
                    crate::theme::segmented(ui, &mut self.goto.rel, &[(0, t!("처음", "Start")), (1, t!("현재 ↓", "Caret ↓")), (2, t!("현재 ↑", "Caret ↑")), (3, t!("끝", "End"))]);
                    ui.end_row();
                });
                crate::theme::note(ui, match self.goto.rel {
                    0 => t!("파일 처음에서 센 위치로 갑니다.", "Counts from the start of the file."),
                    1 => t!("현재 위치에서 그만큼 앞(뒤쪽 주소)으로 갑니다. +를 붙여도 됩니다.", "Moves forward from the caret. You can also type a leading +."),
                    2 => t!("현재 위치에서 그만큼 뒤(앞쪽 주소)로 갑니다. -를 붙여도 됩니다.", "Moves backward from the caret. You can also type a leading -."),
                    _ => t!("파일 끝에서 센 위치로 갑니다.", "Counts back from the end of the file."),
                });
                crate::theme::error_line(ui, self.goto.error.as_deref());
                let (ok, c) = crate::theme::ok_cancel(ui, t!("이동", "Go"));
                go |= ok;
                cancel = c;
            });
            if cancel {
                open = false;
            }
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
            let mut cancel = false;
            crate::theme::dialog(t!("블록 선택", "Select block")).open(&mut open).show(ctx, |ui| {
                let base = self.block.base.get_or_insert(view_base);
                crate::theme::form(ui, "blk_form", |ui| {
                    crate::theme::label(ui, t!("시작", "Start"));
                    ui.add(crate::theme::field(&mut self.block.start));
                    ui.end_row();
                    crate::theme::label(ui, t!("끝 지정", "End by"));
                    crate::theme::segmented(ui, &mut self.block.use_length, &[(false, t!("끝 오프셋", "End offset")), (true, t!("길이", "Length"))]);
                    ui.end_row();
                    crate::theme::label(ui, if self.block.use_length { t!("길이", "Length") } else { t!("끝", "End") });
                    ui.add(crate::theme::field(&mut self.block.end));
                    ui.end_row();
                    crate::theme::label(ui, t!("진법", "Base"));
                    Self::base_radio(ui, base);
                    ui.end_row();
                });
                crate::theme::error_line(ui, self.block.error.as_deref());
                let (o, c) = crate::theme::ok_cancel(ui, t!("선택", "Select"));
                ok = o;
                cancel = c;
            });
            if cancel {
                open = false;
            }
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
            let mut cancel = false;
            crate::theme::dialog(t!("행당 바이트", "Bytes per row")).open(&mut open).min_width(320.0).show(ctx, |ui| {
                crate::theme::form(ui, "bpr_form", |ui| {
                    crate::theme::label(ui, t!("바이트 수", "Bytes"));
                    let r = ui.add(crate::theme::field(&mut self.bpr.text).desired_width(120.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        ok = true;
                    }
                    ui.end_row();
                });
                crate::theme::note(ui, t!("1에서 1024 사이", "Between 1 and 1024"));
                let (o, c) = crate::theme::ok_cancel(ui, t!("확인", "OK"));
                ok |= o;
                cancel = c;
            });
            if cancel {
                open = false;
            }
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
            let mut cancel = false;
            crate::theme::dialog(t!("바이트 삽입", "Insert bytes")).open(&mut open).show(ctx, |ui| {
                let base = self.insert.base.get_or_insert(OffsetBase::Dec);
                crate::theme::form(ui, "ins_form", |ui| {
                    crate::theme::label(ui, t!("바이트 수", "Count"));
                    ui.add(crate::theme::field(&mut self.insert.count));
                    ui.end_row();
                    crate::theme::label(ui, t!("진법", "Base"));
                    Self::base_radio(ui, base);
                    ui.end_row();
                    crate::theme::label(ui, t!("채울 값", "Pattern"));
                    ui.add(crate::theme::field(&mut self.insert.pattern).hint_text(t!("16진수, 비우면 00", "hex, empty = 00")));
                    ui.end_row();
                });
                crate::theme::note(ui, t!("커서 위치에 삽입합니다.", "Bytes are inserted at the caret."));
                crate::theme::error_line(ui, self.insert.error.as_deref());
                let (o, c) = crate::theme::ok_cancel(ui, t!("삽입", "Insert"));
                ok = o;
                cancel = c;
            });
            if cancel {
                open = false;
            }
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
            let mut close = false;
            crate::theme::dialog(t!("정보", "About")).open(&mut self.about).min_width(340.0).show(ctx, |ui| {
                ui.label(egui::RichText::new("rhex").size(22.0).strong());
                crate::theme::note(ui, &tf!("버전 {}", "Version {}", env!("CARGO_PKG_VERSION")));
                ui.add_space(4.0);
                ui.label(t!("Rust로 작성한 Windows용 헥스 편집기", "Hex editor for Windows written in Rust"));
                close = crate::theme::footer(ui, |ui| ui.add(crate::theme::primary(ui, t!("닫기", "Close"))).clicked());
            });
            if close {
                self.about = false;
            }
        }

        // 오류·알림 메시지
        if let Some(msg) = self.message.clone() {
            let m = crate::theme::modal(ctx, "msg").show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.set_min_width(300.0);
                ui.add(egui::Label::new(msg).wrap());
                if crate::theme::footer(ui, |ui| ui.add(crate::theme::primary(ui, t!("확인", "OK"))).clicked()) {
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
            let m = crate::theme::modal(ctx, "filter_note").show(ctx, |ui| {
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
                crate::theme::tick(ui, &mut hide, t!("이 알림을 다시 표시하지 않기", "Don't show this message again"));
                if crate::theme::footer(ui, |ui| ui.add(crate::theme::primary(ui, t!("확인", "OK"))).clicked()) {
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
                    crate::theme::modal(ctx, "unsaved").show(ctx, |ui| {
                        ui.set_min_width(360.0);
                        crate::theme::modal_title(ui, t!("저장하지 않은 변경", "Unsaved changes"));
                        ui.label(tf!("\"{title}\"의 변경 내용을 저장할까요?", "Save changes to \"{title}\"?"));
                        crate::theme::footer(ui, |ui| {
                            if ui.add(crate::theme::primary(ui, t!("저장", "Save"))).clicked() {
                                choice = Some(0);
                            }
                            if ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked() {
                                choice = Some(2);
                            }
                            if ui.add(crate::theme::secondary(t!("저장 안 함", "Don't save"))).clicked() {
                                choice = Some(1);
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
    /// Remember where the main window was, for the next run
    fn on_exit(&mut self) {
        #[cfg(debug_assertions)]
        if self.shot.is_some() {
            return; // screenshot runs resize the window on purpose
        }
        if let Some((r, max)) = crate::winplace::current(self.hwnd) {
            if self.cfg.window != Some(r) || self.cfg.window_max != max {
                self.cfg.window = Some(r);
                self.cfg.window_max = max;
                // Change only the window keys of the file as it is now: another rhex (an
                // administrator window, or a second one) may have saved other settings meanwhile
                let mut on_disk = crate::config::Config::load();
                on_disk.window = Some(r);
                on_disk.window_max = max;
                on_disk.save();
            }
        }
    }

    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.shot_script_input(raw);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(debug_assertions)]
        self.shot_frame(&ctx);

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
        // Only when it changed: every viewport command also asks for another frame, so sending
        // the title each time kept rhex drawing without a pause
        if self.window_title != title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }

        if self.table_enc != self.cfg.view.encoding {
            self.table = CharTable::new(self.cfg.view.encoding);
            self.table_enc = self.cfg.view.encoding;
        }

        // 다른 프로그램이 바꾼 파일 찾기 (2초마다)
        if self.last_disk_check.elapsed() >= std::time::Duration::from_secs(2) {
            self.last_disk_check = std::time::Instant::now();
            if self.check_disk(None) {
                ctx.request_repaint();
            }
        }
        self.disk_prompt_ui(&ctx);

        // 쓰지 않는 파일 핸들은 닫아 둔다(다른 프로그램이 파일을 바꾸거나 지울 수 있게)
        if self.tools.job.is_none() {
            for d in &mut self.docs {
                d.buf.source.release_idle(std::time::Duration::from_secs(3));
            }
            if !self.docs.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_secs(2));
            }
        }

        crate::theme::set_screen(ctx.content_rect());
        crate::theme::sync_titlebar(&ctx, self.cfg.dark);
        let modal_open = self.pending.is_some() || self.message.is_some() || self.filter_note.is_some();
        if !modal_open && self.tools.prompt.is_none() && !self.tools.opts.is_open() {
            self.tool_window_keys(&ctx);
            // 글 입력 칸(템플릿 편집기, 찾기 칸 등)에서는 Ctrl+Z/A/S 같은 키를 그 칸에 맡긴다
            if !ctx.text_edit_focused() {
                self.shortcuts(&ctx);
            }
            self.tools_shortcuts(&ctx);
        }
        self.run_job(&ctx);
        self.poll_open_requests(&ctx);

        // 메뉴·툴바·탭 줄은 편집 영역과 같은 바탕의 한 덩어리로 (구분선은 탭 줄 아래 한 줄만)
        let top_fill = crate::theme::tokens(ui.visuals().dark_mode).canvas;
        let top_frame = |m: egui::Margin| egui::Frame::new().fill(top_fill).inner_margin(m);
        // 폭이 되면 메뉴와 도구 단추를 한 줄에, 모자라면 두 줄로
        let bar_w = self.toolbar_width();
        let one_row = self.cfg.show_std_toolbar && ui.available_width() >= t!(350.0, 430.0) + bar_w;
        egui::Panel::top("menu").frame(top_frame(egui::Margin::symmetric(6, 2))).show_separator_line(false).show(ui, |ui| {
            if one_row {
                let (full, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
                let (l, r) = full.split_left_right_at_x(full.right() - bar_w);
                let row = |ui: &mut Ui, rect: egui::Rect, id: &str| ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
                let mut left = row(ui, l, "menu_part");
                self.menu_bar(&mut left);
                let mut right = row(ui, r.shrink2(egui::vec2(0.0, 3.0)), "toolbar_part");
                self.standard_toolbar(&mut right);
            } else {
                self.menu_bar(ui);
            }
        });
        if (self.cfg.show_std_toolbar && !one_row) || self.cfg.show_fmt_toolbar {
            egui::Panel::top("toolbars").frame(top_frame(egui::Margin::symmetric(4, 3))).show_separator_line(false).show(ui, |ui| {
                if self.cfg.show_std_toolbar && !one_row {
                    self.standard_toolbar(ui);
                }
                if self.cfg.show_fmt_toolbar {
                    self.format_toolbar(ui);
                }
            });
        }
        if !self.docs.is_empty() {
            egui::Panel::top("tabs").frame(top_frame(egui::Margin::ZERO)).show_separator_line(false).show(ui, |ui| self.tabs(ui));
        }
        if self.docs.get(self.active).is_some_and(|d| d.buf.source.sector_size().is_some()) {
            egui::Panel::top("sector_bar").show(ui, |ui| self.sector_toolbar(ui));
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| self.status_bar(ui));
        });
        self.refresh_structure(&ctx);
        // 헥스 화면이 필요한 폭을 먼저 잡고 나머지를 패널이 나눠 쓴다
        let full_w = ui.available_width();
        // 나란히 놓인 두 화면(비교, 창 두 개)은 둘 다 텍스트 열까지 보여야 한다
        let comparing = self.compare_shown();
        let two = if comparing.is_some() { !self.tools.compare.vertical } else { self.layout == WinLayout::TileVertical && self.docs.len() == 2 };
        let hex_w = match self.docs.get(self.active) {
            Some(_) if two => {
                let (a, b) = comparing.unwrap_or((0, 1));
                let widest = [a, b].iter().map(|&i| &self.docs[i]).map(|d| hexview::compact_width(ui, d.len(), &self.cfg.view)).fold(0.0, f32::max);
                let need = 2.0 * widest + 10.0;
                if self.cfg.view.fit_to_window { full_w * 0.5 } else { need.min(full_w) }
            }
            Some(d) if self.layout == WinLayout::Maximized && comparing.is_none() => {
                let v = &self.cfg.view;
                let w = hexview::natural_width(ui, d.len(), v, v.bytes_per_row);
                // 한 줄이 아주 긴 설정이면 16바이트 폭만 지키고 나머지는 가로로 스크롤
                if v.fit_to_window || full_w - w < 250.0 { w.min(hexview::natural_width(ui, d.len(), v, 16)) } else { w }
            }
            _ => full_w * 0.5,
        };
        let (mut tool_rects, edges) = self.show_tools(ui, hex_w);
        for (t, r) in &tool_rects {
            toolwin::mark_active(ui, *r, self.tools.active_tool == *t);
        }

        let dialogs_open = self.goto.open || self.block.open || self.bpr.open || self.insert.open || self.fill.open || modal_open || self.tools.any_dialog_open();
        let mut actions = Vec::new();
        let editor_keys = !dialogs_open && self.tools.active_tool.is_none();
        let mut cascade_area = None;
        let central = egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            // 창 배열의 빈 곳과 틈이 칠해지지 않은 채(검은색) 남지 않게
            ui.painter().rect_filled(ui.max_rect(), egui::CornerRadius::ZERO, crate::theme::tokens(ui.visuals().dark_mode).faint);
            if let Some(acts) = self.compare_view(ui, editor_keys) {
                actions = acts;
            } else if !self.docs.is_empty() && self.layout == WinLayout::Cascade {
                let r = ui.available_rect_before_wrap();
                ui.allocate_rect(r, egui::Sense::hover());
                cascade_area = Some(r);
            } else if !self.docs.is_empty() && matches!(self.layout, WinLayout::TileHorizontal | WinLayout::TileVertical) {
                actions = self.tiled_view(ui, editor_keys, self.layout == WinLayout::TileHorizontal);
            } else if let Some(d) = self.docs.get_mut(self.active) {
                let marks = self.tools.structure.marks(d.uid, self.cfg.structure_marks);
                actions = hexview::show(ui, d, &self.cfg.view, self.cfg.palette(), &self.table, editor_keys, marks);
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(t!("파일을 열거나 여기로 끌어다 놓으세요.  (Ctrl+O 열기, Ctrl+N 새로 만들기)", "Open a file or drop it here.  (Ctrl+O open, Ctrl+N new)"));
                });
            }
        });
        self.structure_rows(ui);
        self.drag_edges(ui, &edges);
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
                ViewAction::Zoom(size) => self.set_font_size(size),
            }
        }

        self.dialogs(&ctx);
        self.tool_dialogs(&ctx);
        self.fileio_dialogs(&ctx);
        self.device_dialogs(&ctx);
        self.options_dialog(&ctx);
        self.toolbar_customize_dialog(&ctx);
        self.template_editor(&ctx);
        if self.quit_now {
            self.allow_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// Where a mouse button went down in the main window this frame; not when a dialog or a menu lies over that spot.
fn press_in(ui: &egui::Ui) -> Option<egui::Pos2> {
    let p = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None })?;
    (ui.ctx().layer_id_at(p) == Some(ui.layer_id())).then_some(p)
}

fn clipboard_seq() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// The message for a failed save. A full disk gets a word on what to do; the edits are always kept.
fn save_error(name: &str, e: &std::io::Error) -> String {
    const ERROR_HANDLE_DISK_FULL: i32 = 39;
    const ERROR_DISK_FULL: i32 = 112;
    let mut m = if name.is_empty() { tf!("저장하지 못했습니다.\n\n{e}", "Could not save.\n\n{e}") } else { tf!("저장하지 못했습니다.\n{name}\n\n{e}", "Could not save.\n{name}\n\n{e}") };
    if matches!(e.raw_os_error(), Some(ERROR_DISK_FULL | ERROR_HANDLE_DISK_FULL)) {
        m += t!(
            "\n\n편집 내용은 그대로 남아 있습니다. 공간을 비운 뒤 다시 저장하거나, 다른 드라이브에 다른 이름으로 저장하세요.",
            "\n\nThe disk is full. Your edits are still here: free some space and save again, or use Save as to store the file on another drive."
        );
    }
    m
}