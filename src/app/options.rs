//! Options dialog (Tools > Options): General, Format, View, Data inspector, Export.
//! Edits a copy of the settings; OK applies and saves it, Cancel drops it.

use super::App;
use crate::config::Config;
use crate::encoding::Encoding;
use crate::hexview::OffsetBase;
use crate::options::{default_insp_items, FontFile, Palette};
use egui::{Button, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    General,
    Format,
    View,
    Inspector,
    Export,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Element {
    #[default]
    Offset,
    Data,
    OddColumns,
    Selection,
    Modified,
}

impl Element {
    const ALL: [Element; 5] = [Element::Offset, Element::Data, Element::OddColumns, Element::Selection, Element::Modified];
    fn label(self) -> &'static str {
        match self {
            Element::Offset => t!("오프셋", "Offset"),
            Element::Data => t!("데이터", "Data"),
            Element::OddColumns => t!("홀수 열 데이터", "Data in odd columns"),
            Element::Selection => t!("선택 영역", "Selection"),
            Element::Modified => t!("수정된 데이터", "Modified data"),
        }
    }
}

#[derive(Default)]
pub struct OptionsUi {
    draft: Option<Config>,
    tab: Tab,
    element: Element,
    fonts: Option<Vec<FontFile>>,
    insp_row: usize,
    rename: Option<String>,
    /// Explorer menu entries and settings location (not part of Config: registry / file location)
    shell_open: bool,
    shell_ro: bool,
    portable: bool,
}

impl OptionsUi {
    pub fn is_open(&self) -> bool {
        self.draft.is_some()
    }
    pub fn close(&mut self) {
        self.draft = None;
        self.rename = None;
    }
}

fn color_row(ui: &mut Ui, label: &str, c: &mut Color32) {
    ui.horizontal(|ui| {
        egui::color_picker::color_edit_button_srgba(ui, c, egui::color_picker::Alpha::Opaque);
        ui.label(label);
    });
}

impl App {
    pub(super) fn open_options(&mut self, tab: Option<Tab>) {
        let o = &mut self.tools.opts;
        o.draft = Some(self.cfg.clone());
        o.shell_open = crate::shell::is_installed(crate::shell::Entry::Open);
        o.shell_ro = crate::shell::is_installed(crate::shell::Entry::OpenReadOnly);
        o.portable = crate::config::is_portable();
        if let Some(t) = tab {
            o.tab = t;
        }
        o.rename = None;
    }

    pub(super) fn options_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.tools.opts.draft.take() else { return };
        let was_renaming = self.tools.opts.rename.is_some();
        let mut ok = false;
        let mut cancel = false;
        let o = &mut self.tools.opts;
        let modal = egui::Modal::new(egui::Id::new("options_dialog")).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.heading(t!("설정", "Options"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.tab, Tab::General, t!("일반", "General"));
                ui.selectable_value(&mut o.tab, Tab::Format, t!("형식", "Format"));
                ui.selectable_value(&mut o.tab, Tab::View, t!("보기", "View"));
                ui.selectable_value(&mut o.tab, Tab::Inspector, t!("데이터 변환기", "Data inspector"));
                ui.selectable_value(&mut o.tab, Tab::Export, t!("내보내기", "Export"));
            });
            ui.separator();
            egui::ScrollArea::vertical().max_height(440.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_min_height(400.0);
                match o.tab {
                    Tab::General => general_tab(ui, &mut d, o),
                    Tab::Format => format_tab(ui, &mut d, o),
                    Tab::View => view_tab(ui, &mut d),
                    Tab::Inspector => inspector_tab(ui, &mut d, o),
                    Tab::Export => export_tab(ui, &mut d),
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add(Button::new(t!("확인", "OK")).min_size(Vec2::new(80.0, 0.0))).clicked() {
                    ok = true;
                }
                if ui.add(Button::new(t!("취소", "Cancel")).min_size(Vec2::new(80.0, 0.0))).clicked() {
                    cancel = true;
                }
            });
        });
        if modal.should_close() && !was_renaming {
            cancel = true;
        }
        if ok {
            self.apply_options(ctx, d);
        } else if !cancel {
            self.tools.opts.draft = Some(d);
        } else {
            self.tools.opts.rename = None;
        }
    }

    fn apply_options(&mut self, ctx: &egui::Context, new: Config) {
        if new.font_name != self.cfg.font_name {
            crate::setup_fonts(ctx, &new.font_name);
        }
        if new.dark != self.cfg.dark {
            ctx.set_visuals(if new.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
        }
        self.cfg = new;
        self.cfg.apply_lang();
        let o = &self.tools.opts;
        let (so, sr, port) = (o.shell_open, o.shell_ro, o.portable);
        let mut errs = Vec::new();
        for (e, on) in [(crate::shell::Entry::Open, so), (crate::shell::Entry::OpenReadOnly, sr)] {
            if crate::shell::is_installed(e) != on {
                if let Err(err) = crate::shell::set_installed(e, on) {
                    errs.push(format!("{}: {err}", e.label()));
                }
            }
        }
        if let Err(err) = self.cfg.set_portable(port) {
            errs.push(tf!("설정 위치를 바꿀 수 없습니다: {err}", "Cannot change the settings location: {err}"));
        }
        self.cfg.save();
        if !errs.is_empty() {
            self.message = Some(errs.join("\n"));
        }
        self.tools.opts.rename = None;
    }
}

fn general_tab(ui: &mut Ui, d: &mut Config, o: &mut OptionsUi) {
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("알림", "Notifications")).strong());
        ui.checkbox(&mut d.disk_write_warn, t!("쓰기 권한으로 디스크 열 때 알리기", "Warn when opening a disk with write access"));
        ui.checkbox(&mut d.confirm_resize, t!("파일 크기 변경 확인하기", "Confirm changes to the file size"));
        ui.checkbox(&mut d.warn_filtered_clip, t!("클립보드에 복사한 텍스트가 필터링되면 알리기", "Warn when text copied to the clipboard was filtered"));
        ui.checkbox(&mut d.warn_filtered_sel, t!("고른 텍스트 문자들이 필터링되면 알리기", "Warn when selected text characters are filtered"));
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("보안", "Security")).strong());
        ui.checkbox(&mut d.disk_ro_default, t!("기본적으로 디스크를 읽기 전용으로 열기", "Open disks read-only by default"));
        ui.checkbox(&mut d.make_backup, t!("저장할 때 백업 파일(.bak) 만들기", "Create backup (.bak) when saving"));
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("탐색기 콘텍스트 메뉴", "Explorer context menu")).strong());
        ui.checkbox(&mut o.shell_open, crate::shell::Entry::Open.label());
        ui.checkbox(&mut o.shell_ro, crate::shell::Entry::OpenReadOnly.label());
        ui.label(RichText::new(t!("파일을 오른쪽 클릭했을 때 나오는 메뉴입니다. 현재 사용자에게만 등록됩니다.", "Shown when you right-click a file. Registered for the current user only.")).weak());
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("기타", "Misc")).strong());
        ui.checkbox(&mut d.first_maximized, t!("첫 번째 편집기 창을 최대화해서 열기 (끄면 계단식)", "Open the first editor window maximized (otherwise cascaded)"));
        ui.checkbox(&mut d.multi_instance, t!("여러 개 실행 허용 (끄면 이미 실행 중인 rhex에서 엽니다, 다음 실행부터)", "Allow multiple instances (otherwise files open in the running rhex; from the next start)"));
        ui.checkbox(&mut o.portable, t!("설정을 rhex.exe 옆 rhex.ini에 저장 (포터블)", "Store settings in rhex.ini next to rhex.exe (portable)"));
        if let Some(p) = crate::config::location() {
            ui.label(RichText::new(tf!("현재 설정 파일: {}", "Current settings file: {}", p.display())).weak());
        }
        ui.horizontal(|ui| {
            ui.label(t!("테마:", "Theme:"));
            ui.radio_value(&mut d.dark, false, t!("밝게", "Light"));
            ui.radio_value(&mut d.dark, true, t!("어둡게", "Dark"));
        });
        ui.horizontal(|ui| {
            ui.label("Language / 언어:");
            let cur = d.lang.map(|l| l.native_name()).unwrap_or(t!("Windows 설정 따르기", "Same as Windows"));
            egui::ComboBox::from_id_salt("opt_lang").selected_text(cur).show_ui(ui, |ui| {
                ui.selectable_value(&mut d.lang, None, t!("Windows 설정 따르기", "Same as Windows"));
                for l in crate::i18n::Lang::ALL {
                    ui.selectable_value(&mut d.lang, Some(l), l.native_name());
                }
            });
        });
    });
}

fn format_tab(ui: &mut Ui, d: &mut Config, o: &mut OptionsUi) {
    let theme = if d.dark { t!("어두운 테마", "dark theme") } else { t!("밝은 테마", "light theme") };
    ui.label(RichText::new(tf!("{} 색 (테마는 '일반' 탭에서 바꿉니다)", "Colors of the {} (change the theme on the General tab)", theme)).weak());
    let dark = d.dark;
    let p = if dark { &mut d.pal_dark } else { &mut d.pal_light };
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.label(t!("요소", "Element"));
            ui.set_width(170.0);
            for e in Element::ALL {
                ui.selectable_value(&mut o.element, e, e.label());
            }
        });
        ui.add_space(16.0);
        ui.vertical(|ui| {
            match o.element {
                Element::Offset => {
                    color_row(ui, t!("전경 색", "Foreground color"), &mut p.offset_fg);
                    color_row(ui, t!("배경 색", "Background color"), &mut p.offset_bg);
                }
                Element::Data => {
                    color_row(ui, t!("전경 색", "Foreground color"), &mut p.data_fg);
                    color_row(ui, t!("배경 색", "Background color"), &mut p.data_bg);
                }
                Element::OddColumns => {
                    color_row(ui, t!("전경 색", "Foreground color"), &mut p.odd_fg);
                    ui.label(RichText::new(t!("배경은 '데이터'와 같습니다.", "The background is the same as 'Data'.")).weak());
                }
                Element::Selection => {
                    color_row(ui, t!("전경 색", "Foreground color"), &mut p.sel_fg);
                    color_row(ui, t!("배경 색", "Background color"), &mut p.sel_bg);
                }
                Element::Modified => {
                    color_row(ui, t!("전경 색", "Foreground color"), &mut p.mod_fg);
                    let mut own = p.mod_bg != Color32::TRANSPARENT;
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut own, t!("배경 색", "Background color")).changed() {
                            p.mod_bg = if own { p.data_bg } else { Color32::TRANSPARENT };
                        }
                        if own {
                            egui::color_picker::color_edit_button_srgba(ui, &mut p.mod_bg, egui::color_picker::Alpha::Opaque);
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(t!("텍스트 속성", "Text attributes"));
                    ui.checkbox(&mut p.mod_bold, t!("굵게", "Bold"));
                    ui.checkbox(&mut p.mod_italic, t!("기울임꼴", "Italic"));
                    ui.checkbox(&mut p.mod_underline, t!("밑줄", "Underlined"));
                }
            }
            ui.add_space(8.0);
            if ui.button(t!("이 테마의 색을 기본값으로", "Reset this theme's colors")).clicked() {
                *p = if dark { Palette::dark() } else { Palette::light() };
            }
        });
    });
    ui.add_space(8.0);
    preview(ui, if d.dark { &d.pal_dark } else { &d.pal_light }, d.view.font_size);

    ui.add_space(8.0);
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("글꼴", "Font")).strong());
        let fonts = o.fonts.get_or_insert_with(crate::options::monospace_fonts);
        let cur = if d.font_name.is_empty() { "Consolas".to_owned() } else { d.font_name.clone() };
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("opt_font").width(220.0).selected_text(&cur).height(300.0).show_ui(ui, |ui| {
                for f in fonts.iter() {
                    if ui.selectable_label(cur == f.family, &f.family).clicked() {
                        d.font_name = if f.family == "Consolas" { String::new() } else { f.family.clone() };
                    }
                }
            });
            ui.label(t!("크기", "Size"));
            ui.add(egui::DragValue::new(&mut d.view.font_size).range(8.0..=40.0).speed(0.2));
        });
        ui.label(RichText::new(t!("고정폭 글꼴만 표시합니다. 글꼴은 확인을 누르면 바뀝니다.", "Only fixed-width fonts are listed. The font changes when you press OK.")).weak());
    });
}

/// Small sample of the editor with the palette being edited.
fn preview(ui: &mut Ui, p: &Palette, font_size: f32) {
    let font = FontId::monospace(font_size.min(16.0));
    let cw = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let rh = (font.size * 1.35).round();
    let rows = 3;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), rh * rows as f32 + 8.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, p.data_bg);
    let off_w = 10.0 * cw;
    painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(off_w, rect.height())), CornerRadius::ZERO, p.offset_bg);
    painter.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color), egui::StrokeKind::Inside);
    let bytes: [u8; 8] = *b"rhex\x00\x01\xfe\xff";
    for r in 0..rows {
        let y = rect.min.y + 4.0 + r as f32 * rh;
        painter.text(Pos2::new(rect.min.x + cw, y), egui::Align2::LEFT_TOP, format!("{:08X}", r * 8), font.clone(), p.offset_fg);
        for (i, b) in bytes.iter().enumerate() {
            let x = rect.min.x + off_w + i as f32 * 3.0 * cw;
            let sel = r == 1 && (2..5).contains(&i);
            let modified = r == 2 && (1..4).contains(&i);
            let s = format!("{b:02X}");
            if sel {
                painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(2.0 * cw, rh)), CornerRadius::ZERO, p.sel_bg);
                painter.text(Pos2::new(x, y), egui::Align2::LEFT_TOP, s, font.clone(), p.sel_fg);
            } else if modified {
                if p.mod_bg != Color32::TRANSPARENT {
                    painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(2.0 * cw, rh)), CornerRadius::ZERO, p.mod_bg);
                }
                let fmt = egui::TextFormat { font_id: font.clone(), color: p.mod_fg, italics: p.mod_italic, ..Default::default() };
                let g = painter.layout_job(egui::text::LayoutJob::single_section(s, fmt));
                if p.mod_bold {
                    painter.galley(Pos2::new(x + 1.0, y), g.clone(), p.mod_fg);
                }
                painter.galley(Pos2::new(x, y), g, p.mod_fg);
                if p.mod_underline {
                    painter.hline(x..=x + 2.0 * cw, y + rh - 2.0, Stroke::new(1.0, p.mod_fg));
                }
            } else {
                let fg = if i % 2 == 1 { p.odd_fg } else { p.data_fg };
                painter.text(Pos2::new(x, y), egui::Align2::LEFT_TOP, s, font.clone(), fg);
            }
        }
    }
}

fn view_tab(ui: &mut Ui, d: &mut Config) {
    let v = &mut d.view;
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("레이아웃", "Layout")).strong());
        ui.horizontal(|ui| {
            ui.label(t!("행당 바이트 수:", "Bytes per row:"));
            ui.add(egui::DragValue::new(&mut v.bytes_per_row).range(1..=1024));
            ui.checkbox(&mut v.fit_to_window, t!("창 너비에 맞추기", "Fit to window width"));
        });
        ui.horizontal(|ui| {
            ui.label(t!("바이트 그룹 크기:", "Byte grouping:"));
            for g in [1usize, 2, 4, 8, 16] {
                ui.radio_value(&mut v.group, g, g.to_string());
            }
        });
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("텍스트 인코딩", "Character set")).strong());
        ui.horizontal_wrapped(|ui| {
            for e in Encoding::ALL {
                ui.radio_value(&mut v.encoding, e, e.label());
            }
        });
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("오프셋 표시 진법", "Offset base")).strong());
        ui.horizontal(|ui| {
            ui.radio_value(&mut v.offset_base, OffsetBase::Hex, t!("16진수", "Hexadecimal"));
            ui.radio_value(&mut v.offset_base, OffsetBase::Dec, t!("10진수", "Decimal"));
            ui.radio_value(&mut v.offset_base, OffsetBase::Oct, t!("8진수", "Octal"));
        });
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("16진수 글자", "Hex letters")).strong());
        ui.horizontal(|ui| {
            ui.radio_value(&mut v.upper_hex, true, t!("대문자 (ABCDEF)", "Uppercase (ABCDEF)"));
            ui.radio_value(&mut v.upper_hex, false, t!("소문자 (abcdef)", "Lowercase (abcdef)"));
        });
    });
}

fn inspector_tab(ui: &mut Ui, d: &mut Config, o: &mut OptionsUi) {
    ui.label(t!("사용 가능한 데이터 타입 (체크한 것만 데이터 변환기에 표시):", "Available data types (only checked ones are shown in the data inspector):"));
    let items = &mut d.insp_items;
    o.insp_row = o.insp_row.min(items.len().saturating_sub(1));
    ui.horizontal_top(|ui| {
        egui::ScrollArea::vertical().id_salt("opt_insp").max_height(330.0).min_scrolled_width(330.0).show(ui, |ui| {
            ui.set_width(330.0);
            ui.vertical(|ui| for (i, it) in items.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut it.show, "");
                    let label = if it.name.is_empty() { it.ty.name().to_owned() } else { format!("{}  ({})", it.name, it.ty.name()) };
                    if ui.selectable_label(o.insp_row == i, label).clicked() {
                        o.insp_row = i;
                        o.rename = None;
                    }
                });
            });
        });
        ui.vertical(|ui| {
            let n = items.len();
            let r = o.insp_row;
            if ui.add_enabled(r > 0, Button::new(t!("▲ 위로", "▲ Up"))).clicked() {
                items.swap(r, r - 1);
                o.insp_row -= 1;
            }
            if ui.add_enabled(r + 1 < n, Button::new(t!("▼ 아래로", "▼ Down"))).clicked() {
                items.swap(r, r + 1);
                o.insp_row += 1;
            }
            ui.add_space(6.0);
            match &mut o.rename {
                None => {
                    if ui.button(t!("이름 바꾸기...", "Rename...")).clicked() {
                        o.rename = Some(items[o.insp_row].name.clone());
                    }
                }
                Some(buf) => {
                    let resp = ui.add(egui::TextEdit::singleline(buf).hint_text(items[o.insp_row].ty.name()).desired_width(180.0));
                    resp.request_focus();
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    let mut apply = enter;
                    let mut cancel = esc;
                    ui.horizontal(|ui| {
                        apply |= ui.button(t!("적용", "Apply")).clicked();
                        cancel |= ui.button(t!("취소", "Cancel")).clicked();
                    });
                    if apply {
                        let it = &mut items[o.insp_row];
                        let t = buf.trim();
                        it.name = if t == it.ty.name() { String::new() } else { t.to_owned() };
                        o.rename = None;
                    } else if cancel {
                        o.rename = None;
                    }
                }
            }
            ui.add_space(6.0);
            if ui.button(t!("모두 표시", "Show all")).clicked() {
                items.iter_mut().for_each(|i| i.show = true);
            }
            if ui.button(t!("초기화", "Reset")).on_hover_text(t!("순서·표시·이름을 처음 상태로", "Restore order, visibility and names")).clicked() {
                *items = default_insp_items();
                o.rename = None;
            }
        });
    });
}

fn export_tab(ui: &mut Ui, d: &mut Config) {
    let e = &mut d.export;
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(t!("소스 코드", "Source code")).strong());
        ui.horizontal(|ui| {
            ui.label(t!("줄당 바이트 수:", "Bytes per line:"));
            ui.add(egui::DragValue::new(&mut e.src_bytes_per_line).range(1..=4096));
        });
        ui.horizontal(|ui| {
            ui.label(t!("줄당 문자 수:", "Characters per line:"));
            ui.add(egui::DragValue::new(&mut e.src_chars_per_line).range(10..=4096));
        });
        ui.horizontal(|ui| {
            ui.label(t!("줄바꿈 기준:", "Wrap by:"));
            ui.radio_value(&mut e.src_wrap_by_chars, false, t!("바이트 수", "bytes"));
            ui.radio_value(&mut e.src_wrap_by_chars, true, t!("문자 수", "characters"));
        });
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(t!("Motorola S-Record 줄당 바이트 수:", "Motorola S-Record bytes per line:"));
            ui.add(egui::DragValue::new(&mut e.srec_bytes_per_line).range(1..=250));
        });
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(t!("Intel Hex 줄당 바이트 수:", "Intel Hex bytes per line:"));
            ui.add(egui::DragValue::new(&mut e.ihex_bytes_per_line).range(1..=255));
        });
    });
    if ui.button(t!("기본값으로", "Defaults")).clicked() {
        *e = crate::export::Opts::default();
    }
}
