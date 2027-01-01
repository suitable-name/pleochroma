//! Effects, pose and color in the exported scene.

use super::*;
use crate::bridge::{
    export_thread::scene_snapshot_inclusions_tests::silky_custom,
    render_thread::{PictureSwitches, ViewFollows},
};
use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::inclusions::{
        InclusionSet,
        bragg::{BraggStructure, StructureSpec},
        spec::InclusionSpec,
    },
};

/// The Stone Shadow toggle reaches the export snapshot, and `stone_shadow_enabled` drops it
/// when the backdrop is As Lit.
#[test]
fn capture_carries_the_stone_shadow_to_the_export() {
    let ctx = Mutex::new(RenderContext::default());
    let capture = || SceneSnapshot::capture(&ctx).expect("the default stone resolves");
    assert!(!capture().stone_shadow_enabled());
    ctx.lock().expect("context").switches.stone_shadow = true;
    assert!(capture().stone_shadow_enabled());
    ctx.lock().expect("context").backdrop = crate::settings::model::Backdrop::AsLit;
    assert!(!capture().stone_shadow_enabled());
}

/// The Tray Reflection reaches the export snapshot, and `effective_tray_reflection` drops it
/// when the backdrop is As Lit.
#[test]
fn capture_carries_the_tray_reflection_to_the_export() {
    let ctx = Mutex::new(RenderContext::default());
    let capture = || SceneSnapshot::capture(&ctx).expect("the default stone resolves");
    assert_eq!(capture().effective_tray_reflection().to_bits(), 0);
    assert!(!capture().tray_reflection_applies());
    ctx.lock().expect("context").tray_reflection = 0.04;
    let on = capture();
    assert_eq!(on.tray.reflection().to_bits(), 0.04f32.to_bits());
    assert_eq!(on.effective_tray_reflection().to_bits(), 0.04f32.to_bits());
    assert!(on.tray_reflection_applies());
    ctx.lock().expect("context").backdrop = crate::settings::model::Backdrop::AsLit;
    assert_eq!(capture().effective_tray_reflection().to_bits(), 0);
    assert!(!capture().tray_reflection_applies());
}

/// A stone that is not closed keeps the toggles for the local matte fallback, but the scenes
/// that leave the program carry the shadow off and the reflection `0`.
#[test]
fn a_stone_that_is_not_closed_sends_no_shadow_and_no_reflection() {
    let degenerate = Mutex::new(RenderContext {
        switches: PictureSwitches {
            stone_shadow: true,
            ..PictureSwitches::default()
        },
        tray_reflection: 0.04,
        active_planes: Arc::new(Vec::new()),
        ..Default::default()
    });
    let open = SceneSnapshot::capture(&degenerate).expect("the default material resolves");
    assert!(!open.tray.stone_closed());
    assert!(open.stone_shadow_enabled(), "the local fallback still asks");
    assert!(
        open.tray_reflection_applies(),
        "the local fallback still asks"
    );
    assert!(!open.remote_stone_shadow());
    assert_eq!(open.remote_tray_reflection().to_bits(), 0);

    let closed = Mutex::new(RenderContext {
        switches: PictureSwitches {
            stone_shadow: true,
            ..PictureSwitches::default()
        },
        tray_reflection: 0.04,
        ..Default::default()
    });
    let closed = SceneSnapshot::capture(&closed).expect("the default material resolves");
    assert!(closed.tray.stone_closed());
    assert!(closed.remote_stone_shadow());
    assert_eq!(closed.remote_tray_reflection().to_bits(), 0.04f32.to_bits());

    // Nothing asked for, nothing looked at: the flag stays `true`.
    let plain = Mutex::new(RenderContext {
        active_planes: Arc::new(Vec::new()),
        ..Default::default()
    });
    let plain = SceneSnapshot::capture(&plain).expect("the default material resolves");
    assert!(plain.tray.stone_closed());
}

/// Every change of the options asks the planes the scene has now, also after a "not closed".
#[test]
fn set_tray_options_judges_the_stone_the_scene_has_now() {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext {
        active_planes: Arc::new(Vec::new()),
        ..Default::default()
    }))
    .expect("the default material resolves");
    let read = |scene: &SceneSnapshot| {
        (
            scene.tray.stone_closed(),
            scene.remote_stone_shadow(),
            scene.remote_tray_reflection().to_bits(),
        )
    };
    scene.set_tray_options(true, 0.04);
    assert_eq!(read(&scene), (false, false, 0));
    scene.active_planes = StandardGemCuts::standard_round_brilliant();
    scene.set_tray_options(true, 0.04);
    assert_eq!(read(&scene), (true, true, 0.04_f32.to_bits()));
    scene.set_tray_options(false, 0.0);
    assert_eq!(read(&scene), (true, false, 0));
}

/// The viewport's pan reaches the export snapshot, and an untouched context captures the
/// centred stone.
#[test]
fn capture_carries_the_camera_pan_into_the_exported_scene() {
    let centred =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("default resolves");
    assert_eq!(centred.camera_pan, [0.0, 0.0]);

    let panned = SceneSnapshot::capture(&Mutex::new(RenderContext {
        camera_pan: [0.4, -0.25],
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(panned.camera_pan, [0.4, -0.25]);
}

/// The app's framing shift (Fit, the framing on load) moves the live picture only: the
/// export's scene keeps the cutter's pan, and the live remote view's scene adds the shift.
#[test]
fn the_framing_shift_reaches_the_live_view_and_never_the_export() {
    let ctx = Mutex::new(RenderContext {
        camera_pan: [0.4, -0.25],
        frame_shift: 0.25,
        ..Default::default()
    });
    let export = SceneSnapshot::capture(&ctx).expect("default resolves");
    assert_eq!(export.camera_pan, [0.4, -0.25]);
    let finished = SceneSnapshot::capture_finished(&ctx, None).expect("default resolves");
    assert_eq!(finished.camera_pan, [0.4, -0.25]);
    let live = SceneSnapshot::capture_live(&ctx).expect("default resolves");
    assert_eq!(live.snapshot.camera_pan, [0.4, -0.5]);
}

/// The export takes the clamped Stone Pose from the context, and an untouched context
/// captures the stone as designed.
#[test]
fn capture_carries_the_stone_pose_into_the_exported_scene() {
    let plain =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("default resolves");
    assert!(plain.stone_pose.is_identity());
    assert!(
        matches!(plain.posed(), Cow::Borrowed(_)),
        "no pose, no copy"
    );

    let pose = StonePose {
        tilt_deg: 60.0,
        turn_deg: 30.0,
        spin_deg: 10.0,
    };
    let posed = SceneSnapshot::capture(&Mutex::new(RenderContext {
        stone_pose: pose,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(posed.stone_pose, pose);
    let beyond = SceneSnapshot::capture(&Mutex::new(RenderContext {
        stone_pose: StonePose {
            tilt_deg: 400.0,
            ..pose
        },
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(beyond.stone_pose.tilt_deg.to_bits(), 180.0f32.to_bits());
}

/// A tilt scene shows the stone as designed.
#[test]
fn clearing_the_stone_pose_gives_the_stone_as_designed() {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext {
        stone_pose: StonePose {
            tilt_deg: 45.0,
            turn_deg: 0.0,
            spin_deg: 0.0,
        },
        ..Default::default()
    }))
    .expect("default resolves");
    assert!(!scene.stone_pose.is_identity());
    scene.clear_stone_pose();
    assert!(scene.stone_pose.is_identity());
    assert!(matches!(scene.posed(), Cow::Borrowed(_)));
}

/// The posed scene holds the turned stone, keeps the finishes and the closed flag, and has no
/// pose left to apply twice.
#[test]
fn a_posed_scene_holds_the_turned_stone_and_no_pose() {
    let pose = StonePose {
        tilt_deg: 90.0,
        turn_deg: 0.0,
        spin_deg: 0.0,
    };
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext {
        stone_pose: pose,
        switches: PictureSwitches {
            girdle_frosted: true,
            ..PictureSwitches::default()
        },
        ..Default::default()
    }))
    .expect("default resolves");
    let posed = scene.posed();
    assert!(matches!(posed, Cow::Owned(_)));
    assert!(posed.stone_pose.is_identity());
    assert_eq!(posed.active_planes.len(), scene.active_planes.len());
    assert_eq!(posed.facet_finishes, scene.facet_finishes, "index-based");
    let r = pose.rotation();
    for (before, after) in scene.active_planes.iter().zip(&posed.active_planes) {
        let expected = r * Vec3::from(before.normal);
        assert!((Vec3::from(after.normal) - expected).length() < 1e-5);
        assert!((after.d - before.d).abs() < 1e-6, "d is kept");
    }
    assert!(
        (posed.material.c_axis - r * scene.material.c_axis).length() < 1e-5,
        "the crystal axis turns with the stone"
    );
    assert_eq!(
        posed.effects.scratch,
        ScratchBasis::new(r * Vec3::Y, r * Vec3::X)
    );
    assert_eq!(scene.stone_pose, pose, "the captured scene is not changed");
}

/// A capture of `ctx` posed about all three angles, and the inclusion set it must trace: that of
/// the stone as designed, turned once.
fn posed_with_silk(mut ctx: RenderContext) -> (SceneSnapshot, InclusionSet) {
    let pose = StonePose {
        tilt_deg: 60.0,
        turn_deg: 30.0,
        spin_deg: 10.0,
    };
    ctx.stone_pose = pose;
    let unposed = SceneSnapshot::capture(&Mutex::new(ctx)).expect("the material resolves");
    let want = unposed
        .traced_material()
        .inclusions
        .expect("inclusions")
        .rotated(pose.rotation());
    (unposed.posed().into_owned(), want)
}

/// The chosen silk is turned with the stone and not applied again.
#[test]
fn a_posed_stone_carries_its_silk_turned_once() {
    let (posed, want) = posed_with_silk(RenderContext {
        material_name: "Sapphire".to_owned(),
        scene_effects: SceneEffects {
            inclusions: Some(InclusionSpec {
                preset: "Fine Silk".to_owned(),
                density: 0.35,
                turn_deg: None,
                sheen: None,
                color: None,
            }),
            inclusion_second_axis: Some([1.0, 0.0, 0.0]),
            ..Default::default()
        },
        ..Default::default()
    });
    assert_eq!(want.families().len(), 3);
    assert_eq!(posed.traced_material().inclusions, Some(want));
    assert!(posed.effects.inclusions.is_none());
    assert!(posed.effects.inclusion_second_axis.is_none());
}

/// The structure keeps the lattice of the turned stone.
#[test]
fn a_posed_stone_carries_its_play_of_color_turned_once() {
    let (posed, want) = posed_with_silk(RenderContext {
        material_name: "Labradorite".to_owned(),
        scene_effects: SceneEffects {
            structure: StructureSpec::default_for("Labradorite"),
            ..Default::default()
        },
        ..Default::default()
    });
    assert!(want.structure().is_some_and(BraggStructure::is_posed));
    assert_eq!(posed.traced_material().inclusions, Some(want));
    assert!(posed.effects.structure.is_none());
}

/// A custom material's own set travels in the turned material only.
#[test]
fn a_posed_stone_takes_its_own_scatterers_with_it() {
    let (posed, want) = posed_with_silk(RenderContext {
        material_override: Some(silky_custom()),
        ..Default::default()
    });
    assert_eq!(want.families().len(), 1);
    assert!(want.structure().is_some());
    assert_eq!(posed.material.inclusions, Some(want));
    assert!(posed.effects.material_inclusions.is_none());
    assert!(matches!(posed.traced_material(), Cow::Borrowed(_)));
}

/// The viewport's surface glare reaches the export snapshot, and the default
/// (`1.0`) is what an untouched context captures.
#[test]
fn capture_carries_the_surface_glare_into_the_exported_scene() {
    let default =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("default resolves");
    assert_eq!(default.surface_glare.to_bits(), 1.0f32.to_bits());

    let dimmed = SceneSnapshot::capture(&Mutex::new(RenderContext {
        surface_glare: 0.25,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(dimmed.surface_glare.to_bits(), 0.25f32.to_bits());
}

/// The viewport's head-shadow radius reaches the export snapshot. The default is 16.
#[test]
fn capture_carries_the_head_shadow_into_the_exported_scene() {
    let default =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("default resolves");
    assert_eq!(default.head_shadow_deg.to_bits(), 16.0f32.to_bits());

    let off = SceneSnapshot::capture(&Mutex::new(RenderContext {
        head_shadow_deg: 0.0,
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(off.head_shadow_deg.to_bits(), 0.0f32.to_bits());
}

/// The girdle-frosted toggle is captured as a resolved per-facet finish list, not
/// a bare `bool`, so `run_export`/`render_batch` need no further classification.
#[test]
fn capture_carries_the_girdle_frosted_setting_into_the_exported_scene() {
    let off = SceneSnapshot::capture(&Mutex::new(RenderContext {
        switches: PictureSwitches {
            girdle_frosted: false,
            ..PictureSwitches::default()
        },
        ..Default::default()
    }))
    .expect("default resolves");
    assert!(
        off.facet_finishes.is_empty(),
        "the off position must carry no per-facet finish data"
    );

    let on = SceneSnapshot::capture(&Mutex::new(RenderContext {
        switches: PictureSwitches {
            girdle_frosted: true,
            ..PictureSwitches::default()
        },
        ..Default::default()
    }))
    .expect("default resolves");
    assert_eq!(
        on.facet_finishes,
        girdle_facet_finishes(&RenderContext::default().active_planes),
        "the on position must carry the same classification the live viewport uses"
    );
}

/// A finished stone handed to `capture_finished` replaces the context's planes and
/// tools -- and the derived frosted-girdle list follows it -- while an empty one (a
/// design that did not solve) leaves the context's own stone alone.
#[test]
fn capture_finished_draws_the_substitute_stone_and_ignores_an_empty_one() {
    let ctx = Mutex::new(RenderContext {
        switches: PictureSwitches {
            girdle_frosted: true,
            ..PictureSwitches::default()
        },
        ..Default::default()
    });
    let own = ctx.lock().unwrap().active_planes.to_vec();
    assert!(own.len() > 4);
    let finished = StoneGeometryBuf {
        planes: own[..4].to_vec(),
        tools: Vec::new(),
        placements: Vec::new(),
        frosted: Vec::new(),
        preform_plane_count: 0,
    };

    let swapped = SceneSnapshot::capture_finished(&ctx, Some(&finished)).expect("resolves");
    assert_eq!(swapped.active_planes, finished.planes);
    assert_eq!(
        swapped.facet_finishes,
        girdle_facet_finishes(&finished.planes),
        "the girdle classification describes the substitute stone"
    );

    let empty = StoneGeometryBuf {
        planes: Vec::new(),
        tools: Vec::new(),
        placements: Vec::new(),
        frosted: Vec::new(),
        preform_plane_count: 0,
    };
    let kept = SceneSnapshot::capture_finished(&ctx, Some(&empty)).expect("resolves");
    assert_eq!(kept.active_planes, own);
    let plain = SceneSnapshot::capture_finished(&ctx, None).expect("resolves");
    assert_eq!(plain.active_planes, own);
}

/// A ground word stays, every other word becomes ideal, and a list without a ground word is
/// empty.
#[test]
fn only_ground_words_survive_and_a_list_without_any_is_empty() {
    let ground = FacetSurface::ground(0.3, 1.0).packed();
    let turned = FacetSurface::ground(0.5, 2.0)
        .with_custom_angle(30.0)
        .packed();
    let frosted = FacetSurface::frosted().packed();
    let polished = FacetSurface::polished(50.0, 1.0).packed();
    assert_ne!(polished, 0);
    assert!(!FacetSurface::from_packed(polished).is_ground());
    assert_eq!(frosted, 1);

    let rows: [(Vec<u32>, Vec<u32>); 6] = [
        (vec![], vec![]),
        (vec![0, 0], vec![]),
        (vec![polished, 0], vec![]),
        (vec![ground, polished, 0], vec![ground, 0, 0]),
        (vec![polished, turned, frosted], vec![0, turned, 1]),
        (vec![ground], vec![ground]),
    ];
    for (input, expected) in rows {
        assert_eq!(ground_words(input), expected);
    }
}

/// The render physics follow the engine the scene is rendered with, not the one the view
/// shows: a Ray-Traced capture holds the ground facet words alone, whoever owns the planes,
/// and a Path-Traced capture holds everything.
#[test]
fn a_ray_traced_capture_keeps_the_ground_facets_and_nothing_else() {
    use crate::bridge::render_thread::PlanesOwner;
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    use pleochroma_net::scene::effects::EdgeSpec;

    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 1,
            fire: false,
        },
    };
    let path = EngineSpec::default();
    let count = RenderContext::default().active_planes.len();
    assert!(count > 2);
    let ground = FacetSurface::ground(0.3, 1.0).packed();
    let polished = FacetSurface::polished(50.0, 1.0).packed();
    let edge = EdgeSpec {
        width: 0.02,
        alpha: 0.4,
        halo_rq_nm: 0.0,
    };
    let words = |first: u32| {
        let mut words = vec![0_u32; count];
        words[0] = first;
        words[1] = polished;
        words
    };
    let context = |view: EngineSpec, first: u32, owner: PlanesOwner| {
        Mutex::new(RenderContext {
            engine: view,
            planes_owner: owner,
            scene_effects: SceneEffects {
                facet_surfaces: words(first),
                edge,
                ..SceneEffects::default()
            },
            ..Default::default()
        })
    };
    assert!(
        !SceneEffects {
            edge,
            ..SceneEffects::default()
        }
        .is_none()
    );
    let kept = {
        let mut kept = vec![0_u32; count];
        kept[0] = ground;
        SceneEffects {
            facet_surfaces: kept,
            ..SceneEffects::default()
        }
    };
    let builtin = PlanesOwner::Builtin;
    let for_engine = |ctx: &Mutex<RenderContext>, engine: EngineSpec| {
        SceneSnapshot::capture_finished_for_engine(ctx, None, engine).expect("resolves")
    };
    let plain = |ctx: &Mutex<RenderContext>| {
        SceneSnapshot::capture_finished(ctx, None).expect("resolves")
    };

    let other_engine = for_engine(&context(path, ground, builtin), ray);
    let followed = plain(&context(ray, ground, builtin));
    let job = for_engine(
        &context(path, ground, PlanesOwner::Job { job_id: 7 }),
        ray,
    );
    for snapshot in [other_engine, followed, job] {
        assert_eq!(snapshot.engine, ray);
        assert_eq!(snapshot.effects, kept);
    }
    let no_ground = for_engine(&context(path, polished, builtin), ray);
    assert!(no_ground.effects.is_none());
    let from_ray_view = for_engine(&context(ray, ground, builtin), path);
    assert_eq!(from_ray_view.engine, path);
    assert_eq!(from_ray_view.effects.facet_surfaces, words(ground));
    assert_eq!(from_ray_view.effects.edge, edge);
    let unchanged = plain(&context(path, ground, builtin));
    assert_eq!(unchanged.effects.facet_surfaces, words(ground));
    assert_eq!(unchanged.effects.edge, edge);
}

/// A finished stone takes its ground words from the whole stone's table, not from the view's
/// own list.
#[test]
fn a_finished_stone_brings_its_own_ground_words_into_a_ray_capture() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};

    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 1,
            fire: false,
        },
    };
    let ground = FacetSurface::ground(0.3, 1.0).packed();
    let polished = FacetSurface::polished(50.0, 1.0).packed();
    let own = RenderContext::default().active_planes.to_vec();
    assert!(own.len() > 4);
    let context = |table: Vec<(GpuFacetPlane, u32)>| {
        let mut view = vec![0_u32; own.len()];
        view[0] = ground;
        Mutex::new(RenderContext {
            surface_table: table,
            scene_effects: SceneEffects {
                facet_surfaces: view,
                ..SceneEffects::default()
            },
            ..Default::default()
        })
    };
    let finished = StoneGeometryBuf {
        planes: own[..4].to_vec(),
        tools: Vec::new(),
        placements: Vec::new(),
        frosted: Vec::new(),
        preform_plane_count: 0,
    };
    let capture = |ctx: &Mutex<RenderContext>, engine: EngineSpec| {
        SceneSnapshot::capture_finished_for_engine(ctx, Some(&finished), engine).expect("resolves")
    };
    let table = || vec![(own[1], ground), (own[2], polished)];

    let marked = capture(&context(table()), ray);
    assert_eq!(marked.effects.facet_surfaces, vec![0, ground, 0, 0]);
    assert_eq!(marked.active_planes, finished.planes);
    let path = capture(&context(table()), EngineSpec::default());
    assert_eq!(path.effects.facet_surfaces, vec![0, ground, polished, 0]);
    let polished_only = capture(&context(vec![(own[2], polished)]), ray);
    assert!(polished_only.effects.is_none());
    let empty_table = capture(&context(Vec::new()), ray);
    assert!(empty_table.effects.is_none());
}

/// The design's frosted planes reach the export as `Frosted` finishes on exactly those
/// planes -- the live viewport's list for the context's own stone, the finished stone's
/// own for a substitute -- and a design without frosting still carries none.
#[test]
fn capture_carries_the_authored_frosting_into_the_exported_scene() {
    let ctx = Mutex::new(RenderContext {
        active_frosted: Arc::new(vec![2, 5]),
        ..Default::default()
    });
    let planes = ctx.lock().unwrap().active_planes.to_vec();
    let scene = SceneSnapshot::capture(&ctx).expect("default resolves");
    assert_eq!(scene.facet_finishes.len(), planes.len());
    for (index, finish) in scene.facet_finishes.iter().enumerate() {
        let expected = if index == 2 || index == 5 {
            FacetFinish::Frosted
        } else {
            FacetFinish::Polished
        };
        assert_eq!(*finish, expected, "plane {index}");
    }

    let finished = StoneGeometryBuf {
        planes: planes[..8].to_vec(),
        tools: Vec::new(),
        placements: Vec::new(),
        frosted: vec![1],
        preform_plane_count: 0,
    };
    let swapped = SceneSnapshot::capture_finished(&ctx, Some(&finished)).expect("resolves");
    assert_eq!(
        swapped.facet_finishes,
        facet_finishes_with_frosted(&finished.planes, false, &[1]),
        "the substitute stone's own frosting wins over the context's"
    );

    let plain =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("default resolves");
    assert_eq!(
        plain.facet_finishes,
        [] as [pleochroma::optics::raytracer::FacetFinish; 0]
    );
}

/// A design's color variant is resolved into the context's `material_override`: the species
/// stays and the absorption tensor is the variant's. The export receives the whole per-axis
/// tensor and unit from this capture.
#[test]
fn capture_carries_a_design_color_variant_into_the_exported_scene() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };

    let tensor = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(550.0, 40.0, 0.35)],
        vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
    );
    let recolored =
        GemMaterial::sapphire().with_color_variant_tensor(tensor.clone(), AbsorptionUnit::PerMm);
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: "Sapphire".to_string(),
        material_override: Some(recolored),
        ..Default::default()
    }))
    .expect("Sapphire resolves");

    assert_eq!(scene.material.name, "Sapphire");
    assert_eq!(scene.material.absorption, tensor);
    assert_ne!(
        scene.material.absorption,
        GemMaterial::sapphire().absorption
    );
    assert_eq!(scene.material.absorption_unit, AbsorptionUnit::PerMm);
    assert!(
        scene.material.absorption.is_pleochroic,
        "the variant keeps its own per-axis sets"
    );
    assert_eq!(
        scene.material.dispersion,
        GemMaterial::sapphire().dispersion,
        "only the absorption changed"
    );
}

/// The picture toolbar's view-only color must reach the export, and the tilt video and
/// remote workers with it. It stays out while the linked open design supplies the color.
#[test]
fn capture_carries_the_view_only_colour_into_the_exported_scene() {
    use crate::bridge::render_thread::{PlanesOwner, ViewColor};

    let yellow = [0.2f32, 0.4, 2.8];
    let capture = |view_body_color, planes_owner, material_linked| {
        SceneSnapshot::capture(&Mutex::new(RenderContext {
            material_name: "Sapphire".to_string(),
            view_body_color,
            planes_owner,
            follows: ViewFollows {
                material_linked,
                ..ViewFollows::default()
            },
            ..Default::default()
        }))
        .expect("Sapphire resolves")
    };

    let plain = capture(None, PlanesOwner::Builtin, false);
    assert_eq!(
        plain.material.absorption,
        GemMaterial::sapphire().absorption
    );

    let tinted = capture(
        Some(ViewColor::triple_only(yellow)),
        PlanesOwner::Builtin,
        false,
    );
    assert_eq!(tinted.material.name, "Sapphire");
    assert_eq!(
        tinted.material.absorption,
        GemMaterial::sapphire().with_body_color(yellow).absorption,
        "the chosen color must reach the exported scene"
    );
    assert_eq!(tinted.material.dispersion, plain.material.dispersion);

    // The L*C*h editor's band rows travel in the same recolored material (the remote
    // workers receive it as it is), per millimetre and sized to the stone.
    let rows = vec![[460.0f32, 45.0, 0.25]];
    let banded = capture(
        Some(ViewColor {
            triple: yellow,
            bands: Some(rows.clone()),
            variant: None,
        }),
        PlanesOwner::Builtin,
        false,
    );
    assert_eq!(
        banded.material.absorption,
        GemMaterial::sapphire()
            .with_body_color_bands(&rows, 1.0)
            .absorption,
        "the band rows must reach the exported scene"
    );
    assert_eq!(
        banded.material.absorption_unit,
        pleochroma::optics::materials::AbsorptionUnit::PerMm
    );

    let design_driven = capture(
        Some(ViewColor::triple_only(yellow)),
        PlanesOwner::Editor { generation: 1 },
        true,
    );
    assert_eq!(
        design_driven.material.absorption, plain.material.absorption,
        "while the linked open design drives the color, the view setting stays out"
    );
}
