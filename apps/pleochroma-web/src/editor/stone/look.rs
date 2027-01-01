//! The Stone tab's MATERIAL EFFECTS section: Frosted Girdle, Edge Rounding, Inclusion Haze
//! and "Reset This Tab".
//!
//! Mirrors the desktop Stone tab's Girdle & Edges and Clarity cards and its two-step Reset
//! This Tab (`apps/pleochroma-cut/ui/components/parameters_panel/stone_tab.slint`, with
//! `stone_effects.rs` and `viewport_material.rs` in `apps/pleochroma-cut`): the switch and
//! the sliders edit the design's own `StoneRenderEffects` through the shared rules in
//! `pleochroma_editor::stone_look` (`with_frosted_girdle`, `with_edge_rounding`, `with_haze`,
//! `effects_edit`, `reset_edit` and `look_events`), as one undo step per click or per slider
//! gesture, and every change raises the lesson events `look_events` names once the edit is in
//! the design. The picture follows at once: a finished edit schedules the save, which asks
//! the live render to compare its scene, and the design's effects are part of the scene
//! spec (`render_material` fills the overrides and the finishes).
//!
//! One slider gesture writes every move into the design (the picture follows the knob) and
//! coalesces them into one undo step on the page's clock (`coalesce_now`): the gesture's
//! first move takes the clock reading and the effects before it, every move of the gesture
//! passes that same reading, and the release ends the coalescing run and raises the events
//! of the whole gesture once. A gesture belongs to the design it started on
//! (`pleochroma_web_core::slider_gesture`): after a design switch or an Undo its moves and its
//! release edit and announce nothing.
//!
//! The desktop's saved note is always "Saved in the design." here: the browser shows no
//! view-only library design on the Stone tab. Nothing in this module reads a clock of its
//! own (the time comes from the page), a file or a thread, so it runs the same on wasm32.

use crate::{
    AppWindow, StoneModel,
    app::{
        Ctx, coalesce_now,
        push::{MessageKind, show_message},
    },
    editor::{
        guide::raise,
        inspector::{finish_no_tier, refresh},
    },
};
use pleochroma_cut_core::{Design, Edit, StoneRenderEffects};
use pleochroma_editor::{
    manipulate::GestureAnchor,
    stone_look::{
        effects_edit, look_events, reset_edit as shared_reset_edit, with_edge_rounding,
        with_frosted_girdle, with_haze,
    },
};
use pleochroma_web_core::slider_gesture::{Release, SliderGesture};
use slint::ComponentHandle;
use std::cell::Cell;

/// The coalescing key of one Inclusion Haze slider gesture: distinct from the Edge Rounding
/// key and from the drag, crystal-axis drag and angle-nudge keys.
const LOOK_HAZE_KEY: u64 = 0x5354_4C4B_0000_0001;
/// The coalescing key of one Edge Rounding slider gesture.
const LOOK_ROUNDING_KEY: u64 = 0x5354_4C4B_0000_0002;

/// One slider's gesture, holding the design's effects just before its first move.
type LookGesture = SliderGesture<StoneRenderEffects>;

thread_local! {
    /// The Inclusion Haze gesture.
    static HAZE_GESTURE: Cell<LookGesture> = const { Cell::new(SliderGesture::Idle) };
    /// The Edge Rounding gesture.
    static ROUNDING_GESTURE: Cell<LookGesture> = const { Cell::new(SliderGesture::Idle) };
}

/// The two look sliders.
#[derive(Clone, Copy)]
enum Slider {
    Haze,
    Rounding,
}

impl Slider {
    /// The coalescing key of one gesture of this slider.
    const fn key(self) -> u64 {
        match self {
            Self::Haze => LOOK_HAZE_KEY,
            Self::Rounding => LOOK_ROUNDING_KEY,
        }
    }

    /// This slider's gesture cell.
    const fn gesture(self) -> &'static std::thread::LocalKey<Cell<LookGesture>> {
        match self {
            Self::Haze => &HAZE_GESTURE,
            Self::Rounding => &ROUNDING_GESTURE,
        }
    }

    /// `before` with this slider's `value` applied (the shared `stone_look` rule).
    fn effects(self, before: StoneRenderEffects, value: f32) -> StoneRenderEffects {
        match self {
            Self::Haze => with_haze(before, value),
            Self::Rounding => with_edge_rounding(before, f64::from(value)),
        }
    }

    /// The stored gesture.
    fn state(self) -> LookGesture {
        self.gesture().with(Cell::get)
    }

    /// Stores the gesture.
    fn put(self, state: LookGesture) {
        self.gesture().with(|cell| cell.set(state));
    }

    /// Forgets a gesture without raising its events (a refused move, or a reset).
    fn clear(self) {
        self.put(SliderGesture::Idle);
    }
}

/// The design's effects, or `None` when no design is open.
fn design_effects(ctx: &Ctx) -> Option<StoneRenderEffects> {
    ctx.state
        .borrow()
        .design
        .as_ref()
        .map(|state| state.session.design.render_effects)
}

/// What one Frosted Girdle click did.
enum Commit {
    /// The design already holds those effects (no edit).
    Unchanged,
    /// The edit applied.
    Applied,
    /// The editor refused the edit with this message.
    Refused(String),
}

/// The Frosted Girdle switch: one undo step through `with_frosted_girdle`, then the lesson
/// event of the change. A refusal shows its message and puts the switch back on the design's
/// own value.
fn apply_frosted(ctx: &Ctx, on: bool) {
    let (outcome, events) = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let session = &mut design_state.session;
        let before = session.design.render_effects;
        let edit = effects_edit(&session.design, with_frosted_girdle(before, on));
        match edit {
            None => (Commit::Unchanged, Vec::new()),
            Some(edit) => match session.apply(edit) {
                Ok(_) => (
                    Commit::Applied,
                    look_events(&before, &session.design.render_effects),
                ),
                Err(error) => (Commit::Refused(error.to_string()), Vec::new()),
            },
        }
    };
    match outcome {
        Commit::Applied => {
            finish_no_tier(ctx);
            for event in events {
                raise(ctx, event);
            }
        }
        Commit::Unchanged => put_frosted_back(ctx),
        Commit::Refused(message) => {
            show_message(ctx, MessageKind::Error, &message);
            put_frosted_back(ctx);
        }
    }
}

/// Puts the Frosted Girdle switch on the design's own value.
fn put_frosted_back(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade()
        && let Some(effects) = design_effects(ctx)
    {
        ui.global::<StoneModel>()
            .set_frosted(effects.girdle_frosted);
    }
}

/// A look slider moved to `value` during a gesture: the design's effects change with every
/// move (the picture follows), coalesced into one undo step from the gesture's first move to
/// its release on the clock reading taken at the first move.
fn apply_slider(ctx: &Ctx, slider: Slider, value: f32) {
    // `None`: the move belongs to a gesture whose design is gone.
    let refused = {
        let mut app = ctx.state.borrow_mut();
        let epoch = app.design_epoch;
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let session = &mut design_state.session;
        let current = session.design.render_effects;
        let anchor = GestureAnchor::new(epoch, session.current_generation());
        let mut gesture = slider.state();
        // The first move of a gesture starts a fresh undo step; every move of the gesture
        // passes the first move's clock reading, so a long drag never splits into two steps.
        let moved = gesture.moved(anchor, coalesce_now, current);
        let refused = moved.map(|moved| {
            if moved.first {
                session.end_coalesce_run();
            }
            let refused =
                effects_edit(&session.design, slider.effects(current, value)).and_then(|edit| {
                    session
                        .apply_coalescing(edit, slider.key(), moved.now)
                        .err()
                        .map(|error| error.to_string())
                });
            gesture.applied(session.current_generation());
            refused
        });
        slider.put(gesture);
        refused
    };
    match refused {
        // The knob was dragged over another design: the controls show that design again.
        None => refresh(ctx),
        Some(Some(message)) => {
            slider.clear();
            show_message(ctx, MessageKind::Error, &message);
            // The controls show the design as it still stands.
            refresh(ctx);
        }
        Some(None) => {
            // The design summary, the pushed values and the live scene follow every move.
            finish_no_tier(ctx);
        }
    }
}

/// A look slider was let go: ends the coalescing run and raises the lesson events of the
/// whole gesture, from the effects before its first move to the design's effects now. A
/// gesture whose design is gone raises nothing and only puts the controls back.
fn release_slider(ctx: &Ctx, slider: Slider) {
    let mut gesture = slider.state();
    let (released, after) = {
        let mut app = ctx.state.borrow_mut();
        let epoch = app.design_epoch;
        let Some(design_state) = app.design.as_mut() else {
            slider.clear();
            return;
        };
        let session = &mut design_state.session;
        let released = gesture.released(GestureAnchor::new(epoch, session.current_generation()));
        if matches!(released, Release::Owned(_)) {
            session.end_coalesce_run();
        }
        (released, session.design.render_effects)
    };
    slider.put(gesture);
    match released {
        Release::Owned(before) => {
            for event in look_events(&before, &after) {
                raise(ctx, event);
            }
        }
        Release::Stale => refresh(ctx),
        Release::Idle => {}
    }
}

/// The undoable edit "Reset This Tab" makes: the design's effects back to the defaults as one
/// `Edit::SetRenderEffects`, or `None` when they already are the defaults
/// (`pleochroma_editor::stone_look::reset_edit`).
fn reset_edit(design: &Design) -> Option<Edit> {
    shared_reset_edit(design)
}

/// "Reset This Tab" confirmed: every stone effect back to the defaults as one undo step, with
/// the desktop's info message and no lesson event. The material, color and width are never
/// touched.
fn reset_tab(ctx: &Ctx) {
    let outcome = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let session = &mut design_state.session;
        session.end_coalesce_run();
        let edit = reset_edit(&session.design);
        edit.map_or(Ok(false), |edit| {
            session
                .apply(edit)
                .map(|_| true)
                .map_err(|error| error.to_string())
        })
    };
    Slider::Haze.clear();
    Slider::Rounding.clear();
    match outcome {
        Ok(applied) => {
            if applied {
                finish_no_tier(ctx);
            }
            show_message(ctx, MessageKind::Info, "Stone effects reset.");
        }
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Registers the MATERIAL EFFECTS section's callbacks and Reset This Tab.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<StoneModel>();
    let c = ctx.clone();
    model.on_frosted_toggled(move |on| apply_frosted(&c, on));
    let c = ctx.clone();
    model.on_rounding_moved(move |value| apply_slider(&c, Slider::Rounding, value));
    let c = ctx.clone();
    model.on_rounding_released(move || release_slider(&c, Slider::Rounding));
    let c = ctx.clone();
    model.on_haze_moved(move |value| apply_slider(&c, Slider::Haze, value));
    let c = ctx.clone();
    model.on_haze_released(move || release_slider(&c, Slider::Haze));
    let c = ctx.clone();
    model.on_reset_confirmed(move || reset_tab(&c));
}
