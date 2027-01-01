//! Scenarios: what the inspector does with a typed value when its form goes.

use super::{
    Scenario, existing_install,
    design_helpers::{ANGLE_FIELD, advanced_mode, open_tier_form, text_field, type_into},
};
use crate::support::{Ctx, app::pump, driving, query::is_clickable_role};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{
    EditorModel, MainWindow, PreferencesModel, SurfaceModel, TierDraft,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::{Design, TierTarget};
use slint::{ComponentHandle, platform::Key};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_typed_angle_reaches_the_real_design",
            seed: existing_install,
            run: a_typed_angle_reaches_the_real_design,
        },
        Scenario {
            name: "a_left_tier_field_is_one_undo_step",
            seed: existing_install,
            run: a_left_tier_field_is_one_undo_step,
        },
        Scenario {
            name: "the_girdle_preset_in_the_wired_app",
            seed: existing_install,
            run: the_girdle_preset_in_the_wired_app,
        },
        Scenario {
            name: "the_girdle_preset_with_a_folded_inspector",
            seed: existing_install,
            run: the_girdle_preset_with_a_folded_inspector,
        },
        Scenario {
            name: "a_ground_tier_is_polished_in_the_wired_app",
            seed: existing_install,
            run: a_ground_tier_is_polished_in_the_wired_app,
        },
    ]
}

/// The first element labelled `label` that takes a click.
fn activate(ctx: &Ctx<'_>, label: &str) -> bool {
    let found = ctx
        .app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role().is_some_and(is_clickable_role));
    found.is_some_and(|element| {
        element.invoke_accessible_default_action();
        pump(300);
        true
    })
}

fn the_girdle_preset_in_the_wired_app(ctx: &mut Ctx<'_>) {
    girdle_preset_leaves_the_design(ctx, false);
}

fn the_girdle_preset_with_a_folded_inspector(ctx: &mut Ctx<'_>) {
    girdle_preset_leaves_the_design(ctx, true);
}

/// "Girdle Facet Preset" with tier 1 selected and the Tier form out of sight.
fn girdle_preset_leaves_the_design(ctx: &mut Ctx<'_>, folded: bool) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if folded {
        editor.set_inspector_collapsed(true);
    } else {
        editor.set_inspector_tab(1);
    }
    pump(300);
    let before = harness_support::editor_design_dump();
    let pressed = activate(ctx, "More Ways to Add a Tier")
        && activate(ctx, "Girdle Facet Preset (90\u{b0}, Scale = 1)");
    ctx.expect(pressed, "preset-entry", "the menu entry was not found");
    ctx.expect(
        harness_support::editor_design_dump() == before && !editor.get_can_undo(),
        "design-unchanged",
        "the preset changed the design",
    );
    ctx.expect(
        driving::field_text(ctx.app, ANGLE_FIELD).as_deref() == Some("90"),
        "preset-filled",
        format!(
            "the Angle field reads {:?}",
            driving::field_text(ctx.app, ANGLE_FIELD)
        ),
    );
    ctx.check_health("girdle preset");
}

/// The Finish segment "Polished Tier" is lit, and how often each of the two notes stands.
fn finish_state(ctx: &Ctx<'_>) -> (Option<bool>, usize, usize) {
    let view = ctx.app.main_view();
    let checked = view
        .by_label("Polished Tier")
        .into_iter()
        .find_map(|e| e.accessible_checked());
    let ground = view
        .by_label("This tier is ground: Ground (Coarse). Choose Polished or Frosted to change it.")
        .len();
    let advanced = view
        .by_label("Some advanced settings are in use. Switch to Advanced to see them.")
        .len();
    (checked, ground, advanced)
}

fn a_ground_tier_is_polished_in_the_wired_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    ui.global::<PreferencesModel>().set_simple_mode(true);
    let surface = ui.global::<SurfaceModel>();
    surface.invoke_grade_chosen(0, 6);
    pump(400);
    let version = surface.get_design_version();
    ctx.expect(
        finish_state(ctx) == (Some(false), 1, 1),
        "ground-shown",
        format!("before the press: {:?}", finish_state(ctx)),
    );
    let pressed = activate(ctx, "Polished Tier");
    ctx.expect(
        pressed && finish_state(ctx) == (Some(true), 0, 0),
        "polished",
        format!("after the press: {:?}", finish_state(ctx)),
    );
    ctx.expect(
        surface.get_design_version() == version.wrapping_add(1),
        "overlay-told",
        "the overlay's design version did not move",
    );
    ui.global::<EditorModel>().invoke_undo();
    pump(400);
    ctx.expect(
        finish_state(ctx) == (Some(false), 1, 1),
        "one-undo",
        format!("after Undo: {:?}", finish_state(ctx)),
    );
    ctx.check_health("polish a ground tier");
}

/// The value that must land in the first tier of the template design.
#[derive(Debug)]
enum SavedTierValue {
    Angle(f64),
    Scale(f64),
    Depth(f64),
    Name(&'static str),
    Indices([f64; 2]),
}

impl SavedTierValue {
    fn is_stored(&self, design: &Design) -> bool {
        design.tiers.first().is_some_and(|tier| match self {
            Self::Angle(degrees) => tier.angle_deg.abs() == *degrees,
            Self::Scale(scale) => tier.constraint == MeetConstraint::ScaleReference(*scale),
            Self::Depth(mm) => design.tier_target(0) == Some(TierTarget::DepthMm(*mm)),
            Self::Name(name) => tier.name == *name,
            Self::Indices(positions) => tier.indices.as_slice() == positions.as_slice(),
        })
    }
}

/// The edit is still in the form, with no save or rejected save recorded.
fn only_the_draft_changed(editor: &EditorModel<'_>, before: &str) -> bool {
    harness_support::editor_design_dump().as_deref() == Some(before)
        && !editor.get_can_undo()
        && editor.get_tier_form_error().is_empty()
}

/// One Undo must restore the template, with no earlier edit left to undo.
fn undo_restores_template(
    ctx: &mut Ctx<'_>,
    editor: &EditorModel<'_>,
    what: &str,
    restored: impl FnOnce() -> bool,
) -> bool {
    let offered = editor.get_can_undo();
    editor.invoke_undo();
    pump(400);
    ctx.expect(
        offered && restored() && !editor.get_can_undo(),
        "one-undo-per-field",
        format!("{what}: one Undo did not restore the template"),
    )
}

/// Choosing a Meets segment that needs a value leaves the old tier in place.
fn meets_waits_for_value(
    ctx: &mut Ctx<'_>,
    editor: &EditorModel<'_>,
    segment: &str,
    field: Control<'_>,
    before: &str,
) -> bool {
    let chosen = activate(ctx, segment);
    if !ctx.expect(
        chosen && only_the_draft_changed(editor, before),
        "meets-waits-for-value",
        format!(
            "{segment}: reached {chosen}, form error {:?}",
            editor.get_tier_form_error()
        ),
    ) {
        return false;
    }
    if let Err(why) = driving::focus_field(ctx.app, field) {
        return ctx.expect(false, "meets-empty-value-focus", why);
    }
    driving::stroke(ctx.app.ui().window(), Key::Tab);
    ctx.expect(
        only_the_draft_changed(editor, before),
        "meets-empty-value-tab-keeps-draft",
        format!(
            "{segment}: leaving its untouched value saved or refused it: {:?}",
            editor.get_tier_form_error()
        ),
    ) && ctx.check_health("leaving an untouched Meets value")
}

/// A depth that the cutter actually types is validated when the field loses focus.
fn invalid_depth_is_refused(
    ctx: &mut Ctx<'_>,
    editor: &EditorModel<'_>,
    field: Control<'_>,
    before: &str,
) -> bool {
    if !type_into(ctx, field, "abc") || !ctx.check_health("typing invalid depth before Tab") {
        return false;
    }
    let mark = harness_support::message_mark();
    driving::stroke(ctx.app.ui().window(), Key::Tab);
    let refusal = "Depth 'abc' is not a number.";
    let messages = harness_support::messages_since(mark);
    let errors: Vec<_> = messages
        .iter()
        .filter(|message| harness_support::verdicts::toast_fails_step(&message.kind))
        .collect();
    let exact = matches!(errors.as_slice(), [message] if
        message.window == "MainWindow" && message.kind == "error" && message.text == refusal);
    let reported = exact && ctx.expect_message(mark, "error", refusal);
    if !ctx.expect(
        reported
            && editor.get_tier_form_error_field() == "constraint"
            && editor.get_tier_form_error() == refusal
            && harness_support::editor_design_dump().as_deref() == Some(before)
            && !editor.get_can_undo(),
        "invalid-depth-leaves-the-design",
        format!("constraint error {:?}, messages {errors:?}", editor.get_tier_form_error()),
    ) {
        return false;
    }
    let retry = harness_support::message_mark();
    if let Err(why) = driving::focus_field(ctx.app, field) {
        return ctx.expect(false, "invalid-depth-refocus", why);
    }
    let messages = harness_support::messages_since(retry);
    ctx.expect(
        driving::field_text(ctx.app, field).as_deref() == Some("abc")
            && harness_support::first_problem(&messages).is_none()
            && editor.get_tier_form_error() == refusal,
        "refocusing-depth-keeps-the-refusal",
        format!("refocusing sent {messages:?} or lost the invalid draft"),
    )
}

/// Exercises the draft's route to the value before the committing key is sent.
fn prepare_saved_tier_edit(
    ctx: &mut Ctx<'_>,
    editor: &EditorModel<'_>,
    before: &str,
    segment: Option<&str>,
    field: Control<'_>,
    text: &str,
    expected: &SavedTierValue,
) -> bool {
    let changes_value = harness_support::editor_design()
        .is_some_and(|design| !expected.is_stored(&design));
    if !ctx.expect(
        changes_value,
        "tier-value-differs",
        format!("tier 1 already holds {expected:?}"),
    ) {
        return false;
    }
    if let Some(segment) = segment
        && !meets_waits_for_value(ctx, editor, segment, field, before)
    {
        return false;
    }
    if matches!(expected, SavedTierValue::Depth(_))
        && !invalid_depth_is_refused(ctx, editor, field, before)
    {
        return false;
    }
    type_into(ctx, field, text)
        && ctx.check_health("typing the value before committing")
        && ctx.expect(
            only_the_draft_changed(editor, before),
            "typing-keeps-draft",
            format!("{expected:?} was saved or rejected before leaving the field"),
        )
}

/// Leaving a field of a saved tier applies its text, while a new tier needs Enter.
fn a_left_tier_field_is_one_undo_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    advanced_mode(&ui);
    let editor = ui.global::<EditorModel>();
    let Some(before) = harness_support::editor_design_dump() else {
        ctx.expect(false, "tier-template", "the editor has no template design");
        return;
    };
    for (segment, field, text, key, expected) in [
        (
            None,
            ANGLE_FIELD,
            "42.5",
            Key::Tab,
            SavedTierValue::Angle(42.5),
        ),
        (
            None,
            ANGLE_FIELD,
            "43.5",
            Key::Return,
            SavedTierValue::Angle(43.5),
        ),
        (
            Some("Exact Scale Value"),
            text_field("Exact Scale Value"),
            "0.815",
            Key::Tab,
            SavedTierValue::Scale(0.815),
        ),
        (
            Some("Cut to Depth (mm)"),
            text_field("Value in Millimeters"),
            "0.8",
            Key::Tab,
            SavedTierValue::Depth(0.8),
        ),
        (
            None,
            text_field("Facet Name"),
            "C9",
            Key::Tab,
            SavedTierValue::Name("C9"),
        ),
        (
            None,
            text_field("Index Positions"),
            "0, 24",
            Key::Tab,
            SavedTierValue::Indices([0.0, 24.0]),
        ),
    ] {
        if !prepare_saved_tier_edit(ctx, &editor, &before, segment, field, text, &expected) {
            return;
        }
        driving::stroke(ui.window(), key);
        pump(400);
        let stored = harness_support::editor_design()
            .is_some_and(|design| expected.is_stored(&design));
        let healthy = ctx.check_health("committing the saved tier");
        let stored = ctx.expect(
            stored,
            "tier-value-stored",
            format!(
                "tier 1 did not store {expected:?}, form error {:?}",
                editor.get_tier_form_error()
            ),
        );
        if !healthy || !stored || !undo_restores_template(ctx, &editor, text, || {
            harness_support::editor_design_dump().as_deref() == Some(before.as_str())
        }) {
            return;
        }
    }
    new_tier_commits_on_enter(ctx, &ui, &before);
    ctx.check_health("fields of a saved and a new tier");
}

/// A complete new tier survives Tab as a draft and is added once by Enter.
fn new_tier_commits_on_enter(ctx: &mut Ctx<'_>, ui: &MainWindow, before: &str) {
    let editor = ui.global::<EditorModel>();
    let Some(original) = harness_support::editor_design() else {
        ctx.expect(false, "tier-template", "the editor has no template design");
        return;
    };
    let opened = activate(ctx, "+ Add Tier");
    if !ctx.expect(
        opened && ui.global::<TierDraft>().get_loaded_tier_index() < 0,
        "new-tier-form",
        "Add Tier did not open a new draft",
    ) || !type_into(ctx, text_field("Facet Name"), "P9")
        || !type_into(ctx, text_field("Index Positions"), "0, 24")
        || !type_into(ctx, ANGLE_FIELD, "41")
    {
        return;
    }
    driving::stroke(ui.window(), Key::Tab);
    pump(400);
    if !ctx.expect(
        only_the_draft_changed(&editor, before)
            && driving::field_text(ctx.app, ANGLE_FIELD).as_deref() == Some("41"),
        "new-tier-tab-keeps-draft",
        "leaving the angle did not keep the complete new tier solely in the form",
    ) {
        return;
    }
    let Some(angle) = ANGLE_FIELD
        .find_all(&ctx.app.main_view())
        .into_iter()
        .next()
    else {
        ctx.expect(false, "new-tier-angle", "the draft's angle field is missing");
        return;
    };
    angle.invoke_accessible_default_action();
    pump(150);
    driving::stroke(ui.window(), Key::Return);
    pump(400);

    let selected = usize::try_from(editor.get_selected_tier_index()).ok();
    let added = harness_support::editor_design().and_then(|design| {
        let row = selected?;
        let tier = design.tiers.get(row)?;
        design.tier_id_at(row).filter(|id| {
            design.tiers.len() == original.tiers.len() + 1
                && original.index_of_tier_id(*id).is_none()
                && tier.name == "P9"
                && tier.angle_deg.abs() == 41.0
                && tier.indices.as_slice() == [0.0, 24.0]
        })
    });
    let counted = ctx.expect(
        added.is_some(),
        "new-tier-enter-adds-one",
        format!(
            "Enter did not add and select P9 at 41 degrees, form error {:?}",
            editor.get_tier_form_error()
        ),
    );
    if let Some(added_id) = added.filter(|_| counted) {
        undo_restores_template(ctx, &editor, "the added tier", || {
            // Undo restores authored content and existing IDs. The next ID stays monotonic.
            harness_support::editor_design().is_some_and(|design| {
                design == original
                    && design.tier_ids_eq(&original)
                    && design.index_of_tier_id(added_id).is_none()
            })
        });
    }
}

/// The stored angle of the first tier, without its block's sign.
fn first_angle() -> Option<f64> {
    harness_support::editor_tiers()
        .and_then(|(_, tiers)| tiers.first().map(|tier| tier.angle_deg.abs()))
}

fn a_typed_angle_reaches_the_real_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let before = first_angle();
    type_into(ctx, ANGLE_FIELD, "42.5");
    let pill = ctx
        .app
        .main_view()
        .by_label("Preform")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Tab));
    if let Some(pill) = &pill {
        pill.invoke_accessible_default_action();
    }
    pump(50);
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        pill.is_some() && first_angle() == Some(42.5) && editor.get_is_dirty(),
        "typed-angle-applied",
        format!("tier 1 is at {:?} degrees", first_angle()),
    );
    editor.invoke_undo();
    pump(400);
    ctx.expect(
        first_angle() == before,
        "one-undo",
        format!("after Undo tier 1 is at {:?}, was {before:?}", first_angle()),
    );
    ctx.check_health("typed angle and another tab");
}
