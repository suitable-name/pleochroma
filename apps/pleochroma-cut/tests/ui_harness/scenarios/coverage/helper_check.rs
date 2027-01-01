//! Checks of the shared helpers of the coverage tables against the running app.

use super::{
    super::{
        Piece,
        editor::{Card, template_design},
        existing_install,
    },
    common::{design_on, give_material, require},
    overlay_states::{Base, NONE, Scope, State},
    overlays,
    rows_color::{apply_typical, typical_answer},
    setups::editor_design_shown,
    states_color,
};
use crate::support::{Ctx, material_editor};
use pleochroma_cut::{ViewportModel, Zoning, harness_support};
use slint::ComponentHandle;
use std::time::Duration;

/// A piece name and its check.
type Check = (&'static str, fn(&mut Ctx<'_>) -> Result<(), String>);

/// The pieces of this file: `coverage_helpers:<name>` per helper.
pub(super) fn pieces() -> Vec<Piece> {
    let checks: [Check; 4] = [
        ("coverage_helpers:state", unreached_state),
        ("coverage_helpers:material", material),
        ("coverage_helpers:setup", setup_without_a_design),
        ("coverage_helpers:zoning", refused_zoning),
    ];
    checks
        .into_iter()
        .map(|(name, run)| {
            Piece::new(name, existing_install, move |ctx| {
                if let Err(message) = run(ctx) {
                    ctx.expect(false, name, message);
                }
                ctx.check_health(name);
            })
        })
        .collect()
}

/// The one material helper gives the design the material that was asked for, or says what is
/// missing and changes nothing.
fn material(ctx: &mut Ctx<'_>) -> Result<(), String> {
    if !template_design(ctx, Card::First) {
        return Ok(());
    }
    let ui = ctx.app.ui().clone_strong();
    require(
        material_editor::save_new(
            &ui,
            "Harness Sapphire Copy",
            &material_editor::Values::default(),
        ),
        "the material copy was not saved",
    )?;
    let before = harness_support::editor_design_dump();
    let answer = design_on(&ui, "No Such Stone");
    if answer != Err("the app offers no material called \"No Such Stone\"".to_owned()) {
        return Err(format!("an unknown material answered {answer:?}"));
    }
    require(
        harness_support::editor_design_dump() == before,
        "an unknown material changed the design",
    )?;
    design_on(&ui, "sapphire")?;
    let taken = ui.global::<ViewportModel>().get_design_material_name();
    if taken != "Sapphire" {
        return Err(format!("\"sapphire\" gave the design {taken:?}"));
    }
    Ok(())
}

/// A state whose step fails ends its pass with one finding that names the state and the reason.
fn unreached_state(ctx: &mut Ctx<'_>) -> Result<(), String> {
    let state = State {
        name: "Helper check: unknown stone",
        base: Base::Design,
        scope: Scope::Component("ParametersPanel"),
        deny: NONE,
        expects: &[],
        open: |a| states_color::stone_tab(a, "No Such Stone"),
    };
    let ((), made) = ctx.with_scratch_report(|ctx| {
        overlays::run_states(ctx, &[state]);
    });
    let told = matches!(
        made.findings(),
        [finding] if finding.check == "launch"
            && finding
                .detail
                .contains("the state \"Helper check: unknown stone\" was not reached")
            && finding.detail.contains("\"No Such Stone\"")
    );
    if told {
        Ok(())
    } else {
        Err(format!("the unreached state made {:?}", made.findings()))
    }
}

/// The wait of the Editor group has an answer.
fn setup_without_a_design(ctx: &mut Ctx<'_>) -> Result<(), String> {
    ctx.app.relaunch(ctx.profile, &ctx.seed)?;
    let answer = editor_design_shown(ctx.app.ui(), Duration::from_millis(200));
    if answer != Err("the editor's design is on the picture: not reached within 200 ms".to_owned()) {
        return Err(format!("a setup without a design answered {answer:?}"));
    }
    Ok(())
}

/// A refused zoning is told once, with the app's words and the two revisions.
fn refused_zoning(ctx: &mut Ctx<'_>) -> Result<(), String> {
    if !template_design(ctx, Card::First) {
        return Ok(());
    }
    let ui = ctx.app.ui().clone_strong();
    design_on(&ui, "sapphire")?;
    let before = harness_support::design_revision();
    let mark = harness_support::message_mark();
    ui.global::<Zoning>().invoke_apply_typical_pattern(0);
    give_material(&ui, "Ruby")?;
    let answer = typical_answer(&ui, mark, before, 0);
    let told = answer.as_ref().err().is_some_and(|why| {
        why.contains("The stone changed while its colors were matched. Choose the zoning again.")
            && why.contains("design revision Some(")
            && !why.contains(&format!("now {before:?}"))
    });
    if !told {
        return Err(format!("a refused zoning answered {answer:?}"));
    }
    // The refusal was asked for: its card must not count as a problem of the app.
    ctx.expect_message(
        mark,
        "warning",
        "The stone changed while its colors were matched.",
    );
    design_on(&ui, "sapphire")?;
    apply_typical(&ui, 0)
}
