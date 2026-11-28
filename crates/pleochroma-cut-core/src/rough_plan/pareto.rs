//! Input cleaning and Pareto pruning of the candidate designs.
//!
//! Normalise each design to `(1, l, h, f)` (see [`super::piece`]). Design `e`
//! dominates `d` iff `l_e <= l_d`, `h_e <= h_d` and `f_e >= f_d`, with at least
//! one strict (or all equal and `e` has the lower `entry_id`). For every piece
//! `p` and assignment the finished width is
//! `s = min(p_W, p_L / l, p_H / h)`, which is monotone non-increasing in `l`
//! and `h`, and the volume `f * s^3` is monotone in `f` and `s`; the `w_min`
//! test is `s >= w_min`. So a dominated design never strictly beats its
//! dominator on any piece, and the mixed DP may run on the front alone. The
//! argument holds bit for bit under IEEE arithmetic, because division,
//! `min` and multiplication of non-negative numbers are all monotone.
//!
//! # With orientation rules
//!
//! An orientation rule multiplies a stone's value by a factor that depends on the assignment
//! alone (see [`super::orientation`]), the same for every design cut under the same resolved
//! rule, so the argument holds inside such a rule class: the front is computed per class (a
//! design never dominates one of another class, because their admissible assignments, and
//! their factors, differ). A rule that depends on the stone's azimuth carries the design's
//! placement, so designs of different placements are different classes.
//!
//! # With a mesh rough
//!
//! A piece clipped by a non-convex mesh is solved by a heuristic, `solve_in_mesh` of the shaped
//! `PartialSolver` (the LP of the convex region plus up to `MESH_ROUNDS` cutting-plane rounds),
//! so the argument above needs a second look. It holds for the TRUE problem: if a dominated
//! design `d` has a stone of width `s` at a centre `t` that the mesh accepts (no triangle
//! meets its caliper box, the centre is in the material), the dominator `e` has, for the
//! same assignment, a caliper box that is no larger on any axis (`l_e <= l_d`, `h_e <= h_d`,
//! the width is the same `s`), so its box at `t` lies inside `d`'s box: no triangle meets it
//! either, the centre is the same point, and its volume `f_e s^3 >= f_d s^3`. The feasible
//! set of the dominator contains the dominated design's, so pruning never discards the
//! optimum.
//!
//! What it can cost is the heuristic's miss: near a notch the solver may fail for `e`
//! (it starts from the convex optimum of `e`, which can press into the notch beyond what
//! six rounds clear) where it would have succeeded for `d`, and `d` is then not in the pool
//! to try. The loss is a smaller or missing stone in one piece, never a wrong placement
//! (every accepted stone is checked against the mesh), and it is the "near a notch it can be
//! a little more cautious" the manual states. Keeping the dominated designs of a mesh rough
//! instead would multiply the pool (the front is tens of designs, the catalogue thousands),
//! and every table, DP and shortlist cost with it, to recover a few stones the refinement
//! recovers in part anyway.

use std::cmp::Ordering;

use super::{piece::Norm, types::CandidateDesign};

/// Whether the ratios [`Norm::plain`] forms from `design` are finite and positive: `l = L / W`,
/// `h = H / W` and `f = V / W^3`. A width so small that its cube underflows, or an extent so
/// large that a ratio overflows, fails here although all four measured fields are finite.
fn ratios_usable(design: &CandidateDesign) -> bool {
    let norm = Norm::plain(design);
    [norm.l, norm.h, norm.f]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
}

/// Normalises a candidate list: drops invalid ones, orders the rest and removes duplicates.
///
/// Invalid candidates (any non-finite or non-positive field, or a ratio `L / W`, `H / W` or
/// `V / W^3` that is not finite and positive) are dropped, a
/// reversed width/length pair is swapped, the list is sorted by `entry_id` (then by the
/// measured fields and the orientation rule, so equal ids still order deterministically
/// whatever the input order) and one of any run of candidates with the same `entry_id`, the
/// same shape and the same rule is kept (all four measured fields equal once width/length are
/// ordered).
///
/// Two candidates that share an `entry_id` but differ in shape both stay: the
/// caller owns the ids, and the planner cannot tell which measurement is right.
pub fn sanitize(designs: &[CandidateDesign]) -> Vec<CandidateDesign> {
    let mut out: Vec<CandidateDesign> = designs
        .iter()
        .filter(|d| {
            [d.width, d.length, d.height, d.volume]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0)
        })
        .map(|d| {
            let (width, length) = if d.width <= d.length {
                (d.width, d.length)
            } else {
                (d.length, d.width)
            };
            CandidateDesign {
                width,
                length,
                ..*d
            }
        })
        .filter(ratios_usable)
        .collect();
    out.sort_by(|a, b| {
        a.entry_id
            .cmp(&b.entry_id)
            .then(a.width.total_cmp(&b.width))
            .then(a.length.total_cmp(&b.length))
            .then(a.height.total_cmp(&b.height))
            .then(a.volume.total_cmp(&b.volume))
            .then_with(|| rule_order(a, b))
    });
    out.dedup();
    out
}

/// A total order on the orientation rules of two candidates with the same id and shape: no rule
/// first, equal rules equal, and two different rules by their debug text (which prints every
/// number exactly, so two different rules never compare equal).
fn rule_order(a: &CandidateDesign, b: &CandidateDesign) -> Ordering {
    match (&a.orientation, &b.orientation) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) if x == y => Ordering::Equal,
        (Some(x), Some(y)) => format!("{x:?}").cmp(&format!("{y:?}")),
    }
}

/// Whether the design `(ne, id_e)` dominates `(nd, id_d)`.
fn dominates(ne: &Norm, id_e: i64, nd: &Norm, id_d: i64) -> bool {
    let no_worse = ne.l <= nd.l && ne.h <= nd.h && ne.f >= nd.f;
    if !no_worse {
        return false;
    }
    let strict = ne.l < nd.l || ne.h < nd.h || ne.f > nd.f;
    strict || id_e < id_d
}

/// The sweep order: `l` ascending, `h` ascending, `f` descending, then
/// `entry_id` and position ascending. Every dominator of a design sorts before it.
fn sweep_order(clean: &[CandidateDesign], norms: &[Norm], a: usize, b: usize) -> Ordering {
    norms[a]
        .l
        .total_cmp(&norms[b].l)
        .then(norms[a].h.total_cmp(&norms[b].h))
        .then(norms[b].f.total_cmp(&norms[a].f))
        .then(clean[a].entry_id.cmp(&clean[b].entry_id))
        .then(a.cmp(&b))
}

/// The non-dominated designs, sorted by `entry_id`.
///
/// Invalid candidates are dropped first, see [`CandidateDesign`]. Exact
/// duplicates (equal `l`, `h`, `f`) keep the lower `entry_id`.
///
/// One sort and one sweep: the designs are visited in an order in which every
/// dominator precedes the designs it dominates, and a design is kept only when
/// no design kept so far dominates it. Dominance is transitive, so a dominator
/// that was itself dropped is always covered by a kept one, and the sweep is
/// exact. The cost is `O(n log n + n * front)`.
#[must_use]
pub fn pareto_front(designs: &[CandidateDesign]) -> Vec<CandidateDesign> {
    let clean = sanitize(designs);
    // Dominance compares the shape only; the rule class is compared on the designs themselves.
    let norms: Vec<Norm> = clean.iter().map(Norm::plain).collect();
    let mut order: Vec<usize> = (0..clean.len()).collect();
    order.sort_by(|&a, &b| sweep_order(&clean, &norms, a, b));
    let mut kept: Vec<usize> = Vec::new();
    for i in order {
        // With orientation rules the prune runs per rule class: a design dominates another
        // only when both are cut under the same resolved rule (the factor then depends on the
        // assignment alone, which is what the monotonicity argument above needs). Without
        // rules every design has the same (absent) rule and this is the plain prune.
        let covered = kept.iter().any(|&k| {
            clean[k].orientation == clean[i].orientation
                && dominates(&norms[k], clean[k].entry_id, &norms[i], clean[i].entry_id)
        });
        if !covered {
            kept.push(i);
        }
    }
    kept.sort_unstable();
    kept.into_iter().map(|i| clean[i]).collect()
}
