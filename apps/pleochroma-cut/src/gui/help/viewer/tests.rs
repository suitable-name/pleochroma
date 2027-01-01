use super::*;
use crate::{
    CompareWindow, GlossaryRow, MessageModel, Theme,
    gui::{model_sync::watch::watch, preferences::apply_high_contrast, window_local::release_all},
};
use pleochroma_cut_ui_units::{keyboard_is_held, keys, on_ui_thread, pump};
use slint::Model;

fn block(kind: BlockKind, text: &str) -> Block {
    Block {
        kind,
        text: text.to_owned(),
        ..Block::default()
    }
}

fn formatting_problem(markdown: &str) -> Option<&'static str> {
    if StyledText::from_markdown(markdown).is_err() {
        return Some("refused by Slint");
    }
    if topics::outside_code_spans(markdown)
        .any(|part| {
            ["&lt;", "&gt;", "&amp;"]
                .into_iter()
                .any(|entity| part.contains(entity))
        })
    {
        return Some("an HTML entity");
    }

    let text = markdown.trim();
    let after_digits = text.trim_start_matches(|c: char| c.is_ascii_digit());
    if matches!(text, "-" | "*" | "+")
        || ["- ", "* ", "+ "]
            .into_iter()
            .any(|marker| text.starts_with(marker))
        || (after_digits.len() < text.len()
            && (after_digits.starts_with(". ") || after_digits.starts_with(") ")))
    {
        return Some("starts like a list item");
    }
    None
}

#[test]
fn a_formatting_problem_is_named() {
    for (text, problem) in [
        ("Previewing <material>", Some("refused by Slint")),
        ("&lt;N&gt;", Some("an HTML entity")),
        ("a &amp; b", Some("an HTML entity")),
        ("# a", Some("refused by Slint")),
        ("-", Some("starts like a list item")),
        ("*", Some("starts like a list item")),
        ("+", Some("starts like a list item")),
        ("- a", Some("starts like a list item")),
        ("* a", Some("starts like a list item")),
        ("+ a", Some("starts like a list item")),
        ("12. a", Some("starts like a list item")),
        ("3) a", Some("starts like a list item")),
        ("‹material›", None),
        ("—", None),
        ("`<FILE>`", None),
        ("`&lt;`", None),
        ("-5 degrees", None),
        ("12.5 mm", None),
        ("#1", None),
        ("**bold** words", None),
        ("", None),
    ] {
        assert_eq!(formatting_problem(text), problem, "{text:?}");
    }
}

#[test]
fn every_block_of_the_manual_renders_with_its_formatting() {
    let mut count = 0;
    let mut problems = Vec::new();
    for chapter in manual::chapters() {
        for block in &chapter.parsed.blocks {
            let texts = match block.kind {
                BlockKind::Paragraph | BlockKind::ListItem | BlockKind::Quote => {
                    std::slice::from_ref(&block.text)
                }
                BlockKind::TableRow => block.cells.as_slice(),
                _ => continue,
            };
            for text in texts {
                count += 1;
                if let Some(problem) = formatting_problem(text) {
                    let preview: String = text.chars().take(40).collect();
                    problems.push((chapter.stem, preview, problem));
                }
            }
        }
    }
    assert!(count > 3_000, "judged only {count} manual texts");
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn a_paragraph_keeps_its_formatting_as_styled_text() {
    let item = slint_block(&block(BlockKind::Paragraph, "a **bold** word"));
    assert_eq!(item.kind, 0);
    assert_eq!(
        item.text,
        StyledText::from_markdown("a **bold** word").expect("valid markdown")
    );
    assert_eq!(item.plain, "a bold word");
}

#[test]
fn every_block_carries_the_words_a_reader_speaks() {
    const MARKED: &str = "a **bold** [link](05-solving.md) and `code`";
    let words = |item: &HelpBlock| -> Vec<String> {
        item.cell_words.iter().map(|word| word.to_string()).collect()
    };
    for (kind, text, spoken) in [
        (BlockKind::Paragraph, MARKED, "a bold link and code"),
        (BlockKind::ListItem, MARKED, "a bold link and code"),
        (BlockKind::Quote, MARKED, "a bold link and code"),
        (BlockKind::Heading, "The tier form", "The tier form"),
        (BlockKind::Code, "a *b*\n  c", "a *b*\n  c"),
        (BlockKind::Figure, "The stone", "The stone"),
        (BlockKind::Rule, "", ""),
        (BlockKind::Paragraph, "> quoted **words**", "> quoted words"),
    ] {
        let item = slint_block(&block(kind, text));
        assert_eq!(item.plain, spoken, "{kind:?} {text:?}");
        assert!(words(&item).is_empty(), "{kind:?}");
    }
    let row = slint_block(&Block {
        cells: vec!["Key".to_owned(), "**Action** of `Esc`".to_owned()],
        ..block(BlockKind::TableRow, "")
    });
    assert_eq!(row.plain, "");
    assert_eq!(words(&row), ["Key", "Action of Esc"]);
}

#[test]
fn a_heading_and_a_code_block_carry_plain_text() {
    let heading = slint_block(&Block {
        level: 2,
        ..block(BlockKind::Heading, "The tier form")
    });
    assert_eq!((heading.kind, heading.level), (1, 2));
    assert_eq!(heading.plain, "The tier form");
    assert_eq!(heading.text, StyledText::default());
    let code = slint_block(&block(BlockKind::Code, "a *b*\n  c"));
    assert_eq!(code.plain, "a *b*\n  c");
}

#[test]
fn a_table_row_carries_its_cells_and_column_weights() {
    let item = slint_block(&Block {
        cells: vec!["Key".to_owned(), "**Action**".to_owned()],
        weights: vec![6.0, 40.0],
        header: true,
        ..block(BlockKind::TableRow, "")
    });
    assert_eq!(item.kind, 5);
    assert_eq!(item.cells.row_count(), 2);
    assert_eq!(item.weights.row_data(1), Some(40.0));
    assert!(item.header);
}

#[test]
fn markdown_the_viewer_cannot_render_falls_back_to_plain_words() {
    // A leading ">" makes a block quote, which Slint's styled text refuses.
    assert!(StyledText::from_markdown("> quoted").is_err());
    assert_eq!(
        styled_text("> quoted **words**"),
        StyledText::from_plain_text("> quoted words")
    );
}

#[test]
fn nav_rows_convert_one_to_one() {
    let rows = vec![NavRow {
        label: "Contents".to_owned(),
        topic: "README".to_owned(),
        level: 0,
        open: true,
        current: true,
    }];
    let item = nav_items(&rows).remove(0);
    assert_eq!(
        (item.label.as_str(), item.topic.as_str()),
        ("Contents", "README")
    );
    assert!(item.open && item.current);
}

#[test]
fn the_chapter_list_keeps_its_rows() {
    on_ui_thread(|| {
        let window = HelpWindow::new().expect("the help window is built");
        let model = window.global::<HelpModel>();
        let chapters = manual::chapters();
        show_nav(&model, &nav_rows(chapters, 2, 0));
        let kept = model.get_nav();
        let notes = watch(&kept);

        show_nav(&model, &nav_rows(chapters, 4, 0));

        assert_eq!(model.get_nav(), kept);
        assert_eq!(notes.as_ref().resets.get(), 0);
        let shown: Vec<HelpNavItem> = kept.iter().collect();
        assert_eq!(shown, nav_items(&nav_rows(chapters, 4, 0)));
    });
}

#[test]
fn a_pressed_chapter_row_keeps_the_keyboard() {
    on_ui_thread(|| {
        let window = HelpWindow::new().expect("the help window is built");
        let model = window.global::<HelpModel>();
        let chapters = manual::chapters();
        show_nav(&model, &nav_rows(chapters, 0, 0));
        let asked = Rc::new(RefCell::new(String::new()));
        model.on_open_topic({
            let asked = Rc::clone(&asked);
            move |topic| *asked.borrow_mut() = topic.to_string()
        });
        let wanted = chapters[2].stem;

        for _ in 0..30 {
            keys(&window, "Tab");
            keys(&window, "Return");
            if *asked.borrow() == wanted {
                break;
            }
        }
        assert_eq!(*asked.borrow(), wanted);

        show_nav(&model, &nav_rows(chapters, 2, 0));
        pump(0);
        assert!(keyboard_is_held(&window));
        asked.borrow_mut().clear();
        keys(&window, "Return");
        assert_eq!(*asked.borrow(), wanted);
    });
}

#[test]
fn search_hits_name_their_chapter_and_section() {
    let hits = search::search("tier form", 5);
    let model = hits_model(&hits);
    assert_eq!(model.row_count(), hits.len());
    let first = model.row_data(0).expect("a hit");
    assert!(first.topic.contains('#'), "{}", first.topic);
    assert!(!first.chapter.is_empty() && !first.section.is_empty());
    // A hit on a chapter's own title opens the chapter without an anchor.
    let top = hits_model(&[Hit {
        chapter: 0,
        section: 0,
        score: 1,
        snippet: String::new(),
    }]);
    let row = top.row_data(0).expect("a row");
    assert_eq!((row.topic.as_str(), row.section.as_str()), ("README", ""));
}

/// A help window's host. Ended with [`close_help_window`].
fn help_host() -> Rc<Host> {
    create_host().expect("the help window is built")
}

#[test]
fn the_help_window_follows_high_contrast_without_a_timer() {
    on_ui_thread(|| {
        apply_high_contrast(true);
        let host = help_host();
        let contrast = || host.window.global::<Theme>().get_high_contrast();
        assert!(contrast());
        apply_high_contrast(false);
        assert!(!contrast());
        apply_high_contrast(true);
        assert!(contrast());
        host.window.hide().expect("the window hides");
        apply_high_contrast(false);
        assert!(!contrast());
        close_help_window();
        drop(host);
        apply_high_contrast(true);
        apply_high_contrast(false);
        release_all();
    });
}

#[test]
fn closing_the_help_window_lets_go_of_it() {
    on_ui_thread(|| {
        close_help_window();
        let host = help_host();
        let weak = host.window.as_weak();
        drop(host);
        close_help_window();
        assert!(weak.upgrade().is_none());

        let main = MainWindow::new().expect("the main window is built");
        open_topic(&main, "README").expect("the help window opens");
        let first = HELP.with(Clone::clone).expect("a host");
        open_topic(&main, "README").expect("the help window opens again");
        let second = HELP.with(Clone::clone).expect("a host");
        assert!(Rc::ptr_eq(&first, &second));
        drop((first, second));
        close_help_window();
        release_all();
    });
}

#[test]
fn a_link_out_of_the_manual_keeps_the_page() {
    on_ui_thread(|| {
        // Builds the manual, the glossary and its rows.
        let _ = glossary_dialog::rows();
        let host = help_host();
        let model = host.window.global::<HelpModel>();
        go_to_topic(&host, "05-solving");
        let title = model.get_chapter_title();
        assert_ne!(title, "Contents");

        follow_link(&host, "../settings.md");
        assert_eq!(model.get_chapter_title(), title);
        assert_eq!(model.get_status(), LINK_UNSUPPORTED);

        model.set_scroll_pending(false);
        follow_link(&host, "#what-solve-does");
        assert_eq!(model.get_chapter_title(), title);
        assert_eq!(model.get_status(), "");
        assert!(model.get_scroll_pending());

        close_help_window();
        release_all();
    });
}

#[test]
fn each_state_of_the_manual_has_its_words() {
    on_ui_thread(|| {
        let window = HelpWindow::new().expect("the help window is built");
        let model = window.global::<HelpModel>();
        model.set_search_text("facet".into());
        model.set_glossary_total(2);
        let hits = |count: usize| -> ModelRc<HelpSearchHit> {
            ModelRc::new(VecModel::from(vec![HelpSearchHit::default(); count]))
        };
        let rows = |count: usize| -> ModelRc<GlossaryRow> {
            ModelRc::new(VecModel::from(vec![GlossaryRow::default(); count]))
        };
        let said = || {
            [
                model.invoke_search_line(),
                model.invoke_glossary_count(),
                model.invoke_glossary_line(),
            ]
        };
        for count in [0, 1, 2] {
            model.set_hits(hits(count));
            model.set_glossary_rows(rows(count));
            model.set_manual_state(ManualState::Loading);
            assert_eq!(
                said(),
                [
                    "Searching once the manual is loaded...",
                    "Loading...",
                    "Loading the glossary..."
                ],
                "{count}"
            );
            model.set_manual_state(ManualState::Failed);
            assert_eq!(
                said(),
                [
                    "The manual could not be loaded. Press Contents to try again.",
                    "",
                    "The glossary could not be loaded. Close this window and open it again to \
                     try once more."
                ],
                "{count}"
            );
        }
        model.set_manual_state(ManualState::Ready);
        for (count, expected) in [
            (
                0,
                [
                    "No section of the manual matches \"facet\".",
                    "0 of 2 terms",
                    "No term matches \"\".",
                ],
            ),
            (1, ["1 section matches \"facet\"", "1 of 2 terms", ""]),
            (2, ["2 sections match \"facet\"", "2 terms", ""]),
        ] {
            model.set_hits(hits(count));
            model.set_glossary_rows(rows(count));
            assert_eq!(said(), expected, "{count}");
        }
    });
}

#[test]
fn a_search_waits_runs_or_ends() {
    for (ready, query, step) in [
        (true, "", SearchStep::End),
        (true, " a ", SearchStep::End),
        (true, "ab", SearchStep::Run),
        (false, "a", SearchStep::End),
        (false, "ab", SearchStep::Wait),
        (false, "facet", SearchStep::Wait),
    ] {
        assert_eq!(search_step(ready, query), step, "{ready} {query:?}");
    }
}

#[test]
fn the_waiting_line_follows_the_answer() {
    for (state, line) in [
        (BuildState::Unread, "Loading the manual..."),
        (BuildState::Building, "Loading the manual..."),
        (BuildState::Ready, "Loading the manual..."),
        (BuildState::Failed, "The manual could not be loaded."),
    ] {
        assert_eq!(waiting_line(state), line, "{state:?}");
    }
}

#[test]
fn the_window_follows_the_build() {
    on_ui_thread(|| {
        let host = help_host();
        let model = host.window.global::<HelpModel>();

        *host.pending.borrow_mut() = Some("05-solving".to_owned());
        model.set_search_text("facet".into());
        model.set_searching(true);
        manual_settled(&host, BuildState::Failed);
        assert_eq!(*host.pending.borrow(), None);
        assert!(model.get_searching());
        assert_eq!(model.get_status(), MANUAL_UNAVAILABLE);
        assert_eq!(model.get_manual_state(), ManualState::Failed);

        // Builds the manual, the glossary and its rows.
        let _ = glossary_dialog::rows();
        *host.pending.borrow_mut() = Some("05-solving".to_owned());
        manual_settled(&host, BuildState::Ready);
        let target = topics::resolve("05-solving").expect("chapter 5 exists");
        let label = manual::chapters()[target.chapter].label.as_str();
        assert_eq!(model.get_chapter_title(), label);
        assert!(model.get_searching());
        assert!(model.get_hits().row_count() > 0);
        assert_eq!(model.get_manual_state(), ManualState::Ready);

        model.set_search_text("".into());
        manual_settled(&host, BuildState::Ready);
        assert!(!model.get_searching());

        close_help_window();
        release_all();
    });
}

#[test]
fn a_manual_that_loads_late_takes_its_message_away() {
    assert_eq!(
        topic_after_build(Some("05-x".to_owned()), false).as_deref(),
        Some("05-x")
    );
    assert_eq!(
        topic_after_build(None, false).as_deref(),
        Some(manual::CONTENTS_STEM)
    );
    assert_eq!(topic_after_build(None, true), None);

    on_ui_thread(|| {
        let host = help_host();
        let model = host.window.global::<HelpModel>();
        manual_settled(&host, BuildState::Failed);
        assert_eq!(model.get_status(), MANUAL_UNAVAILABLE);
        assert!(host.state.borrow().shown_chapter.is_none());
        assert!(host.pending.borrow().is_none());

        // The build has ended elsewhere, without another topic request from this window.
        let _ = glossary_dialog::rows();
        manual_settled(&host, BuildState::Ready);
        assert_eq!(model.get_manual_state(), ManualState::Ready);
        assert_eq!(model.get_chapter_title(), "Contents");
        assert!(model.get_blocks().row_count() > 0);
        assert_eq!(model.get_status(), "");

        go_to_topic(&host, manual::chapters()[2].stem);
        assert_eq!(host.state.borrow().shown_chapter, Some(2));
        let blocks = model.get_blocks();
        let title = model.get_chapter_title();
        for (line, expected) in [
            (MANUAL_UNAVAILABLE, ""),
            (MANUAL_LOADING, ""),
            (TOPIC_MISSING, TOPIC_MISSING),
        ] {
            set_status(&host, line);
            manual_settled(&host, BuildState::Ready);
            assert_eq!(model.get_status(), expected);
            assert_eq!(model.get_chapter_title(), title);
            assert_eq!(model.get_blocks(), blocks);
            assert_eq!(host.state.borrow().shown_chapter, Some(2));
        }

        close_help_window();
        release_all();
    });
}

#[test]
fn the_main_help_buttons_report_open_failures_in_the_working_window() {
    on_ui_thread(|| {
        release_all();
        let main = MainWindow::new().expect("the main window is built");
        let other = CompareWindow::new().expect("the other window is built");
        messages::install(&other);
        other.show().expect("the other window is open");
        setup_help_callbacks(&main);
        crate::gui::commands::install_command_model(&main);
        let model = main.global::<HelpModel>();
        let said = other.global::<MessageModel>();
        for contextual in [false, true] {
            assert!(messages::seams::work_in("CompareWindow"));
            let _refused = crate::harness_support::refuse_next_window("HelpWindow");
            if contextual {
                main.global::<crate::CommandModel>().invoke_run("help.context".into());
            } else {
                model.invoke_open_topic(topics::CRYSTAL_AXIS_ROUGH.into());
            }
            assert!(said.get_text().starts_with("Could not show the help window:"));
            assert_eq!(said.get_kind(), "error");
            assert!(!main.global::<MessageModel>().get_visible());
            assert!(HELP.with(|host| host.as_ref().is_some_and(|host| !host.window.window().is_visible())));
            said.invoke_dismiss_newest();
            assert!(!said.get_visible());
        }
        close_help_window();
        release_all();
    });
}

/// Fails when a "?" of a secondary window does nothing, or its refusal appears elsewhere.
#[test]
fn a_help_topic_goes_to_the_main_window_and_a_refusal_stays_in_the_window() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let main = MainWindow::new().expect("the main window is built");
        let window = CompareWindow::new().expect("the compare window is built");
        messages::install(&main);
        messages::install(&window);
        let noted = Rc::new(RefCell::new(Vec::<String>::new()));
        let answer = Rc::new(RefCell::new(Ok::<(), String>(())));
        wire_help_buttons_with(&window, &main.as_weak(), {
            let noted = Rc::clone(&noted);
            let answer = Rc::clone(&answer);
            move |_, topic| {
                noted.borrow_mut().push(topic.to_owned());
                answer.borrow().clone()
            }
        });
        let press = || {
            window
                .global::<HelpModel>()
                .invoke_open_topic(topics::CRYSTAL_AXIS_ROUGH.into());
        };
        let wanted = "25-crystal-axis#the-axis-of-the-rough";

        press();
        assert_eq!(*noted.borrow(), [wanted]);
        assert!(!window.global::<MessageModel>().get_visible());
        assert!(!main.global::<MessageModel>().get_visible());

        *answer.borrow_mut() = Err("Could not open the help window: x".into());
        press();
        assert_eq!(*noted.borrow(), [wanted, wanted]);
        assert_eq!(
            window.global::<MessageModel>().get_text(),
            "Could not open the help window: x"
        );
        assert_eq!(window.global::<MessageModel>().get_kind(), "error");
        assert_eq!(main.global::<MessageModel>().get_text(), "");

        drop(main);
        press();
        assert_eq!(noted.borrow().len(), 2);
    });
}

#[test]
fn the_manual_says_what_the_folder_button_does_without_the_files() {
    assert_eq!(
        FILES_MISSING,
        "The manual files are not installed next to the program. This window shows the copy \
         built into the program."
    );
    let section =
        pleochroma_cut_test_support::markdown::Page::topic("README#help-inside-the-app");
    for claim in [
        "**Open Manual Folder** in the help window's toolbar opens the folder with the Markdown \
         files",
        "When they are not installed beside the program, the window says so and shows its \
         built-in copy.",
    ] {
        assert!(section.contains(claim), "{claim}: {section}");
    }
}

#[test]
fn the_integer_conversion_never_wraps() {
    assert_eq!(to_i32(7), 7);
    assert_eq!(to_i32(usize::MAX), i32::MAX);
}
