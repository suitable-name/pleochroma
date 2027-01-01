//! Facts of the chapters 11 to 14 that the chapters on saving, settings and tilt curves state.

use pleochroma::geometry::meet_solver::{Block, MAX_PLANES};
use pleochroma_cut_core::MissingAnchor;
use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_rules::{SlintTree, values_after};

/// The section of chapter 11 about the recovery file.
fn autosave_section() -> String {
    Page::topic("11-saving-and-file-formats#autosave-and-recovery")
}

/// Chapter 11 says for each system which window a second file opens in.
#[test]
fn the_manual_says_which_window_a_second_file_opens_in() {
    let section = pleochroma_rules::flat(&Page::topic(
        "11-saving-and-file-formats#opening-a-design",
    ));
    for said in [
        "On Windows and Linux each launch opens its own window",
        "On a Mac the design opens in the window that is open, after the question about \
         unsaved changes.",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
}

/// Chapter 13 says what the traced picture and the edges over it show while a facet is
/// sliced.
#[test]
fn the_manual_describes_the_edges_of_a_slice() {
    let section = Page::topic("13-solid-inspection-view#slicing-a-new-facet-with-the-mouse");
    assert!(
        section.contains("The edges over it are those of the stone with the facet"),
        "{section}"
    );
    assert!(!section.contains("shows only as its handles"), "{section}");
}

/// Old curves have one action, and the chapter names no other prompt.
#[test]
fn the_manual_offers_recompute_for_old_curves_and_no_other_prompt() {
    let text = pleochroma_rules::flat(&Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#stale-results",
    ));
    assert!(
        text.contains("Click **Recompute** to sweep the curves again for the current stone and material."),
        "{text}"
    );
    assert!(!text.contains("rendered with a different material"), "{text}");
}

/// The header's export button and chapter 11 say the same, and both cases are named.
#[test]
fn the_export_hint_names_the_rebuilt_file() {
    const HINT: &str = "Save this design as an .asc file: the original from the library when it \
                        has one, else a file rebuilt from its cutting instructions. Edits in the \
                        editor are not in it.";
    let actions = app_source::source("ui/components/detail_header_actions.slint");
    let tree = SlintTree::new(&actions);
    let hint = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "HeaderAction")
        .map(|id| tree.bindings(id))
        .find(|bindings| {
            bindings
                .iter()
                .any(|binding| binding.name == "label" && binding.value.contains("\"Export .asc\""))
        })
        .and_then(|bindings| bindings.into_iter().find(|binding| binding.name == "hint"))
        .expect("the export button has a hint");
    assert!(hint.value.contains(&format!("\"{HINT}\"")), "{}", hint.value);
    let chapter = Page::topic("11-saving-and-file-formats");
    assert!(chapter.contains(HINT), "{chapter}");
    assert!(!chapter.contains("the original file stored in the catalog, not your edits"));
    for path in [
        "ui/components/detail_header_actions.slint",
        "ui/components/diagram_list.slint",
        "ui/components/cutting_mode/cutting_mode_screen.slint",
    ] {
        for literal in app_source::source(path).literals() {
            assert!(!literal.text.contains("(s)"), "{path}: {}", literal.text);
        }
    }
}

/// The row on a library that answers late uses the words of the banner, and the settings
/// document agrees.
#[test]
fn the_manual_explains_a_library_that_answers_late() {
    const OPENING: &str = "Opening the design library at";
    let chapter = app_source::read("docs/manual/12-troubleshooting-and-limitations.md");
    let start = format!("| The window opens with \"{OPENING}");
    let rows: Vec<&str> = chapter
        .lines()
        .filter(|line| line.starts_with(&start))
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let buttons = ["Use Temporary Library", "Retry Original Library"];
    for button in buttons {
        assert!(rows[0].contains(&format!("**{button}**")), "{button}");
    }
    let session = app_source::source("src/gui/main_window/library_session.rs");
    assert!(
        session
            .literals()
            .iter()
            .any(|literal| literal.text.starts_with(OPENING))
    );
    let banner = app_source::source("ui/components/app/library_session_banner.slint");
    for button in buttons {
        assert!(
            banner.literals().iter().any(|literal| literal.text == button),
            "{button}"
        );
    }
    let settings = app_source::read("docs/settings.md");
    let section = settings
        .split("### Temporary Design Library")
        .nth(1)
        .and_then(|rest| rest.split("\n### ").next())
        .expect("the section on the temporary library")
        .replace('\n', " ");
    for said in [
        "cannot open, or has not answered yet,",
        "does not replace it; the banner says that a restart opens it.",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
}

/// Chapter 11 says what Export .asc does for a design of a remote library, and no text of the
/// library's code sends the reader to a tab that does not exist.
#[test]
fn the_manual_says_what_a_remote_export_can_do() {
    let section =
        Page::topic("11-saving-and-file-formats#export-asc-from-the-library");
    for said in ["design of a remote library", "grayed out"] {
        assert!(section.contains(said), "{said}: {section}");
    }
    for file in app_source::sources("src/gui/library/local", "rs") {
        for literal in file.literals() {
            assert!(!literal.text.contains("Attachments tab"), "{}", file.path());
        }
        for comment in file.comments() {
            assert!(!comment.text.contains("Attachments tab"), "{}", file.path());
        }
    }
}

/// The section of chapter 14 on the figures under the two pictures of a comparison.
fn comparison_figures() -> String {
    Page::topic("14-retarget-snapshot-compare-tilt-curves#the-numbers-under-the-pictures")
}

/// The manual, the desktop and the browser state the same first sentence under the figures.
#[test]
fn the_manual_quotes_the_footnote_of_the_comparison() {
    const FOOTNOTE: &str = "Table up under the grading tray, head shadow 16\u{b0}, each side in \
                            its own material.";
    let starts = |path: &str| {
        let file = app_source::source(path);
        assert!(!file.code().contains("pattern_state == 0"), "{path}");
        assert!(!file.code().contains("pattern-state == 0"), "{path}");
        file.literals()
            .into_iter()
            .map(|literal| literal.text)
            .filter(|text| text.starts_with("Table up under the grading tray"))
            .collect::<Vec<_>>()
    };
    assert_eq!(starts("ui/components/compare_metrics_strip.slint"), [FOOTNOTE]);
    assert_eq!(
        starts("../../apps/pleochroma-web/ui/components/compare_metrics_strip.slint"),
        [FOOTNOTE]
    );
    let topic = comparison_figures();
    assert!(topic.contains(FOOTNOTE), "{topic}");
}

/// The manual quotes the lines of the "Rate the Pattern" row as the program writes them.
#[test]
fn the_manual_names_the_states_of_the_rating() {
    let topic = comparison_figures();
    for quoted in ["\"Pattern: measuring\"", "\"Pattern: rating failed\""] {
        assert!(topic.contains(quoted), "{quoted}: {topic}");
    }
    assert!(!topic.contains("neither side has pattern figures"), "{topic}");
}

/// Chapter 12 names the message of a failed start and the file the code writes it to.
#[test]
fn the_manual_names_the_message_of_a_failed_start() {
    let file = app_source::source("src/crash_log.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.ends_with("-panic.log"))
        .expect("the crash log has a file name");
    let topic = Page::topic("12-troubleshooting-and-limitations#log-file");
    let claim = format!(
        "If the program cannot start, a message names the reason, and the same text is added \
         to `{file}`."
    );
    assert!(topic.contains(&claim), "{topic}");
}

/// Chapter 11 says when a recovery file goes.
#[test]
fn the_manual_says_when_a_recovery_file_goes() {
    let topic = autosave_section();
    for claim in [
        "within two minutes after you undo back to the saved state",
        "when you answer **Discard**",
        "removed once you have saved or discarded the recovered design",
    ] {
        assert!(topic.contains(claim), "{claim}: {topic}");
    }
    for stale in [
        "only ever cleared by a later successful save",
        "The moment you do Save for real",
    ] {
        assert!(!topic.contains(stale), "{stale}: {topic}");
    }
}

/// Chapter 11 states the interval of the autosave and no pause for a solve.
#[test]
fn the_manual_states_the_autosave_interval_and_no_pause_for_a_solve() {
    let code = app_source::source("src/gui/editor/native_io/autosave.rs");
    let seconds = values_after(
        code.text(),
        "const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(",
    );
    assert_eq!(seconds, ["120"]);
    let topic = autosave_section();
    assert!(topic.contains("every two minutes"), "{topic}");
    assert!(topic.contains("A running solve does not hold it up"), "{topic}");
    assert!(!topic.contains("while a background solve is in flight"), "{topic}");
}

/// Chapter 11 quotes the heading and the button of the question about a changed file.
#[test]
fn the_manual_says_that_save_asks_about_a_changed_file() {
    let topic = Page::topic("11-saving-and-file-formats#psdd--this-apps-own-native-format");
    assert!(topic.contains("\"File Changed on Disk\""), "{topic}");
    assert!(topic.contains("**Replace File**"), "{topic}");
    let literals = app_source::source("src/gui/editor/native_io/confirm.rs").literals();
    for text in ["File Changed on Disk", "Replace File"] {
        assert!(literals.iter().any(|literal| literal.text == text), "{text}");
    }
}

/// Chapter 11 says when a Save takes nothing from the design's library row.
#[test]
fn the_manual_says_when_save_leaves_the_library_out() {
    let topic = Page::topic(
        "11-saving-and-file-formats#what-a-psdd-file-carries-besides-the-design",
    );
    assert!(
        topic.contains(
            "Save leaves it out, says so, and writes the title, marks and files the design came with."
        ),
        "{topic}"
    );
}

/// Chapter 11 quotes the heading of the question about the backup.
#[test]
fn the_manual_names_the_question_about_the_backup() {
    let topic = Page::topic("11-saving-and-file-formats#psdd--this-apps-own-native-format");
    assert!(topic.contains("\"Replace the Backup Too?\""), "{topic}");
    let literals = app_source::source("src/gui/editor/native_io/confirm.rs").literals();
    assert!(
        literals
            .iter()
            .any(|literal| literal.text == "Replace the Backup Too?")
    );
}

/// Chapter 11 says which designs get a new id at each open, and which keep theirs.
#[test]
fn the_manual_says_which_designs_get_a_new_id() {
    let topic = Page::topic(
        "11-saving-and-file-formats#what-the-library-keeps-about-a-design-besides-the-file",
    );
    let point = topic
        .split(" - ")
        .find(|part| part.contains("get a new id each time"))
        .unwrap_or_else(|| panic!("no such point: {topic}"));
    assert!(point.contains("remote") && !point.contains("autosave"), "{point}");
    assert!(
        topic.contains("This holds for a recovered design too"),
        "{topic}"
    );
}

/// Chapter 11 quotes the advice of a draft and the solver's plane limit.
#[test]
fn the_manual_quotes_the_advice_of_a_draft() {
    let topic = Page::topic("11-saving-and-file-formats#psdd--this-apps-own-native-format");
    let advice = MissingAnchor::block_sentence(Block::Pavilion);
    assert!(topic.contains(&advice), "{topic}");
    let limit = format!("Bring it down to {MAX_PLANES} planes");
    assert_eq!(MAX_PLANES, 400);
    assert!(topic.contains(&limit), "{topic}");
    assert!(!topic.contains("Solve down to 400 planes"), "{topic}");
}

/// Chapter 11 says where the dialogs of Save and Export start.
#[test]
fn the_manual_names_the_folder_the_dialogs_start_in() {
    let section = Page::topic("11-saving-and-file-formats#where-exported-and-saved-files-go");
    for said in [
        "the folder you chose for pictures",
        "nothing is written there until you say so",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(
        !section.contains("relative to wherever you started the program"),
        "{section}"
    );
    let first = Page::topic("01-getting-started");
    assert!(!first.contains("wherever you launched the program"), "{first}");
}

/// Chapter 11 says that a Save through a symbolic link writes the file behind it.
#[test]
fn the_manual_says_that_a_linked_design_is_saved_behind_the_link() {
    let topic = Page::topic("11-saving-and-file-formats");
    assert!(
        topic.contains(
            "saved into the file the link leads to, with the backup beside that file; the link stays."
        ),
        "{topic}"
    );
}

/// Chapter 11 says what happens to the text of Edit as Text when the design changes under it.
#[test]
fn the_manual_says_that_the_text_follows_the_design() {
    let section = Page::topic("11-saving-and-file-formats#editing-the-instructions-as-text");
    assert!(
        section.contains(
            "a text you have not edited is written again. An edited text stays as it is"
        ),
        "{section}"
    );
}

/// Chapter 11 says what an Apply of an edited text does to the selected tier.
#[test]
fn the_manual_says_that_the_selected_tier_stays_selected() {
    let text = Page::topic("11-saving-and-file-formats#editing-the-instructions-as-text");
    assert!(
        text.contains("The selected tier stays selected, unless the text removed it."),
        "{text}"
    );
    assert!(!text.contains("no tier is selected"), "{text}");
}

/// Chapter 36 says that the date of a cutting sheet is read from the computer's clock, which the
/// sheet code reads in local time.
#[test]
fn the_manual_says_whose_clock_the_sheet_uses() {
    let topic = Page::topic("36-the-cutting-sheet");
    let point = topic
        .split(" - ")
        .find(|part| part.contains("October 2026"))
        .unwrap_or_else(|| panic!("no such point: {topic}"));
    assert!(point.contains("taken from your computer's clock"), "{point}");
    assert!(!point.contains("UTC"), "{point}");
    let sheet: Vec<_> = app_source::production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with("src/gui/editor/cut_sheet/"))
        .collect();
    assert!(!sheet.is_empty(), "no cutting sheet sources");
    for file in sheet {
        assert!(
            !file.code().contains("civil_from_unix_seconds"),
            "{}",
            file.path()
        );
    }
}

/// A file over the size limit is refused when it is loaded, so the note about a map that cannot
/// be sent has one cause.
#[test]
fn the_manual_names_the_one_cause_of_a_map_that_cannot_be_sent() {
    let trouble = Page::open("docs/manual/12-troubleshooting-and-limitations.md");
    let text = trouble.flat();
    assert!(
        text.contains("The loaded map has no source file the app could send. |"),
        "the row of the note is missing"
    );
    assert!(!text.contains("or the file is larger than 256 MiB"));

    let setup = Page::open("docs/manual/10-remote-worker-setup.md");
    for said in [
        "A map that was not loaded from a file is never sent;",
        "larger than 256 MiB is not loaded at all.",
    ] {
        assert!(setup.flat().contains(said), "{said}");
    }
    let remote = Page::open("docs/remote-rendering.md");
    for said in [
        "A map with no source file is never sent",
        "asset limit is refused when it is loaded",
    ] {
        assert!(remote.flat().contains(said), "{said}");
    }
}

/// Chapter 12 says what an entry of the panic log holds.
#[test]
fn the_manual_says_what_an_entry_holds() {
    let section = Page::topic("12-troubleshooting-and-limitations#log-file");
    for said in [
        "the time (UTC), the program's version, the message, the thread it happened on and a \
         full backtrace",
        "say when your problem happened",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
}

/// Chapter 13 says how the Diagram zooms, with the limit of the code.
#[test]
fn the_manual_says_how_the_diagram_zooms() {
    let page = Page::topic("13-solid-inspection-view#orbiting");
    let math = app_source::source("../../crates/pleochroma-ui-kit/ui/shared/diagram_math.slint");
    let limit = math
        .text()
        .split_once("function wheel_zoom(")
        .and_then(|(_, body)| body.split_once("min("))
        .and_then(|(_, rest)| rest.split_once(','))
        .map(|(limit, _)| limit);
    assert_eq!(limit, Some("6.0"));
    for said in [
        "scrolling up enlarges the diagram about the pointer, up to 6 times",
        "A **Reset View** button appears in Diagram mode to put both back to their defaults.",
    ] {
        assert!(page.contains(said), "{said}: {page}");
    }
    assert!(!page.contains("drag it entirely off screen"), "{page}");
}

/// Chapter 13 says that a facet which is not kept waits for a picture with the Solid layer.
#[test]
fn the_manual_says_that_a_new_facet_waits_for_solid() {
    let page = Page::topic("13-solid-inspection-view");
    for said in [
        "A new facet you have not kept yet waits: select Solid again and it is back, with its \
         handles and buttons.",
        "the tier waits until Solid is selected again",
    ] {
        assert!(page.contains(said), "{said}: {page}");
    }
    assert!(!page.contains("keep or discard it first"), "{page}");
}

/// Chapter 14 says what the two commands for tilt curves need and what they keep.
#[test]
fn the_tilt_section_of_chapter_14_names_what_is_needed() {
    let section = Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#tilt-curves-when-a-computed-result-actually-persists",
    );
    for said in [
        "It needs a design that is saved in the library as it is open.",
        "**Tilt Batch...** computes the curves and keeps them in the library",
        "**Tilt Chart** shows the curves of the open design, saved or not",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    for old in [
        "Computed tilt-performance curves",
        "shows it to you regardless",
        "The **Compute Tilt Curves** button",
    ] {
        assert!(!section.contains(old), "{old}: {section}");
    }
}

/// Chapter 14 and the hint of the pill say which color space a video is in, and promise no HDR.
#[test]
fn the_manual_says_which_color_space_a_video_is_in() {
    let topic = pleochroma_rules::flat(&Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#exporting-a-tilt-performance-video",
    ));
    assert!(
        topic.contains(
            "The MP4 and the PNG frames say which color space they are in. An animated GIF is \
             always sRGB."
        ),
        "{topic}"
    );
    let hints: Vec<String> =
        app_source::source("ui/components/performance_graph/tilt_video_quality.slint")
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .collect();
    assert!(
        hints
            .iter()
            .any(|hint| hint == "Very wide colors, for video work. Only some screens show them."),
        "{hints:?}"
    );
    assert!(
        hints.iter().all(|hint| !hint.contains("HDR video")),
        "{hints:?}"
    );
}

/// Chapter 14 says that a stopped video whose diagnostics changed draws a new set of frames
/// and leaves the old one.
#[test]
fn the_manual_says_what_changed_diagnostics_do_to_a_stopped_video() {
    let chapter = pleochroma_rules::flat(&Page::topic(
        "14-retarget-snapshot-compare-tilt-curves",
    ));
    for said in [
        "are drawn again into a new folder",
        "The frames and the legend of before stay where they are.",
    ] {
        assert!(chapter.contains(said), "{said}: {chapter}");
    }
    for wrong in ["the resume stops with a message", "removes the old"] {
        assert!(!chapter.contains(wrong), "{wrong}: {chapter}");
    }
}

/// Chapter 14 says which frames a cancelled or failed video leaves behind.
#[test]
fn the_manual_says_what_a_cancelled_video_leaves() {
    let topic = pleochroma_rules::flat(&Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#exporting-a-tilt-performance-video",
    ));
    for sentence in [
        "Cancelling a video deletes the frames it has rendered, unless **Keep PNG Frames After \
         Muxing** is on.",
        "If a video fails, its frames stay, and the message names their folder.",
    ] {
        assert!(topic.contains(sentence), "{sentence}: {topic}");
    }
}

/// Both "Keep PNG Frames" hints say after which videos the frames stay although the switch is off.
#[test]
fn the_keep_frames_hints_say_when_the_frames_stay_anyway() {
    for (path, ending) in [
        (
            "ui/components/performance_graph/tilt_video_frame_options.slint",
            "Off deletes them once the MP4 is written; without an MP4 they stay.",
        ),
        (
            "ui/components/render_jobs/job_edit_dialog.slint",
            "Off deletes them after an MP4 in full size. After a GIF or a smaller MP4 they stay.",
        ),
    ] {
        let told = app_source::parts(path)
            .iter()
            .flat_map(pleochroma_rules::SourceText::literals)
            .any(|literal| literal.text.ends_with(ending));
        assert!(told, "{path}");
    }
}

/// Chapter 14 and the section say what a video becomes without ffmpeg, and that its frames stay.
#[test]
fn the_manual_says_what_happens_without_ffmpeg() {
    let topic = pleochroma_rules::flat(&Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#exporting-a-tilt-performance-video",
    ));
    let said = "Without it the section says so, and the video becomes an animated GIF with 256 \
                colors; the PNG frames then stay, with a README.txt that says how to make an MP4 \
                from them.";
    assert!(topic.contains(said), "{topic}");
    let hint = "Keep the numbered picture files in the video's folder. Off deletes them once the \
                MP4 is written; without an MP4 they stay.";
    let section = app_source::source(
        "ui/components/performance_graph/tilt_video_frame_options.slint",
    );
    assert!(section.literals().iter().any(|literal| literal.text == hint));
    let readme = app_source::source("src/gui/tilt/video_export/encode/readme.rs");
    assert!(
        readme
            .literals()
            .iter()
            .any(|literal| literal.text == "README.txt")
    );
}

/// The button chapter 14 names to end the Baseline comparison is the one the dialog draws.
#[test]
fn the_baseline_comparison_closes_with_its_own_button() {
    let chapter = Page::topic("14-retarget-snapshot-compare-tilt-curves");
    let labels: Vec<String> =
        app_source::source("ui/components/retarget_dialog/baseline_compare.slint")
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .collect();
    assert!(labels.iter().any(|label| label == "Close"), "{labels:?}");
    assert!(labels.iter().all(|label| label != "Done"), "{labels:?}");
    assert!(
        chapter.contains("**Close** ends the comparison."),
        "{chapter}"
    );
    assert!(!chapter.contains("**Done**"), "{chapter}");
}

/// Chapter 14 says that the two comparisons are independent, and no text of the app claims that
/// one of them went to the other's window.
#[test]
fn the_manual_says_that_both_comparisons_stay_open() {
    let chapter = Page::topic("14-retarget-snapshot-compare-tilt-curves");
    assert!(
        chapter.contains(
            "It stays open beside a comparison in the main window; neither closes the other."
        ),
        "{chapter}"
    );
    for file in app_source::production_sources() {
        assert!(
            !file
                .literals()
                .iter()
                .any(|literal| literal.text.contains("Shown in the Compare window")),
            "{}",
            file.path()
        );
    }
}

/// Chapter 14 says how a tilt batch under Remote Only ends without a coordinator.
#[test]
fn the_manual_says_how_remote_only_ends() {
    let section = Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#tilt-curves-when-a-computed-result-actually-persists",
    );
    assert!(
        section.contains(
            "Under **Remote Only** the batch ends and names the reason when the coordinator cannot be reached"
        ),
        "{section}"
    );
    assert!(!section.contains("counted as failed under"), "{section}");
}
