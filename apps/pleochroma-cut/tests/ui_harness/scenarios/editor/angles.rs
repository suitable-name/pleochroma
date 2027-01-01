//! Typing the angle of a tier in a scenario.

use crate::support::Ctx;
use pleochroma_cut::{
    EditorModel, MainWindow, harness_effects::judges::verdicts::pavilion_angle_problem,
    harness_support,
};
use slint::{ComponentHandle, Model};

/// Types `degrees`, which has no sign, as the angle of the Pavilion tier, as the cutter does.
///
/// Returns its row; a missing tier or an angle that did not arrive is a finding. It does not
/// pump, so a caller can act before the debounce of the edit has passed.
pub(in super::super) fn set_pavilion_angle(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    degrees: f64,
) -> Option<i32> {
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_tiers();
    let found = (0..tiers.row_count())
        .find(|&i| {
            tiers
                .row_data(i)
                .is_some_and(|row| row.name.to_lowercase().contains("pavilion"))
        })
        .and_then(|at| i32::try_from(at).ok().map(|row| (at, row)));
    let stored = found.and_then(|(at, row)| {
        editor.invoke_inline_set_angle(row, format!("{degrees}").into());
        // The stored tiers are flat and in the order of the table's rows.
        harness_support::editor_tiers()
            .and_then(|(_, flat)| flat.get(at).map(|tier| tier.angle_deg))
    });
    if let Some(problem) = pavilion_angle_problem(stored, degrees) {
        ctx.expect(false, "pavilion-angle", problem);
        return None;
    }
    found.map(|(_, row)| row)
}
