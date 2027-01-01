//! The words of a render job's `state` and `kind` columns. The enums live in
//! `crate::model::render_job`, with the job types that carry them; this module is where the
//! storage code names them.

pub use crate::model::render_job::{RenderJobKind, RenderJobState};
