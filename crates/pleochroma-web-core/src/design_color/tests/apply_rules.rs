//! What Apply changes on a design, the badge, the stone width, the cached list and the color
//! lesson's goals.

use super::*;

#[test]
fn an_untouched_apply_on_a_one_color_stone_with_a_preset_changes_nothing() {
    let mut design = design_of("Diamond");
    design.material.body_color_override = Some(BODY_COLOR_PRESETS[1].absorption_rgb);
    let host = host_material(&design, &[]).expect("Diamond resolves");
    let mut editor = AxisEditor::open(&design.material, Some(host), 7.0, 5.0);
    solve_all(&mut editor);
    assert!(
        editor.applied_to(&design.material).is_none(),
        "a preset on a one-color stone is not a loss; only a touched editor re-solves it"
    );
    assert!(editor.nothing_to_apply().contains("already"));
}

#[test]
fn an_unsolved_editor_says_to_wait_when_apply_changes_nothing() {
    let design = design_of("Sapphire");
    let host = host_material(&design, &[]).expect("Sapphire resolves");
    let editor = AxisEditor::open(&design.material, Some(host), 7.0, 5.0);
    assert!(editor.applied_to(&design.material).is_none());
    assert!(editor.nothing_to_apply().contains("Wait"));
}

#[test]
fn the_badge_says_matching_until_every_row_is_solved() {
    let design = design_of("Tanzanite");
    let host = host_material(&design, &[]).expect("Tanzanite resolves");
    let mut editor = AxisEditor::open(&design.material, Some(host), 7.0, 5.0);
    assert_eq!(editor.preview().badge, MATCHING_BADGE);
    let (row, lch) = editor.pending()[0];
    let solve = solve_lch(lch, editor.path_mm(), &AtomicBool::new(false)).expect("solves");
    assert!(editor.store_solve(row, solve));
    assert!(!editor.is_ready(), "two rows are still open");
    assert_eq!(
        editor.preview().badge,
        MATCHING_BADGE,
        "the badge does not go empty between the answers"
    );
    solve_all(&mut editor);
    let badge = editor.preview().badge;
    assert!(!badge.is_empty() && badge != MATCHING_BADGE, "{badge:?}");
}

#[test]
fn a_custom_color_and_a_saved_variant_store_the_stone_width_not_the_solver_path() {
    let design = design_of("Sapphire");
    let host = host_material(&design, &[]).expect("Sapphire resolves");
    let mut editor = AxisEditor::open(&design.material, Some(host), 6.5, 9.75);
    assert_eq!(editor.stone_width_mm().to_bits(), 6.5_f64.to_bits());
    assert_eq!(editor.path_mm().to_bits(), 9.75_f64.to_bits());
    editor.set_active_lch([40.0, 30.0, 250.0]);
    solve_all(&mut editor);
    let choice = editor.choice().expect("ready");
    assert_eq!(choice.reference_path_mm.to_bits(), 6.5_f32.to_bits());
    let variant = editor
        .variant_to_save("Wide", user_key([9; 16]))
        .expect("saves");
    assert_eq!(variant.reference_path_mm.to_bits(), 6.5_f32.to_bits());
}

#[test]
fn the_stone_width_of_a_design_is_its_girdle_or_seven_millimetres() {
    let mut design = design_of("Sapphire");
    assert_eq!(stone_width_mm(&design).to_bits(), 7.0_f64.to_bits());
    design.girdle_diameter_mm = Some(6.5);
    assert_eq!(stone_width_mm(&design).to_bits(), 6.5_f64.to_bits());
    design.girdle_diameter_mm = Some(0.0);
    assert_eq!(stone_width_mm(&design).to_bits(), 7.0_f64.to_bits());
}

#[test]
fn a_saved_variant_goes_onto_the_design_as_one_edit() {
    let design = design_of("Sapphire");
    let saved = saved_uniaxial("Sapphire");
    let applied = applied_variant(&design.material, &saved).expect("an edit");
    let choice = applied.color_variant_override.as_ref().expect("a variant");
    assert_eq!(choice.key, saved.key);
    assert_eq!(choice.label, saved.label);
    assert!(choice.absorption.is_pleochroic);
    assert!(
        applied_variant(&applied, &saved).is_none(),
        "the design already uses it: no second undo step"
    );
    // The editor that saved it rests on what the design now stores.
    let host = host_material(&design, &[]).expect("Sapphire resolves");
    let mut editor = AxisEditor::open(&design.material, Some(host), 7.0, 5.0);
    solve_all(&mut editor);
    editor.settle();
    assert!(editor.applied_to(&applied).is_none());
    editor.set_active_lch([30.0, 20.0, 40.0]);
    solve_all(&mut editor);
    assert!(editor.applied_to(&applied).is_some());
}

#[test]
fn a_nameless_design_gets_the_plain_list_and_no_variant() {
    let mut design = design_of("Sapphire");
    design.material.name = None;
    assert!(host_material(&design, &[]).is_none());
    let colors = DesignColors::for_design(None, &design, &[], &[]);
    assert!(colors.host.is_none());
    assert_eq!(
        variant_rows(&colors),
        0,
        "no variant on a design with no material"
    );
    assert_eq!(presets(&colors), BODY_COLOR_PRESETS.len());
    let blank = design_of("  ");
    assert!(
        host_material(&blank, &[]).is_none(),
        "a blank name is no name"
    );
}

#[test]
fn the_cached_list_follows_the_legacy_bands_of_the_design() {
    let triple = BODY_COLOR_PRESETS[1].absorption_rgb;
    let mut with_triple = design_of("Sapphire");
    with_triple.material.body_color_override = Some(triple);
    let mut with_bands = with_triple.clone();
    let blue = solve_lch([50.0, 30.0, 265.0], 5.0, &AtomicBool::new(false)).expect("solves");
    with_bands.material.body_color_bands_override = Some(blue.bands);
    let shown = DesignColors::for_design(None, &with_bands, &[], &[]);
    assert!(
        shown
            .items
            .iter()
            .all(|item| !item.label.starts_with("Legacy:")),
        "no Legacy row while the old bands are stored"
    );
    let next = DesignColors::for_design(Some(&shown), &with_triple, &[], &[]);
    assert!(
        next.items
            .iter()
            .any(|item| item.label.starts_with("Legacy:")),
        "the triple alone shows its Legacy row, not the cached list of the banded design"
    );
}

/// The Color Variants lesson's design goals read the open design, so the browser's own color
/// edits (picking the Yellow tile, applying a Custom Color and saving it as a variant) meet
/// them in turn.
#[test]
fn the_color_lesson_goals_follow_the_browsers_own_color_edits() {
    use crate::guide_judge::{UiFacts, goal_is_met};
    use pleochroma_editor::guide::{GuideCatalog, WebLibrary};

    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-color-variants", WebLibrary::Unavailable)
        .expect("the color variants lesson is offered without the library");
    let step_titled = |title: &str| {
        guide
            .steps
            .iter()
            .find(|step| step.title == title)
            .unwrap_or_else(|| panic!("the color variants lesson has no step titled {title:?}"))
    };
    let picked = step_titled("Pick a built-in variant");
    let custom = step_titled("Set the Along color yourself");
    let saved = step_titled("Save it as a variant");
    let facts = UiFacts::default();
    let no_events: [String; 0] = [];
    let mut design = design_of("Sapphire");
    assert!(
        !goal_is_met(picked, Some(&design), &facts, &no_events),
        "a sapphire with its own color has no variant picked"
    );
    assert!(
        !goal_is_met(custom, Some(&design), &facts, &no_events),
        "a sapphire with its own color has no Custom Color"
    );
    assert!(
        !goal_is_met(saved, Some(&design), &facts, &no_events),
        "a sapphire with its own color has no saved variant"
    );

    // The Yellow tile of the COLOR tiles: its tip names both directions of Sapphire.
    let colors = DesignColors::for_design(None, &design, &[], &[]);
    let at = colors
        .items
        .iter()
        .position(|item| item.label == "Yellow")
        .expect("Sapphire lists its Yellow variant");
    let tip = &colors.items[at].tooltip;
    assert!(
        tip.contains("Along the Axis") && tip.contains("Across the Axis"),
        "{tip:?}"
    );
    let index = i32::try_from(at).expect("a small index");
    design.material = colors.material_for_apply(design.material.clone(), index, &design.material);
    assert!(
        goal_is_met(picked, Some(&design), &facts, &no_events),
        "picking the Yellow tile is a picked variant"
    );
    assert!(
        !goal_is_met(custom, Some(&design), &facts, &no_events),
        "a built-in variant is not a Custom Color"
    );
    assert!(!goal_is_met(saved, Some(&design), &facts, &no_events));

    // The Custom editor: move the Along row, solve both rows and apply the color.
    let host = host_material(&design, &[]).expect("Sapphire resolves");
    let mut editor = AxisEditor::open(&design.material, Some(host), 7.0, 5.0);
    editor.set_active_lch([60.0, 35.0, 120.0]);
    solve_all(&mut editor);
    design.material = editor.applied_to(&design.material).expect("an edit");
    assert!(
        goal_is_met(custom, Some(&design), &facts, &no_events),
        "an applied Custom Color meets the Custom step"
    );
    assert!(
        !goal_is_met(saved, Some(&design), &facts, &no_events),
        "a Custom Color is not a saved variant"
    );

    // Save as Variant...: the editor's colors under the typed name, put on the design.
    let variant = editor
        .variant_to_save("Sunset Sapphire", user_key([7; 16]))
        .expect("the solved colors save as a variant");
    design.material = applied_variant(&design.material, &variant).expect("an edit");
    assert!(
        goal_is_met(saved, Some(&design), &facts, &no_events),
        "the saved variant on the design meets the save step"
    );
}

/// The editor's legacy triple is the nearest triple of the solved face-up color: the
/// first direction swatch of a pleochroic material, and `None` until every row is solved.
#[test]
fn the_custom_editors_legacy_triple_matches_its_face_up_color() {
    let design = design_of("Sapphire");
    let host = host_material(&design, &[]).expect("Sapphire resolves");
    let mut editor = AxisEditor::open(&design.material, Some(host), 7.0, 5.0);
    editor.set_active_lch([60.0, 35.0, 120.0]);
    assert_eq!(editor.legacy_triple(), None, "unsolved rows have no triple");
    solve_all(&mut editor);
    let face_up = editor.preview().swatches[0];
    assert_eq!(
        editor.legacy_triple(),
        Some(nearest_legacy_rgb(srgb_to_lab(face_up.map(f64::from))))
    );
}
