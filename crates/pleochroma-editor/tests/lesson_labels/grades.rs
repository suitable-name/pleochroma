//! Reviewed bindings for web lesson names in the Surface Finish menu.

pub const GRADE_CAPTIONS: &[(&str, &str, &str)] = &[
    (
        "Ideal",
        "apps/pleochroma-web/src/editor/inspector/surface.rs",
        "set_grade_names",
    ),
    (
        "Commercial",
        "apps/pleochroma-web/src/editor/inspector/surface.rs",
        "set_grade_names",
    ),
    (
        "Prepolish",
        "apps/pleochroma-web/src/editor/inspector/surface.rs",
        "set_grade_names",
    ),
    (
        "Ground (Fine)",
        "apps/pleochroma-web/src/editor/inspector/surface.rs",
        "set_grade_names",
    ),
    (
        "Ground (Coarse)",
        "apps/pleochroma-web/src/editor/inspector/surface.rs",
        "set_grade_names",
    ),
];

#[test]
fn the_surface_finish_menu_offers_the_reviewed_grades() {
    let labels = pleochroma_editor::surface_finish::grade_labels();
    assert_eq!(
        labels,
        [
            "Ideal",
            "Mirror",
            "Fine",
            "Commercial",
            "Prepolish",
            "Ground (Fine)",
            "Ground (Coarse)",
            "Custom",
        ]
    );
    for &(grade, ..) in GRADE_CAPTIONS {
        assert!(
            labels.contains(&grade),
            "missing Surface Finish grade {grade}"
        );
    }
}
