//! What the unit tests of the tilt curves share: a stone that can be measured, curves, keys and
//! a landed sweep.

use super::{
    SweepState,
    ledger::{AxesCacheKey, Wanted},
    measurement_key, split_axes,
    sweep_worker::{Landing, SweepJob, SweepWorker, paths_of},
};
use crate::{
    ActivityModel, MainWindow,
    bridge::{
        export_thread::SceneSnapshot,
        render_thread::{PlanesOwner, RenderContext},
    },
    gui::tilt::extras::{SweepExtras, tests::extras_from},
};
use pleochroma::{color::metrics::AxisProfile, optics::materials::GemMaterial};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

/// The longest a step of a test waits for a worker before the test fails.
pub(super) const GUARD: Duration = Duration::from_secs(60);

/// A context that holds a render job's stone of `material`, which can be measured without an
/// editor.
pub(in crate::gui::tilt) fn measurable(material: &str) -> Arc<Mutex<RenderContext>> {
    Arc::new(Mutex::new(RenderContext {
        planes_owner: PlanesOwner::Job { job_id: 1 },
        material_name: material.to_owned(),
        ..RenderContext::default()
    }))
}

/// The four axes of a sweep with the given brilliance.
pub(super) fn axes(brilliance: f32, measured: bool) -> Vec<AxisProfile> {
    vec![
        AxisProfile {
            brilliance: [brilliance; 181],
            extinction: [3.0; 181],
            windowing: [5.0; 181],
            measured,
            extras: Some(Box::new(extras_from(|_, _| brilliance))),
        };
        4
    ]
}

/// A key of a built-in material and a stone.
pub(super) fn key(material: &str, planes_hash: u64) -> AxesCacheKey {
    AxesCacheKey {
        material: GemMaterial::by_name(material).expect("a built-in material"),
        planes_hash,
    }
}

/// The key a real request for `ctx` has.
pub(super) fn key_of(ctx: &Mutex<RenderContext>) -> AxesCacheKey {
    let scene = SceneSnapshot::capture_finished(ctx, None).expect("the scene captures");
    measurement_key(
        &scene.active_planes,
        &scene.tools,
        &scene.facet_finishes,
        &scene.material,
    )
}

/// The landing of a sweep of `key` that was launched just now.
pub(super) fn landing(state: &SweepState, key: AxesCacheKey, axes: Vec<AxisProfile>) -> Landing {
    let wanted = state.lock().request(&key, true);
    let Wanted::Launch(number) = wanted else {
        unreachable!("again always launches");
    };
    let extras = SweepExtras::of(&axes);
    let rows = split_axes(axes);
    let paths = [paths_of(&rows.0), paths_of(&rows.1), paths_of(&rows.2)];
    Landing {
        rows,
        paths,
        extras,
        key,
        ledger: Arc::clone(&state.ledger),
        number,
        activity_id: 0,
    }
}

/// Lands a sweep of `key` in `ui`; without an event loop no landing comes by itself.
pub(super) fn land(ui: &MainWindow, state: &SweepState, key: AxesCacheKey, axes: Vec<AxisProfile>) {
    landing(state, key, axes).apply(ui);
}

/// A state whose worker keeps every job instead of running it.
pub(super) fn recording() -> (SweepState, mpsc::Receiver<SweepJob>) {
    let (sent, jobs) = mpsc::channel();
    let worker = SweepWorker::with(
        move |job, _turn| {
            let _ = sent.send(job);
        },
        |_, _| {},
    );
    (SweepState::with_worker(worker), jobs)
}

/// Counts the sweeps `ui` starts: `ActivityModel.start_external` answers 1, 2, 3 and so on.
pub(super) fn launches(ui: &MainWindow) -> Rc<Cell<i32>> {
    let count = Rc::new(Cell::new(0));
    let own = Rc::clone(&count);
    ui.global::<ActivityModel>()
        .on_start_external(move |_, _, _| {
            own.set(own.get() + 1);
            own.get()
        });
    count
}
