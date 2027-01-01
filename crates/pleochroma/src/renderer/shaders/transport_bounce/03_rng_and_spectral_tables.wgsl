
// `hash_u32` is defined in `transport_physics/01_prelude_polarization.wgsl`.
//
// The pixel-jitter and hero-wavelength draws and their rotation streams are bit-exact with
// `optics::raytracer`. `shaders/rng_equivalence.wgsl` tests them against the CPU. jx, jy and
// hero_rand use the prime bases 2, 3 and 5. One shared base gave higher variance on the noisiest
// pixels.

const PIXEL_JITTER_X_ROTATION_STREAM: u32 = 0xA511E9B3u;
const PIXEL_JITTER_Y_ROTATION_STREAM: u32 = 0x63D81B23u;
const HERO_WAVELENGTH_ROTATION_STREAM: u32 = 0x1B873593u;

fn low_discrepancy_base2(n: u32) -> f32 {
    return below_one(f32(reverseBits(n)) / 4294967296.0);
}

// Prime-base radical inverse, as `optics::raytracer::radical_inverse_base`. Base 2 uses the
// bit-reversal path above. `fma` matches the CPU's `mul_add`.
fn radical_inverse_base(n_in: u32, base: u32) -> f32 {
    var n = n_in;
    var val: f32 = 0.0;
    var inv_base: f32 = 1.0 / f32(base);
    loop {
        if (n == 0u) {
            break;
        }
        let digit = n % base;
        val = fma(f32(digit), inv_base, val);
        inv_base = inv_base / f32(base);
        n = n / base;
    }
    return below_one(val);
}

fn cranley_patterson_rotate(x: f32, offset: f32) -> f32 {
    let sum = x + offset;
    return sum - floor(sum);
}

// The CIE 1931 color matching table, `cie_1931_cmf` and `integrate_channels_to_xyz_family` are in
// `transport_physics/05_nee_env_sampling.wgsl`, shared with the transport-function kernels.
//
// The uniform furnace environment (env_mode 0) is grey but still wavelength-dependent, so its
// radiance comes from `rgb_to_spectral_radiance` (`transport_physics/05_nee_env_sampling.wgsl`)
// rather than a bare `l0`.

fn powi_u(base: f32, exp: u32) -> f32 {
    var result: f32 = 1.0;
    var b: f32 = base;
    var e: u32 = exp;
    loop {
        if (e == 0u) {
            break;
        }
        if ((e & 1u) == 1u) {
            result = result * b;
        }
        b = b * b;
        e = e >> 1u;
    }
    return result;
}

fn blackbody_spectrum(lambda_nm: f32, temp_k: f32) -> f32 {
    let t_k = max(temp_k, 1000.0);
    let h_c_k: f32 = 14388000.0;
    let exp_val = exp(min(h_c_k / (lambda_nm * t_k), 80.0));
    let exp_560 = exp(min(h_c_k / (560.0 * t_k), 80.0));
    let denom = max(exp_val - 1.0, 1e-6);
    let denom_560 = max(exp_560 - 1.0, 1e-6);
    let ratio = denom_560 / denom;
    return clamp(powi_u(560.0 / lambda_nm, 5u) * ratio, 0.01, 20.0);
}

// The D65 lookup needs correctly rounded division where a floating divide may use a
// rounded reciprocal. The divisor is odd_divisor * 2^binary_shift. The input is zero
// or positive normal and the quotient, when nonzero, is normal in this lookup.
fn d65_divide(value: f32, odd_divisor: u32, base_shift: u32, binary_shift: u32) -> f32 {
    if (value == 0.0) {
        return value;
    }
    let bits = bitcast<u32>(value);
    let implicit_bit = 0x00800000u;
    let significand = (bits & 0x007fffffu) | implicit_bit;
    // Shift just enough to normalize the quotient. Even /100 needs at most 29 numerator bits.
    let needs_bit = (significand << base_shift) < odd_divisor * implicit_bit;
    let shift = base_shift + select(0u, 1u, needs_bit);
    let numerator = significand << shift;
    let quotient = numerator / odd_divisor;
    let remainder = numerator - quotient * odd_divisor;
    // The odd divisor rules out a tie. Addition into the exponent handles a rounding carry.
    let rounded = quotient + select(0u, 1u, 2u * remainder > odd_divisor);
    let exponent = (bits >> 23u) - shift - binary_shift;
    return bitcast<f32>((exponent << 23u) + (rounded - implicit_bit));
}

fn d65_interpolate(frac: f32, v0: f32, v1: f32) -> f32 {
    let power = fma(frac, v1 - v0, v0);
    return d65_divide(power, 25u, 4u, 2u);
}

// CIE 15:2004 table T.3 in the same two segments as the Rust lookup. Each segment has
// its own coordinate origin, and the 560 nm normalization is applied after interpolation.
fn d65_relative_spectral_power(lambda_nm: f32) -> f32 {
    if (lambda_nm < 380.0) {
        let clamped = max(lambda_nm, 300.0);
        let position = d65_divide(clamped - 300.0, 5u, 2u, 1u);
        let index = min(u32(floor(position)), 7u);
        let frac = position - f32(index);
        return d65_interpolate(frac, cie_tables.d65_uv[index].x, cie_tables.d65_uv[index + 1u].x);
    }
    let clamped = clamp(lambda_nm, 380.0, 780.0);
    let position = d65_divide(clamped - 380.0, 5u, 2u, 1u);
    let index = min(u32(floor(position)), 39u);
    let frac = position - f32(index);
    return d65_interpolate(frac, cie_tables.d65[index].x, cie_tables.d65[index + 1u].x);
}

