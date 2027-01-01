//! The Rough Planner's screen logic, shared by the desktop window and the browser screen: no threads, no clock, no files.
//!
//! - [`axis`]: the Crystal Axis screen logic: the rule editor's form, the stone rows and cut-plan lines, the stone menu's choices and note texts, and the non-undoable axis state.
//! - [`base`]: the rough base form: the size fields, switching the base kind and the empty model.
//! - [`carat`]: the carat texts, the Fit to Weight factor and its failure line.
//! - [`cut_faces`]: the edge and corner tables, the default cuts and the face direction maths.
//! - [`cuts`]: the cut rows as plain text, the field edits and the cut and base replacement rules.
//! - [`exclusions`]: the excluded designs' list order and the announcements of a change.
//! - [`hand_off`]: "Open in Editor": picking a planned stone, the preform and orientation hand-off, and its edits and toast.
//! - [`history`]: the model history: undo, redo, settings edits and stone choices.
//! - [`inputs`]: the plan form, its parsers, the material list and the input messages.
//! - [`library_link`]: the library banner labels and the manual's help fallback text.
//! - [`problem`]: a typed text that cannot be used, named by its field.
//! - [`progress`]: the progress bar bands and the plan's progress line, driven by the core's events.
//! - [`replace_question`]: the text of "Replace Saved Plan?".
//! - [`results`]: the result cards' texts, legend names, group palette and preview pixel decoding.
//! - [`metrics`]: the per-design metric list of a result card: weight, size, ratios, volume, orientation, fill and optics.
//! - [`saved_texts`]: the saved-plan banner, gravity note, save rows and a loaded plan's designs.
//! - [`scan_reports`]: the reports of the scans read, the refused file and which of them is shown.
//! - [`steps`]: the four step cards and the header line as plain values and texts.
//! - [`texts`]: the run summary notes, the model readout and the weight check texts.
//! - [`typed`]: telling a typed field from one the window wrote.
//! - [`typed_fields`]: applying the typed axis and rule fields, and the drafts of the stones'
//!   Reasons.
//! - [`view`]: the planner's 3D view core: the scenes, picking, composition, the frame renderer, the camera and click rules, the design meshes and the axis line geometry.

pub mod axis;
pub mod base;
pub mod carat;
pub mod cut_faces;
pub mod cuts;
pub mod exclusions;
pub mod hand_off;
pub mod history;
pub mod inputs;
pub mod library_link;
pub mod metrics;
pub mod problem;
pub mod progress;
pub mod replace_question;
pub mod results;
pub mod saved_texts;
pub mod scan_reports;
pub mod steps;
pub mod texts;
pub mod typed;
pub mod typed_fields;
pub mod view;

#[cfg(test)]
mod tests;
