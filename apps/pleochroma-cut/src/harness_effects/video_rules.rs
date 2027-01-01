//! What the filmed routes of the tutorial videos decide with: plain functions, without a window.

use pleochroma::optics::raytracer::camera::FACE_UP_PITCH;
use pleochroma_solid::preview::camera::turn_quarter_yaw;

pub mod layers;

/// A camera pose: yaw, pitch (radians) and distance.
pub type Pose = (f32, f32, f32);

/// What a camera button does with a pose.
pub type PoseButton = fn(Pose) -> Pose;

/// How far a part of a pose may stand from the wanted one.
const POSE_TOLERANCE: f32 = 0.001;

/// The camera buttons the step "Turn the stone and move the light" names, in its order, and the
/// pose each gives.
pub const NAMED_POSES: [(&str, PoseButton); 4] = [
    ("Front", front_pose),
    ("Top", top_pose),
    ("Turn 90\u{b0}", quarter_turn_pose),
    ("Reset Camera", reset_pose),
];

/// The pose the Front button gives.
const fn front_pose(pose: Pose) -> Pose {
    (0.0, 0.0, pose.2)
}

/// The pose the Top button gives.
const fn top_pose(pose: Pose) -> Pose {
    (0.0, FACE_UP_PITCH, pose.2)
}

/// The pose the quarter turn button gives.
fn quarter_turn_pose(pose: Pose) -> Pose {
    (turn_quarter_yaw(pose.0), pose.1, pose.2)
}

/// The pose Reset Camera gives, whatever the pose before.
const fn reset_pose(_: Pose) -> Pose {
    (0.60, 0.45, 2.4)
}

/// Whether `pose` is `wanted`, each part within 0.001.
#[must_use]
pub const fn pose_reached(pose: Pose, wanted: Pose) -> bool {
    (pose.0 - wanted.0).abs() <= POSE_TOLERANCE
        && (pose.1 - wanted.1).abs() <= POSE_TOLERANCE
        && (pose.2 - wanted.2).abs() <= POSE_TOLERANCE
}

/// Whether the render queue is empty when a lesson starts; `rows` is what the list holds.
///
/// # Errors
///
/// The sentence the video stops with.
pub fn queue_is_empty(rows: usize) -> Result<(), String> {
    if rows == 0 {
        Ok(())
    } else {
        Err(format!(
            "the library copy still holds {rows} render job(s) before the lesson adds one"
        ))
    }
}

/// What the wait for an export's files sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportWait {
    /// The export is not over.
    Running,
    /// The files are written and nothing failed.
    Written,
    /// The export ended with an error.
    Failed,
}

/// Judges one look at an export: a run that ended with an error has failed, also when some files
/// are there.
#[must_use]
pub const fn export_wait(files_there: bool, exporting: bool, has_error: bool) -> ExportWait {
    match (exporting, has_error) {
        (false, true) => ExportWait::Failed,
        (false, false) if files_there => ExportWait::Written,
        _ => ExportWait::Running,
    }
}

/// Whether one of a step's `actions` quotes `reason` word for word.
#[must_use]
pub fn quotes_reason(actions: &[String], reason: &str) -> bool {
    let reason = reason.trim();
    let reason = reason.strip_suffix('.').unwrap_or(reason);
    !reason.is_empty() && actions.iter().any(|action| action.contains(reason))
}

#[cfg(test)]
mod tests {
    use super::{
        ExportWait, NAMED_POSES, export_wait, pose_reached, queue_is_empty, quotes_reason,
    };
    use pleochroma_editor::guide::{GuideCatalog, StepField};
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn the_live_render_video_shows_every_named_tool() {
        let catalog = GuideCatalog::new();
        let step = catalog
            .get("viewing-live-render")
            .and_then(|guide| {
                guide
                    .steps
                    .iter()
                    .find(|step| step.title == "Turn the stone and move the light")
            })
            .expect("the step");
        let filmed: Vec<&str> = NAMED_POSES.iter().map(|(name, _)| *name).collect();
        let named = ["Front", "Top", "Turn 90\u{b0}", "Reset Camera"];
        assert_eq!(step.field_control_names(StepField::Action(3)), named);
        assert_eq!(filmed, named);

        let wanted = [
            (0.0, 0.0, 3.0),
            (0.0, FRAC_PI_2, 3.0),
            (1.0 + FRAC_PI_2, 0.3, 3.0),
            (0.60, 0.45, 2.4),
        ];
        for ((name, pose), expected) in NAMED_POSES.into_iter().zip(wanted) {
            let reached = pose((1.0, 0.3, 3.0));
            assert!(pose_reached(reached, expected), "{name}: {reached:?}");
        }

        let at = (0.0, 0.0, 3.0);
        assert!(pose_reached(at, at));
        assert!(pose_reached((0.0009, 0.0, 3.0), at));
        for off in [(0.002, 0.0, 3.0), (0.0, 0.002, 3.0), (0.0, 0.0, 3.002)] {
            assert!(!pose_reached(off, at), "{off:?}");
        }
    }

    #[test]
    fn a_lesson_starts_only_with_an_empty_queue() {
        assert_eq!(queue_is_empty(0), Ok(()));
        for rows in [1, 3] {
            assert_eq!(
                queue_is_empty(rows),
                Err(format!(
                    "the library copy still holds {rows} render job(s) before the lesson adds one"
                ))
            );
        }
    }

    #[test]
    fn a_failed_export_ends_its_wait_at_once() {
        for (files_there, exporting, has_error, expected) in [
            (false, false, true, ExportWait::Failed),
            (true, false, true, ExportWait::Failed),
            (true, false, false, ExportWait::Written),
            (false, false, false, ExportWait::Running),
            (false, true, false, ExportWait::Running),
            (true, true, false, ExportWait::Running),
            (false, true, true, ExportWait::Running),
            (true, true, true, ExportWait::Running),
        ] {
            assert_eq!(
                export_wait(files_there, exporting, has_error),
                expected,
                "{files_there} {exporting} {has_error}"
            );
        }
    }

    #[test]
    fn a_reason_is_quoted_word_for_word() {
        let right = vec![
            "While the Diagram view shows, Toggle Slice Mode is dim and says Leave the Diagram view first."
                .to_owned(),
            "Close the palette with Esc.".to_owned(),
        ];
        let wrong =
            vec!["Toggle Slice Mode is dim and says Not available in the Diagram view.".to_owned()];
        let none: Vec<String> = Vec::new();
        for (actions, reason, quoted) in [
            (&right, "Leave the Diagram view first", true),
            (&right, " Leave the Diagram view first. ", true),
            (&wrong, "Leave the Diagram view first", false),
            (&right, "", false),
            (&right, ".", false),
            (&none, "Leave the Diagram view first", false),
        ] {
            assert_eq!(quotes_reason(actions, reason), quoted, "{reason:?} {actions:?}");
        }
    }
}
