//! Tests of the Stone tab's Play-of-Color / Schiller card rules.

use super::{
    COLOR_RANGE_NM, COLOR_RANGE_STEP_NM, COVERAGE_RANGE, OWN_STRUCTURE_TEXT, PATTERN_LABELS,
    PURITY_RANGE, SIZE_RANGE, StructureControls, card_shown, controls_for, default_controls_for,
    effects_from_controls, has_own_structure, pattern_from_index, pattern_index, ray_traced_note,
    reseed, structure_edited, title_for,
};
use pleochroma::optics::{
    inclusions::bragg::{DEFAULT_SEED, StructureKind, StructurePattern, StructureSpec},
    materials::GemMaterial,
};
use pleochroma_cut_core::{StoneRenderEffects, StructureEffects};

fn opal() -> StructureEffects {
    StructureEffects::from_spec(&StructureSpec::default_for("Precious Opal (White)").expect("spec"))
}

#[test]
fn an_off_structure_is_none_and_the_default_controls_are_off() {
    assert!(!StructureControls::default().on);
    assert_eq!(controls_for(None), StructureControls::default());
    assert_eq!(
        effects_from_controls(&StructureControls::default(), None),
        None
    );
}

#[test]
fn controls_round_trip_to_the_same_choice() {
    let effects = StructureEffects {
        size: Some(0.123_456_7),
        purity: 0.061_234_5,
        seed: 4_000_000_000,
        ..opal()
    };
    let controls = controls_for(Some(&effects));
    assert!(controls.on && !controls.size_auto);
    assert_eq!(controls.seed, "4000000000");
    assert_eq!(
        effects_from_controls(&controls, Some(&effects)),
        Some(effects)
    );
    // Without the design's value the control's rounded one is written.
    let fresh = effects_from_controls(&controls, None).expect("on");
    assert_eq!(fresh.seed, 4_000_000_000);
}

#[test]
fn the_materials_default_switches_the_group_on() {
    let opal = default_controls_for("Precious Opal (Black)").expect("an opal");
    assert!(opal.on && opal.size_auto);
    assert_eq!(opal.pattern, pattern_index(StructurePattern::Harlequin));
    let labradorite = default_controls_for("Labradorite").expect("labradorite");
    assert_eq!(
        labradorite.pattern,
        pattern_index(StructurePattern::BroadFlash)
    );
    assert_eq!(default_controls_for("Sapphire"), None);
    assert_eq!(title_for("Labradorite"), "Schiller");
    assert_eq!(title_for("Precious Opal (White)"), "Play-of-Color");
}

/// The card is titled Schiller for labradorite; the opals and every other material read
/// Play-of-Color.
#[test]
fn labradorite_titles_the_card_schiller() {
    assert_eq!(title_for("Labradorite"), "Schiller");
    assert_eq!(title_for("Precious Opal (White)"), "Play-of-Color");
    assert_eq!(title_for("Precious Opal (Black)"), "Play-of-Color");
    assert_eq!(title_for("Diamond"), "Play-of-Color");
}

/// Switching the card on starts from the material's own default choice, whatever a stale
/// control held; switching it off or editing it while on keeps the controls as read.
#[test]
fn switching_the_card_on_starts_from_the_material_default() {
    let off = StructureControls::default();
    let mut stale = StructureControls {
        on: true,
        pattern: pattern_index(StructurePattern::Pinfire),
        size_auto: false,
        size: 1.25,
        low_nm: 500.0,
        high_nm: 520.0,
        purity: 0.2,
        coverage: 0.4,
        seed: "77".to_string(),
    };
    let started = structure_edited(&off, stale.clone(), "Labradorite");
    let defaults = default_controls_for("Labradorite").expect("labradorite has a default");
    assert_eq!(started, defaults);
    assert!(started.on);
    assert_eq!(started.pattern, pattern_index(StructurePattern::BroadFlash));
    assert_eq!(started.seed, DEFAULT_SEED.to_string());

    // Editing a card that is already on keeps the change.
    let mut edited = started.clone();
    edited.coverage = 0.5;
    assert_eq!(
        structure_edited(&started, edited.clone(), "Labradorite"),
        edited
    );
    // Switching the card off keeps the controls as read.
    let mut switched_off = started.clone();
    switched_off.on = false;
    assert_eq!(
        structure_edited(&started, switched_off.clone(), "Labradorite"),
        switched_off
    );
    // A material without a default keeps the controls as read when switched on.
    stale.pattern = pattern_index(StructurePattern::Pinfire);
    assert_eq!(structure_edited(&off, stale.clone(), "Sapphire"), stale);
}

#[test]
fn a_custom_materials_own_structure_is_found_and_a_built_ins_is_not() {
    let spec = StructureSpec::default_for("Labradorite").expect("spec");
    let plain = GemMaterial::new_custom("My Schiller", 1.56, 0.012, 0.008, [0.0; 3]);
    assert!(!has_own_structure(&plain));
    let own = plain.with_structure_spec_as(StructureKind::Labradorite, &spec);
    assert!(has_own_structure(&own));
    let mut named_like_a_built_in = own;
    named_like_a_built_in.name = "Labradorite".to_string();
    assert!(!has_own_structure(&named_like_a_built_in));
}

#[test]
fn a_reseed_changes_the_seed_and_nothing_else() {
    let mut controls = default_controls_for("Labradorite").expect("labradorite");
    let before = controls.clone();
    reseed(&mut controls);
    assert_ne!(controls.seed, before.seed);
    assert_eq!(
        StructureControls {
            seed: before.seed.clone(),
            ..controls.clone()
        },
        before
    );
    let a = effects_from_controls(&before, None).expect("on");
    let b = effects_from_controls(&controls, None).expect("on");
    assert_eq!(
        b.seed,
        StructureEffects::reseeded(a.seed),
        "the next seed comes from the current one"
    );
    assert_ne!(a.seed, b.seed);
    assert_eq!(a.pattern, b.pattern);
}

#[test]
fn the_pattern_index_round_trips() {
    for pattern in [
        StructurePattern::Pinfire,
        StructurePattern::Harlequin,
        StructurePattern::BroadFlash,
    ] {
        assert_eq!(pattern_from_index(pattern_index(pattern)), pattern);
    }
}

/// The card is offered for a built-in material that carries a structure, or a design whose
/// structure choice is already switched on.
#[test]
fn the_card_is_shown_for_a_structure_material_or_a_switched_on_choice() {
    let off = StoneRenderEffects::default();
    assert!(card_shown("Precious Opal (White)", &off));
    assert!(card_shown("Precious Opal (Black)", &off));
    assert!(card_shown("Labradorite", &off));
    assert!(!card_shown("Diamond", &off));
    assert!(!card_shown("Sapphire", &off));
    let on = StoneRenderEffects {
        structure: Some(opal()),
        ..StoneRenderEffects::default()
    };
    assert!(
        card_shown("Diamond", &on),
        "a choice switched on stays editable"
    );
    assert!(card_shown("Custom Stone", &on));
}

/// The Ray-Traced note names the card's title.
#[test]
fn the_ray_traced_note_names_the_card_title() {
    assert_eq!(
        ray_traced_note("Play-of-Color"),
        "Ray-Traced ignores Play-of-Color. Switch to Path-Traced to see it."
    );
    assert_eq!(
        ray_traced_note("Schiller"),
        "Ray-Traced ignores Schiller. Switch to Path-Traced to see it."
    );
    assert_eq!(
        ray_traced_note(title_for("Labradorite")),
        "Ray-Traced ignores Schiller. Switch to Path-Traced to see it."
    );
}

/// The pattern labels and the ranges are the card's own choices and limits.
#[test]
fn the_pattern_labels_and_ranges_are_the_cards_choices() {
    assert_eq!(PATTERN_LABELS, ["Pinfire", "Harlequin", "Broad Flash"]);
    for (index, label) in PATTERN_LABELS.iter().enumerate() {
        let index = i32::try_from(index).expect("a small index");
        assert_eq!(pattern_from_index(index).label(), *label);
        assert_eq!(pattern_index(pattern_from_index(index)), index);
    }
    assert_eq!(SIZE_RANGE, (0.01, 5.0));
    assert_eq!(COLOR_RANGE_NM, (350.0, 900.0));
    assert_eq!(COLOR_RANGE_STEP_NM, 5.0);
    assert_eq!(PURITY_RANGE, (0.01, 0.3));
    assert_eq!(COVERAGE_RANGE, (0.0, 1.0));
    assert_eq!(OWN_STRUCTURE_TEXT, "Material's Own Play-of-Color");

    // The defaults sit inside the ranges.
    let default = StructureControls::default();
    assert!(SIZE_RANGE.0 <= default.size && default.size <= SIZE_RANGE.1);
    assert!(COLOR_RANGE_NM.0 <= default.low_nm && default.high_nm <= COLOR_RANGE_NM.1);
    assert!(PURITY_RANGE.0 <= default.purity && default.purity <= PURITY_RANGE.1);
    assert!(COVERAGE_RANGE.0 <= default.coverage && default.coverage <= COVERAGE_RANGE.1);
    assert_eq!(default.seed, DEFAULT_SEED.to_string());
}
