//! The pixels a job's checkpoints lost to failed field solves, as the state file holds them.
//!
//! A checkpoint holds the sum of the samples only. Which of its pixels are missing light is kept
//! in the state file, filed under the sample count of the checkpoint it belongs to: the state
//! file is written before the checkpoint it describes, so whichever of the two checkpoints a
//! crash leaves on disk, its own entry is there.
//!
//! In the file the pixels are runs, `[first, length]`, in ascending order.

use serde_json::{Value, json};
use std::collections::BTreeSet;

/// What the sum of the first `done` samples per pixel lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CheckpointLoss {
    pub(super) done: u32,
    /// The row-major indices of the pixels that are missing light.
    pub(super) pixels: BTreeSet<u32>,
}

/// The runs of consecutive indices in `pixels`, as `(first, length)`.
fn runs(pixels: &BTreeSet<u32>) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for &pixel in pixels {
        match runs.last_mut() {
            Some((first, length)) if first.checked_add(*length) == Some(pixel) => *length += 1,
            _ => runs.push((pixel, 1)),
        }
    }
    runs
}

pub(super) fn losses_to_value(losses: &[CheckpointLoss]) -> Value {
    losses
        .iter()
        .map(|loss| json!({ "done": loss.done, "pixels": runs(&loss.pixels) }))
        .collect()
}

/// Reads [`losses_to_value`]'s form for a picture of `picture` pixels; `None` for anything else,
/// among it a run that leaves the picture.
pub(super) fn losses_from_value(value: &Value, picture: u64) -> Option<Vec<CheckpointLoss>> {
    let number = |value: &Value| u32::try_from(value.as_u64()?).ok();
    value
        .as_array()?
        .iter()
        .map(|entry| {
            let done = number(entry.get("done")?)?;
            let mut pixels = BTreeSet::new();
            for run in entry.get("pixels")?.as_array()? {
                let [first, length] = run.as_array()?.as_slice() else {
                    return None;
                };
                let (first, length) = (number(first)?, number(length)?);
                let end = first.checked_add(length)?;
                if u64::from(end) > picture {
                    return None;
                }
                pixels.extend(first..end);
            }
            Some(CheckpointLoss { done, pixels })
        })
        .collect()
}
