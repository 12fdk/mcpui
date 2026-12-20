//! Recent tool calls: an in-memory ring buffer for the menu plus an append-only log file.
//! Entries never contain typed text or clipboard contents.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

const KEEP: usize = 50;
/// When the log grows past this, it is moved to `<name>.1` (replacing an older one).
const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Opens the log for appending, rotating it first if it is too big. New files are 0600.
fn open_log(path: &Path) -> std::io::Result<fs::File> {
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        fs::rename(path, old)?;
    }
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path)
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub time: SystemTime,
    pub line: String,
}

pub struct Activity {
    entries: Mutex<VecDeque<Entry>>,
    log_path: Option<PathBuf>,
}

impl Activity {
    pub fn new(log_path: Option<PathBuf>) -> Self {
        if let Some(dir) = log_path.as_ref().and_then(|p| p.parent()) {
            let _ = fs::create_dir_all(dir);
        }
        Self {
            entries: Mutex::new(VecDeque::with_capacity(KEEP)),
            log_path,
        }
    }

    pub fn log_path(&self) -> Option<&PathBuf> {
        self.log_path.as_ref()
    }

    pub fn record(&self, line: impl Into<String>) {
        let entry = Entry {
            time: SystemTime::now(),
            line: line.into(),
        };
        tracing::info!(target: "activity", "{}", entry.line);
        if let Some(path) = &self.log_path
            && let Ok(mut f) = open_log(path)
        {
            let secs = entry
                .time
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = writeln!(f, "{secs}\t{}", entry.line);
        }
        let mut entries = self.entries.lock().unwrap();
        if entries.len() == KEEP {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    /// The newest `n` entries, newest first.
    pub fn recent(&self, n: usize) -> Vec<Entry> {
        self.entries
            .lock()
            .unwrap()
            .iter()
            .rev()
            .take(n)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mcpui-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn log_rotates_when_too_big() {
        let dir = temp_dir("rotate");
        let log = dir.join("activity.log");
        let old = dir.join("activity.log.1");
        fs::write(&old, "older").unwrap();
        fs::write(&log, vec![b'x'; MAX_LOG_BYTES as usize + 1]).unwrap();

        Activity::new(Some(log.clone())).record("after");

        assert_eq!(fs::metadata(&old).unwrap().len(), MAX_LOG_BYTES + 1);
        let fresh = fs::read_to_string(&log).unwrap();
        assert!(fresh.ends_with("\tafter\n"), "{fresh:?}");
        assert_eq!(fresh.lines().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn small_log_is_appended_not_rotated() {
        let dir = temp_dir("append");
        let log = dir.join("activity.log");
        let a = Activity::new(Some(log.clone()));
        a.record("one");
        a.record("two");
        assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 2);
        assert!(!dir.join("activity.log.1").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn new_log_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let log = dir.join("activity.log");
        Activity::new(Some(log.clone())).record("x");
        assert_eq!(
            fs::metadata(&log).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
