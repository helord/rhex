//! Tool window cycling (Alt+F7 / Alt+Shift+F7) and keyboard control of the active tool window.
//! While a tool window is active the hex view does not take the keyboard; Esc or a click in the
//! editor goes back to it.

use super::App;
use egui::{Key, KeyboardShortcut, Modifiers, Rect, Stroke, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolWin {
    Inspector,
    Results,
    Sections,
    Structure,
}

impl ToolWin {
    pub fn title(self) -> &'static str {
        match self {
            ToolWin::Inspector => t!("데이터 변환기", "Data inspector"),
            ToolWin::Results => t!("결과", "Results"),
            ToolWin::Sections => t!("메모리 섹션", "Memory sections"),
            ToolWin::Structure => t!("구조", "Structure"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            ToolWin::Inspector => "inspector",
            ToolWin::Results => "results",
            ToolWin::Sections => "sections",
            ToolWin::Structure => "structure",
        }
    }

    /// Width a side panel gets when there is room for it.
    fn pref_width(self) -> f32 {
        match self {
            ToolWin::Inspector => 300.0,
            ToolWin::Structure => 420.0,
            ToolWin::Results => 420.0,
            ToolWin::Sections => 470.0,
        }
    }
}

/// Narrowest useful tool panel: a label and a 20-digit number still fit on one line.
const MIN_W: f32 = 250.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Bottom,
}

/// The inner edge of a panel, which can be dragged to resize it.
pub struct Edge {
    key: &'static str,
    rect: Rect,
    side: Side,
}

/// Where the panels docked at the sides go.
#[derive(Debug, PartialEq)]
pub enum Arrange {
    /// Next to each other, with these widths
    Side(Vec<f32>),
    /// On top of each other in one column of this width
    Stack(f32),
    /// Below the hex view
    Below,
}

/// `total` is the width of the window, `hex` what the hex view needs, `panels` the (wanted, smallest) widths.
pub fn arrange(total: f32, hex: f32, panels: &[(f32, f32)]) -> Arrange {
    let spare = total - hex;
    let mut later: f32 = panels.iter().map(|p| p.1).sum();
    if later <= spare || panels.is_empty() {
        let mut left = spare;
        let widths = panels.iter().map(|&(want, min)| {
            later -= min;
            let w = want.clamp(min, (left - later).max(min)).round();
            left -= w;
            w
        });
        return Arrange::Side(widths.collect());
    }
    let min = panels.iter().map(|p| p.1).fold(0.0, f32::max);
    let want = panels.iter().map(|p| p.0).fold(min, f32::max);
    if min <= spare { Arrange::Stack(want.min(spare).round()) } else { Arrange::Below }
}

const DOCKS: [&str; 4] = ["left", "right", "bottom", "float"];

fn dock_label(d: &str) -> &'static str {
    match d {
        "left" => t!("왼쪽에 고정", "Dock left"),
        "right" => t!("오른쪽에 고정", "Dock right"),
        "bottom" => t!("아래에 고정", "Dock bottom"),
        _ => t!("떠 있는 창", "Floating"),
    }
}

impl App {
    fn dock_of(&mut self, t: ToolWin) -> &mut String {
        match t {
            ToolWin::Inspector => &mut self.cfg.dock_inspector,
            ToolWin::Results => &mut self.cfg.dock_results,
            ToolWin::Sections => &mut self.cfg.dock_sections,
            ToolWin::Structure => &mut self.cfg.dock_structure,
        }
    }

    fn close_tool(&mut self, t: ToolWin) {
        match t {
            ToolWin::Inspector => {
                self.cfg.show_inspector = false;
                self.cfg.save();
            }
            ToolWin::Results => self.tools.show_results = false,
            ToolWin::Sections => self.tools.dev.show_sections = false,
            ToolWin::Structure => self.show_structure(false),
        }
    }

    /// Title row of a tool window: name, position menu and close button.
    fn tool_header(&mut self, ui: &mut Ui, t: ToolWin) {
        // 작고 흐린 제목 + 오른쪽에 아이콘 단추 두 개(위치 메뉴, 닫기), 아래에 가는 선
        let active = self.tools.active_tool == Some(t);
        let tk = *crate::theme::tokens(ui.visuals().dark_mode);
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            ui.label(egui::RichText::new(t.title()).size(13.0).strong().color(if active { tk.accent } else { tk.text }));
            if t == ToolWin::Structure && self.notes_possible() {
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                for (notes, text, tip) in [
                    (false, t!("표", "Table"), t!("모든 항목을 표로", "All fields in a table")),
                    (true, t!("줄별 설명", "By row"), t!("각 줄에 있는 항목을 그 줄 옆에", "The fields of each row, beside that row")),
                ] {
                    let on = self.cfg.structure_notes == notes;
                    let rt = egui::RichText::new(text).size(12.5).color(if on { tk.text } else { tk.text_weak });
                    let b = egui::Button::new(rt).fill(if on { tk.control } else { egui::Color32::TRANSPARENT }).frame_when_inactive(on).min_size(egui::vec2(0.0, 22.0));
                    if ui.add(b).on_hover_text(tip).clicked() && !on {
                        self.cfg.structure_notes = notes;
                        self.cfg.save();
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if ui.add(crate::theme::icon_button(crate::theme::ICON_CLOSE, 9.0)).on_hover_text(t!("닫기", "Close")).clicked() {
                    self.close_tool(t);
                }
                let r = ui.add(crate::theme::icon_button(crate::theme::ICON_MORE, 12.0)).on_hover_text(t!("창 위치", "Window position"));
                egui::Popup::menu(&r).style(crate::theme::menu_style).show(|ui| {
                    ui.label(egui::RichText::new(t!("창 위치", "Window position")).size(11.5).color(tk.text_weak));
                    for d in DOCKS {
                        let cur = self.dock_of(t).clone();
                        if ui.radio(cur == d, dock_label(d)).clicked() {
                            *self.dock_of(t) = d.to_string();
                            self.cfg.save();
                            ui.close();
                        }
                    }
                });
            });
        });
        let y = ui.min_rect().bottom() + 2.0;
        ui.painter().hline(ui.max_rect().x_range(), y, egui::Stroke::new(1.0, tk.border));
        ui.add_space(5.0);
    }

    fn tool_contents(&mut self, ui: &mut Ui, t: ToolWin) {
        self.tool_header(ui, t);
        if t == ToolWin::Structure && self.notes_on() {
            // 줄별 설명은 헥스 화면을 그린 뒤에 (스크롤 위치가 정해진 다음)
            self.tools.structure.notes_rect = Some(ui.max_rect());
            return;
        }
        match t {
            ToolWin::Inspector => self.inspector_panel(ui),
            ToolWin::Results => self.results_panel(ui),
            ToolWin::Sections => self.sections_panel(ui),
            ToolWin::Structure => self.structure_panel(ui),
        }
    }

    /// Shows a floating tool window. Returns its rectangle.
    fn float_tool(&mut self, ui: &mut Ui, t: ToolWin) -> Option<Rect> {
        let ctx = ui.ctx().clone();
        // 처음 뜰 때는 메뉴·도구 모음을 가리지 않게 편집 영역 오른쪽 위에
        let area = ui.available_rect_before_wrap();
        let w = t.pref_width().min(area.width() - 24.0);
        let pos = egui::pos2((area.right() - w - 24.0).max(area.left()), area.top() + 24.0);
        egui::Window::new(t.title())
            .id(egui::Id::unique((t.id(), "float")))
            .title_bar(false)
            .default_pos(pos)
            .constrain_to(area)
            .resizable(true)
            .default_size([w, 320.0])
            .show(&ctx, |ui| self.tool_contents(ui, t))
            .map(|r| r.response.rect)
    }

    /// Draws a tool window inside a part of a panel.
    fn tool_in(&mut self, ui: &mut Ui, rect: Rect, t: ToolWin) -> Rect {
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(t.id()).max_rect(rect.shrink2(egui::vec2(10.0, 3.0))));
        child.shrink_clip_rect(rect);
        self.tool_contents(&mut child, t);
        rect
    }

    /// Shows all open tool windows. The hex view keeps the width it needs (`hex_w`); the panels at its
    /// sides share what is left: side by side, then stacked in one column, then below the hex view.
    /// Returns the rectangles of the tool windows and the draggable edges for `drag_edges`.
    pub(super) fn show_tools(&mut self, ui: &mut Ui, hex_w: f32) -> (Vec<(Option<ToolWin>, Rect)>, Vec<Edge>) {
        let mut rects = Vec::new();
        let mut edges = Vec::new();
        let (mut sides, mut bottoms, mut floats) = (Vec::new(), Vec::new(), Vec::new());
        // 바깥쪽부터: 섹션, 데이터 변환기, 구조 (오른쪽에서는 데이터 변환기가 맨 오른쪽)
        let open = self.visible_tools();
        for t in [ToolWin::Sections, ToolWin::Inspector, ToolWin::Structure, ToolWin::Results] {
            if open.contains(&t) {
                match self.dock_of(t).as_str() {
                    "left" | "right" => sides.push(t),
                    "bottom" => bottoms.push(t),
                    _ => floats.push(t),
                }
            }
        }
        let frame = egui::Frame::new().fill(ui.visuals().panel_fill);
        let area = ui.available_rect_before_wrap();
        let wants: Vec<(f32, f32)> = sides.iter().map(|&t| (self.cfg.tool_sizes.get(t.id()).copied().unwrap_or(t.pref_width()), MIN_W)).collect();
        // 줄별 설명은 헥스 화면과 줄이 맞아야 하므로 옆에 있을 때만
        self.tools.structure.beside = false;
        match arrange(area.width(), hex_w, &wants) {
            Arrange::Side(mut widths) => {
                // 헥스 화면이 쓰고 남는 폭은 구조 패널이 쓴다
                let rest = area.width() - hex_w - widths.iter().sum::<f32>();
                if let (Some(w), Some(ToolWin::Structure)) = (widths.last_mut(), sides.last()) {
                    if rest > 0.0 && !self.cfg.tool_sizes.contains_key("structure") {
                        *w = (*w + rest.floor()).min(760.0).max(*w);
                    }
                }
                for (&t, w) in sides.iter().zip(widths) {
                    let left = self.dock_of(t) == "left";
                    self.tools.structure.beside |= t == ToolWin::Structure;
                    let id = egui::Id::unique((t.id(), "side"));
                    let p = if left { egui::Panel::left(id) } else { egui::Panel::right(id) };
                    let r = p.resizable(false).exact_size(w).frame(frame).show(ui, |ui| {
                        let r = ui.max_rect();
                        self.tool_in(ui, r, t)
                    });
                    rects.push((Some(t), r.response.rect));
                    edges.push(Edge { key: t.id(), rect: r.response.rect, side: if left { Side::Left } else { Side::Right } });
                }
            }
            Arrange::Stack(w) => {
                let left = sides.iter().all(|&t| self.dock_of(t) == "left");
                let p = if left { egui::Panel::left("tools_stack") } else { egui::Panel::right("tools_stack") };
                // 위에서 아래로: 구조, 데이터 변환기, 섹션
                sides.reverse();
                p.resizable(false).exact_size(w).frame(frame).show(ui, |ui| self.split(ui, &sides, true, &mut rects));
            }
            Arrange::Below => {
                sides.reverse();
                sides.append(&mut bottoms);
                bottoms = sides;
            }
        }
        if !bottoms.is_empty() {
            let area = ui.available_rect_before_wrap();
            let want = self.cfg.tool_sizes.get("bottom").copied().unwrap_or(area.height() * 0.4);
            let h = want.clamp(100.0, (area.height() * 0.65).max(100.0));
            let r = egui::Panel::bottom("tools_bottom").resizable(false).exact_size(h).frame(frame).show(ui, |ui| self.split(ui, &bottoms, false, &mut rects));
            edges.push(Edge { key: "bottom", rect: r.response.rect, side: Side::Bottom });
        }
        for t in floats {
            if let Some(r) = self.float_tool(ui, t) {
                rects.push((Some(t), r));
            }
        }
        (rects, edges)
    }

    /// Splits a panel evenly between tool windows, with hairlines in between.
    fn split(&mut self, ui: &mut Ui, tools: &[ToolWin], vertical: bool, rects: &mut Vec<(Option<ToolWin>, Rect)>) {
        let full = ui.max_rect();
        let line = Stroke::new(1.0, crate::theme::tokens(ui.visuals().dark_mode).border);
        let n = tools.len() as f32;
        for (i, &t) in tools.iter().enumerate() {
            let (a, b) = (i as f32 / n, (i + 1) as f32 / n);
            let r = if vertical {
                Rect::from_x_y_ranges(full.x_range(), egui::lerp(full.y_range(), a).round()..=egui::lerp(full.y_range(), b).round())
            } else {
                Rect::from_x_y_ranges(egui::lerp(full.x_range(), a).round()..=egui::lerp(full.x_range(), b).round(), full.y_range())
            };
            self.tool_in(ui, r, t);
            if i > 0 && vertical {
                ui.painter().hline(r.x_range(), r.top() + 0.5, line);
            } else if i > 0 {
                ui.painter().vline(r.left() + 0.5, r.y_range(), line);
            }
            rects.push((Some(t), r));
        }
        ui.advance_cursor_after_rect(full);
    }

    /// Lets the user drag the inner edge of a panel. The wanted size is remembered, so a panel that had to
    /// shrink in a small window gets its size back in a larger one. Call after the hex view was drawn.
    pub(super) fn drag_edges(&mut self, ui: &mut Ui, edges: &[Edge]) {
        for e in edges {
            let r = e.rect;
            let hit = match e.side {
                Side::Left => Rect::from_x_y_ranges(r.right() - 3.0..=r.right() + 3.0, r.y_range()),
                Side::Right => Rect::from_x_y_ranges(r.left() - 3.0..=r.left() + 3.0, r.y_range()),
                Side::Bottom => Rect::from_x_y_ranges(r.x_range(), r.top() - 3.0..=r.top() + 3.0),
            };
            let resp = ui.interact(hit, egui::Id::unique(("tool_edge", e.key)), egui::Sense::click_and_drag()).on_hover_text_at_pointer(t!("끌어서 크기 조절, 두 번 눌러 기본 크기로", "Drag to resize, double-click for the default size"));
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(if e.side == Side::Bottom { egui::CursorIcon::ResizeVertical } else { egui::CursorIcon::ResizeHorizontal });
                let line = Stroke::new(2.0, crate::theme::tokens(ui.visuals().dark_mode).accent);
                match e.side {
                    Side::Bottom => ui.painter().hline(r.x_range(), r.top(), line),
                    Side::Left => ui.painter().vline(r.right(), r.y_range(), line),
                    Side::Right => ui.painter().vline(r.left(), r.y_range(), line),
                };
            }
            if resp.double_clicked() {
                self.cfg.tool_sizes.remove(e.key);
            }
            if resp.double_clicked() || resp.drag_stopped() {
                self.cfg.save();
            }
            if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
                let size = match e.side {
                    Side::Left => p.x - r.left(),
                    Side::Right => r.right() - p.x,
                    Side::Bottom => r.bottom() - p.y,
                };
                self.cfg.tool_sizes.insert(e.key.to_string(), size.max(if e.side == Side::Bottom { 100.0 } else { MIN_W }));
            }
        }
    }

    fn visible_tools(&self) -> Vec<ToolWin> {
        let mut v = Vec::new();
        if self.cfg.show_inspector && !self.docs.is_empty() {
            v.push(ToolWin::Inspector);
        }
        if self.tools.show_results {
            v.push(ToolWin::Results);
        }
        if self.tools.dev.show_sections && self.has_sections() {
            v.push(ToolWin::Sections);
        }
        if self.structure_visible() {
            v.push(ToolWin::Structure);
        }
        v
    }

    /// Editor → first tool window → … → editor (backwards with Shift).
    fn cycle_tool(&mut self, back: bool) {
        let mut ring: Vec<Option<ToolWin>> = vec![None];
        ring.extend(self.visible_tools().into_iter().map(Some));
        let cur = ring.iter().position(|t| *t == self.tools.active_tool).unwrap_or(0);
        let n = ring.len();
        let next = if back { (cur + n - 1) % n } else { (cur + 1) % n };
        self.tools.active_tool = ring[next];
    }

    pub(super) fn tool_window_keys(&mut self, ctx: &egui::Context) {
        // a tool window that was closed is no longer active
        if let Some(t) = self.tools.active_tool {
            if !self.visible_tools().contains(&t) {
                self.tools.active_tool = None;
            }
        }
        let sc = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        if sc(Modifiers::ALT | Modifiers::SHIFT, Key::F7) {
            self.cycle_tool(true);
        } else if sc(Modifiers::ALT, Key::F7) {
            self.cycle_tool(false);
        }
        let Some(tool) = self.tools.active_tool else { return };
        if ctx.text_edit_focused() || self.tools.insp_edit.is_some() {
            return;
        }
        if sc(Modifiers::NONE, Key::Escape) {
            self.tools.active_tool = None;
            return;
        }
        let up = sc(Modifiers::NONE, Key::ArrowUp);
        let down = sc(Modifiers::NONE, Key::ArrowDown);
        let enter = sc(Modifiers::NONE, Key::Enter);
        match tool {
            ToolWin::Inspector => {
                let shown = super::insp::visual_order(&self.cfg.insp_items);
                if shown.is_empty() {
                    return;
                }
                let cur = self.tools.insp_sel.and_then(|t| shown.iter().position(|x| *x == t));
                if up || down {
                    let i = match (cur, down) {
                        (None, _) => 0,
                        (Some(i), true) => (i + 1).min(shown.len() - 1),
                        (Some(i), false) => i.saturating_sub(1),
                    };
                    self.tools.insp_sel = Some(shown[i]);
                    self.tools.insp_reveal = true;
                }
                if enter {
                    self.tools.insp_edit_request = true;
                }
            }
            ToolWin::Results => {
                let n = self.tools.results.len();
                if n == 0 || (!up && !down && !enter) {
                    return;
                }
                let i = match (self.tools.results_sel.map(|i| i.min(n - 1)), down) {
                    (None, _) => 0,
                    (Some(i), true) => (i + 1).min(n - 1),
                    (Some(i), false) => i.saturating_sub(1),
                };
                let i = if enter { self.tools.results_sel.map(|i| i.min(n - 1)).unwrap_or(i) } else { i };
                self.tools.results_sel = Some(i);
                self.tools.results_scroll = true;
                if let Some(doc) = self.tools.results_doc.filter(|&d| d < self.docs.len()) {
                    let (off, l) = self.tools.results[i];
                    self.active = doc;
                    self.docs[doc].select(off, off + l as u64);
                }
            }
            ToolWin::Structure => {}
            ToolWin::Sections => {
                if !up && !down {
                    return;
                }
                let Some(d) = self.docs.get_mut(self.active) else { return };
                let caret = d.caret;
                let regions = d.buf.source.regions();
                let cur = regions.iter().position(|r| caret >= r.base && caret < r.base + r.size);
                let target = match (cur, down) {
                    (Some(i), true) => regions.get(i + 1),
                    (Some(i), false) => i.checked_sub(1).and_then(|j| regions.get(j)),
                    (None, true) => regions.iter().find(|r| r.base > caret),
                    (None, false) => regions.iter().rev().find(|r| r.base + r.size <= caret),
                }
                .map(|r| r.base);
                if let Some(a) = target {
                    d.set_caret(a, false);
                }
            }
        }
    }

    /// A click inside a panel activates it; a click in the editor area goes back to the editor.
    pub(super) fn tool_window_clicks(&mut self, ctx: &egui::Context, rects: &[(Option<ToolWin>, Rect)]) {
        let Some(pos) = ctx.input(|i| if i.pointer.primary_pressed() { i.pointer.interact_pos() } else { None }) else { return };
        if let Some((t, _)) = rects.iter().find(|(_, r)| r.contains(pos)) {
            self.tools.active_tool = *t;
        }
    }
}

/// Thin accent line along the top of the active tool window (its title also turns accent).
pub fn mark_active(ui: &Ui, rect: Rect, active: bool) {
    if active {
        let c = crate::theme::tokens(ui.visuals().dark_mode).accent;
        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("tool_active"))).hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_give_way_to_the_hex_view() {
        let two = [(300.0, 250.0), (380.0, 250.0)];
        // room for both at the wanted width
        assert_eq!(arrange(1600.0, 640.0, &two), Arrange::Side(vec![300.0, 380.0]));
        // the inner one shrinks first
        assert_eq!(arrange(1280.0, 640.0, &two), Arrange::Side(vec![300.0, 340.0]));
        assert_eq!(arrange(1140.0, 640.0, &two), Arrange::Side(vec![250.0, 250.0]));
        assert_eq!(arrange(1000.0, 640.0, &two), Arrange::Stack(360.0));
        assert_eq!(arrange(800.0, 640.0, &two), Arrange::Below);
        assert_eq!(arrange(1000.0, 640.0, &two[..1]), Arrange::Side(vec![300.0]));
        assert_eq!(arrange(500.0, 640.0, &[]), Arrange::Side(vec![]));
    }

    #[test]
    fn side_panels_never_take_the_hex_views_width() {
        for total in 300..2500 {
            for panels in [&[(300.0, 250.0)][..], &[(900.0, 250.0), (900.0, 250.0)], &[(470.0, 250.0), (300.0, 250.0), (380.0, 250.0)]] {
                let used = match arrange(total as f32, 640.0, panels) {
                    Arrange::Side(w) => w.iter().sum(),
                    Arrange::Stack(w) => w,
                    Arrange::Below => 0.0,
                };
                assert!(used == 0.0 || total as f32 - used >= 639.0, "{total}: {used}");
            }
        }
    }
}
