//! Tool window cycling (Alt+F7 / Alt+Shift+F7) and keyboard control of the active tool window.
//! While a tool window is active the hex view does not take the keyboard; Esc or a click in the
//! editor goes back to it.

use super::App;
use egui::{Key, KeyboardShortcut, Modifiers, Rect, Stroke, StrokeKind, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolWin {
    Inspector,
    Results,
    Sections,
}

impl App {
    fn visible_tools(&self) -> Vec<ToolWin> {
        let mut v = Vec::new();
        if self.tools.show_inspector && !self.docs.is_empty() {
            v.push(ToolWin::Inspector);
        }
        if self.tools.show_results {
            v.push(ToolWin::Results);
        }
        if self.tools.dev.show_sections && self.has_sections() {
            v.push(ToolWin::Sections);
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
                let shown: Vec<_> = self.cfg.insp_items.iter().filter(|i| i.show).map(|i| i.ty).collect();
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

/// Accent frame around the active tool window.
pub fn mark_active(ui: &Ui, rect: Rect, active: bool) {
    if active {
        let c = ui.visuals().selection.stroke.color;
        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tool_active"))).rect_stroke(rect.shrink(1.0), 2.0, Stroke::new(2.0, c), StrokeKind::Inside);
    }
}
