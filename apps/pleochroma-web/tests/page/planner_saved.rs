//! What counts as saved, whose design a saved plan's numbers name, and what may still replace
//! the planner once a saved plan has arrived.
//!
//! By callback: opening the planner and importing designs (see `planner_setup`), the plan
//! form's stone limit (setup only), and leaving a lesson.

use pleochroma_cut_core::rough_plan::{
    orientation::{RuleChoice, RuleSetting},
    saved::format::{LoadedPlan, parse_and_validate_plan, serialize_loaded_plan},
};
use pleochroma_editor::guide::viewing_events::ROUGH_SAVED_PLAN_OPENED;
use pleochroma_web::{
    ConfirmModel, GuideModel, RoughPlanStoneGroup,
    harness::{
        Browser, Page,
        database::{Fault, Hold, Value, remove},
    },
};
use pleochroma_web_core::planner_library::library_stamp_id;
use slint::{ComponentHandle, Model};

use crate::planner_setup::{
    block, design, entry, export, finish, import, open_planner, open_saved, planner, press_control,
    press_plan, save_as, type_into,
};

mod heads;
mod names;
mod replacing;

/// The link that unfolds the stone rows of the shown result.
const STONES: &str = "Stones and the Crystal Axis";
/// The button that imports a `.psrd` file.
const IMPORT: &str = "Import...";

/// Plans a 20 mm block with one stone to a layout from the designs of `files`.
fn planned(page: &Page, files: &[(&str, u32, f64)]) {
    for &(file, number, pavilion) in files {
        import(page, file, &design(number, pavilion, false));
    }
    open_planner(page);
    planner(page).set_max_stones(1);
    block(page, "20");
    press_plan(page);
    finish(page);
}

/// [`planned`] for one design on a rough with a known Crystal Axis: the stone rows exist for
/// such a rough only.
fn planned_on_axis(page: &Page) {
    import(page, "a.psdd", &design(1, 41.0, false));
    open_planner(page);
    planner(page).set_max_stones(1);
    block(page, "20");
    planner(page).invoke_axis_make_set();
    finish(page);
    press_plan(page);
    finish(page);
}

fn show_stones(page: &Page) {
    if !page.has("Reason") {
        press_control(page, STONES);
    }
}

/// The saved plan `name` as its export reads.
pub fn payload(page: &Page, name: &str) -> LoadedPlan {
    let loaded = parse_and_validate_plan(&export(page, name)).expect("an exported plan opens");
    planner(page).set_results_tab(0);
    loaded
}

/// Whether Plan asks before the results are replaced; the question is declined.
fn asks_before_replacing(page: &Page) -> bool {
    page.click("Plan");
    let asked = page.ui().global::<ConfirmModel>().get_open();
    if asked {
        page.press("Escape");
        page.settle();
    }
    asked
}

/// A Reason typed into an opened plan is unsaved, so Plan asks first,
/// and Undo makes the results the stored ones again. A flag that only a fresh plan sets asks
/// nothing.
#[test]
fn a_change_to_an_opened_plan_asks_before_the_results_are_replaced() {
    Browser::new().page(|page| {
        planned_on_axis(page);
        let _ = save_as(page, "First");
        open_saved(page, "First");
        finish(page);
        assert!(!planner(page).get_results_unsaved());
        // The readout of the plan's rough arrives after the plan and leaves it on screen.
        assert_eq!(planner(page).get_selected_result(), 0);

        show_stones(page);
        type_into(page, "Reason", "avoids the crack");
        assert!(planner(page).get_results_unsaved());
        assert!(asks_before_replacing(page));

        press_control(page, "Undo");
        page.settle();
        assert!(!planner(page).get_results_unsaved());
    });
}

/// A save that answers after the stone was locked stores the old
/// state only, and the newer state still needs saving; saving it clears the mark. A page that
/// clears the mark by result list and row count reads "saved".
#[test]
fn a_change_made_while_a_save_is_stored_still_needs_saving() {
    Browser::new().page(|page| {
        planned_on_axis(page);
        show_stones(page);
        page.storage().hold(Hold::Commits("rough_plans".to_owned()));
        press_control(page, "Save All");
        type_into(page, "Plan Name", "Old");
        press_control(page, "Lock");
        page.storage().release_all();
        finish(page);
        assert!(planner(page).get_results_unsaved());
        assert!(payload(page, "Old").overrides.stones.is_empty());

        let _ = save_as(page, "New");
        assert!(!planner(page).get_results_unsaved());
        assert!(!payload(page, "New").overrides.stones.is_empty());
    });
}

/// A save of the starred layouts alone leaves the results unsaved;
/// saving all of them does not.
#[test]
fn a_save_of_the_starred_layouts_leaves_the_results_unsaved() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0), ("b.psdd", 2, 43.0)]);
        assert!(planner(page).get_results().row_count() >= 2);
        press_control(page, "Star Layout 1");
        press_control(page, "Save 1 Starred Layout");
        type_into(page, "Plan Name", "Some");
        finish(page);
        assert!(planner(page).get_results_unsaved());

        press_control(page, "Star Layout 1");
        let _ = save_as(page, "All");
        assert!(!planner(page).get_results_unsaved());
    });
}

/// A save that fails after a newer name row was opened leaves what
/// is being typed there. Reopening the row for every failure overwrites it with the old name.
#[test]
fn an_older_failed_save_leaves_the_newer_name_row_alone() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        page.storage().hold(Hold::Commits("rough_plans".to_owned()));
        page.storage().fail_next(
            Fault::Commit("rough_plans".to_owned()),
            "UnknownError: the disk",
        );
        press_control(page, "Save All");
        type_into(page, "Plan Name", "Old");
        press_control(page, "Save All");
        press_control(page, "Plan Name");
        page.press("Ctrl+A");
        page.type_text("Newer");
        page.storage().release_all();
        finish(page);
        assert!(planner(page).get_save_name_open());
        assert_eq!(planner(page).get_save_name(), "Newer");
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message.contains("\"Old\" was not saved"))
        );
        assert!(planner(page).get_results_unsaved());
    });
}

/// The design rows of the first result.
fn rows(page: &Page) -> Vec<RoughPlanStoneGroup> {
    planner(page)
        .get_results()
        .row_data(0)
        .expect("a result")
        .groups
        .iter()
        .collect()
}

fn row(page: &Page, name: &str) -> RoughPlanStoneGroup {
    rows(page)
        .into_iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("a design row is named {name}"))
}

/// A two-stone plan of the local design as another library would have written it: the first
/// stone's design has the number `found` and the local title, the second the number `missing`
/// and a title nothing here has. `missing_first` lists the records the other way round.
pub fn foreign(mut plan: LoadedPlan, found: i64, missing: i64, missing_first: bool) -> LoadedPlan {
    let index = plan
        .layouts
        .iter()
        .position(|layout| layout.stones.len() >= 2)
        .expect("a layout of two stones");
    let mut layout = plan.layouts.swap_remove(index);
    layout.stones[0].entry_id = found;
    for stone in &mut layout.stones[1..] {
        stone.entry_id = missing;
    }
    plan.layouts = vec![layout];
    let mut known = plan.designs[0].clone();
    known.entry_id = found;
    let mut gone = known.clone();
    gone.entry_id = missing;
    "Gone".clone_into(&mut gone.title);
    plan.designs = vec![known, gone];
    if missing_first {
        plan.designs.reverse();
    }
    plan.library_id = Some(plan.library_id.map_or(7, |id| id.wrapping_add(1)));
    for (design, reason) in [(found, "found rule"), (missing, "missing rule")] {
        plan.overrides.set_design(
            design,
            RuleSetting {
                choice: RuleChoice::Ignore,
                reason: reason.to_owned(),
                remembered_weight: None,
            },
        );
    }
    plan
}

/// Imports `plan` as a `.psrd` file, which opens it.
pub fn import_plan(page: &Page, plan: &LoadedPlan) {
    let text = serialize_loaded_plan(plan).expect("the plan writes");
    page.click_control("Saved Plans");
    page.pick_file("foreign.psrd", text.into_bytes());
    press_control(page, IMPORT);
    finish(page);
}

/// The design numbers, titles and shapes a plan records, by number.
fn records(plan: &LoadedPlan) -> Vec<(i64, String, impl PartialEq + std::fmt::Debug)> {
    let mut records: Vec<_> = plan
        .designs
        .iter()
        .map(|design| (design.entry_id, design.title.clone(), design.fingerprint))
        .collect();
    records.sort_by_key(|record| record.0);
    records
}

/// A two-stone plan of the local designs `a` ("Planner test 1") and `b` ("Planner test 2")
/// written by a library that numbers them the other way round, with one rule each.
fn swapped(mut plan: LoadedPlan, a: i64, b: i64) -> LoadedPlan {
    let index = plan
        .layouts
        .iter()
        .position(|layout| layout.stones.len() >= 2)
        .expect("a layout of two stones");
    let mut layout = plan.layouts.swap_remove(index);
    layout.stones[0].entry_id = b;
    for stone in &mut layout.stones[1..] {
        stone.entry_id = a;
    }
    plan.layouts = vec![layout];
    let record = |title: &str| {
        plan.designs
            .iter()
            .find(|design| design.title == title)
            .unwrap_or_else(|| panic!("the plan records {title}"))
            .clone()
    };
    let mut one = record("Planner test 1");
    one.entry_id = b;
    let mut two = record("Planner test 2");
    two.entry_id = a;
    plan.designs = vec![one, two];
    plan.library_id = Some(plan.library_id.map_or(7, |id| id.wrapping_add(1)));
    plan.overrides.designs.clear();
    for (design, reason) in [(b, "rule of one"), (a, "rule of two")] {
        plan.overrides.set_design(
            design,
            RuleSetting {
                choice: RuleChoice::Ignore,
                reason: reason.to_owned(),
                remembered_weight: None,
            },
        );
    }
    plan
}

/// A plan whose numbers for two designs are the other way round
/// than here shows each row with its own design, and a re-save writes the plan's numbers,
/// rules and shapes. A page that renames the layouts to local numbers swaps them back in the
/// file, or applies one design's rule to the other.
#[test]
fn a_swapped_pair_of_design_numbers_keeps_names_rules_and_shapes() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        import(page, "b.psdd", &design(2, 43.0, false));
        open_planner(page);
        planner(page).set_max_stones(2);
        block(page, "40");
        press_plan(page);
        finish(page);
        let _ = save_as(page, "Own");
        let own = payload(page, "Own");

        let a = entry(page, "a.psdd").item.id;
        let b = entry(page, "b.psdd").item.id;
        let plan = swapped(own, a, b);
        import_plan(page, &plan);

        assert_eq!(rows(page).len(), 2);
        for (name, local) in [("Planner test 1", a), ("Planner test 2", b)] {
            let row = row(page, name);
            assert_eq!(row.status, "matched by title", "{name}");
            assert!(row.linkable, "{name}");
            assert_eq!(i64::from(row.entry_id), local, "{name}");
        }

        planner(page).set_results_tab(0);
        let _ = save_as(page, "Again");
        let again = payload(page, "Again");
        let ids: Vec<i64> = again.layouts[0]
            .stones
            .iter()
            .map(|stone| stone.entry_id)
            .collect();
        assert_eq!(ids[0], b);
        assert!(ids[1..].iter().all(|&id| id == a));
        assert_eq!(again.library_id, plan.library_id);
        assert_eq!(again.overrides.designs, plan.overrides.designs);
        assert_eq!(records(&again), records(&plan));
    });
}

/// A plan from another library whose design 3 is found here as entry
/// 7, while its own design 7 is missing, shows two designs with their own names; the missing
/// one has no library actions; and a re-save writes the plan's numbers, rules, shapes and
/// library again. A page that renames the layouts to the local numbers merges the two, shows
/// one as the other and saves both under one number.
#[test]
fn a_found_design_never_takes_the_place_of_a_missing_one() {
    // The last case is the control: a missing design whose number collides with nothing.
    for (missing_first, collides) in [(false, true), (true, true), (false, false)] {
        Browser::new().page(|page| {
            import(page, "a.psdd", &design(1, 41.0, false));
            open_planner(page);
            planner(page).set_max_stones(2);
            block(page, "40");
            press_plan(page);
            finish(page);
            let _ = save_as(page, "Own");
            let own = payload(page, "Own");

            let local = entry(page, "a.psdd").item.id;
            let source = local + 100;
            let missing = if collides { local } else { local + 200 };
            let plan = foreign(own, source, missing, missing_first);
            let name = plan.name.clone();
            import_plan(page, &plan);

            assert_eq!(rows(page).len(), 2, "{name}");
            let found = row(page, "Planner test 1");
            assert_eq!(found.status, "matched by title");
            assert!(found.linkable);
            assert_eq!(i64::from(found.entry_id), local);
            let gone = row(page, "Gone");
            assert_eq!(gone.status, "design deleted");
            assert!(!gone.linkable);
            assert_eq!(gone.entry_id, -1);
            let link = format!("{} × Gone, Show in Library", gone.count);
            assert_ne!(page.control_enabled(&link), Some(true));

            planner(page).set_results_tab(0);
            let _ = save_as(page, "Again");
            let again = payload(page, "Again");
            let ids: Vec<i64> = again.layouts[0]
                .stones
                .iter()
                .map(|stone| stone.entry_id)
                .collect();
            assert_eq!(ids[0], source);
            assert!(ids[1..].iter().all(|&id| id == missing));
            assert_eq!(again.library_id, plan.library_id);
            assert_eq!(again.overrides.designs, plan.overrides.designs);
            assert_eq!(records(&again), records(&plan));
        });
    }
}

/// A plan that records the stamp of the library's entries instead of the library's own number
/// is still read by its design ids. Fails when the own number replaces the stamp for it.
#[test]
fn a_plan_that_records_the_stamp_keeps_its_design_ids() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "Own");
        let mut plan = payload(page, "Own");
        plan.library_id = library_stamp_id(&[entry(page, "a.psdd")]);
        "Stamped".clone_into(&mut plan.name);
        import_plan(page, &plan);

        let row = row(page, "Planner test 1");
        assert_ne!(row.status, "matched by title");
        assert!(row.linkable);
    });
}

/// What happens to the planner while the saved plan is being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meanwhile {
    NewRough,
    TypedReason,
    NewPlan,
}

/// The lesson step whose goal is an opened saved plan; returns its number.
fn opening_step(page: &Page) -> i32 {
    page.enter_lesson_step("library-planner-saved-plans", "Open It Again");
    page.ui().global::<GuideModel>().get_step_index()
}

/// Whether the step `step` heard of an opened plan. A met step moves on by itself after a
/// while and its events are forgotten with it, so the step shown says it too.
fn opening_reported(page: &Page, step: i32) -> bool {
    let guide = page.ui().global::<GuideModel>();
    guide.get_step_done()
        || guide.get_step_index() != step
        || page
            .lesson_events()
            .iter()
            .any(|event| event == ROUGH_SAVED_PLAN_OPENED)
}

/// The plan is read only after the replacement was
/// confirmed, and a planner that changed in between keeps what it has, reports nothing and
/// records no undo step; opening again then asks and works. A page that checks only for a
/// newer open installs the old plan over the emptied, edited or newly planned screen.
#[test]
fn a_saved_plan_arriving_after_a_change_replaces_nothing() {
    for meanwhile in [
        Meanwhile::NewRough,
        Meanwhile::TypedReason,
        Meanwhile::NewPlan,
    ] {
        Browser::new().page(move |page| stale_open(page, meanwhile));
    }
}

fn stale_open(page: &Page, meanwhile: Meanwhile) {
    import(page, "a.psdd", &design(1, 41.0, false));
    open_planner(page);
    planner(page).set_max_stones(1);
    // A width of its own, which a new rough does not have.
    block(page, "23");
    planner(page).invoke_axis_make_set();
    finish(page);
    press_plan(page);
    finish(page);
    let _ = save_as(page, "Kept");
    show_stones(page);
    let design_id = entry(page, "a.psdd").design_id;
    page.storage()
        .hold(Hold::Read(format!("{design_id}/planner")));
    open_saved(page, "Kept");
    planner(page).set_results_tab(0);
    page.settle();
    match meanwhile {
        // The header's button is named by its text alone.
        Meanwhile::NewRough => page.click("New Rough"),
        Meanwhile::TypedReason => type_into(page, "Reason", "typed meanwhile"),
        Meanwhile::NewPlan => {
            press_plan(page);
            assert!(
                page.storage().release_newest_of("side"),
                "the new plan reads its measurements"
            );
            finish(page);
            assert!(!planner(page).get_running());
        }
    }
    page.settle();
    let rough = (planner(page).get_rough_x(), planner(page).get_rough_z());
    let layouts = planner(page).get_results().row_count();

    let step = opening_step(page);
    page.storage().release_all();
    finish(page);
    assert!(!opening_reported(page, step), "{meanwhile:?}");
    page.ui().global::<GuideModel>().invoke_close();
    page.settle();

    assert_eq!(planner(page).get_loaded_banner(), "", "{meanwhile:?}");
    assert_eq!(planner(page).get_results().row_count(), layouts);
    assert_eq!(
        (planner(page).get_rough_x(), planner(page).get_rough_z()),
        rough
    );
    // New Rough retires the open, as a newer open does, and the answer is dropped without a
    // word; a plan or a Reason leaves the open current, which then says why it did nothing.
    if meanwhile == Meanwhile::TypedReason {
        assert!(planner(page).get_error_text().contains("changed"));
    }

    // Undo takes back the change made meanwhile, not an installed plan.
    press_control(page, "Undo");
    page.settle();
    match meanwhile {
        Meanwhile::NewRough => assert_eq!(planner(page).get_rough_x(), "23"),
        Meanwhile::TypedReason => assert_eq!(
            planner(page)
                .get_stone_rows()
                .row_data(0)
                .map(|row| row.reason),
            Some("".into())
        ),
        // A plan is no undo step, and the open that came too late recorded none: Undo takes
        // back the setup's last step, the Crystal Axis.
        Meanwhile::NewPlan => assert!(!planner(page).get_axis_set()),
    }
    press_control(page, "Redo");
    page.settle();
    opens_afresh(page, meanwhile);
}

/// The same open again, after the stale one: it asks when there is something to lose, and
/// installs the plan.
fn opens_afresh(page: &Page, meanwhile: Meanwhile) {
    // The emptied planner has nothing to lose, so only the others ask.
    let unsaved = planner(page).get_results_unsaved();
    assert_eq!(unsaved, meanwhile != Meanwhile::NewRough);
    let step = opening_step(page);
    open_saved(page, "Kept");
    assert_eq!(page.ui().global::<ConfirmModel>().get_open(), unsaved);
    if unsaved {
        page.click("Replace");
    }
    finish(page);
    assert_ne!(planner(page).get_loaded_banner(), "", "{meanwhile:?}");
    assert_eq!(planner(page).get_rough_x(), "23");
    assert!(opening_reported(page, step), "{meanwhile:?}");
}

/// Opens the menu of the saved plan `name` on the Saved Plans tab.
fn plan_menu(page: &Page, name: &str) {
    press_control(page, &format!("Menu of {name}"));
    page.settle();
}

/// Opens the delete question of the saved plan `name`.
fn ask_delete(page: &Page, name: &str) {
    plan_menu(page, name);
    page.click("Delete");
    page.settle();
}

/// The names of the saved plan cards, as the list has them.
fn card_names(page: &Page) -> Vec<String> {
    planner(page)
        .get_saved_plans()
        .iter()
        .map(|row| row.name.to_string())
        .collect()
}

/// The JSON a stored plan record or head holds.
fn record_json(value: &Value) -> serde_json::Value {
    let text = value.as_text().expect("a record is a text");
    serde_json::from_str(text).expect("a record is JSON")
}

/// The names in the text of the stored plan records, sorted.
fn stored_names(page: &Page) -> Vec<String> {
    let mut names: Vec<String> = page
        .storage()
        .records("rough_plans")
        .into_iter()
        .filter_map(|(_, value)| {
            let record = record_json(&value);
            let text = record["payload"].as_str()?;
            parse_and_validate_plan(text).ok().map(|plan| plan.name)
        })
        .collect();
    names.sort();
    names
}

/// Which way the card's plan is opened.
#[derive(Clone, Copy, Debug)]
enum CardWay {
    Export,
    Open,
    DoubleClick,
}

/// An entry of a card's menu and a double-click act on the card's plan, also when a new plan
/// came above it meanwhile. Fails when the card's place is sent.
#[test]
fn the_menu_exports_the_plan_it_was_opened_for() {
    for way in [CardWay::Export, CardWay::Open, CardWay::DoubleClick] {
        Browser::new().page(move |page| {
            planned(page, &[("a.psdd", 1, 41.0)]);
            let _ = save_as(page, "First");
            page.storage().hold(Hold::Commits("rough_plans".to_owned()));
            press_control(page, "Save All");
            type_into(page, "Plan Name", "Second");
            page.click_control("Saved Plans");
            if !matches!(way, CardWay::DoubleClick) {
                plan_menu(page, "First");
            }
            page.storage().release_all();
            finish(page);
            match way {
                CardWay::Export => {
                    page.click("Export");
                    page.settle();
                    let download = page.downloads().pop().expect("a download");
                    let text = String::from_utf8(download.bytes).expect("a text file");
                    let plan = parse_and_validate_plan(&text).expect("a plan");
                    assert_eq!(plan.name, "First");
                }
                CardWay::Open => page.click("Open"),
                CardWay::DoubleClick => page.double_click("First"),
            }
            if !matches!(way, CardWay::Export) {
                finish(page);
                let banner = planner(page).get_loaded_banner();
                assert!(banner.contains("First"), "{way:?}: {banner}");
            }
        });
    }
}

/// Deleting asks once; a plan that is gone is told of and its card goes.
#[test]
fn yes_delete_asks_nothing_more() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "A");
        let _ = save_as(page, "B");
        page.click_control("Saved Plans");
        ask_delete(page, "A");
        press_control(page, "Yes, Delete");
        finish(page);
        assert!(!page.ui().global::<ConfirmModel>().get_open());
        assert_eq!(card_names(page), ["B"]);

        for (key, _) in page.storage().records("rough_plans") {
            remove("rough_plans", &key).expect("the record is removed");
        }
        plan_menu(page, "B");
        page.click("Export");
        finish(page);
        assert_eq!(
            planner(page).get_error_text(),
            "That saved plan is no longer there."
        );
        assert_eq!(card_names(page), [] as [String; 0]);
    });
}

/// A delete question stays with its plan when a new plan is saved, and every way to close a
/// card leaves the shortcuts alive.
#[test]
fn a_delete_question_stays_with_its_plan_when_a_new_one_is_saved() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "Old");
        page.click_control("Saved Plans");
        ask_delete(page, "Old");
        planner(page).set_results_tab(0);
        page.settle();
        let _ = save_as(page, "New");
        page.click_control("Saved Plans");
        assert!(page.has("Delete \"Old\"? This cannot be undone."));
        assert!(!page.has("Delete \"New\"? This cannot be undone."));
        press_control(page, "Yes, Delete");
        finish(page);
        assert_eq!(stored_names(page), ["New"]);
        page.press("Ctrl+S");
        page.settle();
        assert!(planner(page).get_save_name_open());
        page.press("Escape");
        page.settle();

        let shortcut = |row: &str| {
            page.settle();
            planner(page).set_results_tab(0);
            page.settle();
            page.press("Ctrl+O");
            page.settle();
            assert_eq!(planner(page).get_results_tab(), 1, "{row}");
        };
        shortcut("after the delete");
        ask_delete(page, "New");
        press_control(page, "Cancel");
        shortcut("Cancel of the question");
        ask_delete(page, "New");
        page.press("Escape");
        shortcut("Escape on the question");
        for way in ["Escape", "Cancel", "Return"] {
            plan_menu(page, "New");
            page.click("Rename");
            page.settle();
            match way {
                "Cancel" => press_control(page, "Cancel"),
                key => page.press(key),
            }
            shortcut(way);
        }
    });
}

/// The name field keeps its text over a refresh of the list, and a refusal is told at it.
#[test]
fn a_typed_name_survives_a_refresh_and_a_refusal() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "A");
        page.storage().hold(Hold::Commits("rough_plans".to_owned()));
        press_control(page, "Save All");
        type_into(page, "Plan Name", "B");
        page.click_control("Saved Plans");
        plan_menu(page, "A");
        page.click("Rename");
        page.settle();
        page.type_text("Amethyst");
        page.storage().release_all();
        finish(page);
        assert_eq!(page.value_of("New Name of A"), "Amethyst");

        page.press("Ctrl+A");
        page.type_text("   ");
        for _ in 0..2 {
            page.press("Return");
            finish(page);
            assert!(page.has("A saved plan needs a name."));
            assert_eq!(page.value_of("New Name of A"), "   ");
        }
        page.press("Ctrl+A");
        page.type_text("Amethyst");
        page.press("Return");
        finish(page);
        assert!(card_names(page).contains(&"Amethyst".to_owned()));
        assert!(!page.has("New Name of A"));
    });
}

/// The control of the finding above: with nothing changed the plan installs once, as one step
/// that Undo takes back.
#[test]
fn a_saved_plan_of_an_unchanged_planner_opens_as_one_step() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "Kept");
        block(page, "30");
        open_saved(page, "Kept");
        finish(page);
        assert_eq!(planner(page).get_rough_x(), "20");
        assert_ne!(planner(page).get_loaded_banner(), "");
        press_control(page, "Undo");
        page.settle();
        assert_eq!(planner(page).get_rough_x(), "30");
    });
}
