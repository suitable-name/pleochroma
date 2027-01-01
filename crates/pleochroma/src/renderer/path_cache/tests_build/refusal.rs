//! The stones the tree kit and the cache frame refuse, and the energy of an eligible colored stone
//! (a child module of `tests_build`).

use glam::Vec3;

use super::{SIZE, accounted_energy, pixel_ray, with_kit};
use crate::{
    optics::{
        inclusions::{FamilyKind, InclusionSet, ResolvedFamily},
        materials::GemMaterial,
        raytracer::{
            environment::{TRAY_SHADOW_BANDS, TrayShadowKey, TrayShadowMap},
            transport::PreparedMaterial,
        },
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        path_cache::{
            CacheOptions, PathCacheFrame, PathCacheOff,
            build::{DISPERSION_GATE_BG, TraceKit},
            record::ExitRecord,
            tests_support::{Rig, glass},
        },
        whitted::CUTOFF,
    },
};

/// The tree kit's refusal of `material` on the brilliant rig.
fn kit_refusal(material: GemMaterial) -> Option<PathCacheOff> {
    let rig = Rig::brilliant(material);
    let prepared = PreparedMaterial::new(&rig.material);
    TraceKit::new(
        &rig.planes,
        &rig.soa,
        &prepared,
        (12, CUTOFF),
        DISPERSION_GATE_BG,
    )
    .err()
}

/// The cache frame's refusal of `material` on the brilliant rig.
fn frame_refusal(material: GemMaterial) -> Option<PathCacheOff> {
    let rig = Rig::brilliant(material);
    let scene = rig.scene(SIZE, 12);
    PathCacheFrame::new(
        &scene,
        &rig.soa,
        StoneExtras::plain(),
        CacheOptions::default(),
    )
    .err()
}

/// Glass with ametrine color zones.
fn zoned() -> GemMaterial {
    glass().with_zoning(crate::optics::materials::ametrine_zoning())
}

/// A zoned or scattering stone never gets a tree kit, so every record carries its
/// absorption as optical depth. `TraceKit::new` and `PathCacheFrame::new` refuse the same stones
/// with the same reason; the material rules keep their order (color zones, scattering, oriented
/// inclusions, play-of-color look).
#[test]
fn the_tree_kit_refuses_a_stone_whose_absorption_it_cannot_carry() {
    let hazy = || glass().with_scattering(0.5, 0.3);
    let needles = || {
        glass().with_inclusions(InclusionSet::new(&[ResolvedFamily {
            kind: FamilyKind::Needle,
            dir: Vec3::Y,
            sigma: 0.5,
            p: 0,
            lobe: 0.3,
            rho: 0.0,
        }]))
    };
    let opal = || GemMaterial::by_name("Precious Opal (White)").expect("a built-in material");
    assert_eq!(kit_refusal(zoned()), Some(PathCacheOff::ZonedColor));
    assert_eq!(frame_refusal(zoned()), Some(PathCacheOff::ZonedColor));
    assert_eq!(kit_refusal(hazy()), Some(PathCacheOff::ScatteringMedium));
    assert_eq!(frame_refusal(hazy()), Some(PathCacheOff::ScatteringMedium));
    assert_eq!(
        kit_refusal(needles()),
        Some(PathCacheOff::OrientedInclusions)
    );
    assert_eq!(
        frame_refusal(needles()),
        Some(PathCacheOff::OrientedInclusions)
    );
    assert_eq!(kit_refusal(opal()), Some(PathCacheOff::MaterialLook));
    assert_eq!(frame_refusal(opal()), Some(PathCacheOff::MaterialLook));

    // Two reasons: the color zones come first, in the kit and in the frame.
    assert_eq!(
        kit_refusal(zoned().with_scattering(0.5, 0.3)),
        Some(PathCacheOff::ZonedColor)
    );
    assert_eq!(
        frame_refusal(zoned().with_scattering(0.5, 0.3)),
        Some(PathCacheOff::ZonedColor)
    );
}

/// The cache frame checks the tray shadow before every material rule, so a
/// shadowed stone that the material rules also refuse is refused for its shadow.
#[test]
fn the_frame_refuses_a_shadowed_stone_before_its_material_rules() {
    let rig = Rig::brilliant(zoned().with_scattering(0.5, 0.3));
    let map = TrayShadowMap::from_parts(
        -1.0,
        [0.0; 2],
        3.0,
        1,
        vec![1.0; TRAY_SHADOW_BANDS],
        vec![[1.0; 3]],
        TrayShadowKey(1),
    );
    let shadowed = FrameScene {
        environment: rig.scene(SIZE, 12).environment.with_tray_shadow(Some(&map)),
        ..rig.scene(SIZE, 12)
    };
    let refused = PathCacheFrame::new(
        &shadowed,
        &rig.soa,
        StoneExtras::plain(),
        CacheOptions::default(),
    );
    assert_eq!(refused.err(), Some(PathCacheOff::StoneShadow));
}

/// An eligible colored stone keeps its tree kit and its records carry optical
/// depth. The tree's leaves, dropped branches and capped branches hold the absorbed light, so
/// they account for less than the unit of light; the same stone with every band peak at zero
/// accounts for the unit.
#[test]
fn an_eligible_colored_stone_carries_its_absorption_as_optical_depth() {
    let mut colored =
        GemMaterial::new_custom("cache test colored glass", 1.62, 0.0, 0.0, [0.3, 0.6, 0.9]);
    colored.absorption_path_scale *= 4.0;
    let mut clear = colored.clone();
    let tensor = &mut clear.absorption;
    for band in tensor
        .o_ray
        .iter_mut()
        .chain(tensor.e_ray.iter_mut())
        .chain(tensor.beta_ray.iter_mut().flatten())
    {
        band.peak = 0.0;
    }
    let rig = Rig::brilliant(colored);
    let ray = pixel_ray(&rig, 8, 8);
    with_kit(&rig, 12, DISPERSION_GATE_BG, |kit| {
        let records = kit.position(ray).records;
        assert!(
            records.iter().any(ExitRecord::has_depth),
            "an absorbing stone's records carry optical depth"
        );
    });
    let absorbed = accounted_energy(&rig, ray);
    let clear_rig = Rig::brilliant(clear);
    let total = accounted_energy(&clear_rig, pixel_ray(&clear_rig, 8, 8));
    assert!(
        (total - 1.0).abs() < 2.0e-3,
        "accounted energy without absorption {total}"
    );
    assert!(
        absorbed > 0.0 && absorbed < total,
        "the absorbing stone accounts for {absorbed}, the clear one for {total}"
    );
}
