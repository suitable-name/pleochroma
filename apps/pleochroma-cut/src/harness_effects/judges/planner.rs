//! What the Rough Planner scenarios must see to count, over plain values.

#[cfg(test)]
mod tests;

/// Why a plan made after every design was restored does not show restored designs; `None` when
/// it does.
#[must_use]
pub fn replanned_problem(restored: &[i32], planned: &[i32]) -> Option<String> {
    if planned.is_empty() {
        return Some("the plan's first layout names no design".to_owned());
    }
    planned
        .iter()
        .find(|id| !restored.contains(id))
        .map(|id| format!("design {id} was never excluded"))
}

/// Why the folded line of the Rough step does not show a block `wanted` mm wide; `None` when it
/// does.
#[must_use]
pub fn width_problem(step: &str, summary: &str, wanted: &str) -> Option<String> {
    (!summary.starts_with(&format!("Block {wanted} \u{d7} ")))
        .then(|| format!("{step}: the rough reads {summary:?}, not {wanted} mm"))
}

/// Why a stored rough is not `wanted_mm` wide; `None` when it is.
#[must_use]
pub fn stored_width_problem(step: &str, stored_mm: f64, wanted_mm: f64) -> Option<String> {
    let close = (stored_mm - wanted_mm).abs() < 1e-9;
    (!close).then(|| format!("{step}: the stored rough is {stored_mm} mm wide, not {wanted_mm}"))
}
