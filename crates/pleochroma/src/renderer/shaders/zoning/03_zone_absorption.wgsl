// ---------------------------------------------------------------------------------
// Zoned absorption, unit 3 of 3: the zoned interior segment.
//
// WGSL twin of `optics::raytracer::zoned::segment_optical_depths` plus the exp attenuation
// of `absorption::apply_segment_absorption_solved`. It replaces the homogeneous
// `exp(-alpha * path)` of one interior segment by
//
//     exp(-sum_z alpha_z * len_z)        (alpha_z per channel, len_z in mm)
//
// `build.rs` makes `transport_bounce_step` call it (instead of the homogeneous absorption
// block) when `material.zones.header.zone_count > 0u && !material_scatters()`; see the anchor
// patches in `build.rs`.
//
// Frame / unit chain (identical to the CPU, see the header of `raytracer/zoned.rs`):
//   model units --x absorption_path_scale--> stone mm --zone frame inverse (inside
//   `zone_lengths`)--> zone frame. The kernel's lengths are used as FRACTIONS of the
//   segment: len_z = scaled * (raw_z / sum(raw)) with scaled = hit_t * absorption_path_scale,
//   so a segment inside one zone gets exactly `scaled`, bit for bit the unzoned product.
//
// Per-zone alphas follow `channel_absorption_alphas_solved` exactly: the assigned
// eigenmode on an anisotropic host, the eigenmode midpoint on an isotropic-by-symmetry one.
// Zone 0 (the base zone) uses the per-ray hoisted tables (`HOIST_ALPHA_*`), which `GpuGemMaterial::encode`
// filled from the zoning's base tensor; zones 1..=4 evaluate their own band sets
// lazily, per crossed zone, through `zone_band_sums`.
// ---------------------------------------------------------------------------------

// Per-zone path length in mm of the segment origin + dir * t, t in [0, hit_t] (model
// units): `ZonedCache::lengths_mm` with t0 = 0.
// Scratch tables of this unit (private, one writer per invocation, reset before use): the
// per-zone lengths in mm that `zone_lengths_mm` leaves, and the per-channel optical depth that
// `zoned_interior_absorption` accumulates.
var<private> ZONE_MM: array<f32, ZONE_SLOTS> = array<f32, ZONE_SLOTS>();
var<private> ZONE_ABSORB_DEPTH: array<f32, 8> = array<f32, 8>();

// The five lengths are left in `ZONE_MM`.
fn zone_lengths_mm(origin: vec3<f32>, dir: vec3<f32>, hit_t: f32, path_scale: f32) {
    // Explicit zeros: both early returns leave a partly written table.
    for (var i: u32 = 0u; i < ZONE_SLOTS; i = i + 1u) {
        ZONE_MM[i] = 0.0;
    }
    let scaled = hit_t * path_scale;
    if (!(scaled > 0.0)) {
        return;
    }
    let seg_a = origin * path_scale;
    let seg_b = (origin + dir * hit_t) * path_scale;
    zone_lengths(seg_a, seg_b);
    let total = zone_len_total();
    if (!(total > 0.0)) {
        // A degenerate kernel answer: charge the base zone rather than lose the path.
        ZONE_MM[0] = scaled;
        return;
    }
    for (var i: u32 = 0u; i < ZONE_SLOTS; i = i + 1u) {
        // WGSL division is only accurate to ~2.5 ULP, so `total / total` is not guaranteed
        // to be exactly 1.0 on every GPU. A zone holding the whole segment must get exactly
        // `scaled` (bit for bit the unzoned product), so that case skips the division.
        if (ZONE_LEN[i] >= total) {
            ZONE_MM[i] = scaled;
        } else {
            ZONE_MM[i] = scaled * (ZONE_LEN[i] / total);
        }
    }
}

// Every GPU zone tensor is expressed in the host's principal axes. At fixed wave normal and
// mode, only the principal index triple can make the projected field depend on the wavelength.
struct AbsorptionFrame {
    axes: mat3x3<f32>,
    wave: vec3<f32>,
    anisotropic: bool,
    biaxial: bool,
    extraordinary: bool,
}

struct AbsorptionGeometry {
    first: vec3<f32>,
    second: vec3<f32>,
}

struct AbsorptionGroup {
    channels: u32,
    indices: vec3<f32>,
    geometry: AbsorptionGeometry,
}

var<private> ABSORPTION_FRAME_INDICES: array<vec3<f32>, 8> = array<vec3<f32>, 8>();

fn absorption_frame(rc: RayConstants, wave: vec3<f32>, extraordinary: bool) -> AbsorptionFrame {
    if (rc.is_anisotropic && rc.is_biaxial) {
        return AbsorptionFrame(mat3x3<f32>(rc.biax_ax0, rc.biax_ax1, rc.biax_ax2), wave, true, true, extraordinary);
    }
    let c = normalize_or_zero(rc.c_axis);
    let a = stable_orthonormal_basis_t(c);
    return AbsorptionFrame(mat3x3<f32>(a, cross(c, a), c), wave, rc.is_anisotropic, false, extraordinary);
}

fn absorption_projection(axes: mat3x3<f32>, e: vec3<f32>) -> vec3<f32> {
    let a = axes[0];
    let b = axes[1];
    let c = axes[2];
    let l0 = a.x * e.x + a.y * e.y + a.z * e.z;
    let l1 = b.x * e.x + b.y * e.y + b.z * e.z;
    let l2 = c.x * e.x + c.y * e.y + c.z * e.z;
    return vec3<f32>(l0 * l0, l1 * l1, l2 * l2);
}

fn absorption_geometry(frame: AbsorptionFrame, indices: vec3<f32>, c_axis: vec3<f32>) -> AbsorptionGeometry {
    let axes = frame.axes;
    if (frame.biaxial) {
        let e = biaxial_assigned_mode_e_field(
            indices.x, indices.y, indices.z, axes[0], axes[1], axes[2], frame.wave, frame.extraordinary,
        );
        return AbsorptionGeometry(absorption_projection(axes, e), vec3<f32>(0.0));
    }
    if (frame.anisotropic) {
        let e = assigned_mode_e_field_uniaxial(frame.wave, c_axis, frame.extraordinary, indices.x, indices.z);
        return AbsorptionGeometry(absorption_projection(axes, e), vec3<f32>(0.0));
    }
    let first = ordinary_eigen_polarization(frame.wave, c_axis);
    let second = normalize_or_zero(cross(frame.wave, first));
    return AbsorptionGeometry(absorption_projection(axes, first), absorption_projection(axes, second));
}

fn absorption_uses_indices(frame: AbsorptionFrame) -> bool {
    return frame.anisotropic && (frame.biaxial || frame.extraordinary);
}

// Only the active slots are read, and only on this same segment. Crystal boundary transport
// carries one wave normal for the compatible channels, after testing their solved directions.
fn absorption_prepare_indices(frame: AbsorptionFrame, rc: RayConstants) {
    if (absorption_uses_indices(frame)) {
        for (var k = 0u; k < NUM_CHANNELS; k++) {
            ABSORPTION_FRAME_INDICES[k] = crystal_indices(k, rc);
        }
    }
}

fn absorption_recompute_geometry() -> bool {
    return false; // ABSORPTION_RECOMPUTE_GEOMETRY
}

fn absorption_next_group(frame: AbsorptionFrame, c_axis: vec3<f32>, remaining: u32) -> AbsorptionGroup {
    let first = firstTrailingBit(remaining);
    var channels = 1u << first;
    var indices = vec3<f32>(0.0);
    var geometry = AbsorptionGeometry();
    if (absorption_uses_indices(frame)) {
        indices = ABSORPTION_FRAME_INDICES[first];
        if (!absorption_recompute_geometry()) {
            for (var other = remaining & ~channels; other != 0u; other &= other - 1u) {
                let k = firstTrailingBit(other);
                if (all(bitcast<vec3<u32>>(indices) == bitcast<vec3<u32>>(ABSORPTION_FRAME_INDICES[k]))) {
                    channels |= 1u << k;
                }
            }
        }
    } else if (!absorption_recompute_geometry()) {
        channels = remaining;
    }
    if (!absorption_recompute_geometry()) {
        geometry = absorption_geometry(frame, indices, c_axis);
    }
    return AbsorptionGroup(channels, indices, geometry);
}

// Preserve the axis terms and the midpoint separately so geometry reuse cannot reassociate
// the two ordinary terms or the two eigenmode forms.
fn absorption_form(coefficients: vec3<f32>, projection: vec3<f32>) -> f32 {
    return coefficients.x * projection.x + coefficients.y * projection.y + coefficients.z * projection.z;
}

fn absorption_group_alpha(
    frame: AbsorptionFrame, group: AbsorptionGroup, c_axis: vec3<f32>, a_o_e_beta: vec3<f32>,
) -> f32 {
    var geometry = group.geometry;
    if (absorption_recompute_geometry()) {
        geometry = absorption_geometry(frame, group.indices, c_axis);
    }
    let coefficients = vec3<f32>(a_o_e_beta.x, select(a_o_e_beta.x, a_o_e_beta.z, frame.biaxial), a_o_e_beta.y);
    let first = absorption_form(coefficients, geometry.first);
    if (frame.anisotropic) {
        return first;
    }
    return 0.5 * (first + absorption_form(coefficients, geometry.second));
}

fn base_absorption_coefficients(k: u32) -> vec3<f32> {
    return vec3<f32>(HOIST_ALPHA_O[k], HOIST_ALPHA_E[k], HOIST_ALPHA_BETA[k]);
}

// The band sums (ordinary, extraordinary, beta) of shaped zone `zi` at `lambda`; beta is the
// ordinary sum when the zone has no beta band set. The one place the zone band loop lives:
// `zoned_interior_absorption` and the megakernel's `zoned_scatter_zone_alphas` both call it.
fn zone_band_sums(zi: u32, has_beta: bool, lambda: f32) -> vec3<f32> {
    var a_o: f32 = 0.0;
    for (var i: u32 = 0u; i < min(material.zones.absorption[zi].o_ray_band_count, 8u); i = i + 1u) {
        a_o = a_o + absorption_band_term(material.zones.absorption[zi].o_ray_bands[i], lambda);
    }
    var a_e: f32 = 0.0;
    for (var i: u32 = 0u; i < min(material.zones.absorption[zi].e_ray_band_count, 8u); i = i + 1u) {
        a_e = a_e + absorption_band_term(material.zones.absorption[zi].e_ray_bands[i], lambda);
    }
    var a_beta: f32 = a_o;
    if (has_beta) {
        a_beta = 0.0;
        for (var i: u32 = 0u; i < min(material.zones.absorption[zi].beta_ray_band_count, 8u); i = i + 1u) {
            a_beta = a_beta + absorption_band_term(material.zones.absorption[zi].beta_ray_bands[i], lambda);
        }
    }
    return vec3<f32>(a_o, a_e, a_beta);
}

// Applies the zoned absorption of one interior segment to `RAY_STOKES`.
fn zoned_interior_absorption(
    hit_t: f32, seg_origin: vec3<f32>, seg_dir: vec3<f32>, k_hat: vec3<f32>,
    rc: RayConstants, is_extraordinary: bool,
) {
    zone_lengths_mm(seg_origin, seg_dir, hit_t, material.absorption_path_scale);
    for (var k = 0u; k < 8u; k++) {
        ZONE_ABSORB_DEPTH[k] = 0.0;
    }
    if (!(hit_t * material.absorption_path_scale > 0.0)) {
        return;
    }
    let count = min(material.zones.header.zone_count, ZONE_MAX);
    let frame = absorption_frame(rc, k_hat, is_extraordinary);
    absorption_prepare_indices(frame, rc);
    for (var remaining = (1u << NUM_CHANNELS) - 1u; remaining != 0u;) {
        let group = absorption_next_group(frame, rc.c_axis, remaining);
        remaining &= ~group.channels;
        for (var channels = group.channels; channels != 0u; channels &= channels - 1u) {
            let k = firstTrailingBit(channels);
            var depth = 0.0;
            if (ZONE_MM[0] > 0.0) {
                let alpha = absorption_group_alpha(frame, group, rc.c_axis, base_absorption_coefficients(k));
                depth = fma(alpha, ZONE_MM[0], depth);
            }
            // FMA in increasing slot order, as in the CPU optical depth.
            for (var zi = 0u; zi < count; zi++) {
                let len_z = ZONE_MM[zi + 1u];
                if (len_z > 0.0) {
                    let has_beta = frame.biaxial && material.zones.absorption[zi].has_beta_ray != 0u;
                    let coefficients = zone_band_sums(zi, has_beta, RAY_LAMBDAS[k]);
                    let alpha = absorption_group_alpha(frame, group, rc.c_axis, coefficients);
                    depth = fma(alpha, len_z, depth);
                }
            }
            ZONE_ABSORB_DEPTH[k] = depth;
            RAY_STOKES[k] = RAY_STOKES[k] * exp_poly(-depth);
        }
    }
}
