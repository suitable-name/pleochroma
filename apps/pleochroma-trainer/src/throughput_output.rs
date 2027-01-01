//! Append-only diagnostics with startup heartbeats and explicit output ownership.

use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    ops::AddAssign,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::runner::progress::TrainingProgress;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone)]
pub struct Journal(Arc<JournalInner>);

struct JournalInner {
    state: Mutex<JournalState>,
    started: Instant,
}

struct JournalState {
    sink: Box<dyn DurableWrite>,
    timing: DiagnosticTiming,
    failure: Option<(io::ErrorKind, String)>,
}

pub trait DurableWrite: Write + Send {
    fn sync_data(&mut self) -> io::Result<()>;
}

impl DurableWrite for File {
    fn sync_data(&mut self) -> io::Result<()> {
        Self::sync_data(self)
    }
}

#[derive(Clone, Copy, Default, Serialize)]
pub struct DiagnosticTiming {
    records: u64,
    formatting_wall_secs: f64,
    queue_wait_wall_secs: f64,
    write_wall_secs: f64,
    flush_wall_secs: f64,
    sync_wall_secs: f64,
}

impl AddAssign for DiagnosticTiming {
    fn add_assign(&mut self, rhs: Self) {
        self.records += rhs.records;
        self.formatting_wall_secs += rhs.formatting_wall_secs;
        self.queue_wait_wall_secs += rhs.queue_wait_wall_secs;
        self.write_wall_secs += rhs.write_wall_secs;
        self.flush_wall_secs += rhs.flush_wall_secs;
        self.sync_wall_secs += rhs.sync_wall_secs;
    }
}

pub struct Output {
    pub journal: Journal,
    summary: Box<dyn DurableWrite>,
    pub directory: PathBuf,
}

impl Output {
    pub fn create(directory: &Path, metadata: &Value) -> io::Result<Self> {
        if let Some(parent) = directory
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir(directory)?;
        // Every artifact is reserved before expensive work. Existing files are never opened
        // for truncation, including when a previous run crashed halfway through startup.
        let mut meta = new_file(&directory.join("metadata.json"))?;
        let events = new_file(&directory.join("events.jsonl"))?;
        let summary = new_file(&directory.join("summary.json"))?;
        write_json(&mut meta, metadata)?;
        Ok(Self::from_sinks(directory.to_path_buf(), events, summary))
    }

    pub(super) fn from_sinks(
        directory: PathBuf,
        events: impl DurableWrite + 'static,
        summary: impl DurableWrite + 'static,
    ) -> Self {
        Self {
            journal: Journal(Arc::new(JournalInner {
                state: Mutex::new(JournalState {
                    sink: Box::new(events),
                    timing: DiagnosticTiming::default(),
                    failure: None,
                }),
                started: Instant::now(),
            })),
            summary: Box::new(summary),
            directory,
        }
    }

    pub(super) fn finish(&mut self, summary: &Value) -> io::Result<DiagnosticTiming> {
        write_json(&mut *self.summary, summary)
    }
}

fn new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

fn write_json(sink: &mut dyn DurableWrite, value: &Value) -> io::Result<DiagnosticTiming> {
    let formatting = Instant::now();
    let mut line = serde_json::to_vec(value).map_err(io::Error::other)?;
    line.push(b'\n');
    let writing = Instant::now();
    sink.write_all(&line)?;
    let flushing = Instant::now();
    sink.flush()?;
    let syncing = Instant::now();
    sink.sync_data()?;
    Ok(DiagnosticTiming {
        records: 1,
        formatting_wall_secs: writing.duration_since(formatting).as_secs_f64(),
        write_wall_secs: flushing.duration_since(writing).as_secs_f64(),
        flush_wall_secs: syncing.duration_since(flushing).as_secs_f64(),
        sync_wall_secs: syncing.elapsed().as_secs_f64(),
        ..DiagnosticTiming::default()
    })
}

impl Journal {
    pub fn event(&self, kind: &str, data: Value) -> io::Result<()> {
        self.timed_event(kind, || data).map(|_| ())
    }

    pub(super) fn timed_event(
        &self,
        kind: &str,
        data: impl FnOnce() -> Value,
    ) -> io::Result<DiagnosticTiming> {
        let formatting = Instant::now();
        let data = data();
        let queued = Instant::now();
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        let locked = Instant::now();
        if let Some((kind, message)) = &state.failure {
            return Err(io::Error::new(*kind, message.clone()));
        }
        let row = json!({
            "sequence": state.timing.records,
            "utc": crate::stats::rfc3339_utc_now(),
            "elapsed_wall_secs": self.0.started.elapsed().as_secs_f64(),
            "event": kind,
            "data": data,
        });
        let payload_and_envelope = queued.duration_since(formatting) + locked.elapsed();
        match write_json(&mut *state.sink, &row) {
            Ok(mut timing) => {
                timing.formatting_wall_secs += payload_and_envelope.as_secs_f64();
                timing.queue_wait_wall_secs = locked.duration_since(queued).as_secs_f64();
                state.timing += timing;
                drop(state);
                Ok(timing)
            }
            Err(error) => {
                state.failure = Some((error.kind(), error.to_string()));
                drop(state);
                Err(error)
            }
        }
    }

    pub(super) fn timing(&self) -> DiagnosticTiming {
        self.0
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .timing
    }
}

struct Watch {
    phase: String,
    progress: Option<TrainingProgress>,
}

pub struct Heartbeat {
    watch: Arc<Mutex<Watch>>,
    failed: Arc<AtomicBool>,
    stop: mpsc::Sender<()>,
    handle: Option<JoinHandle<io::Result<()>>>,
}

fn task_count(completed: usize, total: usize) -> String {
    if total == 0 {
        format!("{completed}/unknown")
    } else {
        format!("{completed}/{total}")
    }
}

impl Heartbeat {
    pub fn start(journal: Journal) -> io::Result<Self> {
        let watch = Arc::new(Mutex::new(Watch {
            phase: "startup".into(),
            progress: None,
        }));
        let failed = Arc::new(AtomicBool::new(false));
        let (stop, receive) = mpsc::channel();
        let worker_watch = Arc::clone(&watch);
        let worker_failed = Arc::clone(&failed);
        let handle = thread::Builder::new()
            .name("throughput-heartbeat".into())
            .spawn(move || {
                while receive.recv_timeout(Duration::from_secs(2))
                    == Err(mpsc::RecvTimeoutError::Timeout)
                {
                    let (phase, progress) = {
                        let watched = worker_watch.lock().unwrap_or_else(PoisonError::into_inner);
                        (watched.phase.clone(), watched.progress.clone())
                    };
                    let snapshot = progress.map(|progress| progress.snapshot());
                    if let Some(snapshot) = &snapshot {
                        eprintln!(
                            "probe: {phase}; {} {} tasks; {}",
                            snapshot.phase,
                            task_count(snapshot.completed_tasks, snapshot.total_tasks),
                            snapshot.oldest_active_task.as_deref().unwrap_or("waiting")
                        );
                    } else {
                        eprintln!("probe: {phase}; still running");
                    }
                    if let Err(error) =
                        journal.event("heartbeat", json!({"phase": phase, "snapshot": snapshot}))
                    {
                        worker_failed.store(true, Ordering::Relaxed);
                        eprintln!("probe heartbeat logging failed: {error}");
                        return Err(error);
                    }
                }
                Ok(())
            })?;
        Ok(Self {
            watch,
            failed,
            stop,
            handle: Some(handle),
        })
    }

    pub fn phase(&self, phase: &str, progress: Option<TrainingProgress>) {
        let mut watched = self.watch.lock().unwrap_or_else(PoisonError::into_inner);
        phase.clone_into(&mut watched.phase);
        watched.progress = progress;
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    pub fn finish(&mut self) -> io::Result<()> {
        let _ = self.stop.send(());
        if let Some(handle) = self.handle.take() {
            handle
                .join()
                .map_err(|_| io::Error::other("heartbeat thread panicked"))??;
        }
        Ok(())
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        if let Err(error) = self.finish() {
            eprintln!("probe heartbeat shutdown failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_count_identifies_unknown_and_known_totals() {
        assert_eq!(task_count(17, 0), "17/unknown");
        assert_eq!(task_count(17, 20), "17/20");
    }

    #[test]
    fn artifacts_refuse_overwrite_and_case_events_are_readable_before_shutdown() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path().join("new-run");
        let mut output = Output::create(&directory, &json!({"seed": 42})).unwrap();
        output
            .journal
            .event("case_complete", json!({"entry": 283}))
            .unwrap();
        let contents = std::fs::read_to_string(directory.join("events.jsonl")).unwrap();
        let first: Value = serde_json::from_str(contents.trim()).unwrap();
        assert_eq!(first["sequence"], 0);
        assert_eq!(first["data"]["entry"], 283);
        assert!(Output::create(&directory, &json!({"seed": 99})).is_err());
        output.finish(&json!({"status": "complete"})).unwrap();
        let metadata: Value = serde_json::from_str(
            &std::fs::read_to_string(directory.join("metadata.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(metadata["seed"], 42);
    }
}
