//! How the data inspector lays out its values: integers as a signed/unsigned table, then text and
//! floating point, and the rarely used types in sections that start folded. If the user renamed or
//! reordered the types in the options, they are shown as one list in that order instead.

use crate::inspector::Ty;
use crate::options::InspItem;
use egui::{Color32, FontId, Rect, RichText, Sense, Ui, Vec2};

pub const ROW_H: f32 = 24.0;

pub const TEXT: [Ty; 4] = [Ty::Binary, Ty::AnsiChar, Ty::WideChar, Ty::Utf8];
pub const FLOAT: [Ty; 2] = [Ty::Single, Ty::Double];
pub const TIME: [Ty; 7] = [Ty::OleTime, Ty::FileTime, Ty::DosDate, Ty::DosTime, Ty::DosDateTime, Ty::TimeT32, Ty::TimeT64];
pub const CODE: [Ty; 3] = [Ty::Dis16, Ty::Dis32, Ty::Dis64];
pub const OTHER: [Ty; 5] = [Ty::Leb128, Ty::ULeb128, Ty::Real48, Ty::Extended, Ty::Guid];
/// (bits, signed, unsigned)
pub const INTS: [(u32, Ty, Ty); 5] = [(8, Ty::Int8, Ty::UInt8), (16, Ty::Int16, Ty::UInt16), (24, Ty::Int24, Ty::UInt24), (32, Ty::Int32, Ty::UInt32), (64, Ty::Int64, Ty::UInt64)];

/// True while the user has not renamed or reordered the types.
pub fn grouped(items: &[InspItem]) -> bool {
    items.iter().all(|i| i.name.is_empty()) && items.iter().map(|i| i.ty).eq(Ty::ALL)
}

/// The shown types in the order they appear on screen (for the arrow keys).
pub fn visual_order(items: &[InspItem]) -> Vec<Ty> {
    let shown = |t: &Ty| items.iter().any(|i| i.ty == *t && i.show);
    if !grouped(items) {
        return items.iter().filter(|i| i.show).map(|i| i.ty).collect();
    }
    let ints = INTS.iter().flat_map(|&(_, s, u)| [s, u]);
    ints.chain(TEXT).chain(FLOAT).chain(TIME).chain(CODE).chain(OTHER).filter(shown).collect()
}

/// Short label inside a section whose heading already says what kind of value it is.
pub fn short_label(ty: Ty) -> &'static str {
    match ty {
        Ty::Binary => t!("2진수", "Binary"),
        Ty::AnsiChar => "ANSI",
        Ty::WideChar => "UTF-16",
        Ty::Utf8 => "UTF-8",
        Ty::Single => t!("32비트", "32-bit"),
        Ty::Double => t!("64비트", "64-bit"),
        Ty::Dis16 => "x86-16",
        Ty::Dis32 => "x86-32",
        Ty::Dis64 => "x86-64",
        _ => ty.name(),
    }
}

/// What the user did with a value.
pub enum Act {
    Select,
    Edit,
    Commit(String),
    Cancel,
}

pub struct Cell<'a> {
    pub id: egui::Id,
    pub val: &'a Result<String, String>,
    pub selected: bool,
    pub can_edit: bool,
    pub editing: Option<&'a mut String>,
    /// Shown above the value in the tooltip
    pub title: &'a str,
}

fn mono() -> FontId {
    FontId::monospace(12.5)
}

/// Width a value takes in one line.
pub fn value_width(ui: &Ui, val: &Result<String, String>) -> f32 {
    match val {
        Ok(v) => ui.painter().layout_no_wrap(v.clone(), mono(), Color32::WHITE).size().x,
        Err(_) => 8.0,
    }
}

/// A right-aligned value: click selects, double-click edits, right-click copies.
pub fn cell(ui: &mut Ui, rect: Rect, c: Cell) -> Option<Act> {
    let t = *crate::theme::tokens(ui.visuals().dark_mode);
    if let Some(buf) = c.editing {
        let r = ui.put(rect, egui::TextEdit::singleline(buf).font(mono()));
        if !r.has_focus() && !r.lost_focus() {
            r.request_focus();
        }
        return r.lost_focus().then(|| if ui.input(|i| i.key_pressed(egui::Key::Enter)) { Act::Commit(buf.clone()) } else { Act::Cancel });
    }
    let r = ui.interact(rect, c.id, Sense::click());
    if c.selected || r.hovered() {
        ui.painter().rect_filled(rect.expand2(Vec2::new(4.0, 0.0)), 4.0, if c.selected { t.accent_bg } else { t.control });
    }
    let (text, col) = match c.val {
        Ok(v) => (v.as_str(), t.text),
        Err(_) => ("–", t.text_weak),
    };
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), mono(), col);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let g = ui.painter().layout_job(job);
    let pos = egui::pos2(rect.right() - g.size().x, rect.center().y - g.size().y / 2.0);
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(pos, g, col);
    r.context_menu(|ui| {
        if let Ok(v) = c.val {
            if ui.button(t!("값 복사", "Copy value")).clicked() {
                ui.ctx().copy_text(v.clone());
                ui.close();
            }
        }
    });
    let act = if r.double_clicked() && c.can_edit { Some(Act::Edit) } else { r.clicked().then_some(Act::Select) };
    r.on_hover_ui(|ui| {
        ui.label(RichText::new(c.title).strong());
        match c.val {
            Ok(v) => ui.label(RichText::new(v).monospace()),
            Err(e) => ui.label(e),
        };
        ui.weak(if c.can_edit { t!("두 번 클릭해서 편집", "Double-click to edit") } else { t!("읽기 전용", "Read-only") });
    });
    act
}

/// Label on the left, value on the right; a long value gets a line of its own.
pub fn row(ui: &mut Ui, label: &str, c: Cell) -> Option<Act> {
    let col = ui.visuals().weak_text_color();
    let w = ui.available_width();
    let g = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), col);
    let two = c.editing.is_none() && g.size().x + 14.0 + value_width(ui, c.val) > w;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, if two { ROW_H * 2.0 - 4.0 } else { ROW_H }), Sense::hover());
    let label_w = g.size().x;
    ui.painter().galley(egui::pos2(rect.left(), rect.top() + (ROW_H - g.size().y) / 2.0), g, col);
    let left = if two { rect.left() } else { rect.left() + label_w + 14.0 };
    let v = Rect::from_min_max(egui::pos2(left, rect.bottom() - ROW_H), rect.max);
    cell(ui, v, c)
}

/// The left edges of the signed and the unsigned column: (label end, middle).
pub fn int_columns(rect: Rect) -> (f32, f32) {
    let l = rect.left() + 56.0;
    (l, l + (rect.right() - l) / 2.0)
}

/// Heading of the integer table.
pub fn int_head(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
    let (weak, text) = (ui.visuals().weak_text_color(), ui.visuals().text_color());
    let p = ui.painter();
    let (_, mid) = int_columns(rect);
    p.text(rect.left_center(), egui::Align2::LEFT_CENTER, t!("정수", "Integer"), FontId::proportional(13.0), text);
    p.text(egui::pos2(mid, rect.center().y), egui::Align2::RIGHT_CENTER, t!("부호 있음", "Signed"), FontId::proportional(12.0), weak);
    p.text(rect.right_center(), egui::Align2::RIGHT_CENTER, t!("부호 없음", "Unsigned"), FontId::proportional(12.0), weak);
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).size(13.0).strong());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::default_insp_items;

    #[test]
    fn every_type_has_a_place() {
        let v = visual_order(&default_insp_items());
        assert_eq!(v.len(), Ty::ALL.len());
        for t in Ty::ALL {
            assert_eq!(v.iter().filter(|x| **x == t).count(), 1, "{t:?}");
        }
    }

    #[test]
    fn custom_list_keeps_the_users_order() {
        let mut items = default_insp_items();
        items[3].show = false;
        assert!(grouped(&items));
        assert_eq!(visual_order(&items).len(), Ty::ALL.len() - 1);
        items.swap(0, 5);
        assert!(!grouped(&items));
        assert_eq!(visual_order(&items)[0], items[0].ty);
    }
}
