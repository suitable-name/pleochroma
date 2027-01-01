//! The check of what a capture observed against what it asked for.
//!
//! A frame renderer may fall back from the pipeline a capture requested (the sorted wavefront
//! is chosen from the environment, a staged request may run as one dispatch). A capture whose
//! recorded `pipeline` names a path the GPU did not run is mislabelled, so the capture compares
//! the dispatches the renderer reports with the request and refuses to publish on a difference.

/// One dispatch the renderer reported, as words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedChunk {
    /// The path the chunk ran: `megakernel`, `staged`, `sorted` or `legacy_wavefront`.
    pub path: String,
    /// The estimator word of the chunk (`branching` or `collect`).
    pub estimator: String,
    /// The material class the chunk's pipeline was specialised for.
    pub class: u32,
}

/// Fails unless the device a renderer runs on is the capture's own device.
///
/// `rendering` and `capture` are the device identities (`wgpu::Device`), `label` the adapter
/// text a manifest would carry. Two devices of one adapter carry the same label, so only the
/// identity tells them apart.
///
/// # Errors
///
/// A message naming the adapter when the two identities differ.
pub fn refuse_foreign_device<D: PartialEq>(
    rendering: &D,
    capture: &D,
    label: &str,
) -> Result<(), String> {
    if rendering == capture {
        Ok(())
    } else {
        Err(format!(
            "the renderer runs on another device than the capture's context, although both \
             may read `{label}`"
        ))
    }
}

/// The path a `pipeline` capture expects its chunks to run, derived from the scene's class.
///
/// The `staged` pipeline does not run a class that uses the optics tables or the tray variant
/// (`staged_runs_class` false), the renderer runs those as the megakernel, so that is what the
/// capture expects for them.
///
/// # Errors
///
/// A message when `pipeline` is not one whose dispatches the renderer reports.
pub fn expected_chunk_path(
    pipeline: &str,
    staged_runs_class: bool,
) -> Result<&'static str, String> {
    match pipeline {
        "staged" if staged_runs_class => Ok("staged"),
        "megakernel" | "staged" => Ok("megakernel"),
        other => Err(format!(
            "the pipeline `{other}` reports no dispatch to check"
        )),
    }
}

/// Fails unless every observed chunk ran the path of `pipeline` with the estimator asked for, and
/// at least one chunk ran.
///
/// # Errors
///
/// A message naming the first chunk that differs, or that nothing was observed, or that
/// `pipeline` is not one whose dispatches the renderer reports.
pub fn refuse_unexpected_dispatch(
    pipeline: &str,
    staged_runs_class: bool,
    estimator: &str,
    class: u32,
    chunks: &[ObservedChunk],
) -> Result<(), String> {
    let expected = expected_chunk_path(pipeline, staged_runs_class)?;
    if chunks.is_empty() {
        return Err("no dispatch was observed".to_owned());
    }
    for (index, chunk) in chunks.iter().enumerate() {
        if chunk.path != expected {
            return Err(format!(
                "chunk {index} ran the `{}` path, the capture asked for `{expected}`",
                chunk.path
            ));
        }
        if chunk.estimator != estimator {
            return Err(format!(
                "chunk {index} ran the `{}` estimator, the scene asks for `{estimator}`",
                chunk.estimator
            ));
        }
        if chunk.class != class {
            return Err(format!(
                "chunk {index} ran material class {}, the scene classifies as {class}",
                chunk.class
            ));
        }
    }
    Ok(())
}

/// What an event-wavefront pass did, or what the scene expects it to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPass {
    /// Completed pixel and sample tuples.
    pub tuples: u64,
    /// The estimator word, absent when the pass recorded none.
    pub estimator: Option<String>,
    /// The material class the kernels were specialised for.
    pub class: u32,
    /// One bit per executed kernel (`EwKernel` discriminant).
    pub kernel_mask: u32,
}

/// Fails unless an event-wavefront pass did what `expected` says.
///
/// Every tuple completed, the estimator the scene asks for, the material class the scene
/// classifies as, and exactly the kernel set that class and scene need. The event pipeline has
/// no chunk list; its execution record carries these four facts, which is what a capture
/// through it can audit.
///
/// # Errors
///
/// A message naming the first difference: an empty pass, another tuple count, an unrecorded or
/// other estimator, another class, or another kernel set.
pub fn refuse_unexpected_event_pass(
    expected: &EventPass,
    observed: &EventPass,
) -> Result<(), String> {
    if observed.tuples == 0 {
        return Err("the event pass completed no tuples".to_owned());
    }
    if observed.tuples != expected.tuples {
        return Err(format!(
            "the event pass completed {} tuples, the scene has {}",
            observed.tuples, expected.tuples
        ));
    }
    match (&observed.estimator, &expected.estimator) {
        (Some(word), Some(asked)) if word == asked => {}
        (Some(word), asked) => {
            return Err(format!(
                "the event pass ran the `{word}` estimator, the scene asks for `{}`",
                asked.as_deref().unwrap_or("?")
            ));
        }
        (None, _) => return Err("the event pass recorded no estimator".to_owned()),
    }
    if observed.class != expected.class {
        return Err(format!(
            "the event pass ran material class {}, the scene classifies as {}",
            observed.class, expected.class
        ));
    }
    if observed.kernel_mask != expected.kernel_mask {
        return Err(format!(
            "the event pass ran the kernel set {:#x}, the scene needs {:#x}",
            observed.kernel_mask, expected.kernel_mask
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
