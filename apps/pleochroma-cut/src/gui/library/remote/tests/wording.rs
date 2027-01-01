//! The sentences of a mirror sync and of a remote library that the window shows.

use super::super::{
    NO_SHARED_LIBRARY, REMOTE_START_LINE, browse_remote, outcome_text, probe_refusal,
    progress_text,
};
use crate::{
    LibraryModel, MainWindow,
    bridge::{
        library::{
            client::LibraryClientError,
            mirror::{MirrorOutcome, MirrorProgress},
            source::LibrarySource,
        },
        remote::remote_render::RemoteError,
    },
    gui::{messages::MessageKind, window_local},
    harness_support::refuse_next_thread,
    settings::WorkerSettings,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_library_mirror::MirrorCounts;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// 3 new and 40 updated designs of 3000 found.
fn found() -> MirrorCounts {
    MirrorCounts {
        total_found: 3_000,
        new_count: 3,
        updated_count: 40,
        ..MirrorCounts::default()
    }
}

#[test]
fn the_mirror_summary_names_every_class_and_adds_up() {
    let plain = MirrorCounts {
        skipped_unchanged: 2_957,
        ..found()
    };
    let one_of_each = MirrorCounts {
        skipped_unchanged: 2_953,
        skipped_deleted: 1,
        local_conflicts_skipped: 2,
        failed: 1,
        ..found()
    };
    let too_large = MirrorCounts {
        skipped_unchanged: 2_952,
        skipped_deleted: 2,
        local_conflicts_skipped: 1,
        designs_skipped_too_large: 2,
        ..found()
    };
    let rows = [
        (
            plain,
            "3 new, 40 updated, 2957 unchanged (of 3000 found).",
        ),
        (
            one_of_each,
            "3 new, 40 updated, 2953 unchanged, 1 not copied because you deleted it here, 2 not \
             copied because your own library has another design in their place, 1 failed (of \
             3000 found).",
        ),
        (
            too_large,
            "3 new, 40 updated, 2952 unchanged, 2 not copied because you deleted them here, 1 \
             not copied because your own library has another design in its place, 2 too large \
             to copy (of 3000 found).",
        ),
    ];
    for (counts, text) in rows {
        assert_eq!(
            counts.new_count
                + counts.updated_count
                + counts.skipped_unchanged
                + counts.skipped_deleted
                + counts.local_conflicts_skipped
                + counts.designs_skipped_too_large
                + counts.failed,
            counts.total_found
        );
        let (said, is_error, _) = outcome_text(&MirrorOutcome::Completed(counts));
        assert_eq!(said, format!("Mirror complete: {text}"));
        assert_eq!(is_error, counts.failed > 0);
    }
    for (counts, text) in &rows[..2] {
        assert_eq!(
            outcome_text(&MirrorOutcome::Cancelled(*counts)),
            (
                format!("Mirror cancelled: {text}"),
                false,
                MessageKind::Info
            )
        );
    }
    assert_eq!(
        outcome_text(&MirrorOutcome::Completed(MirrorCounts::default())).0,
        "Mirror complete: 0 new, 0 updated, 0 unchanged (of 0 found)."
    );
    let orphaned = MirrorCounts {
        orphaned_mirror_states: 9,
        ..plain
    };
    assert_eq!(
        outcome_text(&MirrorOutcome::Completed(orphaned)),
        outcome_text(&MirrorOutcome::Completed(plain))
    );
}

#[test]
fn an_attached_file_left_out_for_its_size_is_said() {
    const PLAIN: &str = "3 new, 40 updated, 0 unchanged (of 3000 found).";
    const ONE: &str = " 1 attached file was too large and stayed on the remote.";
    let counts = |files: usize| MirrorCounts {
        attachments_skipped_too_large: files,
        ..found()
    };
    for (files, ending) in [
        (0, ""),
        (1, ONE),
        (2, " 2 attached files were too large and stayed on the remote."),
    ] {
        assert_eq!(
            outcome_text(&MirrorOutcome::Completed(counts(files))).0,
            format!("Mirror complete: {PLAIN}{ending}")
        );
    }
    assert_eq!(
        outcome_text(&MirrorOutcome::Cancelled(counts(1))).0,
        format!("Mirror cancelled: {PLAIN}{ONE}")
    );
}

#[test]
fn the_progress_line_counts_failures_only_when_there_are_some() {
    let line = |failed: usize| {
        progress_text(&MirrorProgress {
            processed: 12,
            counts: MirrorCounts {
                total_found: 40,
                new_count: 3,
                updated_count: 1,
                failed,
                ..MirrorCounts::default()
            },
            current_title: "Round".to_owned(),
            written: None,
        })
    };
    assert_eq!(line(0), "12 of 40: Round. 3 new, 1 updated.");
    assert_eq!(line(2), "12 of 40: Round. 3 new, 1 updated, 2 failed.");
}

#[test]
fn the_answers_of_the_remote_library_name_what_stays() {
    assert_eq!(
        NO_SHARED_LIBRARY,
        "The coordinator answered, but it shares no design library. The library shown stays as \
         it was."
    );
    assert_eq!(
        probe_refusal(&LibraryClientError::NoLibraryCapacity),
        NO_SHARED_LIBRARY
    );
    let io = || RemoteError::Io(std::io::Error::other("no route"));
    assert_eq!(
        probe_refusal(&LibraryClientError::Connect(io())),
        format!("Could not switch library: {}", io())
    );
    assert_eq!(
        REMOTE_START_LINE,
        "My Designs Only and the filter for just imported designs work with the local library \
         only."
    );
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let fault = refuse_next_thread("library-request");
        browse_remote(&ui, &source, WorkerSettings::default());
        assert!(fault.reached());
        assert_eq!(
            ui.global::<LibraryModel>().get_bootstrap_status(),
            REMOTE_START_LINE
        );
        window_local::release_all();
    });
}
