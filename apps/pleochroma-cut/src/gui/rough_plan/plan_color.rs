//! What is known about the rough color of the layouts on screen: the poses the color wizard
//! stored, the color itself and whether a read of them is under way.
//!
//! Window-free and library-free. It is a field of the shown list
//! ([`ShownPlan`](super::run::ShownPlan)), so it moves with the layouts it describes.

use crate::gui::rough_colour::{
    preview::{PlanColorRead, PoseOption, PreviewInputs, StoredColor},
    store::PoseChoices,
};
use std::sync::Arc;

/// What is known about the color wizard's data of the layouts on screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct PlanColor {
    poses: PoseChoices,
    color: StoredColor,
    reading: bool,
    option: PoseOption,
}

impl PlanColor {
    /// The state of a plan that was just opened: its stored poses and Stone Orientation, no
    /// color read yet.
    #[must_use]
    pub(super) const fn opened_with(poses: PoseChoices, option: PoseOption) -> Self {
        Self {
            poses,
            color: StoredColor::Absent,
            reading: false,
            option,
        }
    }

    /// Takes the poses and the Stone Orientation that were just stored; the color and a read
    /// under way stay.
    pub(super) fn store(&mut self, poses: PoseChoices, option: PoseOption) {
        self.poses = poses;
        self.option = option;
    }

    /// The stored Stone Orientation.
    #[must_use]
    pub(super) const fn option(&self) -> PoseOption {
        self.option
    }

    /// A read is under way; what is held stays until its answer is in.
    pub(super) const fn begin_read(&mut self) {
        self.reading = true;
    }

    /// Takes the answer of a read and says whether the poses or the color differ from what was
    /// held. The option alone changes no picture.
    pub(super) fn take(&mut self, read: PlanColorRead) -> bool {
        let changed = self.poses != read.poses || self.color != read.color;
        self.option = read.option;
        self.poses = read.poses;
        self.color = read.color;
        self.reading = false;
        changed
    }

    /// The read failed with `sentence`: the color cannot be used, the poses stay. Says whether
    /// the color differs from what was held.
    pub(super) fn read_failed(&mut self, sentence: String) -> bool {
        let color = StoredColor::Unusable(sentence);
        let changed = self.color != color;
        self.color = color;
        self.reading = false;
        changed
    }

    /// The color wizard's stored pose choices.
    #[must_use]
    pub(super) const fn poses(&self) -> &PoseChoices {
        &self.poses
    }

    /// The color the previews are drawn with, if there is a usable one.
    #[must_use]
    pub(super) const fn inputs(&self) -> Option<&Arc<PreviewInputs>> {
        match &self.color {
            StoredColor::Ready(inputs) => Some(inputs),
            StoredColor::Absent | StoredColor::Unusable(_) => None,
        }
    }

    /// The color as the last read found it.
    #[must_use]
    pub(super) const fn color(&self) -> &StoredColor {
        &self.color
    }

    /// Whether a read is under way.
    #[must_use]
    pub(super) const fn is_reading(&self) -> bool {
        self.reading
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::test_store::{absorber, watermelon};
    use pleochroma::optics::zoning::ZonedAbsorption;

    fn ready(zoned: ZonedAbsorption) -> StoredColor {
        StoredColor::Ready(Arc::new(PreviewInputs {
            plan_id: 1,
            rough_zoned: zoned,
        }))
    }

    fn read(pose: u8, color: StoredColor) -> PlanColorRead {
        PlanColorRead {
            poses: PoseChoices::from([((0, 0), pose)]),
            option: PoseOption::BestColour,
            color,
        }
    }

    #[test]
    fn a_refused_read_keeps_the_poses_the_plan_was_opened_with() {
        let poses = PoseChoices::from([((0, 0), 1)]);
        let mut held = PlanColor::opened_with(poses.clone(), PoseOption::BestColour);
        held.begin_read();
        assert!(held.read_failed("x".to_owned()));
        assert_eq!(held.poses(), &poses);
        assert_eq!(held.color(), &StoredColor::Unusable("x".to_owned()));
        assert!(!held.is_reading());

        held.begin_read();
        assert!(held.take(read(1, ready(watermelon()))));
        assert_eq!(held.color(), &ready(watermelon()));
        assert_eq!(held.poses(), &poses);
    }

    #[test]
    fn an_option_alone_redraws_nothing() {
        let mut held = PlanColor::opened_with(PoseChoices::new(), PoseOption::Keep);
        let changed = held.take(PlanColorRead {
            poses: PoseChoices::new(),
            option: PoseOption::BestColour,
            color: StoredColor::Absent,
        });
        assert!(!changed);
        assert_eq!(held.option(), PoseOption::BestColour);

        let turned = PoseChoices::from([((0, 0), 1)]);
        held.store(turned.clone(), PoseOption::BestColour);
        assert_eq!(held.poses(), &turned);
        assert!(!held.is_reading());
    }

    #[test]
    fn an_answer_that_changes_nothing_redraws_nothing() {
        let a = || ready(watermelon());
        let b = || ready(ZonedAbsorption::new(absorber(480.0, 0.1)));
        let mut held =
            PlanColor::opened_with(PoseChoices::from([((0, 0), 1)]), PoseOption::BestColour);
        let rows = [
            (read(1, StoredColor::Absent), false),
            (read(1, a()), true),
            (read(1, a()), false),
            (read(1, b()), true),
            (read(2, b()), true),
            (read(2, StoredColor::Absent), true),
        ];
        for (row, (answer, changed)) in rows.into_iter().enumerate() {
            held.begin_read();
            assert!(held.is_reading(), "row {row}");
            let usable = matches!(answer.color, StoredColor::Ready(_));
            assert_eq!(held.take(answer), changed, "row {row}");
            assert!(!held.is_reading(), "row {row}");
            assert_eq!(held.inputs().is_some(), usable, "row {row}");
        }
        for (sentence, changed) in [("x", true), ("x", false), ("y", true)] {
            held.begin_read();
            assert!(held.is_reading(), "{sentence}");
            assert_eq!(held.read_failed(sentence.to_owned()), changed, "{sentence}");
            assert!(!held.is_reading(), "{sentence}");
            assert!(held.inputs().is_none(), "{sentence}");
            assert_eq!(held.poses(), &PoseChoices::from([((0, 0), 2)]));
            assert_eq!(held.color(), &StoredColor::Unusable(sentence.to_owned()));
        }
    }
}
