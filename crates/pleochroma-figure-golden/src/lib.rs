//! The figure golden: the optical figures of six stones, recorded once and compared within
//! tolerances on every platform.
//!
//! It is a tolerance golden and no bit golden: the leaves of the light paths are not promised
//! equal across platforms, so a figure is held within a bound of its kind (see
//! [`schema::Kind`]) and the number of cells on the stone exactly.
//!
//! Three drivers share this crate: the native test
//! (`crates/pleochroma/tests/figure_golden.rs`), the browser build
//! (`crates/pleochroma-web-core/examples/figure_golden_web.rs`) and the Android test
//! (`crates/pleochroma-mobile-core/tests/figure_golden.rs`). The record is embedded in the
//! binary ([`driver::RECORDED`]), so no driver needs a filesystem or a design library.

pub mod compare;
pub mod driver;
pub mod evidence;
pub mod measure;
pub mod pavilion;
pub mod schema;
pub mod stones;
