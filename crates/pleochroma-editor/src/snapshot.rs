//! Compare the current design to a snapshot taken earlier.
//!
//! [`compare_rows`] needs both designs. Navigate the current design only through
//! `row.position_after`. A removal has no current target. Read the status badge
//! via `row.status.label()`. Pass the displayed rows to
//! [`compare_header`] to include counts. [`snapshot_summary`] writes the one-line optical
//! difference the compare dialog shows under its header.

#[cfg(test)]
mod tests;

pub use crate::comparison::{DiffStatus, MAST_DIFF_TOLERANCE};
use crate::{
    comparison::{Comparison, compare_concave, compare_flat},
    material_lookup::design_stone_material,
    metric_deltas::{OpticalFigures, describe_metric_deltas_for, measure_table_up_finished},
};
use pleochroma::{
    color::metrics::FinishedStone,
    geometry::{
        facet_finishes_with_frosted,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::AlignedMasts;
use pleochroma_solid::{
    live_update::{CutLimit, display_geometry},
    stone::StoneGeometryBuf,
};

/// What a held snapshot is, which decides how [`compare_rows`] pairs and judges its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotOrigin {
    /// A snapshot the cutter took (Snapshot Design).
    Taken,
    /// The "Before retarget" snapshot a Retarget Apply holds; the Optimize comparison offers
    /// "Original" only for such a snapshot.
    RetargetApply,
    /// The original of a "Build this design" lesson, held when the compare step opens; the
    /// table is judged by the lesson's own rule (name pairing, lesson tolerances, learner
    /// order).
    LessonOriginal,
}
use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
use pleochroma_cut_core::{Design, design::ConcaveTier};

/// A design plus its solved masts, captured on demand ("Snapshot Design") and diffed
/// against the design later ("Compare to Snapshot").
#[derive(Clone)]
pub struct DesignSnapshot {
    /// The snapshotted design.
    pub design: Design,
    /// The design's own solve at snapshot time, when it had one -- `None` for a design
    /// that does not currently solve, in which case the diff simply reports no mast
    /// figures for that side.
    pub solved: Option<Vec<SolvedTier>>,
    /// The design's own label at snapshot time, shown in the compare header so two
    /// different snapshots across one session are never mistaken for each other.
    pub label: String,
    /// Where the snapshot came from, which decides how [`compare_rows`] pairs and judges its
    /// rows: [`SnapshotOrigin::Taken`] for a snapshot the cutter took,
    /// [`SnapshotOrigin::RetargetApply`] for the "Before retarget" snapshot a Retarget Apply
    /// holds (the Optimize comparison offers "Original" only for such a snapshot), and
    /// [`SnapshotOrigin::LessonOriginal`] for the original of a "Build this design" lesson,
    /// whose table is judged by the lesson's own rule (name pairing, lesson tolerances, learner
    /// order).
    pub origin: SnapshotOrigin,
}

/// One comparison row. Positions are zero-based in the respective design's
/// `tiers` for a flat row and `concave_tiers` for a row with a tool badge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRowView {
    /// Position in the snapshot, absent for an addition.
    pub position_before: Option<usize>,
    /// Position in the current design, absent for a removal.
    pub position_after: Option<usize>,
    /// Current name, or the snapshot name for a removal.
    pub name: String,
    /// Snapshot angle magnitude in degrees, or `"-"` for an addition.
    pub old_angle: String,
    /// Current angle magnitude in degrees, or `"-"` for a removal.
    pub new_angle: String,
    /// Signed current minus snapshot mast, `"0.0000"` within [`MAST_DIFF_TOLERANCE`]
    /// (inclusive) or `"-"` if either mast is unavailable.
    pub mast_delta: String,
    /// Content changes take precedence over a move.
    pub status: DiffStatus,
    /// Changed fields in display order, followed by any move with one-based row numbers.
    pub detail: String,
    /// Concave tool code or transition (`"CYL -> CON"`), empty for a flat tier.
    pub badge: String,
}

impl DiffRowView {
    /// Where the row's tier stands: its number in the design now, or, for a removed tier, its
    /// number in the Baseline, which the text then says.
    #[must_use]
    pub fn place_text(&self) -> String {
        // Only concave rows carry a badge.
        let concave = !self.badge.is_empty();
        match (self.position_after, self.position_before) {
            (Some(index), _) => tier_place(index, concave),
            (None, Some(index)) => format!("{} of the Baseline", tier_place(index, concave)),
            (None, None) => String::new(),
        }
    }
}

/// The number a person reads for tier position `index` (0-based): "Tier #1",
/// "Concave Tier #1".
pub(crate) fn tier_place(index: usize, concave: bool) -> String {
    let kind = if concave { "Concave Tier" } else { "Tier" };
    format!("{kind} #{}", index.saturating_add(1))
}

/// Display the magnitude in degrees. The tier block identifies the side.
pub(crate) fn angle_text(angle_deg: Option<f64>) -> String {
    angle_deg.map_or_else(|| "-".to_string(), |v| format!("{:.2}\u{b0}", v.abs()))
}

/// The signed current minus snapshot depth, `"0.0000"` within [`MAST_DIFF_TOLERANCE`]
/// (inclusive), or `"-"` when either side has no depth.
pub(crate) fn mast_delta_text(before: Option<f64>, after: Option<f64>) -> String {
    match before.zip(after).map(|(a, b)| b - a) {
        Some(delta) if delta.abs() <= MAST_DIFF_TOLERANCE => "0.0000".to_owned(),
        Some(delta) => format!("{delta:+.4}"),
        None => "-".to_owned(),
    }
}

/// The tool badge of a concave row: the tool code, or the transition when the tool changed.
pub(crate) fn concave_badge(before: Option<&ConcaveTier>, after: Option<&ConcaveTier>) -> String {
    match (before, after) {
        (Some(before), Some(after)) if before.tool != after.tool => {
            format!("{} -> {}", before.tool.code(), after.tool.code())
        }
        (Some(t), _) | (None, Some(t)) => t.tool.code().to_owned(),
        (None, None) => String::new(),
    }
}

/// The depths of `solved`, one per flat tier; a missing, failed or nonfinite entry reads
/// `NaN`, so a lesson comparison judges the cut alone for that tier.
pub(crate) fn masts_of(solved: Option<&[SolvedTier]>) -> Vec<f64> {
    solved.map_or_else(Vec::new, |rows| {
        rows.iter()
            .map(|row| {
                if row.mast.is_finite() && !matches!(row.strategy, SolveStrategy::Failed) {
                    row.mast
                } else {
                    f64::NAN
                }
            })
            .collect()
    })
}

fn row_view<T>(
    row: Comparison<'_, T>,
    badge: String,
    name_and_angle: impl Fn(&T) -> (&str, f64),
) -> DiffRowView {
    let before = row.before.map(&name_and_angle);
    let after = row.after.map(name_and_angle);
    let mast_delta = mast_delta_text(row.mast_before, row.mast_after);
    DiffRowView {
        position_before: row.before_index,
        position_after: row.after_index,
        name: after
            .or(before)
            .map_or_else(String::new, |(name, _)| name.to_owned()),
        old_angle: angle_text(before.map(|(_, angle)| angle)),
        new_angle: angle_text(after.map(|(_, angle)| angle)),
        mast_delta,
        status: row.status,
        detail: row.detail,
        badge,
    }
}

fn concave_view(row: Comparison<'_, ConcaveTier>) -> DiffRowView {
    let badge = concave_badge(row.before, row.after);
    row_view(row, badge, |tier| (&tier.name, tier.angle_deg))
}

/// Show every flat tier, followed by only the differing concave tiers, for snapshots that are
/// not a lesson's original.
///
/// A [`SnapshotOrigin::LessonOriginal`] snapshot instead lists every concave row too: it is
/// the original of a "Build this design" lesson, and the guide's lesson comparison judges the
/// table by the lesson's own rule, pairs tiers by name and lists the rows in the learner's
/// order.
///
/// Every other origin matches both families by stable ID first. Unmatched flat tiers also
/// match by exact nonblank name.
/// Finally, unused equal positions pair within each family. Rows follow current order.
/// Removed runs follow their previous surviving neighbor from the snapshot, or come
/// first when there is none.
///
/// Supply each solve in its own design's exact flat tier order or omit it. The length
/// is checked, but callers must ensure alignment because [`SolvedTier`] has no tier
/// identity. Absent or wrong-length solves provide no masts on that side. Failed or
/// nonfinite entries provide no mast for that tier. This comparison never solves.
#[must_use]
pub fn compare_rows(
    snapshot: &DesignSnapshot,
    design: &Design,
    current_solved: Option<&[SolvedTier]>,
) -> Vec<DiffRowView> {
    if snapshot.origin == SnapshotOrigin::LessonOriginal {
        let current = current_solved.map(|rows| masts_of(Some(rows)));
        return crate::guide::lesson_compare_rows(
            &snapshot.design,
            &masts_of(snapshot.solved.as_deref()),
            design,
            current.as_deref(),
        );
    }
    let flat = compare_flat(
        &snapshot.design,
        snapshot.solved.as_deref(),
        design,
        current_solved,
    );
    let concave = compare_concave(&snapshot.design, design);
    flat.into_iter()
        .map(|row| row_view(row, String::new(), |tier| (&tier.name, tier.angle_deg)))
        .chain(
            concave
                .into_iter()
                .filter(|row| row.status != DiffStatus::Same)
                .map(concave_view),
        )
        .collect()
}

/// The compare header: `"snapshot label" vs. current ("current label")`.
#[must_use]
pub fn compare_label(snapshot_label: &str, current_label: &str) -> String {
    format!("\"{snapshot_label}\" vs. current (\"{current_label}\")")
}

/// Count each displayed row once, omitting statuses with no rows. A move with
/// edits counts only as changed.
#[must_use]
pub fn compare_summary(rows: &[DiffRowView]) -> String {
    use DiffStatus::{Added, Changed, Moved, Removed, Same};

    [Same, Changed, Moved, Added, Removed]
        .into_iter()
        .filter_map(|status| {
            let count = rows.iter().filter(|row| row.status == status).count();
            (count > 0).then(|| format!("{count} {}", status.label()))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Include the displayed rows' summary in the comparison header when there are rows.
#[must_use]
pub fn compare_header(snapshot_label: &str, current_label: &str, rows: &[DiffRowView]) -> String {
    let label = compare_label(snapshot_label, current_label);
    if rows.is_empty() {
        label
    } else {
        format!("{label} — {}", compare_summary(rows))
    }
}

/// The subject of the snapshot dialog's sentence: the design on the bench now, compared
/// against the snapshot.
const SNAPSHOT_SUBJECT: &str = "The current design";

/// What every button and command that needs a Baseline says while none is held.
pub const NO_BASELINE: &str = "Press Set as Baseline first.";

/// What the snapshot dialog says when one of the two designs has no figures.
const SNAPSHOT_NO_FIGURES: &str = "No optical comparison: one of the two designs does not close into a stone, or its material cannot be rated.";

/// The table-up figures of `design`, whose masts are `solved`, in its own material; `None`
/// when it has no masts, they do not match its tiers, or its facets do not close into a stone.
fn table_up_figures(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    custom: &[GemMaterial],
) -> Option<OpticalFigures> {
    let solved = solved?;
    let aligned = AlignedMasts::try_new(design, solved).ok()?;
    let halfspaces = design.planes_from_aligned(&aligned);
    if !matches!(build_solid_mesh(&halfspaces), SolidStatus::Closed(_)) {
        return None;
    }
    // Never solves (the masts are in hand), and holds the concave tools and the frosting the
    // render shows.
    let geometry = display_geometry(design, solved, CutLimit::Finished);
    let planes = crate::solve_policy::gpu_planes(&geometry.planes)?;
    let stone = StoneGeometryBuf {
        planes,
        tools: geometry.tools,
        placements: geometry.placements,
        frosted: design.frosted_planes_in(solved, &geometry.planes),
        preform_plane_count: design.preform.plane_count(),
    };
    // An unusable material has no figures: it is refused, not scored as another species.
    let material = design_stone_material(design, custom)
        .ok()?
        .rated(design, &stone.planes);
    // The frosted facets the stone carries and the design's frosted girdle: the stone the
    // render shows.
    let finishes = facet_finishes_with_frosted(
        &stone.planes,
        design.render_effects.girdle_frosted,
        &stone.frosted,
    );
    Some(measure_table_up_finished(
        FinishedStone::new(stone.as_geometry(), &finishes),
        &material,
    ))
}

/// The sentence for the snapshot dialog: how the design on the bench now differs optically
/// from the snapshot, on one line.
///
/// `custom` is the custom materials catalogue the designs may name. Builds both solids and
/// traces both stones: call it on a worker thread.
#[must_use]
pub fn snapshot_summary(
    snapshot: &Design,
    snapshot_solved: Option<&[SolvedTier]>,
    current: &Design,
    current_solved: Option<&[SolvedTier]>,
    custom: &[GemMaterial],
) -> String {
    let before = table_up_figures(snapshot, snapshot_solved, custom);
    let after = table_up_figures(current, current_solved, custom);
    match (before, after) {
        (Some(before), Some(after)) => {
            describe_metric_deltas_for(SNAPSHOT_SUBJECT, &before, &after, None).join(" ")
        }
        _ => SNAPSHOT_NO_FIGURES.to_owned(),
    }
}
