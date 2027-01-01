//! The settle step of the browser: which handlers begin with it, in which order it asks its
//! owners, and what it reads through the shared functions.

use pleochroma_rules::{SourceText, flat};

use super::{assigns, common::sources, common::web_app, rust_source, whole_file};

/// The handlers that read or step the design: the file below `src/` and the callback.
const SETTLED_FIRST: &[(&str, &str)] = &[
    ("app/callbacks.rs", "on_save_asc"),
    ("app/callbacks.rs", "on_save_gcs"),
    ("app/callbacks.rs", "on_save_design"),
    ("app/callbacks.rs", "on_download_cutting_sheet"),
    ("app/callbacks.rs", "on_download_cutting_sheet_pdf"),
    ("app/callbacks.rs", "on_download_diagram"),
    ("app/callbacks.rs", "on_export_png"),
    ("app/callbacks.rs", "on_undo"),
    ("app/callbacks.rs", "on_redo"),
    ("library/mod.rs", "on_save_current"),
    ("editor/edit.rs", "on_solve"),
    ("editor/optimize/mod.rs", "on_run"),
    ("editor/deep_solve/mod.rs", "on_run"),
    ("editor/retarget/mod.rs", "on_open"),
    ("editor/sweep/mod.rs", "on_open_dialog"),
    ("editor/paths/mod.rs", "on_look_at_design"),
    ("editor/paths/mod.rs", "on_explore"),
    ("editor/trials/actions.rs", "on_keep_trial"),
    ("editor/raw_text.rs", "on_open"),
    ("editor/cutting_mode/screen.rs", "on_open_requested"),
    ("metrics/tilt.rs", "on_run"),
    ("render/jobs.rs", "on_add_to_queue"),
    ("render/optical.rs", "on_look_at_design"),
    ("editor/edit.rs", "on_remove_tier"),
    ("editor/edit.rs", "on_duplicate_tier"),
    ("editor/edit.rs", "on_move_tier"),
    ("editor/edit.rs", "on_toggle_detach"),
    ("editor/edit.rs", "on_adopt"),
    ("editor/edit.rs", "on_pin"),
    ("editor/edit.rs", "on_flip_block"),
    ("editor/edit.rs", "on_add_anchor"),
    ("editor/edit.rs", "on_delete_selected"),
    ("editor/edit.rs", "on_remove_multi"),
    ("editor/edit.rs", "on_adopt_all"),
    ("editor/edit.rs", "on_adopt_selected"),
    ("editor/edit.rs", "on_generate_steps"),
    ("editor/edit.rs", "on_mirror_to_other_block"),
    ("editor/edit_add.rs", "on_add_tier"),
    ("editor/edit_add.rs", "on_add_preset"),
    ("editor/orbit_tools.rs", "on_complete_orbit"),
    ("editor/orbit_tools.rs", "on_mirror_indices"),
    ("editor/orbit_tools.rs", "on_complete_orbit_selected"),
    ("editor/orbit_tools.rs", "on_mirror_indices_selected"),
    ("editor/history.rs", "on_history_jump"),
    ("editor/inspector/facets.rs", "on_facet_toggle_detach"),
    ("editor/inspector/facets.rs", "on_facet_remove"),
    ("editor/inspector/facets.rs", "on_facet_add"),
    ("editor/inspector/facets.rs", "on_rotate"),
    ("editor/inspector/facets.rs", "on_mirror"),
    ("editor/inspector/form.rs", "on_remove_relation"),
    ("editor/inspector/preform.rs", "on_apply_preform"),
    ("editor/settings/mod.rs", "on_apply_symmetry"),
    ("editor/settings/gear.rs", "on_apply_gear"),
    ("editor/optimize/mod.rs", "on_apply"),
    ("editor/deep_solve/mod.rs", "on_pin"),
    ("editor/retarget/mod.rs", "on_apply"),
    ("editor/sweep/mod.rs", "on_run"),
    ("editor/sweep/mod.rs", "on_run_2d"),
    ("editor/sweep/mod.rs", "on_use_selected"),
    ("editor/sweep/mod.rs", "on_use_cells"),
    ("editor/sweep/mod.rs", "on_refine"),
    ("editor/paths/mod.rs", "on_explore_again"),
    ("editor/paths/mod.rs", "on_explore_further"),
    ("editor/paths/mod.rs", "on_explore_again_without_meet_points"),
    ("editor/paths/mod.rs", "on_compare"),
    ("editor/paths/mod.rs", "on_apply"),
    ("editor/paths/mod.rs", "on_apply_step"),
    ("editor/paths/mod.rs", "on_keep_as_trial"),
    ("editor/paths/mod.rs", "on_save_as_variant"),
    ("editor/baseline/mod.rs", "on_compare"),
    ("editor/compare/mod.rs", "on_open_snapshot"),
    ("editor/compare/actions.rs", "on_open_optimize"),
    ("editor/compare/actions.rs", "on_keep"),
    ("editor/tune/actions.rs", "on_set_baseline"),
    ("editor/trials/actions.rs", "on_restore"),
    ("editor/trials/actions.rs", "on_compare"),
    ("editor/trials/actions.rs", "on_set_as_baseline"),
    ("editor/trials/actions.rs", "on_save_as_variant"),
    ("editor/trials/actions.rs", "on_rescore"),
    ("editor/trials/actions.rs", "on_measure_pattern"),
    ("editor/variants/mod.rs", "on_open_variant"),
    ("editor/variants/mod.rs", "on_compare_pictures"),
    ("editor/variants/mod.rs", "on_compare_text"),
    ("editor/verdict.rs", "on_fix_reason"),
    ("editor/stone/pattern.rs", "on_pattern_edit"),
    ("editor/stone/pattern.rs", "on_pattern_reset"),
    ("editor/stone/pattern.rs", "on_typical_chosen"),
    ("views/manip/pick.rs", "on_pick_toggled"),
    ("views/manip/pick.rs", "on_meet_pick_clear"),
];

/// Whether every one of `calls` stands in `body`, in that order.
fn in_order(body: &str, calls: &[&str]) -> bool {
    let places: Vec<Option<usize>> = calls.iter().map(|call| body.find(call)).collect();
    places.iter().all(Option::is_some) && places.windows(2).all(|pair| pair[0] < pair[1])
}

/// The body of the item of `file` (below `src/`) that begins with `head`.
fn body_of(file: &str, head: &str) -> String {
    rust_source(&format!("src/{file}"))
        .block_after(head)
        .expect(head)
}

/// The order in which the settle step asks its owners.
const STEP: [&str; 5] = [
    "nudge::flush(",
    "inspector::refresh(",
    "settle_forms(",
    "settle_cell(",
    "settle_fields(",
];

/// Fails when the settle step asks its owners in another order or leaves one out, a place
/// outside the handlers does not use the step it needs, or an owner calls the whole step.
#[test]
fn the_settle_step_asks_every_owner_in_its_order() {
    if web_app().is_none() {
        return;
    }
    let step = body_of("editor/mod.rs", "pub fn settle_typed(");
    assert!(in_order(&step, &STEP), "{step}");
    assert!(
        step.trim_end().ends_with("settings::settle_details(ctx)"),
        "{step}"
    );
    let fields = body_of("editor/mod.rs", "pub fn settle_fields(");
    assert!(
        in_order(
            &fields,
            &[
                "settle_annotations(",
                "settle_yield(",
                "settle_angle(",
                "settle_index(",
                "settle_note(",
            ]
        ),
        "{fields}"
    );
    assert!(!in_order(
        "settle_cell(ctx) && settle_forms(ctx)",
        &["settle_forms(", "settle_cell("]
    ));

    for file in ["views/manip/drag.rs", "views/manip/slice.rs"] {
        let body = body_of(file, "fn begin(");
        assert!(
            body.starts_with("if !crate::editor::settle_in_place(ctx)"),
            "{file}: {body:.200}"
        );
    }
    let pressed = body_of("views/manip/axis_drag.rs", "fn pressed(");
    assert!(
        in_order(
            &pressed,
            &["handle_grab_allowed(", "settle_in_place(", "let started"]
        ),
        "{pressed}"
    );
    let accept = body_of("editor/tune/actions.rs", "fn accept(");
    assert!(
        accept.starts_with("if !crate::editor::trials::can_record()"),
        "{accept:.200}"
    );
    assert!(
        in_order(
            &accept,
            &["can_record()", "settle_typed(", "record_trial("]
        ),
        "{accept}"
    );
    let select = body_of("views/mod.rs", "pub fn select_tier(");
    assert!(
        select.starts_with("let _ = crate::editor::inspector::settle_annotations(ctx);"),
        "{select:.200}"
    );
    assert!(!select.contains("settle_typed("), "{select}");
    let inspector = body_of("editor/inspector/mod.rs", "pub fn wire(");
    assert!(
        in_order(&inspector, &["on_place_left", "settle_fields("]),
        "{inspector}"
    );

    for (file, head) in [
        ("editor/inspector/form.rs", "pub(super) fn wire("),
        ("editor/inspector/concave.rs", "pub(super) fn wire("),
        ("editor/nudge.rs", "pub fn wire("),
        ("editor/table.rs", "pub fn wire("),
    ] {
        let whole = flat(&rust_source(&format!("src/{file}")).code());
        let wired = body_of(file, head);
        assert_eq!(
            whole.matches("settle_typed(").count(),
            wired.matches("settle_typed(").count(),
            "{file}"
        );
    }
}

/// Fails when the yield fields or the details are read by the page's own rules again.
#[test]
fn the_page_reads_the_yield_fields_and_the_details_through_the_shared_functions() {
    if web_app().is_none() {
        return;
    }
    let read = |file: &str| flat(&rust_source(&format!("src/editor/{file}")).code());
    let preform = read("inspector/preform.rs");
    for wanted in ["yield_edit(", "design_width_text(", "design_gravity_text("] {
        assert!(preform.contains(wanted), "{wanted}");
    }
    assert!(!preform.contains("parse_yield_form("));
    let settings = read("settings/mod.rs");
    for wanted in ["details_edit(", "printed_texts("] {
        assert!(settings.contains(wanted), "{wanted}");
    }
    assert!(!settings.contains("split_lines("));
    let push = read("settings/push.rs");
    for wanted in ["details_texts(", "printed_texts("] {
        assert!(push.contains(wanted), "{wanted}");
    }
}

/// Whether the handler `callback` of the flat code `code` applies the typed texts before it
/// does anything else; `None` when `code` registers no such handler.
fn settles_first(code: &str, callback: &str) -> Option<bool> {
    let (_, handler) = code.split_once(&format!(".{callback}(move |"))?;
    let (_, body) = handler.split_once('|')?;
    Some(
        body.trim_start()
            .starts_with("{ if crate::editor::settle_typed("),
    )
}

/// Fails when a handler reads or steps the design before the typed texts are applied, or the
/// Material list or the index field write the design's values themselves.
#[test]
fn every_action_on_the_design_settles_the_typed_text_first() {
    let Some(app) = web_app() else {
        return;
    };
    for (file, callback) in SETTLED_FIRST {
        let code = flat(&rust_source(&format!("src/{file}")).code());
        assert_eq!(
            settles_first(&code, callback),
            Some(true),
            "{file}: {callback}"
        );
    }
    for (sample, settled) in [
        (
            "model.on_a(move || { if crate::editor::settle_typed(&c) { a(&c); } });",
            true,
        ),
        ("model.on_a(move || a(&c));", false),
        (
            "model.on_a(move |id| { b(&c); if crate::editor::settle_typed(&c) { a(&c); } });",
            false,
        ),
    ] {
        assert_eq!(settles_first(sample, "on_a"), Some(settled), "{sample}");
    }
    for (file, head) in [
        ("src/editor/unsaved.rs", "pub fn confirm_discard("),
        ("src/editor/variants/actions.rs", "pub(super) fn begin_save("),
        // The Tune card, the palette and the lessons call these two directly.
        ("src/editor/baseline/mod.rs", "pub fn set_from_design_now("),
        ("src/editor/baseline/compare.rs", "pub fn open_compare("),
    ] {
        let body = rust_source(file).block_after(head).expect(head);
        assert!(
            body.starts_with("if !crate::editor::settle_typed(ctx) { return; }"),
            "{file}: {body:.200}"
        );
    }

    let model = whole_file("editor/stone_model.slint");
    assert!(
        model.contains("in property <int> material-index"),
        "{model}"
    );
    for banned in [
        "ri-override-text",
        "callback material-chosen",
        "callback color-chosen",
    ] {
        assert!(!model.contains(banned), "{banned}");
    }
    for (path, text) in sources(&app, "ui", "slint") {
        let source = SourceText::new(&path, &text).expect("a Slint file");
        let folded = SourceText::new(&path, &source.folded()).expect("a Slint file");
        assert!(
            !assigns(&flat(&folded.code()), "StoneModel.material-index"),
            "{path}"
        );
    }
}
