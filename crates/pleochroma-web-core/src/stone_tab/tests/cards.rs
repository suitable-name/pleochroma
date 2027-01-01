//! The Clarity card and the Color Pattern card of the Stone tab.

use super::*;

/// A typical zoning's answer is told only for the design it was built for.
#[test]
fn the_browser_drops_a_zoning_for_a_design_that_was_left() {
    use pleochroma_editor::color_pattern::stone::TYPICAL_STONE_CHANGED_HINT;
    for (open, expected) in [
        (Some(3), Some(TYPICAL_STONE_CHANGED_HINT)),
        (Some(4), None),
        (None, None),
    ] {
        assert_eq!(crate::stone_tab::stale_typical_text(3, open), expected, "{open:?}");
    }
}

/// The Clarity card offers the presets of the material the design traces: Sapphire's three
/// silk presets, none blocked; Chrysoberyl (Yellow)'s Cat's-Eye Silk blocked until its Second
/// Axis is set for the stone, and the note while it is chosen and blocked; Diamond's catalogue
/// arm has no preset, which the card says; and a custom material's own families are counted.
#[test]
fn the_clarity_card_offers_the_materials_presets() {
    let mut sapphire = EditorSession::fresh().design;
    sapphire.material.name = Some("Sapphire".to_owned());
    let card = clarity_card(&sapphire, &[]);
    assert_eq!(
        card.rows,
        vec![
            ("Fine Silk", false),
            ("Rutile Silk", false),
            ("Star Silk", false)
        ]
    );
    assert_eq!(card.chosen, "");
    assert_eq!(card.controls, InclusionControls::default());
    assert_eq!(card.note, "");
    assert_eq!(card.own_count, 0);
    assert_eq!(card.own_text, "");

    let material = GemMaterial::by_name("Chrysoberyl (Yellow)").expect("a built-in material");
    let mut chrysoberyl = EditorSession::fresh().design;
    chrysoberyl.material.name = Some(material.name.clone());
    let blocked = clarity_card(&chrysoberyl, &[]);
    assert_eq!(blocked.rows, vec![("Cat's-Eye Silk", true)]);
    assert_eq!(blocked.chosen, "");
    assert_eq!(blocked.note, NEEDS_SECOND_AXIS_NOTE);
    // The axis set for this stone with a Second Axis opens the preset.
    let axis_set = StoneRenderEffects {
        c_axis_override_enabled: true,
        ..chrysoberyl.render_effects
    };
    let with_second =
        crystal_axis::with_second_axis(&axis_set, &material, Some(0.0)).expect("biaxial");
    chrysoberyl.render_effects = choose_preset(&with_second, &material.name, "Cat's-Eye Silk")
        .expect("the Second Axis opens Cat's-Eye Silk");
    let open = clarity_card(&chrysoberyl, &[]);
    assert_eq!(open.rows, vec![("Cat's-Eye Silk", false)]);
    assert_eq!(open.chosen, "Cat's-Eye Silk");
    assert_eq!(open.note, "");
    // With the axis back on the material (As Material) the stored preset is blocked again and
    // the note says why.
    chrysoberyl.render_effects = crystal_axis::as_material(&chrysoberyl.render_effects);
    let stranded = clarity_card(&chrysoberyl, &[]);
    assert_eq!(stranded.rows, vec![("Cat's-Eye Silk", true)]);
    assert_eq!(stranded.chosen, "Cat's-Eye Silk");
    assert_eq!(stranded.note, NEEDS_SECOND_AXIS_NOTE);

    let mut diamond = EditorSession::fresh().design;
    diamond.material.name = Some("Diamond".to_owned());
    let card = clarity_card(&diamond, &[]);
    assert_eq!(card.rows.len(), 0);
    assert_eq!(card.chosen, "");
    assert_eq!(card.controls.preset, "");
    assert_eq!(card.note, NO_PRESET_NOTE);

    // A design whose material resolves to nothing has no presets and says so too.
    let mut bare = EditorSession::fresh().design;
    bare.material = MaterialSelection::none();
    bare.meta.refractive_index = f64::NAN;
    let bare_card = clarity_card(&bare, &[]);
    assert_eq!(bare_card.rows.len(), 0);
    assert_eq!(bare_card.note, NO_PRESET_NOTE);

    // A custom material carries its own families: counted and named in the read-only line.
    let families = catalogue::presets_for("Sapphire")[0].families;
    let own = GemMaterial::new_custom("My Silky Stone", 1.77, 0.018, -0.008, [0.0; 3])
        .with_inclusions(CrystalFrame::new(Vec3::Y, None).resolve(families));
    let mut custom_design = EditorSession::fresh().design;
    custom_design.material.name = Some(own.name.clone());
    let card = clarity_card(&custom_design, std::slice::from_ref(&own));
    assert!(
        card.rows.is_empty(),
        "a custom material has no catalogue presets"
    );
    assert!(
        card.own_count > 0,
        "the custom material's families are counted"
    );
    assert_eq!(card.own_text, inclusions::own_families_text(card.own_count));
    assert_eq!(card.note, NO_PRESET_NOTE);
}

/// The Clarity card shows the design's chosen preset and its controls: after choosing Star
/// Silk the card names it and its density is the catalogue's; a Silk Turn set by hand follows
/// the design; and None clears the choice again.
#[test]
fn the_clarity_card_shows_the_chosen_preset() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Sapphire".to_owned());
    design.render_effects = choose_preset(&design.render_effects, "Sapphire", "Star Silk")
        .expect("Star Silk is offered");
    let card = clarity_card(&design, &[]);
    assert_eq!(card.chosen, "Star Silk");
    assert_eq!(card.controls.preset, "Star Silk");
    assert_eq!(
        card.controls.density.to_bits(),
        DEFAULT_DENSITY.to_bits(),
        "a fresh preset starts at the catalogue's density"
    );
    assert!(!card.controls.turn_set);
    assert_eq!(card.controls.sheen, 0);
    assert_eq!(card.controls.color, 0);
    assert_eq!(card.note, "");

    // The Silk Turn slider writes the turn; the card shows it set.
    let mut controls = card.controls;
    controls.turn_set = true;
    controls.turn_deg = 30.0;
    design.render_effects = with_controls(&design.render_effects, &controls);
    let turned = clarity_card(&design, &[]);
    assert_eq!(turned.chosen, "Star Silk");
    assert!(turned.controls.turn_set);
    assert_eq!(turned.controls.turn_deg.to_bits(), 30.0f32.to_bits());
    assert_eq!(
        turned.controls,
        InclusionControls {
            preset: "Star Silk".to_owned(),
            density: DEFAULT_DENSITY,
            turn_set: true,
            turn_deg: 30.0,
            sheen: 0,
            color: 0,
        }
    );

    // None clears the choice: the card shows no preset and the default controls.
    design.render_effects =
        choose_preset(&design.render_effects, "Sapphire", "").expect("clearing applies");
    let cleared = clarity_card(&design, &[]);
    assert_eq!(cleared.chosen, "");
    assert_eq!(cleared.controls, InclusionControls::default());
    assert_eq!(cleared.note, "");
}

/// Done on the Color Pattern window puts the stone's pattern on the design as one edit: one
/// undo restores the design without an override, a design that already holds the pattern has no
/// second edit, and a design without an override has nothing to reset.
#[test]
fn done_puts_the_pattern_on_the_design_as_one_edit() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

    let mut session = EditorSession::fresh();
    let pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    assert_eq!(session.design.material.color_pattern_override, None);
    let edit = stone_pattern_edit(&session.design, Some(pattern.clone()))
        .expect("the pattern is a change to the design");
    session.apply(edit).expect("the pattern edit applies");
    assert_eq!(
        session.design.material.color_pattern_override,
        Some(pattern.clone())
    );
    assert!(
        stone_pattern_edit(&session.design, Some(pattern)).is_none(),
        "the design already holds the pattern: no second edit"
    );
    assert!(
        session.undo().expect("undo runs").is_some(),
        "the pattern edit is one undo step"
    );
    assert_eq!(
        session.design.material.color_pattern_override, None,
        "one undo takes the pattern off the design again"
    );
    assert!(
        stone_pattern_edit(&session.design, None).is_none(),
        "a design without an override has nothing to reset"
    );
}

/// A pattern the material cannot render is refused before any edit is built; the same edit
/// accepts a solved pattern and stores it on the design.
#[test]
fn a_pattern_that_cannot_render_is_not_applied() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    use pleochroma_editor::color_pattern::stone::seed_stone_pattern;

    let session = EditorSession::fresh();
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let unsolved = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    assert!(
        stone_pattern_apply_edit(&session.design, &sapphire, Some(unsolved), 7.0).is_err(),
        "a pattern with unsolved colors cannot be applied"
    );
    assert!(
        stone_pattern_apply_edit(&session.design, &sapphire, None, 7.0)
            .expect("removing no override is valid")
            .is_none()
    );
    let seed = seed_stone_pattern(&sapphire, 7.0, Some(2.0)).expect("Sapphire seeds a pattern");
    let edit = stone_pattern_apply_edit(&session.design, &sapphire, Some(seed), 7.0)
        .expect("the solved pattern validates")
        .expect("the pattern is a change");
    assert!(matches!(
        edit,
        pleochroma_cut_core::Edit::SetMaterial { .. }
    ));
}

/// A typical Watermelon is one edit with the axis through the
/// table; a material without a Crystal Axis refuses both. Fails when the two are separate
/// steps or the pattern is stored while the axis is refused.
#[test]
fn a_typical_watermelon_and_its_axis_are_one_edit_or_none() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

    let mut pattern = template(TemplateId::Watermelon, PatternAxis::FollowsCrystalAxis);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]));
    }
    let mut session = EditorSession::fresh();
    session.design.material.name = Some("Tourmaline".to_owned());
    let before = session.design.clone();

    let edit = typical_pattern_edit(&session.design, &[], pattern.clone())
        .expect("tourmaline takes both")
        .expect("a change");
    session.apply(edit).expect("the edit applies");
    assert_eq!(
        session.design.material.color_pattern_override,
        Some(pattern.clone())
    );
    assert!(session.design.render_effects.c_axis_override_enabled);
    assert_eq!(session.design.render_effects.c_axis_tilt_deg, 0.0);
    assert!(session.undo().expect("undo runs").is_some());
    assert_eq!(session.design.material, before.material);
    assert_eq!(session.design.render_effects, before.render_effects);

    // A stone of the same name without a Crystal Axis: nothing is changed.
    let cubic = GemMaterial::new_custom("Tourmaline", 1.64, 0.017, 0.0, [0.0; 3]);
    assert!(
        typical_pattern_edit(&before, std::slice::from_ref(&cubic), pattern).is_err(),
        "the axis cannot be set, so the pattern is not stored either"
    );

    // Another typical pattern stores the pattern alone. Its color is solved first: a zone
    // without bands cannot be stored, not even the one of a uniform pattern.
    let mut uniform = template(TemplateId::Uniform, PatternAxis::FollowsCrystalAxis);
    for at in uniform.unsolved_colors() {
        assert!(uniform.set_color_bands(at, vec![[520.0, 40.0, 0.3]]));
    }
    assert!(matches!(
        typical_pattern_edit(&before, &[], uniform),
        Ok(Some(pleochroma_cut_core::Edit::SetMaterial { .. }))
    ));
}

/// A stone whose material changed its colors under the same name
/// refuses the pattern prepared before. Fails when only the design is compared.
#[test]
fn changed_material_colors_refuse_a_prepared_pattern() {
    use pleochroma_editor::color_pattern::stone::MATERIAL_CHANGED_HINT;

    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Mine".to_owned());
    let before = GemMaterial::new_custom("Mine", 1.64, 0.017, 0.0, [0.1, 0.2, 0.3]);
    let after = GemMaterial::new_custom("Mine", 1.64, 0.017, 0.0, [0.3, 0.2, 0.1]);
    let source = |custom: &GemMaterial| {
        stone_source(&design, std::slice::from_ref(custom), 1).expect("the stone resolves")
    };

    assert_eq!(
        stone_source_refusal(&source(&before), Some(&source(&before))),
        None
    );
    assert_eq!(
        stone_source_refusal(&source(&before), Some(&source(&after))),
        Some(MATERIAL_CHANGED_HINT)
    );
}

/// A helper custom material record carrying `color_recipe_json`.
fn custom_record(name: &str, color_recipe_json: String) -> StoredCustomMaterial {
    use pleochroma_editor::material_editor::LibraryMaterialRecord;

    StoredCustomMaterial {
        version: crate::custom_material_store::STORED_CUSTOM_MATERIAL_VERSION,
        record: LibraryMaterialRecord {
            name: name.to_owned(),
            color_recipe_json: Some(color_recipe_json),
            ..LibraryMaterialRecord::default()
        },
        pattern_json: None,
        zoning_json: None,
        zoning_relative: false,
        updated_ms: 0.0,
    }
}

/// A physics recipe as the `ColorMode` JSON a custom material record stores.
fn physics_recipe_json() -> String {
    use pleochroma::optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
    };
    use pleochroma_cut_core::material::ColorMode;

    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    let (tensor, _) = resolve(&recipe, catalogue).expect("the pure corundum host resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("a physics recipe serialises")
}

/// The card shows the typical patterns of the trace material and the entry the design's
/// pattern came from, marks an override, and measures the tilt of the shown Crystal Axis: the
/// material's own axis while it is As Material, the design's angle while set for this stone.
#[test]
fn the_pattern_card_shows_the_typical_zoning_and_the_axis_tilt() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    use pleochroma_editor::color_pattern::stone::STONE_PATTERN_HINT;

    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Sapphire".to_owned());
    let card = pattern_card(&design, &[], &[], true);
    assert!(card.enabled);
    assert_eq!(card.hint, STONE_PATTERN_HINT);
    assert!(!card.overridden);
    assert!(!card.layers_across_axis);
    assert_eq!(card.typical.species, "Sapphire");
    assert_eq!(
        card.typical.labels,
        ["Hexagonal Banding", "Parti Color", "Color Band"]
    );
    assert_eq!(card.typical.index, -1);

    // A pattern built from a typical template marks its entry.
    design.material.color_pattern_override = Some(template(
        TemplateId::HexagonalBanding,
        PatternAxis::FollowsCrystalAxis,
    ));
    let marked = pattern_card(&design, &[], &[], true);
    assert!(marked.overridden);
    assert_eq!(marked.typical.index, 0);

    // Tourmaline's own axis lies in the table plane (90 degrees), so layers across the axis
    // do not blend until the axis is set through the table; set at 20 degrees they do.
    let mut tourmaline = EditorSession::fresh().design;
    tourmaline.material.name = Some("Tourmaline".to_owned());
    tourmaline.material.color_pattern_override = Some(template(
        TemplateId::Bicolor,
        PatternAxis::FollowsCrystalAxis,
    ));
    let own_axis = pattern_card(&tourmaline, &[], &[], true);
    assert!(own_axis.enabled);
    assert!(own_axis.layers_across_axis);
    assert!(
        (own_axis.axis_tilt_deg - 90.0).abs() < 1e-6,
        "{}",
        own_axis.axis_tilt_deg
    );
    tourmaline.render_effects.c_axis_override_enabled = true;
    tourmaline.render_effects.c_axis_tilt_deg = 20.0;
    let laid = pattern_card(&tourmaline, &[], &[], true);
    assert!(laid.layers_across_axis);
    assert_eq!(laid.axis_tilt_deg, 20.0);
    assert_eq!(laid.typical.species, "Tourmaline");
    assert!(laid.typical.labels.contains(&"Watermelon"));

    // The pattern stays when the stone becomes a Diamond, which has no axis to lay.
    tourmaline.material.name = Some("Diamond".to_owned());
    let diamond = pattern_card(&tourmaline, &[], &[], true);
    assert!(diamond.overridden);
    assert!(!diamond.layers_across_axis);
}

/// A design whose material does not resolve, or whose stone has no planes yet, shows the
/// capture sentence; a physics-recipe custom material says its recipe determines its color,
/// while a fantasy-recipe material stays editable.
#[test]
fn the_pattern_card_names_why_it_is_off() {
    use pleochroma_cut_core::material::ColorMode;
    use pleochroma_editor::color_pattern::stone::{
        MATERIAL_UNKNOWN_HINT, NO_STONE_HINT, PHYSICS_RECIPE_HINT, TypicalState,
    };

    let mut bare = EditorSession::fresh().design;
    bare.material = MaterialSelection::none();
    bare.meta.refractive_index = f64::NAN;
    let unknown = pattern_card(&bare, &[], &[], true);
    assert!(!unknown.enabled);
    assert_eq!(unknown.hint, MATERIAL_UNKNOWN_HINT);
    assert_eq!(unknown.typical, TypicalState::default());

    let mut sapphire = EditorSession::fresh().design;
    sapphire.material.name = Some("Sapphire".to_owned());
    let unsolved = pattern_card(&sapphire, &[], &[], false);
    assert!(!unsolved.enabled);
    assert_eq!(unsolved.hint, NO_STONE_HINT);
    assert_eq!(unsolved.typical, TypicalState::default());

    let custom = GemMaterial::new_custom("Recipe Stone", 1.76, 0.018, -0.008, [0.0; 3]);
    let mut recipe = EditorSession::fresh().design;
    recipe.material.name = Some("Recipe Stone".to_owned());
    let physics = [custom_record("Recipe Stone", physics_recipe_json())];
    let off = pattern_card(&recipe, std::slice::from_ref(&custom), &physics, true);
    assert!(!off.enabled);
    assert_eq!(off.hint, PHYSICS_RECIPE_HINT);
    assert_eq!(off.typical, TypicalState::default());

    let fantasy_json = ColorMode::fantasy([0.1, 0.2, 0.3])
        .try_to_json()
        .expect("a fantasy recipe serialises");
    let fantasy = [custom_record("Recipe Stone", fantasy_json)];
    let on = pattern_card(&recipe, std::slice::from_ref(&custom), &fantasy, true);
    assert!(on.enabled);
    assert_eq!(
        on.hint,
        pleochroma_editor::color_pattern::stone::STONE_PATTERN_HINT
    );
    // Another material's physics record does not turn this stone's card off.
    let other = [custom_record("Other Stone", physics_recipe_json())];
    assert!(pattern_card(&recipe, std::slice::from_ref(&custom), &other, true).enabled);
}
