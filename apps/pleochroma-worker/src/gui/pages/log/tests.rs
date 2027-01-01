//! The log page's view: filters, search, the ring, the rows and the texts it prints.

use super::*;
use slint::Model as _;

fn line(level: LogLevel, message: &str) -> LogLine {
    LogLine {
        run: 1,
        seq: 1,
        time: 3_600,
        level,
        target: "pleochroma_worker::serve".to_owned(),
        message: message.to_owned(),
    }
}

/// A line with the sequence number `seq`.
pub(super) fn numbered(seq: u64, level: LogLevel) -> LogLine {
    LogLine {
        seq,
        ..line(level, &format!("line {seq}"))
    }
}

pub(super) fn empty_view() -> View {
    let (_tx, rx) = std::sync::mpsc::channel();
    View::new(rx, Vec::new())
}

/// The messages the models hold, in order.
pub(super) fn model_messages(view: &View) -> Vec<String> {
    (0..view.rows.row_count())
        .filter_map(|i| view.rows.row_data(i))
        .map(|row| row.message.to_string())
        .collect()
}

// The counts and sizes the page prints are the shared texts.
#[test]
fn counts_and_sizes_come_from_the_one_source() {
    use crate::gui::util::text;
    let mut view = empty_view();
    for i in 0..1284 {
        view.add(line(LogLevel::Info, &format!("line {i}")));
    }
    assert!(
        view.count_text()
            .starts_with("showing 1,284 of 1,284 lines")
    );
    assert_eq!(group_count(1284), text::group_count(1284));
    assert_eq!(size_text(3_565_158), text::size_text(3_565_158));
}

// The status line looks in the folder it is given (the one the writer was
// installed with), so files there are counted and an empty or missing folder is not.
#[test]
fn the_status_line_counts_the_files_of_the_folder_the_writer_uses() {
    let written = crate::test_support::TempDir::new("log-page-written");
    let elsewhere = crate::test_support::TempDir::new("log-page-default");
    std::fs::write(
        written.path().join("coordinator-2026-01-01.log"),
        vec![b'x'; 2048],
    )
    .expect("write a log file");
    let text = kept_text_for(false, Some(written.path()));
    assert!(text.contains("Kept for"), "{text}");
    assert!(text.contains("2.0 KB"), "{text}");
    assert_eq!(
        kept_text_for(false, Some(elsewhere.path())),
        "Times in UTC · Not saved to a file",
        "a folder without log files must not be reported as the log"
    );
    assert_eq!(
        kept_text_for(false, None),
        "Times in UTC · Not saved to a file"
    );
    assert!(kept_text_for(true, None).contains("remote coordinator"));
}

// The page's folder is the one the installed writer uses, for the status line, the
// button that opens it and the settings page.
#[test]
fn the_page_reads_the_folder_the_installed_writer_writes_to() {
    let _folder = crate::test_support::lock_log_writer_folder();
    let dir = crate::test_support::TempDir::new("log-page-installed");
    let _sink = log::file_layer(dir.path()).expect("the folder is writable");
    assert_eq!(log_folder().as_deref(), Some(dir.path()));
    assert_eq!(log_folder_text(), dir.path().display().to_string());
    let kept = kept_text(false);
    assert!(kept.contains("Kept for"), "{kept}");
}

#[test]
fn filters_map_to_levels() {
    assert_eq!(min_level(0), LogLevel::Warn);
    assert_eq!(min_level(1), LogLevel::Info);
    assert_eq!(min_level(2), LogLevel::Trace);
    assert!(LogLevel::Error.passes(min_level(0)));
    assert!(!LogLevel::Info.passes(min_level(0)));
    assert!(!LogLevel::Debug.passes(min_level(1)));
    assert!(LogLevel::Trace.passes(min_level(2)));
    assert_eq!(level_number(LogLevel::Error), 0);
    assert_eq!(level_number(LogLevel::Trace), 4);
}

#[test]
fn view_filters_by_level_and_search() {
    let (_tx, rx) = std::sync::mpsc::channel();
    let backlog = vec![
        line(LogLevel::Info, "listener started"),
        line(LogLevel::Warn, "TLS handshake rejected"),
        line(LogLevel::Debug, "keep-alive"),
        line(LogLevel::Error, "render failed"),
    ];
    let mut view = View::new(rx, backlog);
    view.rebuild();
    assert_eq!(view.shown.len(), 3, "Info and above");
    assert_eq!(view.rows.row_count(), 3);
    view.filter = 0;
    view.rebuild();
    assert_eq!(view.shown.len(), 2, "Problems");
    view.filter = 2;
    view.search = "keep".to_owned();
    view.rebuild();
    assert_eq!(view.shown.len(), 1);
    assert_eq!(view.count_text(), "showing 1 of 4 lines · all details");
    view.add(line(LogLevel::Info, "keep going"));
    assert_eq!(view.shown.len(), 2);
    assert_eq!(view.rows.row_count(), 2);
    assert_eq!(view.all.len(), 5);
}

#[test]
fn view_keeps_at_most_the_ring_capacity() {
    let mut view = empty_view();
    for i in 0..log::RING_CAPACITY + 5 {
        view.add(line(LogLevel::Info, &format!("line {i}")));
    }
    assert_eq!(view.all.len(), log::RING_CAPACITY);
    assert_eq!(view.shown.len(), log::RING_CAPACITY);
    assert_eq!(view.rows.row_count(), log::RING_CAPACITY);
    assert_eq!(view.rows.row_data(0).unwrap().message.as_str(), "line 5");
}

// With a filter that passes only some lines, a line that leaves the ring leaves
// the list and the models with it, and the count never counts a line the page forgot.
#[test]
fn a_line_that_leaves_the_ring_leaves_the_filtered_list() {
    let mut view = empty_view();
    view.filter = 0;
    view.add(line(LogLevel::Warn, "the oldest warning"));
    view.add(line(LogLevel::Warn, "a later warning"));
    for i in 0..log::RING_CAPACITY - 2 {
        view.add(line(LogLevel::Info, &format!("info {i}")));
    }
    assert_eq!(view.all.len(), log::RING_CAPACITY);
    assert_eq!(view.shown.len(), 2, "both warnings are still in the ring");
    // One more line pushes the oldest warning out of the ring.
    view.add(line(LogLevel::Info, "one more"));
    assert_eq!(view.all.len(), log::RING_CAPACITY);
    assert_eq!(view.shown.len(), 1);
    assert_eq!(model_messages(&view), ["a later warning"]);
    assert_eq!(view.rows.row_count(), 1);
    // A rebuild shows exactly the same list, nothing vanishes then.
    view.rebuild();
    assert_eq!(model_messages(&view), ["a later warning"]);
    assert!(view.count_text().contains("showing 1 of 5,000"));
}

// Every shown line is still in `all`, whichever lines pass.
#[test]
fn the_list_never_holds_a_line_the_ring_dropped() {
    let mut view = empty_view();
    view.filter = 0;
    for i in 0..log::RING_CAPACITY * 2 {
        let level = if i % 7 == 0 {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        view.add(line(level, &format!("line {i}")));
    }
    let held: std::collections::HashSet<u64> = view.all.iter().map(|e| e.id).collect();
    assert!(view.shown.iter().all(|e| held.contains(&e.id)));
    assert_eq!(view.rows.row_count(), view.shown.len());
    let before = model_messages(&view);
    view.rebuild();
    assert_eq!(model_messages(&view), before);
}

// The search matches what the page shows (time, level, message), not the module
// path that it does not show.
#[test]
fn the_search_matches_what_the_page_shows() {
    let mut view = empty_view();
    view.filter = 2;
    view.add(line(LogLevel::Warn, "TLS handshake rejected"));
    let count_for = |view: &mut View, search: &str| {
        view.search = search.to_owned();
        view.rebuild();
        view.shown.len()
    };
    assert_eq!(count_for(&mut view, "handshake"), 1, "the message");
    assert_eq!(count_for(&mut view, "warn"), 1, "the level");
    assert_eq!(count_for(&mut view, "01:00:00"), 1, "the time");
    assert_eq!(
        count_for(&mut view, "worker"),
        0,
        "the module path is not shown, so it is not searched"
    );
    assert_eq!(count_for(&mut view, "serve"), 0);
}

// A full list takes the next line with one row out and one row in.
#[test]
fn a_full_list_drops_one_row_per_new_line() {
    let mut view = empty_view();
    for i in 0..log::RING_CAPACITY {
        view.add(line(LogLevel::Info, &format!("line {i}")));
    }
    for i in 0..50 {
        view.add(line(LogLevel::Info, &format!("later {i}")));
        assert_eq!(view.rows.row_count(), log::RING_CAPACITY);
    }
    assert_eq!(view.rows.row_data(0).unwrap().message.as_str(), "line 50");
    assert_eq!(
        view.rows
            .row_data(log::RING_CAPACITY - 1)
            .unwrap()
            .message
            .as_str(),
        "later 49"
    );
}

// A full list tells its views of one removal and one addition for a new line (not of
// several removals), and a search or filter change makes no search text again.
#[test]
fn a_full_list_announces_two_changes_per_new_line() {
    let mut view = empty_view();
    for i in 0..log::RING_CAPACITY {
        view.add(line(LogLevel::Info, &format!("line {i}")));
    }
    let before = view.rows.announcements();
    for i in 0..50 {
        view.add(line(LogLevel::Info, &format!("later {i}")));
    }
    assert_eq!(view.rows.announcements() - before, 2 * 50);
}

// The text a search looks at is made once for a line, when the page takes it in.
#[test]
fn the_search_text_of_a_line_is_made_once() {
    let mut view = empty_view();
    let made = || HAYSTACKS_MADE.with(Cell::get);
    let start = made();
    for i in 0..20 {
        view.add(line(LogLevel::Info, &format!("line {i}")));
    }
    assert_eq!(made() - start, 20);
    for search in ["line 1", "line 19", ""] {
        search.clone_into(&mut view.search);
        view.rebuild();
    }
    view.filter = 0;
    view.rebuild();
    assert_eq!(made() - start, 20, "a rebuild made the search texts again");
}

// A row of the one model carries the time, the level number and the message of
// the same line, so a row never shows the time or level of another line.
#[test]
fn a_row_carries_the_time_level_and_text_of_one_line() {
    let mut view = empty_view();
    view.filter = 2;
    view.add(line(LogLevel::Warn, "first"));
    view.add(line(LogLevel::Error, "second"));
    let rows: Vec<_> = (0..view.rows.row_count())
        .filter_map(|i| view.rows.row_data(i))
        .map(|row| (row.time.to_string(), row.level, row.message.to_string()))
        .collect();
    assert_eq!(
        rows,
        [
            ("01:00:00".to_owned(), 1, "first".to_owned()),
            ("01:00:00".to_owned(), 0, "second".to_owned()),
        ]
    );
}

#[test]
fn a_copy_names_how_many_lines_it_took() {
    assert_eq!(copy_notice(1, true), "Copied 1 line");
    assert_eq!(copy_notice(24, true), "Copied 24 lines");
    assert_eq!(copy_notice(24, false), "The clipboard is not available.");
    let mut view = empty_view();
    assert_eq!(view.visible_text(), None);
    view.add(line(LogLevel::Info, "hello"));
    let (count, text) = view.visible_text().expect("one line is visible");
    assert_eq!(count, 1);
    assert!(text.ends_with("hello"), "{text}");
}
