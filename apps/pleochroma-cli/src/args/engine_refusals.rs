//! The refusals of flags that only the Path-Traced renderer takes.
//!
//! The parser finds them for `--engine ray`, the job check for a job file that is Ray-Traced
//! itself; both say these sentences.

/// Said for `--adaptive` with a Ray-Traced job.
#[cfg(feature = "adaptive-sampling")]
pub const ADAPTIVE: &str = "--adaptive is for the Path-Traced renderer: the taps of the \
                            Ray-Traced one are a fixed set, with no noise to converge";

/// Said for `--path-cache` with a Ray-Traced job.
pub const PATH_CACHE: &str = "--path-cache is for the Path-Traced renderer: the Ray-Traced one \
                              has no light paths to cache";

/// Said for `--optics-tables` with a Ray-Traced job.
pub const OPTICS_TABLES: &str = "--optics-tables is for the Path-Traced renderer: the \
                                 Ray-Traced one does not use the tables";
