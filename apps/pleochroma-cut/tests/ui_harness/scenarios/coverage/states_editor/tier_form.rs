//! The tier form states of the editor: the draft banners, the Meets rows, the Meet Point row, the
//! relation row and the concave form.

use super::{
    super::{
        super::dialogs,
        common,
        overlay_states::{
            deny, field, seen, shows, state, text_mark, to_mark, type_text, wait_solved,
        },
    },
    Base, NONE, Scope, State, inspector, meet_point_row,
};
use crate::support::{
    HarnessApp,
    app::pump,
    reach,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{ConcaveFormData, EditorModel, harness_routes::control::Control};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// A concave tier as the inspector's form hands it to `EditorModel.save_concave_tier`.
fn concave_data(name: &str, angle: &str) -> ConcaveFormData {
    ConcaveFormData {
        name: name.into(),
        angle_deg: angle.into(),
        indices: "0, 24, 48, 72".into(),
        tool: "CYL".into(),
        diameter_ratio: "0.25".into(),
        ..Default::default()
    }
}

/// The draft banner (the selection moved on over a value the design refuses, or over a new
/// concave tier's draft), the tier-changed-under-the-draft banner,
/// Remove Relation (a tier that follows another), and the same two banners of the concave form.
pub(super) fn tier_form_states() -> Vec<State> {
    let mut all = draft_states();
    all.extend(meets_states());
    all.extend(meet_point_states());
    all.extend(unverified_meet_point_states());
    all.extend(concave_states());
    all
}

/// The draft kept while the selection moved, and the tier changed under the draft.
fn draft_states() -> Vec<State> {
    let scope = Scope::Component("EditorInspector");
    vec![
        State {
            // The refused value stays typed, so a press that settles the form tells it again.
            expects: &["Angle 95.00\u{b0} exceeds 90\u{b0}"],
            ..state(
            "Tier form, draft kept while the selection moved",
            Base::Design,
            scope,
            NONE,
            |a| {
                let keep = Control::named("Keep Draft").inside_component("TierFormTab");
                to_mark(a, keep, |a| {
                    inspector(a, 0)?;
                    // A value the design refuses (an angle beyond 90 degrees): a value it takes
                    // is applied when the selection moves on, and no notice appears.
                    type_text(a, "Angle in Degrees", "95")?;
                    a.ui().global::<EditorModel>().set_selected_tier_index(1);
                    pump(300);
                    Ok(())
                })?;
                common::require(
                    !shows(a, Control::named("Reload From Design")),
                    "the tier reads as changed under the draft",
                )
            },
            )
        },
        State {
            expects: &[CONFLICT],
            ..state(
            "Tier form, tier changed under the draft",
            Base::Design,
            scope,
            DENY_HELD_FINISH,
            |a| {
                let reload = Control::named("Reload From Design").inside_component("TierFormTab");
                to_mark(a, reload, |a| {
                    inspector(a, 0)?;
                    type_text(a, "Angle in Degrees", "33.3")?;
                    common::require(
                        dialogs::nudge_first_tier(a.ui()),
                        "tier 0 could not be edited",
                    )?;
                    pump(400);
                    Ok(())
                })
            },
            )
        },
    ]
}

/// What an action on the design answers while the Tier form holds a change that no longer fits.
const CONFLICT: &str = "The Tier form holds a change that no longer fits the design.";

/// A pick in this box applies the waiting form first, which the conflict refuses, so the box
/// goes back to the stored finish.
const DENY_HELD_FINISH: &[DenyRule] = &[deny(
    DenyMatch::Exact,
    "finish of the chosen facet",
    "refused while the Tier form holds a change that no longer fits the design",
)];

/// The Meets rows (Center Point, Girdle in percent and in millimeters) and the tier that follows
/// a relation.
fn meets_states() -> Vec<State> {
    let scope = Scope::Component("EditorInspector");
    vec![
        state(
            // Meets on Center Point: no value row, and the choice carries its own hint.
            "Tier form, Meets on Center Point",
            Base::Design,
            scope,
            NONE,
            |a| {
                tier_on_meets(a, 6, "", false)?;
                seen(a, text_mark("Meets").inside_component("TierFormTab"))?;
                common::require(
                    !shows(a, field("Value in Percent of Girdle Width"))
                        && !shows(a, field("Value in Millimeters")),
                    "Center Point shows a value field",
                )
            },
        ),
        state(
            // Girdle with the unit switch on "%": the field holds the number only.
            "Tier form, Meets Girdle in percent",
            Base::Design,
            scope,
            NONE,
            |a| {
                let value = field("Value in Percent of Girdle Width");
                to_mark(a, value, |a| tier_on_meets(a, 4, "2", true))
            },
        ),
        state(
            // Girdle with the unit switch on "mm".
            "Tier form, Meets Girdle in millimeters",
            Base::Design,
            scope,
            NONE,
            |a| {
                let value = field("Value in Millimeters");
                to_mark(a, value, |a| tier_on_meets(a, 4, "0.14", false))
            },
        ),
        state(
            "Tier form, tier that follows a relation",
            Base::Design,
            scope,
            NONE,
            |a| {
                to_mark(a, Control::named("Remove Relation"), tier_following_relation)
            },
        ),
    ]
}

/// The Meet Point row after a solve.
fn meet_point_states() -> Vec<State> {
    let scope = Scope::Component("EditorInspector");
    vec![
        state(
            "Tier form, Meet Point row, no corner picked",
            Base::Design,
            scope,
            NONE,
            |a| {
                meet_point_row(
                    a,
                    0,
                    "",
                    "No corner picked: Lower Girdle meets the shallowest point where its named facets meet.",
                )
            },
        ),
        state(
            "Tier form, Meet Point row, corner picked",
            Base::Design,
            scope,
            NONE,
            |a| {
                meet_point_row(
                    a,
                    1,
                    "Pavilion Main \u{b7} Girdle \u{b7} Pavilion Main",
                    "Lower Girdle is cut until it reaches the corner where Pavilion Main, Girdle and Pavilion Main meet. The pick follows that corner when angles change.",
                )
            },
        ),
        state(
            "Tier form, Meet Point row, picked corner dormant",
            Base::Design,
            scope,
            NONE,
            |a| {
                meet_point_row(
                    a,
                    2,
                    "Pavilion Main \u{b7} Girdle \u{b7} Pavilion Main",
                    "The pick is kept but the Meets setting no longer names its facets.",
                )
            },
        ),
        state(
            "Tier form, Meet Point row, corner cut away",
            Base::Design,
            scope,
            NONE,
            |a| {
                meet_point_row(
                    a,
                    3,
                    "corner cut away",
                    "The picked corner is cut away before Lower Girdle is cut. Lower Girdle still passes through that point, but there is no corner to stop at.",
                )
            },
        ),
        state(
            "Tier form, Meet Point row, corner lost",
            Base::Design,
            scope,
            NONE,
            |a| {
                meet_point_row(
                    a,
                    4,
                    "corner lost",
                    "The picked corner no longer exists: its facets no longer meet in one point. Lower Girdle meets the shallowest point of Pavilion Main and Girdle until you pick again.",
                )
            },
        ),
    ]
}

/// The Meet Point row while solving or without a usable result.
fn unverified_meet_point_states() -> Vec<State> {
    let scope = Scope::Component("EditorInspector");
    vec![
        state(
            // A picked tier whose solve has not landed (`MeetPickRowState::Solving`, code 5): the
            // chip reads "Solving..." in the plain tone and the button stays "Pick...".
            "Tier form, Meet Point row, solving",
            Base::Design,
            scope,
            NONE,
            |a| {
                meet_point_row(
                    a,
                    5,
                    "Solving...",
                    "The design is being solved. This row shows how the picked corner stands when the solve is done.",
                )
            },
        ),
        state(
            "Tier form, Meet Point row, corner not checked",
            Base::Design,
            scope,
            NONE,
            |a| {
                meet_point_row(
                    a,
                    6,
                    "Corner not checked",
                    "The picked corner needs a solved, closed stone. Check the design and solve again.",
                )
            },
        ),
    ]
}

/// The concave form: the draft kept while the selection moved, the tier changed under the draft
/// and the cone tool.
fn concave_states() -> Vec<State> {
    let scope = Scope::Component("EditorInspector");
    vec![
        state(
            "Concave form, draft kept while the selection moved",
            Base::Design,
            scope,
            NONE,
            |a| {
                let keep = Control::named("Keep Draft").inside_component("ConcaveFormTab");
                to_mark(a, keep, |a| {
                    inspector(a, 0)?;
                    a.ui().global::<EditorModel>().invoke_add_concave_tier();
                    pump(300);
                    type_text(a, "Facet Name", "Harness draft")?;
                    a.ui().global::<EditorModel>().set_selected_tier_index(0);
                    pump(300);
                    Ok(())
                })
            },
        ),
        State {
            expects: &[CONFLICT],
            ..state(
                "Concave form, tier changed under the draft",
                Base::Design,
                scope,
                NONE,
                |a| {
                    let reload =
                        Control::named("Reload From Design").inside_component("ConcaveFormTab");
                    to_mark(a, reload, concave_changed_under_draft)
                },
            )
        },
        state(
            "Concave form, cone tool",
            Base::Design,
            scope,
            NONE,
            |a| {
                let angle = field("Tool Angle, Included Angle in Degrees");
                to_mark(a, angle, concave_cone_selected)
            },
        ),
        State {
            expects: &[NAME_CLASH],
            ..state(
                "Concave form, a name another tier holds",
                Base::Design,
                scope,
                NONE,
                |a| {
                    let refusal = text_mark(NAME_CLASH).inside_component("ConcaveFormTab");
                    to_mark(a, refusal, concave_name_taken)
                },
            )
        },
    ]
}

/// The refusal of a concave tier named like another one, as the form shows it.
const NAME_CLASH: &str = "Name: Another tier is already named 'Groove' -- facet names must be \
    unique so the cutting sheet and cutting mode can tell the tiers apart.";

/// A second concave tier saved under the name of a first one, in other letter case: it is
/// refused on the name field and no tier is added.
fn concave_name_taken(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 0)?;
    let editor = a.ui().global::<EditorModel>();
    let before = editor.get_tiers().row_count();
    editor.invoke_save_concave_tier(-1, concave_data("Groove", "-40"));
    reach(
        "the concave tier is in the table",
        Duration::from_secs(8),
        || editor.get_tiers().row_count() > before,
    )?;
    pump(300);
    let position = i32::try_from(editor.get_tiers().row_count()).unwrap_or(1) - 1;
    editor.set_selected_tier_index(position);
    editor.set_inspector_height(2400.0);
    pump(300);
    editor.invoke_save_concave_tier(-1, concave_data("groove", "-42"));
    pump(300);
    common::require(
        editor.get_tier_form_error_field() == "name"
            && editor.get_tier_form_error() == NAME_CLASH
            && editor.get_tiers().row_count() == before + 1,
        "the second tier named Groove was not refused on the name field",
    )
}

/// The Tier form on the second tier with its Meets set to `kind` (a form kind, 0 to 6), `text`
/// and, for a girdle or table value, the unit `share` (percent of the stone's width). The model is
/// `in`, Rust-owned: the row is patched, then the selection moves from tier 1 to tier 2 so the
/// form loads it clean (the form is not dirty, so nothing is applied or asked).
fn tier_on_meets(a: &HarnessApp, kind: i32, text: &str, share: bool) -> Result<(), String> {
    inspector(a, 0)?;
    wait_solved(a)?;
    let editor = a.ui().global::<EditorModel>();
    let rows = editor.get_tiers();
    let mut row = rows.row_data(1).ok_or("the design has fewer than two tiers")?;
    crate::support::effects::synthetic(&format!("tier row with Meets kind {kind}"));
    row.constraint_kind = kind;
    row.constraint_text = text.into();
    row.constraint_share = share;
    editor.set_selected_tier_index(0);
    pump(200);
    rows.set_row_data(1, row);
    editor.set_selected_tier_index(1);
    pump(300);
    Ok(())
}

/// A saved concave tier cut with a cone, selected: the form's "Tool Angle"
/// is enabled only for a cone or a disc, and the form's tool is private to the inspector, so it
/// is reached by loading such a tier.
fn concave_cone_selected(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 0)?;
    let editor = a.ui().global::<EditorModel>();
    let before = editor.get_tiers().row_count();
    let cone = ConcaveFormData {
        tool: "CON".into(),
        tool_angle_deg: "60".into(),
        ..concave_data("Harness cone", "-40")
    };
    editor.invoke_save_concave_tier(-1, cone);
    reach(
        "the concave tier is in the table",
        Duration::from_secs(8),
        || editor.get_tiers().row_count() > before,
    )?;
    pump(300);
    let position = i32::try_from(editor.get_tiers().row_count()).unwrap_or(1) - 1;
    editor.set_selected_tier_index(position);
    editor.set_inspector_height(2400.0);
    pump(300);
    Ok(())
}

/// A linked step series made from tier 0 ("Steps / Mirror" with "Keep Linked": every tier after
/// the first follows the first), then a following tier selected, so the Tier form shows its
/// relation and "Remove Relation". The typed route is part of the scenario
/// `step_ladder_relations`.
fn tier_following_relation(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 0)?;
    wait_solved(a)?;
    let editor = a.ui().global::<EditorModel>();
    let first = editor
        .get_tiers()
        .row_data(0)
        .ok_or("the design has no tier")?;
    let digits: String = first
        .angle_full
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let angle = digits.parse::<f64>().map_err(|error| {
        format!("cannot read the angle {:?}: {error}", first.angle_full)
    })?;
    let indices = first
        .indices_full
        .replace(',', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(",");
    a.ui()
        .global::<pleochroma_cut::RelationModel>()
        .invoke_generate_step_series_linked(
            "L".into(),
            format!("{:.2}", angle + 3.0).into(),
            "1.5".into(),
            "3".into(),
            indices.as_str().into(),
            "".into(),
        );
    let following = || {
        editor
            .get_tiers()
            .iter()
            .position(|row| !row.relation_text.is_empty())
    };
    reach(
        "a tier of the ladder follows the first",
        Duration::from_secs(8),
        || following().is_some(),
    )?;
    let row = following()
        .and_then(|row| i32::try_from(row).ok())
        .ok_or("no tier follows a relation")?;
    editor.set_selected_tier_index(row);
    pump(300);
    Ok(())
}

/// A saved concave tier selected, a name typed over it, then the tier re-saved with another angle
/// (what a drag would do): the form keeps the draft and says the design changed.
fn concave_changed_under_draft(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 0)?;
    let editor = a.ui().global::<EditorModel>();
    let before = editor.get_tiers().row_count();
    editor.invoke_save_concave_tier(-1, concave_data("Harness", "-40"));
    reach(
        "the concave tier is in the table",
        Duration::from_secs(8),
        || editor.get_tiers().row_count() > before,
    )?;
    pump(300);
    let position = i32::try_from(editor.get_tiers().row_count()).unwrap_or(1) - 1;
    editor.set_selected_tier_index(position);
    pump(300);
    type_text(a, "Facet Name", "Harness draft")?;
    editor.invoke_save_concave_tier(position, concave_data("Harness", "-41"));
    pump(500);
    Ok(())
}
