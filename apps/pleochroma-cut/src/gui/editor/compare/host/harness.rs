//! Observations of Compare's two independent surfaces for the UI harness.

use super::{COMPARE, LiveSession, Surface};
use crate::gui::solid_preview::preview_state::CameraPose;
use pleochroma_editor::compare_view::session::{CompareOrigin, Renderer};

/// The place whose live comparison the harness wants to read.
#[derive(Debug, Clone, Copy)]
pub enum CompareSurface {
    /// The separate Compare window.
    Window,
    /// The comparison embedded in the main window.
    Pane,
}

/// The view of a settled comparison. A new session can restart the frame generation at one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettledCompareView {
    /// Which session owns the pair.
    pub session: u64,
    /// The accepted generation, equal to the current view's generation.
    pub generation: u64,
    /// Which feature opened the session.
    pub origin: CompareOrigin,
    /// The renderer whose pair is on screen.
    pub renderer: Renderer,
    /// The camera sent to that renderer.
    pub pose: CameraPose,
}

/// Why the chosen surface is still waiting, or the view of its settled pair.
///
/// # Errors
///
/// The surface has no live session, is still waiting for its current pair, or could not draw it.
pub fn harness_settled_view(surface: CompareSurface) -> Result<SettledCompareView, String> {
    let surface = match surface {
        CompareSurface::Window => Surface::Window,
        CompareSurface::Pane => Surface::Embedded,
    };
    COMPARE.with(|host| settled_view(host.place(surface).live.as_ref()))
}

fn settled_view(live: Option<&LiveSession>) -> Result<SettledCompareView, String> {
    if let Some(reason) = super::unsettled(live) {
        return Err(reason);
    }
    let live = live.ok_or_else(|| "no comparison is open".to_owned())?;
    let ready = live.ready.as_ref().ok_or_else(|| "the sides are still being solved".to_owned())?;
    if let Some(problem) = &ready.draw_problem {
        return Err(problem.clone());
    }
    if !ready.session.sides().iter().all(|side| {
        side.is_some_and(|side| side.is_solved() && side.material.is_ok())
    }) {
        return Err("the comparison does not have two solved sides in usable materials".to_owned());
    }
    let generation = ready.frames.generation();
    if generation == 0 {
        return Err("no pair has been requested".to_owned());
    }
    Ok(SettledCompareView {
        session: live.id,
        generation,
        origin: live.origin,
        renderer: live.renderer,
        pose: ready.session.pose,
    })
}
