//! Facts of the chapters 9 and 10 that the program's own words are compared with.

use pleochroma::renderer::path_cache::placement::ONE_SHOT_NOTE;
use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_render_jobs::JobStage;

/// The document quotes the note of a cache that is not kept as the program shows it.
#[test]
fn the_documents_quote_the_notes_of_the_path_cache() {
    let pages = [
        Page::topic("09-rendering-and-export"),
        Page::open("docs/special-builds.md").flat().to_owned(),
    ];
    let quote = format!("\"{ONE_SHOT_NOTE}.\"");
    let quoting = pages.iter().filter(|page| page.contains(&quote)).count();
    assert_eq!(quoting, 1, "{quote}");
    let kept = "When the cache needs more memory than is free, the part that fits is kept and the \
                rest of the stone is traced.";
    let added = "A later render that has more free memory adds the missing part.";
    let holding = pages
        .iter()
        .filter(|page| page.contains(kept) && page.contains(added))
        .count();
    assert_eq!(holding, 1, "{kept} {added}");
    assert!(
        pages
            .iter()
            .all(|page| !page.contains("pass --persist-cache)"))
    );
}

/// The round script looks for the first sentence of that note in the command line's log.
#[test]
fn the_round_script_looks_for_the_note_the_program_prints() {
    let script = include_str!("../../../../scripts/run_full_round.sh");
    let said = ONE_SHOT_NOTE.split('.').next().unwrap_or(ONE_SHOT_NOTE);
    assert!(script.contains(&format!("grep -q \"{said}\"")), "{said}");
}

/// Chapters 9, 10 and 12 say when a picture on its way counts as a sign of life.
#[test]
fn the_manual_counts_an_arriving_picture_as_life() {
    let rate = pleochroma_net::framing::PAYLOAD_MIN_RATE / 1024;
    let said = format!(
        "A picture that is still arriving is not counted as silence, as long as it comes \
         faster than {rate} KiB per second."
    );
    for chapter in [
        "09-rendering-and-export",
        "10-remote-worker-setup",
        "12-troubleshooting-and-limitations",
    ] {
        let page = Page::topic(chapter);
        assert!(page.contains(&said), "{chapter}: {said}");
        for gone in ["4 MiB per", "needs to cross a slow link"] {
            assert!(!page.contains(gone), "{chapter}: {gone}");
        }
    }
}

/// Chapter 9 names the other ways of putting a running export away.
#[test]
fn the_manual_says_how_to_put_a_running_export_away() {
    let section = Page::topic("09-rendering-and-export#while-it-renders");
    assert!(
        section.contains("Escape, the × and a click beside the dialog do the same."),
        "{section}"
    );
}

/// Chapter 9 says where the design names of a file name come from.
#[test]
fn the_manual_says_where_the_names_of_a_file_come_from() {
    let section = Page::topic("09-rendering-and-export#output-location");
    for said in [
        "`{design}` is its name in the title row without the file extension",
        "are what its cutting sheet prints",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
}

/// The field's tooltip and chapter 9 say which clock the date and the time of a file name are.
#[test]
fn the_dialog_and_the_manual_say_which_clock_a_file_name_uses() {
    let said = "{date} and {time} are this computer's clock when the export starts.";
    let literals = source("ui/components/export_dialog/output_location.slint").literals();
    assert!(
        literals.iter().any(|literal| literal.text.contains(said)),
        "{said}"
    );
    let section = Page::topic("09-rendering-and-export#output-location");
    let written = "`{date}` and `{time}` are the date and time on this computer's clock when \
                   the export starts. `{timestamp}` is a plain count of seconds that is \
                   different for every export.";
    assert!(section.contains(written), "{section}");
}

/// Chapters 9 and 10 state how the live view treats a coordinator that does not answer.
#[test]
fn both_chapters_say_how_the_live_view_treats_a_silent_coordinator() {
    const TRIES: &str = "It tries the coordinator again when you move the picture, at most once \
                         a minute while it does not answer.";
    let rendering = Page::topic("09-rendering-and-export");
    let setup = Page::topic("10-remote-worker-setup");
    let said = format!("The live view goes on rendering on this computer and says so once. {TRIES}");
    assert!(rendering.contains(&said), "{said}");
    let said = format!(
        "With **Remote Only** selected, the live view goes on rendering on this computer and \
         says so once. {TRIES}"
    );
    assert!(setup.contains(&said), "{said}");
    for page in [&rendering, &setup] {
        assert!(!page.contains("after repeated failures in a row"));
    }
}

/// Chapter 10 says which certificates removing a coordinator deletes.
#[test]
fn the_manual_says_what_remove_deletes() {
    let section = Page::topic("10-remote-worker-setup#setting-up-the-remote-coordinator");
    assert!(
        section.contains(
            "deletes the certificates this program received for it. A certificate folder of \
             your own stays."
        ),
        "{section}"
    );
}

/// Chapter 10 says that removing a coordinator is a question first.
#[test]
fn only_the_question_removes_a_coordinator() {
    let section = Page::topic("10-remote-worker-setup#setting-up-the-remote-coordinator");
    assert!(section.contains("Removing it asks first."), "{section}");
}

/// Chapter 10 quotes the answer of a connection test as the program writes it.
#[test]
fn the_manual_quotes_the_answer_of_a_test() {
    let section = Page::topic("10-remote-worker-setup#testing-the-connection");
    for said in [
        "\"Compatible: CPU, 16 threads (protocol v\u{2039}number\u{203a})\"",
        "`coordinator (3 workers)`",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(!section.contains("Compatible --"), "{section}");
}

/// Chapter 9 tells the picture export, which takes the button, from a video or a job, which do
/// not.
#[test]
fn the_manual_says_when_the_export_menu_opens() {
    let section = Page::topic("09-rendering-and-export#opening-the-export-dialog");
    assert!(
        section.contains("While a picture is being exported, the button reads"),
        "{section}"
    );
    assert!(
        section.contains(
            "While a tilt video or a render job runs, the menu opens as usual; only **Start \
             Export** in the dialog waits."
        ),
        "{section}"
    );
    assert!(
        !section.contains("While an export runs, the button reads"),
        "{section}"
    );
}

/// Chapter 9 quotes the two stage lines word for word and says where they stand.
#[test]
fn the_manual_quotes_the_two_stage_lines() {
    let shadow = Page::topic("09-rendering-and-export#stone-shadow");
    let diagnostics = Page::topic("09-rendering-and-export#diagnostic-exports");
    let shadow_line = format!(
        "the line above the bar says \"{}\" with a percentage of its own",
        JobStage::StoneShadow { fraction: 0.0 }.label()
    );
    let diagnostics_line = format!(
        "the line above the bar says \"{}\"",
        JobStage::Diagnostics.label()
    );
    assert!(shadow.contains(&shadow_line), "{shadow}");
    assert!(
        shadow.contains("The bar and the time left start with the samples."),
        "{shadow}"
    );
    assert!(diagnostics.contains(&diagnostics_line), "{diagnostics}");
    assert!(
        !diagnostics.contains("a note says \"Tracing Optical Diagnostics\""),
        "{diagnostics}"
    );
    assert!(!shadow.contains("reports the Final quality"), "{shadow}");
}
