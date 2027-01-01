//! Who owns a slider gesture that writes into the design.
//!
//! A slider writes every move of the knob into the design and raises its lesson events when it
//! is let go. Between the two the design can be replaced (Open, New, a library load) or take a
//! step of its own (Undo). [`SliderGesture`] binds a gesture to the design it started on
//! ([`GestureAnchor`]), so a late move or release never edits or announces anything on another
//! design: the gesture is retired until the knob is let go.

use pleochroma_editor::manipulate::GestureAnchor;
use std::time::Duration;

/// A gesture on the design it started on.
#[derive(Debug, Clone, Copy)]
pub struct Gesture<B> {
    anchor: GestureAnchor,
    /// The session generation after the gesture's newest edit, `None` while it has made none.
    applied: Option<u64>,
    now: Duration,
    before: B,
}

/// One slider's gesture: none, one in progress, or one whose design is gone.
#[derive(Debug, Clone, Copy, Default)]
pub enum SliderGesture<B> {
    /// No gesture.
    #[default]
    Idle,
    /// A gesture on the design it started on.
    Active(Gesture<B>),
    /// The design moved on under the gesture: its moves and its release are ignored.
    Retired,
}

/// What a move of the knob may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    /// The clock reading taken at the gesture's first move: every move coalesces on it.
    pub now: Duration,
    /// This is the gesture's first move, which starts a fresh undo step.
    pub first: bool,
}

/// What letting go of the knob came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release<B> {
    /// The gesture's design is still open and unchanged by others; `B` is what it held before.
    Owned(B),
    /// The design moved on under the gesture: nothing is to be applied or announced.
    Stale,
    /// No gesture was in progress.
    Idle,
}

impl<B: Copy> SliderGesture<B> {
    /// A move on the design at `anchor`. A first move takes `now` and `before`.
    ///
    /// `None` when the move belongs to a gesture whose design is gone: the caller applies
    /// nothing.
    pub fn moved(
        &mut self,
        anchor: GestureAnchor,
        now: impl FnOnce() -> Duration,
        before: B,
    ) -> Option<Move> {
        match *self {
            Self::Idle => {
                let now = now();
                *self = Self::Active(Gesture {
                    anchor,
                    applied: None,
                    now,
                    before,
                });
                Some(Move { now, first: true })
            }
            Self::Active(gesture) => {
                if gesture.holds(anchor) {
                    Some(Move {
                        now: gesture.now,
                        first: false,
                    })
                } else {
                    *self = Self::Retired;
                    None
                }
            }
            Self::Retired => None,
        }
    }

    /// Notes that the gesture's newest edit left the session at `generation`.
    pub const fn applied(&mut self, generation: u64) {
        if let Self::Active(gesture) = self {
            gesture.applied = Some(generation);
        }
    }

    /// The knob was let go while the design is at `anchor`; the slot is idle afterwards.
    pub const fn released(&mut self, anchor: GestureAnchor) -> Release<B> {
        match std::mem::replace(self, Self::Idle) {
            Self::Idle => Release::Idle,
            Self::Active(gesture) if gesture.holds(anchor) => Release::Owned(gesture.before),
            Self::Active(_) | Self::Retired => Release::Stale,
        }
    }
}

impl<B> Gesture<B> {
    /// Whether the design at `anchor` is the one this gesture edits.
    const fn holds(&self, anchor: GestureAnchor) -> bool {
        self.anchor
            .holds(self.applied, anchor.epoch, anchor.generation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(epoch: u64, generation: u64) -> GestureAnchor {
        GestureAnchor::new(epoch, generation)
    }

    fn clock() -> Duration {
        Duration::from_millis(7)
    }

    /// Fails if a gesture survives a design switch or another edit, or if its own edits
    /// retire it.
    #[test]
    fn a_gesture_holds_its_own_edits_and_nothing_else() {
        let mut slot = SliderGesture::Idle;
        assert_eq!(
            slot.moved(at(1, 4), clock, 'a'),
            Some(Move {
                now: clock(),
                first: true
            })
        );
        slot.applied(5);
        // Its own edit moved the generation: the next move still belongs to it, on the first
        // move's clock reading.
        assert_eq!(
            slot.moved(at(1, 5), || Duration::from_secs(9), 'b'),
            Some(Move {
                now: clock(),
                first: false
            })
        );
        assert_eq!(slot.released(at(1, 5)), Release::Owned('a'));
        assert_eq!(slot.released(at(1, 5)), Release::Idle);

        // Another design with the same generation number.
        let _ = slot.moved(at(1, 5), clock, 'c');
        assert_eq!(slot.moved(at(2, 5), clock, 'd'), None);
        assert_eq!(
            slot.moved(at(2, 5), clock, 'd'),
            None,
            "retired until release"
        );
        assert_eq!(slot.released(at(2, 5)), Release::Stale);

        // Undo on the same design.
        let _ = slot.moved(at(2, 6), clock, 'e');
        slot.applied(7);
        assert_eq!(slot.released(at(2, 8)), Release::Stale);
        // A new gesture starts afresh.
        assert!(slot.moved(at(2, 8), clock, 'f').is_some_and(|m| m.first));
    }
}
