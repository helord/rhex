//! 열린 문서 하나의 상태와 편집 동작(화면과 무관한 부분).

use crate::buffer::PieceTable;
use crate::source::{DataSource, EmptySource, FileSource};
use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Hex,
    Text,
}

pub struct Document {
    pub buf: PieceTable,
    pub path: Option<PathBuf>,
    pub title: String,
    /// 캐럿 위치 (0..=len). len이면 파일 끝 뒤(추가 입력 위치).
    pub caret: u64,
    /// 16진 열에서 0 = 상위 니블, 1 = 하위 니블
    pub nibble: u8,
    /// 선택 기준점. 선택 영역은 [min(anchor, caret), max(anchor, caret)).
    pub anchor: Option<u64>,
    pub column: Column,
    pub insert_mode: bool,
    pub readonly: bool,
    pub top_row: u64,
    pub scroll_accum: f32,
    /// Horizontal scroll position of the hex view in pixels
    pub scroll_x: f32,
    /// Imported document: undefined gaps are folded (and folds that are no longer undefined are dropped)
    pub fold_undefined: bool,
    /// Stable id for window state (indices shift when documents close)
    pub uid: u64,
    pub bookmarks: [Option<u64>; 10],
    pub want_caret_visible: bool,
    /// 디스크·RAM 문서의 이름(\\.\PhysicalDrive1, 프로세스 이름 등). 파일이면 None.
    pub device: Option<String>,
    /// 접어 둔 구간 (정렬된 원래 범위)
    pub folds: Vec<(u64, u64)>,
    /// 다음 화면에서 캐럿 행을 맨 위로 (섹터 이동)
    pub caret_to_top: bool,
}

impl Document {
    fn with_source(src: Box<dyn DataSource>, path: Option<PathBuf>, title: String) -> Self {
        Self {
            buf: PieceTable::new(src),
            path,
            title,
            caret: 0,
            nibble: 0,
            anchor: None,
            column: Column::Hex,
            insert_mode: false,
            readonly: false,
            top_row: 0,
            scroll_accum: 0.0,
            scroll_x: 0.0,
            fold_undefined: false,
            uid: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            bookmarks: [None; 10],
            want_caret_visible: false,
            device: None,
            folds: Vec::new(),
            caret_to_top: false,
        }
    }

    pub fn new_untitled(n: usize) -> Self {
        let mut d = Self::with_source(Box::new(EmptySource), None, tf!("제목 없음 {n}", "Untitled {n}"));
        // 빈 파일은 덮어쓰기 모드로 칠 곳이 없으므로 삽입 모드로 시작
        d.insert_mode = true;
        d
    }

    /// 가져오기 등으로 만든 피스 테이블을 제목 없는 문서로.
    pub fn from_table(buf: PieceTable, title: String) -> Self {
        let mut d = Self::with_source(Box::new(EmptySource), None, title);
        d.buf = buf;
        d
    }

    /// 디스크·프로세스 메모리 같은 크기 고정 소스를 연다.
    pub fn open_device(src: Box<dyn DataSource>, name: String, title: String) -> Self {
        let ro = src.read_only();
        let folds = src.foldable();
        let mut d = Self::with_source(src, None, title);
        d.device = Some(name);
        d.readonly = ro;
        d.folds = folds;
        d
    }

    /// 디스크 이미지(섹터 단위 표시)로 파일을 연다.
    pub fn open_image(path: &Path, sector: u32) -> io::Result<Self> {
        let src = FileSource::open_image(path, sector)?;
        let title = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Self::with_source(Box::new(src), Some(path.to_path_buf()), title))
    }

    /// 크기를 바꿀 수 없는 문서(디스크·RAM): 삽입·삭제 불가, 덮어쓰기만.
    pub fn fixed(&self) -> bool {
        self.buf.source.fixed_size()
    }

    pub fn open_file(path: &Path) -> io::Result<Self> {
        let src = FileSource::open(path)?;
        let title = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Self::with_source(Box::new(src), Some(path.to_path_buf()), title))
    }

    pub fn len(&self) -> u64 {
        self.buf.len()
    }

    pub fn is_modified(&self) -> bool {
        self.buf.is_modified()
    }

    pub fn selection(&self) -> Option<(u64, u64)> {
        let a = self.anchor?;
        let (s, e) = if a < self.caret { (a, self.caret) } else { (self.caret, a) };
        let e = e.min(self.len());
        (s < e).then_some((s, e))
    }

    /// 선택 영역이 있으면 그 범위, 없으면 캐럿의 1바이트.
    pub fn selection_or_caret(&self) -> (u64, u64) {
        self.selection().unwrap_or((self.caret, (self.caret + 1).min(self.len())))
    }

    pub fn set_caret(&mut self, pos: u64, extend: bool) {
        let pos = pos.min(self.len());
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
        } else {
            self.anchor = None;
        }
        self.caret = pos;
        self.nibble = 0;
        self.want_caret_visible = true;
    }

    pub fn select(&mut self, start: u64, end: u64) {
        let len = self.len();
        self.anchor = Some(start.min(len));
        self.caret = end.min(len);
        self.nibble = 0;
        self.want_caret_visible = true;
    }

    pub fn select_all(&mut self) {
        self.select(0, self.len());
    }

    pub fn can_edit(&self) -> bool {
        !self.readonly
    }

    fn delete_selection_inner(&mut self) -> bool {
        if let Some((s, e)) = self.selection() {
            let before = self.caret;
            self.buf.replace(s, e - s, &[], before, s);
            self.caret = s;
            self.anchor = None;
            self.nibble = 0;
            true
        } else {
            false
        }
    }

    /// 16진 숫자 하나 입력.
    pub fn type_hex(&mut self, digit: u8) {
        if !self.can_edit() {
            return;
        }
        let fixed = self.fixed();
        if fixed {
            // 크기 고정: 선택이 있으면 그 시작부터 덮어쓴다
            if let Some((s, _)) = self.selection() {
                self.caret = s;
                self.nibble = 0;
            }
            self.anchor = None;
            if self.caret >= self.len() {
                return;
            }
        }
        self.buf.begin_group();
        let had_sel = !fixed && self.delete_selection_inner();
        self.anchor = None;
        let pos = self.caret;
        let len = self.len();
        let before = pos;
        if self.nibble == 0 {
            let insert = !fixed && (self.insert_mode || had_sel || pos >= len);
            if insert {
                self.buf.replace(pos, 0, &[digit << 4], before, pos);
            } else {
                let old = self.byte_at(pos);
                self.buf.replace(pos, 1, &[(digit << 4) | (old & 0x0F)], before, pos);
            }
            self.nibble = 1;
        } else {
            let old = self.byte_at(pos);
            self.buf.replace(pos, 1, &[(old & 0xF0) | digit], before, pos + 1);
            self.caret = pos + 1;
            self.nibble = 0;
        }
        self.buf.end_group();
        self.want_caret_visible = true;
    }

    /// 텍스트 열에서 문자 한 바이트 입력.
    pub fn type_byte(&mut self, b: u8) {
        if !self.can_edit() {
            return;
        }
        let fixed = self.fixed();
        if fixed {
            if let Some((s, _)) = self.selection() {
                self.caret = s;
            }
            self.anchor = None;
            if self.caret >= self.len() {
                return;
            }
        }
        self.buf.begin_group();
        let had_sel = !fixed && self.delete_selection_inner();
        self.anchor = None;
        let pos = self.caret;
        let del = if !fixed && (self.insert_mode || had_sel || pos >= self.len()) { 0 } else { 1 };
        self.buf.replace(pos, del, &[b], pos, pos + 1);
        self.buf.end_group();
        self.caret = pos + 1;
        self.nibble = 0;
        self.want_caret_visible = true;
    }

    fn byte_at(&mut self, pos: u64) -> u8 {
        let mut b = [0u8];
        let _ = self.buf.read(pos, &mut b);
        b[0]
    }

    /// Delete: 선택 영역 또는 캐럿 위치 바이트 삭제.
    pub fn delete_forward(&mut self) {
        if !self.can_edit() || self.fixed() {
            return;
        }
        if !self.delete_selection_inner() && self.caret < self.len() {
            let p = self.caret;
            self.buf.replace(p, 1, &[], p, p);
            self.nibble = 0;
        }
        self.want_caret_visible = true;
    }

    /// Backspace: 선택 영역 또는 캐럿 앞 바이트 삭제.
    pub fn delete_backward(&mut self) {
        if !self.can_edit() || self.fixed() {
            return;
        }
        if !self.delete_selection_inner() && self.caret > 0 {
            let p = self.caret - 1;
            self.buf.replace(p, 1, &[], self.caret, p);
            self.caret = p;
            self.nibble = 0;
        }
        self.want_caret_visible = true;
    }

    pub fn delete_selection(&mut self) -> bool {
        if !self.can_edit() || self.fixed() {
            return false;
        }
        let r = self.delete_selection_inner();
        self.want_caret_visible = true;
        r
    }

    /// 붙여넣기(삽입): 선택 영역을 지우고 그 자리에 넣는다.
    pub fn paste_insert(&mut self, data: &[u8]) {
        if !self.can_edit() || data.is_empty() {
            return;
        }
        if self.fixed() {
            return self.paste_overwrite(data);
        }
        self.buf.begin_group();
        self.delete_selection_inner();
        let p = self.caret;
        self.buf.replace(p, 0, data, p, p + data.len() as u64);
        self.buf.end_group();
        self.select(p, p + data.len() as u64);
    }

    /// 붙여넣기(덮어쓰기): 캐럿(또는 선택 시작)부터 덮어쓰고, 끝을 넘으면 늘린다.
    pub fn paste_overwrite(&mut self, data: &[u8]) {
        if !self.can_edit() || data.is_empty() {
            return;
        }
        let p = self.selection().map(|s| s.0).unwrap_or(self.caret);
        // 크기 고정이면 끝을 넘는 부분은 버린다
        let data = if self.fixed() { &data[..(data.len() as u64).min(self.len().saturating_sub(p)) as usize] } else { data };
        if data.is_empty() {
            return;
        }
        let over = (data.len() as u64).min(self.len() - p);
        self.buf.replace(p, over, data, self.caret, p + data.len() as u64);
        self.select(p, p + data.len() as u64);
    }

    /// 지정 위치에 바이트 삽입.
    pub fn insert_at(&mut self, pos: u64, data: &[u8]) {
        if !self.can_edit() || data.is_empty() || self.fixed() {
            return;
        }
        let pos = pos.min(self.len());
        self.buf.replace(pos, 0, data, self.caret, pos + data.len() as u64);
        self.select(pos, pos + data.len() as u64);
    }

    /// 범위를 같은 길이의 데이터로 덮어쓴다.
    /// 큰 클립보드 데이터(임시 파일) 붙여넣기. 크기 고정이면 끝을 넘는 부분은 버린다.
    pub fn paste_ext(&mut self, ext: &std::sync::Arc<crate::extfile::ExtFile>, overwrite: bool) {
        let n = ext.len();
        if !self.can_edit() || n == 0 {
            return;
        }
        let overwrite = overwrite || self.fixed();
        self.buf.begin_group();
        if !overwrite {
            self.delete_selection_inner();
        }
        let p = if overwrite { self.selection().map(|s| s.0).unwrap_or(self.caret) } else { self.caret };
        let n = if self.fixed() { n.min(self.len().saturating_sub(p)) } else { n };
        if n > 0 {
            let del = if overwrite { n.min(self.len() - p) } else { 0 };
            self.buf.replace_with_ext(p, del, ext, 0, n, self.caret, p + n);
        }
        self.buf.end_group();
        if n > 0 {
            self.select(p, p + n);
        }
    }

    pub fn overwrite_range(&mut self, start: u64, data: &[u8]) {
        if !self.can_edit() || data.is_empty() {
            return;
        }
        let over = (data.len() as u64).min(self.len() - start);
        let data = if self.fixed() { &data[..over as usize] } else { data };
        self.buf.replace(start, over, data, self.caret, self.caret);
    }

    pub fn undo(&mut self) {
        if let Some(c) = self.buf.undo() {
            self.anchor = None;
            self.caret = c.min(self.len());
            self.nibble = 0;
            self.want_caret_visible = true;
        }
    }

    pub fn redo(&mut self) {
        if let Some(c) = self.buf.redo() {
            self.anchor = None;
            self.caret = c.min(self.len());
            self.nibble = 0;
            self.want_caret_visible = true;
        }
    }

    pub fn read_range(&mut self, start: u64, end: u64) -> io::Result<Vec<u8>> {
        self.buf.read_vec(start, end.saturating_sub(start))
    }

    /// 파일로 저장. 같은 파일이고 길이가 그대로면 바뀐 부분만 제자리에 쓴다.
    pub fn save_to(&mut self, path: &Path, make_backup: bool) -> io::Result<()> {
        let same = match self.buf.source.path() {
            Some(p) => same_file(p, path),
            None => false,
        };
        if make_backup && path.exists() {
            let mut bak = path.as_os_str().to_owned();
            bak.push(".bak");
            self.buf.source.release();
            fs::copy(path, PathBuf::from(bak))?;
        }
        if same && self.buf.is_in_place() {
            self.buf.source.release();
            let mut f = OpenOptions::new().write(true).open(path)?;
            let mut chunk = Vec::new();
            for (off, len) in self.buf.changed_runs() {
                f.seek(SeekFrom::Start(off))?;
                let mut pos = off;
                while pos < off + len {
                    let n = (off + len - pos).min(1 << 20) as usize;
                    chunk.resize(n, 0);
                    self.buf.read(pos, &mut chunk)?;
                    f.write_all(&chunk)?;
                    pos += n as u64;
                }
            }
            f.flush()?;
            drop(f);
            self.buf.source.invalidate();
        } else {
            let mut tmp = path.as_os_str().to_owned();
            tmp.push(".rhex-tmp");
            let tmp = PathBuf::from(tmp);
            self.write_all_to(&tmp)?;
            self.buf.source.release();
            if let Err(e) = fs::rename(&tmp, path) {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
            self.buf.source = Box::new(FileSource::open(path)?);
        }
        self.buf.reset_to_source();
        self.path = Some(path.to_path_buf());
        self.title = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.caret = self.caret.min(self.len());
        self.anchor = self.anchor.map(|a| a.min(self.len()));
        Ok(())
    }

    /// 디스크·RAM 문서 저장: 바뀐 바이트만 원본에 직접 쓴다.
    pub fn save_device(&mut self) -> io::Result<()> {
        let runs = self.buf.changed_runs();
        self.buf.source.begin_write()?;
        let mut result = Ok(());
        let mut chunk = Vec::new();
        'runs: for (off, len) in runs {
            let mut pos = off;
            while pos < off + len {
                let n = (off + len - pos).min(1 << 20) as usize;
                chunk.resize(n, 0);
                // 바뀐 구간은 원본을 읽지 않는다(add 버퍼·임시 파일)
                let r = self.buf.read(pos, &mut chunk).and_then(|_| self.buf.source.write_at(pos, &chunk));
                if let Err(e) = r {
                    result = Err(io::Error::new(e.kind(), tf!("오프셋 {pos:X}h에 쓰지 못했습니다: {e}", "Could not write at offset {pos:X}h: {e}")));
                    break 'runs;
                }
                pos += n as u64;
            }
        }
        self.buf.source.end_write();
        self.buf.source.invalidate();
        if result.is_ok() {
            self.buf.reset_to_source();
        }
        result
    }

    /// 전체를 다른 파일로 (디스크·RAM 문서의 '다른 이름으로 저장' = 이미지 저장).
    pub fn write_all_to(&mut self, path: &Path) -> io::Result<()> {
        let mut f = fs::File::create(path)?;
        self.write_range_to(&mut f, 0, self.len())?;
        f.flush()
    }

    /// 범위를 다른 파일에 쓴다(선택 영역 저장 등).
    pub fn write_range_to(&mut self, out: &mut impl Write, start: u64, end: u64) -> io::Result<()> {
        const CHUNK: u64 = 1 << 20;
        let mut pos = start;
        let mut chunk = vec![0u8; CHUNK as usize];
        while pos < end {
            let n = CHUNK.min(end - pos) as usize;
            let got = self.buf.read(pos, &mut chunk[..n])?;
            if got == 0 {
                break;
            }
            out.write_all(&chunk[..got])?;
            pos += got as u64;
        }
        Ok(())
    }

    /// 원본을 다시 읽는다(편집 내용은 버림).
    pub fn reload(&mut self) {
        if self.fold_undefined {
            // 가져온 문서는 다시 읽을 원본이 없다: 빈틈만 다시 접는다
            self.folds = self.undefined_ranges();
            return;
        }
        if self.buf.source.path().is_none() && self.device.is_none() {
            return;
        }
        self.buf.source.invalidate();
        self.buf.reset_to_source();
        if self.device.is_some() {
            self.folds = self.buf.source.foldable();
        }
        self.caret = self.caret.min(self.len());
        self.anchor = None;
    }
}

impl Document {
    /// Undefined gaps (start, end), in order.
    pub fn undefined_ranges(&self) -> Vec<(u64, u64)> {
        let len = self.len();
        let mut out = Vec::new();
        let mut pos = 0;
        for (a, b) in self.buf.defined_runs(0, len) {
            if a > pos {
                out.push((pos, a));
            }
            pos = b;
        }
        if pos < len {
            out.push((pos, len));
        }
        out
    }

    /// Drop folds of an imported document whose range is no longer entirely undefined (after edits).
    pub fn prune_undefined_folds(&mut self) {
        if !self.fold_undefined || self.folds.is_empty() {
            return;
        }
        let len = self.len();
        let buf = &self.buf;
        self.folds.retain(|&(s, e)| e <= len && buf.defined_runs(s, e).is_empty());
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// 16진 문자열을 바이트로. 공백은 무시하고, 형식이 틀리면 None.
pub fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.is_empty() || digits.len() % 2 != 0 {
        return None;
    }
    Some(digits.chunks(2).map(|p| (p[0] << 4) | p[1]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_with(bytes: &[u8], name: &str) -> (Document, PathBuf) {
        let p = std::env::temp_dir().join(name);
        fs::write(&p, bytes).unwrap();
        (Document::open_file(&p).unwrap(), p)
    }

    #[test]
    fn large_paste_from_temp_file_saves_in_place() {
        let mut w = crate::extfile::ExtWriter::create().unwrap();
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        w.write(&big).unwrap();
        let ext = std::sync::Arc::new(w.finish().unwrap());
        let (mut d, p) = doc_with(&vec![0xEEu8; 4_000_000], "rhex_t_ext.bin");
        // 덮어쓰기 붙여넣기 → 제자리 저장 (바뀐 구간을 조각으로 나눠 쓴다)
        d.caret = 500_000;
        d.paste_ext(&ext, true);
        assert_eq!(d.selection(), Some((500_000, 3_500_000)));
        drop(ext);
        d.save_to(&p.clone(), false).unwrap();
        let out = fs::read(&p).unwrap();
        assert_eq!(out.len(), 4_000_000);
        assert!(out[..500_000].iter().all(|&b| b == 0xEE));
        assert_eq!(&out[500_000..3_500_000], &big[..]);
        assert!(out[3_500_000..].iter().all(|&b| b == 0xEE));
        let _ = fs::remove_file(p);
    }

    #[test]
    fn imported_gaps_fold_and_survive_refresh() {
        let buf = PieceTable::from_segments(&[(0x100, b"ab".to_vec()), (0x400, b"cd".to_vec())]);
        let mut d = Document::from_table(buf, "t".into());
        d.fold_undefined = true;
        d.folds = d.undefined_ranges();
        assert_eq!(d.folds, vec![(0, 0x100), (0x102, 0x400)]);
        // writing into a gap makes that fold stale
        d.buf.replace(0x200, 1, b"x", 0, 0);
        d.prune_undefined_folds();
        assert_eq!(d.folds, vec![(0, 0x100)]);
        // refresh has no file to read: data stays, gaps are folded again
        d.reload();
        assert_eq!(d.read_range(0x100, 0x102).unwrap(), b"ab");
        assert_eq!(d.folds, vec![(0, 0x100), (0x102, 0x200), (0x201, 0x400)]);
    }

    #[test]
    fn nibble_typing_then_text_then_undo() {
        let (mut d, p) = doc_with(&[0xAB, 0x65, 0x6C, 0x6C], "rhex_t1.bin");
        d.caret = 1;
        d.nibble = 1;
        d.type_hex(1);
        d.type_hex(1);
        d.column = Column::Text;
        d.type_byte(b'Z');
        let all = d.read_range(0, 4).unwrap();
        assert_eq!(all, vec![0xAB, 0x61, 0x5A, 0x6C]);
        d.undo();
        let all = d.read_range(0, 4).unwrap();
        assert_eq!(all, vec![0xAB, 0x61, 0x1C, 0x6C]);
        let _ = fs::remove_file(p);
    }

    #[test]
    fn save_with_insert_rewrites_file() {
        let (mut d, p) = doc_with(b"abcdef", "rhex_t2.bin");
        d.insert_mode = true;
        d.caret = 2;
        d.type_hex(1);
        d.type_hex(2);
        d.save_to(&p, false).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"ab\x12cdef");
        let _ = fs::remove_file(p);
    }
}
