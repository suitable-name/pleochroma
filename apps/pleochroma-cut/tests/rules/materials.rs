//! Source rules for material lookup, catalog sharing and stored names.

use pleochroma_cut_test_support::app_source::{parts, production_sources, source, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText, assert_breaches_allowed, flat};

use super::{hits, known::assert_known};

pub const MATERIAL_TABLE: &str = "MATERIAL_TABLE";
pub const CATALOG_COPY: &str = "CATALOG_COPY";
const BATCH_NAME_FOLD: &str = "BATCH_NAME_FOLD";

const TABLE_FORMS: &[&str] = &["GemMaterial::all_materials()"];
const COPY_FORMS: &[&str] = &[
    "custom_materials.as_ref().clone()",
    "(*ctx.custom_materials).clone()",
    "custom_materials.to_vec()",
    "custom_materials().to_vec()",
];
const FOLD_FORMS: &[&str] = &["name.to_lowercase()"];

#[test]
fn no_new_copy_of_the_catalog_and_no_table_build() {
    let mut tables = Vec::new();
    let mut copies = Vec::new();
    let mut folds = Vec::new();
    for source in production_sources() {
        if source.path().starts_with("src/") {
            tables.extend(hits(MATERIAL_TABLE, &source, TABLE_FORMS));
            copies.extend(hits(CATALOG_COPY, &source, COPY_FORMS));
        }
        if source.path().starts_with("src/gui/batch/") {
            folds.extend(hits(BATCH_NAME_FOLD, &source, FOLD_FORMS));
        }
    }

    assert_known(MATERIAL_TABLE, &tables);
    assert_known(CATALOG_COPY, &copies);
    assert_breaches_allowed(&folds, &[]);
}

/// The sentences of the Color Zoning card have one home, the editor crate: no string of the app
/// repeats one.
#[test]
fn the_desktop_keeps_no_copy_of_a_zoning_sentence() {
    use pleochroma_editor::color_pattern::stone::{
        DESIGN_BUSY_HINT, MATERIAL_CHANGED_HINT, MATERIAL_UNKNOWN_HINT, MATERIAL_UNRESOLVED_HINT,
        NO_DESIGN_HINT, NO_STONE_HINT, NO_TYPICAL_ZONING_HINT, PHYSICS_RECIPE_HINT,
        PREVIEW_PATTERN_HINT, STONE_CHANGED_HINT, STONE_PATTERN_HINT, TYPICAL_COLORS_UNMATCHED_HINT,
    };
    let hints = [
        MATERIAL_UNRESOLVED_HINT,
        PHYSICS_RECIPE_HINT,
        NO_STONE_HINT,
        MATERIAL_UNKNOWN_HINT,
        NO_DESIGN_HINT,
        DESIGN_BUSY_HINT,
        STONE_CHANGED_HINT,
        MATERIAL_CHANGED_HINT,
        STONE_PATTERN_HINT,
        PREVIEW_PATTERN_HINT,
        NO_TYPICAL_ZONING_HINT,
        TYPICAL_COLORS_UNMATCHED_HINT,
    ];
    let copies = |file: &SourceText| {
        file.literals()
            .iter()
            .filter(|literal| hints.contains(&literal.text.as_str()))
            .count()
    };
    let sample = SourceText::new("src/a.rs", "const X: &str = \"Open a design first.\";")
        .expect("a Rust sample");
    assert_eq!(copies(&sample), 1);

    let found: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/") && copies(file) > 0)
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn the_render_context_is_read_inside_the_worker() {
    let code = source("src/gui/editor/variants/comparing.rs").without_test_items(&[]);
    let code = flat(&code.code_and_strings());
    assert_eq!(code.matches("custom_catalog(").count(), 1);
    let worker = code.find("\"variant-compare\"").expect("the worker is named");
    let read = code.find("custom_catalog(").expect("the list is read");
    assert!(read > worker, "the list is read before the worker starts");
    assert!(!code.contains("RenderContext::lock("));
}

/// These places only read the list of the cutter's own materials: they take it through
/// `RenderContext::custom_catalog`, which holds no lock afterwards and reads through a poison.
#[test]
fn no_reader_of_the_material_list_holds_the_lock() {
    let locks = |text: &str, needle: &str| {
        let folded: String = text.split_whitespace().collect();
        folded.matches(needle).count()
    };
    assert_eq!(locks("render_ctx\n.lock()", "render_ctx.lock()"), 1);

    for file in [
        "src/gui/editor/callbacks/tier_actions/materials_symmetry.rs",
        "src/gui/editor/callbacks/tier_actions/materials_symmetry/material_row.rs",
        "src/gui/editor/callbacks/tier_actions/lifecycle/notes.rs",
    ] {
        assert_eq!(locks(&source(file).code(), "render_ctx.lock()"), 0, "{file}");
    }
    let live = source("src/gui/editor/callbacks/tier_actions/live_margin.rs");
    let preview = crate::settle::body(&live, "fn refresh(").expect("the live preview is there");
    assert_eq!(locks(&preview, "RenderContext::lock("), 0);
}

#[test]
fn the_variants_view_writes_the_render_context_in_one_place() {
    let code = |file: &str| {
        let text = source(&format!("src/gui/editor/variants/{file}.rs")).without_test_items(&[]);
        flat(&text.code_and_strings())
    };
    let all: String = [
        "actions",
        "capture",
        "comparing",
        "jobs",
        "material",
        "mod",
        "pictures",
        "rows_model",
        "store",
        "trial_save",
    ]
    .iter()
    .map(|file| code(file))
    .collect();
    assert_eq!(all.matches("install_restored(").count(), 2);
    assert_eq!(all.matches("RenderContext::lock(").count(), 1);
    assert!(!all.contains("restore_custom_material("));
    assert!(!all.contains("remove_embedded_material("));
    let actions = source("src/gui/editor/variants/actions.rs");
    let put = crate::settle::body(&actions, "fn put_in_place(").expect("put_in_place is there");
    assert!(put.contains("install_restored(") && put.contains("RenderContext::lock("));
    let material = source("src/gui/editor/variants/material.rs");
    let side =
        crate::settle::body(&material, "fn side_material(").expect("side_material is there");
    assert!(side.contains("install_restored("));
}

/// The derived axes are worked out from a borrowed material, so one question about the Crystal
/// Axis looks the material up once.
#[test]
fn the_axis_of_a_material_is_looked_up_once_per_change() {
    let effects = source("src/gui/render/stone_effects.rs").without_test_items(&[]);
    assert_eq!(hits("AXIS_LOOKUP", &effects, &[".base_material()"]).len(), 3);
    for gone in [
        "context_orientation",
        "alpha_override_for",
        "inclusion_second_axis_for",
    ] {
        assert!(!effects.code().contains(gone), "{gone}");
    }
    let material = source("src/gui/render/material.rs").without_test_items(&[]);
    assert_eq!(hits("AXIS_LOOKUP", &material, &["crystal_axis_ui::resolved_material("]), [] as [Breach; 0]);
}

#[test]
fn no_batch_builds_a_light_of_its_own_for_a_score() {
    const PATH: &str = "src/gui/batch/material_choice.rs";
    let forms = [
        "PREVIEW_LIGHT_YAW",
        "PREVIEW_LIGHT_PITCH",
        "LightingPreset",
        ".studio(",
    ];
    assert_eq!(hits("score_light", &source(PATH), &forms), [] as [Breach; 0]);
    let control = SourceText::new(
        PATH,
        "SCORE_PRESET.studio(1.0, PREVIEW_LIGHT_YAW, PREVIEW_LIGHT_PITCH)",
    )
    .unwrap_or_else(|| panic!("read the control line"));
    assert_eq!(hits("score_light", &control, &forms).len(), 3);
}

/// Files that replace the whole material list and leave telling the Material Reference to their
/// callers, each with the reason.
const TOLD_BY_CALLERS: &[(&str, &str)] = &[];

/// Whether `code` assigns the material list of a render context.
fn assigns_material_list(code: &str) -> bool {
    code.split(".custom_materials").skip(1).any(|rest| {
        let rest = rest.trim_start();
        rest.starts_with('=') && !rest.starts_with("==")
    })
}

/// Whether `code` calls `materials_changed` itself, not a function whose name only ends so.
fn tells_the_reference(code: &str) -> bool {
    code.match_indices("materials_changed(")
        .any(|(at, _)| !code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
}

/// The files that replace the material list and tell nobody.
fn silent_writers(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .filter(|file| {
            let code = file.code();
            assigns_material_list(&code) && !tells_the_reference(&code)
        })
        .map(|file| file.path().to_owned())
        .collect()
}

#[test]
fn every_writer_of_the_material_list_tells_the_reference() {
    let sample = |path: &str, text: &str| SourceText::new(path, text).expect("a Rust sample");
    let samples = [
        sample(
            "src/gui/a.rs",
            "fn a(ctx: &mut C) { ctx.custom_materials = Arc::new(list); }",
        ),
        sample(
            "src/gui/b.rs",
            "fn b(ctx: &mut C) { ctx.custom_materials = Arc::new(list); materials_changed(); }",
        ),
        sample(
            "src/gui/c.rs",
            "fn c() {} // ctx.custom_materials = Arc::new(list);",
        ),
        sample("src/gui/d.rs", "fn d() { let custom_materials = list; }"),
    ];
    assert_eq!(silent_writers(&samples), ["src/gui/a.rs"]);

    let tree: Vec<SourceText> = production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with("src/gui/"))
        .collect();
    assert!(tree.iter().any(|file| assigns_material_list(&file.code())));
    let allowed: Vec<String> = TOLD_BY_CALLERS
        .iter()
        .map(|(path, _)| (*path).to_owned())
        .collect();
    assert_eq!(silent_writers(&tree), allowed);
}

/// The finished stone's tests live in its test modules, and its measurement compares no
/// generation with itself: the read of the solve cache is the proof that the depths are current.
#[test]
fn the_shipped_file_holds_no_test() {
    let code = source("src/gui/editor/finished_stone.rs").code();
    for gone in [
        "#[test]",
        "verified_measurement",
        "expected: u64",
        "current: u64",
    ] {
        assert!(!code.contains(gone), "{gone}");
    }
}

/// The finished stone's job shares one copy of the design and reads the depths where it uses
/// them, and no gate holds back a solve.
#[test]
fn one_copy_and_no_gate_are_left_in_the_finished_stone() {
    let file = source("src/gui/editor/finished_stone.rs").without_test_items(&[]);
    let code = file.code();
    for gone in ["SOLVE_GATE", "Arc::new(self.design", ".masts.take()"] {
        assert!(!code.contains(gone), "{gone}");
    }
    assert_eq!(code.matches("design.clone()").count(), 1);
    let copy = crate::settle::body(&file, "fn shared_design(").expect("fn shared_design is there");
    assert!(copy.contains("design.clone()"), "{copy}");
}

/// The settings refresh runs at every edit: it resolves the stone once, reads the pending flag
/// and pushes the figures note once, and builds a model only for a list that changed.
#[test]
fn the_settings_refresh_resolves_and_notes_once() {
    let file = source("src/gui/editor/view/inspector.rs").without_test_items(&[]);
    let code = file.code();
    assert_eq!(code.matches("push_figures_note(").count(), 1);
    assert_eq!(code.matches("ModelRc::new(").count(), 3);
    assert!(!code.contains("fn traced_name("));

    let push = crate::settle::body(&file, "fn push_stone_fields(").expect("the stone push");
    assert_eq!(push.matches("live_edit_pending(").count(), 1);

    let refresh =
        crate::settle::body(&file, "fn refresh_design_settings(").expect("the refresh");
    assert_eq!(refresh.matches("traced_stone(").count(), 1);
    let at = |needle: &str| {
        refresh
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} is called"))
    };
    assert!(at("physics_effects_ui::refresh(") < at("push_figures_note("));
    assert!(at("sync_view_material_options(") < at("sync_viewport_material_link("));
}

/// Whether a function of `code` writes the material override before it sizes the list.
fn writes_before_sizing(code: &str) -> bool {
    flat(code).split("fn ").any(|function| {
        let sized = function.find("size_relative_materials(");
        let written = function.find("material_override = ");
        matches!((sized, written), (Some(sized), Some(written)) if written < sized)
    })
}

/// The order is "size the list, then resolve the material from it": nobody has to repair an
/// override afterwards, and the sizing never writes one.
#[test]
fn nobody_sizes_the_list_after_choosing_a_material() {
    let right = "fn a(ctx: &mut C) { size_relative_materials(ctx); ctx.material_override = None; }";
    let wrong = "fn b(ctx: &mut C) { ctx.material_override = None; size_relative_materials(ctx); }";
    assert!(!writes_before_sizing(right));
    assert!(writes_before_sizing(wrong));

    let found: Vec<String> = production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with("src/"))
        .map(|file| file.without_test_items(&[]))
        .filter(|file| writes_before_sizing(&file.code()))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, Vec::<String>::new());

    let sizing = source("src/gui/rough_colour/rescale.rs").without_test_items(&[]);
    assert!(!sizing.code().contains("material_override"));
}

/// Whether the end of a job view in `file` gives the look back, through the function that also
/// tells the window.
fn ending_gives_back(file: &SourceText) -> bool {
    let calls = |item: &str, call: &str| {
        crate::settle::body(file, item).is_some_and(|body| body.contains(call))
    };
    calls("fn end(", "put_look_back(") && calls("fn put_look_back(", "give_back(")
}

/// A job's view may have sized the list for its stone, so its end sizes it for the width that
/// is restored.
#[test]
fn a_job_view_that_ends_sizes_the_list_for_the_restored_width() {
    let file = source("src/gui/render_jobs/view/session.rs");
    for (sample, given) in [
        ("fn end() { put_look_back(); }\nfn put_look_back() { give_back(); }", true),
        ("fn end() { put_look_back(); }\nfn put_look_back() { show(); }", false),
        ("fn end() { show(); }\nfn put_look_back() { give_back(); }", false),
    ] {
        let sample = SourceText::new("a.rs", sample).expect("a Rust sample");
        assert_eq!(ending_gives_back(&sample), given, "{}", sample.text());
    }
    assert!(ending_gives_back(&file), "the look is given back");
    let given = crate::settle::body(&file, "fn give_back(").expect("fn give_back is there");
    let restored = given.find(".restore(").expect("the look is restored");
    let sized = given
        .find("size_relative_materials(")
        .expect("the list is sized");
    assert!(restored < sized);
}

/// Only the owner of a view writes the material override: saving a library material, or its
/// color pattern, asks the owner again.
#[test]
fn only_the_owner_writes_the_override() {
    const FORMS: &[&str] = &["material_override = Some("];
    let found: Vec<String> = production_sources()
        .into_iter()
        .filter(|file| {
            file.path().starts_with("src/gui/optics/custom_materials/")
                || file.path().starts_with("src/gui/color_pattern/")
        })
        .map(|file| file.without_test_items(&[]))
        .filter(|file| !hits("override_owner", file, FORMS).is_empty())
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, Vec::<String>::new());
}

/// The Material Editor's transaction writes a material's zones and color pattern: the storage
/// files of the app hold no second save path, and no writer of their own for zone rows.
#[test]
fn no_function_of_the_rough_color_store_lives_for_its_tests() {
    const SECOND_PATH: [&str; 6] = [
        "fn apply_on_save",
        "fn write_back_base_colour",
        "fn set_relative_to_stone",
        "fn source_zoning",
        "fn copy_pattern",
        "fn write_back_pattern_base",
    ];
    const WRITERS: [&str; 2] = [
        "fn save_material_zoning",
        "fn save_relative_material_zoning",
    ];
    let files: Vec<SourceText> = production_sources()
        .into_iter()
        .map(|file| file.without_test_items(&[]))
        .collect();
    let holders = |needle: &str, inside: &dyn Fn(&str) -> bool| -> Vec<String> {
        files
            .iter()
            .filter(|file| inside(file.path()) && file.code().contains(needle))
            .map(|file| file.path().to_owned())
            .collect()
    };
    let storage = |path: &str| {
        path.starts_with("src/gui/rough_colour/") || path == "src/gui/color_pattern/store.rs"
    };
    assert!(files.iter().any(|file| storage(file.path())));

    for needle in SECOND_PATH {
        assert_eq!(holders(needle, &storage), Vec::<String>::new(), "{needle}");
    }
    for needle in WRITERS {
        assert_eq!(holders(needle, &|_| true), Vec::<String>::new(), "{needle}");
    }
}

/// The fixtures of the rough color tests stand in one file, for the color and the planner tests.
#[test]
fn the_fixtures_stand_once() {
    const HOME: &str = "src/gui/rough_colour/test_store.rs";
    let colour = sources("src/gui/rough_colour", "rs");
    let all: Vec<SourceText> = sources("src/gui/rough_colour", "rs")
        .into_iter()
        .chain(sources("src/gui/rough_plan", "rs"))
        .collect();
    let holders = |files: &[SourceText], needle: &str| -> Vec<String> {
        files
            .iter()
            .flat_map(|file| {
                let found = file.code().matches(needle).count();
                std::iter::repeat_n(file.path().to_owned(), found)
            })
            .collect()
    };

    assert_eq!(holders(&all, "fn absorber("), [HOME]);
    assert_eq!(holders(&all, "fn watermelon("), [HOME]);
    assert_eq!(holders(&all, "fn melon("), Vec::<String>::new());
    // Only a stone written out with all its fields names the piece origin.
    assert_eq!(holders(&colour, "piece_origin_mm:"), [HOME]);
}

/// Every write that changes which designs are listed ends in a new look at the list.
#[test]
fn every_write_of_the_library_ends_in_a_new_look() {
    const CALL: &str = "material_reference::designs_changed()";
    let body = |file: &str, item: &str| {
        crate::settle::body(&source(file), item).unwrap_or_else(|| panic!("{item} is there"))
    };
    for (file, item) in [
        ("src/gui/library/local/helpers.rs", "fn refresh_after_library_change("),
        ("src/gui/library/remote.rs", "fn on_mirror_done("),
        ("src/gui/editor/ri_range/worker.rs", "fn start("),
        ("src/gui/batch/ri_range/wiring.rs", "fn land_batch("),
    ] {
        assert!(body(file, item).contains(CALL), "{file}: {item}");
    }
    let refresh = body("src/gui/library/local/helpers.rs", "fn refresh_after_library_change(");
    assert!(refresh.find(CALL) < refresh.find("match "));
    let mirror = body("src/gui/library/remote.rs", "fn on_mirror_done(");
    assert!(mirror.find("wrote_designs(") < mirror.find(CALL));
}

/// The Material Reference follows the design because it is told, and reads no library for
/// itself on the window thread.
#[test]
fn the_editor_tells_and_nothing_polls() {
    let reference: Vec<String> = production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with("src/gui/material_reference/"))
        .map(|file| file.without_test_items(&[]).code())
        .collect();
    let reference = reference.concat();
    for gone in ["TimerMode::Repeated", "saved_variants("] {
        assert!(!reference.contains(gone), "{gone}");
    }
    let calls =
        reference.matches("build_rows(").count() - reference.matches("fn build_rows(").count();
    assert_eq!(calls, 1);
    let rows = crate::settle::body(
        &source("src/gui/material_reference/refresh.rs"),
        "fn rows(",
    )
    .expect("fn rows is there");
    assert!(rows.contains("build_rows("));

    for (file, item) in [
        ("src/gui/editor/design_moved.rs", "fn announce("),
        ("src/gui/solid_sink/landing.rs", "fn file_frame_masts("),
        ("src/gui/editor/finished_stone.rs", "fn push_viewport_owner("),
    ] {
        let body = crate::settle::body(&source(file), item)
            .unwrap_or_else(|| panic!("{item} is there"));
        assert!(
            body.contains("material_reference::design_changed()"),
            "{file}: {item}"
        );
    }
    for file in sources("src", "rs") {
        assert!(
            !file.code().contains("reference_volume_revision"),
            "{}",
            file.path()
        );
    }
}

const MATERIAL_PLACE: &str = "MATERIAL_PLACE";
const PLACE_FORMS: &[&str] = &["set_selected_material_index(", "set_view_material_name("];
/// The one file that sets the material of the view and its place.
const PLACE_HOME: &str = "src/gui/startup_settings/material_options.rs";

/// One function sets the material of the view, and no file reads a name by the place.
#[test]
fn only_one_function_sets_the_material_of_the_view() {
    for (text, expected) in [
        ("viewport.set_selected_material_index(3);", 1),
        ("viewport\n    .set_view_material_name(name.into());", 1),
        ("// viewport.set_view_material_name(name.into());", 0),
    ] {
        let sample = SourceText::new("src/gui/x.rs", text).expect("a Rust sample");
        let found = hits(MATERIAL_PLACE, &sample, PLACE_FORMS);
        assert_eq!(found.len(), expected, "{text}");
    }

    let breaches: Vec<Breach> = production_sources()
        .iter()
        .filter(|file| file.path() != PLACE_HOME)
        .flat_map(|file| hits(MATERIAL_PLACE, file, PLACE_FORMS))
        .collect();
    assert_eq!(breaches, [] as [Breach; 0]);

    for file in sources("ui", "slint") {
        let code: String = file.code().split_whitespace().collect();
        for read in [
            "material_options[ViewportModel.selected_material_index]",
            "material_options[selected_material_index]",
        ] {
            assert!(!code.contains(read), "{}: {read}", file.path());
        }
    }
}

/// The follow combos on the computed place, and the plain combos that name it.
fn material_combos(tree: &SlintTree) -> (usize, usize) {
    let mut follow = 0;
    let mut plain = 0;
    for id in 0..tree.blocks().len() {
        let bindings = tree.bindings(id);
        if tree.blocks()[id].kind == "FollowCombo" {
            follow += usize::from(bindings.iter().any(|binding| {
                binding.name == "index"
                    && flat(&binding.value) == "ViewportModel.selected_material_index"
            }));
        } else if tree.blocks()[id].kind == "ComboBox" {
            plain += usize::from(
                bindings
                    .iter()
                    .any(|binding| binding.value.contains("selected_material_index")),
            );
        }
    }
    (follow, plain)
}

/// A plain combo changes "not listed" to the first entry when its list is replaced, so the
/// Stone tab's two material drop-downs follow the model.
#[test]
fn the_material_drop_downs_follow_the_model() {
    let sample = |text: &str| {
        SlintTree::new(&SourceText::new("sample.slint", text).expect("a Slint sample"))
    };
    let follows = sample(
        "component A { FollowCombo { index: ViewportModel.selected_material_index; } }",
    );
    assert_eq!(material_combos(&follows), (1, 0));
    let plain = sample(
        "component A { ComboBox { current-index <=> ViewportModel.selected_material_index; } }",
    );
    assert_eq!(material_combos(&plain), (0, 1));

    let trees: Vec<SlintTree> = parts("ui/components/parameters_panel/stone_tab.slint")
        .iter()
        .map(SlintTree::new)
        .collect();
    let combos = trees.iter().map(material_combos).fold((0, 0), |all, found| {
        (all.0 + found.0, all.1 + found.1)
    });
    assert_eq!(combos, (2, 0));
    let preview: Vec<_> = trees
        .iter()
        .flat_map(|tree| {
            (0..tree.blocks().len())
                .filter(|&id| tree.blocks()[id].kind == "FollowCombo")
                .map(|id| tree.bindings(id))
        })
        .filter(|bindings| {
            let holds = |name: &str, value: &str| {
                bindings
                    .iter()
                    .any(|binding| binding.name == name && binding.value.contains(value))
            };
            holds("index", "selected_material_index") && holds("enabled", "root.unlocked")
        })
        .collect();
    assert_eq!(preview.len(), 1);
    let named = |name: &str| preview[0].iter().find(|binding| binding.name == name);
    assert!(named("reason").is_some());
    assert!(named("show-hint").is_none());
    assert!(
        named("hint").is_some_and(|hint| hint.value.ends_with("Back to Design returns.\""))
    );
}

#[test]
fn material_rules_ignore_comments_literals_and_test_items() {
    let text = r#"
fn shipped() {
    GemMaterial::all_materials();
    ctx
        .custom_materials
        .as_ref()
        .clone();
    custom_materials.to_vec();
    self.custom_materials().to_vec();
    (*ctx.custom_materials).clone();
    Arc::clone(&ctx.custom_materials);
    name.to_lowercase();
    name.to_ascii_lowercase();
    // GemMaterial::all_materials(); ctx.custom_materials.as_ref().clone(); name.to_lowercase();
    let example = "GemMaterial::all_materials(); ctx.custom_materials.as_ref().clone(); name.to_lowercase();";
}

#[cfg(test)]
mod tests {
    fn sample() {
        GemMaterial::all_materials();
        ctx.custom_materials.as_ref().clone();
        name.to_lowercase();
    }
}
"#;
    let source = SourceText::new("src/gui/batch/sample.rs", text)
        .unwrap_or_else(|| panic!("read material rules sample"))
        .without_test_items(&[]);

    assert_eq!(hits(MATERIAL_TABLE, &source, TABLE_FORMS).len(), 1);
    assert_eq!(hits(CATALOG_COPY, &source, COPY_FORMS).len(), 4);
    assert_eq!(hits(BATCH_NAME_FOLD, &source, FOLD_FORMS).len(), 1);
}
