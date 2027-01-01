//! The Optimize lesson's own run: anchored tiers on the Rich Teaching Design in Quartz.

use crate::solve::{SolveRequest, SolveResponse, design_to_toml, handle_solve};
use pleochroma_cut_core::{
    Edit, FreshDesignSpec, MaterialSelection, PreformSpec, templates::TEMPLATES,
};
use pleochroma_editor::EditorSession;

use super::super::{OptimizeParams, handlers::search_settings};

/// The lesson's design: the Rich Teaching Design in Quartz, as the Optimize lesson starts.
fn rich_session_in_quartz() -> EditorSession {
    let mut session = EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        5,
    );
    let material = TEMPLATES[4].default_material_selection();
    assert_eq!(material.name.as_deref(), Some("Quartz"));
    session
        .apply(Edit::SetMaterial {
            material: Box::new(material),
        })
        .expect("the lesson's material applies");
    session
}

/// Fails when the Retarget search drops the tab's weights, budget, seed or Keep the Design's
/// Look, or widens the girdle band the browser leaves as it is.
#[test]
fn the_retarget_search_takes_the_optimize_tabs_settings() {
    for keep_look in [true, false] {
        let tab = OptimizeParams {
            windowing: 4.0,
            extinction: 2.0,
            tilt_brilliance: 3.0,
            seed: 7,
            max_evaluations: 12,
            keep_look,
            ..OptimizeParams::default()
        };
        let settings = search_settings(&tab);
        assert_eq!(settings.weights, Some(tab.config().weights));
        assert_eq!((settings.seed, settings.evaluations), (7, 12));
        assert_eq!(settings.keep_look, keep_look);
        assert_eq!(settings.girdle, None);
    }
}

#[test]
fn the_lesson_run_turns_anchored_tiers_on_the_rich_design_in_quartz() {
    let mut session = rich_session_in_quartz();
    let toml = design_to_toml(&session.design).expect("encodes");
    let params = OptimizeParams {
        windowing: 4.0,
        extinction: 1.0,
        tilt_brilliance: 1.0,
        yield_weight: 0.0,
        seed: 0,
        max_evaluations: 100,
        polish: true,
        keep_look: false,
        vary_anchored: true,
        ..OptimizeParams::default()
    };
    let response = handle_solve(
        &toml,
        &SolveRequest::Optimize {
            params,
            custom_materials: Vec::new(),
        },
    );
    let SolveResponse::Optimized(data) = response else {
        panic!("expected an optimize result, got {response:?}");
    };
    assert!(
        !data.changes.is_empty(),
        "the lesson's search turns at least one anchored tier"
    );
    let before: Vec<f64> = session
        .design
        .tiers
        .iter()
        .map(|tier| tier.angle_deg)
        .collect();
    let applied = session
        .apply_optimize_outcome(&data.to_outcome())
        .expect("the lesson's result applies");
    assert!(applied > 0);
    assert!(
        session
            .design
            .tiers
            .iter()
            .zip(&before)
            .any(|(tier, angle)| tier.angle_deg != *angle),
        "some tier angle differs from the template's"
    );
}
