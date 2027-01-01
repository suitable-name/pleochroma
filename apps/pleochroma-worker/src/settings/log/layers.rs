//! The two `tracing` layers (the ring and the daily files), the scrubbed console writer and the
//! formatting of a line.

use super::{
    KEEP_DAYS, LogLevel, LogLine,
    dates::{civil_from_days, clock, day_of, file_name, now, parse_file_day},
    publish, scrub, secret_field,
};
use crate::cli::LogStream;
use pleochroma_net::admin::status::UnixSeconds;
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context};

/// The most one day's file takes. Past it the day's lines are dropped from the file (the ring
/// still has them) and one line in the file says so; the next day starts a new file.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// How many lines wait for the file writer before a new line is dropped from the file (a logging
/// thread never waits for the disk).
const FILE_QUEUE: usize = 8192;

/// The name of the thread that writes the daily files. Rendering startup applies the GPU
/// driver workaround before starting this thread.
pub const WRITER_THREAD: &str = "log-file-writer";

/// A line for the file with the millisecond it was logged at (the same clock read as its second).
type FileEntry = (LogLine, u32);

/// The one layer that builds the line of an event: it feeds the ring and every
/// [`subscribe_with_backlog`](super::subscribe_with_backlog) receiver and, when a [`FileSink`] is added, the file writer.
/// See the module docs for how to install it.
#[derive(Debug, Clone, Default)]
pub struct RingLayer {
    file: Option<FileSink>,
    console: Option<Console>,
    /// A buffer a test reads the console lines back from (kept out of [`Console`] so the
    /// production type has no drop glue and `with_console` can be `const`).
    #[cfg(test)]
    console_buffer: Option<Arc<Mutex<Vec<u8>>>>,
}

/// Where the console copy of every line goes.
#[derive(Debug, Clone)]
enum Console {
    /// Standard output or standard error.
    Stream(LogStream),
}

impl Console {
    /// Writes `text` (one whole line) to the console. A console that cannot be written to is
    /// ignored: logging never fails the program.
    fn write(&self, text: &str) {
        match self {
            Self::Stream(LogStream::Stdout) => {
                let _ = std::io::stdout().write_all(text.as_bytes());
            }
            Self::Stream(LogStream::Stderr) => {
                let _ = std::io::stderr().write_all(text.as_bytes());
            }
        }
    }
}

/// A layer that feeds the ring and every [`subscribe_with_backlog`](super::subscribe_with_backlog)
/// receiver.
#[must_use]
pub const fn ring_layer() -> RingLayer {
    RingLayer {
        file: None,
        console: None,
        #[cfg(test)]
        console_buffer: None,
    }
}

impl RingLayer {
    /// The same layer, also handing every line to the writer of `sink`.
    #[must_use]
    pub fn with_file(mut self, sink: FileSink) -> Self {
        self.file = Some(sink);
        self
    }

    /// The same layer, also printing every line to `stream` (see [`crate::cli::Command::log_stream`], the
    /// one place that decides it). The console shows the line the ring holds, scrubbed once: a
    /// service journal never keeps a token, a pairing link or a private key either.
    #[must_use]
    pub const fn with_console(mut self, stream: LogStream) -> Self {
        self.console = Some(Console::Stream(stream));
        self
    }

    /// [`Self::with_console`] into a buffer.
    #[cfg(test)]
    fn with_console_buffer(mut self, buffer: Arc<Mutex<Vec<u8>>>) -> Self {
        self.console_buffer = Some(buffer);
        self
    }
}

impl<S: Subscriber> Layer<S> for RingLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        // One clock read, one format and one scrub per event, for the console, the ring and the
        // file alike.
        let (secs, millis) = now();
        let line = line_from_event(event, secs);
        if let Some(console) = &self.console {
            console.write(&format!("{}\n", plain_text(&line)));
        }
        #[cfg(test)]
        if let Some(buffer) = &self.console_buffer {
            crate::blocks::lock::lock(buffer)
                .extend_from_slice(format!("{}\n", plain_text(&line)).as_bytes());
        }
        if let Some(sink) = &self.file
            && sink.tx.try_send((line.clone(), millis)).is_err()
        {
            // The queue is full (a slow disk) or the writer is gone: the file misses the line.
            sink.lost.fetch_add(1, Ordering::Relaxed);
        }
        publish(line);
    }
}

/// The folder the file writer was installed with (set by [`file_layer`]; fixed for the run,
/// because a data folder changed in the settings moves the files only at the next start).
static WRITTEN_TO: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder the daily log files of this run are written to, or `None` when no file writer
/// was installed (the folder could not be written, or the process logs to the console only).
///
/// This is what the Log page shows and opens; it is never worked out again from the settings.
#[must_use]
pub fn written_dir() -> Option<PathBuf> {
    crate::blocks::lock::lock(&WRITTEN_TO).clone()
}

/// Forgets the folder the file writer was installed with, as in a process that never installed
/// one (what a test needs to read the "not saved" state after another installed a writer).
#[cfg(any(test, feature = "test-support"))]
pub fn forget_written_dir() {
    *crate::blocks::lock::lock(&WRITTEN_TO) = None;
}

/// The handle of the daily-file writer: add it to the ring layer with
/// [`RingLayer::with_file`]. The writer thread ends when the last layer holding it is dropped.
#[derive(Debug, Clone)]
pub struct FileSink {
    tx: SyncSender<FileEntry>,
    /// Lines that never reached the queue because it was full; the writer reports them.
    lost: Arc<AtomicU64>,
}

/// The open file of a day, the day it belongs to, and what the writer owes the reader.
#[derive(Debug)]
struct FileState {
    dir: PathBuf,
    day: i64,
    file: Option<BufWriter<File>>,
    /// The bytes the day's file holds.
    size: u64,
    /// The cap line of this file was written.
    full_noted: bool,
    /// Lines that could not be written since the last line that could.
    dropped: u64,
    /// The sink's count of lines lost in the queue.
    lost: Arc<AtomicU64>,
}

/// Starts the writer of `coordinator-YYYY-MM-DD.log` in `dir` (created when missing).
///
/// Files older than [`KEEP_DAYS`] days are deleted now and each time the day changes. The thread
/// owns the file (buffered, flushed after each batch of lines) and a day's file stops growing at
/// [`MAX_FILE_BYTES`].
///
/// # Errors
///
/// Why the folder or the file cannot be written, or the thread not started: the caller says so in
/// the log once the subscriber is up.
pub fn file_layer(dir: &Path) -> Result<FileSink, String> {
    fs::create_dir_all(dir)
        .map_err(|e| format!("the log folder {} cannot be created: {e}", dir.display()))?;
    let day = day_of(now().0);
    let lost = Arc::new(AtomicU64::new(0));
    let mut state = FileState {
        dir: dir.to_path_buf(),
        day,
        file: None,
        size: 0,
        full_noted: false,
        dropped: 0,
        lost: Arc::clone(&lost),
    };
    state
        .open()
        .map_err(|e| format!("the log file in {} cannot be opened: {e}", dir.display()))?;
    prune(dir, day);
    let (tx, rx) = mpsc::sync_channel(FILE_QUEUE);
    crate::blocks::thread_start::spawn_named(WRITER_THREAD, move || write_loop(&rx, state))
        .map_err(|e| format!("the log file writer cannot start: {e}"))?;
    *crate::blocks::lock::lock(&WRITTEN_TO) = Some(dir.to_path_buf());
    Ok(FileSink { tx, lost })
}

/// Writes what arrives, a batch at a time, until every sender is gone.
fn write_loop(rx: &Receiver<FileEntry>, mut state: FileState) {
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        batch.extend(rx.try_iter().take(FILE_QUEUE));
        state.write_batch(&batch);
    }
}

impl FileState {
    /// Opens (or creates) the file of the current day for appending.
    fn open(&mut self) -> std::io::Result<()> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(file_name(self.day)))?;
        self.size = file.metadata().map_or(0, |m| m.len());
        self.full_noted = self.size >= MAX_FILE_BYTES;
        self.file = Some(BufWriter::new(file));
        Ok(())
    }

    /// Appends `text` to the file when there is room; false when it was not written.
    fn append(&mut self, text: &str) -> bool {
        let Some(file) = self.file.as_mut() else {
            return false;
        };
        if file.write_all(text.as_bytes()).is_err() {
            // Opened again with the next line.
            self.file = None;
            return false;
        }
        self.size += byte_len(text);
        true
    }

    /// Writes a batch: the day of a line selects the file (never an earlier day than the open one,
    /// so lines stamped around midnight do not flip between two files), a line past the size cap
    /// is dropped after one line that says so, and the buffer is flushed at the end.
    fn write_batch(&mut self, batch: &[FileEntry]) {
        self.dropped += self.lost.swap(0, Ordering::Relaxed);
        for (line, millis) in batch {
            let day = day_of(line.time).max(self.day);
            if day != self.day {
                if let Some(file) = self.file.as_mut() {
                    let _ = file.flush();
                }
                self.file = None;
                self.day = day;
                prune(&self.dir, day);
            }
            if self.file.is_none() && self.open().is_err() {
                self.dropped += 1;
                continue;
            }
            if self.dropped > 0 {
                let note = format!(
                    "log lines that could not be written to this file: {}",
                    self.dropped
                );
                if self.append(&notice(line.time, &note)) {
                    self.dropped = 0;
                }
            }
            let text = file_text(line, *millis);
            if self.size + byte_len(&text) > MAX_FILE_BYTES {
                if !self.full_noted {
                    self.full_noted = true;
                    let note = format!(
                        "this file reached {MAX_FILE_BYTES} bytes; later lines of the day are not written here"
                    );
                    self.append(&notice(line.time, &note));
                }
                continue;
            }
            if !self.append(&text) {
                self.dropped += 1;
            }
        }
        if let Some(file) = self.file.as_mut()
            && file.flush().is_err()
        {
            self.file = None;
        }
    }
}

/// The bytes of `text` as a file size.
fn byte_len(text: &str) -> u64 {
    u64::try_from(text.len()).unwrap_or(u64::MAX)
}

/// A line of the writer's own, at `time`.
fn notice(time: UnixSeconds, text: &str) -> String {
    let line = LogLine {
        run: 0,
        seq: 0,
        time,
        level: LogLevel::Warn,
        target: module_path!().to_owned(),
        message: text.to_owned(),
    };
    file_text(&line, 0)
}

/// Where the coordinator keeps its log files inside its data folder.
#[must_use]
pub fn log_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// The bytes the log files in `dir` take, or `None` when there are none.
#[must_use]
pub fn disk_usage(dir: &Path) -> Option<u64> {
    let entries = fs::read_dir(dir).ok()?;
    let mut total = 0_u64;
    let mut any = false;
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .and_then(parse_file_day)
            .is_some()
        {
            any = true;
            total += entry.metadata().map_or(0, |m| fs::Metadata::len(&m));
        }
    }
    any.then_some(total)
}

/// Deletes the log files more than [`KEEP_DAYS`] days older than `today`. Returns how many.
fn prune(dir: &Path, today: i64) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Some(day) = entry.file_name().to_str().and_then(parse_file_day) else {
            continue;
        };
        if today - day > KEEP_DAYS && fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests;

// ------------------------------------------------------------------ formatting

/// Collects an event's message and fields.
#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl Fields {
    /// The one-line text: the message, then `name=value` for each field.
    fn into_text(self) -> String {
        let rest = self.rest.trim();
        if rest.is_empty() {
            self.message
        } else if self.message.is_empty() {
            rest.to_owned()
        } else {
            format!("{} {rest}", self.message)
        }
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let name = field.name();
        if name == "message" {
            self.message = format!("{value:?}");
            return;
        }
        let text = if secret_field(name) {
            "<removed>".to_owned()
        } else {
            format!("{value:?}")
        };
        self.rest.push(' ');
        self.rest.push_str(name);
        self.rest.push('=');
        self.rest.push_str(&text);
    }
}

/// The line an event makes at `time`: severity, module and scrubbed text.
fn line_from_event(event: &Event<'_>, time: UnixSeconds) -> LogLine {
    let meta = event.metadata();
    let mut fields = Fields::default();
    event.record(&mut fields);
    LogLine {
        // Numbered when the ring takes it in (see `publish`); the file layer needs no number.
        run: 0,
        seq: 0,
        time,
        level: LogLevel::from(*meta.level()),
        target: meta.target().to_owned(),
        message: cap_message(scrub(&fields.into_text())),
    }
}

/// The longest message a line keeps (bytes). A line travels in one frame of at most 1 MiB, and
/// the ring resends it with every new subscription, so one huge line must not cost a connection.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024;

/// `message`, cut to [`MAX_MESSAGE_BYTES`] at a character boundary with a mark of the cut.
fn cap_message(mut message: String) -> String {
    if message.len() <= MAX_MESSAGE_BYTES {
        return message;
    }
    let mut cut = MAX_MESSAGE_BYTES;
    while !message.is_char_boundary(cut) {
        cut -= 1;
    }
    message.truncate(cut);
    message.push_str(" ... [line cut]");
    message
}

/// One line of a file: `2026-11-16 14:02:07.114 INFO  target message`, UTC, on one line.
fn file_text(line: &LogLine, millis: u32) -> String {
    let (y, m, d) = civil_from_days(day_of(line.time));
    let message = line.message.replace('\r', "").replace('\n', "\\n");
    format!(
        "{y:04}-{m:02}-{d:02} {}.{millis:03} {:<5} {} {message}\n",
        clock(line.time),
        line.level.label(),
        line.target,
    )
}

/// A line as plain text for copying: `14:02:07 INFO  target message` (UTC).
#[must_use]
pub fn plain_text(line: &LogLine) -> String {
    format!(
        "{} {:<5} {} {}",
        clock(line.time),
        line.level.label(),
        line.target,
        line.message
    )
}
