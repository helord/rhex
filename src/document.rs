//! 열린 문서 하나의 상태와 편집 동작(화면과 무관한 부분).

use crate::buffer::{OldData, PieceTable};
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
    /// Where the hex view last drew its rows, so the notes panel can line up with them
    pub rows: crate::hexview::RowGeom,
    /// Horizontal scroll position of the hex view in pixels
    pub scroll_x: f32,
    /// While compared: length of the longer document, so that both views have the same rows to scroll
    pub scroll_len: u64,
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
    /// Size and last-write time of the file when this document last read or wrote it
    pub disk_stamp: Option<(u64, std::time::SystemTime)>,
}

/// A change to the file made by another program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskChange {
    Changed,
    Gone,
}

fn disk_stamp_of(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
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
            rows: Default::default(),
            scroll_x: 0.0,
            scroll_len: 0,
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
            disk_stamp: None,
        }
    }

    /// Remembers the file's size and write time as they are now.
    pub fn remember_disk(&mut self) {
        self.disk_stamp = if self.device.is_none() { self.path.as_deref().and_then(disk_stamp_of) } else { None };
    }

    /// Whether another program changed or removed the file since this document last read or wrote it.
    pub fn disk_change(&self) -> Option<DiskChange> {
        let seen = self.disk_stamp?;
        match disk_stamp_of(self.path.as_deref()?) {
            None => Some(DiskChange::Gone),
            Some(now) if now != seen => Some(DiskChange::Changed),
            _ => None,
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
        let mut d = Self::with_source(Box::new(src), Some(path.to_path_buf()), title);
        d.remember_disk();
        Ok(d)
    }

    /// 크기를 바꿀 수 없는 문서(디스크·RAM): 삽입·삭제 불가, 덮어쓰기만.
    pub fn fixed(&self) -> bool {
        self.buf.source.fixed_size()
    }

    pub fn open_file(path: &Path) -> io::Result<Self> {
        let src = FileSource::open(path)?;
        let title = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut d = Self::with_source(Box::new(src), Some(path.to_path_buf()), title);
        d.remember_disk();
        Ok(d)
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
            // Copy under a temporary name first: a copy that fails half way (disk full) must not
            // replace the previous good backup with a truncated one
            let mut part = bak.clone();
            part.push(".rhex-tmp");
            let part = PathBuf::from(part);
            if let Err(e) = fs::copy(path, &part).and_then(|_| fs::rename(&part, PathBuf::from(&bak))) {
                let _ = fs::remove_file(&part);
                return Err(e);
            }
        }
        if same && self.buf.is_in_place() {
            let runs = self.buf.changed_runs();
            // The bytes about to be overwritten, so undo can still go back past this save
            let old = self.buf.snapshot(&runs);
            self.buf.source.release();
            let mut f = OpenOptions::new().write(true).open(path)?;
            let mut chunk = Vec::new();
            let mut wrote = false;
            let mut write = || -> io::Result<()> {
                for &(off, len) in &runs {
                    f.seek(SeekFrom::Start(off))?;
                    let mut pos = off;
                    while pos < off + len {
                        let n = (off + len - pos).min(1 << 20) as usize;
                        chunk.resize(n, 0);
                        self.buf.read(pos, &mut chunk)?;
                        wrote = true;
                        f.write_all(&chunk)?;
                        pos += n as u64;
                    }
                }
                f.flush()
            };
            if let Err(e) = write() {
                drop(f);
                if wrote {
                    // Part of the file has the new bytes now. The edits are still shown as they
                    // are (a second save can finish the job), but the undo steps describe bytes
                    // that may have changed under them, so they go.
                    self.buf.source.invalidate();
                    self.buf.forget_history();
                    self.remember_disk();
                }
                return Err(e);
            }
            drop(f);
            self.buf.source.invalidate();
            match old {
                Ok(old) => self.buf.commit_save(old, None),
                Err(_) => self.buf.reset_to_source(),
            }
        } else {
            let mut tmp = path.as_os_str().to_owned();
            tmp.push(".rhex-tmp");
            let tmp = PathBuf::from(tmp);
            if let Err(e) = self.write_all_to(&tmp) {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
            self.buf.source.release();
            let kept = if path.exists() {
                // Keep the replaced file for undo, unless it is huge or the disk is getting full
                // (it stays on disk, hidden, until the document is closed)
                let old_len = self.buf.source.len();
                let keep = same && self.buf.kept_len() + old_len <= KEEP_LIMIT && room_to_keep(path, old_len);
                match replace_file(path, &tmp, keep) {
                    Ok(k) => k,
                    Err(ReplaceError { error, left }) => {
                        if same {
                            match left {
                                Left::Untouched => {}
                                // The original now has another name: read it there, so the screen
                                // and the undo steps stay right (the edits stay unsaved)
                                Left::Moved(orig) => match FileSource::open(&orig) {
                                    Ok(s) => self.buf.source = Box::new(s),
                                    Err(_) => {
                                        self.buf.source.invalidate();
                                        self.buf.forget_history();
                                    }
                                },
                                // The file is half overwritten; the complete new content, which is
                                // what the screen shows, is in `full`. Show that, unsaved, so a second
                                // save finishes the job. The undo steps went with the old bytes.
                                Left::Overwritten(full) => {
                                    match FileSource::open(&full) {
                                        Ok(s) => {
                                            self.buf.source = Box::new(s);
                                            self.buf.reset_to_source();
                                        }
                                        Err(_) => self.buf.source.invalidate(),
                                    }
                                    self.buf.forget_history();
                                }
                            }
                            self.remember_disk();
                        }
                        return Err(error);
                    }
                }
            } else {
                if let Err(e) = fs::rename(&tmp, path) {
                    let _ = fs::remove_file(&tmp);
                    return Err(e);
                }
                None
            };
            // A virus scanner may hold the new file for a moment: then it is opened on first read
            let opened = if fail_point(FailPoint::Open) { Err(io::Error::other("test: open fails")) } else { FileSource::open(path) };
            let opened = opened.or_else(|e| if fail_point(FailPoint::OpenLater) { Err(e) } else { FileSource::open_later(path) });
            let new: Box<dyn DataSource> = match opened {
                Ok(s) => Box::new(s),
                Err(e) => {
                    // Saved, but the new file cannot even be looked at. Keep showing the right bytes:
                    // the kept file is the original the pieces describe.
                    if same {
                        match kept {
                            Some(k) => self.buf.source = Box::new(k),
                            None => {
                                self.buf.source.invalidate();
                                self.buf.reset_to_source();
                            }
                        }
                    }
                    self.remember_disk();
                    return Err(io::Error::new(e.kind(), tf!("파일은 저장했지만 다시 열 수 없습니다: {e}", "The file was saved, but it cannot be opened again: {e}")));
                }
            };
            if !same {
                // Saved under another name: the original stays where it is, and undo reads it there
                let mut prev = std::mem::replace(&mut self.buf.source, Box::new(EmptySource));
                // Unless it is what an interrupted save of this file left (the original under its
                // backup name, or the complete new content): now that the save is done, keep it
                // hidden for undo only, gone when the document closes, like any replaced file
                let leftover = prev.path().filter(|p| p.as_os_str().to_string_lossy().starts_with(&format!("{}.rhex-", path.display()))).map(Path::to_path_buf);
                if let Some(p) = leftover {
                    prev.release();
                    if let Ok(k) = KeptFile::open(&p) {
                        prev = Box::new(k);
                    }
                }
                self.buf.commit_save(OldData::Whole(prev), Some(new));
            } else if let Some(k) = kept {
                self.buf.commit_save(OldData::Whole(Box::new(k)), Some(new));
            } else {
                self.buf.source = new;
                self.buf.reset_to_source();
            }
        }
        self.path = Some(path.to_path_buf());
        self.remember_disk();
        self.title = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.caret = self.caret.min(self.len());
        self.anchor = self.anchor.map(|a| a.min(self.len()));
        Ok(())
    }

    /// 디스크·RAM 문서 저장: 바뀐 바이트만 원본에 직접 쓴다.
    pub fn save_device(&mut self) -> io::Result<()> {
        let runs = self.buf.changed_runs();
        let old = self.buf.snapshot(&runs);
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
            match old {
                Ok(old) => self.buf.commit_save(old, None),
                Err(_) => self.buf.reset_to_source(),
            }
        }
        result
    }

    /// 전체를 다른 파일로 (디스크·RAM 문서의 '다른 이름으로 저장' = 이미지 저장).
    pub fn write_all_to(&mut self, path: &Path) -> io::Result<()> {
        let mut f = fs::File::create(path)?;
        self.write_range_to(&mut f, 0, self.len())?;
        f.flush()
    }

    /// Writes the whole document to another file, which appears only once it is complete.
    pub fn write_all_to_new(&mut self, path: &Path) -> io::Result<()> {
        let mut out = crate::outfile::OutFile::create(path)?;
        self.write_range_to(&mut out, 0, self.len())?;
        out.commit()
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
        self.remember_disk();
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

/// Replaced files are kept for undo after saving while all those a document keeps together stay
/// under this size. A save past it drops the undo history (and with it the kept files).
const KEEP_LIMIT: u64 = 2 << 30;

/// The file a save replaced, kept so undo can still read it. It is hidden and opened with
/// FILE_FLAG_DELETE_ON_CLOSE: Windows deletes it when the document closes or the program ends.
struct KeptFile {
    file: fs::File,
    len: u64,
}

impl KeptFile {
    fn open(path: &Path) -> io::Result<Self> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY};
        const DELETE: u32 = 0x0001_0000;
        const GENERIC_READ: u32 = 0x8000_0000;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let attrs = fs::metadata(path)?.file_attributes();
        unsafe { SetFileAttributesW(wide(path).as_ptr(), (attrs & !FILE_ATTRIBUTE_READONLY) | FILE_ATTRIBUTE_HIDDEN) };
        let file = OpenOptions::new()
            .read(true)
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }
}

impl DataSource for KeptFile {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            let n = self.file.seek_read(&mut buf[done..], offset + done as u64)?;
            if n == 0 {
                break;
            }
            done += n;
        }
        Ok(done)
    }
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Number of hard links to a file (1 if unknown).
fn link_count(path: &Path) -> u32 {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let Ok(f) = fs::File::open(path) else { return 1 };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } != 0 { info.nNumberOfLinks.max(1) } else { 1 }
}

/// Puts the finished temporary file `tmp` in the place of the existing file `target`.
///
/// ReplaceFileW keeps what a plain rename would lose: the creation time, permissions (ACL),
/// attributes, alternate data streams and object id of the target. With `keep`, the old file
/// is kept (hidden, deleted when closed) and returned so undo can read it. A file with more than
/// one hard link is overwritten in place instead, so every link sees the new data.
fn replace_file(target: &Path, tmp: &Path, keep: bool) -> Result<Option<KeptFile>, ReplaceError> {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_ACL_ERRORS, REPLACEFILE_IGNORE_MERGE_ERRORS};
    const ERROR_UNABLE_TO_MOVE_REPLACEMENT_2: i32 = 1177;
    static N: AtomicU32 = AtomicU32::new(0);
    if link_count(target) > 1 {
        return match copy_over(tmp, target) {
            Ok(()) => {
                let _ = fs::remove_file(tmp);
                Ok(None)
            }
            // Nothing was written yet (no room for the new length, or the file could not be opened)
            Err((e, false)) => {
                let _ = fs::remove_file(tmp);
                Err(ReplaceError { error: e, left: Left::Untouched })
            }
            // Part of the file has the new data: the complete new data stays, under a name of its
            // own (the next save writes a new temporary file and reads this one)
            Err((e, true)) => {
                let mut name = target.as_os_str().to_owned();
                name.push(format!(".rhex-new-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
                let name = PathBuf::from(name);
                let full = if fs::rename(tmp, &name).is_ok() { name } else { tmp.to_path_buf() };
                Err(ReplaceError {
                    error: io::Error::new(e.kind(), tf!("파일을 덮어쓰다 멈췄습니다: {e}\n\n새 내용 전체는 {}에 있습니다. 다시 저장하면 마저 씁니다.", "Overwriting the file stopped part way: {e}\n\nThe complete new content is in {}. Save again to finish.", full.display())),
                    left: Left::Overwritten(full),
                })
            }
        };
    }
    let mut backup = target.as_os_str().to_owned();
    backup.push(format!(".rhex-undo-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let backup = PathBuf::from(backup);
    let test_1177 = fail_point(FailPoint::Replace1177);
    if test_1177 {
        // Test: ReplaceFileW moved the original away and then could not move the replacement
        let _ = fs::rename(target, &backup);
    }
    let ok = !test_1177 && unsafe {
        ReplaceFileW(
            wide(target).as_ptr(),
            wide(tmp).as_ptr(),
            wide(&backup).as_ptr(),
            REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS,
            std::ptr::null(),
            std::ptr::null(),
        )
    } != 0;
    let e = if test_1177 { io::Error::from_raw_os_error(ERROR_UNABLE_TO_MOVE_REPLACEMENT_2) } else { io::Error::last_os_error() };
    if !ok {
        if e.raw_os_error() == Some(ERROR_UNABLE_TO_MOVE_REPLACEMENT_2) {
            // The original was already moved to the backup name: put it back. If even that
            // fails, the original exists only under the backup name and the new data only in
            // the temporary file: delete neither, and say where they are.
            let restored = !fail_point(FailPoint::Restore) && fs::rename(&backup, target).is_ok();
            if !restored {
                return Err(ReplaceError {
                    error: io::Error::new(e.kind(), tf!("파일을 바꾸지 못했습니다: {e}\n\n원래 파일은 {}에, 새 내용은 {}에 있습니다.", "The file could not be replaced: {e}\n\nThe original file is now {}, and the new content is in {}.", backup.display(), tmp.display())),
                    left: Left::Moved(backup),
                });
            }
        }
        // A file system without ReplaceFile support: rename as before
        if fs::rename(tmp, target).is_ok() {
            return Ok(None);
        }
        let _ = fs::remove_file(tmp);
        return Err(ReplaceError { error: e, left: Left::Untouched });
    }
    if keep {
        if let Ok(k) = KeptFile::open(&backup) {
            return Ok(Some(k));
        }
    }
    let _ = fs::remove_file(&backup);
    Ok(None)
}

/// Why `replace_file` failed, and what it left behind.
struct ReplaceError {
    error: io::Error,
    left: Left,
}

enum Left {
    /// The target is as it was
    Untouched,
    /// The original target content is now in this file (the target name is free)
    Moved(PathBuf),
    /// The target is half overwritten; the complete new content is in this file
    Overwritten(PathBuf),
}

/// Overwrites `target` with the content of `src` (same file, so hard links and the file id stay).
/// The error says whether any of `target` was overwritten already.
fn copy_over(src: &Path, target: &Path) -> Result<(), (io::Error, bool)> {
    let mut from = fs::File::open(src).map_err(|e| (e, false))?;
    let n = from.metadata().map_err(|e| (e, false))?.len();
    let mut to = OpenOptions::new().write(true).open(target).map_err(|e| (e, false))?;
    // Take the room for the new length first: a full disk fails here, before any byte changes
    let old = to.metadata().map_err(|e| (e, false))?.len();
    if n > old {
        to.set_len(n).map_err(|e| (e, false))?;
    }
    let r = (|| {
        if fail_point(FailPoint::CopyOver) {
            to.write_all(b"partial")?;
            return Err(io::Error::other("test: overwrite stops"));
        }
        io::copy(&mut from, &mut to)?;
        to.set_len(n)?;
        to.flush()
    })();
    r.map_err(|e| (e, true))
}

/// Whether there is room to keep a replaced file of `len` bytes beside `path` for undo: twice
/// its size (the next save needs room for its temporary file too) and 1 GiB to spare.
fn room_to_keep(path: &Path, len: u64) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    if fail_point(FailPoint::NoRoom) {
        return false;
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide(dir).as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } != 0;
    ok && free >= len.saturating_mul(2).saturating_add(1 << 30)
}

/// Places where tests make a save step fail on purpose.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FailPoint {
    Open,
    OpenLater,
    Replace1177,
    Restore,
    CopyOver,
    NoRoom,
}

#[cfg(test)]
thread_local! {
    static FAILS: std::cell::RefCell<Vec<FailPoint>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn fail_point(p: FailPoint) -> bool {
    FAILS.with(|f| f.borrow().contains(&p))
}

#[cfg(not(test))]
fn fail_point(_: FailPoint) -> bool {
    false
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

    /// Process memory is 128 TB long: saving after undoing past a save must touch only the edited
    /// bytes. (1.1.1 copied the whole address space to a temporary file first.)
    #[test]
    fn device_save_after_undo_past_save() {
        use std::sync::{Arc, Mutex};
        #[derive(Default)]
        struct Log {
            bytes: std::collections::HashMap<u64, u8>,
            read: u64,
            written: Vec<(u64, usize)>,
        }
        struct Huge(Arc<Mutex<Log>>);
        impl DataSource for Huge {
            fn len(&self) -> u64 {
                1 << 47
            }
            fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
                let mut l = self.0.lock().unwrap();
                l.read += buf.len() as u64;
                assert!(l.read < 1 << 20, "reads far more than was edited");
                for (k, b) in buf.iter_mut().enumerate() {
                    *b = l.bytes.get(&(offset + k as u64)).copied().unwrap_or(0x11);
                }
                Ok(buf.len())
            }
            fn unreadable(&mut self, _offset: u64, out: &mut [bool]) {
                out.fill(true);
            }
            fn fixed_size(&self) -> bool {
                true
            }
            fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
                let mut l = self.0.lock().unwrap();
                l.written.push((offset, data.len()));
                for (k, b) in data.iter().enumerate() {
                    l.bytes.insert(offset + k as u64, *b);
                }
                Ok(())
            }
        }
        let log = Arc::new(Mutex::new(Log::default()));
        let mut d = Document::open_device(Box::new(Huge(log.clone())), "x".into(), "x".into());
        let at = 0x1BD_9518_94B0u64;
        let step = |d: &mut Document, want: &[u8]| {
            log.lock().unwrap().written.clear();
            d.save_device().unwrap();
            assert!(!d.is_modified());
            assert_eq!(log.lock().unwrap().written, vec![(at, 8)]);
            assert_eq!(d.read_range(at, at + 8).unwrap(), want);
        };
        d.overwrite_range(at, b"ABCDEFGH");
        step(&mut d, b"ABCDEFGH");
        d.undo();
        assert!(d.is_modified());
        // Bytes that cannot be read still show as such; those kept from before the save do not
        let mut un = [false; 10];
        d.buf.unreadable_mask(at - 1, &mut un);
        assert_eq!(un, [true, false, false, false, false, false, false, false, false, true]);
        step(&mut d, &[0x11; 8]);
        d.redo();
        step(&mut d, b"ABCDEFGH");
        d.undo();
        step(&mut d, &[0x11; 8]);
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

    /// Changes by other programs are noticed; our own saves are not mistaken for them.
    #[test]
    fn notices_changes_by_other_programs() {
        let (mut d, p) = doc_with(b"abcdef", "rhex_t_disk.bin");
        assert_eq!(d.disk_change(), None);
        d.caret = 0;
        d.type_hex(4);
        d.type_hex(1);
        d.save_to(&p, false).unwrap();
        assert_eq!(d.disk_change(), None, "our own save");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, b"XYZ").unwrap();
        assert_eq!(d.disk_change(), Some(DiskChange::Changed));
        d.reload();
        assert_eq!(d.disk_change(), None);
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"XYZ");
        fs::remove_file(&p).unwrap();
        assert_eq!(d.disk_change(), Some(DiskChange::Gone));
    }

    /// A 6 GB file (sparse, so it takes no disk space): offsets past 4 GB, a value across the
    /// 4 GB boundary, search both ways, an in-place save near the end and undo past it.
    /// Slow in a debug build: `cargo test --release -- --ignored big_file`.
    #[test]
    #[ignore]
    fn big_file_over_4gb() {
        use crate::search::{Pattern, SearchJob};
        use std::io::{Seek, SeekFrom, Write};
        const LEN: u64 = 6 << 30;
        const EDGE: u64 = 0x1_0000_0000 - 4; // "RHEXMARK" crosses the 4 GB boundary
        let p = std::env::temp_dir().join(format!("rhex_big_{}.bin", std::process::id()));
        {
            let f = fs::File::create(&p).unwrap();
            drop(f);
            let ok = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&p).output().unwrap().status.success();
            assert!(ok, "fsutil sparse setflag");
            let mut f = OpenOptions::new().write(true).open(&p).unwrap();
            f.set_len(LEN).unwrap();
            for (at, b) in [(0u64, &b"HEAD"[..]), (EDGE, b"RHEXMARK"), (LEN - 8, b"TAILMARK")] {
                f.seek(SeekFrom::Start(at)).unwrap();
                f.write_all(b).unwrap();
            }
        }
        let mut d = Document::open_file(&p).unwrap();
        assert_eq!(d.len(), LEN);
        assert_eq!(d.read_range(EDGE, EDGE + 8).unwrap(), b"RHEXMARK");
        assert_eq!(d.read_range(LEN - 8, LEN).unwrap(), b"TAILMARK");
        // Forward search from the start finds the mark across 4 GB
        let mut j = SearchJob::new(vec![Pattern::exact(b"RHEXMARK")], 0, true, false);
        while j.found.is_none() && !j.done {
            j.step(&mut d.buf, 1 << 30);
        }
        assert_eq!(j.found, Some((EDGE, 8)));
        // Backward from the end finds the tail, then (from there) the edge mark
        let mut j = SearchJob::new(vec![Pattern::exact(b"MARK")], LEN, false, false);
        while j.found.is_none() && !j.done {
            j.step(&mut d.buf, 1 << 30);
        }
        assert_eq!(j.found, Some((LEN - 4, 4)));
        let mut j = SearchJob::new(vec![Pattern::exact(b"MARK")], LEN - 4, false, false);
        while j.found.is_none() && !j.done {
            j.step(&mut d.buf, 1 << 30);
        }
        assert_eq!(j.found, Some((EDGE + 4, 4)));
        // Overwrite across the boundary and near the end, save in place, undo past the save
        d.overwrite_range(EDGE + 2, b"--");
        d.overwrite_range(LEN - 1, b"!");
        d.save_to(&p, false).unwrap();
        let mut f = fs::File::open(&p).unwrap();
        let mut b = [0u8; 8];
        f.seek(SeekFrom::Start(EDGE)).unwrap();
        std::io::Read::read_exact(&mut f, &mut b).unwrap();
        assert_eq!(&b, b"RH--MARK");
        assert_eq!(fs::metadata(&p).unwrap().len(), LEN);
        d.undo();
        d.undo();
        assert_eq!(d.read_range(EDGE, EDGE + 8).unwrap(), b"RHEXMARK");
        assert_eq!(d.read_range(LEN - 8, LEN).unwrap(), b"TAILMARK");
        drop(d);
        let _ = fs::remove_file(&p);
    }

    /// When saving fails (read-only file, file locked by another program), the original stays as
    /// it was, nothing is left behind, and the edits are still there to save again.
    #[test]
    fn failed_save_keeps_original_and_edits() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("rhex_fail_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("f.bin");
        let leftovers = || fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name() != "f.bin").count();
        for insert in [false, true] {
            // Read-only file
            fs::write(&p, b"abcdef").unwrap();
            let mut perm = fs::metadata(&p).unwrap().permissions();
            perm.set_readonly(true);
            fs::set_permissions(&p, perm.clone()).unwrap();
            let mut d = Document::open_file(&p).unwrap();
            d.insert_mode = insert;
            d.caret = 1;
            d.type_hex(0xE);
            d.type_hex(0xE);
            let want = d.read_range(0, d.len()).unwrap();
            assert!(d.save_to(&p, false).is_err(), "read-only, insert={insert}");
            assert_eq!(fs::read(&p).unwrap(), b"abcdef");
            assert_eq!(leftovers(), 0);
            assert!(d.is_modified());
            assert_eq!(d.read_range(0, d.len()).unwrap(), want);
            drop(d);
            perm.set_readonly(false);
            fs::set_permissions(&p, perm).unwrap();
            // Locked by another program (opened without any sharing)
            fs::write(&p, b"abcdef").unwrap();
            let mut d = Document::open_file(&p).unwrap();
            d.insert_mode = insert;
            d.caret = 1;
            d.type_hex(0xE);
            d.type_hex(0xE);
            let want = d.read_range(0, d.len()).unwrap();
            d.buf.source.release();
            let lock = OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
            assert!(d.save_to(&p, false).is_err(), "locked, insert={insert}");
            drop(lock);
            assert_eq!(fs::read(&p).unwrap(), b"abcdef");
            assert_eq!(leftovers(), 0);
            assert!(d.is_modified());
            assert_eq!(d.read_range(0, d.len()).unwrap(), want);
            // Once the lock is gone, the same document saves fine
            d.save_to(&p, false).unwrap();
            assert_eq!(fs::read(&p).unwrap(), want);
            drop(d);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// Saving onto a full volume. Run on a small test volume only, e.g.
    /// RHEX_TEST_FULL_DIRS="R:\;S:\" cargo test disk_full_save -- --ignored --nocapture
    /// Fills the volume completely, then checks that every save that needs space fails cleanly
    /// (original and old backup intact, nothing left behind, edits kept), that an in-place
    /// overwrite still works, and that the same document saves once space is free again.
    #[test]
    #[ignore]
    fn disk_full_save() {
        use std::io::Write;
        let dirs = std::env::var("RHEX_TEST_FULL_DIRS").expect("RHEX_TEST_FULL_DIRS");
        for dir in dirs.split(';').filter(|s| !s.is_empty()) {
            let dir = Path::new(dir).join("rhex-full");
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let p = dir.join("f.bin");
            let bak = dir.join("f.bin.bak");
            let orig: Vec<u8> = (0..1_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
            fs::write(&p, &orig).unwrap();
            fs::write(&bak, b"OLD BACKUP").unwrap();
            let img = dir.join("image.bin");
            fs::write(&img, b"OLD IMAGE").unwrap();
            // A file with a second hard link (NTFS only): overwritten in place when its length changes
            let g = dir.join("g.bin");
            fs::write(&g, &orig[..200_000]).unwrap();
            let linked = fs::hard_link(&g, dir.join("h.bin")).is_ok();
            // Fill the volume to the last cluster
            let filler = dir.join("filler.bin");
            let mut f = fs::File::create(&filler).unwrap();
            for size in [1 << 20, 4096, 512] {
                let block = vec![0x5Au8; size];
                while f.write_all(&block).and_then(|_| f.flush()).is_ok() {}
            }
            drop(f);
            let extra = dir.join("probe.bin");
            assert!(fs::write(&extra, vec![0u8; 4096]).is_err(), "volume not full");
            let _ = fs::remove_file(&extra);
            let names = || {
                let mut v: Vec<String> = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
                v.sort();
                v
            };
            let before = names();
            println!("{}: full ({:?})", dir.display(), before);

            // a. Inserting bytes needs a new copy of the file: must fail cleanly
            let mut d = Document::open_file(&p).unwrap();
            d.insert_at(0, &[0xAB; 4096]);
            let want = d.read_range(0, d.len()).unwrap();
            assert!(d.save_to(&p, false).is_err(), "insert save on a full disk");
            assert_eq!(fs::read(&p).unwrap(), orig, "original changed");
            assert_eq!(names(), before, "files left behind");
            assert!(d.is_modified());
            assert_eq!(d.read_range(0, d.len()).unwrap(), want, "edits lost");
            println!("  a. insert: fails cleanly");
            if linked {
                let mut d = Document::open_file(&g).unwrap();
                d.insert_at(0, &[0xCD; 4096]);
                let want = d.read_range(0, d.len()).unwrap();
                assert!(d.save_to(&g, false).is_err(), "hard-linked insert save on a full disk");
                assert_eq!(fs::read(&g).unwrap(), orig[..200_000], "hard-linked original changed");
                assert_eq!(fs::read(dir.join("h.bin")).unwrap(), orig[..200_000]);
                assert_eq!(names(), before, "files left behind");
                assert!(d.is_modified());
                assert_eq!(d.read_range(0, d.len()).unwrap(), want, "edits lost");
                println!("  a2. hard-linked insert: fails cleanly");
            }

            // b. Save as another file in the same folder: fails, no file left
            let other = dir.join("other.bin");
            assert!(d.save_to(&other, false).is_err(), "save as on a full disk");
            assert!(!other.exists());
            assert_eq!(names(), before);
            assert_eq!(d.read_range(0, d.len()).unwrap(), want);
            assert_eq!(d.path.as_deref(), Some(p.as_path()), "document moved to the failed name");
            println!("  b. save as: fails cleanly");
            drop(d);

            // c. A backup copy needs space: fails, and the previous backup survives
            let mut d = Document::open_file(&p).unwrap();
            d.overwrite_range(10, b"EDIT");
            let want = d.read_range(0, d.len()).unwrap();
            assert!(d.save_to(&p, true).is_err(), "backup on a full disk");
            assert_eq!(fs::read(&bak).unwrap(), b"OLD BACKUP", "previous backup destroyed");
            assert_eq!(fs::read(&p).unwrap(), orig);
            assert_eq!(names(), before);
            assert_eq!(d.read_range(0, d.len()).unwrap(), want);
            println!("  c. backup: fails cleanly, old backup kept");

            // d. Overwriting in place needs no space: works even on a full disk, undo too
            d.save_to(&p, false).unwrap();
            assert_eq!(fs::read(&p).unwrap(), want);
            assert!(!d.is_modified());
            d.undo();
            assert_eq!(d.read_range(0, d.len()).unwrap(), orig);
            d.redo();
            println!("  d. in-place overwrite: saved");

            // f. New output files (image of a document, joined files, disk clone to a file):
            //    nothing truncated left behind, an existing file of that name untouched
            assert!(d.write_all_to_new(&img).is_err(), "image on a full disk");
            assert_eq!(fs::read(&img).unwrap(), b"OLD IMAGE", "existing image destroyed");
            assert!(d.write_all_to_new(&dir.join("new-image.bin")).is_err());
            assert_eq!(names(), before);
            drop(d);
            let ps = p.display().to_string();
            for out in [img.clone(), dir.join("joined.bin")] {
                // Fails when creating the output (no room even for an empty file) or while writing
                if let Ok(mut job) = crate::fileops::FileOp::concat(vec![p.clone(), p.clone()], &out) {
                    let r = loop {
                        match job.step(1 << 20) {
                            Ok(None) => {}
                            other => break other,
                        }
                    };
                    assert!(r.is_err(), "concat on a full disk");
                }
                let out_s = out.display().to_string();
                let mut clone = crate::disk::CloneJob::new(&ps, &out_s);
                if let Ok(c) = clone.as_mut() {
                    // a file is not a disk: CloneJob only accepts disks as the source, so this
                    // mostly fails at open; if it opens, it must fail while writing
                    assert!(loop { match c.step(1 << 20) { Ok(false) => {} other => break other } }.is_err());
                }
                drop(clone);
            }
            assert_eq!(fs::read(&img).unwrap(), b"OLD IMAGE");
            assert_eq!(names(), before);
            println!("  f. image / concat output: fails cleanly, existing file kept");
            // e. Free the space: the insert from (a) now saves
            let mut d = Document::open_file(&p).unwrap();
            d.insert_at(0, &[0xAB; 4096]);
            assert!(d.save_to(&p, false).is_err());
            fs::remove_file(&filler).unwrap();
            let want = d.read_range(0, d.len()).unwrap();
            d.save_to(&p, true).unwrap();
            assert_eq!(fs::read(&p).unwrap(), want);
            assert_eq!(fs::read(&bak).unwrap()[10..14], *b"EDIT", "backup is the file before this save");
            // This small volume has far less than 1 GiB free: no hidden copy of the old file is kept
            let after: Vec<String> = before.iter().filter(|n| *n != "filler.bin").cloned().collect();
            assert_eq!(names(), after, "hidden undo copy kept on a nearly full volume");
            println!("  e. after freeing space: saved, no hidden copy kept");
            drop(d);
            let _ = fs::remove_dir_all(&dir);
        }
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

    /// A save that changes the length keeps the file's creation time and hard links, and undo
    /// still works afterwards (also across an in-place save), without leaving files behind.
    #[test]
    fn rewrite_save_keeps_file_identity_and_undo() {
        use std::os::windows::fs::MetadataExt;
        let dir = std::env::temp_dir().join(format!("rhex_save_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.bin");
        fs::write(&p, b"abcdef").unwrap();
        let created = fs::metadata(&p).unwrap().creation_time();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut d = Document::open_file(&p).unwrap();
        d.insert_mode = true;
        d.caret = 2;
        d.type_hex(1);
        d.type_hex(2);
        d.save_to(&p, false).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"ab\x12cdef");
        assert_eq!(fs::metadata(&p).unwrap().creation_time(), created, "creation time kept");
        assert!(!d.is_modified());
        // In-place save on top
        d.insert_mode = false;
        d.caret = 0;
        d.type_hex(0xF);
        d.type_hex(0xF);
        d.save_to(&p, false).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"\xFFb\x12cdef");
        // Undo past both saves (each typed digit is one undo step)
        d.undo();
        d.undo();
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"ab\x12cdef");
        assert!(d.is_modified(), "the file holds the second save now");
        d.undo();
        d.undo();
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"abcdef");
        assert!(d.is_modified());
        for _ in 0..4 {
            d.redo();
        }
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"\xFFb\x12cdef");
        assert!(!d.is_modified());
        // The kept old file is hidden while open and gone once the document closes
        let extra = || fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name() != "a.bin" && e.file_name() != "b.bin").count();
        drop(d);
        assert_eq!(extra(), 0, "no files left behind");
        // A file with a second hard link is overwritten, so both names see the new data
        let link = dir.join("b.bin");
        fs::hard_link(&p, &link).unwrap();
        let mut d = Document::open_file(&p).unwrap();
        d.insert_mode = true;
        d.caret = 0;
        d.type_hex(0xA);
        d.type_hex(0xA);
        d.save_to(&p, false).unwrap();
        assert_eq!(fs::read(&link).unwrap(), b"\xAA\xFFb\x12cdef");
        drop(d);
        assert_eq!(extra(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Process memory (private bytes) and open handle count.
    fn usage() -> (u64, u32) {
        use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let mut m: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        m.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let mut h = 0u32;
        unsafe {
            GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb);
            GetProcessHandleCount(GetCurrentProcess(), &mut h);
        }
        (m.PrivateUsage as u64, h)
    }

    /// A long session on a 24 MB file: hundreds of random edits, saves (in place, rewriting,
    /// with backup), undo and redo across saves, every result checked against a model.
    /// Memory, handles, hidden copies and temporary files must stay bounded, and nothing may be
    /// left behind. `cargo test --release -- --ignored --nocapture long_session`
    /// (RHEX_SOAK_CYCLES sets the number of rounds, default 600).
    #[test]
    #[ignore]
    fn long_session() {
        use std::hash::{Hash, Hasher};
        let cycles: usize = std::env::var("RHEX_SOAK_CYCLES").ok().and_then(|s| s.parse().ok()).unwrap_or(600);
        let dir = std::env::temp_dir().join(format!("rhex_soak_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.bin");
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut model: Vec<u8> = (0..24u64 << 20).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        fs::write(&p, &model).unwrap();
        let temp_files = || fs::read_dir(std::env::temp_dir()).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with(&format!("rhex-clip-{}-", std::process::id()))).count();
        let dir_state = || {
            let (mut n, mut bytes) = (0, 0u64);
            for e in fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()) {
                n += 1;
                bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
            (n, bytes)
        };
        let hash = |d: &mut Document| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            let mut pos = 0;
            while pos < d.len() {
                let end = (pos + (4 << 20)).min(d.len());
                d.read_range(pos, end).unwrap().hash(&mut h);
                pos = end;
            }
            (d.len(), h.finish())
        };
        let model_hash = |m: &[u8]| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for c in m.chunks(4 << 20) {
                c.hash(&mut h);
            }
            (m.len() as u64, h.finish())
        };
        // Warm-up: one of each kind of save, so handles Windows opens once (on first use of an
        // API) are not counted as leaks
        {
            let mut d = Document::open_file(&p).unwrap();
            d.insert_at(0, b"x");
            d.save_to(&p, true).unwrap();
            d.undo();
            d.save_to(&p, false).unwrap();
            d.overwrite_range(0, b"y");
            d.save_to(&p, false).unwrap();
            d.undo();
            d.save_to(&p, false).unwrap();
        }
        assert!(fs::read(&p).unwrap() == model);
        let model_mb = |m: &Vec<u8>| m.capacity() as u64;
        let (mem0, handles0) = usage();
        let mem0 = mem0 - model_mb(&model);
        let start = std::time::Instant::now();
        let mut d = Document::open_file(&p).unwrap();
        let mut states = vec![model_hash(&model)]; // one per undo step, current last
        let (mut saves, mut rewrites, mut deep) = (0, 0, 0);
        let mut peak = (0u64, 0u32, 0usize, 0u64, 0usize);
        println!("cycle  private MB  handles  files in folder (MB)  temp files");
        for cycle in 1..=cycles {
            // One edit
            let len = model.len() as u64;
            let pos = rnd() % (len + 1);
            match rnd() % 10 {
                0..=3 => {
                    let n = (1 + rnd() % 4096).min(len - pos.min(len)) as usize;
                    if n > 0 {
                        let data: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
                        d.overwrite_range(pos, &data);
                        model[pos as usize..pos as usize + n].copy_from_slice(&data);
                    }
                }
                4..=6 => {
                    let n = if rnd() % 40 == 0 { 3 << 20 } else { 1 + rnd() as usize % 2048 };
                    let data: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
                    d.insert_at(pos, &data);
                    model.splice(pos as usize..pos as usize, data);
                }
                _ => {
                    let n = (1 + rnd() % 8192).min(len - pos.min(len));
                    if n > 0 {
                        d.select(pos, pos + n);
                        assert!(d.delete_selection());
                        model.drain(pos as usize..(pos + n) as usize);
                    }
                }
            }
            if model.len() as u64 != len || states.last() != Some(&model_hash(&model)) {
                states.push(model_hash(&model));
            }
            // Sometimes save (in place when the length is unchanged, else the file is rewritten)
            if rnd() % 3 == 0 {
                let backup = rnd() % 10 == 0;
                if d.buf.is_in_place() {
                    // counted below
                } else {
                    rewrites += 1;
                }
                d.save_to(&p, backup).unwrap();
                saves += 1;
                assert!(!d.is_modified());
                if saves % 10 == 0 {
                    assert!(fs::read(&p).unwrap() == model, "file on disk differs from the model at cycle {cycle}");
                }
                if !d.buf.can_undo() {
                    states = vec![model_hash(&model)]; // history was dropped (save limit)
                }
            }
            // Undo a few steps (also across saves), check each, redo back
            if cycle % 5 == 0 {
                let deep_round = cycle % 100 == 0;
                let k = if deep_round { states.len() - 1 } else { (rnd() % 4) as usize }.min(states.len() - 1);
                for i in 1..=k {
                    assert!(d.buf.can_undo(), "undo step {i} of {k} missing at cycle {cycle}");
                    d.undo();
                    assert_eq!(hash(&mut d), states[states.len() - 1 - i], "undo {i} of {k} at cycle {cycle}");
                }
                for _ in 0..k {
                    d.redo();
                }
                assert_eq!(hash(&mut d), *states.last().unwrap(), "redo back at cycle {cycle}");
                if deep_round {
                    deep += 1;
                }
            }
            if cycle % 50 == 0 || cycle == cycles {
                let (mem, h) = usage();
                let mem = mem.saturating_sub(model_mb(&model)); // rhex's own, without the test's model
                let (files, bytes) = dir_state();
                let t = temp_files();
                println!("{cycle:5}  {:10.1}  {h:7}  {files:6} ({:8.1})  {t:10}   undo steps {}", mem as f64 / 1048576.0, bytes as f64 / 1048576.0, states.len() - 1);
                peak = (peak.0.max(mem), peak.1.max(h), peak.2.max(files), peak.3.max(bytes), peak.4.max(t));
                // Hidden copies: at most 2 GiB together, plus the file itself, its backup and one copy over
                assert!(bytes <= KEEP_LIMIT + 3 * model.len() as u64 + (8 << 20), "kept copies too large: {bytes} bytes at cycle {cycle}");
            }
        }
        assert_eq!(hash(&mut d), model_hash(&model));
        d.save_to(&p, false).unwrap();
        drop(d);
        let (mem, h) = usage();
        let mem = mem.saturating_sub(model_mb(&model));
        let (files, _) = dir_state();
        println!(
            "{cycles} rounds, {saves} saves ({rewrites} rewriting), {deep} deep undo rounds in {:.1}s; peak: {:.0} MB private, {} handles, {} files ({:.0} MB) in the folder, {} temp files; after closing: {:.0} MB, {h} handles (at start {:.0} MB, {handles0})",
            start.elapsed().as_secs_f64(),
            peak.0 as f64 / 1048576.0,
            peak.1,
            peak.2,
            peak.3 as f64 / 1048576.0,
            peak.4,
            mem as f64 / 1048576.0,
            mem0 as f64 / 1048576.0
        );
        assert!(fs::read(&p).unwrap() == model);
        let left: Vec<String> = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "a.bin" && n != "a.bin.bak").collect();
        assert!(left.is_empty(), "left behind: {left:?}");
        assert_eq!(files.min(2), files, "only the file and its backup");
        assert_eq!(temp_files(), 0, "temporary files left");
        assert!(h <= handles0 + 2, "handles leaked: {handles0} -> {h}");
        assert!(mem <= mem0 + (16 << 20), "memory not given back: {mem0} -> {mem}");
        assert!(peak.0 <= mem0 + (128 << 20), "memory grew too much: {mem0} -> {}", peak.0);
        drop(model);
        let _ = fs::remove_dir_all(&dir);
    }

    fn fail_at(points: &[FailPoint]) {
        FAILS.with(|f| *f.borrow_mut() = points.to_vec());
    }

    /// A folder with a.bin = "abcdef" (and b.bin as a second hard link if `link`), and a
    /// document on a.bin with one byte inserted, not yet saved.
    fn inserted(tag: &str, link: bool) -> (PathBuf, PathBuf, Document) {
        let dir = std::env::temp_dir().join(format!("rhex_fail_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.bin");
        fs::write(&p, b"abcdef").unwrap();
        if link {
            fs::hard_link(&p, dir.join("b.bin")).unwrap();
        }
        let mut d = Document::open_file(&p).unwrap();
        d.insert_mode = true;
        d.caret = 2;
        d.type_hex(1);
        d.type_hex(2);
        (dir, p, d)
    }

    fn others(dir: &Path) -> Vec<String> {
        fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "a.bin" && n != "b.bin").collect()
    }

    /// Overwriting a hard-linked file stops half way: the tab still shows the edits, unsaved,
    /// the complete new content is kept on disk, and saving again finishes the job.
    #[test]
    fn interrupted_overwrite_keeps_new_content() {
        let (dir, p, mut d) = inserted("over", true);
        fail_at(&[FailPoint::CopyOver]);
        let e = d.save_to(&p, false).unwrap_err().to_string();
        fail_at(&[]);
        assert_eq!(fs::read(&p).unwrap(), b"partial", "the test stop wrote part of the file");
        let left = others(&dir);
        assert!(left.len() == 1 && left[0].contains(".rhex-new-"), "{left:?}");
        assert!(e.contains(&left[0]), "the message names the file: {e}");
        assert_eq!(fs::read(dir.join(&left[0])).unwrap(), b"ab\x12cdef");
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"ab\x12cdef", "the screen keeps the edits");
        assert!(d.is_modified());
        d.save_to(&p, false).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"ab\x12cdef");
        assert_eq!(fs::read(dir.join("b.bin")).unwrap(), b"ab\x12cdef", "both names");
        assert!(!d.is_modified());
        drop(d);
        assert!(others(&dir).is_empty(), "{:?}", others(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    /// ReplaceFile moved the original away and neither the replacement nor the original could
    /// be put back: nothing is deleted, the tab reads the original under its new name (so undo
    /// still works), and saving again puts the file back.
    #[test]
    fn failed_replace_keeps_both_copies() {
        let (dir, p, mut d) = inserted("moved", false);
        fail_at(&[FailPoint::Replace1177, FailPoint::Restore]);
        let e = d.save_to(&p, false).unwrap_err().to_string();
        fail_at(&[]);
        assert!(!p.exists());
        let mut left = others(&dir);
        left.sort();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left[0].contains(".rhex-tmp") && left[1].contains(".rhex-undo-"), "{left:?}");
        assert!(e.contains(&left[0]) && e.contains(&left[1]), "{e}");
        assert_eq!(fs::read(dir.join(&left[0])).unwrap(), b"ab\x12cdef");
        assert_eq!(fs::read(dir.join(&left[1])).unwrap(), b"abcdef");
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"ab\x12cdef");
        assert!(d.is_modified());
        d.undo();
        d.undo();
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"abcdef", "undo reads the moved original");
        d.redo();
        d.redo();
        d.save_to(&p, false).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"ab\x12cdef");
        d.undo();
        d.undo();
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"abcdef", "undo across the save");
        drop(d);
        assert!(others(&dir).is_empty(), "{:?}", others(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    /// The new file cannot be opened right after a save: the save is reported, the tab keeps
    /// the right bytes and undo, and a second save works.
    #[test]
    fn saved_file_that_cannot_be_reopened() {
        let (dir, p, mut d) = inserted("reopen", false);
        fail_at(&[FailPoint::Open, FailPoint::OpenLater]);
        let e = d.save_to(&p, false).unwrap_err().to_string();
        fail_at(&[]);
        assert!(e.contains("saved") || e.contains("저장했지만"), "{e}");
        assert_eq!(fs::read(&p).unwrap(), b"ab\x12cdef");
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"ab\x12cdef");
        d.undo();
        d.undo();
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"abcdef");
        d.redo();
        d.redo();
        d.save_to(&p, false).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"ab\x12cdef");
        drop(d);
        assert!(others(&dir).is_empty(), "{:?}", others(&dir));
        // Held for a moment (only the first open fails): the file is opened on first read
        let (dir2, p2, mut d) = inserted("later", false);
        fail_at(&[FailPoint::Open]);
        d.save_to(&p2, false).unwrap();
        fail_at(&[]);
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"ab\x12cdef");
        assert!(!d.is_modified());
        d.undo();
        d.undo();
        assert_eq!(d.read_range(0, d.len()).unwrap(), b"abcdef");
        drop(d);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }

    /// With little free space the replaced file is not kept: no hidden copy, and the save works.
    #[test]
    fn no_hidden_copy_when_disk_is_low() {
        let (dir, p, mut d) = inserted("room", false);
        fail_at(&[FailPoint::NoRoom]);
        d.save_to(&p, false).unwrap();
        fail_at(&[]);
        assert_eq!(fs::read(&p).unwrap(), b"ab\x12cdef");
        assert!(others(&dir).is_empty(), "no hidden copy: {:?}", others(&dir));
        assert!(!d.is_modified());
        drop(d);
        let _ = fs::remove_dir_all(&dir);
        assert!(room_to_keep(&std::env::temp_dir().join("x"), 1), "a normal temp folder has room");
    }
}
