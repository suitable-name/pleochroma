//! Reviewed handle letters for the uniaxial and biaxial overlays.

pub const DRAWN: &[(&str, &str, &str)] = &[
    (
        "c-axis",
        "apps/pleochroma-web/ui/components/crystal_axis_overlay.slint",
        "letter: root.biaxial ? \"Z (\u{3b3})\" : \"c-axis\";",
    ),
    (
        "Z (\u{3b3})",
        "apps/pleochroma-web/ui/components/crystal_axis_overlay.slint",
        "letter: root.biaxial ? \"Z (\u{3b3})\" : \"c-axis\";",
    ),
    (
        "X (\u{3b1})",
        "apps/pleochroma-web/ui/components/crystal_axis_overlay.slint",
        "letter: \"X (\u{3b1})\";",
    ),
];

#[test]
fn the_handle_letters_are_part_of_both_platform_contracts() {
    use pleochroma_editor::guide::Platform;

    let labels: Vec<_> = DRAWN.iter().map(|row| row.0).collect();
    assert_eq!(labels, ["c-axis", "Z (γ)", "X (α)"]);
    for platform in [Platform::Desktop, Platform::Web] {
        super::check_labels(platform, &labels);
    }
}
