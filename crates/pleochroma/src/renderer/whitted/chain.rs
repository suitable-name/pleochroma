//! Fixed-order internal reflection chains, including bounded cavity re-entry.

use glam::Vec3;

use crate::{
    geometry::tool::PreparedTools,
    optics::raytracer::{FacetFinish, HitRecord, Ray, intersect_stone::intersect_stone_soa_side},
    renderer::frame_scene::FrameScene,
    simd::PlanesSoA32,
};

use super::{
    CUTOFF, WORKLIST_CAPACITY, WhittedPrep,
    fresnel::{dot, fresnel_unpolarised_f32, reflect, refract, scale_add},
    zoned_tint::ZonePath,
};

const RESTART: f32 = 1.0e-4;

/// Where one RGB chain starts: the camera ray, the chain's refractive index and the observer
/// direction the environment is evaluated for.
#[derive(Clone, Copy)]
pub(super) struct ChainStart {
    /// The camera ray the chain follows.
    pub camera_ray: Ray,
    /// The chain's refractive index.
    pub n: f32,
    /// The direction towards the observer.
    pub observer: Vec3,
}

#[cfg(test)]
impl ChainStart {
    /// The start of a chain along `camera_ray` with index `n`, seen from `observer`.
    pub(super) const fn new(camera_ray: Ray, n: f32, observer: Vec3) -> Self {
        Self {
            camera_ray,
            n,
            observer,
        }
    }
}

/// How a chain is cut off and where its camera ray's intersection comes from.
#[derive(Clone, Copy)]
pub(super) struct ChainCutoff {
    /// Branches with a weight under this value are dropped.
    pub cutoff: f32,
    /// `None` intersects the camera ray in the chain, `Some` is the precomputed [`first_hit`].
    pub primary: Option<Intersection>,
}

/// The point and the outward normal of one surface interaction.
#[derive(Clone, Copy)]
struct SurfacePoint {
    /// Where the ray met the surface.
    point: Vec3,
    /// The surface normal, facing against the ray's side.
    normal: Vec3,
}

/// The viewer of a surface interaction: the observer direction and the chain's refractive index.
#[derive(Clone, Copy)]
struct ChainViewer {
    /// The direction towards the observer.
    observer: Vec3,
    /// The chain's refractive index.
    n: f32,
}

#[derive(Clone, Copy)]
struct Branch {
    ray: Ray,
    /// The product of every Fresnel factor on the way here.
    fresnel: f32,
    /// Model units travelled inside the stone so far, and the axis-weighted share of them
    /// (see [`super::tint::BinnedAbsorption`]): absorption is a function of the whole path,
    /// not a product of per-segment RGB factors.
    length: f32,
    axial: f32,
    /// The same path split over the zones of a zoned material (`WhittedPrep::zoned`); unused,
    /// and never read, without one.
    zones: ZonePath,
    /// What the branch contributes per unit of radiance: `fresnel` times the path's
    /// transmission. The cutoff prunes on it.
    weight: Vec3,
    inside: bool,
    depth: u32,
    primary: bool,
}

impl Branch {
    /// The camera ray: nothing travelled, nothing reflected.
    const fn camera(ray: Ray) -> Self {
        Self {
            ray,
            fresnel: 1.0,
            length: 0.0,
            axial: 0.0,
            zones: ZonePath::EMPTY,
            weight: Vec3::ONE,
            inside: false,
            depth: 0,
            primary: true,
        }
    }

    /// A branch continuing this one's path along `ray`, scaled by the Fresnel `factor`.
    fn child(&self, ray: Ray, factor: f32, inside: bool, depth: u32) -> Self {
        Self {
            ray,
            fresnel: self.fresnel * factor,
            length: self.length,
            axial: self.axial,
            zones: self.zones,
            weight: self.weight * factor,
            inside,
            depth,
            primary: false,
        }
    }
}

struct Worklist {
    slots: [Option<Branch>; WORKLIST_CAPACITY],
    len: usize,
    cutoff: f32,
    /// Branches within the depth cap that `push` dropped because their weight was under `cutoff`.
    pruned: u32,
    /// Summed weight of the branches `push` dropped because they were past the depth cap. Only
    /// the chain's tally reads it; the picture is unchanged and the WGSL twin keeps no tally.
    capped: Vec3,
}

/// What one chain returns: its radiance and the two kinds of weight it dropped.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(super) struct ChainTally {
    /// The radiance of the chain.
    pub sum: Vec3,
    /// How many branches the cutoff dropped (weight under the cutoff, within the depth cap).
    pub pruned: u32,
    /// The summed weight of the branches the depth cap dropped.
    pub capped: Vec3,
}

impl Worklist {
    const fn new(cutoff: f32) -> Self {
        Self {
            slots: [None; WORKLIST_CAPACITY],
            len: 0,
            cutoff,
            pruned: 0,
            capped: Vec3::ZERO,
        }
    }

    fn push(&mut self, branch: Branch, max_depth: u32) {
        if branch.depth > max_depth {
            self.capped += branch.weight;
            return;
        }
        if branch.weight.max_element() >= self.cutoff {
            // The callers keep the last slot free (`emit_outside`, `resolve_escape`); a push past
            // the capacity would panic on the bounds-checked index, in release as well.
            debug_assert!(self.len < WORKLIST_CAPACITY);
            self.slots[self.len] = Some(branch);
            self.len += 1;
        } else {
            self.pruned = self.pruned.saturating_add(1);
        }
    }

    const fn pop(&mut self) -> Option<Branch> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        self.slots[self.len].take()
    }
}

const fn restarted(point: Vec3, dir: Vec3) -> Ray {
    Ray {
        origin: scale_add(dir, RESTART, point),
        dir,
    }
}

/// Resolve a ray that left the stone for good: the lit environment, or, over a glossy tray,
/// the floor split.
///
/// With no mirror, or a ray that does not meet the tray (upward, or already below it), this
/// is `weight * leaf_at(origin, dir)`. When the ray meets the tray plane at
/// `P` with Schlick reflectance `F`, the matte paper keeps `1 - F` and the mirror takes `F`:
///
/// `sum += weight * (1 - F) * leaf_at(origin, dir)`, then the reflected ray, restarted
/// 1e-4 off the plane, continues as a child branch with factor `F`. The child is pushed
/// only while the depth cap allows it and the last worklist slot stays free for the internal
/// continuation; otherwise it resolves at once as the environment along the reflected
/// direction (the stone is not searched for that one leaf, as on cavity overflow).
///
/// The tray reflects unpolarized light whatever the leaf's polarization (the Ray-Traced
/// engine carries none), identically for every channel, so the RGB chains need no extra care.
/// Both escape sites, the branch miss in [`trace_chain_with_cutoff`] and [`emit_outside`],
/// call this one function. The WGSL twin is `wt_floor_escape` in the Ray-Traced shader (it calls
/// `wt_floor`, the twin of `TrayMirror::hit`), applied at the twin of each of these two sites in
/// the same order.
fn resolve_escape(
    work: &mut Worklist,
    sum: &mut Vec3,
    prep: &WhittedPrep<'_>,
    leaf: Branch,
    observer: Vec3,
) {
    let ray = leaf.ray;
    if let Some(floor) = prep
        .env
        .mirror()
        .and_then(|mirror| mirror.hit(ray.origin, ray.dir))
    {
        *sum +=
            leaf.weight * (1.0 - floor.fresnel) * prep.env.leaf_at(ray.origin, ray.dir, observer);
        let child = leaf.child(
            restarted(floor.point, floor.reflected),
            floor.fresnel,
            false,
            leaf.depth.saturating_add(1),
        );
        if child.depth <= prep.max_depth
            && work.len < WORKLIST_CAPACITY - 1
            && child.weight.max_element() >= work.cutoff
        {
            work.push(child, prep.max_depth);
        } else {
            *sum += child.weight * prep.env.leaf_at(child.ray.origin, child.ray.dir, observer);
        }
    } else {
        *sum += leaf.weight * prep.env.leaf_at(ray.origin, ray.dir, observer);
    }
}

/// Reserve the last stack slot for the internal continuation. Outside leaves
/// resolve directly for convex stones; on cavity overflow only that leaf falls
/// back to the environment. The continuation is never silently overwritten.
///
/// A direct resolve goes through [`resolve_escape`], so a leaf bound for a glossy tray
/// reflects there instead of reading the paper. A stone with tools pushes its leaf instead,
/// floor-bound or not, so that [`first_hit`] can find a re-entry into the cavity first; a
/// pushed leaf that misses the stone meets the tray at the branch miss, which calls
/// [`resolve_escape`] as well. A leaf past the depth cap would be discarded by the push, so it
/// resolves at once, as it does for a stone without tools. A leaf under the weight cutoff would
/// be dropped by the push, so it resolves at once as well.
fn emit_outside(
    work: &mut Worklist,
    sum: &mut Vec3,
    prep: &WhittedPrep<'_>,
    tools: &PreparedTools,
    leaf: Branch,
    observer: Vec3,
) {
    if tools.is_empty()
        || work.len >= WORKLIST_CAPACITY - 1
        || leaf.depth > prep.max_depth
        || leaf.weight.max_element() < work.cutoff
    {
        resolve_escape(work, sum, prep, leaf, observer);
    } else {
        work.push(leaf, prep.max_depth);
    }
}

/// Fresnel-split one surface interaction into its reflected and transmitted branches.
///
fn split_at_surface(
    work: &mut Worklist,
    sum: &mut Vec3,
    prep: &WhittedPrep<'_>,
    tools: &PreparedTools,
    branch: Branch,
    surface: SurfacePoint,
    viewer: ChainViewer,
) {
    let SurfacePoint { point, normal } = surface;
    let ChainViewer { observer, n } = viewer;
    let cos_i = (-dot(branch.ray.dir, normal)).clamp(0.0, 1.0);
    let eta = if branch.inside { n } else { 1.0 / n };
    let reflectance = fresnel_unpolarised_f32(cos_i, eta);
    let reflection = restarted(point, reflect(branch.ray.dir, normal));
    let depth = branch.depth.saturating_add(1);

    if branch.inside {
        if let Some(transmitted) = refract(branch.ray.dir, normal, eta) {
            let leaf = branch.child(
                restarted(point, transmitted),
                1.0 - reflectance,
                false,
                depth,
            );
            emit_outside(work, sum, prep, tools, leaf, observer);
        }
        work.push(
            branch.child(reflection, reflectance, true, depth),
            prep.max_depth,
        );
    } else {
        let glare = if branch.primary { prep.glare } else { 1.0 };
        let leaf = branch.child(reflection, reflectance * glare, false, depth);
        emit_outside(work, sum, prep, tools, leaf, observer);
        if let Some(transmitted) = refract(branch.ray.dir, normal, eta) {
            work.push(
                branch.child(
                    restarted(point, transmitted),
                    1.0 - reflectance,
                    true,
                    depth,
                ),
                prep.max_depth,
            );
        }
    }
}

/// One intersection of the stone with its entering/exiting side, or a miss.
pub(super) type Intersection = Option<(HitRecord, Option<bool>)>;

#[cfg(test)]
thread_local! {
    /// Camera-ray intersections computed inside a chain (tests only; thread-local so
    /// parallel tests cannot disturb each other's deltas).
    pub(super) static PRIMARY_INTERSECTIONS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// A scene with no planes is an unobstructed environment (a miss), not an intersection. The
/// result does not depend on the chain's refractive index, so one tap computes it once for all
/// its chains.
pub(super) fn first_hit(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    ray: Ray,
) -> Intersection {
    if scene.planes.is_empty() {
        None
    } else {
        intersect_stone_soa_side(ray, plane_soa, scene.planes.len(), tools)
    }
}

/// Traces a single scalar-index RGB chain, intersecting the camera ray itself. The
/// optional hit is always the camera's first intersection, never a later branch's.
/// Production traces through [`trace_chain_shared_primary`]; this form is the reference
/// the tests compare it against.
#[cfg(test)]
pub(super) fn trace_chain(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    chain: ChainStart,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    trace_chain_with_cutoff(
        scene,
        tools,
        plane_soa,
        prep,
        chain,
        primary_hit_out,
        ChainCutoff {
            cutoff: CUTOFF,
            primary: None,
        },
    )
}

/// `trace_chain` for a caller that already intersected `camera_ray` with [`first_hit`]
/// (the tap's other chains share it); `primary` is that result, a miss included.
pub(super) fn trace_chain_shared_primary(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    chain: ChainStart,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    primary: Intersection,
) -> Vec3 {
    trace_chain_with_cutoff(
        scene,
        tools,
        plane_soa,
        prep,
        chain,
        primary_hit_out,
        ChainCutoff {
            cutoff: CUTOFF,
            primary: Some(primary),
        },
    )
}

/// The production cutoff is fixed; an explicit cutoff also lets analytic tests
/// measure energy conservation independently of intentional pruning. `primary` is
/// `None` to intersect the camera ray here, or the precomputed [`first_hit`] result.
///
/// `chain` is where the chain starts; `cutoff_primary` its cutoff and precomputed primary hit.
pub(super) fn trace_chain_with_cutoff(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    chain: ChainStart,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    cutoff_primary: ChainCutoff,
) -> Vec3 {
    run_chain(
        scene,
        tools,
        plane_soa,
        prep,
        chain,
        primary_hit_out,
        cutoff_primary,
    )
    .0
}

/// [`trace_chain_with_cutoff`], and with the radiance the number of branches the cutoff dropped
/// (a branch whose weight was under `cutoff` and within the depth cap) and the weight the depth
/// cap dropped.
///
/// Each dropped branch would have added at most its weight, under `cutoff` in every channel, to a
/// uniform unit environment, so `cutoff * count` bounds what the cutoff took away. In a unit
/// environment without absorption and with a cutoff of 0, `sum + capped` is the light sent in.
///
/// `chain` is where the chain starts; `cutoff_primary` its cutoff and precomputed primary hit.
#[cfg(test)]
pub(super) fn trace_chain_counting_pruned(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    chain: ChainStart,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    cutoff_primary: ChainCutoff,
) -> ChainTally {
    let (sum, pruned, capped) = run_chain(
        scene,
        tools,
        plane_soa,
        prep,
        chain,
        primary_hit_out,
        cutoff_primary,
    );
    ChainTally {
        sum,
        pruned,
        capped,
    }
}

/// The chain itself: its radiance, the branches the cutoff dropped and the weight the depth cap
/// dropped.
fn run_chain(
    scene: &FrameScene<'_>,
    tools: &PreparedTools,
    plane_soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    chain: ChainStart,
    mut primary_hit_out: Option<&mut Option<HitRecord>>,
    cutoff_primary: ChainCutoff,
) -> (Vec3, u32, Vec3) {
    let ChainStart {
        camera_ray,
        n,
        observer,
    } = chain;
    let ChainCutoff { cutoff, primary } = cutoff_primary;
    if let Some(out) = primary_hit_out.as_deref_mut() {
        *out = None;
    }
    let mut sum = Vec3::ZERO;
    let mut work = Worklist::new(cutoff);
    work.push(Branch::camera(camera_ray), prep.max_depth);

    while let Some(mut branch) = work.pop() {
        // A caller-supplied result replaces only the camera ray's intersection; every
        // later branch intersects here.
        let hit = primary.filter(|_| branch.primary).unwrap_or_else(|| {
            #[cfg(test)]
            {
                if branch.primary {
                    PRIMARY_INTERSECTIONS.with(|count| count.set(count.get() + 1));
                }
            }
            first_hit(scene, tools, plane_soa, branch.ray)
        });
        let Some((hit, entering)) = hit else {
            // A miss resolves through `resolve_escape`: the lit environment, or a glossy tray's
            // reflection.
            resolve_escape(&mut work, &mut sum, prep, branch, observer);
            continue;
        };
        if branch.primary
            && let Some(out) = primary_hit_out.as_deref_mut()
        {
            *out = Some(hit);
        }
        // At close CSG boundaries the restart offset may cross another face.
        // The intersection's side is authoritative for this entire segment.
        if let Some(entering) = entering {
            branch.inside = !entering;
        }
        if branch.inside {
            branch.length += hit.t;
            let transmission = if let Some(zoned) = &prep.zoned {
                let end = scale_add(branch.ray.dir, hit.t, branch.ray.origin);
                let segment = zoned.segment(branch.ray.origin, end, branch.ray.dir, hit.t);
                branch.zones.add(&segment);
                zoned.transmission(&branch.zones)
            } else {
                branch.axial += prep.absorption.axial(branch.ray.dir, hit.t);
                prep.absorption.transmission(branch.length, branch.axial)
            };
            branch.weight = transmission * branch.fresnel;
        }
        if matches!(
            scene.facet_finishes.get(hit.facet_idx),
            Some(FacetFinish::Frosted)
        ) {
            sum += branch.weight * prep.frost.get(hit.facet_idx).copied().unwrap_or(Vec3::ZERO);
            continue;
        }
        let point = scale_add(branch.ray.dir, hit.t, branch.ray.origin);
        let normal = if branch.inside {
            -hit.normal
        } else {
            hit.normal
        };
        split_at_surface(
            &mut work,
            &mut sum,
            prep,
            tools,
            branch,
            SurfacePoint { point, normal },
            ChainViewer { observer, n },
        );
    }
    (sum, work.pruned, work.capped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geometry::tool::ToolPrimitive, optics::raytracer::environment::TrayMirror};

    #[test]
    fn cavity_overflow_preserves_the_continuation_and_resolves_the_leaf() {
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, Vec3::new(0.3, 0.7, 0.9), 64, 1);
        let ray = Ray {
            origin: Vec3::ZERO,
            dir: Vec3::Z,
        };
        let branch = Branch {
            inside: true,
            depth: 1,
            primary: false,
            ..Branch::camera(ray)
        };
        let mut work = Worklist::new(CUTOFF);
        for _ in 0..WORKLIST_CAPACITY - 1 {
            work.push(branch, prep.max_depth);
        }
        let tools = PreparedTools::new(&[ToolPrimitive::ball(Vec3::ZERO, 0.2)]);
        let mut sum = Vec3::ZERO;
        let leaf = branch.child(ray, 0.25, false, 2);
        emit_outside(&mut work, &mut sum, &prep, &tools, leaf, Vec3::NEG_Z);
        assert_eq!(work.len, WORKLIST_CAPACITY - 1);
        assert!((sum - Vec3::new(0.3, 0.7, 0.9) * 0.25).abs().max_element() < 1e-7);
        work.push(branch, prep.max_depth);
        assert_eq!(work.len, WORKLIST_CAPACITY);
        assert!(work.pop().expect("continuation").inside);
    }

    fn escaping_leaf() -> Branch {
        let ray = Ray {
            origin: Vec3::new(0.0, 1.0, 0.0),
            dir: Vec3::new(0.3, -1.0, 0.1).normalize(),
        };
        Branch {
            depth: 1,
            primary: false,
            ..Branch::camera(ray)
        }
    }

    /// An escaping leaf past the bounce cap resolves against the environment for a stone
    /// with tools, as it does for a convex stone, instead of being discarded by the push.
    #[test]
    fn a_leaf_past_the_depth_cap_resolves_for_a_stone_with_tools() {
        let color = Vec3::new(0.3, 0.7, 0.9);
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, color, 4, 1);
        let tools = PreparedTools::new(&[ToolPrimitive::ball(Vec3::ZERO, 0.2)]);
        let leaf = Branch {
            depth: prep.max_depth + 1,
            ..escaping_leaf()
        };
        let mut work = Worklist::new(CUTOFF);
        let mut sum = Vec3::ZERO;
        emit_outside(&mut work, &mut sum, &prep, &tools, leaf, Vec3::Y);
        // The push would discard it; the environment radiance is accounted for instead.
        assert_eq!(work.len, 0);
        assert!((sum - color).abs().max_element() < 1e-6, "{sum:?}");
    }

    /// An escaping leaf under the weight cutoff resolves against
    /// the environment with or without tools.
    #[test]
    fn a_leaf_under_the_cutoff_resolves_for_a_stone_with_tools() {
        let color = Vec3::new(0.3, 0.7, 0.9);
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, color, 64, 1);
        let tools = PreparedTools::new(&[ToolPrimitive::ball(Vec3::ZERO, 0.2)]);
        let faint = Branch {
            weight: Vec3::splat(CUTOFF * 0.5),
            ..escaping_leaf()
        };
        let mut work = Worklist::new(CUTOFF);
        let mut sum = Vec3::ZERO;
        emit_outside(&mut work, &mut sum, &prep, &tools, faint, Vec3::Y);
        assert_eq!(work.len, 0);
        assert_eq!(work.pruned, 0);
        let mut bare_work = Worklist::new(CUTOFF);
        let mut bare = Vec3::ZERO;
        emit_outside(
            &mut bare_work,
            &mut bare,
            &prep,
            &PreparedTools::new(&[]),
            faint,
            Vec3::Y,
        );
        assert_eq!(
            sum.to_array().map(f32::to_bits),
            bare.to_array().map(f32::to_bits)
        );
        assert!(sum.max_element() > 0.0, "the leaf's light is kept");
        // Premise: a leaf over the cutoff is pushed, so the tool branch is exercised.
        let strong = Branch {
            weight: Vec3::splat(CUTOFF * 2.0),
            ..escaping_leaf()
        };
        let mut work = Worklist::new(CUTOFF);
        let mut sum = Vec3::ZERO;
        emit_outside(&mut work, &mut sum, &prep, &tools, strong, Vec3::Y);
        assert_eq!(work.len, 1);
    }

    /// An escaping leaf under the weight cutoff resolves against
    /// the environment with or without tools; here the tray-reflected child is under it.
    #[test]
    fn a_tray_reflected_child_under_the_cutoff_resolves() {
        let mirror = TrayMirror::new(-1.0, 0.5).expect("mirror");
        let color = Vec3::new(0.3, 0.7, 0.9);
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, color, 64, 1);
        let prep = WhittedPrep {
            env: prep.env.with_mirror(Some(mirror)),
            ..prep
        };
        let leaf = escaping_leaf();
        assert!(mirror.hit(leaf.ray.origin, leaf.ray.dir).is_some());
        // The reflected child weighs the Fresnel share of a unit leaf: under a cutoff of 1.
        let mut work = Worklist::new(1.0);
        let mut sum = Vec3::ZERO;
        resolve_escape(&mut work, &mut sum, &prep, leaf, Vec3::Y);
        assert_eq!(work.len, 0);
        assert_eq!(work.pruned, 0);
        assert!((sum - color).abs().max_element() < 1e-6, "{sum:?}");
    }

    #[test]
    fn a_floor_bound_leaf_pushes_its_reflected_child_when_there_is_room() {
        let mirror = TrayMirror::new(-1.0, 0.5).expect("mirror");
        let color = Vec3::new(0.3, 0.7, 0.9);
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, color, 64, 1);
        let prep = WhittedPrep {
            env: prep.env.with_mirror(Some(mirror)),
            ..prep
        };
        let leaf = escaping_leaf();
        let floor = mirror.hit(leaf.ray.origin, leaf.ray.dir).expect("floor");
        let mut work = Worklist::new(0.0);
        let mut sum = Vec3::ZERO;
        resolve_escape(&mut work, &mut sum, &prep, leaf, Vec3::Y);
        assert_eq!(work.len, 1);
        let child = work.pop().expect("child");
        assert_eq!(child.depth, 2);
        assert!(!child.inside && !child.primary);
        assert!(
            (child.weight - Vec3::splat(floor.fresnel))
                .abs()
                .max_element()
                < 1e-7
        );
        assert!(child.ray.dir.y > 0.0);
        assert!((sum - color * (1.0 - floor.fresnel)).abs().max_element() < 1e-6);
    }

    #[test]
    fn a_stone_with_tools_pushes_a_floor_bound_leaf_unchanged() {
        let mirror = TrayMirror::new(-1.0, 0.5).expect("mirror");
        let color = Vec3::new(0.3, 0.7, 0.9);
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, color, 64, 1);
        let prep = WhittedPrep {
            env: prep.env.with_mirror(Some(mirror)),
            ..prep
        };
        let leaf = escaping_leaf();
        assert!(mirror.hit(leaf.ray.origin, leaf.ray.dir).is_some());
        let tools = PreparedTools::new(&[ToolPrimitive::ball(Vec3::ZERO, 0.2)]);
        let mut work = Worklist::new(0.0);
        let mut sum = Vec3::ZERO;
        emit_outside(&mut work, &mut sum, &prep, &tools, leaf, Vec3::Y);
        // The cavity may re-enter the stone first: nothing is resolved, the leaf waits.
        assert_eq!(work.len, 1);
        assert_eq!(sum, Vec3::ZERO);
        let pushed = work.pop().expect("leaf");
        assert_eq!(pushed.ray.dir, leaf.ray.dir);
        assert_eq!(pushed.depth, leaf.depth);
        assert_eq!(pushed.weight, leaf.weight);
    }

    #[test]
    fn a_reflected_child_past_the_depth_cap_resolves_instead_of_dropping() {
        let mirror = TrayMirror::new(-1.0, 0.5).expect("mirror");
        let color = Vec3::new(0.3, 0.7, 0.9);
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, color, 64, 1);
        let prep = WhittedPrep {
            env: prep.env.with_mirror(Some(mirror)),
            ..prep
        };
        let leaf = Branch {
            depth: prep.max_depth,
            ..escaping_leaf()
        };
        let mut work = Worklist::new(0.0);
        let mut sum = Vec3::ZERO;
        resolve_escape(&mut work, &mut sum, &prep, leaf, Vec3::Y);
        // The child would sit one past the cap: it resolves as the environment, so the paper
        // and the mirror share together are the whole leaf.
        assert_eq!(work.len, 0);
        assert!((sum - color).abs().max_element() < 1e-6, "{sum:?}");
    }

    #[test]
    fn a_full_worklist_resolves_the_reflected_leaf_instead_of_dropping_it() {
        let mirror = TrayMirror::new(-1.0, 0.5).expect("mirror");
        let color = Vec3::new(0.3, 0.7, 0.9);
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, color, 64, 1);
        let prep = WhittedPrep {
            env: prep.env.with_mirror(Some(mirror)),
            ..prep
        };
        let leaf = escaping_leaf();
        let held = Branch {
            inside: true,
            ..leaf
        };
        let mut work = Worklist::new(0.0);
        for _ in 0..WORKLIST_CAPACITY - 1 {
            work.push(held, prep.max_depth);
        }
        let mut sum = Vec3::ZERO;
        resolve_escape(&mut work, &mut sum, &prep, leaf, Vec3::Y);
        // The last slot stays free, and the whole radiance (paper plus mirror) is accounted
        // for: a constant environment makes the two terms add up to the leaf's weight.
        assert_eq!(work.len, WORKLIST_CAPACITY - 1);
        assert!((sum - color).abs().max_element() < 1e-6, "{sum:?}");
    }
}
