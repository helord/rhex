//! Fill selection: passes (hex pattern or random bytes), presets, and the "write directly" job
//! that writes every pass straight to the file / disk / process memory without undo.

use crate::source::DataSource;
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FillPass {
    /// Repeated hex pattern (never empty)
    Hex(Vec<u8>),
    /// Random bytes in lo..=hi
    Random { lo: u8, hi: u8 },
}

impl FillPass {
    pub fn label(&self) -> String {
        match self {
            FillPass::Hex(p) => {
                let s: Vec<String> = p.iter().take(16).map(|b| format!("{b:02X}")).collect();
                let more = if p.len() > 16 { " …" } else { "" };
                tf!("16진: {}{}", "Hex: {}{}", s.join(" "), more)
            }
            FillPass::Random { lo, hi } => tf!("무작위 바이트: {lo} - {hi}", "Random bytes: {lo} - {hi}"),
        }
    }

    /// DoD 5220.22-M style: zeros, ones, random.
    pub fn dod() -> Vec<FillPass> {
        vec![FillPass::Hex(vec![0x00]), FillPass::Hex(vec![0xFF]), FillPass::Random { lo: 0, hi: 255 }]
    }

    pub fn zeros() -> Vec<FillPass> {
        vec![FillPass::Hex(vec![0x00])]
    }
}

/// Produces pass data. `phase` = distance from the start of the range, so patterns line up.
pub struct Filler(u64);

impl Filler {
    pub fn new() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Filler(t | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn fill(&mut self, pass: &FillPass, buf: &mut [u8], phase: u64) {
        match pass {
            FillPass::Hex(p) => {
                let n = p.len() as u64;
                for (i, b) in buf.iter_mut().enumerate() {
                    *b = p[((phase + i as u64) % n) as usize];
                }
            }
            FillPass::Random { lo, hi } => {
                let span = *hi as u64 - *lo as u64 + 1;
                if span == 256 {
                    for c in buf.chunks_mut(8) {
                        let v = self.next().to_le_bytes();
                        c.copy_from_slice(&v[..c.len()]);
                    }
                } else {
                    for b in buf.iter_mut() {
                        *b = (*lo as u64 + self.next() % span) as u8;
                    }
                }
            }
        }
    }

    pub fn make(&mut self, pass: &FillPass, len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len];
        self.fill(pass, &mut v, 0);
        v
    }
}

/// Writes all passes over [start, end) directly to the data source, flushing after each pass.
pub struct DirectFill {
    pub doc: usize,
    passes: Vec<FillPass>,
    pass: usize,
    start: u64,
    end: u64,
    pos: u64,
    filler: Filler,
    started: bool,
    buf: Vec<u8>,
}

impl DirectFill {
    pub fn new(doc: usize, passes: Vec<FillPass>, start: u64, end: u64) -> Self {
        Self { doc, passes, pass: 0, start, end, pos: start, filler: Filler::new(), started: false, buf: Vec::new() }
    }

    pub fn progress(&self) -> f32 {
        let per = (self.end - self.start).max(1) as f64;
        let done = self.pass as f64 * per + (self.pos - self.start) as f64;
        (done / (per * self.passes.len().max(1) as f64)) as f32
    }

    pub fn passes(&self) -> usize {
        self.passes.len()
    }

    /// Writes up to `budget` bytes. Ok(true) when every pass is written.
    pub fn step(&mut self, src: &mut dyn DataSource, budget: usize) -> io::Result<bool> {
        if !self.started {
            src.begin_write()?;
            self.started = true;
        }
        let r = self.step_inner(src, budget);
        match r {
            Ok(false) => Ok(false),
            other => {
                src.end_write();
                other
            }
        }
    }

    fn step_inner(&mut self, src: &mut dyn DataSource, budget: usize) -> io::Result<bool> {
        let mut left = budget;
        while self.pass < self.passes.len() && left > 0 {
            if self.pos >= self.end {
                src.flush()?;
                self.pass += 1;
                self.pos = self.start;
                continue;
            }
            let n = ((self.end - self.pos) as usize).min(1 << 20).min(left);
            self.buf.resize(n, 0);
            let pass = self.passes[self.pass].clone();
            self.filler.fill(&pass, &mut self.buf, self.pos - self.start);
            src.write_at(self.pos, &self.buf)?;
            self.pos += n as u64;
            left -= n;
        }
        if self.pass < self.passes.len() && self.pos >= self.end {
            src.flush()?;
            self.pass += 1;
            self.pos = self.start;
        }
        Ok(self.pass >= self.passes.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::FileSource;

    #[test]
    fn pattern_phase_and_random_range() {
        let mut f = Filler::new();
        let mut b = [0u8; 5];
        f.fill(&FillPass::Hex(vec![1, 2, 3]), &mut b, 2);
        assert_eq!(b, [3, 1, 2, 3, 1]);
        let v = f.make(&FillPass::Random { lo: 10, hi: 12 }, 1000);
        assert!(v.iter().all(|&x| (10..=12).contains(&x)));
        assert!(v.contains(&10) && v.contains(&12));
    }

    #[test]
    fn direct_fill_writes_file_in_passes() {
        let p = std::env::temp_dir().join("rhex_direct_fill.bin");
        std::fs::write(&p, vec![0x55u8; 3 << 20]).unwrap();
        let mut src = FileSource::open(&p).unwrap();
        let mut probe = [0u8; 4];
        src.read_at(0, &mut probe).unwrap(); // fill the read cache first
        let mut job = DirectFill::new(0, vec![FillPass::Random { lo: 0, hi: 255 }, FillPass::Hex(vec![0xAB, 0xCD])], 1, (2 << 20) + 3);
        while !job.step(&mut src, 700_000).unwrap() {}
        src.invalidate();
        let mut out = vec![0u8; 3 << 20];
        src.read_at(0, &mut out).unwrap();
        assert_eq!(out[0], 0x55);
        assert_eq!(&out[1..5], &[0xAB, 0xCD, 0xAB, 0xCD]);
        assert_eq!(out[(2 << 20) + 2], if ((2 << 20) + 1) % 2 == 0 { 0xAB } else { 0xCD });
        assert_eq!(out[(2 << 20) + 3], 0x55);
        drop(src);
        let _ = std::fs::remove_file(p);
    }
}
