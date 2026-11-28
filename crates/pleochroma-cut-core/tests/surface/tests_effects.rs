//! The `[render_effects]` subtables: round trip, undo and sanitising.

use super::*;
use pleochroma::optics::inclusions::bragg::{DEFAULT_SEED, StructurePattern};
use pleochroma_cut_core::{EdgeAbrasionEffects, InclusionEffects, RenderValues, StructureEffects};

#[test]
fn a_design_with_default_effects_writes_no_effects_table() {
    let text = native_text(&fixture());
    assert!(!text.contains("render_effects"));
    assert!(!text.contains("edge_abrasion"));
}

#[test]
fn inclusions_structure_and_edges_round_trip_through_the_native_file() {
    let mut design = fixture();
    set_effects(&mut design, effects_with_everything());
    let text = native_text(&design);
    assert!(text.contains("[render_effects.inclusions]"), "{text}");
    assert!(text.contains("preset = \"Fine Silk\""), "{text}");
    assert!(text.contains("[render_effects.structure]"), "{text}");
    assert!(text.contains("pattern = \"Harlequin\""), "{text}");
    assert!(text.contains("seed = 777"), "{text}");
    assert!(text.contains("edge_abrasion_width = 0.02"), "{text}");
    assert!(text.contains("edge_abrasion_alpha = 0.35"), "{text}");
    // Unused parts are not written.
    assert!(!text.contains("sheen"), "{text}");
    assert_eq!(
        version_lines(&text),
        version_lines(&native_text(&fixture())),
        "no version bump"
    );

    let loaded = reload(&text);
    assert_eq!(loaded.render_effects, design.render_effects);
    assert_eq!(native_text(&loaded), text, "saving again is byte-identical");
}

#[test]
fn only_the_parts_that_are_set_are_written() {
    let mut design = fixture();
    set_effects(
        &mut design,
        StoneRenderEffects {
            inclusions: InclusionEffects::of_preset("Rutilated"),
            ..StoneRenderEffects::default()
        },
    );
    let text = native_text(&design);
    assert!(text.contains("[render_effects.inclusions]"), "{text}");
    assert!(!text.contains("[render_effects.structure]"), "{text}");
    assert!(!text.contains("edge_abrasion"), "{text}");
    assert_eq!(
        reload(&text).render_effects.inclusions,
        InclusionEffects::of_preset("Rutilated")
    );
}

#[test]
fn an_unknown_preset_or_pattern_reads_as_not_set() {
    let mut design = fixture();
    set_effects(&mut design, effects_with_everything());
    let text = native_text(&design)
        .replace("\"Fine Silk\"", "\"Glitter Dust\"")
        .replace("\"Harlequin\"", "\"Swirl\"");
    let loaded = reload(&text);
    assert_eq!(loaded.render_effects.inclusions, None);
    assert_eq!(loaded.render_effects.structure, None);
    assert!(loaded.render_effects.edge_abrasion.to_abrasion().active());
}

#[test]
fn a_set_effects_edit_with_the_new_parts_is_one_undo_step() {
    let mut design = fixture();
    let before = design.clone();
    let mut history = History::new();
    history
        .apply(
            &mut design,
            Edit::SetRenderEffects {
                effects: effects_with_everything(),
            },
        )
        .expect("applies");
    assert!(design.render_effects.inclusion_spec().is_some());
    assert!(design.render_effects.structure_spec().is_some());
    assert!(design.render_effects.edge_abrasion().active());
    assert!(history.undo(&mut design).expect("undoes"));
    assert_eq!(design, before);
    assert!(design.render_effects.is_default());
}

#[test]
fn the_effects_are_sanitised_when_applied() {
    let mut design = fixture();
    let wild = StoneRenderEffects {
        inclusions: Some(InclusionEffects {
            density: 7.0,
            ..InclusionEffects::of_preset("Fine Silk").expect("a preset")
        }),
        structure: Some(StructureEffects {
            seed: DEFAULT_SEED,
            coverage: 9.0,
            ..effects_with_everything().structure.expect("set")
        }),
        edge_abrasion: EdgeAbrasionEffects {
            width: 9.0,
            alpha: 0.2,
            halo_rq_nm: 0.0,
        },
        ..StoneRenderEffects::default()
    };
    set_effects(&mut design, wild);
    let stored = design.render_effects;
    assert_eq!(
        stored.inclusions.expect("kept").density.to_bits(),
        1.0f64.to_bits()
    );
    assert_eq!(
        stored.structure.expect("kept").coverage.to_bits(),
        1.0f64.to_bits()
    );
    assert_eq!(stored.edge_abrasion.width.to_bits(), 0.1f64.to_bits());
}

#[test]
fn the_physics_parts_survive_a_rebuild_from_the_app_controls() {
    let design_effects = effects_with_everything();
    let from_controls = StoneRenderEffects::from_render_values(RenderValues {
        inclusion_sigma_s: 0.5,
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 120.0,
        c_axis_second_azimuth_deg: None,
        girdle_frosted: false,
        edge_rounding_radius: 0.01,
    });
    assert_eq!(from_controls.inclusions, None);
    let kept = from_controls.with_physics_of(&design_effects);
    assert_eq!(kept.inclusions, design_effects.inclusions);
    assert_eq!(kept.structure, design_effects.structure);
    assert_eq!(kept.edge_abrasion, design_effects.edge_abrasion);
    assert!(kept.c_axis_override_enabled);
}
fn effects_with_everything() -> StoneRenderEffects {
    StoneRenderEffects {
        inclusions: Some(InclusionEffects {
            density: 0.5,
            turn_deg: Some(30.0),
            ..InclusionEffects::of_preset("Fine Silk").expect("a preset")
        }),
        structure: Some(StructureEffects {
            pattern: StructurePattern::Harlequin,
            seed: 777,
            size: Some(0.3),
            color_low_nm: 450.0,
            color_high_nm: 650.0,
            purity: 0.07,
            coverage: 0.6,
        }),
        edge_abrasion: EdgeAbrasionEffects {
            width: 0.02,
            alpha: 0.35,
            halo_rq_nm: 12.0,
        },
        ..StoneRenderEffects::default()
    }
}
