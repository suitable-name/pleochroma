//! Checks the actual guide progress recorded by the debug driver.

use crate::debug_model::Record;

/// Each expected step was shown, settled and followed by the next step or the closed guide.
///
/// # Errors
///
/// The run has no expected steps or does not show the complete settled sequence.
pub fn completed_steps(records: &[Record], total: usize) -> Result<(), String> {
    let count = i32::try_from(total).map_err(|_| "the guide has too many steps")?;
    if count == 0 {
        return Err("the guide has no steps to verify".to_owned());
    }
    let mut seen = 0;
    for record in records.iter().filter(|record| record.index.is_some()) {
        seen += 1;
        let number = i32::try_from(seen).map_err(|_| "the run reported too many steps")?;
        let began = record.before.as_ref().is_some_and(|state| {
            state.open && state.step == number && state.total == count
        });
        let ended = record.after.as_ref().is_some_and(|state| {
            if number == count {
                !state.open
            } else {
                state.open && Some(state.step) == number.checked_add(1) && state.total == count
            }
        });
        if record.index != Some(seen) || seen > total || record.kind != "step"
            || !record.finished || record.error.is_some() || !began || !ended
        {
            return Err(format!("step {seen} did not complete as expected"));
        }
    }
    if seen != total {
        return Err(format!("the run completed {seen} of {total} steps"));
    }
    Ok(())
}
