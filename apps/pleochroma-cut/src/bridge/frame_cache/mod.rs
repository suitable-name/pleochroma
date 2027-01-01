//! Four small per-frame caches that invalidate only when the active design's geometry actually
//! changes.
//!
//! Three key on the same `Pod`-bytes plane-hash identity (`render_thread::hash_planes`): which
//! planes are the girdle band ([`girdle_finish`]), the local guide-buffer prepass for denoising a
//! remote-sourced image ([`guide_pass`]), and the design's girdle width in model units, for the
//! scale of the body color ([`stone_width`]).
//!
//! The fourth ([`interior_extent`]) holds the interior extent of the stone that the GPU checks
//! for the play-of-color decline read, and compares the planes themselves, not a hash of them.

pub mod girdle_finish;
pub mod guide_pass;
pub mod interior_extent;
pub mod stone_width;
