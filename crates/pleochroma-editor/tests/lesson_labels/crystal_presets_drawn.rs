//! Reviewed Crystal Axis preset bindings for the web lesson.

pub const DRAWN: &[(&str, &str, &str)] = &[
    (
        "Best Blue Face-Up",
        "apps/pleochroma-web/ui/editor/stone_axis_card.slint",
        "for name[index] in AxisCardModel.color-labels: PresetButton {",
    ),
    (
        "Violet Face-Up",
        "apps/pleochroma-web/ui/editor/stone_axis_card.slint",
        "for name[index] in AxisCardModel.color-labels: PresetButton {",
    ),
];

#[test]
fn tanzanite_provides_the_reviewed_color_presets() {
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::{StoneRenderEffects, color_presets};
    use pleochroma_editor::crystal_axis::axis_section_with;

    let material = GemMaterial::by_name("Tanzanite").expect("Tanzanite is built in");
    let presets = color_presets(&material);
    let effects = StoneRenderEffects::default();
    let section = axis_section_with(&effects, Some(&material), None, &presets);
    assert!(section.offers.biaxial);
    let labels: Vec<_> = section
        .color_presets
        .iter()
        .map(|preset| preset.id.label())
        .collect();
    let expected: Vec<_> = DRAWN.iter().map(|row| row.0).collect();
    assert_eq!(labels, expected);
}
