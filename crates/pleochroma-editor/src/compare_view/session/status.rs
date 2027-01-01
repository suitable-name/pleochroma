//! The status line under the two pictures and the sample counts of the traced sides.

use super::{CompareSession, CompareSide, Renderer, TracedProgress};

/// The dimmed status line under the images; empty for a session without any side.
#[must_use]
pub fn status_text<S: AsRef<CompareSide>>(
    session: Option<&CompareSession<S>>,
    renderer: Renderer,
    traced: TracedProgress,
    traced_spp: u32,
) -> String {
    let Some(session) = session else {
        return "Solving both sides...".to_string();
    };
    let sides = session.sides();
    let count = sides.iter().flatten().count();
    if count == 0 {
        return String::new();
    }
    let mut parts: Vec<String> = Vec::new();
    for (name, side) in ["Before", "After"].into_iter().zip(sides) {
        let Some(side) = side else {
            continue;
        };
        if let Some(error) = &side.solve_error {
            parts.push(format!("{name} does not solve: {error}"));
        } else if let Err(reason) = &side.material {
            // An unusable material is refused for every renderer: nothing is traced and no
            // figure is measured in another material.
            parts.push(format!("{name}: {reason}"));
        } else if side.tools_dropped {
            parts.push(format!(
                "{name}: its concave tiers could not be placed, so the flat stone is shown"
            ));
        }
    }
    let mode = match (renderer, traced) {
        (Renderer::Solid, _) => "Solid View".to_string(),
        (Renderer::Traced, TracedProgress::Waiting) => "Tracing...".to_string(),
        (Renderer::Traced, TracedProgress::Rendering { side }) => {
            format!("Tracing... {side} of {count}")
        }
        (Renderer::Traced, TracedProgress::Done) => format!("Traced ({traced_spp} spp)"),
        (Renderer::Ray, TracedProgress::Waiting) => "Ray-Traced: waiting...".to_string(),
        (Renderer::Ray, TracedProgress::Rendering { side }) => {
            format!("Ray-Traced: tracing... {side} of {count}")
        }
        (Renderer::Ray, TracedProgress::Done) => "Ray-Traced (8 taps)".to_string(),
    };
    parts.insert(0, mode);
    parts.join("  ·  ")
}

/// A traced side slower than this many seconds gets half the samples on the next frame when
/// the stone carries concave tools: the tool-aware tracer is slower, and an orbit must not
/// wait on it.
pub const SLOW_TRACED_SIDE_SECS: f64 = 3.0;

/// Samples per pixel a traced comparison side gets: modest and fixed, enough to read brightness
/// and windowing differences at [`crate::compare_view::sizes::TRACED_MAX_EDGE`] without a long
/// wait.
pub const TRACED_SPP: u32 = 48;

/// Both sides' preparation refusals or lost-light notes (before, after), each naming its side;
/// `None` when neither has one.
#[must_use]
pub fn pair_refusal(refusals: [Option<String>; 2]) -> Option<String> {
    let reasons: Vec<String> = ["Before", "After"]
        .into_iter()
        .zip(refusals)
        .filter_map(|(side, reason)| reason.map(|reason| format!("{side}: {reason}")))
        .collect();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

/// The samples per pixel a traced side gets from `full`.
///
/// A planar stone always gets `full`; a stone with concave tools gets `full` too unless
/// its previous trace took longer than [`SLOW_TRACED_SIDE_SECS`], in which case half
/// (never fewer than one).
#[must_use]
pub fn traced_spp_for(full: u32, has_tools: bool, last_secs: Option<f64>) -> u32 {
    match last_secs {
        Some(secs) if has_tools && secs > SLOW_TRACED_SIDE_SECS => (full / 2).max(1),
        _ => full,
    }
}

/// The status-line addition when a traced side ran with fewer samples than `full`;
/// `None` when both sides had the full count.
#[must_use]
pub fn reduced_spp_note(spp: [u32; 2], full: u32) -> Option<String> {
    let names = ["Before", "After"];
    let parts: Vec<String> = names
        .iter()
        .zip(spp)
        .filter(|&(_, used)| used < full)
        .map(|(name, used)| format!("{name} {used} spp (slow concave stone)"))
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}
