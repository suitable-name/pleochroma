//! Admission to the strict trace wait after the lesson switches from Solid to Path-Traced.

use super::{RenderFacts, SettleNeed, current_trace_frame};
use pleochroma_editor::guide::{Guide, Perform};

/// What the window shows after the Path-Traced view was selected.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorPathLayout {
    /// The actual viewport mode and plane owner.
    pub view: (i32, i32),
    /// The effective live compute selector.
    pub backend: i32,
    /// The viewport revision, the submitted revision, and the applied revision.
    pub revisions: [i32; 3],
    /// Logical width, height, top cover and bottom cover.
    pub geometry: [f32; 4],
    /// The current editor measurement and verdict have both landed.
    pub measured: bool,
}

impl EditorPathLayout {
    fn ready(self) -> bool {
        let [live, submitted, applied] = self.revisions;
        let [width, height, top, bottom] = self.geometry;
        self.measured
            && live == submitted && live == applied
            && self.geometry.into_iter().all(f32::is_finite)
            && width > 0.0 && height > 0.0 && top >= 0.0 && bottom >= 0.0
            && top + bottom < height
    }
}

pub(super) struct PathEntry {
    backend: i32,
    candidate: Option<(u64, EditorPathLayout)>,
    admitted: Option<(u64, EditorPathLayout)>,
}

impl PathEntry {
    pub(super) fn new(render: &RenderFacts) -> Result<Self, &'static str> {
        let layout = layout_of(render)?;
        Ok(Self { backend: layout.backend, candidate: None, admitted: None })
    }

    pub(super) const fn waiting(&self) -> bool {
        self.admitted.is_none()
    }

    /// Legitimate refits can occur until both the measurement and layout have landed.
    /// The first fresh current receipt then binds the actual scene for the entire wait.
    pub(super) fn observe(
        &mut self,
        render: &RenderFacts,
        previous_frame: usize,
    ) -> Result<bool, &'static str> {
        let layout = layout_of(render)?;
        if layout.backend != self.backend {
            return Err("the Path-Traced entry changed live compute backends");
        }
        if let Some((scene, admitted)) = self.admitted {
            if Some(scene) != render.scene || layout != admitted {
                return Err("the traced scene or its applied layout moved after Path-Traced admission");
            }
            return Ok(true);
        }
        let current = current_trace_frame(render).filter(|frame| {
            layout.ready() && frame.frame > previous_frame && frame.target > 0 && frame.samples > 0
        });
        let Some(frame) = current else {
            self.candidate = None;
            return Ok(false);
        };
        // One observation can see new measurements before Slint has laid out their card.
        // Confirm the applied layout and scene on the next actual poll before binding.
        let observed = (frame.scene, layout);
        if self.candidate == Some(observed) {
            self.admitted = Some(observed);
            return Ok(true);
        }
        self.candidate = Some(observed);
        Ok(false)
    }
}

fn layout_of(render: &RenderFacts) -> Result<EditorPathLayout, &'static str> {
    let layout = render.editor_path.ok_or("the Path-Traced entry has no viewport readback")?;
    if layout.view != (1, 1) || !render.editor_picture || !render.local {
        return Err("the Path-Traced entry lost the editor's Path-Traced local view");
    }
    Ok(layout)
}

/// The authored viewport action whose deferred layout must land before trace admission.
///
/// # Errors
/// The exact authored title or view-mode action has changed.
pub fn authored_path_entry_need(
    guide: &Guide,
    index: usize,
) -> Result<SettleNeed, &'static str> {
    if guide.id != "viewing-live-render" || index != 0 {
        return Ok(SettleNeed::Observe);
    }
    guide.steps.get(index)
        .is_some_and(|step| step.title == "Look at the traced picture"
            && step.perform == Some(Perform::ViewMode(1)))
        .then_some(SettleNeed::EditorPathEntry)
        .ok_or("the authored Path-Traced entry step changed")
}
