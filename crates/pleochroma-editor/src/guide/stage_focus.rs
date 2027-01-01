//! Camera focus for a guided tutorial step: which side of the stone the step's tier is on.
//!
//! Pure data and derivation rules, with no UI dependencies.

use super::{
    CMD_COMPARE, CMD_SNAPSHOT, CMD_SOLVE, CameraFocus, Goal, GuideStep, Perform, TierAction,
    TierEntry,
};
use crate::loading::parse_angle_only;
use pleochroma_cut_core::is_girdle_angle;

/// The camera focus of `step`.
///
/// The whole stone for a solve or a new design, else the side of the tier a goal or recipe
/// names, else the current pose.
pub(super) fn derive_focus(step: &GuideStep) -> CameraFocus {
    // Check for Whole stone targets/goals/recipes first.
    if matches!(
        &step.goal,
        Goal::SolvedClosed | Goal::YieldApplied | Goal::FreshDesign { .. }
    ) {
        return CameraFocus::Whole;
    }
    if matches!(
        step.highlight_target.as_str(),
        "new_design_dialog" | "solve_button" | "auto_solve" | "deep_solve_button" | "verdict_badge"
    ) {
        return CameraFocus::Whole;
    }
    if let Some(perf) = &step.perform {
        if matches!(perf, Perform::NewDesign { .. } | Perform::Yield { .. }) {
            return CameraFocus::Whole;
        }
        if let Perform::Command(cmd) = perf
            && matches!(cmd.as_str(), CMD_SOLVE | CMD_COMPARE | CMD_SNAPSHOT)
        {
            return CameraFocus::Whole;
        }
    }

    // Next, check tier from Goal.
    if let Some(focus) = focus_from_goal(&step.goal) {
        return focus;
    }

    // Next, check recipe (Perform).
    if let Some(perf) = &step.perform
        && let Some(focus) = focus_from_perform(perf)
    {
        return focus;
    }

    CameraFocus::Keep
}

fn focus_from_goal(goal: &Goal) -> Option<CameraFocus> {
    match goal {
        Goal::TierMatches {
            name, angle_deg, ..
        } => focus_from_name_and_angle(name, Some(*angle_deg)),
        Goal::TierExists(name) => focus_from_name_and_angle(name, None),
        Goal::All(inner) | Goal::Any(inner) => inner.iter().find_map(focus_from_goal),
        _ => None,
    }
}

fn focus_from_perform(perf: &Perform) -> Option<CameraFocus> {
    match perf {
        Perform::Tier(entry) => focus_from_tier_entry(entry),
        Perform::SelectTier(name)
        | Perform::TierAction(TierAction::Facet { tier: name, .. })
        | Perform::MirrorTier { tier: name, .. }
        | Perform::ClearRelation(name)
        | Perform::TierNote { tier: name, .. }
        | Perform::CheaterOffset { tier: name, .. } => focus_from_name_and_angle(name, None),
        Perform::Steps(series) => {
            let angle = parse_angle_only(&series.start).ok();
            focus_from_name_and_angle(&series.name, angle)
        }
        Perform::Sequence(parts) => parts.iter().find_map(focus_from_perform),
        _ => None,
    }
}

fn focus_from_tier_entry(entry: &TierEntry) -> Option<CameraFocus> {
    let name = entry
        .name
        .as_deref()
        .or(entry.edit.as_deref())
        .unwrap_or_default();
    let angle = entry
        .angle
        .as_deref()
        .and_then(|a| parse_angle_only(a).ok());
    focus_from_name_and_angle(name, angle)
}

fn focus_from_name_and_angle(name: &str, angle: Option<f64>) -> Option<CameraFocus> {
    let lower = name.trim().to_ascii_lowercase();
    // A block code is a letter on its own or followed by digits. Culet is a name.
    if let Some((&letter, suffix)) = lower.as_bytes().split_first()
        && suffix.iter().all(u8::is_ascii_digit)
    {
        match letter {
            b'c' => return Some(CameraFocus::Crown),
            b'p' => return Some(CameraFocus::Pavilion),
            b'g' => return Some(CameraFocus::Girdle),
            b't' => return Some(CameraFocus::Top),
            _ => {}
        }
    }

    let words = lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|word| !word.is_empty());
    for word in words.clone() {
        match word {
            "culet" | "pavilion" => return Some(CameraFocus::Pavilion),
            "crown" => return Some(CameraFocus::Crown),
            _ => {}
        }
    }

    // Upper and lower qualify the sloping girdle and break tiers.
    let mut previous = "";
    for word in words {
        match (previous, word) {
            ("lower", "girdle" | "break") => return Some(CameraFocus::Pavilion),
            ("upper", "girdle") | (_, "star" | "break" | "kite") => {
                return Some(CameraFocus::Crown);
            }
            (_, "girdle") => return Some(CameraFocus::Girdle),
            (_, "table") => return Some(CameraFocus::Top),
            _ => previous = word,
        }
    }

    angle.and_then(focus_from_angle)
}

fn focus_from_angle(angle_deg: f64) -> Option<CameraFocus> {
    if !angle_deg.is_finite() || angle_deg.abs() > 90.0 {
        return None;
    }
    if is_girdle_angle(angle_deg) {
        Some(CameraFocus::Girdle)
    } else if angle_deg.is_sign_negative() {
        // The form uses minus zero for the culet.
        Some(CameraFocus::Pavilion)
    } else if angle_deg == 0.0 {
        Some(CameraFocus::Top)
    } else {
        Some(CameraFocus::Crown)
    }
}

#[cfg(test)]
mod tests {
    use super::focus_from_name_and_angle;
    use crate::guide::CameraFocus;

    #[test]
    fn a_tier_is_framed_by_its_side() {
        for (name, angle, focus) in [
            ("Crown Main", Some(34.5), Some(CameraFocus::Crown)),
            ("P1", Some(40.0), Some(CameraFocus::Pavilion)),
            ("T", Some(0.0), Some(CameraFocus::Top)),
            ("Culet", Some(0.0), Some(CameraFocus::Pavilion)),
            ("Girdle", None, Some(CameraFocus::Girdle)),
            ("Cap", None, None),
            ("Star", Some(23.0), Some(CameraFocus::Crown)),
        ] {
            assert_eq!(focus_from_name_and_angle(name, angle), focus, "{name}");
        }
    }
}
