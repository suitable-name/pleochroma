//! Doc facts of `pleochroma`: the facts the crate's texts state, compared with the code.
//!
//! Every row names a text (`README.md`, `docs/gpu.md`, the header comments of `data/*.toml`),
//! finds a pattern in it, reads the value or the name from the text and compares it with the
//! code: a constant, a feature of the manifest, a function, a count. A row whose pattern finds
//! nothing fails, so rewording a sentence cannot leave a row passing on nothing. Later leaves
//! add their rows to the module of their topic.
//!
//! - `readme`: `README.md` against the manifest, the built-in material table and the sources.
//! - `gpu_doc`: `docs/gpu.md` against the manifest, the harness and the sources.
//! - `manifest_comments`: the comments of `Cargo.toml` against the manifests of the workspace.
//! - `physics_doc`: `docs/physics.md` against the constants of the tracer.
//! - `data_headers`: the header comments of the `data/*.toml` files against the loaders.

mod audit_comments;
mod data_headers;
mod data_text;
mod gpu_doc;
mod manifest_comments;
mod material_data_comments;
mod physics_doc;
mod profile_alloc;
mod readme;
mod stone_width;
mod support;
