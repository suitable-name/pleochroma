// Extend phase: MIS carry, intersect_ray, miss branch including environment sampling.
fn bounce_extend(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    normalise_path_densities();
    // The packed carry is negative for a scatter transmission chain and positive for
    // a ground sample. At an escape the two use the same positive-density calculation.
    let phase_pdf_this_check = abs((*s).pending_light_mis);
    let phase_dir_this_check = (*s).pending_light_mis_dir;
    (*h).phase_pdf_this_check = (*s).pending_light_mis;
    (*h).phase_dir_this_check = phase_dir_this_check;
    (*s).pending_light_mis = 0.0;

    // Edge rounding only: a ray that a bent normal sent through its facet meets it again.
    (*s).origin = restart_before_crossed_facet((*s).origin, (*s).dir, (*s).inside_gem, material.edge_rounding_radius);
    var hit = intersect_ray((*s).origin, (*s).dir);
    // A ray inside a stone without tools that the intersection loses (its exit facet lies within
    // the restart offset) leaves through the nearest facet it faces, as `run_bounce` does.
    if (!hit.hit && (*s).inside_gem) {
        if (params.num_tools == 0u) {
            hit = interior_exit_hit((*s).origin, (*s).dir);
        } else {
            // A stone with tools resolves the exit from its own boundaries; a ray that is not in
            // the material (a stale flag) is outside and takes the environment lookup.
            hit = interior_exit_hit_tools((*s).origin, (*s).dir);
            if (!hit.hit) {
                (*s).inside_gem = false;
            }
        }
    }
    // Concave stones only (`side` is `HIT_SIDE_NONE` for planar stones, which skip this).
    // The ray is in the material exactly when the hit is an exit. The arms' toggle can
    // disagree when the `1e-4` restart steps over a second surface within `1e-4` of the one
    // just crossed (a tool rim on a facet, or the crease of two tools). The carve skipped that
    // boundary as the ray's own origin, so the intersection's state is the one to follow.
    // Matches `run_bounce`'s `self.inside_gem = !entering`. It runs before the scatter and
    // surface phases read `inside_gem`; `ew_extend` stores the flag with the ray.
    if (hit.hit && hit.side != HIT_SIDE_NONE) {
        if ((*s).inside_gem && hit.side == HIT_SIDE_EXIT && (*s).have_prev_plane_normal) {
            // The geometric restart does not remove material from the free flight.
            (*s).origin -= RAY_EPS * (*s).dir;
            hit.t += RAY_EPS;
        }
        (*s).inside_gem = hit.side == HIT_SIDE_EXIT;
    }
    (*h).hit = hit;
    if (!hit.hit) {
        // A ray still inside the stone that finds no exit facet has no environment direction:
        // the path ends with no radiance and no escape (`handle_miss`).
        if ((*s).inside_gem) {
            return PHASE_TERMINATE;
        }
        // A primary miss (bounce 0) and an escape at any later bounce take the same
        // environment lookup below, so the backdrop tray (`params.backdrop`, read by the
        // studio arms) looks identical around the stone and through its windows.
        var mis_weight: f32 = 1.0;
        if (phase_pdf_this_check > 0.0 && nee_light_available()) {
            let light_pdf = nee_light_pdf(phase_dir_this_check, rc.studio_key_dir);
            mis_weight = balance_heuristic(phase_pdf_this_check, light_pdf);
        }
        // The light technique's weight applies to the light-sampled radiance of the escape
        // direction only (the sun disc's share, or the whole HDR lookup).
        mis_weight = nee_effective_light_mis(mis_weight, (*s).dir, rc.studio_key_dir, observer);
        // The escape direction is the same for every channel: its geometry is built once, each
        // channel adds its own wavelength.
        sample_environment_geometry((*s).dir, rc.studio_key_dir, rc.studio_fill_dir, rc.studio_sin_lp, observer);
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            let env = sample_environment_radiance(RAY_LAMBDAS[k]);
            // `max(RAY_STOKES[k].x, 0.0)` clamps `I` to >= 0 before the environment
            // lookup, matching `accumulate_miss_radiance`'s `StokesVector::intensity`
            // on the CPU side -- negative `I` is unphysical on either side.
            RAY_RADIANCE[k] = fma(max(RAY_STOKES[k].x, 0.0) * mis_weight, env, RAY_RADIANCE[k]);
        }
        // Only this site sets it. Staged exit splits commit only when the hero path reaches
        // this lookup.
        (*s).path_escaped = true;
        return PHASE_TERMINATE;
    }
    return PHASE_NEXT;
}

// Scatter phase, in four pieces shared by the megakernel and the event wavefront, so both run
// the same physics. The event wavefront splits it across two kernels when HG NEE needs the HDR
// buffers (`ew_scatter`, then `ew_nee_hg`). The order is: alphas, sample (Beer-Lambert and the
// scatter decision), HG NEE, commit (new direction and RR).

// One interior scattering decision: whether the free flight ended in a scatter, where, and the
// phase-sampled outgoing direction.
struct BounceScatterEvent {
    scattered: u32,
    scatter_point: vec3<f32>,
    new_dir: vec3<f32>,
    // 1 for a Bragg reflection (opal, labradorite): no scattering-point NEE, no phase MIS
    // carry and no phase ratio, as `maybe_scatter_oriented_bragg`'s `bragg` flag on the CPU.
    // The event wavefront never parks a Bragg event, so `ew_nee_hg` rebuilds it with 0.
    bragg: u32,
}

// True when the stone has oriented inclusions or a domain structure (the encoded block has a
// family or the structure flag): the scatter phase then runs the oriented estimator
// (`maybe_scatter_oriented`) in place of the plain haze's. Constant false in a pipeline built
// with `ORIENTED_INCLUSIONS = false` (a stone without either).
fn material_oriented_active() -> bool {
    return ORIENTED_INCLUSIONS && (material.inclusions.header.x > 0u || material.inclusions.header.y != 0u);
}

// `GemMaterial::scatters()`: the haze is on, or oriented inclusions are. The single gate every
// scattering-aware site reads (instead of `scattering_sigma_s > 0.0` alone).
fn material_scatters() -> bool {
    return material.scattering_sigma_s > 0.0 || material_oriented_active();
}

// The stone's medium for the oriented estimator: the families of the inclusion block, the haze
// that scatters alongside them and the absorption path scale.
fn oriented_medium() -> OrientedMedium {
    return OrientedMedium(
        material.inclusions.header.x,
        material.inclusions.haze.x,
        material.inclusions.haze.y,
        material.absorption_path_scale,
        material.inclusions.fam_dir[0], material.inclusions.fam_dir[1],
        material.inclusions.fam_dir[2], material.inclusions.fam_dir[3],
        material.inclusions.fam_params[0], material.inclusions.fam_params[1],
        material.inclusions.fam_params[2], material.inclusions.fam_params[3],
    );
}

// Scattering-point next-event estimation is off for oriented inclusions in a zoned host (the
// shadow ray's transmittance would need the zone lengths of its own path), as on the CPU.
fn scatter_nee_zone_free() -> bool {
    return !(material_oriented_active() && material.zones.header.zone_count > 0u);
}

// `scatter_nee_zone_free`, and the inclusion set has no domain structure: scattering-point NEE is
// off for every scatter of a stone with a structure (`try_scatter_step_oriented`: the CPU's
// `zoned_alphas.is_some() || set.structure().is_some()`).
fn scatter_nee_structure_free() -> bool {
    return scatter_nee_zone_free() && !(material_oriented_active() && material.inclusions.header.y != 0u);
}

// True when the ray is inside a scattering medium and so takes the scatter phase at all.
fn bounce_scatter_applies(s: ptr<function, BounceRay>) -> bool {
    return (*s).inside_gem && material_scatters();
}

// Evaluate homogeneous absorption on the given segment wave normal and mode. Never share
// these values with the shadow segment, whose direction can differ from the traced segment.
fn segment_alpha_values(k_hat: vec3<f32>, is_extraordinary: bool, rc: RayConstants) -> mat2x4<f32> {
    let frame = absorption_frame(rc, k_hat, is_extraordinary);
    absorption_prepare_indices(frame, rc);
    var values = mat2x4<f32>();
    for (var remaining = (1u << NUM_CHANNELS) - 1u; remaining != 0u;) {
        let group = absorption_next_group(frame, rc.c_axis, remaining);
        remaining &= ~group.channels;
        for (var channels = group.channels; channels != 0u; channels &= channels - 1u) {
            let k = firstTrailingBit(channels);
            values[k >> 2u][k & 3u] = absorption_group_alpha(frame, group, rc.c_axis, base_absorption_coefficients(k));
        }
    }
    return values;
}

// The one writer of SEG_ALPHAS resets all eight slots, including inactive channels.
fn segment_alphas(k_hat: vec3<f32>, is_extraordinary: bool, rc: RayConstants) {
    let values = segment_alpha_values(k_hat, is_extraordinary, rc);
    for (var k = 0u; k < 8u; k++) {
        SEG_ALPHAS[k] = values[k >> 2u][k & 3u];
    }
}

// Zoned oriented flight already fills its own base and shaped absorption coefficients.
fn prepare_scatter_alphas(s: ptr<function, BounceRay>, rc: RayConstants) {
    if (!(material_oriented_active() && zoned_oriented_stone())) {
        segment_alphas((*s).k, (*s).is_extraordinary, rc);
    }
}

// Beer-Lambert survival and the scatter decision. Updates `RAY_STOKES` and `RAY_PATH_PDF`; leaves origin,
// dir and k untouched (the commit piece moves them). Reads `SEG_ALPHAS`.
fn bounce_scatter_sample(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
) -> BounceScatterEvent {
    if (material_oriented_active()) {
        return bounce_scatter_sample_oriented(s, h, rc, m, bounce, seed0);
    }
    // The shared physics callee updates `RAY_STOKES` and `RAY_PATH_PDF` in place.
    let sc = maybe_scatter_or_extinguish(
        material.scattering_sigma_s, material.scattering_g, (*s).dir, (*h).hit.t,
        material.absorption_path_scale, seed0, bounce,
    );
    return BounceScatterEvent(sc.scattered, (*s).origin + sc.t_free * (*s).dir, sc.new_dir, 0u);
}

// Bragg domain tracker, for a stone with a domain structure (opal, labradorite;
// `material.inclusions.header.y != 0u`). Twin of `maybe_scatter_oriented_bragg`, which decides
// the whole segment: a reflection, or the homogeneous event with null-collision ratios applied.
// `handled != 0u` means it decided, and the plain oriented estimator is skipped.
struct BraggTrackResult {
    handled: u32,
    scattered: u32,
    t_free: f32,
    new_dir: vec3<f32>,
    bragg: u32,
}

fn bragg_track(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
) -> BraggTrackResult {
    // The structure rows of the inclusion block; the seed travels in `header.z`.
    let st = bragg_structure(
        material.inclusions.header.z,
        material.inclusions.structure[0], material.inclusions.structure[1],
        material.inclusions.structure[2],
        material.inclusions.header.w,
        material.inclusions.lattice[0], material.inclusions.lattice[1],
        material.inclusions.lattice[2],
    );
    let r = maybe_scatter_oriented_bragg(
        m, st, (*s).origin, (*s).dir, (*h).hit.t,
        seed0, bounce,
    );
    return BraggTrackResult(1u, r.scattered, r.t_free, r.new_dir, r.bragg);
}

// Slots of `ZONE_SCATTER_ALPHA`: `ZONE_SLOTS` zones (base zone + shaped zones) x 8 channels.
const ZONE_SCATTER_SLOTS: u32 = ZONE_SLOTS * 8u;

// The segment's per-zone, per-channel absorption coefficients, slot `zone * 8 + channel` (zone 0
// is the base zone). Private table written at run-time indices: `zoned_scatter_zone_alphas` is
// the one writer and resets it before the first read; nothing passes it to a function.
var<private> ZONE_SCATTER_ALPHA: array<f32, ZONE_SCATTER_SLOTS> = array<f32, ZONE_SCATTER_SLOTS>();

// The zoned scatter's scratch tables, all private and read where they are written; nothing passes
// them to a function.
// Scattering coefficients per absorption-length unit, slot = channel. `zoned_scatter_sigma_s` is
// the sole writer and resets all eight slots.
var<private> ZONE_SCATTER_SIGMA_S: array<f32, 8> = array<f32, 8>();
// The whole segment, the free-flight event and a possible Bragg reflection.
const ZONE_DEPTH_ROW_FULL: u32 = 0u;
const ZONE_DEPTH_ROW_FREE: u32 = 1u;
const ZONE_DEPTH_ROW_REFLECT: u32 = 2u;
var<private> ZONE_SCATTER_DEPTH: array<f32, 24> = array<f32, 24>();
var<private> ZONE_SCATTER_SIGMA_T_LOCAL: array<f32, 8> = array<f32, 8>();


// The scattering coefficients of the segment's direction per absorption-length unit, like the
// zone alphas, into `ZONE_SCATTER_SIGMA_S`.
fn zoned_scatter_sigma_s(s: ptr<function, BounceRay>, m: OrientedMedium) {
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        ZONE_SCATTER_SIGMA_S[k] = 0.0;
    }
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        ZONE_SCATTER_SIGMA_S[k] = ori_sigma_s(m, (*s).dir, RAY_LAMBDAS[k]) / m.path_scale;
    }
}

// The zoned host's per-zone, per-channel absorption coefficients of this segment, slot
// zone * 8 + channel. The free-flight profile integrates these coefficients along the segment.
fn zoned_scatter_zone_alphas(s: ptr<function, BounceRay>, rc: RayConstants) {
    for (var i: u32 = 0u; i < ZONE_SCATTER_SLOTS; i = i + 1u) {
        ZONE_SCATTER_ALPHA[i] = 0.0;
    }
    let count = min(material.zones.header.zone_count, ZONE_MAX);
    let frame = absorption_frame(rc, (*s).k, (*s).is_extraordinary);
    absorption_prepare_indices(frame, rc);
    for (var remaining = (1u << NUM_CHANNELS) - 1u; remaining != 0u;) {
        let group = absorption_next_group(frame, rc.c_axis, remaining);
        remaining &= ~group.channels;
        for (var channels = group.channels; channels != 0u; channels &= channels - 1u) {
            let k = firstTrailingBit(channels);
            ZONE_SCATTER_ALPHA[k] = absorption_group_alpha(frame, group, rc.c_axis, base_absorption_coefficients(k));
            for (var zi = 0u; zi < count; zi++) {
                let has_beta = frame.biaxial && material.zones.absorption[zi].has_beta_ray != 0u;
                let coefficients = zone_band_sums(zi, has_beta, RAY_LAMBDAS[k]);
                ZONE_SCATTER_ALPHA[(zi + 1u) * 8u + k] = absorption_group_alpha(frame, group, rc.c_axis, coefficients);
            }
        }
    }
}

struct ZoneFlightMass {
    base: f32,
    shapes: vec4<f32>,
}

struct ZoneFlightProfile {
    p0: vec3<f32>,
    dv: vec3<f32>,
    count: u32,
    cuts: u32,
    length_mm: f32,
    inv_width: f32,
}

var<private> ZONE_FLIGHT_PREFIX: array<ZoneFlightMass, ZONE_BP_CAP> = array<ZoneFlightMass, ZONE_BP_CAP>();
var<private> ZONE_FLIGHT_PENDING: array<vec3<f32>, 21> = array<vec3<f32>, 21>();

fn zoned_mass_add(x: ZoneFlightMass, y: ZoneFlightMass) -> ZoneFlightMass {
    return ZoneFlightMass(x.base + y.base, x.shapes + y.shapes);
}

fn zoned_point_weights(p: ZoneFlightProfile, t: f32) -> ZoneFlightMass {
    var w = ZoneFlightMass(1.0, vec4<f32>(0.0));
    for (var j: u32 = p.count; j > 0u; j = j - 1u) {
        let i = j - 1u;
        let depth = zone_depth(material.zones.shapes[i], i, p.p0, p.dv, t);
        let s = zone_smoothstep_weight(depth, p.inv_width);
        w.shapes[i] = w.base * s;
        w.base = w.base * (1.0 - s);
    }
    return w;
}

fn zoned_simpson(p: ZoneFlightProfile, a: f32, b: f32) -> ZoneFlightMass {
    let l = zoned_point_weights(p, a);
    let r = zoned_point_weights(p, b);
    let m = zoned_point_weights(p, a + 0.5 * (b - a));
    let h = (b - a) / 6.0;
    return ZoneFlightMass(h * (l.base + 4.0 * m.base + r.base),
        h * (l.shapes + 4.0 * m.shapes + r.shapes));
}

fn zoned_sharp_mass(width: f32, owner: u32) -> ZoneFlightMass {
    var mass = ZoneFlightMass(0.0, vec4<f32>(0.0));
    if (owner == 0u) {
        mass.base = width;
    } else {
        mass.shapes[owner - 1u] = width;
    }
    return mass;
}

fn zoned_panel_mass(p: ZoneFlightProfile, a: f32, b: f32, owner: u32) -> ZoneFlightMass {
    var total = ZoneFlightMass(0.0, vec4<f32>(0.0));
    if (b <= a) {
        return total;
    }
    if (p.inv_width == 0.0) {
        return zoned_sharp_mass(b - a, owner);
    }
    // Depth-first subdivision: one pending right sibling per level. Monitor
    // both the base and shaped mass errors. At the maximum subdivision depth
    // a remaining interval is at most 2^-20 of the parent panel.
    var size = 1u;
    ZONE_FLIGHT_PENDING[0] = vec3<f32>(a, b, 0.0);
    loop {
        if (size == 0u) {
            break;
        }
        size = size - 1u;
        let pair = ZONE_FLIGHT_PENDING[size];
        let mid = pair.x + 0.5 * (pair.y - pair.x);
        let full = zoned_simpson(p, pair.x, pair.y);
        let fine = zoned_mass_add(zoned_simpson(p, pair.x, mid), zoned_simpson(p, mid, pair.y));
        let absolute = 2e-10 * (pair.y - pair.x);
        let base_ok = abs(full.base - fine.base) <= 2e-6 * fine.base + absolute;
        let shapes_ok = all(abs(full.shapes - fine.shapes) <= 2e-6 * fine.shapes + vec4<f32>(absolute));
        if (pair.z >= 20.0 || mid <= pair.x || mid >= pair.y || (base_ok && shapes_ok)) {
            total = zoned_mass_add(total, fine);
        } else {
            ZONE_FLIGHT_PENDING[size] = vec3<f32>(mid, pair.y, pair.z + 1.0);
            ZONE_FLIGHT_PENDING[size + 1u] = vec3<f32>(pair.x, mid, pair.z + 1.0);
            size = size + 2u;
        }
    }
    return total;
}

fn zoned_panel_owner(p: ZoneFlightProfile, lo: f32, hi: f32) -> u32 {
    if (p.inv_width == 0.0) {
        return zone_sharp_owner(p.count, lo, hi);
    }
    return 0u;
}

fn zoned_scatter_profile(origin: vec3<f32>, dir: vec3<f32>, hit_t: f32, path_scale: f32) -> ZoneFlightProfile {
    let mm = hit_t * path_scale;
    let a = zone_to_local(origin * path_scale);
    let b = zone_to_local(origin * path_scale + dir * mm);
    var p = ZoneFlightProfile(a, b - a, min(material.zones.header.zone_count, ZONE_MAX), 0u, mm, 0.0);
    if (material.zones.header.softness > 0.0) {
        p.inv_width = 1.0 / clamp(material.zones.header.softness, ZONE_MIN_SOFTNESS, ZONE_MAX_SOFTNESS);
        p.cuts = zone_prepare_soft(p.p0, p.dv, p.count);
    } else {
        p.cuts = zone_prepare_sharp(p.p0, p.dv, p.count);
    }
    ZONE_FLIGHT_PREFIX[0] = ZoneFlightMass(0.0, vec4<f32>(0.0));
    for (var i = 1u; i < p.cuts; i = i + 1u) {
        let lo = ZONE_BP[i - 1u];
        let hi = ZONE_BP[i];
        let mass = zoned_panel_mass(p, lo, hi, zoned_panel_owner(p, lo, hi));
        ZONE_FLIGHT_PREFIX[i] = zoned_mass_add(ZONE_FLIGHT_PREFIX[i - 1u], mass);
    }
    return p;
}

fn zoned_weighted_rate(mass: ZoneFlightMass, k: u32) -> f32 {
    var total = mass.base * (ZONE_SCATTER_ALPHA[k] + ZONE_SCATTER_SIGMA_S[k]);
    for (var j = 1u; j < ZONE_SLOTS; j = j + 1u) {
        total = fma(mass.shapes[j - 1u], ZONE_SCATTER_ALPHA[j * 8u + k] + ZONE_SCATTER_SIGMA_S[k], total);
    }
    return total;
}

fn zoned_scatter_depths(mass: ZoneFlightMass, length_mm: f32, depth_row: u32) {
    for (var k = 0u; k < NUM_CHANNELS; k = k + 1u) {
        ZONE_SCATTER_DEPTH[depth_row * 8u + k] = zoned_weighted_rate(mass, k) * length_mm;
    }
}

fn zoned_scatter_depth_to(p: ZoneFlightProfile, fraction: f32, row: u32) {
    for (var i = 1u; i < p.cuts; i = i + 1u) {
        let hi = ZONE_BP[i];
        if (fraction < hi) {
            let lo = ZONE_BP[i - 1u];
            let mass = zoned_panel_mass(p, lo, fraction, zoned_panel_owner(p, lo, hi));
            zoned_scatter_depths(zoned_mass_add(ZONE_FLIGHT_PREFIX[i - 1u], mass), p.length_mm, row);
            return;
        }
    }
    zoned_scatter_depths(ZONE_FLIGHT_PREFIX[p.cuts - 1u], p.length_mm, row);
}

fn zoned_soft_inverse(p: ZoneFlightProfile, a: f32, b: f32, remaining: f32) -> f32 {
    var lo = a;
    var hi = b;
    for (var it = 0u; it < 32u; it = it + 1u) {
        let mid = lo + 0.5 * (hi - lo);
        if (mid <= lo || mid >= hi) {
            break;
        }
        let mass = zoned_panel_mass(p, a, mid, 0u);
        if (zoned_weighted_rate(mass, 0u) * p.length_mm <= remaining) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return lo + 0.5 * (hi - lo);
}

// Right-hand ownership skips zero-depth plateaus. The resolved panel supplies
// the local derivative even when the model-space hit rounds onto its endpoint.
fn zoned_hero_free_flight(p: ZoneFlightProfile, hit_t: f32, target_depth: f32) -> f32 {
    for (var i = 1u; i < p.cuts; i = i + 1u) {
        let depth = zoned_weighted_rate(ZONE_FLIGHT_PREFIX[i], 0u) * p.length_mm;
        if (target_depth >= depth) {
            continue;
        }
        let prefix = ZONE_FLIGHT_PREFIX[i - 1u];
        let remaining = max(target_depth - zoned_weighted_rate(prefix, 0u) * p.length_mm, 0.0);
        let lo = ZONE_BP[i - 1u];
        let hi = ZONE_BP[i];
        let owner = zoned_panel_owner(p, lo, hi);
        var t = lo;
        var partial = ZoneFlightMass(0.0, vec4<f32>(0.0));
        if (p.inv_width > 0.0) {
            t = zoned_soft_inverse(p, lo, hi, remaining);
            partial = zoned_panel_mass(p, lo, t, owner);
            let weights = zoned_point_weights(p, t);
            for (var k = 0u; k < NUM_CHANNELS; k = k + 1u) {
                ZONE_SCATTER_SIGMA_T_LOCAL[k] = zoned_weighted_rate(weights, k);
            }
        } else {
            let slope = (ZONE_SCATTER_ALPHA[owner * 8u] + ZONE_SCATTER_SIGMA_S[0]) * p.length_mm;
            let offset = clamp(remaining / slope, 0.0, hi - lo);
            partial = zoned_sharp_mass(offset, owner);
            t = lo + offset;
            for (var k = 0u; k < NUM_CHANNELS; k = k + 1u) {
                ZONE_SCATTER_SIGMA_T_LOCAL[k] = ZONE_SCATTER_ALPHA[owner * 8u + k] + ZONE_SCATTER_SIGMA_S[k];
            }
        }
        for (var k = 0u; k < NUM_CHANNELS; k = k + 1u) {
            let prior = zoned_weighted_rate(prefix, k) * p.length_mm;
            ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FREE * 8u + k] = fma(zoned_weighted_rate(partial, k), p.length_mm, prior);
        }
        return clamp(t, lo, hi) * hit_t;
    }
    return hit_t;
}

// oriented_zoned::maybe_scatter_oriented_zoned: the oriented estimator for a zoned host. The
// hero's piecewise-linear optical depth is inverted by a 48-step bisection; the decisions,
// weights and result are those of `maybe_scatter_oriented` (the phase ratio is applied by the
// commit piece). `RAY_LAMBDAS` holds the ray's wavelengths, channel 0 the hero.
fn bounce_scatter_sample_zoned(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
) -> OrientedScatterResult {
    let origin = (*s).origin;
    let dir = (*s).dir;
    let hit_t = (*h).hit.t;
    let path_scale = m.path_scale;
    zoned_scatter_sigma_s(s, m);
    zoned_scatter_zone_alphas(s, rc);

    let dist_rand = ori_stream_draw(seed0, bounce, DISTANCE_SAMPLE_STREAM);
    let depth_target = -log(1.0 - dist_rand);

    let profile = zoned_scatter_profile(origin, dir, hit_t, path_scale);
    zoned_scatter_depths(ZONE_FLIGHT_PREFIX[profile.cuts - 1u], profile.length_mm, ZONE_DEPTH_ROW_FULL);
    let t_hero = zoned_hero_free_flight(profile, hit_t, depth_target);
    return bounce_scatter_sample_zoned_from(s, m, bounce, seed0, depth_target, t_hero);
}

// The part of `bounce_scatter_sample_zoned` after these are known: the segment's zone alphas
// (`ZONE_SCATTER_ALPHA`), the absorption-unit scattering coefficients (`ZONE_SCATTER_SIGMA_S`),
// the full optical depth (row `ZONE_DEPTH_ROW_FULL`), the depth target and the hero's free flight
// `t_hero` (`hit_t` when the hero survives). `bounce_scatter_sample_zoned_bragg` has them from
// its own tracking bound and passes them on. Updates `RAY_STOKES` and `RAY_PATH_PDF` in place.
fn bounce_scatter_sample_zoned_from(
    s: ptr<function, BounceRay>,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
    depth_target: f32,
    t_hero: f32,
) -> OrientedScatterResult {
    let dir = (*s).dir;
    var result = OrientedScatterResult(0u, 0.0, vec3<f32>(0.0, 0.0, 0.0));

    if (depth_target < ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FULL * 8u]) {
        let t_free = t_hero;
        let hero_rate = ZONE_SCATTER_SIGMA_T_LOCAL[0];
        let hero_depth = ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FREE * 8u];
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            let tr_k = exp_poly(-ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FREE * 8u + k]);
            let sigma = ZONE_SCATTER_SIGMA_S[k];
            var weight = 0.0;
            if (sigma > 0.0 && hero_rate > 0.0) {
                let depth = ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FREE * 8u + k];
                weight = exp(log(sigma) - log(hero_rate) + hero_depth - depth);
            }
            let intensity = max(RAY_STOKES[k].x, 0.0) * weight;
            RAY_STOKES[k] = vec4<f32>(intensity, 0.0, 0.0, 0.0);
            RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * (ZONE_SCATTER_SIGMA_T_LOCAL[k] * tr_k);
        }
        let u_c = ori_stream_draw(seed0, bounce, ORIENTED_COMPONENT_STREAM);
        let u1 = ori_stream_draw(seed0, bounce, PHASE_DIR_U_STREAM);
        let u2 = ori_stream_draw(seed0, bounce, PHASE_DIR_V_STREAM);
        result.scattered = 1u;
        result.t_free = t_free;
        result.new_dir = ori_sample_direction(m, dir, RAY_LAMBDAS[0], u_c, u1, u2);
        return result;
    }

    let hero_depth = ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FULL * 8u];
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        let depth = ZONE_SCATTER_DEPTH[ZONE_DEPTH_ROW_FULL * 8u + k];
        RAY_STOKES[k] = RAY_STOKES[k] * exp(hero_depth - depth);
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * exp(-depth);
    }
    return result;
}

// oriented_zoned::maybe_scatter_oriented_zoned_bragg: the zoned estimator for a zoned host that
// also holds a Bragg domain structure. The zones change only the absorption, so the Bragg
// composition of `maybe_scatter_oriented_bragg` holds with the zoned optical depth in place of
// the homogeneous one: the hero's zoned free flight (the very draw and bisection of
// `bounce_scatter_sample_zoned`) bounds the tracking, and whichever event comes first wins. A
// reflection weighs channel k by exp(-(depth_k - depth_0)) at the reflection times its tracking
// weight; with nothing found `bounce_scatter_sample_zoned` decides and the null-collision
// weights multiply the result. `bragg` is set for a reflection only.
fn bounce_scatter_sample_zoned_bragg(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
) -> BraggTrackResult {
    let origin = (*s).origin;
    let dir = (*s).dir;
    let hit_t = (*h).hit.t;
    let path_scale = m.path_scale;
    let st = bragg_structure(
        material.inclusions.header.z,
        material.inclusions.structure[0], material.inclusions.structure[1],
        material.inclusions.structure[2],
        material.inclusions.header.w,
        material.inclusions.lattice[0], material.inclusions.lattice[1],
        material.inclusions.lattice[2],
    );
    zoned_scatter_sigma_s(s, m);
    zoned_scatter_zone_alphas(s, rc);

    let dist_rand = ori_stream_draw(seed0, bounce, DISTANCE_SAMPLE_STREAM);
    let depth_target = -log(1.0 - dist_rand);

    let profile = zoned_scatter_profile(origin, dir, hit_t, path_scale);
    zoned_scatter_depths(ZONE_FLIGHT_PREFIX[profile.cuts - 1u], profile.length_mm, ZONE_DEPTH_ROW_FULL);
    let t_h = zoned_hero_free_flight(profile, hit_t, depth_target);

    let lam_lo = vec4<f32>(RAY_LAMBDAS[0], RAY_LAMBDAS[1], RAY_LAMBDAS[2], RAY_LAMBDAS[3]);
    let lam_hi = vec4<f32>(RAY_LAMBDAS[4], RAY_LAMBDAS[5], RAY_LAMBDAS[6], RAY_LAMBDAS[7]);
    let tr = bragg_track_hero(st, origin, dir, min(t_h, hit_t), lam_lo, lam_hi, seed0, bounce);

    if (tr.reflect != 0u) {
        // The zoned medium's survival to the reflection, relative to the hero's, times the
        // tracking weight.
        zoned_scatter_depth_to(profile, clamp(tr.t_model / hit_t, 0.0, 1.0), ZONE_DEPTH_ROW_REFLECT);
        let rb = ZONE_DEPTH_ROW_REFLECT * 8u;
        let depth_lo = vec4<f32>(
            ZONE_SCATTER_DEPTH[rb], ZONE_SCATTER_DEPTH[rb + 1u],
            ZONE_SCATTER_DEPTH[rb + 2u], ZONE_SCATTER_DEPTH[rb + 3u],
        );
        let depth_hi = vec4<f32>(
            ZONE_SCATTER_DEPTH[rb + 4u], ZONE_SCATTER_DEPTH[rb + 5u],
            ZONE_SCATTER_DEPTH[rb + 6u], ZONE_SCATTER_DEPTH[rb + 7u],
        );
        let tw = bragg_reflect_weights4(depth_lo, depth_hi, tr);
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            let w = bragg_channel_weight(tw, k);
            RAY_STOKES[k] = vec4<f32>(max(RAY_STOKES[k].x, 0.0) * w, 0.0, 0.0, 0.0);
            RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * w;
        }
        let new_dir = bragg_reflect_dir(dir, tr.normal, st.mosaic, seed0, bounce);
        return BraggTrackResult(1u, 1u, tr.t_model, new_dir, 1u);
    }

    // Nothing found: the zoned event decides, from the alphas, depths and free flight computed
    // above, and the null-collision weights multiply the result.
    let sc = bounce_scatter_sample_zoned_from(s, m, bounce, seed0, depth_target, t_h);
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        let w = bragg_channel_weight(tr, k);
        RAY_STOKES[k] = RAY_STOKES[k] * w;
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * w;
    }
    return BraggTrackResult(1u, sc.scattered, sc.t_free, sc.new_dir, 0u);
}

// True for a zoned host with oriented inclusions or a domain structure. A pipeline built with
// `SCATTER_NEE = false` is such a stone by construction (`material_class::feature_bits` sets
// `NO_SCATTER_NEE` only for a zoned stone with an active inclusion block), so the test is then a
// pipeline constant and the unzoned routes below (`bragg_track`, `maybe_scatter_oriented`) are
// compiled out. Where this code stays reachable, RADV (Mesa) has produced wrong or non-finite
// radiance for these classes. The generic pipeline keeps the run-time `zone_count` test.
fn zoned_oriented_stone() -> bool {
    return ZONED_ORIENTED && (!SCATTER_NEE || material.zones.header.zone_count > 0u);
}

// The scatter decision for a stone with oriented inclusions: the zoned estimator in a zoned
// host (with the Bragg tracker on top for a zoned stone that has a domain structure), otherwise
// the Bragg tracker (a stone with a domain structure) or the plain oriented estimator.
// Same event shape as `bounce_scatter_sample`.
fn bounce_scatter_sample_oriented(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
) -> BounceScatterEvent {
    var sc = OrientedScatterResult(0u, 0.0, vec3<f32>(0.0, 0.0, 0.0));
    var bragg: u32 = 0u;
    // `ZONED_ORIENTED` is false only in a pipeline built for an unzoned stone, where the zone
    // count is 0 anyway: the estimator is then compiled out (see `01_header_and_constants`).
    if (zoned_oriented_stone()) {
        // A zoned stone with a domain structure (opal, labradorite) reflects on top of its zones.
        let zoned_structure = material.inclusions.header.y != 0u;
        if (zoned_structure) {
            let bt = bounce_scatter_sample_zoned_bragg(s, h, rc, m, bounce, seed0);
            sc = OrientedScatterResult(bt.scattered, bt.t_free, bt.new_dir);
            bragg = bt.bragg;
        } else {
            sc = bounce_scatter_sample_zoned(s, h, rc, m, bounce, seed0);
        }
    } else {
        var handled = false;
        if (material.inclusions.header.y != 0u) {
            let bt = bragg_track(s, h, m, bounce, seed0);
            if (bt.handled != 0u) {
                sc = OrientedScatterResult(bt.scattered, bt.t_free, bt.new_dir);
                bragg = bt.bragg;
                handled = true;
            }
        }
        if (!handled) {
            sc = maybe_scatter_oriented(m, (*s).dir, (*h).hit.t, seed0, bounce);
        }
    }
    return BounceScatterEvent(sc.scattered, (*s).origin + sc.t_free * (*s).dir, sc.new_dir, bragg);
}

// The oriented mixture's phases at the sampled direction of the scatter event
// `bounce_scatter_nee` just handled: the per-channel values, the hero's, and whether they are
// current. `bounce_scatter_commit` reads and clears them. The per-channel values are the
// slots of `ORI_PHASE`, which `scatter_phases_evaluate` fills right before the flag is set.
var<private> scatter_phases_hero: f32 = 0.0;
var<private> scatter_phases_valid: bool = false;

// OrientedMedium::channel_phases into `ORI_PHASE` at the sampled direction, returning the
// hero's (channel 0).
fn scatter_phases_evaluate(
    m: OrientedMedium,
    w_i: vec3<f32>,
    w_o: vec3<f32>,
) -> f32 {
    return ori_channel_phases(m, w_i, w_o);
}

// Henyey-Greenstein NEE at the scatter point and the MIS carry for the phase-sampled
// continuation. HDR environments only. Runs BEFORE the commit, on the pre-roulette `RAY_STOKES`.
// `SEG_ALPHAS` are this segment's own (evaluated at `(*s).k`, the direction the ray ARRIVED
// along); the shadow ray uses them as they are only for an isotropic material, and
// re-evaluates an anisotropic material's at its own direction (see
// `nee_contribution_hg_scatter`).
fn bounce_scatter_nee(
    s: ptr<function, BounceRay>,
    rc: RayConstants,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
    ev: BounceScatterEvent,
) {
    let old_dir = (*s).dir;
    let budget = params.max_bounces - min(params.max_bounces, bounce + 2u);
    var scalar_shadow = !rc.is_anisotropic;
    if (scalar_shadow && budget > 0u) {
        (*s).nee_xyz += nee_contribution_hg_scatter(
            rc.n_o_hero_seed, ev.scatter_point, old_dir,
            material.scattering_g, seed0, bounce,
            rc, (*s).is_extraordinary, m, budget, true,
        );
        scalar_shadow = hg_shadow_spectrum(ev.scatter_point, ev.new_dir, rc.n_o_hero_seed, budget, true);
    }
    var mis_phase = henyey_greenstein_phase(dot(ev.new_dir, old_dir), material.scattering_g);
    if (material_oriented_active()) {
        // The density the oriented estimator draws this direction with: the hero's mixture phase.
        // The commit takes the per-channel phases from here (`ORI_PHASE`) in place of
        // evaluating the same mixture again.
        mis_phase = scatter_phases_evaluate(m, old_dir, ev.new_dir);
        scatter_phases_hero = mis_phase;
        scatter_phases_valid = true;
    }
    // The phase direction needs its own support test independently of the direct draw.
    if (scalar_shadow && budget > 0u && mis_phase > 0.0) {
        (*s).pending_light_mis = -mis_phase;
        (*s).pending_light_mis_dir = ev.new_dir;
    }
}

