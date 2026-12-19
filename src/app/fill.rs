//! Fill selection dialog: a list of passes (hex pattern / random bytes), DoD and zero presets,
//! and "write directly" which writes every pass straight to the file or disk without undo.

use super::tools::Job;
use super::{parse_hex, App};
use crate::fill::{DirectFill, Filler, FillPass};
use egui::{Button, Vec2};

#[derive(Default)]
pub struct FillDlg {
    pub open: bool,
    random: bool,
    pattern: String,
    lo: String,
    hi: String,
    error: Option<String>,
    passes: Vec<FillPass>,
    sel: Option<usize>,
    direct: bool,
    /// Waiting for the "cannot be undone" confirmation: (doc, passes, start, end)
    confirm: Option<(usize, Vec<FillPass>, u64, u64)>,
}

impl FillDlg {
    pub fn close(&mut self) {
        self.open = false;
        self.confirm = None;
    }

    /// The pass described by the editor fields.
    fn editor_pass(&self) -> Option<FillPass> {
        if self.random {
            let lo: u8 = if self.lo.trim().is_empty() { 0 } else { self.lo.trim().parse().ok()? };
            let hi: u8 = if self.hi.trim().is_empty() { 255 } else { self.hi.trim().parse().ok()? };
            (lo <= hi).then_some(FillPass::Random { lo, hi })
        } else {
            let p = if self.pattern.trim().is_empty() { vec![0] } else { parse_hex(&self.pattern)? };
            (!p.is_empty()).then_some(FillPass::Hex(p))
        }
    }
}

impl App {
    /// Direct writing needs an unmodified document that has something to write to.
    fn can_fill_direct(&self) -> bool {
        self.docs.get(self.active).is_some_and(|d| !d.is_modified() && !d.readonly && !d.fold_undefined && (d.path.is_some() || d.device.is_some()))
    }

    pub(super) fn fill_dialog(&mut self, ctx: &egui::Context) {
        if !self.fill.open {
            return;
        }
        let can_direct = self.can_fill_direct();
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        let f = &mut self.fill;
        if !can_direct {
            f.direct = false;
        }
        crate::theme::dialog(t!("선택 영역 채우기", "Fill selection")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.set_min_width(440.0);
            crate::theme::section(ui, t!("채울 값", "Pattern"));
            crate::theme::form(ui, "fill_pat", |ui| {
                crate::theme::label(ui, t!("종류", "Kind"));
                crate::theme::segmented(ui, &mut f.random, &[(false, t!("16진 패턴", "Hex pattern")), (true, t!("임의의 바이트", "Random bytes"))]);
                ui.end_row();
                if f.random {
                    crate::theme::label(ui, t!("범위 (10진)", "Range (dec)"));
                    ui.horizontal(|ui| {
                        ui.add(crate::theme::field(&mut f.lo).desired_width(60.0).hint_text("0"));
                        ui.label("–");
                        ui.add(crate::theme::field(&mut f.hi).desired_width(60.0).hint_text("255"));
                    });
                } else {
                    crate::theme::label(ui, t!("패턴", "Pattern"));
                    ui.add(crate::theme::field(&mut f.pattern).hint_text("00"));
                }
                ui.end_row();
            });
            ui.add_space(4.0);
            crate::theme::section(ui, t!("여러 번 덮어쓰기 (패스)", "Multiple passes"));
            egui::Frame::group(ui.style()).corner_radius(6).show(ui, |ui| {
                ui.set_min_size(Vec2::new(420.0, 60.0));
                if f.passes.is_empty() {
                    crate::theme::note(ui, t!("비어 있으면 위의 값으로 한 번만 채웁니다.", "Empty: fills once with the value above."));
                }
                for (i, p) in f.passes.iter().enumerate() {
                    if ui.selectable_label(f.sel == Some(i), format!("{}. {}", i + 1, p.label())).clicked() {
                        f.sel = Some(i);
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button(t!("위 값을 패스로 추가", "Add value as pass")).clicked() {
                    match f.editor_pass() {
                        Some(p) => {
                            f.passes.push(p);
                            f.error = None;
                        }
                        None => f.error = Some(t!("패턴 또는 범위가 올바르지 않습니다.", "Invalid pattern or range.").into()),
                    }
                }
                if ui.add_enabled(f.sel.is_some_and(|i| i < f.passes.len()), Button::new(t!("삭제", "Delete"))).clicked() {
                    if let Some(i) = f.sel.take() {
                        f.passes.remove(i);
                    }
                }
                ui.add_space(8.0);
                crate::theme::note(ui, t!("미리 정한 것", "Presets"));
                if ui.button(t!("DoD 정리", "DoD sanitizing")).on_hover_text("0x00, 0xFF, random").clicked() {
                    f.passes = FillPass::dod();
                    f.sel = None;
                }
                if ui.button(t!("0으로 채우기", "Zero bytes")).clicked() {
                    f.passes = FillPass::zeros();
                    f.sel = None;
                }
            });
            ui.add_space(4.0);
            ui.add_enabled(can_direct, egui::Checkbox::new(&mut f.direct, t!("바로 쓰기 (되돌릴 수 없음)", "Write directly (cannot be undone)")))
                .on_hover_text(t!(
                    "모든 패스를 파일·디스크에 곧바로 쓰고 패스마다 저장 장치까지 내려보냅니다. 크기 제한이 없습니다.",
                    "Writes every pass straight to the file or disk and flushes after each pass. No size limit."
                ))
                .on_disabled_hover_text(t!(
                    "저장되지 않은 변경이 없고 읽기 전용이 아닌 파일·디스크·메모리 문서에서만 쓸 수 있습니다.",
                    "Only for a file, disk or memory document that is writable and has no unsaved changes."
                ));
            crate::theme::error_line(ui, f.error.as_deref());
            let (o, c) = crate::theme::ok_cancel(ui, t!("채우기", "Fill"));
            ok = o;
            if c {
                cancel = true;
            }
        });
        if cancel {
            open = false;
        }

        if ok {
            let sel = self.docs.get(self.active).and_then(|d| d.selection());
            let f = &mut self.fill;
            let passes = if f.passes.is_empty() { f.editor_pass().map(|p| vec![p]) } else { Some(f.passes.clone()) };
            match (sel, passes) {
                (None, _) => open = false,
                (_, None) => f.error = Some(t!("패턴 또는 범위가 올바르지 않습니다.", "Invalid pattern or range.").into()),
                (Some((s, e)), Some(passes)) if f.direct => {
                    f.confirm = Some((self.active, passes, s, e));
                }
                (Some((s, e)), Some(passes)) => {
                    let n = e - s;
                    if n > 1 << 30 {
                        f.error = Some(t!(
                            "1 GB보다 큰 영역은 '바로 쓰기'로만 채울 수 있습니다.",
                            "Ranges larger than 1 GB can only be filled with 'Write directly'."
                        ).into());
                    } else {
                        // 메모리 안에서는 마지막 패스의 결과만 남는다
                        let data = Filler::new().make(passes.last().unwrap(), n as usize);
                        if let Some(d) = self.doc() {
                            d.overwrite_range(s, &data);
                        }
                        open = false;
                    }
                }
            }
        }

        // 되돌릴 수 없다는 확인
        if let Some((doc, passes, s, e)) = self.fill.confirm.clone() {
            let title = self.docs.get(doc).map(|d| d.title.clone()).unwrap_or_default();
            let mut go = false;
            let mut cancel = false;
            crate::theme::modal(ctx, "fill_direct_confirm").show(ctx, |ui| {
                ui.set_max_width(440.0);
                let (last, len, n) = (e - 1, e - s, passes.len());
                let pw = if n == 1 { "pass" } else { "passes" };
                ui.label(egui::RichText::new(t!("바로 쓰기", "Write directly")).size(16.0).strong());
                ui.add_space(8.0);
                ui.label(tf!(
                    "{title}의 {s:X}h - {last:X}h ({len} 바이트)에 패스 {n}개를 곧바로 씁니다. 되돌릴 수 없습니다. 계속할까요?",
                    "This writes {n} {pw} directly to {title}, {s:X}h - {last:X}h ({len} bytes). It cannot be undone. Continue?"
                ));
                crate::theme::footer(ui, |ui| {
                    go = ui.add(crate::theme::danger(ui, t!("바로 쓰기", "Write directly"))).clicked();
                    cancel = ui.add(crate::theme::secondary(t!("취소", "Cancel"))).clicked();
                });
            });
            if go {
                self.fill.confirm = None;
                if self.tools.job.is_some() {
                    self.message = Some(t!("다른 작업이 진행 중입니다.", "Another task is running.").into());
                } else {
                    self.tools.job = Some(Job::DirectFill(Box::new(DirectFill::new(doc, passes, s, e))));
                    open = false;
                }
            } else if cancel {
                self.fill.confirm = None;
            }
        }
        if !open {
            self.fill.close();
        }
    }
}
