//! Text facts of the web app's own Solid toolbar and model.
//!
//! The files are read with `include_str!`, so a missing or renamed file fails the build with its
//! path instead of passing silently. The desktop's half of the same facts is
//! `pleochroma-cut`'s `view::viewport::text_facts`.
#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

#[test]
fn the_browser_app_calls_the_size_by_one_name() {
    let old_name = |text: &str| {
        text.to_ascii_lowercase().contains(concat!("girdle ", "diameter"))
    };
    let legacy_size_word = "Diameter";
    assert!(old_name(&format!(
        "// Set the Girdle {legacy_size_word} before cutting."
    )));
    assert!(!old_name("Type the stone's width in Girdle Width."));

    let readme = include_str!("../README.md");
    assert!(readme.contains("the stone's width and a specific-gravity override are typed"));
    assert!(!old_name(readme), "README.md");

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    files_of(&root.join("src"), "rs", &mut files);
    files_of(&root.join("ui"), "slint", &mut files);
    assert!(files.len() > 20);
    for path in files {
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(!old_name(&text), "{}", path.display());
    }

    let palette = include_str!("../ui/components/command_palette.slint");
    assert!(palette.contains("commands from the command table in `editor::commands`"));
    assert!(!palette.to_ascii_lowercase().contains("every action"));
}

const SETTINGS_PUSH: &str = include_str!("../src/editor/settings/push.rs");

/// The printed fields follow their own group and take their text from the shared function.
#[test]
fn the_browser_seeds_the_printed_fields_by_their_group() {
    let count = |needle: &str| SETTINGS_PUSH.matches(needle).count();
    assert_eq!(count("pcx.delta.changed(ScratchGroup::Printed)"), 1);
    assert_eq!(count("pcx.replaced"), 0);
    assert_eq!(count("seed_printed(&model, Some(pcx.design_state))"), 1);
    assert_eq!(count("= printed_texts(props.as_ref())"), 1);
    assert_eq!(count(concat!("format!(\"{", "v}\")")), 0);
}

#[test]
fn no_dialog_converts_the_width_itself() {
    let dialog = include_str!("../ui/editor/new_design_dialog.slint");
    assert!(!dialog.contains("width-text.to-float()"));
    assert!(!dialog.contains("<= 200"));
    assert_eq!(
        dialog
            .matches("width-problem(NewDesignModel.stone-width-text)")
            .count(),
        1
    );
}

#[test]
fn the_browser_offset_is_read_and_applied_in_rust() {
    let toolbar = include_str!("../ui/editor/tier_table_toolbar.slint");
    assert_eq!(
        toolbar
            .matches("TierTableModel.offset-selected(offset-edit.text)")
            .count(),
        1
    );
    assert!(!toolbar.contains("offset-edit.text.to-float()"));
    assert!(!toolbar.contains("TierTableModel.nudge("));
    let model = include_str!("../ui/editor/tier_table_model.slint");
    assert!(model.contains("callback offset-selected(string) -> bool;"));
    let nudge = include_str!("../src/editor/nudge.rs");
    let start = nudge.find("fn offset_selected").expect("the handler");
    let handler = &nudge[start..];
    let drain = handler.find("drain(ctx)").expect("the handler drains");
    let apply = handler
        .find("offset_displayed_angles")
        .expect("the handler applies the offset");
    assert!(drain < apply);
}

/// The browser's step card shows the mast as a fact of its own, filled and cleared with the page.
#[test]
fn the_browser_step_shows_the_mast() {
    let page = include_str!("../ui/editor/cutting_mode.slint")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(page.contains(
        "CmFact { label: \"Mast\"; value: CuttingModeModel.mast-text; }"
    ));
    let push = include_str!("../src/editor/cutting_mode/push.rs");
    assert!(push.contains("set_mast_text(page.mast"));
    let cleared = push
        .split_once("pub fn clear_page")
        .map(|(_, rest)| rest)
        .expect("the cleared page");
    assert!(cleared.contains("set_mast_text(SharedString::new())"));
}

/// The schedule's rows come from their parts, so no page text is built for each step.
#[test]
fn the_browser_schedule_builds_no_page_per_row() {
    let push = include_str!("../src/editor/cutting_mode/push.rs");
    assert!(!push.contains("StepPage::new"));
}

#[test]
fn the_reason_of_a_missing_plan_is_the_crates_sentence() {
    let source = include_str!("../src/editor/cutting_mode.rs")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        source
            .matches("Self::NoPlan(refusal) => refusal.sentence()")
            .count(),
        1
    );
    assert_eq!(
        source
            .matches("NoPlan(PlanRefusal::SolveMismatch)")
            .count(),
        1
    );
    assert!(!source.contains("The cutting steps cannot be listed for this design."));
}

const SWITCH_LABEL: &str = "Tint preform faces";
const SWITCH_HELP: &str = "Tint the faces of the rough that are still on the stone";

const TOOLBAR: &str = include_str!("../ui/components/solid_toolbar.slint");
const MODEL: &str = include_str!("../ui/components/solid_model.slint");
const DIAGRAM_TOOLBAR: &str = include_str!("../ui/components/diagram_toolbar.slint");

const COMPARE_STRIP_PUSH: &str = include_str!("../src/editor/compare/strip.rs");
const COMPARE_STRIP_VIEW: &str = include_str!("../ui/components/compare_metrics_strip.slint");

/// The browser hands the full sentence of the pattern row to its strip, which shows it.
#[test]
fn the_browser_rate_row_has_its_full_sentence() {
    assert!(COMPARE_STRIP_PUSH.contains("set_pattern_missing_hint("));
    assert!(COMPARE_STRIP_VIEW.contains("CompareModel.pattern-missing-hint"));
}
const METRICS_HUD: &str = include_str!("../ui/components/metrics_hud.slint");

const TILT_DIALOG: &str = include_str!("../ui/components/tilt_dialog.slint");

/// The browser's tilt dialog carries the desktop's three pill labels and the badge's name.
///
/// Fails when a label or the badge keeps one of the earlier wordings, or misses the desktop's.
#[test]
fn the_browser_tilt_dialog_has_the_desktops_labels() {
    for said in [
        "text: \"Tilt Performance\";",
        "\"Brilliance % (Light Returned)\"",
        "\"Windowing % (See-Through Area)\"",
        "\"Extinction % (Dark Area)\"",
        "\"Face-Up Extinction (0\u{b0}, \"",
    ] {
        assert_eq!(TILT_DIALOG.matches(said).count(), 1, "{said}");
    }
    for earlier in [
        "Tilt Performance Curve Analysis",
        concat!("TIR ", "Leakage"),
        concat!("(Sha", "dows)"),
        concat!("(Light ", "Return)"),
        concat!("Extinction ", "Shadow"),
    ] {
        assert!(!TILT_DIALOG.contains(earlier), "{earlier}");
    }
}

/// The browser's tilt dialog draws the Tilt to Window badge beside the three face-up
/// ones (and on its own line on a phone), fed by the model's words, and has none of the
/// desktop's four comparison switches.
///
/// Fails when the badge or its binding goes, when a layout loses it, or when a switch is
/// added.
#[test]
fn the_browser_tilt_dialog_shows_tilt_to_window() {
    for (said, times) in [
        ("component TiltBadge ", 1),
        ("text: TiltModel.tilt-to-window;", 1),
        ("TiltModel.tilt-to-window != \"\": TiltBadge {}", 2),
    ] {
        assert_eq!(TILT_DIALOG.matches(said).count(), times, "{said}");
    }
    for desktop_only in [
        "Head Shadow %",
        "Compare Motions",
        "Compare Skies",
        "Table Only",
    ] {
        assert!(!TILT_DIALOG.contains(desktop_only), "{desktop_only}");
    }
}

const EDIT_FIGURES: &str = include_str!("../ui/views/edit_figures.slint");
const BASELINE_FIGURES: &str = include_str!("../src/editor/baseline/figures.rs");

/// Both layouts of the browser's editor card draw the line under the title, and the push
/// writes it.
///
/// Fails when a layout does not bind the kit card's `subtitle`, or the push drops it.
#[test]
fn the_browser_card_binds_the_caption() {
    let bound = EDIT_FIGURES
        .matches("subtitle: BaselineModel.card-subtitle;")
        .count();
    assert_eq!(bound, 2, "the tight and the wide card");
    assert!(BASELINE_FIGURES.contains("model.set_card_subtitle(card.subtitle.as_str().into());"));
}

/// E3 and E4: both layouts of the browser's editor card bind the light budget and switch it on
/// with the Advanced interface, its tooltip inserts the card's sentence, and the push writes
/// both.
///
/// Fails when a layout or the push drops one of them.
#[test]
fn the_browser_card_binds_the_light_budget() {
    // The two cards and the popover take the light; the two cards switch it on.
    for (bound, times) in [
        ("light: BaselineModel.card-light;", 3),
        ("show_light: root.deltas;", 2),
    ] {
        assert_eq!(EDIT_FIGURES.matches(bound).count(), times, "{bound}");
    }
    assert!(EDIT_FIGURES.contains(r"is not a window.\{root.extinction_note}"));
    assert!(BASELINE_FIGURES.contains("push_readout(&model, &view.readout);"));
    assert!(BASELINE_FIGURES.contains("model.set_card_light(pleo_light(&readout.light));"));
}

const FIGURES_HELP: &str = include_str!("../ui/components/figures_help.slint");
const USER_GUIDE: &str = include_str!("../ui/components/user_guide_dialog.slint");

/// The browser's measurement popover has the desktop's title, sentence on the tray and
/// Dark row, none of the statements of the earlier popover, and is named so by the guide.
///
/// Fails when one of them goes, an earlier statement returns or a click passes through the
/// popover.
#[test]
fn the_browser_popover_has_the_desktops_text() {
    for said in [
        "accessible-label: \"How the Figures Are Measured\";",
        "The tray is not rated",
        "DefRow { term: \"Dark\"; body: \"Leak (the strongest light of the spot leaves through \
         the pavilion or comes from below that plane; ASET's leakage) plus Lost (a spot whose \
         light is not followed to an exit). Lost is not an ASET zone. The card shows the \
         split.\"; }",
    ] {
        assert!(FIGURES_HELP.contains(said), "{said}");
    }
    // The source writes the times sign as an escape.
    for earlier in [
        concat!(r"18 \u{d7} ", "18"),
        concat!("900 ", "rays"),
        concat!("five ", "eye"),
        concat!("current ", "lighting"),
        concat!("10 ", "bounces"),
        concat!("every ray the ", "same weight"),
    ] {
        assert!(!FIGURES_HELP.contains(earlier), "{earlier}");
    }
    let old_title = concat!("Face-Up Figures ", "Are Measured");
    assert!(!FIGURES_HELP.contains(old_title));
    assert!(!USER_GUIDE.contains(old_title));
    assert!(USER_GUIDE.contains("How the Figures Are Measured"));
    // The popover may lie over the card, whose whole face copies: it keeps its clicks.
    assert_eq!(FIGURES_HELP.matches("TouchArea { }").count(), 1);
}

/// What the browser's popover gets wrong about the plane its zones are measured from: a
/// visible label or sentence that is missing, comments left out, or a word of the girdle plane
/// anywhere.
fn zone_plane_problems(source: &str) -> Vec<String> {
    let shown: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut problems = Vec::new();
    for said in [
        r#"text: "plane across your line of sight (0\u{b0})";"#,
        r#"text: "Dark: below that plane";"#,
        "Red, Green and Blue are heights above the plane across your line of sight.",
        "measured as height above the plane across your line of sight.",
        r#"KitChip { text: "Green 0\u{2013}45\u{b0}";"#,
        r#"KitChip { text: "Blue 75\u{2013}90\u{b0}";"#,
    ] {
        if !shown.contains(said) {
            problems.push(format!("not shown: {said}"));
        }
    }
    for stale in [concat!("girdle ", "plane"), concat!("over", "head")] {
        if source.to_lowercase().contains(stale) {
            problems.push(format!("says {stale:?}"));
        }
    }
    problems
}

/// The browser's figure texts measure the zones from the plane across the line of
/// sight, the comments of the drawing included. Fails when a text or a comment of the two
/// files says "girdle plane" or "overhead", or when a label stands in a comment only.
#[test]
fn no_browser_figure_text_measures_the_zones_from_the_girdle_plane() {
    assert_eq!(zone_plane_problems(FIGURES_HELP), [] as [String; 0]);
    let strip = include_str!("../ui/components/compare_metrics_strip.slint").to_lowercase();
    for stale in [concat!("girdle ", "plane"), concat!("over", "head")] {
        assert!(
            !strip.contains(stale),
            "compare_metrics_strip.slint says {stale:?}"
        );
    }

    let label = r#"text: "Dark: below that plane";"#;
    let moved = FIGURES_HELP.replacen(label, "", 1) + "\n// " + label;
    assert!(moved.contains(label));
    assert_eq!(zone_plane_problems(&moved), [format!("not shown: {label}")]);
}

const KIT_FIGURES: &str = include_str!("../../../crates/pleochroma-ui-kit/ui/shared/figures.slint");

/// The browser's Angle Sweep asks the shared basis and hears of every change of the design.
///
/// Fails when a sweep file compares generations again, a place that changes or replaces the
/// design no longer tells the dialog, or a dialog loses its line about old results.
#[test]
fn the_browser_sweep_follows_the_design_by_the_shared_rules() {
    for (name, source) in [
        ("mod.rs", include_str!("../src/editor/sweep/mod.rs")),
        ("run.rs", include_str!("../src/editor/sweep/run.rs")),
        ("two_tier.rs", include_str!("../src/editor/sweep/two_tier.rs")),
        (
            "results.rs",
            include_str!("../src/editor/sweep/two_tier/results.rs"),
        ),
    ] {
        assert!(!source.contains("current_generation("), "{name}");
        assert!(!source.contains(".generation"), "{name}");
    }
    let edit = include_str!("../src/editor/edit.rs");
    assert_eq!(edit.matches("super::sweep::design_changed(ctx);").count(), 1);
    for (name, source) in [
        ("callbacks.rs", include_str!("../src/app/callbacks.rs")),
        ("io", include_str!("../src/io/mod.rs")),
        ("detail.rs", include_str!("../src/library/detail.rs")),
        ("new_design", include_str!("../src/editor/new_design/mod.rs")),
        ("launch.rs", include_str!("../src/editor/guide/launch.rs")),
    ] {
        assert_eq!(
            source
                .matches("crate::editor::sweep::design_changed(ctx);")
                .count(),
            1,
            "{name}"
        );
    }
    let one = include_str!("../ui/editor/sweep_dialog.slint");
    assert!(one.contains("SweepModel.stale-text"));
    let two = include_str!("../ui/editor/sweep_dialog/sweep_two_tier.slint");
    assert!(two.contains("SweepModel.stale-text-2d"));
}

/// The popover and both layouts of the editor card draw the kit's light budget with the
/// card's values, and the block's heading is the kit's alone.
///
/// Fails when the popover draws no budget or one that no card feeds, or writes the heading
/// itself.
#[test]
fn the_browser_card_and_popover_draw_the_budget() {
    assert!(FIGURES_HELP.contains("PleoLightBudget { light: root.light; }"));
    assert_eq!(
        EDIT_FIGURES
            .matches("light: BaselineModel.card-light;")
            .count(),
        3,
        "the tight card, the wide card and the popover"
    );
    assert!(KIT_FIGURES.contains("text: \"Where the light goes\";"));
    for (name, source) in [
        ("figures_help.slint", FIGURES_HELP),
        ("edit_figures.slint", EDIT_FIGURES),
    ] {
        assert!(
            !source.contains("text: \"Where the light goes\""),
            "{name} writes the block's heading itself"
        );
    }
}

/// The part of `source` from `from` up to and with `to`.
fn passage<'a>(source: &'a str, from: &str, to: &str) -> &'a str {
    let start = source.find(from).expect(from);
    let length = source[start..].find(to).expect(to) + to.len();
    &source[start..start + length]
}

/// The browser's texts about the read-out and the card spell "color", keep out the words
/// the house rules bar from a shown text and name no other product.
///
/// Fails on such a word in one of the three passages, or when a passage is gone.
#[test]
fn the_changed_texts_follow_the_house_rules() {
    let hud = include_str!("../src/metrics/hud.rs");
    let caption = include_str!("../../../crates/pleochroma-web-core/src/solve/optical/result.rs");
    for text in [
        passage(
            USER_GUIDE,
            "The read-out at the bottom left",
            "in both interfaces.",
        ),
        passage(hud, "const NO_LIGHT", "measure.\";"),
        passage(caption, ", map not", "loaded\")"),
    ] {
        let text = text.to_lowercase();
        for needle in [
            concat!("col", "our"),
            concat!("fluor", "esc"),
            concat!("uv ", "lamp"),
            concat!("gem", "ray"),
            concat!("gem cut ", "studio"),
            concat!("strick", "land"),
        ] {
            assert!(!text.contains(needle), "{needle:?} in {text:?}");
        }
    }
}

/// The HUD flags by the model's verdicts and compares no figure with a number of its own.
///
/// Fails when a tint compares the windowing or extinction figure in the view again.
#[test]
fn the_browser_card_holds_no_flag_literal() {
    for flagged in [
        "MetricsModel.windowing-flagged ? Theme.accent-ruby",
        "MetricsModel.extinction-flagged ? Theme.accent-amber",
    ] {
        assert_eq!(
            METRICS_HUD.matches(flagged).count(),
            2,
            "both layouts: {flagged}"
        );
    }
    for compared in ["windowing-pct >", "extinction-pct >"] {
        assert!(
            !METRICS_HUD.contains(compared),
            "the view compares {compared}"
        );
    }
}

/// Files with the given extension under `folder`, at any depth.
fn files_of(folder: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(folder).expect("a source folder reads");
    for entry in entries {
        let path = entry.expect("a folder entry reads").path();
        if path.is_dir() {
            files_of(&path, extension, out);
        } else if path.extension().is_some_and(|suffix| suffix == extension) {
            out.push(path);
        }
    }
}

/// The web toolbar names the switch and its help line like the desktop's Show menu, and
/// the web model carries the new field name.
///
/// Fails when a text goes back to "Preform", or when the old `show-preform` name returns.
#[test]
fn the_tint_switch_has_the_desktops_name_and_help_line_in_the_web_app() {
    assert!(TOOLBAR.contains(SWITCH_LABEL), "the label");
    assert!(TOOLBAR.contains(SWITCH_HELP), "the help line");
    assert!(
        !TOOLBAR.contains("show_preform") && !TOOLBAR.contains("show-preform"),
        "the old field name"
    );
    assert!(TOOLBAR.contains("SolidModel.tint-preform"));
    assert!(MODEL.contains("property <bool> tint-preform"));
}

/// No web text of the switch promises to hide the preform faces.
///
/// Fails when "hide" or "hidden" appears on a line of the toolbar or the model that names it.
#[test]
fn no_web_text_of_the_tint_switch_promises_hiding() {
    for (file, source) in [("solid_toolbar", TOOLBAR), ("solid_model", MODEL)] {
        for line in source.lines().filter(|line| {
            let lower = line.to_lowercase();
            lower.contains("tint") && lower.contains("preform")
        }) {
            let lower = line.to_lowercase();
            assert!(
                !lower.contains("hide") && !lower.contains("hidden"),
                "{file}: a text promises hiding: {line}"
            );
        }
    }
}

/// The `stale` flag is gone from the web Solid model and its toolbars.
///
/// Fails when a `stale` property or a read of `SolidModel.stale` returns.
#[test]
fn the_web_solid_view_has_no_stale_flag() {
    assert!(!MODEL.contains("property <bool> stale"));
    assert!(!TOOLBAR.contains("SolidModel.stale"));
    assert!(!DIAGRAM_TOOLBAR.contains("SolidModel.stale"));
}

const RENDER_VIEW: &str = include_str!("../ui/views/render.slint");
const APP_MODEL: &str = include_str!("../ui/models/app_model.slint");
const PUSH: &str = include_str!("../src/app/push.rs");

/// The orbit drag's stops are the value Rust pushes from `FACE_UP_PITCH`, and
/// no Slint file holds a number for them. The page tests (`page::camera_pitch`) drive the
/// drag itself.
///
/// Fails when the drag clamps with a literal, when the property starts above 0 (a missing
/// push would not show) or when the push takes another value.
#[test]
fn the_orbit_drag_takes_its_limit_from_rust() {
    assert!(RENDER_VIEW.contains(
        "AppModel.pitch = Math.max(-AppModel.pitch-limit, \
         Math.min(AppModel.pitch-limit, AppModel.pitch));"
    ));
    assert!(!RENDER_VIEW.contains("1.48"), "the old stop");
    assert!(APP_MODEL.contains("in property <float> pitch-limit: 0;"));
    assert!(PUSH.contains("model.set_pitch_limit(FACE_UP_PITCH);"));
    assert!(PUSH.contains("use pleochroma::optics::raytracer::camera::FACE_UP_PITCH;"));
}

const CURVE_SECTION: &str = include_str!("../ui/editor/material_editor/rindex_curve.slint");
const MATERIAL_EDITOR: &str = include_str!("../ui/editor/material_editor.slint");

/// The browser's Refractive Index Curve section draws the desktop's texts: the Simple and
/// Coefficients switch, the readout captions, the curve's wavelength labels, and its model
/// labels and formula line come from the editor crate's model properties.
///
/// Fails when a text, caption or binding of the section changes or disappears.
#[test]
fn the_browser_refractive_index_curve_section_has_the_desktop_texts() {
    for text in [
        "Refractive Index Curve:",
        "labels: [\"Simple\", \"Coefficients\"]",
        "GuideModel.shows-advanced() || root.mode == 1",
        "text: \"Model\";",
        "text: \"Copy From\";",
        "text: \"nd\";",
        "text: \"nF\";",
        "text: \"nC\";",
        "text: \"\\u{394}nF\\u{2212}C\";",
        "text: \"Abbe Number\";",
        "text: \"380 nm\";",
        "text: \"Wavelength\";",
        "text: \"780 nm\";",
        "commands: root.curve;",
        "viewbox-width: 100;",
        "viewbox-height: 100;",
    ] {
        assert!(CURVE_SECTION.contains(text), "{text}");
    }
    assert!(CURVE_SECTION.contains("model: root.kind-options;"));
    assert!(CURVE_SECTION.contains("text: root.formula;"));
    assert!(
        !CURVE_SECTION.contains("Sellmeier, 3 Terms"),
        "the model labels come from the editor crate"
    );
    assert!(MATERIAL_EDITOR.contains("mode <=> MaterialEditorModel.disp-mode;"));
    assert!(MATERIAL_EDITOR.contains("if MaterialEditorModel.disp-mode == 0 : OpticsSlider"));
}

const AXIS_CURVES: &str = include_str!("../ui/editor/material_editor/per_axis_curves.slint");

/// The browser's Per-Axis Curves section draws the desktop's labels and condition: the Simple
/// and Curves switch, "Curve For", "Model", and the ray names, the uniaxial ray and the biaxial
/// note come from the editor crate's model properties through `PerAxisCurvesModel`.
///
/// Fails when a label, the shown condition or a binding of the section changes or disappears.
#[test]
fn the_browser_per_axis_curves_section_has_the_desktop_texts() {
    for text in [
        "text: \"Per-Axis Curves:\";",
        "labels: [\"Simple\", \"Curves\"]",
        "root.character-index != 0",
        "GuideModel.shows-advanced() || PerAxisCurvesModel.mode == 1",
        "text: \"Curve For\";",
        "text: PerAxisCurvesModel.extraordinary-ray;",
        "model: PerAxisCurvesModel.curve-for-options;",
        "text: \"Model\";",
        "model: PerAxisCurvesModel.kind-options;",
        "text: PerAxisCurvesModel.readout;",
        "if root.biaxial && !PerAxisCurvesModel.usable : Text",
        "text: PerAxisCurvesModel.biaxial-note;",
        "text: PerAxisCurvesModel.model-error;",
    ] {
        assert!(AXIS_CURVES.contains(text), "{text}");
    }
    for copied in [
        "Alpha Ray (Lowest Index)",
        "Gamma Ray (Highest Index)",
        "Extraordinary Ray",
        "Sellmeier, 3 Terms",
        "A biaxial stone needs both",
    ] {
        assert!(
            !AXIS_CURVES.contains(copied),
            "the text {copied:?} comes from the editor crate"
        );
    }
    assert!(!MATERIAL_EDITOR.contains("PerAxisCurvesModel"));
    assert!(MATERIAL_EDITOR.contains("PerAxisCurves {"));
    assert!(
        MATERIAL_EDITOR.contains("character-index: MaterialEditorModel.optical-character-index;")
    );
}

const COLOR_PATTERN_SECTION: &str =
    include_str!("../ui/editor/material_editor/color_pattern_section.slint");

/// The browser's Color Pattern section draws the desktop's texts and conditions: the caption,
/// the Add, Edit and Remove Pattern buttons, the built-in and color-first notes, the open-window
/// note, the relative checkbox with its note and the traced-views line, with the guide outline
/// around Add Pattern and the buttons gated by the Color Pattern window, the guide lock and a
/// name that was changed but not saved, which has its own note.
///
/// Fails when a literal, the outline target or a condition of the section changes or vanishes.
#[test]
fn the_browser_color_pattern_section_has_the_desktop_texts() {
    for text in [
        "text: \"Color Pattern\";",
        "text: \"Add Pattern...\";",
        "text: \"Edit Pattern...\";",
        "text: \"Remove Pattern\";",
        "text: \"Built-in pattern. Save the material under a new name to change it.\";",
        "text: \"Pick a color for this material first.\";",
        "text: \"The Color Pattern window is open. Close it to go on with this material.\";",
        "text: \"Zone Geometry Relative to Stone Size\";",
        "text: \"Ticked, the zones grow and shrink with the girdle width. Unticked, they keep their size in millimeters.\";",
        "text: \"Patterns show in the Path-Traced and Ray-Traced views.\";",
        "hint: \"Open the Color Pattern editor to give this material zones of\\ndifferent colors, such as a watermelon tourmaline.\";",
        "hint: \"Open the Color Pattern editor for this material.\";",
        "hint: \"Take the zones away. The material keeps its base color.\";",
        "GuideModel.highlight-target == \"pattern_add_button\"",
        "enabled: !ColorPatternModel.open && !ColorPatternSectionModel.renamed && GuideModel.allows-design-settings();",
        "text: \"The name was changed. Save the material, or restore its name, to change its pattern.\";",
        "checked <=> ColorPatternSectionModel.relative-to-stone;",
        "if ColorPatternModel.open: Text {",
        "if ColorPatternSectionModel.show-relative: VerticalLayout {",
        "if ColorPatternSectionModel.state != 3: Text {",
        "for swatch in ColorPatternSectionModel.swatches: PatternSwatch { color_a: swatch; }",
    ] {
        assert!(COLOR_PATTERN_SECTION.contains(text), "{text}");
    }
    assert!(
        MATERIAL_EDITOR.contains("if ColorPatternSectionModel.state != 4: ColorPatternSection {}"),
        "the dialog mounts the section in the Color Pattern slot while the state is not hidden"
    );
}

/// No figure text of the browser says that light is lost inside the stone, names a limit
/// of ten bounces or words a figure as the earlier figure model did.
///
/// Fails on one of the needles of the desktop's scan in one of the six files.
#[test]
fn no_browser_text_says_light_is_lost_inside() {
    for (name, source) in [
        (
            "compare_metrics_strip.slint",
            include_str!("../ui/components/compare_metrics_strip.slint"),
        ),
        ("figures_help.slint", FIGURES_HELP),
        (
            "optical_panel.slint",
            include_str!("../ui/components/optical_panel.slint"),
        ),
        ("tilt_dialog.slint", TILT_DIALOG),
        ("edit_figures.slint", EDIT_FIGURES),
        ("user_guide_dialog.slint", USER_GUIDE),
    ] {
        let source = source.to_lowercase();
        for needle in [
            concat!("lost ", "inside"),
            concat!("tir ", "leakage"),
            concat!("(shad", "ows)"),
            concat!("ten-", "bounce"),
            concat!("10 ", "bounces"),
            concat!("trapped ", "or lost"),
        ] {
            assert!(!source.contains(needle), "{name} says {needle:?}");
        }
    }
}

/// The browser ends a handle drag by the shared rule, not by a list of callbacks of its own.
#[test]
fn the_browser_ends_a_handle_drag_by_the_shared_rule() {
    let act = include_str!("../src/editor/color_pattern/mod.rs");
    assert!(act.contains("action.keeps_drag()"));
    let callbacks = include_str!("../src/editor/color_pattern/callbacks.rs");
    assert!(!callbacks.contains("open.drag"));
}

mod text_facts {
    mod compare_layout;
    mod font_facts;
    mod pattern_gallery;
    mod render_delivery;
}
