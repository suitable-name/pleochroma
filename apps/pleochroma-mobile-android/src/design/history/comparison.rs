//! Detached comparisons, including authored fields and independently solved masts.
use pleochroma::geometry::meet_solver::SolveControl;
use pleochroma_cut_core::Design;
use pleochroma_editor::snapshot::{DesignSnapshot, DiffStatus, SnapshotOrigin, compare_rows};

pub(super) fn compare(old: Design, current: &Design, stop: &dyn Fn() -> bool) -> String {
    let control = SolveControl::with_stop(stop);
    let old_solved = old.solve_with(&control).ok();
    let current_solved = if stop() {
        None
    } else {
        current.solve_with(&control).ok()
    };
    let unavailable = old_solved.is_none() || current_solved.is_none();
    let snapshot = DesignSnapshot {
        design: old,
        solved: old_solved,
        label: "Historical step".into(),
        origin: SnapshotOrigin::Taken,
    };
    let mut lines = compare_rows(&snapshot, current, current_solved.as_deref())
        .into_iter()
        .filter(|row| row.status != DiffStatus::Same)
        .map(|row| {
            format!(
                "{} {}: {} → {} · mast Δ {} ({})",
                row.badge,
                row.name,
                row.old_angle,
                row.new_angle,
                row.mast_delta,
                row.status.label()
            )
        })
        .collect::<Vec<_>>();
    let old = &snapshot.design;
    for (changed, label) in [
        (old.material != current.material, "Material"),
        (
            old.meta != current.meta,
            "Design data (headers, notes, gear, symmetry or index)",
        ),
        (
            // Compare bits, not values: a NaN with the same bits is unchanged, and any
            // other different stored value counts.
            old.preform != current.preform
                || old.preform_y_offset.to_bits() != current.preform_y_offset.to_bits(),
            "Rough / preform",
        ),
        (
            old.girdle_diameter_mm != current.girdle_diameter_mm,
            "Girdle width",
        ),
        (
            old.tier_targets != current.tier_targets,
            "Dimensional targets",
        ),
        (
            old.tier_relations != current.tier_relations,
            "Angle relations",
        ),
        (old.tier_notes != current.tier_notes, "Tier notes"),
        (
            old.cheater_offsets_deg != current.cheater_offsets_deg,
            "Cheater offsets",
        ),
        (
            old.render_effects != current.render_effects,
            "Render effects",
        ),
        (extras_differ(old, current), "Preserved file properties"),
    ] {
        if changed {
            lines.push(format!("{label} differ"));
        }
    }
    for (index, (a, b)) in old.tiers.iter().zip(&current.tiers).enumerate() {
        if a.name != b.name {
            lines.push(format!("Tier {} name: {} → {}", index + 1, a.name, b.name));
        }
        if a.constraint != b.constraint
            || a.imported_meet != b.imported_meet
            || a.detached != b.detached
        {
            lines.push(format!("Tier {} meet instructions differ", index + 1));
        }
        if a.original_notes != b.original_notes {
            lines.push(format!("Tier {} original notes differ", index + 1));
        }
    }
    if lines.is_empty() {
        lines.push("No authoring differences.".into());
    }
    if unavailable {
        lines.push("Mast comparison unavailable: at least one state could not be solved.".into());
    }
    lines.join("\n")
}

fn extras_differ(a: &Design, b: &Design) -> bool {
    match (a.file_extras.as_deref(), b.file_extras.as_deref()) {
        (Some(a), Some(b)) => {
            a.top != b.top
                || a.preform != b.preform
                || a.material != b.material
                || a.schedule != b.schedule
                || a.history != b.history
                || a.tiers != b.tiers
                || a.concave_tiers != b.concave_tiers
        }
        (Some(a), None) | (None, Some(a)) => !a.is_empty(),
        (None, None) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::compare;

    /// Pins the line for the design's own data.
    #[test]
    fn a_changed_header_is_design_data() {
        const LINE: &str = "Design data (headers, notes, gear, symmetry or index) differ";
        let design = pleochroma_editor::EditorSession::fresh().design;
        let mut old = design.clone();
        old.meta.headers = vec!["Other".to_owned()];
        let changed = compare(old, &design, &|| false);
        assert!(changed.lines().any(|line| line == LINE), "{changed}");
        let same = compare(design.clone(), &design, &|| false);
        assert!(!same.lines().any(|line| line == LINE), "{same}");
        assert!(
            same.lines().any(|line| line == "No authoring differences."),
            "{same}"
        );
        for text in [changed, same] {
            assert!(!text.contains("chedule"), "{text}");
        }
    }
}
