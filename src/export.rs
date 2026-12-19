//! 내보내기·다른 형식으로 복사: 소스 코드, 편집기 화면(텍스트·HTML·RTF·TeX), S-Record, Intel Hex, RAW 등.
//! 큰 범위도 화면이 멈추지 않도록 조금씩(`step`) 만든다.

use crate::buffer::PieceTable;
use crate::encoding::CharTable;
use crate::hexview::{DisplayMode, OffsetBase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pascal,
    C,
    CSharp,
    Java,
    VbNet,
    PureBasic,
    Editor,
    Html,
    Rtf,
    Tex,
    S19,
    S28,
    S37,
    IHex16,
    IHex20,
    IHex32,
    Raw,
    HexValues,
    Text,
}

impl Format {
    pub const SOURCE: [Format; 6] = [Format::Pascal, Format::C, Format::CSharp, Format::Java, Format::VbNet, Format::PureBasic];
    pub const FORMATTED: [Format; 4] = [Format::Editor, Format::Html, Format::Rtf, Format::Tex];
    pub const RECORDS: [Format; 6] = [Format::S19, Format::S28, Format::S37, Format::IHex16, Format::IHex20, Format::IHex32];
    pub const PLAIN: [Format; 3] = [Format::Raw, Format::HexValues, Format::Text];

    pub fn label(self) -> &'static str {
        match self {
            Format::Pascal => "Pascal",
            Format::C => "C",
            Format::CSharp => "C#",
            Format::Java => "Java",
            Format::VbNet => "Visual Basic .NET",
            Format::PureBasic => "PureBasic",
            Format::Editor => t!("편집기 화면", "Editor view"),
            Format::Html => "HTML",
            Format::Rtf => "Richtext",
            Format::Tex => "TeX",
            Format::S19 => "Motorola S19-Records",
            Format::S28 => "Motorola S28-Records",
            Format::S37 => "Motorola S37-Records",
            Format::IHex16 => t!("16비트 Intel Hex", "Intel Hex 16-bit"),
            Format::IHex20 => t!("20비트 Intel Hex", "Intel Hex 20-bit"),
            Format::IHex32 => t!("32비트 Intel Hex", "Intel Hex 32-bit"),
            Format::Raw => t!("RAW 데이터", "Raw data"),
            Format::HexValues => t!("16진 값", "Hex values"),
            Format::Text => t!("디코딩된 텍스트", "Decoded text"),
        }
    }

    /// 저장 대화상자의 (필터 이름, 확장자들).
    pub fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Format::Pascal => (t!("Pascal 소스", "Pascal source"), &["pas", "inc"]),
            Format::C => (t!("C 소스", "C source"), &["c", "h"]),
            Format::CSharp => (t!("C# 소스", "C# source"), &["cs"]),
            Format::Java => (t!("Java 소스", "Java source"), &["java"]),
            Format::VbNet => (t!("VB.NET 소스", "VB.NET source"), &["vb"]),
            Format::PureBasic => (t!("PureBasic 소스", "PureBasic source"), &["pb", "pbi"]),
            Format::Editor | Format::HexValues | Format::Text => (t!("텍스트", "Text"), &["txt"]),
            Format::Html => ("HTML", &["html", "htm"]),
            Format::Rtf => ("Richtext", &["rtf"]),
            Format::Tex => ("TeX", &["tex"]),
            Format::S19 => ("S19", &["s19", "mot", "srec"]),
            Format::S28 => ("S28", &["s28", "mot", "srec"]),
            Format::S37 => ("S37", &["s37", "mot", "srec"]),
            Format::IHex16 | Format::IHex20 | Format::IHex32 => ("Intel Hex", &["hex", "ihx"]),
            Format::Raw => (t!("모든 파일", "All files"), &["bin"]),
        }
    }

    fn is_source(self) -> bool {
        Format::SOURCE.contains(&self)
    }
    fn is_formatted(self) -> bool {
        Format::FORMATTED.contains(&self)
    }
    fn is_srec(self) -> bool {
        matches!(self, Format::S19 | Format::S28 | Format::S37)
    }
    fn is_ihex(self) -> bool {
        matches!(self, Format::IHex16 | Format::IHex20 | Format::IHex32)
    }
}

/// 설정의 내보내기 탭.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opts {
    pub src_bytes_per_line: usize,
    pub src_chars_per_line: usize,
    /// true면 줄당 문자 수 기준으로 줄을 바꾼다.
    pub src_wrap_by_chars: bool,
    pub srec_bytes_per_line: usize,
    pub ihex_bytes_per_line: usize,
}

impl Default for Opts {
    fn default() -> Self {
        Self { src_bytes_per_line: 16, src_chars_per_line: 80, src_wrap_by_chars: false, srec_bytes_per_line: 32, ihex_bytes_per_line: 32 }
    }
}

/// 내보낼 범위와 화면 설정.
#[derive(Clone, Debug)]
pub struct Meta {
    /// 원본 이름(경로 또는 제목)
    pub name: String,
    /// "2026-12-15 10:20:30" 형식 현재 시각
    pub date: String,
    pub start: u64,
    pub end: u64,
    pub base: OffsetBase,
    pub bytes_per_row: usize,
    pub group: usize,
    pub mode: DisplayMode,
    pub upper: bool,
}

pub struct Exporter {
    fmt: Format,
    meta: Meta,
    opts: Opts,
    table: CharTable,
    /// 처리할 구간 (S-Record·Intel Hex는 정의된 구간만, 나머지는 전체)
    runs: Vec<(u64, u64)>,
    run: usize,
    pos: u64,
    pub done: bool,
    // 소스 코드 상태
    first_elem: bool,
    line_items: usize,
    line_len: usize,
    // 레코드 상태
    records: u64,
    upper: Option<u64>,
    started: bool,
    /// 오프셋 칸 폭(머리글 포함)과 숫자 자릿수
    off_digits: usize,
    num_digits: usize,
}

const CHUNK: u64 = 1 << 20;

impl Exporter {
    pub fn new(fmt: Format, meta: Meta, opts: Opts, table: CharTable, buf: &PieceTable) -> Result<Self, String> {
        let runs = if fmt.is_srec() || fmt.is_ihex() { buf.defined_runs(meta.start, meta.end) } else { vec![(meta.start, meta.end)] };
        // 주소 범위 확인
        let limit: u64 = match fmt {
            Format::S19 | Format::IHex16 => 1 << 16,
            Format::S28 => 1 << 24,
            Format::IHex20 => 1 << 20,
            Format::S37 | Format::IHex32 => 1 << 32,
            _ => u64::MAX,
        };
        if let Some(&(_, e)) = runs.last() {
            if e > limit {
                return Err(tf!("{}로는 주소 {:X}h까지만 내보낼 수 있습니다. (끝 오프셋 {:X}h)", "{} can only address up to {:X}h. (end offset {:X}h)", fmt.label(), limit - 1, e - 1));
            }
        }
        let digits = match meta.base {
            OffsetBase::Hex => format!("{:X}", meta.end.max(1)).len().max(8),
            OffsetBase::Dec => meta.end.max(1).to_string().len().max(10),
            OffsetBase::Oct => format!("{:o}", meta.end.max(1)).len().max(11),
        };
        // 머리글 "Offset(h)"와 데이터 열이 맞도록 오프셋 칸은 머리글 폭 이상
        let col = digits.max(format!("Offset({})", meta.base.suffix()).len());
        let pos = runs.first().map(|r| r.0).unwrap_or(meta.end);
        let mut e = Self {
            fmt,
            meta,
            opts,
            table,
            runs,
            run: 0,
            pos,
            done: false,
            first_elem: true,
            line_items: 0,
            line_len: 0,
            records: 0,
            upper: None,
            started: false,
            off_digits: col,
            num_digits: digits,
        };
        if e.fmt.is_formatted() {
            // 편집기 화면은 행 경계부터
            let bpr = e.meta.bytes_per_row.max(1) as u64;
            e.pos = e.meta.start / bpr * bpr;
        }
        Ok(e)
    }

    pub fn progress(&self) -> f32 {
        let total = (self.meta.end - self.meta.start).max(1);
        (self.pos.saturating_sub(self.meta.start).min(total)) as f32 / total as f32
    }

    fn hex2(&self, b: u8) -> String {
        if self.meta.upper { format!("{b:02X}") } else { format!("{b:02x}") }
    }

    /// 다음 조각을 `out`에 덧붙인다. 대략 `budget`바이트의 원본을 처리한다.
    pub fn step(&mut self, buf: &mut PieceTable, out: &mut Vec<u8>, budget: u64) -> Result<(), String> {
        if self.done {
            return Ok(());
        }
        if !self.started {
            self.started = true;
            let h = self.header();
            out.extend_from_slice(h.as_bytes());
        }
        let mut used = 0u64;
        while used < budget {
            if self.fmt.is_formatted() {
                if self.pos >= self.meta.end {
                    break;
                }
                let n = self.formatted_rows(buf, out)?;
                used += n;
                continue;
            }
            // 구간 진행
            while self.run < self.runs.len() && self.pos >= self.runs[self.run].1 {
                self.run += 1;
                if self.run < self.runs.len() {
                    self.pos = self.runs[self.run].0;
                }
            }
            if self.run >= self.runs.len() {
                break;
            }
            let run_end = self.runs[self.run].1;
            let n = CHUNK.min(run_end - self.pos);
            let data = buf.read_vec(self.pos, n).map_err(|e| e.to_string())?;
            if data.is_empty() {
                return Err(t!("데이터를 읽을 수 없습니다.", "Cannot read the data.").into());
            }
            self.emit(&data, out);
            self.pos += data.len() as u64;
            used += data.len() as u64;
        }
        let finished = if self.fmt.is_formatted() { self.pos >= self.meta.end } else { self.run >= self.runs.len() || (self.run == self.runs.len() - 1 && self.pos >= self.runs[self.run].1) };
        if finished {
            let f = self.footer();
            out.extend_from_slice(f.as_bytes());
            self.done = true;
            self.pos = self.meta.end;
        }
        Ok(())
    }

    /// 한 번에 전부 만든다(작은 범위·테스트용).
    pub fn run_all(&mut self, buf: &mut PieceTable) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while !self.done {
            self.step(buf, &mut out, u64::MAX)?;
        }
        Ok(out)
    }

    // ── 머리·꼬리 ──────────────────────────────────

    fn range_comment(&self) -> String {
        let sfx = self.meta.base.suffix();
        let len = self.meta.end - self.meta.start;
        format!(
            "StartOffset({sfx}): {}, EndOffset({sfx}): {}, Length({sfx}): {}",
            self.meta.base.format(self.meta.start, 8),
            self.meta.base.format(self.meta.end.saturating_sub(1).max(self.meta.start), 8),
            self.meta.base.format(len, 8)
        )
    }

    fn header(&self) -> String {
        let m = &self.meta;
        let len = m.end - m.start;
        let title = format!("{} ({})", m.name, m.date);
        let rc = self.range_comment();
        match self.fmt {
            Format::Pascal => format!("{{ {title}\r\n  {rc} }}\r\n\r\nconst rawData: array[0..{}] of Byte = (\r\n", len as i128 - 1),
            Format::C => format!("/* {title}\r\n   {rc} */\r\n\r\nunsigned char rawData[{len}] = {{\r\n"),
            Format::CSharp => format!("/* {title}\r\n   {rc} */\r\n\r\nbyte[] rawData = {{\r\n"),
            Format::Java => format!("/* {title}\r\n   {rc} */\r\n\r\nbyte rawData[] = {{\r\n"),
            Format::VbNet => format!("' {title}\r\n' {rc}\r\n\r\nDim rawData As Byte() = {{ _\r\n"),
            Format::PureBasic => format!("; {title}\r\n; {rc}\r\n\r\nDataSection\r\n  rawData:\r\n"),
            Format::Editor => format!("{}\r\n", self.column_header()),
            Format::Html => format!(
                "<!DOCTYPE html>\r\n<html>\r\n<head>\r\n<meta charset=\"utf-8\">\r\n<title>{}</title>\r\n<style type=\"text/css\">\r\n\
                 <!--\r\n.hexview {{ font-family: Consolas, \"Courier New\", monospace; font-size: 10pt; color: #000000; background: #FFFFFF; }}\r\n\
                 .hd {{ color: #0000BF; }}\r\n.off {{ color: #0000BF; }}\r\n.alt {{ color: #0000BF; }}\r\n.txt {{ color: #000000; }}\r\n-->\r\n\
                 </style>\r\n</head>\r\n<body>\r\n<!-- {} -->\r\n<pre class=\"hexview\">\r\n<span class=\"hd\">{}</span>\r\n",
                html_escape(&m.name),
                html_escape(&format!("{title} {rc}")).replace("--", "- -"),
                html_escape(&self.column_header())
            ),
            Format::Rtf => format!(
                "{{\\rtf1\\ansi\\ansicpg65001\\deff0{{\\fonttbl{{\\f0\\fmodern\\fcharset0 Courier New;}}}}\r\n\
                 {{\\colortbl;\\red0\\green0\\blue191;\\red0\\green0\\blue0;}}\r\n\\f0\\fs20\\cf1 {}\\par\r\n",
                rtf_escape(&self.column_header())
            ),
            Format::Tex => format!(
                "% {}\r\n% {rc}\r\n\\documentclass[10pt]{{article}}\r\n\\usepackage[T1]{{fontenc}}\r\n\\usepackage[utf8]{{inputenc}}\r\n\
                 \\usepackage[a4paper,margin=1.5cm]{{geometry}}\r\n\\begin{{document}}\r\n\\begin{{verbatim}}\r\n{}\r\n",
                title.replace('%', "\\%"),
                self.column_header()
            ),
            Format::S19 | Format::S28 | Format::S37 => {
                // S0: 파일 이름
                let name = std::path::Path::new(&m.name).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let bytes: Vec<u8> = name.bytes().filter(|b| b.is_ascii_graphic() || *b == b' ').take(64).collect();
                srec_line(0, 0, 2, &bytes)
            }
            _ => String::new(),
        }
    }

    fn footer(&self) -> String {
        let src_end = |s: &str| -> String {
            let nl = if self.first_elem { "" } else { "\r\n" };
            format!("{nl}{s}")
        };
        match self.fmt {
            Format::Pascal => src_end(");\r\n"),
            Format::C | Format::CSharp | Format::Java => src_end("};\r\n"),
            Format::VbNet => {
                let nl = if self.first_elem { "" } else { " _\r\n" };
                format!("{nl}}}\r\n")
            }
            Format::PureBasic => src_end("EndDataSection\r\n"),
            Format::Html => "</pre>\r\n</body>\r\n</html>\r\n".into(),
            Format::Rtf => "}\r\n".into(),
            Format::Tex => "\\end{verbatim}\r\n\\end{document}\r\n".into(),
            Format::S19 | Format::S28 | Format::S37 => {
                let mut s = String::new();
                if self.records <= 0xFFFF {
                    s += &srec_line(5, self.records, 2, &[]);
                } else if self.records <= 0xFF_FFFF {
                    s += &srec_line(6, self.records, 3, &[]);
                }
                s += &match self.fmt {
                    Format::S19 => srec_line(9, 0, 2, &[]),
                    Format::S28 => srec_line(8, 0, 3, &[]),
                    _ => srec_line(7, 0, 4, &[]),
                };
                s
            }
            Format::IHex16 | Format::IHex20 | Format::IHex32 => ":00000001FF\r\n".into(),
            _ => String::new(),
        }
    }

    // ── 데이터 ──────────────────────────────────

    fn emit(&mut self, data: &[u8], out: &mut Vec<u8>) {
        match self.fmt {
            f if f.is_source() => self.emit_source(data, out),
            f if f.is_srec() => self.emit_srec(data, out),
            f if f.is_ihex() => self.emit_ihex(data, out),
            Format::Raw => out.extend_from_slice(data),
            Format::HexValues => {
                let mut s = String::with_capacity(data.len() * 3);
                for &b in data {
                    if !self.first_elem {
                        s.push(' ');
                    }
                    self.first_elem = false;
                    s += &self.hex2(b);
                }
                out.extend_from_slice(s.as_bytes());
            }
            Format::Text => {
                // Control characters (line breaks, tabs) as they are in the selected encoding
                // (EBCDIC has them at other byte values), characters that cannot be shown as '.'
                let s: String = data
                    .iter()
                    .map(|&b| match self.table.raw[b as usize] {
                        Some(c) if c.is_control() => c,
                        _ => self.table.display(b),
                    })
                    .collect();
                out.extend_from_slice(s.as_bytes());
            }
            _ => {}
        }
    }

    fn emit_source(&mut self, data: &[u8], out: &mut Vec<u8>) {
        let mut s = String::with_capacity(data.len() * 7);
        let (indent, indent_w) = if self.fmt == Format::PureBasic { ("  Data.a ", 9) } else { ("\t", 4) };
        let cont = if self.fmt == Format::VbNet { ", _" } else { "," };
        for &b in data {
            let elem = match self.fmt {
                Format::Pascal | Format::PureBasic => format!("${b:02X}"),
                Format::C | Format::CSharp => format!("0x{b:02X}"),
                Format::Java => format!("(byte)0x{b:02X}"),
                Format::VbNet => format!("&H{b:02X}"),
                _ => unreachable!(),
            };
            let new_line = if self.first_elem {
                true
            } else if self.opts.src_wrap_by_chars {
                // ", " + elem 이 최대 열을 넘으면 줄바꿈 (줄 끝 쉼표 포함)
                self.line_len + 2 + elem.len() + cont.len() > self.opts.src_chars_per_line.max(indent_w + elem.len() + 1)
            } else {
                self.line_items >= self.opts.src_bytes_per_line.max(1)
            };
            if new_line {
                if !self.first_elem {
                    // 이전 줄 끝맺기 (PureBasic은 줄마다 새 Data 문이라 쉼표 없음)
                    if self.fmt == Format::PureBasic {
                        s += "\r\n";
                    } else {
                        s += cont;
                        s += "\r\n";
                    }
                }
                s += indent;
                s += &elem;
                self.line_items = 1;
                self.line_len = indent_w + elem.len();
            } else {
                s += ", ";
                s += &elem;
                self.line_items += 1;
                self.line_len += 2 + elem.len();
            }
            self.first_elem = false;
        }
        out.extend_from_slice(s.as_bytes());
    }

    fn emit_srec(&mut self, data: &[u8], out: &mut Vec<u8>) {
        let (ty, aw) = match self.fmt {
            Format::S19 => (1, 2),
            Format::S28 => (2, 3),
            _ => (3, 4),
        };
        let n = self.opts.srec_bytes_per_line.clamp(1, 250);
        let mut s = String::new();
        let mut addr = self.pos;
        for chunk in data.chunks(n) {
            s += &srec_line(ty, addr, aw, chunk);
            addr += chunk.len() as u64;
            self.records += 1;
        }
        out.extend_from_slice(s.as_bytes());
    }

    fn emit_ihex(&mut self, data: &[u8], out: &mut Vec<u8>) {
        let n = self.opts.ihex_bytes_per_line.clamp(1, 255) as u64;
        let mut s = String::new();
        let mut addr = self.pos;
        let mut rest = data;
        while !rest.is_empty() {
            let up = addr >> 16;
            if self.fmt != Format::IHex16 && self.upper.unwrap_or(0) != up {
                let v = if self.fmt == Format::IHex20 { (up << 12) as u16 } else { up as u16 };
                s += &ihex_line(0, if self.fmt == Format::IHex20 { 2 } else { 4 }, &v.to_be_bytes());
                self.upper = Some(up);
            }
            // 64KiB 경계를 넘지 않게
            let to_boundary = 0x1_0000 - (addr & 0xFFFF);
            let k = n.min(to_boundary).min(rest.len() as u64) as usize;
            s += &ihex_line((addr & 0xFFFF) as u16, 0, &rest[..k]);
            addr += k as u64;
            rest = &rest[k..];
        }
        out.extend_from_slice(s.as_bytes());
    }

    // ── 편집기 화면 형식 ──────────────────────────

    fn column_header(&self) -> String {
        let bpr = self.meta.bytes_per_row.max(1);
        let g = self.meta.group.max(1);
        let mut s = format!("{:<w$}", format!("Offset({})", self.meta.base.suffix()), w = self.off_digits);
        if self.meta.mode != DisplayMode::Text {
            s.push(' ');
            for i in 0..bpr {
                if i > 0 && i % g == 0 {
                    s.push(' ');
                }
                s += &self.hex2(i as u8);
            }
        }
        if self.meta.mode != DisplayMode::Hex {
            s += "  ";
            s += "Decoded text";
        }
        s
    }

    /// 몇 행을 출력하고 처리한 바이트 수를 돌려준다.
    fn formatted_rows(&mut self, buf: &mut PieceTable, out: &mut Vec<u8>) -> Result<u64, String> {
        let bpr = self.meta.bytes_per_row.max(1) as u64;
        let rows = (CHUNK / bpr).max(1);
        let from = self.pos;
        let to = (from + rows * bpr).min(self.meta.end.div_ceil(bpr) * bpr);
        let data = buf.read_vec(from, to.min(buf.len()).saturating_sub(from)).map_err(|e| e.to_string())?;
        let mut undef = vec![false; data.len()];
        buf.undefined_mask(from, &mut undef);
        let g = self.meta.group.max(1);
        let mut s = String::new();
        let mut row = from;
        while row < to {
            // 숫자는 원래 자릿수로, 나머지 칸은 공백으로 채워 머리글과 맞춘다
            let mut off_s = format!("{:<w$}", self.meta.base.format(row, self.num_digits), w = self.off_digits);
            let mut hex_parts: Vec<(String, bool)> = Vec::new(); // (텍스트, 교대 색)
            let mut txt = String::new();
            for i in 0..bpr {
                let o = row + i;
                let idx = (o - from) as usize;
                let inside = o >= self.meta.start && o < self.meta.end && idx < data.len() && !undef[idx];
                let alt = (i as usize / g) % 2 == 1;
                let sep = if i > 0 && i as usize % g == 0 { " " } else { "" };
                let h = if inside { self.hex2(data[idx]) } else { "  ".into() };
                hex_parts.push((format!("{sep}{h}"), alt));
                txt.push(if inside { self.table.display(data[idx]) } else { ' ' });
            }
            let txt = txt.trim_end().to_string();
            match self.fmt {
                Format::Editor | Format::Tex => {
                    let mut line = off_s.clone();
                    if self.meta.mode != DisplayMode::Text {
                        line.push(' ');
                        line += &hex_parts.iter().map(|p| p.0.as_str()).collect::<String>();
                    }
                    if self.meta.mode != DisplayMode::Hex {
                        line += "  ";
                        line += &txt;
                    }
                    s += line.trim_end();
                    s += "\r\n";
                }
                Format::Html => {
                    s += &format!("<span class=\"off\">{off_s}</span>");
                    if self.meta.mode != DisplayMode::Text {
                        s.push(' ');
                        for (h, alt) in &hex_parts {
                            if *alt {
                                s += &format!("<span class=\"alt\">{h}</span>");
                            } else {
                                s += h;
                            }
                        }
                    }
                    if self.meta.mode != DisplayMode::Hex {
                        s += &format!("  <span class=\"txt\">{}</span>", html_escape(&txt));
                    }
                    s += "\r\n";
                }
                Format::Rtf => {
                    off_s = rtf_escape(&off_s);
                    s += &format!("\\cf1 {off_s}\\cf2 ");
                    if self.meta.mode != DisplayMode::Text {
                        s.push(' ');
                        for (h, alt) in &hex_parts {
                            if *alt {
                                s += &format!("\\cf1 {h}\\cf2 ");
                            } else {
                                s += h;
                            }
                        }
                    }
                    if self.meta.mode != DisplayMode::Hex {
                        s += "  ";
                        s += &rtf_escape(&txt);
                    }
                    s += "\\par\r\n";
                }
                _ => {}
            }
            row += bpr;
        }
        out.extend_from_slice(s.as_bytes());
        let n = to - from;
        self.pos = to;
        Ok(n.max(1))
    }
}

fn srec_line(ty: u8, addr: u64, aw: usize, data: &[u8]) -> String {
    let count = aw + data.len() + 1;
    let mut sum: u32 = count as u32;
    let mut s = format!("S{ty}{count:02X}");
    for i in (0..aw).rev() {
        let b = (addr >> (8 * i)) as u8;
        sum += b as u32;
        s += &format!("{b:02X}");
    }
    for &b in data {
        sum += b as u32;
        s += &format!("{b:02X}");
    }
    s += &format!("{:02X}\r\n", !(sum as u8));
    s
}

fn ihex_line(addr: u16, ty: u8, data: &[u8]) -> String {
    let mut sum: u32 = data.len() as u32 + (addr >> 8) as u32 + (addr & 0xFF) as u32 + ty as u32;
    let mut s = format!(":{:02X}{addr:04X}{ty:02X}", data.len());
    for &b in data {
        sum += b as u32;
        s += &format!("{b:02X}");
    }
    s += &format!("{:02X}\r\n", (sum as u8).wrapping_neg());
    s
}

fn html_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o += "&amp;",
            '<' => o += "&lt;",
            '>' => o += "&gt;",
            '"' => o += "&quot;",
            c => o.push(c),
        }
    }
    o
}

fn rtf_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '{' | '}' => {
                o.push('\\');
                o.push(c);
            }
            c if (c as u32) < 0x80 => o.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    o += &format!("\\u{}?", *u as i16);
                }
            }
        }
    }
    o
}

// ── 가져오기 ──────────────────────────────────────

/// 가져올 수 있는 형식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFormat {
    SRecord,
    IntelHex,
    /// 확장 Tektronix 16진 형식 (HxD 메뉴 이름 "ETL Extended")
    TekExtended,
}

impl ImportFormat {
    pub fn label(self) -> &'static str {
        match self {
            ImportFormat::SRecord => "Motorola S-Record",
            ImportFormat::IntelHex => "Intel Hex",
            ImportFormat::TekExtended => "ETL Extended",
        }
    }
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            ImportFormat::SRecord => &["s19", "s28", "s37", "mot", "srec", "s", "sx", "exo"],
            ImportFormat::IntelHex => &["hex", "ihx", "ihex", "h86", "a43"],
            ImportFormat::TekExtended => &["tek", "tex", "xtek", "hex"],
        }
    }
}

fn hex_bytes(s: &str, line: usize) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return Err(tf!("{line}번째 줄: 16진수 자릿수가 올바르지 않습니다.", "Line {line}: invalid number of hex digits."));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| tf!("{line}번째 줄: 16진수가 아닌 문자가 있습니다.", "Line {line}: contains non-hex characters.")))
        .collect()
}

/// (주소, 데이터) 기록들을 주소순으로 합친다. 겹치면 파일에서 나중에 나온 기록이 이긴다.
/// 기록을 파일 순서대로 겹치지 않는 구간들(시작 주소 → 데이터)에 덮어쓴다. 보통처럼 주소가
/// 이어지는 기록은 앞 구간 끝에 덧붙이기만 하므로(Vec를 옮길 뿐 복사하지 않음) 빠르다.
fn merge_records(recs: Vec<(u64, Vec<u8>)>) -> Vec<(u64, Vec<u8>)> {
    use std::collections::BTreeMap;
    use std::ops::Bound::{Excluded, Included};
    let mut map: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    for (addr, data) in recs {
        if data.is_empty() {
            continue;
        }
        let end = addr + data.len() as u64;
        // 새 기록과 겹치거나 맞닿는 구간들
        let mut keys: Vec<u64> = Vec::new();
        if let Some((&k, v)) = map.range(..=addr).next_back() {
            if k + v.len() as u64 >= addr {
                keys.push(k);
            }
        }
        keys.extend(map.range((Excluded(addr), Included(end))).map(|(&k, _)| k));
        let Some(&first) = keys.first() else {
            map.insert(addr, data);
            continue;
        };
        let start = first.min(addr);
        let mut base = if first <= addr { map.remove(&first).unwrap() } else { Vec::new() };
        for k in keys.into_iter().skip(usize::from(first <= addr)) {
            // 구간끼리는 겹치지 않고, 그 사이 빈틈은 새 기록이 덮는다
            let seg = map.remove(&k).unwrap();
            let at = (k - start) as usize;
            if base.len() < at + seg.len() {
                base.resize(at + seg.len(), 0);
            }
            base[at..at + seg.len()].copy_from_slice(&seg);
        }
        let at = (addr - start) as usize;
        if base.len() < at + data.len() {
            base.resize(at + data.len(), 0);
        }
        base[at..at + data.len()].copy_from_slice(&data);
        map.insert(start, base);
    }
    map.into_iter().collect()
}
pub fn import(fmt: ImportFormat, text: &str) -> Result<Vec<(u64, Vec<u8>)>, String> {
    let recs = match fmt {
        ImportFormat::SRecord => parse_srec(text)?,
        ImportFormat::IntelHex => parse_ihex(text)?,
        ImportFormat::TekExtended => parse_tek(text)?,
    };
    if recs.iter().all(|r| r.1.is_empty()) {
        return Err(t!("데이터 레코드가 없습니다.", "No data records.").into());
    }
    Ok(merge_records(recs))
}

fn parse_srec(text: &str) -> Result<Vec<(u64, Vec<u8>)>, String> {
    let mut recs = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let ln = i + 1;
        let l = raw.trim();
        if l.is_empty() {
            continue;
        }
        let b = l.as_bytes();
        // 아래에서 바이트 위치로 자르므로 ASCII가 아니면 여기서 거른다 (아니면 글자 중간을 잘라 멈춘다)
        if !l.is_ascii() || b[0] != b'S' && b[0] != b's' || l.len() < 4 {
            return Err(tf!("{ln}번째 줄: S-Record 형식이 아닙니다.", "Line {ln}: not an S-Record."));
        }
        let ty = b[1];
        let bytes = hex_bytes(&l[2..], ln)?;
        let count = bytes[0] as usize;
        if count + 1 != bytes.len() {
            return Err(tf!("{ln}번째 줄: 바이트 수가 맞지 않습니다.", "Line {ln}: byte count does not match."));
        }
        let sum: u32 = bytes[..bytes.len() - 1].iter().map(|&x| x as u32).sum();
        if !(sum as u8) != bytes[bytes.len() - 1] {
            return Err(tf!("{ln}번째 줄: 체크섬이 틀립니다.", "Line {ln}: wrong checksum."));
        }
        let aw = match ty {
            b'0' | b'1' | b'5' | b'9' => 2,
            b'2' | b'6' | b'8' => 3,
            b'3' | b'7' => 4,
            _ => return Err(tf!("{ln}번째 줄: 알 수 없는 레코드 S{}", "Line {ln}: unknown record S{}", ty as char)),
        };
        if count < aw + 1 {
            return Err(tf!("{ln}번째 줄: 레코드가 너무 짧습니다.", "Line {ln}: record too short."));
        }
        if matches!(ty, b'1' | b'2' | b'3') {
            let addr = bytes[1..1 + aw].iter().fold(0u64, |a, &x| (a << 8) | x as u64);
            recs.push((addr, bytes[1 + aw..bytes.len() - 1].to_vec()));
        }
    }
    Ok(recs)
}

fn parse_ihex(text: &str) -> Result<Vec<(u64, Vec<u8>)>, String> {
    let mut recs = Vec::new();
    let mut base = 0u64;
    for (i, raw) in text.lines().enumerate() {
        let ln = i + 1;
        let l = raw.trim();
        if l.is_empty() {
            continue;
        }
        let Some(body) = l.strip_prefix(':') else {
            return Err(tf!("{ln}번째 줄: ':'로 시작하지 않습니다.", "Line {ln}: does not start with ':'."));
        };
        let bytes = hex_bytes(body, ln)?;
        if bytes.len() < 5 || bytes[0] as usize + 5 != bytes.len() {
            return Err(tf!("{ln}번째 줄: 바이트 수가 맞지 않습니다.", "Line {ln}: byte count does not match."));
        }
        let sum: u32 = bytes.iter().map(|&x| x as u32).sum();
        if sum as u8 != 0 {
            return Err(tf!("{ln}번째 줄: 체크섬이 틀립니다.", "Line {ln}: wrong checksum."));
        }
        let addr = u16::from_be_bytes([bytes[1], bytes[2]]) as u64;
        let data = &bytes[4..bytes.len() - 1];
        match bytes[3] {
            0 => recs.push((base + addr, data.to_vec())),
            1 => break,
            2 if data.len() == 2 => base = (u16::from_be_bytes([data[0], data[1]]) as u64) << 4,
            4 if data.len() == 2 => base = (u16::from_be_bytes([data[0], data[1]]) as u64) << 16,
            3 | 5 => {}
            t => return Err(tf!("{ln}번째 줄: 알 수 없는 레코드 형식 {t:02X}", "Line {ln}: unknown record type {t:02X}")),
        }
    }
    Ok(recs)
}

/// 확장 Tektronix: `%` 길이(2) 형식(1) 체크섬(2) 주소길이(1) 주소 데이터.
fn parse_tek(text: &str) -> Result<Vec<(u64, Vec<u8>)>, String> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'0'..=b'9' => Some((c - b'0') as u32),
            b'A'..=b'Z' => Some((c - b'A') as u32 + 10),
            b'$' => Some(36),
            b'%' => Some(37),
            b'.' => Some(38),
            b'_' => Some(39),
            b'a'..=b'z' => Some((c - b'a') as u32 + 40),
            _ => None,
        }
    }
    let mut recs = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let ln = i + 1;
        let l = raw.trim();
        if l.is_empty() {
            continue;
        }
        let b = l.as_bytes();
        if !l.is_ascii() || b[0] != b'%' || b.len() < 7 {
            return Err(tf!("{ln}번째 줄: 확장 Tektronix 형식이 아닙니다.", "Line {ln}: not an extended Tektronix record."));
        }
        let len = usize::from_str_radix(&l[1..3], 16).map_err(|_| tf!("{ln}번째 줄: 길이가 올바르지 않습니다.", "Line {ln}: invalid length."))?;
        if len != b.len() - 1 {
            return Err(tf!("{ln}번째 줄: 길이가 맞지 않습니다.", "Line {ln}: length does not match."));
        }
        let ty = b[3];
        let ck = u8::from_str_radix(&l[4..6], 16).map_err(|_| tf!("{ln}번째 줄: 체크섬이 올바르지 않습니다.", "Line {ln}: invalid checksum."))?;
        let mut sum = 0u32;
        for (k, &c) in b.iter().enumerate().skip(1) {
            if k == 4 || k == 5 {
                continue;
            }
            sum += val(c).ok_or_else(|| tf!("{ln}번째 줄: 잘못된 문자", "Line {ln}: invalid character"))?;
        }
        if sum as u8 != ck {
            return Err(tf!("{ln}번째 줄: 체크섬이 틀립니다.", "Line {ln}: wrong checksum."));
        }
        if ty == b'6' {
            let aw = match val(b[6]) {
                Some(0) => 16,
                Some(n) if n <= 15 => n as usize,
                _ => return Err(tf!("{ln}번째 줄: 주소 길이가 올바르지 않습니다.", "Line {ln}: invalid address length.")),
            };
            if b.len() < 7 + aw {
                return Err(tf!("{ln}번째 줄: 레코드가 너무 짧습니다.", "Line {ln}: record too short."));
            }
            let addr = u64::from_str_radix(&l[7..7 + aw], 16).map_err(|_| tf!("{ln}번째 줄: 주소가 올바르지 않습니다.", "Line {ln}: invalid address."))?;
            recs.push((addr, hex_bytes(&l[7 + aw..], ln)?));
        } else if ty == b'8' {
            break;
        }
    }
    Ok(recs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::Encoding;

    fn meta(start: u64, end: u64) -> Meta {
        Meta { name: "C:\\x\\a.bin".into(), date: "2026-12-15 00:00:00".into(), start, end, base: OffsetBase::Hex, bytes_per_row: 16, group: 1, mode: DisplayMode::HexAndText, upper: true }
    }

    fn run(fmt: Format, buf: &mut PieceTable, opts: Opts) -> String {
        let m = meta(0, buf.len());
        let mut e = Exporter::new(fmt, m, opts, CharTable::new(Encoding::Ansi), buf).unwrap();
        String::from_utf8(e.run_all(buf).unwrap()).unwrap()
    }

    #[test]
    fn ihex_and_srec_roundtrip_with_gaps() {
        let segs = vec![(0x10u64, (0..40u8).collect::<Vec<_>>()), (0x1_FFF0, vec![0xAA; 0x30])];
        let mut buf = PieceTable::from_segments(&segs);
        for (f, imp) in [(Format::IHex32, ImportFormat::IntelHex), (Format::IHex20, ImportFormat::IntelHex), (Format::S28, ImportFormat::SRecord), (Format::S37, ImportFormat::SRecord)] {
            let text = run(f, &mut buf, Opts::default());
            let back = import(imp, &text).unwrap();
            assert_eq!(back, segs, "{f:?}\n{text}");
        }
        // 16비트·S19 범위 초과
        assert!(Exporter::new(Format::IHex16, meta(0, buf.len()), Opts::default(), CharTable::new(Encoding::Ansi), &buf).is_err());
    }

    #[test]
    fn known_records() {
        let mut buf = PieceTable::from_segments(&[(0, b"Hi".to_vec())]);
        let t = run(Format::IHex16, &mut buf, Opts::default());
        assert_eq!(t, ":0200000048694D\r\n:00000001FF\r\n");
        let t = run(Format::S19, &mut buf, Opts::default());
        let l: Vec<&str> = t.lines().collect();
        assert_eq!(&l[1..], ["S1050000486949", "S5030001FB", "S9030000FC"]);
        assert!(l[0].starts_with("S008000061"), "{}", l[0]); // "a.bin"
    }

    #[test]
    fn source_code() {
        let mut buf = PieceTable::from_segments(&[(0, vec![1, 2, 3, 0xFF])]);
        let o = Opts { src_bytes_per_line: 3, ..Opts::default() };
        let c = run(Format::C, &mut buf, o);
        assert!(c.ends_with("unsigned char rawData[4] = {\r\n\t0x01, 0x02, 0x03,\r\n\t0xFF\r\n};\r\n"), "{c}");
        let p = run(Format::Pascal, &mut buf, o);
        assert!(p.ends_with("array[0..3] of Byte = (\r\n\t$01, $02, $03,\r\n\t$FF\r\n);\r\n"), "{p}");
        let v = run(Format::VbNet, &mut buf, o);
        assert!(v.ends_with("= { _\r\n\t&H01, &H02, &H03, _\r\n\t&HFF _\r\n}\r\n"), "{v}");
        let pb = run(Format::PureBasic, &mut buf, o);
        assert!(pb.ends_with("  rawData:\r\n  Data.a $01, $02, $03\r\n  Data.a $FF\r\nEndDataSection\r\n"), "{pb}");
        let h = run(Format::HexValues, &mut buf, o);
        assert_eq!(h, "01 02 03 FF");
    }

    #[test]
    fn editor_view() {
        let mut buf = PieceTable::from_segments(&[(0, b"ABCDEFGHIJKLMNOPQR".to_vec())]);
        let t = run(Format::Editor, &mut buf, Opts::default());
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines[0], "Offset(h) 00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F  Decoded text");
        assert_eq!(lines[1], "00000000  41 42 43 44 45 46 47 48 49 4A 4B 4C 4D 4E 4F 50  ABCDEFGHIJKLMNOP");
        assert_eq!(lines[2], "00000010  51 52                                            QR");
        // 머리글의 첫 바이트 열과 데이터의 첫 바이트가 같은 칸에서 시작한다
        assert_eq!(lines[0].find("00 01"), lines[1].find("41 42"));
    }

    /// Text export in every encoding: one character per byte, line breaks kept where the
    /// encoding has them, and the printable characters match the text column.
    #[test]
    fn text_export_every_encoding() {
        let all: Vec<u8> = (0..=255).collect();
        for enc in Encoding::ALL {
            let mut buf = PieceTable::from_segments(&[(0, all.clone())]);
            let m = meta(0, 256);
            let table = CharTable::new(enc);
            let mut e = Exporter::new(Format::Text, m, Opts::default(), table.clone(), &buf).unwrap();
            let s = String::from_utf8(e.run_all(&mut buf).unwrap()).unwrap();
            let chars: Vec<char> = s.chars().collect();
            assert_eq!(chars.len(), 256, "{enc:?}");
            for b in 0..=255u8 {
                let c = chars[b as usize];
                match table.raw[b as usize] {
                    Some(r) if r.is_control() => assert_eq!(c, r, "{enc:?} {b:02X}"),
                    _ => assert_eq!(c, table.display(b), "{enc:?} {b:02X}"),
                }
            }
            let nl = if enc == Encoding::Ebcdic { 0x25 } else { 0x0A };
            assert_eq!(chars[nl], '\n', "{enc:?}");
        }
    }

    #[test]
    fn overlapping_records_later_wins() {
        // 파일 순서: 짧은 기록(0x12)이 먼저, 긴 기록(0x10)이 나중 → 나중 것이 이긴다
        let m = merge_records(vec![(0x12, vec![0xAA, 0xAA]), (0x10, vec![1, 2, 3, 4, 5, 6])]);
        assert_eq!(m, vec![(0x10, vec![1, 2, 3, 4, 5, 6])]);
        // 반대 순서면 짧은 기록이 덮는다
        let m = merge_records(vec![(0x10, vec![1, 2, 3, 4, 5, 6]), (0x12, vec![0xAA, 0xAA])]);
        assert_eq!(m, vec![(0x10, vec![1, 2, 0xAA, 0xAA, 5, 6])]);
        // 여러 구간을 한 기록이 잇고, 맞닿은 기록은 합치고, 떨어진 것은 따로
        let m = merge_records(vec![(0, vec![1, 1]), (4, vec![2, 2]), (8, vec![3]), (1, vec![9, 9, 9, 9, 9]), (9, vec![4]), (20, vec![5])]);
        assert_eq!(m, vec![(0, vec![1, 9, 9, 9, 9, 9]), (8, vec![3, 4]), (20, vec![5])]);
    }

    #[test]
    fn import_rejects_non_ascii_without_panicking() {
        assert!(import(ImportFormat::SRecord, "S가나다라\n").is_err());
        assert!(import(ImportFormat::TekExtended, "%가나다라마\n").is_err());
        assert!(import(ImportFormat::IntelHex, ":가나\n").is_err());
    }

    #[test]
    fn tek_import() {
        // 데이터 레코드를 직접 만들어 체크섬 검증
        let body = "6xx4100048656C6C6F"; // 형식 6, 체크섬 자리 xx, 주소 길이 4, 주소 1000, "Hello"
        let val = |c: char| c.to_digit(16).unwrap();
        let mut rec = format!("{:02X}{}", body.len() + 2, body);
        let sum: u32 = rec.chars().enumerate().filter(|(k, _)| *k != 3 && *k != 4).map(|(_, c)| val(if c == 'x' { '0' } else { c })).sum();
        rec = rec.replacen("xx", &format!("{:02X}", sum as u8), 1);
        let text = format!("%{rec}\n%0781010\n");
        let segs = import(ImportFormat::TekExtended, &text).unwrap();
        assert_eq!(segs, vec![(0x1000, b"Hello".to_vec())]);
    }
}
