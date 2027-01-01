//! An independent derivation of the cut-so-far meets, by brute force.
//!
//! The cutting sheet's rows are the words of [`Design::cut_meets`], so a test that compares the
//! sheet with `cut_meets` of the same code cannot see a wrong meet. This file recomputes the
//! rules of the module docs without the solid mesher, the kept solids or the walk: the stone cut
//! so far is the set of planes of the earlier tiers and the preform, its corners are the points
//! where three of those planes meet and no other plane cuts them off, and a corner is a target
//! when no preform plane passes through it. Only `glam` vectors and matrices are used.

use super::{CutMeet, CutMeetAnchor, MEET_TOLERANCE_FRACTION};
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta, TierRef},
    preform::{PreformShape, PreformSpec},
    templates::TEMPLATES,
};
use glam::{DMat3, DVec3, Vec3};
use pleochroma::{
    cast::f64_to_f32,
    geometry::meet_solver::{MeetConstraint, SolvedTier},
};
use std::{collections::BTreeSet, f32::consts::PI};

/// A plane as `(outward normal, offset)` and the tier that owns it (`None`: the preform).
type Tagged = (DVec3, f64, Option<usize>);

/// A corner of the stone cut so far.
struct Corner {
    /// Where it is.
    point: DVec3,
    /// The tiers owning a plane through it.
    tiers: BTreeSet<usize>,
    /// Whether a preform plane passes through it.
    on_preform: bool,
}

/// What the oracle says of one flat tier.
#[derive(Debug, Clone, PartialEq)]
enum Oracle {
    /// The stone cut so far has no target (or the tier has no facet).
    NoTargets,
    /// Every facet passes through a target: the tiers owning the planes at those targets.
    Meets(BTreeSet<usize>),
    /// Some facet passes through none: the largest distance from a facet to its nearest target.
    Floats(f64),
}

/// The finished stone as the oracle sees it.
struct Stone {
    /// The preform's planes.
    preform: Vec<(DVec3, f64)>,
    /// Per tier, its facet planes.
    facets: Vec<Vec<(DVec3, f64)>>,
    /// The flat tiers in cutting order.
    order: Vec<usize>,
    /// The largest extent of the finished stone's corners.
    size: f64,
}

/// The point where three planes meet, when they are not (nearly) dependent.
fn intersection(a: &Tagged, b: &Tagged, c: &Tagged) -> Option<DVec3> {
    let rows = DMat3::from_cols(a.0, b.0, c.0).transpose();
    if rows.determinant().abs() <= 1e-9 {
        return None;
    }
    Some(rows.inverse() * DVec3::new(a.1, b.1, c.1))
}

/// The corner at `point`: the tiers and the preform planes through it, within `incident`.
fn corner_at(planes: &[Tagged], point: DVec3, incident: f64) -> Corner {
    let mut corner = Corner {
        point,
        tiers: BTreeSet::new(),
        on_preform: false,
    };
    for &(normal, offset, owner) in planes {
        if (normal.dot(point) - offset).abs() <= incident {
            match owner {
                Some(tier) => {
                    corner.tiers.insert(tier);
                }
                None => corner.on_preform = true,
            }
        }
    }
    corner
}

/// Every corner of the solid bounded by `planes`, found from every triple of planes: a point is
/// kept when it lies inside every plane (within `1e-9 * size`), and points within `1e-6 * size`
/// are one corner.
fn corners(planes: &[Tagged], size: f64) -> Vec<Corner> {
    let inside = 1e-9 * size;
    let incident = 1e-6 * size;
    let mut found: Vec<Corner> = Vec::new();
    for (i, a) in planes.iter().enumerate() {
        for (j, b) in planes.iter().enumerate().skip(i + 1) {
            for c in planes.iter().skip(j + 1) {
                let Some(point) = intersection(a, b, c) else {
                    continue;
                };
                if !planes
                    .iter()
                    .all(|&(normal, offset, _)| normal.dot(point) - offset <= inside)
                {
                    continue;
                }
                let corner = corner_at(planes, point, incident);
                match found
                    .iter_mut()
                    .find(|other| other.point.distance(point) <= incident)
                {
                    Some(other) => {
                        other.tiers.extend(corner.tiers);
                        other.on_preform |= corner.on_preform;
                    }
                    None => found.push(corner),
                }
            }
        }
    }
    found
}

/// The preform's planes by their own definition: a block's four walls, or the tangent prism of a
/// cylinder's ellipse, and the top and bottom shifted by the design's preform offset.
fn preform_planes(design: &Design) -> Vec<(DVec3, f64)> {
    let spec = &design.preform;
    let half_length = spec.half_width * spec.length_over_width;
    let half_depth = spec.depth * 0.5;
    let mut planes = match &spec.shape {
        PreformShape::Block => vec![
            (DVec3::X, spec.half_width),
            (DVec3::NEG_X, spec.half_width),
            (DVec3::Z, half_length),
            (DVec3::NEG_Z, half_length),
        ],
        PreformShape::Cylinder { sides } => {
            let sides = u16::try_from((*sides).clamp(3, 720)).expect("at most 720 walls");
            (0..sides)
                .map(|wall| {
                    let phi = std::f64::consts::TAU * f64::from(wall) / f64::from(sides);
                    let (sin_phi, cos_phi) = phi.sin_cos();
                    let reach = (spec.half_width * cos_phi).hypot(half_length * sin_phi);
                    (DVec3::new(cos_phi, 0.0, sin_phi), reach)
                })
                .collect()
        }
        PreformShape::Planes(_) => panic!("the oracle knows block and cylinder preforms only"),
    };
    planes.push((DVec3::Y, half_depth + design.preform_y_offset));
    planes.push((DVec3::NEG_Y, half_depth - design.preform_y_offset));
    planes
}

/// The `f32` planes (unit normal, `d` in `n . x + d <= 0`) a tier cuts, before duplicates go: one
/// per index on the gear, or one plane for a tier without indices. A crown tier (positive angle,
/// or an unsigned zero) has its normal up, a pavilion tier down.
fn raw_planes(tier: &ConstraintTier, mast: f64, teeth: f32, offset: f32) -> Vec<(Vec3, f32)> {
    let angle = tier.angle_deg;
    let crown = angle > 0.0 || (angle == 0.0 && !angle.is_sign_negative());
    let theta = f64_to_f32(angle.abs()).to_radians();
    let (sin_theta, cos_theta) = theta.sin_cos();
    let up = if crown { cos_theta } else { -cos_theta };
    let d = -f64_to_f32(mast.abs());
    if tier.indices.is_empty() {
        return vec![(Vec3::new(0.0, up, sin_theta).normalize(), d)];
    }
    tier.indices
        .iter()
        .map(|&index| {
            let phi = 2.0 * PI * (f64_to_f32(index) + offset) / teeth;
            let (sin_phi, cos_phi) = phi.sin_cos();
            let normal = Vec3::new(sin_theta * cos_phi, up, sin_theta * sin_phi);
            (normal.normalize(), d)
        })
        .collect()
}

/// Whether a plane repeats a kept one: the normals within `1 - cos <= 2e-7` and the offsets
/// within 1/2048 of the larger offset (at least 1), the rule the schedule's planes are made
/// distinct by.
fn repeats(kept: &(Vec3, f32), plane: &(Vec3, f32)) -> bool {
    let (a, b) = (
        kept.0.as_dvec3().normalize(),
        plane.0.as_dvec3().normalize(),
    );
    let scale = kept.1.abs().max(plane.1.abs()).max(1.0);
    1.0 - a.dot(b) <= 2e-7 && (kept.1 - plane.1).abs() <= scale / 2048.0
}

/// Every tier's facet planes as `(outward normal, offset)`, built from the solved masts, the
/// tiers' angles and indices and the design's index gear; a facet that repeats an earlier kept
/// plane is dropped.
fn facet_planes(design: &Design, solved: &[SolvedTier]) -> Vec<Vec<(DVec3, f64)>> {
    assert!(
        (0..design.tiers.len()).all(|tier| design
            .cheater_offset_deg(tier)
            .is_none_or(|o| o.abs() <= 0.0)),
        "the oracle takes no cheater offsets"
    );
    let teeth = u16::try_from(design.meta.gear_teeth.unsigned_abs().max(1)).expect("a gear");
    let teeth = f32::from(teeth);
    let offset = f64_to_f32(design.meta.gear_index_offset);
    let mut kept: Vec<(Vec3, f32)> = Vec::new();
    let mut per_tier = Vec::new();
    for (tier, held) in design.tiers.iter().zip(solved) {
        let mut mine = Vec::new();
        for plane in raw_planes(tier, held.mast, teeth, offset) {
            if kept.iter().any(|earlier| repeats(earlier, &plane)) {
                continue;
            }
            mine.push((plane.0.as_dvec3(), -f64::from(plane.1)));
            kept.push(plane);
        }
        per_tier.push(mine);
    }
    per_tier
}

/// The oracle's view of a design's finished stone: its planes by owner, the cutting order and
/// the size (computed from the corners of all planes). The planes are derived here from the
/// design's preform and the solved masts, not taken from the code under test.
fn stone_of(design: &Design, solved: &[SolvedTier]) -> Stone {
    let preform = preform_planes(design);
    let facets = facet_planes(design, solved);
    let order: Vec<usize> = design
        .cutting_order()
        .into_iter()
        .filter_map(|tier_ref| match tier_ref {
            TierRef::Flat(tier) => Some(tier),
            TierRef::Concave(_) => None,
        })
        .collect();
    let mut tagged: Vec<Tagged> = preform.iter().map(|&(n, d)| (n, d, None)).collect();
    for (tier, planes) in facets.iter().enumerate() {
        tagged.extend(planes.iter().map(|&(n, d)| (n, d, Some(tier))));
    }
    let all = corners(&tagged, 1.0);
    let lo = all.iter().fold(DVec3::splat(f64::INFINITY), |lo, corner| {
        lo.min(corner.point)
    });
    let hi = all
        .iter()
        .fold(DVec3::splat(f64::NEG_INFINITY), |hi, corner| {
            hi.max(corner.point)
        });
    let extent = (hi - lo).max_element();
    let size = if extent.is_finite() && extent > 0.0 {
        extent
    } else {
        1.0
    };
    Stone {
        preform,
        facets,
        order,
        size,
    }
}

/// The corners of the stone cut before the tier at `position` of the cutting order: the preform
/// and the facets of the tiers before it.
fn corners_before(stone: &Stone, position: usize) -> Vec<Corner> {
    let mut planes: Vec<Tagged> = stone.preform.iter().map(|&(n, d)| (n, d, None)).collect();
    for &tier in stone.order.iter().take(position) {
        if let Some(facets) = stone.facets.get(tier) {
            planes.extend(facets.iter().map(|&(n, d)| (n, d, Some(tier))));
        }
    }
    corners(&planes, stone.size)
}

/// How the `facets` of a tier reach the `targets` of the stone cut before it.
fn judge(facets: &[(DVec3, f64)], targets: &[&Corner], size: f64) -> Oracle {
    if targets.is_empty() || facets.is_empty() {
        return Oracle::NoTargets;
    }
    let tolerance = MEET_TOLERANCE_FRACTION * size;
    let mut worst = 0.0_f64;
    let mut met: BTreeSet<usize> = BTreeSet::new();
    for &(normal, offset) in facets {
        let mut nearest = f64::INFINITY;
        for target in targets {
            let distance = (normal.dot(target.point) - offset).abs();
            nearest = nearest.min(distance);
            if distance <= tolerance {
                met.extend(target.tiers.iter().copied());
            }
        }
        worst = worst.max(nearest);
    }
    if worst > tolerance {
        Oracle::Floats(worst)
    } else {
        Oracle::Meets(met)
    }
}

/// The oracle's answer for every tier of `stone`, by tier index.
fn oracle_of(stone: &Stone, tier_count: usize) -> Vec<Oracle> {
    let mut answer = vec![Oracle::NoTargets; tier_count];
    for (position, &tier) in stone.order.iter().enumerate() {
        let before = corners_before(stone, position);
        let targets: Vec<&Corner> = before.iter().filter(|c| !c.on_preform).collect();
        let facets = stone.facets.get(tier).map_or(&[][..], Vec::as_slice);
        if let Some(slot) = answer.get_mut(tier) {
            *slot = judge(facets, &targets, stone.size);
        }
    }
    answer
}

/// The oracle of a design: one [`Oracle`] per flat tier, by tier index.
fn oracle(design: &Design, solved: &[SolvedTier]) -> Vec<Oracle> {
    oracle_of(&stone_of(design, solved), design.tiers.len())
}

/// What one tier's comparison came to.
enum Compared {
    /// Code and oracle agreed on a meet.
    Meets,
    /// Code and oracle agreed on something else (floating, nothing to meet).
    Agreed,
    /// An anchor of rules 1 to 4 or the precedence: the oracle has no claim on it.
    Skipped,
}

/// Compares the code's meet of one tier with the oracle's, panicking on a disagreement.
fn compare(name: &str, tier: usize, code: &CutMeet, expected: &Oracle, size: f64) -> Compared {
    let at = format!("{name}, tier {tier}: code {code:?}, oracle {expected:?}");
    match (code, expected) {
        (CutMeet::Meets(list), Oracle::Meets(set)) => {
            assert!(!list.is_empty(), "{at}");
            assert!(list.iter().all(|t| set.contains(t)), "{at}");
            Compared::Meets
        }
        (CutMeet::Floats { miss, .. }, Oracle::Floats(oracle_miss)) => {
            assert!((miss - oracle_miss).abs() <= 1e-9 * size, "{at}");
            Compared::Agreed
        }
        (
            CutMeet::Anchor(CutMeetAnchor::SetGirdleLine | CutMeetAnchor::NothingToMeet),
            Oracle::NoTargets,
        ) => Compared::Agreed,
        (
            CutMeet::Anchor(CutMeetAnchor::SetGirdleLine | CutMeetAnchor::NothingToMeet)
            | CutMeet::Meets(_)
            | CutMeet::Floats { .. },
            _,
        ) => panic!("{at}"),
        (CutMeet::Anchor(_), _) => Compared::Skipped,
    }
}

/// On every Standard Round Brilliant template, the code's meet of each tier agrees with a
/// brute-force stone built from plane triples. A `Meets` list is a non-empty subset of the tiers
/// at the oracle's targets, a `Floats` miss is the oracle's to 1e-9 of the size, the two anchors
/// that say "no point yet" need an oracle with no target, and the size is the same. The anchors
/// of rules 1 to 4 and the precedence are skipped (and counted); each template must still have
/// compared at least one tier as a meet, so a mutation that reads the finished stone, counts
/// preform corners as targets or skips a facet shows as a disagreement.
#[test]
fn the_round_brilliant_meets_agree_with_a_brute_force_stone() {
    let mut templates = 0;
    for spec in TEMPLATES
        .iter()
        .filter(|spec| spec.name.starts_with("Standard Round Brilliant"))
    {
        templates += 1;
        let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
        let solved = design.solve().expect("every template tier is pinned");
        let meets = design.cut_meets(&solved).expect("the stone closes");
        let stone = stone_of(&design, &solved);
        assert!(
            (meets.size - stone.size).abs() <= 1e-9,
            "{}: size {} against the oracle's {}",
            spec.name,
            meets.size,
            stone.size
        );
        let expected = oracle_of(&stone, design.tiers.len());
        let (mut as_meets, mut skipped) = (0, 0);
        for (tier, code) in meets.tiers.iter().enumerate() {
            match compare(spec.name, tier, code, &expected[tier], stone.size) {
                Compared::Meets => as_meets += 1,
                Compared::Skipped => skipped += 1,
                Compared::Agreed => {}
            }
        }
        assert!(
            as_meets >= 1,
            "{}: no tier compared as a meet ({skipped} anchors skipped)",
            spec.name
        );
    }
    assert!(
        templates >= 1,
        "the templates hold a Standard Round Brilliant"
    );
}

/// A tier of the small explicit-depth stone below.
fn tier(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_owned(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A small explicit-depth stone cut girdle first: 8 girdle facets, 8 pavilion mains meeting in
/// one point, 8 crown mains and the table (tiers 0 to 3).
fn pointed_design() -> Design {
    const MAINS: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![
            tier("Girdle", 90.0, &MAINS, 1.0),
            tier("Pavilion Main", -41.0, &MAINS, 0.67),
            tier("Crown Main", 34.5, &MAINS, 0.59),
            tier("Table", 0.0, &[], 0.32),
        ],
    )
}

/// The oracle tells a corner of the preform from a target. Before the crown mains the
/// stone is the preform block with the girdle and the pavilion cut into it: the corners where
/// the girdle meets the block's top are where the rough happens to end, no target, and the
/// pavilion apex, on the axis and formed by the pavilion tier alone, is a target. Every target
/// is formed by the girdle and pavilion tiers only. Mutations this catches: a meet read against
/// the finished stone (the crown's tier among the forming tiers), preform corners counted as
/// targets, a facet skipped.
#[test]
fn the_oracle_tells_a_preform_corner_from_a_target() {
    const GIRDLE: usize = 0;
    const PAVILION: usize = 1;
    const CROWN: usize = 2;
    let design = pointed_design();
    let solved = design.solve().expect("every tier is pinned");
    let stone = stone_of(&design, &solved);
    let position = stone
        .order
        .iter()
        .position(|&tier| tier == CROWN)
        .expect("the crown mains are cut");
    let before = corners_before(&stone, position);
    assert!(
        before.iter().any(|corner| corner.on_preform),
        "the preform's own corners are on the stone"
    );
    let targets: Vec<&Corner> = before.iter().filter(|c| !c.on_preform).collect();
    let on_axis = 1e-6 * stone.size;
    let apexes: Vec<&&Corner> = targets
        .iter()
        .filter(|target| target.point.x.hypot(target.point.z) <= on_axis)
        .collect();
    assert_eq!(apexes.len(), 1, "one target on the axis");
    assert_eq!(apexes[0].tiers, BTreeSet::from([PAVILION]));
    for target in &targets {
        assert!(
            target.tiers.iter().all(|&t| t == GIRDLE || t == PAVILION),
            "target {:?} is formed by {:?}",
            target.point,
            target.tiers
        );
    }
    // The first tier of the cutting order has no target: the preform's corners do not count.
    let answer = oracle(&design, &solved);
    let first = *stone.order.first().expect("a cutting order");
    assert_eq!(answer.get(first), Some(&Oracle::NoTargets));
}
