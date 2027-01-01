//! The stone menu's choices, its action numbers and the note texts of Re-Fit This Piece
//! and Free Orientation, shared by the desktop window and the browser screen.
//!
//! - **Box poses**: turn the stone to another of its four box poses (a half turn about one of
//!   its own axes). The piece and the weight stay; only the crystal axis angle changes.
//! - **Lock / Unlock** and **Reason**: kept with the stone's choice, saved with the plan and
//!   printed on the cutting sheet.
//! - **Re-Fit This Piece** and **Free Orientation**: the notes the window shows while the
//!   fit is worked out and while the stone can be turned by dragging it.

use glam::{DMat3, DVec3};
use pleochroma_cut_core::rough_plan::{POSE_COUNT, fit::StonePose, orientation::StoneChoice};

/// The actions of the stone menu, as the window's `stone_action` numbers them: box pose.
pub const ACTION_POSE: i32 = 0;
/// Free Orientation on or off.
pub const ACTION_FREE: i32 = 1;
/// Re-Fit This Piece.
pub const ACTION_REFIT: i32 = 2;
/// Lock or Unlock.
pub const ACTION_LOCK: i32 = 3;
/// The Reason.
pub const ACTION_REASON: i32 = 4;

/// The longest Reason a plan stores, in characters.
pub const MAX_REASON_CHARS: usize = 500;

/// How far a stone turns for one pixel of a drag, in degrees.
pub const DEGREES_PER_PIXEL: f64 = 0.5;

/// The note of a stone while its piece is fitted again.
pub const FITTING_AGAIN_NOTE: &str = "Fitting the piece again...";

/// The note when no stone of the design fits the piece under the rule.
pub const NO_FIT_NOTE: &str = "No stone of this design fits the piece under the rule.";

/// The note after the piece was fitted again.
pub const FITTED_AGAIN_NOTE: &str = "The piece was fitted again.";

/// The note of a stone while it is made ready to turn by hand (a single-stone fit).
pub const GETTING_READY_NOTE: &str = "Getting the stone ready...";

/// The note of a stone that cannot be re-fitted or turned because its job cannot be made.
pub const NO_JOB_NOTE: &str =
    "This stone cannot be worked on: its design or the rough of these layouts is gone.";

/// The note when a re-fit answers for a stone that is no longer the one it was started for.
pub const STONE_CHANGED_NOTE: &str =
    "The stone changed meanwhile, so the piece was not fitted again.";

/// The note while the stone can be turned by dragging it in the 3D view.
pub const TURN_NOTE: &str =
    "Drag the stone in the 3D view to turn it. Press Done Turning when it sits right.";

/// The choice for a stone after the box pose `text` was picked (`None` for text that is not one of
/// the poses). The pose replaces a pose placed by hand.
///
/// `planned` is the planner's own pose when the color wizard turned the stone, else `None`. Pose 0
/// then keeps that pose as the stone's fixed one, so that it wins over the wizard's.
#[must_use]
pub fn with_pose(
    choice: &StoneChoice,
    text: &str,
    planned: Option<&StonePose>,
) -> Option<StoneChoice> {
    let pose: u8 = text.trim().parse().ok()?;
    (pose < POSE_COUNT).then(|| StoneChoice {
        pose,
        free_pose: if pose == 0 { planned.copied() } else { None },
        ..choice.clone()
    })
}

/// The choice for a stone after Lock or Unlock.
#[must_use]
pub fn with_lock_flipped(choice: &StoneChoice) -> StoneChoice {
    StoneChoice {
        locked: !choice.locked,
        ..choice.clone()
    }
}

/// The choice for a stone after the Reason `text` was typed.
#[must_use]
pub fn with_reason(choice: &StoneChoice, text: &str) -> StoneChoice {
    StoneChoice {
        reason: text.trim().chars().take(MAX_REASON_CHARS).collect(),
        ..choice.clone()
    }
}

/// The choice for a stone after it was re-fitted: the pose chosen for the old stone means nothing
/// for the new one; a lock and a Reason stay.
#[must_use]
pub fn after_refit(choice: &StoneChoice) -> StoneChoice {
    StoneChoice {
        pose: 0,
        free_pose: None,
        ..choice.clone()
    }
}

/// The axes of a stone turned by a drag of `(dx, dy)` pixels seen from a camera whose right and
/// up directions are `right` and `up`: the new axes of its pose.
#[must_use]
pub fn turned_axes(
    axes: [[f64; 3]; 3],
    right: DVec3,
    up: DVec3,
    dx: f32,
    dy: f32,
) -> [[f64; 3]; 3] {
    let about_up = DMat3::from_axis_angle(up, (f64::from(dx) * DEGREES_PER_PIXEL).to_radians());
    let about_right =
        DMat3::from_axis_angle(right, (f64::from(dy) * DEGREES_PER_PIXEL).to_radians());
    let turn = about_right * about_up;
    axes.map(|axis| (turn * DVec3::from_array(axis)).to_array())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pose_is_one_of_the_four_box_poses() {
        let choice = StoneChoice {
            locked: true,
            reason: "flaw".to_string(),
            ..StoneChoice::default()
        };
        let posed = with_pose(&choice, "2", None).expect("pose 2");
        assert_eq!(posed.pose, 2);
        assert!(posed.locked, "a lock stays");
        assert_eq!(posed.reason, "flaw", "a Reason stays");
        assert!(with_pose(&choice, "4", None).is_none());
        assert!(with_pose(&choice, "x", None).is_none());
        assert_eq!(with_pose(&choice, " 0 ", None).map(|c| c.pose), Some(0));
    }

    #[test]
    fn a_pose_replaces_a_pose_placed_by_hand() {
        let hand = StoneChoice {
            free_pose: Some(pleochroma_cut_core::rough_plan::fit::StonePose {
                center_mm: [0.0; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            }),
            ..StoneChoice::default()
        };
        assert!(
            with_pose(&hand, "1", None)
                .expect("pose 1")
                .free_pose
                .is_none()
        );
    }

    #[test]
    fn lock_flips_and_keeps_the_rest() {
        let choice = StoneChoice {
            pose: 3,
            reason: "keep".to_string(),
            ..StoneChoice::default()
        };
        let locked = with_lock_flipped(&choice);
        assert!(locked.locked);
        assert_eq!((locked.pose, locked.reason.as_str()), (3, "keep"));
        assert!(!with_lock_flipped(&locked).locked);
    }

    #[test]
    fn a_reason_is_trimmed_and_limited() {
        let choice = StoneChoice::default();
        assert_eq!(
            with_reason(&choice, "  avoids the crack  ").reason,
            "avoids the crack"
        );
        let long = "x".repeat(MAX_REASON_CHARS + 50);
        assert_eq!(
            with_reason(&choice, &long).reason.chars().count(),
            MAX_REASON_CHARS
        );
        assert!(with_reason(&choice, "  ").is_default());
    }

    #[test]
    fn a_refit_forgets_the_pose_of_the_old_stone_and_keeps_lock_and_reason() {
        let choice = StoneChoice {
            pose: 2,
            locked: true,
            reason: "r".to_string(),
            ..StoneChoice::default()
        };
        let refitted = after_refit(&choice);
        assert_eq!((refitted.pose, refitted.locked), (0, true));
        assert_eq!(refitted.reason, "r");
    }

    #[test]
    fn a_drag_turns_the_pose_about_the_cameras_up_and_right_directions() {
        let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        // No movement, no turn.
        assert_eq!(
            turned_axes(identity, DVec3::X, DVec3::Y, 0.0, 0.0),
            identity
        );
        // 180 pixels at half a degree each is a quarter turn about the up axis (+Y):
        // +X goes to -Z.
        let turned = turned_axes(identity, DVec3::X, DVec3::Y, 180.0, 0.0);
        assert!(
            (DVec3::from_array(turned[0]) - DVec3::NEG_Z).length() < 1e-9,
            "{turned:?}"
        );
        assert!((DVec3::from_array(turned[1]) - DVec3::Y).length() < 1e-9);
        // The axes stay a proper frame.
        let x = DVec3::from_array(turned[0]);
        let y = DVec3::from_array(turned[1]);
        let z = DVec3::from_array(turned[2]);
        assert!((x.cross(y) - z).length() < 1e-9);
    }
}
