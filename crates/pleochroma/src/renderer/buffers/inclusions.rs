//! The oriented-inclusion block of [`GpuGemMaterial`](super::GpuGemMaterial).
//!
//! [`GpuInclusionBlock`] is the GPU twin of `GemMaterial::inclusions` (the resolved
//! [`InclusionSet`]): up to four families of oriented scatterers, the plain haze that scatters
//! alongside them, and room for two features that append data to the same block without moving
//! any offset: the domain structure of opal and labradorite (`structure`, with its seed and flag
//! in `header`) and the abraded-edge band (`edge`).
//!
//! # Layout (304 bytes, at offset 3248 of the material)
//!
//! | Field | Offset | Content |
//! |---|---|---|
//! | `header` | 0 | `[family_count, structure_flag, domain_seed, lattice_posed]` |
//! | `fam_dir` | 16 | per family: needle axis or platelet normal in `.xyz`, kind in `.w` |
//! | `fam_params` | 80 | per family: `[sigma, p, lobe, rho]` |
//! | `haze` | 144 | `[sigma_HG, g, a, b]`: the Henyey-Greenstein haze, set only with inclusions; `a` and `b` are the machine sweep of the abraded-edge band (`SurfaceUpload::apply_to_material`) |
//! | `structure` | 160 | three rows for the domain structure; zero when off |
//! | `edge` | 208 | `[width, alpha, halo_rq_nm, arm_offset_deg]`: the abraded-edge band; zero when off |
//! | `lattice` | 224 | three `[x, y, z, 0]` columns of the structure's `lattice_from_world`; zero unless posed |
//! | `scratch_up` | 272 | `[up.x, up.y, up.z, posed]`: the up direction of a turned stone's scratches; zero as designed |
//! | `scratch_side` | 288 | `[side.x, side.y, side.z, 0]`: the fallback direction on a facet facing along `up` |
//!
//! Every field is a `u32`/`f32` quad, so the Rust offsets are the WGSL ones (the struct's
//! alignment is 16 and the whole block is a multiple of it); the asserts below pin them.
//! A material without inclusions encodes to all zeros.

use core::mem::offset_of;

use crate::optics::{
    inclusions::{FamilyKind, MAX_FAMILIES, NEEDLE_LOBE_FLOOR, bragg::BraggStructure},
    materials::GemMaterial,
    raytracer::scattering::hg::{clamped_asymmetry, clamped_sigma_s},
};

/// The `kind` stored in `fam_dir[i].w`, as the float the shader switches on.
pub mod family_kind {
    /// Needles of one axis.
    pub const NEEDLE: f32 = 0.0;
    /// Platelets of one normal.
    pub const PLATELET: f32 = 1.0;
    /// Needles of every orientation.
    pub const RANDOM_NEEDLE: f32 = 2.0;
}

/// Rows of [`GpuInclusionBlock::structure`].
pub const STRUCTURE_ROWS: usize = 3;

/// The three `structure` rows of a [`BraggStructure`], the data `bragg_structure` in
/// `transport_physics/12_bragg_domains.wgsl` reads back:
///
/// | Row | Content |
/// |---|---|
/// | 0 | `[cell_size, lambda_low_nm, lambda_high_nm, purity]` |
/// | 1 | `[coverage, mosaic, kappa, majorant]` |
/// | 2 | `[normal.x, normal.y, normal.z, 0]` (zero: a random normal per domain) |
///
/// `kappa` and the majorant are computed here, by the CPU's own functions, so both sides use the
/// same bits. The domain seed travels in `header[2]`.
#[must_use]
pub fn structure_rows(structure: &BraggStructure) -> [[f32; 4]; STRUCTURE_ROWS] {
    [
        [
            structure.cell_size,
            structure.lambda_low_nm,
            structure.lambda_high_nm,
            structure.purity,
        ],
        [
            structure.coverage,
            structure.mosaic,
            structure.kappa(),
            structure.majorant(),
        ],
        [
            structure.normal.x,
            structure.normal.y,
            structure.normal.z,
            0.0,
        ],
    ]
}

/// The three columns of `structure.lattice_from_world`, each as `[x, y, z, 0]`.
///
/// `bragg_structure` in `transport_physics/12_bragg_domains.wgsl` rebuilds the matrix with
/// `mat3x3`. Read only when `header[3]` (the posed flag) is nonzero.
#[must_use]
pub const fn structure_lattice(structure: &BraggStructure) -> [[f32; 4]; 3] {
    let m = structure.lattice_from_world;
    [
        [m.x_axis.x, m.x_axis.y, m.x_axis.z, 0.0],
        [m.y_axis.x, m.y_axis.y, m.y_axis.z, 0.0],
        [m.z_axis.x, m.z_axis.y, m.z_axis.z, 0.0],
    ]
}

/// The inclusion block, GPU-encoded. See the module documentation for the layout.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuInclusionBlock {
    /// `[family_count, structure_flag, domain_seed, lattice_posed]`. `lattice_posed` is 1 when
    /// the domain map is turned against the world (`lattice` is then read), otherwise 0.
    pub header: [u32; 4],
    /// World direction (`.xyz`, zero for random needles) and [`family_kind`] (`.w`).
    pub fam_dir: [[f32; 4]; MAX_FAMILIES],
    /// `[sigma, p, lobe, rho]`: the strength at 550 nm, the spectral exponent, the lobe width
    /// and the needle azimuthal forwardness.
    pub fam_params: [[f32; 4]; MAX_FAMILIES],
    /// `[sigma_HG, g, a, b]`: the Henyey-Greenstein haze (set only with inclusions); `a` and `b`
    /// are the machine sweep of the abraded-edge band, written by
    /// `SurfaceUpload::apply_to_material` (zero otherwise).
    pub haze: [f32; 4],
    /// The domain structure of opal and labradorite; zero when off.
    pub structure: [[f32; 4]; STRUCTURE_ROWS],
    /// `[width, alpha, halo_rq_nm, arm_offset_deg]`, the abraded-edge band; zero when off.
    /// [`Self::with_edge`] sets the first two; `SurfaceUpload::apply_to_material` sets all four.
    pub edge: [f32; 4],
    /// The columns of the domain map's `lattice_from_world` ([`structure_lattice`]); zero
    /// unless the structure is posed.
    pub lattice: [[f32; 4]; 3],
    /// `[up.x, up.y, up.z, posed]`: the up direction the polishing scratches are measured against
    /// (`ScratchBasis::up`), with `posed` 1 when the stone is turned. All zero for a stone as
    /// designed, which the shader reads as model `+Y`.
    pub scratch_up: [f32; 4],
    /// `[side.x, side.y, side.z, 0]`: the direction the scratches take on a facet facing along
    /// `up` (`ScratchBasis::side`). Read only when `scratch_up.w` is nonzero.
    pub scratch_side: [f32; 4],
}

const _: () = {
    assert!(offset_of!(GpuInclusionBlock, header) == 0);
    assert!(offset_of!(GpuInclusionBlock, fam_dir) == 16);
    assert!(offset_of!(GpuInclusionBlock, fam_params) == 80);
    assert!(offset_of!(GpuInclusionBlock, haze) == 144);
    assert!(offset_of!(GpuInclusionBlock, structure) == 160);
    assert!(offset_of!(GpuInclusionBlock, edge) == 208);
    assert!(offset_of!(GpuInclusionBlock, lattice) == 224);
    assert!(offset_of!(GpuInclusionBlock, scratch_up) == 272);
    assert!(offset_of!(GpuInclusionBlock, scratch_side) == 288);
    assert!(size_of::<GpuInclusionBlock>() == 304);
    assert!(MAX_FAMILIES == 4);
};

/// The lobe width written for a family: a needle's is floored at [`NEEDLE_LOBE_FLOOR`] like the
/// CPU's `needle_lobe`, because an ideal cone has no density at the direction it samples.
pub(super) const fn encoded_lobe(kind: FamilyKind, lobe: f32) -> f32 {
    match kind {
        FamilyKind::Platelet => lobe,
        FamilyKind::Needle | FamilyKind::RandomNeedle => lobe.max(NEEDLE_LOBE_FLOOR),
    }
}

impl GpuInclusionBlock {
    /// The block of `material`: its oriented families and the haze that goes with them, all
    /// zero when the material has no active inclusions (the same gate the CPU tracer reads,
    /// `GemMaterial::oriented_inclusions`).
    #[must_use]
    pub fn encode(material: &GemMaterial) -> Self {
        let mut block = Self::default();
        let Some(set) = material.oriented_inclusions() else {
            return block;
        };
        for (slot, family) in set.families().iter().enumerate() {
            let kind = match family.kind {
                FamilyKind::Needle => family_kind::NEEDLE,
                FamilyKind::Platelet => family_kind::PLATELET,
                FamilyKind::RandomNeedle => family_kind::RANDOM_NEEDLE,
            };
            // The CPU reads a needle's lobe through `needle_lobe` (floored); the shader has no
            // floor of its own, so the block carries the floored width.
            let lobe = encoded_lobe(family.kind, family.lobe);
            block.fam_dir[slot] = [family.dir.x, family.dir.y, family.dir.z, kind];
            block.fam_params[slot] = [family.sigma, f32::from(family.p), lobe, family.rho];
            block.header[0] += 1;
        }
        block.haze = [
            clamped_sigma_s(material.scattering_sigma_s),
            clamped_asymmetry(material.scattering_g),
            0.0,
            0.0,
        ];
        if let Some(structure) = set.structure() {
            block = block.with_structure(1, structure.seed, structure_rows(structure));
            if structure.is_posed() {
                block.header[3] = 1;
                block.lattice = structure_lattice(structure);
            }
        }
        block
    }

    /// The block with the domain structure of an opal or labradorite: its flag, the seed of
    /// the domain map and the three parameter rows ([`structure_rows`] encodes them).
    #[must_use]
    pub const fn with_structure(
        mut self,
        flag: u32,
        domain_seed: u32,
        rows: [[f32; 4]; STRUCTURE_ROWS],
    ) -> Self {
        self.header[1] = flag;
        self.header[2] = domain_seed;
        self.structure = rows;
        self
    }

    /// The block with the abraded-edge band: its width in model units and its GGX roughness.
    #[must_use]
    pub const fn with_edge(mut self, width: f32, alpha: f32) -> Self {
        self.edge = [width, alpha, 0.0, 0.0];
        self
    }
}
