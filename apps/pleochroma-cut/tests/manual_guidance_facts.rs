//! Text facts of the manual and the docs. A test here compares sentences of the manual and the
//! docs with constants, expressions and messages of the code, or with what a public function
//! answers. Sources are read without their comments, and every run of white space (and so every
//! line ending) is one space.

mod known_rows;
mod manual_end_chapters;
mod manual_render_chapters;

mod manual_design_chapters;
mod manual_last_chapters;
mod manual_later_chapters;
mod manual_middle_chapters;
mod manual_split_chapters;

use known_rows::{listed_rows, rows_for};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_cut_core::{
    Risk, critical_angle_deg,
    explore::{DEFAULT_MAX_PATHS, MAX_PATHS},
    is_girdle_angle, is_horizontal_angle,
    rough_plan::locate::{DEFAULT_MARGIN_MM, InsideState, Located},
    tier_margin_deg, windowing_risk,
};
use pleochroma_editor::explore_view::form::MIN_PATHS_TO_SHOW;
use pleochroma_rules::{SlintTree, SourceText, flat};

/// The whole text of the document at `path` (relative to the app), as one line.
fn text(path: &str) -> String {
    Page::open(path).flat().to_owned()
}

/// The code and strings of the source at `path` (relative to the app), without comments, as one
/// line.
fn code(path: &str) -> String {
    flat(&app_source::source(path).code_and_strings())
}

mod manual_first_chapters;

/// Appendix B and chapter 29 state the keys of the form dialogs, and the dialogs bind them.
#[test]
fn the_manual_names_the_enter_key_of_the_form_dialogs() {
    let keys = Page::topic("appendix-b-keyboard-shortcuts#elsewhere");
    assert!(keys.contains(
        "In the Gem Material Editor and in Edit Metadata, Enter saves and Escape closes; both ask first when something was changed and you close."
    ));
    let materials = Page::topic("29-custom-materials-and-color-patterns");
    assert!(materials.contains("Enter does the same as **Save**."));

    for path in [
        "ui/components/metadata_editor_dialog.slint",
        "ui/components/material_editor_dialog.slint",
    ] {
        let tree = SlintTree::new(&app_source::source(path));
        let root = tree
            .blocks()
            .iter()
            .position(|block| block.kind == "ModalScope" && block.component.is_some())
            .unwrap_or_else(|| panic!("{path}: no modal dialog"));
        assert!(
            tree.bindings(root)
                .iter()
                .any(|binding| binding.name == "can-confirm"),
            "{path}: no can_confirm"
        );
        assert!(
            tree.blocks()
                .iter()
                .any(|block| block.parent == Some(root)
                    && block.handler
                    && block.name == "confirmed"),
            "{path}: no confirmed"
        );
    }
}

/// Chapters 2 and 25 say where the figures of the crystal axis stand.
#[test]
fn the_manual_names_the_card_of_the_crystal_axis() {
    let card = app_source::source("ui/components/solid_viewport/edit_figures.slint");
    assert!(
        card.literals()
            .iter()
            .any(|literal| literal.text == "CRYSTAL AXIS")
    );
    let readouts = Page::topic("25-crystal-axis#readouts");
    assert!(readouts.contains(
        "For the design open in the editor they stand in the card **CRYSTAL AXIS** under the figures card"
    ));
    assert!(!readouts.contains("metrics bar"), "{readouts}");
    assert!(
        Page::topic("02-catalogue-and-viewing")
            .contains("the card **CRYSTAL AXIS** stands under it")
    );
}

/// The texts in the binding `name` (written with "-") of every element of one of `kinds`, in
/// file order, with "..." for the one-character ellipsis.
fn block_texts(path: &str, kinds: &[&str], name: &str) -> Vec<String> {
    let tree = SlintTree::new(&app_source::source(path));
    let texts: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| kinds.contains(&tree.blocks()[id].kind.as_str()))
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name.replace('_', "-") == name)
        .flat_map(|binding| literals_of(&binding.value))
        .collect();
    assert!(!texts.is_empty(), "{path}: no {name} in {kinds:?}");
    texts
}

/// The decoded string literals of a piece of Slint text.
fn literals_of(value: &str) -> Vec<String> {
    let text = SourceText::new("value.slint", value).expect("a Slint text");
    text.literals()
        .into_iter()
        .map(|literal| literal.text.replace('\u{2026}', "..."))
        .collect()
}

/// The value of the binding `name` in the element or component named `block`; `name` is written
/// with "-".
fn value_of(path: &str, block: &str, name: &str) -> String {
    let tree = SlintTree::new(&app_source::source(path));
    let values: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| {
            let found = &tree.blocks()[id];
            found.component.as_deref() == Some(block)
                || (!found.kind.is_empty() && found.name == block)
        })
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name.replace('_', "-") == name)
        .map(|binding| binding.value)
        .collect();
    let [value] = values.as_slice() else {
        panic!("{path}: {} times {name} in {block}", values.len())
    };
    value.clone()
}

/// Fails with stem and phrase when a chapter still holds one of `phrases`.
fn assert_absent(stems: &[&str], phrases: &[&str]) {
    for stem in stems {
        let text = Page::topic(stem);
        for phrase in phrases {
            assert!(!text.contains(phrase), "{stem} still says {phrase:?}");
        }
    }
}

/// Whether exactly one block of the chapter `stem` starts with `start` (formatting marks left out).
fn starts_a_block(stem: &str, start: &str) -> bool {
    let chapter = manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == stem)
        .expect("a chapter of the manual");
    chapter
        .parsed
        .blocks
        .iter()
        .filter(|block| block.plain_text().starts_with(start))
        .count()
        == 1
}

/// Chapters 3, 10 and 12 say that a remote design opens as a local one does.
#[test]
fn the_manual_opens_a_remote_design_as_a_local_one() {
    assert_absent(
        &[
            "03-loading-and-tier-list",
            "10-remote-worker-setup",
            "12-troubleshooting-and-limitations",
        ],
        &["nothing to load", "nothing genuine to fetch"],
    );
    assert_absent(
        &["10-remote-worker-setup"],
        &[
            "fetches that design's original",
            "actually has a `.asc` file",
        ],
    );
    let chapter =
        app_source::read("docs/manual/03-loading-and-tier-list.md").replace("\r\n", "\n");
    let (_, rest) = chapter
        .split_once("- **A remote-library design:**")
        .expect("the item on a remote design");
    let item = flat(rest.split("\n- ").next().unwrap_or_default());
    assert!(item.contains("`.psdd`"), "{item}");
    assert!(item.contains("rebuilt from its angle table"), "{item}");
    let refuses = app_source::source("src/gui/library/remote/open_design.rs")
        .literals()
        .into_iter()
        .any(|literal| literal.text.starts_with("This design has no"));
    assert!(!refuses);
}

/// Chapter 19 lists the commands, and the manual claims no more for the palette than it does: it
/// searches the commands of the page on screen.
#[test]
fn the_palette_is_described_as_it_works() {
    let offered = Page::topic("19-command-palette-and-keyboard#what-the-palette-offers");
    for title in [
        "Selected Library Design: Generate Previews",
        "Selected Library Design: Compute Tilt Curves",
        "Selected Library Design: Ignore or Un-Ignore",
        "Selected Library Design: Exclude from or Include in Planner",
        "Selected Library Design: Delete...",
        "Render Jobs...",
        "Remote Rendering...",
        "Glossary",
        "Copy Cutting Instructions",
        "Edit as Text...",
        "Tilt Chart",
    ] {
        assert!(offered.contains(title), "{title}");
    }
    for topic in ["appendix-b-keyboard-shortcuts", "README"] {
        let page = Page::topic(topic);
        assert!(page.contains("of the page on screen"), "{topic}");
        for claim in ["every action in the app", "running any action"] {
            assert!(!page.contains(claim), "{topic}: {claim}");
        }
    }
}

/// Chapter 13 says a positive margin is above the critical angle and a
/// negative one windows, as `tier_margin_deg` and `windowing_risk` do (2 degrees is Safe).
///
/// Fails on the old text "positive means safely below critical angle".
#[test]
fn the_hover_margin_text_matches_the_sign_and_bands_of_the_margin() {
    let n = 1.54;
    let critical = critical_angle_deg(n);
    assert!(tier_margin_deg(-(critical + 2.5), n) > 0.0);
    assert!(tier_margin_deg(-(critical - 0.5), n) < 0.0);
    assert_eq!(windowing_risk(-(critical + 2.5), n), Risk::Safe);
    assert_eq!(windowing_risk(-(critical + 1.0), n), Risk::Marginal);
    assert_eq!(windowing_risk(-(critical - 0.5), n), Risk::Windows);
    let chapter = text("docs/manual/13-solid-inspection-view.md");
    assert!(!chapter.contains("safely below critical angle"));
    assert!(chapter.contains("negative means it is below the critical angle and windows"));
    assert!(chapter.contains("2° or more is the comfortable \"Safe\" band"));
}

/// The girdle is 90 degrees and the table or culet is 0, as the tier
/// classifiers say, and chapter 6 shows a dash for both, not for "angle exactly zero" alone.
///
/// Fails on the old text "A girdle tier (angle exactly zero)".
#[test]
fn the_margin_mark_text_names_the_girdle_as_ninety_degrees() {
    assert!(is_girdle_angle(90.0));
    assert!(!is_girdle_angle(0.0));
    assert!(is_horizontal_angle(0.0));
    let chapter = text("docs/manual/06-materials-and-refractive-index.md");
    assert!(!chapter.contains("A girdle tier (angle exactly zero)"));
    assert!(chapter.contains("A girdle tier (angle 90°"));
    assert!(chapter.contains("the table or the culet, angle 0°"));
}

/// The remap example of chapter 7. 12 of 96 teeth is exactly 10 of 80,
/// and 1 of 96 is 5/6 of a tooth of the 80-tooth gear.
///
/// Fails on the old text that called the 96 to 80 remap lossy for multiples of 12.
#[test]
fn the_gear_remap_example_states_the_exact_and_the_off_tooth_case() {
    assert_eq!(12 * 80, 10 * 96);
    assert_eq!(80 * 6, 5 * 96);
    let chapter = text("docs/manual/07-new-design-worked-example.md");
    assert!(!chapter.contains("a lossy remap (e.g. 96 to 80 teeth)"));
    assert!(chapter.contains("12/96 = 10/80"));
    assert!(chapter.contains("5/6 of a tooth"));
}

/// Cancel semantics: the manual says that a cancelled Deep Solve carries nothing and that the
/// search checks the flag inside each pipeline run. The outcome itself is tested beside the
/// Deep Solve module.
///
/// Fails on "best-so-far" for Deep Solve, "abandons only the on-screen wait", the abandoned-wait
/// row of chapter 12 ("keeps running to completion"), "unlike Deep Solve's Cancel", and the
/// "may still be running in the background" doc of the cancelled outcome.
#[test]
fn the_cancel_text_of_deep_solve_matches_its_outcome() {
    let solving = text("docs/manual/05-solving.md");
    assert!(!solving.contains("keep a best-so-far"));
    assert!(solving.contains("Cancel Deep Solve keeps nothing"));
    let deep = text("docs/manual/08-deep-solve-optimize-adopt.md");
    assert!(!deep.contains("abandons only the on-screen wait"));
    assert!(deep.contains("A cancelled run gives no result of its own."));
    assert!(!deep.contains("unlike Deep Solve's Cancel"));
    let limits = text("docs/manual/12-troubleshooting-and-limitations.md");
    assert!(!limits.contains("keeps running to completion"));
    assert!(limits.contains("the search checks the cancel request inside each pipeline run, stops within milliseconds and keeps no result"));
}

/// The manufacturability warnings are not "exactly five": concave
/// tools have warnings of their own, with the prefix the code writes.
///
/// Fails on "There are exactly five checks".
#[test]
fn the_manufacturability_text_names_the_concave_warnings() {
    let warnings = code("../../crates/pleochroma-cut-core/src/manufacturability/warning.rs");
    assert!(warnings.contains("concave tier {} placement {}:"));
    let solving = text("docs/manual/05-solving.md");
    assert!(!solving.contains("exactly five checks"));
    assert!(solving.contains("Five are prefixed `concave tier N placement M:`"));
    // Two concave warnings carry no prefix; the manual says so and quotes them.
    assert!(warnings.contains("\"two concave tools remove overlapping volume\""));
    assert!(warnings.contains("\"the concave cuts leave a facet or a tool surface as a sliver\""));
    assert!(
        solving.contains("Two carry no prefix: \"two concave tools remove overlapping volume\"")
    );
    assert!(solving.contains("as a sliver\""));
    assert!(!solving.contains("or overlaps another tool"));
    assert!(!solving.contains("Three outcomes are different from a cancel"));
    assert!(solving.contains("An Optimize run ends one of three ways: invalid input"));
}

/// A located point with these two figures, inside the stone.
const fn located(rms_mm: f64, uncertainty_mm: f64) -> Located {
    Located {
        point: [0.0; 3],
        rms_mm,
        sigma_mm: 0.0,
        used_views: 3,
        inside: InsideState::Inside,
        views: Vec::new(),
        uncertainty_mm,
    }
}

/// The located point reports the RMS and the position uncertainty as two figures, and the
/// margin is twice the larger of the two, at least 0.3 mm.
///
/// Fails on "the uncertainty (the RMS distance of the rays from the point)".
#[test]
fn the_locate_text_separates_rms_from_uncertainty_and_names_the_margin() {
    assert_eq!(DEFAULT_MARGIN_MM.to_bits(), 0.3_f64.to_bits());
    for (rms_mm, uncertainty_mm, margin) in [
        (0.05, 0.4, 0.8),
        (0.4, 0.05, 0.8),
        (0.05, 0.05, DEFAULT_MARGIN_MM),
        (0.15, 0.1, 0.3),
        (0.2, 0.1, 0.4),
    ] {
        let suggested = located(rms_mm, uncertainty_mm).suggested_margin_mm();
        assert!(
            (suggested - margin).abs() < 1e-12,
            "{rms_mm} and {uncertainty_mm}: {suggested}"
        );
    }
    let page = text("docs/alpha/locating-inclusions-from-photos.md");
    assert!(!page.contains("(the RMS distance of the rays from the point)"));
    assert!(page.contains("two separate figures"));
    assert!(page.contains("twice the larger of the RMS and the position uncertainty"));
}

/// The trail of edit descriptions in a design file is no Undo history.
#[test]
fn the_edit_trail_of_a_design_file_is_not_an_undo_history() {
    let chapter = text("docs/manual/11-saving-and-file-formats.md");
    assert!(chapter.contains("not an Undo history"));
    assert!(text("docs/manual/18-history-and-variants.md").contains("has an empty Undo history"));
}

#[test]
fn the_manual_says_which_data_an_opened_file_uses() {
    use pleochroma_editor::embedded_material::reserve_selection_name;

    let chapter = text("docs/manual/11-saving-and-file-formats.md");
    let (_, guidance) = chapter
        .split_once("**A custom material's Color Pattern travels with the design.**")
        .expect("custom material pattern paragraph");
    let (paragraph, _) = guidance.split_once("Click **Save**").expect("end of the paragraph");
    let selection_name = reserve_selection_name("‹name›", &[], String::new);
    assert!(paragraph.contains(&selection_name));
    assert!(paragraph.contains("uses the data in its file only when the library has none"));
    assert!(!paragraph.contains("older version"));
}

/// Cutting mode's refusal for a design without an id is the text of the
/// code, and the manual no longer says a never-saved design has no id.
///
/// Fails on "has never been saved and so has no library identity yet".
#[test]
fn the_cutting_mode_text_quotes_the_identity_message() {
    let cutting = code("src/gui/editor/cutting_mode/mod.rs");
    let message = "This design has no library identity yet, so its progress could not be kept. Save it once and try again.";
    assert!(cutting.contains(message));
    let chapter = text("docs/manual/20-cutting-mode.md");
    assert!(chapter.contains(message));
    assert!(!chapter.contains("has never been saved and so has no library identity yet"));
}

/// The pickers list built-in and custom materials in one alphabetical
/// list (a custom "Aaa first" comes first), and the manual says so.
///
/// Fails on "built-ins first, then your own".
#[test]
fn the_material_picker_text_matches_the_merged_alphabetical_list() {
    let custom = GemMaterial::new_custom("Aaa first", 1.5, 0.01, 0.0, [0.0; 3]);
    let options = pleochroma_editor::material::render_material_options(&[custom]);
    assert_eq!(options[0], "Aaa first");
    let chapter = text("docs/manual/06-materials-and-refractive-index.md");
    assert!(!chapter.contains("built-ins first, then your own"));
    assert!(chapter.contains("in one alphabetical list"));
    let catalogue = text("docs/manual/02-catalogue-and-viewing.md");
    assert!(catalogue.contains("in one alphabetical list"));
    assert!(!catalogue.contains("followed by any custom materials you create yourself"));
    assert!(!catalogue.contains("built-in materials, then your own"));
    let panel = text("docs/manual/33-the-side-panel.md");
    assert!(panel.contains("**Material** combo (\"(none)\", then one alphabetical list"));
    // The Stone tab's own hover text says the same.
    let hint = app_source::parts_text("ui/components/parameters_panel/stone_tab.slint");
    assert!(!hint.contains("built-ins first, then your own custom"));
    assert!(hint.contains("one alphabetical list of"));
    // A color override set before the material was chosen still wins until set back, in both
    // chapters.
    let rendering = text("docs/manual/09-rendering-and-export.md");
    assert!(!rendering.contains("The color is never replaced."));
    assert!(rendering.contains("it still wins until you set it back to \"Material Default\""));
    let recipes = text("docs/manual/29-custom-materials-and-color-patterns.md");
    assert!(recipes.contains("still wins until you choose **Default** in the color tiles"));
}

/// Chapters 2 and 9 quote the note of the tilt views word for word.
#[test]
fn the_manual_quotes_the_note_of_the_tilt_views() {
    let note = app_source::source("src/gui/tilt/tilt_hover_preview.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with("Tilt views do not show the tray"))
        .expect("the sentence on the tray reflection");
    for topic in ["02-catalogue-and-viewing", "09-rendering-and-export"] {
        let chapter = Page::topic(topic);
        assert_eq!(chapter.matches(&note).count(), 1, "{topic}");
        assert!(!chapter.contains("Tilt views don't"), "{topic}");
    }
}

/// Design Paths starts at eight paths and the control takes 3 to 10.
///
/// Fails on "Eight is a ceiling".
#[test]
fn the_design_paths_text_names_the_default_and_the_range() {
    assert_eq!(
        (MIN_PATHS_TO_SHOW, DEFAULT_MAX_PATHS, MAX_PATHS),
        (3, 8, 10)
    );
    let chapter = text("docs/manual/31-design-paths.md");
    assert!(!chapter.contains("Eight is a ceiling"));
    assert!(chapter.contains("it starts at eight"));
    assert!(chapter.contains("allows 3 to 10"));
}

/// Three routes open the tutorial browser; the library route is
/// described apart.
///
/// Fails on "four ways to open the tutorial browser".
#[test]
fn the_tutorial_text_counts_three_browser_routes() {
    let chapter = text("docs/manual/22-tutorials.md");
    assert!(chapter.contains("three ways to open the *tutorial browser*"));
    assert!(!chapter.contains("four ways to open the *tutorial browser*"));
    assert!(chapter.contains("a separate route that does not open the tutorial browser"));
}

/// The numbers of the lines of `text` that end one bullet and begin the next; the lines of a
/// code fence are left out.
fn fused_bullets(text: &str) -> Vec<usize> {
    let mut fenced = false;
    text.lines()
        .enumerate()
        .filter_map(|(at, line)| {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                return None;
            }
            (!fenced && line.contains(".- ")).then_some(at + 1)
        })
        .collect()
}

/// No line of a chapter ends one bullet and begins the next.
///
/// Fails when two bullets are fused on one line again ("... naming only what is on).- The catalog
/// thumbnails ...").
#[test]
fn no_two_bullets_stand_on_one_line() {
    let hits: Vec<String> = manual::CHAPTERS
        .iter()
        .flat_map(|chapter| {
            fused_bullets(chapter.source)
                .into_iter()
                .map(move |line| format!("{}: line {line}", chapter.stem))
        })
        .collect();
    assert_eq!(hits, [] as [String; 0]);
    let read = manual::CHAPTERS.len();
    assert!(read > 30, "the manual chapters were read ({read})");

    assert_eq!(fused_bullets("- a.- b"), [1]);
    assert_eq!(fused_bullets("- (a).- b"), [1]);
    assert_eq!(fused_bullets("- a.\n- b"), [] as [usize; 0]);
    assert_eq!(fused_bullets("```\n- a.- b\n```\n- a.- b"), [4]);
}

/// The manual states the compatibility rule for workers.
#[test]
fn the_manual_states_the_compatibility_rule_for_workers() {
    // The setup chapter tells readers to run the same release on both sides.
    assert!(
        text("docs/manual/10-remote-worker-setup.md")
            .contains("The app and its workers must run the same release.")
    );
}

/// The still export's sample range is the exponent range (3, 15) of the settings, 8 to 32768,
/// and chapter 12 says that one export runs at a time.
///
/// Fails on "1..32768 samples per pixel" and on "can render beside a queued job".
#[test]
fn the_export_text_names_the_sample_range_and_one_export_at_a_time() {
    let ranges = code("src/settings/model/output_settings.rs");
    assert!(ranges.contains("EXPORT_SAMPLES_EXPONENT_RANGE: (u32, u32) = (3, 15);"));
    assert_eq!((1_u32 << 3, 1_u32 << 15), (8, 32768));
    let export = text("docs/export.md");
    assert!(!export.contains("at 1..32768 samples per pixel"));
    assert!(export.contains("at 8..32768 samples per pixel"));
    let limits = text("docs/manual/12-troubleshooting-and-limitations.md");
    assert!(!limits.contains("can render beside a queued job"));
    assert!(limits.contains("Only one export runs at a time"));
}

/// The answer to later imports has a row in Preferences: the manual and the settings document
/// name it as the dialog does, and the manual lists its entries.
#[test]
fn the_documents_name_the_row_that_changes_the_import_answer() {
    const NAME: &str = "Previews After an Import";
    let tree = SlintTree::new(&app_source::source(
        "ui/components/preferences_dialog.slint",
    ));
    let bindings = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "ComboBox")
        .map(|id| tree.bindings(id))
        .find(|bindings| {
            bindings.iter().any(|binding| {
                binding.name == "accessible-label" && binding.value.trim_matches('"') == NAME
            })
        })
        .expect("the combo of the import answer");
    let model = bindings
        .iter()
        .find(|binding| binding.name == "model")
        .expect("the list of the combo");
    let entries: Vec<&str> = model.value.split('"').skip(1).step_by(2).collect();
    assert_eq!(entries.len(), 5);
    let section = Page::open("docs/manual/17-preferences-and-accessibility.md").section(NAME);
    for entry in entries {
        assert!(section.contains(&format!("**{entry}**")), "{entry}");
    }
    let catalogue =
        app_source::read("docs/manual/02-catalogue-and-viewing.md").replace("\r\n", "\n");
    let paragraph = catalogue
        .split("\n\n")
        .find(|paragraph| paragraph.contains("**Remember My Choice**"))
        .expect("the paragraph on the remembered answer");
    assert!(flat(paragraph).contains(NAME));
    let settings = Page::open("docs/settings.md");
    assert!(settings.flat().contains(NAME));
    assert!(!settings.flat().contains("Set it back to"));
}

#[test]
fn the_manual_says_that_the_window_follows() {
    let comparing = Page::topic("14-retarget-snapshot-compare-tilt-curves");
    assert!(comparing.contains(
        "The window follows your work: change the design, undo a step or set a new Baseline, \
         and it shows the new pair from the same view."
    ));
    let variants = Page::topic("18-history-and-variants");
    assert!(variants.contains(
        "A side that shows the current design follows your edits. When you open another \
         design, the window closes."
    ));
}

/// Chapters 20 and 25 put the orientation under the heading the screen draws it with.
#[test]
fn the_two_chapters_put_the_orientation_under_its_heading() {
    let tree = SlintTree::new(&app_source::source(
        "ui/components/cutting_mode/cutting_mode_screen.slint",
    ));
    let label = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "CmFact")
        .map(|id| tree.bindings(id))
        .find(|bindings| {
            bindings.iter().any(|binding| {
                binding.name == "value" && binding.value.ends_with("orientation_text")
            })
        })
        .and_then(|bindings| bindings.into_iter().find(|binding| binding.name == "label"))
        .map(|binding| binding.value.trim_matches('"').to_owned())
        .expect("the fact that shows the orientation");
    assert_eq!(label, "Orientation");
    for topic in [
        "20-cutting-mode#reading-a-step",
        "25-crystal-axis#cutting-mode",
    ] {
        let section = Page::topic(topic);
        assert!(section.contains(&format!("**{label}**")), "{topic}");
        for joined in ["the note starts with", "the first lines of the step's note"] {
            assert!(!section.contains(joined), "{topic}: {joined}");
        }
    }
}

/// Manual, desktop, browser and phone give one answer about the side of index 0.
#[test]
fn the_caption_of_the_axis_picture_names_no_side() {
    let caption = app_source::source("ui/components/cutting_mode/axis_picture.slint")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with("From Above"))
        .expect("the caption of the view from above");
    assert_eq!(caption, "From Above, as the Crown View");
    for topic in [
        "20-cutting-mode#reading-a-step",
        "25-crystal-axis#cutting-mode",
    ] {
        let section = Page::topic(topic);
        assert!(section.contains(&format!("**{caption}**")), "{topic}");
    }

    let parts = code("../pleochroma-web/ui/editor/cutting_mode_parts.slint");
    let page = code("../pleochroma-web/ui/editor/cutting_mode.slint");
    let push = code("../pleochroma-web/src/editor/cutting_mode/push.rs");
    let phone_picture = code("../pleochroma-mobile-android/ui/cut/axis_picture.slint");
    let phone_page = code("../pleochroma-mobile-android/ui/cut/cutting_mode.slint");
    let phone_mode = code("../pleochroma-mobile-android/src/cut/mode.rs");
    let desktop = code("ui/components/cutting_mode/axis_picture.slint");
    for text in [
        Page::topic("20-cutting-mode"),
        Page::topic("25-crystal-axis"),
        desktop,
        parts.clone(),
        phone_picture,
    ] {
        let lower = text.to_lowercase();
        for side in [
            concat!("index 0 at ", "the right"),
            concat!("index 0 on ", "the right"),
        ] {
            assert!(!lower.contains(side), "{side}");
        }
    }

    assert!(parts.contains("From above, as the crown view"));
    let label = "index-label: CuttingModeModel.axis-index-label;";
    assert_eq!(page.matches(label).count(), 1);
    assert_eq!(push.matches("set_axis_index_label(").count(), 2);
    let phone_label = "index-label: CutModel.mode-axis-index-label;";
    assert_eq!(phone_page.matches(phone_label).count(), 2);
    assert_eq!(phone_mode.matches("set_mode_axis_index_label(").count(), 1);
}

/// Chapters 14 and 17 name the keys that choose an angle of the tilt chart, and the chart
/// handles those keys and no other.
#[test]
fn the_tilt_chart_section_names_its_keys() {
    let chapter = Page::topic("14-retarget-snapshot-compare-tilt-curves");
    assert!(chapter.contains(
        "Tab to the chart: Left and Right move by one degree, Home and End go to its ends."
    ));
    assert!(chapter.contains("a line marks it"));
    assert!(Page::topic("17-preferences-and-accessibility").contains(
        "In the Tilt Chart, Tab to the chart and use Left and Right to choose an angle."
    ));

    let chart =
        app_source::source("ui/components/performance_graph/tilt_curve_chart.slint").code();
    let keys: std::collections::BTreeSet<&str> = chart
        .split("Key.")
        .skip(1)
        .filter_map(|rest| rest.split(|c: char| !c.is_ascii_alphanumeric()).next())
        .collect();
    assert_eq!(
        keys,
        std::collections::BTreeSet::from(["End", "Home", "LeftArrow", "RightArrow"])
    );
}

/// The dialog of the waiting sheet export has two answers, and both chapters that describe the
/// wait name each button as drawn and give it its own effect.
///
/// Fails when a chapter knows one **Cancel** button that writes the sheet without the range.
#[test]
fn the_waiting_sheet_export_is_described_with_both_answers() {
    let tree = SlintTree::new(&app_source::source(
        "ui/components/app/window_dialogs.slint",
    ));
    let dialog = (0..tree.blocks().len())
        .find(|&id| {
            tree.blocks()[id].kind == "ConfirmActionDialog"
                && tree
                    .condition(id)
                    .is_some_and(|test| test.contains("RiFieldModel.export_waiting"))
        })
        .expect("the dialog of the waiting sheet export");
    let bindings = tree.bindings(dialog);
    let label = |name: &str| {
        bindings
            .iter()
            .find(|binding| binding.name == name)
            .map(|binding| binding.value.trim_matches('"').to_owned())
    };
    assert_eq!(
        label("secondary-label").as_deref(),
        Some("Export Without Range")
    );
    assert_eq!(label("cancel-label").as_deref(), Some("Cancel Export"));
    for topic in [
        "06-materials-and-refractive-index#the-ri-range-field",
        "36-the-cutting-sheet#the-ri-range-row",
    ] {
        let section = Page::topic(topic);
        assert!(section.contains("**Export Without Range**"), "{topic}");
        assert!(section.contains("**Cancel Export**"), "{topic}");
        assert!(section.contains("writes no sheet"), "{topic}");
        assert!(
            !section.contains("**Cancel**, which writes the sheet"),
            "{topic}"
        );
    }
}

/// The chapters that are cleared of special builds, history and program internals. A lane adds a
/// stem when its chapter is clean.
const CLEARED: &[&str] = &[
    "06-materials-and-refractive-index",
    "07-new-design-worked-example",
    "08-deep-solve-optimize-adopt",
    "09-rendering-and-export",
    "10-remote-worker-setup",
    "23-render-jobs",
    "29-custom-materials-and-color-patterns",
    "35-retargeting-a-design",
];

// The list only grows.
const _: () = assert!(CLEARED.len() >= 5);

/// A cleared chapter says nothing about a feature that only a special build has.
#[test]
fn the_manual_describes_no_special_build() {
    let mut found = Vec::new();
    for stem in CLEARED {
        let text = Page::topic(stem).to_lowercase();
        for word in [
            "adaptive sampling",
            "adaptive pass",
            "path cache",
            "target noise",
            "--features adaptive",
            "physical color editor",
            "fantasy color",
        ] {
            if text.contains(word) {
                found.push(format!("{stem}: {word}"));
            }
        }
    }
    assert_eq!(found, [] as [String; 0]);
}
