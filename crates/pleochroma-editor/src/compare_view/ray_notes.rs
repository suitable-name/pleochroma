//! What a comparison's Ray-Traced view leaves out of its two sides, for the status line.

use super::session::Renderer;

/// The side names of the status line, before first.
const SIDES: [&str; 2] = ["Before", "After"];

/// The status-line parts for what the Ray-Traced view leaves out of `[before, after]`.
///
/// One sentence when both sides say the same, else each sentence named by its side.
#[must_use]
pub fn ray_note_parts(notes: [Option<String>; 2]) -> Vec<String> {
    match notes {
        [Some(before), Some(after)] if before == after => vec![before],
        notes => SIDES
            .into_iter()
            .zip(notes)
            .filter_map(|(name, note)| note.map(|note| format!("{name}: {note}")))
            .collect(),
    }
}

/// The Ray-Traced sentences of the traced pair last handed to the renderer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PairNotices([Option<String>; 2]);

impl PairNotices {
    /// Drops both sentences: the view they described is gone.
    pub fn clear(&mut self) {
        self.0 = [None, None];
    }

    /// Replaces the sentence of side `side` (0 before, 1 after); `None` for a scene with
    /// nothing left out.
    pub fn set(&mut self, side: usize, sentence: Option<&str>) {
        if let Some(slot) = self.0.get_mut(side) {
            *slot = sentence.map(str::to_owned);
        }
    }

    /// Adds the sentences to `status` when the Ray-Traced view is the selected `renderer`.
    pub fn append_to(&self, status: &mut String, renderer: Renderer) {
        if renderer != Renderer::Ray {
            return;
        }
        for part in ray_note_parts(self.0.clone()) {
            status.push_str("  \u{b7}  ");
            status.push_str(&part);
        }
    }
}
