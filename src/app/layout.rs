//! Editor window layouts (HxD's MDI): maximized (tabs), cascade, tile horizontally, tile vertically.
//! The active document gets the keyboard; clicking another editor window activates it.

use super::App;
use crate::hexview::{self, ViewAction};
use egui::{Align2, FontId, Pos2, Rect, Sense, Ui, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinLayout {
    /// One editor fills the area; tabs switch documents
    Maximized,
    /// Overlapping editor windows
    Cascade,
    /// Editors stacked top to bottom
    TileHorizontal,
    /// Editors side by side
    TileVertical,
}

impl WinLayout {
    pub fn label(self) -> &'static str {
        match self {
            WinLayout::Maximized => t!("최대화 (탭)", "Maximized (tabs)"),
            WinLayout::Cascade => t!("계단식 배열", "Cascade"),
            WinLayout::TileHorizontal => t!("가로 바둑판 배열", "Tile horizontally"),
            WinLayout::TileVertical => t!("세로 바둑판 배열", "Tile vertically"),
        }
    }
}

/// Splits `area` into `n` tiles (rows for horizontal, columns for vertical; a grid when many).
pub fn tiles(area: Rect, n: usize, horizontal: bool) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    // 4개를 넘으면 격자로 (Windows MDI와 같다)
    let lines = if n <= 3 { 1 } else { (n as f32).sqrt().floor() as usize };
    let per_line = n.div_ceil(lines);
    let mut out = Vec::with_capacity(n);
    let gap = 3.0;
    for l in 0..lines {
        let count = if l == lines - 1 { n - per_line * (lines - 1) } else { per_line };
        for k in 0..count {
            let r = if horizontal {
                // 줄 = 세로 열, 그 안에서 위에서 아래로
                let lw = area.width() / lines as f32;
                let kh = area.height() / count as f32;
                Rect::from_min_size(Pos2::new(area.min.x + l as f32 * lw, area.min.y + k as f32 * kh), Vec2::new(lw, kh))
            } else {
                let lh = area.height() / lines as f32;
                let kw = area.width() / count as f32;
                Rect::from_min_size(Pos2::new(area.min.x + k as f32 * kw, area.min.y + l as f32 * lh), Vec2::new(kw, lh))
            };
            out.push(r.shrink(gap / 2.0));
        }
    }
    out
}

impl App {
    pub(super) fn set_layout(&mut self, l: WinLayout) {
        self.layout = l;
        self.relayout = true;
    }

    /// Draws the documents in tiles. Returns the active document's view actions.
    pub(super) fn tiled_view(&mut self, ui: &mut Ui, focused: bool, horizontal: bool) -> Vec<ViewAction> {
        let full = ui.available_rect_before_wrap();
        let rects = tiles(full, self.docs.len(), horizontal);
        if let Some(p) = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None }) {
            if let Some(i) = rects.iter().position(|r| r.contains(p)) {
                self.active = i;
            }
        }
        let mut out = Vec::new();
        let mut close = None;
        for (i, rect) in rects.into_iter().enumerate() {
            let active = i == self.active;
            let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 20.0));
            let body = Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + 21.0), rect.max);
            let vis = ui.visuals();
            let (bg, fg) = if active { (vis.selection.bg_fill, vis.strong_text_color()) } else { (vis.faint_bg_color, vis.text_color()) };
            ui.painter().rect_filled(header, 2.0, bg);
            ui.painter().rect_stroke(rect, 0.0, vis.widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
            let d = &self.docs[i];
            let title = format!("{}{}", d.title, if d.is_modified() { " *" } else { "" });
            ui.painter().with_clip_rect(egui::Rect::from_min_max(header.min, header.max - Vec2::new(22.0, 0.0))).text(header.left_center() + Vec2::new(6.0, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(13.0), fg);
            let xr = Rect::from_center_size(header.right_center() - Vec2::new(11.0, 0.0), Vec2::splat(16.0));
            let xresp = ui.interact(xr, ui.scope_id().with(("tile_close", d.uid)), Sense::click());
            ui.painter().text(xr.center(), Align2::CENTER_CENTER, "×", FontId::proportional(14.0), if xresp.hovered() { vis.strong_text_color() } else { fg });
            if xresp.clicked() {
                close = Some(i);
            }
            let uid = d.uid;
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt(("tile", uid)));
            let acts = hexview::show(&mut child, &mut self.docs[i], &self.cfg.view, self.cfg.palette(), &self.table, focused && active, None);
            if active {
                out = acts;
            }
        }
        ui.allocate_rect(full, Sense::hover());
        if let Some(i) = close {
            self.request_close(i);
        }
        out
    }

    /// Draws the documents as overlapping windows inside `area`.
    pub(super) fn cascade_view(&mut self, ctx: &egui::Context, area: Rect, focused: bool) -> Vec<ViewAction> {
        // 프로그램 창 크기가 바뀌면 다시 계단식으로 (시작할 때 작은 창에서 최대화되는 경우 포함)
        if (area.size() - self.cascade_size).length() > 1.0 {
            self.cascade_size = area.size();
            self.relayout = true;
        }
        let relayout = std::mem::take(&mut self.relayout);
        let step = 26.0;
        let size = Vec2::new((area.width() * 0.7).max(320.0), (area.height() * 0.7).max(200.0));
        let mut out = Vec::new();
        let mut close = None;
        let mut activate = None;
        let press = ctx.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        // 활성 창을 마지막에 그려서 맨 위에 둔다
        let mut order: Vec<usize> = (0..self.docs.len()).filter(|&i| i != self.active).collect();
        if self.active < self.docs.len() {
            order.push(self.active);
        }
        let mut hit: Option<usize> = None;
        for i in order {
            let active = i == self.active;
            let d = &self.docs[i];
            let uid = d.uid;
            let title = format!("{}{}", d.title, if d.is_modified() { " *" } else { "" });
            let pos = area.min + Vec2::splat(6.0 + step * (i % 8) as f32);
            let mut open = true;
            let mut w = egui::Window::new(title)
                .id(egui::Id::unique(("docwin", uid)))
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .constrain_to(area)
                .default_pos(pos)
                .default_size(size)
                .min_size(Vec2::new(240.0, 120.0));
            if relayout {
                w = w.current_pos(pos).fixed_size(size);
            }
            let mut acts = Vec::new();
            let r = w.show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("casc", uid)));
                acts = hexview::show(&mut child, &mut self.docs[i], &self.cfg.view, self.cfg.palette(), &self.table, focused && active, None);
                ui.allocate_rect(rect, Sense::hover());
            });
            if let Some(r) = r {
                if active {
                    out = acts;
                    // 탭이나 메뉴로 바꾼 활성 문서도 맨 앞으로
                    ctx.move_to_top(r.response.layer_id);
                    if relayout {
                        // 다음 프레임부터 다시 크기를 바꿀 수 있게
                        ctx.request_repaint();
                    }
                }
                if let Some(p) = press {
                    // 겹친 곳은 맨 위 층이 이긴다
                    if r.response.rect.contains(p) && ctx.layer_id_at(p) == Some(r.response.layer_id) {
                        hit = Some(i);
                    }
                }
            }
            if !open {
                close = Some(i);
            }
        }
        if let Some(i) = hit {
            activate = Some(i);
        }
        if let Some(i) = activate {
            self.active = i;
        }
        if let Some(i) = close {
            self.request_close(i);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_area() {
        let a = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0));
        let v = tiles(a, 3, false);
        assert_eq!(v.len(), 3);
        assert!((v[0].width() - 297.0).abs() < 1.0 && (v[0].height() - 597.0).abs() < 1.0);
        let h = tiles(a, 2, true);
        assert!((h[1].min.y - 301.5).abs() < 1.0 && (h[1].width() - 897.0).abs() < 1.0);
        let g = tiles(a, 5, false);
        assert_eq!(g.len(), 5);
        assert!(g.iter().all(|r| a.contains_rect(*r)));
    }
}
