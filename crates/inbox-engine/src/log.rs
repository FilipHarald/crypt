//! The engine's own log (round 9): what it chose to go on past. Before this, a result thrown
//! away left no trace. Bounded (the last 256 lines in memory), never message text, addresses or
//! secrets: a short "what" and the error's kind. INBOX_LOG=1 copies each line to stderr.
use std::{collections::VecDeque, sync::Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub at_ms: i64,
    pub what: &'static str,
    pub detail: String,
}
static RING: Mutex<VecDeque<LogLine>> = Mutex::new(VecDeque::new());
const KEEP: usize = 256;

pub(crate) fn note(what: &'static str, detail: impl std::fmt::Display) {
    let line = LogLine { at_ms: jiff::Timestamp::now().as_millisecond(), what, detail: detail.to_string().chars().take(200).collect() };
    if std::env::var_os("INBOX_LOG").is_some_and(|v| v == "1") {
        eprintln!("inbox-engine: {}: {}", line.what, line.detail);
    }
    let mut r = RING.lock().unwrap_or_else(|p| p.into_inner());
    if r.len() >= KEEP {
        r.pop_front();
    }
    r.push_back(line);
}
/// Keep going, noting why: for a result whose failure changes nothing the caller can do.
pub(crate) fn ok_or_note<T, E: std::fmt::Display>(what: &'static str, r: Result<T, E>) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            note(what, e);
            None
        }
    }
}
/// The last lines, oldest first (for a diagnostics view or inboxctl log).
pub fn recent_log() -> Vec<LogLine> {
    RING.lock().unwrap_or_else(|p| p.into_inner()).iter().cloned().collect()
}
