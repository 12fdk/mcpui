//! Recent tool calls: an in-memory ring buffer for the menu plus an append-only log file.
//! Entries never contain typed text or clipboard contents.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

const KEEP: usize = 50;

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
            && let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path)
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
