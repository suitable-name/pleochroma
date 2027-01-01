//! GPU encoding of zoned absorption: the zone table appended to
//! [`GpuGemMaterial`](super::GpuGemMaterial), and the predicate that decides which zoned
//! materials the GPU kernels can render at all.
//!
//! # What the GPU renders
//!
//! A zoned material (`GemMaterial::zoning == Some`) is rendered on the GPU when
//!
//! * it has no mesh-shell zone (the mesh kernel is f64 and brute force; it exists on the CPU
//!   only),
//! * it has no plain scattering haze (`scattering_sigma_s == 0`; the CPU's zoned haze estimator
//!   has no GPU twin). Zoned oriented inclusions (silk) are rendered: the shader inverts the
//!   piecewise-linear optical depth by the same 48-step bisection as
//!   `scattering::oriented_zoned`,
//! * the zoning is valid ([`ZonedAbsorption::validate`]) and every zone's band sets fit the
//!   fixed [`MAX_ABSORPTION_BANDS`] capacity.
//!
//! Anything else is declined by [`gpu_zoning_decline`] (the zone-only reasons) and, for the
//! whole material, by [`gpu_material_decline`], which `GemMaterial::gpu_supported` consults,
//! so the viewer, the worker and the hybrid renderer all route such a material to the CPU
//! tracer. Without this a zoned material on the GPU would silently render its base zone
//! only. The capacity rule also covers an UNZONED material: one whose own band sets exceed
//! [`MAX_ABSORPTION_BANDS`] is declined too, because the material encoder would truncate it
//! and the GPU would render fewer bands than the CPU.
//!
//! # Layout
//!
//! The table is APPENDED to `GpuGemMaterial` at offset 592, so every earlier field keeps its
//! offset (and the `layout_echo.wgsl` prefix echo keeps working). It is built from `u32`,
//! `f32` and 16-byte vectors only; the WGSL twin is `shaders/zoning/01_zone_table.wgsl`, and
//! `renderer::gpu::layout_check::run_zone_table` proves the two byte for byte on a device.
//!
//! * [`GpuZoneHeader`] (80 bytes): `zone_count` (shaped zones; 0 means "unzoned, use the
//!   material's own bands"), `softness`, `soft_subdiv`, the frame `origin` and the three
//!   `rows` of the transposed frame rotation.
//! * [`GpuZoneShape`] (112 bytes) x [`MAX_ZONES`]: one flattened shape, the numbers of
//!   [`ExportedZone`](crate::optics::zoning::ExportedZone).
//! * [`GpuZoneAbsorption`] (400 bytes) x [`MAX_ZONES`]: the band sets of zone `i + 1`.
//! * `sides` ([`ZONE_SIDE_VECS`] x [`MAX_ZONES`] 16-byte vectors, 384 bytes), last in the table
//!   so every earlier offset stays: two `(cos, sin)` pairs per vector, entry
//!   `j * ZONE_SIDE_VECS + k / 2` holding side `k` of zone `j` (`.xy` for even `k`, `.zw` for
//!   odd `k`), the side normals of a prism zone as the f32 kernel evaluates them. The shader
//!   reads them and calls no `sin` or `cos`. Unused entries are zero.
//! * `gauss` ([`ZONE_GAUSS_POINTS`] `(node, weight)` pairs, 64 bytes), the last field: the
//!   8-point Gauss-Legendre rule of the soft bands, from [`ZoneKernelF32::GAUSS_NODES`] and
//!   [`ZoneKernelF32::GAUSS_WEIGHTS`], so the shader holds no copy of the constants. The
//!   whole table is 2576 bytes.
//!
//! The BASE zone's bands are not in the table: the zoning's base tensor is written into the
//! material's ordinary `o_ray_bands`/`e_ray_bands`/`beta_ray_bands` by
//! [`GpuGemMaterial::encode`](super::GpuGemMaterial::encode), so the shader's per-ray hoisted
//! absorption arrays are the base zone's.

use bytemuck::{Pod, Zeroable};
use core::mem::offset_of;

use super::material::{GpuAbsorptionBand, MAX_ABSORPTION_BANDS, empty_bands, encode_bands};
use crate::optics::{
    absorption::AbsorptionTensor,
    materials::{GemMaterial, MaterialProblem},
    raytracer::zoned::zoned_path_scale,
    zoning::{MAX_PRISM_SIDES, MAX_ZONES, ZoneKernelF32, ZoneShape, ZonedAbsorption},
};

/// Gauss-Legendre pieces per boundary band on the GPU (the `SOFT_SUBDIV` of the CPU kernel).
///
/// It rides in the table (`GpuZoneHeader::soft_subdiv`), so the host can change it without a
/// shader edit. It stays at the CPU value so both kernels integrate the boundary alike. To
/// trade accuracy for speed, lower it (8, then 4) and re-run the soft-boundary GPU-vs-CPU
/// comparisons (`estimator_check::run_image_comparison_zoned` with
/// `ZonedImageCase::SoftBicolor` and `SoftWatermelon`) after each step.
///
/// A literal, because a `const` cannot convert `SOFT_SUBDIV` without a truncating cast; the test
/// `the_gpu_soft_subdivision_is_the_cpu_one` keeps the two equal.
pub const GPU_SOFT_SUBDIV: u32 = 16;

/// `GpuZoneShape::flags` bit: sector span above pi.
pub const ZONE_FLAG_WIDE: u32 = 1;
/// `GpuZoneShape::flags` bit: sector span of a full turn.
pub const ZONE_FLAG_FULL: u32 = 2;

/// 16-byte vectors of the side table per zone: two `(cos, sin)` pairs each, so half of
/// [`MAX_PRISM_SIDES`].
pub const ZONE_SIDE_VECS: usize = MAX_PRISM_SIDES as usize / 2;

/// Points of the Gauss-Legendre rule of the soft bands (`ZONE_GL_POINTS` of the WGSL table).
pub const ZONE_GAUSS_POINTS: usize = ZoneKernelF32::GAUSS_NODES.len();

/// The table header; see the module docs.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuZoneHeader {
    /// Number of shaped zones in use (0 = the material is unzoned for the shader).
    pub zone_count: u32,
    /// Boundary softness in mm (0 = sharp).
    pub softness: f32,
    /// Gauss-Legendre pieces per boundary band ([`GPU_SOFT_SUBDIV`]).
    pub soft_subdiv: u32,
    _pad: u32,
    /// Zone frame translation, `.w` unused.
    pub origin: [f32; 4],
    /// Rows of the transposed frame rotation, `.w` unused.
    pub rows: [[f32; 4]; 3],
}

/// One flattened zone shape; see the module docs.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuZoneShape {
    /// `K_*` shape discriminant (0 = unused slot).
    pub kind: u32,
    /// Prism side count.
    pub n_sides: u32,
    /// [`ZONE_FLAG_WIDE`] | [`ZONE_FLAG_FULL`].
    pub flags: u32,
    _pad: u32,
    /// Axis point, `.w` unused.
    pub p: [f32; 4],
    /// Plane normal or axis direction, `.w` unused.
    pub d: [f32; 4],
    /// Axis reference direction `u`, `.w` unused.
    pub u: [f32; 4],
    /// Axis reference direction `v`, `.w` unused.
    pub v: [f32; 4],
    /// Shape scalars `(x0, x1, x2)`, `.w` unused (see `ExportedZone::x`).
    pub x: [f32; 4],
    /// Sector bounding directions `(e0.x, e0.y, e1.x, e1.y)`.
    pub e: [f32; 4],
}

/// The band sets of one shaped zone, laid out like the material's own.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuZoneAbsorption {
    /// Number of `o_ray_bands` in use.
    pub o_ray_band_count: u32,
    /// Number of `e_ray_bands` in use.
    pub e_ray_band_count: u32,
    /// Whether the tensor has a third, `beta`, band set.
    pub has_beta_ray: u32,
    /// Number of `beta_ray_bands` in use.
    pub beta_ray_band_count: u32,
    /// Ordinary / `n_alpha` bands.
    pub o_ray_bands: [GpuAbsorptionBand; MAX_ABSORPTION_BANDS],
    /// Extraordinary / `n_gamma` bands.
    pub e_ray_bands: [GpuAbsorptionBand; MAX_ABSORPTION_BANDS],
    /// `n_beta` bands.
    pub beta_ray_bands: [GpuAbsorptionBand; MAX_ABSORPTION_BANDS],
}

/// The zone table appended to `GpuGemMaterial`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuZoneTable {
    /// Counts, softness and frame.
    pub header: GpuZoneHeader,
    /// The shaped zones' geometry.
    pub shapes: [GpuZoneShape; MAX_ZONES],
    /// The shaped zones' band sets.
    pub absorption: [GpuZoneAbsorption; MAX_ZONES],
    /// The prism side normals: entry `j * ZONE_SIDE_VECS + k / 2` holds the `(cos, sin)` of
    /// side `k` of zone `j` (`.xy` for even `k`, `.zw` for odd `k`); see the module docs.
    pub sides: [[f32; 4]; MAX_ZONES * ZONE_SIDE_VECS],
    /// The Gauss-Legendre rule of the soft bands, `(node, weight)` per point: the f32 kernel's
    /// [`ZoneKernelF32::GAUSS_NODES`] and [`ZoneKernelF32::GAUSS_WEIGHTS`]. Zero when unzoned.
    pub gauss: [[f32; 2]; ZONE_GAUSS_POINTS],
}

const _: () = {
    assert!(offset_of!(GpuZoneHeader, zone_count) == 0);
    assert!(offset_of!(GpuZoneHeader, softness) == 4);
    assert!(offset_of!(GpuZoneHeader, soft_subdiv) == 8);
    assert!(offset_of!(GpuZoneHeader, origin) == 16);
    assert!(offset_of!(GpuZoneHeader, rows) == 32);
    assert!(size_of::<GpuZoneHeader>() == 80);

    assert!(offset_of!(GpuZoneShape, kind) == 0);
    assert!(offset_of!(GpuZoneShape, n_sides) == 4);
    assert!(offset_of!(GpuZoneShape, flags) == 8);
    assert!(offset_of!(GpuZoneShape, p) == 16);
    assert!(offset_of!(GpuZoneShape, d) == 32);
    assert!(offset_of!(GpuZoneShape, u) == 48);
    assert!(offset_of!(GpuZoneShape, v) == 64);
    assert!(offset_of!(GpuZoneShape, x) == 80);
    assert!(offset_of!(GpuZoneShape, e) == 96);
    assert!(size_of::<GpuZoneShape>() == 112);

    assert!(offset_of!(GpuZoneAbsorption, o_ray_band_count) == 0);
    assert!(offset_of!(GpuZoneAbsorption, e_ray_band_count) == 4);
    assert!(offset_of!(GpuZoneAbsorption, has_beta_ray) == 8);
    assert!(offset_of!(GpuZoneAbsorption, beta_ray_band_count) == 12);
    assert!(offset_of!(GpuZoneAbsorption, o_ray_bands) == 16);
    assert!(offset_of!(GpuZoneAbsorption, e_ray_bands) == 144);
    assert!(offset_of!(GpuZoneAbsorption, beta_ray_bands) == 272);
    assert!(size_of::<GpuZoneAbsorption>() == 400);

    assert!(offset_of!(GpuZoneTable, header) == 0);
    assert!(offset_of!(GpuZoneTable, shapes) == 80);
    assert!(offset_of!(GpuZoneTable, absorption) == 528);
    assert!(offset_of!(GpuZoneTable, sides) == 2128);
    assert!(ZONE_SIDE_VECS == 6);
    assert!(offset_of!(GpuZoneTable, gauss) == 2512);
    assert!(ZONE_GAUSS_POINTS == 8);
    assert!(size_of::<GpuZoneTable>() == 2512 + 8 * 8);
    assert!(size_of::<GpuZoneTable>() == 2576);
    // The WGSL struct alignment of the table is 16: its size must be a multiple of that.
    assert!(size_of::<GpuZoneTable>().is_multiple_of(16));
};

/// Why a zoned material is not rendered on the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuZoneDecline {
    /// A zone is a freeform mesh shell (CPU only).
    MeshShell,
    /// The material has a plain scattering haze; zoned haze is CPU only.
    Scattering,
    /// [`ZonedAbsorption::validate`] failed.
    Invalid,
    /// A zoned material needs per-millimetre absorption and a positive finite path scale.
    InvalidPathScale,
    /// The material violates the shared physics invariants.
    InvalidMaterial(MaterialProblem),
    /// A band set (of the material or of a zone) has more than [`MAX_ABSORPTION_BANDS`] bands
    /// (the GPU would truncate it).
    TooManyBands,
}

impl GpuZoneDecline {
    /// The constraint that prevents encoding the material.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::MeshShell => "a mesh-shell zone is CPU only",
            Self::Scattering => "a zoned stone with a scattering haze is CPU only",
            Self::Invalid => "the zoning is invalid",
            Self::InvalidPathScale => {
                "the zoning requires per-millimetre absorption and a positive finite path scale"
            }
            Self::InvalidMaterial(_) => "the material is invalid",
            Self::TooManyBands => "the material has more absorption bands than the GPU holds",
        }
    }
}

impl core::fmt::Display for GpuZoneDecline {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for GpuZoneDecline {}

fn tensor_fits(tensor: &AbsorptionTensor) -> bool {
    tensor.o_ray.len() <= MAX_ABSORPTION_BANDS
        && tensor.e_ray.len() <= MAX_ABSORPTION_BANDS
        && tensor
            .beta_ray
            .as_ref()
            .is_none_or(|b| b.len() <= MAX_ABSORPTION_BANDS)
}

const fn pad4(v: [f32; 3]) -> [f32; 4] {
    [v[0], v[1], v[2], 0.0]
}

fn encode_absorption(tensor: &AbsorptionTensor) -> Result<GpuZoneAbsorption, GpuZoneDecline> {
    let (o_ray_bands, o_ray_band_count) = encode_bands(&tensor.o_ray)?;
    let (e_ray_bands, e_ray_band_count) = encode_bands(&tensor.e_ray)?;
    let (beta_ray_bands, beta_ray_band_count) = tensor
        .beta_ray
        .as_deref()
        .map_or_else(|| Ok(empty_bands()), encode_bands)?;
    Ok(GpuZoneAbsorption {
        o_ray_band_count,
        e_ray_band_count,
        has_beta_ray: u32::from(tensor.beta_ray.is_some()),
        beta_ray_band_count,
        o_ray_bands,
        e_ray_bands,
        beta_ray_bands,
    })
}

impl GpuZoneTable {
    /// Encodes `zoning`. The kernel data come from the f32 CPU kernel's own flattening
    /// ([`ZoneKernelF32::export`]), so both kernels start from the same numbers.
    ///
    /// # Errors
    ///
    /// [`GpuZoneDecline`] if the GPU cannot render these zones.
    ///
    /// # Panics
    /// Panics if the zone count exceeds `u32::MAX`, which the capped GPU table never allows.
    pub fn encode(zoning: &ZonedAbsorption) -> Result<Self, GpuZoneDecline> {
        check_zoning(zoning)?;
        Self::encode_validated(zoning)
    }

    fn encode_validated(zoning: &ZonedAbsorption) -> Result<Self, GpuZoneDecline> {
        let kernel = ZoneKernelF32::new(zoning).ok_or(GpuZoneDecline::MeshShell)?;
        let ex = kernel.export();

        let mut table = Self::zeroed();
        table.header = GpuZoneHeader {
            zone_count: u32::try_from(ex.count).expect("the zone count is capped by the table"),
            softness: ex.softness,
            soft_subdiv: GPU_SOFT_SUBDIV,
            _pad: 0,
            origin: pad4(ex.origin),
            rows: [pad4(ex.rows[0]), pad4(ex.rows[1]), pad4(ex.rows[2])],
        };
        for (i, zone) in ex.zones.iter().enumerate().take(ex.count) {
            table.shapes[i] = GpuZoneShape {
                kind: zone.kind,
                n_sides: zone.n_sides,
                flags: (if zone.wide { ZONE_FLAG_WIDE } else { 0 })
                    | (if zone.full { ZONE_FLAG_FULL } else { 0 }),
                _pad: 0,
                p: pad4(zone.p),
                d: pad4(zone.d),
                u: pad4(zone.u),
                v: pad4(zone.v),
                x: pad4(zone.x),
                e: [zone.e0[0], zone.e0[1], zone.e1[0], zone.e1[1]],
            };
            table.absorption[i] = encode_absorption(&zoning.zones[i].absorption.tensor)?;
            for (k, side) in zone.sides.iter().enumerate() {
                let vector = &mut table.sides[i * ZONE_SIDE_VECS + k / 2];
                let at = (k % 2) * 2;
                vector[at] = side[0];
                vector[at + 1] = side[1];
            }
        }
        for (slot, (&node, &weight)) in table.gauss.iter_mut().zip(
            ZoneKernelF32::GAUSS_NODES
                .iter()
                .zip(ZoneKernelF32::GAUSS_WEIGHTS.iter()),
        ) {
            *slot = [node, weight];
        }
        Ok(table)
    }
}

fn check_zoning(zoning: &ZonedAbsorption) -> Result<(), GpuZoneDecline> {
    if zoning
        .zones
        .iter()
        .any(|zone| matches!(zone.shape, ZoneShape::MeshShell { .. }))
    {
        return Err(GpuZoneDecline::MeshShell);
    }
    if !tensor_fits(&zoning.base.tensor)
        || zoning
            .zones
            .iter()
            .any(|zone| !tensor_fits(&zone.absorption.tensor))
    {
        return Err(GpuZoneDecline::TooManyBands);
    }
    zoning.validate().map_err(|_| GpuZoneDecline::Invalid)?;
    Ok(())
}

/// Why the material's positional absorption profile cannot be rendered on the GPU.
#[must_use]
pub fn gpu_zoning_decline(material: &GemMaterial) -> Option<GpuZoneDecline> {
    checked_zoning(material).err()
}

fn checked_zoning(material: &GemMaterial) -> Result<Option<&ZonedAbsorption>, GpuZoneDecline> {
    let Some(zoning) = material.zoning.as_ref() else {
        return Ok(None);
    };
    if zoned_path_scale(material).is_none() {
        return Err(GpuZoneDecline::InvalidPathScale);
    }
    if !(material.scattering_sigma_s <= 0.0 || material.oriented_inclusions().is_some()) {
        return Err(GpuZoneDecline::Scattering);
    }
    check_zoning(zoning)?;
    Ok(Some(zoning))
}

fn checked_material(material: &GemMaterial) -> Result<Option<&ZonedAbsorption>, GpuZoneDecline> {
    if !tensor_fits(&material.absorption) {
        return Err(GpuZoneDecline::TooManyBands);
    }
    let zoning = checked_zoning(material)?;
    material
        .validate()
        .map_err(GpuZoneDecline::InvalidMaterial)?;
    Ok(zoning)
}

/// Why a material cannot be rendered on the GPU, shared with the direct encoder.
#[must_use]
pub fn gpu_material_decline(material: &GemMaterial) -> Option<GpuZoneDecline> {
    checked_material(material).err()
}

/// The tensor and zone table used by the GPU upload after checking material capability.
pub(super) fn material_parts(
    material: &GemMaterial,
) -> Result<(&AbsorptionTensor, GpuZoneTable), GpuZoneDecline> {
    checked_material(material)?.map_or_else(
        || Ok((&material.absorption, GpuZoneTable::zeroed())),
        |zoning| GpuZoneTable::encode_validated(zoning).map(|table| (&zoning.base.tensor, table)),
    )
}

#[cfg(all(test, feature = "gpu"))]
mod band_limits_tests;

#[cfg(test)]
mod tests {
    use super::{super::GpuGemMaterial, *};
    use crate::optics::{
        absorption::AbsorptionBand,
        zoning::{
            K_CYL, K_HALF, K_NONE, K_PRISM, K_SECTOR, K_SLAB, SOFT_SUBDIV, Zone, ZoneAbsorption,
            ZoneFrame,
        },
    };
    use glam::DVec3;

    const TABLE_WGSL: &str = include_str!("../shaders/zoning/01_zone_table.wgsl");

    /// The GPU's boundary-band piece count is the CPU kernel's.
    #[test]
    fn the_gpu_soft_subdivision_is_the_cpu_one() {
        assert_eq!(usize::try_from(GPU_SOFT_SUBDIV).ok(), Some(SOFT_SUBDIV));
    }

    fn tensor(peak: f32) -> AbsorptionTensor {
        AbsorptionTensor::isotropic(vec![AbsorptionBand::new(560.0, 60.0, peak)])
    }

    pub(super) fn half_space(normal: DVec3, offset: f64, peak: f32) -> Zone {
        Zone {
            shape: ZoneShape::HalfSpace { normal, offset },
            absorption: ZoneAbsorption::per_mm(tensor(peak)),
        }
    }

    pub(super) fn zoning_with(zones: Vec<Zone>) -> ZonedAbsorption {
        ZonedAbsorption {
            frame: ZoneFrame::IDENTITY,
            base: ZoneAbsorption::per_mm(tensor(0.05)),
            zones,
            boundary_softness_mm: 0.0,
            follows_axis: false,
        }
    }

    /// Reads `const NAME: u32 = Nu;` out of the zone-table WGSL.
    fn wgsl_const(name: &str) -> u32 {
        let needle = format!("const {name}: u32 = ");
        let start = TABLE_WGSL
            .find(&needle)
            .unwrap_or_else(|| panic!("{name} missing from 01_zone_table.wgsl"))
            + needle.len();
        let end = TABLE_WGSL[start..].find("u;").expect("u32 literal") + start;
        TABLE_WGSL[start..end]
            .trim()
            .parse()
            .expect("decimal literal")
    }

    #[test]
    fn the_wgsl_shape_constants_equal_the_kernel_discriminants() {
        assert_eq!(wgsl_const("ZONE_KIND_NONE"), K_NONE);
        assert_eq!(wgsl_const("ZONE_KIND_HALF"), K_HALF);
        assert_eq!(wgsl_const("ZONE_KIND_SLAB"), K_SLAB);
        assert_eq!(wgsl_const("ZONE_KIND_CYL"), K_CYL);
        assert_eq!(wgsl_const("ZONE_KIND_PRISM"), K_PRISM);
        assert_eq!(wgsl_const("ZONE_KIND_SECTOR"), K_SECTOR);
        assert_eq!(wgsl_const("ZONE_FLAG_WIDE"), ZONE_FLAG_WIDE);
        assert_eq!(wgsl_const("ZONE_FLAG_FULL"), ZONE_FLAG_FULL);
    }

    #[test]
    fn an_unzoned_material_gets_an_all_zero_table_and_its_own_bands() {
        let material = GemMaterial::diamond();
        let (absorption, table) = material_parts(&material).expect("valid plain material");
        assert_eq!(absorption, &material.absorption);
        assert_eq!(table.header.zone_count, 0);
        assert!(bytemuck::bytes_of(&table).iter().all(|&b| b == 0));
        assert_eq!(gpu_zoning_decline(&material), None);
    }

    #[test]
    fn the_table_carries_the_kernel_numbers_and_the_zone_bands() {
        let zoning = zoning_with(vec![
            half_space(DVec3::X, 0.25, 0.4),
            half_space(DVec3::Y, -0.5, 0.7),
        ]);
        let table = GpuZoneTable::encode(&zoning).expect("encodable");
        let ex = ZoneKernelF32::new(&zoning).expect("no mesh").export();
        assert_eq!(table.header.zone_count, 2);
        assert_eq!(table.header.soft_subdiv, GPU_SOFT_SUBDIV);
        assert_eq!(table.header.softness.to_bits(), ex.softness.to_bits());
        assert_eq!(table.shapes[0].kind, K_HALF);
        assert_eq!(table.shapes[0].d[..3], ex.zones[0].d);
        assert_eq!(table.shapes[0].x[0].to_bits(), 0.25f32.to_bits());
        assert_eq!(table.shapes[1].x[0].to_bits(), (-0.5f32).to_bits());
        assert_eq!(table.shapes[2].kind, K_NONE);
        assert_eq!(table.absorption[0].o_ray_band_count, 1);
        assert_eq!(
            table.absorption[0].o_ray_bands[0].peak.to_bits(),
            0.4f32.to_bits()
        );
        assert_eq!(
            table.absorption[1].o_ray_bands[0].peak.to_bits(),
            0.7f32.to_bits()
        );
        assert_eq!(table.absorption[2].o_ray_band_count, 0);
        assert_eq!(table.gauss.len(), ZONE_GAUSS_POINTS);
        for (g, pair) in table.gauss.iter().enumerate() {
            assert_eq!(
                pair[0].to_bits(),
                ZoneKernelF32::GAUSS_NODES[g].to_bits(),
                "node {g}"
            );
            assert_eq!(
                pair[1].to_bits(),
                ZoneKernelF32::GAUSS_WEIGHTS[g].to_bits(),
                "weight {g}"
            );
        }
    }

    #[test]
    fn a_zoned_material_uploads_the_zoning_base_not_its_own_absorption() {
        let mut material =
            GemMaterial::diamond().with_zoning(zoning_with(vec![half_space(DVec3::X, 0.0, 0.4)]));
        // Make the plain tensor disagree with the base zone: the GPU must follow the zones.
        material.absorption = tensor(9.0);
        let (absorption, table) = material_parts(&material).expect("valid zoned material");
        assert_eq!(absorption, &tensor(0.05));
        assert_eq!(table.header.zone_count, 1);
    }

    #[test]
    fn invalid_zoned_units_or_path_scales_decline_without_an_upload() {
        use crate::optics::materials::AbsorptionUnit;
        let material =
            GemMaterial::diamond().with_zoning(zoning_with(vec![half_space(DVec3::X, 0.0, 0.4)]));
        assert!(GpuGemMaterial::try_encode(&material).is_ok());
        for (unit, scale) in [
            (AbsorptionUnit::ModelUnit, 1.0),
            (AbsorptionUnit::PerMm, 0.0),
            (AbsorptionUnit::PerMm, -1.0),
            (AbsorptionUnit::PerMm, f32::NAN),
            (AbsorptionUnit::PerMm, f32::INFINITY),
        ] {
            let mut invalid = material.clone();
            invalid.absorption_unit = unit;
            invalid.absorption_path_scale = scale;
            assert_eq!(
                gpu_material_decline(&invalid),
                Some(GpuZoneDecline::InvalidPathScale)
            );
            assert!(matches!(
                GpuGemMaterial::try_encode(&invalid),
                Err(GpuZoneDecline::InvalidPathScale)
            ));
        }
    }

    #[test]
    fn a_mesh_shell_scattering_or_too_many_bands_decline() {
        let mesh = Zone {
            shape: ZoneShape::MeshShell {
                vertices: vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                ],
                triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
            },
            absorption: ZoneAbsorption::per_mm(tensor(0.3)),
        };
        let with_mesh = GemMaterial::diamond().with_zoning(zoning_with(vec![mesh]));
        assert_eq!(
            gpu_zoning_decline(&with_mesh),
            Some(GpuZoneDecline::MeshShell)
        );

        let mut scattering =
            GemMaterial::diamond().with_zoning(zoning_with(vec![half_space(DVec3::X, 0.0, 0.4)]));
        scattering.scattering_sigma_s = 0.5;
        assert_eq!(
            gpu_zoning_decline(&scattering),
            Some(GpuZoneDecline::Scattering)
        );

        // A haze that is NaN cannot produce a zone upload.
        let mut nan_haze =
            GemMaterial::diamond().with_zoning(zoning_with(vec![half_space(DVec3::X, 0.0, 0.4)]));
        nan_haze.scattering_sigma_s = f32::NAN;
        assert_eq!(
            gpu_zoning_decline(&nan_haze),
            Some(GpuZoneDecline::Scattering)
        );
        assert!(matches!(
            GpuGemMaterial::try_encode(&nan_haze),
            Err(GpuZoneDecline::Scattering)
        ));

        let many = AbsorptionTensor::isotropic(
            (0..=MAX_ABSORPTION_BANDS)
                .map(|i| AbsorptionBand::new(10.0f32.mul_add(i as f32, 450.0), 20.0, 0.1))
                .collect(),
        );
        let mut zoning = zoning_with(vec![half_space(DVec3::X, 0.0, 0.4)]);
        zoning.zones[0].absorption = ZoneAbsorption::per_mm(many);
        let too_many = GemMaterial::diamond().with_zoning(zoning);
        assert_eq!(
            gpu_zoning_decline(&too_many),
            Some(GpuZoneDecline::TooManyBands)
        );

        let fine =
            GemMaterial::diamond().with_zoning(zoning_with(vec![half_space(DVec3::X, 0.0, 0.4)]));
        assert_eq!(gpu_zoning_decline(&fine), None);
        assert!(fine.gpu_supported());
        assert!(!with_mesh.gpu_supported());
        assert!(matches!(
            GpuGemMaterial::try_encode(&too_many),
            Err(GpuZoneDecline::TooManyBands)
        ));
        assert!(matches!(
            GpuGemMaterial::try_encode(&with_mesh),
            Err(GpuZoneDecline::MeshShell)
        ));
    }

    pub(super) fn rows(count: usize) -> Vec<[f32; 3]> {
        (0..count)
            .map(|i| [10.0f32.mul_add(i as f32, 450.0), 20.0, 0.1])
            .collect()
    }

    /// `gpu_supported` is a real predicate, not "unconditionally true": a material with
    /// more bands than the GPU encoding holds is declined, and exactly the capacity is not.
    #[test]
    fn nine_bands_on_an_unzoned_material_route_to_the_cpu() {
        let nine =
            GemMaterial::diamond().with_body_color_bands(&rows(MAX_ABSORPTION_BANDS + 1), 1.0);
        assert_eq!(nine.absorption.o_ray.len(), MAX_ABSORPTION_BANDS + 1);
        assert_eq!(
            super::gpu_material_decline(&nine),
            Some(GpuZoneDecline::TooManyBands)
        );
        assert!(!nine.gpu_supported());

        let eight = GemMaterial::diamond().with_body_color_bands(&rows(MAX_ABSORPTION_BANDS), 1.0);
        assert_eq!(eight.absorption.o_ray.len(), MAX_ABSORPTION_BANDS);
        assert_eq!(super::gpu_material_decline(&eight), None);
        assert!(eight.gpu_supported());
    }

    #[test]
    fn the_beta_ray_counts_too() {
        let bands = |count: usize| -> Vec<AbsorptionBand> {
            (0..count)
                .map(|i| AbsorptionBand::new(10.0f32.mul_add(i as f32, 450.0), 20.0, 0.1))
                .collect()
        };
        let mut material = GemMaterial::by_name("Peridot").expect("biaxial host");
        material.absorption = AbsorptionTensor {
            o_ray: bands(1),
            e_ray: bands(1),
            beta_ray: Some(bands(MAX_ABSORPTION_BANDS + 1)),
            is_pleochroic: true,
        };
        assert_eq!(
            super::gpu_material_decline(&material),
            Some(GpuZoneDecline::TooManyBands)
        );
        assert!(!material.gpu_supported());

        material.absorption.beta_ray = Some(bands(MAX_ABSORPTION_BANDS));
        assert_eq!(super::gpu_material_decline(&material), None);
        assert!(material.gpu_supported());
    }

    #[test]
    fn every_built_in_is_still_gpu_supported() {
        for material in GemMaterial::all_materials() {
            assert_eq!(
                super::gpu_material_decline(&material),
                None,
                "{} must stay on the GPU",
                material.name
            );
            assert!(material.gpu_supported(), "{}", material.name);
        }
    }

    #[test]
    fn prism_sector_and_cylinder_zones_encode() {
        let zones = vec![
            Zone {
                shape: ZoneShape::CoaxialPrism {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Z,
                    n_sides: 3,
                    r_in: 0.0,
                    r_out: 1.0,
                    phase: 0.1,
                },
                absorption: ZoneAbsorption::per_mm(tensor(0.3)),
            },
            Zone {
                shape: ZoneShape::Sector {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Z,
                    angle_from: 0.0,
                    angle_to: 4.0,
                },
                absorption: ZoneAbsorption::per_mm(tensor(0.2)),
            },
        ];
        let table = GpuZoneTable::encode(&zoning_with(zones)).expect("encodable");
        assert_eq!(table.shapes[0].kind, K_PRISM);
        assert_eq!(table.shapes[0].n_sides, 3);
        assert_eq!(table.shapes[1].kind, K_SECTOR);
        assert_eq!(table.shapes[1].flags & ZONE_FLAG_WIDE, ZONE_FLAG_WIDE);
        assert_eq!(table.shapes[1].flags & ZONE_FLAG_FULL, 0);
    }

    /// The prism side normals the shader reads are the host's. For prisms of 3, 5 and 12
    /// sides with a non-zero phase (in zone slot 1, behind a half space), every encoded
    /// `(cos, sin)` is bit-equal to the f32 kernel's own side normal
    /// (`phase + 2 pi k / n_sides`, evaluated in f32 as `ZoneKernelF32` does), the unused
    /// entries and the other zones' entries are zero, and the shader has no `sin` or `cos`
    /// left to disagree with.
    #[test]
    fn the_encoded_prism_sides_are_the_f32_kernels_sides() {
        const TWO_PI: f32 = 2.0 * std::f32::consts::PI;
        assert_eq!(MAX_PRISM_SIDES, 12);
        let phase = 0.37_f32;
        for n_sides in [3_u8, 5, 12] {
            let prism = Zone {
                shape: ZoneShape::CoaxialPrism {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Z,
                    n_sides: u32::from(n_sides),
                    r_in: 0.0,
                    r_out: 1.0,
                    phase: f64::from(phase),
                },
                absorption: ZoneAbsorption::per_mm(tensor(0.3)),
            };
            let zoning = zoning_with(vec![half_space(DVec3::X, 0.0, 0.4), prism]);
            let table = GpuZoneTable::encode(&zoning).expect("encodable");
            let exported = ZoneKernelF32::new(&zoning).expect("no mesh").export();
            let side = |zone: usize, k: usize| -> [f32; 2] {
                let vector = table.sides[zone * ZONE_SIDE_VECS + k / 2];
                let at = (k % 2) * 2;
                [vector[at], vector[at + 1]]
            };
            for (k, exported_side) in exported.zones[1]
                .sides
                .iter()
                .enumerate()
                .take(MAX_PRISM_SIDES as usize)
            {
                let want = if k < usize::from(n_sides) {
                    let k_f32 = f32::from(u8::try_from(k).expect("at most 12 sides"));
                    let angle = phase + TWO_PI * k_f32 / f32::from(n_sides);
                    [angle.cos(), angle.sin()]
                } else {
                    [0.0, 0.0]
                };
                assert_eq!(
                    side(1, k).map(f32::to_bits),
                    want.map(f32::to_bits),
                    "side {k} of {n_sides}"
                );
                assert_eq!(
                    side(1, k).map(f32::to_bits),
                    exported_side.map(f32::to_bits),
                    "side {k} of {n_sides} against the kernel's export"
                );
                for other in [0, 2, 3] {
                    assert_eq!(side(other, k), [0.0, 0.0], "zone {other}, side {k}");
                }
            }
        }
        let kernel = include_str!("../shaders/zoning/02_zone_kernel.wgsl");
        assert!(!kernel.contains("sin(") && !kernel.contains("cos("));
    }
}
