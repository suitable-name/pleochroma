//! Facts of shared Slint controls that no UI run reaches.

use pleochroma_cut_test_support::app_source::{self, block, flat_code};
use pleochroma_editor::color_pattern::lch::PLANE_MAX_CHROMA;
use pleochroma_rules::{SlintTree, SourceText, flat};

const SOLID_VIEWPORT: &str = "ui/components/solid_viewport.slint";
const OVERLAY_STACK: &str = "ui/components/solid_viewport/overlay_stack.slint";
const FILTER_PANEL: &str = "ui/components/filter_panel.slint";
const HEADER: &str = "ui/components/header.slint";
const IMPORT_DIALOG: &str = "ui/components/import_dialog.slint";

const LIGHTING_SECTION: &str = "ui/components/settings_dialog/lighting_presets_section.slint";
const DIAGRAM_MATH: &str = "../../crates/pleochroma-ui-kit/ui/shared/diagram_math.slint";
const LIBRARY_MODEL: &str = "ui/models/library.slint";
const PREFERENCES_DIALOG: &str = "ui/components/preferences_dialog.slint";

/// The calls of `apply_lighting_preset` in `code` whose argument does not end in `.id`.
fn calls_without_id(code: &str) -> usize {
    code.split("apply_lighting_preset(")
        .skip(1)
        .filter(|rest| {
            let mut depth = 0_i32;
            let end = rest.find(|ch: char| {
                match ch {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    _ => {}
                }
                depth < 0
            });
            end.is_none_or(|end| {
                rest[..end]
                    .trim_end()
                    .strip_suffix("id")
                    .is_none_or(|before| !before.ends_with('.'))
            })
        })
        .count()
}

/// The hover card of the tilt chart goes away with the pointer, so a tooltip on it could not be
/// read.
#[test]
fn the_hover_card_has_no_tooltip_of_its_own() {
    let code = app_source::source("ui/components/performance_graph/tilt_curve_chart.slint").code();
    assert!(!code.contains("Tooltip"));
    assert!(!code.contains("TooltipText"));
}

/// A call that takes a row number is found however the number is written.
#[test]
fn a_saved_lighting_is_never_addressed_by_its_row() {
    for (code, calls) in [
        ("ViewportModel.apply_lighting_preset(idx);", 1),
        ("ViewportModel.apply_lighting_preset(preset.id);", 0),
        ("apply_lighting_preset(M.presets[idx + 1].id)", 0),
        ("apply_lighting_preset(id_of(idx))", 1),
        ("", 0),
    ] {
        assert_eq!(calls_without_id(code), calls, "{code}");
    }
    assert_eq!(
        calls_without_id(&app_source::source(LIGHTING_SECTION).code()),
        0
    );
}

/// The whole value that the component of `path` binds to `property`, a name written with `-`.
fn component_binding(path: &str, property: &str) -> String {
    let source = app_source::source(path);
    let tree = SlintTree::new(&source);
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].component.is_some())
        .flat_map(|id| tree.bindings(id))
        .find(|binding| binding.name == property)
        .unwrap_or_else(|| panic!("{path}: the component binds no {property}"))
        .value
}

/// The folded code of the only element of `path` that binds `property` to `value`.
fn element_bound(path: &str, property: &str, value: &str) -> String {
    let source = app_source::source(path);
    let tree = SlintTree::new(&source);
    let mut found = (0..tree.blocks().len()).filter(|&id| {
        tree.bindings(id)
            .iter()
            .any(|binding| binding.name == property && binding.value == value)
    });
    let id = found
        .next()
        .unwrap_or_else(|| panic!("{path}: no element binds {property} to {value}"));
    assert!(found.next().is_none(), "{path}: two elements bind {value}");
    flat(tree.text(id))
}

/// The Lighting tab addresses a saved lighting by id (a row index
/// goes stale), keeps the name field when a save or rename is refused, and asks before Delete.
#[test]
fn saved_lightings_are_addressed_by_id_kept_on_refusal_and_deleted_after_a_question() {
    let section = flat_code(LIGHTING_SECTION);
    assert!(section.contains("ViewportModel.apply_lighting_preset(preset.id);"));
    assert!(section.contains("rename_lighting_preset(row.item.id, text)"));
    assert!(section.contains("edit.reopen()"));
    assert!(section.contains("root.save(name, false);"));
    assert!(section.contains("root.save(root.asked_name, true);"));
    assert_eq!(section.matches("ViewportModel.save_lighting(").count(), 1);
    let delete = element_bound(
        LIGHTING_SECTION,
        "reader-label",
        "\"Delete this saved lighting\"",
    );
    assert!(
        !delete.contains("delete_lighting_preset"),
        "the first click only asks"
    );
    assert!(section.contains("ViewportModel.delete_lighting_preset(root.confirming_delete);"));
}

/// A lighting is saved through `save_lighting` and `save_user_preset` only: no file of the app
/// names a callback or a method that saves without asking about a taken name.
#[test]
fn the_old_ways_to_save_a_lighting_are_gone() {
    const OLD: [&str; 3] = [
        "upsert_user_preset",
        "save_lighting_preset",
        "save_view_preset",
    ];
    let mut hits = Vec::new();
    for (folder, extension) in [("src", "rs"), ("tests", "rs"), ("ui", "slint")] {
        for source in app_source::sources(folder, extension) {
            let code = source.code();
            for name in OLD {
                if code.contains(name) {
                    hits.push(format!("{}: {name}", source.path()));
                }
            }
        }
    }
    assert!(hits.is_empty(), "{hits:#?}");
}

const CHIP_TOOLTIP: &str = "Use this lighting: the rig, light, exposure, glare, backdrop, head \
     shadow, stone shadow, tray reflection and HDR map it saved. A view saved with the \
     camera pose brings the camera back too.";
const SAVE_HINT: &str = "Save the lighting you see now (rig, light, exposure, glare, \
     backdrop, head shadow, stone shadow, tray reflection and HDR map) under a name.";

/// The tooltip of a saved lighting and the hint of "Save Current" list what a lighting holds,
/// and neither they nor the comment above the section promise a camera distance on its own.
#[test]
fn the_chip_names_what_a_saved_lighting_brings_back() {
    let source =
        app_source::source("ui/components/settings_dialog/lighting_presets_section.slint");
    let tree = SlintTree::new(&source);
    let component = |name: &str| {
        tree.blocks()
            .iter()
            .position(|block| block.component.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no component {name}"))
    };
    let texts = |id: usize| -> Vec<String> {
        SourceText::new("block.slint", tree.text(id))
            .expect("a Slint block")
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .collect()
    };
    let chip = texts(component("PresetChip"));
    let section_id = component("LightingPresetsSection");
    let section = texts(section_id);
    assert!(chip.iter().any(|text| text == CHIP_TOOLTIP), "{chip:#?}");
    assert!(
        section.iter().any(|text| text.starts_with(SAVE_HINT)),
        "{section:#?}"
    );

    let first = tree.blocks()[section_id].line;
    let comments = source.comments();
    let mut above: Vec<&str> = comments
        .iter()
        .rev()
        .filter(|comment| comment.line < first)
        .zip((1..first).rev())
        .take_while(|(comment, line)| comment.line == *line)
        .map(|(comment, _)| comment.text.as_str())
        .collect();
    above.reverse();
    let above = flat(&above.join(" "));
    assert!(above.contains("Saved lighting:"), "{above}");
    for promise in [
        "plus the camera distance",
        "HDR map and camera distance",
    ] {
        for text in chip.iter().chain(&section).chain([&above]) {
            assert!(!text.contains(promise), "{text}");
        }
    }
}

const PATTERN_PREVIEW_PANEL: &str = "ui/components/color_pattern/preview_panel.slint";
const PATTERN_PICKER: &str = "ui/components/color_pattern/color_picker.slint";

/// The harness reads an accessible value but no helper reads `accessible-value-minimum`,
/// `-maximum` or `-step`, so the Color Pattern slice rail's range is pinned here as text: 0 to
/// 100 percent in steps of 1, a value that is the rounded percent of `slice_pos`, and increment
/// and decrement actions that move by the same 1 percent.
#[test]
fn the_pattern_slice_rail_announces_percent_zero_to_one_hundred_in_steps_of_one() {
    let panel = flat_code(PATTERN_PREVIEW_PANEL);
    let rail = panel
        .find("accessible-label: \"Slice position in percent\";")
        .expect("the slice rail");
    let rail = &panel[rail..];
    let rail = &rail[..rail.find("accessible-action-decrement").expect("decrement")];
    for line in [
        "accessible-value: \"\" + Math.round(ColorPatternModel.slice_pos * 100);",
        "accessible-value-minimum: 0;",
        "accessible-value-maximum: 100;",
        "accessible-value-step: 1;",
        "ColorPatternModel.slice_pos + 0.01",
    ] {
        assert!(rail.contains(line), "{line}");
    }
    assert!(panel.contains("ColorPatternModel.slice_pos - 0.01"));
}

/// The sliders of the Color Pattern window announce a number, a range and actions, and the
/// range of the chroma is the one of the color plane, the same number the setter clamps to.
#[test]
fn the_picker_sliders_announce_their_range() {
    let mut sliders = 0;
    let mut chroma = None;
    for file in app_source::sources("ui/components/color_pattern", "slint") {
        let tree = SlintTree::new(&file);
        for id in 0..tree.blocks().len() {
            let bound = |name: &str| {
                tree.bindings(id)
                    .into_iter()
                    .find(|binding| binding.name == name)
                    .map(|binding| binding.value)
            };
            if bound("accessible-role").is_none_or(|role| !role.ends_with("slider")) {
                continue;
            }
            sliders += 1;
            for name in [
                "accessible-value",
                "accessible-value-minimum",
                "accessible-value-maximum",
                "accessible-value-step",
            ] {
                assert!(bound(name).is_some(), "{}: {name}", file.path());
            }
            for action in ["accessible-action-increment", "accessible-action-decrement"] {
                let handled = tree.descendants(id).into_iter().any(|child| {
                    let block = &tree.blocks()[child];
                    block.parent == Some(id) && block.handler && block.name == action
                });
                assert!(handled, "{}: {action}", file.path());
            }
            if bound("accessible-label").as_deref() == Some("\"Chroma\"") {
                chroma = bound("accessible-value-maximum");
            }
        }
    }
    // Chroma, Lightness, Hue and the slice rail.
    assert_eq!(sliders, 4);
    assert_eq!(chroma, Some(format!("{PLANE_MAX_CHROMA:.0}")));
    let clamp = format!("Math.clamp(v, 0, {PLANE_MAX_CHROMA:.0})");
    assert!(flat_code(PATTERN_PICKER).contains(&clamp));
}

/// The picker's typed fields are text inputs, so they announce no range
/// (no minimum, maximum or step), and they never put the shown value back over typed text: every
/// edit, Enter and focus loss is reported, and Rust decides.
#[test]
fn the_pattern_picker_fields_have_no_range_and_keep_typed_text() {
    let field = block(
        PATTERN_PICKER,
        "component PatternDraftEdit inherits Rectangle",
    );
    assert!(!field.contains("accessible-value-minimum"));
    assert!(!field.contains("accessible-value-maximum"));
    assert!(!field.contains("accessible-value-step"));
    assert!(field.contains("accessible-label: root.name;"));
    assert!(!field.contains("self.text = root.value;"));
    assert!(field.contains("edited(typed) => { root.edited(typed); }"));
    assert!(field.contains("accepted => { root.committed(); }"));
}

/// Neither New Design dialog converts a typed number: Rust reads each field with the reader
/// Create uses.
#[test]
fn no_new_design_dialog_reads_a_number_itself() {
    let desktop = app_source::source("ui/components/new_design_dialog.slint").code();
    let browser =
        app_source::source("../pleochroma-web/ui/editor/new_design_dialog.slint").code();
    for code in [desktop, browser] {
        assert!(!code.contains("to-float()"), "{code}");
    }
}

/// The metadata editor has no copy of the number rule, and the Reset Tutorial Progress line
/// shows the settings writer's answer, not the click.
#[test]
fn ratios_are_finite_and_tutorial_feedback_comes_from_the_writer() {
    let metadata = app_source::source("ui/components/metadata_editor_dialog.slint").code();
    assert!(!metadata.contains("to-float()"), "{metadata}");
    let preferences = flat_code(PREFERENCES_DIALOG);
    assert!(!preferences.contains("root.tutorial_feedback = \"Tutorial progress was reset.\""));
    assert!(preferences.contains("text: PreferencesModel.tutorial_feedback;"));
}

/// The RI Match limits stay valid for a narrow vault span, the regenerate
/// actions close the popup and the header counts every filter.
#[test]
fn filter_limits_regenerate_menu_and_indicator_stay_valid() {
    let panel = flat_code(FILTER_PANEL);
    assert!(panel.contains(
        "Math.max(0.001, (LibraryModel.ri_bounds_max - LibraryModel.ri_bounds_min) / 2)"
    ));
    assert!(!panel.contains("ri_tolerance_value = 0.02;"));
    assert!(flat_code(LIBRARY_MODEL).contains(
        "ri_bounds_max <= 0 ? 0.02 : Math.min(0.02, Math.max(0.001,"
    ));
    assert_eq!(
        panel
            .matches("LibraryModel.ri_center_for(LibraryModel.ri_material_default)")
            .count(),
        1
    );
    assert!(panel.contains("LibraryModel.toggle_ri_match()"));
    let mut setting_center = Vec::new();
    for file in app_source::production_sources() {
        let code = file.code();
        assert!(
            !code.contains("set_ri_tolerance_value"),
            "{}",
            file.path()
        );
        if code.contains("set_ri_tolerance_center") {
            setting_center.push(file.path().to_owned());
        }
    }
    assert_eq!(setting_center, ["src/gui/startup_settings.rs"]);
    for call in [
        "LibraryModel.regenerate_previews_for_filtered_set(); root.close();",
        "LibraryModel.regenerate_tilt_curves_for_filtered_set(); root.close();",
    ] {
        assert!(panel.contains(call), "{call}");
    }
    assert!(
        flat_code(HEADER)
            .contains("property <bool> filters_active: LibraryModel.filters_active();")
    );
    assert!(panel.contains("function reset() { LibraryModel.reset_filters(); }"));
}

const FILTER_READER: &str = "src/gui/library/search/filters.rs";

/// Every filter the indicator counts is cleared by Reset and read by
/// the search snapshot (which the regenerate batches resolve), so the three cannot drift apart.
#[test]
fn indicator_reset_and_batch_snapshot_share_one_filter_list() {
    let indicator = block(LIBRARY_MODEL, "public pure function filters_active()");
    let reset = block(LIBRARY_MODEL, "public function reset_filters()");
    let reader = flat_code(FILTER_READER);
    for (property, getter) in [
        ("ri_filter_min", "get_ri_filter_min"),
        ("ri_filter_max", "get_ri_filter_max"),
        ("lw_filter_min", "get_lw_filter_min"),
        ("lw_filter_max", "get_lw_filter_max"),
        ("volume_filter_min", "get_volume_filter_min"),
        ("volume_filter_max", "get_volume_filter_max"),
        ("facets_filter_min", "get_facets_filter_min"),
        ("facets_filter_max", "get_facets_filter_max"),
        ("ri_tolerance_enabled", "get_ri_tolerance_enabled"),
        ("show_ignored", "get_show_ignored"),
        ("local_only_filter", "get_local_only_filter"),
        ("active_tag_filter_name", "get_active_tag_filter_name"),
        ("performance_filters", "get_performance_filters"),
    ] {
        assert!(
            indicator.contains(property),
            "the indicator does not count {property}"
        );
        let cleared = reset.contains(&format!("{property} = "))
            || reset.contains(&format!("{property}_clear("));
        assert!(cleared, "Reset does not clear {property}");
        assert!(
            reader.contains(getter),
            "the search snapshot does not read {property}"
        );
    }
}

/// Every range end has an "explicit" flag that the range slider sets
/// when the cutter moves it, that the indicator counts, Reset clears and the search snapshot
/// reads, so an end set on the data edge is a bound and not "no filter".
#[test]
fn every_range_end_has_an_explicit_flag_the_slider_sets_and_the_reader_reads() {
    let indicator = block(LIBRARY_MODEL, "public pure function filters_active()");
    let reset = block(LIBRARY_MODEL, "public function reset_filters()");
    let panel = flat_code(FILTER_PANEL);
    let reader = flat_code(FILTER_READER);
    for attribute in ["ri", "lw", "volume", "facets"] {
        for end in ["min", "max"] {
            let flag = format!("{attribute}_{end}_explicit");
            assert!(
                indicator.contains(&flag),
                "the indicator does not count {flag}"
            );
            assert!(
                reset.contains(&format!("{flag} = false;")),
                "Reset keeps {flag}"
            );
            assert!(
                panel.contains(&format!("{end}_explicit <=> LibraryModel.{flag};")),
                "the {attribute} row does not bind {flag}"
            );
            assert!(
                reader.contains(&format!("get_{flag}")),
                "the reader ignores {flag}"
            );
        }
    }
    assert!(
        panel.contains("root.min_explicit = true;")
            && panel.contains("root.max_explicit = true;")
    );
}

/// The files whose key handler takes Escape on the Design place: the picture, the tier table
/// and the window's own shortcuts.
const ESCAPE_HANDLERS: [&str; 3] = [
    "ui/components/solid_viewport.slint",
    "ui/components/editor_tier_table.slint",
    "ui/components/app/shortcut_scope.slint",
];

/// The Escape arm of the key handler in `path`: the block after its `Key.Escape` test, comments
/// and strings blanked.
fn escape_arm(path: &str) -> String {
    let code = app_source::source(path).code();
    let at = code.find("Key.Escape").expect("the Escape arm");
    let open = at + code[at..].find('{').expect("its block");
    let mut depth = 0_i32;
    let (end, _) = code[open..]
        .char_indices()
        .find(|&(_, ch)| {
            depth += match ch {
                '{' => 1,
                '}' => -1,
                _ => 0,
            };
            depth == 0
        })
        .expect("the end of the arm");
    code[open..=open + end].to_owned()
}

/// In the Diagram view Escape returns an enlarged panel before the figures popover, and the Pick
/// and Slice rungs do not run for modes the picture does not offer.
#[test]
fn escape_in_the_diagram_view_does_not_end_hidden_modes() {
    let ladder = app_source::source("ui/models/escape_ladder.slint").code();
    let panel = ladder
        .find("diagram_enlarged_panel")
        .expect("the panel's rung");
    let popover = ladder
        .find("figures_help_open")
        .expect("the popover's rung");
    assert!(panel < popover, "the panel returns before the popover closes");
    let picture = escape_arm(ESCAPE_HANDLERS[0]);
    assert!(picture.contains("root.pick_on"), "{picture}");
    assert!(picture.contains("root.slice_on"), "{picture}");
    assert!(!picture.contains("view_mode"), "{picture}");
    let fallback = escape_arm(ESCAPE_HANDLERS[2]);
    assert!(!fallback.contains("pick_mode"), "{fallback}");
}

/// The zoomed diagram is anchored at its top left corner, so its pan is clamped to
/// `[extent * (1 - zoom), 0]` and is clamped again when the zoom or the size changes. The wheel
/// works both pans out before it writes the zoom.
#[test]
fn diagram_pan_is_clamped_to_the_zoomed_extent_on_every_geometry_change() {
    assert_eq!(
        block(
            DIAGRAM_MATH,
            "public pure function clamp_pan(value: length, extent: length, zoom: float) -> length",
        ),
        "return max(extent * (1 - zoom), min(0px, value));",
        "the pan clamp is [extent * (1 - zoom), 0]"
    );
    let viewport = flat_code(SOLID_VIEWPORT);
    assert_eq!(
        viewport.matches("DiagramMath.clamp_pan(").count(),
        4,
        "the drag pan and the re-clamp (two axes each) use the one clamp"
    );
    assert!(block(SOLID_VIEWPORT, "changed diagram_zoom =>").starts_with(
        "ManipulateModel.view_zoom = root.diagram_zoom; root.reclamp_diagram_pan();"
    ));
    assert!(viewport.contains("changed width => {"));
    assert_eq!(
        viewport
            .matches("root.resize_pulse += 1; root.reclamp_diagram_pan(); }")
            .count(),
        2,
        "both the width and the height handler re-clamp"
    );
    let handler = block(SOLID_VIEWPORT, "scroll-event(event) =>");
    let written = handler
        .rfind("root.diagram_zoom = ")
        .expect("the handler writes the zoom");
    assert_eq!(handler.matches("DiagramMath.pan_about(").count(), 2);
    assert_eq!(handler[..written].matches("DiagramMath.pan_about(").count(), 2);
}

/// The arithmetic of the Diagram stands once, in the UI kit, and the wheel takes its zoom from
/// there.
#[test]
fn the_diagram_wheel_goes_through_the_shared_arithmetic() {
    let viewport = flat_code(SOLID_VIEWPORT);
    assert_eq!(viewport.matches("- (event.delta-y").count(), 0);
    assert_eq!(
        viewport
            .matches("DiagramMath.wheel_zoom(root.diagram_zoom, event.delta-y / 1px)")
            .count(),
        1
    );
    assert!(viewport.contains("@pleochroma-kit/shared/diagram_math.slint"));
    assert!(flat_code(DIAGRAM_MATH).contains("return max(1.0, min(6.0, zoom + turn * 0.003));"));
    let own = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("ui/components/solid_viewport/diagram_math.slint");
    assert!(!own.exists(), "the app has no arithmetic of its own");
}

/// The stale-render relaxation applies only to an orbit or pan that really moved, and the
/// pick and provisional-tier shortcuts are gated by mode, as the visible controls are.
#[test]
fn shortcuts_and_stale_checks_follow_the_mode_and_the_gesture() {
    assert!(flat_code(SOLID_VIEWPORT).contains(
        "is_dragging: root.is_dragging && !root.is_light_drag && !root.is_pose_drag && root.drag_distance >= 3;"
    ));
    // Where the tools exist is said once (`ShowState.tools`): nobody writes it a second time.
    let viewport = app_source::source("ui/components/solid_viewport.slint").code();
    for property in ["property <bool> slice_on:", "property <bool> pick_on:"] {
        let bound = viewport.split_once(property).expect(property).1;
        let bound = bound.split_once(';').expect("the end of the binding").0;
        assert!(bound.contains("ShowState.tools"), "{property}{bound}");
    }
    let handler = viewport
        .split_once("viewport_focus := FocusScope")
        .expect("the key scope")
        .1;
    let handler = handler
        .split_once("drag_area := TouchArea")
        .expect("the pointer area")
        .0;
    for branch in handler.split("else if") {
        let of_a_tool = ["slice_", "pick_", "provisional_active"]
            .iter()
            .any(|word| branch.contains(word));
        assert!(
            !of_a_tool || (!branch.contains("view_mode") && !branch.contains("clean")),
            "{branch}"
        );
    }
    let stack = app_source::source("ui/components/solid_viewport/overlay_stack.slint").code();
    assert!(!stack.contains("editable_picture"));
}

/// Reset Filters clears the tag chip too, and the tag row is mounted only when there is a tag,
/// not hidden.
#[test]
fn reset_filters_clears_the_tag_chip() {
    // The panel's reset calls the model's `reset_filters`, which clears the chip.
    let panel = flat_code(FILTER_PANEL);
    assert!(panel.contains("function reset() { LibraryModel.reset_filters(); }"));
    let body = block(LIBRARY_MODEL, "public function reset_filters()");
    assert!(body.contains("active_tag_filter_name = \"\";"));
    assert!(!panel.contains("visible:"));
}

/// The header Import button honors the guide's file-operation lock, as the empty state's
/// Import cards do, and the Import dialog follows the import's own stage, not the shared busy
/// flag that any other library work sets and clears.
#[test]
fn header_import_is_guide_gated_and_the_dialog_tracks_the_import_itself() {
    let button = block(HEADER, "import_btn := Button");
    assert!(button.contains("enabled: GuideModel.allows_file_ops();"));
    let dialog = flat_code(IMPORT_DIALOG);
    assert!(dialog.contains("LibraryModel.import_stage"));
    assert!(!dialog.contains("LibraryModel.is_busy"));
}

const RENDER_OUTPUT_TAB: &str = "ui/components/parameters_panel/render_output_tab.slint";
const KIT_SUMMARY: &str = "ui/components/kit/r2r.slint";
const VIEWPORT_MODEL: &str = "ui/models/viewport.slint";

/// The Render tab's Export and Tilt Video buttons honor the guide's
/// file and advanced locks, as the menus and shortcuts do, and a disabled row action never
/// fires.
#[test]
fn the_render_tab_launch_buttons_follow_the_guide_locks() {
    let export = element_bound(RENDER_OUTPUT_TAB, "label", "\"Still Picture\"");
    assert!(export.contains("action_enabled: GuideModel.allows_file_ops();"));
    assert!(export.contains("if GuideModel.allows_file_ops() { ExportModel.is_open = true;"));
    let tilt = element_bound(RENDER_OUTPUT_TAB, "label", "\"Tilt Video\"");
    assert!(tilt.contains("action_enabled: GuideModel.allows_advanced();"));
    assert!(tilt.contains("if GuideModel.allows_advanced() {"));
    assert!(tilt.contains("TiltModel.open_dialog();"));
    let summary = flat_code(KIT_SUMMARY);
    assert!(summary.contains("enabled: root.action_enabled;"));
    assert!(summary.contains("if root.action_enabled { root.action_clicked();"));
}

/// Before Rust pushes the owner, the viewport shows the editor's
/// design only when `view_owner` says so (the placeholder starts at owner 0).
#[test]
fn the_viewport_starts_showing_the_editor_design_only_for_the_editor_owner() {
    let model = flat_code(VIEWPORT_MODEL);
    assert!(model.contains("in property <int> view_owner: 0;"));
    assert!(model.contains("in property <bool> shows_editor_design: view_owner == 1;"));
    assert!(!model.contains("shows_editor_design: true;"));
}

/// Whether the figures card fits does not depend on the hint line being shown, so a hover
/// that shows the hint cannot change the framing cover.
#[test]
fn the_figures_card_fit_does_not_change_with_the_hint_line() {
    let binding = |property| component_binding(OVERLAY_STACK, property);
    assert_eq!(binding("edit-figures-fit"), "root.stack_room >= root.folded_figures_height");
    assert_eq!(binding("stack-room"), "max(0px, root.edit_figures_limit - root.stack_y)");
    assert_eq!(binding("stack-y"), "banners.y + banners.room");
    assert_eq!(binding("edit-figures-limit"), "root.bottom_row_top - root.figures_gap");
    assert_eq!(binding("folded-figures-height"), "36px");
    assert_eq!(binding("figures-gap"), "4px");
    assert_eq!(binding("edit-figures-y"), "root.stack_y + root.hint_room");
    assert_eq!(
        binding("top-cover"),
        "root.stack_y + 46px + (root.edit_figures_on && root.edit_figures_fit ? root.figures_height + 8px : 0px)"
    );
    let banners = block(OVERLAY_STACK, "banners := DesignBanners");
    assert!(!banners.contains("hint_room") && !banners.contains("hint_on"), "{banners}");
}

const WORKSPACE_PANE: &str = "ui/components/app/workspace_pane.slint";
const FIGURES_HELP: &str = "ui/components/gem_viewport/figures_help.slint";
const LIVE_FIGURES: &str = "ui/components/gem_viewport/live_figures.slint";
const EDIT_FIGURES: &str = "ui/components/solid_viewport/edit_figures.slint";

/// A library detail cleared while a catalogue picture stays on screen leaves the viewport
/// mounted (`clear_current_detail_display` leaves the viewport alone): only an actual pending
/// request (`requested_entry_id >= 0`) shows the loading placeholder, never `view_owner == 2`
/// alone.
#[test]
fn a_cleared_library_detail_leaves_the_viewport_and_its_figures_card_mounted() {
    let pending = component_binding(WORKSPACE_PANE, "preview-pending");
    assert!(
        pending.contains("&& LibraryModel.requested_entry_id >= 0"),
        "{pending}"
    );
    assert!(
        !pending.contains("ViewportModel.view_owner == 2"),
        "{pending}"
    );
}

/// The face-up figures popover takes no keyboard focus of its own, so Space or Return on the
/// card's ? button keeps the focus there and a second press closes the popover again; Escape
/// closes it through `EscapeLadder`, and no handler keeps a list of its own.
#[test]
fn the_figures_popover_keeps_focus_and_escape_closes_it() {
    let help = flat_code(FIGURES_HELP);
    assert!(!help.contains("help_keys"));
    assert!(!help.contains(".focus()"));
    for path in ESCAPE_HANDLERS {
        let arm = escape_arm(path);
        let overlay = arm
            .find("EscapeLadder.close_overlay()")
            .unwrap_or_else(|| panic!("{path}: {arm}"));
        let selection = arm
            .find("EscapeLadder.clear_selection()")
            .unwrap_or_else(|| panic!("{path}: {arm}"));
        assert!(overlay < selection, "{path}: {arm}");
        for own in [
            "selected_tier_index = -1",
            "diagram_enlarged_panel",
            "figures_help_open",
        ] {
            assert!(!arm.contains(own), "{path} holds {own}: {arm}");
        }
    }
}

/// The figures cards bind `folded` two-way to a local state mirrored from the preference, so
/// folding the card by hand persists and a later change of the preference opens or folds it
/// again; the narrow card starts folded and follows the preference like the wide one.
#[test]
fn the_figures_cards_follow_the_folded_preference_twice_bound() {
    for path in [LIVE_FIGURES, EDIT_FIGURES] {
        let source = flat_code(path);
        assert!(source.contains("folded <=> root.narrow_folded;"));
        assert!(source.contains("folded <=> root.wide_folded;"));
        assert!(source.contains("changed tracked_folded => {"));
        assert_eq!(
            source
                .matches("fold_toggled(f) => { ViewportModel.figures_folded_set(f); }")
                .count(),
            2,
            "both card states write the preference through its setter"
        );
    }
}
