//! 피스 테이블: 원본은 그대로 두고 편집 내용만 기록한다.
//! 수 GB 파일도 즉시 열 수 있고, 모든 편집은 되돌릴 수 있다.

use crate::extfile::ExtFile;
use crate::source::DataSource;
use std::io;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 원본 소스의 바이트
    Orig,
    /// 편집으로 추가된 바이트 (`add` 버퍼)
    Add,
    /// 정의되지 않은 구간(가져온 Intel Hex·S-Record의 빈틈). 데이터 없이 길이만 있다.
    Undef,
    /// 큰 클립보드 데이터의 임시 파일(ext[i])
    Ext(u32),
    /// 저장하기 전의 원본 바이트(olds[g]; 저장을 넘어 되돌릴 때 쓴다)
    Old(u32),
}

/// What `Kind::Old(g)` pieces read: the data as it was before save number `g`.
pub enum OldData {
    /// The previous source as a whole (saved under another name, or the replaced file kept on save)
    Whole(Box<dyn DataSource>),
    /// Saved in place: the bytes that were overwritten (offset, length, position in `data`).
    /// Everything else reads like the next generation (or the current source).
    Patches { runs: Vec<(u64, u64, u64)>, data: PatchData },
}

pub enum PatchData {
    Mem(Vec<u8>),
    File(ExtFile),
}

impl PatchData {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<()> {
        match self {
            PatchData::Mem(v) => {
                buf.copy_from_slice(&v[at as usize..at as usize + buf.len()]);
                Ok(())
            }
            PatchData::File(f) => f.read_at(at, buf),
        }
    }
}

/// The editing state of one stretch between saves.
struct Layer {
    pieces: Vec<Piece>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    saved_id: u64,
    base_id: u64,
    /// Saved while redo was pending: the states after this one (what `later` held then)
    later: Vec<Layer>,
}

fn relabel(ps: &mut [Piece], g: u32) {
    for p in ps.iter_mut().filter(|p| p.kind == Kind::Orig) {
        p.kind = Kind::Old(g);
    }
}

fn relabel_changes(cs: &mut [Change], g: u32) {
    for c in cs {
        relabel(&mut c.old, g);
        relabel(&mut c.new, g);
    }
}

/// Relabels the source's bytes as old data `g`, and marks the layer as not what the file holds.
fn relabel_layer(l: &mut Layer, g: u32) {
    l.saved_id = u64::MAX;
    relabel(&mut l.pieces, g);
    relabel_changes(&mut l.undo, g);
    relabel_changes(&mut l.redo, g);
    for x in &mut l.later {
        relabel_layer(x, g);
    }
}

fn has_redo(ls: &[Layer]) -> bool {
    ls.iter().any(|l| !l.redo.is_empty() || has_redo(&l.later))
}

/// Saves that changed the file and still keep their undo history (each keeps old bytes around).
const MAX_SAVES: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub kind: Kind,
    pub start: u64,
    pub len: u64,
}

/// 하나의 편집 기록. `pieces[at..at+new.len()]`가 `old`를 대체했다.
#[derive(Clone, Debug)]
struct Change {
    id: u64,
    at: usize,
    old: Vec<Piece>,
    new: Vec<Piece>,
    caret_before: u64,
    caret_after: u64,
    /// 같은 그룹 번호를 가진 연속된 변경은 한 번에 되돌린다.
    group: u64,
}

pub struct PieceTable {
    pub source: Box<dyn DataSource>,
    add: Vec<u8>,
    /// add 버퍼 앞부분 중 편집이 아닌 원래 내용(가져오기로 만든 데이터)의 길이
    base_add: u64,
    /// Kind::Ext 피스가 가리키는 임시 파일들 (되돌리기 기록이 남아 있는 동안 유지)
    ext: Vec<Arc<ExtFile>>,
    pieces: Vec<Piece>,
    starts: Vec<u64>,
    len: u64,
    undo: Vec<Change>,
    redo: Vec<Change>,
    next_id: u64,
    saved_id: u64,
    /// Version of the state with nothing to undo in this layer
    base_id: u64,
    group: u64,
    grouping: bool,
    /// Data before each save, read by `Kind::Old` pieces
    olds: Vec<OldData>,
    /// States before saves (latest last): undo continues into them past a save
    earlier: Vec<Layer>,
    /// States after saves that were undone past (for redo)
    later: Vec<Layer>,
}

impl PieceTable {
    pub fn new(source: Box<dyn DataSource>) -> Self {
        let mut t = Self {
            source,
            add: Vec::new(),
            base_add: 0,
            ext: Vec::new(),
            pieces: Vec::new(),
            starts: Vec::new(),
            len: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            saved_id: 0,
            base_id: 0,
            group: 0,
            grouping: false,
            olds: Vec::new(),
            earlier: Vec::new(),
            later: Vec::new(),
        };
        t.reset_to_source();
        t
    }

    /// 편집 기록을 모두 지우고 원본만 가리키게 한다(저장 직후 등).
    pub fn reset_to_source(&mut self) {
        let n = self.source.len();
        self.add.clear();
        self.base_add = 0;
        self.ext.clear();
        self.pieces.clear();
        if n > 0 {
            self.pieces.push(Piece { kind: Kind::Orig, start: 0, len: n });
        }
        self.undo.clear();
        self.redo.clear();
        self.olds.clear();
        self.earlier.clear();
        self.later.clear();
        self.base_id = self.fresh_id();
        self.saved_id = self.base_id;
        self.rebuild_starts(0);
    }

    /// Another program changed the file: keep the current edits on top of the new data, but drop
    /// the undo history, whose steps describe the old data.
    pub fn forget_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.earlier.clear();
        self.later.clear();
        self.base_id = self.fresh_id();
        self.saved_id = u64::MAX; // the file holds something else than these edits
    }

    fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Reads, from the source, the bytes that an in-place save of `runs` is about to overwrite.
    pub fn snapshot(&mut self, runs: &[(u64, u64)]) -> io::Result<OldData> {
        let total: u64 = runs.iter().map(|r| r.1).sum();
        let mut out = Vec::with_capacity(runs.len());
        let mut mem = Vec::new();
        let mut file = if total > 8 << 20 { Some(crate::extfile::ExtWriter::create()?) } else { None };
        let mut at = 0u64;
        let mut chunk = Vec::new();
        for &(off, len) in runs {
            out.push((off, len, at));
            let mut pos = off;
            while pos < off + len {
                let n = (off + len - pos).min(1 << 20) as usize;
                chunk.clear();
                chunk.resize(n, 0);
                let got = self.source.read_at(pos, &mut chunk)?;
                chunk[got..].fill(0);
                match file.as_mut() {
                    Some(w) => w.write(&chunk)?,
                    None => mem.extend_from_slice(&chunk),
                }
                pos += n as u64;
            }
            at += len;
        }
        let data = match file {
            Some(w) => PatchData::File(w.finish()?),
            None => PatchData::Mem(mem),
        };
        Ok(OldData::Patches { runs: out, data })
    }

    /// Records a save: the current data is now the saved file. `old` is the data as it was
    /// before (see `snapshot`); `new_source` replaces the source when the file was rewritten.
    /// The undo history stays: undoing past this point reads the old bytes from `old`.
    pub fn commit_save(&mut self, old: OldData, new_source: Option<Box<dyn DataSource>>) {
        if self.olds.len() >= MAX_SAVES {
            if let Some(s) = new_source {
                self.source = s;
            }
            self.reset_to_source();
            return;
        }
        // Old(g) reads the source as it was before this save. A save that wrote nothing needs
        // no entry: the label then reads the source, or the next save's entry, which is the same.
        let empty = matches!(&old, OldData::Patches { runs, .. } if runs.is_empty()) && new_source.is_none();
        let g = self.olds.len() as u32;
        if !empty {
            self.olds.push(old);
        }
        for l in &mut self.earlier {
            l.saved_id = u64::MAX; // older saved states are not what the file holds now
        }
        // Undo and redo both stay. With neither, the current state holds the same data as where
        // the layer below stands, and needs no layer of its own: that position is now the saved one.
        if !self.undo.is_empty() || !self.redo.is_empty() || has_redo(&self.later) {
            relabel(&mut self.pieces, g);
            relabel_changes(&mut self.undo, g);
            relabel_changes(&mut self.redo, g);
            for l in &mut self.later {
                relabel_layer(l, g);
            }
            let saved_id = self.state_id();
            self.earlier.push(Layer {
                pieces: std::mem::take(&mut self.pieces),
                undo: std::mem::take(&mut self.undo),
                redo: std::mem::take(&mut self.redo),
                saved_id,
                base_id: self.base_id,
                later: std::mem::take(&mut self.later),
            });
        } else {
            self.later.clear();
            if let Some(l) = self.earlier.last_mut() {
                l.saved_id = l.undo.last().map(|c| c.id).unwrap_or(l.base_id);
            }
        }
        if let Some(s) = new_source {
            self.source = s;
        }
        if self.earlier.is_empty() {
            // Nothing refers to old data any more
            self.olds.clear();
            self.add.clear();
            self.ext.clear();
            self.base_add = 0;
        }
        let n = self.source.len();
        self.pieces.clear();
        if n > 0 {
            self.pieces.push(Piece { kind: Kind::Orig, start: 0, len: n });
        }
        self.base_id = self.fresh_id();
        self.saved_id = self.base_id;
        self.rebuild_starts(0);
    }

    /// Makes `layer` current; the current state goes to `later` (undo) or `earlier` (redo).
    fn swap_layer(&mut self, layer: Layer, keep_current_in_later: bool) {
        let cur = Layer {
            pieces: std::mem::replace(&mut self.pieces, layer.pieces),
            undo: std::mem::replace(&mut self.undo, layer.undo),
            redo: std::mem::replace(&mut self.redo, layer.redo),
            saved_id: std::mem::replace(&mut self.saved_id, layer.saved_id),
            base_id: std::mem::replace(&mut self.base_id, layer.base_id),
            later: Vec::new(),
        };
        if keep_current_in_later {
            self.later.push(cur);
        } else {
            self.earlier.push(cur);
        }
        self.rebuild_starts(0);
    }

    /// Makes the layer saved with redo pending current again. The current state is only that save
    /// point (nothing of its own, or the redo would have been dropped), so it is let go.
    fn reenter_saved(&mut self) {
        let l = self.earlier.pop().unwrap();
        self.pieces = l.pieces;
        self.undo = l.undo;
        self.redo = l.redo;
        self.saved_id = l.saved_id;
        self.base_id = l.base_id;
        self.later = l.later;
        self.rebuild_starts(0);
    }

    /// True when the layer below was saved with redo pending (see `reenter_saved`).
    fn below_has_redo(&self) -> bool {
        self.undo.is_empty() && self.earlier.last().is_some_and(|l| !l.redo.is_empty() || !l.later.is_empty())
    }

    /// A new edit: everything that could be redone is gone, also past a save.
    fn drop_redo(&mut self) {
        self.redo.clear();
        self.later.clear();
        if let Some(l) = self.earlier.last_mut() {
            l.redo.clear();
            l.later.clear();
        }
    }

    /// Reads `buf.len()` bytes of the data before save `g`.
    fn read_old(&mut self, g: usize, off: u64, buf: &mut [u8]) -> io::Result<()> {
        if g >= self.olds.len() {
            let got = self.source.read_at(off, buf)?;
            buf[got..].fill(0);
            return Ok(());
        }
        if let OldData::Whole(s) = &mut self.olds[g] {
            let got = s.read_at(off, buf)?;
            buf[got..].fill(0);
            return Ok(());
        }
        let mut done = 0usize;
        while done < buf.len() {
            let pos = off + done as u64;
            let rest = buf.len() - done;
            let OldData::Patches { runs, data } = &self.olds[g] else { unreachable!() };
            let i = runs.partition_point(|r| r.0 + r.1 <= pos);
            match runs.get(i) {
                Some(&(ro, rl, at)) if ro <= pos => {
                    let n = ((ro + rl - pos) as usize).min(rest);
                    data.read_at(at + (pos - ro), &mut buf[done..done + n])?;
                    done += n;
                }
                next => {
                    let n = next.map(|r| (r.0 - pos) as usize).unwrap_or(rest).min(rest);
                    self.read_old(g + 1, pos, &mut buf[done..done + n])?;
                    done += n;
                }
            }
        }
        Ok(())
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    #[cfg(test)]
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// 내용이 바뀌면 달라지는 값(되돌리기 기록의 마지막 변경 번호).
    pub fn version(&self) -> u64 {
        self.state_id()
    }

    fn state_id(&self) -> u64 {
        self.undo.last().map(|c| c.id).unwrap_or(self.base_id)
    }

    pub fn is_modified(&self) -> bool {
        self.state_id() != self.saved_id
    }

    /// Total size of the earlier files undo reads from (replaced files kept on save, or the
    /// original after a save under another name).
    pub fn kept_len(&self) -> u64 {
        self.olds.iter().map(|o| if let OldData::Whole(s) = o { s.len() } else { 0 }).sum()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.earlier.iter().any(|l| !l.undo.is_empty())
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() || has_redo(&self.later) || (self.undo.is_empty() && self.earlier.last().is_some_and(|l| !l.redo.is_empty() || has_redo(&l.later)))
    }

    /// 여러 편집을 하나의 되돌리기 단위로 묶기 시작한다.
    pub fn begin_group(&mut self) {
        self.group += 1;
        self.grouping = true;
    }

    pub fn end_group(&mut self) {
        self.grouping = false;
    }

    fn rebuild_starts(&mut self, from: usize) {
        self.starts.truncate(from);
        let mut pos = if from == 0 {
            0
        } else {
            self.starts[from - 1] + self.pieces[from - 1].len
        };
        for p in &self.pieces[from..] {
            self.starts.push(pos);
            pos += p.len;
        }
        self.len = pos;
    }

    /// `offset`을 포함하는 피스의 인덱스.
    fn piece_at(&self, offset: u64) -> usize {
        self.starts.partition_point(|&s| s <= offset).saturating_sub(1)
    }

    /// `offset` 위치의 `del_len`바이트를 `data`로 바꾼다. 삽입·삭제·덮어쓰기 모두 이것으로 처리.
    pub fn replace(&mut self, offset: u64, del_len: u64, data: &[u8], caret_before: u64, caret_after: u64) {
        self.replace_impl(offset, del_len, data, None, caret_before, caret_after);
    }

    /// `offset` 위치의 `del_len`바이트를 길이 `undef_len`의 정의되지 않은 구간으로 바꾼다.
    #[cfg(test)]
    pub fn replace_with_undefined(&mut self, offset: u64, del_len: u64, undef_len: u64, caret_before: u64, caret_after: u64) {
        let extra = (undef_len > 0).then_some(Piece { kind: Kind::Undef, start: 0, len: undef_len });
        self.replace_impl(offset, del_len, &[], extra, caret_before, caret_after);
    }

    /// `offset` 위치의 `del_len`바이트를 임시 파일 `ext`의 [from, from+len) 내용으로 바꾼다.
    pub fn replace_with_ext(&mut self, offset: u64, del_len: u64, ext: &Arc<ExtFile>, from: u64, len: u64, caret_before: u64, caret_after: u64) {
        let i = match self.ext.iter().position(|e| Arc::ptr_eq(e, ext)) {
            Some(i) => i,
            None => {
                self.ext.push(ext.clone());
                self.ext.len() - 1
            }
        };
        let extra = (len > 0).then_some(Piece { kind: Kind::Ext(i as u32), start: from, len });
        self.replace_impl(offset, del_len, &[], extra, caret_before, caret_after);
    }

    fn replace_impl(&mut self, offset: u64, del_len: u64, data: &[u8], extra: Option<Piece>, caret_before: u64, caret_after: u64) {
        assert!(offset <= self.len);
        let del_len = del_len.min(self.len - offset);
        if del_len == 0 && data.is_empty() && extra.is_none() {
            return;
        }
        let end = offset + del_len;
        let n = self.pieces.len();
        // 바꿀 창 [a, b): offset을 포함하는 피스부터 end와 겹치는 마지막 피스까지.
        let mut a = if offset >= self.len { n } else { self.piece_at(offset) };
        let b = if del_len > 0 {
            self.starts.partition_point(|&s| s < end)
        } else if a < n && self.starts[a] < offset {
            a + 1
        } else {
            a
        };

        // 바로 앞 피스가 add 버퍼 끝에 붙어 있으면 이어 붙여서 피스 수를 줄인다.
        let left_empty = a >= b || self.starts[a] == offset;
        if left_empty && a > 0 {
            let prev = self.pieces[a - 1];
            if prev.kind == Kind::Add
                && prev.start + prev.len == self.add.len() as u64
                && self.add.len() as u64 > self.base_add
                && self.starts[a - 1] + prev.len == offset
                && !data.is_empty()
            {
                a -= 1;
            }
        }

        let mut new: Vec<Piece> = Vec::with_capacity(3);
        if a < b {
            let p = self.pieces[a];
            let s = self.starts[a];
            if s < offset {
                new.push(Piece { kind: p.kind, start: p.start, len: offset - s });
            }
        }
        if !data.is_empty() {
            let add_start = self.add.len() as u64;
            self.add.extend_from_slice(data);
            let piece = Piece { kind: Kind::Add, start: add_start, len: data.len() as u64 };
            match new.last_mut() {
                Some(last) if last.kind == Kind::Add && last.start + last.len == add_start && add_start > self.base_add => {
                    last.len += piece.len;
                }
                _ => new.push(piece),
            }
        }
        if let Some(p) = extra {
            new.push(p);
        }
        if a < b {
            let p = self.pieces[b - 1];
            let s = self.starts[b - 1];
            if s + p.len > end {
                let cut = end - s;
                new.push(Piece { kind: p.kind, start: p.start + cut, len: p.len - cut });
            }
        }

        let old: Vec<Piece> = self.pieces.splice(a..b, new.iter().copied()).collect();
        self.rebuild_starts(a);
        let id = self.next_id;
        self.next_id += 1;
        let group = if self.grouping {
            self.group
        } else {
            self.group += 1;
            self.group
        };
        self.undo.push(Change { id, at: a, old, new, caret_before, caret_after, group });
        self.drop_redo();
    }

    /// 겹치지 않고 정렬된 여러 범위를 같은 데이터로 한꺼번에 바꾼다(모두 바꾸기).
    /// 피스 목록을 한 번만 다시 만들므로 수백만 건도 빠르고, 되돌리기는 한 단계다.
    /// `data_for(찾은 길이)`가 그 길이의 일치 항목을 바꿀 데이터를 돌려준다(길이마다 한 번만 저장).
    pub fn replace_many(&mut self, ranges: &[(u64, u64)], data_for: impl Fn(u64) -> Vec<u8>, caret_before: u64, caret_after: u64) {
        if ranges.is_empty() {
            return;
        }
        let mut reps: std::collections::HashMap<u64, Piece> = std::collections::HashMap::new();
        let mut out: Vec<Piece> = Vec::with_capacity(self.pieces.len() + ranges.len() * 2);
        let mut idx = 0usize;
        let mut pos = 0u64;
        for &(off, len) in ranges {
            debug_assert!(off >= pos && off + len <= self.len);
            self.push_range(&mut out, &mut idx, pos, off);
            let rep = *reps.entry(len).or_insert_with(|| {
                let data = data_for(len);
                let start = self.add.len() as u64;
                self.add.extend_from_slice(&data);
                Piece { kind: Kind::Add, start, len: data.len() as u64 }
            });
            if rep.len > 0 {
                out.push(rep);
            }
            pos = off + len;
        }
        self.push_range(&mut out, &mut idx, pos, self.len);
        let old = std::mem::replace(&mut self.pieces, out);
        let new = self.pieces.clone();
        self.rebuild_starts(0);
        let id = self.next_id;
        self.next_id += 1;
        self.group += 1;
        self.undo.push(Change { id, at: 0, old, new, caret_before, caret_after, group: self.group });
        self.drop_redo();
    }

    /// 논리 범위 [from, to)를 이루는 피스 조각들을 `out`에 붙인다. `idx`는 앞으로만 움직인다.
    fn push_range(&self, out: &mut Vec<Piece>, idx: &mut usize, mut from: u64, to: u64) {
        while from < to {
            while *idx + 1 < self.pieces.len() && self.starts[*idx + 1] <= from {
                *idx += 1;
            }
            let p = self.pieces[*idx];
            let s = self.starts[*idx];
            let within = from - s;
            let n = (p.len - within).min(to - from);
            out.push(Piece { kind: p.kind, start: p.start + within, len: n });
            from += n;
        }
    }

    fn apply_reverse(&mut self, c: &Change) {
        self.pieces.splice(c.at..c.at + c.new.len(), c.old.iter().copied());
        self.rebuild_starts(c.at);
    }

    fn apply_forward(&mut self, c: &Change) {
        self.pieces.splice(c.at..c.at + c.old.len(), c.new.iter().copied());
        self.rebuild_starts(c.at);
    }

    /// 되돌리고, 되돌린 뒤의 캐럿 위치를 돌려준다.
    pub fn undo(&mut self) -> Option<u64> {
        // Past a save: the state before it holds the same data, so step into it and go on there
        while self.undo.is_empty() {
            if !self.earlier.iter().any(|l| !l.undo.is_empty()) {
                return None;
            }
            if self.below_has_redo() {
                self.reenter_saved();
            } else {
                let layer = self.earlier.pop().unwrap();
                self.swap_layer(layer, true);
            }
        }
        let group = self.undo.last()?.group;
        let mut caret = None;
        while self.undo.last().is_some_and(|c| c.group == group) {
            let c = self.undo.pop().unwrap();
            self.apply_reverse(&c);
            caret = Some(c.caret_before);
            self.redo.push(c);
        }
        caret
    }

    pub fn redo(&mut self) -> Option<u64> {
        while self.redo.is_empty() {
            if let Some(layer) = self.later.pop() {
                self.swap_layer(layer, false);
            } else if self.below_has_redo() {
                self.reenter_saved();
            } else {
                return None;
            }
        }
        let group = self.redo.last()?.group;
        let mut caret = None;
        while self.redo.last().is_some_and(|c| c.group == group) {
            let c = self.redo.pop().unwrap();
            self.apply_forward(&c);
            caret = Some(c.caret_after);
            self.undo.push(c);
        }
        // Back at a save: continue in the state after it (same data, reads the saved file)
        while self.redo.is_empty() && !self.later.is_empty() {
            let layer = self.later.pop().unwrap();
            self.swap_layer(layer, false);
        }
        caret
    }

    /// 편집이 반영된 데이터를 읽는다.
    pub fn read(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let want = (buf.len() as u64).min(self.len - offset) as usize;
        let mut i = self.piece_at(offset);
        let mut done = 0usize;
        while done < want && i < self.pieces.len() {
            let p = self.pieces[i];
            let s = self.starts[i];
            let pos = offset + done as u64;
            let within = pos - s;
            let n = ((p.len - within) as usize).min(want - done);
            match p.kind {
                Kind::Add => {
                    let st = (p.start + within) as usize;
                    buf[done..done + n].copy_from_slice(&self.add[st..st + n]);
                }
                Kind::Orig => {
                    let got = self.source.read_at(p.start + within, &mut buf[done..done + n])?;
                    if got < n {
                        buf[done + got..done + n].fill(0);
                    }
                }
                Kind::Undef => buf[done..done + n].fill(0),
                Kind::Ext(e) => self.ext[e as usize].read_at(p.start + within, &mut buf[done..done + n])?,
                Kind::Old(g) => self.read_old(g as usize, p.start + within, &mut buf[done..done + n])?,
            }
            done += n;
            i += 1;
        }
        Ok(done)
    }

    pub fn read_vec(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let len = len.min(self.len.saturating_sub(offset));
        let mut v = vec![0u8; len as usize];
        let n = self.read(offset, &mut v)?;
        v.truncate(n);
        Ok(v)
    }

    /// `offset`부터 `len`바이트 범위에서 각 바이트가 편집되었는지 표시한다.
    pub fn modified_mask(&self, offset: u64, out: &mut [bool]) {
        out.fill(false);
        if offset >= self.len {
            return;
        }
        let end = offset + out.len() as u64;
        let mut i = self.piece_at(offset);
        while i < self.pieces.len() && self.starts[i] < end {
            let p = self.pieces[i];
            let s = self.starts[i];
            let changed = match p.kind {
                Kind::Add => p.start + p.len > self.base_add,
                Kind::Ext(_) => true,
                // 원본 바이트라도 위치가 밀렸으면 "변경됨"이 아니다(HxD도 내용 기준이 아닌 편집 기준).
                Kind::Orig | Kind::Undef | Kind::Old(_) => false,
            };
            if changed {
                let from = s.max(offset);
                let to = (s + p.len).min(end);
                for k in from..to {
                    out[(k - offset) as usize] = true;
                }
            }
            i += 1;
        }
    }

    /// 원본 파일에 길이를 바꾸지 않고 덮어쓸 수 있는지(원본 피스가 모두 제자리인지).
    pub fn is_in_place(&self) -> bool {
        self.len == self.source.len()
            && self
                .pieces
                .iter()
                .zip(&self.starts)
                .all(|(p, &s)| match p.kind {
                    Kind::Add | Kind::Ext(_) => true,
                    Kind::Orig => p.start == s,
                    // Old bytes that still come from the source itself must not move either: they
                    // would be read from the file while it is being written
                    Kind::Old(g) => p.start == s || !self.old_reads_source(g),
                    Kind::Undef => false,
                })
    }

    /// `offset`부터 `out.len()`바이트 중 원본에서 읽을 수 없는 바이트(`??`로 표시).
    pub fn unreadable_mask(&mut self, offset: u64, out: &mut [bool]) {
        out.fill(false);
        if offset >= self.len {
            return;
        }
        let end = offset + out.len() as u64;
        let mut i = self.piece_at(offset);
        while i < self.pieces.len() && self.starts[i] < end {
            let (p, s) = (self.pieces[i], self.starts[i]);
            let old = match p.kind {
                Kind::Old(g) if self.old_reads_source(g) => Some(g as usize),
                _ => None,
            };
            if p.kind == Kind::Orig || old.is_some() {
                let from = s.max(offset);
                let to = (s + p.len).min(end);
                let slice = &mut out[(from - offset) as usize..(to - offset) as usize];
                let src_at = p.start + (from - s);
                self.source.unreadable(src_at, slice);
                // Past the end of the source (the file got smaller outside rhex): no data there
                let src_len = self.source.len();
                let gone_from = src_len.saturating_sub(src_at).min(slice.len() as u64) as usize;
                slice[gone_from..].fill(true);
                // Bytes kept from before a save are there whatever the source says
                for o in old.map(|g| self.olds.get(g..).unwrap_or_default()).unwrap_or_default() {
                    let OldData::Patches { runs, .. } = o else { continue };
                    let src_end = src_at + slice.len() as u64;
                    let first = runs.partition_point(|r| r.0 + r.1 <= src_at);
                    for &(ro, rl, _) in runs[first..].iter().take_while(|r| r.0 < src_end) {
                        slice[(ro.max(src_at) - src_at) as usize..((ro + rl).min(src_end) - src_at) as usize].fill(false);
                    }
                }
            }
            i += 1;
        }
    }

    /// `pos` 이상에서 읽을 수 있는 첫 위치 (크기 고정 소스는 논리 오프셋 = 원본 오프셋). 없으면 None.
    pub fn next_data(&self, pos: u64) -> Option<u64> {
        let Some(r) = self.source.data_ranges() else { return (pos < self.len).then_some(pos) };
        let i = r.partition_point(|x| x.1 <= pos);
        r.get(i).map(|x| x.0.max(pos)).filter(|&p| p < self.len)
    }

    /// `pos` 이하에서, 바로 앞 바이트를 읽을 수 있는 가장 큰 끝 위치. 없으면 None.
    pub fn prev_data_end(&self, pos: u64) -> Option<u64> {
        let Some(r) = self.source.data_ranges() else { return (pos > 0).then_some(pos) };
        let i = r.partition_point(|x| x.0 < pos);
        if i == 0 {
            return None;
        }
        Some(r[i - 1].1.min(pos))
    }

    /// 읽을 수 있는 구간 (시작, 끝). `before`면 `pos` 바로 앞 바이트가 든 구간, 아니면 `pos`가 든 구간.
    /// 구간 정보가 없는 소스는 전체 (0, len).
    pub fn data_span(&self, pos: u64, before: bool) -> (u64, u64) {
        let Some(r) = self.source.data_ranges() else { return (0, self.len) };
        let i = if before { r.partition_point(|x| x.0 < pos).checked_sub(1) } else { Some(r.partition_point(|x| x.1 <= pos)) };
        match i.and_then(|i| r.get(i)) {
            Some(&(a, b)) => (a, b.min(self.len)),
            None => (pos, pos),
        }
    }

    /// `offset`부터 `out.len()`바이트 중 정의되지 않은 바이트 표시.
    pub fn undefined_mask(&self, offset: u64, out: &mut [bool]) {
        out.fill(false);
        if offset >= self.len {
            return;
        }
        let end = offset + out.len() as u64;
        let mut i = self.piece_at(offset);
        while i < self.pieces.len() && self.starts[i] < end {
            let (p, s) = (self.pieces[i], self.starts[i]);
            if p.kind == Kind::Undef {
                for k in s.max(offset)..(s + p.len).min(end) {
                    out[(k - offset) as usize] = true;
                }
            }
            i += 1;
        }
    }

    /// [from, to) 안의 정의된 구간들 (시작, 끝). 이웃한 구간은 합친다.
    pub fn defined_runs(&self, from: u64, to: u64) -> Vec<(u64, u64)> {
        let to = to.min(self.len);
        let mut out: Vec<(u64, u64)> = Vec::new();
        if from >= to {
            return out;
        }
        let mut i = self.piece_at(from);
        while i < self.pieces.len() && self.starts[i] < to {
            let (p, s) = (self.pieces[i], self.starts[i]);
            if p.kind != Kind::Undef {
                let (a, b) = (s.max(from), (s + p.len).min(to));
                match out.last_mut() {
                    Some(last) if last.1 == a => last.1 = b,
                    _ => out.push((a, b)),
                }
            }
            i += 1;
        }
        out
    }

    /// (주소, 데이터) 조각들로 새 테이블을 만든다. 조각 사이와 0번지 앞의 빈틈은 정의되지 않은 구간.
    /// 조각은 주소순으로 정렬되어 있고 겹치지 않아야 한다.
    pub fn from_segments(segments: &[(u64, Vec<u8>)]) -> Self {
        let mut t = Self::new(Box::new(crate::source::EmptySource));
        let mut pos = 0u64;
        for (addr, data) in segments {
            if data.is_empty() {
                continue;
            }
            if *addr > pos {
                t.pieces.push(Piece { kind: Kind::Undef, start: 0, len: addr - pos });
            }
            let start = t.add.len() as u64;
            t.add.extend_from_slice(data);
            match t.pieces.last_mut() {
                Some(l) if l.kind == Kind::Add && l.start + l.len == start => l.len += data.len() as u64,
                _ => t.pieces.push(Piece { kind: Kind::Add, start, len: data.len() as u64 }),
            }
            pos = addr + data.len() as u64;
        }
        t.base_add = t.add.len() as u64;
        t.rebuild_starts(0);
        t
    }

    /// 제자리 저장에 쓸, 원본이 아닌 바이트 구간들 (논리 오프셋, 길이). 내용은 `read`로 읽는다.
    pub fn changed_runs(&self) -> Vec<(u64, u64)> {
        let mut out: Vec<(u64, u64)> = Vec::new();
        let mut push = |s: u64, len: u64| match out.last_mut() {
            Some(l) if l.0 + l.1 == s => l.1 += len,
            _ => out.push((s, len)),
        };
        let mut patched: std::collections::HashMap<u32, Vec<(u64, u64)>> = Default::default();
        for (p, &s) in self.pieces.iter().zip(&self.starts) {
            match p.kind {
                Kind::Add | Kind::Ext(_) => push(s, p.len),
                // After undoing past a save, only what those saves overwrote differs from the
                // source. The rest is the source itself: on a disk or in process memory that is
                // nearly everything, and must not be written (or even read) again.
                Kind::Old(g) if p.start == s && self.old_reads_source(g) => {
                    let runs = patched.entry(g).or_insert_with(|| self.patched_since(g));
                    let end = s + p.len;
                    let first = runs.partition_point(|r| r.1 <= s);
                    for &(a, b) in runs[first..].iter().take_while(|r| r.0 < end) {
                        push(a.max(s), b.min(end) - a.max(s));
                    }
                }
                Kind::Old(_) => push(s, p.len),
                Kind::Orig | Kind::Undef => {}
            }
        }
        out
    }

    /// Whether old data `g` is, outside of the bytes kept at saves, read from the source itself.
    fn old_reads_source(&self, g: u32) -> bool {
        !self.olds.iter().skip(g as usize).any(|o| matches!(o, OldData::Whole(_)))
    }

    /// The ranges (start, end) overwritten by save `g` and the later ones, sorted and joined.
    fn patched_since(&self, g: u32) -> Vec<(u64, u64)> {
        let mut all: Vec<(u64, u64)> = Vec::new();
        for o in self.olds.iter().skip(g as usize) {
            if let OldData::Patches { runs, .. } = o {
                all.extend(runs.iter().map(|r| (r.0, r.0 + r.1)));
            }
        }
        all.sort_unstable();
        let mut out: Vec<(u64, u64)> = Vec::with_capacity(all.len());
        for (a, b) in all {
            match out.last_mut() {
                Some(l) if a <= l.1 => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Vec<u8>);
    impl DataSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let o = offset as usize;
            let n = buf.len().min(self.0.len().saturating_sub(o));
            buf[..n].copy_from_slice(&self.0[o..o + n]);
            Ok(n)
        }
    }

    /// A source whose bytes the test can change, like a file being saved.
    struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl DataSource for Shared {
        fn len(&self) -> u64 {
            self.0.lock().unwrap().len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let v = self.0.lock().unwrap();
            let o = (offset as usize).min(v.len());
            let n = buf.len().min(v.len() - o);
            buf[..n].copy_from_slice(&v[o..o + n]);
            Ok(n)
        }
    }

    /// Undo and redo go on across saves (in place and rewritten), and the data at every step
    /// matches what it was, even though the file under the table changed.
    #[test]
    fn undo_redo_across_saves() {
        let orig: Vec<u8> = (0..300u32).map(|i| (i * 13) as u8).collect();
        let file = std::sync::Arc::new(std::sync::Mutex::new(orig.clone()));
        let mut t = PieceTable::new(Box::new(Shared(file.clone())));
        let mut seed = 777u64;
        let mut rnd = |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m.max(1)
        };
        let mut model = orig.clone();
        let mut history = vec![model.clone()];
        for phase in 0..8 {
            let in_place = phase % 2 == 0;
            for _ in 0..40 {
                let len = model.len() as u64;
                let off = rnd(len);
                if in_place {
                    let n = rnd(4).min(len - off).max(1);
                    let data: Vec<u8> = (0..n).map(|_| rnd(256) as u8).collect();
                    t.replace(off, n, &data, 0, 0);
                    model.splice(off as usize..(off + n) as usize, data);
                } else {
                    let del = rnd(4).min(len - off);
                    let ins: Vec<u8> = (0..rnd(4)).map(|_| rnd(256) as u8).collect();
                    if del == 0 && ins.is_empty() {
                        continue;
                    }
                    t.replace(off, del, &ins, 0, 0);
                    model.splice(off as usize..(off + del) as usize, ins);
                }
                history.push(model.clone());
            }
            assert_eq!(all(&mut t), model);
            // Save
            if t.is_in_place() {
                let runs = t.changed_runs();
                let old = t.snapshot(&runs).unwrap();
                {
                    let mut f = file.lock().unwrap();
                    for &(o, l) in &runs {
                        f[o as usize..(o + l) as usize].copy_from_slice(&model[o as usize..(o + l) as usize]);
                    }
                }
                t.commit_save(old, None);
            } else {
                let prev = std::mem::replace(&mut *file.lock().unwrap(), model.clone());
                t.commit_save(OldData::Whole(Box::new(Mem(prev))), Some(Box::new(Shared(file.clone()))));
            }
            assert!(!t.is_modified());
            assert_eq!(all(&mut t), model);
        }
        // A few edits after the last save, then all the way back
        t.replace(5, 2, b"xyz", 0, 0);
        model.splice(5..7, b"xyz".iter().copied());
        history.push(model.clone());
        let mut steps = history.len() - 1;
        let mut back = history.clone();
        while t.can_undo() {
            t.undo();
            back.pop();
            steps -= 1;
            assert_eq!(&all(&mut t), back.last().unwrap(), "undo step {steps}");
        }
        assert_eq!(steps, 0);
        assert_eq!(all(&mut t), orig);
        assert!(t.is_modified(), "the original is not what the file holds now");
        // And all the way forward again
        let mut i = 0;
        while t.can_redo() {
            t.redo();
            i += 1;
            assert_eq!(all(&mut t), history[i], "redo step {i}");
        }
        assert_eq!(i, history.len() - 1);
        assert!(t.is_modified());
        t.undo();
        assert!(!t.is_modified(), "back at the last save");
        // An edit after undoing past a save drops the redo beyond it
        for _ in 0..50 {
            t.undo();
        }
        t.replace(0, 1, b"Q", 0, 0);
        assert!(!t.can_redo());
        let mut cur = all(&mut t);
        assert_eq!(cur[0], b'Q');
        t.undo();
        cur = all(&mut t);
        assert_eq!(cur, history[history.len() - 2 - 50]);
    }

    /// Saving keeps redo too: undo some steps (past an earlier save), save, then redo forward
    /// again and undo back, and every step still has the right data.
    #[test]
    fn save_keeps_redo() {
        let file = std::sync::Arc::new(std::sync::Mutex::new(b"abcdefgh".to_vec()));
        let mut t = PieceTable::new(Box::new(Shared(file.clone())));
        let save = |t: &mut PieceTable| {
            let now = all(t);
            if t.is_in_place() {
                let runs = t.changed_runs();
                let old = t.snapshot(&runs).unwrap();
                *file.lock().unwrap() = now;
                t.commit_save(old, None);
            } else {
                let prev = std::mem::replace(&mut *file.lock().unwrap(), now);
                t.commit_save(OldData::Whole(Box::new(Mem(prev))), Some(Box::new(Shared(file.clone()))));
            }
        };
        let mut states = vec![all(&mut t)];
        t.replace(0, 1, b"X", 0, 0);
        states.push(all(&mut t));
        save(&mut t);
        t.replace(2, 0, b"YY", 0, 0);
        states.push(all(&mut t));
        t.replace(7, 1, b"", 0, 0);
        states.push(all(&mut t));
        save(&mut t);
        // Back to the very start (past both saves), and save there
        for i in (0..3).rev() {
            t.undo();
            assert_eq!(all(&mut t), states[i]);
        }
        assert!(!t.can_undo());
        save(&mut t);
        assert_eq!(*file.lock().unwrap(), states[0]);
        assert!(!t.is_modified());
        assert!(t.can_redo(), "redo survives the save");
        for i in 1..4 {
            t.redo();
            assert_eq!(all(&mut t), states[i], "redo {i}");
            assert!(t.is_modified());
        }
        assert!(!t.can_redo());
        for i in (0..3).rev() {
            t.undo();
            assert_eq!(all(&mut t), states[i], "undo {i}");
        }
        assert!(!t.is_modified(), "back at what the file holds");
        // Half way, save, and a new edit drops the redo
        t.redo();
        save(&mut t);
        assert!(t.can_redo());
        t.replace(0, 0, b"Z", 0, 0);
        assert!(!t.can_redo());
        t.undo();
        assert_eq!(all(&mut t), states[1]);
        assert!(!t.is_modified());
        t.undo();
        assert_eq!(all(&mut t), states[0]);
    }

    /// Random edits, undos, redos and saves (in place and rewritten) against a simple model:
    /// a list of states and a position in it. After every step the data, can_undo/can_redo and
    /// the modified flag must match the model.
    #[test]
    fn random_history_with_saves_matches_model() {
        for run in 0..50u64 {
            let file = std::sync::Arc::new(std::sync::Mutex::new((0..64u32).map(|i| i as u8).collect::<Vec<u8>>()));
            let mut t = PieceTable::new(Box::new(Shared(file.clone())));
            let mut seed = 0x1234_5678 ^ (run * 0x9E37_79B9);
            let mut rnd = move |m: u64| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed % m.max(1)
            };
            let mut states = vec![file.lock().unwrap().clone()];
            let mut pos = 0usize;
            let mut saved = 0usize;
            let mut log: Vec<String> = Vec::new();
            for step in 0..600 {
                match rnd(10) {
                    0..=4 => {
                        let cur = states[pos].clone();
                        let len = cur.len() as u64;
                        let off = rnd(len + 1);
                        let (del, ins): (u64, Vec<u8>) = if rnd(2) == 0 && off < len {
                            let n = (rnd(3) + 1).min(len - off);
                            (n, (0..n).map(|_| rnd(256) as u8).collect())
                        } else {
                            (rnd(3).min(len - off), (0..rnd(3)).map(|_| rnd(256) as u8).collect())
                        };
                        if del == 0 && ins.is_empty() {
                            continue;
                        }
                        t.replace(off, del, &ins, 0, 0);
                        let mut next = cur;
                        next.splice(off as usize..(off + del) as usize, ins);
                        states.truncate(pos + 1);
                        states.push(next);
                        pos += 1;
                        log.push(format!("edit->{pos}"));
                        if saved > pos - 1 && saved >= states.len() - 1 {
                            saved = usize::MAX; // the saved state was in the dropped redo
                        }
                    }
                    5 | 6 => {
                        if pos > 0 {
                            assert!(t.can_undo(), "run {run} step {step}");
                            t.undo();
                            pos -= 1;
                            log.push(format!("undo->{pos}"));
                        } else {
                            assert!(!t.can_undo(), "run {run} step {step}");
                        }
                    }
                    7 | 8 => {
                        if pos + 1 < states.len() {
                            assert!(t.can_redo(), "run {run} step {step}");
                            t.redo();
                            pos += 1;
                            log.push(format!("redo->{pos}"));
                        } else {
                            assert!(!t.can_redo(), "run {run} step {step}");
                        }
                    }
                    _ => {
                        let now = states[pos].clone();
                        if t.is_in_place() {
                            let runs = t.changed_runs();
                            let old = t.snapshot(&runs).unwrap();
                            *file.lock().unwrap() = now;
                            t.commit_save(old, None);
                        } else {
                            let prev = std::mem::replace(&mut *file.lock().unwrap(), now);
                            t.commit_save(OldData::Whole(Box::new(Mem(prev))), Some(Box::new(Shared(file.clone()))));
                        }
                        saved = pos;
                        log.push(format!("SAVE@{pos} inplace={}", t.earlier.len()));
                    }
                }
                assert_eq!(all(&mut t), states[pos], "run {run} step {step}");
                assert_eq!(t.is_modified(), saved != pos, "run {run} step {step}: modified flag; saved={saved} log={:?}", &log[log.len().saturating_sub(40)..]);
            }
        }
    }

    /// Undoing past a save and saving again writes only what the saves had changed, not the
    /// whole source (process memory is 128 TB long).
    #[test]
    fn save_after_undo_past_save_writes_only_the_changes() {
        let mut t = table(&[7u8; 1000]);
        let save = |t: &mut PieceTable| {
            assert!(t.is_in_place());
            let runs = t.changed_runs();
            let old = t.snapshot(&runs).unwrap();
            t.commit_save(old, None);
            runs
        };
        t.replace(100, 4, b"ABCD", 0, 0);
        assert_eq!(save(&mut t), vec![(100, 4)]);
        t.replace(102, 4, b"wxyz", 0, 0);
        t.replace(500, 1, b"!", 0, 0);
        assert_eq!(save(&mut t), vec![(102, 4), (500, 1)]);
        t.undo();
        assert_eq!(t.changed_runs(), vec![(102, 4), (500, 1)]);
        t.undo();
        t.undo();
        assert_eq!(t.changed_runs(), vec![(100, 6), (500, 1)]);
        assert_eq!(t.read_vec(98, 10).unwrap(), vec![7u8; 10]);
    }

    /// Old bytes that moved are read from the file being saved, so it must be rewritten.
    #[test]
    fn moved_old_bytes_are_not_saved_in_place() {
        let mut t = table(&[1, 2, 3, 4, 5, 6, 7, 8]);
        t.replace(0, 0, &[9], 0, 0);
        t.replace(8, 1, &[], 0, 0); // same length, everything moved by one
        assert!(!t.is_in_place());
        t.replace(0, 8, &[8, 7, 6, 5, 4, 3, 2, 1], 0, 0);
        assert!(t.is_in_place());
        let old = t.snapshot(&t.changed_runs()).unwrap();
        t.commit_save(old, None);
        t.undo();
        assert!(!t.is_in_place());
    }

    fn table(s: &[u8]) -> PieceTable {
        PieceTable::new(Box::new(Mem(s.to_vec())))
    }

    fn all(t: &mut PieceTable) -> Vec<u8> {
        let l = t.len();
        t.read_vec(0, l).unwrap()
    }

    /// 무작위 편집을 단순 Vec 모델과 비교하고, 전부 되돌려서 원본이 되는지 확인한다.
    #[test]
    fn random_edits_match_model() {
        let orig: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
        let mut t = table(&orig);
        let mut model = orig.clone();
        let mut seed = 12345u64;
        let mut rnd = |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m.max(1)
        };
        let mut history = vec![model.clone()];
        for _ in 0..2000 {
            let len = model.len() as u64;
            let off = rnd(len + 1);
            let del = rnd(5).min(len - off);
            let ins: Vec<u8> = (0..rnd(4)).map(|_| rnd(256) as u8).collect();
            if del == 0 && ins.is_empty() {
                continue;
            }
            t.replace(off, del, &ins, 0, 0);
            model.splice(off as usize..(off + del) as usize, ins);
            assert_eq!(all(&mut t), model);
            history.push(model.clone());
        }
        while t.can_undo() {
            t.undo();
            history.pop();
            assert_eq!(&all(&mut t), history.last().unwrap());
        }
        assert_eq!(all(&mut t), orig);
        assert!(!t.is_modified());
        // 다시 실행해도 마지막 상태로 돌아와야 한다.
        while t.can_redo() {
            t.redo();
        }
        assert_eq!(all(&mut t), model);
    }

    #[test]
    fn typing_merges_pieces() {
        let mut t = table(b"");
        for (i, b) in b"hello world".iter().enumerate() {
            t.replace(i as u64, 0, &[*b], 0, 0);
        }
        assert_eq!(all(&mut t), b"hello world");
        assert_eq!(t.pieces().len(), 1);
    }

    #[test]
    fn overwrite_keeps_in_place() {
        let mut t = table(b"abcdef");
        t.replace(2, 1, b"X", 0, 0);
        t.replace(3, 1, b"Y", 0, 0);
        assert_eq!(all(&mut t), b"abXYef");
        assert!(t.is_in_place());
        t.replace(0, 0, b"!", 0, 0);
        assert!(!t.is_in_place());
    }

    #[test]
    fn replace_many_matches_model() {
        let mut t = table(b"aXbXXcX");
        t.replace(0, 0, b"X", 0, 0); // "XaXbXXcX"
        t.replace_many(&[(0, 1), (2, 1), (4, 1), (5, 1), (7, 1)], |_| b"yz".to_vec(), 0, 0);
        assert_eq!(all(&mut t), b"yzayzbyzyzcyz");
        t.undo();
        assert_eq!(all(&mut t), b"XaXbXXcX");
        t.redo();
        assert_eq!(all(&mut t), b"yzayzbyzyzcyz");
        // 빈 데이터로 바꾸면 삭제
        let mut t = table(b"a1b1c");
        t.replace_many(&[(1, 1), (3, 1)], |_| Vec::new(), 0, 0);
        assert_eq!(all(&mut t), b"abc");
    }

    #[test]
    fn undefined_sections() {
        let mut t = PieceTable::from_segments(&[(2, b"ab".to_vec()), (4, b"cd".to_vec()), (10, b"z".to_vec())]);
        assert_eq!(t.len(), 11);
        assert_eq!(t.defined_runs(0, 11), vec![(2, 6), (10, 11)]);
        let mut m = [false; 11];
        t.undefined_mask(0, &mut m);
        assert_eq!(m, [true, true, false, false, false, false, true, true, true, true, false]);
        let mut md = [false; 11];
        t.modified_mask(0, &mut md);
        assert_eq!(md, [false; 11]);
        // 빈틈에 덮어쓰면 정의된다
        t.replace(7, 1, b"Q", 0, 0);
        assert_eq!(t.defined_runs(0, 11), vec![(2, 6), (7, 8), (10, 11)]);
        t.modified_mask(0, &mut md);
        assert_eq!(md.iter().filter(|x| **x).count(), 1);
        // 가져온 데이터 바로 뒤에 덧붙여도 가져온 바이트는 변경 표시가 아니다
        t.replace(11, 0, b"!", 0, 0);
        let mut md2 = [false; 12];
        t.modified_mask(0, &mut md2);
        assert_eq!(md2.iter().filter(|x| **x).count(), 2);
        t.undo();
        assert_eq!(all(&mut t), b"\0\0abcd\0Q\0\0z");
        t.undo();
        assert_eq!(t.defined_runs(0, 11), vec![(2, 6), (10, 11)]);
        t.replace_with_undefined(2, 2, 3, 0, 0);
        assert_eq!(t.len(), 12);
        assert_eq!(t.defined_runs(0, 12), vec![(5, 7), (11, 12)]);
        assert!(!t.is_in_place());
    }

    #[test]
    fn ext_pieces_read_save_and_undo() {
        let mut w = crate::extfile::ExtWriter::create().unwrap();
        w.write(b"0123456789").unwrap();
        let ext = Arc::new(w.finish().unwrap());
        let mut t = table(b"abcdef");
        t.replace_with_ext(2, 1, &ext, 3, 4, 0, 0); // c -> 3456
        assert_eq!(all(&mut t), b"ab3456def");
        assert!(!t.is_in_place());
        let mut m = [false; 9];
        t.modified_mask(0, &mut m);
        assert_eq!(m, [false, false, true, true, true, true, false, false, false]);
        t.undo();
        assert_eq!(all(&mut t), b"abcdef");
        // 덮어쓰기만 하면 제자리 저장 가능, 바뀐 구간은 하나로 합쳐진다
        t.replace_with_ext(1, 2, &ext, 0, 2, 0, 0);
        t.replace(3, 1, b"Z", 0, 0);
        assert_eq!(all(&mut t), b"a01Zef");
        assert!(t.is_in_place());
        assert_eq!(t.changed_runs(), vec![(1, 3)]);
        drop(ext); // 테이블이 아직 참조를 갖고 있다
        assert_eq!(all(&mut t), b"a01Zef");
    }

    #[test]
    fn grouped_undo() {
        let mut t = table(b"0123");
        t.begin_group();
        t.replace(0, 1, b"a", 0, 0);
        t.replace(1, 1, b"b", 0, 0);
        t.end_group();
        t.replace(2, 1, b"c", 0, 0);
        t.undo();
        assert_eq!(all(&mut t), b"ab23");
        t.undo();
        assert_eq!(all(&mut t), b"0123");
    }
}
