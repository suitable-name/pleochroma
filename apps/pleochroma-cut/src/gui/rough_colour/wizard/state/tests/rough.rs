//! What the planner's context replaces: the rough, or only the saved plan.

use super::*;
use crate::gui::rough_colour::wizard::fitwork::SurfaceChoice;
use std::{collections::BTreeSet, path::PathBuf};

/// What is left after a change of the context.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Left {
    /// Nothing was replaced.
    Everything,
    /// Another plan of the same rough.
    PlanGone,
    /// Another rough.
    RoughGone,
}

/// A window that worked on rough 7 of saved plan 1.
fn worked_rough() -> State {
    let mut state = State::new();
    state.context = Some(context(7, Some(1)));
    state.sync_views();
    state.windows = BTreeSet::from([4, 5]);
    state.marks.click(0, [1.0, 2.0]);
    state.pending_first = Some(state.marks.polylines());
    state.surface = SurfaceChoice::FrostedAuto;
    state.geometry = Some(one_zone());
    let fitted = fitted_state();
    state.prepared[0] = fitted.prepared[0].clone();
    state.fit = fitted.fit;
    state.files[0].stone = Some(PathBuf::from("stone.tif"));
    state.files[0].second = Some(PathBuf::from("second.tif"));
    state.files[0].white = vec![PathBuf::from("white.tif")];
    state.files[0].dark = vec![PathBuf::from("dark.tif")];
    state.loaded_colour = Some(LoadedColour {
        revision: ColourRevision::default(),
        plan_saved: false,
    });
    state.stored_offer = StoredOffer::Settled;
    state
}

fn expect_left(state: &State, left: Left, row: &str) {
    let plan_kept = left == Left::Everything;
    let rough_kept = left != Left::RoughGone;
    assert_eq!(state.geometry.is_some(), plan_kept, "{row}: zones");
    assert_eq!(state.prepared[0].is_some(), plan_kept, "{row}: view");
    assert!(state.prepared[1..].iter().all(Option::is_none), "{row}");
    assert_eq!(state.fit.is_some(), plan_kept, "{row}: fit");
    assert_eq!(state.loaded_colour.is_some(), plan_kept, "{row}: color");
    assert_eq!(
        state.stored_offer,
        if plan_kept {
            StoredOffer::Settled
        } else {
            StoredOffer::Due
        },
        "{row}: offer"
    );
    assert_eq!(state.windows.len(), if rough_kept { 2 } else { 0 }, "{row}");
    assert_eq!(state.marks.polylines().len(), usize::from(rough_kept), "{row}");
    assert_eq!(state.pending_first.is_some(), rough_kept, "{row}");
    assert_eq!(
        state.surface,
        if rough_kept {
            SurfaceChoice::FrostedAuto
        } else {
            SurfaceChoice::Polished
        },
        "{row}: surface"
    );
    let files = &state.files[0];
    assert_eq!(files.stone.is_some(), rough_kept, "{row}: stone");
    assert_eq!(files.second.is_some(), rough_kept, "{row}: second");
    assert_eq!((files.white.len(), files.dark.len()), (1, 1), "{row}");
}

#[test]
fn another_rough_keeps_only_the_frames_of_the_empty_rig() {
    let mut state = worked_rough();
    assert!(state.take_context(Some(context(8, None))));
    expect_left(&state, Left::RoughGone, "another mesh");
    assert_eq!(state.context.as_ref().map(|c| c.mesh_id), Some(8));
}

#[test]
fn another_plan_of_the_same_rough_keeps_windows_marks_and_photos() {
    type Binding = Option<(u64, Option<i64>)>;
    let of = |binding: Binding| binding.map(|(mesh, plan)| context(mesh, plan));
    let rows: [(Binding, Binding, bool, Left); 7] = [
        (Some((7, Some(1))), Some((7, Some(2))), true, Left::PlanGone),
        (Some((7, Some(1))), Some((7, None)), true, Left::PlanGone),
        (Some((7, None)), Some((7, Some(1))), false, Left::Everything),
        (Some((7, Some(1))), Some((7, Some(1))), false, Left::Everything),
        (Some((7, Some(1))), None, true, Left::RoughGone),
        (None, Some((7, Some(1))), true, Left::RoughGone),
        (None, None, false, Left::Everything),
    ];
    for (before, after, replaced, left) in rows {
        let row = format!("{before:?} to {after:?}");
        let mut state = worked_rough();
        state.context = of(before);
        let mut next = of(after);
        if let Some(context) = next.as_mut() {
            context.rough_name = "New".to_owned();
        }
        assert_eq!(state.take_context(next), replaced, "{row}");
        expect_left(&state, left, &row);
        assert_eq!(
            state.context.as_ref().map(|c| c.rough_name.as_str()),
            after.map(|_| "New"),
            "{row}"
        );
    }
}
