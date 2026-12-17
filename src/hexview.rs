//! 헥스 편집 화면: 오프셋 · 16진 · 텍스트 3단 표시와 마우스·키보드 입력.

use crate::document::{Column, Document};
use crate::encoding::{CharTable, Encoding};
use crate::options::Palette;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    HexAndText,
    Hex,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffsetBase {
    Hex,
    Dec,
    Oct,
}

impl OffsetBase {
    pub fn format(self, v: u64, width: usize) -> String {
        match self {
            OffsetBase::Hex => format!("{v:0width$X}"),
            OffsetBase::Dec => format!("{v:0width$}"),
            OffsetBase::Oct => format!("{v:0width$o}"),
        }
    }
    pub fn suffix(self) -> &'static str {
        match self {
            OffsetBase::Hex => "h",
            OffsetBase::Dec => "d",
            OffsetBase::Oct => "o",
        }
    }
    pub fn radix(self) -> u32 {
        match self {
            OffsetBase::Hex => 16,
            OffsetBase::Dec => 10,
            OffsetBase::Oct => 8,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ViewSettings {
    pub bytes_per_row: usize,
    pub fit_to_window: bool,
    pub group: usize,
    pub offset_base: OffsetBase,
    pub mode: DisplayMode,
    pub encoding: Encoding,
    pub upper_hex: bool,
    pub font_size: f32,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            bytes_per_row: 16,
            fit_to_window: false,
            group: 1,
            offset_base: OffsetBase::Hex,
            mode: DisplayMode::HexAndText,
            encoding: Encoding::Ansi,
            upper_hex: true,
            font_size: 14.0,
        }
    }
}

/// 화면이 앱에 요청하는 동작(클립보드 등 앱이 처리할 것).
#[derive(Clone, Debug, PartialEq)]
pub enum ViewAction {
    Copy,
    Cut,
    Paste(String),
    ContextMenu(MenuCmd),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCmd {
    Cut,
    Copy,
    PasteInsert,
    PasteOverwrite,
    Delete,
    SelectAll,
    SelectBlock,
    FillSelection,
    InsertBytes,
    CopyOffset,
}

struct Colors {
    bg: Color32,
    text: Color32,
    alt: Color32,
    offset: Color32,
    offset_bg: Color32,
    modified: Color32,
    mod_bg: Color32,
    sel_bg: Color32,
    sel_text: Color32,
    header: Color32,
    caret: Color32,
    mod_bold: bool,
    mod_italic: bool,
    mod_underline: bool,
}

fn colors(p: &Palette) -> Colors {
    Colors {
        bg: p.data_bg,
        text: p.data_fg,
        alt: p.odd_fg,
        offset: p.offset_fg,
        offset_bg: p.offset_bg,
        modified: p.mod_fg,
        mod_bg: p.mod_bg,
        sel_bg: p.sel_bg,
        sel_text: p.sel_fg,
        header: p.offset_fg,
        caret: p.data_fg,
        mod_bold: p.mod_bold,
        mod_italic: p.mod_italic,
        mod_underline: p.mod_underline,
    }
}

/// Text of a modified byte, drawn with the configured style (bold is drawn twice, 1 px apart).
fn styled_text(painter: &egui::Painter, pos: Pos2, s: String, font: &FontId, fg: Color32, c: &Colors, w: f32, rh: f32) {
    let galley = if c.mod_italic {
        let fmt = egui::TextFormat { font_id: font.clone(), color: fg, italics: true, ..Default::default() };
        painter.layout_job(egui::text::LayoutJob::single_section(s, fmt))
    } else {
        painter.layout_no_wrap(s, font.clone(), fg)
    };
    if c.mod_bold {
        painter.galley(pos + Vec2::new(1.0, 0.0), galley.clone(), fg);
    }
    painter.galley(pos, galley, fg);
    if c.mod_underline {
        painter.hline(pos.x..=pos.x + w, pos.y + rh - 2.0, Stroke::new(1.0, fg));
    }
}
/// 한 프레임의 배치 정보.
struct Layout {
    /// x of the offset column (already shifted by the horizontal scroll)
    left: f32,
    cw: f32,
    rh: f32,
    bpr: usize,
    group: usize,
    off_digits: usize,
    data_top: f32,
    hex_x: Option<f32>,
    text_x: Option<f32>,
    rows_visible: u64,
    total_rows: u64,
    map: RowMap,
}

/// 접힌 구간을 반영한 화면 행 ↔ 데이터 행 변환.
#[derive(Default)]
pub struct RowMap {
    /// (첫 데이터 행, 끝 데이터 행(제외), 이 접힘 앞까지 줄어든 행 수, 원래 바이트 범위)
    folds: Vec<(u64, u64, u64, (u64, u64))>,
}

pub enum VisRow {
    Data(u64),
    Fold(usize),
}

impl RowMap {
    pub fn new(folds: &[(u64, u64)], bpr: u64) -> Self {
        let mut v = Vec::new();
        let mut saved = 0u64;
        for &(s, e) in folds {
            let (r0, r1) = (s.div_ceil(bpr), e / bpr);
            if r1 > r0 + 1 {
                v.push((r0, r1, saved, (s, e)));
                saved += r1 - r0 - 1;
            }
        }
        Self { folds: v }
    }
    fn saved(&self) -> u64 {
        self.folds.last().map(|f| f.2 + f.1 - f.0 - 1).unwrap_or(0)
    }
    pub fn total(&self, data_rows: u64) -> u64 {
        data_rows - self.saved()
    }
    /// 데이터 행 → 화면 행 (접힌 행은 접힘 줄로)
    pub fn vis(&self, row: u64) -> u64 {
        let i = self.folds.partition_point(|f| f.0 <= row);
        if i == 0 {
            return row;
        }
        let f = &self.folds[i - 1];
        if row < f.1 { f.0 - f.2 } else { row - f.2 - (f.1 - f.0 - 1) }
    }
    pub fn log(&self, v: u64) -> VisRow {
        // 화면 행 기준 접힘 시작: f.0 - f.2
        let i = self.folds.partition_point(|f| f.0 - f.2 <= v);
        if i == 0 {
            return VisRow::Data(v);
        }
        let f = &self.folds[i - 1];
        let fv = f.0 - f.2;
        if v == fv { VisRow::Fold(i - 1) } else { VisRow::Data(v - fv - 1 + f.1) }
    }
    /// 데이터 행이 접힌 곳 안이면 그 접힘 번호
    pub fn fold_at(&self, row: u64) -> Option<usize> {
        let i = self.folds.partition_point(|f| f.0 <= row);
        (i > 0 && row < self.folds[i - 1].1).then(|| i - 1)
    }
    pub fn range(&self, i: usize) -> (u64, u64) {
        self.folds[i].3
    }
    pub fn rows(&self, i: usize) -> (u64, u64) {
        (self.folds[i].0, self.folds[i].1)
    }
}

impl Layout {
    fn hex_byte_x(&self, i: usize) -> f32 {
        self.hex_x.unwrap() + (2 * i + i / self.group) as f32 * self.cw
    }
    fn text_byte_x(&self, i: usize) -> f32 {
        self.text_x.unwrap() + i as f32 * self.cw
    }
    fn hex_width_chars(bpr: usize, group: usize) -> usize {
        2 * bpr + bpr.div_ceil(group) - 1
    }
}

fn offset_digits(base: OffsetBase, len: u64) -> usize {
    let mut d = 0;
    let mut v = len.max(1);
    let r = base.radix() as u64;
    while v > 0 {
        d += 1;
        v /= r;
    }
    d.max(8)
}

/// 창 너비에 맞는 행당 바이트 수 (그룹 크기의 배수).
fn fit_bpr(width: f32, cw: f32, off_chars: usize, group: usize, mode: DisplayMode) -> usize {
    let mut best = group;
    let mut n = group;
    while n <= 1024 {
        let mut chars = off_chars + 2;
        if mode != DisplayMode::Text {
            chars += Layout::hex_width_chars(n, group) + 2;
        }
        if mode != DisplayMode::Hex {
            chars += n + 1;
        }
        if chars as f32 * cw + 16.0 > width {
            break;
        }
        best = n;
        n += group;
    }
    best
}

pub fn show(ui: &mut Ui, doc: &mut Document, view: &ViewSettings, pal: &Palette, table: &CharTable, focused: bool) -> Vec<ViewAction> {
    let mut actions = Vec::new();
    let c = colors(pal);
    let font = FontId::monospace(view.font_size);
    let cw = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let rh = (view.font_size * 1.35).round();

    let full = ui.available_rect_before_wrap();
    let sb_w = 16.0;
    let mut area = Rect::from_min_max(full.min, Pos2::new(full.max.x - sb_w, full.max.y));
    let mut sb_rect = Rect::from_min_max(Pos2::new(full.max.x - sb_w, full.min.y), full.max);

    let len = doc.len();
    let off_digits = offset_digits(view.offset_base, len);
    let group = view.group.max(1);
    let bpr = if view.fit_to_window {
        fit_bpr(area.width(), cw, off_digits, group, view.mode)
    } else {
        view.bytes_per_row.max(1)
    };

    // 내용 폭이 창보다 넓으면 가로 스크롤 (아래에 가로 스크롤바)
    let content_w = {
        let mut chars = off_digits + 2;
        if view.mode != DisplayMode::Text {
            chars += Layout::hex_width_chars(bpr, group) + 2;
        }
        if view.mode != DisplayMode::Hex {
            chars += bpr + 1;
        }
        chars as f32 * cw + 12.0
    };
    let hsb_h = 14.0;
    let max_scroll_x = (content_w - area.width()).max(0.0);
    let hsb_rect = (max_scroll_x > 0.0).then(|| {
        area.max.y -= hsb_h;
        sb_rect.max.y -= hsb_h;
        Rect::from_min_max(Pos2::new(area.min.x, area.max.y), Pos2::new(area.max.x, area.max.y + hsb_h))
    });
    doc.scroll_x = doc.scroll_x.clamp(0.0, max_scroll_x);

    let left = area.min.x + 6.0 - doc.scroll_x;
    let mut x = left + (off_digits + 2) as f32 * cw;
    let hex_x = if view.mode != DisplayMode::Text {
        let hx = x;
        x += (Layout::hex_width_chars(bpr, group) + 2) as f32 * cw;
        Some(hx)
    } else {
        None
    };
    let text_x = if view.mode != DisplayMode::Hex { Some(x) } else { None };

    let data_top = area.min.y + rh + 4.0;
    let rows_visible = (((area.max.y - data_top) / rh).floor().max(1.0)) as u64;
    doc.prune_undefined_folds();
    let map = RowMap::new(&doc.folds, bpr as u64);
    let total_rows = map.total(len / bpr as u64 + 1);
    let lay = Layout { left, cw, rh, bpr, group, off_digits, data_top, hex_x, text_x, rows_visible, total_rows, map };

    let response = ui.allocate_rect(area, Sense::click_and_drag());
    let max_top = total_rows.saturating_sub(rows_visible);

    // ── 마우스 휠
    if response.hovered() {
        // 가로 휠·터치패드 가로 이동·Shift+휠(egui가 가로로 바꿔 준다)
        let dx = ui.input(|i| i.smooth_scroll_delta.x);
        if dx != 0.0 {
            doc.scroll_x = (doc.scroll_x - dx).clamp(0.0, max_scroll_x);
        }
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy != 0.0 {
            doc.scroll_accum -= dy / rh;
            let whole = doc.scroll_accum.trunc();
            doc.scroll_accum -= whole;
            doc.top_row = (doc.top_row as i128 + whole as i128).clamp(0, max_top as i128) as u64;
        }
    }

    // ── 마우스 선택
    if let Some(pos) = response.interact_pointer_pos() {
        let shift = ui.input(|i| i.modifiers.shift);
        let fold_hit = (pos.y >= data_top).then(|| lay.map.log(doc.top_row + ((pos.y - data_top) / rh) as u64)).and_then(|v| if let VisRow::Fold(i) = v { Some(i) } else { None });
        if let Some(i) = fold_hit.filter(|_| response.clicked()) {
            let r = lay.map.range(i);
            doc.folds.retain(|f| *f != r);
        } else if response.drag_started() || response.clicked() || (response.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed())) {
            if let Some((off, col, nib)) = hit_test(&lay, doc.top_row, pos, len) {
                if shift {
                    doc.set_caret(off, true);
                } else {
                    doc.anchor = None;
                    doc.caret = off;
                    doc.nibble = nib;
                }
                doc.column = col;
                ui.memory_mut(|m| m.data.insert_temp(egui::Id::unique("drag_origin"), off));
            }
        } else if response.dragged() {
            let origin: Option<u64> = ui.memory(|m| m.data.get_temp(egui::Id::unique("drag_origin")));
            if let (Some(origin), Some((off, _, _))) = (origin, hit_test(&lay, doc.top_row, pos, len)) {
                if off >= origin {
                    doc.anchor = Some(origin);
                    doc.caret = (off + 1).min(len);
                } else {
                    doc.anchor = Some((origin + 1).min(len));
                    doc.caret = off;
                }
                doc.nibble = 0;
            }
            // 화면 밖으로 끌면 자동 스크롤
            if pos.y < data_top && doc.top_row > 0 {
                doc.top_row -= 1;
            } else if pos.y > area.max.y && doc.top_row < max_top {
                doc.top_row += 1;
            }
        }
    }

    // ── 우클릭 메뉴
    response.context_menu(|ui| {
        let has_sel = doc.selection().is_some();
        let ro = doc.readonly;
        let mut item = |ui: &mut Ui, enabled: bool, label: &str, sc: &str, cmd: MenuCmd| {
            if ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(sc)).clicked() {
                actions.push(ViewAction::ContextMenu(cmd));
                ui.close();
            }
        };
        item(ui, has_sel && !ro, t!("잘라내기", "Cut"), "Ctrl+X", MenuCmd::Cut);
        item(ui, has_sel, t!("복사", "Copy"), "Ctrl+C", MenuCmd::Copy);
        item(ui, !ro, t!("붙여넣기 삽입", "Paste insert"), "Ctrl+V", MenuCmd::PasteInsert);
        item(ui, !ro, t!("붙여넣기 덮어쓰기", "Paste overwrite"), "Ctrl+B", MenuCmd::PasteOverwrite);
        item(ui, !ro, t!("삭제", "Delete"), "Del", MenuCmd::Delete);
        ui.separator();
        item(ui, true, t!("전체 선택", "Select all"), "Ctrl+A", MenuCmd::SelectAll);
        item(ui, true, t!("블록 선택...", "Select block..."), "Ctrl+E", MenuCmd::SelectBlock);
        ui.separator();
        item(ui, !ro, t!("바이트 삽입...", "Insert bytes..."), "", MenuCmd::InsertBytes);
        item(ui, has_sel && !ro, t!("선택 영역 채우기...", "Fill selection..."), "", MenuCmd::FillSelection);
        item(ui, true, t!("현재 오프셋 복사", "Copy offset"), "", MenuCmd::CopyOffset);
    });

    // ── 키보드
    // 대화상자가 없고 텍스트 입력란이 포커스를 갖고 있지 않으면 키보드는 헥스 화면이 받는다.
    // Tab·화살표가 egui의 위젯 간 포커스 이동에 쓰이지 않도록 잠근다.
    if focused && !ui.ctx().text_edit_focused() {
        response.request_focus();
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false },
            )
        });
        handle_keys(ui, doc, &lay, table, view.encoding, &mut actions);
    }

    // 캐럿이 보이도록 스크롤
    if doc.want_caret_visible {
        // 접힌 곳 안으로 이동하면 펼친다
        if let Some(i) = lay.map.fold_at(doc.caret / bpr as u64) {
            let r = lay.map.range(i);
            doc.folds.retain(|f| *f != r);
            doc.want_caret_visible = true;
            return actions;
        }
        let row = lay.map.vis(doc.caret / bpr as u64);
        if std::mem::take(&mut doc.caret_to_top) {
            doc.top_row = row;
        } else if row < doc.top_row {
            doc.top_row = row;
        } else if row >= doc.top_row + rows_visible {
            doc.top_row = row + 1 - rows_visible;
        }
        // 가로: 캐럿이 있는 칸이 보이도록
        if max_scroll_x > 0.0 {
            let i = (doc.caret % bpr as u64) as usize;
            let (x0, w) = match (doc.column, lay.hex_x, lay.text_x) {
                (Column::Text, _, Some(_)) | (Column::Hex, None, Some(_)) => (lay.text_byte_x(i), cw),
                _ => (lay.hex_byte_x(i), 2.0 * cw),
            };
            let (x0, x1) = (x0 + doc.scroll_x - area.min.x, x0 + w + doc.scroll_x - area.min.x);
            if x0 < doc.scroll_x {
                doc.scroll_x = (x0 - cw).max(0.0);
            } else if x1 > doc.scroll_x + area.width() {
                doc.scroll_x = (x1 + cw - area.width()).min(max_scroll_x);
            }
        }
        doc.want_caret_visible = false;
    }
    doc.top_row = doc.top_row.min(max_top);

    // ── 스크롤바
    scrollbar(ui, sb_rect, doc, total_rows, rows_visible);
    if let Some(r) = hsb_rect {
        hscrollbar(ui, r, doc, max_scroll_x, area.width());
    }

    // ── 그리기
    paint(ui, area, doc, view, table, &lay, &c, &font, focused);
    actions
}

fn hit_test(lay: &Layout, top_row: u64, pos: Pos2, len: u64) -> Option<(u64, Column, u8)> {
    let v = if pos.y < lay.data_top {
        top_row.saturating_sub(1)
    } else {
        top_row + ((pos.y - lay.data_top) / lay.rh) as u64
    };
    let row = match lay.map.log(v) {
        VisRow::Data(r) => r,
        VisRow::Fold(i) => lay.map.rows(i).0,
    };
    let row_start = row * lay.bpr as u64;
    if let Some(tx) = lay.text_x {
        if pos.x >= tx - lay.cw {
            let i = (((pos.x - tx) / lay.cw).floor().max(0.0) as usize).min(lay.bpr - 1);
            return Some(((row_start + i as u64).min(len), Column::Text, 0));
        }
    }
    if let Some(hx) = lay.hex_x {
        let c = ((pos.x - hx) / lay.cw).floor().max(0.0) as usize;
        let gw = 2 * lay.group + 1;
        let g = c / gw;
        let r = c % gw;
        let (i, nib) = if r >= 2 * lay.group {
            (g * lay.group + lay.group - 1, 1)
        } else {
            (g * lay.group + r / 2, (r % 2) as u8)
        };
        let (i, nib) = if i >= lay.bpr { (lay.bpr - 1, 1) } else { (i, nib) };
        let off = row_start + i as u64;
        return Some(if off >= len { (len, Column::Hex, 0) } else { (off, Column::Hex, nib) });
    }
    None
}

fn handle_keys(ui: &mut Ui, doc: &mut Document, lay: &Layout, table: &CharTable, enc: Encoding, actions: &mut Vec<ViewAction>) {
    let events = ui.input(|i| i.events.clone());
    let bpr = lay.bpr as u64;
    let page = lay.rows_visible.max(1) * bpr;
    for ev in events {
        match ev {
            egui::Event::Copy => actions.push(ViewAction::Copy),
            egui::Event::Cut => actions.push(ViewAction::Cut),
            egui::Event::Paste(s) => actions.push(ViewAction::Paste(s)),
            egui::Event::Text(s) => {
                for ch in s.chars() {
                    match doc.column {
                        Column::Hex => {
                            if let Some(d) = ch.to_digit(16) {
                                doc.type_hex(d as u8);
                            }
                        }
                        Column::Text => {
                            let b = table.encode(ch).or_else(|| {
                                (enc != Encoding::Ebcdic && (ch as u32) < 0x80).then_some(ch as u8)
                            });
                            if let Some(b) = b {
                                doc.type_byte(b);
                            }
                        }
                    }
                }
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => {
                use egui::Key;
                let ext = modifiers.shift;
                let ctrl = modifiers.command;
                if modifiers.alt {
                    continue;
                }
                let caret = doc.caret;
                let len = doc.len();
                match key {
                    Key::ArrowLeft if !ctrl => doc.set_caret(caret.saturating_sub(1), ext),
                    Key::ArrowRight if !ctrl => doc.set_caret(caret + 1, ext),
                    Key::ArrowUp if !ctrl => {
                        if caret >= bpr {
                            let mut t = caret - bpr;
                            if let Some(i) = lay.map.fold_at(t / bpr) {
                                let r0 = lay.map.rows(i).0;
                                t = if r0 > 0 { (r0 - 1) * bpr + caret % bpr } else { t };
                            }
                            doc.set_caret(t, ext)
                        }
                    }
                    Key::ArrowDown if !ctrl => {
                        if caret + bpr <= len {
                            let mut t = caret + bpr;
                            if let Some(i) = lay.map.fold_at(t / bpr) {
                                t = (lay.map.rows(i).1 * bpr + caret % bpr).min(len);
                            }
                            doc.set_caret(t, ext)
                        } else {
                            doc.set_caret(len, ext)
                        }
                    }
                    Key::PageUp => {
                        doc.top_row = doc.top_row.saturating_sub(lay.rows_visible);
                        doc.set_caret(caret.saturating_sub(page), ext)
                    }
                    Key::PageDown => {
                        doc.top_row += lay.rows_visible;
                        doc.set_caret((caret + page).min(len), ext)
                    }
                    Key::Home if ctrl => doc.set_caret(0, ext),
                    Key::End if ctrl => doc.set_caret(len, ext),
                    Key::Home => doc.set_caret(caret - caret % bpr, ext),
                    Key::End => doc.set_caret((caret - caret % bpr + bpr - 1).min(len), ext),
                    Key::Tab if !ctrl => {
                        if lay.hex_x.is_some() && lay.text_x.is_some() {
                            doc.column = if doc.column == Column::Hex { Column::Text } else { Column::Hex };
                            doc.nibble = 0;
                        }
                    }
                    Key::Insert if !ctrl && !ext => doc.insert_mode = !doc.insert_mode,
                    Key::Delete if !ctrl && !ext => doc.delete_forward(),
                    Key::Backspace if !ctrl => doc.delete_backward(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    // 표시 모드에 없는 열에 캐럿이 있으면 옮긴다.
    if lay.hex_x.is_none() {
        doc.column = Column::Text;
    } else if lay.text_x.is_none() {
        doc.column = Column::Hex;
    }
}

fn scrollbar(ui: &mut Ui, rect: Rect, doc: &mut Document, total_rows: u64, rows_visible: u64) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, ui.visuals().extreme_bg_color);
    let max_top = total_rows.saturating_sub(rows_visible);
    if max_top == 0 {
        return;
    }
    let track = rect.shrink(2.0);
    let frac_vis = (rows_visible as f64 / total_rows as f64).min(1.0);
    let thumb_h = ((track.height() as f64 * frac_vis) as f32).max(24.0).min(track.height());
    let free = track.height() - thumb_h;
    let pos_frac = doc.top_row as f64 / max_top as f64;
    let thumb_y = track.min.y + (free as f64 * pos_frac) as f32;
    let thumb = Rect::from_min_size(Pos2::new(track.min.x, thumb_y), Vec2::new(track.width(), thumb_h));

    let id = ui.scope_id().with("hex_scrollbar");
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let grab_id = id.with("grab");
    if resp.drag_started() {
        if let Some(p) = resp.interact_pointer_pos() {
            let grab = if thumb.contains(p) { p.y - thumb.min.y } else { thumb_h / 2.0 };
            ui.memory_mut(|m| m.data.insert_temp(grab_id, grab));
        }
    }
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let grab: f32 = ui.memory(|m| m.data.get_temp(grab_id)).unwrap_or(thumb_h / 2.0);
            let y = (p.y - grab - track.min.y).clamp(0.0, free.max(1.0));
            let f = y as f64 / free.max(1.0) as f64;
            doc.top_row = ((f * max_top as f64).round() as u64).min(max_top);
        }
    }
    let col = if resp.dragged() || resp.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        ui.visuals().widgets.inactive.bg_fill
    };
    painter.rect_filled(thumb, CornerRadius::same(4), col);
}

/// 가로 스크롤바 (내용이 창보다 넓을 때만).
fn hscrollbar(ui: &mut Ui, rect: Rect, doc: &mut Document, max_scroll: f32, view_w: f32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, ui.visuals().extreme_bg_color);
    let track = rect.shrink(2.0);
    let total = view_w + max_scroll;
    let thumb_w = (track.width() * view_w / total).max(24.0).min(track.width());
    let free = (track.width() - thumb_w).max(1.0);
    let thumb_x = track.min.x + free * (doc.scroll_x / max_scroll);
    let thumb = Rect::from_min_size(Pos2::new(thumb_x, track.min.y), Vec2::new(thumb_w, track.height()));
    let id = ui.scope_id().with("hex_hscrollbar");
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let grab_id = id.with("grab");
    if resp.drag_started() {
        if let Some(p) = resp.interact_pointer_pos() {
            let grab = if thumb.contains(p) { p.x - thumb.min.x } else { thumb_w / 2.0 };
            ui.memory_mut(|m| m.data.insert_temp(grab_id, grab));
        }
    }
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let grab: f32 = ui.memory(|m| m.data.get_temp(grab_id)).unwrap_or(thumb_w / 2.0);
            let x = (p.x - grab - track.min.x).clamp(0.0, free);
            doc.scroll_x = x / free * max_scroll;
        }
    }
    let col = if resp.dragged() || resp.hovered() { ui.visuals().widgets.hovered.bg_fill } else { ui.visuals().widgets.inactive.bg_fill };
    painter.rect_filled(thumb, CornerRadius::same(4), col);
}

#[allow(clippy::too_many_arguments)]
fn paint(ui: &mut Ui, area: Rect, doc: &mut Document, view: &ViewSettings, table: &CharTable, lay: &Layout, c: &Colors, font: &FontId, focused: bool) {
    let painter = ui.painter_at(area);
    painter.rect_filled(area, CornerRadius::ZERO, c.bg);
    let left = lay.left;
    let cw = lay.cw;
    let bpr = lay.bpr;
    if c.offset_bg != c.bg {
        let off_right = left + (lay.off_digits + 1) as f32 * cw;
        painter.rect_filled(Rect::from_min_max(area.min, Pos2::new(off_right, area.max.y)), CornerRadius::ZERO, c.offset_bg);
        painter.rect_filled(Rect::from_min_max(area.min, Pos2::new(area.max.x, area.min.y + lay.rh + 2.0)), CornerRadius::ZERO, c.offset_bg);
    }

    // 머리글
    let hy = area.min.y + 2.0;
    painter.text(Pos2::new(left, hy), egui::Align2::LEFT_TOP, format!("Offset({})", view.offset_base.suffix()), font.clone(), c.header);
    if lay.hex_x.is_some() {
        for i in 0..bpr {
            let label = match view.offset_base {
                OffsetBase::Hex => {
                    if view.upper_hex { format!("{:02X}", i % 256) } else { format!("{:02x}", i % 256) }
                }
                OffsetBase::Dec => format!("{:02}", i % 100),
                OffsetBase::Oct => format!("{:02o}", i % 64),
            };
            painter.text(Pos2::new(lay.hex_byte_x(i), hy), egui::Align2::LEFT_TOP, label, font.clone(), c.header);
        }
    }
    if lay.text_x.is_some() {
        painter.text(Pos2::new(lay.text_byte_x(0), hy), egui::Align2::LEFT_TOP, "Decoded text", font.clone(), c.header);
    }
    painter.hline(area.x_range(), area.min.y + lay.rh + 2.0, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));

    // 데이터
    let mut data = vec![0u8; bpr];
    let mut modified = vec![false; bpr];
    let mut undef = vec![false; bpr];
    let mut unread = vec![false; bpr];
    let undef_bg = if ui.visuals().dark_mode { Color32::from_gray(48) } else { Color32::from_gray(225) };
    let sel = doc.selection();
    let len = doc.len();

    for r in 0..=lay.rows_visible {
        let vrow = doc.top_row + r;
        if vrow >= lay.total_rows {
            break;
        }
        let y = lay.data_top + r as f32 * lay.rh;
        if y > area.max.y {
            break;
        }
        let row = match lay.map.log(vrow) {
            VisRow::Data(x) => x,
            VisRow::Fold(fi) => {
                let (s, e) = lay.map.range(fi);
                let band = Rect::from_min_max(Pos2::new(area.min.x, y + 1.0), Pos2::new(area.max.x, y + lay.rh - 1.0));
                painter.rect_filled(band, CornerRadius::ZERO, undef_bg);
                let label = tf!(
                    "▸ {} - {} 접힘 ({} 바이트)  클릭하면 펼칩니다", "▸ {} - {} folded ({} bytes)  click to expand",
                    view.offset_base.format(s, lay.off_digits),
                    view.offset_base.format(e - 1, lay.off_digits),
                    e - s
                );
                painter.text(Pos2::new(left, y), egui::Align2::LEFT_TOP, label, font.clone(), c.header);
                continue;
            }
        };
        let row_off = row * bpr as u64;
        let got = doc.buf.read(row_off, &mut data).unwrap_or(0);
        doc.buf.modified_mask(row_off, &mut modified);
        doc.buf.undefined_mask(row_off, &mut undef);
        unread.fill(false);
        doc.buf.unreadable_mask(row_off, &mut unread);
        painter.text(Pos2::new(left, y), egui::Align2::LEFT_TOP, view.offset_base.format(row_off, lay.off_digits), font.clone(), c.offset);
        for i in 0..bpr {
            let idx = i;
            let off = row_off + i as u64;
            if off >= len || idx >= got {
                break;
            }
            let b = data[idx];
            let selected = sel.is_some_and(|(s, e)| off >= s && off < e);
            let fg = if selected {
                c.sel_text
            } else if modified[idx] {
                c.modified
            } else if (i / lay.group) % 2 == 1 {
                c.alt
            } else {
                c.text
            };
            if lay.hex_x.is_some() && undef[idx] && !selected {
                // 정의되지 않은 바이트: 값 없이 회색 칸
                let x = lay.hex_byte_x(i);
                painter.rect_filled(Rect::from_min_size(Pos2::new(x, y + 1.0), Vec2::new(2.0 * cw, lay.rh - 2.0)), CornerRadius::ZERO, undef_bg);
            }
            if lay.text_x.is_some() && undef[idx] && !selected {
                painter.rect_filled(Rect::from_min_size(Pos2::new(lay.text_byte_x(i), y + 1.0), Vec2::new(cw, lay.rh - 2.0)), CornerRadius::ZERO, undef_bg);
            }
            if let Some(_) = lay.hex_x {
                let x = lay.hex_byte_x(i);
                if selected {
                    // 다음 바이트도 선택되어 있고 그룹 경계면 사이 공백까지 칠한다.
                    let next_sel = i + 1 < bpr && sel.is_some_and(|(_, e)| off + 1 < e);
                    let gap = if next_sel && (i + 1) % lay.group == 0 { cw } else { 0.0 };
                    painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(2.0 * cw + gap, lay.rh)), CornerRadius::ZERO, c.sel_bg);
                }
                let s = if unread[idx] { "??".to_string() } else if view.upper_hex { format!("{b:02X}") } else { format!("{b:02x}") };
                if !undef[idx] {
                    if modified[idx] && !selected {
                        if c.mod_bg != Color32::TRANSPARENT {
                            painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(2.0 * cw, lay.rh)), CornerRadius::ZERO, c.mod_bg);
                        }
                        styled_text(&painter, Pos2::new(x, y), s, font, fg, c, 2.0 * cw, lay.rh);
                    } else {
                        painter.text(Pos2::new(x, y), egui::Align2::LEFT_TOP, s, font.clone(), fg);
                    }
                }
            }
            if lay.text_x.is_some() {
                let x = lay.text_byte_x(i);
                if selected {
                    painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(cw, lay.rh)), CornerRadius::ZERO, c.sel_bg);
                }
                let fg = if selected { c.sel_text } else if modified[idx] { c.modified } else { c.text };
                if !undef[idx] {
                    let ch = if unread[idx] { '?' } else { table.display(b) };
                    if modified[idx] && !selected {
                        if c.mod_bg != Color32::TRANSPARENT {
                            painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(cw, lay.rh)), CornerRadius::ZERO, c.mod_bg);
                        }
                        styled_text(&painter, Pos2::new(x, y), ch.to_string(), font, fg, c, cw, lay.rh);
                    } else {
                        painter.text(Pos2::new(x, y), egui::Align2::LEFT_TOP, ch.to_string(), font.clone(), fg);
                    }
                }
            }
        }
    }

    // 캐럿과 고스트 캐럿
    let caret_row = lay.map.vis(doc.caret / bpr as u64);
    if caret_row >= doc.top_row && caret_row < doc.top_row + lay.rows_visible + 1 {
        let y = lay.data_top + (caret_row - doc.top_row) as f32 * lay.rh;
        let i = (doc.caret % bpr as u64) as usize;
        let blink_on = !focused || (ui.input(|inp| inp.time) * 2.0) as i64 % 2 == 0;
        let caret_stroke = Stroke::new(1.0, c.caret);
        if let Some(_) = lay.hex_x {
            let x = lay.hex_byte_x(i);
            if doc.column == Column::Hex {
                let nx = x + doc.nibble as f32 * cw;
                if blink_on {
                    if doc.insert_mode {
                        painter.rect_filled(Rect::from_min_size(Pos2::new(nx, y), Vec2::new(2.0, lay.rh)), CornerRadius::ZERO, c.caret);
                    } else {
                        painter.rect_stroke(Rect::from_min_size(Pos2::new(nx, y), Vec2::new(cw, lay.rh)), CornerRadius::ZERO, caret_stroke, StrokeKind::Inside);
                        painter.hline(nx..=nx + cw, y + lay.rh - 1.5, Stroke::new(2.0, c.caret));
                    }
                }
            } else {
                painter.rect_stroke(Rect::from_min_size(Pos2::new(x, y), Vec2::new(2.0 * cw, lay.rh)), CornerRadius::ZERO, Stroke::new(1.0, c.offset), StrokeKind::Inside);
            }
        }
        if lay.text_x.is_some() {
            let x = lay.text_byte_x(i);
            if doc.column == Column::Text {
                if blink_on {
                    if doc.insert_mode {
                        painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(2.0, lay.rh)), CornerRadius::ZERO, c.caret);
                    } else {
                        painter.rect_stroke(Rect::from_min_size(Pos2::new(x, y), Vec2::new(cw, lay.rh)), CornerRadius::ZERO, caret_stroke, StrokeKind::Inside);
                        painter.hline(x..=x + cw, y + lay.rh - 1.5, Stroke::new(2.0, c.caret));
                    }
                }
            } else {
                painter.rect_stroke(Rect::from_min_size(Pos2::new(x, y), Vec2::new(cw, lay.rh)), CornerRadius::ZERO, Stroke::new(1.0, c.offset), StrokeKind::Inside);
            }
        }
        if focused {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}
