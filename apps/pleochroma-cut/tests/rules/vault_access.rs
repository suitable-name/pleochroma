//! Every library access of the shipped app, with the thread it runs on.
//!
//! Every access is classified by its containing function, form, and count. The worker handoffs
//! account for callbacks that queue the work. Unclassified accesses go to the shrinking
//! `known/vault_on_window_thread.tsv` list.

use std::collections::BTreeMap;

use pleochroma_cut_test_support::app_source::{parts, production_sources, source, sources};
use pleochroma_rules::{Breach, SourceText};

use super::{hits, known::assert_known};

mod handoffs;
mod library_copies;
mod sites;

use sites::{BEFORE_THE_FIRST_FRAME, ON_A_WORKER};

pub const RULE: &str = "vault_on_window_thread";

/// The forms that lock or read the library, searched for in every shipped file.
const FORMS: &[&str] = &[
    "db.lock()",
    "db.try_lock()",
    "db().lock()",
    "db_del.lock()",
    "db_mutex.lock()",
    "db_mutex.try_lock()",
    "database.lock()",
    "vault.lock()",
    "vault.try_lock()",
    "library.lock()",
    "with_read_connection_for(",
    "with_read_db(",
];

/// The forms under which some files hold the library by another name: a guard helper of the
/// render jobs, a tuple field and a handle taken from a weak reference.
const OTHER_NAMES: &[(&str, &str)] = &[
    ("src/gui/render_jobs/", "self.db()"),
    ("src/gui/render_jobs/", "deps.db()"),
    ("src/gui/rough_plan/saved/library_view.rs", "self.0.lock()"),
    ("src/gui/batch/mod.rs", "shared.lock()"),
];

struct ThreadSite {
    path: &'static str,
    reason: &'static str,
    accesses: &'static [(&'static str, &'static str, usize)],
}

/// The forms that count in the file at `path`.
fn forms_for(path: &str) -> Vec<&'static str> {
    let others = OTHER_NAMES
        .iter()
        .filter(|(prefix, _)| path.starts_with(prefix))
        .map(|&(_, form)| form);
    FORMS.iter().copied().chain(others).collect()
}

fn found_in(source: &SourceText) -> Vec<Breach> {
    hits(RULE, source, &forms_for(source.path()))
}

fn scoped_lines(file: &SourceText, head: &str, form: &str) -> Option<Vec<usize>> {
    let code = file.code();
    let mut starts = code.match_indices(head);
    let (start, _) = starts.next()?;
    if starts.next().is_some() {
        return None;
    }
    let body = crate::settle::body(file, head)?;
    let start_line = code[..start].bytes().filter(|&ch| ch == b'\n').count();
    let scoped = SourceText::new(file.path(), &body)?;
    Some(
        hits(RULE, &scoped, &[form])
            .into_iter()
            .map(|hit| hit.line + start_line)
            .collect(),
    )
}

fn classify(file: &SourceText, site: &ThreadSite, problems: &mut Vec<String>) -> Vec<Breach> {
    let mut remaining: Vec<_> = forms_for(file.path())
        .into_iter()
        .flat_map(|form| {
            hits(RULE, file, &[form])
                .into_iter()
                .map(move |hit| (form, hit))
        })
        .collect();
    if site.reason.trim().is_empty() {
        problems.push(format!(
            "{}: the worker classification has no reason",
            site.path
        ));
    }
    for &(head, form, expected) in site.accesses {
        let Some(lines) = scoped_lines(file, head, form) else {
            problems.push(format!("{}: missing or ambiguous {head}", site.path));
            continue;
        };
        if lines.len() != expected {
            problems.push(format!(
                "{}: {head} has {} of {form}, expected {expected}",
                site.path,
                lines.len(),
            ));
        }
        for line in lines {
            match remaining
                .iter()
                .position(|(name, hit)| *name == form && hit.line == line)
            {
                Some(index) => {
                    remaining.swap_remove(index);
                }
                None => problems.push(format!(
                    "{}:{line}: overlapping or unknown {form}",
                    site.path
                )),
            }
        }
    }
    remaining.into_iter().map(|(_, hit)| hit).collect()
}

#[test]
fn library_access_is_listed_with_its_thread() {
    let samples: &[(&str, usize)] = &[
        ("fn f() {\n    deps\n        .db()\n        .lock();\n}", 1),
        (
            "fn f() { Database::with_read_connection_for(path, &db, work); }",
            1,
        ),
        ("// db.lock()\nfn f() {}", 0),
        (r#"fn f() { let a = "db.lock()"; }"#, 0),
        ("#[cfg(test)]\nmod tests {\n    fn f() { db.lock(); }\n}", 0),
        ("fn f() { my_db.lock(); }", 0),
    ];
    for &(text, expected) in samples {
        let source = SourceText::new("a.rs", text)
            .unwrap_or_else(|| panic!("read sample"))
            .without_test_items(&["ui-harness"]);
        assert_eq!(found_in(&source).len(), expected, "{text}");
    }
    let mut sites = BTreeMap::new();
    for site in ON_A_WORKER.iter().chain(BEFORE_THE_FIRST_FRAME) {
        assert!(
            sites.insert(site.path, site).is_none(),
            "duplicate site: {}",
            site.path
        );
    }
    let mut problems = Vec::new();
    let mut breaches = Vec::new();
    for file in production_sources() {
        match sites.remove(file.path()) {
            Some(site) => breaches.extend(classify(&file, site, &mut problems)),
            None => breaches.extend(found_in(&file)),
        }
    }
    problems.extend(
        sites
            .keys()
            .map(|path| format!("missing production file: {path}")),
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_known(RULE, &breaches);
}

#[test]
fn worker_scope_cannot_cover_a_callback_at_the_same_file_count() {
    let site = ThreadSite {
        path: "a.rs",
        reason: "a worker",
        accesses: &[("fn work(", "db.lock()", 1)],
    };
    for (text, problems, unclassified) in [
        ("fn work() { db.lock(); }\nfn click() {}", 0, 0),
        ("fn work() {}\nfn click() { db.lock(); }", 1, 1),
        ("fn work() { db.try_lock(); }\nfn click() {}", 1, 1),
        ("fn another() { db.lock(); }", 1, 1),
        ("fn work() { db.lock(); }\nfn work() {}", 1, 1),
    ] {
        let file = SourceText::new(site.path, text).expect("a Rust sample");
        let mut errors = Vec::new();
        assert_eq!(found_in(&file).len(), 1);
        assert_eq!(
            classify(&file, &site, &mut errors).len(),
            unclassified,
            "{text}"
        );
        assert_eq!(errors.len(), problems, "{text}: {errors:?}");
    }
}

/// The hand-off of a planned stone holds no library handle: the desk has the library, and the
/// write of the color takes the database it is given on the worker.
#[test]
fn the_planned_stone_holds_no_library_handle() {
    let code = |file: &str| -> String {
        source(file)
            .code()
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect()
    };
    let link = code("src/gui/rough_colour/adopt_link.rs");
    assert!(!link.contains("Database"));
    let stone = code("src/gui/editor/callbacks/tier_actions/planned_stone.rs");
    assert!(!stone.contains("Mutex<Database>"));
    assert!(!stone.contains("db.lock()"));
}

/// The vault desk is the only holder of the window's library identity: no other keeper of it
/// is named anywhere in the app.
#[test]
fn no_window_identity_lives_outside_the_desk() {
    let mut found = Vec::new();
    for source in sources("src", "rs") {
        let code = source.code();
        for name in ["window_vault", "remember_window_vault"] {
            if code.contains(name) {
                found.push(format!("{}: {name}", source.path()));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// A request to the remote library that fails is worded in one place, and no public read of
/// the library list stands without a caller.
#[test]
fn every_failed_remote_request_uses_one_wording() {
    const SENTENCE: &str = "Could not reach the remote library";
    let mut holders = Vec::new();
    for source in production_sources() {
        for literal in source.literals() {
            for _ in literal.text.matches(SENTENCE) {
                holders.push(source.path().to_owned());
            }
        }
    }
    assert_eq!(holders, ["src/gui/library/remote.rs"]);

    let mut found = Vec::new();
    for source in sources("src", "rs") {
        let code = source.code();
        let comments = source.comments();
        for name in [
            "fetch_diagram_list_with_options",
            "fn fetch_diagram_list(",
            "current_filtered_entry_ids",
        ] {
            if code.contains(name) || comments.iter().any(|line| line.text.contains(name)) {
                found.push(format!("{}: {name}", source.path()));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The app asks a remote library for a design's files, never for its `.asc` text alone.
#[test]
fn the_app_sends_no_request_for_the_text_alone() {
    let holders: Vec<String> = sources("src", "rs")
        .into_iter()
        .filter(|file| file.code().contains("FetchDesignSource"))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(holders.is_empty(), "{holders:?}");
}

/// The Material Reference window has no library code of its own: the vault owns its queries.
#[test]
fn the_reference_holds_no_library_code_of_its_own() {
    let reference: Vec<SourceText> = production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with("src/gui/material_reference/"))
        .collect();
    assert!(!reference.is_empty());
    for file in &reference {
        // The window's button "Compute RI Ranges..." opens the batch; it names no table.
        let code = file.code_and_strings().replace("compute_ri_ranges", "");
        for form in ["rusqlite", "diagram_entries", "ri_ranges"] {
            assert!(!code.contains(form), "{} holds {form}", file.path());
        }
    }
}

/// The vault crate owns the statements that change a title or a shape.
#[test]
fn the_app_holds_no_statement_for_title_and_shape() {
    for file in parts("src/gui/library/local/organize.rs") {
        for literal in file.literals() {
            for form in ["SET title", "SET shape"] {
                assert!(
                    !literal.text.contains(form),
                    "{} holds {form:?}",
                    file.path()
                );
            }
        }
    }
}

/// An in-memory library has no path, so no path is compared with the name SQLite gives it, and
/// no second way to copy the color variants of a material stands beside the material save.
#[test]
fn no_path_is_compared_with_the_memory_name() {
    for file in production_sources() {
        if !file.path().starts_with("src/gui/optics/") {
            continue;
        }
        for literal in file.literals() {
            assert!(!literal.text.contains(":memory:"), "{}", file.path());
        }
        let code = file.code();
        for name in ["copy_color_variants", "fn copy_rows"] {
            assert!(!code.contains(name), "{} holds {name}", file.path());
        }
    }
}

/// The vault crate owns the color variant table: the app holds no statement of it.
#[test]
fn the_table_has_one_definition() {
    for file in production_sources() {
        for literal in file.literals() {
            assert!(
                !literal.text.contains("material_color_variants"),
                "{}: {}",
                file.path(),
                literal.text
            );
        }
        let code = file.code();
        for name in ["VARIANT_SCHEMA", "write_claim"] {
            assert!(!code.contains(name), "{} holds {name}", file.path());
        }
    }
}

/// Stored results go only when the design of a row is replaced, which is the save of a design.
/// The metadata dialog changes no stone, so it deletes and reloads no stored result.
#[test]
fn only_the_save_of_a_design_deletes_its_results() {
    let mut callers = Vec::new();
    for file in production_sources() {
        if !file.path().starts_with("src/gui/") {
            continue;
        }
        let code = file.code();
        let calls = code.matches("invalidate_caches(").count()
            - code.matches("fn invalidate_caches(").count();
        callers.extend(std::iter::repeat_n(file.path().to_owned(), calls));
    }
    assert_eq!(callers, ["src/gui/editor/native_io/catalogue_atomic.rs"]);

    let metadata = source("src/gui/library/detail/metadata.rs").code();
    for form in ["geometry_changed", "invalidate_committed("] {
        assert!(!metadata.contains(form), "metadata.rs holds {form}");
    }
}

/// No failed read of the marks of the list is dropped without a line in the log.
#[test]
fn a_failed_tag_read_is_logged() {
    let code = source("src/gui/library/search/fetch.rs")
        .without_test_items(&[])
        .code();
    for read in ["tags_for_entries(", "planner_excluded_among("] {
        let (_, rest) = code
            .split_once(read)
            .unwrap_or_else(|| panic!("fetch.rs calls {read}"));
        let statement = rest.split(';').next().unwrap_or_default();
        assert!(statement.contains("warn!"), "{read}: {statement}");
        assert!(
            !statement.contains("unwrap_or_default()"),
            "{read}: {statement}"
        );
    }
}

/// The app wires and the crates decide: the library rows are changed by the vault, and the
/// filter replies of a remote library are read by `browse`.
#[test]
fn the_app_changes_library_rows_through_the_crates() {
    for file in parts("src/gui/library/local/organize.rs") {
        for literal in file.literals() {
            for form in ["INSERT ", "UPDATE ", "DELETE FROM"] {
                assert!(
                    !literal.text.contains(form),
                    "{} holds {form:?}",
                    file.path()
                );
            }
        }
    }
    let remote = source("src/gui/library/remote.rs")
        .without_test_items(&[])
        .code();
    for form in [
        "LibraryResponse::FilterOptions",
        "LibraryResponse::IncompleteFilterOptions",
    ] {
        assert!(!remote.contains(form), "remote.rs holds {form}");
    }
}

/// One thread asks the remote library, started in one place.
#[test]
fn one_place_asks_the_remote_library() {
    let count = |form: &str| -> Vec<String> {
        production_sources()
            .iter()
            .flat_map(|file| hits("library_request", file, &[form]))
            .map(|hit| hit.path)
            .collect()
    };
    for gone in ["spawn_library_request", "fn run_request<"] {
        assert_eq!(count(gone), [] as [String; 0], "{gone}");
    }
    // `hits` reads code without its strings, so a thread's name is looked for in the text that
    // keeps them. One entry per call.
    let naming = |form: &str| -> Vec<String> {
        production_sources()
            .iter()
            .flat_map(|file| {
                let text: String = file.code_and_strings().split_whitespace().collect();
                vec![file.path().to_owned(); text.matches(form).count()]
            })
            .collect()
    };
    assert_eq!(
        naming("start_thread(\"library-request\""),
        [] as [String; 0]
    );
    assert_eq!(
        naming("run_in_background(\"library-request\""),
        ["src/gui/library/remote.rs"]
    );
}

/// The trials' catalogue reads whole lists, takes the library lock once when it is made, and
/// asks the desk after that.
#[test]
fn the_catalogue_reads_patterns_and_zones_as_lists() {
    const FILE: &str = "src/gui/editor/trials/default_axis.rs";
    let code: String = source(FILE)
        .code()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    for form in ["load_material_", "try_lock("] {
        assert!(!code.contains(form), "{FILE} holds {form}");
    }
    let site = BEFORE_THE_FIRST_FRAME
        .iter()
        .find(|site| site.path == FILE)
        .expect("the trials catalogue is classified");
    assert_eq!(site.accesses, [("fn new(", "db.lock()", 1)]);

    assert_eq!(code.matches(".lock()").count(), 1);
    let (_, from_new) = code.split_once("fnnew(").expect("the constructor is there");
    let new = from_new.split("fn").next().unwrap_or_default();
    assert!(new.contains(".lock()"), "the lock stands outside `new`");

    assert!(!include_str!("known/vault_on_window_thread.tsv").contains(FILE));
}

/// The Material Editor asks the desk: no thread of its own waits for the library.
#[test]
fn the_material_editor_has_no_waiting_thread() {
    for source in sources("src", "rs") {
        assert!(!source.code().contains("prefill_wait"), "{}", source.path());
    }
}

/// Whether `first` stands in `body`, and before the first `second` when there is one.
fn call_order(body: &str, first: &str, second: &str) -> bool {
    body.find(first)
        .is_some_and(|at| body.find(second).is_none_or(|other| at < other))
}

/// The look reads the write counts and may start a read, so it is done before the render
/// context is locked, which the render thread takes every frame.
#[test]
fn the_saved_variants_are_looked_up_before_the_render_context_is_locked() {
    const LOOK: &str = "saved_for(";
    const LOCK: &str = "RenderContext::lock(";
    for (text, expected) in [
        ("saved_for(ui); RenderContext::lock(c);", true),
        ("RenderContext::lock(c); saved_for(ui);", false),
        ("saved_for(ui);", true),
        ("RenderContext::lock(c);", false),
    ] {
        assert_eq!(call_order(text, LOOK, LOCK), expected, "{text}");
    }

    let view = source("src/gui/editor/view/inspector.rs");
    for item in ["fn refresh_design_settings(", "fn refresh_body_colors("] {
        let body = crate::settle::body(&view, item).unwrap_or_else(|| panic!("no {item}"));
        assert!(call_order(&body, LOOK, LOCK), "{item}");
    }
    assert_eq!(view.code().matches("saved_variants(").count(), 1);
    let look = crate::settle::body(&view, "fn saved_for(").expect("fn saved_for is there");
    assert!(look.contains("saved_variants("));
}

/// The callback of the export's file dialog runs on the window thread: it only starts the
/// worker, which looks at the destination.
#[test]
fn the_export_callback_reads_no_file() {
    let transfer = source("src/gui/rough_plan/saved/transfer.rs");
    let body = crate::settle::body(&transfer, "fn ask_export_path(").expect("the dialog is there");
    assert!(
        body.contains("export_to_file("),
        "the worker is not started"
    );
    for form in [
        "observe(",
        "metadata(",
        "exists(",
        "File::open(",
        "read_to_string(",
        "destination_identity(",
        "canonicalize(",
    ] {
        assert_eq!(body.matches(form).count(), 0, "{form}");
    }
}

/// A file that changes while the plan is read is refused only when the destination was looked
/// at first.
#[test]
fn the_export_looks_before_it_builds_the_text() {
    let transfer = source("src/gui/rough_plan/saved/transfer.rs");
    let body = crate::settle::body(&transfer, "fn export_to_file(").expect("the export is there");
    assert!(body.contains("export_text("), "{body}");
    assert!(call_order(&body, "observe(", "export_text("), "{body}");
}

/// Start Video Export makes no folder on the window thread, and the name of a video is worked
/// out without a capture of the scene.
#[test]
fn the_start_of_a_video_touches_no_disk() {
    let direct = source("src/gui/tilt/video_export/direct.rs").code();
    for form in ["VideoFolder", "ownership"] {
        assert!(!direct.contains(form), "direct.rs holds {form}");
    }
    let naming = source("src/gui/tilt/video_export/naming.rs")
        .without_test_items(&[])
        .code();
    assert!(
        !naming.contains("SceneSnapshot::capture"),
        "naming.rs takes a capture"
    );
}

/// The color actions of the Stone tab read the library over the desk only.
#[test]
fn no_color_action_reads_the_library_on_the_window_thread() {
    const ACTIONS: &str = "src/gui/editor/render_color/color_variants.rs";
    let list = include_str!("known/vault_on_window_thread.tsv");
    for file in [
        ACTIONS,
        "src/gui/editor/render_color/color_variants/save.rs",
    ] {
        assert!(!list.contains(file), "{file}");
    }
    let code = source(ACTIONS).without_test_items(&[]).code();
    assert_eq!(code.matches("saved_variants(").count(), 0);
}

/// The library is counted where it changes: the start-up load and the choices of a refresh.
#[test]
fn a_search_does_not_count_the_library() {
    let mut callers = BTreeMap::new();
    for file in production_sources() {
        if !file.path().starts_with("src/gui/library") {
            continue;
        }
        let count = file.code().matches("get_total_count(").count();
        if count > 0 {
            callers.insert(file.path().to_owned(), count);
        }
    }
    let expected = BTreeMap::from([
        ("src/gui/library/diagram_list.rs".to_owned(), 1),
        ("src/gui/library/diagram_list/choices.rs".to_owned(), 1),
    ]);
    assert_eq!(callers, expected);
}

/// One counter says whether an answer of the list is wanted, and one worker runs the local
/// queries.
#[test]
fn the_second_counter_is_gone() {
    // Built from parts, so this file does not name it.
    let gone = concat!("remote_search", "_request");
    for file in sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
        .chain(sources("tests", "rs"))
    {
        assert!(!file.text().contains(gone), "{}", file.path());
    }
    for file in sources("src/gui/library/search", "rs") {
        let text = file.code_and_strings();
        for form in [
            concat!("Builder", "::new()"),
            concat!("start_thread(", "\"library-search\""),
        ] {
            assert!(!text.contains(form), "{} holds {form}", file.path());
        }
    }
}

/// A drag of the crystal axis writes its angles alone: the material and the zones of the rough
/// color are read at a sync.
#[test]
fn a_live_drag_reads_neither_the_material_nor_the_zones() {
    let panel = source("src/gui/rough_plan/axis/panel.rs");
    let body = crate::settle::body(&panel, "fn set_live(").expect("fn set_live is there");
    assert!(body.contains("push_angles("), "{body}");
    for form in [" push(", "colour_zones", "known_material"] {
        assert!(!body.contains(form), "set_live holds {form}");
    }
}

/// Measuring the rough builds its solid, so a re-fit does it on its worker and never when its
/// answer lands.
#[test]
fn nothing_measures_the_rough_when_a_refit_lands() {
    let jobs = source("src/gui/rough_plan/axis/stone/jobs.rs");
    assert_eq!(jobs.code().matches(".measure()").count(), 1);
    let worker = crate::settle::body(&jobs, "fn refit_on_worker(").expect("the worker's half");
    assert!(worker.contains(".measure()"), "{worker}");
    let stone = source("src/gui/rough_plan/axis/stone.rs").code();
    assert_eq!(stone.matches(".measure()").count(), 0);
}

/// Whether a rough has a mesh is read from the registry's table. Asking for the mesh itself
/// builds one that nobody holds, which takes seconds for a big scan.
#[test]
fn a_click_never_asks_for_a_mesh_to_see_whether_there_is_one() {
    for (file, item) in [
        ("src/gui/rough_plan/inclusions.rs", "fn push("),
        ("src/gui/rough_plan/carat.rs", "fn scales_in_background("),
    ] {
        let body = crate::settle::body(&source(file), item)
            .unwrap_or_else(|| panic!("{file} has no {item}"));
        for form in ["hull::mesh(", ".mesh()"] {
            assert!(!body.contains(form), "{file}: {item} holds {form}");
        }
        assert!(body.contains("has_mesh()"), "{file}: {item} does not ask");
    }
}
