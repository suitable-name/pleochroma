//! What the render job and coordinator screens say: the ways to the coordinator, the command of
//! the job view banner, the window sizes in their comments and the name of the coordinator.

use pleochroma_cut_test_support::app_source::{parts, production_sources, source, sources};
use pleochroma_rules::{SlintTree, SourceText, flat};

/// The sentences of `file` that send the reader to a menu path for the coordinator.
fn ways_to_the_coordinator(file: &SourceText) -> Vec<(String, String)> {
    file.literals()
        .into_iter()
        .filter(|literal| {
            literal.text.contains("coordinator in File > ") && literal.text.ends_with(" first.")
        })
        .map(|literal| (file.path().to_owned(), literal.text))
        .collect()
}

/// Whether the menu titled `menu` of the main window has the item `item`.
fn has_menu_item(menu: &str, item: &str) -> bool {
    let tree = SlintTree::new(&source("ui/app.slint"));
    let titled = |id: usize, title: &str| {
        tree.bindings(id)
            .iter()
            .any(|binding| binding.name == "title" && binding.value == format!("\"{title}\""))
    };
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "Menu" && titled(id, menu))
        .flat_map(|id| tree.descendants(id))
        .any(|id| tree.blocks()[id].kind == "MenuItem" && titled(id, item))
}

/// Where `file` types a threshold version as a number or reads a source file.
fn typed_versions_and_source_reads(file: &SourceText) -> Vec<(String, String)> {
    let code = flat(&file.code());
    let typed = code
        .match_indices("threshold_version")
        .filter(|(at, name)| {
            let rest = &code[at + name.len()..];
            rest.strip_prefix(": ")
                .or_else(|| rest.strip_prefix(", "))
                .is_some_and(|value| value.starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(|_| "a typed threshold version");
    let reads = code
        .match_indices("include_str!")
        .map(|_| "a read of a source file");
    typed
        .chain(reads)
        .map(|what| (file.path().to_owned(), what.to_owned()))
        .collect()
}

#[test]
fn no_test_of_the_ri_batch_types_a_version_or_reads_a_source() {
    let found: Vec<_> = sources("src/gui/batch/ri_range", "rs")
        .iter()
        .flat_map(typed_versions_and_source_reads)
        .collect();
    assert!(found.is_empty(), "{found:?}");

    let sample = SourceText::new("sample.rs", "assert_eq!(stored.threshold_version, 3);")
        .expect("a Rust sample");
    assert_eq!(typed_versions_and_source_reads(&sample).len(), 1);
}

/// The `text` of every element of `file` whose own `clicked` handler makes `call`.
fn button_texts(file: &SourceText, call: &str) -> Vec<String> {
    let tree = SlintTree::new(file);
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(id, block)| {
            block.handler && block.name == "clicked" && tree.text(*id).contains(call)
        })
        .filter_map(|(_, block)| block.parent)
        .filter_map(|button| {
            tree.bindings(button)
                .into_iter()
                .find(|binding| binding.name == "text")
        })
        .map(|binding| binding.value)
        .collect()
}

#[test]
fn the_banner_and_the_palette_name_the_same_command() {
    const TITLE: &str = "Back to My View";
    let table = source("src/gui/commands/table/table_library.rs").literals();
    let title = table
        .iter()
        .skip_while(|literal| literal.text != "jobs.back_to_my_view")
        .nth(1)
        .map(|literal| literal.text.as_str());
    assert_eq!(title, Some(TITLE));

    let written = format!("\"{TITLE}\"");
    let desktop: Vec<_> = sources("ui", "slint")
        .iter()
        .flat_map(|file| button_texts(file, "RenderJobsModel.back_to_my_view()"))
        .collect();
    assert_eq!(desktop, vec![written.clone(); 3]);

    let browser = source("../../apps/pleochroma-web/ui/components/job_view_banner.slint");
    assert_eq!(button_texts(&browser, "JobViewModel.back()"), [written]);
}

#[test]
fn the_comments_of_the_job_screens_state_the_real_window() {
    let named: Vec<_> = sources("ui/components/render_jobs", "slint")
        .iter()
        .flat_map(|file| {
            file.comments()
                .into_iter()
                .filter(|comment| comment.text.contains("640"))
                .map(|comment| (file.path().to_owned(), comment.line, comment.text))
        })
        .collect();
    assert!(named.is_empty(), "{named:?}");

    let tree = SlintTree::new(&source("ui/app.slint"));
    let window = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some("MainWindow"))
        .expect("the main window");
    let least = |name: &str| {
        tree.bindings(window)
            .into_iter()
            .find(|binding| binding.name == name)
            .map(|binding| binding.value)
    };
    assert_eq!(least("min-width").as_deref(), Some("720px"));
    assert_eq!(least("min-height").as_deref(), Some("480px"));
}

#[test]
fn the_way_to_the_coordinator_is_a_menu_that_exists() {
    let written: Vec<_> = production_sources()
        .iter()
        .flat_map(ways_to_the_coordinator)
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    let (path, sentence) = &written[0];
    assert_eq!(path, "src/settings/model/output_settings.rs");

    let way: Vec<_> = sentence
        .split_once(" in ")
        .and_then(|(_, rest)| rest.strip_suffix(" first."))
        .map_or_else(Vec::new, |way| way.split(" > ").collect());
    assert_eq!(way, ["File", "Remote Rendering..."]);
    assert!(has_menu_item(way[0], way[1]), "{way:?}");

    let in_slint: Vec<_> = sources("ui", "slint")
        .iter()
        .flat_map(ways_to_the_coordinator)
        .collect();
    assert!(in_slint.is_empty(), "{in_slint:?}");
}

/// Whether `text` calls the coordinator a worker or a bare "remote". The remote library and
/// the remote coordinator are the right names.
fn loose_remote(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("remote worker")
        || text.match_indices("the remote").any(|(at, name)| {
            let rest = &text[at + name.len()..];
            !rest.starts_with(" coordinator") && !rest.starts_with(" library")
        })
}

#[test]
fn the_job_and_coordinator_dialogs_say_coordinator() {
    for hit in [
        "Draw this job on the remote worker only.",
        "with the remote's.",
        "sent to the remote in one",
        "It depends on the remote.",
    ] {
        assert!(loose_remote(hit), "{hit}");
    }
    for clean in [
        "Stop copying the remote library to this computer.",
        "the remote coordinator's designs",
        "Remote Only",
    ] {
        assert!(!loose_remote(clean), "{clean}");
    }

    let found: Vec<_> = [
        "ui/components/render_jobs/job_edit_dialog.slint",
        "ui/components/render_jobs/jobs_panel.slint",
        "ui/components/remote_worker_dialog.slint",
    ]
    .into_iter()
    .flat_map(parts)
    .flat_map(|file| {
        file.literals()
            .into_iter()
            .filter(|literal| loose_remote(&literal.text))
            .map(|literal| (file.path().to_owned(), literal.line, literal.text))
            .collect::<Vec<_>>()
    })
    .collect();
    assert!(found.is_empty(), "{found:?}");
}
