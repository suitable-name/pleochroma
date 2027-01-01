//! What the chip, the export line and the messages say about a pose.

use pleochroma::render_setup::StonePose;

/// The text of the Live view's chip: `Stone Pose · tilted 75°`, or `Stone Pose · rotated` for a
/// stone that is turned or spun but not tilted. Empty for the stone as designed.
#[must_use]
pub fn pose_chip_text(pose: StonePose) -> String {
    if pose.is_identity() {
        String::new()
    } else if pose.tilt_deg >= 0.5 {
        format!("Stone Pose \u{b7} tilted {:.0}\u{b0}", pose.tilt_deg)
    } else {
        "Stone Pose \u{b7} rotated".to_owned()
    }
}

/// The export dialog's line, `Stone Pose: tilt 75°, turn 30°, spin 0°`. Empty for the stone as
/// designed.
#[must_use]
pub fn pose_export_text(pose: StonePose) -> String {
    let detail = crate::gui::render_jobs::convert::stone_pose_detail(pose);
    detail
        .strip_prefix(" \u{b7} ")
        .map_or_else(|| detail.clone(), str::to_owned)
}

/// The toast Product Shot ends with. The Tray Reflection shows the mirror image only on a studio
/// light or lit model with a backdrop (`tray_in_scope`) and only above 0.
#[must_use]
pub const fn product_shot_toast(tray_reflection: f32, tray_in_scope: bool) -> &'static str {
    if !tray_in_scope {
        "Product Shot set the pose and the camera. The Tray Reflection needs a studio light with a backdrop."
    } else if tray_reflection <= 0.0 {
        "Product Shot set the pose and the camera. Turn on the Tray Reflection for the mirror image."
    } else {
        "Product Shot set the pose and the camera."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_product_shot_toast_names_the_missing_reflection_or_scope() {
        assert!(product_shot_toast(0.0, true).contains("Turn on the Tray Reflection"));
        assert_eq!(
            product_shot_toast(0.3, true),
            "Product Shot set the pose and the camera."
        );
        assert!(product_shot_toast(0.3, false).contains("needs a studio light with a backdrop"));
        assert!(product_shot_toast(0.0, false).contains("needs a studio light with a backdrop"));
    }

    #[test]
    fn the_chip_names_the_tilt_and_is_empty_for_the_stone_as_designed() {
        assert_eq!(pose_chip_text(StonePose::IDENTITY), "");
        assert_eq!(
            pose_chip_text(StonePose {
                tilt_deg: 74.6,
                turn_deg: 10.0,
                spin_deg: 0.0,
            }),
            "Stone Pose \u{b7} tilted 75\u{b0}"
        );
        assert_eq!(
            pose_chip_text(StonePose {
                tilt_deg: 0.0,
                turn_deg: 10.0,
                spin_deg: 0.0,
            }),
            "Stone Pose \u{b7} rotated"
        );
    }

    #[test]
    fn the_export_line_drops_the_queue_separator() {
        assert_eq!(pose_export_text(StonePose::IDENTITY), "");
        assert_eq!(
            pose_export_text(StonePose {
                tilt_deg: 90.0,
                turn_deg: 30.0,
                spin_deg: 0.0,
            }),
            "Stone Pose: tilt 90\u{b0}, turn 30\u{b0}, spin 0\u{b0}"
        );
    }
}
