//! Tests of the Crystal Axis and Second Axis of a web render.
//!
//! The linked design's own effects win over the per-user setting, the per-user setting applies to
//! an unlinked render, and a render with no Second Axis gets the Crystal Axis alone.

use super::*;
use glam::Vec3;
use pleochroma_cut_core::CrystalOrientation;

/// The Second Axis of `(tilt, azimuth, turn)` as the render sends it, built from the canonical
/// axis line.
fn alpha_of(tilt: f64, azimuth: f64, turn: f64) -> Option<[f32; 3]> {
    CrystalOrientation::from_angles(tilt, azimuth, Some(turn))
        .alpha()
        .map(|alpha| alpha.to_array())
}

/// Whether two optional directions are the same LINE (alpha has no sign).
fn same_line(a: Option<[f32; 3]>, b: Option<[f32; 3]>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Vec3::from_array(a).dot(Vec3::from_array(b)).abs() > 1.0 - 1e-5,
        (a, b) => a == b,
    }
}

fn design_with(effects: StoneRenderEffects) -> Design {
    design_of("Tanzanite", effects)
}

fn design_of(name: &str, effects: StoneRenderEffects) -> Design {
    let mut design = pleochroma_editor::EditorSession::fresh().design;
    design.material.name = Some(name.to_string());
    design.render_effects = effects;
    design
}

fn axis_effects(tilt: f64, azimuth: f64, second: Option<f64>) -> StoneRenderEffects {
    StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: azimuth,
        c_axis_second_azimuth_deg: second,
        ..StoneRenderEffects::default()
    }
}

/// A per-user axis that no design below shares, so a mix-up shows.
fn user_axis() -> RenderSettings {
    RenderSettings {
        axis: AxisSwitches {
            c_axis_override: true,
            c_axis_second_on: true,
            show_crystal_axis: false,
        },
        c_axis_tilt_deg: 10.0,
        c_axis_azimuth_deg: 20.0,
        c_axis_second_deg: 99.0,
        ..RenderSettings::default()
    }
}

#[test]
fn a_linked_designs_axis_wins_over_the_per_user_setting() {
    let design = design_with(axis_effects(40.0, 100.0, Some(37.0)));
    let material = render_material(&user_axis(), Some(&design), &[]).expect("resolves");
    let overrides = user_axis().material_overrides_for(&material);
    let gamma = c_axis_from_angles(40.0, 100.0);
    assert_eq!(overrides.c_axis_override, Some(gamma.to_array()));
    assert!(same_line(
        overrides.c_axis_second,
        alpha_of(40.0, 100.0, 37.0)
    ));
}

#[test]
fn the_second_axis_is_the_same_line_for_either_end_of_the_axis() {
    // At tilt 90 an azimuth of 200 is the axis line of azimuth 20: the turn means the same
    // direction on both.
    let (_, high) = axis::axis_pair(true, 90.0, 200.0, Some(30.0));
    let (_, low) = axis::axis_pair(true, 90.0, 20.0, Some(30.0));
    assert!(same_line(high, low), "{high:?} vs {low:?}");
}

#[test]
fn a_linked_design_without_an_axis_traces_the_material_as_cut() {
    // The design's override is off: the per-user axis is not applied while linked.
    let design = design_with(StoneRenderEffects::default());
    let material = render_material(&user_axis(), Some(&design), &[]).expect("resolves");
    let overrides = user_axis().material_overrides_for(&material);
    assert_eq!(overrides.c_axis_override, None);
    assert_eq!(overrides.c_axis_second, None);
}

#[test]
fn a_design_axis_without_a_turn_sends_no_second_axis() {
    let design = design_with(axis_effects(90.0, 0.0, None));
    let material = render_material(&user_axis(), Some(&design), &[]).expect("resolves");
    let overrides = user_axis().material_overrides_for(&material);
    assert_eq!(
        overrides.c_axis_override,
        Some(c_axis_from_angles(90.0, 0.0).to_array())
    );
    assert_eq!(overrides.c_axis_second, None);
}

#[test]
fn an_unlinked_render_uses_the_per_user_axis_and_second_axis() {
    let settings = RenderSettings {
        link_material: false,
        ..user_axis()
    };
    let design = design_with(axis_effects(40.0, 100.0, Some(37.0)));
    let material = render_material(&settings, Some(&design), &[]).expect("resolves");
    assert_eq!(material.linked_effects, None);
    let overrides = settings.material_overrides_for(&material);
    let gamma = c_axis_from_angles(10.0, 20.0);
    assert_eq!(overrides.c_axis_override, Some(gamma.to_array()));
    assert!(same_line(
        overrides.c_axis_second,
        alpha_of(10.0, 20.0, 99.0)
    ));
}

#[test]
fn the_per_user_second_axis_needs_its_switch_and_an_axis() {
    // Switch off: no Second Axis.
    let mut off = user_axis();
    off.axis.c_axis_second_on = false;
    assert_eq!(off.material_overrides(0.0).c_axis_second, None);
    // No Crystal Axis: no Second Axis either.
    let mut no_axis = user_axis();
    no_axis.axis.c_axis_override = false;
    let none = no_axis.material_overrides(0.0);
    assert_eq!((none.c_axis_override, none.c_axis_second), (None, None));
}

#[test]
fn the_second_axis_turn_is_clamped_to_a_half_turn() {
    let wild = RenderSettings {
        c_axis_second_deg: 400.0,
        ..RenderSettings::default()
    }
    .sanitized();
    assert_eq!(wild.c_axis_second_deg, 180.0);
    let not_a_number = RenderSettings {
        c_axis_second_deg: f32::NAN,
        ..RenderSettings::default()
    }
    .sanitized();
    assert_eq!(not_a_number.c_axis_second_deg, 0.0);
}

#[test]
fn only_a_biaxial_material_offers_a_second_axis() {
    let unlinked = |name: &str| RenderSettings {
        material: name.to_string(),
        link_material: false,
        ..RenderSettings::default()
    };
    assert!(render_material_is_biaxial(
        &unlinked("Tanzanite"),
        None,
        &[]
    ));
    assert!(!render_material_is_biaxial(
        &unlinked("Sapphire"),
        None,
        &[]
    ));
    assert!(!render_material_is_biaxial(&unlinked("Diamond"), None, &[]));
    assert!(!render_material_is_biaxial(
        &unlinked("Unobtainium"),
        None,
        &[]
    ));
    // Linked: the design's material decides, not the header's.
    let design = design_with(StoneRenderEffects::default());
    let linked = RenderSettings {
        material: "Diamond".to_string(),
        link_material: true,
        ..RenderSettings::default()
    };
    assert!(render_material_is_biaxial(&linked, Some(&design), &[]));
}

#[test]
fn an_older_payload_without_the_second_axis_loads_with_it_off() {
    let payload =
        SessionPayload::from_json(r#"{"render":{"c_axis_override":true,"c_axis_tilt_deg":30.0}}"#)
            .expect("parses");
    assert!(!payload.render.axis.c_axis_second_on);
    assert_eq!(payload.render.c_axis_second_deg, 0.0);
}

/// The switches grouped in `AxisSwitches` and
/// `LightSwitches` keep their own keys beside the other settings, so a stored payload reads
/// back. Fails when a group is written as a nested object or its keys are not read.
#[test]
fn the_grouped_switches_keep_their_flat_keys_in_the_payload() {
    let stored = concat!(
        r#"{"render":{"c_axis_override":true,"c_axis_second_on":true,"#,
        r#""show_crystal_axis":true,"ray_fire":false,"use_hdr":false,"#,
        r#""hdr_follows_camera":true}}"#
    );
    let payload = SessionPayload::from_json(stored).expect("parses");
    assert_eq!(
        payload.render.axis,
        AxisSwitches {
            c_axis_override: true,
            c_axis_second_on: true,
            show_crystal_axis: true,
        }
    );
    assert_eq!(
        payload.render.light,
        LightSwitches {
            ray_fire: false,
            use_hdr: false,
            hdr_follows_camera: true,
        }
    );
    let written: serde_json::Value =
        serde_json::from_str(&payload.to_json().expect("writes")).expect("is JSON");
    let render = &written["render"];
    for (key, value) in [
        ("c_axis_override", true),
        ("c_axis_second_on", true),
        ("show_crystal_axis", true),
        ("ray_fire", false),
        ("use_hdr", false),
        ("hdr_follows_camera", true),
    ] {
        assert_eq!(render[key], serde_json::Value::Bool(value), "{key}");
    }
    assert!(render.get("axis").is_none() && render.get("light").is_none());
}

#[test]
fn the_shown_axes_follow_the_link() {
    // Linked: the design's own axis. Tilt 90 at azimuth 0 is the X line, 90 degrees from the
    // table normal.
    let sapphire = design_of("Sapphire", axis_effects(90.0, 0.0, None));
    let linked = RenderSettings {
        link_material: true,
        material: "Diamond".to_string(),
        ..RenderSettings::default()
    };
    let axes = axis::shown_axes(&linked, &sapphire, &[]).expect("a sapphire has an axis");
    assert!(
        axes.gamma.dot(Vec3::X).abs() > 1.0 - 1e-6,
        "{:?}",
        axes.gamma
    );
    assert_eq!(axis::axis_angle_text(Some(&axes)), "90°");

    // Unlinked: the Render Settings' material with the user's override at tilt 0 (the table
    // normal), not the design's axis.
    let unlinked = RenderSettings {
        link_material: false,
        material: "Sapphire".to_string(),
        axis: AxisSwitches {
            c_axis_override: true,
            ..AxisSwitches::default()
        },
        c_axis_tilt_deg: 0.0,
        c_axis_azimuth_deg: 0.0,
        ..RenderSettings::default()
    };
    let axes = axis::shown_axes(&unlinked, &sapphire, &[]).expect("a sapphire has an axis");
    assert_eq!(axis::axis_angle_text(Some(&axes)), "0°");

    // Sapphire at tilt 0 doubles: the material is anisotropic, even though the two images
    // nearly coincide looking down the axis. A linked Sapphire design does too.
    assert!(axis::doubling_shown(&unlinked, Some(&sapphire), &[]));
    let flat = design_of("Sapphire", axis_effects(0.0, 0.0, None));
    assert!(axis::doubling_shown(&linked, Some(&flat), &[]));
    let axes = axis::shown_axes(&linked, &flat, &[]).expect("a sapphire has an axis");
    assert_eq!(axis::axis_angle_text(Some(&axes)), "0°");

    // Diamond is isotropic: no axes, no Axis text and no Doubling figure.
    let diamond = design_of("Diamond", StoneRenderEffects::default());
    assert!(axis::shown_axes(&linked, &diamond, &[]).is_none());
    assert!(!axis::doubling_shown(&linked, Some(&diamond), &[]));
    // Unlinked, the Render Settings' material decides: an unlinked Diamond picture shows no
    // axis and no Doubling even over a Sapphire design.
    let diamond_settings = RenderSettings {
        material: "Diamond".to_string(),
        ..unlinked
    };
    assert!(axis::shown_axes(&diamond_settings, &sapphire, &[]).is_none());
    assert!(!axis::doubling_shown(
        &diamond_settings,
        Some(&sapphire),
        &[]
    ));
    assert_eq!(axis::axis_angle_text(None), "");
}

/// The Solid and Diagram views own the design's axis, whatever the
/// unlinked render traces. Fails when the design views read the Render Settings' material.
#[test]
fn the_design_views_keep_the_designs_axis_under_an_unlinked_render() {
    let sapphire = design_of("Sapphire", axis_effects(90.0, 0.0, None));
    let diamond = design_of("Diamond", StoneRenderEffects::default());
    let unlinked = |material: &str| RenderSettings {
        link_material: false,
        material: material.to_string(),
        ..RenderSettings::default()
    };
    let owned = axis::AxisOwner::Design
        .axes(&unlinked("Diamond"), &sapphire, &[])
        .expect("the sapphire design has an axis");
    assert!(
        owned.gamma.dot(Vec3::X).abs() > 1.0 - 1e-6,
        "{:?}",
        owned.gamma
    );
    assert!(
        axis::AxisOwner::Picture
            .axes(&unlinked("Diamond"), &sapphire, &[])
            .is_none()
    );
    // The other way round: no handle on an isotropic design, however the picture is traced.
    assert!(
        axis::AxisOwner::Design
            .axes(&unlinked("Sapphire"), &diamond, &[])
            .is_none()
    );
    assert!(
        axis::AxisOwner::Picture
            .axes(&unlinked("Sapphire"), &diamond, &[])
            .is_some()
    );
}

#[test]
fn the_traced_material_and_effects_follow_the_link() {
    let sapphire = design_of("Sapphire", axis_effects(40.0, 100.0, Some(37.0)));
    let linked = RenderSettings {
        link_material: true,
        material: "Diamond".to_string(),
        axis: AxisSwitches {
            c_axis_override: true,
            ..AxisSwitches::default()
        },
        c_axis_tilt_deg: 10.0,
        ..RenderSettings::default()
    };
    // Linked: the design's material and its own effects.
    assert_eq!(
        axis::shown_material(&linked, Some(&sapphire), &[]).map(|gem| gem.name),
        Some("Sapphire".to_string())
    );
    let traced = axis::traced_effects(&linked, &sapphire);
    assert_eq!(
        (traced.c_axis_tilt_deg, traced.c_axis_azimuth_deg),
        (40.0, 100.0)
    );
    assert_eq!(traced.c_axis_second_azimuth_deg, Some(37.0));

    // Unlinked: the Render Settings' material, and the design's effects with the Render
    // Settings' axis, as `material_overrides_for` builds the render's overrides.
    let unlinked = RenderSettings {
        link_material: false,
        material: "Topaz".to_string(),
        axis: AxisSwitches {
            c_axis_override: true,
            c_axis_second_on: true,
            show_crystal_axis: false,
        },
        c_axis_tilt_deg: 10.0,
        c_axis_azimuth_deg: 20.0,
        c_axis_second_deg: 99.0,
        ..RenderSettings::default()
    };
    assert_eq!(
        axis::shown_material(&unlinked, Some(&sapphire), &[]).map(|gem| gem.name),
        Some("Topaz".to_string())
    );
    let traced = axis::traced_effects(&unlinked, &sapphire);
    assert!(traced.c_axis_override_enabled);
    assert_eq!(
        (traced.c_axis_tilt_deg, traced.c_axis_azimuth_deg),
        (10.0, 20.0)
    );
    assert_eq!(traced.c_axis_second_azimuth_deg, Some(99.0));
    assert_eq!(
        traced.inclusion_sigma_s,
        sapphire.render_effects.inclusion_sigma_s
    );
}
