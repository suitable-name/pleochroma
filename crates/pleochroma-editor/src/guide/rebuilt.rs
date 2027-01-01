//! The goal behind the last step of a "Build this design" lesson: the learner's design is
//! the lesson's target design, rebuilt; and the compare table judged by the lesson's own
//! rule.
//!
//! A rebuild is not compared tier by tier with its "Meets" settings. The learner states
//! different meets than the original (an imported original pins every tier to an exact
//! scale, a rebuild lets tiers meet one another), so only the cut itself and the solved
//! result can be compared. Tiers pair by name, the angle tolerance is in degrees and a
//! mast is a size, so its tolerance is a fraction of it. Every solve input the lesson
//! teaches is compared too: the gear index offset, each tier's cheater offset and the
//! content of every concave tier.
//!
//! The comparison never solves anything: the masts of the learner's design come from the
//! [`GoalContext`] (the UI's own cached solve), and a design that has not been solved yet
//! simply is not a match yet.
//!
//! [`lesson_compare_rows`] judges the compare table of a lesson with the same rule.

use super::{GoalContext, REBUILD_ANGLE_TOL_DEG, REBUILD_MAST_REL_TOL, same_index_set};
use crate::{
    comparison::DiffStatus,
    snapshot::{DiffRowView, angle_text, concave_badge, mast_delta_text},
};
use pleochroma_cut_core::{ConstraintTier, Design, design::ConcaveTier};

/// The smallest target mast a relative tolerance is measured against, so a target mast
/// near zero does not demand an impossible absolute accuracy.
pub const MAST_FLOOR: f64 = 0.05;

/// An angle this close to zero is a table or a culet.
const ZERO_ANGLE_EPSILON: f64 = 1e-9;

/// Two setting values (the gear index offset, a cheater offset) this close are the same.
pub(super) const SETTING_TOLERANCE: f64 = 1e-9;

/// How close two concave tier values (turn, displacement, D/W, tool angle) must sit.
const CONCAVE_VALUE_TOL: f64 = 1e-6;

/// An angle at least this steep is a girdle.
const GIRDLE_MIN_ANGLE_DEG: f64 = 90.0 - 1e-6;

/// Whether `actual` is within the fraction `rel_tol` of `wanted` (never tighter than
/// `rel_tol * MAST_FLOOR`).
#[must_use]
pub fn mast_within(actual: f64, wanted: f64, rel_tol: f64) -> bool {
    (actual - wanted).abs() <= rel_tol * wanted.abs().max(MAST_FLOOR)
}

/// Whether a blank Indices field and a lone `0` mean the same cut at this angle: true for
/// a table, a culet and a girdle, whose facet has no azimuth of its own that matters.
pub(super) fn blank_equals_zero(angle_deg: f64) -> bool {
    angle_deg.abs() < ZERO_ANGLE_EPSILON || angle_deg.abs() >= GIRDLE_MIN_ANGLE_DEG
}

/// The index list with a blank one read as the lone `0` it stands for.
fn blank_as_zero(indices: &[f64]) -> Vec<f64> {
    if indices.is_empty() {
        vec![0.0]
    } else {
        indices.to_vec()
    }
}

/// Whether `user` and `wanted` are the same index positions on a gear of `gear` teeth.
pub(super) fn same_indices(angle_deg: f64, user: &[f64], wanted: &[f64], gear: f64) -> bool {
    if blank_equals_zero(angle_deg) {
        same_index_set(&blank_as_zero(user), &blank_as_zero(wanted), gear)
    } else if wanted.is_empty() {
        user.is_empty()
    } else {
        same_index_set(user, wanted, gear)
    }
}

/// Whether two angles name the same side of zero: a culet (`-0`) is not a table (`+0`).
pub(super) fn same_zero_side(a: f64, b: f64) -> bool {
    if a.abs() < ZERO_ANGLE_EPSILON && b.abs() < ZERO_ANGLE_EPSILON {
        a.is_sign_negative() == b.is_sign_negative()
    } else {
        true
    }
}

/// The user tier each target tier pairs with: for each target tier, the user tier with the
/// same trimmed name ignoring ASCII case, taken in order among tiers sharing a name, or
/// `None` when there is none.
fn pair_by_name(user: &[ConstraintTier], target: &[ConstraintTier]) -> Vec<Option<usize>> {
    let mut claimed = vec![false; user.len()];
    target
        .iter()
        .map(|wanted| {
            let name = wanted.name.trim();
            let found = user.iter().enumerate().find_map(|(index, tier)| {
                (!claimed[index] && tier.name.trim().eq_ignore_ascii_case(name)).then_some(index)
            });
            if let Some(found) = found {
                claimed[found] = true;
            }
            found
        })
        .collect()
}

/// Whether two optional cheater offsets name the same turn: an absent offset is zero.
fn offsets_equal(user: Option<f64>, wanted: Option<f64>) -> bool {
    (user.unwrap_or(0.0) - wanted.unwrap_or(0.0)).abs() <= SETTING_TOLERANCE
}

/// Whether `user` is the concave tier `wanted` describes: the same name ignoring ASCII case,
/// tool, motion and angle (within `angle_tol_deg` and on the same side of zero), the same
/// index positions, turn, displacement, D/W and tool angle within 1e-6, and the same trimmed
/// instructions.
pub(super) fn same_concave(
    user: &ConcaveTier,
    wanted: &ConcaveTier,
    gear: f64,
    angle_tol_deg: f64,
) -> bool {
    concave_detail(user, wanted, gear, angle_tol_deg).is_empty()
}

/// What the lesson's judge finds different between two concave tiers, joined with `", "`:
/// empty when they are the same.
fn concave_detail(
    user: &ConcaveTier,
    wanted: &ConcaveTier,
    gear: f64,
    angle_tol_deg: f64,
) -> String {
    let mut fields: Vec<&'static str> = Vec::new();
    if !user.name.trim().eq_ignore_ascii_case(wanted.name.trim()) {
        fields.push("name");
    }
    if !angle_same(user.angle_deg, wanted.angle_deg, angle_tol_deg) {
        fields.push("angle");
    }
    if !same_index_set(&user.indices, &wanted.indices, gear) {
        fields.push("indices");
    }
    if user.instructions.trim() != wanted.instructions.trim() {
        fields.push("instructions");
    }
    if user.tool != wanted.tool {
        fields.push("tool");
    }
    if (user.tool_azimuth_deg - wanted.tool_azimuth_deg).abs() > CONCAVE_VALUE_TOL {
        fields.push("tool azimuth");
    }
    if user
        .displacement
        .iter()
        .zip(&wanted.displacement)
        .any(|(a, b)| (a - b).abs() > CONCAVE_VALUE_TOL)
    {
        fields.push("displacement");
    }
    if (user.diameter_ratio - wanted.diameter_ratio).abs() > CONCAVE_VALUE_TOL {
        fields.push("tool diameter");
    }
    if !tool_angle_same(user.tool_angle_deg, wanted.tool_angle_deg) {
        fields.push("tool angle");
    }
    if user.motion != wanted.motion {
        fields.push("motion");
    }
    fields.join(", ")
}

/// Whether two angles name the same cut angle: within `tol_deg` and on the same side of zero.
fn angle_same(a: f64, b: f64, tol_deg: f64) -> bool {
    (a - b).abs() <= tol_deg && same_zero_side(a, b)
}

/// Whether two optional tool angles are the same angle within 1e-6.
fn tool_angle_same(user: Option<f64>, wanted: Option<f64>) -> bool {
    match (user, wanted) {
        (Some(a), Some(b)) => (a - b).abs() <= CONCAVE_VALUE_TOL,
        (None, None) => true,
        _ => false,
    }
}

/// Whether every target concave tier has the same concave tier in `user`: equal counts,
/// paired by trimmed name ignoring ASCII case in order, each judged by [`same_concave`].
pub(super) fn same_concave_set(
    user: &[ConcaveTier],
    target: &[ConcaveTier],
    gear: f64,
    angle_tol_deg: f64,
) -> bool {
    if user.len() != target.len() {
        return false;
    }
    let mut claimed = vec![false; user.len()];
    target.iter().all(|wanted| {
        let name = wanted.name.trim();
        let found = user
            .iter()
            .enumerate()
            .find(|(index, tier)| !claimed[*index] && tier.name.trim().eq_ignore_ascii_case(name));
        let Some((found, tier)) = found else {
            return false;
        };
        claimed[found] = true;
        same_concave(tier, wanted, gear, angle_tol_deg)
    })
}

/// The first thing wrong with a [`Goal::DesignRebuilt`](super::Goal::DesignRebuilt), or
/// `None` when it can be met.
pub(super) fn problem(
    target: &Design,
    angle_tol_deg: f64,
    mast_rel_tol: f64,
    target_masts: &[f64],
) -> Option<String> {
    if !angle_tol_deg.is_finite() || angle_tol_deg < 0.0 {
        Some("the angle tolerance is not a number".into())
    } else if !mast_rel_tol.is_finite() || mast_rel_tol < 0.0 {
        Some("the depth tolerance is not a number".into())
    } else if target.tiers.is_empty() {
        Some("the target design has no tiers".into())
    } else if !target_masts.is_empty() && target_masts.len() != target.tiers.len() {
        Some("target_masts must have one entry per target tier".into())
    } else if target_masts.iter().any(|mast| !mast.is_finite()) {
        Some("a target mast is not a number".into())
    } else {
        None
    }
}

/// Whether the design in `ctx` is `target` rebuilt: the same gear, symmetry, mirror and
/// gear index offset; every target tier cut (paired by name: angle within `angle_tol_deg`,
/// index positions, cheater offset within 1e-9) and every target concave tier matched by
/// content; and, when `target_masts` is not empty, the design solved to a closed solid whose
/// masts agree with `target_masts` within the fraction `mast_rel_tol`. Without
/// `target_masts` only the cut is compared.
pub(super) fn met(
    ctx: &GoalContext<'_>,
    target: &Design,
    angle_tol_deg: f64,
    mast_rel_tol: f64,
    target_masts: &[f64],
) -> bool {
    let design = ctx.design;
    if design.meta.gear_teeth_abs() != target.meta.gear_teeth_abs()
        || design.meta.symmetry_order != target.meta.symmetry_order
        || design.meta.mirror != target.meta.mirror
        || (design.meta.gear_index_offset - target.meta.gear_index_offset).abs() > SETTING_TOLERANCE
        || design.tiers.len() != target.tiers.len()
    {
        return false;
    }
    let pairs = pair_by_name(&design.tiers, &target.tiers);
    if !target_masts.is_empty() && target_masts.len() != target.tiers.len() {
        return false;
    }
    let masts: Option<&[f64]> = if target_masts.is_empty() {
        None
    } else {
        if !ctx.solved_closed {
            return false;
        }
        let Some(solved) = ctx.solved_masts else {
            return false;
        };
        if solved.len() != design.tiers.len() {
            return false;
        }
        Some(solved)
    };
    let gear = f64::from(design.meta.gear_teeth_abs());
    let flat_same = pairs.iter().enumerate().all(|(wanted_at, &pair)| {
        let Some(user_at) = pair else {
            return false;
        };
        let depths = masts.map(|rows| (rows[user_at], target_masts[wanted_at]));
        flat_differences(
            design,
            user_at,
            target,
            wanted_at,
            depths,
            angle_tol_deg,
            mast_rel_tol,
        )
        .is_empty()
    });
    flat_same
        && same_concave_set(
            &design.concave_tiers,
            &target.concave_tiers,
            gear,
            angle_tol_deg,
        )
}

/// The compare table of a lesson: one row per flat tier of `design` in its own (the
/// learner's) order, judged by the lesson's rule (`flat_differences` with
/// [`REBUILD_ANGLE_TOL_DEG`] and [`REBUILD_MAST_REL_TOL`]), then one `Removed` row per
/// original tier with no partner, then the concave rows.
///
/// `original_masts` is parallel to `original.tiers` and `solved_masts` to `design.tiers`;
/// a wrong-length or missing solve leaves the mast column at `"-"` and judges the cut alone.
/// A tier with no partner in `original` reads `Added`; a lesson row is never `Moved`.
/// `detail` names what differs (`angle`, `indices`, `depth`, `cheater offset` for flat tiers
/// and the concave fields for concave tiers), joined with `", "`, and is empty for `Same`,
/// `Added` and `Removed`.
pub fn lesson_compare_rows(
    original: &Design,
    original_masts: &[f64],
    design: &Design,
    solved_masts: Option<&[f64]>,
) -> Vec<DiffRowView> {
    let gear = f64::from(design.meta.gear_teeth_abs());
    let before_masts = (original_masts.len() == original.tiers.len()).then_some(original_masts);
    let after_masts = solved_masts.filter(|masts| masts.len() == design.tiers.len());
    let pairs = pair_by_name(&design.tiers, &original.tiers);
    let mut partner: Vec<Option<usize>> = vec![None; design.tiers.len()];
    for (target_at, pair) in pairs.iter().enumerate() {
        if let Some(user_at) = *pair {
            partner[user_at] = Some(target_at);
        }
    }
    let depth = |masts: Option<&[f64]>, at: usize| {
        masts
            .and_then(|rows| rows.get(at))
            .copied()
            .filter(|mast| mast.is_finite())
    };
    let mut rows: Vec<DiffRowView> = Vec::new();
    for (user_at, user) in design.tiers.iter().enumerate() {
        let wanted_at = partner[user_at];
        let now = depth(after_masts, user_at);
        let was = wanted_at.and_then(|at| depth(before_masts, at));
        let (status, detail) = wanted_at.map_or_else(
            || (DiffStatus::Added, String::new()),
            |target_at| {
                let fields = flat_differences(
                    design,
                    user_at,
                    original,
                    target_at,
                    now.zip(was),
                    REBUILD_ANGLE_TOL_DEG,
                    REBUILD_MAST_REL_TOL,
                );
                let status = if fields.is_empty() {
                    DiffStatus::Same
                } else {
                    DiffStatus::Changed
                };
                (status, fields.join(", "))
            },
        );
        rows.push(DiffRowView {
            position_before: wanted_at,
            position_after: Some(user_at),
            name: user.name.clone(),
            old_angle: angle_text(wanted_at.map(|at| original.tiers[at].angle_deg)),
            new_angle: angle_text(Some(user.angle_deg)),
            mast_delta: mast_delta_text(was, now),
            status,
            detail,
            badge: String::new(),
        });
    }
    for (target_at, wanted) in original.tiers.iter().enumerate() {
        if pairs[target_at].is_some() {
            continue;
        }
        rows.push(DiffRowView {
            position_before: Some(target_at),
            position_after: None,
            name: wanted.name.clone(),
            old_angle: angle_text(Some(wanted.angle_deg)),
            new_angle: "-".to_owned(),
            mast_delta: "-".to_owned(),
            status: DiffStatus::Removed,
            detail: String::new(),
            badge: String::new(),
        });
    }
    rows.extend(lesson_compare_concave_rows(original, design, gear));
    rows
}

/// The differing fields of a pair from `pair_by_name`. Both the goal and table treat an
/// empty list as a match. Compare depths only when supplied as (learner, target).
fn flat_differences(
    design: &Design,
    user_at: usize,
    target: &Design,
    wanted_at: usize,
    depths: Option<(f64, f64)>,
    angle_tol_deg: f64,
    mast_rel_tol: f64,
) -> Vec<&'static str> {
    let user = &design.tiers[user_at];
    let wanted = &target.tiers[wanted_at];
    let gear = f64::from(design.meta.gear_teeth_abs());
    let mut fields: Vec<&'static str> = Vec::new();
    if !angle_same(user.angle_deg, wanted.angle_deg, angle_tol_deg) {
        fields.push("angle");
    }
    if !same_indices(wanted.angle_deg, &user.indices, &wanted.indices, gear) {
        fields.push("indices");
    }
    if let Some((actual, depth)) = depths
        && (!actual.is_finite() || !depth.is_finite() || !mast_within(actual, depth, mast_rel_tol))
    {
        fields.push("depth");
    }
    if !offsets_equal(
        design.cheater_offset_deg(user_at),
        target.cheater_offset_deg(wanted_at),
    ) {
        fields.push("cheater offset");
    }
    fields
}

/// The concave rows of a lesson's compare table: `design`'s concave tiers in its order,
/// paired with `original`'s by trimmed name ignoring ASCII case, then one `Removed` row per
/// original concave tier without a partner. Rows carry the tool badge and no depth.
fn lesson_compare_concave_rows(original: &Design, design: &Design, gear: f64) -> Vec<DiffRowView> {
    let left = &original.concave_tiers;
    let right = &design.concave_tiers;
    let mut claimed = vec![false; left.len()];
    let mut partner: Vec<Option<usize>> = vec![None; right.len()];
    for (user_at, user) in right.iter().enumerate() {
        let name = user.name.trim();
        let found = left.iter().enumerate().find_map(|(index, wanted)| {
            (!claimed[index] && wanted.name.trim().eq_ignore_ascii_case(name)).then_some(index)
        });
        if let Some(index) = found {
            claimed[index] = true;
            partner[user_at] = Some(index);
        }
    }
    let mut rows: Vec<DiffRowView> = right
        .iter()
        .enumerate()
        .map(|(user_at, user)| {
            let wanted_at = partner[user_at];
            let (status, detail) = wanted_at.map_or_else(
                || (DiffStatus::Added, String::new()),
                |index| {
                    let wanted = &left[index];
                    let detail = concave_detail(user, wanted, gear, REBUILD_ANGLE_TOL_DEG);
                    let status = if detail.is_empty() {
                        DiffStatus::Same
                    } else {
                        DiffStatus::Changed
                    };
                    (status, detail)
                },
            );
            DiffRowView {
                position_before: wanted_at,
                position_after: Some(user_at),
                name: user.name.clone(),
                old_angle: angle_text(wanted_at.map(|index| left[index].angle_deg)),
                new_angle: angle_text(Some(user.angle_deg)),
                mast_delta: "-".to_owned(),
                status,
                detail,
                badge: concave_badge(wanted_at.map(|index| &left[index]), Some(user)),
            }
        })
        .collect();
    for (index, wanted) in left.iter().enumerate() {
        if claimed[index] {
            continue;
        }
        rows.push(DiffRowView {
            position_before: Some(index),
            position_after: None,
            name: wanted.name.clone(),
            old_angle: angle_text(Some(wanted.angle_deg)),
            new_angle: "-".to_owned(),
            mast_delta: "-".to_owned(),
            status: DiffStatus::Removed,
            detail: String::new(),
            badge: concave_badge(Some(wanted), None),
        });
    }
    rows
}
