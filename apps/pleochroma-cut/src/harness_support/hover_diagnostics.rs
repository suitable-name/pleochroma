//! Read-only observations from the real Solid and Diagram hover callbacks.

use std::sync::{Mutex, OnceLock};

pub use crate::harness_effects::hover_diagnostics::{
    FrameDiagnostics, FrameEvent, FrameFacts, HoverDiagnosticSnapshot, HoverObservation, HoverProbe,
};

#[derive(Debug, Clone, Copy)]
pub enum HoverViewport {
    Solid,
    Diagram,
}


static FRAMES: OnceLock<Mutex<FrameDiagnostics>> = OnceLock::new();

fn frames() -> &'static Mutex<FrameDiagnostics> {
    FRAMES.get_or_init(|| Mutex::new(FrameDiagnostics::default()))
}

/// Records whether the window applied this frame or dropped it as superseded.
pub fn record_frame(facts: FrameFacts, dropped: bool) {
    record_frame_event(FrameEvent::of_frame(facts, dropped));
}

/// For a new window, only planned frames from that window can settle its view.
pub(super) fn clear_last_planned() {
    frames()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear_last_planned();
}

/// Records one step of the label table's path; see [`FrameEvent`].
pub fn record_frame_event(event: FrameEvent) {
    frames()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record(event);
}

static OBSERVATIONS: OnceLock<Mutex<HoverDiagnosticSnapshot>> = OnceLock::new();

fn observations() -> &'static Mutex<HoverDiagnosticSnapshot> {
    OBSERVATIONS.get_or_init(|| Mutex::new(HoverDiagnosticSnapshot::default()))
}

/// Clears the hover observations. The frame counters ([`FrameDiagnostics`]) are kept: they
/// describe frames applied before the first hover.
pub fn clear_hover_diagnostics() {
    *observations()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = HoverDiagnosticSnapshot::default();
}

pub fn hover_diagnostic_snapshot() -> HoverDiagnosticSnapshot {
    let mut snapshot = observations()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    snapshot.frames = frames()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    snapshot
}

/// Records what the hover callback of `viewport` saw as that viewport's latest observation.
pub fn record_hover_diagnostic(viewport: HoverViewport, probe: HoverProbe) {
    let mut snapshot = observations()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (sequence, slot) = match viewport {
        HoverViewport::Solid => {
            snapshot.solid_invocations += 1;
            (snapshot.solid_invocations, &mut snapshot.solid)
        }
        HoverViewport::Diagram => {
            snapshot.diagram_invocations += 1;
            (snapshot.diagram_invocations, &mut snapshot.diagram)
        }
    };
    *slot = Some(HoverObservation { sequence, probe });
}
