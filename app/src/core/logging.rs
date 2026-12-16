//! Logs to `data\interlude.log`, and to stdout in debug builds.
//!
//! The log file is size-rotated: once it passes [`MAX_LOG_BYTES`] it's renamed
//! to `interlude.log.1` (replacing the previous one) and a new file starts, so
//! the two together stay under about 2 MiB however long the app runs.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

pub const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Starts logging. `RUST_LOG` overrides the default level (`info`).
pub fn init(log_path: &Path) -> io::Result<()> {
    let file = Arc::new(RotatingFile::open(log_path, MAX_LOG_BYTES)?);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let file_layer = tracing_subscriber::fmt::layer().with_ansi(false).with_writer(file);
    let stdout_layer = cfg!(debug_assertions).then(tracing_subscriber::fmt::layer);

    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(stdout_layer)
        .try_init()
        .map_err(io::Error::other)?;

    // Panics in a windowless app would otherwise vanish.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        default_hook(info);
    }));
    Ok(())
}

/// A log file that starts over (keeping one old file) when it gets too big.
/// `tracing` writes each event with a single `write_all`, so an event never
/// straddles two files.
pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    inner: Mutex<Open>,
}

struct Open {
    file: File,
    len: u64,
}

impl RotatingFile {
    pub fn open(path: &Path, max_bytes: u64) -> io::Result<Self> {
        let file = open_append(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            path: path.to_path_buf(),
            max_bytes,
            inner: Mutex::new(Open { file, len }),
        })
    }

    fn old_path(&self) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(".1");
        PathBuf::from(name)
    }

    fn rotate(&self, open: &mut Open) -> io::Result<()> {
        open.file.flush()?;
        // Rust opens files with FILE_SHARE_DELETE on Windows, so the open file
        // can be renamed; the old handle is dropped when the new one replaces it.
        let _ = fs::remove_file(self.old_path());
        fs::rename(&self.path, self.old_path())?;
        open.file = open_append(&self.path)?;
        open.len = 0;
        Ok(())
    }
}

impl Write for &RotatingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut open = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if open.len > 0 && open.len + buf.len() as u64 > self.max_bytes {
            // If rotating fails (say the old file is locked), keep writing to
            // the current file rather than losing the log.
            let _ = self.rotate(&mut open);
        }
        let n = open.file.write(buf)?;
        open.len += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).file.flush()
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_when_full_and_keeps_one_old_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("interlude.log");
        let log = RotatingFile::open(&path, 10).unwrap();
        let mut w = &log;

        w.write_all(b"first-\n").unwrap(); // 7 bytes
        w.write_all(b"second\n").unwrap(); // would make 14 > 10: rotates first
        w.write_all(b"third-\n").unwrap(); // rotates again, replacing .1
        w.flush().unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "third-\n");
        assert_eq!(fs::read_to_string(tmp.path().join("interlude.log.1")).unwrap(), "second\n");
    }

    #[test]
    fn appends_to_an_existing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("interlude.log");
        fs::write(&path, "old\n").unwrap();
        let log = RotatingFile::open(&path, 1024).unwrap();
        (&log).write_all(b"new\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "old\nnew\n");
    }
}
