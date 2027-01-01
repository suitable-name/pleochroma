//! The file writer and the line an event makes.

use super::{super::dates::days_from_civil, *};
use crate::{
    settings::log::{scrub_tests::sample_token, subscribe},
    test_support::{TempDir, lock_log_writer_folder, wait_for},
};
use std::{
    io::{Read as _, Seek as _, SeekFrom},
    time::Duration,
};
use tracing_subscriber::layer::SubscriberExt;

fn entry(time: u64, millis: u32, text: &str) -> FileEntry {
    (
        LogLine {
            run: 0,
            seq: 0,
            time,
            level: LogLevel::Info,
            target: "t".to_owned(),
            message: text.to_owned(),
        },
        millis,
    )
}

fn state_in(dir: &Path, day: i64) -> FileState {
    FileState {
        dir: dir.to_path_buf(),
        day,
        file: None,
        size: 0,
        full_noted: false,
        dropped: 0,
        lost: Arc::new(AtomicU64::new(0)),
    }
}

fn day_secs(day: i64) -> u64 {
    u64::try_from(day).unwrap() * 86_400
}

fn text_of(dir: &Path, day: i64) -> String {
    fs::read_to_string(dir.join(file_name(day))).unwrap()
}

/// The layer writes through a thread that owns the file; the line arrives, scrubbed,
/// and the old files are pruned.
#[test]
fn file_layer_writes_today_and_prunes_old_files() {
    let _folder = lock_log_writer_folder();
    let temp = TempDir::new("log-files");
    let dir = temp.path().to_path_buf();
    let today = day_of(now().0);
    let old = dir.join(file_name(today - 40));
    let edge = dir.join(file_name(today - KEEP_DAYS));
    let other = dir.join("notes.txt");
    for path in [&old, &edge, &other] {
        fs::write(path, "x").unwrap();
    }
    let sink = file_layer(&dir).expect("the folder is writable");
    // The Log page reads this folder, not one worked out from the settings.
    assert_eq!(written_dir().as_deref(), Some(dir.as_path()));
    assert!(!old.exists(), "a 40-day-old file is deleted");
    assert!(edge.exists(), "a file {KEEP_DAYS} days old is kept");
    assert!(other.exists(), "other files stay");

    let token = sample_token();
    let subscriber = tracing_subscriber::registry().with(ring_layer().with_file(sink));
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("s4l-file-test hello {token}");
    });
    let file = dir.join(file_name(today));
    assert!(
        wait_for(Duration::from_secs(10), || {
            fs::read_to_string(&file)
                .is_ok_and(|text| text.contains("s4l-file-test hello GW1-[removed]"))
        }),
        "the writer thread writes the line"
    );
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(" INFO  "), "{text}");
    assert!(disk_usage(&dir).is_some_and(|n| n > 0));
}

/// A folder that cannot be written is an error that names it, not a silent `None`.
#[test]
fn file_layer_says_why_the_folder_cannot_be_written() {
    let dir = TempDir::new("log-blocked");
    let blocker = dir.join("blocker");
    fs::write(&blocker, "x").unwrap();
    let error = file_layer(&blocker.join("logs")).expect_err("a file is in the way");
    assert!(error.contains("blocker"), "{error}");
    assert_eq!(disk_usage(&dir.join("missing")), None);
}

/// Lines the file could not take are counted and the file says how many once it can.
#[test]
fn a_file_that_fails_reports_the_lines_it_dropped_when_it_works_again() {
    let temp = TempDir::new("log-failing");
    let day = days_from_civil(2026, 12, 8);
    let blocker = temp.join("blocker");
    fs::write(&blocker, "x").unwrap();
    let mut state = state_in(&blocker.join("logs"), day);
    let at = day_secs(day) + 5;
    state.write_batch(&[entry(at, 1, "lost one"), entry(at, 2, "lost two")]);
    assert_eq!(state.dropped, 2);
    state.dir = temp.join("good");
    fs::create_dir(&state.dir).unwrap();
    state.write_batch(&[entry(at, 3, "after")]);
    let text = text_of(&state.dir, day);
    assert!(
        text.contains("could not be written to this file: 2"),
        "{text}"
    );
    assert!(text.contains(" after"), "{text}");
    assert_eq!(state.dropped, 0);
}

/// A line is filed under the day of its own clock read, and a line that arrives late
/// never sends the writer back to the previous day's file.
#[test]
fn a_line_is_filed_under_the_day_of_its_own_second() {
    let temp = TempDir::new("log-midnight");
    let day = days_from_civil(2026, 12, 8);
    let mut state = state_in(temp.path(), day);
    let last = day_secs(day) + 86_399;
    let next = day_secs(day + 1);
    state.write_batch(&[
        entry(last, 999, "last of the day"),
        entry(next, 1, "first of the next"),
        entry(last, 999, "late arrival"),
    ]);
    let first = text_of(temp.path(), day);
    let second = text_of(temp.path(), day + 1);
    assert!(first.contains("2026-12-08 23:59:59.999") && first.contains("last of the day"));
    assert!(second.contains("2026-12-09 00:00:00.001") && second.contains("first of the next"));
    assert!(second.contains("late arrival") && !first.contains("late arrival"));
}

/// A day's file stops at the cap, says so once, and the next batch adds nothing.
#[test]
fn a_days_file_stops_growing_at_the_cap_and_says_so_once() {
    let temp = TempDir::new("log-cap");
    let day = days_from_civil(2026, 12, 8);
    let path = temp.join(file_name(day));
    let file = File::create(&path).unwrap();
    file.set_len(MAX_FILE_BYTES - 10).unwrap();
    drop(file);
    let mut state = state_in(temp.path(), day);
    let at = day_secs(day) + 5;
    state.write_batch(&[
        entry(at, 1, "dropped-over-the-cap"),
        entry(at, 2, "dropped-too"),
    ]);
    let after_first = fs::metadata(&path).unwrap().len();
    state.write_batch(&[entry(at, 3, "dropped-again")]);
    assert_eq!(
        fs::metadata(&path).unwrap().len(),
        after_first,
        "no second note"
    );
    let mut tail = String::new();
    let mut file = File::open(&path).unwrap();
    file.seek(SeekFrom::Start(MAX_FILE_BYTES - 10)).unwrap();
    file.read_to_string(&mut tail).unwrap();
    assert!(tail.contains("reached"), "{tail}");
    assert!(
        !tail.contains("dropped-over-the-cap") && !tail.contains("dropped-again"),
        "{tail}"
    );
}

/// A full queue costs the file a line, never the logging thread its time; the ring
/// still gets every line.
#[test]
fn a_full_writer_queue_never_blocks_the_logging_thread() {
    const MARKER: &str = "s4l-queue-full";
    let (tx, rx) = mpsc::sync_channel(1);
    let lost = Arc::new(AtomicU64::new(0));
    let sink = FileSink {
        tx,
        lost: Arc::clone(&lost),
    };
    let ring = subscribe();
    let subscriber = tracing_subscriber::registry().with(ring_layer().with_file(sink));
    tracing::subscriber::with_default(subscriber, || {
        for i in 0..4 {
            tracing::info!("{MARKER} {i}");
        }
    });
    assert_eq!(rx.try_iter().count(), 1, "the queue holds one line");
    assert_eq!(lost.load(Ordering::Relaxed), 3);
    let seen = ring
        .try_iter()
        .filter(|l| l.message.starts_with(MARKER))
        .count();
    assert_eq!(seen, 4, "the ring has every line");
}

/// One huge message is cut (at a character boundary), so a line never outgrows
/// the frame it travels in.
#[test]
fn a_log_message_is_capped_at_a_character_boundary() {
    const MARKER: &str = "s4l-cap-test";
    let rx = subscribe();
    let subscriber = tracing_subscriber::registry().with(ring_layer());
    let huge = "é".repeat(MAX_MESSAGE_BYTES);
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("{MARKER} {huge}");
        tracing::info!("{MARKER} short");
    });
    let lines: Vec<LogLine> = rx
        .try_iter()
        .filter(|l| l.message.starts_with(MARKER))
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].message.len() <= MAX_MESSAGE_BYTES + 32,
        "{}",
        lines[0].message.len()
    );
    assert!(lines[0].message.ends_with("[line cut]"));
    assert_eq!(lines[1].message, format!("{MARKER} short"));
}

/// One event is scrubbed once, and the console shows the very text the ring holds.
/// Fails when the console formats and scrubs a copy of its own (two scrubs per event, or a
/// console line that differs from the ring line).
#[test]
fn an_event_is_scrubbed_once_for_the_console_the_ring_and_the_file() {
    const MARKER: &str = "s4l-one-scrub";
    let _folder = lock_log_writer_folder();
    let token = sample_token();
    let rx = subscribe();
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let dir = TempDir::new("log-one-scrub");
    let sink = file_layer(dir.path()).unwrap();
    let layer = ring_layer()
        .with_console_buffer(Arc::clone(&buffer))
        .with_file(sink);
    let subscriber = tracing_subscriber::registry().with(layer);
    let before = super::super::scrub::CALLS.with(std::cell::Cell::get);
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("{MARKER} issued {token} to the phone");
    });
    let scrubs = super::super::scrub::CALLS.with(std::cell::Cell::get) - before;
    assert_eq!(
        scrubs, 1,
        "one scrub for the console, the ring and the file"
    );

    let line = rx
        .try_iter()
        .find(|l| l.message.starts_with(MARKER))
        .expect("the ring line");
    assert!(!line.message.contains(&token));
    let console = String::from_utf8(buffer.lock().unwrap().clone()).unwrap();
    assert_eq!(console, format!("{}\n", plain_text(&line)));
    assert!(!console.contains(&token));
    assert!(console.contains("GW1-[removed]"), "{console}");
}
