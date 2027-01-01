//! Text facts of the manual and the docs, second part. A test here compares sentences of the
//! manual and the docs with constants, expressions and messages of the code, or with what the
//! core crate answers. Sources are read without their comments, and every run of white space is
//! one space.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_core::{
    ConstraintTier, Design, OptimizeOptions, PreformSpec, ScheduleMeta, TierTarget,
    free_tier_indices_with,
};
use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_rules::{SlintBinding, SlintTree, flat, protocol_numbers};

/// The whole text of the document at `path` (relative to the app), as one line.
fn text(path: &str) -> String {
    Page::open(path).flat().to_owned()
}

/// The code and strings of the source at `path` (relative to the app), without comments, as one
/// line.
fn code(path: &str) -> String {
    flat(&app_source::source(path).code_and_strings())
}

/// A comment of a source cannot stand in for its code.
#[test]
fn a_comment_cannot_answer_for_the_code() {
    let path = "src/bridge/export_thread/remote/final_image.rs";
    let read = code(path);
    let raw = flat(&app_source::read(path));
    assert!(read.contains("final_picture_follow_up"));
    assert!(!read.contains("fails under `RemoteOnly`"));
    assert!(raw.contains("final_picture_follow_up"));
    assert!(raw.contains("fails under `RemoteOnly`"));
}

/// The Retarget text names the angle limits the code holds (1 and 89.5 degrees for Shift, 89.5
/// for Optimize).
///
/// Fails on "never goes steeper than 89 degrees".
#[test]
fn the_retarget_text_names_the_angle_limits_of_the_code() {
    let hints = code("../../crates/pleochroma-cut-core/src/optics_hints.rs");
    assert!(hints.contains("MIN_RETARGET_ANGLE_DEG: f64 = 1.0;"));
    assert!(hints.contains("MAX_RETARGET_ANGLE_DEG: f64 = 89.5;"));
    let candidate = code("../../crates/pleochroma-cut-core/src/optimize/candidate.rs");
    assert!(candidate.contains("MAX_SAFE_CANDIDATE_ANGLE_DEG: f64 = 89.5;"));
    let chapter = Page::topic("35-retargeting-a-design");
    assert!(!chapter.contains("never goes steeper than 89 degrees"));
    assert!(chapter.contains("never goes steeper than 89.5 degrees"));
    assert!(chapter.contains("held between 1 and 89.5 degrees"));
}

/// Optimize moves free tiers, and pinned ones only with Vary Anchored Tiers: which tiers it may
/// turn is asked of the core crate.
///
/// Fails on "Optimize can only move free tiers".
#[test]
fn the_optimize_text_names_the_pinned_tier_opt_in_and_its_limits() {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.ensure_tier_ids();
    let lower = 6;
    let id = design.tier_ids[lower];
    design.tier_targets.insert(id, TierTarget::DepthMm(2.2));
    let mut options = OptimizeOptions::default();
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
    options.vary_anchored = true;
    assert_eq!(free_tier_indices_with(&design, &options), [lower]);
    options.only_tiers = Some([2].into());
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
    options.only_tiers = None;
    let relation = design
        .parse_relation("[Pavilion Main] + 1.5")
        .expect("a valid relation");
    design.tier_relations.insert(id, relation);
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);

    let loading = text("docs/manual/03-loading-and-tier-list.md");
    assert!(!loading.contains("can only move free tiers"));
    assert!(loading.contains("unless you tick **Vary Anchored Tiers**"));
    let deep = text("docs/manual/08-deep-solve-optimize-adopt.md");
    assert!(
        deep.contains("stay locked, a tier that follows a relation keeps its relation-owned angle")
    );
    assert!(deep.contains("The table and the culet are never turned."));
    assert!(deep.contains("With Vary Anchored Tiers on, their depth can follow the meets."));
}

/// The source of the one tooltip of a figures card: the text of the `Tooltip` that starts with
/// "Click to copy these figures.".
fn card_tooltip(source: &str) -> &str {
    let start = source
        .find("Click to copy these figures.")
        .expect("the card's copy tooltip");
    let tail = &source[start..];
    let end = tail.find("\")").expect("the end of the tooltip");
    &tail[..end]
}

/// The figures card follows the camera; its Zones shares do not depend
/// on the lighting (the card's own tooltip says so).
///
/// Fails on "follow the camera pose and the lighting you chose" and on a tooltip that says the
/// zones stay overhead.
#[test]
fn the_figures_card_text_matches_what_the_card_says_of_itself() {
    let card = code("ui/components/gem_viewport/live_figures.slint");
    let tooltip = card_tooltip(&card);
    assert!(tooltip.contains("They do not depend on the lighting."));
    assert!(!tooltip.contains("stay overhead"));
    let chapter = text("docs/manual/05-solving.md");
    assert!(!chapter.contains("follow the camera pose and the lighting you chose"));
    assert!(chapter.contains("the Zones shares do not depend on the lighting"));
}

/// The six figure sentences of the two cards, each after its figure's name in bold, as the
/// Slint source writes them.
const FIGURE_SENTENCES: [&str; 6] = [
    "**Brilliance**: Light that comes back through the stone to your eye. 100 % is a sheet of white paper in the same light.",
    "**Fire**: Light that comes back able to show a spectral color under a small lamp.",
    r"**Scintillation**: How much a spot of the face changes between bright and dark when the stone rocks by 3\u{b0}.",
    "**Windowing**: Part of the face that is see-through: most of its light leaves through the pavilion.",
    "**Extinction**: Part of the face that reads dark and is not a window.",
    "**Contrast**: How strongly neighboring spots differ in lightness, 0 to 100. Not a grade.",
];

/// The zone sentence of the view card's tooltip.
const ZONE_SENTENCE: &str = r"**Zones (ASET-style)**: where the strongest light of each spot of the face comes from, as in the Contrast view: Red 45-75\u{b0} above the plane across your line of sight, Green 0-45\u{b0}, Blue 75-90\u{b0} (where your head is), Dark through the pavilion, from below that plane, or not followed to an exit. They do not depend on the lighting. See the glossary.";

/// The two cards explain the figures with the final sentences.
///
/// Fails when a sentence is missing from a card's tooltip or an earlier wording stays; a
/// sentence in a comment does not count.
#[test]
fn the_card_tooltips_have_their_exact_wording() {
    let view = code("ui/components/gem_viewport/live_figures.slint");
    let editor = code("ui/components/solid_viewport/edit_figures.slint");
    let view = card_tooltip(&view);
    let editor = card_tooltip(&editor);
    for sentence in FIGURE_SENTENCES {
        assert!(view.contains(sentence), "view card: {sentence}");
        assert!(editor.contains(sentence), "editor card: {sentence}");
    }
    assert!(view.contains(ZONE_SENTENCE));
    for tooltip in [view, editor] {
        assert!(tooltip.contains(r"is not a window.\{root.extinction_note}"));
        for earlier in [
            "girdle plane",
            "stay overhead",
            "lost inside",
            "shadow is broken up",
        ] {
            assert!(!tooltip.contains(earlier), "{earlier}");
        }
    }
}

/// Fails when the tooltip of the editor's card names the Baseline itself instead of taking the
/// sentences from `change_note`, or the changes and the sentences part ways.
#[test]
fn the_tooltip_takes_the_sentences_from_one_place() {
    let source = app_source::source("ui/components/solid_viewport/edit_figures.slint");
    let tree = SlintTree::new(&source);
    let all: Vec<SlintBinding> = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .collect();
    let tip = all
        .iter()
        .filter(|binding| binding.name == "tip")
        .map(|binding| flat(&binding.value))
        .find(|value| value.contains("@markdown"))
        .expect("the card declares its tooltip");
    assert!(tip.contains(r"Not a grade.\{root.change_note} See the glossary."), "{tip}");
    assert!(!tip.contains("Baseline"), "{tip}");
    let shown = all
        .iter()
        .filter(|binding| binding.name == "show-deltas" && binding.value == "root.compared")
        .count();
    assert_eq!(shown, 2);
    assert_eq!(source.code().matches("BaselineModel.card_compared").count(), 1);
}

/// The value bound to `name` among `bindings`.
fn bound<'a>(bindings: &'a [SlintBinding], name: &str) -> Option<&'a str> {
    bindings
        .iter()
        .find(|binding| binding.name == name)
        .map(|binding| binding.value.as_str())
}

/// Fails when the CENTER card borrows the tip of the other card, its own tip leaves out one of
/// its rows, or the flag and the tip name different limits.
#[test]
fn every_figure_of_the_center_card_is_explained_in_its_tooltip() {
    let tree = SlintTree::new(&app_source::source(
        "ui/components/gem_viewport/live_figures.slint",
    ));
    let mut center_tips = Vec::new();
    let mut other_tips = Vec::new();
    let mut all = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        let bindings = tree.bindings(id);
        if block.kind == "KitFigures" {
            let tip = bound(&bindings, "tip").expect("a card binds its tip");
            if bound(&bindings, "title") == Some("\"CENTER\"") {
                center_tips.push(tip.to_owned());
            } else {
                other_tips.push(tip.to_owned());
            }
        }
        all.extend(bindings);
    }
    assert_eq!(center_tips, ["root.center_tip"]);
    assert_eq!(other_tips, ["root.tip", "root.tip"]);

    let list = bound(&all, "center-list").expect("the rows of the CENTER card");
    let tip = bound(&all, "center-tip").expect("the tip of the CENTER card");
    let names: Vec<&str> = list
        .split("fig(\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(names, ["Reflection", "Static", "Light mix"]);
    for name in names {
        assert!(tip.contains(&format!("**{name}**")), "{name}");
    }
    assert!(list.contains("ViewportModel.center_reflection_pct > root.reflection_limit"));
    assert!(tip.contains(r"\{root.reflection_limit} %"));
    assert_eq!(bound(&all, "reflection-limit"), Some("20.0"));
}

/// The planner shows its layouts when the run is done, and counts them
/// while it runs.
///
/// Fails on "the layouts found so far appear in the Layouts tab as they come in".
#[test]
fn the_planner_text_says_layouts_appear_when_the_plan_has_finished() {
    let run = code("src/gui/rough_plan/run/mod.rs");
    assert!(
        run.contains("let end = results::show_run(host, *plan, rendered); end_run(host, end);")
    );
    let chapter = Page::topic("24-planning-results#planning");
    assert!(!chapter.contains("as they come in"));
    assert!(
        chapter.contains("appear in the Layouts tab when the plan has finished, not one by one")
    );
}

/// The wizard needs an accepted alignment, also of a modeled block, and
/// the calibration check says to align it first.
///
/// Fails on "The mesh must be a scan".
#[test]
fn the_color_wizard_text_asks_for_an_accepted_alignment_not_a_scan() {
    let chapter = text("docs/alpha/rough-color-from-photos.md");
    assert!(!chapter.contains("The mesh must be a scan."));
    assert!(chapter.contains("its accepted alignment to the rig"));
    assert!(chapter.contains("until the alignment is accepted"));
}

/// A settings file that cannot be backed up stays in place with saving
/// paused; the manual names the states the load outcome has.
///
/// Fails on "nothing you do in the app can corrupt your settings file".
#[test]
fn the_settings_recovery_text_names_the_failed_backup_state() {
    let recovery = code("src/settings/store/recovery.rs");
    assert!(recovery.contains("PreservedCorruption { backup: PathBuf }"));
    assert!(recovery.contains("Corrupt { backup_error: String }"));
    assert!(recovery.contains("matches!(self, Self::New | Self::Loaded)"));
    let chapter = text("docs/manual/01-getting-started.md");
    assert!(!chapter.contains("nothing you do in the app can corrupt your settings file"));
    assert!(!chapter.contains("quietly falls back"));
    assert!(chapter.contains("saving stays paused for the session with a recovery notice"));
}

/// The manual says what the name of a recovery file carries; the name itself is tested beside
/// the autosave module.
///
/// Fails on "`<design-name-or-"untitled">.autosave.psdd`".
#[test]
fn the_autosave_text_matches_the_recovery_file_name() {
    let chapter = text("docs/manual/11-saving-and-file-formats.md");
    assert!(!chapter.contains("<design-name-or-\"untitled\">"));
    assert!(chapter.contains("whose name carries the design's id, its session and its revision"));
}

/// Cutting mode has a Tab cycle of its own, and the accessibility
/// chapter does not claim it keeps Tab out.
///
/// Fails on "keeps Tab out on purpose".
#[test]
fn the_keyboard_text_describes_the_cutting_mode_tab_cycle() {
    let model = code("ui/models/cutting_mode.slint");
    assert!(model.contains("text == Key.Tab { root.cycle_focus(1);"));
    assert!(model.contains("text == Key.Backtab { root.cycle_focus(-1);"));
    let chapter = text("docs/manual/17-preferences-and-accessibility.md");
    assert!(!chapter.contains("keeps Tab out on purpose"));
    assert!(chapter.contains("Tab and Shift+Tab move a ring of its own"));
    assert!(!chapter.contains("Every button, switch, list and field of the dialogs"));
}

/// The lists that take Up and Down are the ones whose key handlers
/// exist (manual contents, Retarget options, angle table, command palette), the tutorial
/// browser has no such list (its search box takes the keyboard), and the turnable pictures
/// zoom with + and - and reset with Home.
///
/// Fails on "(the tutorial browser, Retarget's options" as an Up/Down list.
#[test]
fn the_keyboard_text_lists_only_the_lists_that_take_up_and_down() {
    for path in [
        "ui/components/scroll_keys.slint",
        "ui/components/command_palette.slint",
        "ui/components/retarget_dialog/optimize_section.slint",
        "ui/components/sweep_dialog/sweep_table.slint",
    ] {
        let file = code(path);
        assert!(
            file.contains("Key.DownArrow") && file.contains("Key.UpArrow"),
            "{path}"
        );
    }
    let tutorials = code("ui/components/tutorial_browser.slint");
    assert!(tutorials.contains("search := LineEdit { init => { self.focus(); }"));
    assert!(!tutorials.contains("Key.DownArrow"));
    for path in [
        "ui/components/compare_view.slint",
        "ui/components/rough_planner/fit_view.slint",
    ] {
        let file = code(path);
        assert!(
            file.contains(r#"event.text == "+""#) && file.contains("Key.Home"),
            "{path}"
        );
    }
    let chapter = text("docs/manual/17-preferences-and-accessibility.md");
    assert!(!chapter.contains("(the tutorial browser, Retarget's options"));
    assert!(chapter.contains(
        "**Lists.** Retarget's candidates, the angle table and the manual's contents are one Tab \
         stop each; Up and Down move through them."
    ));
    assert!(chapter.contains("The tutorial browser opens with the keyboard in its search box"));
}

/// The Final Picture rules by mode come from the controls the app shows.
///
/// Fails on "your own CPU/GPU sit that image out" for every Final Picture use.
#[test]
fn the_final_picture_text_matches_the_controls() {
    let toggle = code("ui/components/settings_dialog/live_compute_picker.slint");
    assert!(toggle.contains("Final-Picture Exports: This Machine Renders a Share Too"));
    let setup = text("docs/manual/10-remote-worker-setup.md");
    assert!(setup.contains("Final-Picture Exports: This Machine Renders a Share Too"));
    assert!(setup.contains("What your own computer does, by transfer and compute choice"));
    let limits = text("docs/manual/12-troubleshooting-and-limitations.md");
    assert!(
        limits.contains("in the live view.** There the coordinator renders the whole settled image")
    );
}

/// The pickers of the transfer are offered as the table says: the live Transfer row is hidden
/// for Local Only, and so is the export's. The cells that name what an export does are tested
/// beside the transfer rule.
///
/// Fails when a table cell promises another rule.
#[test]
fn the_transfer_matrix_cells_come_from_the_code() {
    let picker = code("ui/components/settings_dialog/live_compute_picker.slint");
    assert!(picker.contains("if root.configured && SettingsModel.live_compute_target_index != 0:"));
    let export = code("ui/components/export_dialog/compute_and_bounces.slint");
    assert!(export.contains("if ExportModel.effective_compute_target != 0:"));
    assert!(export.contains(r#"text: "Final Picture Only""#));
    let setup = text("docs/manual/10-remote-worker-setup.md");
    assert!(setup.contains("| **Final Picture (Denoised)**, live view | not offered (no coordinator) |"));
    assert!(setup.contains("the coordinator alone; if the final picture fails, the export fails |"));
    assert!(setup.contains(
        "an HDR map that cannot be sent to the coordinator is rendered with full data on this computer"
    ));
}

/// With Remote Only a still or a video export sends the lost part again and then fails,
/// while the live view goes on rendering on this computer.
///
/// Fails on "there is no local fallback, and the export or preview simply fails".
#[test]
fn the_remote_only_fallback_text_separates_the_live_view_from_exports() {
    let rendering = text("docs/manual/09-rendering-and-export.md");
    assert!(
        !rendering.contains("there is no local fallback, and the export or preview simply fails")
    );
    assert!(rendering.contains("the live view and a still or video export differ."));
    assert!(rendering.contains("A still or a video sends the lost part again"));
    let setup = text("docs/manual/10-remote-worker-setup.md");
    assert!(
        !setup.contains("there is no local fallback \u{2014} the render or export simply fails")
    );
    assert!(setup.contains("A still or a video sends the lost part again"));
}

/// The live handoff runs on the orchestrator's 100 ms poll and 250 ms
/// pose-settle debounce (about a quarter of a second after you stop moving), while the 600 ms
/// debounce only re-dispatches a scene or settings change while the image is settled.
///
/// Fails on "about six-tenths of a second of no input" for the handoff.
#[test]
fn the_handoff_text_names_the_pose_settle_and_the_edit_debounce() {
    let poll = app_source::parts_text("src/gui/remote/orchestrator/tick/poll.rs");
    assert!(poll.contains("const POSE_SETTLE_DEBOUNCE: Duration = Duration::from_millis(250);"));
    assert!(poll.contains("const POLL_INTERVAL_MS: u64 = 100;"));
    assert!(poll.contains("const SETTLE_DEBOUNCE: Duration = Duration::from_millis(600);"));
    let rendering = text("docs/manual/09-rendering-and-export.md");
    assert!(!rendering.contains("six-tenths of a second"));
    assert!(rendering.contains("about a quarter of a second of no input"));
    assert!(rendering.contains("polls the pose every 100 ms"));
    assert!(rendering.contains("250 ms pose-settle debounce"));
    assert!(rendering.contains("unchanged for 600 ms"));
}

/// A still and its legend are published as a pair under one number,
/// without replacing a file; an import settles a name against its numbered family. The docs say so.
///
/// Fails when the docs promise another naming rule.
#[test]
fn the_naming_text_matches_publication_and_import() {
    let publication = code("src/bridge/export_thread/publication.rs");
    assert!(publication.contains("name.push(format!(\" ({suffix})\"));"));
    let jobs = text("docs/manual/23-render-jobs.md");
    assert!(jobs.contains("`stone (2).png` and `stone (2).optical.txt`"));
    assert!(jobs.contains("A picture is never written over an existing file"));
    let export = text("docs/export.md");
    assert!(export.contains("the first free numbered name"));
}

/// The custom picture size is 16 to 8192 pixels per side, a video 128 to
/// 8192, as the constants say.
///
/// Fails when a doc names another range.
#[test]
fn the_dimension_text_matches_the_export_limits() {
    let sizes = code("src/settings/model/output_settings.rs");
    assert!(sizes.contains("pub const MIN_EXPORT_DIM: u32 = 16;"));
    assert!(sizes.contains("pub const MAX_EXPORT_DIM: u32 = 8192;"));
    assert!(sizes.contains("pub const MIN_VIDEO_DIM: u32 = 128;"));
    assert!(text("docs/export.md").contains("(16..8192 px per side)"));
    assert!(text("docs/settings.md").contains("Custom video dimensions range from 128 to 8192"));
}

/// No chapter of the manual names a protocol number, the current one included; chapter 10 says
/// that both sides must speak the same protocol and that a mismatch names both versions. Job
/// formats are a separate, documented ladder.
#[test]
fn no_manual_page_hard_codes_a_protocol_version() {
    let hits: Vec<String> = manual::CHAPTERS
        .iter()
        .flat_map(|chapter| {
            protocol_numbers(chapter.source)
                .into_iter()
                .map(move |number| format!("{}: {number}", chapter.stem))
        })
        .collect();
    assert_eq!(hits, [] as [String; 0]);
    let pages = manual::CHAPTERS.len();
    assert!(pages > 20, "the manual chapters were read ({pages})");
    let setup = text("docs/manual/10-remote-worker-setup.md");
    assert!(setup.contains(
        "a worker of another protocol version is refused with a message naming both versions"
    ));
}

/// One export runs at a time in a window, a job rendering in another
/// window stays with it, and no chapter says a dialog export renders beside a queue job.
///
/// Fails on "can render at the same time as a queued job" in chapter 23.
#[test]
fn the_queue_text_names_one_export_per_window_and_the_job_held_elsewhere() {
    let controller = code("src/gui/render_jobs/controller.rs");
    assert!(controller.contains("Another Pleochroma window is rendering this job"));
    let jobs = text("docs/manual/23-render-jobs.md");
    assert!(!jobs.contains("at the same time as a queued job"));
    assert!(jobs.contains("One export runs at a time in a window"));
    assert!(jobs.contains("Another Pleochroma window is rendering this job"));
    assert!(
        !text("docs/manual/12-troubleshooting-and-limitations.md")
            .contains("render beside a queued job")
    );
}

/// The import docs name the pairing in any letter case, the `.asc` over `.gem` over `.gcs`
/// collapse with its "Left out" line and the invalid design file line.
///
/// Fails when the docs stop naming one of these rules.
#[test]
fn the_import_text_names_pairing_collapse_and_left_out() {
    let summary = code("src/gui/library/local/import/report/summary.rs");
    assert!(summary.contains("\" Left out: {}.\""));
    let export = text("docs/export.md");
    assert!(export.contains("(any letter case, `Gem.Asc` and `Gem.PSDD`)"));
    assert!(export.contains("`.asc` is imported first in preference to `.gem`, then `.gcs`"));
    assert!(export.contains("lists the others under \"Left out\""));
    assert!(export.contains("A `.psdd` that is not a valid design file is not attached"));
}

