//! What the comments of the shared batch files state about their code.

use pleochroma_cut_test_support::{
    app_source::{production_sources, source, sources},
    markdown::Page,
};
use pleochroma_rules::{SlintTree, doc_before, flat, values_after, words_with_prefix};

const CATALOGUE_MATERIAL: &str = "src/gui/batch/catalogue_material.rs";

/// The comment text of the source file `path`, with white space folded.
fn doc_of(path: &str) -> String {
    let lines: Vec<String> = source(path).comments().into_iter().map(|comment| comment.text).collect();
    flat(&lines.join(" "))
}

const LANES_DIALOG: &str = "ui/components/remote_worker_dialog.slint";

/// The batch folders whose wiring reads the lane setting.
fn batches_that_read_the_lanes() -> Vec<String> {
    let mut folders: Vec<String> = production_sources()
        .iter()
        .filter_map(|file| {
            let folder = file
                .path()
                .strip_prefix("src/gui/batch/")?
                .strip_suffix("/wiring.rs")?;
            file.code()
                .contains(".settings.remote_batch_lanes")
                .then(|| folder.to_owned())
        })
        .collect();
    folders.sort_unstable();
    folders
}

/// The hint of the lane setting's caption and the text of the note under its field.
fn lane_texts() -> (String, String) {
    let tree = SlintTree::new(&source(LANES_DIALOG));
    let binding = |id: usize, name: &str| {
        tree.bindings(id)
            .into_iter()
            .find(|binding| binding.name == name)
            .map(|binding| binding.value)
    };
    let blocks = tree.blocks();
    let caption = (0..blocks.len())
        .find(|&id| {
            blocks[id].kind == "FieldCaption"
                && binding(id, "text").as_deref() == Some("\"Remote Lanes for Batches\"")
        })
        .expect("the caption of the lane setting");
    let section = blocks[caption]
        .parent
        .and_then(|row| blocks[row].parent)
        .expect("the section of the lane setting");
    let note = (0..blocks.len())
        .find(|&id| blocks[id].kind == "Text" && blocks[id].parent == Some(section))
        .expect("the note of the lane setting");
    (
        binding(caption, "hint").expect("a hint"),
        binding(note, "text").expect("a text"),
    )
}

#[test]
fn the_lane_setting_names_every_batch_that_reads_it() {
    let words = [
        ("preview", "preview images"),
        ("ri_range", "ri ranges"),
        ("tilt", "tilt curves"),
    ];
    let readers = batches_that_read_the_lanes();
    assert_eq!(readers, words.map(|(folder, _)| folder));

    let (hint, note) = lane_texts();
    let page = Page::open("docs/settings.md");
    let paragraph = page
        .flat()
        .split_once("`remote_batch_lanes` (default")
        .and_then(|(_, rest)| rest.split_once("`remote_batch_lanes_user_set` (default"))
        .map(|(paragraph, _)| paragraph)
        .expect("the paragraph of the lane setting");
    for text in [hint.as_str(), note.as_str(), paragraph] {
        for (_, word) in words {
            assert!(text.to_lowercase().contains(word), "{word}: {text}");
        }
    }
}

/// The comment lines right above the first line of `path` that holds `marker`, folded.
fn comment_above(path: &str, marker: &str) -> String {
    let file = source(path);
    let code = file.code_and_strings();
    let index = code
        .lines()
        .position(|line| line.contains(marker))
        .unwrap_or_else(|| panic!("{path}: {marker}"));
    let mut wanted = index + 1;
    let mut found = Vec::new();
    for comment in file.comments().into_iter().rev() {
        if comment.line + 1 == wanted {
            wanted = comment.line;
            found.push(comment.text);
        }
    }
    found.reverse();
    flat(&found.join(" "))
}

#[test]
fn no_text_of_the_lane_setting_speaks_of_pictures_only() {
    let module = doc_of("src/gui/batch/remote_lanes_setting.rs");
    let comments = [
        module.clone(),
        comment_above(
            "ui/models/remote_worker.slint",
            "property <int> remote_batch_lanes",
        ),
        comment_above("src/gui/remote/advanced_in_use.rs", "pub batch_lanes"),
        comment_above(LANES_DIALOG, "shows_advanced(): VerticalLayout"),
    ];
    for comment in comments {
        assert!(comment.contains("designs"), "{comment}");
        for stale in ["preview or tilt batch", "catalogue batch keeps"] {
            assert!(!comment.contains(stale), "{comment}");
        }
    }
    assert!(module.contains("gui::batch::ri_range::wiring"), "{module}");
}

#[test]
fn the_wiring_docs_name_real_callbacks() {
    let file = source("src/gui/batch/preview/wiring.rs");
    let doc = doc_before(file.text(), "pub fn setup_preview_batch_callbacks").join("\n");
    assert!(!doc.contains(".slint"), "{doc}");

    let mut named = Vec::new();
    let mut registered = Vec::new();
    let code = file.code();
    for prefix in ["preview_", "generate_"] {
        named.extend(
            doc.split('`')
                .skip(1)
                .step_by(2)
                .filter(|word| word.starts_with(prefix))
                .map(str::to_owned),
        );
        registered.extend(
            values_after(&code, ".on_")
                .into_iter()
                .filter(|name| name.starts_with(prefix)),
        );
    }
    named.sort_unstable();
    registered.sort_unstable();
    assert_eq!(named, registered);
}

const TILT_WIRING: &str = "src/gui/batch/tilt/wiring.rs";

#[test]
fn the_tilt_batch_docs_name_existing_properties_and_callbacks() {
    let comments: Vec<String> = [
        "src/gui/batch/tilt/mod.rs",
        "src/gui/batch/tilt/engine.rs",
        "src/gui/batch/tilt/engine/progress.rs",
        "src/gui/batch/tilt/remote_lane.rs",
        "src/gui/batch/tilt/scan.rs",
        "src/gui/batch/tilt/sizing.rs",
        TILT_WIRING,
    ]
    .iter()
    .map(|path| doc_of(path))
    .collect();
    let words = words_with_prefix(&comments.join(" "), "tilt_");

    let mut allowed = words_with_prefix(&source("ui/models/batch.slint").code(), "tilt_");
    allowed.extend(
        [
            "tilt_curves",
            "tilt_batch_dialog",
        ]
        .map(str::to_owned),
    );

    for name in ["tilt_design_index", "tilt_cancel"] {
        assert!(words.iter().any(|word| word == name), "{name}: {words:?}");
    }
    for word in &words {
        assert!(allowed.contains(word), "{word} does not exist");
    }
}

#[test]
fn the_tilt_wiring_docs_name_the_registered_callbacks() {
    let file = source(TILT_WIRING);
    let doc = doc_before(file.text(), "pub fn setup_tilt_batch_callbacks").join("\n");
    let is_callback = |word: &str| {
        (word.starts_with("tilt_") || word.starts_with("compute_")) && word != "tilt_single"
    };

    let mut named: Vec<String> = doc
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|word| is_callback(word))
        .map(str::to_owned)
        .collect();
    let mut registered: Vec<String> = values_after(&file.code(), ".on_")
        .into_iter()
        .filter(|name| is_callback(name))
        .collect();
    named.sort_unstable();
    named.dedup();
    registered.sort_unstable();
    registered.dedup();
    assert_eq!(named, registered);
    assert_eq!(
        registered,
        [
            "compute_missing_tilt_curves",
            "compute_tilt_curves_for_entry",
            "tilt_cancel",
            "tilt_close",
            "tilt_dismiss_offer",
            "tilt_generate_confirmed",
        ]
    );
}

#[test]
fn the_tilt_docs_do_not_say_what_the_code_does_not_do() {
    let wrong = [
        (TILT_WIRING, "\"Generate Previews\" menu entries"),
        ("src/gui/batch/tilt/mod.rs", "compute_tilt_curves_locally`"),
        ("src/gui/batch/tilt/engine.rs", "super::spawn_tilt_batch"),
        ("src/gui/batch/tilt/engine.rs", "line-count limit"),
        ("src/gui/batch/tilt/engine.rs", "render physics, likewise"),
        ("src/gui/batch/tilt/scan.rs", "a manual re-scan"),
        ("src/gui/batch/tilt/engine/save.rs", "do not move the stamp"),
        (
            "src/gui/batch/tilt/engine/reply_tests.rs",
            "call of `exchange_tilt_curves`",
        ),
        (
            "src/gui/batch/frosting_scan/inputs.rs",
            "None of these side tables moves",
        ),
    ];
    for (path, sentence) in wrong {
        assert!(!doc_of(path).contains(sentence), "{path}: {sentence}");
    }

    let module = doc_of("src/gui/batch/tilt/mod.rs");
    assert!(module.contains("[`sizing`]"), "{module}");
    let sweep = source("src/gui/batch/tilt/engine/sweep.rs").code();
    assert!(sweep.contains("fn compute_tilt_curves_locally_with("));
    assert!(sweep.contains("fn curves_from_response("));
    for path in [
        "ui/app.slint",
        "ui/components/diagram_list.slint",
    ] {
        assert!(source(path).text().contains("Compute Tilt Curves"), "{path}");
    }
}

#[test]
fn the_deleted_offer_function_is_named_nowhere() {
    let files = sources("src", "rs")
        .into_iter()
        .filter(|file| !file.path().starts_with("src/gui/batch/tilt/"))
        .chain(sources("ui", "slint"));
    for file in files {
        assert!(
            !file.text().contains("offer_batch_confirmation"),
            "{}",
            file.path()
        );
    }
}

const PREVIEW_MODULE: &str = "src/gui/batch/preview/mod.rs";

#[test]
fn the_preview_docs_name_real_properties() {
    let lines: Vec<String> = source(PREVIEW_MODULE)
        .comments()
        .into_iter()
        .enumerate()
        .take_while(|(index, comment)| comment.line == index + 1)
        .map(|(_, comment)| comment.text)
        .collect();
    let words = words_with_prefix(&flat(&lines.join(" ")), "preview_");
    let declared = words_with_prefix(&source("ui/models/batch.slint").code(), "preview_");

    assert!(
        words.iter().any(|word| word == "preview_design_index"),
        "{words:?}"
    );
    for word in &words {
        assert!(declared.contains(word), "{word} does not exist");
    }
}

#[test]
fn the_preview_docs_do_not_say_what_the_code_does_not_do() {
    let engine = "src/gui/batch/preview/engine.rs";
    let wrong = [
        (PREVIEW_MODULE, "never mid-render"),
        (PREVIEW_MODULE, "clears `RenderContext::export_active`"),
        (PREVIEW_MODULE, "`/`_remote`"),
        (PREVIEW_MODULE, "resolves per ITEM"),
        (engine, "need not be `Sync`"),
        (engine, "`super::spawn_preview_batch`"),
        (
            "src/gui/batch/preview/engine/accumulator.rs",
            "super::spawn_preview_batch",
        ),
        (
            "src/gui/batch/preview/offer_quality.rs",
            "(registered in `wiring`)",
        ),
    ];
    for (path, sentence) in wrong {
        assert!(!doc_of(path).contains(sentence), "{path}: {sentence}");
    }

    let wiring = source("src/gui/batch/preview/wiring.rs").code();
    assert!(wiring.contains("fn spawn_preview_batch("));
    let controls = source("src/gui/batch/preview/quality_controls.rs").code();
    for name in [
        "on_preview_size_changed(",
        "on_preview_spp_changed(",
        "on_thumbnail_renderer_selected(",
    ] {
        assert!(controls.contains(name), "{name}");
    }
}

#[test]
fn the_shared_batch_docs_do_not_say_what_the_code_does_not_do() {
    let wrong = [
        (CATALOGUE_MATERIAL, "'s unchecked form"),
        (CATALOGUE_MATERIAL, "the first write wins and both read it back"),
        (CATALOGUE_MATERIAL, "`None` when the stamp moved"),
        ("src/gui/batch/mod.rs", "The two catalogue-wide background batches"),
        ("src/gui/batch/batch_queue.rs", "Work is handed out one item at a time"),
        ("src/gui/batch/frosting_scan.rs", "as the scans did before"),
    ];
    for (path, sentence) in wrong {
        assert!(!doc_of(path).contains(sentence), "{path}: {sentence}");
    }

    let choice = doc_of("src/gui/batch/material_choice.rs");
    let link = "super::catalogue_material::catalogue_material_checked";
    assert_eq!(choice.matches(link).count(), 2, "{choice}");

    let shipped = source(CATALOGUE_MATERIAL).without_test_items(&[]).code();
    assert!(shipped.contains("fn catalogue_material_checked("));
    assert!(!shipped.contains("fn catalogue_material("));
}
