//! The open-path notice for a design whose color pattern cannot be applied.

use super::fresh_design;
use crate::material_lookup::{design_pattern_problem, with_pattern_notice};

#[test]
fn the_open_notice_names_the_pattern_problem() {
    use pleochroma_cut_core::material::pattern::{
        PATTERN_FORMAT_VERSION, PatternAxis, TemplateId, template,
    };
    let mut design = fresh_design();
    design.material.name = Some("Sapphire".to_string());
    assert_eq!(
        with_pattern_notice("Opened.", &design),
        ("Opened.".to_string(), false)
    );

    let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    pattern.version = PATTERN_FORMAT_VERSION + 1;
    design.material.color_pattern_override = Some(pattern);
    let problem = design_pattern_problem(&design).expect("the version is refused");
    assert_eq!(
        problem,
        format!(
            "The stone's color pattern cannot be applied (Pattern format {} is not supported by this version); it renders in the material's own color.",
            PATTERN_FORMAT_VERSION + 1
        )
    );
    assert_eq!(
        with_pattern_notice("Opened.", &design),
        (format!("Opened. {problem}"), true)
    );
}
