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
}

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
    group: u64,
    grouping: bool,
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
            group: 0,
            grouping: false,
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
        self.saved_id = 0;
        self.rebuild_starts(0);
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// 내용이 바뀌면 달라지는 값(되돌리기 기록의 마지막 변경 번호).
    pub fn version(&self) -> u64 {
        self.state_id()
    }

    fn state_id(&self) -> u64 {
        self.undo.last().map(|c| c.id).unwrap_or(0)
    }

    pub fn is_modified(&self) -> bool {
        self.state_id() != self.saved_id
    }

    pub fn mark_saved(&mut self) {
        self.saved_id = self.state_id();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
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
        self.redo.clear();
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
        self.redo.clear();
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
        let group = self.redo.last()?.group;
        let mut caret = None;
        while self.redo.last().is_some_and(|c| c.group == group) {
            let c = self.redo.pop().unwrap();
            self.apply_forward(&c);
            caret = Some(c.caret_after);
            self.undo.push(c);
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
                Kind::Orig | Kind::Undef => false,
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
                .all(|(p, &s)| matches!(p.kind, Kind::Add | Kind::Ext(_)) || (p.kind == Kind::Orig && p.start == s))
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
            if p.kind == Kind::Orig {
                let from = s.max(offset);
                let to = (s + p.len).min(end);
                let slice = &mut out[(from - offset) as usize..(to - offset) as usize];
                self.source.unreadable(p.start + (from - s), slice);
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

    /// 정의되지 않은 구간이 하나라도 있는지.
    pub fn has_undefined(&self) -> bool {
        self.pieces.iter().any(|p| p.kind == Kind::Undef)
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
        for (p, &s) in self.pieces.iter().zip(&self.starts) {
            if matches!(p.kind, Kind::Add | Kind::Ext(_)) {
                match out.last_mut() {
                    Some(l) if l.0 + l.1 == s => l.1 += p.len,
                    _ => out.push((s, p.len)),
                }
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
