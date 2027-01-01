//! The angles a lesson starts with, read from its template.

use pleochroma_editor::{
    guide::{GuideCatalog, StartingState},
    templates::template_spec,
};

/// The size of the angle that the tier `tier` has when the lesson `lesson` starts.
///
/// # Errors
///
/// The lesson is unknown or starts from no template, or the template has no such tier.
pub fn start_angle(lesson: &str, tier: &str) -> Result<f64, String> {
    let spec = GuideCatalog::new()
        .get(lesson)
        .and_then(|guide| match guide.starting_state {
            StartingState::Template(card) => i32::try_from(card).ok(),
            _ => None,
        })
        .and_then(template_spec)
        .ok_or_else(|| format!("the lesson {lesson:?} starts from no template"))?;
    spec.tiers()
        .iter()
        .find(|row| row.name == tier)
        .map(|row| row.angle_deg.abs())
        .ok_or_else(|| format!("the template of the lesson {lesson:?} has no tier {tier:?}"))
}

#[cfg(test)]
mod tests {
    use super::start_angle;

    #[test]
    fn the_start_angles_come_from_the_lessons_template() {
        for (lesson, tier, wanted) in [
            ("optimizing-tune-by-hand", "Crown Main", 34.5),
            ("optimizing-tune-by-hand", "Pavilion Main", 40.0),
            ("optimizing-retarget-shift", "Pavilion Main", 40.0),
            ("solving-trials", "Crown Main", 34.5),
        ] {
            let angle = start_angle(lesson, tier).expect("a lesson that starts from a template");
            assert!((angle - wanted).abs() < 1e-9, "{lesson} {tier}: {angle}");
        }
        for lesson in ["optimizing-deep-solve", "no-such-lesson"] {
            assert_eq!(
                start_angle(lesson, "Crown Main"),
                Err(format!("the lesson {lesson:?} starts from no template"))
            );
        }
        assert_eq!(
            start_angle("solving-trials", "Culet"),
            Err("the template of the lesson \"solving-trials\" has no tier \"Culet\"".to_owned())
        );
    }
}
