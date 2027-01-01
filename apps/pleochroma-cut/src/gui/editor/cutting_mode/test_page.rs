//! An open page of Cutting Mode for tests, without a worker thread.

use super::{
    super::state::EditorState, Loading, Snapshot, deliver, io::Done,
    preparation::prepare_with_default, setup_cutting_mode, snapshot,
};
use crate::{CuttingModeModel, MainWindow};
use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};
use pleochroma_editor::{cutting_mode::progress::Progress, session::EditorSession};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

/// The standard round brilliant on a block.
pub(super) fn round() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The steps and the stone of the design in `state`, as the worker hands them over.
pub(super) fn loading(state: &Rc<RefCell<EditorState>>) -> Loading {
    let Snapshot::Ready(design, watch) = snapshot(state) else {
        panic!("the editor holds no readable design");
    };
    let prepared = prepare_with_default(&design, &[], None, &AtomicBool::new(false))
        .expect("the design solves");
    Loading {
        watch,
        plan: Arc::new(prepared.plan),
        stone: Arc::new(prepared.stone),
    }
}

/// A window with Cutting Mode wired to `design` and an empty library in memory, its page of the
/// first step installed as after the marks were read. No thread has started.
pub(super) fn open_page(design: Design) -> (MainWindow, Rc<RefCell<EditorState>>) {
    let ui = MainWindow::new().expect("the window is built");
    let state = Rc::new(RefCell::new(EditorState::fresh_from_session(
        EditorSession::with_history(design, History::new()),
    )));
    let db = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("an in-memory database"),
    ));
    setup_cutting_mode(&ui, &state, &db);
    ui.global::<CuttingModeModel>().set_open(true);
    deliver::install(&ui, loading(&state), Done::Loaded(Ok(Progress::default())));
    (ui, state)
}
