//! Cutting marks kept before a design had an id, found when its file is opened again.
//!
//! The marks are real records: the app writes them, and the test moves them to where the
//! earlier build filed them, under the hash of the design's text.

use std::collections::BTreeMap;

use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, DesignMetadata, design_to_string},
};
use pleochroma_web::{
    AppModel, CuttingModeModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::storage_keys::{StoredMarks, sha256_hex};
use slint::ComponentHandle;
use uiprobe::{
    AccessibleRole,
    prelude::WindowView,
    targeting::{Rect, Spot},
};

use crate::designs::{center_points, center_points_design, design_text, type_pavilion_angle};

/// Drops the file `name` on the window and lets it open and solve.
fn open_file(page: &Page, name: &str, bytes: &[u8]) {
    page.drop_file(name, bytes.to_vec());
    page.wait_ms(600);
    page.workers().finish_solves();
}

/// The `.asc` file of the center-point design with its pavilion at `degrees`.
fn asc(degrees: f64) -> Vec<u8> {
    Browser::new().page(|page| {
        open_file(page, "design.psdd", center_points(degrees).as_bytes());
        page.ui().global::<AppModel>().invoke_save_asc();
        page.workers().finish_solves();
        page.settle();
        let file = page.downloads().pop().expect("the .asc is downloaded");
        file.bytes
    })
}

fn enter_cutting_mode(page: &Page) {
    page.press("Alt+C");
    page.workers().finish_solves();
    page.settle();
    let model = page.ui().global::<CuttingModeModel>();
    assert!(model.get_open(), "{}", model.get_error());
}

fn done(page: &Page) -> i32 {
    page.ui().global::<CuttingModeModel>().get_done_count()
}

fn design_id(page: &Page) -> String {
    let app = page.app();
    let design = app.design.as_ref().expect("a design is open");
    design.metadata.id.clone()
}

/// What the first visit leaves: the design's id, the key of its marks by id and by text, and
/// the records with one and with two steps done.
struct Visit {
    id: String,
    by_id: String,
    by_text: String,
    one: String,
    two: String,
}

fn marking_visit(browser: &mut Browser, file: &[u8]) -> Visit {
    browser.page(|page| {
        open_file(page, "stone.asc", file);
        let id = design_id(page);
        let by_id = format!("pleochroma.marks.id-{id}.v1");
        let by_text = format!(
            "pleochroma.marks.sha-{}.v1",
            sha256_hex(design_text(page).as_bytes())
        );
        enter_cutting_mode(page);
        page.type_text("d");
        let one = page.storage().local(&by_id).expect("the mark is stored");
        page.type_text("d");
        let two = page.storage().local(&by_id).expect("the marks are stored");
        assert_eq!(done(page), 2);
        Visit {
            id,
            by_id,
            by_text,
            one,
            two,
        }
    })
}

// Fingerprints of the girdle (`t4`) and the table (`t0`) of the unsized 96-tooth standard
// round brilliant, in the older and the current form.
const GIRDLE_V1: &str = "59a7e13aa625a269";
const GIRDLE_V2: &str = "2:b601663cc8e2c174:1.000000:-";
const TABLE_V1: &str = "2442f7903c115d02";
const TABLE_V2: &str = "2:a354eb12e4eb9915:0.320000:-";

fn round_brilliant() -> String {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let metadata = DesignMetadata {
        id: "f9d36543-b92b-4317-a31d-3f225f7a43c2".to_owned(),
        ..DesignMetadata::default()
    };
    let extras = DesignExtras {
        metadata: Some(&metadata),
        ..DesignExtras::default()
    };
    design_to_string(&design, None, &extras).expect("the design saves")
}

fn marks(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

fn record(entries: &[(&str, &str)]) -> String {
    serde_json::to_string(&StoredMarks::new(marks(entries))).expect("marks encode")
}

fn stored(page: &Page, key: &str) -> BTreeMap<String, String> {
    let json = page.storage().local(key).expect("a record is stored");
    serde_json::from_str::<StoredMarks>(&json)
        .expect("the record reads")
        .marks
}

fn notice(page: &Page) -> String {
    page.ui().global::<CuttingModeModel>().get_notice().into()
}

/// Opens the round brilliant; returns the keys of its marks by id and by text.
fn open_round(page: &Page) -> (String, String) {
    open_file(page, "round.psdd", round_brilliant().as_bytes());
    let by_id = format!("pleochroma.marks.id-{}.v1", design_id(page));
    let text = sha256_hex(design_text(page).as_bytes());
    (by_id, format!("pleochroma.marks.sha-{text}.v1"))
}

/// A write that the older record shadows is neither applied to the stored marks nor
/// reported as saved, and the next open upgrades them. Fails when the refused upgrade is
/// presented as done or the record under the text is written.
#[test]
fn a_shadowed_write_keeps_the_stored_marks_and_is_said() {
    Browser::new().page(|page| {
        let (by_id, by_text) = open_round(page);
        let older = record(&[("t4", GIRDLE_V1)]);
        let fallback = record(&[("t0", TABLE_V1)]);
        page.storage().set_local(&by_id, &older);
        page.storage().set_local(&by_text, &fallback);
        page.storage().refuse_local_writes(true);
        enter_cutting_mode(page);
        let shown = notice(page);
        assert!(shown.contains("Could not update your older marks"), "{shown}");
        page.type_text("d");
        let shown = notice(page);
        assert!(shown.contains("would not store your marks"), "{shown}");
        assert_eq!(page.storage().local(&by_id), Some(older));
        assert_eq!(page.storage().local(&by_text), Some(fallback.clone()));

        page.press("Escape");
        page.storage().refuse_local_writes(false);
        enter_cutting_mode(page);
        assert_eq!(notice(page), "");
        assert_eq!(done(page), 1);
        assert_eq!(stored(page, &by_id), marks(&[("t4", GIRDLE_V2)]));
        assert_eq!(page.storage().local(&by_text), Some(fallback));
    });
}

/// The older record under the text is upgraded into the id's record and never changed;
/// taking the last mark back does not bring it back; unreadable stored text is replaced by
/// the next mark. Fails when an empty set of marks is stored as no record.
#[test]
fn the_older_record_and_unreadable_text_are_handled_on_reopening() {
    Browser::new().page(|page| {
        let (by_id, by_text) = open_round(page);
        let fallback = record(&[("t0", TABLE_V1)]);
        page.storage().set_local(&by_text, &fallback);
        enter_cutting_mode(page);
        assert_eq!((done(page), notice(page)), (1, String::new()));
        assert_eq!(stored(page, &by_id), marks(&[("t0", TABLE_V2)]));
        assert_eq!(page.storage().local(&by_text), Some(fallback.clone()));

        page.press("Escape");
        page.storage().set_local(&by_id, &record(&[("t4", GIRDLE_V2)]));
        enter_cutting_mode(page);
        let model = page.ui().global::<CuttingModeModel>();
        model.invoke_jump_to(0);
        model.invoke_toggle_done();
        page.settle();
        assert_eq!(stored(page, &by_id), marks(&[]));
        page.press("Escape");
        enter_cutting_mode(page);
        assert_eq!(done(page), 0, "the older record stays out");
        assert_eq!(page.storage().local(&by_text), Some(fallback));

        page.press("Escape");
        page.storage().remove_local(&by_text);
        page.storage().set_local(&by_id, "not marks");
        enter_cutting_mode(page);
        assert_eq!((done(page), notice(page)), (0, String::new()));
        page.type_text("d");
        assert_eq!(stored(page, &by_id), marks(&[("t4", GIRDLE_V2)]));
    });
}

/// Marks that another tab stored while Cutting Mode was open are shown, not written over;
/// the mark asked for is made when asked again. Fails when the page stores what it held.
#[test]
fn marks_of_another_tab_are_not_written_over() {
    Browser::new().page(|page| {
        let (by_id, _) = open_round(page);
        enter_cutting_mode(page);
        let newer = record(&[("t0", TABLE_V2)]);
        page.storage().set_local(&by_id, &newer);
        page.type_text("d");
        let shown = notice(page);
        assert!(shown.contains("changed in another tab"), "{shown}");
        assert_eq!(page.storage().local(&by_id), Some(newer));
        assert_eq!(done(page), 1);
        assert_eq!(page.ui().global::<CuttingModeModel>().get_step_index(), 0);

        page.type_text("d");
        assert_eq!(notice(page), "");
        assert_eq!(
            stored(page, &by_id),
            marks(&[("t0", TABLE_V2), ("t4", GIRDLE_V2)])
        );
    });
}

/// Marks that became unreadable while Cutting Mode was open are left alone, every change says
/// that reopening helps, and it does. Fails when the notice asks to try again.
#[test]
fn marks_that_became_unreadable_ask_for_reopening() {
    Browser::new().page(|page| {
        let (by_id, _) = open_round(page);
        enter_cutting_mode(page);
        page.storage().set_local(&by_id, "not marks");
        for _ in 0..2 {
            page.type_text("d");
            let shown = notice(page);
            assert!(shown.contains("Reopen Cutting Mode"), "{shown}");
            assert_eq!(page.storage().local(&by_id).as_deref(), Some("not marks"));
            assert_eq!(done(page), 0);
            assert_eq!(page.ui().global::<CuttingModeModel>().get_step_index(), 0);
        }

        page.press("Escape");
        enter_cutting_mode(page);
        page.type_text("d");
        assert_eq!(notice(page), "");
        assert_eq!(stored(page, &by_id), marks(&[("t4", GIRDLE_V2)]));
    });
}

/// The one drawn Text with this label, wholly visible within its scroll view and the window.
fn shown_cutting_text(view: &WindowView, label: &str) -> Rect {
    let found = view.by_label(label);
    let [element] = found.as_slice() else {
        panic!("expected exactly one Text labelled {label:?}, found {}", found.len());
    };
    assert_eq!(
        element.accessible_role(),
        Some(AccessibleRole::Text),
        "{label:?}"
    );
    let spot = Spot::in_view(view, element);
    let visible = spot.visible_fraction();
    assert!(
        visible >= 0.99,
        "{label:?} is clipped at {:?} ({visible:.2} visible)",
        spot.rect()
    );
    spot.rect()
}

/// The page keeps the tier note and the orientation separate from one another and from the marks.
#[test]
fn the_orientation_note_and_changed_steps_are_drawn_separately() {
    const NOTE: &str = "Check the girdle meet here.";
    const CHANGED: &str = "1 step changed since you marked it";
    Browser::new().page(|page| {
        page.resize(1280, 960);
        let mut design = center_points_design(41.0);
        design.material.name = Some("Sapphire".to_owned());
        design.render_effects.c_axis_override_enabled = true;
        design.render_effects.c_axis_tilt_deg = 60.0;
        design.render_effects.c_axis_azimuth_deg = 30.0;
        assert_eq!(design.tiers[0].name, "G1");
        design.tier_notes.insert(0, NOTE.to_owned());
        let metadata = DesignMetadata {
            id: "f9d36543-b92b-4317-a31d-3f225f7a43c2".to_owned(),
            ..DesignMetadata::default()
        };
        let extras = DesignExtras { metadata: Some(&metadata), ..DesignExtras::default() };
        let file = design_to_string(&design, None, &extras).expect("the design saves");
        open_file(page, "axis.psdd", file.as_bytes());
        {
            let app = page.app();
            let opened = app.design.as_ref().expect("axis.psdd opened");
            assert_eq!(opened.metadata.id, metadata.id);
            assert_eq!(opened.session.design.tier_note(0), Some(NOTE));
        }

        enter_cutting_mode(page);
        let mode = page.ui().global::<CuttingModeModel>();
        page.click_control("Go to step 2, P1");
        assert_eq!(mode.get_tier_name(), "P1");
        assert_eq!(mode.get_notes_text(), "");
        assert_eq!(mode.get_orientation_text(), "");
        assert_eq!(mode.get_changed_text(), "");
        page.type_text("d");
        assert_eq!(done(page), 1);

        page.press("Escape");
        type_pavilion_angle(page, "40");
        page.workers().finish_solves();
        enter_cutting_mode(page);
        page.click_control("Go to step 1, G1");
        assert_eq!(mode.get_tier_name(), "G1");
        assert_eq!(mode.get_notes_text(), NOTE);
        let orientation = mode.get_orientation_text();
        assert!(
            orientation.starts_with("Orient the rough so the crystal axis (c-axis)")
                && orientation.contains("leans 60\u{b0} from the table normal, toward azimuth 30\u{b0}")
                && !orientation.contains(NOTE),
            "{orientation}"
        );
        assert_eq!(mode.get_changed_text(), CHANGED);
        let progress = mode.get_progress_text();
        assert!(!progress.contains(CHANGED));

        // The details are in a scroll view. Bring the last value into view before measuring
        // the drawn facts, and keep the strip's own two lines in the same geometry check.
        page.scroll_into_view(&orientation);
        let view = WindowView::of("AppWindow", page.ui());
        let changed_sentence = format!("{CHANGED}.");
        let labels = [
            progress.as_str(),
            changed_sentence.as_str(),
            "Note",
            NOTE,
            "Orientation",
            orientation.as_str(),
        ];
        let bounds = labels.map(|label| shown_cutting_text(&view, label));
        for (pair, rows) in labels.windows(2).zip(bounds.windows(2)) {
            assert!(
                rows[0].y + rows[0].h <= rows[1].y + 0.5,
                "{pair:?} must have separate rows: {rows:?}"
            );
        }
    });
}

/// Opening the file again finds the mark filed under the design's text, and
/// the record filed under its id wins over that one. Fails when the text record is not read,
/// when the opened file gets no stable id, or when the text record wins.
#[test]
fn marks_from_before_the_id_are_found_by_opening_the_file() {
    let (file, other) = (asc(41.0), asc(43.0));
    let mut browser = Browser::new();
    let visit = marking_visit(&mut browser, &file);
    browser.close_tab();
    browser.page(|page| {
        page.storage().remove_local(&visit.by_id);
        page.storage().set_local(&visit.by_text, &visit.one);
        open_file(page, "stone.asc", &file);
        assert_eq!(design_id(page), visit.id);
        enter_cutting_mode(page);
        assert_eq!(done(page), 1);
        assert_eq!(page.ui().global::<CuttingModeModel>().get_step_index(), 1);
    });
    browser.close_tab();
    browser.page(|page| {
        // Still there after a reload, and a new mark is filed under the id.
        open_file(page, "stone.asc", &file);
        enter_cutting_mode(page);
        assert_eq!(done(page), 1);
        page.type_text("d");
        assert_eq!(done(page), 2);
        assert!(page.storage().local(&visit.by_id).is_some());
        assert_eq!(
            page.storage().local(&visit.by_text),
            Some(visit.one.clone())
        );
        page.press("Escape");

        page.storage().set_local(&visit.by_id, &visit.one);
        page.storage().set_local(&visit.by_text, &visit.two);
        enter_cutting_mode(page);
        assert_eq!(done(page), 1, "the record under the id wins");
        page.press("Escape");

        open_file(page, "other.asc", &other);
        assert_ne!(design_id(page), visit.id);
        enter_cutting_mode(page);
        assert_eq!(done(page), 0);
    });
}
