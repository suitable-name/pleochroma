//! Stored view-mode identifiers. Startup opens the picture in Solid whatever is stored.
/// The solid preview's saved view-mode selector.
///
/// `0` Solid (the software-rasterized inspection view), `1` Path-Traced, `2` Solid +
/// Path-Traced, `3` Diagram (the faceting diagram), `4` Ray-Traced, `5` Solid +
/// Ray-Traced. Combined modes composite the solid's edges over the selected tracer.
/// A plain `u8` because a Slint `int` property round-trips it directly. The default is `0`.
/// The program opens Solid at the start whatever is stored.
pub const DEFAULT_SOLID_VIEW_MODE: u8 = 0;
