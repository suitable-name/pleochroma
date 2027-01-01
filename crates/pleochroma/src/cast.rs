//! Float-to-integer casts without the `as` operator.
//!
//! The workspace forbids `as` between float and integer types (`cast_possible_truncation`,
//! `cast_sign_loss` and the lints around them are enforced, and no `#[allow]` or `#[expect]`
//! may silence them). Every site that needs the saturating cast of the language, where NaN
//! becomes 0 and a value outside the target range becomes the nearest bound, calls one of
//! the helpers here.
//!
//! Each helper goes through the lane-wise cast of `glam` 0.34.1 (`as_uvec2`, `as_ivec2`,
//! `as_u8vec2`, `as_u16vec2`, `as_usizevec2`, `as_u64vec2` of `Vec2` and `DVec2`, `as_vec2` of
//! `DVec2`). Each of those is a plain scalar `self.x as T` in the vendored source
//! (`glam-0.34.1/src/f32/vec2.rs` and `src/f64/dvec2.rs`, no SIMD intrinsic: `Vec2` and `DVec2`
//! are scalar structs in every glam configuration), so the result is the saturating `as` cast
//! bit for bit, and `glam` stays pinned at `=0.34.1`.
//!
//! The helpers truncate toward zero like `as`; a caller that wants rounding rounds first
//! (`x.round()`), a caller that wants a bound checked before the cast checks it itself.
//!
//! Access from other targets: the module is `pub` and `#[doc(hidden)]`, so `tests/`,
//! `examples/` and `benches/` write `use pleochroma::cast::f32_to_u32;`. A `#[path]` include of
//! this file is not used: an including target would carry the helpers it does not call as
//! dead code, and the hard rules allow no attribute to silence that.

use glam::{DVec2, Vec2};

/// `x as u32` (saturating, NaN is 0, negative values are 0).
#[inline]
#[must_use]
pub fn f32_to_u32(x: f32) -> u32 {
    Vec2::splat(x).as_uvec2().x
}

/// `x as i32` (saturating, NaN is 0).
#[inline]
#[must_use]
pub fn f32_to_i32(x: f32) -> i32 {
    Vec2::splat(x).as_ivec2().x
}

/// `x as u8` (saturating, NaN is 0, negative values are 0).
#[inline]
#[must_use]
pub fn f32_to_u8(x: f32) -> u8 {
    Vec2::splat(x).as_u8vec2().x
}

/// `x as u16` (saturating, NaN is 0, negative values are 0).
#[inline]
#[must_use]
pub fn f32_to_u16(x: f32) -> u16 {
    Vec2::splat(x).as_u16vec2().x
}

/// `x as usize` (saturating, NaN is 0, negative values are 0).
#[inline]
#[must_use]
pub fn f32_to_usize(x: f32) -> usize {
    Vec2::splat(x).as_usizevec2().x
}

/// `x as u32` (saturating, NaN is 0, negative values are 0).
#[inline]
#[must_use]
pub fn f64_to_u32(x: f64) -> u32 {
    DVec2::splat(x).as_uvec2().x
}

/// `x as i32` (saturating, NaN is 0).
#[inline]
#[must_use]
pub fn f64_to_i32(x: f64) -> i32 {
    DVec2::splat(x).as_ivec2().x
}

/// `x as usize` (saturating, NaN is 0, negative values are 0).
#[inline]
#[must_use]
pub fn f64_to_usize(x: f64) -> usize {
    DVec2::splat(x).as_usizevec2().x
}

/// `x as u64` (saturating, NaN is 0, negative values are 0).
#[inline]
#[must_use]
pub fn f64_to_u64(x: f64) -> u64 {
    DVec2::splat(x).as_u64vec2().x
}

/// `x as i64` (saturating, NaN is 0).
#[inline]
#[must_use]
pub fn f64_to_i64(x: f64) -> i64 {
    DVec2::splat(x).as_i64vec2().x
}

/// `x as f32` (rounds to nearest even, overflow gives infinity, NaN stays NaN).
#[inline]
#[must_use]
pub fn f64_to_f32(x: f64) -> f32 {
    DVec2::splat(x).as_vec2().x
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use super::*;

    /// The inputs of the `f32` helpers; the expected tables below follow this order.
    const F32_EDGES: [f32; 17] = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.0,
        -0.0,
        f32::from_bits(0x3f7f_ffff),
        1.0,
        255.5,
        256.0,
        65_535.9,
        2_147_483_520.0,
        2_147_483_648.0,
        4_294_967_296.0,
        -0.5,
        -1.5,
        f32::MIN_POSITIVE,
        1.0e30,
    ];

    /// The inputs of the `f64` helpers; the expected tables below follow this order.
    const F64_EDGES: [f64; 19] = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.0,
        -0.0,
        f64::from_bits(0x3fef_ffff_ffff_ffff),
        1.0,
        255.5,
        256.0,
        65_535.9,
        2_147_483_647.9,
        2_147_483_648.0,
        4_294_967_296.0,
        -0.5,
        -1.5,
        f64::MIN_POSITIVE,
        1.0e30,
        9_223_372_036_854_775_808.0,
        18_446_744_073_709_551_616.0,
    ];

    const F32_TO_U32: [u32; 17] = [
        0,
        u32::MAX,
        0,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        2_147_483_520,
        2_147_483_648,
        u32::MAX,
        0,
        0,
        0,
        u32::MAX,
    ];
    const F32_TO_I32: [i32; 17] = [
        0,
        i32::MAX,
        i32::MIN,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        2_147_483_520,
        i32::MAX,
        i32::MAX,
        0,
        -1,
        0,
        i32::MAX,
    ];
    const F32_TO_U8: [u8; 17] = [
        0,
        u8::MAX,
        0,
        0,
        0,
        0,
        1,
        255,
        u8::MAX,
        u8::MAX,
        u8::MAX,
        u8::MAX,
        u8::MAX,
        0,
        0,
        0,
        u8::MAX,
    ];
    const F32_TO_U16: [u16; 17] = [
        0,
        u16::MAX,
        0,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        u16::MAX,
        u16::MAX,
        u16::MAX,
        0,
        0,
        0,
        u16::MAX,
    ];
    /// `usize` expected values as `u64`; a narrower `usize` saturates, see [`usize_of`].
    const F32_TO_USIZE: [u64; 17] = [
        0,
        u64::MAX,
        0,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        2_147_483_520,
        2_147_483_648,
        4_294_967_296,
        0,
        0,
        0,
        u64::MAX,
    ];

    const F64_TO_U32: [u32; 19] = [
        0,
        u32::MAX,
        0,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        2_147_483_647,
        2_147_483_648,
        u32::MAX,
        0,
        0,
        0,
        u32::MAX,
        u32::MAX,
        u32::MAX,
    ];
    const F64_TO_I32: [i32; 19] = [
        0,
        i32::MAX,
        i32::MIN,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        2_147_483_647,
        i32::MAX,
        i32::MAX,
        0,
        -1,
        0,
        i32::MAX,
        i32::MAX,
        i32::MAX,
    ];
    const F64_TO_U64: [u64; 19] = [
        0,
        u64::MAX,
        0,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        2_147_483_647,
        2_147_483_648,
        4_294_967_296,
        0,
        0,
        0,
        u64::MAX,
        9_223_372_036_854_775_808,
        u64::MAX,
    ];

    const F64_TO_I64: [i64; 19] = [
        0,
        i64::MAX,
        i64::MIN,
        0,
        0,
        0,
        1,
        255,
        256,
        65_535,
        2_147_483_647,
        2_147_483_648,
        4_294_967_296,
        0,
        -1,
        0,
        i64::MAX,
        i64::MAX,
        i64::MAX,
    ];

    /// The expected `usize` for an expected `u64`: the same value, or `usize::MAX` where the
    /// target's `usize` is narrower (a saturating cast of a larger value).
    fn usize_of(value: u64) -> usize {
        usize::try_from(value).unwrap_or(usize::MAX)
    }

    fn assert_table<X: Copy + Debug, T: Copy + Debug + PartialEq>(
        name: &str,
        inputs: &[X],
        expected: &[T],
        cast: impl Fn(X) -> T,
    ) {
        assert_eq!(inputs.len(), expected.len(), "{name}: table length");
        for (&x, &want) in inputs.iter().zip(expected) {
            assert_eq!(cast(x), want, "{name}({x:?})");
        }
    }

    /// Every float-to-integer helper gives the saturating `as` result at the
    /// edges: NaN, infinities, signed zeros, the last value below 1, the byte, word and 32-bit
    /// bounds, negative fractions (truncated toward zero) and values far out of range.
    #[test]
    fn the_cast_helpers_match_the_as_cast_at_the_edges() {
        assert_table("f32_to_u32", &F32_EDGES, &F32_TO_U32, f32_to_u32);
        assert_table("f32_to_i32", &F32_EDGES, &F32_TO_I32, f32_to_i32);
        assert_table("f32_to_u8", &F32_EDGES, &F32_TO_U8, f32_to_u8);
        assert_table("f32_to_u16", &F32_EDGES, &F32_TO_U16, f32_to_u16);
        let usize_f32 = F32_TO_USIZE.map(usize_of);
        assert_table("f32_to_usize", &F32_EDGES, &usize_f32, f32_to_usize);
        assert_table("f64_to_u32", &F64_EDGES, &F64_TO_U32, f64_to_u32);
        assert_table("f64_to_i32", &F64_EDGES, &F64_TO_I32, f64_to_i32);
        assert_table("f64_to_u64", &F64_EDGES, &F64_TO_U64, f64_to_u64);
        assert_table("f64_to_i64", &F64_EDGES, &F64_TO_I64, f64_to_i64);
        let usize_f64 = F64_TO_U64.map(usize_of);
        assert_table("f64_to_usize", &F64_EDGES, &usize_f64, f64_to_usize);
    }

    /// `f64_to_f32` rounds to nearest even, overflows to infinity, underflows
    /// to zero and keeps NaN and the sign of zero, like `as f32`.
    #[test]
    fn the_f64_to_f32_helper_matches_the_as_cast_at_the_edges() {
        assert!(f64_to_f32(f64::NAN).is_nan());
        assert_eq!(f64_to_f32(f64::INFINITY), f32::INFINITY);
        assert_eq!(f64_to_f32(f64::NEG_INFINITY), f32::NEG_INFINITY);
        assert_eq!(f64_to_f32(0.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(f64_to_f32(-0.0).to_bits(), (-0.0_f32).to_bits());
        assert_eq!(f64_to_f32(1.0), 1.0);
        assert_eq!(f64_to_f32(1.0e39), f32::INFINITY);
        assert_eq!(f64_to_f32(-1.0e39), f32::NEG_INFINITY);
        assert_eq!(f64_to_f32(1.0e-50).to_bits(), 0.0_f32.to_bits());
        assert_eq!(f64_to_f32(f64::MIN_POSITIVE).to_bits(), 0.0_f32.to_bits());
        // 2^24 + 1 is the first integer an f32 cannot hold: ties go to the even neighbour.
        assert_eq!(f64_to_f32(16_777_217.0), 16_777_216.0);
        assert_eq!(f64_to_f32(16_777_219.0), 16_777_220.0);
        assert_eq!(f64_to_f32(f64::from(f32::MAX)), f32::MAX);
    }
}
