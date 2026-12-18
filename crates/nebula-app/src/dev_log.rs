//! `--dev-log`: a JSON Lines record of events and per-frame timings for
//! finding bottlenecks. See section 11 of the performance tiers spec.
//! Debug mode writes the same log to the per-user log folder instead.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

const FLUSH_EVERY: Duration = Duration::from_secs(1);

pub struct DevLog<W: Write = BufWriter<File>> {
    out: W,
    start: Instant,
    last_flush: Instant,
    last_frame: Option<Instant>,
}

impl DevLog {
    pub fn create(path: &Path) -> std::io::Result<Self> {
        Ok(Self::new(BufWriter::new(File::create(path)?)))
    }

    /// A new log in the log folder, named after the session's start time.
    pub fn create_session() -> io::Result<Self> {
        let dir = log_dir()?;
        fs::create_dir_all(&dir)?;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        Self::create(&dir.join(format!("cirrus-{millis}.jsonl")))
    }
}

/// Per-user data folder: `%LOCALAPPDATA%\Nebula`,
/// `~/Library/Application Support/Nebula` or `~/.local/share/Nebula`.
pub(crate) fn data_dir() -> io::Result<PathBuf> {
    data_dir_named("Nebula")
}

fn data_dir_named(name: &str) -> io::Result<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))
    };
    base.map(|base| base.join(name))
        .ok_or_else(|| io::Error::other("no per-user data folder"))
}

/// Renames the old data folder to the new one when only the old exists.
pub fn migrate_data_dir(old: &Path, new: &Path) -> io::Result<()> {
    if old.exists() && !new.exists() {
        fs::rename(old, new)?;
    }
    Ok(())
}

/// Once at startup, before `layout.json` is read: `Cirrus` becomes `Nebula`.
pub fn migrate_legacy_data_dir() {
    if let (Ok(old), Ok(new)) = (data_dir_named("Cirrus"), data_dir()) {
        if let Err(error) = migrate_data_dir(&old, &new) {
            eprintln!(
                "Cannot move {} to {}: {error}",
                old.display(),
                new.display()
            );
        }
    }
}

pub fn log_dir() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("logs"))
}

/// Debug mode persists as the presence of this empty file.
fn debug_marker() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("debug-mode"))
}

pub fn debug_mode() -> bool {
    debug_marker().is_ok_and(|marker| marker.exists())
}

pub fn set_debug_mode(on: bool) -> io::Result<()> {
    let marker = debug_marker()?;
    if on {
        fs::create_dir_all(data_dir()?)?;
        return fs::write(marker, b"");
    }
    match fs::remove_file(marker) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn open_log_dir() -> io::Result<()> {
    let dir = log_dir()?;
    fs::create_dir_all(&dir)?;
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(dir)
        .spawn()
        .map(drop)
}

impl<W: Write> DevLog<W> {
    fn new(out: W) -> Self {
        let now = Instant::now();
        Self {
            out,
            start: now,
            last_flush: now,
            last_frame: None,
        }
    }

    /// Writes `{"t": .., "event": kind, ..fields}` and flushes, so events
    /// survive a crash.
    pub fn event(&mut self, kind: &str, fields: Value) -> std::io::Result<()> {
        let mut record = json!({ "t": self.elapsed(), "event": kind });
        if let (Value::Object(record), Value::Object(fields)) = (&mut record, fields) {
            record.extend(fields);
        }
        self.write(&record)?;
        self.out.flush()
    }

    /// Writes one frame record. `begin` is when the frame's update started;
    /// the interval is measured from the previous frame's `begin`.
    pub fn frame(&mut self, begin: Instant, mut fields: Value) -> std::io::Result<()> {
        let interval = self
            .last_frame
            .replace(begin)
            .map(|previous| millis(begin - previous));
        if let Value::Object(map) = &mut fields {
            map.insert("interval_ms".to_owned(), json!(interval));
            map.insert("update_ms".to_owned(), json!(millis(begin.elapsed())));
        }
        let record = json!({ "t": self.elapsed(), "frame": fields });
        self.write(&record)
    }

    fn elapsed(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn write(&mut self, record: &Value) -> std::io::Result<()> {
        serde_json::to_writer(&mut self.out, record)?;
        self.out.write_all(b"\n")?;
        if self.last_flush.elapsed() >= FLUSH_EVERY {
            self.last_flush = Instant::now();
            self.out.flush()?;
        }
        Ok(())
    }
}

pub fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_and_frames_are_one_json_object_per_line() {
        let mut log = DevLog::new(Vec::new());
        log.event("startup", json!({ "tier": "low" })).unwrap();
        let begin = Instant::now();
        log.frame(begin, json!({ "drawn_points": 5 })).unwrap();
        log.frame(begin + Duration::from_millis(16), json!({}))
            .unwrap();

        let text = String::from_utf8(log.out).unwrap();
        let lines = text
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["event"], "startup");
        assert_eq!(lines[0]["tier"], "low");
        assert!(lines[0]["t"].is_f64());
        assert_eq!(lines[1]["frame"]["drawn_points"], 5);
        assert!(lines[1]["frame"]["interval_ms"].is_null(), "first frame");
        let interval = lines[2]["frame"]["interval_ms"].as_f64().unwrap();
        assert!((interval - 16.0).abs() < 1e-6);
    }

    #[test]
    fn legacy_data_dir_moves_once() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("Cirrus"), root.path().join("Nebula"));
        fs::create_dir_all(old.join("logs")).unwrap();
        fs::write(old.join("layout.json"), "{}").unwrap();
        migrate_data_dir(&old, &new).unwrap();
        assert!(!old.exists());
        assert_eq!(fs::read_to_string(new.join("layout.json")).unwrap(), "{}");
        assert!(new.join("logs").is_dir());
        // A new folder already there wins; the old one stays.
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("layout.json"), "old").unwrap();
        migrate_data_dir(&old, &new).unwrap();
        assert!(old.exists());
        assert_eq!(fs::read_to_string(new.join("layout.json")).unwrap(), "{}");
    }
}
