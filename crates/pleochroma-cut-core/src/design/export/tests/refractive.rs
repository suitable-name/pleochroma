//! Tests of the catalogue-aware refractive index and of the `.asc` `I` line.

use super::*;

// --- Design::effective_refractive_index_with ---

fn custom_garnet(n_d: f32) -> GemMaterial {
    let mut gem = GemMaterial::diamond();
    gem.name = "My Garnet".to_string();
    gem.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
        a: n_d,
        b: 0.0,
        c: 0.0,
    };
    gem
}

/// A material selection that names `name` and carries `refractive_index_override`, nothing
/// else.
fn material_named(name: &str, refractive_index_override: Option<f64>) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_string()),
        specific_gravity_override: None,
        refractive_index_override,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    }
}

/// An explicit RI override still wins even when a same-named custom material is
/// also present -- the same top-of-precedence rule
/// `effective_refractive_index` already follows.
#[test]
fn effective_refractive_index_with_prefers_the_override_over_a_custom_entry() {
    let mut design = round_brilliant_design();
    design.material = material_named("My Garnet", Some(1.70));
    let custom = [custom_garnet(1.90)];
    assert_eq!(design.effective_refractive_index_with(&custom), 1.70);
}

/// A design named after a CUSTOM catalogue entry (not one of the built-ins) must resolve
/// to that entry's own `n_D`. `effective_refractive_index` alone cannot do this, since it
/// only consults the built-in table.
#[test]
fn effective_refractive_index_with_resolves_a_custom_material_by_name() {
    let mut design = round_brilliant_design();
    design.material = material_named("My Garnet", None);
    // The built-ins-only version has no idea what "My Garnet" is and falls all
    // the way back to the legacy schedule RI.
    assert_eq!(
        design.effective_refractive_index(),
        design.meta.refractive_index
    );
    let custom = [custom_garnet(1.90)];
    assert!((design.effective_refractive_index_with(&custom) - 1.90).abs() < 1e-6);
}

/// A recognized built-in name still resolves correctly when `custom` has
/// nothing matching it -- the "no custom catalogue loaded" case must behave
/// exactly like `effective_refractive_index`.
#[test]
fn effective_refractive_index_with_falls_back_to_a_built_in_when_no_custom_entry_matches() {
    let mut design = round_brilliant_design();
    design.material = material_named("Quartz", None);
    let custom: [GemMaterial; 0] = [];
    assert_eq!(
        design.effective_refractive_index_with(&custom),
        design.effective_refractive_index()
    );
}

/// With no material selection and no matching custom entry at all, both
/// functions must fall back to the same legacy schedule RI.
#[test]
fn effective_refractive_index_with_falls_back_to_the_legacy_value_when_nothing_resolves() {
    let design = round_brilliant_design();
    let custom: [GemMaterial; 0] = [];
    assert_eq!(
        design.effective_refractive_index_with(&custom),
        design.meta.refractive_index
    );
}

/// An index the `.asc` reader refuses (not above one, not finite) is never written to the `I`
/// line: the override and a custom material's index are skipped, and the next rung answers.
#[test]
fn an_index_the_reader_refuses_is_skipped_for_the_i_line() {
    let mut design = round_brilliant_design();
    for bad in [1.0, 0.5, -2.0, f64::NAN, f64::INFINITY] {
        design.material = material_named("Quartz", Some(bad));
        let built_in = {
            let mut plain = design.clone();
            plain.material = material_named("Quartz", None);
            plain.effective_refractive_index()
        };
        assert!(built_in > 1.0, "the built-in Quartz index is a real one");
        assert_eq!(
            design.effective_refractive_index().to_bits(),
            built_in.to_bits(),
            "override {bad}"
        );
        let schedule = design.to_asc_schedule().expect("the design solves");
        assert_eq!(
            schedule.refractive_index.to_bits(),
            built_in.to_bits(),
            "override {bad}"
        );
    }
    // A custom material whose index is not above one falls through to the legacy value.
    design.material = material_named("My Garnet", None);
    let custom = [custom_garnet(0.9)];
    assert_eq!(
        design.effective_refractive_index_with(&custom).to_bits(),
        design.meta.refractive_index.to_bits()
    );
}

// --- to_asc_schedule_with / to_asc_schedule_from_solved_with (custom-material `I` line) ---

/// A design on a CUSTOM catalogue material must export an `I` line matching that
/// material's own `n_D` through the `_with` entry points. `to_asc_schedule` (built-ins-only)
/// must still fall back to the legacy schedule RI for the same design, so the two differ
/// only in whether a custom catalogue was supplied.
#[test]
fn to_asc_schedule_with_resolves_a_custom_materials_own_refractive_index() {
    let mut design = round_brilliant_design();
    design.material = material_named("My Garnet", None);
    let custom = [custom_garnet(1.9)];

    let with_catalogue = design
        .to_asc_schedule_with(&custom)
        .expect("every tier is pinned via ScaleReference");
    assert!((with_catalogue.refractive_index - 1.9).abs() < 1e-6);

    let built_ins_only = design
        .to_asc_schedule()
        .expect("every tier is pinned via ScaleReference");
    assert_eq!(
        built_ins_only.refractive_index,
        design.meta.refractive_index
    );
}

/// Same check via the already-solved entry points
/// (`to_asc_schedule_from_solved_with`/`to_asc_schedule_from_solved`), and via
/// the fallible `try_*_with` sibling.
#[test]
fn to_asc_schedule_from_solved_with_resolves_a_custom_materials_own_refractive_index() {
    let mut design = round_brilliant_design();
    design.material = material_named("My Garnet", None);
    let custom = [custom_garnet(1.9)];
    let solved = design
        .solve()
        .expect("every tier is pinned via ScaleReference");

    let with_catalogue = design.to_asc_schedule_from_solved_with(&solved, &custom);
    assert!((with_catalogue.refractive_index - 1.9).abs() < 1e-6);

    let via_try = design
        .try_to_asc_schedule_from_solved_with(&solved, &custom)
        .expect("solved is aligned with design.tiers");
    assert!((via_try.refractive_index - 1.9).abs() < 1e-6);

    let built_ins_only = design.to_asc_schedule_from_solved(&solved);
    assert_eq!(
        built_ins_only.refractive_index,
        design.meta.refractive_index
    );
}

/// A design on a recognized built-in ("Diamond") must export the exact same `I`
/// line -- and in fact the exact same full `.asc` text -- through both the old
/// (built-ins-only) and new (`_with`, `custom` empty or irrelevant) entry
/// points, matching this crate's own determinism requirement.
#[test]
fn to_asc_schedule_with_matches_the_old_entry_point_byte_for_byte_on_a_built_in() {
    let mut design = round_brilliant_design();
    design.material = material_named("Diamond", None);
    // A custom catalogue with an unrelated entry must not change a design named after a
    // built-in, since `custom` has no "Diamond" entry to shadow it.
    let custom = [custom_garnet(1.9)];

    let old = design
        .to_asc_schedule()
        .expect("every tier is pinned via ScaleReference");
    let new = design
        .to_asc_schedule_with(&custom)
        .expect("every tier is pinned via ScaleReference");
    assert!((old.refractive_index - 2.417).abs() < 1e-3);
    assert_eq!(old.refractive_index, new.refractive_index);
    assert_eq!(
        pleochroma_formats::asc::to_asc_string(&old),
        pleochroma_formats::asc::to_asc_string(&new)
    );
}
