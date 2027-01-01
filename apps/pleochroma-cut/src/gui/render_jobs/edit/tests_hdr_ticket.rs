//! Tests of the HDR ticket decision of the edit dialog: which answers a located map may still
//! change, for a closed, reloaded, re-asked or edited dialog.

use super::{
    hdr_locate::{HDR_CHECKING_TEXT, HdrTicket},
    hdr_ticket::{HdrStamp, HdrVerdict, hdr_verdict, row_current},
    seed::{HdrFile, Seed, hdr_line},
    tests_save::{db, reload, still_job, store},
    wiring::{land_opened, shown_message},
};
use crate::{
    JobEditModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::background::Lost,
    harness_support::refuse_next_thread,
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_net::scene::{HdrEnvironment, SceneEnvironment};
use pleochroma_render_jobs::{
    job::{HdrSource, format_for},
    state::JobState,
};
use pleochroma_vault::db::sqlite::{ExpectedRow, RenderJobState};
use slint::ComponentHandle as _;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[test]
fn a_refused_hdr_look_still_opens_the_dialog() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut job = still_job("out/a.png");
        job.scene.environment = SceneEnvironment::Hdr(HdrEnvironment {
            content_hash: [0; 32],
            width: 64,
            height: 32,
        });
        job.hdr = Some(HdrSource {
            path: "loft.hdr".to_owned(),
            sha256_hex: "0".repeat(64),
        });
        job.format = format_for(&job);
        let library = db();
        let id = store(&library, &job);
        let (meta, stored) = reload(&library, id);
        let folder = tempfile::tempdir().expect("a temporary settings folder");
        super::setup(
            &ui,
            &Arc::new(Mutex::new(RenderContext::default())),
            &Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile::default(),
            )),
        );
        let fault = refuse_next_thread("job-hdr-file");
        land_opened(&ui, id, Ok(Ok((meta, stored))), |_| ());
        assert!(fault.reached());
        assert!(ui.global::<JobEditModel>().get_open());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_missing_map_is_named_from_one_look() {
    let mut seed = Seed::new(
        1,
        row(),
        JobState::Queued,
        still_job("out/a.png"),
        Vec::new(),
    );
    seed.note_hdr_file(Ok(false));
    assert_eq!(seed.hdr_file, HdrFile::Missing);
    seed.note_hdr_file(Ok(true));
    assert_eq!(seed.hdr_file, HdrFile::Present);
    seed.note_hdr_file(Err(Lost::Panicked));
    assert_eq!(seed.hdr_file, HdrFile::Present);
    assert_eq!(
        seed.message,
        Lost::Panicked.sentence("The HDR map could not be checked")
    );

    let located = Path::new("maps/new.hdr");
    assert_eq!(hdr_line(None, false, None), "");
    assert_eq!(hdr_line(Some("loft.hdr"), false, None), "HDR map: loft.hdr");
    assert_eq!(
        hdr_line(Some("loft.hdr"), true, None),
        "The HDR map loft.hdr is missing."
    );
    assert_eq!(
        hdr_line(Some("loft.hdr"), false, Some(located)),
        "HDR map: new.hdr"
    );
}

fn stamp() -> HdrStamp {
    HdrStamp {
        id: 7,
        generation: 5,
    }
}

/// The row a seed of these tests starts from.
const fn row() -> ExpectedRow {
    ExpectedRow {
        state: RenderJobState::Queued,
        frames_done: 0,
        revision: 3,
    }
}

/// A seed of a still job that no dialog shows.
fn still_seed() -> Seed {
    Seed::new(
        1,
        row(),
        JobState::Queued,
        still_job("out/a.png"),
        Vec::new(),
    )
}

/// Only a picked file asks anew; a cancelled picker calls nothing on the seed.
#[test]
fn a_newer_pick_replaces_the_check_and_a_cancelled_picker_does_not() {
    let mut seed = still_seed();
    seed.message = "The file is another map.".to_owned();
    let first = seed.begin_hdr_check();
    assert_eq!(seed.message, "");
    assert!(first.still_wanted());
    let second = seed.begin_hdr_check();
    assert!(!first.still_wanted());
    assert!(second.still_wanted());
    assert!(seed.hdr_checking);
}

#[test]
fn the_checking_text_ends_with_the_check() {
    let mut seed = still_seed();
    seed.refused = Some("changed".to_owned());
    seed.hdr_checking = true;
    assert_eq!(shown_message(&seed, Some("bad size")), "changed");
    seed.refused = None;
    assert_eq!(shown_message(&seed, Some("bad size")), "bad size");
    assert_eq!(shown_message(&seed, None), HDR_CHECKING_TEXT);
    assert_eq!(HDR_CHECKING_TEXT, "Checking the HDR map...");
    seed.hdr_checking = false;
    seed.message = "The file is another map.".to_owned();
    assert_eq!(shown_message(&seed, None), "The file is another map.");
    seed.message.clear();
    assert_eq!(shown_message(&seed, None), "");
}

/// A fresh seed after one check landed: whether it applied, and what it left.
fn landed(verdict: HdrVerdict, result: Result<PathBuf, String>) -> (bool, Seed) {
    let mut seed = still_seed();
    let _asked = seed.begin_hdr_check();
    let applied = seed.land_hdr(verdict, result);
    (applied, seed)
}

#[test]
fn every_answer_of_the_map_check_ends_the_check() {
    let map = || Ok(PathBuf::from("maps/a.hdr"));

    let (applied, seed) = landed(HdrVerdict::Accept, map());
    assert!(applied);
    assert_eq!(seed.hdr_path, Some(PathBuf::from("maps/a.hdr")));
    assert_eq!(seed.message, "");
    assert!(!seed.hdr_checking);

    let said = "The file is another map.";
    let (applied, seed) = landed(HdrVerdict::Failed, Err(said.to_owned()));
    assert!(applied);
    assert_eq!(seed.message, said);
    assert_eq!(seed.hdr_path, None);
    assert!(!seed.hdr_checking);

    let (applied, seed) = landed(HdrVerdict::RowChanged, map());
    assert!(applied);
    assert_eq!(
        seed.refused.as_deref(),
        Some("This job changed while you were editing.")
    );
    assert!(!seed.hdr_checking);

    let (applied, seed) = landed(HdrVerdict::RowUnread, map());
    assert!(applied);
    assert_eq!(
        seed.message,
        "The job could not be read. Try locating the HDR map again."
    );
    assert!(!seed.hdr_checking);

    let (applied, seed) = landed(HdrVerdict::Ignore, map());
    assert!(!applied);
    assert!(seed.hdr_checking);
    assert_eq!(seed.hdr_path, None);
    assert_eq!(seed.message, "");
    assert_eq!(seed.refused, None);
}

/// A ticket is current only for the same job and dialog generation, and
/// while its check is the newest. A closed dialog is a missing stamp, so it is covered by the
/// verdict's `Ignore` below.
#[test]
fn a_ticket_is_current_only_for_its_own_dialog_and_row() {
    let ticket = stamp();
    assert!(ticket.is_current(&stamp()));
    let mut other = stamp();
    other.id = 8;
    assert!(!ticket.is_current(&other), "another job");
    let mut reloaded = stamp();
    reloaded.generation = 6;
    assert!(!ticket.is_current(&reloaded), "same id, reloaded dialog");

    let mut seed = still_seed();
    let asked = seed.begin_hdr_check();
    let open = HdrTicket {
        stamp: HdrStamp {
            id: seed.id,
            generation: seed.generation,
        },
        asked,
    };
    assert!(open.matches(&seed));
    seed.hdr_question.withdraw();
    assert!(!open.matches(&seed), "the check is no longer wanted");
}

/// Every answer of the HDR check maps to one verdict; an outdated ticket never reaches the
/// row or the file result.
#[test]
fn the_verdict_of_a_located_map_follows_ticket_row_and_file() {
    for row in [Some(true), Some(false), None] {
        for verified in [true, false] {
            assert_eq!(hdr_verdict(false, row, verified), HdrVerdict::Ignore);
        }
    }
    assert_eq!(hdr_verdict(true, Some(false), true), HdrVerdict::RowChanged);
    assert_eq!(
        hdr_verdict(true, Some(false), false),
        HdrVerdict::RowChanged
    );
    assert_eq!(hdr_verdict(true, None, true), HdrVerdict::RowUnread);
    assert_eq!(hdr_verdict(true, None, false), HdrVerdict::RowUnread);
    assert_eq!(hdr_verdict(true, Some(true), true), HdrVerdict::Accept);
    assert_eq!(hdr_verdict(true, Some(true), false), HdrVerdict::Failed);
}

/// The content of the job decides, so a start or a pause while the map is checked refuses
/// nothing.
#[test]
fn a_located_map_is_taken_although_the_job_ran() {
    let job = still_job("out/a.png");
    let mut other = job.clone();
    other.label = "Other".to_owned();
    assert_eq!(row_current(&Err("x".to_owned()), &job), None);
    assert_eq!(row_current(&Ok(None), &job), Some(false));
    assert_eq!(row_current(&Ok(Some(other)), &job), Some(false));
    assert_eq!(row_current(&Ok(Some(job.clone())), &job), Some(true));

    let mut seed = still_seed();
    let asked = seed.begin_hdr_check();
    let ticket = HdrTicket {
        stamp: HdrStamp {
            id: seed.id,
            generation: seed.generation,
        },
        asked,
    };
    seed.expected = ExpectedRow {
        state: RenderJobState::Paused,
        frames_done: 0,
        revision: 9,
    };
    assert!(ticket.matches(&seed));
}
