// ---------------------------------------------------------------------------------
// GPU Next-Event Estimation & Multiple Importance Sampling
// ---------------------------------------------------------------------------------

fn dist1d_find_bucket(cdf_start: u32, n: u32, u: f32) -> u32 {
    var first: u32 = 0u;
    var len: u32 = n + 1u;
    while (len > 0u) {
        let half = len / 2u;
        let middle = first + half;
        if (dist_cdf[cdf_start + middle] <= u) {
            first = middle + 1u;
            len = len - (half + 1u);
        } else {
            len = half;
        }
    }
    var offset: u32 = 0u;
    if (first > 0u) {
        offset = first - 1u;
    }
    return min(offset, n - 1u);
}

fn dist1d_bucket_pdf(func_start: u32, offset: u32, func_int: f32) -> f32 {
    if (func_int > 0.0) {
        return max(dist_func[func_start + offset], 0.0) / func_int;
    }
    return 1.0;
}

fn dist1d_sample_continuous(cdf_start: u32, func_start: u32, n: u32, func_int: f32, u_in: f32) -> Dist1dSample {
    let u = clamp(u_in, 0.0, 0.99999994);
    let offset = dist1d_find_bucket(cdf_start, n, u);
    let cdf0 = dist_cdf[cdf_start + offset];
    let cdf1 = dist_cdf[cdf_start + offset + 1u];
    let span = cdf1 - cdf0;
    var du: f32 = 0.0;
    if (span > 0.0) {
        du = (u - cdf0) / span;
    }
    let sample = clamp((f32(offset) + du) / f32(n), 0.0, 0.99999994);
    let pdf = dist1d_bucket_pdf(func_start, offset, func_int);
    return Dist1dSample(sample, pdf, offset);
}

fn dist1d_pdf(func_start: u32, n: u32, func_int: f32, x: f32) -> f32 {
    let offset = min(u32(clamp(x, 0.0, 0.99999994) * f32(n)), n - 1u);
    return dist1d_bucket_pdf(func_start, offset, func_int);
}

fn dist2d_sample(u0: f32, u1: f32) -> Dist2dSample {
    let width = dist_dims.width;
    let height = dist_dims.height;
    let marginal_cdf_start = height * (width + 1u);
    let marginal_func_start = width * height;
    let marginal_func_int = dist_dims.marginal_func_int;

    let s_v = dist1d_sample_continuous(marginal_cdf_start, marginal_func_start, height, marginal_func_int, u1);
    let row = s_v.offset;
    let v = s_v.sample;
    let pdf_v = s_v.pdf;

    let cond_cdf_start = row * (width + 1u);
    let cond_func_start = row * width;
    let cond_func_int = dist_func[marginal_func_start + row];

    let s_u = dist1d_sample_continuous(cond_cdf_start, cond_func_start, width, cond_func_int, u0);
    let u = s_u.sample;
    let pdf_u = s_u.pdf;

    let dir = hdr_map_to_world(hdr_uv_to_direction(u, v), hdr_rot());
    let rgb = hdr_env_sample_bilinear(u, v);
    let pdf = pdf_uv_to_solid_angle(pdf_u * pdf_v, v);

    return Dist2dSample(dir, rgb, pdf);
}

fn dist2d_pdf_uv(u: f32, v: f32) -> f32 {
    let width = dist_dims.width;
    let height = dist_dims.height;
    let marginal_func_start = width * height;
    let marginal_func_int = dist_dims.marginal_func_int;

    let row = min(u32(clamp(v, 0.0, 0.99999994) * f32(height)), height - 1u);
    let pdf_v = dist1d_pdf(marginal_func_start, height, marginal_func_int, v);

    let cond_func_start = row * width;
    let cond_func_int = dist_func[marginal_func_start + row];
    let pdf_u = dist1d_pdf(cond_func_start, width, cond_func_int, u);

    return pdf_u * pdf_v;
}

// Matches `renderer::env_map::EnvironmentMap::pdf`. The ratio of the horizontal
// length to the total length gives sin(theta), independent of the direction's scale.
fn dist2d_pdf(dir: vec3<f32>) -> f32 {
    let m = hdr_world_to_map(dir, hdr_rot());
    let magnitude = abs(m);
    let scale = max(magnitude.x, max(magnitude.y, magnitude.z));
    if (!(scale > 0.0 && all(magnitude <= vec3<f32>(3.402823466e38)))) {
        return 0.0;
    }
    let uv = hdr_direction_to_uv(m);
    let pdf_uv = dist2d_pdf_uv(uv.x, uv.y);
    let d = m / scale;
    let sin_theta = length(d.xz) / length(d);
    return pdf_uv_to_solid_angle_from_sin(pdf_uv, sin_theta);
}

// Matches the CPU shadow_exit path domain. Both densities stay in the initial interior
// solid angle. The deterministic refractions only change the radiance lookup direction.
const HG_NEE_MAX_CROSSINGS: u32 = 4u;

struct HgExit {
    ok: bool,
    dir: vec3<f32>,
    t_material: f32,
    t_unpol: f32,
    transmission_pdf: f32,
    crossings: u32,
    normal_incidence: bool,
}

var<private> hg_spectral_paths: array<HgExit, NUM_CHANNELS>;
var<private> hg_prefix_path_pdf: array<f32, NUM_CHANNELS>;

fn hg_crossing_polished(hit: HitInfo, point: vec3<f32>, travel: vec3<f32>) -> bool {
    if (hit.facet_idx < arrayLength(&facet_finishes)) {
        let finish = facet_finishes[hit.facet_idx];
        if (surf_is_ground(finish) || surf_has_roughness(finish)) {
            return false;
        }
    }
    let normal = shading_normal_for_hit(point, hit.facet_idx, hit.normal, material.edge_rounding_radius, travel);
    if (any(normal != hit.normal)) {
        return false;
    }
    let edge = material.inclusions.edge;
    return params.num_tools > 0u || edge.x <= 0.0 || edge.y <= 0.0
        || !surface_in_edge_band(point, hit.facet_idx, edge.x);
}

fn hg_shadow_exit(start: vec3<f32>, initial_dir: vec3<f32>, n_inside: f32, budget: u32) -> HgExit {
    let absent = HgExit(false, vec3<f32>(0.0), 0.0, 0.0, 0.0, 0u, false);
    var origin = start;
    var dir = initial_dir;
    var hit = intersect_ray(origin, dir);
    if (!hit.hit) {
        return absent;
    }
    let first_normal = hit.normal;
    var inside = true;
    var material_len = 0.0;
    var t_s = 1.0;
    var t_p = 1.0;
    var transmission_pdf = 1.0;
    var normal_incidence = true;
    for (var crossing = 0u; crossing < min(HG_NEE_MAX_CROSSINGS, budget); crossing += 1u) {
        let tilt = cross(first_normal, hit.normal);
        if (dot(tilt, tilt) > 1e-12
            || (hit.side != HIT_SIDE_NONE && inside != (hit.side == HIT_SIDE_EXIT))) {
            return absent;
        }
        let point = origin + hit.t * dir;
        if (!hg_crossing_polished(hit, point, dir)) {
            return absent;
        }
        if (inside) {
            material_len += hit.t + select(0.0, HG_SHADOW_PROBE_OFFSET, crossing > 0u);
        }
        let normal = select(hit.normal, -hit.normal, inside);
        let eta = select(1.0 / n_inside, n_inside, inside);
        let incidence = cross(dir, normal);
        normal_incidence = normal_incidence && dot(incidence, incidence) <= 1e-12;
        let cos_i = clamp(-dot(dir, normal), 0.0, 1.0);
        let sin2_t = eta * eta * fma(-cos_i, cos_i, 1.0);
        if (sin2_t >= 1.0) {
            return absent;
        }
        let cos_t = sqrt(1.0 - sin2_t);
        let r_s = fma(eta, cos_i, -cos_t) / fma(eta, cos_i, cos_t);
        let r_p = fma(eta, -cos_t, cos_i) / fma(eta, cos_t, cos_i);
        let ts = 1.0 - r_s * r_s;
        let tp = 1.0 - r_p * r_p;
        transmission_pdf *= clamp(0.5 * (ts + tp), 1e-4, 1.0 - 1e-4);
        t_s *= ts;
        t_p *= tp;
        dir = normalize_or_zero(eta * dir + fma(eta, cos_i, -cos_t) * normal);
        origin = point + HG_SHADOW_PROBE_OFFSET * dir;
        inside = !inside;
        if (params.num_tools == 0u) {
            return HgExit(true, dir, material_len, 0.5 * (t_s + t_p), transmission_pdf, crossing + 1u, normal_incidence);
        }
        hit = intersect_ray(origin, dir);
        if (!hit.hit) {
            return HgExit(!inside, dir, material_len, 0.5 * (t_s + t_p), transmission_pdf, crossing + 1u, normal_incidence);
        }
    }
    return absent;
}

// All participating channels must share the normal-incidence multi-interface path,
// or reach the environment through their own single-interface split directions.
fn hg_shadow_spectrum(start: vec3<f32>, dir: vec3<f32>, n: f32, budget: u32, spectral: bool) -> bool {
    let hero = hg_shadow_exit(start, dir, n, budget);
    if (!hero.ok) {
        return false;
    }
    for (var k = 0u; k < NUM_CHANNELS; k += 1u) {
        var channel = hero;
        if (spectral && HOIST_N_O[k] != n) {
            if (hero.crossings > 1u && !hero.normal_incidence) {
                return false;
            }
            channel = hg_shadow_exit(start, dir, HOIST_N_O[k], budget);
            if (!channel.ok || channel.crossings != hero.crossings) {
                return false;
            }
            if (directions_match(channel.dir, hero.dir)) {
                channel.dir = hero.dir;
            } else if (hero.crossings != 1u) {
                return false;
            }
        }
        hg_spectral_paths[k] = channel;
    }
    return true;
}

// optics::raytracer::scattering::hg_nee::nee_contribution_hg_scatter: direct light at a
// scattering point. `SEG_ALPHAS` holds the segment's per-channel coefficients at the arrival
// direction. An isotropic material uses them as they are (the CPU's `ShadowAlphas::Fixed`
// arm). An anisotropic material (`ShadowAlphas::AssignedMode`) re-evaluates them per channel
// at the shadow direction, which is what the continuation in that direction pays.
// `sigma_s`, `absorption_path_scale` and `facet_finishes` are read from the global bindings,
// as the scatter call in `transport_bounce_step` does. `medium` is the oriented medium of the
// scatter event, built once by the caller (a zero medium for plain haze).
// The deposit is a self-contained sample. It is combined into XYZ with `RAY_PATH_PDF` and
// `RAY_COMPAT` as they stand at this event, not the final ones. The XYZ increment is returned,
// and `RAY_PATH_PDF` is not written, as in the event-local integration of
// `optics::raytracer::scattering::try_scatter_step`.
fn nee_contribution_hg_scatter(
    n_inside_hero: f32,
    scatter_point: vec3<f32>,
    scatter_dir_in: vec3<f32>,
    g: f32,
    rng_seed: u32,
    bounce: u32,
    rc: RayConstants,
    is_extraordinary: bool,
    medium: OrientedMedium,
    crossing_budget: u32,
    spectral: bool,
) -> vec3<f32> {
    let u0 = unit_from_u32(hash_u32(rng_seed ^ hash_u32(bounce ^ NEE_ENV_DIR_U_STREAM)));
    let u1 = unit_from_u32(hash_u32(rng_seed ^ hash_u32(bounce ^ NEE_ENV_DIR_V_STREAM)));
    let sample = dist2d_sample(u0, u1);
    if (sample.pdf <= 0.0) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }

    if (!hg_shadow_spectrum(scatter_point, sample.dir, n_inside_hero, crossing_budget, spectral)) {
        return vec3<f32>(0.0);
    }

    let phase_cos = dot(sample.dir, scatter_dir_in);
    var phase_val = henyey_greenstein_phase(phase_cos, g);
    // Oriented inclusions give each channel its own mixture phase. The private table
    // `ORI_PHASE` holds every channel's value and `phase_val` the hero's, the density a
    // phase-sampled continuation uses. Plain haze gives one Henyey-Greenstein value for all
    // channels, written into every slot here.
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        ORI_PHASE[k] = phase_val;
    }
    let oriented = material_oriented_active();
    // `medium` is the scatter event's oriented medium; only an oriented stone reads it.
    if (oriented) {
        phase_val = ori_channel_phases(medium, scatter_dir_in, sample.dir);
    }
    let mis_weight = balance_heuristic(sample.pdf, phase_val);
    if (mis_weight <= 0.0) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }

    let hero_uv = hdr_direction_to_uv(hdr_world_to_map(hg_spectral_paths[0].dir, hdr_rot()));
    let hero_rgb = hdr_rgb_at_exposure(hdr_env_sample_bilinear(hero_uv.x, hero_uv.y));
    // `scattering_sigma_s` is per model unit; convert to absorption-length units.
    let sigma_s_abs = material.scattering_sigma_s / material.absorption_path_scale;
    var shadow_absorption = mat2x4<f32>();
    if (rc.is_anisotropic) {
        shadow_absorption = segment_alpha_values(sample.dir, is_extraordinary, rc);
    }

    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        let path = hg_spectral_paths[k];
        var env_rgb = hero_rgb;
        if (any(path.dir != hg_spectral_paths[0].dir)) {
            let uv = hdr_direction_to_uv(hdr_world_to_map(path.dir, hdr_rot()));
            env_rgb = hdr_rgb_at_exposure(hdr_env_sample_bilinear(uv.x, uv.y));
        }
        let hit_t_scaled = path.t_material * material.absorption_path_scale;
        // The anisotropic field is resolved along the shadow ray with its own wave normal.
        let alpha_k = select(SEG_ALPHAS[k], shadow_absorption[k >> 2u][k & 3u], rc.is_anisotropic);
        // An oriented medium's coefficient depends on the shadow direction and on the channel.
        var sigma_s_abs_k: f32 = sigma_s_abs;
        if (oriented) {
            sigma_s_abs_k = ori_sigma_s(medium, sample.dir, RAY_LAMBDAS[k]) / material.absorption_path_scale;
        }
        let transmittance_k = exp_poly(-(alpha_k + sigma_s_abs_k) * hit_t_scaled);
        let env_k = rgb_to_spectral_radiance(env_rgb.x, env_rgb.y, env_rgb.z, RAY_LAMBDAS[k]);
        let nee_common = path.t_unpol * ORI_PHASE[k] * mis_weight / sample.pdf;
        INTEGRATE_IN[k] = fma(RAY_STOKES[k].x * transmittance_k * nee_common * env_k, 1.0, 0.0);
        hg_prefix_path_pdf[k] = RAY_PATH_PDF[k];
        if (spectral) {
            RAY_PATH_PDF[k] *= transmittance_k * path.transmission_pdf;
        }
    }
    let xyz = integrate_channels_to_xyz_family();
    for (var k = 0u; k < NUM_CHANNELS; k += 1u) {
        RAY_PATH_PDF[k] = hg_prefix_path_pdf[k];
    }
    return xyz;
}

// optics::raytracer::surface::ground::nee_contribution_ground: next-event estimation for the
// two ground outcomes that land on the exterior side of the gem (a reflection while outside,
// a transmission while inside).
//
// Two light-sampling techniques share this body, mirroring `sample_environment_for_nee`: the
// HDR map's importance distribution (`env_mode == 2u`) and the analytic sun of
// `LightingModel::DaylightSun` (`env_mode == 1u`, `studio_model == 5u`: a direction uniform
// over the 0.27 degree disc about `key_dir`, `pdf = 1 / SUN_SOLID_ANGLE`, radiance
// `daylight_sun_factor * (spd * exposure)`). `key_dir` is only read for the sun.
// The ground lobe is evaluated at the light direction (`ground_eval`: throughput `w` and branch
// density `p`), and the deposit is `intensity * w * p / p_light * MIS`, with the balance
// heuristic of the light density against `p`. A concave stone casts a shadow probe. It deposits
// into the shared `RAY_RADIANCE`, weighted by the final post-loop `RAY_PATH_PDF` at
// `transport_finalize_ray`, unlike `nee_contribution_hg_scatter` above: no separate `nee_xyz`
// is needed, because a deposit is made only for a direction that the concave-stone probe did
// not hit.
fn nee_contribution_ground(
    ground: GroundCtx,
    is_refl: bool,
    origin: vec3<f32>,
    rng_seed: u32,
    bounce: u32,
    key_dir: vec3<f32>,
) {
    let u0 = unit_from_u32(hash_u32(rng_seed ^ hash_u32(bounce ^ FROSTED_NEE_ENV_DIR_U_STREAM)));
    let u1 = unit_from_u32(hash_u32(rng_seed ^ hash_u32(bounce ^ FROSTED_NEE_ENV_DIR_V_STREAM)));
    let sun_mode = params.env_mode != 2u;
    var light_dir = vec3<f32>(0.0, 0.0, 0.0);
    var light_pdf: f32 = 0.0;
    var hdr_rgb = vec3<f32>(0.0, 0.0, 0.0);
    if (sun_mode) {
        light_dir = daylight_sun_cone_direction(key_dir, u0, u1);
        light_pdf = 1.0 / SUN_SOLID_ANGLE;
    } else {
        let sample = dist2d_sample(u0, u1);
        light_dir = sample.dir;
        light_pdf = sample.pdf;
        // `sample_environment_for_nee`: the texel at the map's exposure.
        hdr_rgb = hdr_rgb_at_exposure(sample.rgb);
    }
    if (light_pdf <= 0.0) {
        return;
    }

    // A direction behind the surface (or off the lobe) has no density here; the BSDF-sampled
    // continuation still gets its own chance to reach it.
    let ev = ground_eval(ground, light_dir, is_refl);
    if (!ev.ok) {
        return;
    }
    // Concave stone: the sampled direction can run into the opposite wall of a cavity, so any hit
    // of the shadow probe is an occluder. The probe runs after the RNG draws, so the stream use
    // matches the convex case.
    if (params.num_tools != 0u) {
        if (intersect_ray(leaving_origin(origin, light_dir), light_dir).hit) {
            return;
        }
    }
    let mis_weight = balance_heuristic(light_pdf, ev.pdf);
    if (mis_weight <= 0.0) {
        return;
    }

    let nee_common = ev.weight * ev.pdf * mis_weight / light_pdf;
    // The sun's brightness depends on the key direction only.
    var sun_factor: f32 = 0.0;
    if (sun_mode) {
        sun_factor = daylight_sun_factor(key_dir);
    }
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        var env_k: f32 = 0.0;
        if (sun_mode) {
            env_k = sun_factor * (studio_spectral_power(RAY_LAMBDAS[k]) * params.studio_exposure);
        } else {
            env_k = rgb_to_spectral_radiance(hdr_rgb.x, hdr_rgb.y, hdr_rgb.z, RAY_LAMBDAS[k]);
        }
        RAY_RADIANCE[k] = fma(max(RAY_STOKES[k].x, 0.0) * nee_common * env_k, 1.0, RAY_RADIANCE[k]);
    }
}

// Whether the scene offers a light-sampling technique: an HDR map, or the analytic sun
// (`environment_supports_nee` on the CPU). Gates the ground NEE and the MIS weight of a ground
// continuation's escape. Henyey-Greenstein scattering NEE is HDR-only
// (`params.env_mode == 2u`).
fn nee_light_available() -> bool {
    return params.env_mode == 2u || (params.env_mode == 1u && params.studio_model == 5u);
}

// `environment_nee_pdf`: the light-sampling technique's solid-angle pdf at `dir` -- the HDR
// distribution's, or `daylight_sun_nee_pdf`'s (zero outside the disc).
fn nee_light_pdf(dir: vec3<f32>, key_dir: vec3<f32>) -> f32 {
    if (params.env_mode == 2u) {
        return dist2d_pdf(dir);
    }
    return daylight_sun_nee_pdf(normalize(dir), key_dir);
}

// `effective_light_mis`: the weight a path-sampled escape along `dir` gives its radiance
// when the light technique has the balance weight `light_weight`. An HDR map is sampled whole, so
// the whole radiance takes it; the analytic sun is sampled over its disc only, so only the sun's
// share does (`daylight_sun_effective_mis`) and the sky and ground keep weight 1.
fn nee_effective_light_mis(light_weight: f32, dir: vec3<f32>, key_dir: vec3<f32>, observer: vec3<f32>) -> f32 {
    if (light_weight == 1.0 || params.env_mode != 1u || params.studio_model != 5u) {
        return light_weight;
    }
    return daylight_sun_effective_mis(
        light_weight,
        normalize(dir),
        key_dir,
        observer,
        vec2<f32>(params.head_shadow_outer_cos, params.head_shadow_inner_cos),
    );
}

