// ---------------------------------------------------------------------------------
// BounceRay, BounceHit and BouncePark, and the arm and phase constants.
//
// `BounceRay` holds everything one ray carries from bounce to bounce. It mirrors the
// pointer parameters of `transport_bounce_step` one-for-one.
// ---------------------------------------------------------------------------------

struct BounceRay {
    origin: vec3<f32>,
    dir: vec3<f32>,
    k: vec3<f32>,
    prev_plane_normal: vec3<f32>,
    pending_light_mis_dir: vec3<f32>,
    nee_xyz: vec3<f32>,
    pending_light_mis: f32,
    inside_gem: bool,
    is_extraordinary: bool,
    have_prev_plane_normal: bool,
    path_escaped: bool,
}

// The staged exit directions of the current bounce: slot k holds xyz = dir_k and
// w = transmitted_intensity for every channel k whose bit is set in `BounceHit.split_mask`. The
// slots of clear bits are not read. One writer per event: `collect_stage_leaf` and the two arms
// that stage a split; `bounce_resolve_splits` reads them within the same invocation.
var<private> HIT_SPLIT_DIR: array<vec4<f32>, 8> = array<vec4<f32>, 8>();

// What one bounce step hands from one phase to the next. Lives only inside one step.
struct BounceHit {
    hit: HitInfo,                    // from `intersect_ray` (05_intersect_and_edge_rounding.wgsl)
    hit_point: vec3<f32>,
    shading_normal: vec3<f32>,
    wave_dir_at_bounce: vec3<f32>,   // = k at the start of the surface phase
    phase_pdf_this_check: f32,       // MIS carry taken at extend phase
    phase_dir_this_check: vec3<f32>,
    pre_bounce_inside_gem: bool,
    finish: u32,                     // facet finish looked up in surface phase
    arm: u32,                        // ARM_* below, chosen by the surface phase
    split_mask: u32,                 // bit k set: channel k has a deferred exit split
    split_mis_weight: f32,
    idx: IndexSetup,                 // the surface phase's index setup (megakernel), see `idx_valid`
    idx_valid: bool,                 // true once `bounce_surface` stored `idx` and filled the `IDX_` tables; the arms then skip a recompute
}

// What a parked bounce carries from its surface phase to its arm (the gated megakernel loop,
// `transport_bounce_front` / `transport_bounce_back` in `08f`). The `BounceHit` fields the arm,
// the split resolution and the tail read, and nothing else: no arrays. The scalar index setup
// travels in `idx`; its per-channel tables (`IDX_`, `08a`) keep the parked bounce's values, since
// `bounce_index_setup` is their only writer and does not run between the front and the back half.
// `idx_valid` says the setup is stored.
struct BouncePark {
    pending: bool,
    idx_valid: bool,
    idx: IndexSetup,
    hit: HitInfo,
    hit_point: vec3<f32>,
    shading_normal: vec3<f32>,
    wave_dir_at_bounce: vec3<f32>,
    phase_pdf_this_check: f32,
    phase_dir_this_check: vec3<f32>,
    pre_bounce_inside_gem: bool,
    finish: u32,
    arm: u32,
}

const ARM_FROSTED: u32 = 1u;
const ARM_TIR: u32 = 2u;
const ARM_UNI_ENTRY: u32 = 3u;
const ARM_UNI_INTERNAL: u32 = 4u;
const ARM_GENERIC: u32 = 5u;

// Phase results.
const PHASE_NEXT: u32 = 0u;        // go on to the next phase in this bounce
const PHASE_END_STEP: u32 = 1u;    // this bounce is over, ray alive (scatter continued)
const PHASE_TERMINATE: u32 = 2u;   // ray dead; finalize it
const PHASE_PARK: u32 = 3u;        // unchanged; the other half of a split arm takes the ray

// A bounce step that stopped after its surface phase. The arm runs later, in
// `transport_bounce_back`.
const BOUNCE_STATUS_PARKED: u32 = 2u;

fn bounce_park_blank() -> BouncePark {
    // Every field zero (`HIT_SIDE_NONE` is 0).
    return BouncePark();
}

fn bounce_hit_blank() -> BounceHit {
    // Every field zero (`HIT_SIDE_NONE` is 0, `idx_valid` false).
    return BounceHit();
}

// Exit collection: stages the leaf of channel `k` for `bounce_resolve_splits`, which multiplies
// it by the environment along `dir` and adds it to `nee_xyz`. `intensity` is clamped at zero
// (as `StokesVector::intensity` does), then multiplied by `weight` (`collect_leaf_weight`
// times any scale). A zero value is not staged. CPU equivalents: `deposit_exit_leaves` and
// `deposit_entry_leaf`.
fn collect_stage_leaf(h: ptr<function, BounceHit>, k: u32, dir: vec3<f32>, intensity: f32, weight: f32) {
    let value = max(intensity, 0.0) * weight;
    if (value > 0.0) {
        (*h).split_mask = (1u << k) | (*h).split_mask;
        HIT_SPLIT_DIR[k] = vec4<f32>(dir, value);
        (*h).split_mis_weight = 1.0;
    }
}

fn bounce_ray_from_pointers(
    current_origin: ptr<function, vec3<f32>>,
    current_dir: ptr<function, vec3<f32>>,
    current_k: ptr<function, vec3<f32>>,
    prev_plane_normal: ptr<function, vec3<f32>>,
    pending_light_mis_dir: ptr<function, vec3<f32>>,
    nee_xyz: ptr<function, vec3<f32>>,
    pending_light_mis: ptr<function, f32>,
    inside_gem: ptr<function, bool>,
    is_extraordinary: ptr<function, bool>,
    have_prev_plane_normal: ptr<function, bool>,
    path_escaped: ptr<function, bool>,
) -> BounceRay {
    var s = BounceRay();
    s.origin = (*current_origin);
    s.dir = (*current_dir);
    s.k = (*current_k);
    s.prev_plane_normal = (*prev_plane_normal);
    s.pending_light_mis_dir = (*pending_light_mis_dir);
    s.nee_xyz = (*nee_xyz);
    s.pending_light_mis = (*pending_light_mis);
    s.inside_gem = (*inside_gem);
    s.is_extraordinary = (*is_extraordinary);
    s.have_prev_plane_normal = (*have_prev_plane_normal);
    s.path_escaped = (*path_escaped);
    return s;
}

fn bounce_ray_to_pointers(
    s: BounceRay,
    current_origin: ptr<function, vec3<f32>>,
    current_dir: ptr<function, vec3<f32>>,
    current_k: ptr<function, vec3<f32>>,
    prev_plane_normal: ptr<function, vec3<f32>>,
    pending_light_mis_dir: ptr<function, vec3<f32>>,
    nee_xyz: ptr<function, vec3<f32>>,
    pending_light_mis: ptr<function, f32>,
    inside_gem: ptr<function, bool>,
    is_extraordinary: ptr<function, bool>,
    have_prev_plane_normal: ptr<function, bool>,
    path_escaped: ptr<function, bool>,
) {
    (*current_origin) = s.origin;
    (*current_dir) = s.dir;
    (*current_k) = s.k;
    (*prev_plane_normal) = s.prev_plane_normal;
    (*pending_light_mis_dir) = s.pending_light_mis_dir;
    (*nee_xyz) = s.nee_xyz;
    (*pending_light_mis) = s.pending_light_mis;
    (*inside_gem) = s.inside_gem;
    (*is_extraordinary) = s.is_extraordinary;
    (*have_prev_plane_normal) = s.have_prev_plane_normal;
    (*path_escaped) = s.path_escaped;
}
