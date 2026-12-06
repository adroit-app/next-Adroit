//! A session's log: every entry the session host numbered, kept in a file of
//! one JSON line per entry so that it outlives the host.
//!
//! The file is only appended to, so a crash can tear no more than its last
//! line, which opening drops. When the file grows past its cap, the oldest
//! entries are dropped by rewriting it, down to three quarters of the cap so
//! that the appends after it do not each rewrite it again; numbers are never reused, so a client
//! asking for a dropped number learns where the log now begins.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use adroit_protocol::session::Entry;
use serde_json::Value;

/// What the log holds from a number on.
#[derive(Debug, PartialEq)]
pub struct Replay {
    /// The first number the log holds, when older ones were dropped and the
    /// one asked for is among them.
    pub truncated: Option<u64>,
    pub entries: Vec<Entry>,
    /// The last number logged, 0 before the first.
    pub last: u64,
}

pub struct Log {
    path: PathBuf,
    cap: u64,
    file: File,
    /// Each entry with the length of its line, oldest first.
    entries: Vec<(Entry, u64)>,
    bytes: u64,
    last: u64,
    /// Set while the file may end in a partial line that could not be cut
    /// away; appending then would join the next entry to it.
    broken: bool,
}

impl Log {
    /// Opens the log at `path`, creating it when missing, and keeps it to
    /// about `cap` bytes; the newest entry is kept whatever its size.
    pub fn open(path: PathBuf, cap: u64) -> io::Result<Self> {
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut entries = Vec::new();
        let mut kept = 0u64;
        for line in data.split_inclusive(|&b| b == b'\n') {
            // A line without its newline, or one that does not parse, is the
            // one a crash tore, which can only be the last.
            let Some(body) = line.strip_suffix(b"\n") else {
                break;
            };
            let Ok(entry) = serde_json::from_slice::<Entry>(body) else {
                break;
            };
            kept += line.len() as u64;
            entries.push((entry, line.len() as u64));
        }
        if kept < data.len() as u64 {
            // Cut away a torn tail so the next append starts a line of its own.
            OpenOptions::new().write(true).open(&path)?.set_len(kept)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let last = entries.last().map_or(0, |(e, _)| e.seq);
        Ok(Self {
            path,
            cap,
            file,
            entries,
            bytes: kept,
            last,
            broken: false,
        })
    }

    /// Logs `acp` under the next number, at `at` milliseconds since the epoch.
    pub fn append(&mut self, at: u64, acp: Value) -> io::Result<Entry> {
        let entry = Entry {
            seq: self.last + 1,
            at,
            acp,
        };
        if self.broken {
            return Err(io::Error::other(
                "the log ends in a partial entry that could not be cut away",
            ));
        }
        let line = line(&entry)?;
        if let Err(e) = self.file.write_all(&line) {
            // A part of the line may be written; cut it away, or the next
            // entry would join it and both would be lost on the next open.
            self.broken = true;
            self.file.set_len(self.bytes)?;
            self.broken = false;
            return Err(e);
        }
        self.last = entry.seq;
        self.bytes += line.len() as u64;
        self.entries.push((entry.clone(), line.len() as u64));
        if self.bytes > self.cap {
            // The entry is logged whether or not the oldest ones can be
            // dropped now; a log over its cap is tried again on the next
            // append rather than reported as an entry that was not logged.
            let _ = self.trim();
        }
        Ok(entry)
    }

    /// The last entry logged, 0 for none.
    pub fn last(&self) -> u64 {
        self.last
    }

    /// Everything logged from `from` on.
    pub fn since(&self, from: u64) -> Replay {
        let first = self.entries.first().map(|(e, _)| e.seq);
        let truncated = first.filter(|&first| first > 1 && from < first);
        let entries = self
            .entries
            .iter()
            .filter(|(e, _)| e.seq >= from)
            .map(|(e, _)| e.clone())
            .collect();
        Replay {
            truncated,
            entries,
            last: self.last,
        }
    }

    /// Drops the oldest entries until the log is within three quarters of its
    /// cap. What is held
    /// in memory changes only once the file has: until then `bytes` must stay
    /// the file's length, since a failed append cuts the file back to it.
    fn trim(&mut self) -> io::Result<()> {
        let mut drop = 0;
        let mut bytes = self.bytes;
        let target = self.cap / 4 * 3;
        while bytes > target && drop + 1 < self.entries.len() {
            bytes -= self.entries[drop].1;
            drop += 1;
        }
        // Written aside and renamed over, so a crash leaves either the old
        // log or the new one, never half of one.
        let temp = self.path.with_extension("jsonl.tmp");
        let mut out = File::create(&temp)?;
        for (entry, _) in &self.entries[drop..] {
            out.write_all(&line(entry)?)?;
        }
        out.sync_all()?;
        let file = OpenOptions::new().append(true).open(&temp)?;
        fs::rename(&temp, &self.path)?;
        self.file = file;
        self.entries.drain(..drop);
        self.bytes = bytes;
        Ok(())
    }
}

fn line(entry: &Entry) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    fn open(dir: &Path, cap: u64) -> Log {
        Log::open(dir.join("log.jsonl"), cap).unwrap()
    }

    fn seqs(replay: &Replay) -> Vec<u64> {
        replay.entries.iter().map(|e| e.seq).collect()
    }

    /// The length of the line an entry of `acp: <n>` with one-digit numbers takes.
    fn small_line() -> u64 {
        line(&Entry {
            seq: 1,
            at: 1,
            acp: json!(1),
        })
        .unwrap()
        .len() as u64
    }

    #[test]
    fn entries_are_numbered_from_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), u64::MAX);

        let first = log.append(10, json!({"n": 1})).unwrap();
        let second = log.append(11, json!({"n": 2})).unwrap();

        assert_eq!((first.seq, second.seq), (1, 2));
    }

    #[test]
    fn an_empty_log_replays_nothing_and_names_no_last() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path(), u64::MAX);

        assert_eq!(
            log.since(1),
            Replay {
                truncated: None,
                entries: vec![],
                last: 0
            }
        );
    }

    #[test]
    fn a_replay_starts_at_the_number_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), u64::MAX);
        for n in 1..=5 {
            log.append(n, json!(n)).unwrap();
        }

        let replay = log.since(3);

        assert_eq!(
            (seqs(&replay), replay.last, replay.truncated),
            (vec![3, 4, 5], 5, None)
        );
    }

    #[test]
    fn a_replay_past_the_end_is_empty_and_names_the_last() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), u64::MAX);
        log.append(1, json!(1)).unwrap();

        let replay = log.since(2);

        assert_eq!((seqs(&replay), replay.last), (vec![], 1));
    }

    #[test]
    fn numbering_continues_after_the_log_is_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), u64::MAX);
        log.append(1, json!(1)).unwrap();
        log.append(2, json!(2)).unwrap();
        drop(log);

        let mut log = open(dir.path(), u64::MAX);
        let next = log.append(3, json!(3)).unwrap();

        assert_eq!(next.seq, 3);
        assert_eq!(seqs(&log.since(1)), vec![1, 2, 3]);
    }

    #[test]
    fn a_line_torn_by_a_crash_is_dropped_and_numbering_goes_on_from_the_last_whole_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), u64::MAX);
        log.append(1, json!(1)).unwrap();
        drop(log);
        let path = dir.path().join("log.jsonl");
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(br#"{"seq":2,"at":2,"ac"#)
            .unwrap();

        let mut log = open(dir.path(), u64::MAX);
        let next = log.append(3, json!(3)).unwrap();
        drop(log);

        assert_eq!(next.seq, 2);
        assert_eq!(
            seqs(&Log::open(path, u64::MAX).unwrap().since(1)),
            vec![1, 2]
        );
    }

    #[test]
    fn a_whole_entry_missing_only_its_newline_is_torn_and_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        let mut log = open(dir.path(), u64::MAX);
        log.append(1, json!(1)).unwrap();
        drop(log);
        let whole = serde_json::to_vec(&Entry {
            seq: 2,
            at: 2,
            acp: json!(2),
        })
        .unwrap();
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&whole)
            .unwrap();

        let mut log = open(dir.path(), u64::MAX);
        log.append(3, json!(3)).unwrap();
        log.append(4, json!(4)).unwrap();
        drop(log);

        assert_eq!(seqs(&open(dir.path(), u64::MAX).since(1)), vec![1, 2, 3]);
        assert!(!fs::read(&path).unwrap().contains(&0));
    }

    #[cfg(unix)]
    #[test]
    fn a_log_that_exists_but_cannot_be_read_is_not_taken_for_a_new_one() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        open(dir.path(), u64::MAX).append(1, json!(1)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o200)).unwrap();

        assert!(Log::open(path, u64::MAX).is_err());
    }

    #[test]
    fn past_its_cap_the_log_drops_the_oldest_entries_and_says_where_it_begins() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), small_line() * 3);
        for n in 1..=5 {
            log.append(n, json!(n)).unwrap();
        }

        let replay = log.since(1);

        assert_eq!((replay.truncated, seqs(&replay)), (Some(3), vec![3, 4, 5]));
    }

    #[test]
    fn a_truncated_log_keeps_its_beginning_and_numbering_when_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), small_line() * 3);
        for n in 1..=4 {
            log.append(n, json!(n)).unwrap();
        }
        drop(log);

        let mut log = open(dir.path(), small_line() * 3);
        let next = log.append(5, json!(5)).unwrap();

        assert_eq!(next.seq, 5);
        assert_eq!(log.since(1).truncated, Some(3));
    }

    #[test]
    fn a_log_past_its_cap_drops_down_to_three_quarters_of_it_so_it_is_not_rewritten_on_every_append()
     {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), small_line() * 4);
        for n in 1..=5 {
            log.append(n, json!(n)).unwrap();
        }

        assert_eq!(seqs(&log.since(1)), vec![3, 4, 5]);
    }

    #[test]
    fn the_newest_entry_is_kept_even_when_it_alone_passes_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), 1);
        log.append(1, json!(1)).unwrap();
        log.append(2, json!("a long entry")).unwrap();

        assert_eq!(seqs(&log.since(1)), vec![2]);
    }

    #[test]
    fn asking_from_zero_on_a_truncated_log_says_where_it_begins() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), 1);
        log.append(1, json!(1)).unwrap();
        log.append(2, json!(2)).unwrap();

        assert_eq!(log.since(0).truncated, Some(2));
    }

    #[test]
    fn a_log_that_never_dropped_anything_is_not_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = open(dir.path(), u64::MAX);
        log.append(1, json!(1)).unwrap();

        assert_eq!(log.since(0).truncated, None);
    }
}
