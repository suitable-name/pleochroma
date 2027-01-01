//! Typed text that waits: the Stone controls stay off the refresh, a light or pose set as a
//! whole ends the typed angles, and every draft kind has one owner.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{source, sources};

use super::body;
use crate::hits;

const OWNERS: &str = "src/gui/editor/callbacks/tier_actions/typed_drafts/owners.rs";

/// What a changed Stone tab control means is decided by the handler of `stone_effects_edited`
/// alone, so only it holds the controls off the editor's refresh.
#[test]
fn one_place_holds_the_stone_controls_off_the_refresh() {
    let mut calls = Vec::new();
    let mut copies = Vec::new();
    for source in pleochroma_cut_test_support::app_source::production_sources() {
        calls.extend(
            hits("LIVE_EDIT_MARK", &source, &["mark_live_edit_pending("])
                .into_iter()
                .filter(|hit| !hit.text.contains("fn mark_live_edit_pending(")),
        );
        copies.extend(hits("RAISE_EDITED", &source, &["raise_edited("]));
    }
    let callers: Vec<&str> = calls.iter().map(|hit| hit.path.as_str()).collect();
    assert_eq!(
        callers,
        ["src/gui/editor/callbacks/tier_actions/viewport_material.rs"]
    );
    pleochroma_rules::assert_breaches_allowed(&copies, &[]);
}

/// Whether `body` ends the typed angles before it locks the render context.
fn drops_before_the_lock(body: &str) -> bool {
    let lock = body.find("RenderContext::lock").unwrap_or(body.len());
    body[..lock].contains("drop_typed(")
}

#[test]
fn a_light_or_pose_set_as_a_whole_ends_the_typed_angles() {
    let reset = source("src/gui/render/camera_lighting/reset.rs");
    for item in [".on_reset_lighting_tab(", ".on_reset_camera("] {
        let found = body(&reset, item).expect("the handler is there");
        assert!(drops_before_the_lock(&found), "{item}");
    }
    for (file, item) in [
        ("src/gui/render/lighting_presets/apply.rs", "fn finish_apply("),
        ("src/gui/render/design_lighting.rs", "fn push_values_to_controls("),
        ("src/gui/render/env_map_callbacks.rs", "fn apply_map("),
    ] {
        let found = body(&source(file), item).expect("the writer is there");
        assert!(found.contains("drop_typed("), "{file}: {item}");
    }
    let mut left = Vec::new();
    for file in sources("ui", "slint") {
        left.extend(hits(
            "TYPED_ANGLE",
            &file,
            &["DegreeEdit", "handover_id", "last_tab"],
        ));
    }
    pleochroma_rules::assert_breaches_allowed(&left, &[]);
}

/// The string literal right after each `needle` of `text`.
fn literals_after(text: &str, needle: &str) -> Vec<String> {
    text.match_indices(needle)
        .filter_map(|(at, _)| {
            let rest = text[at + needle.len()..].trim_start().strip_prefix('"')?;
            rest.split_once('"').map(|(literal, _)| literal.to_owned())
        })
        .collect()
}

/// What is wrong between the draft ids of the UI (kind, whether it has a key) and the rows of the
/// owner table (kind, message when gone).
fn owner_faults(used: &[(String, bool)], owners: &[(String, String)]) -> Vec<String> {
    let mut faults = Vec::new();
    for (kind, keyed) in used {
        match owners.iter().find(|(owner, _)| owner == kind) {
            None => faults.push(format!("{kind}: no owner")),
            Some((_, gone)) if *keyed && gone.is_empty() => {
                faults.push(format!("{kind}: has a key but nothing to say when it is gone"));
            }
            Some(_) => {}
        }
    }
    for (row, (kind, _)) in owners.iter().enumerate() {
        if !used.iter().any(|(user, _)| user == kind) {
            faults.push(format!("{kind}: no field uses it"));
        }
        if owners[..row].iter().any(|(earlier, _)| earlier == kind) {
            faults.push(format!("{kind}: two rows"));
        }
    }
    faults
}

#[test]
fn every_draft_kind_of_the_ui_has_one_owner() {
    let mut used = BTreeSet::new();
    for file in sources("ui", "slint") {
        let text = file.code_and_strings();
        for needle in ["draft_id:", "TypedDrafts.stage("] {
            for literal in literals_after(&text, needle) {
                if !literal.is_empty() {
                    let kind = literal.split(':').next().unwrap_or_default().to_owned();
                    used.insert((kind, literal.ends_with(':')));
                }
            }
        }
    }
    // The index of the Stone tab is typed into a draft and committed by its own callback.
    let mut gone_names = Vec::new();
    for file in sources("ui", "slint") {
        gone_names.extend(hits(
            "RI_DRAFT",
            &file,
            &["EditorModel.ri_override_text", "apply_design_material"],
        ));
    }
    pleochroma_rules::assert_breaches_allowed(&gone_names, &[]);

    let table = source(OWNERS).code_and_strings();
    let kinds = literals_after(&table, "kind:");
    let gone = literals_after(&table, "gone:");
    assert_eq!(kinds.len(), gone.len(), "each row has a kind and a message");
    let owners: Vec<_> = kinds.into_iter().zip(gone).collect();
    let used: Vec<_> = used.into_iter().collect();
    assert_eq!(owner_faults(&used, &owners), Vec::<String>::new());
    assert!(
        owners.iter().any(|(kind, gone)| kind == "tier-angle"
            && gone == "The tier is gone, so the text typed for it was dropped."),
        "{owners:?}"
    );

    let keyed = |kind: &str| (kind.to_owned(), true);
    let plain = |kind: &str| (kind.to_owned(), false);
    let row = |kind: &str, gone: &str| (kind.to_owned(), gone.to_owned());
    let cases = [
        (vec![keyed("alpha")], vec![]),
        (vec![], vec![row("epsilon", "Gone.")]),
        (vec![keyed("gamma")], vec![row("gamma", "Gone."), row("gamma", "Gone.")]),
        (vec![keyed("delta")], vec![row("delta", "")]),
    ];
    for ((used, owners), kind) in cases.into_iter().zip(["alpha", "epsilon", "gamma", "delta"]) {
        let faults = owner_faults(&used, &owners);
        assert_eq!(faults.len(), 1, "{kind}: {faults:?}");
        assert!(faults[0].contains(kind), "{faults:?}");
    }
    assert_eq!(owner_faults(&[plain("width")], &[row("width", "")]), [] as [String; 0]);
    assert_eq!(owner_faults(&[keyed("angle")], &[row("angle", "Gone.")]), [] as [String; 0]);
}
