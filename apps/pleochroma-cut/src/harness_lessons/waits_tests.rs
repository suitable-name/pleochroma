//! Unit tests of [`super::waits`], on small tables.

use super::waits::{Key, Served, Serves, Unrouted, unrouted, unused};
use pleochroma_editor::guide::{
    EVENTS, Goal, Guide, GuideCategory, GuideStep, Perform, StartingState,
};

/// A lesson `id` with `steps`.
fn lesson(id: &str, steps: Vec<GuideStep>) -> Guide {
    Guide::new(id, id, "A lesson.", GuideCategory::App).with_steps(steps)
}

/// A step `title` without a recipe that waits for `goal`.
fn waits(title: &str, goal: Goal) -> GuideStep {
    GuideStep::new(title, "Do it.").goal(goal, "done")
}

/// A catalogue of one lesson with one step that waits for `goal` and has no recipe.
fn one_step(goal: Goal) -> Guide {
    Guide::new("route-check", "Route check", "A step.", GuideCategory::App)
        .starting(StartingState::CurrentDesign)
        .step(waits("Step", goal))
}

fn material() -> Goal {
    Goal::Material("Quartz".to_owned())
}

fn event(name: &str) -> Goal {
    Goal::Event(name.to_owned())
}

const fn route(key: Key, serves: Serves) -> Served {
    Served { key, serves }
}

#[test]
fn a_route_for_one_lesson_does_not_answer_another() {
    let table = [
        route(Key::Goal("Material"), Serves::Only(&[("shift", "Retarget")])),
        route(Key::Goal("Material"), Serves::Only(&[("optimize", "Search")])),
        route(Key::Event("trial_kept"), Serves::Every),
    ];
    let judged = |id: &str, step: GuideStep| unrouted(&[lesson(id, vec![step])], EVENTS, &table);
    let none = [] as [Unrouted; 0];
    assert_eq!(judged("shift", waits("Retarget", material())), none);
    assert_eq!(judged("optimize", waits("Search", material())), none);
    let both = Goal::All(vec![material(), event("trial_kept")]);
    assert_eq!(
        judged("new-lesson", waits("Retarget", both)),
        [Unrouted {
            lesson: "new-lesson".to_owned(),
            step: "Retarget".to_owned(),
            key: Key::Goal("Material"),
            routes: 0,
        }]
    );
    let renamed = judged("shift", waits("Retarget to quartz", material()));
    assert_eq!(renamed.len(), 1);
    assert_eq!(renamed[0].step, "Retarget to quartz");
    assert_eq!(renamed[0].routes, 0);
    assert_eq!(judged("any", waits("Keep", event("trial_kept"))), none);
    let twice = [table[0], table[0]];
    let doubled = unrouted(
        &[lesson("shift", vec![waits("Retarget", material())])],
        EVENTS,
        &twice,
    );
    assert_eq!(doubled.len(), 1);
    assert_eq!(doubled[0].routes, 2);
    let steps = vec![
        waits("Retarget", material()).perform(Perform::command("edit.undo")),
        GuideStep::new("Read", "Read it."),
    ];
    assert_eq!(
        unrouted(&[lesson("new-lesson", steps)], EVENTS, &table),
        none
    );
}

#[test]
fn a_wait_without_a_route_is_named() {
    let table = [route(Key::Event("sheet_exported"), Serves::Every)];
    let keys = |goal: Goal| -> Vec<Key> {
        unrouted(&[one_step(goal)], EVENTS, &table)
            .into_iter()
            .map(|entry| entry.key)
            .collect()
    };
    assert_eq!(keys(event("sheet_exported")), [] as [Key; 0]);
    assert_eq!(keys(event("no_such_event")), [Key::Goal("Event")]);
    assert_eq!(
        keys(Goal::GearIndexOffset(1.0)),
        [Key::Goal("GearIndexOffset")]
    );
    let either = Goal::Any(vec![event("sheet_exported"), Goal::GearIndexOffset(1.0)]);
    assert_eq!(keys(either), [Key::Goal("GearIndexOffset")]);
    let entry = Unrouted {
        lesson: "solving-trials".to_owned(),
        step: "Make a trial the Baseline".to_owned(),
        key: Key::Event("snapshot_taken"),
        routes: 0,
    };
    assert_eq!(
        entry.to_string(),
        "solving-trials, \"Make a trial the Baseline\": event snapshot_taken has 0 routes"
    );
}

#[test]
fn a_route_nobody_waits_for_is_named() {
    let guide = lesson(
        "slice",
        vec![
            waits("Draw", event("slice_drawn")),
            waits("Keep", Goal::TierCountAtLeast(5)),
            waits("Undo", event("slice_flipped")).perform(Perform::command("edit.undo")),
            GuideStep::new("Read", "Read it."),
        ],
    );
    let guides = [guide];
    let count = Key::Goal("TierCountAtLeast");
    let none: &[&str] = &[];
    for (key, serves, wanted) in [
        (Key::Event("slice_drawn"), Serves::Every, none),
        (
            Key::Event("slice_flipped"),
            Serves::Every,
            &["event slice_flipped: no step without a recipe waits for it"],
        ),
        (count, Serves::Only(&[("slice", "Keep")]), none),
        (
            count,
            Serves::Only(&[("slice", "Keep the facet")]),
            &["goal TierCountAtLeast: the lesson \"slice\" has no step \"Keep the facet\""],
        ),
        (
            count,
            Serves::Only(&[("cut", "Keep")]),
            &["goal TierCountAtLeast: the lesson \"cut\" has no step \"Keep\""],
        ),
        (
            Key::Event("slice_flipped"),
            Serves::Only(&[("slice", "Undo")]),
            &["event slice_flipped: slice, \"Undo\" has a recipe"],
        ),
        (
            count,
            Serves::Only(&[("slice", "Keep"), ("slice", "Draw"), ("slice", "Read")]),
            &[
                "goal TierCountAtLeast: slice, \"Draw\" does not wait for it",
                "goal TierCountAtLeast: slice, \"Read\" does not wait for it",
            ],
        ),
    ] {
        let found = unused(&guides, EVENTS, &[route(key, serves)]);
        assert_eq!(found, wanted, "{key}: {serves:?}");
    }
}
