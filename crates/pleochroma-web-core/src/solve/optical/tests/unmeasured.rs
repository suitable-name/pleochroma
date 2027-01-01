//! A tilt job whose stone cannot be measured answers a failure that says so, never curves.

use glam::Vec3;
use pleochroma::geometry::tool::ToolPrimitive;

use super::*;
use crate::solve::handle_solve;

const UNMEASURED: &str = "the design has no measurable geometry: no tilt curves";

fn failure(message: &str) -> SolveResponse {
    SolveResponse::AnalysisFailed {
        message: message.to_owned(),
        missing_anchor: false,
    }
}

/// A closed, accepted stone under a tool that removes all of it answers the
/// unmeasured failure through the request the page sends, so the page shows that sentence and
/// no curves. Without the tool the same request gives finite curves. Sending the placeholder
/// curves (the measured check bypassed), or refusing the input with a generic error, fails.
#[test]
fn a_stone_the_tool_carves_away_reports_no_measurable_geometry_and_no_curves() {
    let (spec, _) = scene_of(&template_design(1), MaterialSpec::catalogue("Diamond"));
    let params = TiltParams::from_scene(&spec);
    let tool = [ToolPrimitive::ball(Vec3::ZERO, 50.0)];
    // Premise: nothing about the input is refused, the planes and the tool are sound.
    assert_eq!(validate_tools(&tool), Ok(()));
    assert_ne!(params.planes.len(), 0);

    let carved = handle_solve("", &SolveRequest::tilt(params.clone(), &tool));
    assert_eq!(carved, failure(UNMEASURED));

    let uncut = handle_solve("", &SolveRequest::tilt(params, &[]));
    let SolveResponse::TiltCurves(result) = uncut else {
        panic!("expected tilt curves, got {uncut:?}");
    };
    assert_eq!(result.axes.len(), PROFILE_AZIMUTHS_DEG.len());
    for axis in &result.axes {
        let profile = axis.to_profile().expect("181 points each");
        let curves = profile
            .brilliance
            .iter()
            .chain(&profile.extinction)
            .chain(&profile.windowing);
        assert!(curves.clone().all(|v| v.is_finite()));
        assert_eq!(curves.count(), 3 * 181);
    }
}

/// Invalid input is refused with its own reason, before any sweep.
#[test]
fn a_tilt_job_with_invalid_geometry_names_what_is_wrong_with_it() {
    let (spec, _) = scene_of(&template_design(1), MaterialSpec::catalogue("Diamond"));
    let mut params = TiltParams::from_scene(&spec);
    let bad_tool = [ToolPrimitive::ball(Vec3::ZERO, -1.0)];
    let reason = validate_tools(&bad_tool).expect_err("a negative radius");
    let got = handle_solve("", &SolveRequest::tilt(params.clone(), &bad_tool));
    assert_eq!(got, failure(&reason));
    params.planes.clear();
    let got = handle_solve("", &SolveRequest::tilt(params, &[]));
    assert_eq!(got, failure("the design has no facet planes to measure"));
}
