//! One elle-cli JVM running `tools/oracles/elle-batch.clj`: start-up,
//! requests with a timeout, out-of-memory detection, reply parsing, and
//! the input Elle is given (without `:index`), and the limits
//! ([`ElleConfig`]).
//! Used by [`crate::elle_jvm::Elle`].

use crate::elle_jvm::ElleRun;
use crate::oracles::{ExtStatus, ExtVerdict};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// JVM flags besides the heap limit.
pub const JVM_FLAGS: [&str; 3] = [
    "-XX:+ExitOnOutOfMemoryError",
    "-XX:+UseSerialGC",
    "-Djava.awt.headless=true",
];

/// Limits for Elle runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElleConfig {
    /// JVM heap limit, as given to `-Xmx` (for example `1g`).
    pub heap: String,
    /// Wall time allowed per history.
    pub timeout: Duration,
    /// Wall time allowed for a JVM to start and load elle-cli.
    pub startup: Duration,
    /// elle-cli `--cycle-search-timeout` in milliseconds (`None`: its
    /// default of 1000).
    pub cycle_search_ms: Option<u64>,
}

impl Default for ElleConfig {
    fn default() -> Self {
        ElleConfig {
            heap: "1g".into(),
            timeout: Duration::from_secs(300),
            startup: Duration::from_secs(300),
            cycle_search_ms: None,
        }
    }
}

impl ElleConfig {
    /// Defaults overridden by `ANOMALY_ELLE_HEAP` and
    /// `ANOMALY_ELLE_TIMEOUT` (seconds).
    pub fn from_env() -> ElleConfig {
        let mut c = ElleConfig::default();
        if let Ok(h) = std::env::var("ANOMALY_ELLE_HEAP")
            && valid_heap(&h)
        {
            c.heap = h;
        }
        if let Some(t) = std::env::var("ANOMALY_ELLE_TIMEOUT")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|t| *t > 0)
        {
            c.timeout = Duration::from_secs(t);
        }
        c
    }

    /// The configuration as recorded in evidence files.
    pub fn to_json(&self) -> Value {
        json!({"heap": self.heap, "timeout_s": self.timeout.as_secs(),
               "cycle_search_timeout_ms": self.cycle_search_ms.unwrap_or(1000),
               "jvm_flags": JVM_FLAGS})
    }
}

/// `-Xmx` sizes: digits with an optional k, m or g suffix.
pub fn valid_heap(s: &str) -> bool {
    let digits = s.trim_end_matches(['k', 'm', 'g', 'K', 'M', 'G']);
    !digits.is_empty() && digits.len() + 1 >= s.len() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Stderr bytes kept per JVM (the tail).
pub(crate) const STDERR_KEEP: usize = 16 * 1024;

pub(crate) fn start_status(note: &str) -> ExtStatus {
    if note.contains("OutOfMemoryError") {
        ExtStatus::OutOfMemory
    } else {
        ExtStatus::Error
    }
}

/// One running JVM.
pub(crate) struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: Arc<Mutex<String>>,
    stderr_reader: Option<std::thread::JoinHandle<()>>,
    next_id: u64,
}

impl Session {
    pub(crate) fn spawn(mut cmd: Command, startup: Duration) -> Result<Session, String> {
        let mut child = cmd.spawn().map_err(|e| format!("starting java: {e}"))?;
        let stdin = child.stdin.take();
        let (tx, lines) = channel();
        let stderr = Arc::new(Mutex::new(String::new()));
        if let Some(out) = child.stdout.take() {
            // The driver writes only JSON to standard output; anything else
            // there comes from the JVM itself (HotSpot prints "Terminating
            // due to java.lang.OutOfMemoryError" on file descriptor 1) and
            // is kept with standard error. The sender is dropped at end of
            // file, after every line is handled.
            let buf = Arc::clone(&stderr);
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if !line.starts_with('{') {
                        let mut b = buf.lock().unwrap_or_else(PoisonError::into_inner);
                        b.push_str(&line);
                        b.push('\n');
                    } else if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        let stderr_reader = child.stderr.take().map(|err| {
            let buf = Arc::clone(&stderr);
            std::thread::spawn(move || drain(err, &buf))
        });
        let mut s = Session {
            child,
            stdin,
            lines,
            stderr,
            stderr_reader,
            next_id: 0,
        };
        match s.wait_for(|v| v["ready"] == true, startup) {
            Ok(_) => Ok(s),
            Err(why) => {
                let note = s.failure_note(why);
                s.kill();
                Err(format!("elle-cli did not start: {note}"))
            }
        }
    }

    /// Send one request; returns the result and whether the JVM is still
    /// usable.
    pub(crate) fn request(
        &mut self,
        file: &Path,
        args: &[String],
        models: &[String],
        timeout: Duration,
    ) -> (ElleRun, bool) {
        self.next_id += 1;
        let id = self.next_id;
        let mut all: Vec<String> = args.to_vec();
        all.push(file.display().to_string());
        let ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        let req =
            json!({"id": id, "deadline_ms": ms, "args": all, "models": models}).to_string() + "\n";
        let t0 = Instant::now();
        let sent = self
            .stdin
            .as_mut()
            .is_some_and(|w| w.write_all(req.as_bytes()).and_then(|()| w.flush()).is_ok());
        if !sent {
            let note = self.failure_note(Wait::Exited);
            return (died(note, t0), false);
        }
        match self.wait_for(|v| v["id"] == id, timeout) {
            Ok(v) => (parse_reply(&v, t0.elapsed().as_secs_f64()), true),
            Err(Wait::TimedOut) => (
                ElleRun::failed(
                    ExtStatus::Timeout,
                    format!("no verdict within {} s", timeout.as_secs()),
                    t0.elapsed().as_secs_f64(),
                ),
                false,
            ),
            Err(Wait::Exited) => {
                let note = self.failure_note(Wait::Exited);
                (died(note, t0), false)
            }
        }
    }

    fn wait_for(&self, want: impl Fn(&Value) -> bool, limit: Duration) -> Result<Value, Wait> {
        let deadline = Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&line)
                        && want(&v)
                    {
                        return Ok(v);
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Err(Wait::TimedOut),
                Err(RecvTimeoutError::Disconnected) => return Err(Wait::Exited),
            }
        }
    }

    fn failure_note(&mut self, why: Wait) -> String {
        if why == Wait::TimedOut {
            return "timed out".into();
        }
        // The reader ends at end of file, once the JVM has exited.
        let _ = self.child.wait();
        if let Some(t) = self.stderr_reader.take() {
            let _ = t.join();
        }
        let err = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        err.lines()
            .rev()
            .find(|l| l.contains("OutOfMemoryError"))
            .or_else(|| err.lines().rev().find(|l| !l.trim().is_empty()))
            .unwrap_or("elle-cli exited")
            .trim()
            .to_string()
    }

    pub(crate) fn kill(&mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    TimedOut,
    Exited,
}

pub(crate) fn drain(mut err: impl Read, buf: &Mutex<String>) {
    let mut chunk = [0u8; 4096];
    while let Ok(n) = err.read(&mut chunk) {
        if n == 0 {
            break;
        }
        let mut b = buf.lock().unwrap_or_else(PoisonError::into_inner);
        b.push_str(&String::from_utf8_lossy(&chunk[..n]));
        if b.len() > 2 * STDERR_KEEP {
            let mut cut = b.len() - STDERR_KEEP;
            while !b.is_char_boundary(cut) {
                cut += 1;
            }
            b.drain(..cut);
        }
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect()
}

/// Parse one driver reply.
pub fn parse_reply(v: &Value, seconds: f64) -> ElleRun {
    if let Some(e) = v["error"].as_str() {
        return ElleRun::failed(ExtStatus::Error, e.to_string(), seconds);
    }
    let status = match v["valid"].as_str() {
        Some("true") => ExtStatus::Valid,
        Some("false") => ExtStatus::Invalid,
        Some("unknown") => ExtStatus::Unknown,
        _ => {
            return ElleRun::failed(
                ExtStatus::Error,
                "unrecognised elle-cli reply".into(),
                seconds,
            );
        }
    };
    let mut anomalies = strings(&v["anomaly_types"]);
    anomalies.sort();
    anomalies.dedup();
    let models = v["models"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(m, r)| (m.clone(), model_verdict(r, seconds)))
        .collect();
    ElleRun {
        verdict: ExtVerdict {
            status,
            anomalies,
            note: String::new(),
            seconds,
        },
        not: strings(&v["not"]),
        also_not: strings(&v["also_not"]),
        elle_ms: v["ms"].as_f64(),
        models,
    }
}

fn model_verdict(r: &Value, seconds: f64) -> ExtVerdict {
    let status = match r["valid"].as_str() {
        Some("true") => ExtStatus::Valid,
        Some("false") => ExtStatus::Invalid,
        Some("unknown") => ExtStatus::Unknown,
        _ => ExtStatus::Error,
    };
    ExtVerdict {
        status,
        anomalies: strings(&r["anomaly_types"]),
        note: String::new(),
        seconds,
    }
}

/// Elle EDN without `:index` entries. With `:index`, jepsen.history builds
/// a sparse history, on which Elle 0.2.7's G1a and G1b searches deadlock:
/// they call `get-index` inside a fold, and on a sparse history that
/// starts a second fold the first waits for (`elle/list_append.clj`
/// `g1a-cases` and `g1b-cases`; jepsen.history `SparseHistory`). Without
/// it, operations get dense indices in file order, which is the order
/// Elle analyses either way. Removes `:index N` and a following comma
/// and blank from every map, outside strings.
pub fn without_index(edn: &str) -> String {
    const KEY: &str = ":index ";
    let mut out = String::with_capacity(edn.len());
    let mut rest = edn;
    while let Some(at) = find_outside_strings(rest, KEY) {
        out.push_str(&rest[..at]);
        let after = &rest[at + KEY.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            out.push_str(KEY);
            rest = after;
            continue;
        }
        let tail = &after[digits..];
        rest = tail
            .strip_prefix(',')
            .unwrap_or(tail)
            .trim_start_matches(' ');
    }
    out.push_str(rest);
    out
}

/// Byte offset of `pat` in `s` outside double-quoted strings.
pub(crate) fn find_outside_strings(s: &str, pat: &str) -> Option<usize> {
    let (mut in_str, mut esc) = (false, false);
    for (i, c) in s.char_indices() {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, '\\') => esc = true,
                (false, '"') => in_str = false,
                _ => {}
            }
        } else if c == '"' {
            in_str = true;
        } else if s[i..].starts_with(pat) {
            return Some(i);
        }
    }
    None
}

fn died(note: String, t0: Instant) -> ElleRun {
    ElleRun::failed(start_status(&note), note, t0.elapsed().as_secs_f64())
}
