//! The Color Pattern editor's shared rules, window-free pictures and window texts.
//!
//! Every front end (the desktop app and the browser) edits color patterns with the same
//! rules and draws the same pictures; each front end keeps its own window glue (its models,
//! its background workers, its stores and its translation of gestures into these calls).
//!
//! # File index
//!
//! | area | files |
//! |---|---|
//! | rules | [`model`], [`edit`], [`form`], [`layer_actions`], [`order`], [`undo`], [`presets`], [`own`], [`typical`], [`variants`], [`zone_rows`], [`session`] |
//! | records | [`records`], [`stone`] |
//! | section | [`section`], [`gallery`] |
//! | pictures | [`colors`], [`cross_section`], [`thumbs`], [`lch`], [`raster`], [`pictures`] |
//! | picker | [`picker_draft`] |
//! | interface | [`simple`] |
//! | text | [`text`] |
//!
//! * [`model`]: how a zone is named and worded, the parameter and size rows of the selected
//!   zone, the axis choices and the numbers behind the sliders.
//! * [`edit`]: the edits of a pattern as pure functions.
//! * [`form`]: the color forms of a zone by the material's rank and the color tiles.
//! * [`order`]: the layer list's order and the zones hidden for the session.
//! * [`layer_actions`]: from a layer's number to its row and to the action on it.
//! * [`undo`]: the editor's undo and redo stack, on a caller-supplied clock.
//! * [`presets`]: the built-in presets and the preset list's pure rules.
//! * [`own`]: the stone's own color per direction, which typical patterns are built on.
//! * [`typical`]: solving the `[L*, C*, h]` colors of a typical pattern into band rows.
//! * [`variants`]: the color variants a zone color can take.
//! * [`zone_rows`]: the zone shapes a pattern can add and their scalar parameters.
//! * [`session`]: one editing session: the window state and what each window action does to it.
//! * [`records`]: the record math of saving a material's pattern and installing stored zones.
//! * [`stone`]: the stone target: the pattern a stone opens with, the typical-pattern menu
//!   state and the Stone tab's sentences.
//! * [`section`]: the Color Pattern section of the material editor: the state that picks what
//!   the section shows.
//! * [`colors`]: the swatches and the band-row solve cache.
//! * [`cross_section`]: the slice and rod pictures, the stone outline from facet planes and
//!   the handles over them.
//! * [`thumbs`]: the gallery's thumbnails.
//! * [`lch`]: the picker's plane, the hue strip, the gamut test and the color difference.
//! * [`raster`]: the RGBA picture type the pictures are drawn into.
//! * [`pictures`]: the bounded caches of the color planes and the tile thumbnails.
//! * [`gallery`]: the tile lists of the "Start From..." gallery.
//! * [`picker_draft`]: the picker's typed fields and whether their color may be used.
//! * [`text`]: the window's sentences shared by both front ends.
//! * [`simple`]: which shape values the Simple interface can make and which it hides.

pub mod colors;
pub mod cross_section;
pub mod edit;
pub mod form;
pub mod gallery;
pub mod layer_actions;
pub mod lch;
pub mod model;
pub mod order;
pub mod own;
pub mod picker_draft;
pub mod pictures;
pub mod presets;
pub mod raster;
pub mod records;
pub mod section;
pub mod session;
pub mod simple;
pub mod stage_messages;
pub mod stone;
mod stone_edit;
pub mod text;
pub mod thumbs;
pub mod typical;
pub mod undo;
pub mod variants;
pub mod zone_rows;

pub use own::own_color;
pub use typical::solve_pattern_colors;
pub use variants::zone_variants;
