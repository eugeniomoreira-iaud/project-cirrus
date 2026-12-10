//! `--dev-log`: a JSON Lines record of events and per-frame timings for
//! finding bottlenecks. See section 11 of the performance tiers spec.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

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

    /// Writes `{"t": .., "event": kind, ..fields}`.
    pub fn event(&mut self, kind: &str, fields: Value) -> std::io::Result<()> {
        let mut record = json!({ "t": self.elapsed(), "event": kind });
        if let (Value::Object(record), Value::Object(fields)) = (&mut record, fields) {
            record.extend(fields);
        }
        self.write(&record)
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
}
