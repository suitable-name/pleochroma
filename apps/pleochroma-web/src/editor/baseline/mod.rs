//! The Baseline: the copy of the design that every later change is read against, and the
//! store whose figures the Baseline strip and the figures card show.
//!
//! # What the store holds
//!
//! One [`DesignSnapshot`] -- the design, its solved masts when known and the label the
//! comparison header shows -- with the `epoch` it was installed at and how it came to be
//! ([`Origin`]). The epoch differs on every install and on every release, so a figure or a
//! pending job of another Baseline is told apart ([`marker`], [`current`]). The store lives
//! in the page's memory for the page's lifetime only; a reload starts without a Baseline.
//!
//! # Origins
//!
//! The Baseline is replaced by
//!
//! - a design opening: `WebApp::replace_design` (`src/app/state.rs`) calls
//!   [`install_opened`] with the new design epoch and generation; the first solve of that
//!   generation fills the missing masts through the book's feed flag,
//! - Optimize applied: `editor::optimize` calls [`install`] with [`Origin::Optimize`],
//! - Retarget applied: `editor::retarget` calls [`install`] with [`Origin::Retarget`],
//! - Set as Baseline: [`set_from_design_now`] solves as needed and installs
//!   the open design with [`Origin::Set`]; other places that set a given design call
//!   [`set_baseline_to`] directly.
//!
//! An empty design (no tiers) has no Baseline: installing one clears the held Baseline.
//! A Baseline installed after a Retarget Apply carries [`SnapshotOrigin::RetargetApply`],
//! which the Optimize comparison reads as its "Original" reference ([`original_for_compare`]).
//!
//! # Figures
//!
//! The figures of the Baseline and of the design now are scored in the figures Worker through
//! `crate::figures::submit` ([`figures`]); the page never scores them itself. The rules --
//! which side is scored next, when a new score is due and what the strip shows -- are
//! `pleochroma_editor::baseline_view::BaselineBook`, which [`figures`] drives on a timer.
//! [`baseline_figures`], [`design_figures`] and [`solved_masts`] read the book's answers, and
//! [`toggle_tilt`] is "Measure Tilt" / "Stop Measuring".
//!
//! Compare to Baseline ([`open_compare`], in `compare.rs`) diffs the Baseline against the
//! design now with `pleochroma_editor::snapshot`'s `compare_rows`, `compare_label` and
//! `compare_summary` and opens the Compare to Baseline panel (`BaselineCompareModel`).

mod compare;
pub mod figures;
pub use compare::open_compare;
pub use figures::{baseline_figures, design_figures, refresh_optics, solved_masts, toggle_tilt};

use crate::{
    AppWindow, BaselineCompareModel, BaselineModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        solve::with_solved,
        state::WebApp,
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    baseline_view::{Origin, SET_BASELINE_EDITED, SetFate, SetRequest, set_text},
    guide::solving_events::SNAPSHOT_TAKEN,
    snapshot::{DesignSnapshot, SnapshotOrigin},
    view_model::yield_report::design_label_text,
};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};

thread_local! {
    /// The held Baseline, if any.
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    /// The epoch of the last install or release; see [`marker`].
    static EPOCH: Cell<u64> = const { Cell::new(0) };
}

/// The Baseline store: the snapshot, the epoch it was installed at and how it came to be.
struct Held {
    snapshot: DesignSnapshot,
    epoch: u64,
    origin: Origin,
}

/// The next epoch, always greater than `floor` and than the previous one.
fn bump_epoch(floor: u64) -> u64 {
    EPOCH.with(|epoch| {
        let next = epoch.get().saturating_add(1).max(floor);
        epoch.set(next);
        next
    })
}

/// Clears the held Baseline and bumps the epoch past `floor`, so readers see another
/// Baseline.
fn clear(floor: u64) -> u64 {
    let epoch = bump_epoch(floor);
    HELD.with(|cell| *cell.borrow_mut() = None);
    epoch
}

/// The epoch of the held Baseline and whether one is held. The epoch changes on every install
/// and on every release, so a reader can tell which Baseline its figures belong to.
#[must_use]
pub fn marker() -> (u64, bool) {
    HELD.with(|cell| (EPOCH.with(Cell::get), cell.borrow().is_some()))
}

/// A copy of the held Baseline with the epoch it was read at, for scoring it or reverting a
/// tier to it; `None` without one.
#[must_use]
pub fn current() -> Option<(u64, DesignSnapshot)> {
    HELD.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|held| (held.epoch, held.snapshot.clone()))
    })
}

/// The held Baseline when it was installed after a Retarget Apply, as the Optimize
/// comparison's "Original" reference: the desktop marks that snapshot `from_retarget_apply`,
/// which the shared crate stores as [`SnapshotOrigin::RetargetApply`]. `None` without a
/// Baseline or when it came from another origin.
#[must_use]
pub fn original_for_compare() -> Option<DesignSnapshot> {
    HELD.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|held| held.snapshot.origin == SnapshotOrigin::RetargetApply)
            .map(|held| held.snapshot.clone())
    })
}

/// The word the strip label uses for how the held Baseline came to be.
fn held_origin() -> Origin {
    HELD.with(|cell| {
        cell.borrow()
            .as_ref()
            .map_or(Origin::Set, |held| held.origin)
    })
}

/// Stores `solved` into the held Baseline when it is still Baseline `epoch`, still without
/// masts and the mast count fits its design: a Baseline installed without a solve (a design
/// just opened or applied) gets its masts from the first solve of that generation.
fn fill_masts(epoch: u64, solved: &[SolvedTier]) {
    HELD.with(|cell| {
        if let Some(held) = cell.borrow_mut().as_mut()
            && held.epoch == epoch
            && held.snapshot.solved.is_none()
            && solved.len() == held.snapshot.design.tiers.len()
        {
            held.snapshot.solved = Some(solved.to_vec());
        }
    });
}

/// Holds `design`, solved to `solved` when known, as the Baseline the cutter chose
/// ([`Origin::Set`]): "Set as Baseline" and every place that sets a given design. An empty
/// design holds no Baseline. Shows `Baseline set: "label".` and reports the Baseline to a
/// running lesson.
pub fn set_baseline_to(ctx: &Ctx, design: &Design, solved: Option<Vec<SolvedTier>>, label: &str) {
    if design.tiers.is_empty() {
        let epoch = clear(0);
        figures::installed(epoch, Origin::Set, None, design);
        if let Some(ui) = ctx.ui.upgrade() {
            ui.global::<BaselineModel>().set_has_baseline(false);
        }
        return;
    }
    let epoch = bump_epoch(0);
    HELD.with(|cell| {
        *cell.borrow_mut() = Some(Held {
            snapshot: DesignSnapshot {
                design: design.clone(),
                solved,
                label: label.to_owned(),
                origin: SnapshotOrigin::Taken,
            },
            epoch,
            origin: Origin::Set,
        });
    });
    figures::installed(epoch, Origin::Set, None, design);
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<BaselineModel>().set_has_baseline(true);
    }
    show_message(ctx, MessageKind::Success, &set_text(label));
    crate::editor::guide::raise(ctx, SNAPSHOT_TAKEN);
}

/// What a "Set as Baseline" asked now would be asked over.
fn set_request(app: &WebApp) -> SetRequest {
    SetRequest {
        design_epoch: app.design_epoch,
        generation: app
            .design
            .as_ref()
            .map(|state| state.session.current_generation()),
        baseline_epoch: marker().0,
        intent: app.baseline_intent,
    }
}

/// "Set as Baseline": holds the open design, solved first when its masts are not known, as the
/// Baseline ([`Origin::Set`]). A text typed and not entered is applied first, whichever button
/// asked. Without a design it refuses with the desktop's sentence. A
/// solve that ends after the design was replaced or edited, or after another Baseline was
/// set, sets nothing ([`SetRequest::fate`]).
pub fn set_from_design_now(ctx: &Ctx) {
    if !crate::editor::settle_typed(ctx) {
        return;
    }
    if ctx.state.borrow().design.is_none() {
        show_message(ctx, MessageKind::Info, "Open or create a design first.");
        return;
    }
    let asked = {
        let mut app = ctx.state.borrow_mut();
        app.baseline_intent = app.baseline_intent.wrapping_add(1);
        set_request(&app)
    };
    with_solved(ctx, move |ctx, solved| {
        let now = set_request(&ctx.state.borrow());
        match asked.fate(now) {
            SetFate::Install => {}
            SetFate::DesignEdited => {
                show_message(ctx, MessageKind::Info, SET_BASELINE_EDITED);
                return;
            }
            SetFate::Superseded => return,
        }
        let (design, label) = {
            let app = ctx.state.borrow();
            let Some(state) = app.design.as_ref() else {
                return;
            };
            (
                state.session.design.clone(),
                design_label_text(state.asc_filename.as_deref()),
            )
        };
        set_baseline_to(ctx, &design, solved.ok(), &label);
    });
}

/// Holds the open design as the Baseline for `origin`, after an Optimize or a Retarget apply.
/// Its masts arrive with the next solve of this generation; an empty design holds no
/// Baseline. Does nothing without a design. A Retarget apply keeps its snapshot marked as
/// one ([`SnapshotOrigin::RetargetApply`]).
pub fn install(ctx: &Ctx, origin: Origin) {
    let (design, label, generation) = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        (
            state.session.design.clone(),
            design_label_text(state.asc_filename.as_deref()),
            state.session.current_generation(),
        )
    };
    if design.tiers.is_empty() {
        let epoch = clear(0);
        figures::installed(epoch, origin, None, &design);
        if let Some(ui) = ctx.ui.upgrade() {
            ui.global::<BaselineModel>().set_has_baseline(false);
        }
        return;
    }
    let snapshot_origin = if origin == Origin::Retarget {
        SnapshotOrigin::RetargetApply
    } else {
        SnapshotOrigin::Taken
    };
    let epoch = bump_epoch(0);
    HELD.with(|cell| {
        *cell.borrow_mut() = Some(Held {
            snapshot: DesignSnapshot {
                design: design.clone(),
                solved: None,
                label,
                origin: snapshot_origin,
            },
            epoch,
            origin,
        });
    });
    figures::installed(epoch, origin, Some(generation), &design);
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<BaselineModel>().set_has_baseline(true);
    }
}

/// Holds the design just opened as the Baseline ([`Origin::Opened`]). `epoch` is the design's
/// epoch and `awaiting` the generation whose first solve fills the missing masts; the store's
/// own epoch is bumped past the previous one and `epoch`. `label` names the design, as
/// `design_label_text` builds it from the opened `.asc` name.
///
/// A design opened with no tiers holds no Baseline. Either way the figures of the design
/// before it are dropped, and the Baseline a previous design left behind.
pub fn install_opened(design: &Design, epoch: u64, awaiting: u64, label: &str) {
    let epoch = bump_epoch(epoch);
    if design.tiers.is_empty() {
        HELD.with(|cell| *cell.borrow_mut() = None);
        figures::installed(epoch, Origin::Opened, Some(awaiting), design);
        return;
    }
    HELD.with(|cell| {
        *cell.borrow_mut() = Some(Held {
            snapshot: DesignSnapshot {
                design: design.clone(),
                solved: None,
                label: label.to_owned(),
                origin: SnapshotOrigin::Taken,
            },
            epoch,
            origin: Origin::Opened,
        });
    });
    figures::installed(epoch, Origin::Opened, Some(awaiting), design);
}

/// The toast after the figures card's copy reaches the clipboard (the desktop's
/// `LibraryModel.copy_text` toast).
const FIGURES_COPIED: &str = "Copied to clipboard!";

/// Registers the Baseline callbacks (the Compare to Baseline panel's and the Baseline model's,
/// the figures card's copy included), pushes the tilt range words and starts the figures timer.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let compare_model = ui.global::<BaselineCompareModel>();
    let c = ctx.clone();
    compare_model.on_close(move || {
        if let Some(ui) = c.ui.upgrade() {
            ui.global::<BaselineCompareModel>().set_compare_open(false);
        }
    });
    let baseline = ui.global::<BaselineModel>();
    let c = ctx.clone();
    baseline.on_set_baseline(move || set_from_design_now(&c));
    let c = ctx.clone();
    baseline.on_compare(move || {
        if crate::editor::settle_typed(&c) {
            open_compare(&c);
        }
    });
    let c = ctx.clone();
    baseline.on_measure_tilt(move || toggle_tilt(&c));
    let c = ctx.clone();
    baseline.on_copy_text(move |text| {
        // A card without figures has no text; copying it would empty the clipboard.
        if text.is_empty() {
            return;
        }
        let c = c.clone();
        crate::io::clipboard::copy_text(text.as_str(), move |result| match result {
            Ok(()) => show_message(&c, MessageKind::Success, FIGURES_COPIED),
            Err(message) => show_message(&c, MessageKind::Error, &message),
        });
    });
    figures::push_tilt_words(ui);
    figures::wire(ctx);
}
