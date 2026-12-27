//! rhex's own look: one small set of color tokens per theme, text sizes and spacing.
//! Everything that draws UI chrome should take its colors from here (or from `ui.visuals()`,
//! which is built from these), not from egui's stock theme or literal RGB values.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2, Visuals};

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The color tokens of one theme.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// Window frame, menus, toolbars, tool panels
    pub chrome: Color32,
    /// Editor area, text fields, list backgrounds (the "page")
    pub canvas: Color32,
    /// Slight tint: stripes, header rows, inactive tabs
    pub faint: Color32,
    /// Hairline borders and separators
    pub border: Color32,
    /// Control fills: resting, hovered, pressed
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub accent: Color32,
    /// Fill of primary buttons (white text on it)
    pub accent_strong: Color32,
    /// Selection / highlight wash
    pub accent_bg: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
}

pub const DARK: Tokens = Tokens {
    chrome: hex(0x1F2023),
    canvas: hex(0x18191B),
    faint: hex(0x25272A),
    border: hex(0x313337),
    control: hex(0x2B2D31),
    control_hover: hex(0x35383D),
    control_active: hex(0x404349),
    text: hex(0xDDDFE2),
    text_weak: hex(0x8E939A),
    accent: hex(0x5B9BFF),
    accent_strong: hex(0x2F6FDB),
    accent_bg: hex(0x23395B),
    ok: hex(0x5FC28A),
    warn: hex(0xE3A64B),
    error: hex(0xF0706A),
};

pub const LIGHT: Tokens = Tokens {
    chrome: hex(0xF4F5F7),
    canvas: hex(0xFFFFFF),
    faint: hex(0xEDEEF1),
    border: hex(0xDCDEE2),
    control: hex(0xE7E8EC),
    control_hover: hex(0xDDDFE4),
    control_active: hex(0xD0D3D9),
    text: hex(0x1E2228),
    text_weak: hex(0x5F6670),
    accent: hex(0x1F63E0),
    accent_strong: hex(0x1F63E0),
    accent_bg: hex(0xD5E3FB),
    ok: hex(0x17804A),
    warn: hex(0xA35A00),
    error: hex(0xC4281F),
};

pub fn tokens(dark: bool) -> &'static Tokens {
    if dark { &DARK } else { &LIGHT }
}

/// egui visuals built from the tokens.
pub fn visuals(dark: bool) -> Visuals {
    let t = tokens(dark);
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    let r4 = CornerRadius::same(4);
    let hair = Stroke::new(1.0, t.border);

    v.override_text_color = None;
    v.weak_text_alpha = 1.0;
    v.weak_text_color = Some(t.text_weak);
    v.disabled_alpha = 0.5;
    v.hyperlink_color = t.accent;
    v.faint_bg_color = t.faint;
    v.extreme_bg_color = t.canvas;
    v.text_edit_bg_color = Some(t.canvas);
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.error;
    v.panel_fill = t.chrome;
    v.window_fill = t.chrome;
    v.window_stroke = hair;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    let shadow_alpha = if dark { 110 } else { 38 };
    v.window_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(shadow_alpha) };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(shadow_alpha) };
    v.window_highlight_topmost = false;
    v.selection.bg_fill = t.accent_bg;
    // also the text colour of selected list items, so it stays the body text colour
    v.selection.stroke = Stroke::new(1.0, t.text);
    v.text_cursor.stroke = Stroke::new(1.5, t.accent);
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;

    let w = &mut v.widgets;
    // Labels, separators, frames of groups
    w.noninteractive.bg_fill = t.chrome;
    w.noninteractive.weak_bg_fill = t.chrome;
    w.noninteractive.bg_stroke = hair;
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    w.noninteractive.corner_radius = r4;
    // Buttons, combo boxes, checkboxes at rest: a quiet fill, no outline
    w.inactive.bg_fill = t.control;
    w.inactive.weak_bg_fill = t.control;
    // a hairline so unchecked checkboxes, empty text fields and text-less controls stay visible on the chrome
    w.inactive.bg_stroke = Stroke::new(1.0, if dark { hex(0x44474D) } else { hex(0xC3C7CE) });
    w.inactive.fg_stroke = Stroke::new(1.0, t.text);
    w.inactive.corner_radius = r4;
    w.inactive.expansion = 0.0;
    w.hovered.bg_fill = t.control_hover;
    w.hovered.weak_bg_fill = t.control_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, if dark { hex(0x575B62) } else { hex(0xB4B9C1) });
    w.hovered.fg_stroke = Stroke::new(1.5, t.text);
    w.hovered.corner_radius = r4;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = t.control_active;
    w.active.weak_bg_fill = t.control_active;
    w.active.bg_stroke = Stroke::NONE;
    w.active.fg_stroke = Stroke::new(1.5, t.text);
    w.active.corner_radius = r4;
    w.active.expansion = 0.0;
    w.open.bg_fill = t.control_hover;
    w.open.weak_bg_fill = t.control_hover;
    w.open.bg_stroke = Stroke::NONE;
    w.open.fg_stroke = Stroke::new(1.0, t.text);
    w.open.corner_radius = r4;
    v
}

/// Text sizes and spacing (the same in both themes).
pub fn apply_style(style: &mut egui::Style) {
    use FontFamily::{Monospace, Proportional};
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.0, Proportional)),
        (TextStyle::Body, FontId::new(13.5, Proportional)),
        (TextStyle::Button, FontId::new(13.5, Proportional)),
        (TextStyle::Heading, FontId::new(18.0, Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, Monospace)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(8.0, 5.0);
    s.button_padding = Vec2::new(8.0, 3.0);
    s.interact_size = Vec2::new(36.0, 22.0);
    s.window_margin = Margin::same(12);
    s.menu_margin = Margin::same(5);
    s.menu_spacing = 2.0;
    s.indent = 16.0;
    s.icon_width = 14.0;
    s.icon_width_inner = 8.0;
    s.icon_spacing = 6.0;
    s.combo_height = 320.0;
    s.tooltip_width = 420.0;
    s.scroll = egui::style::ScrollStyle::thin();
    style.interaction.tooltip_delay = 0.4;
}

/// Installs both themes and picks one from the setting, so rhex does not follow the Windows theme
/// (egui's `set_visuals` only changes whichever theme happens to be active at that moment).
pub fn apply(ctx: &egui::Context, dark: bool) {
    ctx.set_visuals_of(egui::Theme::Dark, visuals(true));
    ctx.set_visuals_of(egui::Theme::Light, visuals(false));
    ctx.all_styles_mut(apply_style);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    // Windows title bar in the same theme
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
}

/// The main action of a dialog (OK, Apply): a filled accent button. At most one per dialog.
pub fn primary(ui: &egui::Ui, text: &str) -> egui::Button<'static> {
    let t = tokens(ui.visuals().dark_mode);
    egui::Button::new(egui::RichText::new(text.to_string()).color(Color32::WHITE)).fill(t.accent_strong).min_size(Vec2::new(84.0, 30.0))
}

/// Red button for destructive actions (delete, overwrite).
pub fn danger(ui: &egui::Ui, text: &str) -> egui::Button<'static> {
    let fill = if ui.visuals().dark_mode { Color32::from_rgb(196, 52, 52) } else { Color32::from_rgb(200, 40, 40) };
    egui::Button::new(egui::RichText::new(text.to_string()).color(Color32::WHITE)).fill(fill).min_size(Vec2::new(84.0, 30.0))
}

/// Icon buttons in panel headers and tabs: Segoe Fluent Icons glyphs, frame only on hover.
pub fn icon_button(glyph: &str, size: f32) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(glyph.to_string()).size(size).family(FontFamily::Name("icons".into()))).frame_when_inactive(false).min_size(Vec2::new(22.0, 20.0))
}

pub const ICON_CLOSE: &str = "\u{E8BB}";
pub const ICON_MORE: &str = "\u{E712}";
thread_local! {
    static SCREEN: std::cell::Cell<egui::Rect> = const { std::cell::Cell::new(egui::Rect::NOTHING) };
}

/// Remembers the window's content area, for `dialog` (call once per frame).
pub fn set_screen(r: egui::Rect) {
    SCREEN.with(|s| s.set(r));
}

// ── 대화 상자 ─────────────────────────────────────
// 모든 대화 상자가 같은 틀을 쓴다: 회색 제목 띠 없이 넉넉한 여백, 왼쪽 위 굵은 제목과 오른쪽 위 ×,
// 이름표·입력 칸은 `form`의 두 열 격자, 단추는 `footer`로 오른쪽 아래에 [취소] [확인] 순서.

/// A dialog window: opens centred near the top of the main window, no title strip.
/// Use like `egui::Window`: `dialog("Go").open(&mut open).show(ctx, |ui| { .. })`.
pub fn dialog<'o>(title: impl Into<String>) -> Dialog<'o> {
    let title = title.into();
    let mut w = egui::Window::new(title.clone()).collapsible(false).title_bar(false).resizable(false);
    let r = SCREEN.with(|s| s.get());
    if r.is_positive() {
        w = w.pivot(egui::Align2::CENTER_TOP).default_pos(egui::pos2(r.center().x, r.top() + r.height() * 0.16));
    }
    Dialog { win: w, title, open: None, min_width: 380.0 }
}

pub struct Dialog<'o> {
    win: egui::Window<'static>,
    title: String,
    open: Option<&'o mut bool>,
    min_width: f32,
}

impl<'o> Dialog<'o> {
    pub fn open(mut self, open: &'o mut bool) -> Self {
        self.open = Some(open);
        self
    }
    pub fn collapsible(self, _: bool) -> Self {
        self
    }
    pub fn resizable(mut self, r: bool) -> Self {
        self.win = self.win.resizable(r);
        self
    }
    pub fn default_size(mut self, s: impl Into<Vec2>) -> Self {
        let s = s.into();
        self.min_width = self.min_width.min(s.x);
        self.win = self.win.default_size(s).resizable(true);
        self
    }
    pub fn default_width(mut self, w: f32) -> Self {
        self.min_width = self.min_width.max(w);
        self.win = self.win.default_width(w);
        self
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
    pub fn id(mut self, id: egui::Id) -> Self {
        self.win = self.win.id(id);
        self
    }
    pub fn anchor(mut self, a: egui::Align2, off: impl Into<Vec2>) -> Self {
        self.win = self.win.anchor(a, off);
        self
    }
    pub fn show<R>(self, ctx: &egui::Context, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<egui::InnerResponse<Option<R>>> {
        let Dialog { win, title, open, min_width } = self;
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin { left: 22, right: 22, top: 16, bottom: 20 });
        let has_close = open.is_some();
        let mut close = false;
        let r = win.frame(frame).show(ctx, |ui| {
            ui.set_min_width(min_width);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&title).size(16.0).strong());
                if has_close {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let b = icon_button(ICON_CLOSE, 10.0).min_size(Vec2::new(28.0, 26.0));
                        if ui.add(b).on_hover_text(t!("닫기 (Esc)", "Close (Esc)")).clicked() {
                            close = true;
                        }
                    });
                }
            });
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            add(ui)
        });
        if close {
            if let Some(o) = open {
                *o = false;
            }
        }
        r
    }
}

/// A modal (blocks the rest of the window) with the same margins as `dialog`.
pub fn modal(ctx: &egui::Context, id: &str) -> egui::Modal {
    let frame = egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin { left: 22, right: 22, top: 18, bottom: 20 });
    egui::Modal::new(egui::Id::unique(id)).frame(frame)
}

/// Bold title line at the top of a modal.
pub fn modal_title(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text.to_string()).size(16.0).strong());
    ui.add_space(8.0);
}

/// Two-column form: weak label on the left, control on the right.
pub fn form<R>(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Grid::new(id).num_columns(2).spacing([16.0, 10.0]).min_col_width(64.0).show(ui, add).inner
}

/// The label column of a `form` row.
pub fn label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let c = tokens(ui.visuals().dark_mode).text_weak;
    ui.label(egui::RichText::new(text.trim_end_matches(':').to_string()).color(c))
}

/// Small grey explanation under a control.
pub fn note(ui: &mut egui::Ui, text: &str) {
    let c = tokens(ui.visuals().dark_mode).text_weak;
    ui.add(egui::Label::new(egui::RichText::new(text.to_string()).size(12.0).color(c)).wrap());
}

/// Error line in a dialog (nothing when `None`).
pub fn error_line(ui: &mut egui::Ui, e: Option<&str>) {
    if let Some(e) = e {
        let c = ui.visuals().error_fg_color;
        ui.add(egui::Label::new(egui::RichText::new(e.to_string()).color(c)).wrap());
    }
}

/// Secondary button (Cancel, Browse...) with the same size as `primary`.
pub fn secondary(text: &str) -> egui::Button<'static> {
    egui::Button::new(text.to_string()).min_size(Vec2::new(84.0, 30.0))
}

/// Bottom button row, right-aligned. Add the primary button first (it ends up rightmost).
pub fn footer<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(10.0);
    // 높이를 단추 한 줄로 고정 (그냥 with_layout이면 남은 높이를 다 차지한다)
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui)
    })
    .inner
}

/// OK/Cancel footer; returns (ok, cancel).
pub fn ok_cancel(ui: &mut egui::Ui, ok_text: &str) -> (bool, bool) {
    footer(ui, |ui| {
        let ok = ui.add(primary(ui, ok_text)).clicked();
        let cancel = ui.add(secondary(t!("취소", "Cancel"))).clicked();
        (ok, cancel)
    })
}

/// A row of joined toggle buttons for a few choices (instead of radio buttons). Returns true if changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, cur: &mut T, items: &[(T, &str)]) -> bool {
    let t = tokens(ui.visuals().dark_mode);
    let mut changed = false;
    egui::Frame::new().fill(t.faint).corner_radius(6).inner_margin(egui::Margin::same(2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (v, text) in items {
                let on = *cur == *v;
                let rt = egui::RichText::new(text.to_string()).color(if on { t.text } else { t.text_weak });
                let b = egui::Button::new(rt).fill(if on { t.canvas } else { Color32::TRANSPARENT }).frame_when_inactive(on).corner_radius(5).min_size(Vec2::new(0.0, 24.0));
                if ui.add(b).clicked() && !on {
                    *cur = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// A tinted box for warnings inside dialogs (`warn = false` for a neutral hint).
pub fn callout<R>(ui: &mut egui::Ui, warn: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let t = tokens(ui.visuals().dark_mode);
    let edge = if warn { t.warn } else { t.border };
    let fill = if warn { t.warn.gamma_multiply(0.12) } else { t.faint };
    egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0, edge.gamma_multiply(0.5))).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, add).inner
}

/// Path text field with a "Browse" button; returns true when the button was clicked.
pub fn path_field(ui: &mut egui::Ui, text: &mut String, width: f32) -> bool {
    ui.horizontal(|ui| {
        ui.add(field(text).desired_width(width));
        ui.add(egui::Button::new(t!("찾아보기", "Browse")).min_size(Vec2::new(0.0, 26.0))).clicked()
    })
    .inner
}

/// Small caps-like section heading inside a dialog.
pub fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(text.to_string()).strong());
}

/// Checkbox for dialogs (the menu-style `check` has no box).
pub fn tick(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    ui.checkbox(on, label.to_string())
}

/// Radio button for dialogs (the menu-style `radio_value` has no circle).
pub fn pick<T: PartialEq>(ui: &mut egui::Ui, cur: &mut T, value: T, label: &str) -> egui::Response {
    ui.radio_value(cur, value, label.to_string())
}

/// Single-line text field of a sensible width for dialogs.
pub fn field(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).desired_width(240.0).margin(egui::Margin::symmetric(6, 4))
}
/// Windows title bar in the app's theme. winit's own theme command did not always repaint the
/// caption, so set the DWM attribute on rhex's top-level windows directly and redraw the frame.
/// Cheap when nothing changed: call it every frame.
pub fn sync_titlebar(ctx: &egui::Context, dark: bool) {
    use std::sync::atomic::{AtomicU8, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    static LAST: AtomicU8 = AtomicU8::new(2);
    // winit may set its own theme while the window is first shown, so apply again a few times early on
    const TIMES: u32 = 8;
    const PAUSE: std::time::Duration = std::time::Duration::from_millis(250);
    static EARLY: std::sync::Mutex<(u32, Option<std::time::Instant>)> = std::sync::Mutex::new((0, None));
    let early = {
        let mut e = EARLY.lock().unwrap_or_else(|p| p.into_inner());
        let due = e.0 < TIMES && e.1.is_none_or(|t| t.elapsed() >= PAUSE);
        if due {
            *e = (e.0 + 1, Some(std::time::Instant::now()));
        }
        if e.0 < TIMES {
            ctx.request_repaint_after(PAUSE);
        }
        due
    };
    let want = dark as u8;
    if LAST.load(Ordering::Relaxed) == want && !early {
        return;
    }
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() {
                let v: i32 = lp as i32;
                DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &v as *const i32 as *const _, 4);
                // Windows 11: paint the caption in rhex's own chrome colour (ignored on Windows 10)
                let t = tokens(v != 0);
                let bgr = |c: Color32| c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16;
                let (cap, txt) = (bgr(t.chrome), bgr(t.text));
                DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR as u32, &cap as *const u32 as *const _, 4);
                DwmSetWindowAttribute(h, DWMWA_TEXT_COLOR as u32, &txt as *const u32 as *const _, 4);
                SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                use windows_sys::Win32::Graphics::Gdi::{RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow};
                RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW);
            }
            1
        }
    }
    let mut found = 0u32;
    unsafe extern "system" fn count(h: HWND, lp: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() {
                *(lp as *mut u32) += 1;
            }
            1
        }
    }
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), Some(count), &mut found as *mut u32 as LPARAM);
        if found == 0 {
            ctx.request_repaint_after(PAUSE);
            return; // window not shown yet: try again
        }
        EnumThreadWindows(GetCurrentThreadId(), Some(each), want as LPARAM);
    }
    LAST.store(want, Ordering::Relaxed);
}
// ── 메뉴 항목 ─────────────────────────────────────
// 모든 항목이 같은 선에서 시작하도록 왼쪽에 고정 폭의 표시 칸을 둔다.
// 켜진 항목만 그 칸에 ✓(켜고 끄기) 또는 ●(여럿 중 하나)를 찍고, 꺼진 항목은 비워 둔다.

/// Width of the mark column at the left of every menu item.
pub const MENU_GUTTER: f32 = 16.0;

/// Narrowest a menu gets, so short menus don't hug their text.
pub const MENU_MIN_W: f32 = 230.0;

/// Proportions of every menu (menu bar, submenus, popup menus): rows about twice the text height,
/// roomy sides, rows touching so the hover band reads as one strip.
pub fn menu_style(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.item_spacing.y = 0.0;
    style.spacing.menu_margin = egui::Margin::symmetric(5, 6);
}

fn menu_mark<'a>(mark: &str) -> egui::Atom<'a> {
    use egui::AtomExt;
    egui::RichText::new(mark.to_string()).size(12.0).atom_size(egui::vec2(MENU_GUTTER, 14.0))
}

/// A plain menu item (empty mark column), e.g. `ui.add(mi("Save").shortcut_text("Ctrl+S"))`.
pub fn mi<'a>(label: impl Into<egui::WidgetText>) -> egui::Button<'a> {
    egui::Button::new((menu_mark(""), egui::Atom::from(label.into())))
}

/// Label for a submenu, aligned with the other items: `ui.menu_button(sub("Export"), |ui| ..)`.
pub fn sub<'a>(label: impl Into<egui::WidgetText>) -> (egui::Atom<'a>, egui::Atom<'a>) {
    (menu_mark(""), egui::Atom::from(label.into()))
}

/// A menu item that toggles `on`; shows ✓ when on. The response reports `changed()` when clicked.
pub fn check(ui: &mut egui::Ui, on: &mut bool, label: impl Into<egui::WidgetText>) -> egui::Response {
    let mut r = ui.add(egui::Button::new((menu_mark(if *on { "✓" } else { "" }), egui::Atom::from(label.into()))));
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r
}

/// One of several choices; shows ● when chosen.
pub fn radio(ui: &mut egui::Ui, chosen: bool, label: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Button::new((menu_mark(if chosen { "●" } else { "" }), egui::Atom::from(label.into()))))
}

/// Like `Ui::radio_value` for menus: sets `*cur = value` when clicked.
pub fn radio_value<T: PartialEq>(ui: &mut egui::Ui, cur: &mut T, value: T, label: impl Into<egui::WidgetText>) -> egui::Response {
    let mut r = radio(ui, *cur == value, label);
    if r.clicked() && *cur != value {
        *cur = value;
        r.mark_changed();
    }
    r
}
/// Colour of the n-th part of a file format (dots, names); its background tint is mixed from it.
pub fn region_color(dark: bool, n: usize) -> Color32 {
    const L: [Color32; 4] = [hex(0x2F6FDB), hex(0xB26A00), hex(0x7A4FD0), hex(0x17804A)];
    const D: [Color32; 4] = [hex(0x6BA3FF), hex(0xE0A04A), hex(0xAE8DF5), hex(0x5FC28A)];
    if dark { D[n % 4] } else { L[n % 4] }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance contrast.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let f = |x: u8| {
                let x = x as f32 / 255.0;
                if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Body text 4.5:1 or better on every surface it sits on, in both themes.
    #[test]
    fn readable() {
        for t in [&DARK, &LIGHT] {
            for bg in [t.chrome, t.canvas, t.faint, t.control, t.control_hover, t.accent_bg] {
                assert!(contrast(t.text, bg) >= 7.0, "text on {bg:?}");
            }
            assert!(contrast(Color32::WHITE, t.accent_strong) >= 4.5, "primary button");
            for fg in [t.text_weak, t.accent, t.ok, t.warn, t.error] {
                for bg in [t.chrome, t.canvas] {
                    assert!(contrast(fg, bg) >= 4.5, "{fg:?} on {bg:?}: {}", contrast(fg, bg));
                }
            }
        }
    }
}
