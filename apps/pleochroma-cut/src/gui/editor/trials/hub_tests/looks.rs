//! What a look of the Trials timer costs: the history and the key are read once per change, the
//! view is built once per changed input, and "Record Every Change" keeps its own memory.

use super::{
    super::{Hub, Moment, ViewSeen, test_support::material_row},
    girdle, keep, look,
};
use crate::gui::editor::state::EditorState;
use pleochroma_vault::db::sqlite::{Database, MaterialsRevision};
use slint::SharedString;
use std::{cell::RefCell, rc::Rc, time::Duration};

/// The inputs of a view over the snapshot the hub keeps, with a quiet strip and no run.
fn inputs(hub: &Hub) -> ViewSeen {
    ViewSeen {
        moment: hub.seen.as_ref().map(|(moment, _)| *moment),
        baseline: (0, false),
        label: SharedString::new(),
        figures: None,
        rescoring: false,
        measuring: false,
    }
}

/// One look of the timer, with the view on screen or not.
fn timer_look(
    hub: &mut Hub,
    state: &RefCell<EditorState>,
    materials: Option<MaterialsRevision>,
    showing: bool,
) {
    let _ = hub.snap_of(state, materials);
    let seen = inputs(hub);
    if hub.view_due(showing, &seen) {
        hub.view_built(seen);
    }
    if !showing {
        hub.seen_view = None;
    }
}

/// Ten or a hundred of them.
fn timer_looks(
    hub: &mut Hub,
    state: &RefCell<EditorState>,
    materials: Option<MaterialsRevision>,
    showing: bool,
    count: u32,
) -> (u32, u32) {
    for _ in 0..count {
        timer_look(hub, state, materials, showing);
    }
    (hub.snaps, hub.views)
}

fn open_design() -> RefCell<EditorState> {
    let mut fresh = EditorState::fresh();
    fresh.has_design = true;
    RefCell::new(fresh)
}

/// Two materials revisions of one library, before and after a save.
fn two_revisions() -> (Option<MaterialsRevision>, Option<MaterialsRevision>) {
    let db = Database::new(Some(":memory:")).expect("an in-memory library");
    let before = db.materials_revision().expect("the revision is read");
    db.save_custom_material(&material_row("My Quartz", 1.54))
        .expect("the material saves");
    let after = db.materials_revision().expect("the revision is read");
    assert_ne!(before, after);
    (Some(before), Some(after))
}

#[test]
fn an_idle_look_copies_and_builds_nothing() {
    let (first, second) = two_revisions();
    let mut hub = Hub::default();
    let state = open_design();
    for n in 0..200_u32 {
        state
            .borrow_mut()
            .apply(girdle(0.01_f64.mul_add(f64::from(n), 5.0)))
            .expect("the edit applies");
    }
    keep(&mut hub, &state.borrow());

    assert_eq!(timer_looks(&mut hub, &state, first, true, 100), (1, 1));

    state
        .borrow_mut()
        .apply(girdle(8.0))
        .expect("the edit applies");
    assert_eq!(timer_looks(&mut hub, &state, first, true, 10), (2, 2));

    // An action builds whatever `view_due` says.
    let _ = hub.book.toggle_star(1);
    let _ = hub.snap_of(&state, first);
    let seen = inputs(&hub);
    hub.view_built(seen);
    assert_eq!(timer_looks(&mut hub, &state, first, true, 10), (2, 3));

    assert_eq!(timer_looks(&mut hub, &state, second, true, 10), (3, 4));

    state
        .borrow_mut()
        .apply(girdle(9.0))
        .expect("the edit applies");
    assert_eq!(timer_looks(&mut hub, &state, second, false, 10), (4, 4));
    assert_eq!(timer_looks(&mut hub, &state, second, true, 10), (4, 5));
}

/// The inputs of a quiet view.
fn quiet() -> ViewSeen {
    ViewSeen {
        moment: None,
        baseline: (0, false),
        label: SharedString::new(),
        figures: None,
        rescoring: false,
        measuring: false,
    }
}

#[test]
fn the_view_is_built_when_one_of_its_inputs_changed() {
    let mut hub = Hub::default();
    assert!(hub.view_due(true, &quiet()), "never built");
    hub.view_built(quiet());
    assert!(!hub.view_due(true, &quiet()));

    let moment = Some(Moment {
        epoch: 1,
        generation: 1,
        has_design: true,
        materials: None,
    });
    let label = SharedString::from("Baseline");
    let figures = Some(("key".to_owned(), None));
    let changed = [
        ViewSeen { moment, ..quiet() },
        ViewSeen {
            baseline: (1, false),
            ..quiet()
        },
        ViewSeen {
            label: label.clone(),
            ..quiet()
        },
        ViewSeen {
            figures: figures.clone(),
            ..quiet()
        },
        ViewSeen {
            rescoring: true,
            ..quiet()
        },
        ViewSeen {
            measuring: true,
            ..quiet()
        },
    ];
    for now in &changed {
        assert!(hub.view_due(true, now), "{now:?}");
    }

    hub.book_changed = true;
    assert!(hub.view_due(true, &quiet()), "the list changed");
    hub.view_built(quiet());
    assert!(!hub.book_changed);
    assert!(!hub.view_due(true, &quiet()));

    hub.book_changed = true;
    let everything = ViewSeen {
        moment,
        baseline: (1, true),
        label,
        figures,
        rescoring: true,
        measuring: true,
    };
    assert!(!hub.view_due(false, &everything), "hidden");
}

#[test]
fn a_held_editor_keeps_the_last_look() {
    let mut hub = Hub::default();
    let state = open_design();
    {
        let held = state.borrow_mut();
        assert!(hub.snap_of(&state, None).is_none(), "nothing was looked at");
        drop(held);
    }

    let first = hub.snap_of(&state, None).expect("the state is free");
    hub.book.current_key.clone_from(&first.key);
    assert_eq!(hub.snaps, 1);

    let held = state.borrow_mut();
    let kept = hub.snap_of(&state, None).expect("the last look is kept");
    drop(held);
    assert!(Rc::ptr_eq(&first, &kept));
    assert_eq!(hub.snaps, 1);

    let free = hub.snap_of(&state, None).expect("the state is free");
    assert!(Rc::ptr_eq(&first, &free));
    assert_eq!(hub.snaps, 1);
    assert_eq!(hub.book.current_key, first.key);
}

#[test]
fn an_edit_seen_first_by_an_action_is_still_recorded() {
    let mut hub = Hub::default();
    hub.book.every_change = true;
    let state = open_design();
    look(&mut hub, &state, 0);
    state
        .borrow_mut()
        .apply(girdle(5.0))
        .expect("the edit applies");
    let _ = hub.snap_of(&state, None);
    let at = hub.started + Duration::from_millis(2_000);
    hub.record_edits(&state, at);
    assert_eq!(hub.book.list.len(), 1);
    let later = hub.started + Duration::from_millis(4_000);
    hub.record_edits(&state, later);
    assert_eq!(hub.book.list.len(), 1);

    let mut hub = Hub::default();
    hub.book.every_change = true;
    let state = open_design();
    look(&mut hub, &state, 0);
    state
        .borrow_mut()
        .apply(girdle(5.0))
        .expect("the edit applies");
    let _ = hub.snap_of(&state, None);
    let held = state.borrow_mut();
    let at = hub.started + Duration::from_millis(2_000);
    hub.record_edits(&state, at);
    drop(held);
    assert!(hub.book.list.is_empty(), "the editor was held");
    let later = hub.started + Duration::from_millis(4_000);
    hub.record_edits(&state, later);
    assert_eq!(hub.book.list.len(), 1);
}
