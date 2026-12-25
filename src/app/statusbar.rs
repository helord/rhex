//! Status bar: where the caret is and what is selected on the left; the view settings
//! (encoding, bytes per row, display mode, offset base, insert/overwrite) on the right as
//! small buttons that open a menu, the way code editors show them.

use super::App;
use crate::encoding::Encoding;
use crate::hexview::{DisplayMode, OffsetBase};
use egui::{Button, RectAlign, RichText, Ui};

/// A quiet button that only shows its frame on hover; returns its response.
fn chip(ui: &mut Ui, text: impl Into<String>, tip: &str) -> egui::Response {
    ui.add(Button::new(RichText::new(text.into()).size(12.5)).frame_when_inactive(false).min_size(egui::vec2(0.0, 20.0))).on_hover_text(tip)
}

/// Opens `content` in a menu above the chip.
fn chip_menu(ui: &mut Ui, resp: &egui::Response, content: impl FnOnce(&mut Ui)) {
    egui::Popup::menu(resp).style(crate::theme::menu_style).align(RectAlign::TOP_END).align_alternatives(&[RectAlign::TOP_START, RectAlign::BOTTOM_END]).show(|ui| {
        ui.set_min_width(crate::theme::MENU_MIN_W);
        content(ui)
    });
    let _ = ui;
}

fn mode_label(m: DisplayMode) -> &'static str {
    match m {
        DisplayMode::HexAndText => t!("16진수와 텍스트", "Hex and text"),
        DisplayMode::Hex => t!("16진수만", "Hex only"),
        DisplayMode::Text => t!("텍스트만", "Text only"),
    }
}

fn base_label(b: OffsetBase) -> &'static str {
    match b {
        OffsetBase::Hex => t!("16진 주소", "Hex offsets"),
        OffsetBase::Dec => t!("10진 주소", "Decimal offsets"),
        OffsetBase::Oct => t!("8진 주소", "Octal offsets"),
    }
}

impl App {
    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        let base = self.cfg.view.offset_base;
        let weak = ui.visuals().weak_text_color();
        let pair = |ui: &mut Ui, k: &str, v: String| {
            ui.label(RichText::new(k).color(weak));
            ui.label(v);
            ui.add_space(10.0);
        };
        ui.spacing_mut().item_spacing.x = 5.0;
        let fmt = |v: u64| match base {
            OffsetBase::Hex => format!("0x{}", base.format(v, 1)),
            _ => base.format(v, 1),
        };
        let big = self.tools.insp.big_endian;

        // 왼쪽: 위치 · 선택 · 값 · 진행 중인 작업 · 알림
        if let Some(d) = self.docs.get_mut(self.active) {
            pair(ui, t!("위치", "Offset"), fmt(d.caret));
            // 좁은 창에서는 오른쪽 단추와 겹치지 않게 덜 중요한 것부터 뺀다
            let room = ui.ctx().content_rect().width();
            match d.selection() {
                _ if room < 560.0 => {}
                Some((s, e)) => pair(ui, t!("선택", "Selection"), crate::template::size_text(e - s)),
                None => pair(ui, t!("크기", "Size"), crate::template::size_text(d.len())),
            }
            // 커서 위치의 값: 4바이트가 남아 있으면 u32, 아니면 u8 (바이트 순서는 데이터 변환기 설정)
            let mut b = [0u8; 4];
            let n = (d.len().saturating_sub(d.caret)).min(4) as usize;
            if n > 0 && room >= 680.0 && d.buf.read(d.caret, &mut b[..n]).is_ok() {
                let v = if n == 4 {
                    let x = if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) };
                    format!("u32 {x}")
                } else {
                    format!("u8 {}", b[0])
                };
                pair(ui, t!("값", "Value"), v);
            }
            if room >= 900.0 {
                let at = d.selection().map_or(d.caret, |s| s.0);
                if let Some(p) = self.tools.structure.path_at(d.uid, at) {
                    ui.label(RichText::new(p).color(weak));
                    ui.add_space(10.0);
                }
            }
        }        self.job_status(ui);
        if !self.status.is_empty() {
            // 긴 경로가 오른쪽 단추를 덮지 않게 자르고, 전체는 풍선 도움말로
            let w = ui.available_width() - 340.0;
            if w > 60.0 {
                ui.scope(|ui| {
                    ui.set_max_width(w);
                    ui.add(egui::Label::new(RichText::new(&self.status).color(weak)).truncate()).on_hover_text(&self.status);
                });
            }
        }

        // 오른쪽: 보기 설정 (오른쪽에서 왼쪽으로 쌓는다)
        let mut changed = false;
        let mut open_bpr = false;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if let Some(d) = self.docs.get_mut(self.active) {
                let (text, tip) = if d.readonly {
                    (t!("읽기 전용", "Read-only"), t!("이 문서는 고칠 수 없습니다", "This document cannot be changed"))
                } else {
                    (t!("읽기·쓰기", "Read/write"), t!("이 문서는 고칠 수 있습니다", "This document can be changed"))
                };
                chip(ui, text, tip);
                if !d.readonly {
                    let (text, tip) = if d.insert_mode {
                        (t!("삽입", "Insert"), t!("눌러서 덮어쓰기로 바꾸기 (Insert 키)", "Click to switch to overwrite (Insert key)"))
                    } else {
                        (t!("덮어쓰기", "Overwrite"), t!("눌러서 삽입으로 바꾸기 (Insert 키)", "Click to switch to insert (Insert key)"))
                    };
                    if chip(ui, text, tip).clicked() {
                        d.insert_mode = !d.insert_mode;
                    }
                }
            }
            let v = &mut self.cfg.view;

            let layout_text = if v.fit_to_window {
                t!("창 맞춤", "Fit to window").to_string()
            } else {
                tf!("{} 바이트/행", "{} bytes/row", v.bytes_per_row)
            };
            let r = chip(ui, layout_text, t!("행당 바이트, 묶음, 보이는 열, 주소 진법", "Bytes per row, grouping, columns and offset base"));
            chip_menu(ui, &r, |ui| {
                let head = |ui: &mut Ui, s: &str| {
                    ui.label(RichText::new(s).color(weak).size(11.5));
                };
                head(ui, t!("행당 바이트", "Bytes per row"));
                ui.horizontal_wrapped(|ui| {
                    for n in [8usize, 16, 24, 32, 48, 64] {
                        if ui.selectable_label(!v.fit_to_window && v.bytes_per_row == n, n.to_string()).clicked() {
                            v.bytes_per_row = n;
                            v.fit_to_window = false;
                            changed = true;
                        }
                    }
                });
                if ui.selectable_label(v.fit_to_window, t!("창에 맞춤", "Fit to window")).clicked() {
                    v.fit_to_window = !v.fit_to_window;
                    changed = true;
                }
                if ui.selectable_label(false, t!("직접 입력...", "Other...")).clicked() {
                    open_bpr = true;
                    ui.close();
                }
                ui.separator();
                head(ui, t!("묶음", "Group"));
                ui.horizontal(|ui| {
                    for g in [1usize, 2, 4, 8, 16] {
                        changed |= ui.selectable_value(&mut v.group, g, g.to_string()).clicked();
                    }
                });
                ui.separator();
                head(ui, t!("보이는 열", "Columns"));
                for m in [DisplayMode::HexAndText, DisplayMode::Hex, DisplayMode::Text] {
                    changed |= ui.selectable_value(&mut v.mode, m, mode_label(m)).clicked();
                }
                ui.separator();
                head(ui, t!("주소", "Offsets"));
                for b in [OffsetBase::Hex, OffsetBase::Dec, OffsetBase::Oct] {
                    changed |= ui.selectable_value(&mut v.offset_base, b, base_label(b)).clicked();
                }
            });
            let r = chip(ui, v.encoding.label(), t!("텍스트 열의 문자 인코딩", "Character encoding of the text column"));
            chip_menu(ui, &r, |ui| {
                for e in Encoding::ALL {
                    changed |= ui.selectable_value(&mut v.encoding, e, e.label()).clicked();
                }
            });
        });
        if changed {
            self.cfg.save();
        }
        if open_bpr {
            self.bpr.text = self.cfg.view.bytes_per_row.to_string();
            self.bpr.open = true;
        }
    }
}
