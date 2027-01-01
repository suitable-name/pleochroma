//! Walks of the lessons in `viewing/library.rs`.

use super::{Sim, act, event, guide_named, read, viewing_events as events, walk};
use crate::guide::{Group, static_guides};

#[test]
fn import_writes_a_file_then_imports_it() {
    walk(
        "library-import",
        vec![
            event(events::ASC_EXPORTED),
            event(events::LIBRARY_IMPORTED),
            read(),
        ],
    );
}

#[test]
fn the_import_step_unlocks_the_import_button() {
    let guide = guide_named("library-import");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Import it")
        .expect("the import step");
    assert!(
        step.allow.contains(&Group::FileOps),
        "the Import button is gated by GuideModel.allows_file_ops(): {:?}",
        step.allow
    );
}

#[test]
fn search_types_clears_and_selects() {
    walk(
        "library-search",
        vec![
            read(),
            event(events::LIBRARY_SEARCHED),
            event(events::LIBRARY_SEARCH_CLEARED),
            event(events::LIBRARY_DESIGN_SELECTED),
            read(),
        ],
    );
}

#[test]
fn filters_change_a_drop_down_a_range_the_sort_and_reset() {
    walk(
        "library-filters",
        vec![
            event(events::LIBRARY_SHAPE_OR_GEAR_CHOSEN),
            event(events::LIBRARY_RANGE_SET),
            event(events::LIBRARY_SORTED),
            act(|sim| sim.set_fact(|f| f.library_narrowed = Some(false))),
        ],
    );
}

/// Dragging a range slider reports `LIBRARY_FILTERED` while it moves; only letting go sets the
/// range, and only the Sort drop-down sorts the list.
#[test]
fn a_range_tick_does_not_sort_the_list() {
    let guide = guide_named("library-filters");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::LIBRARY_FILTERED);
    assert!(
        !sim.met(&guide.steps[1].goal),
        "a tag or chip change is not a range slider"
    );
    sim.fire(events::LIBRARY_RANGE_SET);
    assert!(
        sim.met(&guide.steps[1].goal),
        "letting go of a range handle sets the range"
    );
    assert!(
        !sim.met(&guide.steps[2].goal),
        "a range change does not sort the list"
    );
    sim.fire(events::LIBRARY_SORTED);
    assert!(
        sim.met(&guide.steps[2].goal),
        "choosing an order sorts the list"
    );
}

/// "Clear it" asks for an empty search box: typing one more letter reports a search, not a
/// cleared one. And a cleared box is not "a search typed".
#[test]
fn clearing_the_search_is_not_typing_in_it() {
    let guide = guide_named("library-search");
    let (typed, cleared) = (&guide.steps[1], &guide.steps[2]);
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::LIBRARY_SEARCHED);
    assert!(sim.met(&typed.goal));
    assert!(
        !sim.met(&cleared.goal),
        "one more letter must not clear the search"
    );
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::LIBRARY_SEARCH_CLEARED);
    assert!(sim.met(&cleared.goal));
    assert!(
        !sim.met(&typed.goal),
        "an emptied box is not a search typed"
    );
}

/// "Put everything back" waits for the state "nothing narrows the list": a filter change or a
/// sort leaves it unmet, and the state itself completes it. The step names the tag chip, which
/// Reset Filters does not clear.
#[test]
fn the_reset_step_waits_for_a_list_nothing_narrows() {
    let guide = guide_named("library-filters");
    let reset = guide.steps.last().expect("a last step");
    assert_eq!(reset.title, "Put everything back");
    assert_eq!(reset.waiting, "Nothing narrows the list");
    assert!(
        reset
            .actions
            .iter()
            .any(|action| action.contains("take off a tag chip")),
        "the step names the tag chip Reset Filters does not clear: {:?}",
        reset.actions
    );
    let mut sim = Sim::start(&guide.starting_state);
    sim.set_fact(|f| f.library_narrowed = Some(true));
    assert!(!sim.met(&reset.goal), "a narrowed list is not put back");
    for name in [
        events::LIBRARY_FILTERED,
        events::LIBRARY_SHAPE_OR_GEAR_CHOSEN,
        events::LIBRARY_RANGE_SET,
        events::LIBRARY_SORTED,
        events::LIBRARY_SEARCHED,
        events::LIBRARY_SEARCH_CLEARED,
        events::LIBRARY_DESIGN_SELECTED,
        events::LIBRARY_IMPORTED,
    ] {
        sim.fire(name);
        assert!(
            !sim.met(&reset.goal),
            "the library event {name} must not finish the reset step while the list is narrowed"
        );
    }
    sim.set_fact(|f| f.library_narrowed = Some(false));
    assert!(
        sim.met(&reset.goal),
        "the unnarrowed list completes the step"
    );
}

/// A learner who already chose All Shapes earlier enters the last step with a list nothing
/// narrows, so the step is met at once.
#[test]
fn the_reset_step_is_met_on_entry_when_nothing_narrows() {
    let guide = guide_named("library-filters");
    let reset = guide.steps.last().expect("a last step");
    let mut sim = Sim::start(&guide.starting_state);
    sim.set_fact(|f| f.library_narrowed = Some(false));
    assert!(
        sim.met(&reset.goal),
        "nothing narrows the list, so the step is already done"
    );
    assert!(
        !sim.met(&guide.steps[0].goal),
        "the first step still waits for a filter change"
    );
}

#[test]
fn a_click_opens_a_design_then_the_lesson_reads_on() {
    walk(
        "library-load-design",
        vec![event(events::DESIGN_REPLACED), read(), read()],
    );
}

#[test]
fn the_rough_planner_opens_and_plans() {
    walk(
        "library-rough-planner",
        vec![
            event(events::ROUGH_PLANNER_OPENED),
            read(),
            event(events::ROUGH_PLAN_FINISHED),
            read(),
        ],
    );
}

#[test]
fn selecting_a_design_is_not_opening_it() {
    let guide = guide_named("library-load-design");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::LIBRARY_DESIGN_SELECTED);
    assert!(
        !sim.met(&guide.steps[0].goal),
        "the open step waits for the design to replace the open one"
    );
}

/// The click itself must open the design, so the step may not lock file actions (the guide would
/// then leave the click to itself and nothing would open). The lesson is three steps: opening,
/// where the opened design comes from, and what opening does not do.
#[test]
fn the_load_lesson_lets_the_click_open_the_design() {
    let guide = guide_named("library-load-design");
    let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Open a design",
            "Where the design comes from",
            "What loading does not do"
        ]
    );
    assert!(
        guide.steps[0].allow.contains(&Group::FileOps),
        "a click on a Catalog card opens its design only while file actions are allowed"
    );
}

#[test]
fn opening_the_planner_is_not_planning() {
    let guide = guide_named("library-rough-planner");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::ROUGH_PLANNER_OPENED);
    assert!(
        !sim.met(&guide.steps[2].goal),
        "the plan step waits for a finished plan"
    );
}

#[test]
fn the_library_lessons_start_from_the_open_design_except_import() {
    for id in [
        "library-search",
        "library-filters",
        "library-load-design",
        "library-rough-planner",
    ] {
        let guide = guide_named(id);
        assert!(
            matches!(
                guide.starting_state,
                crate::guide::StartingState::CurrentDesign
            ),
            "{id} works with whatever is open"
        );
    }
}

/// Every text a learner reads in lesson `id`, one line per field.
fn words(id: &str) -> String {
    let guide = guide_named(id);
    let mut lines = vec![guide.title.clone(), guide.summary.clone()];
    for step in &guide.steps {
        lines.push(step.title.clone());
        lines.push(step.intro.clone());
        lines.extend(step.actions.iter().cloned());
        lines.push(step.check.clone());
        lines.push(step.why.clone());
        lines.push(step.waiting.clone());
    }
    lines.join("\n")
}

/// The library header shows how many designs are listed of how many match; the reset step names
/// only what proves nothing narrows the list.
#[test]
fn the_library_header_is_explained_as_shown_of_matching() {
    let guide = guide_named("library-search");
    let header = &guide.steps[0].actions[0];
    assert!(
        header.contains("listed, of the M that match"),
        "the library header step explains its two numbers: {header:?}"
    );
    for id in [
        "library-import",
        "library-search",
        "library-filters",
        "library-load-design",
        "library-rough-planner",
    ] {
        let text = words(id);
        assert!(
            !text.contains("Library (M of M)"),
            "{id} still claims the header proves nothing narrows the list"
        );
    }
}

/// The planner lesson names the four step cards, the visible labels and the cut buttons, not the
/// old section names or the labels the fields only carry for a screen reader.
#[test]
fn the_planner_lesson_names_the_cards_the_planner_shows() {
    let text = words("library-rough-planner");
    for named in ["3D Scan", "Plan Settings", "No limit"] {
        assert!(text.contains(named), "the planner lesson lacks {named:?}");
    }
    for gone in [
        "Mesh (OBJ)",
        "Up To",
        "Current Filter",
        "ROUGH section",
        "PLAN section",
    ] {
        assert!(
            !text.contains(gone),
            "the planner lesson still says {gone:?}"
        );
    }
}

/// Another lesson named in a lesson's text is named by the tutorial's title, so the learner can
/// find it in the list.
#[test]
fn lessons_name_other_lessons_by_their_titles() {
    let titles: Vec<String> = static_guides()
        .into_iter()
        .map(|guide| guide.title)
        .collect();
    let mut checked = 0;
    for id in [
        "library-import",
        "library-search",
        "library-filters",
        "library-load-design",
        "library-rough-planner",
    ] {
        let text = words(id);
        for (at, _) in text.match_indices("tutorial") {
            let before = text[..at].trim_end();
            if before.ends_with(" a") {
                // "a tutorial" is a general mention, not the name of a lesson.
                continue;
            }
            assert!(
                before.ends_with("the"),
                "{id} names a lesson as {before:?} tutorial instead of the tutorial and its title"
            );
            let after = text[at + "tutorial".len()..].trim_start();
            let names_a_title = titles.iter().any(|title| {
                after
                    .strip_prefix(title.as_str())
                    .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
            });
            assert!(
                names_a_title,
                "{id} says {after:?}, which starts with no lesson title"
            );
            checked += 1;
        }
    }
    assert!(
        checked >= 3,
        "found only {checked} lessons named by another lesson"
    );
}
