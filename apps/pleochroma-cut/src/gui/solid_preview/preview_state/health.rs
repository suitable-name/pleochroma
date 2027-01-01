//! Whether the picture on screen is the one asked for.
//!
//! A panic in the planner or in the drawing leaves an older stone on screen. The failure is
//! remembered until the stone of that generation, or another picture, has been drawn.

use super::{picture::PictureToken, sink::PreviewSink};
use pleochroma_solid::preview::is_provisional_generation;
use std::sync::{Mutex, PoisonError};

/// A picture that could not be made because its planner or its drawing panicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureFailure {
    /// What the failed request was submitted for.
    pub token: PictureToken,
    /// The design generation of the stone asked for.
    pub generation: u64,
}

/// What the status line of the picture says while the failure stands.
pub const PICTURE_FAILED_TEXT: &str = "The picture of this design could not be drawn.";

/// What a drawn frame shows.
#[derive(Clone, Copy, Debug)]
pub(super) enum Drawn {
    /// A planned stone of this generation.
    Plan(u64),
    /// A camera redraw of the stone of this generation.
    Stone(u64),
    /// A facet highlight of the stone drawn before.
    Highlight,
}

/// The failure that stands, and what was drawn last.
#[derive(Default)]
pub(super) struct PictureHealth {
    failed: Option<PictureFailure>,
    /// The picture number and the stone generation drawn last.
    drawn: Option<(u64, u64)>,
}

/// Whether a committed drawing is at least as new as the failed committed generation.
const fn covers(drawn: u64, failed: u64) -> bool {
    !is_provisional_generation(failed) && !is_provisional_generation(drawn) && drawn >= failed
}

impl PictureHealth {
    /// Remembers `failure`. `false`, and nothing is stored, when the stone it was for is
    /// already drawn.
    fn fail(&mut self, failure: PictureFailure) -> bool {
        if self.drawn.is_some_and(|(picture, generation)| {
            picture == failure.token.picture && covers(generation, failure.generation)
        }) {
            return false;
        }
        self.failed = Some(failure);
        true
    }

    /// Records a frame of `picture` as drawn, and says whether the failure still stands for it.
    pub(super) fn note_drawn(&mut self, picture: u64, drawn: Drawn) -> bool {
        match drawn {
            Drawn::Plan(generation) => {
                self.drawn = Some((picture, generation));
                self.failed = None;
                false
            }
            Drawn::Stone(generation) => {
                self.drawn = Some((picture, generation));
                if self.failed.is_some_and(|failed| {
                    failed.token.picture != picture || covers(generation, failed.generation)
                }) {
                    self.failed = None;
                }
                self.failed.is_some()
            }
            Drawn::Highlight => self
                .failed
                .is_some_and(|failed| failed.token.picture == picture),
        }
    }
}

/// Remembers `failure` and tells `sink`, unless its stone is drawn already. The lock is not held
/// while the sink is called.
pub(super) fn report(health: &Mutex<PictureHealth>, sink: &dyn PreviewSink, failure: PictureFailure) {
    let stands = health
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fail(failure);
    if stands {
        sink.failed(failure);
    }
}

#[cfg(test)]
mod tests {
    use super::{super::picture::PictureSubject, *};
    use pleochroma_solid::preview::provisional_generation;

    #[derive(Clone, Copy)]
    enum Call {
        /// `fail` for a picture and a generation.
        Fail(u64, u64),
        Note(u64, Drawn),
    }

    fn answer(health: &mut PictureHealth, call: Call) -> bool {
        match call {
            Call::Fail(picture, generation) => health.fail(PictureFailure {
                token: PictureToken {
                    document: 0,
                    picture,
                    subject: PictureSubject::Design,
                },
                generation,
            }),
            Call::Note(picture, drawn) => health.note_drawn(picture, drawn),
        }
    }

    #[test]
    fn the_health_of_a_picture() {
        use Call::{Fail, Note};
        use Drawn::{Highlight, Plan, Stone};
        let p = provisional_generation(1);
        let rows: [(&[Call], &[bool]); 14] = [
            (&[Fail(1, 8), Note(1, Highlight)], &[true, true]),
            (&[Fail(1, 8), Note(1, Stone(7))], &[true, true]),
            (&[Note(1, Stone(p)), Fail(1, 8)], &[false, true]),
            (&[Fail(1, 8), Note(1, Stone(p))], &[true, true]),
            (
                &[Fail(1, 8), Note(1, Stone(8)), Note(1, Highlight)],
                &[true, false, false],
            ),
            (
                &[Fail(1, 8), Note(1, Plan(7)), Note(1, Highlight)],
                &[true, false, false],
            ),
            (&[Fail(1, 8), Note(2, Stone(0))], &[true, false]),
            (&[Fail(1, 8), Note(2, Highlight)], &[true, false]),
            (&[Fail(1, p), Note(1, Stone(99))], &[true, true]),
            (&[Fail(1, p), Note(1, Plan(9))], &[true, false]),
            (
                &[Note(1, Stone(8)), Fail(1, 8), Note(1, Highlight)],
                &[false, false, false],
            ),
            (&[Note(1, Stone(7)), Fail(1, 8)], &[false, true]),
            (&[Note(2, Stone(8)), Fail(1, 8)], &[false, true]),
            (&[Note(1, Stone(99)), Fail(1, p)], &[false, true]),
        ];
        for (row, (calls, expected)) in rows.into_iter().enumerate() {
            let mut health = PictureHealth::default();
            let answers: Vec<bool> = calls
                .iter()
                .map(|&call| answer(&mut health, call))
                .collect();
            assert_eq!(answers, expected, "row {row}");
        }
    }
}
