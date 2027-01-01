//! The identity card's material facts, and the effects a refresh takes from the design.

use super::*;
use pleochroma_editor::material_reference::{CustomGemData, Origin, dispersion_chip_text};

#[test]
fn topaz_reads_poor_toughness_and_a_perfect_cleavage_warning() {
    let topaz = chips_of("Topaz");
    assert_eq!(topaz.toughness, "Toughness Poor");
    assert_eq!(topaz.mohs, "8");
    assert!(
        topaz.cleavage.starts_with("perfect basal"),
        "{}",
        topaz.cleavage
    );
    assert!(topaz.cleavage_warns);
    assert!(!topaz.empty);
    let sg: f64 = topaz.sg.parse().expect("a figure");
    assert!((3.4..3.7).contains(&sg), "{}", topaz.sg);
}

#[test]
fn a_stone_without_cleavage_reads_none_and_does_not_warn() {
    let glass = chips_of("Glass (N-BK7)");
    assert!(!glass.cleavage_warns);
    let diamond = chips_of("Diamond");
    assert_eq!(diamond.mohs, "10");
    assert!(diamond.cleavage_warns, "octahedral cleavage is perfect");
    let ri: f64 = diamond.ri.parse().expect("a figure");
    assert!((2.40..2.43).contains(&ri), "{}", diamond.ri);
    assert!(diamond.critical.ends_with('\u{b0}'));
}

#[test]
fn a_missing_value_is_left_empty_not_worded() {
    // Glass has no toughness grade: the chip is simply absent.
    let glass = chips_of("Glass (N-BK7)");
    assert_eq!(glass.toughness, "");
    assert!(!glass.empty);
}

#[test]
fn a_custom_material_without_data_is_empty_until_it_has_a_gravity() {
    let (material, _) = material_with_origin("Diamond", &[]).expect("built-in material");
    let facts = GemFacts::for_material("Mine", true, None);
    let bare = gem_chips("Mine", material, Origin::Custom, &facts, None);
    assert!(bare.empty);
    assert_eq!(
        (bare.sg.as_str(), bare.mohs.as_str(), bare.cleavage.as_str()),
        ("", "", "")
    );
    let with_sg = gem_chips("Mine", material, Origin::Custom, &facts, Some(3.9));
    assert!(!with_sg.empty);
    assert_eq!(with_sg.sg, "3.90");
}

#[test]
fn a_custom_material_shows_the_data_the_user_entered() {
    let (material, _) = material_with_origin("Diamond", &[]).expect("built-in material");
    let data = CustomGemData {
        mohs: Some((7.5, 8.0)),
        cleavage: Some("Perfect basal".to_owned()),
        ..CustomGemData::default()
    };
    let facts = GemFacts::for_material("Mine", true, Some(&data));
    let chips = gem_chips("Mine", material, Origin::Custom, &facts, None);
    assert!(!chips.empty);
    assert_eq!(chips.mohs, "7.5\u{2013}8");
    // The user's own words keep their case; the leading word still raises the warning.
    assert_eq!(chips.cleavage, "Perfect basal");
    assert!(chips.cleavage_warns);
    let mild = CustomGemData {
        cleavage: Some("Imperfect basal".to_owned()),
        ..CustomGemData::default()
    };
    let facts = GemFacts::for_material("Mine", true, Some(&mild));
    assert!(!gem_chips("Mine", material, Origin::Custom, &facts, None).cleavage_warns);
}

#[test]
fn the_stone_tab_shows_only_a_recorded_custom_system() {
    use pleochroma::optics::materials::CrystalSystem;

    let mut design = EditorState::fresh().design.clone();
    design.material.name = Some("my stone".to_owned());
    let stone = GemMaterial::new_custom("My Stone", 1.62, 0.010, 0.01, [0.1, 0.0, 0.0]);
    assert_eq!(stone.crystal_system, CrystalSystem::Trigonal);
    let mut ctx = RenderContext {
        custom_materials: Arc::new(vec![stone]),
        ..RenderContext::default()
    };
    assert_eq!(
        material_identity(&design, &ctx).0,
        "Not recorded \u{b7} uniaxial (+) \u{b7} custom"
    );
    let data = CustomGemData {
        crystal_system: Some(CrystalSystem::Orthorhombic),
        ..CustomGemData::default()
    };
    ctx.custom_material_gem_data = Arc::new(vec![
        ("MY STONE".to_owned(), data.clone()),
        ("Sapphire".to_owned(), data),
    ]);
    assert_eq!(
        material_identity(&design, &ctx).0,
        "Orthorhombic \u{b7} uniaxial (+) \u{b7} custom"
    );
    design.material.name = Some("Sapphire".to_owned());
    assert_eq!(
        material_identity(&design, &ctx).0,
        "Trigonal \u{b7} uniaxial (\u{2212}) \u{b7} built-in"
    );
}

#[test]
fn the_dispersion_chip_is_the_b_g_figure() {
    let design = EditorState::fresh().design.clone();
    assert_eq!(material_identity(&design, &RenderContext::default()).1, "");
    let (material, _) = material_with_origin("Diamond", &[]).expect("built-in material");
    assert_eq!(dispersion_chip_text(material), "0.044");
}

/// A refresh must not take a slider's value back while its commit is pending, and must
/// apply the design's own effects once nothing is pending; a library design on the viewport
/// is never synced.
#[test]
fn the_design_effects_wait_for_a_pending_edit_and_skip_library_views() {
    let mut design = EditorState::fresh().design.clone();
    design.render_effects = pleochroma_cut_core::StoneRenderEffects::from_render_values(
        pleochroma_cut_core::RenderValues {
            inclusion_sigma_s: 0.5,
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 30.0,
            c_axis_azimuth_deg: 120.0,
            c_axis_second_azimuth_deg: None,
            girdle_frosted: true,
            edge_rounding_radius: 0.01,
        },
    );

    let mut ctx = RenderContext::default();
    assert!(!sync_stone_from_design(&mut ctx, &design, true).effects_applied);
    assert!(!stone_effects::context_matches(
        &ctx,
        &design.render_effects
    ));

    ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
    assert!(!sync_stone_from_design(&mut ctx, &design, false).effects_applied);

    ctx.planes_owner = PlanesOwner::Editor { generation: 1 };
    assert!(sync_stone_from_design(&mut ctx, &design, false).effects_applied);
    assert!(stone_effects::context_matches(&ctx, &design.render_effects));
}
