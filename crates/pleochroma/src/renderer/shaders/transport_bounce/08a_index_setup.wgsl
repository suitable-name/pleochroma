// ---------------------------------------------------------------------------------
// Per-bounce index setup. The extend, scatter, surface, arm, split and tail phases are in the
// neighbouring 08 files, and `transport_bounce_step` (08f) composes them.
// ---------------------------------------------------------------------------------

// The per-channel indices of the current bounce, one private table per index. `bounce_index_setup`
// is their only writer and the arms of the same invocation read them; the order of the tables is
// the order of the channels. `IDX_N_E_RAW` and `IDX_N_EFF` hold all eight slots after every call.
// The biaxial tables (`IDX_N_BIAX_A` .. `IDX_N_GAMMA`) are written only for a biaxial stone and
// read only under `is_biaxial`.
var<private> IDX_N_EFF: array<f32, 8> = array<f32, 8>();
var<private> IDX_N_E_RAW: array<f32, 8> = array<f32, 8>();
var<private> IDX_N_BIAX_A: array<f32, 8> = array<f32, 8>();
var<private> IDX_N_BIAX_B: array<f32, 8> = array<f32, 8>();
var<private> IDX_N_ALPHA: array<f32, 8> = array<f32, 8>();
var<private> IDX_N_BETA: array<f32, 8> = array<f32, 8>();
var<private> IDX_N_GAMMA: array<f32, 8> = array<f32, 8>();
var<private> IDX_N_MEDIUM: array<f32, 8> = array<f32, 8>();

struct IndexSetup {
    cos_i: f32,
    sin_i: f32,
    sin_cos_theta_c: vec2<f32>,
    n_o_hero: f32,
    n_e_hero: f32,
    uframe: UniaxialFrameW,
    uinc_frame: EntryIncidenceFrameW,
    uniaxial_active: bool,
    uniaxial_nondegenerate: bool,
    wave_dir_a_hero: vec3<f32>,
    wave_dir_b_hero: vec3<f32>,
    n_biax_a_hero: f32,
    n_biax_b_hero: f32,
    use_mode_a_medium: bool,
    n_medium_hero: f32,
    n1: f32,
    n2: f32,
    eta: f32,
    sin2_t: f32,
}

// The hero's biaxial wave directions and mode indices; zero for a stone that is not biaxial.
struct BiaxialHero {
    wave_dir_a: vec3<f32>,
    wave_dir_b: vec3<f32>,
    n_a: f32,
    n_b: f32,
}

// The uniaxial frames of a bounce; zero unless the wave normal is off the optic axis.
struct UniaxialFrames {
    uframe: UniaxialFrameW,
    uinc_frame: EntryIncidenceFrameW,
}

// Writes `IDX_N_E_RAW` and `IDX_N_EFF` for every channel. `n_o_ch[k]` equals the hoisted
// `HOIST_N_O[k]`, so only the theta_c-dependent indices are computed per bounce, as on the CPU.
//
// n_e_k matches `GemMaterial::extraordinary_index_at`: the material's own extraordinary
// curve when `material.has_extraordinary_dispersion != 0` (Quartz/Amethyst/Citrine),
// else `HOIST_N_O[k] + birefringence_delta`. `IDX_N_E_RAW` is the raw per-channel extraordinary
// index, before the theta_c projection; the uniaxial arms read it directly. It is zero for an
// isotropic stone.
fn index_fill_uniaxial(is_anisotropic: bool, birefringence_delta: f32, sin_cos_theta_c: vec2<f32>) {
    // sin and cos of theta_c for the channel loop; (0, 1) for an isotropic stone.
    var sin_theta_c: f32 = 0.0;
    var cos_theta_c: f32 = 1.0;
    if (is_anisotropic) {
        sin_theta_c = sin_cos_theta_c.x;
        cos_theta_c = sin_cos_theta_c.y;
    }
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        var n_eff_k = HOIST_N_O[k];
        var n_e_k: f32 = 0.0;
        if (is_anisotropic) {
            // Gated on the anisotropy flag. Every read of `IDX_N_E_RAW` sits under
            // `uniaxial_nondegenerate`, which implies `is_anisotropic`.
            if (EXTRAORDINARY_DISPERSION && material.has_extraordinary_dispersion != 0u) {
                n_e_k = extraordinary_dispersion_evaluate(material.extraordinary_model_type, material.extraordinary_param_a, material.extraordinary_param_b, RAY_LAMBDAS[k]);
            } else {
                n_e_k = HOIST_N_O[k] + birefringence_delta;
            }
            n_eff_k = effective_extraordinary_index_sc(HOIST_N_O[k], n_e_k, sin_theta_c, cos_theta_c);
        }
        IDX_N_E_RAW[k] = n_e_k;
        IDX_N_EFF[k] = n_eff_k;
    }
}

// Local frame and optic-axis direction cosines for the closed-form uniaxial Fresnel solver
// (Lekner 1991). Built only under `uniaxial_nondegenerate`, since every read sits behind
// that guard. `entry_incidence_frame` (with `n1 == 1.0` for air to crystal) is built only
// for rays outside the gem, because only the entry arm uses it.
fn index_uniaxial_frames(
    inside_gem: bool,
    wave_dir_at_bounce: vec3<f32>,
    normal: vec3<f32>,
    c_axis: vec3<f32>,
    cos_i: f32,
    uniaxial_nondegenerate: bool,
) -> UniaxialFrames {
    var frames = UniaxialFrames();
    if (uniaxial_nondegenerate) {
        frames.uframe = uniaxial_frame_build(wave_dir_at_bounce, normal, c_axis, cos_i);
        if (!inside_gem) {
            frames.uinc_frame = entry_incidence_frame(1.0, frames.uframe);
        }
    }
    return frames;
}

// optics::raytracer::{hero_biaxial_wave_dirs, per_channel_biaxial_indices}. Writes `IDX_N_ALPHA`,
// `IDX_N_BETA`, `IDX_N_GAMMA`, `IDX_N_BIAX_A` and `IDX_N_BIAX_B` for every channel and returns
// the hero's wave directions and mode indices. Called only for a biaxial stone.
fn index_fill_biaxial(
    inside_gem: bool,
    rc: RayConstants,
    normal: vec3<f32>,
    wave_dir_at_bounce: vec3<f32>,
    cos_i: f32,
) -> BiaxialHero {
    let biax_ax0 = rc.biax_ax0;
    let biax_ax1 = rc.biax_ax1;
    let biax_ax2 = rc.biax_ax2;
    let birefringence_delta = rc.birefringence_delta;
    var hero = BiaxialHero();
    if (inside_gem) {
        // Inside the gem both biaxial modes walk off, so the wave direction is `k`, not S.
        hero.wave_dir_a = wave_dir_at_bounce;
        hero.wave_dir_b = wave_dir_at_bounce;
    } else {
        let res_a = biaxial_resolve_entry_mode(rc.n_alpha_hero, rc.n_beta_hero, rc.n_gamma_hero, biax_ax0, biax_ax1, biax_ax2, wave_dir_at_bounce, normal, cos_i, rc.n_o_hero_seed, false);
        let res_b = biaxial_resolve_entry_mode(rc.n_alpha_hero, rc.n_beta_hero, rc.n_gamma_hero, biax_ax0, biax_ax1, biax_ax2, wave_dir_at_bounce, normal, cos_i, rc.n_o_hero_seed, true);
        hero.wave_dir_a = res_a.wave_dir;
        hero.wave_dir_b = res_b.wave_dir;
    }
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        // Per-channel n_alpha, n_beta and n_gamma, as `GemMaterial::biaxial_indicatrix`
        // gives them. With per-axis curves the sorted middle value can differ from
        // `HOIST_N_O[k]`, so `n_beta_k` is read from the triple.
        let principal_k = biaxial_principal_indices(
            material.biaxial_curves.types.z != 0u,
            material.biaxial_curves.types.x,
            material.biaxial_curves.alpha_a,
            material.biaxial_curves.alpha_b,
            material.biaxial_curves.types.y,
            material.biaxial_curves.gamma_a,
            material.biaxial_curves.gamma_b,
            HOIST_N_O[k],
            material.dispersion.biaxial_delta_beta_alpha,
            birefringence_delta,
            RAY_LAMBDAS[k],
        );
        let n_alpha_k = principal_k.x;
        let n_beta_k = principal_k.y;
        let n_gamma_k = principal_k.z;
        IDX_N_ALPHA[k] = n_alpha_k;
        IDX_N_BETA[k] = n_beta_k;
        IDX_N_GAMMA[k] = n_gamma_k;
        let ni_a = biaxial_wave_indices(n_alpha_k, n_beta_k, n_gamma_k, biax_ax0, biax_ax1, biax_ax2, hero.wave_dir_a);
        // Inside the gem both hero wave directions are `k`: the same call.
        var ni_b = ni_a;
        if (!inside_gem) {
            ni_b = biaxial_wave_indices(n_alpha_k, n_beta_k, n_gamma_k, biax_ax0, biax_ax1, biax_ax2, hero.wave_dir_b);
        }
        IDX_N_BIAX_A[k] = ni_a.y;
        IDX_N_BIAX_B[k] = ni_b.x;
    }
    hero.n_a = IDX_N_BIAX_A[0];
    hero.n_b = IDX_N_BIAX_B[0];
    return hero;
}

// Writes `IDX_N_MEDIUM`. Inside an anisotropic crystal the medium index is mode A or mode B, set
// by the eigenmode chosen at the most recent entry (`is_extraordinary`). Otherwise it is the
// mode-B array, which for a cubic material equals HOIST_N_O. `is_biaxial` selects the biaxial
// pair, or the uniaxial HOIST_N_O / IDX_N_EFF pair.
fn index_fill_medium(is_biaxial: bool, use_mode_a_medium: bool) {
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        var mode_a_k = HOIST_N_O[k];
        var mode_b_k = IDX_N_EFF[k];
        if (is_biaxial) {
            mode_a_k = IDX_N_BIAX_A[k];
            mode_b_k = IDX_N_BIAX_B[k];
        }
        IDX_N_MEDIUM[k] = select(mode_b_k, mode_a_k, use_mode_a_medium);
    }
}

// Per-bounce optical and index setup. Reads ray and hit state; writes the `IDX_` tables through
// the `index_fill_*` helpers, which only this function calls, and returns the scalars.
fn bounce_index_setup(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
) -> IndexSetup {
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let normal = (*h).shading_normal;
    let is_anisotropic = rc.is_anisotropic;
    let is_biaxial = rc.is_biaxial;
    let c_axis = rc.c_axis;
    let n_o_hero_seed = rc.n_o_hero_seed;
    let n_e_hero_seed = rc.n_e_hero_seed;
    let birefringence_delta = rc.birefringence_delta;

    // Incidence angle is measured against the wave normal `k` (`wave_dir_at_bounce`), not the
    // Poynting direction `S`.
    let cos_i = clamp(dot(-wave_dir_at_bounce, normal), 0.0, 1.0);
    let sin_i = length(incidence_cross(wave_dir_at_bounce, normal));

    // theta_c fixed-point iteration (optics::raytracer::theta_c_for_bounce). Per-channel
    // effective extraordinary indices follow `per_channel_effective_extraordinary_indices`
    // (`optics::raytracer::refraction::geometry`).
    // An isotropic material gives IDX_N_EFF[k] == n_o_ch[k]. For a biaxial material this result
    // is unused. Fed `wave_dir_at_bounce` (`k`), not `S`.
    let sin_cos_theta_c = theta_c_for_bounce(normal, wave_dir_at_bounce, cos_i, (*s).inside_gem, is_anisotropic, c_axis, n_o_hero_seed, n_e_hero_seed);
    index_fill_uniaxial(is_anisotropic, birefringence_delta, sin_cos_theta_c);
    let n_o_hero = HOIST_N_O[0];
    // Hero extraordinary index: `n_e_hero_seed` (the material's e-ray curve when it has one,
    // else `n_o + birefringence_delta`). It drives the walk-off direction
    // (`extraordinary_poynting_dir`), so the doubled images separate by color. Mirrors
    // `BounceRefractionGeometry::n_e_hero` on the CPU.
    var n_e_hero = n_o_hero + birefringence_delta;
    if (EXTRAORDINARY_DISPERSION && material.has_extraordinary_dispersion != 0u) {
        n_e_hero = n_e_hero_seed;
    }

    // Mirrors `BounceRefractionGeometry::uniaxial_frame`'s `Some` condition
    // exactly -- the plain uniaxial-vs-biaxial-vs-isotropic material classification,
    // with no degenerate-axis check of its own (see `uniaxial_nondegenerate` below
    // for that).
    let uniaxial_active = is_anisotropic && !is_biaxial;
    // Degenerate limit where the wave normal is parallel to the optic axis. Mirrors the
    // cross-product guard in `apply_partial_fresnel_bounce` and `apply_tir_bounce`
    // (`refraction/tir.rs`). Falling back to the scalar-at-`n_o` path is exact there, for
    // every dispatch arm including forced TIR.
    let uniaxial_nondegenerate = uniaxial_active
        && dot(cross(wave_dir_at_bounce, c_axis), cross(wave_dir_at_bounce, c_axis)) > 1e-6;
    let frames = index_uniaxial_frames(
        (*s).inside_gem, wave_dir_at_bounce, normal, c_axis, cos_i, uniaxial_nondegenerate,
    );
    let uframe = frames.uframe;
    let uinc_frame = frames.uinc_frame;

    // Mode A is the faster (lower-index) root, mode B the slower one. The tables are written only
    // under `is_biaxial`, and read only under that guard; the hero scalars are zero otherwise.
    var biaxial = BiaxialHero();
    if (is_biaxial) {
        biaxial = index_fill_biaxial((*s).inside_gem, rc, normal, wave_dir_at_bounce, cos_i);
    }
    let wave_dir_a_hero = biaxial.wave_dir_a;
    let wave_dir_b_hero = biaxial.wave_dir_b;
    let n_biax_a_hero = biaxial.n_a;
    let n_biax_b_hero = biaxial.n_b;

    let use_mode_a_medium = is_anisotropic && (*s).inside_gem && !(*s).is_extraordinary;
    index_fill_medium(is_biaxial, use_mode_a_medium);
    let n_medium_hero = IDX_N_MEDIUM[0];
    let n1 = select(1.0, n_medium_hero, (*s).inside_gem);
    let n2 = select(n_medium_hero, 1.0, (*s).inside_gem);
    let eta = n1 / n2;
    let sin2_t = eta * eta * fma(-cos_i, cos_i, 1.0);

    var idx = IndexSetup();
    idx.cos_i = cos_i;
    idx.sin_i = sin_i;
    idx.sin_cos_theta_c = sin_cos_theta_c;
    idx.n_o_hero = n_o_hero;
    idx.n_e_hero = n_e_hero;
    idx.uframe = uframe;
    idx.uinc_frame = uinc_frame;
    idx.uniaxial_active = uniaxial_active;
    idx.uniaxial_nondegenerate = uniaxial_nondegenerate;
    idx.wave_dir_a_hero = wave_dir_a_hero;
    idx.wave_dir_b_hero = wave_dir_b_hero;
    idx.n_biax_a_hero = n_biax_a_hero;
    idx.n_biax_b_hero = n_biax_b_hero;
    idx.use_mode_a_medium = use_mode_a_medium;
    idx.n_medium_hero = n_medium_hero;
    idx.n1 = n1;
    idx.n2 = n2;
    idx.eta = eta;
    idx.sin2_t = sin2_t;
    return idx;
}

// The index setup an arm works from: the one `bounce_surface` stored in `h` when the megakernel's
// surface phase ran (the same inputs, so the same value; the `IDX_` tables still hold that bounce,
// also for a bounce `transport_bounce_back` resumes), else a fresh `bounce_index_setup` (the event
// wavefront's arm kernels).
fn bounce_arm_index(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
) -> IndexSetup {
    if ((*h).idx_valid) {
        return (*h).idx;
    }
    return bounce_index_setup(s, h, rc);
}

