//! Scenarios: the comparisons follow the design, keep their view, draw at their own size, say
//! only what is true of the pair they show, and try again after a refused thread.

use super::{
    Scenario, close_compare, compare_pictures, dialogs, existing_install, variants_late, wait_open,
};
use crate::{
    scenarios::{
        design_helpers::wait_until_solved,
        editor::{Card, expect_template_replacement, template_design},
    },
    support::{
        Ctx, SecondaryWindow,
        app::{pump, wait_until},
        driving,
        effects::Credit,
        reach,
    },
};
use pleochroma_cut::{
    CompareModel, EditorModel, MainWindow, ParametersModel, PreferencesModel, RenderEffectsModel,
    RetargetModel, VariantsModel, ViewportModel, harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::design::{Design, InclusionEffects};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod optimize_reference;

const PAIR_CLOSED: &str =
    "The comparison was closed: it belonged to the design that is no longer open.";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_compare_window_shows_the_design_of_now",
            seed: existing_install,
            run: the_window_shows_the_design_of_now,
        },
        Scenario {
            name: "a_pair_of_the_closed_design_closes_with_a_message",
            seed: existing_install,
            run: a_pair_of_the_closed_design_closes,
        },
        Scenario {
            name: "the_pane_keeps_its_view_over_a_bad_target",
            seed: existing_install,
            run: the_pane_keeps_its_view,
        },
        Scenario {
            name: "optimizer_compare_against_picks_the_held_original",
            seed: existing_install,
            run: optimize_reference::optimizer_compare_against_picks_the_held_original,
        },
        Scenario {
            name: "the_comparison_page_of_a_narrow_retarget_dialog_draws_at_its_own_size",
            seed: existing_install,
            run: a_narrow_pane_draws_at_its_own_size,
        },
        Scenario {
            name: "the_note_of_the_last_pair_is_not_shown_over_the_next_one",
            seed: existing_install,
            run: the_note_goes_with_its_pair,
        },
        Scenario {
            name: "a_refused_comparison_thread_is_told_and_works_the_next_time",
            seed: existing_install,
            run: a_refused_thread_is_told,
        },
    ]
}

/// Sets the Baseline to the design on screen.
fn take_baseline(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.invoke_snapshot_design();
    ctx.wait_for("a Baseline is held", Duration::from_secs(15), || {
        editor.get_has_snapshot()
    });
}

/// Waits for both current pictures and the expected change, then keeps that exact pair.
fn settled_pair(
    ctx: &mut Ctx<'_>,
    step: &str,
    matches: impl Fn(&[Vec<u8>; 2]) -> bool,
) -> Option<[Vec<u8>; 2]> {
    let mut accepted_pair = None;
    let found = ctx.wait_for(step, Duration::from_secs(60), || {
        accepted_pair = if harness_support::comparison_unsettled().is_none() {
            compare_pictures().filter(&matches)
        } else {
            None
        };
        accepted_pair.is_some()
    });
    found.then_some(accepted_pair).flatten()
}

fn design_matches(expected: &Design) -> bool {
    harness_support::editor_design()
        .is_some_and(|actual| actual == *expected && actual.tier_ids_eq(expected))
}

/// Moves the round brilliant's crown main far enough to change its outline.
fn edit_compare_crown(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>, before: &Design) -> bool {
    let Some((index, tier)) = before
        .tiers
        .iter()
        .enumerate()
        .find(|(_, tier)| tier.name == "Crown Main")
    else {
        return ctx.expect(
            false,
            "compare-crown",
            "the round brilliant has no Crown Main",
        );
    };
    let Ok(row) = i32::try_from(index) else {
        return ctx.expect(
            false,
            "compare-crown",
            "the Crown Main is beyond the tier list",
        );
    };
    let angle = tier.angle_deg + 3.0;
    let credit = Credit::callback("EditorModel.nudge_angle");
    editor.invoke_nudge_angle(row, 3.0);
    let edited = ctx.wait_for(
        "the Crown Main angle increases by three degrees",
        Duration::from_secs(10),
        || {
            harness_support::editor_design().is_some_and(|design| {
                design.tier_ids_eq(before) && (design.tiers[index].angle_deg - angle).abs() < 1e-6
            })
        },
    );
    credit.judge(edited);
    edited && wait_until_solved(ctx)
}

fn the_window_shows_the_design_of_now(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    take_baseline(ctx);
    let ui = ctx.app.ui().clone_strong();
    ui.global::<CompareModel>().invoke_open_snapshot();
    if !ctx.expect(
        wait_open(SecondaryWindow::Compare, true, 10),
        "compare-opens",
        "the compare window did not open",
    ) {
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    let Some(before) = harness_support::editor_design() else {
        ctx.expect(
            false,
            "compare-design",
            "the design to compare is unavailable",
        );
        return;
    };
    let Some(first) = settled_pair(ctx, "compare-pictures: the initial pair matches", |pair| {
        pair[0] == pair[1]
    }) else {
        return;
    };
    model.invoke_orbit(60.0, 0.0);
    let Some(turned) = settled_pair(ctx, "compare-orbit: both pictures turn together", |pair| {
        pair[0] == pair[1] && pair[0] != first[0]
    }) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !edit_compare_crown(ctx, &editor, &before) {
        return;
    }
    if settled_pair(ctx, "compare-follows-an-edit: only After changes", |pair| {
        pair[0] == turned[0] && pair[1] != turned[1]
    })
    .is_none()
    {
        return;
    }

    editor.invoke_undo();
    if !ctx.wait_for(
        "Undo restores the original design and tier identities",
        Duration::from_secs(10),
        || design_matches(&before),
    ) || settled_pair(
        ctx,
        "compare-follows-undo: both turned pictures return exactly",
        |pair| *pair == turned,
    )
    .is_none()
    {
        close_compare();
        return;
    }

    if !expect_template_replacement(ctx, Card::Last, "template-design") {
        return;
    }
    if settled_pair(
        ctx,
        "compare-follows-a-new-document: both pictures show the new shape",
        |pair| pair[0] == pair[1] && pair[0] != turned[0],
    )
    .is_none()
    {
        close_compare();
        return;
    }
    close_compare();
    ctx.check_health("a followed comparison");
}

fn a_pair_of_the_closed_design_closes(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let variants = ui.global::<VariantsModel>();
    editor.set_inspector_tab(4);
    variants.set_view(1);
    variants.invoke_refresh();
    pump(300);
    if !ctx.expect(
        variants_late::save(&ui, "One"),
        "variants-saved",
        "the variant was not saved",
    ) {
        return;
    }
    variants.set_compare_first(0);
    variants.set_compare_second(1);
    variants.invoke_compare_pictures();
    if !ctx.expect(
        wait_open(SecondaryWindow::Compare, true, 30),
        "compare-opens",
        "the pair did not open",
    ) {
        return;
    }
    let edited = dialogs::nudge_first_tier(&ui);
    editor.invoke_undo();
    pump(300);
    let mark = harness_support::message_mark();
    if !expect_template_replacement(ctx, Card::First, "template-design") {
        return;
    }
    pump(400);
    ctx.expect_message(mark, "info", PAIR_CLOSED);
    ctx.expect(
        edited && !harness_support::is_window_open(SecondaryWindow::Compare),
        "pair-closed",
        "the pair of the closed design stayed",
    );
    ctx.check_health("a pair of a closed design");
}

fn the_pane_keeps_its_view(ctx: &mut Ctx<'_>) {
    use super::settlement::wait_for_pair;
    use harness_support::{CompareSurface, settled_compare_view};
    use pleochroma_editor::compare_view::session::CompareOrigin;

    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    let main = ui.global::<CompareModel>();
    let proposal_ready =
        || retarget.get_validity_state() != 1 && retarget.get_target_material_error().is_empty();
    let Some(first) = wait_for_pair(
        ctx,
        "pane-first-pair",
        Duration::from_secs(60),
        CompareSurface::Pane,
        &main,
        |pair| proposal_ready() && pair.view.origin == CompareOrigin::Retarget,
    ) else {
        return;
    };
    main.invoke_orbit(60.0, 0.0);
    let Some(orbited) = wait_for_pair(
        ctx,
        "pane-turns",
        Duration::from_secs(30),
        CompareSurface::Pane,
        &main,
        |pair| proposal_ready() && pair.turned(&first),
    ) else {
        return;
    };

    let old = retarget.get_target_ri_override_text();
    retarget.set_target_ri_override_text("x".into());
    retarget.invoke_proposal_changed();
    let refused = wait_until(Duration::from_secs(30), || {
        retarget.get_target_material_error().as_str() == "Refractive index 'x' is not a number."
            && main.get_status().as_str() == "These settings give no change to compare."
            && !main.get_is_open()
            && matches!(settled_compare_view(CompareSurface::Pane), Err(reason) if reason == "no comparison is open")
            && main.get_before_image().size().width == 0
            && main.get_after_image().size().width == 0
    });
    ctx.expect(
        refused,
        "pane-says-no-proposal",
        format!(
            "target error {:?}, pane status {:?}, view {:?}",
            retarget.get_target_material_error(),
            main.get_status(),
            settled_compare_view(CompareSurface::Pane)
        ),
    );

    retarget.set_target_ri_override_text(old);
    retarget.invoke_proposal_changed();
    if let Some(recovered) = wait_for_pair(
        ctx,
        "pane-recovered",
        Duration::from_secs(60),
        CompareSurface::Pane,
        &main,
        |pair| {
            proposal_ready()
                && pair.view.origin == CompareOrigin::Retarget
                && pair.view.session > orbited.view.session
        },
    ) {
        ctx.expect(
            recovered.view.pose == orbited.view.pose
                && recovered.view.renderer == orbited.view.renderer
                && recovered.same_display(&orbited),
            "pane-keeps-its-view",
            format!(
                "orbited {}, recovered {}",
                orbited.description(),
                recovered.description()
            ),
        );
    }
    retarget.invoke_close();
    pump(400);
    ctx.check_health("a kept camera");
}

fn narrow_proposal_ready(retarget: &RetargetModel<'_>) -> bool {
    retarget.get_is_open()
        && matches!(retarget.get_validity_state(), 2 | 3)
        && retarget.get_rows().row_count() > 0
        && !retarget.get_target_material_name().is_empty()
        && retarget.get_target_material_error().is_empty()
}

fn a_narrow_pane_draws_at_its_own_size(ctx: &mut Ctx<'_>) {
    use harness_support::{CompareSurface, settled_compare_view};
    use pleochroma_editor::compare_view::session::CompareOrigin;

    ctx.app.set_size(720, 900);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let retarget = ui.global::<RetargetModel>();
    let revision = harness_support::design_revision();
    let main = ui.global::<CompareModel>();
    retarget.invoke_open();
    let same_design = || revision.is_some() && harness_support::design_revision() == revision;
    let proposal_ready = wait_until(Duration::from_secs(30), || {
        same_design() && narrow_proposal_ready(&retarget)
    });
    let target = retarget.get_target_material_name();
    if !ctx.expect(
        proposal_ready,
        "narrow-proposal-ready",
        format!(
            "design {revision:?} now {:?}, target {target:?}, validity {} {:?}, target error {:?}, compare {:?}",
            harness_support::design_revision(),
            retarget.get_validity_state(),
            retarget.get_validity_text(),
            retarget.get_target_material_error(),
            main.get_status(),
        ),
    ) {
        return;
    }
    let valid_target = format!("Retarget to {target} (Shift)");
    let invalid_target = format!("Retarget to {target} (Shift, not valid)");
    let comparison = Control::named("Comparison")
        .role(AccessibleRole::RadioButton)
        .inside_component("RetargetDialog");
    let page = match driving::press(ctx.app, comparison) {
        Ok(page) => page,
        Err(reason) => {
            ctx.expect(false, "comparison-page", reason);
            return;
        }
    };
    let sized = wait_until(Duration::from_secs(10), || {
        let scale = ui.window().scale_factor();
        let slot = (
            f64::from(main.get_image_width() * scale),
            f64::from(main.get_image_height() * scale),
        );
        let selected = comparison
            .find_all(&ctx.app.main_view())
            .iter()
            .any(|pill| pill.accessible_checked() == Some(true));
        let after = main.get_after_label();
        selected
            && same_design()
            && narrow_proposal_ready(&retarget)
            && retarget.get_target_material_name() == target
            && main.get_before_label() == "Current Design"
            && (after.as_str() == valid_target || after.as_str() == invalid_target)
            && settled_compare_view(CompareSurface::Pane)
                .is_ok_and(|view| view.origin == CompareOrigin::Retarget)
            && [main.get_before_image(), main.get_after_image()]
                .iter()
                .all(|image| {
                    let size = image.size();
                    size.width > 0
                        && (f64::from(size.width) - slot.0).abs() <= 1.0
                        && (f64::from(size.height) - slot.1).abs() <= 1.0
                })
    });
    page.judge(ctx.expect(
        sized,
        "pane-own-size",
        format!(
            "slot {} x {} at scale {}, pictures {:?} and {:?}; owner {:?}, status {:?}, labels {:?} and {:?}; design {revision:?} now {:?}, target {target:?} now {:?}, validity {}, target error {:?}",
            main.get_image_width(),
            main.get_image_height(),
            ui.window().scale_factor(),
            main.get_before_image().size(),
            main.get_after_image().size(),
            settled_compare_view(CompareSurface::Pane),
            main.get_status(),
            main.get_before_label(),
            main.get_after_label(),
            harness_support::design_revision(),
            retarget.get_target_material_name(),
            retarget.get_validity_state(),
            retarget.get_target_material_error(),
        ),
    ));
    retarget.invoke_close();
    pump(400);
    ctx.check_health("a narrow comparison page");
}

fn the_note_goes_with_its_pair(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        editor.invoke_apply_named_material("Sapphire".into(), 0.0) == 0,
        "inclusion-material",
        "the template did not take Sapphire",
    ) || !wait_until_solved(ctx)
    {
        return;
    }
    let Some(clean) = harness_support::editor_design().filter(|design| {
        design.material.name.as_deref() == Some("Sapphire")
            && design.render_effects.inclusions.is_none()
    }) else {
        ctx.expect(
            false,
            "inclusion-material",
            "expected unmodified Sapphire without inclusions",
        );
        return;
    };
    if !add_fine_silk(ctx, &ui, &clean) {
        return;
    }
    take_baseline(ctx);
    ui.global::<CompareModel>().invoke_open_snapshot();
    if !ctx.expect(
        wait_open(SecondaryWindow::Compare, true, 10),
        "compare-opens",
        "the compare window did not open",
    ) {
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    ctx.wait_for("the note names Inclusions", Duration::from_secs(60), || {
        model.get_figures_note() == "Figures ignore Inclusions."
    });
    close_compare();
    editor.invoke_undo();
    if !ctx.wait_for(
        "Undo removes Fine Silk and restores Sapphire",
        Duration::from_secs(10),
        || design_matches(&clean),
    ) {
        return;
    }
    take_baseline(ctx);
    // Read before the event loop runs, so the sides of this pair are not solved yet.
    ui.global::<CompareModel>().invoke_open_snapshot();
    ctx.expect(
        model.get_figures_note().is_empty() && model.get_status().starts_with("Solving"),
        "note-goes-with-its-pair",
        format!(
            "note {:?}, status {:?}",
            model.get_figures_note(),
            model.get_status()
        ),
    );
    ctx.wait_for(
        "the new comparison settles without the inclusion note",
        Duration::from_secs(60),
        || harness_support::comparison_unsettled().is_none() && model.get_figures_note().is_empty(),
    );
    close_compare();
    ctx.check_health("a note of the last pair");
}

fn add_fine_silk(ctx: &mut Ctx<'_>, ui: &pleochroma_cut::MainWindow, clean: &Design) -> bool {
    const PRESET: &str = "Fine Silk";
    if let Err(why) = show_inclusions(ctx, ui) {
        return ctx.expect(false, "inclusions-card", why);
    }
    let effects = ui.global::<RenderEffectsModel>();
    if !ctx.wait_for(
        "the editor shows Sapphire and offers Fine Silk",
        Duration::from_secs(10),
        || {
            ui.global::<ViewportModel>().get_shows_editor_design()
                && effects.get_inclusion_preset().is_empty()
                && design_matches(clean)
                && effects
                    .get_inclusion_preset_names()
                    .iter()
                    .zip(effects.get_inclusion_preset_blocked().iter())
                    .any(|(name, blocked)| name == PRESET && !blocked)
        },
    ) {
        return false;
    }
    let mut expected = clean.clone();
    // Selecting a preset writes the control value at the design's six-decimal precision.
    expected.render_effects.inclusions = Some(InclusionEffects {
        preset: PRESET,
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    });
    let before = harness_support::design_revision();
    let button = Control::named(PRESET).inside_component("InclusionsSection");
    let pressed = driving::scroll_to(ctx.app, "ParametersPanel", button)
        .and_then(|()| driving::pointer_press(ctx.app, button));
    let credit = match pressed {
        Ok(credit) => credit.drives("RenderEffectsModel.inclusion_preset_chosen"),
        Err(why) => return ctx.expect(false, "inclusion-presets", why),
    };
    let editor = ui.global::<EditorModel>();
    let stored = wait_until(Duration::from_secs(10), || {
        effects.get_inclusion_preset() == PRESET
            && !editor.get_live_effect_edit_pending()
            && before.zip(harness_support::design_revision()).is_some_and(
                |((epoch, rev), (later, generation))| epoch == later && generation > rev,
            )
            && design_matches(&expected)
    });
    let actual = harness_support::editor_design().map(|design| design.render_effects);
    let matched = ctx.expect(stored, "fine-silk-commit", format!(
        "selected {:?}, editor pictured {}, pending {}, revision {:?} -> {:?}, expected {:?}, actual {actual:?}",
        effects.get_inclusion_preset(), ui.global::<ViewportModel>().get_shows_editor_design(),
        editor.get_live_effect_edit_pending(), before, harness_support::design_revision(), expected.render_effects,
    ));
    credit.judge(matched);
    matched
}

fn show_inclusions(ctx: &Ctx<'_>, ui: &MainWindow) -> Result<(), String> {
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let panel = ui.global::<ParametersModel>();
    if !panel.get_open() {
        let open = Control::named("Show the stone properties").role(AccessibleRole::Button);
        driving::press(ctx.app, open)?.judge(panel.get_open());
    }
    if panel.get_panel_tab() != 1 {
        let tab = Control::named("Stone")
            .role(AccessibleRole::RadioButton)
            .inside_component("DesignPanel");
        driving::press(ctx.app, tab)?.judge(panel.get_panel_tab() == 1);
    }
    if panel.get_stone_folds() & 4 == 0 {
        let clarity = Control::named("Clarity").inside_component("MaterialEffects");
        driving::scroll_to(ctx.app, "ParametersPanel", clarity)?;
        driving::pointer_press(ctx.app, clarity)?.judge(panel.get_stone_folds() & 4 != 0);
    }
    reach(
        "the Stone tab shows its Clarity card",
        Duration::from_secs(10),
        || panel.get_open() && panel.get_panel_tab() == 1 && panel.get_stone_folds() & 4 != 0,
    )
}

fn a_refused_thread_is_told(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    take_baseline(ctx);
    let ui = ctx.app.ui().clone_strong();
    let open = ui.global::<CompareModel>();
    open.invoke_open_snapshot();
    if !ctx.expect(
        wait_open(SecondaryWindow::Compare, true, 10),
        "compare-opens",
        "the compare window did not open",
    ) {
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    let not_drawn = || {
        model
            .get_status()
            .starts_with("The pictures could not be drawn: ")
    };

    let fault = harness_support::refuse_next_thread("compare-solid");
    open.invoke_open_snapshot();
    let told = wait_until(Duration::from_secs(60), not_drawn);
    ctx.expect(
        told && fault.reached(),
        "solid-refused",
        format!("status {:?}", model.get_status()),
    );
    model.invoke_reset_pose();
    ctx.wait_for("the solid pair", Duration::from_secs(60), || {
        model.get_after_image().size().width > 0 && !not_drawn()
    });

    let fault = harness_support::refuse_next_thread("compare-traced");
    model.set_renderer_index(1);
    model.invoke_renderer_changed(1);
    let told = wait_until(Duration::from_secs(60), not_drawn);
    ctx.expect(
        told && fault.reached(),
        "traced-refused",
        format!("status {:?}", model.get_status()),
    );
    model.invoke_reset_pose();
    ctx.wait_for("the traced pair", Duration::from_secs(120), || {
        model.get_status().starts_with("Traced (")
    });
    refused_measuring_threads(ctx, &open, &model);
    close_compare();
    ctx.check_health("refused comparison threads");
}

/// The tilt average and the pattern rating of a new comparison, each refused once.
fn refused_measuring_threads(ctx: &mut Ctx<'_>, open: &CompareModel<'_>, model: &CompareModel<'_>) {
    let fault = harness_support::refuse_next_thread("compare-tilt");
    open.invoke_open_snapshot();
    let told = wait_until(Duration::from_secs(60), || {
        model
            .get_metric_note()
            .starts_with("The tilt average could not start")
    });
    ctx.expect(
        told && fault.reached(),
        "tilt-refused",
        format!("note {:?}", model.get_metric_note()),
    );
    model.invoke_tilt_requested();
    ctx.wait_for("the tilt rows", Duration::from_mins(5), || {
        model.get_tilt_done()
    });

    let fault = harness_support::refuse_next_thread("compare-pattern");
    open.invoke_open_snapshot();
    let told = wait_until(Duration::from_secs(60), || {
        model
            .get_metric_note()
            .starts_with("The pattern rating could not start")
    });
    ctx.expect(
        told && fault.reached(),
        "pattern-refused",
        format!("note {:?}", model.get_metric_note()),
    );
    model.invoke_pattern_requested();
    ctx.wait_for("the pattern rows", Duration::from_mins(5), || {
        model.get_pattern_state() == 3
    });
}
