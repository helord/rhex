//! Structure tool window: the active file's format as a tree (see `crate::template`).
//! Clicking a line selects its bytes in the editor; double-clicking a number edits it in place.
//! Besides the built-in formats it runs the user's own templates (*.rtpl), which can be written
//! and tried out in the template editor window.

use super::App;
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
}

struct Editor {
    name: String,
    code: String,
    status: Result<String, String>,
}

#[derive(Default)]
pub struct StructureUi {
    pub show: bool,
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
}

enum Act {
    Select(u64, u64),
    Edit(Vec<usize>, String),
    Commit(Vec<usize>, String),
    Cancel,
}

impl StructureUi {
    fn templates(&mut self) -> &[UserTpl] {
        self.user.get_or_insert_with(user::load_all)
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
    pub(super) fn structure_panel(&mut self, ui: &mut Ui) {
        let Some(d) = self.docs.get_mut(self.active) else {
            ui.label(t!("열린 문서가 없습니다.", "No open document."));
            return;
        };
        let s = &mut self.tools.structure;
        s.templates();
        let lang = t!("ko", "en");
        let version = d.buf.version();
        let fresh = s.cache.as_ref().is_some_and(|c| c.uid == d.uid && c.version == version && c.len == d.len() && c.pick == s.pick && c.generation == s.generation && c.lang == lang);
        if !fresh {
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
            s.cache = Some(Cache { uid: d.uid, version, len: d.len(), pick: s.pick, generation: s.generation, lang, detected, root });
        }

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
        let edit = &mut s.edit;
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut path = Vec::new();
            draw(ui, root, &mut path, sel, can_edit, edit, &mut act);
        });
        match act {
            Some(Act::Select(a, b)) => {
                d.select(a, b.min(d.len()));
            }
            Some(Act::Edit(path, text)) => {
                if let Some(n) = root.at(&path) {
                    d.select(n.off, (n.off + n.size).min(d.len()));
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
                        s.show = true;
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

fn draw(ui: &mut Ui, n: &Node, path: &mut Vec<usize>, sel: Option<(u64, u64)>, can_edit: bool, edit: &mut Option<(Vec<usize>, String, bool)>, act: &mut Option<Act>) {
    let selected = n.size > 0 && sel == Some((n.off, n.off + n.size));
    if n.children.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(ui.spacing().indent);
            row(ui, n, path, selected, can_edit, edit, act);
        });
    } else {
        let id = ui.make_persistent_id(("structure_node", path.clone()));
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, path.is_empty())
            .show_header(ui, |ui| row(ui, n, path, selected, can_edit, edit, act))
            .body(|ui| {
                for (i, c) in n.children.iter().enumerate() {
                    path.push(i);
                    draw(ui, c, path, sel, can_edit, edit, act);
                    path.pop();
                }
            });
    }
}

fn row(ui: &mut Ui, n: &Node, path: &[usize], selected: bool, can_edit: bool, edit: &mut Option<(Vec<usize>, String, bool)>, act: &mut Option<Act>) {
    let vis = ui.visuals().clone();
    let bad = vis.error_fg_color;
    // 줄 배경 자리 (선택/마우스 올림) — 글자 뒤에 그리려고 먼저 잡아 둔다
    let bg = ui.painter().add(egui::Shape::Noop);
    let start_x = ui.cursor().min.x;
    let mut name = RichText::new(&n.name);
    if n.bad {
        name = name.color(bad);
    } else if selected {
        name = name.color(vis.strong_text_color());
    }
    ui.add(egui::Label::new(name).selectable(false));
    let editable = n.num.is_some() && can_edit;
    let editing = matches!(edit, Some((p, _, _)) if p.as_slice() == path);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(6.0);
        match edit {
            Some((p, text, focus)) if p.as_slice() == path => {
                let mut out = TextEdit::singleline(text).desired_width(140.0).font(TextStyle::Monospace).show(ui);
                if *focus {
                    // 처음에는 전체를 선택해 두어 바로 새 값을 칠 수 있게
                    out.response.request_focus();
                    out.state.cursor.set_char_range(Some(egui::text_selection::CCursorRange::select_all(&out.galley)));
                    out.state.store(ui.ctx(), out.response.id);
                    *focus = false;
                }
                let te = out.response;
                if te.lost_focus() {
                    *act = Some(if ui.input(|i| i.key_pressed(egui::Key::Enter)) { Act::Commit(path.to_vec(), text.clone()) } else { Act::Cancel });
                }
            }
            _ => {
                // 값이 없는 묶음은 크기를 보여 준다
                let (text, weak) = if !n.value.is_empty() {
                    (n.value.clone(), false)
                } else if n.size > 0 {
                    (template::size_text(n.size), true)
                } else {
                    (String::new(), true)
                };
                if !text.is_empty() {
                    let col = if n.bad { bad } else if weak { vis.weak_text_color() } else { vis.text_color() };
                    ui.add(egui::Label::new(RichText::new(text).monospace().color(col)).selectable(false).truncate());
                }
            }
        }
    });
    let rect = egui::Rect::from_x_y_ranges(start_x..=ui.clip_rect().max.x, ui.min_rect().y_range());
    let full = egui::Rect::from_x_y_ranges(ui.clip_rect().min.x..=ui.clip_rect().max.x, rect.y_range().expand(1.0));
    if editing {
        ui.painter().set(bg, egui::Shape::rect_filled(full, 0.0, vis.selection.bg_fill));
        return;
    }
    let r = ui.interact(rect, ui.make_persistent_id(("structure_row", path)), Sense::click());
    let fill = if selected {
        Some(vis.selection.bg_fill)
    } else if r.hovered() {
        Some(vis.widgets.hovered.weak_bg_fill)
    } else {
        None
    };
    if let Some(f) = fill {
        ui.painter().set(bg, egui::Shape::rect_filled(full, 0.0, f));
    }
    let r = if n.size > 0 { r.on_hover_text(tf!("위치 0x{:X}, 크기 {}", "Offset 0x{:X}, size {}", n.off, template::size_text(n.size))) } else { r };
    let r = if editable { r.on_hover_text(t!("두 번 눌러 값 고치기", "Double-click to edit")) } else { r };
    if r.clicked() && n.size > 0 {
        *act = Some(Act::Select(n.off, n.off + n.size));
    }
    if editable && r.double_clicked() {
        *act = Some(Act::Edit(path.to_vec(), n.edit_text()));
    }
}