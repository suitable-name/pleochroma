//! Whether a dialog holds its real content.

/// A gear the design does not have: 64 teeth, or 96 when it has 64.
#[must_use]
pub const fn other_gear(teeth: u32) -> i32 {
    if teeth == 64 { 96 } else { 64 }
}

/// Why the Gear Remap dialog does not show the step from `wanted.0` to `wanted.1` teeth.
#[must_use]
pub fn gear_remap_problem(shown: (i32, i32), rows: usize, wanted: (i32, i32)) -> Option<String> {
    if shown != wanted {
        Some(format!(
            "the dialog shows gear {} to {}, expected {} to {}",
            shown.0, shown.1, wanted.0, wanted.1
        ))
    } else if rows == 0 {
        Some("the dialog lists no index position".to_owned())
    } else {
        None
    }
}

/// Why the metadata editor does not hold the library design `row`.
#[must_use]
pub fn metadata_problem(seed: i32, row: i32) -> Option<String> {
    (seed != row).then(|| format!("the editor holds design {seed}, expected {row}"))
}

/// Why the first job does not read as paused.
///
/// `primary_action` is the row's own action (2 is Resume), `resume_buttons` how many Resume
/// buttons are on screen.
#[must_use]
pub fn paused_row_problem(primary_action: Option<i32>, resume_buttons: usize) -> Option<String> {
    match primary_action {
        None => Some("there is no job".to_owned()),
        Some(2) if resume_buttons == 0 => Some("no Resume button is on screen".to_owned()),
        Some(2) => None,
        Some(action) => Some(format!("the first job offers action {action}, not Resume")),
    }
}

#[cfg(test)]
mod tests {
    use super::{gear_remap_problem, metadata_problem, other_gear, paused_row_problem};

    #[test]
    fn a_job_that_still_offers_pause_is_not_paused() {
        assert_eq!(
            paused_row_problem(Some(1), 0).as_deref(),
            Some("the first job offers action 1, not Resume")
        );
        assert_eq!(
            paused_row_problem(Some(2), 0).as_deref(),
            Some("no Resume button is on screen")
        );
        assert_eq!(
            paused_row_problem(None, 0).as_deref(),
            Some("there is no job")
        );
        assert_eq!(paused_row_problem(Some(2), 1), None);
    }

    #[test]
    fn a_dialog_without_its_content_is_named() {
        let wanted = (96, 64);
        assert_eq!(
            gear_remap_problem((0, 0), 0, wanted).as_deref(),
            Some("the dialog shows gear 0 to 0, expected 96 to 64")
        );
        assert_eq!(
            gear_remap_problem((96, 64), 0, wanted).as_deref(),
            Some("the dialog lists no index position")
        );
        assert_eq!(
            gear_remap_problem((64, 96), 8, wanted).as_deref(),
            Some("the dialog shows gear 64 to 96, expected 96 to 64")
        );
        assert_eq!(gear_remap_problem((96, 64), 8, wanted), None);
        assert_eq!(
            metadata_problem(0, 12).as_deref(),
            Some("the editor holds design 0, expected 12")
        );
        assert_eq!(metadata_problem(12, 12), None);
        assert_eq!([other_gear(96), other_gear(64), other_gear(80)], [64, 96, 64]);
    }
}
