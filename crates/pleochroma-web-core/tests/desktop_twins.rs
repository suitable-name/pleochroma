//! Pins the browser's relation controls and pick mode controls to the desktop's words and
//! shapes.
//!
//! The words and declarations are checked as text here; what the controls do is driven by
//! the web app's page tests (`relations`, `meet_pick`). The relation rows, the ladder form,
//! the pick mode state machine and the Meet Point row's values are tested in
//! `pleochroma-editor`. The checks skip when the apps are not next to this crate.

mod common;

use common::{sources, web_app};
use pleochroma_rules::{SlintTree, SourceText, squeezed};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// `text` with every run of whitespace folded to one space.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of `relative` among the web app's source files, which `all` must contain.
fn source_of<'a>(all: &'a [(String, String)], relative: &str) -> &'a str {
    all.iter().find(|(path, _)| path == relative).map_or_else(
        || panic!("the web app has no {relative}"),
        |(_, text)| text.as_str(),
    )
}

/// The text of the desktop app's file `relative`, or `None` when the desktop app is not
/// next to this crate.
fn desktop_source(relative: &str) -> Option<String> {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-cut");
    source_in(&app, relative)
}

/// The text of `relative` in the app at `app`; `None` when there is no app.
///
/// # Panics
/// When the app is there and the file cannot be read: it was moved or renamed.
fn source_in(app: &Path, relative: &str) -> Option<String> {
    let path = app.join(relative);
    app.join("ui").is_dir().then(|| {
        fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
    })
}

/// A folder of the test's own, removed when it goes, also after a failed assertion.
struct ScratchFolder(PathBuf);

impl Drop for ScratchFolder {
    fn drop(&mut self) {
        // Nothing to remove is fine: the folder may never have been made.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_desktop_file_that_is_gone_is_an_error() {
    let folder = ScratchFolder(std::env::temp_dir().join(format!(
        "pleochroma-desktop-twins-{}",
        std::process::id()
    )));
    assert_eq!(source_in(&folder.0, "ui/a.slint"), None);

    fs::create_dir_all(folder.0.join("ui")).expect("the scratch folder is made");
    fs::write(folder.0.join("ui/a.slint"), "a").expect("the scratch file is written");
    assert_eq!(source_in(&folder.0, "ui/a.slint").as_deref(), Some("a"));

    let message = std::panic::catch_unwind(|| source_in(&folder.0, "ui/b.slint"))
        .err()
        .and_then(|error| error.downcast::<String>().ok())
        .expect("a moved file is a panic");
    assert!(
        message.contains("cannot read") && message.contains("b.slint"),
        "{message}"
    );
}

#[test]
fn the_relation_controls_carry_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let toolbar = folded(source_of(&slint, "ui/editor/tier_table_toolbar.slint"));
    assert!(
        toolbar.contains("\"Keep Linked\""),
        "the Steps / Mirror panel has no Keep Linked tick"
    );
    let tier_form = folded(source_of(&slint, "ui/editor/inspector_tier.slint"));
    assert!(
        tier_form.contains("\"Remove Relation\""),
        "the Tier tab has no Remove Relation button"
    );
    // The tooltips carry the desktop's words without its glossary pointer.
    let keep_linked_tip = "Later changes to the first tier move the others by the same steps.";
    let remove_tip = "The tier keeps its current angle and stops following the tiers it reads.";
    assert!(
        toolbar.contains(keep_linked_tip),
        "Keep Linked's tooltip is missing"
    );
    assert!(
        tier_form.contains(remove_tip),
        "Remove Relation's tooltip is missing"
    );
    assert!(!toolbar.contains("See the glossary."));
    assert!(!tier_form.contains("See the glossary."));
    // Both labels occur in the desktop files they mirror.
    let Some(desktop_panel) =
        desktop_source("ui/components/editor_tier_table/steps_mirror_panel.slint")
    else {
        return;
    };
    assert!(
        desktop_panel.contains("\"Keep Linked\""),
        "the desktop's Steps / Mirror panel no longer says Keep Linked"
    );
    let Some(desktop_form) =
        desktop_source("ui/components/editor_inspector/tier_form_tab/angle_rows.slint")
    else {
        return;
    };
    assert!(
        desktop_form.contains("\"Remove Relation\""),
        "the desktop Tier form no longer says Remove Relation"
    );
}

/// Fails when a panel asks nothing for a blank field: the session names what is missing.
#[test]
fn the_browser_panel_has_no_guard() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let toolbar = folded(source_of(&slint, "ui/editor/tier_table_toolbar.slint"));
    let desktop = desktop_source("ui/components/editor_tier_table/steps_mirror_panel.slint");
    for text in [Some(toolbar.as_str()), desktop.as_deref()]
        .into_iter()
        .flatten()
    {
        for field in [
            "step-name",
            "step-count",
            "step_name_edit",
            "step_count_edit",
        ] {
            assert!(
                !text.contains(&format!("{field}.text != \"\"")),
                "Generate is guarded by a blank {field}"
            );
        }
    }
    assert!(
        toolbar.contains("A blank name gives the next free codes."),
        "the browser does not say what a blank name does"
    );
}

/// The two tier table toolbars, the browser's and the desktop's, as (path, text); `None` when
/// one of the apps is not next to this crate.
fn tier_toolbars() -> Option<[(&'static str, String); 2]> {
    const WEB: &str = "ui/editor/tier_table_toolbar.slint";
    const DESKTOP: &str = "ui/components/editor_tier_table/tier_table_toolbar.slint";
    let app = web_app()?;
    let slint = sources(&app, "ui", "slint");
    let web = source_of(&slint, WEB).to_owned();
    let desktop = desktop_source(DESKTOP)?;
    Some([(WEB, web), (DESKTOP, desktop)])
}

#[test]
fn the_group_delete_hint_is_the_same_on_both_and_says_one_step() {
    let Some(toolbars) = tier_toolbars() else {
        return;
    };
    for (path, text) in toolbars {
        let toolbar = folded(&text);
        assert!(
            toolbar.contains("\"Delete every selected tier, as one Undo step.\""),
            "{path}: the group's Delete does not promise one step"
        );
        assert!(!toolbar.contains("Undo step per tier"), "{path}");
    }
}

/// For every button or menu item of the toolbar whose `text` is `label`: whether a lesson's
/// lock on the tier table switches it off.
fn tier_locks(path: &str, text: &str, label: &str) -> Vec<bool> {
    let source = SourceText::new(path, text).unwrap_or_else(|| panic!("cannot read {path}"));
    let tree = SlintTree::new(&source);
    let quoted = format!("\"{label}\"");
    (0..tree.blocks().len())
        .filter_map(|id| {
            let bindings = tree.bindings(id);
            let named = bindings
                .iter()
                .any(|binding| binding.name == "text" && binding.value == quoted);
            named.then(|| {
                bindings.iter().any(|binding| {
                    matches!(binding.name.as_str(), "locked" | "enabled")
                        && binding.value.replace('-', "_").contains("allows_tier_table")
                })
            })
        })
        .collect()
}

#[test]
fn the_browser_locks_what_changes_the_design_only() {
    let Some(toolbars) = tier_toolbars() else {
        return;
    };
    for (path, text) in toolbars {
        for label in ["Select", "Clear"] {
            assert_eq!(tier_locks(path, &text, label), [false], "{path}: {label}");
        }
        for label in ["Adopt All", "Delete", "Adopt Sel.", "Offset"] {
            assert_eq!(tier_locks(path, &text, label), [true], "{path}: {label}");
        }
    }
}

#[test]
fn both_programs_show_the_shared_sentence() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let Some(desktop) =
        desktop_source("src/gui/editor/callbacks/tier_actions/tier_generation.rs")
    else {
        return;
    };
    for text in [source_of(&rust, "src/editor/edit.rs"), desktop.as_str()] {
        let handler = folded(text);
        assert!(!handler.contains("Mirrored to"));
        assert!(handler.contains("mirrored.sentence()"));
        assert!(handler.contains("lost_meets()"));
    }
}

/// One `pick_*` property or callback of a model file as a normalised declaration: the name in
/// kebab-case and a property's default value left out (`in-out property <bool> pick-mode`,
/// `callback pick-hover(length, length)`). `None` for any other line.
fn pick_declaration(line: &str) -> Option<String> {
    let code = line.split("//").next().unwrap_or(line).trim();
    let code = code.strip_suffix(';').unwrap_or(code).trim();
    if let Some(rest) = code.strip_prefix("callback ") {
        let normalized = rest.replace('_', "-");
        return normalized
            .starts_with("pick-")
            .then(|| format!("callback {normalized}"));
    }
    let mut words = code.split_whitespace();
    let direction = match words.next()? {
        "in" => "in",
        "in-out" => "in-out",
        _ => return None,
    };
    if words.next()? != "property" {
        return None;
    }
    let ty = words.next()?;
    let name = words.next()?.trim_end_matches(':').replace('_', "-");
    name.starts_with("pick-")
        .then(|| format!("{direction} property {ty} {name}"))
}

/// The fields of `export struct Name { ... }` in `source`, each trimmed.
fn struct_fields(source: &str, name: &str) -> Vec<String> {
    let marker = format!("export struct {name}");
    let start = source
        .find(&marker)
        .unwrap_or_else(|| panic!("no `export struct {name}`"));
    let body = &source[start + marker.len()..];
    let open = body.find('{').expect("the struct opens");
    let close = body[open..].find('}').expect("the struct closes") + open;
    body[open + 1..close]
        .split([',', ';'])
        .map(|field| field.trim().to_owned())
        .filter(|field| !field.is_empty())
        .collect()
}

#[test]
fn the_pick_model_mirrors_the_desktop() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let web_model = source_of(&slint, "ui/components/manipulate_model.slint");
    let web_decls: Vec<String> = web_model.lines().filter_map(pick_declaration).collect();
    let Some(desktop_model) = desktop_source("ui/models/manipulate.slint") else {
        return;
    };
    let desktop_decls: Vec<String> = desktop_model.lines().filter_map(pick_declaration).collect();
    assert!(
        !desktop_decls.is_empty(),
        "the desktop manipulate model declares no pick mode properties or callbacks"
    );
    for decl in &desktop_decls {
        assert!(
            web_decls.contains(decl),
            "the web manipulate model lacks `{decl}` from the desktop"
        );
    }
    let web_fields = struct_fields(web_model, "MeetPickRing");
    assert!(
        !web_fields.is_empty(),
        "the web manipulate model has no MeetPickRing struct"
    );
    let Some(types) = desktop_source("ui/types.slint") else {
        return;
    };
    let desktop_fields = struct_fields(&types, "MeetPickRing");
    assert_eq!(
        web_fields, desktop_fields,
        "the web MeetPickRing fields differ from the desktop's"
    );
}

#[test]
fn the_pick_controls_carry_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let toolbar = folded(source_of(&slint, "ui/components/solid_toolbar.slint"));
    assert!(
        toolbar.contains("\"Pick Meet\""),
        "the toolbar has no Pick Meet pill"
    );
    assert!(
        toolbar.contains("\"Pick the corner the selected tier is cut to. Shortcut: M.\""),
        "the Pick Meet pill does not carry the desktop's tooltip"
    );
    let hint = folded(source_of(&slint, "ui/components/manipulate_hint.slint"));
    let button = hint
        .find("if ManipulateModel.pick-mode && !ManipulateModel.provisional-active: HintButton")
        .expect("the hint bar has no button while pick mode is on");
    let cancel: String = hint[button..].chars().take(220).collect();
    assert!(
        cancel.contains("text: \"Cancel\";"),
        "the pick mode hint button does not say Cancel"
    );
    assert!(
        cancel.contains("ManipulateModel.pick-mode = false;")
            && cancel.contains("ManipulateModel.pick-toggled();"),
        "Cancel does not leave pick mode"
    );
    let shortcuts = folded(source_of(&slint, "ui/components/shortcut_overlay.slint"));
    assert!(
        shortcuts.contains("group: \"Solid and Diagram Views\", keys: \"M\""),
        "the shortcut list has no M row for Pick Meet"
    );
    assert!(
        shortcuts.contains("group: \"Solid and Diagram Views\", keys: \"Arrows / Enter\""),
        "the shortcut list has no Arrows / Enter row for pick mode"
    );
}

/// One `meet_pick_*` property or callback of a model file as a normalised declaration: the
/// name in kebab-case and a property's default value left out. `None` for any other line.
fn meet_pick_declaration(line: &str) -> Option<String> {
    let code = line.split("//").next().unwrap_or(line).trim();
    let code = code.strip_suffix(';').unwrap_or(code).trim();
    if let Some(rest) = code.strip_prefix("callback ") {
        let normalized = rest.replace('_', "-");
        return normalized
            .starts_with("meet-pick-")
            .then(|| format!("callback {normalized}"));
    }
    let mut words = code.split_whitespace();
    let direction = match words.next()? {
        "in" => "in",
        "in-out" => "in-out",
        _ => return None,
    };
    if words.next()? != "property" {
        return None;
    }
    let ty = words.next()?;
    let name = words.next()?.trim_end_matches(':').replace('_', "-");
    name.starts_with("meet-pick-")
        .then(|| format!("{direction} property {ty} {name}"))
}

#[test]
fn the_meet_point_row_mirrors_the_desktop() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let web_model = source_of(&slint, "ui/editor/inspector_model.slint");
    let web_decls: Vec<String> = web_model
        .lines()
        .filter_map(meet_pick_declaration)
        .collect();
    let Some(desktop_model) = desktop_source("ui/models/editor.slint") else {
        return;
    };
    let desktop_decls: Vec<String> = desktop_model
        .lines()
        .filter_map(meet_pick_declaration)
        .collect();
    assert!(
        !desktop_decls.is_empty(),
        "the desktop editor model declares no meet point properties or callbacks"
    );
    for decl in &desktop_decls {
        assert!(
            web_decls.contains(decl),
            "the web inspector model lacks `{decl}` from the desktop"
        );
    }
    for expected in [
        "in property <int> meet-pick-tier",
        "in property <int> meet-pick-state",
        "in property <string> meet-pick-chip",
        "in property <string> meet-pick-note",
        "in property <string> meet-pick-button-hint",
        "in property <string> meet-pick-clear-hint",
        "callback meet-pick-clear(int)",
    ] {
        assert!(
            web_decls.iter().any(|decl| decl.as_str() == expected),
            "the web inspector model lacks `{expected}` for the Meet Point row"
        );
    }
}

#[test]
fn the_meet_point_row_carries_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let tier_form = source_of(&slint, "ui/editor/inspector_tier.slint");
    // The desktop's Meet Point row is a component beside its Tier form.
    let desktop_form = desktop_source("ui/components/editor_inspector/tier_form_details.slint");
    for literal in [
        "\"Meet Point\"",
        "\"Pick in View\"",
        "\"Pick Again\"",
        "\"Pick...\"",
        "\"Cancel Pick\"",
        "\"Clear\"",
        "\"Picking in the view...\"",
        "\"Pick Meet Point in View\"",
        "\"Clear Picked Meet Point\"",
        "\"Leave pick mode. Nothing changes. Shortcut: Escape.\"",
    ] {
        assert!(
            tier_form.contains(literal),
            "the web Tier form lacks the desktop words {literal}"
        );
        if let Some(desktop) = desktop_form.as_deref() {
            assert!(
                desktop.contains(literal),
                "the desktop Tier form no longer says {literal}"
            );
        }
    }
    // The tooltip carries the desktop's words without its glossary pointer.
    assert!(
        tier_form.contains(
            "Which corner this facet is cut to. Pick it in the view when the named facets \
             meet in more than one corner."
        ),
        "the Meet Point label has no tooltip"
    );
    assert!(!tier_form.contains("See the glossary."));
}

/// The part of the folded `source` from `fn name` up to the next function.
fn folded_function<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("the source has no fn {name}"));
    let rest = &source[start..];
    let end = rest.get(3..).and_then(|tail| tail.find(" fn "));
    end.map_or(rest, |end| &rest[..end + 3])
}

const PICK_RESET: &[&str] = &[
    "self.overlay.selected_facet=None;",
    "self.manip.remember_facet(None);",
    "self.solid_pick=None;",
    "self.diagram_pick=None;",
];
const REPLACEMENT_RESET: &[&str] = &["self.forget_picked_facet();", "self.pointer=None;"];
const OBSERVE_RESET: &[&str] = &[
    "ifself.replacements.observe(epoch,&mutself.pipeline){self.forget_design();ifletSome(ui)=ui{super::input::refresh_readouts(ui,self);}}",
];

fn facet_cleanup_problems(source: &SourceText, function: &str, required: &[&str]) -> Vec<String> {
    let block = source
        .block_after(&format!("fn {function}("))
        .unwrap_or_else(|| panic!("{}: no {function} body", source.path()));
    let body = SourceText::new(source.path(), &block).expect("a Rust function body");
    let code = squeezed(&body.code());
    required.iter().filter(|step| !code.contains(**step)).map(|step| (*step).to_owned()).collect()
}

fn require_facet_cleanup(source: &SourceText, function: &str, required: &[&str]) {
    let problems = facet_cleanup_problems(source, function, required);
    assert_eq!(problems, [] as [String; 0], "{}: {function}", source.path());
}

/// Fails when the browser keeps a picked facet or stale readout after a change of tier,
/// facet numbering or document.
#[test]
fn the_browser_forgets_a_picked_facet_as_the_desktop_does() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let source = |path| SourceText::new(path, source_of(&rust, path)).expect("a Rust source");
    let state = source("src/views/state.rs");
    require_facet_cleanup(&state, "forget_picked_facet", PICK_RESET);
    require_facet_cleanup(&state, "forget_design", REPLACEMENT_RESET);
    require_facet_cleanup(&state, "observe_design", OBSERVE_RESET);
    require_facet_cleanup(&state, "follow_selected_tier", &["self.forget_picked_facet();"]);

    let refresh = source("src/views/refresh.rs");
    require_facet_cleanup(
        &refresh,
        "reapply_overlay",
        &["ifviews.overlay.numbering!=Some(frame.numbering){views.overlay.hovered=None;views.forget_picked_facet();}"],
    );
    require_facet_cleanup(
        &refresh,
        "update",
        &["ifmoved&&views.follow_selected_tier(now.selected_tier){super::input::refresh_readouts(ui,views);}"],
    );
    let refresh_body = refresh.block_after("fn refresh(").expect("the frame refresh");
    let before_hidden = refresh_body.split_once("view_mode_for_tab(")
        .expect("refresh checks which view is mounted").0;
    assert!(squeezed(before_hidden).contains(".observe_design(epoch,Some(&ui))"));
    require_facet_cleanup(&source("src/views/mod.rs"), "show_candidate", &["views.observe_design(epoch,ui.as_ref());"]);

    let input = source("src/views/input.rs");
    require_facet_cleanup(&input, "refresh_readouts", &[
        "fordiagramin[false,true]{",
        "set_hover_text(ui,diagram,readout(views,diagram,hit));",
    ]);
    require_facet_cleanup(&input, "set_hover_text", &[
        "ifdiagram{model.set_diagram_hover_text(text.into());}else{model.set_hover_text(text.into());}",
    ]);
}

#[test]
fn missing_pick_pointer_or_readout_cleanup_is_reported() {
    let Some(app) = web_app() else {
        return;
    };
    let path = "src/views/state.rs";
    let state = fs::read_to_string(app.join(path)).expect("the view state source");
    for (function, lines, removed, expected) in [
        ("forget_picked_facet", PICK_RESET, "self.solid_pick = None;", "self.solid_pick=None;"),
        ("forget_picked_facet", PICK_RESET, "self.diagram_pick = None;", "self.diagram_pick=None;"),
        ("forget_design", REPLACEMENT_RESET, "self.pointer = None;", "self.pointer=None;"),
        ("observe_design", OBSERVE_RESET, "super::input::refresh_readouts(ui, self);", OBSERVE_RESET[0]),
    ] {
        let changed = state.replacen(removed, "", 1);
        assert_ne!(changed, state, "the control must remove {removed}");
        let changed = SourceText::new(path, &changed).expect("a Rust source mutation");
        assert_eq!(facet_cleanup_problems(&changed, function, lines), [expected]);
    }
}

#[test]
fn the_browser_leaves_an_unchanged_form_alone() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let form = folded(source_of(&rust, "src/editor/inspector/form.rs"));
    assert!(
        folded_function(&form, "apply_save").contains("-> Result<Option<Saved>, SaveError>"),
        "apply_save does not answer that nothing changes"
    );
    let save = folded_function(&form, "save_tier");
    let start = save
        .find("Ok(None) => {")
        .expect("save_tier has no arm for an unchanged form");
    let arm = &save[start..];
    let arm = &arm[..arm.find('}').expect("the arm closes")];
    for wanted in [
        "model.set_form_error(SharedString::new())",
        "model.set_form_error_field(SharedString::new())",
        "snapshot_form(&model)",
    ] {
        assert!(arm.contains(wanted), "the arm lacks {wanted}");
    }
    for unwanted in ["finish(", "show_message("] {
        assert!(!arm.contains(unwanted), "the arm calls {unwanted}");
    }
}

#[test]
fn the_browser_ends_no_edit_for_an_unchanged_concave_form() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let concave = folded(source_of(&rust, "src/editor/inspector/concave.rs"));
    let save = folded_function(&concave, "save_concave");
    let finish = save
        .find("if saved.changed { finish_no_tier(ctx); }")
        .expect("save_concave ends an edit that was not made");
    assert!(
        save.find("snapshot_fields(&model)")
            .is_some_and(|snapshot| snapshot < finish),
        "the form is not read clean before the edit ends"
    );
}

/// Fails when a size edit of the browser ends without naming the rows whose masts it can move.
#[test]
fn the_browser_names_the_rows_a_size_edit_moves() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    for (file, name) in [
        ("src/editor/stone/size.rs", "apply_width"),
        ("src/editor/inspector/preform.rs", "apply_preform"),
        ("src/editor/inspector/preform.rs", "put_yield"),
        ("src/planner/hand_off.rs", "apply_stone"),
    ] {
        let text = folded(source_of(&rust, file));
        let body = folded_function(&text, name);
        assert!(body.contains("finish_size(ctx)"), "{name} ends otherwise");
        assert!(
            !body.contains("finish_no_tier(ctx)"),
            "{name} names no row"
        );
    }
    let settings = folded(source_of(&rust, "src/editor/settings/mod.rs"));
    assert!(
        folded_function(&settings, "put_details").contains("Some(true) => finish_size(ctx),"),
        "a new index offset names no row"
    );
    let inspector = folded(source_of(&rust, "src/editor/inspector/mod.rs"));
    let finish = folded_function(&inspector, "finish_size");
    for wanted in ["tiers_moved_by_size()", "finish(ctx, Dirty::Tiers(moved))"] {
        assert!(finish.contains(wanted), "finish_size lacks {wanted}");
    }
}

/// Both removals of the browser say the session's sentence instead of building their own.
#[test]
fn the_browser_says_the_sessions_removal_sentence() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let edit = folded(source_of(&rust, "src/editor/edit.rs"));
    for name in ["remove_tier_at", "remove_concave_at"] {
        assert!(
            folded_function(&edit, name).contains("&removed.toast_text()"),
            "{name} builds its own sentence"
        );
    }
    assert!(!edit.contains("Removed {} ("));
}

/// `text` with its `//!` doc markers dropped and every run of whitespace folded to one space.
fn folded_doc(text: &str) -> String {
    folded(&text.replace("//!", " "))
}

#[test]
fn the_meet_point_hints_are_published_by_the_pick_module() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let pick = folded(source_of(&rust, "src/views/manip/pick.rs"));
    for expected in [
        "inspector.set_meet_pick_button_hint(panel.button_hint.as_str().into());",
        "inspector.set_meet_pick_clear_hint(panel.clear_hint.as_str().into());",
    ] {
        assert!(
            pick.contains(expected),
            "the pick module lacks `{expected}` for the Meet Point row"
        );
    }
    let inspector = folded_doc(source_of(&rust, "src/editor/inspector/mod.rs"));
    assert!(
        inspector.contains(
            "The Meet Point row is pushed by the views' pick module (`views::manip::pick`), \
             not by this one: it needs the views' masts and frames."
        ),
        "the inspector module doc does not say where the Meet Point row is pushed"
    );
}
