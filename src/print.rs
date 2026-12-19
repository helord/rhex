//! Windows 인쇄(GDI)와 현재 시각. 인쇄는 편집기 화면 형식의 줄들을 페이지로 나눠 찍는다.

use windows_sys::Win32::Foundation::{GlobalFree, SIZE, SYSTEMTIME};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

/// "YYYY-MM-DD HH:MM:SS" 현지 시각.
pub fn local_time_string() -> String {
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 인쇄 대화상자에서 고른 결과.
pub struct Printer {
    hdc: HDC,
    pub selection_only: bool,
    /// 1부터, 포함. None이면 전체.
    pub pages: Option<(u32, u32)>,
    /// File to print into instead of asking (debug test runs only)
    output: Option<Vec<u16>>,
}

impl Drop for Printer {
    fn drop(&mut self) {
        unsafe { DeleteDC(self.hdc) };
    }
}

/// 인쇄 대화상자를 띄운다. 취소하면 None.
pub fn choose(has_selection: bool) -> Result<Option<Printer>, String> {
    let mut pd: PRINTDLGW = PRINTDLGW::default();
    pd.lStructSize = std::mem::size_of::<PRINTDLGW>() as u32;
    pd.hwndOwner = unsafe { GetForegroundWindow() };
    pd.Flags = PD_RETURNDC | PD_HIDEPRINTTOFILE | PD_USEDEVMODECOPIESANDCOLLATE | if has_selection { PD_SELECTION } else { PD_NOSELECTION };
    pd.nFromPage = 1;
    pd.nToPage = 1;
    pd.nMinPage = 1;
    pd.nMaxPage = 0xFFFF;
    pd.nCopies = 1;
    let ok = unsafe { PrintDlgW(&mut pd) };
    unsafe {
        if !pd.hDevMode.is_null() {
            GlobalFree(pd.hDevMode);
        }
        if !pd.hDevNames.is_null() {
            GlobalFree(pd.hDevNames);
        }
    }
    if ok == 0 {
        let err = unsafe { CommDlgExtendedError() };
        return if err == 0 { Ok(None) } else { Err(tf!("인쇄 대화상자 오류 (코드 {err:X})", "Print dialog error (code {err:X})")) };
    }
    if pd.hDC.is_null() {
        return Err(t!("프린터 장치를 열 수 없습니다.", "Cannot open the printer device.").into());
    }
    Ok(Some(Printer {
        hdc: pd.hDC,
        selection_only: pd.Flags & PD_SELECTION != 0,
        pages: (pd.Flags & PD_PAGENUMS != 0).then_some((pd.nFromPage as u32, pd.nToPage as u32)),
        output: None,
    }))
}

/// Debug test runs: "Microsoft Print to PDF" writing straight into path, without the dialogs.
#[cfg(debug_assertions)]
pub fn pdf(path: &std::path::Path, selection_only: bool, pages: Option<(u32, u32)>) -> Result<Printer, String> {
    let (spool, dev) = (wide("WINSPOOL"), wide("Microsoft Print to PDF"));
    let hdc = unsafe { CreateDCW(spool.as_ptr(), dev.as_ptr(), std::ptr::null(), std::ptr::null()) };
    if hdc.is_null() {
        return Err("no Microsoft Print to PDF".into());
    }
    Ok(Printer { hdc, selection_only, pages, output: Some(wide(&path.display().to_string())) })
}

/// 인쇄할 내용: 제목, 열 머리글, 데이터 줄들, 오프셋 열 너비(파란색으로 찍을 글자 수).
pub struct Content<'a> {
    pub title: &'a str,
    pub header: &'a str,
    pub lines: &'a [String],
    pub offset_chars: usize,
}

impl Printer {
    /// 찍은 페이지 수를 돌려준다.
    pub fn print(&self, c: &Content) -> Result<u32, String> {
        let hdc = self.hdc;
        unsafe {
            let dpi_y = GetDeviceCaps(hdc, LOGPIXELSY as i32).max(72);
            let dpi_x = GetDeviceCaps(hdc, LOGPIXELSX as i32).max(72);
            let page_w = GetDeviceCaps(hdc, HORZRES as i32);
            let page_h = GetDeviceCaps(hdc, VERTRES as i32);
            // 여백 1.5cm (인쇄 가능 영역 기준, 장치의 물리 여백은 빼고)
            let off_x = GetDeviceCaps(hdc, PHYSICALOFFSETX as i32);
            let off_y = GetDeviceCaps(hdc, PHYSICALOFFSETY as i32);
            let margin_x = (dpi_x as f32 * 15.0 / 25.4) as i32 - off_x;
            let margin_y = (dpi_y as f32 * 15.0 / 25.4) as i32 - off_y;
            let (mx, my) = (margin_x.max(0), margin_y.max(0));
            let avail_w = page_w - 2 * mx;

            // 가장 긴 줄이 너비에 맞는 글꼴 크기 (최대 10pt)
            let longest = c.lines.iter().map(|l| l.chars().count()).chain(std::iter::once(c.header.chars().count())).max().unwrap_or(1).max(1);
            let face = wide("Consolas");
            let make_font = |h: i32| CreateFontW(-h, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 49, face.as_ptr());
            let mut height = dpi_y * 10 / 72;
            let mut font = make_font(height);
            let old = SelectObject(hdc, font as HGDIOBJ);
            let probe = wide("0");
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(hdc, probe.as_ptr(), 1, &mut sz);
            if sz.cx > 0 && sz.cx as i64 * longest as i64 > avail_w as i64 {
                height = (height as i64 * avail_w as i64 / (sz.cx as i64 * longest as i64)).max(4) as i32;
                SelectObject(hdc, old);
                DeleteObject(font as HGDIOBJ);
                font = make_font(height);
                SelectObject(hdc, font as HGDIOBJ);
                GetTextExtentPoint32W(hdc, probe.as_ptr(), 1, &mut sz);
            }
            let line_h = (sz.cy as f32 * 1.1) as i32;
            let char_w = sz.cx.max(1);
            // 머리말 2줄(제목, 열 머리글) + 빈 줄
            let rows_per_page = ((page_h - 2 * my) / line_h.max(1) - 3).max(1) as usize;
            let total_pages = c.lines.len().div_ceil(rows_per_page).max(1) as u32;
            let (p_from, p_to) = self.pages.unwrap_or((1, total_pages));
            let (p_from, p_to) = (p_from.max(1), p_to.min(total_pages));
            if p_from > p_to {
                SelectObject(hdc, old);
                DeleteObject(font as HGDIOBJ);
                let s = if total_pages == 1 { "" } else { "s" };
                return Err(tf!("고른 페이지 범위에 인쇄할 페이지가 없습니다. 이 인쇄물은 {total_pages}쪽입니다.", "The chosen page range has nothing to print. This printout has {total_pages} page{s}."));
            }
            // A long path is shortened from the front so it never runs into the page number
            let measure = |s: &str| {
                let w: Vec<u16> = s.encode_utf16().collect();
                let mut e = SIZE { cx: 0, cy: 0 };
                GetTextExtentPoint32W(hdc, w.as_ptr(), w.len() as i32, &mut e);
                e.cx
            };
            let room = avail_w - measure(&format!("{total_pages} / {total_pages}")) - 2 * char_w;
            let mut title = c.title.to_string();
            if measure(&title) > room {
                let mut rest: Vec<char> = c.title.chars().collect();
                while rest.len() > 1 && measure(&format!("…{}", rest.iter().collect::<String>())) > room {
                    rest.remove(0);
                }
                title = format!("…{}", rest.iter().collect::<String>());
            }

            let doc_name = wide(c.title);
            let di = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: doc_name.as_ptr(), lpszOutput: self.output.as_ref().map_or(std::ptr::null(), |o| o.as_ptr()), ..Default::default() };
            if StartDocW(hdc, &di) <= 0 {
                SelectObject(hdc, old);
                DeleteObject(font as HGDIOBJ);
                return Err(t!("인쇄를 시작할 수 없습니다.", "Cannot start printing.").into());
            }
            let text = |x: i32, y: i32, s: &str, color: u32| {
                let w: Vec<u16> = s.encode_utf16().collect();
                SetTextColor(hdc, color);
                TextOutW(hdc, x, y, w.as_ptr(), w.len() as i32);
            };
            let blue = 0x00BF0000u32; // COLORREF = 0x00BBGGRR
            let black = 0u32;
            let mut printed = 0;
            for page in p_from..=p_to {
                if StartPage(hdc) <= 0 {
                    AbortDoc(hdc);
                    SelectObject(hdc, old);
                    DeleteObject(font as HGDIOBJ);
                    return Err(t!("페이지를 시작할 수 없습니다.", "Cannot start a page.").into());
                }
                // StartPage가 장치 문맥을 초기화할 수 있으므로 글꼴을 다시 고른다
                SelectObject(hdc, font as HGDIOBJ);
                let mut y = my;
                text(mx, y, &title, black);
                let pg = format!("{page} / {total_pages}");
                text(mx + avail_w - char_w * pg.chars().count() as i32, y, &pg, black);
                y += line_h;
                text(mx, y, c.header, blue);
                y += line_h * 2;
                let first = (page as usize - 1) * rows_per_page;
                for line in c.lines.iter().skip(first).take(rows_per_page) {
                    let split = line.char_indices().nth(c.offset_chars).map(|(i, _)| i).unwrap_or(line.len());
                    text(mx, y, &line[..split], blue);
                    text(mx + char_w * c.offset_chars as i32, y, &line[split..], black);
                    y += line_h;
                }
                EndPage(hdc);
                printed += 1;
            }
            EndDoc(hdc);
            SelectObject(hdc, old);
            DeleteObject(font as HGDIOBJ);
            Ok(printed)
        }
    }
}
