//! Open in Editor while the design is still being read: what may still be opened when it
//! arrives.
//!
//! By callback: opening the planner and importing designs (see `planner_setup`), the plan
//! form's stone limit, the rough's material and Crystal Axis, closing the planner and
//! leaving a lesson (all setup only).

use pleochroma::geometry::stone_metrics::measure_solid;
use pleochroma_cut_core::rough_plan::saved::format::parse_and_validate_plan;
use pleochroma_editor::guide::viewing_events::ROUGH_STONE_OPENED;
use pleochroma_web::{
    ConfirmModel, GuideModel,
    harness::{
        Browser, Page,
        database::{Hold, Key, Value, remove, seed},
    },
};
use slint::{ComponentHandle, Model};

use crate::planner_setup::{
    block, design, entry, entry_record, export, finish, import, measure, open_planner, open_saved,
    planner, press_control, press_plan, save_as, type_into,
};

/// The button of a result card.
pub const OPEN: &str = "Open in Editor";

/// Plans a 20 mm block with one stone to a layout from one design.
pub fn planned(page: &Page) {
    import(page, "a.psdd", &design(1, 41.0, false));
    open_planner(page);
    planner(page).set_max_stones(1);
    block(page, "20");
    press_plan(page);
    finish(page);
}

/// Holds the reads of the design of `a.psdd`.
fn hold_design(page: &Page) {
    let design_id = entry(page, "a.psdd").design_id;
    page.storage().hold(Hold::Read(design_id));
}

/// How many planned stones the editor said it opened.
pub fn opened(page: &Page) -> usize {
    page.toasts()
        .iter()
        .filter(|toast| toast.message.contains("as stone"))
        .count()
}

pub fn refused(page: &Page) -> bool {
    page.toasts()
        .iter()
        .any(|toast| toast.kind == "error" && toast.message.contains("nothing was opened"))
}

/// The girdle width of the open design.
pub fn width(page: &Page) -> Option<f64> {
    let app = page.app();
    app.design.as_ref()?.session.design.girdle_diameter_mm
}

/// The stone is changed while its design is read, and nothing is
/// opened. A page that applies what it picked before the read opens the old stone.
#[test]
fn a_stone_changed_while_its_design_is_read_is_not_opened() {
    Browser::new().page(|page| {
        // Stone rows exist for a rough with a known Crystal Axis only.
        planned_with_axis(page);
        press_control(page, "Stones and the Crystal Axis");
        hold_design(page);
        press_control(page, OPEN);
        type_into(page, "Reason", "changed meanwhile");
        page.storage().release_all();
        finish(page);

        assert!(refused(page), "{:?}", page.toasts());
        assert_eq!(opened(page), 0);
        assert!(planner(page).get_open());
        assert_eq!(width(page), None);
    });
}

/// The store holds another revision of the design than the one the
/// open was asked for, and it is not opened. A page that opens whatever the read returns does.
#[test]
fn another_revision_arriving_from_the_store_is_not_opened() {
    Browser::new().page(|page| {
        // Another pavilion than [`planned`] imports: the same file again is no new revision.
        import(page, "a.psdd", &design(1, 40.0, false));
        let old = entry_record(page, "a.psdd");
        page.wait_ms(1_000);
        planned(page);
        let current = entry_record(page, "a.psdd");
        assert_ne!(old.1, current.1);

        hold_design(page);
        press_control(page, OPEN);
        seed("entries", &old.0, old.1.clone()).expect("seeded");
        page.storage().release_all();
        finish(page);

        assert_eq!(opened(page), 0);
        assert!(planner(page).get_open());
    });
}

/// Of two opens the newer one is the open, so the stone arrives once
/// and one Undo takes its piece and width back. A page that runs every request opens twice.
#[test]
fn a_second_open_retires_the_first() {
    Browser::new().page(|page| {
        planned(page);
        hold_design(page);
        press_control(page, OPEN);
        press_control(page, OPEN);
        page.storage().release_all();
        finish(page);

        assert_eq!(opened(page), 1, "{:?}", page.toasts());
        assert!(!refused(page));
        assert!(width(page).is_some());
        page.press("Ctrl+Z");
        finish(page);
        assert_eq!(width(page), None);
    });
}

/// Enters the lesson step whose goal is an opened stone; returns its number.
fn opening_step(page: &Page) -> i32 {
    page.enter_lesson_step(
        "library-planner-open-in-editor",
        "Open a Stone in the Editor",
    );
    page.ui().global::<GuideModel>().get_step_index()
}

/// Whether the step `step` heard of an opened stone. A met step moves on by itself after a
/// while and its events are forgotten with it, so the step shown says it too.
fn opening_reported(page: &Page, step: i32) -> bool {
    let guide = page.ui().global::<GuideModel>();
    guide.get_step_done()
        || guide.get_step_index() != step
        || page
            .lesson_events()
            .iter()
            .any(|event| event == ROUGH_STONE_OPENED)
}

fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

/// Another saved plan is opened while the design is read, and
/// nothing is opened. A page that applies what it picked before the read opens a stone of
/// the plan that is gone from the screen.
#[test]
fn a_saved_plan_opened_while_the_design_is_read_opens_nothing() {
    Browser::new().page(|page| {
        planned(page);
        let _ = save_as(page, "Kept");
        hold_design(page);
        press_control(page, OPEN);
        open_saved(page, "Kept");
        finish(page);
        assert_ne!(planner(page).get_loaded_banner(), "");
        page.storage().release_all();
        finish(page);

        assert!(refused(page), "{:?}", page.toasts());
        assert_eq!(opened(page), 0);
        assert!(planner(page).get_open());
        assert_eq!(width(page), None);
    });
}

/// The design is deleted while it is read, as another tab does,
/// and the message says so. A page that opens what it read before the deletion, or that
/// only says something changed, fails.
#[test]
fn a_design_deleted_while_it_is_read_says_so() {
    Browser::new().page(|page| {
        planned(page);
        let (key, _) = entry_record(page, "a.psdd");
        hold_design(page);
        press_control(page, OPEN);
        remove("entries", &key).expect("removed");
        page.storage().release_all();
        finish(page);

        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message.contains("no longer in the library")),
            "{:?}",
            page.toasts()
        );
        assert_eq!(opened(page), 0);
        assert!(planner(page).get_open());
        assert_eq!(width(page), None);
    });
}

/// A design that cannot be opened leaves the open design, its Undo
/// and the planner as they were, and reports no opened stone.
///
/// The refusal here is an unreadable design file. A file that loads cannot make the planned
/// edit be refused (loading repairs tier identities and drops broken relations); that case
/// is pinned on `staged_edit` in the editor crate.
#[test]
fn a_refused_open_leaves_the_open_design_and_the_planner() {
    Browser::new().page(|page| {
        planned(page);
        press_control(page, OPEN);
        finish(page);
        assert_eq!(opened(page), 1, "{:?}", page.toasts());
        let (before, steps) = (width(page), undo_steps(page));
        assert!(before.is_some());

        open_planner(page);
        let attachment = Value::Record(vec![
            ("name".to_owned(), Value::Text("a.psdd".to_owned())),
            ("url".to_owned(), Value::Text(String::new())),
            ("content".to_owned(), Value::Bytes(b"not a design".to_vec())),
        ]);
        let unreadable = Value::Record(vec![(
            "attachments".to_owned(),
            Value::List(vec![attachment]),
        )]);
        let design_id = entry(page, "a.psdd").design_id;
        seed("files", &Key::Text(design_id), unreadable).expect("seeded");
        let step = opening_step(page);
        press_control(page, OPEN);
        finish(page);
        if page.has("Discard") {
            page.click("Discard");
            finish(page);
        }

        assert!(
            page.toasts().iter().any(|toast| toast.kind == "error"),
            "{:?}",
            page.toasts()
        );
        assert_eq!(opened(page), 1);
        assert!(!opening_reported(page, step));
        assert!(planner(page).get_open());
        assert_eq!((width(page), undo_steps(page)), (before, steps));

        page.ui().global::<GuideModel>().invoke_close();
        planner(page).invoke_close_planner();
        page.settle();
        page.press("Ctrl+Z");
        finish(page);
        assert_eq!(width(page), None);
    });
}

/// Plans one stone in a 20 mm sapphire block whose crystal axis is tilted 30 degrees from Y
/// toward X.
pub fn planned_with_axis(page: &Page) {
    import(page, "a.psdd", &design(1, 41.0, false));
    open_planner(page);
    let model = planner(page);
    let sapphire = model
        .get_materials()
        .iter()
        .position(|material| material == "Sapphire")
        .expect("the planner offers Sapphire");
    model.set_material_index(i32::try_from(sapphire).expect("a short list"));
    model.invoke_base_field_committed();
    finish(page);
    model.set_max_stones(1);
    block(page, "20");
    model.invoke_axis_make_set();
    model.invoke_axis_edit(0, "30".into());
    model.invoke_axis_edit(1, "0".into());
    finish(page);
    press_plan(page);
    finish(page);
}

/// The stone arrives as its piece of rough, at its width and with
/// its crystal axis, in one undo step, and is reported. A page that applies them one by one
/// leaves some behind after one Undo.
#[test]
fn a_stone_of_a_rough_with_a_known_axis_arrives_whole_in_one_step() {
    Browser::new().page(|page| {
        planned_with_axis(page);
        let _ = save_as(page, "Kept");
        let text = export(page, "Kept");
        planner(page).set_results_tab(0);
        page.settle();
        let stone = parse_and_validate_plan(&text)
            .expect("an exported plan opens")
            .layouts[0]
            .stones[0];
        let design_id = entry(page, "a.psdd").design_id;
        let extents = measure(page, &design_id)
            .and_then(|record| record.measure.stored.extents)
            .expect("the design is measured");
        let width_mm = extents.width_caliper.min(extents.length_caliper) * stone.pose.mm_per_unit;
        let piece_mm3: f64 = stone.piece_size_mm.iter().product();
        // The angle between the rough's axis and the stone's table normal (`axes[1]`).
        let axis = [0.5, 3.0_f64.sqrt() / 2.0, 0.0];
        let along: f64 = stone.pose.axes[1]
            .iter()
            .zip(axis)
            .map(|(a, b)| a * b)
            .sum();
        let tilt = along.abs().min(1.0).acos().to_degrees();
        assert!(tilt > 1.0, "the axis is tilted to the table: {tilt}");

        let step = opening_step(page);
        press_control(page, OPEN);
        finish(page);
        assert_eq!(opened(page), 1, "{:?}", page.toasts());
        assert!(opening_reported(page, step));
        {
            let app = page.app();
            let design = &app
                .design
                .as_ref()
                .expect("a design is open")
                .session
                .design;
            let girdle = design.girdle_diameter_mm.expect("a width");
            assert!((girdle - width_mm).abs() < 1e-6 * width_mm);
            let piece = measure_solid(&design.preform.planes()).expect("a closed piece");
            let volume = piece.volume * stone.pose.mm_per_unit.powi(3);
            assert!(
                (volume - piece_mm3).abs() < 1e-5 * piece_mm3,
                "{volume} {piece_mm3}"
            );
            let effects = design.render_effects;
            assert!(effects.c_axis_override_enabled);
            assert!(
                (effects.c_axis_tilt_deg - tilt).abs() < 1e-4,
                "{} {tilt}",
                effects.c_axis_tilt_deg
            );
        }

        page.ui().global::<GuideModel>().invoke_close();
        page.settle();
        page.press("Ctrl+Z");
        finish(page);
        let app = page.app();
        let design = &app
            .design
            .as_ref()
            .expect("a design is open")
            .session
            .design;
        assert_eq!(design.girdle_diameter_mm, None);
        assert!(!design.render_effects.c_axis_override_enabled);
        assert!(!design.preform.is_plane_set());
    });
}

/// A design changed since its plan was saved opens as the new
/// design, at the width the plan recorded.
#[test]
fn a_changed_design_of_a_saved_plan_opens_at_the_recorded_width() {
    Browser::new().page(|page| {
        planned(page);
        let _ = save_as(page, "Kept");
        page.wait_ms(1_000);
        import(page, "a.psdd", &design(1, 44.0, false));
        press_plan(page);
        finish(page);
        open_saved(page, "Kept");
        // The layouts of the plan just made are unsaved, so the open asks first.
        if page.ui().global::<ConfirmModel>().get_open() {
            page.click("Replace");
        }
        finish(page);

        let before = format!(
            "banner {:?}, asks {}, result {}, button {:?}",
            planner(page).get_loaded_banner(),
            page.ui().global::<ConfirmModel>().get_open(),
            planner(page).get_selected_result(),
            page.control_enabled(OPEN)
        );
        press_control(page, OPEN);
        finish(page);
        assert_eq!(
            opened(page),
            1,
            "{before}; asks {}, {:?}",
            page.ui().global::<ConfirmModel>().get_open(),
            page.toasts()
        );
        let app = page.app();
        let design = &app
            .design
            .as_ref()
            .expect("a design is open")
            .session
            .design;
        assert!((design.tiers[1].angle_deg.abs() - 44.0).abs() < 1e-9);
        assert!(design.girdle_diameter_mm.is_some_and(|width| width > 0.0));
    });
}
