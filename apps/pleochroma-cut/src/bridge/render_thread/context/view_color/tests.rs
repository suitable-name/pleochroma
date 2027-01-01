use super::{super::ViewFollows, *};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
    materials::{AbsorptionUnit, body_color::BODY_COLOR_PRESETS},
};
use std::sync::Arc;

const YELLOW: [f32; 3] = BODY_COLOR_PRESETS[5].absorption_rgb;
const EDITOR: PlanesOwner = PlanesOwner::Editor { generation: 3 };
const LIBRARY: PlanesOwner = PlanesOwner::Catalogue { entry_id: 7 };

fn view_ctx(name: &str, colour: Option<[f32; 3]>) -> RenderContext {
    RenderContext {
        material_name: name.to_string(),
        view_body_color: colour.map(ViewColor::triple_only),
        follows: ViewFollows {
            material_linked: false,
            ..ViewFollows::default()
        },
        ..Default::default()
    }
}

/// The seven-band rows an L*C*h solve produces: `[centre_nm, width_nm, amplitude_per_mm]`.
fn band_rows() -> Vec<[f32; 3]> {
    vec![[460.0, 45.0, 0.25], [580.0, 60.0, 0.1]]
}

#[test]
fn a_banded_view_color_recolours_with_bands_and_per_mm() {
    let rows = band_rows();
    let mut ctx = view_ctx("Sapphire", None);
    ctx.view_body_color = Some(ViewColor {
        triple: YELLOW,
        bands: Some(rows.clone()),
        variant: None,
    });
    let tinted = ctx.tinted_material_override().expect("Sapphire resolves");
    let base = GemMaterial::sapphire();
    let expected =
        GemMaterial::sapphire().with_body_color_bands(&rows, base.absorption_path_scale);
    assert_eq!(tinted.name, "Sapphire", "the species name must not change");
    assert_eq!(tinted.dispersion, base.dispersion);
    assert_eq!(tinted.absorption, expected.absorption);
    assert_eq!(tinted.absorption_unit, AbsorptionUnit::PerMm);
    assert_ne!(
        tinted.absorption,
        GemMaterial::sapphire().with_body_color(YELLOW).absorption,
        "the bands win over the triple"
    );

    // Bands that are empty fall back to the triple (a colorless solve).
    ctx.view_body_color = Some(ViewColor {
        triple: YELLOW,
        bands: Some(Vec::new()),
        variant: None,
    });
    let triple_only = ctx.tinted_material_override().expect("Sapphire resolves");
    assert_eq!(triple_only.absorption_unit, AbsorptionUnit::ModelUnit);
    assert_eq!(
        triple_only.absorption,
        GemMaterial::sapphire().with_body_color(YELLOW).absorption
    );
}

#[test]
fn a_pick_goes_to_the_design_only_while_the_view_shows_the_linked_open_design() {
    assert_eq!(color_target(true, EDITOR), ColorTarget::Design);
    assert_eq!(color_target(false, EDITOR), ColorTarget::View);
    assert_eq!(color_target(true, LIBRARY), ColorTarget::View);
    assert_eq!(color_target(false, LIBRARY), ColorTarget::View);
    let job = PlanesOwner::Job { job_id: 4 };
    assert_eq!(color_target(true, job), ColorTarget::View);
    assert_eq!(color_target(false, job), ColorTarget::View);
    assert_eq!(color_target(true, PlanesOwner::Builtin), ColorTarget::View);
    assert_eq!(color_target(false, PlanesOwner::Builtin), ColorTarget::View);
}

#[test]
fn the_view_colour_applies_only_to_the_view_and_never_to_a_physics_material() {
    assert_eq!(
        effective_view_color(Some(YELLOW), ColorTarget::View, false),
        Some(YELLOW)
    );
    assert_eq!(
        effective_view_color(Some(YELLOW), ColorTarget::Design, false),
        None,
        "a design color is the design's own override, never a view color on top"
    );
    assert_eq!(
        effective_view_color(Some(YELLOW), ColorTarget::View, true),
        None,
        "a material that defines its own color is not recolored"
    );
    assert_eq!(
        effective_view_color(None::<[f32; 3]>, ColorTarget::View, false),
        None
    );
}

#[test]
fn without_a_view_colour_the_override_is_passed_through_untouched() {
    let mut ctx = view_ctx("Sapphire", None);
    assert_eq!(ctx.tinted_material_override(), None);
    ctx.material_override = Some(GemMaterial::diamond());
    assert_eq!(ctx.tinted_material_override(), Some(GemMaterial::diamond()));
}

#[test]
fn a_view_colour_recolours_the_named_material_and_keeps_its_optics() {
    let tinted = view_ctx("Sapphire", Some(YELLOW))
        .tinted_material_override()
        .expect("Sapphire resolves");
    let base = GemMaterial::sapphire();
    let expected = GemMaterial::sapphire().with_body_color(YELLOW);
    assert_eq!(tinted.name, "Sapphire", "the species name must not change");
    assert_eq!(tinted.dispersion, base.dispersion);
    assert_eq!(tinted.absorption, expected.absorption);
    assert_ne!(
        tinted.absorption, base.absorption,
        "test premise: the yellow variant differs from sapphire's own color"
    );
}

#[test]
fn a_view_colour_recolours_a_custom_material_found_by_name() {
    let mut custom = GemMaterial::diamond();
    custom.name = "My Garnet".to_string();
    let mut ctx = view_ctx("my garnet", Some(YELLOW));
    ctx.custom_materials = Arc::new(vec![custom.clone()]);
    let tinted = ctx.tinted_material_override().expect("custom resolves");
    assert_eq!(tinted.name, "My Garnet");
    assert_eq!(tinted.absorption, custom.with_body_color(YELLOW).absorption);
}

#[test]
fn a_view_colour_goes_on_top_of_an_override_material() {
    let mut ctx = view_ctx("Diamond", Some(YELLOW));
    ctx.material_override = Some(GemMaterial::sapphire());
    let tinted = ctx.tinted_material_override().expect("override resolves");
    assert_eq!(tinted.name, "Sapphire", "the override decides the species");
    assert_eq!(
        tinted.absorption,
        GemMaterial::sapphire().with_body_color(YELLOW).absorption
    );
}

#[test]
fn the_linked_open_design_keeps_its_own_colour_and_ignores_the_view_setting() {
    let design_material =
        GemMaterial::sapphire().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb);
    let mut ctx = view_ctx("Sapphire", Some(YELLOW));
    ctx.material_override = Some(design_material.clone());
    ctx.planes_owner = EDITOR;
    ctx.follows.material_linked = true;
    assert_eq!(ctx.effective_view_body_color(), None);
    assert_eq!(ctx.tinted_material_override(), Some(design_material));

    // Unlinking turns the view color back on, on top of the dropdown material.
    ctx.follows.material_linked = false;
    ctx.material_override = None;
    assert_eq!(
        ctx.effective_view_body_color(),
        Some(&ViewColor::triple_only(YELLOW))
    );
    // A library design takes the view color even while the link toggle is on.
    ctx.follows.material_linked = true;
    ctx.planes_owner = LIBRARY;
    assert_eq!(
        ctx.effective_view_body_color(),
        Some(&ViewColor::triple_only(YELLOW))
    );
}

#[test]
fn a_dormant_view_color_is_not_even_read() {
    let mut ctx = view_ctx("Sapphire", Some(YELLOW));
    ctx.planes_owner = EDITOR;
    ctx.follows.material_linked = true;
    assert_eq!(ctx.effective_view_body_color(), None);

    ctx.planes_owner = LIBRARY;
    let color = ctx.effective_view_body_color().expect("the color applies");
    let stored = ctx.view_body_color.as_ref().expect("a color is stored");
    assert!(std::ptr::eq(color, stored), "the stored color, not a copy");

    ctx.view_body_color = None;
    assert_eq!(ctx.effective_view_body_color(), None);
}

#[test]
fn a_physics_material_is_not_recoloured() {
    let mut custom = GemMaterial::diamond();
    custom.name = "Physics Ruby".to_string();
    let mut ctx = view_ctx("Physics Ruby", Some(YELLOW));
    ctx.custom_materials = Arc::new(vec![custom]);
    ctx.set_custom_material_physics("Physics Ruby", true);
    assert_eq!(ctx.effective_view_body_color(), None);
    assert_eq!(ctx.tinted_material_override(), None);
}

/// A zoned material's color is its zones: a view color must not recolor it (that would
/// swap its `PerMm` zones for a `ModelUnit` triple and change the zone path scale).
#[test]
fn a_zoned_material_is_not_recoloured() {
    use pleochroma::optics::zoning::{ZoneAbsorption, ZonedAbsorption};
    let zoning = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
        Vec::new(),
    )));
    let mut custom = GemMaterial::diamond().with_zoning(zoning);
    custom.name = "Zoned Rough".to_string();
    let mut ctx = view_ctx("zoned rough", Some(YELLOW));
    ctx.custom_materials = Arc::new(vec![custom]);
    assert!(ctx.zoned_material());
    assert_eq!(ctx.effective_view_body_color(), None);
    assert_eq!(ctx.tinted_material_override(), None);
    assert!(!view_ctx("Sapphire", Some(YELLOW)).zoned_material());
}

#[test]
fn an_unresolved_name_stays_unresolved_instead_of_turning_into_something_else() {
    let ctx = view_ctx("No Such Stone", Some(YELLOW));
    assert_eq!(ctx.tinted_material_override(), None);
}

#[test]
fn changing_the_effective_view_colour_restarts_the_scene_but_a_dormant_one_does_not() {
    let mut ctx = view_ctx("Sapphire", None);
    let first = ctx.scene_generation();
    ctx.view_body_color = Some(ViewColor::triple_only(YELLOW));
    let second = ctx.scene_generation();
    assert!(second > first, "a new view color must restart accumulation");
    assert_eq!(ctx.scene_generation(), second, "nothing changed since");

    // The same setting held by a design-driven view is dormant: not a scene change.
    ctx.planes_owner = EDITOR;
    ctx.follows.material_linked = true;
    let third = ctx.scene_generation();
    assert!(
        third > second,
        "the color stopped applying, the scene changed"
    );
    ctx.view_body_color = Some(ViewColor::triple_only(BODY_COLOR_PRESETS[2].absorption_rgb));
    assert_eq!(
        ctx.scene_generation(),
        third,
        "a view color that does not apply must not restart the render"
    );
}

// --- Color variants as the view color ---

/// A pleochroic (distinct o and e sets) uniaxial choice under `key`.
fn pleochroic_choice(key: &str) -> VariantChoice {
    VariantChoice {
        key: key.to_owned(),
        label: "Test Pink".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(550.0, 1500.5, 0.35)],
            vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 6.0,
    }
}

/// A one-set isotropic Custom Color.
fn isotropic_choice() -> VariantChoice {
    VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        label: "Custom Color".to_owned(),
        absorption: AbsorptionTensor::isotropic(vec![AbsorptionBand::new(520.0, 50.0, 0.2)]),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.0,
    }
}

#[test]
fn a_view_variant_on_a_pleochroic_host_keeps_its_pleochroism() {
    let chosen = pleochroic_choice("sapphire.test");
    let mut ctx = view_ctx("Sapphire", None);
    ctx.view_body_color = Some(ViewColor::from_variant("Sapphire", chosen.clone()));
    let tinted = ctx.tinted_material_override().expect("Sapphire resolves");
    let base = GemMaterial::sapphire();
    assert!(tinted.absorption.is_pleochroic, "o and e stay different");
    assert!(tinted.zoning.is_none());
    assert_eq!(tinted.absorption, chosen.absorption);
    assert_eq!(tinted.absorption_unit, AbsorptionUnit::PerMm);
    assert_eq!(tinted.name, base.name);
    assert_eq!(tinted.dispersion, base.dispersion);
    assert_eq!(tinted.birefringence_delta, base.birefringence_delta);
}

#[test]
fn a_legacy_view_color_on_a_pleochroic_host_still_renders_as_saved() {
    let tinted = view_ctx("Sapphire", Some(YELLOW))
        .tinted_material_override()
        .expect("Sapphire resolves");
    assert!(
        !tinted.absorption.is_pleochroic,
        "the legacy triple is one color"
    );
    assert_eq!(
        tinted.absorption,
        GemMaterial::sapphire().with_body_color(YELLOW).absorption
    );
}

#[test]
fn a_variant_that_does_not_fit_the_host_leaves_the_hosts_own_color() {
    // A pleochroic variant on an isotropic host.
    let mut ctx = view_ctx("Diamond", None);
    ctx.view_body_color = Some(ViewColor::from_variant(
        "Sapphire",
        pleochroic_choice("sapphire.test"),
    ));
    let tinted = ctx.tinted_material_override().expect("Diamond resolves");
    assert_eq!(tinted.absorption, GemMaterial::diamond().absorption);

    // An isotropic Custom Color on a pleochroic host.
    let mut ctx = view_ctx("Sapphire", None);
    ctx.view_body_color = Some(ViewColor::from_variant("Sapphire", isotropic_choice()));
    let tinted = ctx.tinted_material_override().expect("Sapphire resolves");
    assert_eq!(tinted.absorption, GemMaterial::sapphire().absorption);
}

#[test]
fn a_named_variant_belongs_to_its_material_and_a_custom_color_to_any_host_of_its_rank() {
    let sapphire = GemMaterial::sapphire();
    let ruby = GemMaterial::by_name("Ruby").expect("a built-in");
    let named = ViewVariant::new("Sapphire", pleochroic_choice("sapphire.test"));
    assert!(named.fits(&sapphire));
    let mut upper = GemMaterial::sapphire();
    upper.name = "SAPPHIRE".to_owned();
    assert!(named.fits(&upper), "ASCII case is ignored");
    assert!(!named.fits(&ruby), "another material, though the same rank");

    let custom = ViewVariant::new("Sapphire", pleochroic_choice(CUSTOM_VARIANT_KEY));
    assert!(custom.fits(&sapphire));
    assert!(custom.fits(&ruby), "a Custom Color belongs to no material");
    assert!(
        !custom.fits(&GemMaterial::diamond()),
        "but the rank must match"
    );
}

#[test]
fn a_shipped_color_outside_the_limits_can_color_a_library_stone() {
    let orange = pleochroma::optics::materials::variants::built_in_variants("Rutile")
        .into_iter()
        .find(|variant| variant.key == "rutile.orange")
        .expect("ships with the program");
    let named = ViewVariant::new("Rutile", VariantChoice::from_variant(&orange));
    let rutile = GemMaterial::by_name("Rutile").expect("a built-in");
    assert!(named.fits(&rutile));
    assert!(
        !named.fits(&GemMaterial::sapphire()),
        "it belongs to Rutile"
    );
}

/// One change to a variant.
type VariantEdit = fn(&mut ViewVariant);

/// Changes to a variant, each with whether the changed one still renders like the original.
fn variant_edits() -> [(&'static str, VariantEdit, bool); 14] {
    [
        ("nothing", |_| {}, true),
        ("label", |v| v.choice.label = "Renamed".to_owned(), true),
        ("key", |v| v.choice.key = "other.key".to_owned(), true),
        (
            "custom key",
            |v| v.choice.key = CUSTOM_VARIANT_KEY.to_owned(),
            false,
        ),
        ("material", |v| v.material = "Ruby".to_owned(), false),
        ("unit", |v| v.choice.unit = AbsorptionUnit::ModelUnit, false),
        ("path", |v| v.choice.reference_path_mm = 7.0, false),
        (
            "center",
            |v| v.choice.absorption.o_ray[0].center_nm += 1.0,
            false,
        ),
        (
            "width",
            |v| v.choice.absorption.o_ray[0].width_nm += 1.0,
            false,
        ),
        ("peak", |v| v.choice.absorption.e_ray[0].peak = 0.13, false),
        (
            "shape",
            |v| v.choice.absorption.e_ray[0].shape = BandShape::GaussianEnergy,
            false,
        ),
        (
            "second band",
            |v| {
                v.choice
                    .absorption
                    .o_ray
                    .push(AbsorptionBand::new(600.0, 30.0, 0.1));
            },
            false,
        ),
        (
            "empty middle ray",
            |v| v.choice.absorption.beta_ray = Some(Vec::new()),
            false,
        ),
        (
            "one middle-ray band",
            |v| {
                v.choice.absorption.beta_ray =
                    Some(vec![AbsorptionBand::new(600.0, 30.0, 0.1)]);
            },
            false,
        ),
    ]
}

#[test]
fn two_view_colors_are_alike_exactly_when_they_render_alike() {
    let base = ViewVariant::new("Sapphire", pleochroic_choice("sapphire.test"));
    for (what, edit, alike) in variant_edits() {
        let mut other = base.clone();
        edit(&mut other);
        assert_eq!(base.renders_like(&other), alike, "{what}");
        assert_eq!(other.renders_like(&base), alike, "{what}, reversed");
    }
    let mut not_a_number = base.clone();
    not_a_number.choice.absorption.e_ray[0].peak = f32::NAN;
    assert!(not_a_number.renders_like(&not_a_number.clone()));

    let triple = ViewColor::triple_only(YELLOW);
    let with_rows = |rows: Vec<[f32; 3]>| ViewColor {
        triple: YELLOW,
        bands: Some(rows),
        variant: None,
    };
    let mut other_rows = band_rows();
    other_rows[1][2] = 0.2;
    let mut other_peak = base.choice.clone();
    other_peak.absorption.e_ray[0].peak = 0.13;
    let colors = [
        (triple.clone(), triple.clone(), true),
        (triple.clone(), with_rows(Vec::new()), true),
        (triple, with_rows(band_rows()), false),
        (with_rows(band_rows()), with_rows(other_rows), false),
        (
            ViewColor::triple_only([0.0; 3]),
            ViewColor::from_variant("Sapphire", base.choice.clone()),
            false,
        ),
        (
            ViewColor::from_variant("Sapphire", base.choice),
            ViewColor::from_variant("Sapphire", other_peak),
            false,
        ),
    ];
    for (index, (first, second, alike)) in colors.iter().enumerate() {
        assert_eq!(first.renders_like(second), *alike, "colors {index}");
        assert_eq!(second.renders_like(first), *alike, "colors {index}, reversed");
    }
}

#[test]
fn the_color_host_is_the_traced_material_without_any_color() {
    let mut ctx = view_ctx("Sapphire", None);
    ctx.material_override = Some(GemMaterial::sapphire().with_color_variant_tensor(
        pleochroic_choice("x").absorption,
        AbsorptionUnit::PerMm,
    ));
    let host = ctx.color_host().expect("Sapphire resolves");
    assert_eq!(host.absorption, GemMaterial::sapphire().absorption);

    let mut custom = GemMaterial::diamond();
    custom.name = "My Garnet".to_string();
    let mut ctx = view_ctx("my garnet", None);
    ctx.custom_materials = Arc::new(vec![custom]);
    assert_eq!(ctx.color_host().expect("custom resolves").name, "My Garnet");
    assert_eq!(view_ctx("No Such Stone", None).color_host(), None);
}

#[test]
fn a_view_color_reads_back_as_the_color_fields_of_a_selection() {
    let chosen = pleochroic_choice("sapphire.test");
    let variant = ViewColor::from_variant("Sapphire", chosen.clone()).as_selection();
    assert_eq!(variant.color_variant_override, Some(chosen));
    assert_eq!(variant.body_color_override, None);

    let banded = ViewColor {
        triple: YELLOW,
        bands: Some(band_rows()),
        variant: None,
    }
    .as_selection();
    assert_eq!(banded.body_color_override, Some(YELLOW));
    assert_eq!(banded.body_color_bands_override, Some(band_rows()));
    assert_eq!(banded.color_variant_override, None);

    let plain = ViewColor::triple_only(YELLOW).as_selection();
    assert_eq!(plain.body_color_override, Some(YELLOW));
    assert_eq!(plain.body_color_bands_override, None);
}

#[test]
fn a_view_variant_is_dormant_while_the_linked_open_design_drives_the_color() {
    let mut ctx = view_ctx("Sapphire", None);
    ctx.view_body_color = Some(ViewColor::from_variant(
        "Sapphire",
        pleochroic_choice("sapphire.test"),
    ));
    assert!(ctx.effective_view_body_color().is_some());
    ctx.planes_owner = EDITOR;
    ctx.follows.material_linked = true;
    assert_eq!(ctx.effective_view_body_color(), None);
    assert_eq!(ctx.tinted_material_override(), None);
}
