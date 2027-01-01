//! The Standard Round Brilliant template of `pleochroma-cut-core` as a fixture of the printed
//! views. The template is built into the crate, so unlike the library designs it is always there:
//! the checks that run on a real design run on it whatever the design library holds.

use super::{
    tests::{config, print},
    *,
};
use crate::facet_map::FacetMap;
use pleochroma::geometry::stone_metrics::{SolidStatus, build_solid_mesh};
use pleochroma_cut_core::{AlignedMasts, Design, templates::TEMPLATES};

/// The name of the template of [`template_brilliant`].
pub(super) const TEMPLATE_NAME: &str = "Standard Round Brilliant";

/// The template's closed mesh, the sheet's labels (each facet's tier code alone, as
/// `render_vector_cut_views` passes them) and the print settings with the tier of every facet,
/// as [`super::tests::pentalume`] gives them for a library design.
pub(super) fn template_brilliant() -> (SolidMesh, DiagramStyle, PrintSettings) {
    let spec = TEMPLATES
        .iter()
        .find(|spec| spec.name == TEMPLATE_NAME)
        .expect("the template exists");
    let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    let solved = design.solve().expect("the template solves");
    let SolidStatus::Closed(mesh) = build_solid_mesh(&design.planes_from_solved(&solved)) else {
        panic!("the template closes");
    };
    let map = FacetMap::from_design(
        &design,
        &AlignedMasts::new(&design, &solved).expect("one mast per tier"),
    );
    let facet_labels = (0..map.facet_count())
        .map(|id| {
            map.facet_label(id)
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    let style = DiagramStyle {
        facet_labels,
        ..DiagramStyle::default()
    };
    let print = PrintSettings {
        facet_tiers: (0..map.facet_count()).map(|id| map.tier_of(id)).collect(),
        ..print()
    };
    (mesh, style, print)
}

/// The sheet's frame for the template's 96-tooth gear and eight-fold symmetry.
pub(super) fn template_config() -> DiagramConfig {
    DiagramConfig {
        gear_teeth: 96,
        symmetry_order: 8,
        ..config()
    }
}

/// The fixture is the stone the checks mean: a closed brilliant with a label on every tier, and
/// four views that draw it.
#[test]
fn the_template_fixture_is_a_labelled_round_brilliant() {
    let (mesh, style, print) = template_brilliant();
    assert_ne!(mesh.rings.len(), 0);
    assert_eq!(style.facet_labels.len(), print.facet_tiers.len());
    assert!(
        style
            .facet_labels
            .iter()
            .filter(|text| !text.is_empty())
            .count()
            >= 8,
        "{:?}",
        style.facet_labels
    );
    let views = render_vector_views(&mesh, &template_config(), &style, &print).expect("views");
    assert_eq!(views.len(), 4);
    for view in &views {
        assert!(!view.lines.is_empty(), "{}", view.caption);
        assert!(!view.labels.is_empty(), "{}", view.caption);
    }
}
