//! The route table held against the guide catalogue (no window), in both directions.
//! The expected waits come from the catalogue, never from the table.

use super::table::served;
use crate::harness_lessons::waits::{unrouted, unused};
use pleochroma_editor::guide::{EVENTS, Guide, GuideCatalog};

/// A copy of the lesson `id` whose step `from` is titled `to`.
fn retitled(id: &str, from: &str, to: &str) -> Guide {
    let mut guide = GuideCatalog::new()
        .get(id)
        .expect("a lesson of the catalog")
        .clone();
    let step = guide
        .steps
        .iter_mut()
        .find(|step| step.title == from)
        .expect("the lesson has the step");
    to.clone_into(&mut step.title);
    guide
}

#[test]
fn every_step_without_a_recipe_has_exactly_one_route_for_each_wait() {
    let table = served();
    let missing: Vec<String> = unrouted(GuideCatalog::new().all(), EVENTS, &table)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(missing, [] as [String; 0]);

    let renamed = retitled("optimizing-tune-by-hand", "Nudge the pavilion", "Nudge it");
    let mut found: Vec<(String, String, usize)> = unrouted(&[renamed], EVENTS, &table)
        .into_iter()
        .map(|entry| (entry.step, entry.key.to_string(), entry.routes))
        .collect();
    found.sort();
    let entry = |key: &str| ("Nudge it".to_owned(), key.to_owned(), 0);
    assert_eq!(
        found,
        [
            entry("event tune_nudged"),
            entry("goal the pavilion main moved")
        ]
    );
}

#[test]
fn every_route_is_waited_for() {
    let table = served();
    let catalog = GuideCatalog::new();
    assert_eq!(unused(catalog.all(), EVENTS, &table), [] as [String; 0]);

    let mut guides = catalog.all().to_vec();
    let renamed = retitled("viewing-slice", "Keep the facet", "Keep it");
    for guide in &mut guides {
        if guide.id == renamed.id {
            guide.clone_from(&renamed);
        }
    }
    assert_eq!(
        unused(&guides, EVENTS, &table),
        ["goal TierCountAtLeast: the lesson \"viewing-slice\" has no step \"Keep the facet\""]
    );
}
