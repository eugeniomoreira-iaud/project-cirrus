//! The single thread that owns `octree.bin`. Every node is appended once, in
//! arrival order, and its byte range is remembered by node name.

// Task 5 is the first non-test caller.
#![allow(dead_code)]

use crate::{Error, Result};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::{self, sync_channel, SyncSender};
use std::thread::JoinHandle;

pub(crate) const WRITER_BUFFER_CAPACITY: usize = 8 * 1024 * 1024;

/// One node's serialized records.
pub struct WriteJob {
    pub name: String,
    pub bytes: Vec<u8>,
    acknowledgement: Option<mpsc::Sender<()>>,
}

impl WriteJob {
    /// Creates a job that does not wait for a writer acknowledgement.
    pub fn new(name: String, bytes: Vec<u8>) -> Self {
        WriteJob {
            name,
            bytes,
            acknowledgement: None,
        }
    }
}

/// Owns the writer thread; clone [`OctreeWriter::sender`] per rayon worker.
pub struct OctreeWriter {
    tx: SyncSender<WriteJob>,
    handle: JoinHandle<Result<HashMap<String, (i64, i64)>>>,
}

impl OctreeWriter {
    /// Creates `<dir>/octree.bin` and starts the writer thread.
    pub fn new(dir: &Path) -> Result<Self> {
        let file = File::create(dir.join("octree.bin"))?;
        let (tx, rx) = sync_channel::<WriteJob>(64);
        let handle = std::thread::spawn(move || -> Result<HashMap<String, (i64, i64)>> {
            let mut out = BufWriter::with_capacity(WRITER_BUFFER_CAPACITY, file);
            let mut map: HashMap<String, (i64, i64)> = HashMap::new();
            let mut offset: i64 = 0;
            for job in rx {
                let WriteJob {
                    name,
                    bytes,
                    acknowledgement,
                } = job;
                let len = bytes.len() as i64;
                if len > 0 {
                    out.write_all(&bytes)?;
                }
                drop(bytes);
                map.insert(name, (offset, len));
                offset += len;
                if let Some(acknowledgement) = acknowledgement {
                    acknowledgement
                        .send(())
                        .map_err(|_| writer_stopped("while acknowledging node"))?;
                }
            }
            out.flush()?;
            Ok(map)
        });
        Ok(OctreeWriter { tx, handle })
    }

    pub fn sender(&self) -> SyncSender<WriteJob> {
        self.tx.clone()
    }

    /// Drops the writer's own sender, waits for the thread, and returns the
    /// `name -> (byte_offset, byte_size)` map. Every cloned sender must already
    /// be dropped or this blocks.
    pub fn finish(self) -> Result<HashMap<String, (i64, i64)>> {
        drop(self.tx);
        self.handle
            .join()
            .map_err(|_| Error::Io(std::io::Error::other("octree.bin writer thread panicked")))?
    }
}

/// Writes one node and waits until the writer has dropped its byte buffer.
pub fn write_node(tx: &SyncSender<WriteJob>, name: String, bytes: Vec<u8>) -> Result<()> {
    let (ack_tx, ack_rx) = mpsc::channel();
    tx.send(WriteJob {
        name,
        bytes,
        acknowledgement: Some(ack_tx),
    })
    .map_err(|_| writer_stopped("before accepting node"))?;
    ack_rx
        .recv()
        .map_err(|_| writer_stopped("without acknowledging node"))
}

fn writer_stopped(detail: &str) -> Error {
    Error::Io(std::io::Error::other(format!(
        "octree.bin writer thread stopped {detail}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledged_write_is_visible_after_finish() {
        let dir = tempfile::tempdir().unwrap();
        let writer = OctreeWriter::new(dir.path()).unwrap();
        let tx = writer.sender();
        write_node(&tx, "r".into(), vec![5, 8, 13]).unwrap();
        drop(tx);
        let ranges = writer.finish().unwrap();
        assert_eq!(ranges["r"], (0, 3));
        assert_eq!(
            std::fs::read(dir.path().join("octree.bin")).unwrap(),
            [5, 8, 13]
        );
    }

    #[test]
    fn disconnected_writer_returns_error() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        drop(rx);
        assert!(write_node(&tx, "r".into(), vec![1]).is_err());
    }

    #[test]
    fn missing_acknowledgement_returns_error() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let receiver = std::thread::spawn(move || drop(rx.recv().unwrap()));
        assert!(write_node(&tx, "r".into(), vec![1]).is_err());
        receiver.join().unwrap();
    }

    #[test]
    fn appends_jobs_from_several_threads_contiguously() {
        let dir = tempfile::tempdir().unwrap();
        let writer = OctreeWriter::new(dir.path()).unwrap();

        let tx1 = writer.sender();
        let tx2 = writer.sender();
        let h1 = std::thread::spawn(move || {
            tx1.send(WriteJob::new("r0".into(), vec![1u8; 10])).unwrap();
            tx1.send(WriteJob::new("r1".into(), vec![2u8; 20])).unwrap();
        });
        let h2 = std::thread::spawn(move || {
            tx2.send(WriteJob::new("r2".into(), vec![3u8; 30])).unwrap();
        });
        h1.join().unwrap();
        h2.join().unwrap();

        let map = writer.finish().unwrap();
        assert_eq!(map.len(), 3);
        for name in ["r0", "r1", "r2"] {
            assert!(map.contains_key(name), "missing {name}");
        }

        let mut ranges: Vec<(i64, i64)> = map.values().copied().collect();
        ranges.sort();
        let mut expected_offset = 0i64;
        for (offset, len) in &ranges {
            assert_eq!(*offset, expected_offset, "ranges must be contiguous");
            expected_offset += len;
        }
        let file_len = std::fs::metadata(dir.path().join("octree.bin"))
            .unwrap()
            .len();
        assert_eq!(file_len, 60);
        assert_eq!(expected_offset, 60);
    }

    #[test]
    fn zero_length_job_still_gets_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let writer = OctreeWriter::new(dir.path()).unwrap();
        let tx = writer.sender();
        tx.send(WriteJob::new("r".into(), vec![7u8; 4])).unwrap();
        tx.send(WriteJob::new("r0".into(), Vec::new())).unwrap();
        drop(tx);
        let map = writer.finish().unwrap();
        assert_eq!(map["r"], (0, 4));
        assert_eq!(map["r0"], (4, 0));
    }
}
