//! Output files that only appear when they are complete.
//!
//! Data is written to `<name>.rhex-tmp` next to the target and moved into place by `commit`.
//! If writing fails (disk full, device removed) or the job is cancelled, the temporary file is
//! deleted when the `OutFile` is dropped: no truncated file that looks complete is left behind,
//! and a file that already had the target name stays as it was.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub struct OutFile {
    file: Option<File>,
    tmp: PathBuf,
    path: PathBuf,
}

impl OutFile {
    pub fn create(path: &Path) -> io::Result<Self> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".rhex-tmp");
        let tmp = PathBuf::from(tmp);
        let file = File::create(&tmp)?;
        Ok(Self { file: Some(file), tmp, path: path.to_path_buf() })
    }

    /// Flushes everything to the disk and puts the file under its real name.
    pub fn commit(mut self) -> io::Result<()> {
        let f = self.file.take().expect("committed twice");
        f.sync_all()?;
        drop(f);
        fs::rename(&self.tmp, &self.path)?;
        // Moved into place: nothing left for Drop to clean up
        self.tmp = PathBuf::new();
        Ok(())
    }
}

impl Write for OutFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.as_mut().expect("committed").write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().expect("committed").flush()
    }
}

impl Drop for OutFile {
    fn drop(&mut self) {
        drop(self.file.take());
        if !self.tmp.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appears_only_when_committed() {
        let dir = std::env::temp_dir().join(format!("rhex_outfile_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("out.bin");
        fs::write(&p, b"previous").unwrap();
        let count = || fs::read_dir(&dir).unwrap().count();
        // Dropped without commit (failure or cancel): the old file stays, no temporary file left
        {
            let mut o = OutFile::create(&p).unwrap();
            o.write_all(b"half").unwrap();
            assert_eq!(fs::read(&p).unwrap(), b"previous");
        }
        assert_eq!(fs::read(&p).unwrap(), b"previous");
        assert_eq!(count(), 1);
        // Committed: replaces the old file
        let mut o = OutFile::create(&p).unwrap();
        o.write_all(b"complete").unwrap();
        o.commit().unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"complete");
        assert_eq!(count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
