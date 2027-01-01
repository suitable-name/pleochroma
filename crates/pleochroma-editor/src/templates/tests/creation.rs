//! Creating a template in a material whose index is above the one it was designed for.

use super::*;

/// A template created in a higher-index material keeps its angles without running a check: the
/// smaller critical angle asks for no pavilion shift, so the template is used as authored.
#[test]
fn a_template_created_in_a_higher_index_material_keeps_its_angles_without_a_check() {
    use crate::retarget::metrics::reference::count_columns;

    let index = named_template("Standard Round Brilliant");
    let spec = template_spec(index).expect("the brilliant");
    let request = choice(
        index,
        spec.gear_teeth,
        MaterialSelection {
            refractive_index_override: Some(2.60),
            ..MaterialSelection::none()
        },
    );
    let authored =
        EditorSession::try_from_template(spec.fresh_spec(request.material.clone()), index)
            .expect("the brilliant builds")
            .design;
    let (created, count) = count_columns(|| create_from_template(&request));
    let created = created.expect("the template builds");
    assert_eq!(count, 0, "no optical column is traced");
    match &created.adaptation {
        AngleAdaptation::SafeAsAuthored { n_from, n_to } => {
            assert_eq!(*n_from, spec.design_ri);
            assert!((n_to - 2.60).abs() < 1e-12, "n_to {n_to}");
        }
        other => panic!("expected SafeAsAuthored, got {other:?}"),
    }
    assert_eq!(
        created.session.design.tiers, authored.tiers,
        "the template's angles and masts are kept as authored"
    );
}

/// The template's name is the design's title line, so a created design has a title to show
/// and to save with no dialog naming it again.
#[test]
fn a_created_template_carries_its_name_as_the_title_header() {
    for (position, spec) in TEMPLATES.iter().enumerate() {
        let request = choice(
            session_index(position),
            spec.gear_teeth,
            spec.default_material_selection(),
        );
        let created = create_from_template(&request).expect("the default choice builds");
        assert_eq!(
            created
                .session
                .design
                .meta
                .headers
                .first()
                .map(String::as_str),
            Some(spec.name),
            "{}",
            spec.name
        );
    }
}
