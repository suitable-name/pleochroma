//! What the pictures of the layouts are drawn from, so that nothing is drawn twice: the
//! scenes of the 3D view and the thumbnails compare it before they are made again.
//!
//! A lock or a Reason is in no picture; the layout with its poses and the rough color are.

use super::axis_view::drawn_layout;
use crate::gui::{rough_colour::preview::PreviewInputs, rough_plan::session::Session};
use pleochroma_cut_core::rough_plan::RoughLayout;
use std::{collections::BTreeSet, sync::Arc};

/// What the picture of a layout is drawn from: the layout with its poses, and the rough color.
#[derive(Debug, Clone)]
pub(super) struct Picture {
    layout: RoughLayout,
    colour: Option<Arc<PreviewInputs>>,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        let same_colour = match (&self.colour, &other.colour) {
            (None, None) => true,
            (Some(mine), Some(theirs)) => Arc::ptr_eq(mine, theirs) || mine == theirs,
            _ => false,
        };
        same_colour && self.layout == other.layout
    }
}

impl Picture {
    /// The picture of layout `index` of the shown list as it is drawn, `turning` being the stone
    /// held by hand (see [`drawn_layout`]); `None` when there is no such layout.
    #[must_use]
    pub(super) fn drawn(session: &Session, index: usize, turning: Option<usize>) -> Option<Self> {
        let layout = session.run.shown.layouts.get(index)?;
        Some(Self {
            layout: drawn_layout(
                &session.history.overrides,
                session.run.shown.color.poses(),
                index,
                layout,
                turning,
            ),
            colour: session.run.shown.color.inputs().cloned(),
        })
    }

    /// The picture of layout `index` with no stone under the hand.
    #[must_use]
    pub(super) fn of(session: &Session, index: usize) -> Option<Self> {
        Self::drawn(session, index, None)
    }

    /// The layout as it is drawn.
    #[must_use]
    pub(super) const fn layout(&self) -> &RoughLayout {
        &self.layout
    }

    /// The picture of a layout without a color, told from others by `mark`.
    #[cfg(test)]
    #[must_use]
    pub(super) fn marked(mark: usize) -> Self {
        let mut layout = pleochroma_cut_core::rough_plan::saved::fixtures::sample_layout();
        layout.total_carat = f64::from(u16::try_from(mark).expect("a small mark"));
        Self {
            layout,
            colour: None,
        }
    }
}

/// The thumbnails of the shown layouts: what each was drawn from, and which are still missing.
#[derive(Default)]
pub(super) struct Thumbnails {
    generation: u64,
    drawn_from: Vec<Option<Picture>>,
    due: BTreeSet<usize>,
}

impl Thumbnails {
    /// The shown layouts are drawn from `wanted`: a layout whose picture differs from the one it
    /// was drawn from is due. Returns the generation of the batch that draws what is due, or
    /// `None` when none became due (a batch that runs goes on).
    pub(super) fn want(&mut self, wanted: &[Picture]) -> Option<u64> {
        self.drawn_from.resize(wanted.len(), None);
        self.due.retain(|&index| index < wanted.len());
        let mut changed = false;
        for (index, (held, picture)) in self.drawn_from.iter_mut().zip(wanted).enumerate() {
            if held.as_ref() != Some(picture) {
                *held = Some(picture.clone());
                self.due.insert(index);
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        self.generation += 1;
        Some(self.generation)
    }

    /// The generation of the newest batch.
    #[cfg(test)]
    #[must_use]
    pub(super) const fn generation(&self) -> u64 {
        self.generation
    }

    /// The layouts whose thumbnail is still missing, in rank order.
    pub(super) fn due(&self) -> impl Iterator<Item = usize> {
        self.due.iter().copied()
    }

    /// The thumbnail of layout `index` of batch `generation` arrived. `false` for another batch;
    /// else the layout is no longer due.
    pub(super) fn landed(&mut self, generation: u64, index: usize) -> bool {
        if generation != self.generation {
            return false;
        }
        self.due.remove(&index);
        true
    }

    /// Batch `generation` could not be drawn: what is due of the current one is forgotten, so
    /// that a later look asks again. Another batch changes nothing.
    pub(super) fn failed(&mut self, generation: u64) {
        if generation != self.generation {
            return;
        }
        for index in std::mem::take(&mut self.due) {
            if let Some(held) = self.drawn_from.get_mut(index) {
                *held = None;
            }
        }
    }

    /// A new list: nothing is drawn, nothing is due, and answers for the old list are refused.
    pub(super) fn clear(&mut self) {
        self.drawn_from.clear();
        self.due.clear();
        self.generation += 1;
    }
}

/// What a screenshot still waits for while `due` small pictures are not drawn, `None` for none.
#[cfg(any(test, feature = "ui-harness"))]
pub(super) fn due_text(due: usize) -> Option<String> {
    match due {
        0 => None,
        1 => Some("the small picture of 1 layout is being drawn".to_owned()),
        more => Some(format!("the small pictures of {more} layouts are being drawn")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::state::{SelectStep, ViewState},
        *,
    };
    use crate::gui::rough_colour::test_store::watermelon;
    use crate::gui::rough_plan::view::scene::{Scene, SceneKind};
    use pleochroma_cut_core::rough_plan::{
        orientation::StoneChoice, saved::fixtures::sample_layout,
    };

    fn inputs(plan_id: i64) -> Arc<PreviewInputs> {
        Arc::new(PreviewInputs {
            plan_id,
            rough_zoned: watermelon(),
        })
    }

    fn session_with(layouts: usize) -> Session {
        let mut session = Session::default();
        session.run.shown.base = vec![sample_layout(); layouts];
        session.run.shown.layouts = vec![sample_layout(); layouts];
        session
    }

    fn choose(session: &mut Session, result: u32, choice: StoneChoice) {
        assert!(
            session
                .history
                .edit_overrides(|overrides| overrides.set_stone_choice(result, 0, choice))
        );
    }

    fn pose_one() -> StoneChoice {
        StoneChoice {
            pose: 1,
            ..StoneChoice::default()
        }
    }

    fn wanted(session: &Session) -> Vec<Picture> {
        (0..session.run.shown.layouts.len())
            .filter_map(|index| Picture::of(session, index))
            .collect()
    }

    fn marked(marks: [usize; 3]) -> Vec<Picture> {
        marks.into_iter().map(Picture::marked).collect()
    }

    fn due(thumbnails: &Thumbnails) -> Vec<usize> {
        thumbnails.due().collect()
    }

    #[test]
    fn a_picture_is_equal_when_what_it_is_drawn_from_is_equal() {
        let picture = |colour: Option<Arc<PreviewInputs>>| Picture {
            layout: sample_layout(),
            colour,
        };
        let shared = inputs(1);
        assert_eq!(picture(None), picture(None));
        assert_eq!(picture(Some(Arc::clone(&shared))), picture(Some(Arc::clone(&shared))));
        assert_eq!(picture(Some(inputs(1))), picture(Some(inputs(1))));
        assert_ne!(picture(Some(inputs(1))), picture(None));
        assert_ne!(picture(Some(inputs(1))), picture(Some(inputs(2))));
        let mut moved = picture(Some(inputs(1)));
        moved.layout.stones[0].pose.center_mm[0] += 0.1;
        assert_ne!(picture(Some(inputs(1))), moved);

        let mut session = session_with(1);
        choose(&mut session, 0, pose_one());
        assert!(Picture::of(&session, 0).is_some());
        assert!(Picture::of(&session, 9).is_none());
        let turning = Picture::drawn(&session, 0, Some(0)).expect("the layout");
        let of = Picture::of(&session, 0).expect("the layout");
        assert_eq!(
            turning.layout().stones[0].pose,
            session.run.shown.layouts[0].stones[0].pose
        );
        assert_ne!(of.layout().stones[0].pose, turning.layout().stones[0].pose);
    }

    #[test]
    fn a_lock_and_a_reason_draw_nothing_again() {
        let mut session = session_with(3);
        let mut thumbnails = Thumbnails::default();
        assert_eq!(thumbnails.want(&wanted(&session)), Some(1));
        assert_eq!(due(&thumbnails), [0, 1, 2]);
        for index in 0..3 {
            assert!(thumbnails.landed(1, index));
        }
        let mut view = ViewState::default();
        let ticket = view.begin_build(0, Picture::of(&session, 0).expect("a layout"));
        let scene = Arc::new(Scene::new(SceneKind::Fit(Box::default())));
        assert!(view.finish_build(ticket, scene, None));

        choose(
            &mut session,
            0,
            StoneChoice {
                locked: true,
                reason: "flaw".to_owned(),
                ..StoneChoice::default()
            },
        );
        assert_eq!(thumbnails.want(&wanted(&session)), None);
        let picture = Picture::of(&session, 0).expect("a layout");
        assert_eq!(view.select(0, &picture), SelectStep::Redraw);

        choose(&mut session, 1, pose_one());
        assert_eq!(thumbnails.want(&wanted(&session)), Some(2));
        assert_eq!(due(&thumbnails), [1]);
        let picture = Picture::of(&session, 1).expect("a layout");
        assert_eq!(view.select(1, &picture), SelectStep::Build);
    }

    #[test]
    fn a_newer_batch_takes_over_what_the_older_one_did_not_draw() {
        let mut thumbnails = Thumbnails::default();
        assert_eq!(thumbnails.want(&marked([0, 1, 2])), Some(1));
        assert!(thumbnails.landed(1, 0));
        assert_eq!(thumbnails.want(&marked([0, 7, 2])), Some(2));
        assert_eq!(due(&thumbnails), [1, 2]);
        assert!(!thumbnails.landed(1, 1));
        assert!(thumbnails.landed(2, 1));
        assert!(thumbnails.due().next().is_some());
        assert!(thumbnails.landed(2, 2));
        assert!(thumbnails.due().next().is_none());
        assert!(thumbnails.landed(2, 2));
        assert_eq!(due(&thumbnails), [] as [usize; 0]);
    }

    #[test]
    fn a_failed_batch_is_asked_for_again() {
        let mut thumbnails = Thumbnails::default();
        assert_eq!(thumbnails.want(&marked([0, 1, 2])), Some(1));
        assert!(thumbnails.landed(1, 0));
        thumbnails.failed(0);
        assert_eq!(due(&thumbnails), [1, 2]);
        thumbnails.failed(1);
        assert!(thumbnails.due().next().is_none());
        assert_eq!(thumbnails.want(&marked([0, 1, 2])), Some(2));
        assert_eq!(due(&thumbnails), [1, 2]);

        thumbnails.clear();
        assert!(thumbnails.due().next().is_none());
        assert!(!thumbnails.landed(2, 1));
        let two = [Picture::marked(0), Picture::marked(1)];
        let generation = thumbnails.want(&two).expect("a batch");
        assert!(generation > 2);
        assert_eq!(due(&thumbnails), [0, 1]);
        assert_eq!(thumbnails.want(&[]), None);
        assert!(thumbnails.due().next().is_none());
    }

    #[test]
    fn the_planner_is_unsettled_while_a_small_picture_is_due() {
        let one = "the small picture of 1 layout is being drawn";
        assert_eq!(due_text(0), None);
        assert_eq!(due_text(1).as_deref(), Some(one));
        assert_eq!(
            due_text(3).as_deref(),
            Some("the small pictures of 3 layouts are being drawn")
        );

        let mut thumbnails = Thumbnails::default();
        let generation = thumbnails.want(&marked([0, 1, 2])).expect("a batch");
        let waits = |thumbnails: &Thumbnails| due_text(thumbnails.due().count());
        assert_eq!(
            waits(&thumbnails).as_deref(),
            Some("the small pictures of 3 layouts are being drawn")
        );
        assert!(thumbnails.landed(generation, 0));
        assert_eq!(
            waits(&thumbnails).as_deref(),
            Some("the small pictures of 2 layouts are being drawn")
        );
        thumbnails.failed(generation);
        assert_eq!(waits(&thumbnails), None);
    }
}
