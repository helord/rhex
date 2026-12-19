//! Byte-by-byte comparison of two documents: finds the next (or previous) run of differing bytes.
//! Runs one chunk per call so a large comparison does not freeze the window.

use crate::buffer::PieceTable;

/// Bytes compared per call.
const CHUNK: u64 = if cfg!(test) { 7 } else { 1 << 20 };
/// A difference run is followed at most this far (the next search continues after it).
const RUN_MAX: u64 = 64 << 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing found in this chunk: continue at this position
    More(u64),
    /// The bytes in [start, end) differ (past the end of the shorter document counts as different)
    Found(u64, u64),
    /// No more differences in this direction
    Done,
    /// This offset could not be read in document A (`false`) or B (`true`): the comparison stops,
    /// because "no differences" would not be true
    Unreadable(u64, bool),
}

/// Reads exactly `n` bytes, or returns the first offset that could not be read.
fn read_exact(t: &mut PieceTable, pos: u64, n: u64) -> Result<Vec<u8>, u64> {
    match t.read_vec(pos, n) {
        Ok(v) if v.len() as u64 == n => {
            // Bytes the source could not read (bad sectors, gaps in process memory) are not data
            let mut bad = vec![false; n as usize];
            t.unreadable_mask(pos, &mut bad);
            match bad.iter().position(|&b| b) {
                Some(i) => Err(pos + i as u64),
                None => Ok(v),
            }
        }
        Ok(v) => Err(pos + v.len() as u64),
        Err(_) => Err(pos),
    }
}

fn read_pair(a: &mut PieceTable, b: &mut PieceTable, pos: u64, n: u64) -> Result<(Vec<u8>, Vec<u8>), Step> {
    let x = read_exact(a, pos, n).map_err(|o| Step::Unreadable(o, false))?;
    let y = read_exact(b, pos, n).map_err(|o| Step::Unreadable(o, true))?;
    Ok((x, y))
}

/// One step of the comparison from `pos`: forward looks at bytes from `pos` on, backward at the
/// bytes before `pos`.
pub fn step(a: &mut PieceTable, b: &mut PieceTable, pos: u64, forward: bool) -> Step {
    let (la, lb) = (a.len(), b.len());
    let (min, max) = (la.min(lb), la.max(lb));
    if forward {
        if pos >= max {
            return Step::Done;
        }
        if pos >= min {
            // One document ended: the rest of the other one is the difference
            return Step::Found(pos, max);
        }
        let n = CHUNK.min(min - pos);
        let (x, y) = match read_pair(a, b, pos, n) {
            Ok(p) => p,
            Err(s) => return s,
        };
        let Some(i) = x.iter().zip(&y).position(|(p, q)| p != q) else { return Step::More(pos + n) };
        let s = pos + i as u64;
        // Follow the run to its end (up to RUN_MAX)
        let ext = RUN_MAX.min(min - s);
        let (x, y) = match read_pair(a, b, s, ext) {
            Ok(p) => p,
            Err(st) => return st,
        };
        let e = match x.iter().zip(&y).position(|(p, q)| p == q) {
            Some(j) => s + j as u64,
            None => s + ext,
        };
        Step::Found(s, e.max(s + 1))
    } else {
        if pos == 0 {
            return Step::Done;
        }
        if pos > min {
            return Step::Found(min, pos.min(max));
        }
        let s0 = pos.saturating_sub(CHUNK);
        let (x, y) = match read_pair(a, b, s0, pos - s0) {
            Ok(p) => p,
            Err(st) => return st,
        };
        let Some(i) = x.iter().zip(&y).rposition(|(p, q)| p != q) else {
            return if s0 == 0 { Step::Done } else { Step::More(s0) };
        };
        let e = s0 + i as u64 + 1;
        // Follow the run back to its start (up to RUN_MAX)
        let from = e.saturating_sub(RUN_MAX);
        let (x, y) = match read_pair(a, b, from, e - from) {
            Ok(p) => p,
            Err(st) => return st,
        };
        let s = match x.iter().zip(&y).rposition(|(p, q)| p == q) {
            Some(j) => from + j as u64 + 1,
            None => from,
        };
        Step::Found(s.min(e - 1), e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::DataSource;
    use std::io;

    struct Mem(Vec<u8>);
    impl DataSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let o = (offset as usize).min(self.0.len());
            let n = buf.len().min(self.0.len() - o);
            buf[..n].copy_from_slice(&self.0[o..o + n]);
            Ok(n)
        }
    }

    /// Like a disk with a bad sector: bytes 20..24 cannot be read.
    struct Bad(Vec<u8>);
    impl DataSource for Bad {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let o = (offset as usize).min(self.0.len());
            let n = buf.len().min(self.0.len() - o);
            buf[..n].copy_from_slice(&self.0[o..o + n]);
            Ok(n)
        }
        fn unreadable(&mut self, offset: u64, out: &mut [bool]) {
            for (i, b) in out.iter_mut().enumerate() {
                *b = (20..24).contains(&(offset + i as u64));
            }
        }
    }

    fn all(a: &mut PieceTable, b: &mut PieceTable, forward: bool) -> Vec<(u64, u64)> {
        let mut out = Vec::new();
        let mut pos = if forward { 0 } else { a.len().max(b.len()) };
        loop {
            match step(a, b, pos, forward) {
                Step::More(p) => pos = p,
                Step::Found(s, e) => {
                    out.push((s, e));
                    pos = if forward { e } else { s };
                }
                Step::Done => return out,
                Step::Unreadable(o, w) => panic!("unreadable {o} {w}"),
            }
        }
    }

    /// Every run of differing bytes is found, in both directions, against a plain scan.
    #[test]
    fn finds_every_difference_both_ways() {
        let mut seed = 0xBEEFu64;
        let mut rnd = move |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m.max(1)
        };
        for _ in 0..2000 {
            let x: Vec<u8> = (0..rnd(60)).map(|_| rnd(3) as u8).collect();
            let y: Vec<u8> = (0..rnd(60)).map(|_| rnd(3) as u8).collect();
            let min = x.len().min(y.len());
            let max = x.len().max(y.len());
            let mut want = Vec::new();
            let mut i = 0;
            while i < min {
                if x[i] != y[i] {
                    let s = i;
                    while i < min && x[i] != y[i] {
                        i += 1;
                    }
                    want.push((s as u64, i as u64));
                } else {
                    i += 1;
                }
            }
            if max > min {
                want.push((min as u64, max as u64));
            }
            let mut a = PieceTable::new(Box::new(Mem(x.clone())));
            let mut b = PieceTable::new(Box::new(Mem(y.clone())));
            assert_eq!(all(&mut a, &mut b, true), want, "forward {x:?} {y:?}");
            let mut back = want.clone();
            back.reverse();
            assert_eq!(all(&mut a, &mut b, false), back, "backward {x:?} {y:?}");
        }
    }

    /// A part that cannot be read stops the comparison; it never ends with "no differences".
    #[test]
    fn unreadable_bytes_stop_the_comparison() {
        let data: Vec<u8> = (0..40).collect();
        let mut a = PieceTable::new(Box::new(Mem(data.clone())));
        let mut b = PieceTable::new(Box::new(Bad(data.clone())));
        let mut pos = 0;
        let r = loop {
            match step(&mut a, &mut b, pos, true) {
                Step::More(p) => pos = p,
                other => break other,
            }
        };
        assert_eq!(r, Step::Unreadable(20, true));
        let mut pos = 40;
        let r = loop {
            match step(&mut a, &mut b, pos, false) {
                Step::More(p) => pos = p,
                other => break other,
            }
        };
        assert_eq!(r, Step::Unreadable(20, true));
    }
}
