//! What a shadow run found.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{LineWriter, Write};
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde::Serialize;
use tracing::{debug, warn};

/// How many divergences [`Report::divergences`] keeps in memory. The JSON
/// Lines file, when there is one, keeps all of them.
pub const RETAINED_DIVERGENCES: usize = 1_000;

/// One call the shadow answered differently from the primary.
///
/// The answers are rendered through the same view they were compared through,
/// so a reader sees the difference that counted and not a timestamp that was
/// never going to match.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Divergence {
    /// When the proxy saw it, RFC 3339.
    pub at: String,
    /// Fully qualified RPC, e.g. `google.firestore.v1.Firestore/Commit`.
    pub method: String,
    /// The request as the primary received it.
    pub request: String,
    pub primary: String,
    pub shadow: String,
}

impl Divergence {
    pub fn new(method: &str, request: String, primary: String, shadow: String) -> Self {
        Self {
            at: jiff::Timestamp::now().to_string(),
            method: method.to_string(),
            request,
            primary,
            shadow,
        }
    }
}

/// Counts for a whole run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Calls both sides answered the same way.
    pub matched: u64,
    /// Calls the shadow answered differently, failed, or did not answer in time.
    pub diverged: u64,
    /// Calls passed to the primary without being shadowed at all.
    pub unshadowed: u64,
}

/// Running tally of a shadow run, plus the divergences themselves.
#[derive(Debug, Default)]
pub struct Report {
    state: Mutex<State>,
    sink: Option<Mutex<LineWriter<File>>>,
}

#[derive(Debug, Default)]
struct State {
    summary: Summary,
    by_method: BTreeMap<String, Summary>,
    recent: VecDeque<Divergence>,
}

impl Report {
    /// A report kept in memory only.
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// A report that also appends every divergence to `path` as one JSON object
    /// per line. An existing file is appended to, not truncated, so a restarted
    /// proxy does not erase what the last run found.
    ///
    /// The lines hold request and document contents, so on unix a new file is
    /// readable by its owner only.
    pub fn appending_to(path: &Path) -> Result<Self> {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options
            .open(path)
            .with_context(|| format!("failed to open shadow report {}", path.display()))?;
        Ok(Self {
            state: Mutex::default(),
            sink: Some(Mutex::new(LineWriter::new(file))),
        })
    }

    pub(crate) fn record_match(&self, method: &str) {
        debug!(method, "shadow matched primary");
        self.tally(method, |summary| summary.matched += 1);
    }

    pub(crate) fn record_unshadowed(&self, method: &str) {
        debug!(method, "passed to the primary unshadowed");
        self.tally(method, |summary| summary.unshadowed += 1);
    }

    pub(crate) fn record_divergence(&self, divergence: Divergence) {
        warn!(
            method = %divergence.method,
            primary = %divergence.primary,
            shadow = %divergence.shadow,
            "shadow diverged from primary"
        );

        if let Some(sink) = &self.sink {
            let line = serde_json::to_string(&divergence).expect("a divergence is plain strings");
            let mut sink = sink.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(error) = writeln!(sink, "{line}") {
                // The run is still useful without the file: the divergence was
                // logged above and is still counted and retained below.
                warn!(%error, "failed to append to the shadow report");
            }
        }

        self.tally(&divergence.method, |summary| summary.diverged += 1);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.recent.len() == RETAINED_DIVERGENCES {
            state.recent.pop_front();
        }
        state.recent.push_back(divergence);
    }

    fn tally(&self, method: &str, bump: impl Fn(&mut Summary)) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        bump(&mut state.summary);
        bump(state.by_method.entry(method.to_string()).or_default());
    }

    pub fn summary(&self) -> Summary {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).summary
    }

    /// Counts broken down by fully qualified RPC name.
    pub fn by_method(&self) -> BTreeMap<String, Summary> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_method
            .clone()
    }

    /// The most recent divergences, oldest first, up to
    /// [`RETAINED_DIVERGENCES`].
    pub fn divergences(&self) -> Vec<Divergence> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recent
            .iter()
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn divergence(method: &str) -> Divergence {
        Divergence::new(method, "req".into(), "a".into(), "b".into())
    }

    #[test]
    fn counts_are_kept_overall_and_per_method() {
        let report = Report::in_memory();
        report.record_match("A");
        report.record_match("B");
        report.record_divergence(divergence("A"));
        report.record_unshadowed("C");

        assert_eq!(
            report.summary(),
            Summary {
                matched: 2,
                diverged: 1,
                unshadowed: 1
            }
        );
        assert_eq!(
            report.by_method()["A"],
            Summary {
                matched: 1,
                diverged: 1,
                unshadowed: 0
            }
        );
    }

    #[test]
    fn divergences_are_appended_to_the_file_one_json_object_per_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("shadow.jsonl");

        // Two runs against the same file: the second must not erase the first.
        Report::appending_to(&path)
            .expect("open")
            .record_divergence(divergence("first"));
        Report::appending_to(&path)
            .expect("reopen")
            .record_divergence(divergence("second"));

        let written = std::fs::read_to_string(&path).expect("read report");
        let methods: Vec<String> = written
            .lines()
            .map(|line| {
                let value: serde_json::Value = serde_json::from_str(line).expect("valid JSON");
                value["method"].as_str().expect("method").to_string()
            })
            .collect();
        assert_eq!(methods, ["first", "second"]);
    }

    #[test]
    fn only_the_most_recent_divergences_are_kept_in_memory() {
        let report = Report::in_memory();
        for n in 0..=RETAINED_DIVERGENCES {
            report.record_divergence(divergence(&format!("m{n}")));
        }

        let kept = report.divergences();
        assert_eq!(kept.len(), RETAINED_DIVERGENCES);
        assert_eq!(kept[0].method, "m1");
        assert_eq!(report.summary().diverged, RETAINED_DIVERGENCES as u64 + 1);
    }
}
