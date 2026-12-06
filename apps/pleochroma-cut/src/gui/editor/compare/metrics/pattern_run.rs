//! The pattern rating thread of the compare window: the request it runs, the report it posts to
//! the UI thread and the guard that makes sure the end of a run is always reported.
//!
//! Slint-free, like `super` (which keeps the state of a run). The rating traces the rock stack of
//! each side (13 poses, grid 64, about 33 units a side) under the grading tray and hands back the
//! figures and the four maps. `super::host` starts it as soon as the strip is shown ("Rate the
//! Pattern" only starts it again after a failure) and posts the report onto the UI thread, where
//! the maps become images.

use pleochroma::{
    color::metrics::{
        FinishedStone, PatternFigures, PatternRequest, evaluate_pattern_stack_finished,
        pattern_figures,
    },
    optics::{materials::GemMaterial, raytracer::FacetFinish},
    renderer::{PatternLayer, pattern_map_rgba},
};
use pleochroma_cut_core::optimize::canonical_environment;
use pleochroma_solid::preview::StoneGeometryBuf;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

/// The side of a map in pixels (4 px a cell at grid 64).
pub(in crate::gui::editor::compare) const MAP_SIZE: u32 = 256;

/// One side of a pattern run: the stone, the finish of each of its facets and its material.
pub(in crate::gui::editor::compare) struct PatternSide {
    /// The planes and concave tools.
    pub(super) stone: StoneGeometryBuf,
    /// The frosted facets and girdle (`CompareSide::finishes`); empty for a polished stone.
    pub(super) finishes: Vec<FacetFinish>,
    /// The material the figures are measured in.
    pub(super) material: GemMaterial,
}

/// What a pattern run needs, owned so it can move to its thread.
pub(in crate::gui::editor::compare) struct PatternRunRequest {
    /// The run number the report carries.
    pub(in crate::gui::editor::compare) run: u64,
    pub(super) cancel: Arc<AtomicBool>,
    /// Whether the maps are drawn in the high-contrast palette.
    pub(super) high_contrast: bool,
    pub(super) sides: [PatternSide; 2],
}

/// A straight-alpha RGBA8 map, `MAP_SIZE` pixels square, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui::editor::compare) struct MapPixels {
    /// The pixels, four bytes each.
    pub(in crate::gui::editor::compare) rgba: Vec<u8>,
}

/// The two maps of one side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui::editor::compare) struct SideMaps {
    /// "Static When Rocked".
    pub(in crate::gui::editor::compare) static_map: MapPixels,
    /// "Viewer's Reflection".
    pub(in crate::gui::editor::compare) reflection_map: MapPixels,
}

/// What a pattern run measured on one side.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::gui::editor::compare) struct RatedSide {
    /// The rock stack's figures.
    pub(in crate::gui::editor::compare) figures: PatternFigures,
    /// The maps drawn from the same stack.
    pub(in crate::gui::editor::compare) maps: SideMaps,
}

/// How a pattern run ended.
pub(in crate::gui::editor::compare) enum PatternOutcome {
    /// Both sides were rated: the "before" side first.
    Rated(Box<[RatedSide; 2]>),
    /// The run was stopped, or its thread died.
    Stopped,
}

/// A pattern thread's report, tagged with the session and run it belongs to.
pub(in crate::gui::editor::compare) struct PatternReport {
    /// The compare session that asked.
    pub(in crate::gui::editor::compare) session_id: u64,
    /// The run within that session.
    pub(in crate::gui::editor::compare) run: u64,
    /// How it ended.
    pub(in crate::gui::editor::compare) outcome: PatternOutcome,
}

/// Posts a pattern thread's end when dropped, unless the end was already sent: a run that is
/// cancelled, or whose thread panics, still tells the UI thread that it is over.
struct EndGuard {
    session_id: u64,
    run: u64,
    post: fn(PatternReport),
    sent: bool,
}

impl EndGuard {
    fn finish(&mut self, outcome: PatternOutcome) {
        self.sent = true;
        (self.post)(PatternReport {
            session_id: self.session_id,
            run: self.run,
            outcome,
        });
    }
}

impl Drop for EndGuard {
    fn drop(&mut self) {
        if !self.sent {
            (self.post)(PatternReport {
                session_id: self.session_id,
                run: self.run,
                outcome: PatternOutcome::Stopped,
            });
        }
    }
}

/// Starts the pattern thread for `request`. `post` hands the report to the UI thread.
///
/// # Errors
///
/// A sentence for the strip when the operating system refuses the thread.
pub(in crate::gui::editor::compare) fn spawn_pattern(
    session_id: u64,
    request: PatternRunRequest,
    post: fn(PatternReport),
) -> Result<(), String> {
    thread::Builder::new()
        .name("compare-pattern".to_string())
        .spawn(move || run_pattern(session_id, &request, post))
        .map(|_| ())
        .map_err(|error| format!("The pattern rating could not start: {error}."))
}

/// One side's figures and maps; `None` when the run was cancelled.
fn rate_side(request: &PatternRunRequest, side: usize) -> Option<RatedSide> {
    let PatternSide {
        stone,
        finishes,
        material,
    } = &request.sides[side];
    let cancelled = || request.cancel.load(Ordering::Relaxed);
    // Under the grading tray, as every pattern figure is, whatever the viewport's lighting.
    let stack = evaluate_pattern_stack_finished(
        FinishedStone::new(stone.as_geometry(), finishes),
        material,
        canonical_environment(),
        &PatternRequest::rock(),
        None,
        &cancelled,
    )?;
    let map = |layer| MapPixels {
        rgba: pattern_map_rgba(&stack, layer, MAP_SIZE, request.high_contrast),
    };
    Some(RatedSide {
        figures: pattern_figures(&stack),
        maps: SideMaps {
            static_map: map(PatternLayer::StaticWhenRocked),
            reflection_map: map(PatternLayer::ViewerReflection),
        },
    })
}

/// The pattern thread: both sides in turn, then the end report.
fn run_pattern(session_id: u64, request: &PatternRunRequest, post: fn(PatternReport)) {
    let mut guard = EndGuard {
        session_id,
        run: request.run,
        post,
        sent: false,
    };
    let Some(before) = rate_side(request, 0) else {
        return;
    };
    let Some(after) = rate_side(request, 1) else {
        return;
    };
    guard.finish(PatternOutcome::Rated(Box::new([before, after])));
}
