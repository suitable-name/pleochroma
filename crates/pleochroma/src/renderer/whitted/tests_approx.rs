//! What the Ray-Traced engine renders, approximates or leaves out of a scene, and how
//! the caller learns it.

use super::{
    WhittedApproximation, WhittedPrep, approximation_notice, approximations, merged_finishes,
};
use crate::{
    geometry::GpuFacetPlane,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish,
            surface::{FacetSurface, SurfaceScene},
        },
    },
    renderer::{engine::RayOptions, env_map::EnvironmentMap, frame_scene::FrameScene},
};
use glam::Vec3;

fn frame<'a>(
    camera: &'a Camera,
    material: &'a GemMaterial,
    planes: &'a [GpuFacetPlane],
    finishes: &'a [FacetFinish],
    environment: EnvironmentSource<'a>,
) -> FrameScene<'a> {
    FrameScene {
        camera,
        width: 1,
        height: 1,
        planes,
        facet_finishes: finishes,
        material,
        max_bounces: 12,
        environment,
    }
}

fn cube() -> Vec<GpuFacetPlane> {
    [
        (Vec3::X, -0.5),
        (Vec3::NEG_X, -0.5),
        (Vec3::Y, -0.5),
        (Vec3::NEG_Y, -0.5),
        (Vec3::Z, -0.5),
        (Vec3::NEG_Z, -0.5),
    ]
    .map(|(normal, d)| GpuFacetPlane::new(normal, d))
    .to_vec()
}

/// The approximation list names what the engine leaves out and stays empty for a scene it
/// shows completely; a zoned stone is rendered by zone and lists nothing for its zones.
/// Dropping the inclusions, scattering, double refraction or edge rounding check from `approximations` fails
/// its exact single-feature case.
#[test]
fn the_approximation_list_names_what_the_engine_leaves_out() {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let map = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    let clear = GemMaterial::new_custom("clear", 1.57, 0.0, 0.0, [0.0; 3]);
    let clear_frame = frame(&camera, &clear, &[], &[], EnvironmentSource::hdr(&map));
    assert_eq!(
        approximations(&clear, &SurfaceScene::IDEAL),
        [] as [WhittedApproximation; 0]
    );

    let ametrine = GemMaterial::by_name("Ametrine").expect("zoned built-in");
    assert!(ametrine.zoning.is_some());
    let zoned_frame = frame(&camera, &ametrine, &[], &[], EnvironmentSource::hdr(&map));
    let prep = WhittedPrep::new(&zoned_frame, Fluorescence::none(), RayOptions::default())
        .expect("a zoned stone is prepared");
    assert!(prep.zoned.is_some(), "the zones reach the chain");
    let listed = approximations(&ametrine, &SurfaceScene::IDEAL);
    assert!(
        listed.iter().all(|approximation| matches!(
            approximation,
            WhittedApproximation::Inclusions
                | WhittedApproximation::Scattering
                | WhittedApproximation::DoubleRefraction
        )),
        "{listed:?}"
    );

    // A ground word renders once folded into the finishes; a polish roughness is listed.
    let ground = [FacetSurface::ground(0.3, 0.0)];
    let surface = SurfaceScene {
        facet_surfaces: &ground,
        ..SurfaceScene::IDEAL
    };
    let merged = merged_finishes(&clear_frame, &surface);
    assert_eq!(merged.as_ref(), [FacetFinish::Frosted]);
    assert_eq!(
        approximations(&clear, &surface),
        [] as [WhittedApproximation; 0]
    );
    let rough = [FacetSurface::polished(50.0, 1.0)];
    let surface = SurfaceScene {
        facet_surfaces: &rough,
        ..SurfaceScene::IDEAL
    };
    assert_eq!(
        approximations(&clear, &surface),
        [WhittedApproximation::SurfaceFinish]
    );

    // One case per left-out feature of the material, each the exact value: removing a feature
    // from the list, or listing it for the wrong field, changes one of these.
    let mut scattering = clear.clone();
    scattering.scattering_sigma_s = 0.5;
    assert_eq!(
        approximations(&scattering, &SurfaceScene::IDEAL),
        [WhittedApproximation::Scattering]
    );
    let mut birefringent = clear.clone();
    birefringent.birefringence_delta = -0.01;
    assert_eq!(
        approximations(&birefringent, &SurfaceScene::IDEAL),
        [WhittedApproximation::DoubleRefraction]
    );
    let needles = clear
        .clone()
        .with_inclusions(crate::optics::inclusions::InclusionSet::new(&[
            crate::optics::inclusions::ResolvedFamily {
                kind: crate::optics::inclusions::FamilyKind::Needle,
                dir: Vec3::Y,
                sigma: 0.5,
                p: 0,
                lobe: 0.3,
                rho: 0.0,
            },
        ]));
    assert_eq!(
        approximations(&needles, &SurfaceScene::IDEAL),
        [WhittedApproximation::Inclusions]
    );
    assert_eq!(
        approximations(&clear.with_edge_rounding(0.01), &SurfaceScene::IDEAL),
        [WhittedApproximation::EdgeRounding]
    );
}

/// The Ray-Traced engine never reads `edge_rounding_radius`, so the notice lists edge
/// rounding.
#[test]
fn edge_rounding_is_listed_as_left_out_by_ray_traced() {
    let clear = GemMaterial::new_custom("clear", 1.57, 0.0, 0.0, [0.0; 3]);
    assert_eq!(
        approximations(&clear, &SurfaceScene::IDEAL),
        [] as [WhittedApproximation; 0]
    );
    let rounded = clear.clone().with_edge_rounding(0.01);
    let listed = approximations(&rounded, &SurfaceScene::IDEAL);
    assert_eq!(listed, [WhittedApproximation::EdgeRounding]);
    assert_eq!(
        approximation_notice(&listed).as_deref(),
        Some("Ray-Traced leaves out edge rounding. Path-Traced shows it.")
    );
    // The fixed order: surface finish, edge rounding, double refraction.
    let rough = [FacetSurface::polished(50.0, 1.0)];
    let surface = SurfaceScene {
        facet_surfaces: &rough,
        ..SurfaceScene::IDEAL
    };
    let sapphire = GemMaterial::sapphire().with_edge_rounding(0.01);
    assert_eq!(
        approximations(&sapphire, &surface),
        [
            WhittedApproximation::SurfaceFinish,
            WhittedApproximation::EdgeRounding,
            WhittedApproximation::DoubleRefraction,
        ]
    );
    // A zero or NaN radius is off.
    for radius in [0.0, f32::NAN] {
        let off = clear.clone().with_edge_rounding(radius);
        assert_eq!(
            approximations(&off, &SurfaceScene::IDEAL),
            [] as [WhittedApproximation; 0],
            "{radius}"
        );
    }
}

/// The notice names every left-out feature, absent for none, and calls one feature
/// "it" unless its own name is a plural.
#[test]
fn the_notice_names_every_left_out_feature_in_one_sentence() {
    assert_eq!(approximation_notice(&[]), None);
    for (one, notice) in [
        (
            WhittedApproximation::Scattering,
            "Ray-Traced leaves out scattering. Path-Traced shows it.",
        ),
        (
            WhittedApproximation::DoubleRefraction,
            "Ray-Traced leaves out double refraction. Path-Traced shows it.",
        ),
        (
            WhittedApproximation::Inclusions,
            "Ray-Traced leaves out inclusions. Path-Traced shows them.",
        ),
    ] {
        assert_eq!(approximation_notice(&[one]).as_deref(), Some(notice));
    }
    assert_eq!(
        approximation_notice(&[
            WhittedApproximation::SurfaceFinish,
            WhittedApproximation::Inclusions,
            WhittedApproximation::DoubleRefraction,
        ])
        .as_deref(),
        Some(
            "Ray-Traced leaves out polish roughness, scratches and abraded edges, inclusions \
             and double refraction. Path-Traced shows them."
        )
    );
}

/// A ground surface word (not a frosted finish) reaches the frosted mean once the frame is
/// built from `merged_finishes`; the finishes alone leave the facet polished.
#[test]
fn a_ground_surface_word_is_frosted_in_the_prepared_scene_through_the_merged_finishes() {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let map = EnvironmentMap::uniform(4, 2, [1.0; 3]);
    let material = GemMaterial::new_custom("clear", 1.5, 0.0, 0.0, [0.0; 3]);
    let planes = cube();
    let words = [FacetSurface::ground(0.3, 0.0)];
    let surface = SurfaceScene {
        facet_surfaces: &words,
        ..SurfaceScene::IDEAL
    };
    let options = RayOptions {
        aa_taps: 1,
        fire: false,
    };

    let bare = frame(
        &camera,
        &material,
        &planes,
        &[],
        EnvironmentSource::hdr(&map),
    );
    let prep = WhittedPrep::new(&bare, Fluorescence::none(), options).expect("prep");
    assert!(prep.frost.is_empty(), "no finish asks for a frosted facet");

    let merged = merged_finishes(&bare, &surface);
    let folded = frame(
        &camera,
        &material,
        &planes,
        &merged,
        EnvironmentSource::hdr(&map),
    );
    let prep = WhittedPrep::new(&folded, Fluorescence::none(), options).expect("prep");
    assert_eq!(prep.frost.len(), planes.len());
    assert!(
        prep.frost[0].max_element() > 0.0,
        "the ground facet carries the frosted mean: {:?}",
        prep.frost[0]
    );
    assert!(
        prep.frost[1..].iter().all(|mean| *mean == Vec3::ZERO),
        "the other facets stay polished"
    );
}
