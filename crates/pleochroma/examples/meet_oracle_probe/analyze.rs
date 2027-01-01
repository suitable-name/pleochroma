//! The core per-design oracle measurement.
//!
//! For every tier, pins every other tier at its recorded mast and asks whether the tier's own
//! recorded mast is realized as a vertex of the arrangement of the other tiers' planes. Also
//! runs the incremental and global-solve ceiling experiments, which `main.rs` documents; those
//! live in `ceilings.rs`.

use glam::DVec3;
use pleochroma::geometry::brep::{DistinctCorner, distinct_corners_checked};
use pleochroma_formats::asc::{self, AscSchedule, MeetInstruction};

use crate::{
    candidates::{arrangement_planes, enumerate_candidates, group_levels, side_and_normals},
    ceilings::{compare_with_solver, global_solve_errors, mark_reachability},
    types::{
        AscRow, Cand, DesignResult, DesignStatus, EPS_INCIDENT, LEVEL_TOL, MATCH_REL, MAX_PLANES,
        MIN_DET, Plane, TierStats,
    },
};

/// One design prepared for analysis: its schedule, facet normals, recorded masts and anchors.
pub struct Design<'a> {
    /// The parsed schedule.
    pub schedule: &'a AscSchedule,
    /// Facet normals per tier, one per index instance.
    pub normals: Vec<Vec<DVec3>>,
    /// Absolute recorded mast per tier.
    pub masts: Vec<f64>,
    /// Scale anchors (stated, or bootstrapped per block): not meet-derived.
    pub is_anchor: Vec<bool>,
    planes: Vec<Plane>,
}

impl Design<'_> {
    /// Number of tiers.
    pub const fn tier_count(&self) -> usize {
        self.masts.len()
    }

    /// Whether a plane of `tier` passes through `vertex` at the tier's recorded mast.
    pub fn is_incident(&self, tier: usize, vertex: DVec3) -> bool {
        self.normals[tier]
            .iter()
            .any(|&normal| (normal.dot(vertex) - self.masts[tier]).abs() < EPS_INCIDENT)
    }
}

/// One vertex that realizes a tier's recorded mast, with every plane through it.
#[derive(Clone)]
pub struct Realizing {
    /// The vertex position.
    pub position: DVec3,
    /// The incident (tier, instance) pairs.
    pub incident: Vec<(usize, usize)>,
}

/// Runs the full oracle analysis for one design.
pub fn analyze_one(row: &AscRow) -> DesignResult {
    let mut out = DesignResult::default();
    let text = String::from_utf8_lossy(&row.content);
    let Ok(schedule) = asc::parse_asc(&text) else {
        return out;
    };
    let (design, cands) = match prepare(&schedule) {
        Ok(prepared) => prepared,
        Err(status) => {
            out.status = status;
            return out;
        }
    };
    out.status = DesignStatus::Analyzed;

    let halfspaces: Vec<_> = design
        .planes
        .iter()
        .map(|plane| (plane.n, plane.m))
        .collect();
    let corners = match distinct_corners_checked(&halfspaces) {
        Ok(corners) => corners,
        Err(error) => {
            out.corner_error = Some(error);
            Vec::new()
        }
    };
    let (mut tier_stats, realizing) = score_tiers(&design, &cands, &corners);
    mark_reachability(&design, &mut tier_stats, &realizing, &mut out);
    global_solve_errors(&design, &mut tier_stats, &realizing);
    compare_with_solver(&design, &mut out);
    out.tiers = tier_stats;
    out
}

/// Builds the plane arrangement of a parsed schedule, or says why the design cannot be analysed.
fn prepare(schedule: &AscSchedule) -> Result<(Design<'_>, Vec<Cand>), DesignStatus> {
    if schedule.tiers.is_empty() {
        return Err(DesignStatus::Degenerate);
    }
    let (_is_crown, normals) = side_and_normals(schedule);
    let masts: Vec<f64> = schedule.tiers.iter().map(|tier| tier.mast.abs()).collect();
    if masts.iter().any(|mast| !mast.is_finite())
        || normals.iter().flatten().any(|normal| !normal.is_finite())
    {
        return Err(DesignStatus::Degenerate);
    }

    let planes = arrangement_planes(&normals, &masts);
    if planes.len() > MAX_PLANES {
        return Err(DesignStatus::TooBig);
    }
    let cands = enumerate_candidates(&planes, 6);
    if cands.is_empty() {
        return Err(DesignStatus::Degenerate);
    }
    let is_anchor = scale_anchors(schedule, &normals);
    Ok((
        Design {
            schedule,
            normals,
            masts,
            is_anchor,
            planes,
        },
        cands,
    ))
}

/// Scale anchors (not meet-derived): the classification of `meet_tier_inputs_from_asc`.
///
/// Per-block anchors: the crown (normal.y > 0), pavilion (normal.y < 0) and girdle
/// (normal.y ~ 0) blocks each float as a unit, since a uniform y-shift of one block keeps
/// every vertex incidence. Each block present needs one anchor, so the first tier of a
/// block without a stated anchor is bootstrapped.
fn scale_anchors(schedule: &AscSchedule, normals: &[Vec<DVec3>]) -> Vec<bool> {
    let mut is_anchor: Vec<bool> = schedule
        .tiers
        .iter()
        .map(|tier| {
            matches!(
                tier.meet_instruction(),
                Some(MeetInstruction::ScaleReference | MeetInstruction::LevelGirdle)
            )
        })
        .collect();
    for in_block in [
        |height: f64| height > 1e-6,        // crown
        |height: f64| height < -1e-6,       // pavilion
        |height: f64| height.abs() <= 1e-6, // girdle
    ] {
        let members: Vec<usize> = normals
            .iter()
            .enumerate()
            .filter(|(_, tier_normals)| in_block(tier_normals[0].y))
            .map(|(tier, _)| tier)
            .collect();
        if !members.is_empty() && !members.iter().any(|&tier| is_anchor[tier]) {
            is_anchor[members[0]] = true;
        }
    }
    is_anchor
}

/// The per-tier statistics and, per tier, the vertices that realize its recorded mast.
fn score_tiers(
    design: &Design<'_>,
    cands: &[Cand],
    corners: &[DistinctCorner],
) -> (Vec<TierStats>, Vec<Vec<Realizing>>) {
    let mut stats = Vec::with_capacity(design.tier_count());
    let mut realizing = Vec::with_capacity(design.tier_count());
    for tier in 0..design.tier_count() {
        let (tier_stats, tier_realizing) = score_tier(design, cands, corners, tier);
        stats.push(tier_stats);
        realizing.push(tier_realizing);
    }
    (stats, realizing)
}

/// Relative error of the value nearest to `mast`.
fn nearest_rel_err(vals: &[f64], mast: f64) -> f64 {
    vals.iter()
        .map(|&val| (val - mast).abs() / mast)
        .fold(f64::INFINITY, f64::min)
}

/// Statistics of one tier, and the vertices realizing its recorded mast.
///
/// Covers the errors, the levels and ranks, the deepest safe cut, the named references and the
/// selection rules.
fn score_tier(
    design: &Design<'_>,
    cands: &[Cand],
    corners: &[DistinctCorner],
    tier: usize,
) -> (TierStats, Vec<Realizing>) {
    let mut stats = TierStats::default();
    let mast = design.masts[tier];
    if design.is_anchor[tier] || !mast.is_finite() || mast < 1e-6 {
        return (stats, Vec::new());
    }
    stats.scored = true;

    // Candidates usable for this tier: none of the forming planes owned by it, and the vertex
    // violates at most this tier.
    let usable: Vec<&Cand> = cands
        .iter()
        .filter(|cand| {
            !cand.owners.contains(&tier) && (cand.violated.is_none() || cand.violated == Some(tier))
        })
        .collect();
    if usable.is_empty() {
        stats.err0 = f64::INFINITY;
        stats.err_worst = f64::INFINITY;
        return (stats, Vec::new());
    }

    // Per-instance value lists.
    let inst_vals: Vec<Vec<f64>> = design.normals[tier]
        .iter()
        .map(|&normal| usable.iter().map(|cand| normal.dot(cand.v)).collect())
        .collect();
    stats.err0 = nearest_rel_err(&inst_vals[0], mast);
    stats.err_worst = inst_vals
        .iter()
        .map(|vals| nearest_rel_err(vals, mast))
        .fold(0.0_f64, f64::max);

    let levels0 = group_levels(inst_vals[0].clone());
    fill_levels_and_ranks(&mut stats, (&inst_vals, &levels0), mast);
    stats.deepest_safe_rank = deepest_safe_rank(
        &design.planes,
        &design.normals[tier],
        tier,
        corners,
        &levels0,
    );
    let resolved_refs = named_references(design, tier, &usable, &mut stats);
    let rules = RuleInputs {
        usable: &usable,
        vals0: &inst_vals[0],
        levels0: &levels0,
        resolved_refs: &resolved_refs,
    };
    selection_rules(&mut stats, design, tier, &rules);
    let realizing = realizing_vertices(design, &usable, &inst_vals[0], tier);
    (stats, realizing)
}

/// Levels and rank of instance 0, and the symmetry-intersected rank.
///
/// The symmetry-intersected rank keeps the instance-0 levels that appear (within
/// `4 * LEVEL_TOL`) in every other instance's value list.
fn fill_levels_and_ranks(
    stats: &mut TierStats,
    (inst_vals, levels0): (&[Vec<f64>], &[f64]),
    mast: f64,
) {
    let matches_mast = |&level: &f64| (level - mast).abs() / mast < MATCH_REL;
    stats.n_levels = levels0.len();
    // The highest projection is over pre-cut witnesses feasible for the other tiers.
    // Repeating a witness at the same projection cannot change this maximum.
    let max_pre_cut = inst_vals[0]
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .reduce(f64::max);
    stats.tangency_ratio = tangency(max_pre_cut, mast);
    stats.rank = levels0.iter().position(matches_mast);
    if inst_vals.len() > 1 {
        let common: Vec<f64> = levels0
            .iter()
            .copied()
            .filter(|&level| {
                inst_vals[1..].iter().all(|vals| {
                    vals.iter()
                        .any(|&val| (val - level).abs() <= LEVEL_TOL * 4.0)
                })
            })
            .collect();
        stats.rank_sym = common.iter().position(matches_mast);
    } else {
        stats.rank_sym = stats.rank;
    }
}

fn tangency(projected: Option<f64>, mast: f64) -> Option<f64> {
    let ratio = projected? / mast;
    (mast > 0.0 && mast.is_finite() && ratio.is_finite()).then_some(ratio)
}

/// True when a corner can already be defined by an independent triple of other
/// real facet planes. Use the complete incidence of the welded component.
fn defined_without_tier(planes: &[Plane], corner: &DistinctCorner, tier: usize) -> bool {
    let normals: Vec<_> = corner
        .incident
        .iter()
        .filter_map(|&index| {
            let plane = planes[index];
            (plane.owner != tier && plane.owner != usize::MAX).then_some(plane.n)
        })
        .collect();
    for (first, &a) in normals.iter().enumerate() {
        for (second, &b) in normals.iter().enumerate().skip(first + 1) {
            let axis = a.cross(b);
            if normals[second + 1..]
                .iter()
                .any(|&c| axis.dot(c).abs() >= MIN_DET)
            {
                return true;
            }
        }
    }
    false
}

/// The deepest cut leaving three distinct preexisting corners on each other facet.
/// Incidence-only supports with fewer than three corners do not define a facet.
fn deepest_safe_rank(
    planes: &[Plane],
    normals: &[DVec3],
    tier: usize,
    corners: &[DistinctCorner],
    levels: &[f64],
) -> Option<usize> {
    let mut by_plane = vec![Vec::new(); planes.len()];
    let supported: Vec<_> = corners
        .iter()
        .map(|corner| defined_without_tier(planes, corner, tier))
        .collect();
    for (index, corner) in corners.iter().enumerate() {
        for &plane in &corner.incident {
            if planes[plane].owner != tier && planes[plane].owner != usize::MAX {
                by_plane[plane].push(index);
            }
        }
    }
    let facets: Vec<_> = by_plane
        .iter()
        .filter(|indices| indices.len() >= 3)
        .collect();
    if facets.is_empty() {
        return None;
    }
    let survives = |index: usize, level: f64| {
        supported[index]
            && normals
                .iter()
                .all(|&normal| normal.dot(corners[index].position) <= level + LEVEL_TOL)
    };
    levels
        .iter()
        .take_while(|&&level| {
            facets.iter().all(|indices| {
                indices
                    .iter()
                    .filter(|&&index| survives(index, level))
                    .take(3)
                    .count()
                    == 3
            })
        })
        .count()
        .checked_sub(1)
}

/// Resolves the stated meet names of a tier, and returns the resolved tier indices.
///
/// Names match exactly, first tier wins. Records how many resolved and the error restricted to
/// vertices incident to every resolved reference.
fn named_references(
    design: &Design<'_>,
    tier: usize,
    usable: &[&Cand],
    stats: &mut TierStats,
) -> Vec<usize> {
    let Some(MeetInstruction::Meet(names)) = design.schedule.tiers[tier].meet_instruction() else {
        return Vec::new();
    };
    let resolve = |name: &str| -> Option<usize> {
        design
            .schedule
            .tiers
            .iter()
            .position(|other| other.names().contains(&name))
    };
    let mut refs: Vec<usize> = names
        .iter()
        .filter_map(|name| resolve(name))
        .filter(|&other| other != tier)
        .collect();
    refs.sort_unstable();
    refs.dedup();
    stats.named_resolved = Some((refs.len(), names.len()));
    if !refs.is_empty() {
        let normal0 = design.normals[tier][0];
        let mast = design.masts[tier];
        let e4 = usable
            .iter()
            .filter(|cand| refs.iter().all(|&other| design.is_incident(other, cand.v)))
            .map(|cand| (normal0.dot(cand.v) - mast).abs() / mast)
            .fold(f64::INFINITY, f64::min);
        stats.e4_err = Some(e4);
    }
    refs
}

/// What the selection rules of one tier look at.
struct RuleInputs<'a> {
    usable: &'a [&'a Cand],
    /// Instance-0 value of every usable candidate.
    vals0: &'a [f64],
    levels0: &'a [f64],
    resolved_refs: &'a [usize],
}

/// Selection-rule experiments (all other tiers at truth).
///
/// Each rule picks a predicted mast; a hit is a prediction within `MATCH_REL` of the true mast.
fn selection_rules(
    stats: &mut TierStats,
    design: &Design<'_>,
    tier: usize,
    rules: &RuleInputs<'_>,
) {
    let mast = design.masts[tier];
    let RuleInputs {
        usable,
        vals0,
        levels0,
        resolved_refs,
    } = *rules;
    let hit = |pred: Option<f64>| pred.is_some_and(|pred| (pred - mast).abs() / mast < MATCH_REL);
    let on_level = move |head: f64| {
        usable
            .iter()
            .enumerate()
            .filter(move |(index, _)| (vals0[*index] - head).abs() <= LEVEL_TOL)
    };

    // Per-candidate degeneracy degree: number of distinct OTHER tiers with a plane through the
    // candidate vertex.
    let degrees: Vec<usize> = usable
        .iter()
        .map(|cand| {
            (0..design.tier_count())
                .filter(|&other| other != tier && design.is_incident(other, cand.v))
                .count()
        })
        .collect();
    // Per-level max degree, over the first few levels.
    let level_degree: Vec<usize> = levels0
        .iter()
        .map(|&head| {
            on_level(head)
                .map(|(index, _)| degrees[index])
                .max()
                .unwrap_or(0)
        })
        .collect();

    // Rule "rank1": always pick level 1 (fall back to level 0 if only one).
    let rank1_pred = levels0.get(1).or_else(|| levels0.first()).copied();
    stats.rank1.plain = hit(rank1_pred);

    // Named rule: the shallowest level with a candidate incident to every resolved ref, since
    // the true value is unknown at solve time.
    let named_pred: Option<f64> = if resolved_refs.is_empty() {
        None
    } else {
        levels0
            .iter()
            .find(|&&head| {
                on_level(head).any(|(_, cand)| {
                    resolved_refs
                        .iter()
                        .all(|&other| design.is_incident(other, cand.v))
                })
            })
            .copied()
    };
    stats.rank1.named = hit(named_pred.or(rank1_pred));
    stats.named_rank1_err = named_pred
        .or(rank1_pred)
        .map(|pred| (pred - mast).abs() / mast);

    // Degree rule: among the first 4 levels, the highest degeneracy degree; ties go to the
    // shallower level.
    let span = levels0.len().min(4);
    let degree_pred: Option<f64> = (0..span)
        .max_by_key(|&level| (level_degree[level], std::cmp::Reverse(level)))
        .map(|level| levels0[level]);
    stats.degree.plain = hit(degree_pred);
    stats.degree.named = hit(named_pred.or(degree_pred));
}

/// The usable candidates whose instance-0 value matches the tier's true mast, for reachability.
///
/// For each, records every incident plane as (tier, instance) pairs -- including the tier's own
/// sibling instances, which share the unknown mast and still help pin the vertex down. Vertices
/// are deduplicated by position.
fn realizing_vertices(
    design: &Design<'_>,
    usable: &[&Cand],
    vals0: &[f64],
    tier: usize,
) -> Vec<Realizing> {
    let mast = design.masts[tier];
    let mut found: Vec<Realizing> = Vec::new();
    for (index, cand) in usable.iter().enumerate() {
        if (vals0[index] - mast).abs() / mast >= MATCH_REL {
            continue;
        }
        let dup = found
            .iter()
            .any(|known| (known.position - cand.v).abs().max_element() < 1e-6);
        if dup {
            continue;
        }
        let mut incident: Vec<(usize, usize)> = Vec::new();
        for (other, normals) in design.normals.iter().enumerate() {
            for (instance, &normal) in normals.iter().enumerate() {
                if (normal.dot(cand.v) - design.masts[other]).abs() < EPS_INCIDENT {
                    incident.push((other, instance));
                }
            }
        }
        found.push(Realizing {
            position: cand.v,
            incident,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pyramid_planes() -> Vec<Plane> {
        vec![
            Plane {
                n: DVec3::new(0.6, 0.8, 0.0),
                m: 0.8,
                owner: 0,
            },
            Plane {
                n: DVec3::new(-0.6, 0.8, 0.0),
                m: 0.8,
                owner: 1,
            },
            Plane {
                n: DVec3::new(0.0, 0.8, 0.6),
                m: 0.8,
                owner: 2,
            },
            Plane {
                n: DVec3::new(0.0, 0.8, -0.6),
                m: 0.8,
                owner: 3,
            },
            Plane {
                n: DVec3::NEG_Y,
                m: 1.0,
                owner: 4,
            },
        ]
    }

    fn from_planes(planes: &[Plane]) -> Vec<DistinctCorner> {
        let halfspaces: Vec<_> = planes.iter().map(|plane| (plane.n, plane.m)).collect();
        distinct_corners_checked(&halfspaces).expect("the labelled pyramid closes")
    }

    fn apex_index(corners: &[DistinctCorner]) -> usize {
        corners
            .iter()
            .position(|corner| (corner.position - DVec3::Y).length() < 1e-12)
            .expect("the labelled apex exists")
    }

    #[test]
    fn geometric_apex_counts_once_and_preserves_every_support_under_permutation() {
        let planes = pyramid_planes();
        let corners = from_planes(&planes);
        assert_eq!(corners.len(), 5);
        assert_eq!(corners[apex_index(&corners)].incident, [0, 1, 2, 3]);

        let mut with_supports = planes;
        with_supports.push(Plane {
            n: DVec3::Y,
            m: 1.0,
            owner: 5,
        });
        with_supports.push(Plane {
            n: DVec3::Y,
            m: 2.0,
            owner: 6,
        });
        let normal = DVec3::new(1.0, 0.0, 1.0).normalize();
        let levels = [4.0, 0.1];
        for rotation in 0..with_supports.len() {
            if rotation > 0 {
                with_supports.rotate_left(1);
            }
            let mut corners = from_planes(&with_supports);
            assert_eq!(corners.len(), 5);
            let apex = apex_index(&corners);
            let mut labels: Vec<_> = corners[apex]
                .incident
                .iter()
                .map(|&index| with_supports[index].owner)
                .collect();
            labels.sort_unstable();
            assert_eq!(labels, [0, 1, 2, 3, 5]);
            assert!(corners.iter().all(|corner| {
                corner
                    .incident
                    .iter()
                    .all(|&index| with_supports[index].owner != 6)
            }));
            assert_eq!(
                deepest_safe_rank(&with_supports, &[normal], 99, &corners, &levels),
                Some(0)
            );

            // Feeding a triple multiset lets the surviving apex replace the lost base
            // corner on two side facets and inflates the safe cut.
            for _ in 0..3 {
                corners.push(DistinctCorner {
                    position: corners[apex].position,
                    incident: corners[apex]
                        .incident
                        .iter()
                        .copied()
                        .filter(|&index| with_supports[index].owner != 5)
                        .collect(),
                });
            }
            assert_eq!(
                deepest_safe_rank(&with_supports, &[normal], 99, &corners, &levels),
                Some(1)
            );
        }
    }

    #[test]
    fn no_feasible_contact_is_unavailable_and_a_real_zero_is_measured() {
        let schedule = asc::parse_asc("g 96 0.0\ny 8 y\nI 1.54\na 60.0 1.0 0\n").unwrap();
        let design = Design {
            schedule: &schedule,
            normals: vec![vec![DVec3::Y]],
            masts: vec![1.0],
            is_anchor: vec![false],
            planes: Vec::new(),
        };
        let (stats, realizing) = score_tier(&design, &[], &[], 0);
        assert!(stats.scored);
        assert_eq!(stats.tangency_ratio, None);
        assert_eq!(stats.deepest_safe_rank, None);
        assert!(realizing.is_empty());
        let witness = || Cand {
            v: DVec3::X,
            violated: None,
            owners: [1, 2, 3],
        };
        let single = score_tier(&design, &[witness()], &[], 0).0;
        let repeated: [Cand; 4] = std::array::from_fn(|_| witness());
        let repeated = score_tier(&design, &repeated, &[], 0).0;
        assert_eq!(
            single.tangency_ratio.map(f64::to_bits),
            Some(0.0_f64.to_bits())
        );
        assert_eq!(repeated.tangency_ratio, single.tangency_ratio);
    }

    /// An unparsable file is a parse failure and not a degenerate design, so `main`'s
    /// `parse_failed` and `degenerate` counts stay apart.
    #[test]
    fn an_unparsable_file_is_a_parse_failure_not_a_degenerate_design() {
        let row = AscRow {
            detail_id: 1,
            content: b"\xff not a schedule".to_vec(),
        };
        assert_eq!(analyze_one(&row).status, DesignStatus::ParseFailed);
    }

    /// A one-tier design has no triple of tier planes, so it is counted as degenerate
    /// (parsed, not too big), not dropped from the denominators without a line in the report.
    #[test]
    fn a_design_without_a_candidate_vertex_is_degenerate() {
        let row = AscRow {
            detail_id: 1,
            content: b"g 96 0.0\ny 8 y\nI 1.54\na -90.00 1.0 0\n".to_vec(),
        };
        let result = analyze_one(&row);
        assert_eq!(result.status, DesignStatus::Degenerate);
        assert!(result.tiers.is_empty());
    }
}
