//! Tests of the Stone tab's shared look rules.

use super::{
    EDGE_ROUNDING_RANGE, design_width_text, effects_edit, look_events, reset_edit, round6,
    width_edit, width_status, with_edge_rounding, with_frosted_girdle, with_haze, yield_edit,
};
use super::design_gravity_text;
use crate::{EditorSession, guide::viewing_events};
use pleochroma::{optics::inclusions::bragg::StructureSpec, render_setup::inclusion_scale};
use pleochroma_cut_core::{
    EdgeAbrasionEffects, Edit, InclusionEffects, StoneRenderEffects, StructureEffects,
};

/// The groups' choices commit as ONE undoable edit, and an unchanged write-back is no edit.
#[test]
fn the_three_groups_commit_as_one_undo_step() {
    let mut session = EditorSession::fresh();
    let effects = StoneRenderEffects {
        inclusions: InclusionEffects::of_preset("Fine Silk"),
        structure: Some(StructureEffects::from_spec(
            &StructureSpec::default_for("Labradorite").expect("spec"),
        )),
        edge_abrasion: EdgeAbrasionEffects {
            width: 0.02,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        ..StoneRenderEffects::default()
    };
    let edit = effects_edit(&session.design, effects).expect("a change");
    assert!(matches!(edit, Edit::SetRenderEffects { .. }));
    session.apply(edit).expect("the effects apply");
    assert!(effects_edit(&session.design, effects).is_none());
    session.undo().expect("undoes").expect("something to undo");
    assert!(session.design.render_effects.is_default());
}

/// An unchanged choice writes no history entry, and a changed one is one undo step that
/// puts the effects back.
#[test]
fn an_unchanged_choice_writes_no_history_entry_and_a_changed_one_undoes() {
    let mut session = EditorSession::fresh();
    assert!(effects_edit(&session.design, StoneRenderEffects::default()).is_none());
    let effects = StoneRenderEffects {
        inclusion_sigma_s: 0.5,
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 120.0,
        girdle_frosted: true,
        edge_rounding_radius: 0.01,
        ..StoneRenderEffects::default()
    };
    let edit = effects_edit(&session.design, effects).expect("a change is an edit");
    session.apply(edit).expect("the effects apply");
    assert_eq!(session.design.render_effects, effects);
    assert!(effects_edit(&session.design, effects).is_none());
    session.undo().expect("undoes").expect("something to undo");
    assert!(session.design.render_effects.is_default());
}

/// The Stone tab's Girdle Width edit is one `SetGirdleDiameterMm` (arithmetic allowed,
/// blank clears) for a new value and no edit when the design already has that width.
#[test]
fn the_width_edit_is_one_edit_or_none() {
    let mut design = EditorSession::fresh().design;
    design.girdle_diameter_mm = None;
    let edit = width_edit(&design, "8")
        .expect("8 is a width")
        .expect("a new width is an edit");
    assert!(
        matches!(
            &edit,
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(mm)
            } if mm.to_bits() == 8.0_f64.to_bits()
        ),
        "{edit:?}"
    );
    let Edit::SetGirdleDiameterMm {
        girdle_diameter_mm: Some(mm),
    } = width_edit(&design, "6.5+0.25")
        .expect("arithmetic parses")
        .expect("a new width is an edit")
    else {
        panic!("6.5+0.25 is a SetGirdleDiameterMm edit");
    };
    assert_eq!(mm.to_bits(), 6.75_f64.to_bits());
    design.girdle_diameter_mm = Some(6.75);
    assert!(
        width_edit(&design, "6.75").expect("parses").is_none(),
        "the same value writes no edit"
    );
    assert!(
        width_edit(&design, "6.5+0.25").expect("parses").is_none(),
        "the same value typed as arithmetic writes no edit"
    );
    let cleared = width_edit(&design, "")
        .expect("blank clears")
        .expect("a change is an edit");
    assert!(
        matches!(
            &cleared,
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: None
            }
        ),
        "{cleared:?}"
    );
    design.girdle_diameter_mm = None;
    assert!(
        width_edit(&design, "").expect("parses").is_none(),
        "a blank field on a design with no width writes no edit"
    );
    let unreadable = width_edit(&design, "abc").expect_err("abc is not a width");
    assert!(unreadable.contains("Girdle width"), "{unreadable}");
    let zero = width_edit(&design, "0").expect_err("zero is not a width");
    assert!(zero.contains("Girdle width must be a positive"), "{zero}");
}

/// The texts the fields show for the design's own figures are no edit, and only a typed
/// figure is edited, so an untouched one keeps every bit.
#[test]
fn an_untouched_yield_field_is_never_rounded() {
    let mut design = EditorSession::fresh().design;
    design.girdle_diameter_mm = Some(7.123_456);
    design.material.specific_gravity_override = Some(4.012_345);
    assert_eq!(design_width_text(design.girdle_diameter_mm), "7.1235");
    assert_eq!(
        design_gravity_text(design.material.specific_gravity_override),
        "4.0123"
    );
    assert_eq!(width_edit(&design, "7.1235"), Ok(None));
    assert_eq!(width_edit(&design, " 7.1235 "), Ok(None));
    assert_eq!(
        width_edit(&design, "7.123"),
        Ok(Some(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(7.123)
        }))
    );
    assert_eq!(yield_edit(&design, "7.1235", "4.0123"), Ok(None));

    let gravity_only = yield_edit(&design, "7.1235", "3.9")
        .expect("3.9 is a gravity")
        .expect("an edit");
    let Edit::SetMaterial { material } = &gravity_only else {
        panic!("{gravity_only:?}");
    };
    assert_eq!(material.specific_gravity_override, Some(3.9));
    assert_eq!(material.name, design.material.name);
    let mut session = EditorSession::fresh();
    session.design = design.clone();
    session.apply(gravity_only).expect("applies");
    assert_eq!(
        session.design.girdle_diameter_mm.map(f64::to_bits),
        Some(7.123_456_f64.to_bits())
    );

    let width_only = yield_edit(&design, "8", "4.0123")
        .expect("8 is a width")
        .expect("an edit");
    assert_eq!(
        width_only,
        Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0)
        }
    );
    let mut session = EditorSession::fresh();
    session.design = design.clone();
    session.apply(width_only).expect("applies");
    assert_eq!(
        session
            .design
            .material
            .specific_gravity_override
            .map(f64::to_bits),
        Some(4.012_345_f64.to_bits())
    );

    let both = yield_edit(&design, "8", "")
        .expect("both are readable")
        .expect("an edit");
    let Edit::Batch(parts) = &both else {
        panic!("{both:?}");
    };
    assert_eq!(parts.len(), 2);
    assert!(matches!(parts[0], Edit::SetGirdleDiameterMm { .. }), "{both:?}");
    let mut session = EditorSession::fresh();
    session.design = design.clone();
    session.apply(both).expect("applies");
    assert_eq!(session.design.material.specific_gravity_override, None);

    assert_eq!(
        yield_edit(&design, "abc", "3.9"),
        Err("Girdle width 'abc' is not a number.".to_owned())
    );
    assert_eq!(
        yield_edit(&design, "8", "0"),
        Err("Specific gravity override must be a positive, finite number.".to_owned())
    );

    let mut bare = EditorSession::fresh().design;
    bare.girdle_diameter_mm = None;
    bare.material.specific_gravity_override = None;
    assert_eq!(yield_edit(&bare, "", ""), Ok(None));
    assert_eq!(design_gravity_text(None), "");
}

/// The SIZE sentence reads like the desktop Stone tab's: unapplied, not set, or saved with
/// the design's own digits; "7" against "7.0000" is the same width.
#[test]
fn the_width_status_reads_as_the_desktop() {
    assert_eq!(
        width_status("6.5", "7.0000"),
        "Not applied yet: press Enter or leave the field."
    );
    assert_eq!(
        width_status("8", ""),
        "Not applied yet: press Enter or leave the field."
    );
    assert_eq!(
        width_status("", "7.0000"),
        "Not applied yet: press Enter or leave the field."
    );
    assert_eq!(
        width_status("abc", "7.0000"),
        "Not applied yet: press Enter or leave the field.",
        "a non-number counts as 0"
    );
    assert_eq!(
        width_status("", ""),
        "Not set in the design: colors are shown for 7 mm. Type a width to set it."
    );
    for typed in ["7", "7.0000"] {
        assert_eq!(
            width_status(typed, "7.0000"),
            "Saved in the design: 7.0000 mm. A larger stone looks deeper in color.",
            "{typed:?}"
        );
    }
    assert_eq!(design_width_text(Some(7.0)), "7.0000");
    assert_eq!(design_width_text(Some(6.75)), "6.7500");
    assert_eq!(design_width_text(None), "");

    let desktop = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/pleochroma-cut/ui/components/parameters_panel/stone_tab/size_section.slint"
    ))
    .expect("the desktop Stone tab is readable");
    for fixed in [
        "Not applied yet: press Enter or leave the field.",
        "Not set in the design: colors are shown for 7 mm. Type a width to set it.",
        "Saved in the design: ",
        " mm. A larger stone looks deeper in color.",
    ] {
        assert!(
            desktop.contains(fixed),
            "the desktop Stone tab lacks {fixed:?}"
        );
    }
}

/// The Girdle & Edges and Clarity rules match the mobile app's.
///
/// The haze position goes through `inclusion_scale` and is rounded to six decimals, the
/// rounding radius is clamped to the shared range (a non-number is off), the frosted switch
/// sets its bit, and the change events come in the desktop Stone tab's order.
#[test]
fn the_look_rules_match_the_mobile_ones() {
    let default = StoneRenderEffects::default();
    let hazy = with_haze(default, 0.25);
    assert_eq!(
        hazy.inclusion_sigma_s.to_bits(),
        round6(f64::from(inclusion_scale::position_to_sigma_s(0.25))).to_bits()
    );
    let hazy_end = with_haze(default, 7.0);
    assert_eq!(
        hazy_end.inclusion_sigma_s.to_bits(),
        round6(f64::from(inclusion_scale::position_to_sigma_s(1.0))).to_bits(),
        "a position past the slider's top is clamped"
    );
    assert_eq!(
        with_haze(default, f32::NAN).inclusion_sigma_s.to_bits(),
        0.0_f64.to_bits(),
        "a non-number is the clean end"
    );
    assert!(with_frosted_girdle(default, true).girdle_frosted);
    assert!(!with_frosted_girdle(with_frosted_girdle(default, true), false).girdle_frosted);
    assert_eq!(
        with_haze(default, 0.25).girdle_frosted,
        default.girdle_frosted
    );

    assert_eq!(EDGE_ROUNDING_RANGE.0.to_bits(), 0.0_f64.to_bits());
    let rounded_high = with_edge_rounding(default, 1.0);
    assert_eq!(
        rounded_high.edge_rounding_radius.to_bits(),
        EDGE_ROUNDING_RANGE.1.to_bits()
    );
    assert_eq!(EDGE_ROUNDING_RANGE.1, 0.03, "the furnace-verified ceiling");
    assert_eq!(
        with_edge_rounding(default, f64::NAN)
            .edge_rounding_radius
            .to_bits(),
        0.0_f64.to_bits(),
        "a non-number is off"
    );
    assert_eq!(
        with_edge_rounding(default, -1.0)
            .edge_rounding_radius
            .to_bits(),
        0.0_f64.to_bits()
    );
    assert_eq!(
        with_edge_rounding(default, 0.01)
            .edge_rounding_radius
            .to_bits(),
        round6(0.01).to_bits()
    );

    assert_eq!(look_events(&default, &default), [] as [&str; 0]);
    let all = StoneRenderEffects {
        inclusion_sigma_s: 0.5,
        girdle_frosted: true,
        edge_rounding_radius: 0.01,
        ..default
    };
    assert_eq!(
        look_events(&default, &all),
        [
            viewing_events::STONE_HAZE_CHANGED,
            viewing_events::STONE_GIRDLE_FROSTED_CHANGED,
            viewing_events::STONE_EDGE_ROUNDING_CHANGED,
        ],
        "the desktop Stone tab's order: haze, frosted girdle, edge rounding"
    );
    assert_eq!(
        look_events(&default, &with_haze(default, 0.1)),
        [viewing_events::STONE_HAZE_CHANGED]
    );
    assert_eq!(
        look_events(&default, &with_frosted_girdle(default, true)),
        [viewing_events::STONE_GIRDLE_FROSTED_CHANGED]
    );
    assert_eq!(
        look_events(&default, &with_edge_rounding(default, 0.01)),
        [viewing_events::STONE_EDGE_ROUNDING_CHANGED]
    );
    assert_eq!(
        look_events(&all, &all),
        [] as [&str; 0],
        "identical bits raise nothing"
    );
}

/// "Reset This Tab" is one `SetRenderEffects(default)` for a design with effects (one undo
/// restores them), and no edit for a design that already has the defaults.
#[test]
fn reset_this_tab_puts_every_effect_back_as_one_edit() {
    let mut session = EditorSession::fresh();
    let effects = StoneRenderEffects {
        inclusion_sigma_s: 0.5,
        girdle_frosted: true,
        ..StoneRenderEffects::default()
    };
    let set = effects_edit(&session.design, effects).expect("a change is an edit");
    session.apply(set).expect("the effects apply");
    let reset = reset_edit(&session.design).expect("effects set: a reset is one edit");
    assert!(
        matches!(
            &reset,
            Edit::SetRenderEffects { effects } if *effects == StoneRenderEffects::default()
        ),
        "{reset:?}"
    );
    session.apply(reset).expect("the reset applies");
    assert!(session.design.render_effects.is_default());
    session.undo().expect("undoes").expect("something to undo");
    assert_eq!(session.design.render_effects, effects);
    let fresh = EditorSession::fresh();
    assert!(
        reset_edit(&fresh.design).is_none(),
        "a design already at the defaults has nothing to reset"
    );
}
