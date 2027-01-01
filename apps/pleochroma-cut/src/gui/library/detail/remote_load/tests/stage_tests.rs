//! The stages of a remote load against a scripted library: their order, what ends them early
//! and what lands.

use super::{
    super::{
        DesignFile, Landing, Picture, apply_landing, fetch_design_file, full_record, run_stages,
    },
    one_stone_tests::wire_record,
};
use crate::{
    LibraryModel, MainWindow,
    bridge::{
        library::{client::LibraryClientError, source::LibrarySource},
        render_thread::RenderContext,
    },
    gui::{
        batch::test_records::{angle_table_record, design_file_text},
        editor::{CataloguePlanesSource, resolve_catalogue_planes},
        library::detail::{planes::ResolvedStone, planes::geometry_label, target::DetailRequest},
        solid_preview::preview_state::{NullSink, SolidPreviewState},
    },
    settings::WorkerSettings,
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_net::library::{AttachedFileMeta, DesignRecord, LibraryRequest, LibraryResponse};
use pleochroma_vault::model::{
    damaged::left_out_notice, entry::FullDiagramRecord, file::AttachedFile,
    frosting::StoredTierFrosting,
};
use slint::{ComponentHandle, Model};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    sync::{Arc, Mutex},
};

type Answer = Result<LibraryResponse, LibraryClientError>;

/// A library that answers from a list and notes what was asked and what landed. The newer
/// selection arrives with request number `stop_at`.
#[derive(Default)]
struct Script {
    answers: RefCell<VecDeque<Answer>>,
    events: RefCell<Vec<String>>,
    asked: Cell<usize>,
    stop_at: Cell<usize>,
    stop: Cell<bool>,
}

impl Script {
    fn new(answers: impl IntoIterator<Item = Answer>) -> Self {
        let script = Self::default();
        script.answers.borrow_mut().extend(answers);
        script
    }

    fn stopping_at(self, request: usize) -> Self {
        self.stop_at.set(request);
        self
    }

    fn ask(&self, _: &LibraryRequest) -> Answer {
        let number = self.asked.get() + 1;
        self.asked.set(number);
        self.events.borrow_mut().push(format!("request {number}"));
        if number == self.stop_at.get() {
            self.stop.set(true);
        }
        self.answers.borrow_mut().pop_front().expect("an answer")
    }

    /// Runs the stages for row 7 and gives what landed.
    fn run(&self) -> Vec<Landing> {
        let mut landings = Vec::new();
        run_stages(
            7,
            &|request: &LibraryRequest| self.ask(request),
            &|| self.stop.get(),
            &mut |landing| {
                self.events.borrow_mut().push(label(&landing));
                landings.push(landing);
            },
        );
        landings
    }

    fn events(&self) -> Vec<String> {
        self.events.borrow().clone()
    }
}

fn label(landing: &Landing) -> String {
    match landing {
        Landing::Table(_) => "Table".to_owned(),
        Landing::Incomplete { .. } => "Incomplete".to_owned(),
        Landing::Stone(_) => "Stone".to_owned(),
        Landing::Failed(sentence) => format!("Failed: {sentence}"),
    }
}

fn meta(name: &str) -> AttachedFileMeta {
    AttachedFileMeta {
        id: 1,
        name: name.to_owned(),
        url: String::new(),
        size: 4,
    }
}

/// The wire form of `full` with one attachment, `name`.
fn listing(full: &FullDiagramRecord, name: &str) -> DesignRecord {
    let mut record = wire_record(full);
    record.attachments = vec![meta(name)];
    record
}

fn record() -> DesignRecord {
    listing(&angle_table_record(), "x.psdd")
}

fn design(record: &DesignRecord) -> LibraryResponse {
    LibraryResponse::Design(Box::new(record.clone()))
}

fn file_answer(name: &str, content: &[u8]) -> LibraryResponse {
    LibraryResponse::Attachment {
        name: name.to_owned(),
        content: content.to_vec(),
    }
}

fn refused(text: &str) -> Answer {
    Err(LibraryClientError::WorkerError(text.to_owned()))
}

fn stone_of(landings: Vec<Landing>) -> Box<ResolvedStone> {
    landings
        .into_iter()
        .find_map(|landing| match landing {
            Landing::Stone(stone) => Some(stone),
            _ => None,
        })
        .expect("a stone landed")
}

fn design_bytes() -> Vec<u8> {
    design_file_text(MaterialSelection::none(), None, None).into_bytes()
}

#[test]
fn a_newer_selection_stops_a_remote_load_between_its_requests() {
    let expected: [&[&str]; 4] = [
        &[],
        &["request 1"],
        &["request 1", "Table", "request 2"],
        &["request 1", "Table", "request 2", "request 3"],
    ];
    for (stop_at, events) in expected.into_iter().enumerate() {
        let record = record();
        let script = Script::new([
            Ok(design(&record)),
            Ok(file_answer("x.psdd", b"four")),
            Ok(design(&record)),
        ])
        .stopping_at(stop_at);
        script.stop.set(stop_at == 0);

        script.run();

        assert_eq!(script.events(), events, "stop at {stop_at}");
    }
}

#[test]
fn a_panic_while_the_fetched_file_is_resolved_lands_the_schedules_stone() {
    let with_file = record();
    let script = || {
        Script::new([
            Ok(design(&with_file)),
            Ok(file_answer("x.psdd", &design_bytes())),
            Ok(design(&with_file)),
        ])
    };
    crate::gui::background::panic_in_next_guard("resolving a library design file");
    let stone = stone_of(script().run());
    assert_eq!(stone.planes.source, CataloguePlanesSource::AngleTable);
    assert_eq!(
        stone.planes.recovery_notice.as_deref(),
        Some("internal error: deliberate")
    );

    let stone = stone_of(script().run());
    assert_eq!(stone.planes.source, CataloguePlanesSource::DesignFile);
}

#[test]
fn the_pane_is_filled_before_the_design_file_is_asked_for() {
    let with_file = record();
    let script = Script::new([
        Ok(design(&with_file)),
        Ok(file_answer("x.psdd", &design_bytes())),
        Ok(design(&with_file)),
    ]);
    script.run();
    assert_eq!(
        script.events(),
        ["request 1", "Table", "request 2", "request 3", "Stone"]
    );

    let without = wire_record(&angle_table_record());
    let script = Script::new([Ok(design(&without))]);
    script.run();
    assert_eq!(script.events(), ["request 1", "Table", "Stone"]);
}

#[test]
fn every_other_answer_ends_the_load_with_its_own_sentence() {
    let mine = wire_record(&angle_table_record());
    let mut other = mine.clone();
    other.entry_id = 8;
    let incomplete = |record: &DesignRecord| -> Answer {
        Ok(LibraryResponse::IncompleteDesign {
            record: Box::new(record.clone()),
            left_out: vec!["design 7, attachment 12".to_owned()],
        })
    };
    let unexpected = "Failed: The remote library gave an unexpected answer.";
    let rows: [(Answer, &str); 6] = [
        (
            Ok(LibraryResponse::NotFound),
            "Failed: This design is no longer in the remote library.",
        ),
        (Ok(design(&other)), unexpected),
        (Ok(LibraryResponse::DesignSourceNotAvailable), unexpected),
        (refused("busy"), "Failed: busy"),
        (incomplete(&mine), "Incomplete"),
        (incomplete(&other), unexpected),
    ];
    for (answer, event) in rows {
        let script = Script::new([answer]);
        script.run();
        assert_eq!(script.events(), ["request 1", event]);
    }
}

#[test]
fn a_request_ended_by_a_newer_click_is_no_failure() {
    let expected: [&[&str]; 3] = [
        &["request 1"],
        &["request 1", "Table", "request 2"],
        &["request 1", "Table", "request 2", "request 3"],
    ];
    for (index, events) in expected.into_iter().enumerate() {
        let ended = index + 1;
        let record = record();
        let mut answers = vec![Ok(design(&record)), Ok(file_answer("x.psdd", b"four"))];
        answers.truncate(index);
        answers.push(Err(LibraryClientError::Cancelled));
        let script = Script::new(answers).stopping_at(ended);

        script.run();

        assert_eq!(script.events(), events, "request {ended}");
    }

    let script = Script::new([Err(LibraryClientError::Cancelled)]);
    script.run();
    assert_eq!(
        script.events(),
        [
            "request 1",
            "Failed: The remote library request was cancelled."
        ]
    );
}

#[test]
fn a_landing_fills_the_pane_of_the_library_it_came_from() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let preview_state = SolidPreviewState::new(Arc::new(NullSink));
        let picture = Picture {
            render_ctx: &render_ctx,
            preview_state: &preview_state,
        };
        let asked = LibrarySource::Remote(WorkerSettings {
            address: "10.0.0.5:9443".to_owned(),
            ..WorkerSettings::default()
        });
        let apply = |target: DetailRequest, now: &LibrarySource, landing: Landing| {
            apply_landing(&ui, target, &asked, now, landing, &picture);
        };
        let mut far = record();
        far.title = "Far".to_owned();
        let model = ui.global::<LibraryModel>();

        apply(
            DetailRequest::begin(&ui, 7),
            &asked,
            Landing::Table(Box::new(far.clone())),
        );
        assert_eq!(model.get_current_detail().title.as_str(), "Far");
        assert_eq!(model.get_current_files().row_count(), 1);
        assert_eq!(model.get_selected_entry_id(), 7);
        assert_eq!(model.get_detail_revision().len(), 64);

        apply(
            DetailRequest::begin(&ui, 7),
            &asked,
            Landing::Failed("x".to_owned()),
        );
        assert_eq!(model.get_detail_status().as_str(), "x");
        assert_eq!(model.get_selected_entry_id(), -1);

        let left_out = vec!["design 7, attachment 12".to_owned()];
        let notice = left_out_notice(&left_out).expect("a notice");
        apply(
            DetailRequest::begin(&ui, 7),
            &asked,
            Landing::Incomplete {
                record: Box::new(far.clone()),
                left_out,
            },
        );
        assert!(model.get_detail_geometry_failed());
        assert_eq!(
            model.get_detail_geometry_status().as_str(),
            "The 3D preview is unavailable."
        );
        assert_eq!(model.get_detail_status().as_str(), notice);

        apply(
            DetailRequest::begin(&ui, 7),
            &LibrarySource::Local,
            Landing::Table(Box::new(far.clone())),
        );
        assert_eq!(model.get_current_detail().title.as_str(), "");

        let old = DetailRequest::begin(&ui, 7);
        DetailRequest::begin(&ui, 7);
        apply(old, &asked, Landing::Table(Box::new(far)));
        assert_eq!(model.get_current_detail().title.as_str(), "");
    });
}

#[test]
fn a_failed_check_keeps_the_design_and_says_why() {
    let mut frosted = angle_table_record();
    frosted.frosting = vec![StoredTierFrosting::whole(0)];
    let mut bare = angle_table_record();
    bare.angle_settings.clear();
    for (full, planes_frosted, ending) in [
        (frosted, 8, ""),
        (bare, 0, " The design has no usable cutting instructions."),
    ] {
        let record = listing(&full, "x.psdd");
        let script = Script::new([
            Ok(design(&record)),
            Ok(file_answer("x.psdd", b"four")),
            refused("timed out"),
        ]);

        let landings = script.run();

        assert_eq!(
            script.events(),
            ["request 1", "Table", "request 2", "request 3", "Stone"]
        );
        let stone = stone_of(landings);
        assert_eq!(stone.planes.source, CataloguePlanesSource::AngleTable);
        assert_eq!(stone.frosted.len(), planes_frosted);
        let (_, text) = geometry_label(&stone.planes);
        let expected = format!(
            "Approximate preview. The design file 'x.psdd' could not be checked: timed out.{ending}"
        );
        assert!(text.starts_with(&expected), "{text}");
    }
}

/// The outcome of `fetch_design_file` in words.
fn described(outcome: Option<DesignFile>) -> String {
    match outcome {
        None => "superseded".to_owned(),
        Some(DesignFile::None) => "none".to_owned(),
        Some(DesignFile::Changed) => "changed".to_owned(),
        Some(DesignFile::Unavailable(why)) => why,
        Some(DesignFile::Checked(AttachedFile { name, url, content })) => {
            format!("checked {name} {url} {}", String::from_utf8_lossy(&content))
        }
    }
}

/// One case of `fetch_design_file`: the record, the answers, the request the newer selection
/// arrives with (0: none), the outcome and the number of requests.
type Row = (DesignRecord, Vec<Answer>, usize, String, usize);

/// `record`, changed by `edit`.
fn edited(record: &DesignRecord, edit: fn(&mut DesignRecord)) -> DesignRecord {
    let mut changed = record.clone();
    edit(&mut changed);
    changed
}

fn four() -> LibraryResponse {
    file_answer("x.psdd", b"four")
}

fn unexpected(what: &str) -> String {
    format!(
        "The design file 'x.psdd' could not be {what}: the remote library gave an unexpected \
         answer."
    )
}

/// The cases that end before the file is checked.
fn rows_up_to_the_fetch(mine: &DesignRecord) -> Vec<Row> {
    vec![
        (
            wire_record(&angle_table_record()),
            vec![],
            0,
            "none".into(),
            0,
        ),
        (
            listing(&angle_table_record(), "a.pdf"),
            vec![],
            0,
            "none".into(),
            0,
        ),
        (
            edited(mine, |record| record.version = [0; 32]),
            vec![],
            0,
            "The remote library states no revision for this design, so its design file cannot \
             be checked."
                .into(),
            0,
        ),
        (
            mine.clone(),
            vec![refused("busy")],
            0,
            "The design file 'x.psdd' could not be fetched: busy.".into(),
            1,
        ),
        (
            mine.clone(),
            vec![Ok(file_answer("y.psdd", b"four"))],
            0,
            "changed".into(),
            1,
        ),
        (
            mine.clone(),
            vec![Ok(LibraryResponse::NotFound)],
            0,
            "changed".into(),
            1,
        ),
        (
            mine.clone(),
            vec![Ok(LibraryResponse::DesignSourceNotAvailable)],
            0,
            unexpected("fetched"),
            1,
        ),
    ]
}

/// The cases in which the file arrives and a second answer checks it.
fn rows_of_the_check(mine: &DesignRecord) -> Vec<Row> {
    let after_file = |check: Answer| vec![Ok(four()), check];
    let other = |edit: fn(&mut DesignRecord)| edited(mine, edit);
    vec![
        (
            mine.clone(),
            after_file(Ok(LibraryResponse::DesignSourceNotAvailable)),
            0,
            unexpected("checked"),
            2,
        ),
        (
            mine.clone(),
            after_file(Ok(design(mine))),
            0,
            "checked x.psdd u four".into(),
            2,
        ),
        (
            mine.clone(),
            after_file(Ok(design(&other(|record| record.version = [2; 32])))),
            0,
            "changed".into(),
            2,
        ),
        (
            mine.clone(),
            after_file(Ok(design(&other(|record| record.url.push('x'))))),
            0,
            "changed".into(),
            2,
        ),
        (
            mine.clone(),
            after_file(Ok(design(&other(|record| record.entry_id = 8)))),
            0,
            "changed".into(),
            2,
        ),
        (
            mine.clone(),
            after_file(Ok(LibraryResponse::NotFound)),
            0,
            "changed".into(),
            2,
        ),
        (
            mine.clone(),
            after_file(Ok(LibraryResponse::IncompleteDesign {
                record: Box::new(mine.clone()),
                left_out: Vec::new(),
            })),
            0,
            "changed".into(),
            2,
        ),
        (
            mine.clone(),
            after_file(refused("timed out")),
            0,
            "The design file 'x.psdd' could not be checked: timed out.".into(),
            2,
        ),
    ]
}

/// The newer selection arrives with the first request, which is answered or ended.
fn superseded_rows(mine: &DesignRecord) -> Vec<Row> {
    [Ok(four()), Err(LibraryClientError::Cancelled)]
        .into_iter()
        .map(|answer| (mine.clone(), vec![answer], 1, "superseded".to_owned(), 1))
        .collect()
}

#[test]
fn the_design_file_has_four_outcomes() {
    let mut mine = record();
    mine.attachments[0].url = "u".to_owned();
    let rows = rows_up_to_the_fetch(&mine)
        .into_iter()
        .chain(rows_of_the_check(&mine))
        .chain(superseded_rows(&mine));
    for (row, (record, answers, stop_at, expected, requests)) in rows.enumerate() {
        let script = Script::new(answers).stopping_at(stop_at);

        let outcome = fetch_design_file(
            &record,
            &|request: &LibraryRequest| script.ask(request),
            &|| script.stop.get(),
        );

        assert_eq!(described(outcome), expected, "row {row}");
        assert_eq!(script.asked.get(), requests, "row {row}");
    }
}

#[test]
fn another_revision_is_the_only_changed_design() {
    let mine = record();
    let mut newer = mine.clone();
    newer.version = [2; 32];
    let changed = "Failed: The remote design changed while loading. Select it again to refresh.";
    for check in [Ok(design(&newer)), Ok(LibraryResponse::NotFound)] {
        let script = Script::new([Ok(design(&mine)), Ok(file_answer("x.psdd", &design_bytes())), check]);
        script.run();
        assert_eq!(
            script.events(),
            ["request 1", "Table", "request 2", "request 3", changed]
        );
    }

    let script = Script::new([
        Ok(design(&mine)),
        Ok(file_answer("x.psdd", &design_bytes())),
        Ok(design(&mine)),
    ]);
    let stone = stone_of(script.run());
    assert_eq!(stone.planes.source, CataloguePlanesSource::DesignFile);
}

#[test]
fn a_design_file_that_does_not_read_names_the_reason() {
    let mine = record();
    let unreadable = AttachedFile {
        name: "x.psdd".to_owned(),
        url: String::new(),
        content: b"not a design".to_vec(),
    };
    let local = resolve_catalogue_planes(&full_record(&mine, Some(unreadable)));
    let reason = local.recovery_notice.expect("the local reason");
    let script = Script::new([
        Ok(design(&mine)),
        Ok(file_answer("x.psdd", b"not a design")),
        Ok(design(&mine)),
    ]);

    let stone = stone_of(script.run());

    assert_eq!(stone.planes.source, CataloguePlanesSource::AngleTable);
    let (_, text) = geometry_label(&stone.planes);
    assert_eq!(text.as_str(), format!("Approximate preview. {reason}"));
}
