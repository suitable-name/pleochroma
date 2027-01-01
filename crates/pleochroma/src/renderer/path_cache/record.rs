//! The exit record: one way light can leave the stone for a cached sub-pixel position.
//!
//! A record stores the exit direction at the reference wavelength (octahedral, two `u16`), the
//! octahedral step of the direction between 510 and 610 nm (two `f16`), the absorption-free
//! spectral weight at the eight comb wavelengths (eight `f16`) and three optical-depth
//! coefficients (three `f32` as bits). It is 44 bytes, `Pod`, and read by the GPU as eleven `u32`
//! words.
//!
//! # The direction follows the refractive index
//!
//! An exit direction turns with the refractive index, which is strongly curved in the wavelength.
//! The stored step is applied in units of the index step between 510 and 610 nm: the direction at
//! `lambda` is the reference direction plus the step times [`DispersionShift::at`], which is
//! `(n(lambda) - n(560)) / (n(610) - n(510))` for the material's base dispersion curve `n`. The
//! shift is `-a` at 510 nm and `1 - a` at 610 nm, so both neighbour directions are reproduced.
//! The base curve serves every record, also a branch that ends in the extraordinary mode: the two
//! curves of a material have nearly the same shape and the shift is a ratio of index steps.
//!
//! # Absorption is not in the comb
//!
//! A branch's Beer-Lambert factor is `exp(-tau(lambda))` with
//! `tau(lambda) = D_o a_o(lambda) + D_e a_e(lambda) + D_beta a_beta(lambda)`: the material's
//! principal absorption spectra times three coefficients that depend on the branch only (the
//! path length of every interior segment times the squared components of its eigenmode's field
//! along the principal axes, see `bounce::segment_principal_depths`). An absorption band is
//! narrower than the 50 nm comb, so the comb holds only the smooth Fresnel/Stokes weight and
//! phase B multiplies by `exp(-tau)` at each sample's own wavelength.

use glam::{Vec2, Vec3};

use crate::optics::{dispersion::DispersionModel, materials::GemMaterial};

/// Number of comb wavelengths a record stores a weight for.
pub const COMB_LEN: usize = 8;

/// The fixed wavelength comb (nm): the centres of eight 50 nm bins covering 385 to 785 nm.
pub const COMB_NM: [f32; COMB_LEN] = [410.0, 460.0, 510.0, 560.0, 610.0, 660.0, 710.0, 760.0];

/// Comb spacing in nm.
pub const COMB_STEP_NM: f32 = 50.0;

/// Reference wavelength (nm) of the stored direction.
pub const REFERENCE_NM: f32 = 560.0;

/// Index of the reference wavelength in [`COMB_NM`].
pub const REFERENCE_SLOT: usize = 3;

/// Wavelength span (nm) of the stored direction step.
///
/// The step is the octahedral direction at `REFERENCE_NM + DERIVATIVE_SPAN_NM / 2` minus the one at
/// `REFERENCE_NM - DERIVATIVE_SPAN_NM / 2`, applied in units of the index step between those
/// wavelengths ([`DispersionShift`]).
pub const DERIVATIVE_SPAN_NM: f32 = 100.0;

/// A smaller index step between the neighbour wavelengths than this marks a material without
/// dispersion; its shift is linear in the wavelength.
const MIN_INDEX_STEP: f32 = 1.0e-7;

/// The factor that multiplies a record's direction step at a wavelength.
///
/// `at(lambda)` is `(n(lambda) - n(560)) / (n(610) - n(510))` for the material's base dispersion
/// curve `n`: zero at the reference wavelength, `-a` at 510 nm and `1 - a` at 610 nm. A material
/// whose index step between 510 and 610 nm is below `1.0e-7` has zero steps anyway and uses
/// `(lambda - 560) / 100`. The GPU twin is `pcb_spectral_setup` in
/// `shaders/path_cache/phase_b.wgsl`.
#[derive(Clone, Copy, Debug)]
pub struct DispersionShift {
    /// The material's base dispersion curve.
    model: DispersionModel,
    /// The index at the reference wavelength.
    n_ref: f32,
    /// One over the index step between the neighbour wavelengths.
    inv_span: f32,
    /// The material has no measurable dispersion: the shift is linear in the wavelength.
    linear: bool,
}

impl DispersionShift {
    /// The shift of `material`'s base dispersion curve.
    #[must_use]
    pub fn new(material: &GemMaterial) -> Self {
        let model = material.dispersion;
        let half_span = DERIVATIVE_SPAN_NM / 2.0;
        let n_low = model.evaluate(REFERENCE_NM - half_span);
        let n_high = model.evaluate(REFERENCE_NM + half_span);
        let span = n_high - n_low;
        let linear = span.abs() < MIN_INDEX_STEP;
        Self {
            model,
            n_ref: model.evaluate(REFERENCE_NM),
            inv_span: if linear { 0.0 } else { 1.0 / span },
            linear,
        }
    }

    /// The shift at `lambda_nm`.
    #[must_use]
    pub fn at(&self, lambda_nm: f32) -> f32 {
        if self.linear {
            (lambda_nm - REFERENCE_NM) / DERIVATIVE_SPAN_NM
        } else {
            (self.model.evaluate(lambda_nm) - self.n_ref) * self.inv_span
        }
    }
}

/// Number of optical-depth coefficients of a record: one per principal absorption spectrum.
pub const DEPTH_LEN: usize = 3;

/// Slot of the ordinary (`o_ray`, biaxial alpha) coefficient in [`ExitRecord::depths`].
pub const DEPTH_O: usize = 0;
/// Slot of the extraordinary (`e_ray`, biaxial gamma) coefficient.
pub const DEPTH_E: usize = 1;
/// Slot of the `beta_ray` coefficient (zero unless the material is biaxial with a beta spectrum).
pub const DEPTH_BETA: usize = 2;

/// Lower edge (nm) of the first comb bin.
pub(crate) const BIN_ORIGIN_NM: f32 = 385.0;

/// The record holds one wavelength bin only: `weight` is non-zero in slot [`ExitRecord::bin`].
pub const FLAG_PER_BIN: u32 = 1 << 0;
/// The branch ended in the extraordinary (uniaxial) or second (biaxial) eigenmode.
pub const FLAG_EXTRAORDINARY: u32 = 1 << 1;
/// Every interior reflection of the branch was a total internal reflection.
pub const FLAG_TIR_DOMINATED: u32 = 1 << 2;
/// The first-surface reflection of the camera ray, which the lighting's surface glare scales.
pub const FLAG_GLARE: u32 = 1 << 3;
/// The camera ray missed the stone; the record is the direct view of the environment.
pub const FLAG_DIRECT: u32 = 1 << 4;
/// Bit position of the 3-bit wavelength bin of a `PER_BIN` record.
pub const BIN_SHIFT: u32 = 8;
/// Mask of the wavelength bin after [`BIN_SHIFT`]: three bits, the eight comb bins.
pub const BIN_MASK: u32 = 7;
/// Bit position of the 8-bit interior bounce count.
pub const BOUNCE_SHIFT: u32 = 16;

/// One way light can leave the stone for a cached sub-pixel position.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ExitRecord {
    /// Exit direction at 560 nm, octahedral-encoded (2 x u16).
    pub dir_oct: [u16; 2],
    /// Octahedral step of the direction between 510 and 610 nm (2 x f16 as u16), applied in units
    /// of the index step between them ([`DispersionShift`]); zero for `PER_BIN` records.
    pub ddir_dlambda: [u16; 2],
    /// Absorption-free spectral weight at the [`COMB_NM`] wavelengths (8 x f16 as u16): the Stokes
    /// intensity the branch carries for unpolarized camera light, before Beer-Lambert absorption.
    pub weight: [u16; COMB_LEN],
    /// `FLAG_*` bits, the wavelength bin and the interior bounce count.
    pub flags: u32,
    /// The folded branch signature of the branch (`signature::fold_sig`): the cover test compares it
    /// with the traced path's.
    pub signature: u32,
    /// The optical-depth coefficients (`f32` bits) in absorption-length units, slots [`DEPTH_O`],
    /// [`DEPTH_E`], [`DEPTH_BETA`]: the branch's optical depth at a wavelength is their dot product
    /// with the material's principal absorption coefficients there. All zero for a branch that
    /// crossed no absorbing material and for every record of a zoned material, whose comb weights
    /// keep their absorption (a scattering material is not cached).
    pub depth_bits: [u32; DEPTH_LEN],
}

const _: () = assert!(size_of::<ExitRecord>() == 44);

/// Narrows a value already masked to 16 bits.
fn low16(value: u32) -> u16 {
    // A masked value always fits; the fallback is unreachable.
    u16::try_from(value & 0xffff).unwrap_or(0)
}

/// Converts an `f32` to IEEE half-precision bits, rounding to nearest even.
#[must_use]
pub fn f32_to_f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = low16(bits >> 16) & 0x8000;
    let exponent = i32::try_from((bits >> 23) & 0xff).unwrap_or(0);
    let mantissa = bits & 0x007f_ffff;
    if exponent == 0xff {
        let payload = if mantissa == 0 { 0 } else { 0x0200 };
        return sign | 0x7c00 | payload;
    }
    let unbiased = exponent - 127;
    if unbiased > 15 {
        return sign | 0x7c00;
    }
    if unbiased >= -14 {
        let half_exponent = u32::try_from(unbiased + 15).unwrap_or(0);
        let mut half = (half_exponent << 10) | (mantissa >> 13);
        let round_bits = mantissa & 0x1fff;
        if round_bits > 0x1000 || (round_bits == 0x1000 && (half & 1) == 1) {
            half += 1;
        }
        return sign | low16(half);
    }
    if unbiased >= -25 {
        let full = mantissa | 0x0080_0000;
        let shift = u32::try_from(-unbiased - 1).unwrap_or(24);
        let mut half = full >> shift;
        let remainder = full & ((1_u32 << shift) - 1);
        let halfway = 1_u32 << (shift - 1);
        if remainder > halfway || (remainder == halfway && (half & 1) == 1) {
            half += 1;
        }
        return sign | low16(half);
    }
    sign
}

#[cfg(test)]
thread_local! {
    /// Calls of [`f16_bits_to_f32`] on this thread: the probe of the decode-once tests.
    pub(super) static F16_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Converts IEEE half-precision bits to an `f32`.
#[must_use]
pub fn f16_bits_to_f32(bits: u16) -> f32 {
    #[cfg(test)]
    F16_DECODES.with(|count| count.set(count.get() + 1));
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x03ff);
    let magnitude = match exponent {
        0 => mantissa * 2.0_f32.powi(-24),
        0x1f => {
            if bits.trailing_zeros() >= 10 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exponent - 15),
    };
    sign * magnitude
}

/// The index a whole-number `f32` names, clamped to `0..=7`.
fn whole_index(value: f32) -> usize {
    const WHOLE: [f32; 8] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    // The largest whole number not above the value; 0 for a value below 1 or not a number.
    WHOLE
        .iter()
        .rposition(|&whole| whole <= value.clamp(0.0, 7.0))
        .unwrap_or(0)
}

/// Quantizes a value in `[0, 1]` to 16 bits (rounded to nearest, a NaN is 0).
///
/// The rounded value is a whole number in `0..=65535`; its integer is read from the float's
/// bits (mantissa shifted by the exponent), which is the truncation of the conversion.
fn quantize_unorm16(value: f32) -> u16 {
    let scaled = (value.clamp(0.0, 1.0) * 65535.0).round();
    if scaled.is_nan() || scaled < 1.0 {
        return 0;
    }
    let bits = scaled.to_bits();
    let exponent = (bits >> 23) - 127;
    let mantissa = (bits & 0x007f_ffff) | 0x0080_0000;
    u16::try_from(mantissa >> (23 - exponent)).unwrap_or(u16::MAX)
}

/// Octahedral position (in `[-1, 1]^2`) of a direction.
#[must_use]
pub fn oct_encode(dir: Vec3) -> Vec2 {
    let unit = dir.normalize_or_zero();
    let unit = if unit.length_squared() < 0.5 {
        Vec3::Z
    } else {
        unit
    };
    let l1 = unit.x.abs() + unit.y.abs() + unit.z.abs();
    let p = Vec2::new(unit.x, unit.y) / l1;
    if unit.z < 0.0 {
        Vec2::new(
            signed_like(1.0 - p.y.abs(), p.x),
            signed_like(1.0 - p.x.abs(), p.y),
        )
    } else {
        p
    }
}

/// `magnitude` with the sign of `sign_of`, where zero (of either sign) counts as positive.
fn signed_like(magnitude: f32, sign_of: f32) -> f32 {
    if sign_of >= 0.0 {
        magnitude
    } else {
        -magnitude
    }
}

/// The position inside `[-1, 1]^2` that continues the octahedral map past its edge.
///
/// Across an outer edge the map continues at the mirrored point: `x > 1` is `(2 - x, -y)`, `y > 1`
/// is `(-x, 2 - y)`, and likewise at `-1`. A position that is still outside afterwards is
/// clamped. Positions inside the square are returned unchanged. The GPU twin is the start of
/// `pcb_oct_decode` in `shaders/path_cache/phase_b.wgsl`.
fn reflect_into_square(p: Vec2) -> Vec2 {
    let mut q = p;
    if q.x.abs() > 1.0 {
        q = Vec2::new(signed_like(2.0, q.x) - q.x, -q.y);
    }
    if q.y.abs() > 1.0 {
        q = Vec2::new(-q.x, signed_like(2.0, q.y) - q.y);
    }
    q.clamp(Vec2::NEG_ONE, Vec2::ONE)
}

/// Unit direction of an octahedral position; a position outside the square is first brought
/// back in ([`reflect_into_square`]).
///
/// Divides by the length like `pcb_oct_decode` of `shaders/path_cache/phase_b.wgsl` (its twin);
/// not `normalize_or_zero`, which multiplies by the reciprocal.
#[must_use]
pub fn oct_decode(p: Vec2) -> Vec3 {
    let p = reflect_into_square(p);
    let z = 1.0 - p.x.abs() - p.y.abs();
    let v = if z < 0.0 {
        Vec3::new(
            signed_like(1.0 - p.y.abs(), p.x),
            signed_like(1.0 - p.x.abs(), p.y),
            z,
        )
    } else {
        Vec3::new(p.x, p.y, z)
    };
    let len = v.length();
    if len > 0.0 { v / len } else { Vec3::ZERO }
}

/// Quantizes an octahedral position to two `u16`.
#[must_use]
pub fn oct_pack(p: Vec2) -> [u16; 2] {
    // Separate multiply and add: phase_b.wgsl has no pack line, so there is no fma twin.
    let scaled = p * 0.5;
    [
        quantize_unorm16(scaled.x + 0.5),
        quantize_unorm16(scaled.y + 0.5),
    ]
}

/// Inverse of [`oct_pack`].
#[must_use]
pub fn oct_unpack(bits: [u16; 2]) -> Vec2 {
    // Fused: twin of the `fma(` at `pcb_unpack_oct` of phase_b.wgsl: fma(x, 2.0, -1.0).
    let unit = Vec2::new(f32::from(bits[0]), f32::from(bits[1])) / 65535.0;
    Vec2::new(unit.x.mul_add(2.0, -1.0), unit.y.mul_add(2.0, -1.0))
}

/// `depth . alphas` as `fma(d0, a0, fma(d1, a1, d2 * a2))`.
///
/// Fused: twin of the `fma(` at `pcb_optical_depth` of `shaders/path_cache/phase_b.wgsl`.
#[must_use]
pub fn depth_dot(depth: &[f32; DEPTH_LEN], alphas: &[f32; DEPTH_LEN]) -> f32 {
    depth[0].mul_add(alphas[0], depth[1].mul_add(alphas[1], depth[2] * alphas[2]))
}

/// Index of the comb bin that contains `lambda_nm` (clamped to the comb).
#[must_use]
pub fn bin_of(lambda_nm: f32) -> usize {
    let index = ((lambda_nm - BIN_ORIGIN_NM) / COMB_STEP_NM).floor();
    if index.is_nan() {
        0
    } else {
        whole_index(index)
    }
}

impl ExitRecord {
    /// Builds a record without absorption from its unquantized parts.
    ///
    /// `slope` is the octahedral step of the direction between 510 and 610 nm
    /// ([`DERIVATIVE_SPAN_NM`] apart, centred on [`REFERENCE_NM`]) and `weight` the
    /// absorption-free comb weight. [`Self::with_depth`] adds the optical-depth coefficients.
    #[must_use]
    pub fn new(
        dir: Vec3,
        slope: Vec2,
        weight: [f32; COMB_LEN],
        flags: u32,
        signature: u32,
    ) -> Self {
        Self {
            dir_oct: oct_pack(oct_encode(dir)),
            ddir_dlambda: [f32_to_f16_bits(slope.x), f32_to_f16_bits(slope.y)],
            weight: weight.map(f32_to_f16_bits),
            flags,
            signature,
            depth_bits: [0; DEPTH_LEN],
        }
    }

    /// The record with the optical-depth coefficients `depth` (a coefficient that is not a
    /// positive finite number is stored as zero).
    #[must_use]
    pub const fn with_depth(mut self, depth: [f32; DEPTH_LEN]) -> Self {
        let mut slot = 0;
        while slot < DEPTH_LEN {
            let value = depth[slot];
            self.depth_bits[slot] = if value.is_finite() && value > 0.0 {
                value.to_bits()
            } else {
                0
            };
            slot += 1;
        }
        self
    }

    /// The three optical-depth coefficients.
    #[must_use]
    pub const fn depths(&self) -> [f32; DEPTH_LEN] {
        [
            f32::from_bits(self.depth_bits[0]),
            f32::from_bits(self.depth_bits[1]),
            f32::from_bits(self.depth_bits[2]),
        ]
    }

    /// `true` when the branch crossed absorbing material (a coefficient is not zero).
    #[must_use]
    pub const fn has_depth(&self) -> bool {
        (self.depth_bits[0] | self.depth_bits[1] | self.depth_bits[2]) != 0
    }

    /// The branch's optical depth for the principal absorption coefficients `alphas` of one
    /// wavelength (slots [`DEPTH_O`], [`DEPTH_E`], [`DEPTH_BETA`]).
    ///
    /// The GPU twin is `pcb_optical_depth` of `shaders/path_cache/phase_b.wgsl`.
    #[must_use]
    pub fn optical_depth(&self, alphas: [f32; DEPTH_LEN]) -> f32 {
        depth_dot(&self.depths(), &alphas)
    }

    /// The exit direction at the reference wavelength.
    #[must_use]
    pub fn direction(&self) -> Vec3 {
        oct_decode(oct_unpack(self.dir_oct))
    }

    /// The exit direction at `lambda_nm`: the reference direction plus the stored step times the
    /// material's shift at that wavelength.
    #[must_use]
    pub fn direction_at(&self, lambda_nm: f32, shift: &DispersionShift) -> Vec3 {
        self.direction_at_shift(shift.at(lambda_nm))
    }

    /// The exit direction for a wavelength whose [`DispersionShift::at`] value is `shift`: the
    /// reference direction plus the stored step times `shift`.
    #[must_use]
    pub fn direction_at_shift(&self, shift: f32) -> Vec3 {
        let ddir = Vec2::new(
            f16_bits_to_f32(self.ddir_dlambda[0]),
            f16_bits_to_f32(self.ddir_dlambda[1]),
        );
        oct_decode(oct_unpack(self.dir_oct) + ddir * shift)
    }

    /// The eight stored absorption-free weights as `f32`.
    #[must_use]
    pub fn weights(&self) -> [f32; COMB_LEN] {
        self.weight.map(f16_bits_to_f32)
    }

    /// `true` when the record holds one wavelength bin only.
    #[must_use]
    pub const fn is_per_bin(&self) -> bool {
        self.flags & FLAG_PER_BIN != 0
    }

    /// The wavelength bin of a `PER_BIN` record.
    #[must_use]
    pub const fn bin(&self) -> usize {
        ((self.flags >> BIN_SHIFT) & BIN_MASK) as usize
    }

    /// The absorption-free spectral weight at `lambda_nm`.
    ///
    /// A merged record interpolates linearly between the comb wavelengths (clamped at the ends).
    /// A `PER_BIN` record is its bin's value inside the bin and zero outside. The weight a sample
    /// sees is this times `exp(-optical_depth)` at its wavelength (`shade::Shader`); the cover
    /// test reads this value alone.
    #[must_use]
    pub fn weight_at(&self, lambda_nm: f32) -> f32 {
        self.weight_with(lambda_nm, |slot| f16_bits_to_f32(self.weight[slot]))
    }

    /// [`Self::weight_at`] for every wavelength of `lambdas`, with each stored half float decoded
    /// once for the whole set instead of once per wavelength. The values are bit for bit
    /// those of [`Self::weight_at`].
    #[must_use]
    pub fn weights_at(&self, lambdas: &[f32; COMB_LEN]) -> [f32; COMB_LEN] {
        let mut decoded = [0.0_f32; COMB_LEN];
        if self.is_per_bin() {
            // Only the bin's slot is ever read.
            let bin = self.bin();
            decoded[bin] = f16_bits_to_f32(self.weight[bin]);
        } else {
            decoded = self.weights();
        }
        let mut out = [0.0_f32; COMB_LEN];
        for (slot, &lambda) in out.iter_mut().zip(lambdas) {
            *slot = self.weight_with(lambda, |index| decoded[index]);
        }
        out
    }

    /// The weight at `lambda_nm`, reading the stored value of a comb slot through `value`.
    fn weight_with(&self, lambda_nm: f32, value: impl Fn(usize) -> f32) -> f32 {
        if self.is_per_bin() {
            let bin = self.bin();
            return if bin_of(lambda_nm) == bin {
                value(bin)
            } else {
                0.0
            };
        }
        let position = ((lambda_nm - COMB_NM[0]) / COMB_STEP_NM).clamp(0.0, 7.0);
        let lower_whole = position.floor().min(6.0);
        let fraction = position - lower_whole;
        let lower = whole_index(lower_whole);
        // Fused: twin of the `fma(` at `pcb_weight_at` of phase_b.wgsl:
        // fma(lower, 1 - fraction, upper * fraction).
        value(lower).mul_add(1.0 - fraction, value(lower + 1) * fraction)
    }

    /// `true` when this record stands for the branch with the folded signature `signature` at the
    /// hero wavelength `lambda_hero`.
    ///
    /// A merged record covers its branch at every wavelength. A `PER_BIN` record covers it where
    /// the hero lies in its bin. The transmittance and the stored weight never decide the cover:
    /// a branch absorbed to nearly nothing is still covered. The GPU twin is `pcc_covered` of
    /// `shaders/path_cache/complete.wgsl`.
    #[must_use]
    pub fn covers(&self, signature: u32, lambda_hero: f32) -> bool {
        self.signature == signature && (!self.is_per_bin() || bin_of(lambda_hero) == self.bin())
    }

    /// `true` when the camera ray missed the stone and the record is the direct view.
    #[must_use]
    pub const fn is_direct(&self) -> bool {
        self.flags & FLAG_DIRECT != 0
    }

    /// The interior bounce count the record's branch took (saturating at 255).
    #[must_use]
    pub const fn bounces(&self) -> u32 {
        (self.flags >> BOUNCE_SHIFT) & 0xff
    }
}
