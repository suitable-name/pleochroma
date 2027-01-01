//! What counts as a new or a stored color, which stone a target is solved for, and the helpers
//! the color editor's tests share.

use super::*;
use crate::gui::{optics::color_variant_store::hold_saved_variants, window_local};
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    materials::{AbsorptionUnit, variants::VariantProvenance},
};
use pleochroma_cut_ui_units::on_ui_thread;

mod swatch_captions;

/// Shared with the tests of [`super::lch`].
pub(super) const YELLOW: [f32; 3] = [0.2, 0.4, 2.8];

/// Shared with the tests of [`super::lch`].
pub(super) fn sapphire() -> MaterialSelection {
    MaterialSelection {
        name: Some("Sapphire".to_string()),
        specific_gravity_override: Some(4.0),
        refractive_index_override: Some(1.77),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    }
}

/// A solve that never ran the solver: one energy band, the typed `lch`. Shared with the
/// tests of the color editor.
pub(super) fn fake_solve(lch: [f64; 3]) -> LchSolve {
    LchSolve {
        lch,
        path_mm: 10.5,
        delta_e: 0.0,
        reachable: true,
        bands: vec![[460.0, 1500.0, 0.2]],
        swatches: vec![[0.5, 0.5, 0.5]],
    }
}

#[test]
fn a_new_colour_changes_only_the_colour() {
    let before = sapphire();
    let after = recoloured(&before, &ColorChange::Legacy(Some(YELLOW)))
        .expect("a different color is an edit");
    assert_eq!(after.body_color_override, Some(YELLOW));
    assert_eq!(after.name, before.name);
    assert_eq!(after.specific_gravity_override, Some(4.0));
    assert_eq!(after.refractive_index_override, Some(1.77));
}

#[test]
fn material_default_clears_the_colour() {
    let before = sapphire().with_body_color(Some(YELLOW));
    let after =
        recoloured(&before, &ColorChange::Legacy(None)).expect("clearing a color is an edit");
    assert_eq!(after.body_color_override, None);
}

/// The editor solves at the render's face-up path for the stone width.
#[test]
fn the_lch_path_is_the_renders_face_up_path() {
    use pleochroma::{
        cast::f64_to_f32,
        optics::materials::{AbsorptionUnit, variants::face_up_swatch_path},
    };
    for width in [6.0f64, 9.5] {
        let ours = lch_color::face_up_path_mm(Some(width));
        let theirs = face_up_swatch_path(AbsorptionUnit::PerMm, f64_to_f32(width));
        assert!((ours - theirs).abs() < 1e-6, "{width}: {ours} vs {theirs}");
    }
    assert_eq!(
        lch_color::face_up_path_mm(None).to_bits(),
        lch_color::face_up_path_mm(Some(7.0)).to_bits()
    );
}

#[test]
fn a_toolbar_pick_drops_the_lch_editors_bands() {
    let banded = sapphire().with_body_color_bands(
        Some(YELLOW),
        Some(vec![[460.0, 45.0, 0.25]]),
        Some(2.0),
    );
    let after = recoloured(&banded, &ColorChange::Legacy(Some(YELLOW)))
        .expect("dropping the bands is an edit");
    assert_eq!(after.body_color_override, Some(YELLOW));
    assert_eq!(after.body_color_bands_override, None);
    assert_eq!(after.absorption_path_scale_override, None);
    let cleared = recoloured(&banded, &ColorChange::Legacy(None)).expect("clearing is an edit");
    assert_eq!(cleared.body_color_bands_override, None);
}

#[test]
fn the_view_only_color_is_solved_for_the_renders_stone_width() {
    assert!(path_target_uses_render_width(TARGET_VIEW));
    assert!(path_target_uses_render_width(TARGET_DIALOG));
    assert!(
        !path_target_uses_render_width(0),
        "the design target takes the open design's girdle"
    );
    assert!(!path_target_uses_render_width(-1));
}

#[test]
fn only_the_design_target_is_the_designs_own_color() {
    assert!(is_design_target(0));
    assert!(!is_design_target(TARGET_DIALOG));
    assert!(!is_design_target(TARGET_VIEW));
}

/// A number that names no target is the design's own target.
#[test]
fn the_removed_zone_color_target_is_the_design_target_like_any_unknown_one() {
    assert!(is_design_target(3));
    assert!(!path_target_uses_render_width(3));
    assert!(has_axis_rows(3));
}

#[test]
fn an_untouched_open_keeps_the_stored_color_and_every_other_apply_stores_the_solve() {
    let rows = [[62.0, 41.5, 273.25], [55.0, 30.0, 140.0]];
    // Opened here, untouched, a color stored: keep it.
    assert!(apply_keeps_stored(Some(&rows), &rows, true));
    // The user moved a slider or the picker (opened cleared), or a row differs.
    assert!(!apply_keeps_stored(None, &rows, true));
    let moved = [[62.0, 41.5, 273.5], [55.0, 30.0, 140.0]];
    assert!(!apply_keeps_stored(Some(&rows), &moved, true));
    // A design with no stored color takes the first solve even when untouched.
    assert!(!apply_keeps_stored(Some(&rows), &rows, false));
}

#[test]
fn the_color_control_lists_what_the_window_holds() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mine = ColorVariant {
            key: "user.test".to_owned(),
            label: "Mine".to_owned(),
            material: "Sapphire".to_owned(),
            absorption: AbsorptionTensor::isotropic(Vec::new()),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
            provenance: VariantProvenance::User,
        };
        hold_saved_variants(&ui, "Sapphire", vec![mine.clone()]);
        let weak = ui.as_weak();
        assert_eq!(
            listed_variants_of(&weak, "Sapphire"),
            std::slice::from_ref(&mine)
        );
        assert_eq!(listed_variants_of(&weak, "sapphire"), [mine]);
        assert_eq!(listed_variants_of(&weak, "Ruby"), [] as [ColorVariant; 0]);
        drop(ui);
        assert_eq!(listed_variants_of(&weak, "Sapphire"), [] as [ColorVariant; 0]);
        window_local::release_all();
    });
}

#[test]
fn a_variant_counts_as_a_stored_color_and_band_rows_only_on_a_one_color_host() {
    use pleochroma_cut_core::material::VariantChoice;
    let uniaxial = TensorRank::Uniaxial;
    assert!(!design_has_stored_color(&sapphire(), uniaxial));
    assert!(!design_has_stored_color(
        &sapphire().with_body_color(Some(YELLOW)),
        uniaxial
    ));
    let banded =
        sapphire().with_body_color_bands(Some(YELLOW), Some(vec![[460.0, 3000.0, 0.25]]), None);
    // A one-color host keeps its band rows through an untouched open ...
    assert!(design_has_stored_color(&banded, TensorRank::Isotropic));
    // ... a pleochroic host's band rows are a legacy single color that "Convert" replaces.
    assert!(!design_has_stored_color(&banded, uniaxial));
    let variant = sapphire().with_color_variant(Some(VariantChoice {
        key: "custom".to_owned(),
        label: "Custom Color".to_owned(),
        absorption: AbsorptionTensor::uniaxial(Vec::new(), Vec::new()),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    }));
    assert!(design_has_stored_color(&variant, uniaxial));
    assert!(design_has_stored_color(&variant, TensorRank::Isotropic));
}

#[test]
fn the_stone_size_of_a_girdle_and_of_no_girdle() {
    let sized = StoneSize::of_girdle(Some(8.0));
    assert!((sized.width_mm - 8.0).abs() < 1e-12);
    assert!((sized.path_mm - lch_color::face_up_path_mm(Some(8.0))).abs() < 1e-12);
    let unset = StoneSize::of_girdle(None);
    assert!((unset.width_mm - 7.0).abs() < 1e-12);
    assert!((unset.path_mm - lch_color::face_up_path_mm(None)).abs() < 1e-12);
    assert_eq!(StoneSize::of_girdle(Some(0.0)), unset);
}

#[test]
fn a_closed_editor_has_no_rows() {
    let closed = AxisState::closed();
    assert!(closed.lch.is_empty() && closed.solves.is_empty());
    assert!(!closed.host_known);
    assert!(closed.opened.is_none());
    let stone = StoneSize::of_girdle(None);
    assert_eq!(closed.stone_width_mm.to_bits(), stone.width_mm.to_bits());
    assert_eq!(closed.path_mm.to_bits(), stone.path_mm.to_bits());
}

#[test]
fn the_colour_it_already_has_is_not_an_edit() {
    assert!(recoloured(&sapphire(), &ColorChange::Legacy(None)).is_none());
    assert!(
        recoloured(
            &sapphire().with_body_color(Some(YELLOW)),
            &ColorChange::Legacy(Some(YELLOW))
        )
        .is_none()
    );
}
