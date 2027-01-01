//! The frames of a video, planned once: their poses and which of them repeat a picture.

use super::{FramePose, earlier_same_frame, frame_poses};

/// The frames of a video, and which of them show an earlier picture again.
pub struct FramePlan {
    poses: Vec<FramePose>,
    same_as: Vec<Option<usize>>,
}

impl FramePlan {
    /// The plan of the video over `axes` (see [`frame_poses`]).
    #[must_use]
    pub fn of(axes: &[usize], start_deg: f64, end_deg: f64, step_deg: f64) -> Self {
        let poses = frame_poses(axes, start_deg, end_deg, step_deg);
        let same_as = earlier_same_frame(&poses);
        Self { poses, same_as }
    }

    /// How many frames the video has.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.poses.len()
    }

    /// The pose of every frame, in order.
    #[must_use]
    pub fn poses(&self) -> &[FramePose] {
        &self.poses
    }

    /// Whether frame `index` shows the picture of an earlier frame.
    #[must_use]
    pub fn is_repeat(&self, index: usize) -> bool {
        self.picture_of(index) != index
    }

    /// The frame whose picture frame `index` shows: itself, or the first one of its pose.
    #[must_use]
    pub fn picture_of(&self, index: usize) -> usize {
        self.same_as.get(index).copied().flatten().unwrap_or(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_knows_the_first_frame_of_every_picture() {
        let two = FramePlan::of(&[0, 2], -2.0, 2.0, 2.0);
        assert_eq!(two.total(), 9);
        assert_eq!(two.poses().len(), 9);
        let pictures: Vec<usize> = (0..9).map(|index| two.picture_of(index)).collect();
        assert_eq!(pictures, [0, 1, 0, 3, 0, 5, 6, 7, 6]);
        let repeats: Vec<usize> = (0..9).filter(|&index| two.is_repeat(index)).collect();
        assert_eq!(repeats, [2, 4, 8]);

        let one = FramePlan::of(&[0], -2.0, 2.0, 2.0);
        assert_eq!(one.total(), 3);
        assert!((0..3).all(|index| !one.is_repeat(index)));

        assert_eq!(FramePlan::of(&[0], 10.0, -10.0, 1.0).total(), 0);
    }
}
