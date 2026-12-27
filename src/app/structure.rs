//! Structure tool window: the active file's format as a tree (see `crate::template`).
//! Clicking a line selects its bytes in the editor; double-clicking a number edits it in place.
//! Besides the built-in formats it runs the user's own templates (*.rtpl), which can be written
//! and tried out in the template editor window.

use super::App;
use crate::hexview::{Marks, Note, Region};
use crate::template::user::{self, Template, UserTpl};
use crate::template::{self, Format, Node};
use egui::{RichText, Sense, TextEdit, TextStyle, Ui};

/// A template that can be run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Builtin(Format),
    /// Index into the loaded user templates
    User(usize),
    /// The template applied from the editor (not saved yet)
    Draft,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Pick {
    /// Recognise the format from the file contents and extension
    #[default]
    Auto,
    Off,
    Use(Kind),
}

struct Cache {
    uid: u64,
    version: u64,
    len: u64,
    pick: Pick,
    generation: u64,
    lang: &'static str,
    detected: Option<Kind>,
    root: Option<Node>,
    marks: Option<Marks>,
    /// How long it took to build
    took: std::time::Duration,
}

struct Editor {
    name: String,
    code: String,
    status: Result<String, String>,
}

#[derive(Default)]
pub struct StructureUi {
    /// Opened by the user although the format was not recognised
    forced: bool,
    /// The panel is next to the hex view, so notes can line up with its rows
    pub(super) beside: bool,
    /// Space for the notes, set while the panel is drawn
    pub(super) notes_rect: Option<egui::Rect>,
    pick: Pick,
    cache: Option<Cache>,
    /// Field being edited: child-index path, text, focus still to be given
    edit: Option<(Vec<usize>, String, bool)>,
    error: Option<String>,
    user: Option<Vec<UserTpl>>,
    draft: Option<Template>,
    /// Bumped when templates change, so the tree is rebuilt
    generation: u64,
    editor: Option<Editor>,
    /// Opened groups (child-index paths)
    open: OpenSet,
    /// Version waiting to be read again, and since when
    waiting: Option<(u64, std::time::Instant)>,
}

/// The opened groups; the first one starts open.
struct OpenSet(std::collections::HashSet<Vec<usize>>);

impl Default for OpenSet {
    fn default() -> Self {
        Self([vec![0]].into())
    }
}

enum Act {
    Toggle(Vec<usize>),
    Select(u64, u64),
    Edit(Vec<usize>, String),
    Commit(Vec<usize>, String),
    Cancel,
}

impl StructureUi {
    fn templates(&mut self) -> &[UserTpl] {
        self.user.get_or_insert_with(user::load_all)
    }

    /// The colours and notes for a document, if its format was recognised.
    pub(super) fn marks(&self, uid: u64, on: bool) -> Option<&Marks> {
        self.cache.as_ref().filter(|c| on && c.uid == uid)?.marks.as_ref()
    }

    /// Where a position is in the file format: "DOS header › e_lfanew".
    pub(super) fn path_at(&self, uid: u64, off: u64) -> Option<String> {
        let mut n = self.cache.as_ref().filter(|c| c.uid == uid)?.root.as_ref()?;
        let mut out: Vec<&str> = Vec::new();
        while let Some(c) = n.children.iter().find(|c| c.size > 0 && off >= c.off && off - c.off < c.size) {
            out.push(&c.name);
            n = c;
        }
        (!out.is_empty()).then(|| out.join(" › "))
    }

    fn reload(&mut self) {
        self.user = Some(user::load_all());
        self.generation += 1;
        if let Pick::Use(Kind::User(i)) = self.pick {
            if i >= self.templates().len() {
                self.pick = Pick::Auto;
            }
        }
    }

    fn kind_name(&self, k: Kind) -> String {
        match k {
            Kind::Builtin(f) => f.name().to_string(),
            Kind::User(i) => self.user.as_ref().and_then(|u| u.get(i)).map(|t| t.name.clone()).unwrap_or_default(),
            Kind::Draft => tf!("{} (적용 중, 저장 안 함)", "{} (applied, not saved)", self.draft.as_ref().map(|t| t.name.as_str()).unwrap_or("")),
        }
    }

    pub(super) fn open_editor(&mut self, k: Option<Kind>) {
        let (name, code) = match k {
            Some(Kind::User(i)) => match self.user.as_ref().and_then(|u| u.get(i)) {
                Some(t) => (t.name.clone(), t.src.clone()),
                None => return,
            },
            Some(Kind::Draft) => match &self.editor {
                Some(e) => (e.name.clone(), e.code.clone()),
                None => (t!("새 템플릿", "new-template").to_string(), user::example().to_string()),
            },
            _ => (t!("새 템플릿", "new-template").to_string(), user::example().to_string()),
        };
        self.editor = Some(Editor { name, code, status: Ok(String::new()) });
    }
}

impl App {
    /// Whether the Structure panel is on screen: it is switched on, and there is something to show or the
    /// user asked for it.
    pub(super) fn structure_visible(&self) -> bool {
        let s = &self.tools.structure;
        let known = self.docs.get(self.active).is_some_and(|d| s.cache.as_ref().is_some_and(|c| c.uid == d.uid && c.root.is_some()));
        self.cfg.show_structure && !self.docs.is_empty() && (known || s.forced || s.pick != Pick::Auto)
    }

    pub(super) fn show_structure(&mut self, on: bool) {
        self.tools.structure.forced = on;
        self.cfg.show_structure = on;
        self.cfg.save();
    }

    /// Notes need the hex view of this document right beside the panel.
    pub(super) fn notes_possible(&self) -> bool {
        self.tools.structure.beside && self.layout == super::WinLayout::Maximized && self.compare_shown().is_none()
    }

    /// True while the panel shows notes beside the rows instead of the table.
    pub(super) fn notes_on(&self) -> bool {
        let s = &self.tools.structure;
        let known = self.docs.get(self.active).is_some_and(|d| s.cache.as_ref().is_some_and(|c| c.uid == d.uid && c.marks.is_some()));
        self.cfg.structure_notes && known && self.notes_possible()
    }

    /// The notes: for every row of the hex view the parts and fields that start in it. A click selects one.
    pub(super) fn structure_rows(&mut self, ui: &mut Ui) {
        let s = &mut self.tools.structure;
        let Some(rect) = s.notes_rect.take() else { return };
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let Some(m) = s.cache.as_ref().filter(|c| c.uid == d.uid).and_then(|c| c.marks.as_ref()) else { return };
        let g = d.rows;
        if g.bpr == 0 || g.rh <= 0.0 {
            return;
        }
        let dark = ui.visuals().dark_mode;
        let t = *crate::theme::tokens(dark);
        let clip = egui::Rect::from_min_max(egui::pos2(rect.left() - 6.0, g.top), rect.max + egui::vec2(6.0, 3.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("structure_rows").max_rect(clip));
        ui.set_clip_rect(clip);
        if ui.rect_contains_pointer(clip) {
            crate::hexview::wheel(&ui, d, g.rh, g.total.saturating_sub(g.visible));
        }
        let map = crate::hexview::RowMap::new(&d.folds, g.bpr);
        let sel = d.selection();
        let font = egui::FontId::proportional((self.cfg.view.font_size * 0.92).min(g.rh * 0.7));
        let mut pick = None;
        for r in 0..=g.visible {
            let v = d.top_row + r;
            if v >= g.total {
                break;
            }
            let crate::hexview::VisRow::Data(row) = map.log(v) else { continue };
            let (a, b) = (row * g.bpr, (row + 1) * g.bpr);
            let y = g.top + r as f32 * g.rh;
            let mut x = rect.left();
            // 한 조각을 그리고, 자리가 모자라면 말줄임표로 끝낸다
            let mut put = |ui: &mut Ui, text: &str, col: egui::Color32, gap: f32, id: (u8, usize), range: (u64, u64), tip: &str| -> bool {
                let left = rect.right() - x;
                if left < 24.0 {
                    return false;
                }
                let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font.clone(), col);
                job.wrap = egui::text::TextWrapping::truncate_at_width(left);
                let gal = ui.painter().layout_job(job);
                let hit = egui::Rect::from_min_size(egui::pos2(x - 4.0, y + 1.0), egui::vec2(gal.size().x + 8.0, g.rh - 2.0));
                let resp = ui.interact(hit, egui::Id::unique(("structure_note", id)), Sense::click());
                let on = sel == Some(range);
                if on || resp.hovered() {
                    ui.painter().rect_filled(hit, 4.0, if on { t.accent_bg } else { t.control });
                }
                let w = gal.size().x;
                ui.painter().galley(egui::pos2(x, y + ((g.rh - gal.size().y) / 2.0).round()), gal, col);
                if resp.clicked() {
                    pick = Some(range);
                }
                resp.on_hover_text(tip);
                x += w + gap;
                true
            };
            let g0 = m.regions.partition_point(|p| p.off < a);
            for (n, p) in m.regions.iter().enumerate().skip(g0).take_while(|(_, p)| p.off < b) {
                let tip = format!("{}\n{}", p.name, p.info);
                if put(&mut ui, &p.name, crate::theme::region_color(dark, n), 8.0, (0, n), (p.off, p.end), &tip) {
                    put(&mut ui, &p.info, t.text_weak, 14.0, (1, n), (p.off, p.end), &tip);
                }
            }
            let n0 = m.notes.partition_point(|n| n.off < a);
            for (i, n) in m.notes.iter().enumerate().skip(n0).take_while(|(_, n)| n.off < b) {
                if !put(&mut ui, &n.text, t.text, 14.0, (2, i), (n.off, n.off + n.size), &n.text) {
                    break;
                }
            }
        }
        if let Some((a, b)) = pick {
            select_field(d, a, b);
        }
    }

    /// Rebuilds the tree when the document, the chosen format or the language changed. Runs while the
    /// Structure panel is open, and for the colours and notes in the hex view when they are on.
    pub(super) fn refresh_structure(&mut self, ctx: &egui::Context) {
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let s = &mut self.tools.structure;
        // 디스크와 메모리는 사용자가 패널을 직접 열었을 때만 읽는다
        let device = d.buf.source.sector_size().is_some() || !d.buf.source.regions().is_empty();
        if !(self.cfg.show_structure || self.cfg.structure_marks) || device && !s.forced {
            return;
        }
        const SETTLE: std::time::Duration = std::time::Duration::from_millis(400);
        if s.edit.is_none() {
            // 분석이 오래 걸리는 파일은 입력이 멈춘 뒤에 다시 읽는다
            if let Some(c) = s.cache.as_ref().filter(|c| c.uid == d.uid && c.version != d.buf.version() && c.took.as_millis() > 15) {
                let v = d.buf.version();
                match s.waiting {
                    Some((w, t)) if w == v => {
                        if let Some(left) = SETTLE.checked_sub(t.elapsed()).filter(|d| !d.is_zero()) {
                            ctx.request_repaint_after(left);
                            return;
                        }
                    }
                    _ => {
                        let _ = c;
                        s.waiting = Some((v, std::time::Instant::now()));
                        ctx.request_repaint_after(SETTLE);
                        return;
                    }
                }
            }
        }
        s.templates();
        let lang = t!("ko", "en");
        let version = d.buf.version();
        let fresh = s.cache.as_ref().is_some_and(|c| c.uid == d.uid && c.version == version && c.len == d.len() && c.pick == s.pick && c.generation == s.generation && c.lang == lang);
        if !fresh {
            let started = std::time::Instant::now();
            let detected = Format::detect(d).map(Kind::Builtin).or_else(|| {
                let ext = d.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_string());
                let head = template::Src::read(d, 0, 64);
                s.user.as_ref()?.iter().position(|t| t.compiled.as_ref().is_ok_and(|c| c.matches(ext.as_deref(), &head))).map(Kind::User)
            });
            let kind = match s.pick {
                Pick::Auto => detected,
                Pick::Off => None,
                Pick::Use(k) => Some(k),
            };
            let root = kind.and_then(|k| match k {
                Kind::Builtin(f) => Some(template::parse(f, d)),
                Kind::User(i) => s.user.as_ref()?.get(i).map(|t| match &t.compiled {
                    Ok(c) => user::run(c, d),
                    Err((line, e)) => Node::leaf(t.name.clone(), 0, 0, tf!("✗ {line}번째 줄: {e}", "✗ line {line}: {e}")).bad_if(true),
                }),
                Kind::Draft => s.draft.as_ref().map(|t| user::run(t, d)),
            });
            if s.cache.as_ref().is_none_or(|c| c.uid != d.uid) {
                s.edit = None;
                s.error = None;
            }
            s.cache = Some(Cache { uid: d.uid, version, len: d.len(), pick: s.pick, generation: s.generation, lang, detected, marks: root.as_ref().map(marks_of), root, took: started.elapsed() });
        }
    }

    pub(super) fn structure_panel(&mut self, ui: &mut Ui) {
        let Some(d) = self.docs.get_mut(self.active) else {
            ui.label(t!("열린 문서가 없습니다.", "No open document."));
            return;
        };
        let s = &mut self.tools.structure;

        // 형식 고르기
        let detected = s.cache.as_ref().and_then(|c| c.detected);
        let auto_label = match detected {
            Some(k) => tf!("자동 ({})", "Auto ({})", s.kind_name(k)),
            None => t!("자동 (알아보지 못함)", "Auto (not recognised)").to_string(),
        };
        let current = match s.pick {
            Pick::Auto => auto_label.clone(),
            Pick::Off => t!("끄기", "Off").to_string(),
            Pick::Use(k) => s.kind_name(k),
        };
        let user_names: Vec<(String, bool)> = s.user.as_ref().map(|u| u.iter().map(|t| (t.name.clone(), t.compiled.is_err())).collect()).unwrap_or_default();
        let draft_name = s.draft.as_ref().map(|_| s.kind_name(Kind::Draft));
        let editable_kind = match s.pick {
            Pick::Use(k @ (Kind::User(_) | Kind::Draft)) => Some(k),
            Pick::Auto => detected.filter(|k| matches!(k, Kind::User(_))),
            _ => None,
        };
        let (mut new_tpl, mut open_folder, mut reload, mut edit_tpl) = (false, false, false, false);
        // 한 줄짜리 머리: 형식 이름(눌러서 바꾸기) … 오른쪽 끝에 템플릿 메뉴
        ui.horizontal(|ui| {
            let weak = ui.visuals().weak_text_color();
            let fr = ui
                .add(egui::Button::new(RichText::new(format!("{current}  ▾")).strong()).frame_when_inactive(false))
                .on_hover_text(t!("구조를 읽을 형식 고르기", "Choose the format to read the structure with"));
            egui::Popup::menu(&fr).style(crate::theme::menu_style).show(|ui| {
                ui.set_min_width(crate::theme::MENU_MIN_W);
                ui.selectable_value(&mut s.pick, Pick::Auto, auto_label);
                ui.selectable_value(&mut s.pick, Pick::Off, t!("끄기", "Off"));
                ui.separator();
                for f in Format::ALL {
                    ui.selectable_value(&mut s.pick, Pick::Use(Kind::Builtin(f)), f.name());
                }
                if !user_names.is_empty() || draft_name.is_some() {
                    ui.separator();
                }
                for (i, (name, broken)) in user_names.iter().enumerate() {
                    let label = if *broken { format!("{name}  ✗") } else { name.clone() };
                    ui.selectable_value(&mut s.pick, Pick::Use(Kind::User(i)), label);
                }
                if let Some(n) = &draft_name {
                    ui.selectable_value(&mut s.pick, Pick::Use(Kind::Draft), n);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mr = ui.add(crate::theme::icon_button(crate::theme::ICON_MORE, 13.0)).on_hover_text(t!("템플릿", "Templates"));
                egui::Popup::menu(&mr).style(crate::theme::menu_style).align(egui::RectAlign::BOTTOM_END).show(|ui| {
                    ui.set_min_width(crate::theme::MENU_MIN_W);
                    if ui.add_enabled(editable_kind.is_some(), egui::Button::new(t!("이 템플릿 편집...", "Edit this template..."))).clicked() {
                        edit_tpl = true;
                        ui.close();
                    }
                    if ui.button(t!("새 템플릿...", "New template...")).clicked() {
                        new_tpl = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(t!("템플릿 폴더 열기", "Open templates folder")).clicked() {
                        open_folder = true;
                        ui.close();
                    }
                    if ui.button(t!("템플릿 목록 새로 고침", "Reload templates")).clicked() {
                        reload = true;
                        ui.close();
                    }
                });
                let _ = weak;
            });
        });
        ui.add_space(2.0);        if edit_tpl {
            s.open_editor(editable_kind);
        }
        if new_tpl {
            s.open_editor(None);
        }
        if reload {
            s.reload();
        }
        if open_folder {
            if let Some(dir) = user::user_folder() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("explorer").arg(&dir).spawn();
            }
        }

        if let Some(e) = &s.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        let Some(root) = s.cache.as_ref().and_then(|c| c.root.as_ref()) else {
            if s.pick == Pick::Auto {
                ui.weak(t!("이 파일의 형식을 알아보지 못했습니다. 위의 형식 이름을 눌러 고르거나 ⋯ 메뉴에서 템플릿을 직접 만들 수 있습니다.", "The format of this file was not recognised. Click the format name above to pick one, or write your own template from the ⋯ menu."));
            }
            return;
        };
        let sel = d.selection();
        let can_edit = d.can_edit();
        let mut act = None;
        let marks = s.cache.as_ref().and_then(|c| c.marks.as_ref()).filter(|_| self.cfg.structure_marks);
        // 맨 위 묶음(파일 전체)은 위의 형식 이름과 같으므로 줄 대신 설명 한 줄로
        let mut lines = Vec::new();
        if root.children.is_empty() {
            lines.push(Line { path: Vec::new(), depth: 0, n: root });
        } else {
            if !root.value.is_empty() {
                let col = if root.bad && root.children.iter().all(|c| !c.bad) { ui.visuals().error_fg_color } else { ui.visuals().weak_text_color() };
                ui.add(egui::Label::new(RichText::new(&root.value).size(12.5).color(col)).truncate());
            }
            flatten(root, &mut Vec::new(), &s.open.0, &mut lines);
        }
        let digits = format!("{:X}", d.len()).len().max(4);
        let (open, edit) = (&s.open.0, &mut s.edit);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_H, lines.len(), |ui, range| {
            for l in &lines[range] {
                let color = marks.filter(|_| l.depth == 0).and_then(|m| m.regions.iter().position(|g| g.off == l.n.off && l.n.size > 0));
                row(ui, l, color, digits, open.contains(&l.path), sel, can_edit, edit, &mut act);
            }
        });
        match act {
            Some(Act::Select(a, b)) => {
                select_field(d, a, b);
            }
            Some(Act::Edit(path, text)) => {
                if let Some(n) = root.at(&path) {
                    select_field(d, n.off, n.off + n.size);
                }
                s.edit = Some((path, text, true));
                s.error = None;
            }
            Some(Act::Commit(path, text)) => {
                if let Some((off, num)) = root.at(&path).and_then(|n| n.num.map(|k| (n.off, k))) {
                    match num.encode(&text) {
                        Ok(bytes) => {
                            d.overwrite_range(off, &bytes);
                            s.error = None;
                        }
                        Err(e) => s.error = Some(e),
                    }
                }
                s.edit = None;
            }
            Some(Act::Cancel) => s.edit = None,
            Some(Act::Toggle(path)) => {
                if !s.open.0.remove(&path) {
                    s.open.0.insert(path);
                }
            }
            None => {}
        }
    }

    /// The template editor window (shown while it is open, independent of the Structure panel).
    pub(super) fn template_editor(&mut self, ctx: &egui::Context) {
        let s = &mut self.tools.structure;
        let Some(ed) = s.editor.as_mut() else { return };
        let mut open = true;
        let (mut apply, mut save) = (false, false);
        crate::theme::dialog(t!("템플릿 편집기", "Template editor"))
            .id(egui::Id::unique("template_editor"))
            .open(&mut open)
            .default_size([620.0, 520.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    crate::theme::label(ui, t!("이름", "Name"));
                    ui.add(crate::theme::field(&mut ed.name).desired_width(220.0));
                    ui.weak(format!(".{}", user::EXT));
                });
                match &ed.status {
                    Ok(m) if !m.is_empty() => {
                        ui.colored_label(super::ok_color(ui.visuals()), m);
                    }
                    Err(e) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    _ => {
                        ui.weak(t!("Ctrl+Enter: 적용", "Ctrl+Enter: apply"));
                    }
                }
                let bottom = 34.0;
                egui::ScrollArea::vertical().max_height((ui.available_height() - bottom).max(120.0)).show(ui, |ui| {
                    let r = ui.add(TextEdit::multiline(&mut ed.code).code_editor().desired_width(f32::INFINITY).desired_rows(22));
                    if r.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)) {
                        apply = true;
                    }
                });
                ui.horizontal(|ui| {
                    if ui.add(crate::theme::primary(ui, t!("적용", "Apply"))).on_hover_text(t!("지금 문서에 이 템플릿을 적용해 봅니다 (저장하지 않음)", "Try this template on the current document (not saved)")).clicked() {
                        apply = true;
                    }
                    if ui.button(t!("저장", "Save")).on_hover_text(t!("템플릿 폴더에 저장하고 목록에 넣습니다", "Save to the templates folder and add it to the list")).clicked() {
                        save = true;
                    }
                    if let Some(dir) = user::user_folder() {
                        ui.weak(dir.display().to_string());
                    }
                });
            });
        let name = ed.name.trim().to_string();
        if apply || save {
            match user::compile(&name, &ed.code) {
                Ok(t) => {
                    ed.status = Ok(t!("✓ 문법 오류 없음", "✓ No errors").into());
                    if apply {
                        s.draft = Some(t);
                        s.pick = Pick::Use(Kind::Draft);
                        s.generation += 1;
                        s.forced = true;
                        self.cfg.show_structure = true;
                    }
                }
                Err((line, e)) => ed.status = Err(tf!("✗ {line}번째 줄: {e}", "✗ line {line}: {e}")),
            }
        }
        if save {
            let bad = name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
            match user::user_folder() {
                _ if bad => ed.status = Err(t!("파일 이름으로 쓸 수 없는 이름입니다.", "This name cannot be used as a file name.").into()),
                None => ed.status = Err(t!("템플릿 폴더를 찾을 수 없습니다.", "The templates folder was not found.").into()),
                Some(dir) => {
                    let path = dir.join(format!("{name}.{}", user::EXT));
                    match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, ed.code.as_bytes())) {
                        Ok(()) => {
                            if ed.status.is_ok() {
                                ed.status = Ok(tf!("✓ 저장했습니다: {}", "✓ Saved: {}", path.display()));
                            }
                            s.reload();
                            if let Some(i) = s.templates().iter().position(|t| t.name.eq_ignore_ascii_case(&name)) {
                                s.pick = Pick::Use(Kind::User(i));
                            }
                        }
                        Err(e) => ed.status = Err(tf!("저장하지 못했습니다: {e}", "Could not save: {e}")),
                    }
                }
            }
        }
        if !open {
            s.editor = None;
        }
    }
}

const ROW_H: f32 = 24.0;

/// Selects a field with the caret at its start, so the data inspector shows the value of the field.
fn select_field(d: &mut crate::document::Document, start: u64, end: u64) {
    d.select(start, end.min(d.len()));
    if let Some((s, e)) = d.selection() {
        d.anchor = Some(e);
        d.caret = s;
    }
}

/// A visible line of the tree.
struct Line<'a> {
    path: Vec<usize>,
    depth: usize,
    n: &'a Node,
}

fn flatten<'a>(n: &'a Node, path: &mut Vec<usize>, open: &std::collections::HashSet<Vec<usize>>, out: &mut Vec<Line<'a>>) {
    for (i, c) in n.children.iter().enumerate() {
        path.push(i);
        out.push(Line { path: path.clone(), depth: path.len() - 1, n: c });
        if !c.children.is_empty() && open.contains(path) {
            flatten(c, path, open, out);
        }
        path.pop();
    }
}

/// The parts of the format to tint, and the fields worth a note beside their row.
fn marks_of(root: &Node) -> Marks {
    let mut parts: Vec<&Node> = root.children.iter().filter(|c| c.size > 0).collect();
    parts.sort_by_key(|c| c.off);
    let mut m = Marks::default();
    for c in parts {
        // 겹치는 부분은 앞의 것만
        if m.regions.last().is_none_or(|p| c.off >= p.end) {
            let size = template::size_text(c.size);
            let info = if c.children.is_empty() || c.value.is_empty() { size } else { format!("{}, {size}", c.value) };
            m.regions.push(Region { off: c.off, end: c.off.saturating_add(c.size), name: c.name.clone(), info });
        }
    }
    fn walk(n: &Node, out: &mut Vec<Note>) {
        for c in &n.children {
            // 작은 묶음(예: 데이터 디렉터리 한 칸)은 안의 값보다 묶음 이름이 쓸모 있다
            if !c.children.is_empty() && (c.value.is_empty() || c.size > 16) {
                walk(c, out);
            } else if c.size > 0 && !matches!(c.value.as_str(), "" | "0" | "0x0" | "-") {
                out.push(Note { off: c.off, size: c.size, text: format!("{} = {}", c.name, c.value) });
            }
        }
    }
    for c in &root.children {
        walk(c, &mut m.notes);
    }
    m.notes.sort_by_key(|n| n.off);
    m
}

/// One line: offset, name, value. A click selects the bytes, a double-click edits a number.
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, l: &Line, color: Option<usize>, digits: usize, open: bool, sel: Option<(u64, u64)>, can_edit: bool, edit: &mut Option<(Vec<usize>, String, bool)>, act: &mut Option<Act>) {
    let n = l.n;
    let vis = ui.visuals().clone();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::hover());
    let r = ui.interact(rect, egui::Id::unique(("structure_row", &l.path)), Sense::click());
    let selected = n.size > 0 && sel == Some((n.off, n.off + n.size));
    let p = ui.painter().clone();
    let band = egui::Rect::from_x_y_ranges(ui.clip_rect().x_range(), rect.y_range());
    if selected || r.hovered() {
        p.rect_filled(band, 0.0, if selected { vis.selection.bg_fill } else { vis.widgets.hovered.weak_bg_fill });
    }
    let mono = egui::FontId::monospace(12.0);
    let (weak, text) = (vis.weak_text_color(), if n.bad { vis.error_fg_color } else { vis.text_color() });
    let mid = rect.center().y;
    let mut x = rect.left();
    // 폭이 넉넉하면 맨 앞에 위치
    if rect.width() >= 300.0 {
        let w = p.layout_no_wrap("0".repeat(digits), mono.clone(), weak).size().x;
        if n.size > 0 {
            p.text(egui::pos2(x, mid), egui::Align2::LEFT_CENTER, format!("{:0digits$X}", n.off), mono.clone(), weak);
        }
        x += w + 10.0;
    }
    x += l.depth as f32 * 14.0;
    let group = !n.children.is_empty();
    if group {
        let icons = egui::FontId::new(9.0, egui::FontFamily::Name("icons".into()));
        p.text(egui::pos2(x + 6.0, mid), egui::Align2::CENTER_CENTER, if open { "\u{E70D}" } else { "\u{E76C}" }, icons, weak);
    }
    let arrow_end = x + 14.0;
    x = arrow_end + 2.0;
    if let Some(c) = color {
        p.rect_filled(egui::Rect::from_center_size(egui::pos2(x + 4.0, mid), egui::vec2(8.0, 8.0)), 2.0, crate::theme::region_color(vis.dark_mode, c));
        x += 15.0;
    }
    let galley = |s: String, font: egui::FontId, col: egui::Color32, w: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(s, font, col);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(0.0));
        p.layout_job(job)
    };
    let right = rect.right() - 8.0;
    // 값이 없는 묶음은 크기를 보여 준다
    let (value, vcol) = if !n.value.is_empty() { (n.value.clone(), text) } else if n.size > 0 { (template::size_text(n.size), weak) } else { (String::new(), weak) };
    // 이름은 자리의 60%까지, 나머지는 값
    let space = right - x;
    let vfull = galley(value.clone(), mono.clone(), vcol, f32::INFINITY).size().x;
    let name = galley(n.name.clone(), egui::FontId::proportional(13.0), text, if vfull > 0.0 { (space - vfull - 12.0).max(space * 0.6) } else { space });
    let name_w = name.size().x;
    p.galley(egui::pos2(x, mid - name.size().y / 2.0), name, text);

    if let Some((_, buf, focus)) = edit.as_mut().filter(|e| e.0 == l.path) {
        let er = egui::Rect::from_min_max(egui::pos2((right - 160.0).max(x), rect.top() + 1.0), egui::pos2(right, rect.bottom() - 1.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("structure_edit").max_rect(er));
        let mut out = TextEdit::singleline(buf).desired_width(er.width()).font(TextStyle::Monospace).show(&mut child);
        if *focus {
            // 처음에는 전체를 선택해 두어 바로 새 값을 칠 수 있게
            out.response.request_focus();
            out.state.cursor.set_char_range(Some(egui::text_selection::CCursorRange::select_all(&out.galley)));
            out.state.store(ui.ctx(), out.response.id);
            *focus = false;
        }
        if out.response.lost_focus() {
            *act = Some(if ui.input(|i| i.key_pressed(egui::Key::Enter)) { Act::Commit(l.path.clone(), buf.clone()) } else { Act::Cancel });
        }
        return;
    }
    let vw = right - x - name_w - 12.0;
    let v = galley(value.clone(), mono, vcol, vw);
    p.galley(egui::pos2(right - v.size().x, mid - v.size().y / 2.0), v, vcol);

    let editable = n.num.is_some() && can_edit;
    if r.double_clicked() && editable {
        *act = Some(Act::Edit(l.path.clone(), n.edit_text()));
    } else if r.clicked() {
        let on_arrow = r.interact_pointer_pos().is_some_and(|q| q.x < arrow_end);
        *act = if group && (on_arrow || n.size == 0 || r.double_clicked()) {
            Some(Act::Toggle(l.path.clone()))
        } else {
            (n.size > 0).then(|| Act::Select(n.off, n.off + n.size))
        };
    }
    r.on_hover_ui(|ui| {
        ui.label(RichText::new(&n.name).strong());
        if !n.value.is_empty() {
            ui.label(RichText::new(&n.value).monospace());
        }
        if n.size > 0 {
            ui.weak(tf!("위치 0x{:X}, 크기 {}", "Offset 0x{:X}, size {}", n.off, template::size_text(n.size)));
        }
        if editable {
            ui.weak(t!("두 번 눌러 값 고치기", "Double-click to edit"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_skip_overlaps_and_zero_fields() {
        let mut root = Node::group("file", 0, 100);
        let mut head = Node::group("head", 0, 16);
        head.push(Node::leaf("b", 8, 4, "0"));
        head.push(Node::leaf("a", 4, 4, "7"));
        head.push(Node::leaf("m", 0, 4, "\"MZ\""));
        let mut dir = Node::group("Import", 48, 8).with_value("RVA 0x10");
        dir.push(Node::leaf("VirtualAddress", 48, 4, "0x10"));
        head.push(dir);
        root.push(Node::group("late", 40, u64::MAX));
        root.push(head);
        root.push(Node::group("inside", 8, 4));
        root.push(Node::group("empty", 60, 0));
        let m = marks_of(&root);
        assert_eq!(m.regions.iter().map(|r| (r.off, r.end)).collect::<Vec<_>>(), [(0, 16), (40, u64::MAX)]);
        assert_eq!(m.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["m = \"MZ\"", "a = 7", "Import = RVA 0x10"]);
    }
}
