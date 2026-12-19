//! 도구 메뉴의 파일 작업: 분할, 연결, 안전 삭제(Shredder). 모두 조금씩 진행하는 작업으로 만든다.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::outfile::OutFile;

const CHUNK: usize = 4 << 20;

/// 부분 파일 이름 패턴.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamePattern {
    /// 이름.000, 이름.001, ...
    Ext000,
    /// 이름.001, 이름.002, ...
    Ext001,
    /// 이름_1.확장자, 이름_2.확장자, ...
    Suffix1,
}

impl NamePattern {
    pub const ALL: [NamePattern; 3] = [NamePattern::Ext000, NamePattern::Ext001, NamePattern::Suffix1];
    pub fn label(self) -> &'static str {
        match self {
            NamePattern::Ext000 => t!("이름.000, 이름.001, ...", "name.000, name.001, ..."),
            NamePattern::Ext001 => t!("이름.001, 이름.002, ...", "name.001, name.002, ..."),
            NamePattern::Suffix1 => t!("이름_1.확장자, 이름_2.확장자, ...", "name_1.ext, name_2.ext, ..."),
        }
    }
    pub fn path(self, base: &Path, i: u64) -> PathBuf {
        match self {
            NamePattern::Ext000 | NamePattern::Ext001 => {
                let n = if self == NamePattern::Ext000 { i } else { i + 1 };
                let mut s = base.as_os_str().to_owned();
                s.push(format!(".{n:03}"));
                PathBuf::from(s)
            }
            NamePattern::Suffix1 => {
                let stem = base.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let name = match base.extension() {
                    Some(e) => format!("{stem}_{}.{}", i + 1, e.to_string_lossy()),
                    None => format!("{stem}_{}", i + 1),
                };
                base.with_file_name(name)
            }
        }
    }
}

/// 부분 파일 크기 프리셋 (이름, 바이트).
pub fn size_presets() -> [(&'static str, u64); 7] {
    [
    (t!("3.5\" 플로피 (1.44 MB)", "3.5\" floppy (1.44 MB)"), 1_457_664),
    ("Zip 100 MB", 100_431_872),
    ("CD 650 MB", 681_984_000),
    ("CD 700 MB", 737_280_000),
    (t!("FAT32 최대 (4 GB - 1)", "FAT32 maximum (4 GB - 1)"), 4_294_967_295),
    ("DVD 4.7 GB", 4_700_372_992),
    ("DVD DL 8.5 GB", 8_543_666_176),
    ]
}

/// 안전 삭제 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShredMethod {
    /// 0으로 한 번
    Zeros,
    /// DoD 5220.22-M: 0x00, 0xFF, 무작위 (3패스)
    Dod,
    /// 무작위 N패스
    Random(u32),
}

impl ShredMethod {
    pub fn passes(self) -> Vec<Pass> {
        match self {
            ShredMethod::Zeros => vec![Pass::Byte(0)],
            ShredMethod::Dod => vec![Pass::Byte(0), Pass::Byte(0xFF), Pass::Random],
            ShredMethod::Random(n) => vec![Pass::Random; n.max(1) as usize],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Byte(u8),
    Random,
}

/// 간단한 xorshift 난수 (덮어쓰기용이므로 암호학적일 필요는 없다).
pub struct Rng(u64);
impl Rng {
    pub fn new() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Rng(t | 1)
    }
    pub fn fill(&mut self, buf: &mut [u8]) {
        for c in buf.chunks_mut(8) {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            let b = self.0.to_le_bytes();
            c.copy_from_slice(&b[..c.len()]);
        }
    }
}

pub enum FileOp {
    Split { src: File, base: PathBuf, pattern: NamePattern, part: u64, size: u64, pos: u64, total: u64, out: Option<(OutFile, u64)>, created: Vec<PathBuf> },
    Concat { inputs: Vec<PathBuf>, idx: usize, cur: Option<File>, out: Option<OutFile>, out_path: PathBuf, done_bytes: u64, total: u64 },
    Shred { files: Vec<PathBuf>, idx: usize, passes: Vec<Pass>, pass: usize, file: Option<(File, u64)>, pos: u64, rng: Rng, done_bytes: u64, total: u64, deleted: Vec<PathBuf> },
}

impl FileOp {
    pub fn split(src: &Path, base: &Path, pattern: NamePattern, size: u64) -> io::Result<Self> {
        if size == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("부분 파일 크기는 0보다 커야 합니다.", "The part size must be greater than 0.")));
        }
        let f = File::open(src)?;
        let total = f.metadata()?.len();
        // 원본을 덮어쓰지 않도록 확인
        let parts = total.div_ceil(size).max(1);
        for i in 0..parts {
            if pattern.path(base, i) == src {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("부분 파일 이름이 원본 파일과 같습니다.", "A part name is the same as the source file.")));
            }
        }
        Ok(FileOp::Split { src: f, base: base.to_path_buf(), pattern, part: 0, size, pos: 0, total, out: None, created: Vec::new() })
    }

    pub fn concat(inputs: Vec<PathBuf>, out_path: &Path) -> io::Result<Self> {
        if inputs.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("연결할 파일이 없습니다.", "No files to concatenate.")));
        }
        let mut total = 0;
        for p in &inputs {
            if same_file(p, out_path) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, tf!("출력 파일이 입력 목록에 있습니다: {}", "The output file is in the input list: {}", p.display())));
            }
            total += std::fs::metadata(p)?.len();
        }
        let out = Some(OutFile::create(out_path)?);
        Ok(FileOp::Concat { inputs, idx: 0, cur: None, out, out_path: out_path.to_path_buf(), done_bytes: 0, total })
    }

    pub fn shred(files: Vec<PathBuf>, method: ShredMethod) -> io::Result<Self> {
        let mut total = 0;
        let passes = method.passes();
        for p in &files {
            let m = std::fs::symlink_metadata(p)?;
            if m.is_dir() {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, tf!("폴더는 삭제할 수 없습니다: {}", "Folders cannot be shredded: {}", p.display())));
            }
            // 링크는 대상이 아니라 링크 자체만 지운다
            if !m.file_type().is_symlink() {
                total += m.len() * passes.len() as u64;
            }
        }
        Ok(FileOp::Shred { files, idx: 0, passes, pass: 0, file: None, pos: 0, rng: Rng::new(), done_bytes: 0, total, deleted: Vec::new() })
    }

    pub fn label(&self) -> &'static str {
        match self {
            FileOp::Split { .. } => t!("파일 분할 중", "Splitting file"),
            FileOp::Concat { .. } => t!("파일 연결 중", "Concatenating files"),
            FileOp::Shred { .. } => t!("안전하게 삭제 중", "Shredding"),
        }
    }

    pub fn progress(&self) -> f32 {
        let (d, t) = match self {
            FileOp::Split { pos, total, .. } => (*pos, *total),
            FileOp::Concat { done_bytes, total, .. } | FileOp::Shred { done_bytes, total, .. } => (*done_bytes, *total),
        };
        if t == 0 { 1.0 } else { d as f32 / t as f32 }
    }

    /// 조금 진행한다. 끝나면 Ok(Some(결과 메시지)).
    pub fn step(&mut self, budget: u64) -> io::Result<Option<String>> {
        let mut buf = vec![0u8; CHUNK];
        let mut used = 0u64;
        while used < budget {
            match self {
                FileOp::Split { src, base, pattern, part, size, pos, total, out, created } => {
                    if *pos >= *total && out.is_none() && !(created.is_empty() && *total == 0) {
                        let (n, fe) = (created.len(), files_en(created.len()));
                        return Ok(Some(tf!("{n}개 파일로 분할했습니다.", "Split into {fe}.")));
                    }
                    if out.is_none() {
                        let p = pattern.path(base, *part);
                        out.replace((OutFile::create(&p)?, 0));
                        created.push(p);
                        *part += 1;
                    }
                    let (f, written) = out.as_mut().unwrap();
                    let want = (CHUNK as u64).min(*size - *written).min(*total - *pos) as usize;
                    if want > 0 {
                        src.read_exact(&mut buf[..want])?;
                        f.write_all(&buf[..want])?;
                    }
                    *written += want as u64;
                    *pos += want as u64;
                    used += want as u64 + 1;
                    if *written >= *size || *pos >= *total {
                        out.take().unwrap().0.commit()?;
                        if *pos >= *total {
                            let (n, fe) = (created.len(), files_en(created.len()));
                            return Ok(Some(tf!("{n}개 파일로 분할했습니다.", "Split into {fe}.")));
                        }
                    }
                }
                FileOp::Concat { inputs, idx, cur, out, out_path, done_bytes, .. } => {
                    if cur.is_none() {
                        if *idx >= inputs.len() {
                            if let Some(o) = out.take() {
                                o.commit()?;
                            }
                            let (n, fe, p) = (inputs.len(), files_en(inputs.len()), out_path.display());
                            return Ok(Some(tf!("{n}개 파일을 {p}(으)로 연결했습니다.", "Concatenated {fe} into {p}.")));
                        }
                        *cur = Some(File::open(&inputs[*idx])?);
                        *idx += 1;
                    }
                    let n = cur.as_mut().unwrap().read(&mut buf)?;
                    if n == 0 {
                        *cur = None;
                    } else {
                        out.as_mut().expect("finished").write_all(&buf[..n])?;
                        *done_bytes += n as u64;
                    }
                    used += n as u64 + 1;
                }
                FileOp::Shred { files, idx, passes, pass, file, pos, rng, done_bytes, deleted, .. } => {
                    if file.is_none() {
                        if *idx >= files.len() {
                            let (n, fe) = (deleted.len(), files_en(deleted.len()));
                            return Ok(Some(tf!("{n}개 파일을 안전하게 삭제했습니다.", "Shredded {fe}.")));
                        }
                        let p = &files[*idx];
                        let meta = std::fs::symlink_metadata(p)?;
                        if meta.file_type().is_symlink() {
                            std::fs::remove_file(p)?;
                            deleted.push(p.clone());
                            *idx += 1;
                            continue;
                        }
                        // 읽기 전용이면 해제
                        let mut perm = meta.permissions();
                        if perm.readonly() {
                            #[allow(clippy::permissions_set_readonly_false)]
                            perm.set_readonly(false);
                            std::fs::set_permissions(p, perm)?;
                        }
                        let f = OpenOptions::new().write(true).open(p)?;
                        *file = Some((f, meta.len()));
                        *pass = 0;
                        *pos = 0;
                    }
                    let (f, len) = file.as_mut().unwrap();
                    if *pass >= passes.len() || *len == 0 {
                        // 덮어쓰기 끝: 길이 0으로 줄이고 이름을 바꾼 뒤 삭제
                        f.set_len(0)?;
                        f.sync_all()?;
                        *file = None;
                        let p = files[*idx].clone();
                        let mut name = [0u8; 12];
                        rng.fill(&mut name);
                        let tmp_name: String = name.iter().map(|b| (b'a' + b % 26) as char).collect();
                        let tmp = p.with_file_name(tmp_name);
                        let target = if std::fs::rename(&p, &tmp).is_ok() { tmp } else { p.clone() };
                        std::fs::remove_file(&target)?;
                        deleted.push(p);
                        *idx += 1;
                        continue;
                    }
                    if *pos == 0 {
                        f.seek(SeekFrom::Start(0))?;
                    }
                    let n = (CHUNK as u64).min(*len - *pos) as usize;
                    match passes[*pass] {
                        Pass::Byte(b) => buf[..n].fill(b),
                        Pass::Random => rng.fill(&mut buf[..n]),
                    }
                    f.write_all(&buf[..n])?;
                    *pos += n as u64;
                    *done_bytes += n as u64;
                    used += n as u64;
                    if *pos >= *len {
                        // 패스마다 디스크까지 내려 쓴다
                        f.sync_all()?;
                        *pass += 1;
                        *pos = 0;
                    }
                }
            }
        }
        Ok(None)
    }

    /// 안전 삭제로 지운 파일 (최근 목록에서 빼고 열린 문서를 닫는 데 쓴다).
    pub fn deleted(&self) -> &[PathBuf] {
        match self {
            FileOp::Shred { deleted, .. } => deleted,
            _ => &[],
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut op: FileOp) -> String {
        loop {
            if let Some(m) = op.step(1 << 30).unwrap() {
                return m;
            }
        }
    }

    #[test]
    fn split_concat_shred() {
        let dir = std::env::temp_dir().join(format!("rhex-fileops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("data.bin");
        let data: Vec<u8> = (0..10_000u32).map(|i| (i * 31 % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();

        run(FileOp::split(&src, &dir.join("part.bin"), NamePattern::Suffix1, 3000).unwrap());
        let parts: Vec<PathBuf> = (0..4).map(|i| NamePattern::Suffix1.path(&dir.join("part.bin"), i)).collect();
        assert_eq!(parts[0].file_name().unwrap(), "part_1.bin");
        assert_eq!(std::fs::metadata(&parts[3]).unwrap().len(), 1000);
        assert!(!NamePattern::Suffix1.path(&dir.join("part.bin"), 4).exists());

        let joined = dir.join("joined.bin");
        run(FileOp::concat(parts.clone(), &joined).unwrap());
        assert_eq!(std::fs::read(&joined).unwrap(), data);

        assert_eq!(NamePattern::Ext000.path(&dir.join("x"), 0).file_name().unwrap(), "x.000");
        assert_eq!(NamePattern::Ext001.path(&dir.join("x"), 0).file_name().unwrap(), "x.001");

        let mut files = parts.clone();
        files.push(joined.clone());
        run(FileOp::shred(files.clone(), ShredMethod::Dod).unwrap());
        for f in &files {
            assert!(!f.exists());
        }
        // 디렉터리에는 원본만 남는다
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// "1 file" / "3 files" for the English messages
fn files_en(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}
