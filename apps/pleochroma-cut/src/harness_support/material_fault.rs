//! The one-shot faults of materials and colors: a design that refuses an explicit material
//! apply, and a color solve that comes to nothing.

use pleochroma_cut_core::Edit;
use super::fault_guard::{ArmedFault, OneShot};

/// Whether the next explicit material apply is refused.
static REFUSE_NEXT_MATERIAL_APPLY: OneShot<()> = OneShot::new();

/// Makes the design refuse the next explicit material apply.
///
/// That is the apply of Save & Apply, the planner's "Use Color" and the Material Reference's
/// color. The edit that reaches the design is one its own validation rejects (a girdle width
/// that is no number), so the refusal and its sentence are the production ones. The guard disarms
/// a fault that no apply reached and reports it.
pub fn refuse_next_material_apply() -> ArmedFault {
    REFUSE_NEXT_MATERIAL_APPLY.arm((), "the refused material apply")
}

/// Whether the next finished color solve is thrown away.
static FAIL_NEXT_COLOR_SOLVE: OneShot<()> = OneShot::new();

/// Makes the next color-editor solve that finishes come to nothing, as a failed one does.
///
/// The guard disarms a fault that no solve reached and reports it.
pub fn fail_next_color_solve() -> ArmedFault {
    FAIL_NEXT_COLOR_SOLVE.arm((), "the color solve that comes to nothing")
}

/// Consumes the fault armed by [`fail_next_color_solve`].
pub fn take_color_solve_fault() -> bool {
    FAIL_NEXT_COLOR_SOLVE.take_if(|()| true).is_some()
}

/// `edit`, or the refused edit when [`refuse_next_material_apply`] armed one.
pub fn material_edit_or_fault(edit: Edit) -> Edit {
    if REFUSE_NEXT_MATERIAL_APPLY.take_if(|()| true).is_some() {
        Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(f64::NAN),
        }
    } else {
        edit
    }
}
