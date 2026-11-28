//! The appended tail of the scene's wire layout, field by field: engine, effects record, camera
//! roll, camera pan, stone pose, estimator and the material's own inclusions. Each test pins
//! that a layout without the field does not decode and that the field survives postcard and JSON.
//!
//! The byte sizes of the tail come from the named constants of the parent file; the layout
//! itself is `scene::serialize`'s field order.

use super::*;

#[test]
fn v28_appends_engine_and_old_layout_is_refused() {
    use pleochroma::renderer::engine::{RayOptions, RenderEngine};
    let mut scene = sample_scene();
    scene.engine.engine = RenderEngine::RayTraced;
    scene.engine.ray = RayOptions {
        aa_taps: 16,
        fire: false,
    };
    let bytes = postcard::to_allocvec(&scene).unwrap();
    let before_effects = &bytes[..bytes.len() - EFFECTS_TAIL - ROLL_TAIL - AFTER_ROLL_TAIL];
    assert_eq!(&before_effects[before_effects.len() - 3..], &[1, 16, 0]);
    assert_eq!(postcard::from_bytes::<SceneState>(&bytes).unwrap(), scene);
    assert!(
        postcard::from_bytes::<SceneState>(&before_effects[..before_effects.len() - 3]).is_err()
    );
    let mut json = serde_json::to_value(&scene).unwrap();
    json.as_object_mut().unwrap().remove("engine");
    assert_eq!(
        serde_json::from_value::<SceneState>(json).unwrap().engine,
        pleochroma::renderer::engine::EngineSpec::default()
    );
}

/// The effects record sits between the engine and the camera roll. An untouched scene writes
/// exactly the default record, a busy one round-trips, a layout without the record is refused,
/// and a `scene.json` written before the field loads as "no effects".
#[test]
fn v32_appends_the_effects_record_and_old_layouts_are_refused() {
    use pleochroma::optics::{
        inclusions::spec::InclusionSpec,
        raytracer::surface::{FacetSurface, PolishPreset},
    };
    use pleochroma_net::scene::effects::{EdgeSpec, SceneEffects};

    let plain = sample_scene();
    assert!(plain.effects.is_none());
    let plain_bytes = postcard::to_allocvec(&plain).unwrap();
    let default_tail = postcard::to_allocvec(&SceneEffects::default()).unwrap();
    assert_eq!(default_tail.len(), EFFECTS_TAIL);
    assert_eq!(
        &plain_bytes[plain_bytes.len() - EFFECTS_TAIL - ROLL_TAIL - AFTER_ROLL_TAIL
            ..plain_bytes.len() - ROLL_TAIL - AFTER_ROLL_TAIL],
        default_tail
    );
    assert!(
        postcard::from_bytes::<SceneState>(
            &plain_bytes[..plain_bytes.len() - EFFECTS_TAIL - ROLL_TAIL - AFTER_ROLL_TAIL]
        )
        .is_err(),
        "the v31 layout must not decode as a scene"
    );

    let mut busy = sample_scene();
    busy.effects = SceneEffects {
        inclusions: Some(InclusionSpec {
            preset: "Rutile Silk".to_owned(),
            density: 0.5,
            turn_deg: Some(20.0),
            sheen: None,
            color: None,
        }),
        facet_surfaces: vec![FacetSurface::from_preset(PolishPreset::Fine, 0.3).packed(); 4],
        edge: EdgeSpec {
            width: 0.01,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        ..SceneEffects::default()
    };
    let bytes = postcard::to_allocvec(&busy).unwrap();
    assert_eq!(postcard::from_bytes::<SceneState>(&bytes).unwrap(), busy);
    assert!(bytes.len() > plain_bytes.len());

    let mut json = serde_json::to_value(&busy).unwrap();
    json.as_object_mut().unwrap().remove("effects");
    assert!(
        serde_json::from_value::<SceneState>(json)
            .unwrap()
            .effects
            .is_none()
    );
}

/// The worker traces `traced_material()`: the stored material when there are no effects, and
/// the same material with the design's silk when there are.
#[test]
fn traced_material_applies_the_effects_record() {
    use pleochroma::optics::inclusions::spec::InclusionSpec;
    let mut scene = sample_scene();
    scene.material = GemMaterial::sapphire();
    assert!(matches!(
        scene.traced_material(),
        std::borrow::Cow::Borrowed(_)
    ));
    scene.effects.inclusions = Some(InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    });
    assert!(scene.traced_material().inclusions.is_some());
    assert!(scene.material.inclusions.is_none());
}

#[test]
fn camera_roll_round_trips_and_legacy_json_defaults_to_zero() {
    let mut scene = sample_scene();
    scene.camera_roll = std::f32::consts::FRAC_PI_2;
    let bytes = postcard::to_allocvec(&scene).unwrap();
    let decoded: SceneState = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(decoded, scene);
    assert_eq!(
        &bytes[bytes.len() - ROLL_TAIL - AFTER_ROLL_TAIL..bytes.len() - AFTER_ROLL_TAIL],
        &scene.camera_roll.to_le_bytes()
    );
    assert!(
        postcard::from_bytes::<SceneState>(&bytes[..bytes.len() - ROLL_TAIL - AFTER_ROLL_TAIL])
            .is_err()
    );
    let mut json = serde_json::to_value(&scene).unwrap();
    json.as_object_mut().unwrap().remove("camera_roll");
    assert_eq!(
        serde_json::from_value::<SceneState>(json)
            .unwrap()
            .camera_roll,
        0.0
    );
    let mut changed = scene.clone();
    changed.camera_roll = 0.0;
    assert_ne!(changed, scene, "roll changes remote scene identity");
}

/// The camera pan is the eight wire bytes before the pose (two `f32`). A scene without it does not decode,
/// a set pan survives postcard and JSON, a centred one leaves the JSON key out, and JSON without
/// the key reads as centred.
#[test]
fn v43_appends_the_camera_pan_as_the_last_bytes() {
    let plain = sample_scene();
    assert_eq!(plain.camera_pan, [0.0, 0.0]);
    let bytes = postcard::to_allocvec(&plain).unwrap();
    assert!(
        postcard::from_bytes::<SceneState>(&bytes[..bytes.len() - PAN_TAIL - POSE_TAIL]).is_err(),
        "the layout without the pan must not decode as a scene"
    );
    assert!(
        serde_json::to_value(&plain)
            .unwrap()
            .get("camera_pan")
            .is_none(),
        "a centred scene's JSON has no key"
    );

    let mut panned = sample_scene();
    panned.camera_pan = [0.375, -1.25];
    let panned_bytes = postcard::to_allocvec(&panned).unwrap();
    assert_eq!(panned_bytes.len(), bytes.len(), "same layout");
    let pan_end = panned_bytes.len() - POSE_TAIL;
    let tail = &panned_bytes[pan_end - PAN_TAIL..pan_end];
    assert_eq!(&tail[..4], &0.375_f32.to_le_bytes());
    assert_eq!(&tail[4..], &(-1.25_f32).to_le_bytes());
    assert_eq!(
        &panned_bytes[..panned_bytes.len() - PAN_TAIL - POSE_TAIL],
        &bytes[..bytes.len() - PAN_TAIL - POSE_TAIL]
    );
    let decoded: SceneState = postcard::from_bytes(&panned_bytes).unwrap();
    assert_eq!(decoded, panned);
    assert_eq!(decoded.camera_pan[0].to_bits(), 0.375_f32.to_bits());

    let mut json = serde_json::to_value(&panned).unwrap();
    assert!(json.get("camera_pan").is_some());
    assert_eq!(
        serde_json::from_value::<SceneState>(json.clone()).unwrap(),
        panned
    );
    json.as_object_mut().unwrap().remove("camera_pan");
    assert_eq!(
        serde_json::from_value::<SceneState>(json)
            .unwrap()
            .camera_pan,
        [0.0, 0.0],
        "an old scene.json reads as centred"
    );
    assert_ne!(plain, panned, "the pan changes remote scene identity");
}

/// The stone pose is the last twelve wire bytes (three `f32`). A scene without it does not
/// decode, a set pose survives postcard and JSON, an identity one leaves the JSON key out, and
/// JSON without the key reads as identity.
#[test]
fn v44_appends_the_stone_pose_as_the_last_bytes() {
    let plain = sample_scene();
    assert_eq!(plain.stone_pose, [0.0, 0.0, 0.0]);
    let bytes = postcard::to_allocvec(&plain).unwrap();
    assert!(
        postcard::from_bytes::<SceneState>(&bytes[..bytes.len() - POSE_TAIL]).is_err(),
        "the layout without the pose must not decode as a scene"
    );
    assert!(
        serde_json::to_value(&plain)
            .unwrap()
            .get("stone_pose")
            .is_none(),
        "an identity scene's JSON has no key"
    );

    let mut posed = sample_scene();
    posed.stone_pose = [40.0, 135.5, 270.25];
    let posed_bytes = postcard::to_allocvec(&posed).unwrap();
    assert_eq!(posed_bytes.len(), bytes.len(), "same layout");
    let tail = &posed_bytes[posed_bytes.len() - POSE_TAIL..];
    assert_eq!(&tail[..4], &40.0_f32.to_le_bytes());
    assert_eq!(&tail[4..8], &135.5_f32.to_le_bytes());
    assert_eq!(&tail[8..], &270.25_f32.to_le_bytes());
    assert_eq!(
        &posed_bytes[..posed_bytes.len() - POSE_TAIL],
        &bytes[..bytes.len() - POSE_TAIL]
    );
    let decoded: SceneState = postcard::from_bytes(&posed_bytes).unwrap();
    assert_eq!(decoded, posed);
    assert_eq!(decoded.stone_pose[1].to_bits(), 135.5_f32.to_bits());

    let mut json = serde_json::to_value(&posed).unwrap();
    assert!(json.get("stone_pose").is_some());
    assert_eq!(
        serde_json::from_value::<SceneState>(json.clone()).unwrap(),
        posed
    );
    json.as_object_mut().unwrap().remove("stone_pose");
    assert_eq!(
        serde_json::from_value::<SceneState>(json)
            .unwrap()
            .stone_pose,
        [0.0, 0.0, 0.0],
        "an old scene.json reads as identity"
    );
    assert_ne!(plain, posed, "the pose changes remote scene identity");
}

/// A pose is never silently turned into a finite value by the wire: a non-finite component
/// survives the decode untouched, so the worker's validation can refuse it.
#[test]
fn a_non_finite_stone_pose_component_reaches_the_decoder_unchanged() {
    let mut scene = sample_scene();
    scene.stone_pose = [f32::NAN, 10.0, f32::INFINITY];
    let bytes = postcard::to_allocvec(&scene).unwrap();
    let decoded: SceneState = postcard::from_bytes(&bytes).unwrap();
    assert!(decoded.stone_pose[0].is_nan());
    assert_eq!(decoded.stone_pose[1], 10.0);
    assert!(decoded.stone_pose[2].is_infinite());
    assert!(
        decoded.validate().is_err(),
        "and `SceneState::validate` refuses it where the scene is received"
    );
}

/// A custom material's own inclusions (stored families and play-of-color structure) travel in
/// the effects record, because the material's serde bytes skip them. They survive postcard and
/// `scene.json`, and the worker rebuilds a material that scatters like the sender's.
#[test]
fn v34_a_materials_own_inclusions_travel_beside_the_material() {
    use glam::Vec3;
    use pleochroma::optics::inclusions::{
        CrystalDir, CrystalFrame, Family, FamilyKind,
        bragg::{StructureKind, StructureSpec},
    };
    use pleochroma_net::scene::material_inclusions::MaterialInclusions;

    let families = [
        Family {
            kind: FamilyKind::Needle,
            dir: CrystalDir::AlongC,
            sigma: 0.2,
            p: 2,
            lobe: 0.05,
            rho: 0.0,
        },
        Family {
            kind: FamilyKind::Platelet,
            dir: CrystalDir::Tilted {
                tilt_deg: 60.0,
                turn_deg: 30.0,
            },
            sigma: 0.1,
            p: 1,
            lobe: 0.2,
            rho: 0.0,
        },
    ];
    let structure = StructureSpec::default_for("Labradorite").expect("labradorite has a default");
    let local = GemMaterial::new_custom("My Silk", 1.76, 0.018, 0.008, [0.0; 3])
        .with_inclusions(CrystalFrame::new(Vec3::Y, Some(Vec3::X)).resolve(&families))
        .with_structure_spec_as(StructureKind::Labradorite, &structure);
    let local_set = local.inclusions.expect("the custom material carries a set");
    assert_eq!(local_set.families().len(), 2);
    assert!(local_set.structure().is_some());

    let mut scene = sample_scene();
    scene.material = local.clone();
    scene.effects.material_inclusions = MaterialInclusions::of_material(&local);
    assert!(scene.effects.material_inclusions.is_some());
    assert!(!scene.effects.is_none());
    assert!(scene.effects.validate(scene.planes.len()).is_ok());

    let same_scatterers = |traced: &GemMaterial| {
        let rebuilt = traced.inclusions.expect("the worker rebuilds the set");
        assert_eq!(rebuilt.families().len(), local_set.families().len());
        for (a, b) in rebuilt.families().iter().zip(local_set.families()) {
            assert_eq!((a.kind, a.p), (b.kind, b.p));
            assert_eq!((a.sigma, a.lobe, a.rho), (b.sigma, b.lobe, b.rho));
            assert!(
                (a.dir - b.dir).length() < 1e-6,
                "{:?} vs {:?}",
                a.dir,
                b.dir
            );
        }
        assert_eq!(rebuilt.structure(), local_set.structure());
    };

    // Postcard: the material's own bytes drop the set, the record brings it back.
    let bytes = postcard::to_allocvec(&scene).unwrap();
    let decoded: SceneState = postcard::from_bytes(&bytes).unwrap();
    assert!(decoded.material.inclusions.is_none());
    assert_eq!(decoded.effects, scene.effects);
    same_scatterers(&decoded.traced_material());

    // scene.json (a job file): the same.
    let json = serde_json::to_string(&scene).unwrap();
    let from_json: SceneState = serde_json::from_str(&json).unwrap();
    assert_eq!(from_json.effects, scene.effects);
    same_scatterers(&from_json.traced_material());

    // A scene.json written before the field existed reads as "none carried".
    let mut value = serde_json::to_value(&scene).unwrap();
    value["effects"]
        .as_object_mut()
        .unwrap()
        .remove("material_inclusions");
    let old: SceneState = serde_json::from_value(value).unwrap();
    assert!(old.effects.material_inclusions.is_none());
}

/// The estimator is the wire byte before the pan (0 branching, 1 exit collection). A scene
/// without it does not decode, both values round-trip, and JSON writes no key for branching and
/// reads a missing one as branching.
#[test]
fn v42_appends_the_estimator_before_the_pan() {
    use pleochroma::optics::raytracer::Estimator;

    let plain = sample_scene();
    assert_eq!(plain.estimator, Estimator::Branching);
    let bytes = postcard::to_allocvec(&plain).unwrap();
    let estimator_at = bytes.len() - PAN_TAIL - POSE_TAIL - ESTIMATOR_TAIL;
    assert_eq!(bytes[estimator_at], 0);
    assert!(
        postcard::from_bytes::<SceneState>(&bytes[..estimator_at]).is_err(),
        "the layout without the estimator must not decode as a scene"
    );

    let mut collect = sample_scene();
    collect.estimator = Estimator::ExitCollection;
    let collect_bytes = postcard::to_allocvec(&collect).unwrap();
    assert_eq!(collect_bytes.len(), bytes.len(), "same layout");
    assert_eq!(collect_bytes[estimator_at], 1);
    assert_eq!(&collect_bytes[..estimator_at], &bytes[..estimator_at]);
    assert_eq!(
        postcard::from_bytes::<SceneState>(&collect_bytes).unwrap(),
        collect
    );
    assert_eq!(postcard::from_bytes::<SceneState>(&bytes).unwrap(), plain);

    let plain_json = serde_json::to_value(&plain).unwrap();
    assert!(
        plain_json.get("estimator").is_none(),
        "a branching scene's JSON has no key"
    );
    let mut json = serde_json::to_value(&collect).unwrap();
    assert_eq!(json["estimator"], "ExitCollection");
    assert_eq!(
        serde_json::from_value::<SceneState>(json.clone()).unwrap(),
        collect
    );
    json.as_object_mut().unwrap().remove("estimator");
    assert_eq!(
        serde_json::from_value::<SceneState>(json)
            .unwrap()
            .estimator,
        Estimator::Branching,
        "an old scene.json reads as branching"
    );
}
