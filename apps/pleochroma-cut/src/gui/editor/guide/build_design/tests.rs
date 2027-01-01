//! The lesson's target and keys, what a press and a landed lesson do, and what the compare step
//! holds.

use super::*;
use crate::gui::batch::test_records::angle_table_record;
use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta, TierFrosting};
use pleochroma_editor::guide::{
    COMPARE_STEP_TITLE, build_guide_id, is_valid_guide_id, worked_example_guide,
};
use pleochroma_vault::model::{file::AttachedFile, frosting::StoredTierFrosting};

const KEY: &str = "5f0e7a52-1c3d-4c1e-9a55-0d6f3c2b7e11";

fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn lesson() -> Guide {
    build(&Target {
        design: round_brilliant(),
        title: "Standard Round Brilliant".to_owned(),
        key: KEY.to_owned(),
    })
    .expect("a lesson for the round brilliant")
}

#[test]
fn a_lesson_that_is_lost_clears_the_busy_mark() {
    use crate::{gui::window_local::release_all, harness_support::refuse_next_thread};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("a test window");
        let model = ui.global::<BuildDesignModel>();
        let check = |message| {
            assert!(!model.get_busy());
            assert_eq!(ui.get_toast_message().as_str(), message);
        };

        model.set_busy(true);
        land_target(&ui, Err(Lost::NotStarted("no".into())), None);
        check("The lesson could not be started: the worker thread could not be created (no).");
        model.set_busy(true);
        let gone = "This design is no longer in the library.";
        land_target(&ui, Ok(Err(gone.into())), None);
        check(gone);
        model.set_busy(true);
        land_lesson(&ui, Err(Lost::Panicked), None);
        check("The lesson could not be built: the work stopped because of an internal error.");
        model.set_busy(true);
        land_lesson(
            &ui,
            Ok(Err(BuildGuideError::NotFit("two steps".into()))),
            None,
        );
        check("The lesson could not be built: two steps");

        let target = Target {
            design: round_brilliant(),
            title: "Round".into(),
            key: KEY.into(),
        };
        model.set_busy(true);
        let fault = refuse_next_thread("build-lesson");
        land_target(&ui, Ok(Ok(target)), None);
        assert!(fault.reached());
        assert!(model.get_busy());
        assert_eq!(
            ui.get_toast_message().as_str(),
            "Preparing the lesson for 'Round'. A large design can take a few seconds."
        );
        release_all();
    });
}

#[test]
fn the_target_is_built_into_a_lesson_under_its_key() {
    let guide = lesson();
    assert_eq!(guide.id, build_guide_id(KEY));
    assert_eq!(guide.title, "Build Standard Round Brilliant");
    assert!(guide.problem().is_none());
}

#[test]
fn a_design_without_tiers_is_refused_with_the_generators_sentence() {
    let empty = Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    let error = build(&Target {
        design: empty,
        title: "Nothing".to_owned(),
        key: KEY.to_owned(),
    })
    .expect_err("nothing to rebuild");
    assert_eq!(error, BuildGuideError::NoTiers);
}

#[test]
fn only_the_compare_step_holds_the_original() {
    let guide = lesson();
    let compare = guide
        .steps
        .iter()
        .position(|step| step.title == COMPARE_STEP_TITLE)
        .expect("a compare step");
    for index in 0..guide.steps.len() {
        assert_eq!(
            reference_to_hold(&guide, index).is_some(),
            index == compare,
            "step {index}"
        );
    }
    assert!(reference_to_hold(&guide, guide.steps.len() + 3).is_none());
    assert!(reference_to_hold(&worked_example_guide(), 3).is_none());
}

#[test]
fn the_held_original_has_one_solved_depth_per_tier_and_a_label() {
    let guide = lesson();
    let compare = guide
        .steps
        .iter()
        .position(|step| step.title == COMPARE_STEP_TITLE)
        .expect("a compare step");
    let held = reference_to_hold(&guide, compare).expect("held at the compare step");
    assert_eq!(held.design.tiers.len(), 8);
    assert_eq!(held.solved.len(), held.design.tiers.len());
    assert_eq!(held.label, "Original: Standard Round Brilliant");
    // The round brilliant's girdle is the tier pinned at 1.0.
    let girdle = held
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Girdle")
        .expect("a girdle");
    assert_eq!(held.solved[girdle].mast, 1.0);
    assert!(
        held.solved
            .iter()
            .all(|tier| matches!(tier.strategy, SolveStrategy::ScaleReference))
    );
}

#[test]
fn a_files_own_id_is_the_lessons_key() {
    let key = lesson_key(&KEY.to_uppercase(), "local://a.asc", 7);
    assert_eq!(key, KEY, "the stored id, in the database's lower case");
}

#[test]
fn a_file_without_an_id_is_keyed_by_its_catalogue_address() {
    let first = lesson_key("", "local://round-brilliant.asc", 7);
    assert_eq!(first, catalogue_design_uuid("local://round-brilliant.asc"));
    assert_eq!(
        first,
        lesson_key("not a uuid", "local://round-brilliant.asc", 9)
    );
    assert_ne!(first, lesson_key("", "local://other.asc", 7));
}

#[test]
fn an_entry_without_an_address_is_keyed_by_its_number() {
    let first = lesson_key("", "  ", 7);
    assert_eq!(first, lesson_key("", "", 7));
    assert_ne!(first, lesson_key("", "", 8));
}

#[test]
fn every_key_makes_a_valid_lesson_id() {
    for key in [
        lesson_key(KEY, "", 1),
        lesson_key("", "https://example.org/a b.asc", 1),
        lesson_key("", "", 1),
        remote_lesson_key(12, "round brilliant.asc"),
    ] {
        assert!(is_valid_guide_id(&build_guide_id(&key)), "{key}");
    }
}

#[test]
fn a_remote_entry_is_keyed_by_its_number_and_file() {
    let first = remote_lesson_key(12, "round-brilliant.asc");
    assert_eq!(first, remote_lesson_key(12, "round-brilliant.asc"));
    assert_ne!(first, remote_lesson_key(13, "round-brilliant.asc"));
    assert_ne!(first, remote_lesson_key(12, "emerald.asc"));
}

#[test]
fn a_remote_lesson_holds_the_frosting_its_record_states() {
    use crate::gui::batch::test_records::ASC_TEXT;

    let with_file = |content: &str| {
        let mut full = angle_table_record();
        full.attached_files = vec![AttachedFile {
            name: "cut.asc".to_owned(),
            url: String::new(),
            content: content.as_bytes().to_vec(),
        }];
        full
    };
    let target = |full: &FullDiagramRecord| {
        target_of(full, |loaded| {
            remote_lesson_key(7, loaded.asc_filename.as_deref().unwrap_or_default())
        })
    };

    let mut frosted = with_file(ASC_TEXT);
    frosted.frosting = vec![StoredTierFrosting {
        tier: 0,
        facets: Vec::new(),
    }];
    let held = target(&frosted).expect("a target");
    assert_eq!(held.design.tier_frosting(0), Some(&TierFrosting::Tier));
    assert_eq!(held.title, "Synthetic");
    assert_eq!(held.key, remote_lesson_key(7, "cut.asc"));

    let mut unreadable = with_file("this is not a schedule");
    for full in [angle_table_record(), unreadable.clone()] {
        assert_eq!(
            target(&full).expect_err("a placeholder"),
            PLACEHOLDER_REFUSAL
        );
    }
    unreadable.angle_settings.clear();
    let error = target(&unreadable).expect_err("nothing to fall back to");
    assert!(error.contains("'cut.asc'"), "{error}");
}

/// An angle table with the round brilliant attached as `.asc`, with the whole of tier 1
/// stored as frosted when `frosted` is true.
fn remote_record(frosted: bool) -> FullDiagramRecord {
    let schedule = round_brilliant()
        .to_asc_schedule()
        .expect("the design exports");
    let asc = pleochroma_formats::asc::to_asc_string(&schedule)
        .expect("the schedule writes")
        .into_bytes();
    let mut full = angle_table_record();
    full.attached_files = vec![AttachedFile {
        name: "round.asc".to_owned(),
        url: String::new(),
        content: asc,
    }];
    full.frosting = if frosted {
        vec![StoredTierFrosting {
            tier: 1,
            facets: Vec::new(),
        }]
    } else {
        Vec::new()
    };
    full
}

#[test]
fn the_compare_step_of_a_remote_lesson_holds_a_frosted_original() {
    for frosted in [true, false] {
        let full = remote_record(frosted);
        let target = target_of(&full, |loaded| {
            remote_lesson_key(12, loaded.asc_filename.as_deref().unwrap_or_default())
        })
        .expect("a target");
        let guide = build(&target).expect("a lesson");
        let compare = guide
            .steps
            .iter()
            .position(|step| step.title == COMPARE_STEP_TITLE)
            .expect("a compare step");
        let held = reference_to_hold(&guide, compare).expect("held at the compare step");
        let expected = frosted.then_some(&TierFrosting::Tier);
        assert_eq!(held.design.tier_frosting(1), expected, "frosted {frosted}");
        assert!(held.design.tier_frosting(0).is_none());
        assert_eq!(
            guide.id,
            build_guide_id(&remote_lesson_key(12, "round.asc"))
        );
        assert!(reference_to_hold(&guide, compare - 1).is_none());
    }
}

#[test]
fn an_unreadable_library_is_not_reported_as_a_missing_design() {
    let cause = anyhow::anyhow!("disk I/O error").context("reading entry 7");
    assert_eq!(
        target_of_read(Err(cause)).expect_err("a failed read"),
        "The library could not be read: reading entry 7: disk I/O error"
    );
    assert_eq!(
        target_of_read(Ok(None)).expect_err("a missing design"),
        "This design is no longer in the library."
    );
    assert_eq!(
        target_of_read(Ok(Some(angle_table_record()))).expect_err("an angle table"),
        PLACEHOLDER_REFUSAL
    );
    let target = target_of_read(Ok(Some(remote_record(true)))).expect("a target");
    assert_eq!(target.design.tiers.len(), 8);
    assert_eq!(target.title, "Synthetic");
}

#[test]
fn a_damaged_library_reaches_the_lesson_as_a_read_error() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("an empty library");
    assert_eq!(
        target_of_read(db.get_diagram_full(1)).expect_err("nothing there"),
        "This design is no longer in the library."
    );
    let second = rusqlite::Connection::open(&path).expect("a second connection");
    // The schema indexes `name_key()`, so a connection without it cannot alter the file.
    pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
    second
        .execute_batch("DROP TABLE diagram_entries")
        .expect("the table goes");
    let error = target_of_read(db.get_diagram_full(1)).expect_err("a damaged library");
    assert!(
        error.starts_with("The library could not be read: "),
        "{error}"
    );
    assert!(error.contains("diagram_entries"), "{error}");
}

#[test]
fn a_ready_lesson_leaves_a_running_tutorial_alone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("a test window");
        nothing_runs_or_the_same_step_opens_the_lesson(&ui);
        another_tutorial_keeps_the_screen(&ui);
        a_waiting_start_keeps_the_lesson_closed(&ui);
        a_lesson_that_cannot_be_had_opens_nothing(&ui);
        crate::gui::window_local::release_all();
    });
}

/// Runs `finish` on a fresh busy mark and checks that it is cleared.
fn finish_busy(
    ui: &MainWindow,
    outcome: Result<Guide, BuildGuideError>,
    asked: Option<&Running>,
) {
    ui.global::<BuildDesignModel>().set_busy(true);
    finish(ui, outcome, asked);
    assert!(!ui.global::<BuildDesignModel>().get_busy());
}

/// The welcome tour is on screen at step 1.
fn tour_on_screen(ui: &MainWindow) {
    let model = ui.global::<GuideModel>();
    model.set_guide_id("welcome-tour".into());
    model.set_open(true);
    model.set_step_index(1);
}

fn assert_lesson_opened(ui: &MainWindow) {
    let model = ui.global::<GuideModel>();
    assert_eq!(model.get_guide_id().as_str(), build_guide_id(KEY));
    assert!(model.get_open());
    assert_eq!(model.get_step_index(), 0);
}

const WAITING: &str = "The lesson 'Build Standard Round Brilliant' is ready. Start it \
     from Help > Tutorials..., under Built from the Library.";

fn nothing_runs_or_the_same_step_opens_the_lesson(ui: &MainWindow) {
    ui.global::<GuideModel>().set_open(false);
    finish_busy(ui, Ok(lesson()), None);
    assert_lesson_opened(ui);
    tour_on_screen(ui);
    let asked = launch::running(ui);
    finish_busy(ui, Ok(lesson()), asked.as_ref());
    assert_lesson_opened(ui);
}

fn another_tutorial_keeps_the_screen(ui: &MainWindow) {
    let refreshed = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = std::rc::Rc::clone(&refreshed);
    let browser = ui.global::<TutorialsModel>();
    browser.on_refresh(move || count.set(count.get() + 1));
    for (open, calls) in [(false, 0), (true, 1)] {
        tour_on_screen(ui);
        browser.set_browser_open(open);
        finish_busy(ui, Ok(lesson()), None);
        let model = ui.global::<GuideModel>();
        assert_eq!(model.get_guide_id().as_str(), "welcome-tour");
        assert_eq!(model.get_step_index(), 1);
        assert_eq!(ui.get_toast_message().as_str(), WAITING);
        assert!(runtime::guide(&build_guide_id(KEY)).is_some());
        assert_eq!(refreshed.get(), calls, "browser open {open}");
    }
    browser.set_browser_open(false);
}

fn a_waiting_start_keeps_the_lesson_closed(ui: &MainWindow) {
    let model = ui.global::<GuideModel>();
    model.set_open(false);
    model.set_guide_id("".into());
    runtime::set_launch(Some(runtime::Launch {
        guide_id: "x".into(),
        design_arrived: false,
    }));
    finish_busy(ui, Ok(lesson()), None);
    assert!(!model.get_open());
    assert_eq!(ui.get_toast_message().as_str(), WAITING);
    runtime::set_launch(None);
}

fn a_lesson_that_cannot_be_had_opens_nothing(ui: &MainWindow) {
    let model = ui.global::<GuideModel>();
    finish_busy(ui, Err(BuildGuideError::NoTiers), None);
    assert_eq!(
        ui.get_toast_message().as_str(),
        BuildGuideError::NoTiers.to_string()
    );
    let mut unfit = lesson();
    unfit.id = String::new();
    finish_busy(ui, Ok(unfit), None);
    assert!(
        ui.get_toast_message()
            .starts_with("The lesson could not be added: ")
    );
    assert!(!model.get_open());
}

#[test]
fn the_refusal_for_an_angle_table_is_a_plain_sentence() {
    assert!(PLACEHOLDER_REFUSAL.is_ascii());
    assert!(PLACEHOLDER_REFUSAL.contains("angle table"));
    assert!(!PLACEHOLDER_REFUSAL.contains("  "));
}
