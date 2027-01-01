//! Event wavefront kernel enumeration, entry points, generated shader sources,
//! and per-scene kernel selection logic.

use crate::{
    optics::raytracer::{
        EnvironmentSource,
        surface::{PreparedSurface, SurfaceScene},
    },
    renderer::{buffers::GpuGemMaterial, frame_scene::FrameScene, gpu::frame::material_class},
};

/// The eighteen discrete event-wavefront compute kernels, in dispatch order.
///
/// Three heavy kernels are split in two along an event boundary so that none of them is slow to
/// compile in a browser, and two more parts of the uniaxial arms are split off because the Adreno
/// 740 driver does not link those arms whole; the variants are declared next to the kernel they
/// come from. The parts split off are only dispatched when the scene needs them (see
/// [`kernels_for`] and [`with_zoned_absorb`]), and an omitted kernel never receives a ray.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EwKernel {
    /// Ray generation: initializes ray core and channel state from camera.
    Generate,
    /// Scene intersection and environment miss evaluation.
    Extend,
    /// Homogeneous Henyey-Greenstein interior scattering evaluation (the plain haze).
    Scatter,
    /// Interior scattering of a stone with oriented inclusions or a domain structure (opal,
    /// labradorite): the oriented, Bragg and zoned estimators, split off [`Self::Scatter`].
    ScatterOriented,
    /// Henyey-Greenstein next-event estimation at a parked scatter event (HDR environments).
    NeeHg,
    /// Surface hit setup, shading normal, and interaction arm selection.
    Surface,
    /// Interior zoned absorption of a stone with color zones, split off [`Self::Surface`].
    ZonedAbsorb,
    /// Frosted facet finish interaction arm.
    ArmFrosted,
    /// Total internal reflection interaction arm.
    ArmTir,
    /// Uniaxial crystal entry interaction arm: the hero solve and the reflect branch.
    ArmUniEntry,
    /// Uniaxial crystal entry interaction arm, transmit branch, split off [`Self::ArmUniEntry`].
    ArmUniEntryTransmit,
    /// The surface-finish correction and routing of [`Self::ArmUniEntryTransmit`]'s rays, split
    /// off that kernel.
    ArmUniEntryFinish,
    /// Uniaxial crystal internal reflection/exit interaction arm: the hero solve and the reflect
    /// branch.
    ArmUniInternal,
    /// Uniaxial crystal internal interaction arm, transmit (exit) branch, split off
    /// [`Self::ArmUniInternal`].
    ArmUniInternalTransmit,
    /// Generic isotropic and biaxial Fresnel reflection/refraction interaction arm.
    ArmGeneric,
    /// Deferred chromatic exit split resolution.
    SplitResolve,
    /// Surface glare and Russian roulette path termination.
    Tail,
    /// Final spectral integration and XYZ/debug buffer output.
    Finalize,
}

impl EwKernel {
    /// All event wavefront kernels in canonical sequence.
    pub const ALL: [Self; 18] = [
        Self::Generate,
        Self::Extend,
        Self::Scatter,
        Self::ScatterOriented,
        Self::NeeHg,
        Self::Surface,
        Self::ZonedAbsorb,
        Self::ArmFrosted,
        Self::ArmTir,
        Self::ArmUniEntry,
        Self::ArmUniEntryTransmit,
        Self::ArmUniEntryFinish,
        Self::ArmUniInternal,
        Self::ArmUniInternalTransmit,
        Self::ArmGeneric,
        Self::SplitResolve,
        Self::Tail,
        Self::Finalize,
    ];

    /// The number of flag records after a chunk's rays: one per tag value (`TAG_DONE` to
    /// `TAG_UNI_INTERNAL_TRANSMIT` in `00_common.wgsl`).
    pub const FLAG_RECORDS: usize = 18;

    /// The event tag whose rays this kernel takes (the guard of its entry point), or `None` for
    /// [`Self::Generate`], which takes every ray.
    ///
    /// The host dispatches a kernel over the count its flag record holds: the record
    /// `chunk_rays + tag` of the ray buffer.
    #[must_use]
    pub const fn tag(self) -> Option<u32> {
        match self {
            Self::Generate => None,
            Self::Extend => Some(1),
            Self::Scatter => Some(2),
            Self::Surface => Some(3),
            Self::ArmFrosted => Some(4),
            Self::ArmTir => Some(5),
            Self::ArmUniEntry => Some(6),
            Self::ArmUniInternal => Some(7),
            Self::ArmGeneric => Some(8),
            Self::SplitResolve => Some(9),
            Self::Tail => Some(10),
            Self::Finalize => Some(11),
            Self::NeeHg => Some(12),
            Self::ScatterOriented => Some(13),
            Self::ZonedAbsorb => Some(14),
            Self::ArmUniEntryTransmit => Some(15),
            Self::ArmUniEntryFinish => Some(16),
            Self::ArmUniInternalTransmit => Some(17),
        }
    }

    /// WGSL entry point function name.
    #[must_use]
    pub const fn entry_point(self) -> &'static str {
        match self {
            Self::Generate => "ew_generate",
            Self::Extend => "ew_extend",
            Self::Scatter => "ew_scatter",
            Self::ScatterOriented => "ew_scatter_oriented",
            Self::NeeHg => "ew_nee_hg",
            Self::Surface => "ew_surface",
            Self::ZonedAbsorb => "ew_zoned_absorb",
            Self::ArmFrosted => "ew_arm_frosted",
            Self::ArmTir => "ew_arm_tir",
            Self::ArmUniEntry => "ew_arm_uni_entry",
            Self::ArmUniEntryTransmit => "ew_arm_uni_entry_transmit",
            Self::ArmUniEntryFinish => "ew_arm_uni_entry_finish",
            Self::ArmUniInternal => "ew_arm_uni_internal",
            Self::ArmUniInternalTransmit => "ew_arm_uni_internal_transmit",
            Self::ArmGeneric => "ew_arm_generic",
            Self::SplitResolve => "ew_split_resolve",
            Self::Tail => "ew_tail",
            Self::Finalize => "ew_finalize",
        }
    }

    /// Generated WGSL source code for this kernel.
    #[must_use]
    pub const fn source(self) -> &'static str {
        match self {
            Self::Generate => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_generate.generated.wgsl"))
            }
            Self::Extend => include_str!(concat!(env!("OUT_DIR"), "/ew_extend.generated.wgsl")),
            Self::Scatter => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_scatter.generated.wgsl"))
            }
            Self::ScatterOriented => include_str!(concat!(
                env!("OUT_DIR"),
                "/ew_scatter_oriented.generated.wgsl"
            )),
            Self::NeeHg => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_nee_hg.generated.wgsl"))
            }
            Self::Surface => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_surface.generated.wgsl"))
            }
            Self::ZonedAbsorb => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_zoned_absorb.generated.wgsl"))
            }
            Self::ArmFrosted => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_arm_frosted.generated.wgsl"))
            }
            Self::ArmTir => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_arm_tir.generated.wgsl"))
            }
            Self::ArmUniEntry => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_arm_uni_entry.generated.wgsl"))
            }
            Self::ArmUniEntryTransmit => include_str!(concat!(
                env!("OUT_DIR"),
                "/ew_arm_uni_entry_transmit.generated.wgsl"
            )),
            Self::ArmUniEntryFinish => include_str!(concat!(
                env!("OUT_DIR"),
                "/ew_arm_uni_entry_finish.generated.wgsl"
            )),
            Self::ArmUniInternal => include_str!(concat!(
                env!("OUT_DIR"),
                "/ew_arm_uni_internal.generated.wgsl"
            )),
            Self::ArmUniInternalTransmit => include_str!(concat!(
                env!("OUT_DIR"),
                "/ew_arm_uni_internal_transmit.generated.wgsl"
            )),
            Self::ArmGeneric => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_arm_generic.generated.wgsl"))
            }
            Self::SplitResolve => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_split_resolve.generated.wgsl"))
            }
            Self::Tail => include_str!(concat!(env!("OUT_DIR"), "/ew_tail.generated.wgsl")),
            Self::Finalize => {
                include_str!(concat!(env!("OUT_DIR"), "/ew_finalize.generated.wgsl"))
            }
        }
    }
}

pub use crate::renderer::buffers::KERNEL_SET_HASH;

/// Returns whether `scene` has any frosted facet finish or frosted girdle facets.
#[must_use]
pub fn has_frosted_facets(scene: &FrameScene<'_>) -> bool {
    PreparedSurface::new(
        scene.facet_finishes,
        SurfaceScene::IDEAL,
        scene.planes.len(),
    )
    .has_frosted()
}

/// The arm kernels for a material class: the pure core of [`needed_arms`].
///
/// Class 0 (GENERIC, runtime-dispatched) can tag a ray with every arm, so it gets all of them;
/// class 1 (isotropic) never reaches the uniaxial arms and class 3 (biaxial) forces
/// `is_biaxial`, which excludes them too.
#[must_use]
pub fn arms_for(class: u32, frosted: bool) -> Vec<EwKernel> {
    let mut arms = Vec::new();
    if frosted {
        arms.push(EwKernel::ArmFrosted);
    }
    arms.push(EwKernel::ArmTir);
    let kind = class & material_class::KIND_MASK;
    if kind == material_class::UNIAXIAL || kind == material_class::GENERIC {
        arms.push(EwKernel::ArmUniEntry);
        // Each part split off runs after the kernel that parks its rays.
        arms.push(EwKernel::ArmUniEntryTransmit);
        arms.push(EwKernel::ArmUniEntryFinish);
        arms.push(EwKernel::ArmUniInternal);
        arms.push(EwKernel::ArmUniInternalTransmit);
    }
    arms.push(EwKernel::ArmGeneric);
    arms
}

/// Selects the surface interaction arm kernels needed for `scene` under `material_class`.
#[must_use]
pub fn needed_arms(material_class: u32, scene: &FrameScene<'_>) -> Vec<EwKernel> {
    arms_for(material_class, has_frosted_facets(scene))
}

/// Whether the scatter phase needs the separate HG next-event kernel: scattering inside the
/// stone under an HDR environment map (`env_mode == 2` in the shader).
#[must_use]
pub fn needs_nee_hg(scene: &FrameScene<'_>) -> bool {
    scene.material.scatters() && matches!(scene.environment, EnvironmentSource::HdrMap { .. })
}

/// Whether `scene`'s stone has color zones as the kernels see them.
///
/// That is the encoded material's zone count (`material.zones.header.zone_count` in the shader),
/// which is 0 for a stone whose zones the GPU cannot render; such a stone gets no
/// [`EwKernel::ZonedAbsorb`].
#[must_use]
pub fn is_zoned(scene: &FrameScene<'_>) -> bool {
    scene.material.zoning.is_some()
        && GpuGemMaterial::try_encode(scene.material)
            .is_ok_and(|encoded| encoded.zones.header.zone_count > 0)
}

/// The kernel list for a scene's properties: the pure core of [`needed_kernels`].
///
/// This is the list for a stone without color zones, which is what a browser compiles;
/// [`with_zoned_absorb`] adds the kernel a zoned stone needs. Without the `NO_ORIENTED` class bit
/// a stone may hold oriented inclusions, so [`EwKernel::ScatterOriented`] is listed after the
/// plain scatter kernel.
///
/// Each kernel split off a heavy one is listed exactly when the shader can tag a ray for it (as
/// the `NeeHg` guard does), so an omitted kernel never receives a ray. `ew_extend` tags
/// `TAG_SCATTER_ORIENTED` only when `material_oriented_active()`, which the pipeline constant
/// `ORIENTED_INCLUSIONS` (class bit `NO_ORIENTED`) folds to false.
#[must_use]
pub fn kernels_for(class: u32, frosted: bool, has_scatter: bool, nee_hg: bool) -> Vec<EwKernel> {
    let mut kernels = Vec::with_capacity(EwKernel::ALL.len());
    kernels.push(EwKernel::Generate);
    kernels.push(EwKernel::Extend);
    if has_scatter {
        kernels.push(EwKernel::Scatter);
        if class & material_class::NO_ORIENTED == 0 {
            kernels.push(EwKernel::ScatterOriented);
        }
    }
    // Match ew_scatter's tag guard: an omitted kernel must never receive a parked ray.
    if has_scatter && nee_hg && class & material_class::NO_SCATTER_NEE == 0 {
        kernels.push(EwKernel::NeeHg);
    }
    kernels.push(EwKernel::Surface);
    kernels.extend(arms_for(class, frosted));
    kernels.push(EwKernel::SplitResolve);
    kernels.push(EwKernel::Tail);
    kernels.push(EwKernel::Finalize);
    kernels
}

/// `kernels` for a stone with color zones: adds [`EwKernel::ZonedAbsorb`] right after the surface
/// kernel, before the arm kernels.
///
/// `ew_surface` tags `TAG_ZONE_ABSORB` only for a stone with zones ([`is_zoned`]), so a list for
/// an unzoned stone must not contain the kernel and a list for a zoned one must.
#[must_use]
pub fn with_zoned_absorb(mut kernels: Vec<EwKernel>) -> Vec<EwKernel> {
    if let Some(surface) = kernels.iter().position(|k| *k == EwKernel::Surface) {
        kernels.insert(surface + 1, EwKernel::ZonedAbsorb);
    }
    kernels
}

/// One bit per kernel of `kernels` (the bit is the kernel's discriminant), the form a pass
/// records the kernel set it ran in.
#[must_use]
pub fn kernel_mask(kernels: &[EwKernel]) -> u32 {
    kernels
        .iter()
        .fold(0u32, |mask, kernel| mask | 1u32 << (*kernel as u32))
}

/// Selects all event wavefront kernels needed to render `scene` under `material_class` per §4.5.
#[must_use]
pub fn needed_kernels(material_class: u32, scene: &FrameScene<'_>) -> Vec<EwKernel> {
    needed_kernels_with_surface(material_class, scene, false)
}

/// [`needed_kernels`] with an extra trigger for the frosted arm.
///
/// `ground_arm` (a ground facet surface or the abraded-edge band, see
/// `GpuSurfaceScene::needs_ground_arm`) schedules the frosted arm kernel even when no facet finish
/// is frosted, because the surface phase routes those rays to it.
#[must_use]
pub fn needed_kernels_with_surface(
    material_class: u32,
    scene: &FrameScene<'_>,
    ground_arm: bool,
) -> Vec<EwKernel> {
    kernels_for_surface(
        material_class,
        scene,
        has_frosted_facets(scene) || ground_arm,
    )
}

pub(super) fn kernels_for_surface(
    material_class: u32,
    scene: &FrameScene<'_>,
    ground_arm: bool,
) -> Vec<EwKernel> {
    let kernels = kernels_for(
        material_class,
        ground_arm,
        scene.material.scatters(),
        needs_nee_hg(scene),
    );
    if is_zoned(scene) {
        with_zoned_absorb(kernels)
    } else {
        kernels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_class_has_every_arm_a_ray_can_be_tagged_with() {
        let arms = arms_for(material_class::GENERIC, true);
        for arm in [
            EwKernel::ArmFrosted,
            EwKernel::ArmTir,
            EwKernel::ArmUniEntry,
            EwKernel::ArmUniEntryTransmit,
            EwKernel::ArmUniEntryFinish,
            EwKernel::ArmUniInternal,
            EwKernel::ArmUniInternalTransmit,
            EwKernel::ArmGeneric,
        ] {
            assert!(arms.contains(&arm), "class 0 is missing {arm:?}");
        }
    }

    #[test]
    fn isotropic_and_biaxial_skip_the_uniaxial_arms_uniaxial_keeps_them() {
        for class in [material_class::ISOTROPIC, material_class::BIAXIAL] {
            let arms = arms_for(class, false);
            assert!(!arms.contains(&EwKernel::ArmUniEntry));
            assert!(!arms.contains(&EwKernel::ArmUniEntryTransmit));
            assert!(!arms.contains(&EwKernel::ArmUniEntryFinish));
            assert!(!arms.contains(&EwKernel::ArmUniInternal));
            assert!(!arms.contains(&EwKernel::ArmUniInternalTransmit));
            assert!(!arms.contains(&EwKernel::ArmFrosted));
        }
        let arms = arms_for(material_class::UNIAXIAL, false);
        assert!(arms.contains(&EwKernel::ArmUniEntry) && arms.contains(&EwKernel::ArmUniInternal));
        assert!(arms.contains(&EwKernel::ArmUniEntryTransmit));
        assert!(arms.contains(&EwKernel::ArmUniEntryFinish));
        assert!(arms.contains(&EwKernel::ArmUniInternalTransmit));
    }

    #[test]
    fn each_split_off_part_of_a_uniaxial_arm_runs_after_the_kernel_that_parks_its_rays() {
        let arms = arms_for(material_class::UNIAXIAL, false);
        let at = |kernel: EwKernel| arms.iter().position(|k| *k == kernel);
        assert!(
            at(EwKernel::ArmUniEntry) < at(EwKernel::ArmUniEntryTransmit),
            "the reflect half parks the transmit rays"
        );
        assert!(
            at(EwKernel::ArmUniEntryTransmit) < at(EwKernel::ArmUniEntryFinish),
            "the transmit half parks the rays for the surface-finish correction"
        );
        assert!(
            at(EwKernel::ArmUniInternal) < at(EwKernel::ArmUniInternalTransmit),
            "the internal reflect half parks the transmit rays"
        );
    }

    #[test]
    fn nee_hg_is_scheduled_only_with_scattering_and_hdr() {
        let with = kernels_for(material_class::ISOTROPIC, false, true, true);
        let without = kernels_for(material_class::ISOTROPIC, false, true, false);
        assert!(with.contains(&EwKernel::NeeHg) && with.contains(&EwKernel::Scatter));
        assert!(!without.contains(&EwKernel::NeeHg));
        let scatter = with.iter().position(|k| *k == EwKernel::Scatter);
        let nee = with.iter().position(|k| *k == EwKernel::NeeHg);
        assert!(scatter < nee, "ew_nee_hg runs after ew_scatter");
        let no_scatter = kernels_for(material_class::ISOTROPIC, false, false, true);
        assert!(!no_scatter.contains(&EwKernel::NeeHg));
        assert!(!no_scatter.contains(&EwKernel::Scatter));
    }

    #[test]
    fn disabled_scattering_nee_is_never_scheduled_but_keeps_the_scatter_stage() {
        let class = material_class::UNIAXIAL | material_class::NO_SCATTER_NEE;
        let kernels = kernels_for(class, false, true, true);
        assert!(kernels.contains(&EwKernel::Scatter));
        assert!(!kernels.contains(&EwKernel::NeeHg));
        assert!(kernels.contains(&EwKernel::ArmUniEntry));
        assert!(kernels.contains(&EwKernel::ArmUniInternal));
    }

    #[test]
    fn the_oriented_scatter_kernel_follows_the_no_oriented_class_bit() {
        for kind in [
            material_class::GENERIC,
            material_class::ISOTROPIC,
            material_class::UNIAXIAL,
            material_class::BIAXIAL,
        ] {
            // A stone that may hold oriented inclusions: both scatter kernels, plain first.
            let with = kernels_for(kind, false, true, false);
            let plain = with.iter().position(|k| *k == EwKernel::Scatter);
            let oriented = with.iter().position(|k| *k == EwKernel::ScatterOriented);
            assert!(plain.is_some() && plain < oriented, "class {kind}");
            // A stone with none (the browser's class): the oriented kernel is never listed.
            let without = kernels_for(kind | material_class::NO_ORIENTED, false, true, false);
            assert!(without.contains(&EwKernel::Scatter), "class {kind}");
            assert!(
                !without.contains(&EwKernel::ScatterOriented),
                "class {kind}"
            );
            // Without scattering neither exists.
            let none = kernels_for(kind, false, false, false);
            assert!(!none.contains(&EwKernel::Scatter));
            assert!(!none.contains(&EwKernel::ScatterOriented));
        }
    }

    #[test]
    fn the_oriented_scatter_kernel_runs_before_the_hg_nee_kernel_that_finishes_its_events() {
        let kernels = kernels_for(material_class::ISOTROPIC, false, true, true);
        let oriented = kernels.iter().position(|k| *k == EwKernel::ScatterOriented);
        let nee = kernels.iter().position(|k| *k == EwKernel::NeeHg);
        assert!(oriented.is_some() && oriented < nee);
    }

    #[test]
    fn zoned_absorption_is_listed_only_for_a_zoned_stone_between_surface_and_the_arms() {
        let unzoned = kernels_for(material_class::BIAXIAL, false, false, false);
        assert!(!unzoned.contains(&EwKernel::ZonedAbsorb));
        let zoned = with_zoned_absorb(kernels_for(material_class::BIAXIAL, true, true, true));
        let surface = zoned.iter().position(|k| *k == EwKernel::Surface);
        let absorb = zoned.iter().position(|k| *k == EwKernel::ZonedAbsorb);
        let first_arm = zoned
            .iter()
            .position(|k| matches!(k, EwKernel::ArmFrosted | EwKernel::ArmTir));
        assert!(surface < absorb && absorb < first_arm);
        // Everything else is the unzoned list.
        let mut without = zoned;
        without.retain(|k| *k != EwKernel::ZonedAbsorb);
        assert_eq!(
            without,
            kernels_for(material_class::BIAXIAL, true, true, true)
        );
    }

    /// What the browser compiles: the class its stones reach (no oriented inclusions, no zones),
    /// without scattering or frosting, is the small base set; scattering and frosting add their
    /// kernels only on top.
    #[test]
    fn the_browser_class_base_set_has_no_scatter_nee_or_frosted_kernel() {
        let browser =
            |kind: u32| kind | material_class::NO_ORIENTED | material_class::NO_ZONED_ORIENTED;
        let base_iso = kernels_for(browser(material_class::ISOTROPIC), false, false, false);
        let base_uni = kernels_for(browser(material_class::UNIAXIAL), false, false, false);
        assert_eq!(base_iso.len(), 8, "{base_iso:?}");
        assert_eq!(base_uni.len(), 13, "{base_uni:?}");
        for kernel in [
            EwKernel::Scatter,
            EwKernel::ScatterOriented,
            EwKernel::NeeHg,
            EwKernel::ZonedAbsorb,
            EwKernel::ArmFrosted,
        ] {
            assert!(!base_iso.contains(&kernel) && !base_uni.contains(&kernel));
        }
        let full_iso = kernels_for(browser(material_class::ISOTROPIC), true, true, true);
        let full_uni = kernels_for(browser(material_class::UNIAXIAL), true, true, true);
        assert_eq!(full_iso.len(), 11);
        assert_eq!(full_uni.len(), 16);
        assert!(!full_iso.contains(&EwKernel::ScatterOriented));
    }

    #[test]
    fn extraordinary_dispersion_specialisation_does_not_change_event_routing() {
        for class in [
            material_class::GENERIC,
            material_class::ISOTROPIC,
            material_class::UNIAXIAL,
            material_class::BIAXIAL,
        ] {
            assert_eq!(
                kernels_for(class, true, true, true),
                kernels_for(
                    class | material_class::NO_EXTRAORDINARY_DISPERSION,
                    true,
                    true,
                    true
                )
            );
        }
    }

    /// The tag constants of the shaders (`00_common.wgsl`, `07b_bounce_phases_types.wgsl`).
    const TAG_SOURCES: [&str; 2] = [
        include_str!("../../shaders/event_wavefront/00_common.wgsl"),
        include_str!("../../shaders/transport_bounce/07b_bounce_phases_types.wgsl"),
    ];

    /// The WGSL file of the entry point of `kernel`.
    fn entry_source(kernel: EwKernel) -> &'static str {
        match kernel {
            EwKernel::Generate => include_str!("../../shaders/event_wavefront/ew_generate.wgsl"),
            EwKernel::Extend => include_str!("../../shaders/event_wavefront/ew_extend.wgsl"),
            EwKernel::Scatter => include_str!("../../shaders/event_wavefront/ew_scatter.wgsl"),
            EwKernel::ScatterOriented => {
                include_str!("../../shaders/event_wavefront/ew_scatter_oriented.wgsl")
            }
            EwKernel::NeeHg => include_str!("../../shaders/event_wavefront/ew_nee_hg.wgsl"),
            EwKernel::Surface => include_str!("../../shaders/event_wavefront/ew_surface.wgsl"),
            EwKernel::ZonedAbsorb => {
                include_str!("../../shaders/event_wavefront/ew_zoned_absorb.wgsl")
            }
            EwKernel::ArmFrosted => {
                include_str!("../../shaders/event_wavefront/ew_arm_frosted.wgsl")
            }
            EwKernel::ArmTir => include_str!("../../shaders/event_wavefront/ew_arm_tir.wgsl"),
            EwKernel::ArmUniEntry => {
                include_str!("../../shaders/event_wavefront/ew_arm_uni_entry.wgsl")
            }
            EwKernel::ArmUniEntryTransmit => {
                include_str!("../../shaders/event_wavefront/ew_arm_uni_entry_transmit.wgsl")
            }
            EwKernel::ArmUniEntryFinish => {
                include_str!("../../shaders/event_wavefront/ew_arm_uni_entry_finish.wgsl")
            }
            EwKernel::ArmUniInternal => {
                include_str!("../../shaders/event_wavefront/ew_arm_uni_internal.wgsl")
            }
            EwKernel::ArmUniInternalTransmit => {
                include_str!("../../shaders/event_wavefront/ew_arm_uni_internal_transmit.wgsl")
            }
            EwKernel::ArmGeneric => {
                include_str!("../../shaders/event_wavefront/ew_arm_generic.wgsl")
            }
            EwKernel::SplitResolve => {
                include_str!("../../shaders/event_wavefront/ew_split_resolve.wgsl")
            }
            EwKernel::Tail => include_str!("../../shaders/event_wavefront/ew_tail.wgsl"),
            EwKernel::Finalize => include_str!("../../shaders/event_wavefront/ew_finalize.wgsl"),
        }
    }

    /// The value of `const NAME: u32 = Nu;` in the tag sources.
    fn tag_constant(name: &str) -> u32 {
        let prefix = format!("const {name}: u32 = ");
        let tail = TAG_SOURCES
            .iter()
            .find_map(|source| source.find(&prefix).map(|at| &source[at + prefix.len()..]))
            .unwrap_or_else(|| panic!("no constant {name} in the tag sources"));
        let digits = tail.split('u').next().expect("split yields one piece");
        digits
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("constant {name} is not a plain `Nu` literal"))
    }

    /// The value of a tag expression: terms joined by `+`, each a literal `Nu` or a constant.
    fn tag_expression(expression: &str) -> u32 {
        expression
            .split('+')
            .map(|term| {
                let term = term.trim();
                let literal = term.strip_suffix('u').unwrap_or(term);
                if !literal.is_empty() && literal.chars().all(|c| c.is_ascii_digit()) {
                    literal.parse::<u32>().expect("a literal that fits u32")
                } else {
                    tag_constant(term)
                }
            })
            .sum()
    }

    /// The expression of the tag guard of `kernel`'s entry point.
    fn guard_expression(kernel: EwKernel) -> String {
        let source = entry_source(kernel);
        if kernel == EwKernel::Finalize {
            // The finalize kernel also takes every unfinished ray in the survivor pass, so its
            // guard is a `should_finalize` condition on the tag.
            assert!(source.contains("(tag == TAG_FINALIZE)"), "{kernel:?}");
            return "TAG_FINALIZE".to_string();
        }
        // The kernels read the ray core through a pointer (`(*core).ray_meta`).
        let guard = "if ((*core).ray_meta.z != ";
        let at = source
            .find(guard)
            .unwrap_or_else(|| panic!("{kernel:?}: no tag guard in its shader"));
        let rest = &source[at + guard.len()..];
        let end = rest
            .find(") {")
            .unwrap_or_else(|| panic!("{kernel:?}: the tag guard does not end in `) {{`"));
        rest[..end].to_string()
    }

    #[test]
    fn each_kernel_takes_the_tag_the_host_dispatches_it_by() {
        let flag_records = u32::try_from(EwKernel::FLAG_RECORDS).expect("a small count");
        assert_eq!(EwKernel::Generate.tag(), None);
        let mut seen = Vec::new();
        for kernel in EwKernel::ALL
            .into_iter()
            .filter(|k| *k != EwKernel::Generate)
        {
            let tag = kernel.tag().expect("every kernel but generate has a tag");
            let expression = guard_expression(kernel);
            assert_eq!(
                tag_expression(&expression),
                tag,
                "{kernel:?} guards `{expression}`"
            );
            assert!(
                tag < flag_records,
                "{kernel:?}: tag {tag} has no flag record"
            );
            assert!(!seen.contains(&tag), "{kernel:?}: tag {tag} is taken twice");
            seen.push(tag);
        }
    }

    #[test]
    fn all_lists_every_variant_once_in_dispatch_order() {
        let mut sorted = EwKernel::ALL;
        sorted.sort();
        assert_eq!(sorted, EwKernel::ALL, "ALL is in declaration order");
        assert_eq!(EwKernel::ALL.len(), 18);
        let mut unique = EwKernel::ALL.to_vec();
        unique.dedup();
        assert_eq!(unique.len(), EwKernel::ALL.len());
        let mut entry_points: Vec<&str> = EwKernel::ALL.iter().map(|k| k.entry_point()).collect();
        entry_points.sort_unstable();
        entry_points.dedup();
        assert_eq!(
            entry_points.len(),
            EwKernel::ALL.len(),
            "entry points are unique"
        );
    }
}
