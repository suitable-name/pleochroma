//! The Crystal Axis card on the browser's Stone tab: the lesson events its preset buttons
//! produce, its words and that it is never behind Advanced.

use pleochroma_cut_core::{AxisPreset, ColorPresetId};
use pleochroma_editor::guide::{
    Guide, GuideCatalog, GuideCategory, GuideStep, STONE_TAB_DESKTOP_PARTS, WebLibrary,
    viewing_events::{
        CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN, CRYSTAL_AXIS_AS_MATERIAL, CRYSTAL_AXIS_DRAG_CANCELLED,
        CRYSTAL_AXIS_DRAGGED, CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN, CRYSTAL_AXIS_SET_FOR_STONE,
        CRYSTAL_AXIS_SHOWN, CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN, CRYSTAL_SECOND_AXIS_CHANGED,
        color_preset_event, geometry_preset_event,
    },
    web_text_problems,
};

use super::{
    Files, common::web_app, contains_word, is_raised, is_runner_file, makes_raising_call,
    read_source,
};

/// The event names `geometry_preset_event` can return, one per geometry preset.
fn geometry_names() -> Vec<&'static str> {
    AxisPreset::ALL
        .into_iter()
        .map(geometry_preset_event)
        .collect()
}

/// The event names `color_preset_event` can return, one per color-named preset.
fn color_names() -> Vec<&'static str> {
    [
        ColorPresetId::BestBlueFaceUp,
        ColorPresetId::VioletFaceUp,
        ColorPresetId::StrongestColorChange,
        ColorPresetId::BestGreenFaceUp,
    ]
    .map(color_preset_event)
    .to_vec()
}

/// Whether `name` is one of `names` and a page Rust file outside the runner calls `producer`
/// and makes a raising call: one raise call of the producer raises every name it can return.
fn producer_raised(name: &str, producer: &str, names: &[&str], rust: &Files) -> bool {
    names.contains(&name)
        && rust.iter().any(|(path, text)| {
            !is_runner_file(path) && contains_word(text, producer) && makes_raising_call(text)
        })
}

/// Whether `name` is a preset event the page raises through `geometry_preset_event` or
/// `color_preset_event` (for [`is_raised`]).
pub fn produced_event_raised(name: &str, rust: &Files) -> bool {
    producer_raised(name, "geometry_preset_event", &geometry_names(), rust)
        || producer_raised(name, "color_preset_event", &color_names(), rust)
}

/// One Crystal Axis preset button's event counts as raised when a page file calls its event
/// producer beside a raising call; without a raising call, or from the runner, it does not.
#[test]
fn a_produced_event_counts_where_its_function_is_raised() {
    let slint: Vec<(String, String)> = Vec::new();
    let geometry: Vec<(String, String)> = vec![(
        "src/editor/stone/axis.rs".to_owned(),
        "fn apply(ctx: &Ctx, preset: AxisPreset) { raise(ctx, geometry_preset_event(preset)); }"
            .to_owned(),
    )];
    assert!(is_raised(
        "crystal_axis_in_table_plane_chosen",
        &geometry,
        &slint,
        &[]
    ));
    assert!(is_raised(
        "crystal_axis_through_table_chosen",
        &geometry,
        &slint,
        &[]
    ));
    assert!(is_raised(
        "crystal_axis_along_width_chosen",
        &geometry,
        &slint,
        &[]
    ));
    assert!(!is_raised(
        "crystal_axis_best_blue_chosen",
        &geometry,
        &slint,
        &[]
    ));

    let color: Vec<(String, String)> = vec![(
        "src/editor/stone/axis.rs".to_owned(),
        "fn apply(ctx: &Ctx, id: ColorPresetId) { raise(ctx, color_preset_event(id)); }".to_owned(),
    )];
    assert!(is_raised("crystal_axis_violet_chosen", &color, &slint, &[]));
    assert!(!is_raised(
        "crystal_axis_in_table_plane_chosen",
        &color,
        &slint,
        &[]
    ));

    let no_raise: Vec<(String, String)> = vec![(
        "src/editor/stone/axis.rs".to_owned(),
        "let name = geometry_preset_event(preset);".to_owned(),
    )];
    assert!(!is_raised(
        "crystal_axis_in_table_plane_chosen",
        &no_raise,
        &slint,
        &[]
    ));

    let runner: Vec<(String, String)> = vec![(
        "src/editor/guide.rs".to_owned(),
        "fn judge(preset: AxisPreset) { raise(ctx, geometry_preset_event(preset)); }".to_owned(),
    )];
    assert!(!is_raised(
        "crystal_axis_in_table_plane_chosen",
        &runner,
        &slint,
        &[]
    ));
}

/// The Crystal Axis card is not behind Advanced: its Slint file names neither Advanced gate,
/// the Stone tab draws it under MATERIAL EFFECTS before Girdle & Edges, and it carries the
/// desktop's words verbatim.
#[test]
fn the_axis_card_is_never_behind_advanced_mode() {
    let Some(app) = web_app() else {
        return;
    };
    let card = read_source(&app, "ui/editor/stone_axis_card.slint");
    for banned in ["allows-advanced", "shows-advanced"] {
        assert!(
            !card.contains(banned),
            "stone_axis_card.slint reads {banned:?}: the card is not Advanced-only"
        );
    }
    for wanted in [
        "Optical axis direction",
        "This material is isotropic (e.g. Diamond, Spinel, Cubic Zirconia). It has no crystal axis to orient.",
        "labels: [\"As Material\", \"Set for This Stone\"]",
        "Tilt is measured from the table normal, azimuth around it.",
        "The material's own axis is used. Choose a preset below, or Set for This Stone, to turn it.",
        "\"Through the Table\"",
        "\"In the Table Plane\"",
        "\"Along the Width\"",
        "\"Tilt\"",
        "\"Azimuth\"",
        "\"Second Axis\"",
        "labels: [\"Not Set\", \"Set\"]",
        "\"Turn\"",
        "The picture uses the Render Settings' own material: switch Linked to Design on to see this axis.",
    ] {
        assert!(
            card.contains(wanted),
            "stone_axis_card.slint lacks {wanted:?}"
        );
    }
    let tab = read_source(&app, "ui/editor/stone_tab.slint");
    assert!(
        tab.contains("StoneAxisCard {}"),
        "the Stone tab does not draw the Crystal Axis card"
    );
    let axis_at = tab
        .find("title: \"Crystal Axis\"")
        .expect("the Stone tab has the Crystal Axis fold header");
    let edges_at = tab
        .find("title: \"Girdle & Edges\"")
        .expect("the Stone tab has the Girdle & Edges fold card");
    assert!(
        axis_at < edges_at,
        "the Crystal Axis card does not come first under MATERIAL EFFECTS"
    );
}

/// A web lesson line may name the Crystal Axis card on the Stone tab: the browser draws it, so
/// it is no longer a part of the desktop Stone tab the browser lacks.
#[test]
fn a_stone_tab_line_may_name_the_crystal_axis() {
    assert!(
        !STONE_TAB_DESKTOP_PARTS.contains(&"Crystal Axis"),
        "STONE_TAB_DESKTOP_PARTS still lists Crystal Axis, which the Stone tab draws"
    );
    let guide = Guide::new("axis-sample", "Sample", "A sample.", GuideCategory::Tiers).step(
        GuideStep::new(
            "Read",
            "In the Stone tab, open the Crystal Axis card and click Set for This Stone.",
        ),
    );
    assert_eq!(
        web_text_problems(&guide, false),
        Vec::<String>::new(),
        "a Stone tab line naming the Crystal Axis card is flagged"
    );
}

/// The `AxisCardModel` global is exported for Rust and carries the properties and callbacks
/// the card and `src/editor/stone/axis.rs` share.
#[test]
fn the_axis_card_model_is_exported_with_its_controls() {
    let Some(app) = web_app() else {
        return;
    };
    let model = read_source(&app, "ui/editor/stone_model.slint");
    assert!(model.contains("export global AxisCardModel"));
    for member in [
        "in property <string> material-name",
        "in property <bool> axis-available",
        "in property <bool> biaxial",
        "in property <string> biaxial-text",
        "in property <bool> set-for-stone",
        "property <float> tilt",
        "property <float> azimuth",
        "in property <bool> second-set",
        "property <float> second-turn",
        "in property <[string]> geometry-labels",
        "in property <[string]> geometry-hints",
        "in property <bool> width-available",
        "in property <[string]> color-labels",
        "in property <[color]> color-swatches",
        "in property <int> active-preset",
        "in property <string> note",
        "in property <bool> linked",
        "in-out property <bool> axis-folded",
        "callback set-for-stone-chosen(bool)",
        "callback geometry-preset-chosen(int)",
        "callback color-preset-chosen(int)",
        "callback angles-moved(float, float)",
        "callback angles-released()",
        "callback second-axis-chosen(bool)",
        "callback second-turn-moved(float)",
        "callback second-turn-released()",
    ] {
        assert!(model.contains(member), "AxisCardModel lacks {member:?}");
    }
    let app_slint = read_source(&app, "ui/app.slint");
    assert!(
        app_slint.contains("export { AxisCardModel, StoneModel }"),
        "app.slint does not export AxisCardModel as a Rust type"
    );
}

/// The page's Crystal Axis glue applies every control as one undoable
/// `Edit::SetRenderEffects`, skips an edit whose effects the design already has (the shared
/// `effects_edit` rule), coalesces the slider gestures under keys of its own, takes the
/// material's color presets from the cache, raises the desktop's events and pushes again
/// when Linked to Design changes.
#[test]
fn the_axis_card_glue_applies_and_raises_the_controls() {
    let Some(app) = web_app() else {
        return;
    };
    let axis = read_source(&app, "src/editor/stone/axis.rs");
    for needle in [
        "let Some(edit) = effects_edit(&session.design, effects) else {",
        "session.apply(edit)",
        "CRYSTAL_AXIS_SET_FOR_STONE",
        "CRYSTAL_AXIS_AS_MATERIAL",
        "CRYSTAL_SECOND_AXIS_CHANGED",
        "geometry_preset_event(preset)",
        "color_preset_event(preset.id)",
        "axis_overlay::show_for_session(ctx)",
        "WIDTH_CACHE",
        "&pcx.app.color_presets",
        "axis_card_with(",
        "with_color_preset_from",
    ] {
        assert!(axis.contains(needle), "stone/axis.rs lacks {needle:?}");
    }
    assert!(
        !axis.contains("color_presets(&material)"),
        "the color-preset click's event lookup recomputes the presets"
    );
    assert!(
        !axis.contains("with_color_preset(effects"),
        "the color-preset edit recomputes the presets instead of taking the cached list"
    );
    let look = read_source(&app, "src/editor/stone/look.rs");
    for key in ["0x5354_4C4B_0000_0003", "0x5354_4C4B_0000_0004"] {
        assert!(
            axis.contains(key),
            "stone/axis.rs lacks the coalescing key {key}"
        );
        assert!(
            !look.contains(key),
            "{key} is also a look slider's coalescing key"
        );
    }
    let module = read_source(&app, "src/editor/stone/mod.rs");
    assert!(module.contains("mod axis;"));
    assert!(module.contains("axis::wire(ui, ctx);"));
    let push = read_source(&app, "src/editor/stone/push.rs");
    assert!(push.contains("axis::push(pcx);"));
    assert!(push.contains("axis::clear(ui);"));
    let poll = read_source(&app, "src/editor/inspector/poll.rs");
    assert!(
        poll.contains("link_material: app.settings.link_material"),
        "the inspector poll does not push again when Linked to Design changes"
    );
}

/// Whether `source` calls the function `color_presets`, which works a material's presets out
/// afresh. A longer name ending in it, such as the card's `set_color_presets`, is another
/// function.
fn calls_color_presets(source: &str) -> bool {
    source
        .match_indices("color_presets(")
        .any(|(at, _)| !source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
}

#[test]
fn only_the_preset_function_itself_counts_as_a_preset_call() {
    assert!(calls_color_presets("let all = color_presets(&material);"));
    assert!(calls_color_presets("crystal_axis::color_presets(material)"));
    assert!(!calls_color_presets(
        "fn set_color_presets(model: &Model) {}"
    ));
    assert!(!calls_color_presets("app.color_presets.presets(&material)"));
}

/// The page keeps one color-preset memo, in its state, and the Rough
/// Planner takes a clone of it. A memo or cache of its own in either view works the presets
/// of one material out once per view.
#[test]
fn the_stone_tab_and_the_planner_share_the_pages_preset_memo() {
    let Some(app) = web_app() else {
        return;
    };
    let planner = read_source(&app, "src/planner/axis.rs");
    assert!(
        planner.contains("state.axis.presets = ctx.state.borrow().color_presets.clone()"),
        "the planner does not take the page's preset memo"
    );
    let stone = read_source(&app, "src/editor/stone/axis.rs");
    for (file, source) in [("planner/axis.rs", &planner), ("stone/axis.rs", &stone)] {
        for own in ["ColorPresetMemo::default", "COLOR_PRESET"] {
            assert!(
                !source.contains(own),
                "{file} keeps presets of its own: {own:?}"
            );
        }
        assert!(
            !calls_color_presets(source),
            "{file} works the presets out itself: \"color_presets(\""
        );
    }
}

/// The browser's Crystal Axis overlay: some page source raises the lesson event
/// `crystal_axis_shown` when the line is turned on, and a Slint component draws the
/// `crystal_axis_toggle` highlight target for a lesson's outline.
///
/// The offered sapphire lesson uses both hooks; this pins them directly too.
#[test]
fn the_crystal_axis_pill_is_drawn_and_the_shown_event_raised() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = super::common::sources(&app, "src", "rs");
    let slint = super::common::sources(&app, "ui", "slint");
    assert!(
        is_raised("crystal_axis_shown", &rust, &slint, &[]),
        "nothing in apps/pleochroma-web raises crystal_axis_shown when the Crystal Axis line \
         is turned on"
    );
    assert!(
        super::is_drawn("crystal_axis_toggle", &slint),
        "no component of apps/pleochroma-web/ui outlines the Crystal Axis pill for the \
         crystal_axis_toggle target"
    );
}

/// The browser's Crystal Axis handle drag: some page source raises the lesson events
/// `crystal_axis_dragged` on release and `crystal_axis_drag_cancelled` on Escape, and the
/// Render view draws the `solid_viewport` outline around its picture as the Solid view does
/// (the set-axis lesson's drag step outlines that target, and the picture can be dragged on
/// the Render tab too).
#[test]
fn the_handle_drag_events_are_raised_and_the_render_view_draws_the_viewport_outline() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = super::common::sources(&app, "src", "rs");
    let slint = super::common::sources(&app, "ui", "slint");
    for name in ["crystal_axis_dragged", "crystal_axis_drag_cancelled"] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing in apps/pleochroma-web raises {name} on the Crystal Axis handle"
        );
    }
    assert!(
        super::is_drawn("solid_viewport", &slint),
        "no component of apps/pleochroma-web/ui outlines solid_viewport"
    );
    let render = read_source(&app, "ui/views/render.slint");
    assert!(
        render.contains("GuideModel.highlight-target == \"solid_viewport\""),
        "the Render view does not draw the solid_viewport outline around its picture"
    );
}

/// The offered sapphire lesson waits for the browser's own hooks: the Render toolbar's Crystal
/// Axis pill raises the shown event, the Stone tab's controls raise Set for This Stone and
/// Through the Table, and the toolbar pill and the Stone tab draw the lesson's outline targets.
#[test]
fn the_offered_sapphire_lesson_waits_only_for_browser_hooks() {
    let Some(app) = web_app() else {
        return;
    };
    let catalogue = pleochroma_editor::guide::GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-orient-sapphire", WebLibrary::Unavailable)
        .expect("the sapphire lesson is offered on the web");
    let rust = super::common::sources(&app, "src", "rs");
    let slint = super::common::sources(&app, "ui", "slint");
    for name in [
        CRYSTAL_AXIS_SHOWN,
        CRYSTAL_AXIS_SET_FOR_STONE,
        CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
    ] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing in apps/pleochroma-web raises {name} for the sapphire lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.goal.events().contains(&name)),
            "the sapphire lesson does not wait for {name}"
        );
    }
    for target in ["crystal_axis_toggle", "stone_tab"] {
        assert!(
            super::is_drawn(target, &slint),
            "no component of apps/pleochroma-web/ui outlines {target} for the sapphire lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.highlight_target == target),
            "the sapphire lesson does not outline {target}"
        );
    }
}

/// The offered tourmaline lesson waits for the browser's own hooks: the page raises the three
/// geometry preset events through `geometry_preset_event`, the lesson waits for the two flat
/// presets it tries, and its steps outline the Stone tab and the header's view tabs, which the
/// browser draws.
#[test]
fn the_offered_tourmaline_lesson_waits_only_for_browser_hooks() {
    let Some(app) = web_app() else {
        return;
    };
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide(
            "materials-tourmaline-axis-in-table",
            WebLibrary::Unavailable,
        )
        .expect("the tourmaline lesson is offered on the web");
    let rust = super::common::sources(&app, "src", "rs");
    let slint = super::common::sources(&app, "ui", "slint");
    for name in [
        CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
        CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN,
        CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN,
    ] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing in apps/pleochroma-web raises {name} for the crystal-axis lessons"
        );
    }
    for name in [
        CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN,
        CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN,
    ] {
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.goal.events().contains(&name)),
            "the tourmaline lesson does not wait for {name}"
        );
    }
    for target in ["stone_tab", "view_modes"] {
        assert!(
            super::is_drawn(target, &slint),
            "no component of apps/pleochroma-web/ui outlines {target} for the tourmaline lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.highlight_target == target),
            "the tourmaline lesson does not outline {target}"
        );
    }
}

/// The offered tanzanite lesson waits for the browser's own hooks: the page raises the two
/// color-preset events through `color_preset_event` and the Second Axis change from the Stone
/// tab's Second Axis pills and Turn slider, the lesson waits for all three, and its steps
/// outline the Stone tab and the header's view tabs, which the browser draws.
#[test]
fn the_offered_tanzanite_lesson_waits_only_for_browser_hooks() {
    let Some(app) = web_app() else {
        return;
    };
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-best-blue-tanzanite", WebLibrary::Unavailable)
        .expect("the tanzanite lesson is offered on the web");
    let rust = super::common::sources(&app, "src", "rs");
    let slint = super::common::sources(&app, "ui", "slint");
    for name in [
        CRYSTAL_SECOND_AXIS_CHANGED,
        color_preset_event(ColorPresetId::BestBlueFaceUp),
        color_preset_event(ColorPresetId::VioletFaceUp),
    ] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing in apps/pleochroma-web raises {name} for the tanzanite lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.goal.events().contains(&name)),
            "the tanzanite lesson does not wait for {name}"
        );
    }
    for target in ["stone_tab", "view_modes"] {
        assert!(
            super::is_drawn(target, &slint),
            "no component of apps/pleochroma-web/ui outlines {target} for the tanzanite lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.highlight_target == target),
            "the tanzanite lesson does not outline {target}"
        );
    }
}

/// The offered set-axis lesson waits for the browser's own hooks: the page raises the shown,
/// drag, Escape and As Material events, the lesson waits for all four of them, and its steps
/// outline the toolbar's Crystal Axis pill, the Stone tab and the picture, which the browser
/// draws.
#[test]
fn the_offered_set_axis_lesson_waits_only_for_browser_hooks() {
    let Some(app) = web_app() else {
        return;
    };
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-set-crystal-axis", WebLibrary::Unavailable)
        .expect("the set-axis lesson is offered on the web");
    let rust = super::common::sources(&app, "src", "rs");
    let slint = super::common::sources(&app, "ui", "slint");
    for name in [
        CRYSTAL_AXIS_SHOWN,
        CRYSTAL_AXIS_DRAGGED,
        CRYSTAL_AXIS_DRAG_CANCELLED,
        CRYSTAL_AXIS_AS_MATERIAL,
    ] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing in apps/pleochroma-web raises {name} for the set-axis lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.goal.events().contains(&name)),
            "the set-axis lesson does not wait for {name}"
        );
    }
    for target in ["crystal_axis_toggle", "stone_tab", "solid_viewport"] {
        assert!(
            super::is_drawn(target, &slint),
            "no component of apps/pleochroma-web/ui outlines {target} for the set-axis lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.highlight_target == target),
            "the set-axis lesson does not outline {target}"
        );
    }
}

/// The offered silk lesson waits for the browser's own hooks: the page raises Set for This
/// Stone and the Through-the-Table preset event, the lesson waits for Set for This Stone, its
/// axis step names Through the Table, and its steps outline the Stone tab and the header's view
/// tabs, which the browser draws.
#[test]
fn the_offered_silk_lesson_waits_only_for_browser_hooks() {
    let Some(app) = web_app() else {
        return;
    };
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-silk-sapphire", WebLibrary::Unavailable)
        .expect("the silk lesson is offered on the web");
    let rust = super::common::sources(&app, "src", "rs");
    let slint = super::common::sources(&app, "ui", "slint");
    for name in [
        CRYSTAL_AXIS_SET_FOR_STONE,
        CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
    ] {
        assert!(
            is_raised(name, &rust, &slint, &[]),
            "nothing in apps/pleochroma-web raises {name} for the silk lesson"
        );
    }
    assert!(
        guide
            .steps
            .iter()
            .any(|step| step.goal.events().contains(&CRYSTAL_AXIS_SET_FOR_STONE)),
        "the silk lesson does not wait for {CRYSTAL_AXIS_SET_FOR_STONE}"
    );
    let axis = guide
        .steps
        .iter()
        .find(|step| step.title == "Set the axis for this stone")
        .expect("the silk lesson sets the axis for this stone");
    assert!(
        axis.actions
            .iter()
            .any(|action| action.contains("Through the Table")),
        "the axis step does not name Through the Table: {:?}",
        axis.actions
    );
    for target in ["stone_tab", "view_modes"] {
        assert!(
            super::is_drawn(target, &slint),
            "no component of apps/pleochroma-web/ui outlines {target} for the silk lesson"
        );
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.highlight_target == target),
            "the silk lesson does not outline {target}"
        );
    }
}
