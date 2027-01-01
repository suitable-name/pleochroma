//! Scenarios: the color controls keep the user's exact intent.
//!
//! `color_picker_hex_draft_gates_apply` drives the real hex field of the Stone tab's picker: text
//! that is no color yet keeps the draft as typed, disables the Use button and ignores Enter; a
//! valid hex enables it and Enter applies. `material_default_clears_a_color_override` forces the
//! physics-override conflict on a design that carries a color override: the other tiles stay
//! locked, the Material Default tile stays pressable, and one press clears the override as one
//! undo step. `color_editor_failed_match_leaves_nothing_to_use` fails the match of a new color
//! after a good one, through the slider and the picker callbacks, and then presses both real
//! actions. `the_swatches_follow_a_new_stone_width` changes the girdle width
//! and looks at a library design and back: the shown swatch follows the stone on the picture.
//! [`hosting`] holds the scenario of the two color editors, [`saving`] those of "Save as
//! Variant", [`reading`] the one of the two buttons that read the library.

use super::{
    Scenario,
    coverage::rows_color::save_variant,
    design_helpers::raise_inspector,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    library::{ensure_library_open, select_row},
};
use crate::support::{
    Ctx, ElementHandle, HarnessApp,
    app::{pump, wait_until},
    driving::stroke,
    library_designs,
};
use pleochroma_cut::{
    BodyColorEditorModel, ColorEditorHost, EditorModel, LibraryModel, MainWindow, ParametersModel,
    SolverState, UndoRedoLabels, ViewportModel, harness_support,
};
use pleochroma::optics::materials::{GemMaterial, variants::face_up_swatch};
use pleochroma_cut_core::material::CUSTOM_VARIANT_KEY;
use pleochroma_vault::{db::sqlite::Database, model::zoning::MaterialColorVariantRow};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The label of the picker's hex field.
const HEX_FIELD: &str = "Color as Hex Digits";
/// The picker's Apply button text inside the Stone tab's color editor.
const USE_BUTTON: &str = "Use";

mod custom_tile;
mod hosting;
mod reading;
mod saving;

/// The scenarios of this file, of [`hosting`], of [`saving`] and of [`reading`].
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "color_picker_hex_draft_gates_apply",
            seed: existing_install,
            run: hex_draft_gates_apply,
        },
        Scenario {
            name: "material_default_clears_a_color_override",
            seed: existing_install,
            run: material_default_clears_an_override,
        },
        Scenario {
            name: "color_editor_failed_match_leaves_nothing_to_use",
            seed: existing_install,
            run: failed_match_leaves_nothing_to_use,
        },
        Scenario {
            name: "a_preview_color_that_comes_too_late_leaves_the_design_alone",
            seed: existing_install,
            run: a_late_preview_color_leaves_the_design_alone,
        },
        Scenario {
            name: "the_swatches_follow_a_new_stone_width",
            seed: existing_install,
            run: the_swatches_follow_a_new_stone_width,
        },
    ]
    .into_iter()
    .chain(custom_tile::scenarios())
    .chain(hosting::scenarios())
    .chain(saving::scenarios())
    .chain(reading::scenarios())
    .collect()
}

/// The expected face-up dots at both widths, from the stored absorption and the built-in host.
fn width_swatches() -> Option<[slint::Color; 2]> {
    let choice = harness_support::editor_design()?.material.color_variant_override?;
    let host = GemMaterial::by_name(HOST)?;
    Some([4.0, 14.0].map(|width| {
        let [r, g, b] = face_up_swatch(&choice.absorption, choice.unit, width, &host).srgb;
        slint::Color::from_rgb_u8(r, g, b)
    }))
}

fn the_swatches_follow_a_new_stone_width(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let library = ui.global::<LibraryModel>();
    let bound = Duration::from_secs(30);
    let design_width = || harness_support::editor_design().and_then(|design| design.girdle_diameter_mm);
    if !ctx.expect(
        editor.invoke_apply_named_material(HOST.into(), 4.0) == 0,
        "swatch-material", "Sapphire at 4 mm was refused",
    ) || !ctx.wait_for("the 4 mm Sapphire design settles", bound, || {
        !editor.get_solve_running() && design_width() == Some(4.0)
    }) {
        return;
    }
    let Some(color) = tile_label(&ui, 1) else {
        ctx.expect(false, "color-tiles", "the Body Color list has no color tile");
        return;
    };
    if !ctx.expect(reveal_in_sidebar(ctx.app, &color) && press_any(ctx.app, &color),
        "design-with-a-color", format!("the color tile {color:?} could not be pressed"),
    ) || !ctx.wait_for("the picked color tile is applied and solved", bound, || {
        editor.get_body_color_index() == 1 && !editor.get_solve_running()
    }) {
        return;
    }
    let Some([at_four, at_fourteen]) = width_swatches() else {
        ctx.expect(false, "expected-swatches", "the Sapphire color variant was not stored");
        return;
    };
    let narrow = viewport.get_render_color_current();
    let refusal = editor.invoke_commit_stone_width("14".into());
    if !ctx.expect(refusal.is_empty(), "swatch-width", refusal)
        || !ctx.wait_for("the design settles at 14 mm", bound, || {
            design_width() == Some(14.0) && !editor.get_solve_running()
        })
    {
        return;
    }
    pump(300);
    let wide = viewport.get_render_color_current();
    let before = harness_support::editor_design_dump();
    if !ctx.expect(
        viewport.get_render_color_has_swatch() && narrow == at_four && wide == at_fourteen && wide != narrow
            && before.is_some() && editor.get_is_dirty(),
        "swatch-follows-the-width",
        format!("4 mm {narrow:?} expected {at_four:?}, 14 mm {wide:?} expected {at_fourteen:?}"),
    ) {
        return;
    }

    ensure_library_open(ctx);
    let Some((id, _)) = select_row(ctx, 0) else {
        ctx.expect(false, "library-select", "the library list is empty");
        return;
    };
    if !ctx.wait_for("the selected library design takes the picture", bound, || {
        library.get_selected_entry_id() == id && viewport.get_view_owner() == 2
            && viewport.get_view_only_reason() == 1
            && harness_support::held_stone().is_some_and(|(entry, _)| entry == Some(i64::from(id)))
    }) {
        return;
    }
    viewport.invoke_library_material_chosen(HOST.into());
    if !ctx.wait_for("the library stone is shown as Sapphire", bound, || {
        viewport.get_traced_material_name() == HOST && viewport.get_view_owner() == 2
    }) {
        return;
    }
    ui.invoke_edit_view_entered();
    if !ctx.wait_for("the picture shows the open design again", bound, || {
        viewport.get_view_owner() == 1 && !editor.get_solve_running()
    }) {
        return;
    }
    pump(300);
    let back = viewport.get_render_color_current();
    ctx.expect(
        viewport.get_render_color_has_swatch() && back == wide && back == at_fourteen
            && design_width() == Some(14.0) && editor.get_is_dirty()
            && harness_support::editor_design_dump() == before,
        "swatch-after-the-library-design",
        format!("returned {back:?}, before {wide:?}, expected {at_fourteen:?}, design width {:?}", design_width()),
    );
    ctx.check_health("swatches follow the stone width");
}

/// Whether the first element labelled `label` is enabled; `None` when it is not shown.
pub(super) fn tile_enabled(app: &HarnessApp, label: &str) -> Option<bool> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .next()
        .map(|e| e.accessible_enabled() != Some(false))
}

/// Whether the element labelled `label` with `role` is enabled; `None` when it is not shown.
fn enabled_of(app: &HarnessApp, label: &str, role: AccessibleRole) -> Option<bool> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(role))
        .map(|e| e.accessible_enabled() != Some(false))
}

/// Activates the element labelled `label` with the given role.
pub(super) fn press_role(app: &HarnessApp, label: &str, role: AccessibleRole) -> bool {
    let element = app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(role) && e.accessible_enabled() != Some(false));
    element.is_some_and(|element| {
        element.invoke_accessible_default_action();
        pump(250);
        true
    })
}

/// Activates the first enabled element labelled `label`, whatever its role (the color tiles).
pub(super) fn press_any(app: &HarnessApp, label: &str) -> bool {
    let element = app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_enabled() != Some(false));
    element.is_some_and(|element| {
        element.invoke_accessible_default_action();
        pump(300);
        true
    })
}

/// The text of the hex field, `None` when it is not shown.
fn hex_text(app: &HarnessApp) -> Option<String> {
    app.main_view()
        .by_label(HEX_FIELD)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .and_then(|field| field.accessible_value())
        .map(|text| text.to_string())
}

/// Types `text` into the hex field: a real click gives the std `LineEdit` the keyboard focus
/// (its accessible default action does nothing), then the accessibility set-value action types
/// the text so Enter reaches the field.
fn type_hex(app: &HarnessApp, text: &str) -> bool {
    let field = app
        .main_view()
        .by_label(HEX_FIELD)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    field.is_some_and(|field| {
        click_field(app, &field);
        field.set_accessible_value(text);
        pump(200);
        true
    })
}

/// Clicks the middle of `field` in the main window, as a user would.
fn click_field(app: &HarnessApp, field: &ElementHandle) {
    let at = field.absolute_position();
    let size = field.size();
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let window = app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    pump(100);
}

/// Scrolls the side panel's dock down until the control labelled `label` lies inside the
/// visible clip and is enumerated; `true` when it shows.
pub(super) fn reveal_in_sidebar(app: &HarnessApp, label: &str) -> bool {
    for _ in 0..40 {
        if app.main_view().has(label) {
            return true;
        }
        let Some(panel) = app
            .main_view()
            .root
            .query_descendants()
            .match_inherits("ParametersPanel")
            .find_first()
        else {
            return false;
        };
        let Some(area) = panel
            .query_descendants()
            .match_inherits("ScrollView")
            .find_all()
            .into_iter()
            .max_by(|a, b| {
                let (sa, sb) = (a.size(), b.size());
                (sa.width * sa.height).total_cmp(&(sb.width * sb.height))
            })
        else {
            return false;
        };
        area.scroll(0.0, -400.0);
        pump(200);
    }
    app.main_view().has(label)
}

/// A template design with the Stone tab showing in a tall window; `None` when the setup failed
/// (the failure is already reported).
pub(super) fn stone_tab(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    raise_inspector(ctx.app);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(200);
    let editor = ui.global::<EditorModel>();
    let settled = wait_until(Duration::from_secs(60), || {
        let state = editor.get_solve_state();
        !editor.get_solve_running() && matches!(state, SolverState::Solved | SolverState::Failed)
    });
    if !ctx.expect(
        settled,
        "template-solve-settled",
        "the template design did not finish solving before the Stone tab was used",
    ) {
        return None;
    }
    pump(200);
    Some(ui)
}

/// Forces the physics-material conflict flags and lets the window draw them.
fn force_conflict(editor: &EditorModel<'_>) {
    editor.set_design_material_is_physics(true);
    editor.set_physics_override_conflict(true);
    pump(60);
    editor.set_design_material_is_physics(true);
    editor.set_physics_override_conflict(true);
    pump(40);
}

/// The label of the Body Color tile at `index`.
pub(super) fn tile_label(ui: &MainWindow, index: usize) -> Option<String> {
    ui.global::<EditorModel>()
        .get_body_color_options()
        .row_data(index)
        .map(|label| label.to_string())
}

/// An invalid or partial hex keeps the typed draft, disables Use and ignores Enter; a valid
/// one enables Use and Enter applies it (the picker closes once).
///
/// Fails when the field rewrites the text to the previous color, or Apply and Enter submit a
/// color while the invalid text stays visible.
fn hex_draft_gates_apply(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let options = ui.global::<EditorModel>().get_body_color_options();
    let Some(custom) = options.row_data(options.row_count().saturating_sub(1)) else {
        ctx.expect(false, "custom-tile", "the Body Color list is empty");
        return;
    };
    let opened = reveal_in_sidebar(ctx.app, custom.as_str()) && press_any(ctx.app, custom.as_str());
    let editor = ui.global::<BodyColorEditorModel>();
    if !ctx.wait_for("the custom color is matched", Duration::from_secs(120), || {
        editor.get_has_solution() && !editor.get_busy()
    }) {
        return;
    }
    let picker = opened
        && reveal_in_sidebar(ctx.app, "Use Picker...")
        && press_role(ctx.app, "Use Picker...", AccessibleRole::Button);
    let _ = reveal_in_sidebar(ctx.app, HEX_FIELD);
    if !ctx.expect(
        picker && hex_text(ctx.app).is_some(),
        "hex-field-shown",
        "the Custom tile and Use Picker... did not show the hex field",
    ) {
        return;
    }
    for draft in ["#zz12", "#c0392"] {
        ctx.expect(
            type_hex(ctx.app, draft),
            "hex-typed",
            format!("the hex field refused {draft:?}"),
        );
        ctx.expect(
            hex_text(ctx.app).as_deref() == Some(draft),
            "hex-draft-kept",
            format!("typing {draft:?} left {:?} in the field", hex_text(ctx.app)),
        );
        ctx.expect(
            enabled_of(ctx.app, USE_BUTTON, AccessibleRole::Button) == Some(false),
            "hex-use-disabled",
            format!("the Use button is enabled for the draft {draft:?}"),
        );
        stroke(ui.window(), Key::Return);
        ctx.expect(
            ctx.app.main_view().has("Hide Picker"),
            "hex-enter-ignored",
            format!("Enter applied the draft {draft:?}"),
        );
    }
    ctx.expect(
        type_hex(ctx.app, "#c0392b"),
        "hex-typed-valid",
        "the hex field refused a valid color",
    );
    ctx.expect(
        enabled_of(ctx.app, USE_BUTTON, AccessibleRole::Button) == Some(true),
        "hex-use-enabled",
        "the Use button stays disabled for #c0392b",
    );
    stroke(ui.window(), Key::Return);
    ctx.expect(
        ctx.app.main_view().has("Use Picker..."),
        "hex-enter-applies",
        "Enter on a valid hex did not apply and close the picker",
    );
    ctx.check_health("hex draft gates apply");
}

/// On a physics material that carries a color override the Material Default tile is
/// pressable while every other tile stays locked, one press clears the override, and one undo
/// brings it back.
///
/// Fails when the tile is disabled together with the others, so the note's advice
/// ("Choose Material Default") cannot be followed.
fn material_default_clears_an_override(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let (Some(default), Some(generic)) = (tile_label(&ui, 0), tile_label(&ui, 1)) else {
        ctx.expect(
            false,
            "color-tiles",
            "the Body Color list has fewer than two tiles",
        );
        return;
    };
    // The override: a color tile picked on the ordinary material.
    ctx.expect(
        reveal_in_sidebar(ctx.app, &generic) && press_any(ctx.app, &generic),
        "override-picked",
        format!("the tile {generic:?} was not pressable"),
    );
    if !ctx.wait_for(
        "the tile's color reaches the design",
        Duration::from_secs(30),
        || editor.get_body_color_index() == 1 && !editor.get_solve_running(),
    ) {
        return;
    }
    // The conflict: the material now brings a physical color of its own. The app pushes these
    // flags from the design on every refresh and its verdict wins, so the scenario forces them
    // again right before each look and each press (no custom physics material exists in a fresh
    // profile; the journey through the Material Editor is an open owner point).
    force_conflict(&editor);
    ctx.expect(
        tile_enabled(ctx.app, &generic) == Some(false),
        "other-tiles-locked",
        format!("the tile {generic:?} is not locked on a physics material"),
    );
    ctx.expect(
        tile_enabled(ctx.app, &default) == Some(true),
        "default-tile-available",
        format!("the tile {default:?} cannot clear the override"),
    );
    force_conflict(&editor);
    ctx.expect(
        reveal_in_sidebar(ctx.app, &default) && press_any(ctx.app, &default),
        "default-pressed",
        "the Material Default tile was not pressable",
    );
    if !ctx.wait_for(
        "Material Default clears the override",
        Duration::from_secs(30),
        || editor.get_body_color_index() == 0 && !editor.get_solve_running(),
    ) {
        return;
    }
    editor.invoke_undo();
    if !ctx.wait_for(
        "the Undo brings the override back",
        Duration::from_secs(30),
        || editor.get_body_color_index() == 1 && !editor.get_solve_running(),
    ) {
        return;
    }
    ctx.check_health("material default clears an override");
}

/// The host whose two directions the failed-match journey edits.
const HOST: &str = "Sapphire";
/// What the badge reads after a match that came to nothing.
const UNMATCHED: &str = "This color could not be matched. Change it to try again.";
/// What "Save as Variant" says while there is nothing finished to save.
const NOTHING_TO_SAVE: &str = "Wait for the color to finish matching, then save it.";

/// The design and the colors the library holds for [`HOST`]: what a stale color must not reach.
#[derive(Debug, PartialEq)]
struct Stored {
    design: Option<String>,
    variants: Option<Vec<MaterialColorVariantRow>>,
}

fn stored() -> Stored {
    Stored {
        design: harness_support::editor_design_dump(),
        variants: Database::new(harness_support::database_path().to_str())
            .and_then(|library| library.load_color_variants_of_material(HOST))
            .ok(),
    }
}

/// Waits until the color editor has nothing left to match; whether it has a finished color.
fn matched(editor: &BodyColorEditorModel<'_>) -> bool {
    pump(300);
    wait_until(Duration::from_secs(60), || !editor.get_busy()) && editor.get_has_solution()
}

/// Whether the name row's "Save" button of the side panel is enabled; `None` when it is not
/// shown.
fn save_row_enabled(app: &HarnessApp) -> Option<bool> {
    let panel = app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("ParametersPanel")
        .find_first()?;
    panel
        .query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .find_all()
        .into_iter()
        .find(|button| {
            button
                .accessible_label()
                .is_some_and(|label| label == "Save")
        })
        .map(|button| button.accessible_enabled() != Some(false))
}

/// Whether "Apply Color" and the name row's "Save" are enabled, scrolling each into view.
fn actions_enabled(app: &HarnessApp) -> (Option<bool>, Option<bool>) {
    let _ = reveal_in_sidebar(app, "Apply Color");
    let apply = enabled_of(app, "Apply Color", AccessibleRole::Button);
    (apply, save_row_enabled(app))
}

/// The newest match, started by `route`, came to nothing: both actions are off, and pressing
/// them anyway reaches neither the design nor the library.
fn expect_nothing_to_use(ctx: &mut Ctx<'_>, ui: &MainWindow, route: &str, before: &Stored) {
    let editor = ui.global::<BodyColorEditorModel>();
    let solved = matched(&editor);
    ctx.expect(
        !solved && !editor.get_busy() && editor.get_badge_text().as_str() == UNMATCHED,
        "failed-match-offers-nothing",
        format!(
            "{route}: has a solution = {solved}, badge {:?}",
            editor.get_badge_text()
        ),
    );
    let enabled = actions_enabled(ctx.app);
    ctx.expect(
        enabled == (Some(false), Some(false)),
        "failed-match-disables-actions",
        format!("{route}: Apply Color and Save enabled read {enabled:?}"),
    );
    let mark = harness_support::message_mark();
    editor.invoke_apply_requested(ColorEditorHost::StoneTab);
    let saved = save_variant(ui, "Harness Stale");
    pump(500);
    ctx.expect(
        !saved,
        "failed-match-refuses-save",
        format!("{route}: Save answered {saved}"),
    );
    ctx.expect_message(mark, "error", NOTHING_TO_SAVE);
    ctx.expect(
        stored() == *before,
        "failed-match-changes-nothing",
        format!("{route}: the design or a library color changed"),
    );
}

/// The Stone tab's color editor open on a sapphire design with its first match done and the
/// variant name row showing.
fn open_color_editor(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = stone_tab(ctx)?;
    let editor = ui.global::<EditorModel>();
    let answer = editor.invoke_apply_named_material(HOST.into(), 0.0);
    if !ctx.wait_for(
        "the design is solved before the color editor opens",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    ) {
        return None;
    }
    pump(300);
    ctx.expect(
        answer == 0,
        "color-editor-material",
        format!("material answer {answer}"),
    )
    .then_some(())?;
    open_editor_with_name_row(ctx, &ui).then_some(ui)
}

/// Opens the Custom tile of the Stone tab on the design as it is, waits for the match and shows
/// the variant name row; whether all of that happened.
fn open_editor_with_name_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if !open_stone_color_editor(ctx, ui) {
        return false;
    }
    let colour = ui.global::<BodyColorEditorModel>();
    let named = reveal_in_sidebar(ctx.app, "Save as Variant...")
        && press_role(ctx.app, "Save as Variant...", AccessibleRole::Button);
    ctx.expect(
        named && colour.get_axis_labels().row_count() == 2,
        "color-editor-ready", "the name row or the two directions are missing",
    )
}

/// Opens the real Stone-tab Custom tile and waits for this editor's match.
fn open_stone_color_editor(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let options = ui.global::<EditorModel>().get_body_color_options();
    let Some(custom) = options.row_data(options.row_count().saturating_sub(1)) else {
        return ctx.expect(false, "color-editor-ready", "the Body Color list is empty");
    };
    let colour = ui.global::<BodyColorEditorModel>();
    ctx.expect(
        reveal_in_sidebar(ctx.app, custom.as_str()) && press_any(ctx.app, custom.as_str())
            && colour.get_open_host() == ColorEditorHost::StoneTab && matched(&colour),
        "color-editor-ready", "the Custom tile did not open a matched Stone-tab color editor",
    )
}

/// Types `tone` on the sliders, keeping saturation and hue, through the sliders' callback.
fn move_tone(editor: &BodyColorEditorModel<'_>, tone: f32) {
    editor.set_tone(tone);
    editor.invoke_lch_edited(tone, editor.get_chroma(), editor.get_hue());
}

/// What Apply says once the picture shows the open design.
const PICTURE_SHOWS_DESIGN: &str = "The picture shows the open design now, so the color was \
                                    not applied. Open the color editor again.";

/// A color matched for a preview, applied after the picture is linked to the design again, is
/// refused: the design and its history stay as they were.
fn a_late_preview_color_leaves_the_design_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let own = viewport.get_design_material_name().to_string();
    let other = if own == HOST { "Spinel" } else { HOST };
    viewport.invoke_preview_material_chosen(other.into());
    pump(400);
    if !ctx.expect(
        viewport.get_previewing(),
        "preview-started",
        "Preview as started no preview",
    ) {
        return;
    }
    let colour = ui.global::<BodyColorEditorModel>();
    colour.invoke_open_requested(ColorEditorHost::Picture);
    if !ctx.expect(
        matched(&colour),
        "view-color-matched",
        "the color of the preview was not matched",
    ) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let history = || {
        (
            harness_support::editor_design_dump(),
            editor.get_can_undo(),
            ui.global::<UndoRedoLabels>().get_undo_label().to_string(),
        )
    };
    let before = history();
    viewport.set_viewport_material_linked(true);
    viewport.invoke_render_color_context_changed();
    let mark = harness_support::message_mark();
    colour.invoke_apply_requested(ColorEditorHost::Picture);
    pump(500);
    ctx.expect(
        history() == before,
        "design-untouched",
        "the late preview color changed the design or its history",
    );
    let problems: Vec<_> = harness_support::messages_since(mark).into_iter()
        .filter(|message| matches!(message.kind.as_str(), "warning" | "error"))
        .collect();
    if ctx.expect(
        matches!(problems.as_slice(), [message] if message.window == "MainWindow"
            && message.kind == "error" && message.text == PICTURE_SHOWS_DESIGN),
        "refusal-shown", format!("expected one exact Apply refusal, got {problems:?}"),
    ) {
        ctx.expect_message(mark, "error", PICTURE_SHOWS_DESIGN);
    }
    ctx.check_health("late preview color");
}

/// Fails when an edit keeps the solve of the color before it: a
/// failed match then leaves "Apply Color" and "Save as Variant" able to store the old color.
fn failed_match_leaves_nothing_to_use(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_color_editor(ctx) else {
        return;
    };
    let editor = ui.global::<BodyColorEditorModel>();
    let before = stored();
    ctx.expect(
        before.design.is_some() && before.variants.is_some(),
        "stored-state-read",
        "the design or the library colors could not be read",
    );

    let sliders_fault = harness_support::fail_next_color_solve();
    move_tone(&editor, 25.0);
    expect_nothing_to_use(ctx, &ui, "the sliders", &before);
    ctx.expect(
        sliders_fault.reached(),
        "color-fault-reached",
        "the sliders started no color match",
    );
    drop(sliders_fault);

    let picker_fault = harness_support::fail_next_color_solve();
    editor.invoke_picker_picked(slint::Color::from_rgb_u8(190, 40, 60));
    expect_nothing_to_use(ctx, &ui, "the picker", &before);
    ctx.expect(
        picker_fault.reached(),
        "color-fault-reached",
        "the picker started no color match",
    );
    drop(picker_fault);

    // The control: a match that succeeds enables both actions, and each one works.
    move_tone(&editor, 55.0);
    let solved = matched(&editor);
    let enabled = actions_enabled(ctx.app);
    ctx.expect(
        solved && enabled == (Some(true), Some(true)),
        "matched-color-enables-actions",
        format!("solved = {solved}, Apply Color and Save enabled read {enabled:?}"),
    );
    let saved = save_variant(&ui, "Harness Matched");
    let kept = ctx.wait_for("the saved variant is applied and the editor closes", Duration::from_secs(15), || {
        let used = harness_support::editor_design().and_then(|design| design.material.color_variant_override);
        editor.get_open_host() == ColorEditorHost::None && stored().variants.is_some_and(|rows| {
            rows.iter().any(|row| row.label == "Harness Matched"
                && used.as_ref().is_some_and(|choice| choice.key == row.key))
        })
    });
    if !ctx.expect(saved && kept, "matched-color-saves", "Save did not store and apply the variant")
        || !open_stone_color_editor(ctx, &ui)
    {
        return;
    }
    let after_save = stored();
    move_tone(&editor, 35.0);
    if !ctx.expect(
        matched(&editor) && reveal_in_sidebar(ctx.app, "Apply Color")
            && press_role(ctx.app, "Apply Color", AccessibleRole::Button),
        "matched-color-applies", "the reopened Stone-tab editor could not apply the new match",
    ) {
        return;
    }
    let after_apply = stored();
    let applied = harness_support::editor_design().and_then(|design| design.material.color_variant_override);
    ctx.expect(
        editor.get_open_host() == ColorEditorHost::None && after_apply.design != after_save.design
            && after_apply.variants == after_save.variants
            && applied.is_some_and(|choice| choice.key == CUSTOM_VARIANT_KEY),
        "matched-color-stored", "Apply must replace the saved selection with Custom Color without editing the library",
    );
    ui.global::<EditorModel>().invoke_undo();
    ctx.wait_for("one Undo returns exactly to the saved variant", Duration::from_secs(15), || stored() == after_save);
    ctx.check_health("failed color match");
}
