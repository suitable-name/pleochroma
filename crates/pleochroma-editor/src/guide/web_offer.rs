//! Which lessons the browser build offers, and how it words them.
//!
//! The catalogue ([`super::GuideCatalog`]) holds every built-in lesson once, worded for the
//! desktop. The browser build differs in two ways, and both are data here, so neither changes the
//! catalogue or the desktop's lessons:
//!
//! - **The offer.** [`WEB_LESSONS`] classifies every lesson of the learning path
//!   ([`super::CURRICULUM`]) once that belongs to the web version: `A` runs as written with only
//!   the shared control wording and the platform rules applied, `D` runs once reworded, `B`
//!   waits for the web library (a [`WebLibrary`]). Every lesson of the path has a row. None
//!   teaches a remote connection, which the browser build does not have.
//!   [`GuideCatalog::is_offered_on_web`] also checks the design behind generated lessons.
//! - **The wording.** `overlay` holds, per lesson and step, the web's replacement lines, omitted
//!   steps, replaced goals, highlight overrides and lock-group fixes. [`Guide::for_platform`] with
//!   [`Platform::Web`] applies it; with [`Platform::Desktop`] it returns the guide unchanged.
//!   Each section of the path has its own data file: `data_tiers`, `data_solving`,
//!   `data_viewing`, `data_structure`, `data_app`, `data_features` and `data_improving`, and
//!   `data_desktop_ui` holds the controls that only differ in wording. `data_materials` holds
//!   the web wording of the Materials lessons on the browser's Stone tab, `data_variants` the
//!   zone colors lesson's wording for that tab and the Color Pattern dialog, and `data_planner`
//!   the web wording of the Rough Planner lessons, and `data_render_jobs` the two render jobs
//!   lessons on the browser's own queue.
//!
//! The pin that keeps the overlay honest is [`web_text_problems`]: no line a web learner reads may
//! name a place only the desktop has ([`DESKTOP_ONLY_PHRASES`]) or a part of the desktop's Stone
//! tab the browser's Stone tab does not draw yet ([`STONE_TAB_DESKTOP_PARTS`]).

mod data_app;
mod data_desktop_ui;
mod data_features;
mod data_improving;
mod data_materials;
mod data_planner;
mod data_render_jobs;
mod data_solving;
mod data_structure;
mod data_tiers;
mod data_variants;
mod data_viewing;
mod overlay;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_materials;
#[cfg(test)]
mod wording_tests;

pub use overlay::{
    GoalFix, GuideOverlay, StepOverlay, TextEdit, WEB_ONLY_TARGETS, WEB_TEXT_ONLY_TARGETS,
    web_adapt, web_view,
};

use super::{Guide, GuideCatalog, Platform, StepField, is_build_guide_id, is_valid_guide_id};
use std::ops::Range;

/// Whether the browser's library database has opened.
///
/// A lesson waits for it (`WebLesson::needs_library`) when it cannot be finished without it: the
/// Library screen, the Rough Planner, an imported design, a design's own lighting,
/// variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebLibrary {
    /// The library database has not opened.
    Unavailable,
    /// The library database is open.
    Available,
}

/// How a lesson stands against the browser build: `A` runs as written with the shared control
/// wording only, `B` waits for the library, and `D` runs with its lesson overlay applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WebClass {
    /// Runs as written (the platform rules still apply: the Stone tab's place words).
    A,
    /// Waits for the web library.
    B,
    /// Runs on the web's existing controls once the overlay rewords it; one with `needs_library`
    /// also waits for the library.
    D,
}

/// One row of the offer table: a lesson of the learning path and where it stands on the web.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebLesson {
    /// The lesson id, as in [`super::CURRICULUM`].
    pub id: &'static str,
    /// The class of the lesson on the web.
    pub class: WebClass,
    /// The lesson cannot be finished without the browser's library database; see [`WebLibrary`].
    pub needs_library: bool,
}

const fn run(id: &'static str) -> WebLesson {
    WebLesson {
        id,
        class: WebClass::A,
        needs_library: false,
    }
}

const fn library_lesson(id: &'static str) -> WebLesson {
    WebLesson {
        id,
        class: WebClass::B,
        needs_library: true,
    }
}

const fn reworded(id: &'static str) -> WebLesson {
    WebLesson {
        id,
        class: WebClass::D,
        needs_library: false,
    }
}

const fn reworded_with_library(id: &'static str) -> WebLesson {
    WebLesson {
        id,
        class: WebClass::D,
        needs_library: true,
    }
}

/// Every lesson of the learning path, once, in browser order, with its place on the web.
///
/// `each_class_holds_the_counted_number_of_lessons` in tests.rs pins how many rows each class
/// has, and `the_library_waits_for_exactly_the_lessons_that_use_it` which rows wait for the
/// library.
pub const WEB_LESSONS: &[WebLesson] = &[
    reworded("welcome-tour"),
    reworded("new-design-walkthrough"),
    reworded("app-help-viewer"),
    reworded("app-glossary"),
    run("tiers-add-a-tier"),
    run("tiers-edit-a-tier"),
    reworded("tiers-quick-add"),
    run("tiers-inline-angle"),
    run("tiers-index-shorthands"),
    reworded("tiers-facet-chips"),
    reworded("tiers-tier-notes"),
    reworded("tiers-duplicate"),
    run("tiers-move"),
    reworded("tiers-delete"),
    reworded("tiers-multi-select"),
    run("tiers-step-series"),
    reworded("tiers-linked-series"),
    run("tiers-mirror-to-other-block"),
    run("tiers-meets-named-facets"),
    reworded("tiers-meets-pick-corner"),
    run("tiers-meets-mm-targets"),
    run("tiers-pin-to-mast"),
    reworded_with_library("tiers-adopt-imported-meets"),
    reworded("tiers-relations"),
    reworded("tiers-arithmetic"),
    reworded("tiers-cheater-offset"),
    reworded("tiers-concave-cylinder-cone"),
    reworded("tiers-concave-sphere-disc"),
    reworded("solving-solve"),
    run("solving-auto-solve"),
    reworded("solving-status"),
    reworded("solving-verdict"),
    reworded("solving-verdict-fixes"),
    reworded("solving-preform"),
    reworded("solving-yield-carat"),
    reworded("optimizing-deep-solve"),
    reworded("optimizing-optimize"),
    reworded("optimizing-retarget-shift"),
    reworded("optimizing-retarget-optimize"),
    run("optimizing-sweep"),
    reworded("optimizing-sweep-two-tiers"),
    reworded("solving-trials"),
    reworded("optimizing-tune-by-hand"),
    reworded("optimizing-explore-paths"),
    reworded("solving-history"),
    reworded_with_library("solving-variants"),
    reworded("solving-snapshot-compare"),
    reworded("solving-raw-text"),
    reworded("viewing-custom-material"),
    reworded("viewing-material-coefficients"),
    reworded("viewing-stone-effects"),
    reworded("materials-color-variants"),
    reworded("viewing-color-pattern"),
    reworded("materials-zone-colors-from-variants"),
    reworded("viewing-ametrine"),
    reworded("materials-orient-sapphire"),
    reworded("materials-tourmaline-axis-in-table"),
    reworded("materials-best-blue-tanzanite"),
    reworded("materials-set-crystal-axis"),
    reworded("materials-polish-quality"),
    reworded("materials-scratch-direction"),
    reworded("materials-silk-sapphire"),
    reworded("materials-opal-play-of-color"),
    reworded("materials-labradorite-schiller"),
    reworded("materials-axis-curves"),
    reworded("viewing-solid-picking"),
    reworded("viewing-diagram"),
    reworded("viewing-cut-slider"),
    reworded("viewing-drag-handles"),
    reworded("viewing-slice"),
    reworded("viewing-live-render"),
    reworded_with_library("viewing-design-lighting"),
    reworded("viewing-optical-diagnostics"),
    reworded("output-render-jobs"),
    reworded("output-render-jobs-queue"),
    reworded("output-save"),
    reworded("output-open"),
    reworded("output-cutting-mode"),
    reworded("output-export-asc"),
    reworded("output-export-gcs"),
    reworded("output-cutting-sheet"),
    reworded("output-diagram-png"),
    library_lesson("library-import"),
    library_lesson("library-search"),
    library_lesson("library-filters"),
    library_lesson("library-load-design"),
    reworded_with_library("library-rough-planner"),
    reworded_with_library("library-planner-model-rough"),
    reworded_with_library("library-planner-results"),
    reworded_with_library("library-planner-saved-plans"),
    reworded_with_library("library-planner-open-in-editor"),
    reworded_with_library("planning-override-orientation"),
    reworded("prefs-interface-mode"),
    reworded("prefs-interface-scale"),
    reworded("prefs-high-contrast"),
    reworded("prefs-larger-handles"),
    reworded("app-command-palette"),
    reworded("app-keyboard-shortcuts"),
];

/// The row of lesson `id`, or `None` for an id the learning path does not list (a generated
/// lesson, for one).
#[must_use]
pub fn web_lesson(id: &str) -> Option<&'static WebLesson> {
    WEB_LESSONS.iter().find(|lesson| lesson.id == id)
}

/// Whether `id` is offered by the browser build with `library`.
///
/// For built-ins this is definitive: a lesson that waits for the library is offered only once
/// [`WebLibrary::Available`], and every other lesson is offered. Unknown ids are refused.
///
/// For a generated lesson this checks only that the build key is valid and the library is
/// available. Use [`GuideCatalog::is_offered_on_web`] to decide whether the browser can offer a
/// particular lesson.
#[must_use]
pub fn is_offered_on_web(id: &str, library: WebLibrary) -> bool {
    if is_build_guide_id(id) {
        return is_valid_guide_id(id) && library == WebLibrary::Available;
    }
    web_lesson(id).is_some_and(|lesson| !lesson.needs_library || library == WebLibrary::Available)
}

impl GuideCatalog {
    /// Whether this catalogue holds a lesson the browser can offer with `library`.
    ///
    /// Generated lessons need the library. Replacing a generated lesson updates this decision.
    #[must_use]
    pub fn is_offered_on_web(&self, id: &str, library: WebLibrary) -> bool {
        self.get(id)
            .is_some_and(|guide| is_offered_on_web(&guide.id, library))
    }

    /// The lessons the browser build offers with `library`, each with the web overlay applied,
    /// in catalogue order. Uses the same requirements as [`Self::is_offered_on_web`].
    #[must_use]
    pub fn web_guides(&self, library: WebLibrary) -> Vec<Guide> {
        self.all()
            .iter()
            .filter(|guide| is_offered_on_web(&guide.id, library))
            .map(|guide| guide.for_platform(Platform::Web))
            .collect()
    }

    /// The lesson `id` as the browser build shows it, or `None` when the catalogue has no such
    /// lesson or the browser does not offer it with `library`.
    #[must_use]
    pub fn web_guide(&self, id: &str, library: WebLibrary) -> Option<Guide> {
        self.get(id)
            .filter(|guide| is_offered_on_web(&guide.id, library))
            .map(|guide| guide.for_platform(Platform::Web))
    }
}

/// The labels of parked browser controls that a web lesson may name.
///
/// They are the browser's counterpart of the desktop controls that are lesson marks: the
/// command bar's "Baseline" menu and "Complete Orbit", the Edit menu's "Angle Sweep..." and
/// "Edit as Text...", and the Simple-hidden settings of the Optimize, Inspector, tier table,
/// Design Settings, Retarget, Render Settings and Gem Material Editor panels, including "Vary
/// Anchored Tiers". (The Tier tab's Surface Finish section is parked too, but its label,
/// "Surface Finish", also names the view pill above the picture, which Simple keeps; so it is
/// not listed here, and the steps that name the Tier tab's list allow the Advanced group
/// themselves.) Every step of an offered web lesson that marks one of these names (`[[X]]`
/// with `X` equal to a label or the label continuing `X` with a parenthetical) must allow
/// `Group::Advanced`, so `GuideModel.shows-advanced()` shows the control while the step is
/// open.
pub const WEB_ADVANCED_ONLY: &[&str] = &[
    "Export .gcs",
    "Baseline",
    "Complete Orbit",
    "Angle Sweep...",
    "Edit as Text...",
    "Tilt Chart",
    "Evaluation Budget / Seed",
    "Polish",
    "Only Selected Tiers",
    "Vary Anchored Tiers",
    "Deep Solve",
    "Rotate <",
    "Rotate >",
    "Cheater Offset (deg)",
    "Strategy",
    "Orbit",
    "File says this tier",
    "Girdle Y-Offset (mm; positive moves the girdle plane toward the crown)",
    "Eff. RI",
    "SG (carat estimate only)",
    "Specific Gravity Used",
    "Filter tiers by name, index, block or strategy...",
    "Adopt All",
    "Steps / Mirror",
    "Adopt Sel.",
    "Adopt",
    "Pin",
    "Detach",
    "Reattach",
    "RI Override",
    "Symmetry order",
    "Mirror",
    "Apply Symmetry",
    "Extra Header Lines",
    "Footnotes",
    "Index offset (teeth)",
    "Printed Proportions",
    "Mode",
    "Crown Follows the Pavilion",
    "Scale Crown by Ratio",
    "Head Shadow",
    "Surface Glare",
    "Anti-Aliasing",
    "Fire",
    "Bounces",
    "GPU Rendering",
    "Test GPU",
    "Forget GPU Test Result",
    "Coefficients",
    "Per-Axis Curves",
    "Curves",
];

/// Every parked control's label and the browser UI file that draws it.
///
/// Each file is a path below `apps/pleochroma-web/`. The
/// `every_parked_control_is_behind_shows_advanced` test in `pleochroma-web-core`'s
/// `tests/parked_guards` checks that every file draws its label and that the element drawing
/// it is behind `GuideModel.shows-advanced()`.
pub const PARKED_FILES: &[(&str, &str)] = &[
    ("Export .gcs", "ui/app.slint"),
    ("Baseline", "ui/editor/tier_table_commands.slint"),
    ("Complete Orbit", "ui/editor/tier_table_commands.slint"),
    ("Complete Orbit", "ui/editor/tier_table_row.slint"),
    ("Angle Sweep...", "ui/app.slint"),
    ("Edit as Text...", "ui/app.slint"),
    ("Tilt Chart", "ui/views/render.slint"),
    ("Tilt Chart", "ui/components/solid_toolbar.slint"),
    ("Evaluation Budget / Seed", "ui/editor/optimize_tab.slint"),
    ("Polish", "ui/editor/optimize_tab.slint"),
    ("Only Selected Tiers", "ui/editor/optimize_tab.slint"),
    ("Vary Anchored Tiers", "ui/editor/optimize_tab.slint"),
    ("Deep Solve", "ui/editor/optimize_tab.slint"),
    ("Rotate <", "ui/editor/inspector_tier.slint"),
    ("Rotate >", "ui/editor/inspector_tier.slint"),
    ("Cheater Offset (deg)", "ui/editor/inspector_tier.slint"),
    ("Strategy", "ui/editor/inspector_tier.slint"),
    ("Orbit", "ui/editor/inspector_tier.slint"),
    ("File says this tier", "ui/editor/inspector_tier.slint"),
    ("Orbit", "ui/editor/inspector_concave.slint"),
    (
        "Girdle Y-Offset (mm; positive moves the girdle plane toward the crown)",
        "ui/editor/inspector_preform.slint",
    ),
    ("Eff. RI", "ui/editor/inspector_preform.slint"),
    (
        "SG (carat estimate only)",
        "ui/editor/inspector_preform.slint",
    ),
    ("Specific Gravity Used", "ui/editor/inspector_preform.slint"),
    (
        "Filter tiers by name, index, block or strategy...",
        "ui/editor/tier_table_toolbar.slint",
    ),
    ("Adopt All", "ui/editor/tier_table_toolbar.slint"),
    ("Steps / Mirror", "ui/editor/tier_table_toolbar.slint"),
    ("Adopt Sel.", "ui/editor/tier_table_toolbar.slint"),
    ("Adopt", "ui/editor/tier_table_row.slint"),
    ("Pin", "ui/editor/tier_table_row.slint"),
    ("Detach", "ui/editor/tier_table_row.slint"),
    ("Reattach", "ui/editor/tier_table_row.slint"),
    ("RI Override", "ui/editor/stone_tab.slint"),
    ("Symmetry order", "ui/editor/design_settings.slint"),
    ("Mirror", "ui/editor/design_settings.slint"),
    ("Apply Symmetry", "ui/editor/design_settings.slint"),
    ("Extra Header Lines", "ui/editor/design_settings.slint"),
    ("Footnotes", "ui/editor/design_settings.slint"),
    ("Index offset (teeth)", "ui/editor/design_settings.slint"),
    ("Printed Proportions", "ui/editor/printed_proportions.slint"),
    ("Mode", "ui/editor/retarget_dialog.slint"),
    (
        "Crown Follows the Pavilion",
        "ui/editor/retarget_dialog.slint",
    ),
    ("Scale Crown by Ratio", "ui/editor/retarget_dialog.slint"),
    ("Head Shadow", "ui/components/render_settings_panel.slint"),
    ("Surface Glare", "ui/components/render_settings_panel.slint"),
    ("Anti-Aliasing", "ui/components/render_settings_panel.slint"),
    ("Fire", "ui/components/render_settings_panel.slint"),
    ("Bounces", "ui/components/render_settings_panel.slint"),
    ("GPU Rendering", "ui/components/render_settings_panel.slint"),
    ("Test GPU", "ui/components/render_settings_panel.slint"),
    (
        "Forget GPU Test Result",
        "ui/components/render_settings_panel.slint",
    ),
    (
        "Coefficients",
        "ui/editor/material_editor/rindex_curve.slint",
    ),
    (
        "Per-Axis Curves",
        "ui/editor/material_editor/per_axis_curves.slint",
    ),
    ("Curves", "ui/editor/material_editor/per_axis_curves.slint"),
];

/// Parts of the desktop's Stone tab that the browser's Stone tab does not draw yet.
///
/// A web line that names the Stone tab and one of these parts is a problem; the plan that ports
/// a part deletes it from this list.
pub const STONE_TAB_DESKTOP_PARTS: &[&str] = &[
    "Abraded Edges",
    "Edge Wear",
    "RI Chart",
    "Queue Material Check Set",
    "Nearest Variant",
    "Variant Changed",
];

/// Phrases that name a place only the desktop has. No line of a lesson the web offers may contain
/// one; [`web_text_problems`] checks it. A `Ctrl+` phrase names one shortcut, so `Ctrl+E` does
/// not match `Ctrl+Enter`.
pub const DESKTOP_ONLY_PHRASES: &[&str] = &[
    "side panel",
    "Tiers tab",
    "Design place",
    "Parameters dock",
    "Ctrl+Alt",
    "Live Render",
    "Edit tab",
    "Ctrl+Shift+P",
    "User Manual",
    "Load Selected",
    "Save dialog",
    "Save As",
    "Cancel Solve",
    "activity chip",
    "Chapter ",
    "Open Recent",
    ".bak",
    "Recover Unsaved",
    "Ctrl+N",
    "Ctrl+E",
    "Ctrl+F",
    "File in the command bar",
    "command bar's",
    "Preview As",
    "Lighting & Environment",
    "Stone Properties",
    "Stone Width",
    "Export Edited .asc",
    "Export Cutting Sheet",
    "Export Diagram",
    "Export as Gem",
    "detail line",
    "Does not solve",
    "Failed pill",
    "Add This Tier",
    "toast",
    "Tier Table Menu",
    "Show menu",
    "mode segment",
    "view pills",
    "chevron",
    "window title",
    "tier list",
    "Crown Handling",
    "inline comparison",
    "Tilt Average Range",
    "Adaptive Sampling",
    "Path Cache",
    "Check for New Versions",
    "RADV",
    "Reset Tutorial Progress",
    "Show the Welcome Tour Again",
    "after a restart",
    "SLINT_SCALE_FACTOR",
];

/// What is wrong with the words of `guide` as the web shows them.
///
/// One sentence for every line that names a [`DESKTOP_ONLY_PHRASES`] entry (a `Ctrl+` entry only
/// as a whole shortcut), one for every Stone tab line that names a part of
/// [`STONE_TAB_DESKTOP_PARTS`], and, unless `allow_library`, for every line that mentions the
/// library (a lesson that does not wait for the library cannot send the learner there). Literal
/// names are data, and a phrase cannot straddle them. Control names are part of the wording.
///
/// `guide` is the guide as the web shows it, so pass [`web_view`]'s result. Empty means clean.
#[must_use]
pub fn web_text_problems(guide: &Guide, allow_library: bool) -> Vec<String> {
    let mut problems = Vec::new();
    check_line(
        &guide.id,
        &guide.title,
        "the title",
        guide.title_literal_ranges(),
        allow_library,
        &mut problems,
    );
    check_line(
        &guide.id,
        &guide.summary,
        "the summary",
        guide.summary_literal_ranges(),
        allow_library,
        &mut problems,
    );
    for step in &guide.steps {
        for field in std::iter::once(StepField::Title).chain(step.fields()) {
            let what = match field {
                StepField::Title => "a step title",
                StepField::Intro => "an intro",
                StepField::Action(_) => "an action",
                StepField::Check => "a look-for line",
                StepField::Why => "an explanation",
                StepField::Waiting => "a waiting-for line",
            };
            check_line(
                &guide.id,
                step.text(field),
                what,
                step.literal_ranges(field),
                allow_library,
                &mut problems,
            );
        }
    }
    problems
}

fn check_line(
    id: &str,
    text: &str,
    what: &str,
    literals: impl Iterator<Item = Range<usize>>,
    allow_library: bool,
    problems: &mut Vec<String>,
) {
    // All ranges index the displayed text. Keep controls contiguous with prose,
    // but search the two sides of an inserted name independently.
    let mut parts = Vec::new();
    let mut start = 0;
    for data in literals {
        parts.push(&text[start..data.start]);
        start = data.end;
    }
    parts.push(&text[start..]);
    for phrase in DESKTOP_ONLY_PHRASES {
        if parts.iter().any(|part| names_phrase(part, phrase)) {
            problems.push(format!("{id}: {what} names {phrase:?}: {text:?}"));
        }
    }
    if parts.iter().any(|part| part.contains("Stone tab"))
        && let Some(named) = STONE_TAB_DESKTOP_PARTS
            .iter()
            .find(|part_name| parts.iter().any(|part| part.contains(*part_name)))
    {
        problems.push(format!(
            "{id}: {what} names a part of the Stone tab the browser does not draw yet, {named:?}: {text:?}"
        ));
    }
    if !allow_library && parts.iter().any(|part| part.contains("ibrary")) {
        problems.push(format!("{id}: {what} mentions the library: {text:?}"));
    }
}

/// Whether `text` names `phrase`. A `Ctrl+` phrase names one shortcut, so it matches only when
/// the character after it is not ASCII alphanumeric: `Ctrl+E` does not match `Ctrl+Enter`.
fn names_phrase(text: &str, phrase: &str) -> bool {
    if !phrase.starts_with("Ctrl+") {
        return text.contains(phrase);
    }
    text.match_indices(phrase).any(|(at, _)| {
        text.as_bytes()
            .get(at + phrase.len())
            .is_none_or(|next| !next.is_ascii_alphanumeric())
    })
}
