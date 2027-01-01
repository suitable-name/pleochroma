//! Scenarios: what a Trials note and the Tune panel's Accept act on.
//!
//! A note typed for one trial stays with it when another row is picked
//! before the field loses focus, and a star set with the keyboard goes to the row the focus is
//! on. Accept enters exactly the angle that was typed but not
//! confirmed with Enter, on the picked tier, and a refused angle accepts nothing; the tick
//! follows a renamed tier and Revert puts the exact angle back.

use super::{
    Scenario,
    editor::{tier_angle, tier_signature},
    existing_install,
    design_helpers::{ANGLE_FIELD, free_tier, open_tier_form, text_field, type_into},
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, MainWindow, TrialsModel, TuneModel, VariantsModel, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod greyed;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "trial_note_stays_with_the_trial_that_owned_the_edit",
            seed: existing_install,
            run: trial_note_stays_with_its_trial,
        },
        Scenario {
            name: "trial_star_from_the_keyboard_marks_the_focused_row",
            seed: existing_install,
            run: keyboard_star_marks_the_focused_row,
        },
        Scenario {
            name: "tune_accept_enters_the_typed_angle_first",
            seed: existing_install,
            run: tune_accept_enters_the_typed_angle,
        },
        Scenario {
            name: "tune_order_nudge_accept_and_next_follow_the_editor_rules",
            seed: existing_install,
            run: tune_follows_the_editor_rules,
        },
    ];
    all.extend(greyed::scenarios());
    all
}

/// The note of trial `number`, `None` when the table has no such trial.
fn note_of(ui: &MainWindow, number: i32) -> Option<String> {
    let rows = ui.global::<TrialsModel>().get_rows();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .find(|row| row.number == number)
        .map(|row| row.note.to_string())
}

/// Keeps the design as a trial and waits until the table holds `count` trials.
pub(super) fn keep(ctx: &mut Ctx<'_>, ui: &MainWindow, count: usize) -> bool {
    let trials = ui.global::<TrialsModel>();
    trials.invoke_keep_trial();
    ctx.wait_for("a trial is kept", Duration::from_secs(10), || {
        trials.get_rows().row_count() >= count
    })
}

/// Type a note for trial A, pick trial B before the field loses focus: A keeps the note, B
/// stays empty and the field shows B's note. Both trials start with the same (empty) note.
///
/// Fails when the blur commits the draft to whatever trial is selected by then, so the note
/// lands on B and A stays empty.
fn trial_note_stays_with_its_trial(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let Some(index) = free_tier(&ui) else {
        ctx.expect(
            false,
            "free-tier",
            "the template has no free, non-zero flat tier",
        );
        return;
    };
    let editor = ui.global::<EditorModel>();
    // The Trials list is filled only while its view is on screen.
    editor.set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    if !keep(ctx, &ui, 1) {
        return;
    }
    // A second, different design makes a second trial.
    let angle: f64 = ui
        .global::<EditorModel>()
        .get_tiers()
        .row_data(index)
        .and_then(|row| row.angle_full.parse().ok())
        .unwrap_or(40.0);
    editor.invoke_inline_set_angle(
        i32::try_from(index).unwrap_or(0),
        format!("{}", angle + 0.3).into(),
    );
    pump(400);
    if !keep(ctx, &ui, 2) {
        return;
    }
    let trials = ui.global::<TrialsModel>();
    let numbers: Vec<i32> = (0..trials.get_rows().row_count())
        .filter_map(|i| trials.get_rows().row_data(i).map(|row| row.number))
        .collect();
    let (Some(&first), Some(&second)) = (numbers.first(), numbers.get(1)) else {
        ctx.expect(
            false,
            "two-trials",
            format!("the table holds {} trial(s)", numbers.len()),
        );
        return;
    };
    trials.invoke_select(first);
    pump(400);
    let typed = type_into(ctx, text_field("Trial Note"), "steeper crown");
    ctx.expect(typed, "note-typed", "the Trial Note field was not found");
    trials.invoke_select(second);
    pump(500);
    ctx.expect(
        note_of(&ui, first).as_deref() == Some("steeper crown"),
        "note-stays-with-owner",
        format!(
            "trial {first} reads {:?}, expected the typed note",
            note_of(&ui, first)
        ),
    );
    ctx.expect(
        note_of(&ui, second).as_deref() == Some(""),
        "note-not-on-the-new-selection",
        format!(
            "trial {second} reads {:?}, expected no note",
            note_of(&ui, second)
        ),
    );
    ctx.expect(
        driving::field_text(ctx.app, text_field("Trial Note")).as_deref() == Some(""),
        "field-resets-on-trial-change",
        format!(
            "the field reads {:?} on trial {second}",
            driving::field_text(ctx.app, text_field("Trial Note"))
        ),
    );
    ctx.check_health("trial note owner");
}

/// Keeps three trials of three designs (tier `index` steeper each time) and gives their
/// numbers, oldest first.
fn three_trials(ctx: &mut Ctx<'_>, ui: &MainWindow, index: usize) -> Option<[i32; 3]> {
    let editor = ui.global::<EditorModel>();
    // The Trials list is filled only while its view is on screen.
    editor.set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    let angle: f64 = tier_angle(ui, index).parse().unwrap_or(40.0);
    for count in 1..=3_u8 {
        if count > 1 {
            let steeper = 0.3f64.mul_add(f64::from(count - 1), angle);
            editor.invoke_inline_set_angle(
                i32::try_from(index).unwrap_or(0),
                format!("{steeper}").into(),
            );
            pump(400);
        }
        if !keep(ctx, ui, usize::from(count)) {
            return None;
        }
    }
    let rows = ui.global::<TrialsModel>().get_rows();
    let numbers: Vec<i32> = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i).map(|row| row.number))
        .collect();
    let found = <[i32; 3]>::try_from(numbers).ok();
    ctx.expect(
        found.is_some(),
        "three-trials",
        "the table does not hold 3 trials",
    );
    found
}

/// The numbers of the starred trials.
fn starred(ui: &MainWindow) -> Vec<i32> {
    let rows = ui.global::<TrialsModel>().get_rows();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .filter(|row| row.starred)
        .map(|row| row.number)
        .collect()
}

/// Presses the pointer in the middle of the text field labelled `label`, which focuses it.
pub(super) fn click_field(app: &HarnessApp, label: &str) -> bool {
    let field = app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    let Some(field) = field else {
        return false;
    };
    let origin = field.absolute_position();
    let size = field.size();
    let position = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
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
    pump(150);
    true
}

/// A note is typed for trial A and, still unconfirmed, the keyboard
/// goes back through the list: Shift+Tab to the star of the last trial (not the picked one),
/// Space; then to the row of the middle trial, Space. The star lands on the last trial alone,
/// the note on A alone and the selection on the middle one.
///
/// The blur that commits the note also updates the list. The old view built a new model for
/// that, which destroyed the star that had just taken the focus, so Space did nothing.
fn keyboard_star_marks_the_focused_row(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let Some(index) = free_tier(&ui) else {
        ctx.expect(
            false,
            "free-tier",
            "the template has no free, non-zero flat tier",
        );
        return;
    };
    let Some([first, second, third]) = three_trials(ctx, &ui, index) else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    trials.invoke_select(first);
    pump(400);
    let typed = "steeper crown";
    ctx.expect(
        click_field(ctx.app, "Trial Note"),
        "note-focused",
        "the Trial Note field was not found",
    );
    for letter in typed.chars() {
        driving::stroke(ui.window(), letter.to_string());
    }
    ctx.expect(
        driving::field_text(ctx.app, text_field("Trial Note")).as_deref() == Some(typed)
            && note_of(&ui, first).as_deref() == Some(""),
        "note-is-a-draft",
        format!(
            "the field reads {:?}, trial {first} {:?}",
            driving::field_text(ctx.app, text_field("Trial Note")),
            note_of(&ui, first)
        ),
    );
    driving::stroke(ui.window(), Key::Backtab);
    driving::stroke(ui.window(), " ");
    ctx.expect(
        starred(&ui) == [third],
        "star-on-the-focused-row",
        format!("starred {:?}, expected {third} alone", starred(&ui)),
    );
    // Back over the last row, the middle star and on to the middle row.
    for _ in 0..3 {
        driving::stroke(ui.window(), Key::Backtab);
    }
    driving::stroke(ui.window(), " ");
    pump(400);
    ctx.expect(
        trials.get_selected() == second,
        "keyboard-selection",
        format!("selected {}, expected {second}", trials.get_selected()),
    );
    ctx.expect(
        starred(&ui) == [third],
        "star-unmoved-by-the-selection",
        format!("starred {:?}, expected {third} alone", starred(&ui)),
    );
    let notes = [first, second, third].map(|number| note_of(&ui, number));
    ctx.expect(
        notes
            == [
                Some(typed.to_owned()),
                Some(String::new()),
                Some(String::new()),
            ],
        "note-stays-with-owner",
        format!("the notes read {notes:?}"),
    );
    // Each row opened again shows its own note.
    for (number, note) in [(first, typed), (third, ""), (second, "")] {
        trials.invoke_select(number);
        pump(400);
        ctx.expect(
            driving::field_text(ctx.app, text_field("Trial Note")).as_deref() == Some(note),
            "note-read-back",
            format!(
                "trial {number} opens with {:?}, expected {note:?}",
                driving::field_text(ctx.app, text_field("Trial Note"))
            ),
        );
    }
    ctx.check_health("trial star and note from the keyboard");
}

/// The tier the Tune view has picked, -1 when none.
fn picked_tier(tune: &TuneModel<'_>) -> i32 {
    let tiers = tune.get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .find(|row| row.selected)
        .map_or(-1, |row| row.tier)
}

/// The tiers the Tune view ticks as accepted, with the name each row shows.
fn ticked(tune: &TuneModel<'_>) -> Vec<(i32, String)> {
    let tiers = tune.get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .filter(|row| row.accepted)
        .map(|row| (row.tier, row.name.to_string()))
        .collect()
}

/// The angle of every tier that follows no relation, but `skip`.
fn other_free_angles(ui: &MainWindow, skip: usize) -> Vec<(usize, String)> {
    let tiers = ui.global::<EditorModel>().get_tiers();
    (0..tiers.row_count())
        .filter(|&i| i != skip)
        .filter(|&i| {
            tiers
                .row_data(i)
                .is_some_and(|row| row.relation_text.is_empty())
        })
        .map(|i| (i, tier_angle(ui, i)))
        .collect()
}

/// Whether the magnitude of tier `index`'s angle is `wanted`.
fn angle_is(ui: &MainWindow, index: usize, wanted: f64) -> bool {
    tier_angle(ui, index)
        .parse::<f64>()
        .is_ok_and(|angle| (angle.abs() - wanted).abs() < 1e-9)
}

/// Renames tier `index` through the tier form's own callback, everything else as it is.
fn rename_tier(ui: &MainWindow, index: usize, name: &str) {
    let editor = ui.global::<EditorModel>();
    let Some(row) = editor.get_tiers().row_data(index) else {
        return;
    };
    let percent = if row.constraint_share { "%" } else { "" };
    editor.invoke_save_tier(
        row.index,
        row.angle_full,
        row.constraint_kind,
        format!("{}{percent}", row.constraint_text).into(),
        name.into(),
        row.indices_full,
    );
    pump(400);
}

/// After Accept: the tick is on the accepted tier alone, it stays
/// there when the tier is renamed, and Revert This Tier puts back exactly the angle of before
/// and takes the tick away.
fn tick_follows_rename_and_revert_is_exact(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    tier: i32,
    original: &str,
) {
    let index = usize::try_from(tier).unwrap_or(0);
    let tune = ui.global::<TuneModel>();
    ui.global::<EditorModel>().set_inspector_tab(2);
    let shown = wait_until(Duration::from_secs(10), || {
        ticked(&tune).iter().map(|(t, _)| *t).eq([tier])
    });
    ctx.expect(
        shown,
        "tick-on-the-accepted-tier",
        format!("ticked {:?}, expected tier {tier}", ticked(&tune)),
    );
    let accepted_angle = tier_angle(ui, index);
    rename_tier(ui, index, "Harness Renamed");
    let renamed = wait_until(Duration::from_secs(10), || {
        ticked(&tune) == [(tier, "Harness Renamed".to_owned())]
    });
    ctx.expect(
        renamed && tier_angle(ui, index) == accepted_angle,
        "tick-after-rename",
        format!(
            "ticked {:?}, angle {:?} (was {accepted_angle:?})",
            ticked(&tune),
            tier_angle(ui, index)
        ),
    );
    ctx.expect(
        press_exact(ctx.app, "Revert This Tier"),
        "revert-pressed",
        "no enabled Revert This Tier button",
    );
    let reverted = wait_until(Duration::from_secs(10), || {
        tier_angle(ui, index) == original && ticked(&tune).is_empty()
    });
    ctx.expect(
        reverted,
        "revert-is-exact",
        format!(
            "angle {:?} (expected {original:?}), ticked {:?}",
            tier_angle(ui, index),
            ticked(&tune)
        ),
    );
}

/// Presses the button labelled exactly `label`.
fn press_exact(app: &HarnessApp, label: &str) -> bool {
    let button = app.main_view().by_label(label).into_iter().find(|e| {
        e.accessible_role() == Some(AccessibleRole::Button)
            && e.accessible_label().is_some_and(|text| &*text == label)
    });
    button.is_some_and(|button| {
        button.invoke_accessible_default_action();
        pump(500);
        true
    })
}

/// How many trials are kept. The table is filled only while its view is on screen, so this
/// shows it, counts and goes back to the Tune view.
pub(super) fn kept_trials(ui: &MainWindow) -> usize {
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    let count = ui.global::<TrialsModel>().get_rows().row_count();
    ui.global::<EditorModel>().set_inspector_tab(2);
    pump(400);
    count
}

/// An angle the box refuses (999) is accepted by neither "Accept" nor "Accept and
/// Next", which stays on tier `tier`: no trial is kept and the design is unchanged.
fn refused_angle_accepts_nothing(ctx: &mut Ctx<'_>, ui: &MainWindow, tier: i32) {
    let tune = ui.global::<TuneModel>();
    let kept = kept_trials(ui);
    let before = tier_signature(ui);
    let mark = harness_support::message_mark();
    type_into(ctx, text_field("Tune Angle"), "999");
    ctx.expect(
        !tune.invoke_accept(),
        "refused-angle-is-not-accepted",
        "Accept reported success for the angle 999",
    );
    pump(200);
    // The refused text stays in the field, with its reason under the box.
    ctx.expect(
        driving::field_text(ctx.app, text_field("Tune Angle")).as_deref() == Some("999"),
        "refused-text-stays",
        format!("the field reads {:?}", driving::field_text(ctx.app, text_field("Tune Angle"))),
    );
    let reason = ui.get_toast_message();
    ctx.expect(
        !reason.is_empty() && !ctx.app.main_view().by_label(reason.as_str()).is_empty(),
        "refused-reason-shown",
        format!("the toast reads {reason:?} and the view does not name it"),
    );
    ctx.expect(
        kept_trials(ui) == kept && tier_signature(ui) == before,
        "refused-angle-changes-nothing",
        "a refused angle kept a trial or changed the design",
    );
    read_reason(ctx, mark, &reason);

    let mark = harness_support::message_mark();
    let pressed = type_into(ctx, text_field("Tune Angle"), "999")
        && press_exact(ctx.app, "Accept and Next");
    ctx.expect(
        pressed,
        "refused-accept-and-next-pressed",
        "no Tune Angle field or no enabled Accept and Next button",
    );
    ctx.expect(
        picked_tier(&tune) == tier && kept_trials(ui) == kept && tier_signature(ui) == before,
        "refused-accept-and-next-stays",
        format!(
            "picked tier {} (was {tier}), or a trial or the design changed",
            picked_tier(&tune)
        ),
    );
    read_reason(ctx, mark, &reason);
}

/// Reads the refusal `reason` that came after `mark`, so that it does not stand at the end.
fn read_reason(ctx: &mut Ctx<'_>, mark: usize, reason: &str) {
    let logged = harness_support::messages_since(mark)
        .into_iter()
        .find(|message| message.text == reason);
    if let Some(logged) = logged {
        ctx.expect_message(mark, &logged.kind, reason);
    }
}

/// The names of the Tune rows, in the order listed.
fn listed_names(tune: &TuneModel<'_>) -> Vec<String> {
    let tiers = tune.get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .map(|row| row.name.to_string())
        .collect()
}

/// Picks the row of identity `id`, presses Next Tier and reads the tier picked then.
fn next_after(tune: &TuneModel<'_>, id: &str) -> i32 {
    tune.invoke_select_tier(id.into());
    pump(500);
    tune.invoke_next_tier();
    pump(500);
    picked_tier(tune)
}

/// The Tune panel's callbacks publish the editor crate's rules on the template brilliant: the
/// mains come first, the cutter's order is kept, a tenth of a degree nudges the picked tier, a
/// driven tier cannot be picked, and Accept says its sentence before Next Tier moves on to the
/// Crown Main.
fn tune_follows_the_editor_rules(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    ui.global::<EditorModel>().set_inspector_tab(2);
    // No tier picked, so opening the view picks its first one itself.
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    let tune = ui.global::<TuneModel>();
    // What the Tune segment does.
    tune.set_active(true);
    tune.invoke_mode_changed();
    pump(600);
    let row = |name: &str| {
        let tiers = tune.get_tiers();
        (0..tiers.row_count())
            .filter_map(|i| tiers.row_data(i))
            .find(|row| row.name == name)
    };
    let (Some(pavilion), Some(crown)) = (row("Pavilion Main"), row("Crown Main")) else {
        ctx.expect(
            false,
            "tune-mains",
            format!("listed {:?}", listed_names(&tune)),
        );
        return;
    };
    ctx.expect(
        listed_names(&tune).starts_with(&["Pavilion Main".to_owned(), "Crown Main".to_owned()]),
        "tune-order",
        format!("listed {:?}", listed_names(&tune)),
    );
    ctx.expect(
        picked_tier(&tune) == pavilion.tier,
        "tune-first-pick",
        format!(
            "picked {}, Pavilion Main is {}",
            picked_tier(&tune),
            pavilion.tier
        ),
    );

    tune.invoke_move_tier(crown.id.clone(), -1);
    pump(400);
    ctx.expect(
        listed_names(&tune).starts_with(&["Crown Main".to_owned(), "Pavilion Main".to_owned()]),
        "tune-custom-order",
        format!("listed {:?}", listed_names(&tune)),
    );
    // Control for the skip below: not accepted yet, Pavilion Main is what follows.
    let after_crown = next_after(&tune, &crown.id);
    ctx.expect(
        after_crown == pavilion.tier,
        "tune-next-unaccepted",
        format!("picked {after_crown} after Crown Main"),
    );
    tune.invoke_move_tier(crown.id.clone(), 1);
    pump(400);

    tune.invoke_select_tier(pavilion.id.clone());
    pump(500);
    let index = usize::try_from(pavilion.tier).unwrap_or(0);
    let before: f64 = tier_angle(&ui, index).parse().unwrap_or(f64::NAN);
    tune.invoke_nudge(0.1);
    let nudged = wait_until(Duration::from_secs(10), || {
        angle_is(&ui, index, before.abs() + 0.1)
    });
    ctx.expect(
        nudged,
        "tune-nudge",
        format!("{before} became {:?}", tier_angle(&ui, index)),
    );

    ctx.expect(tune.invoke_accept(), "tune-accept", "Accept was refused");
    ctx.expect(
        ui.get_toast_message().as_str() == "Pavilion Main accepted and kept as a trial.",
        "tune-accept-caption",
        format!("the toast reads {:?}", ui.get_toast_message()),
    );
    tune.invoke_next_tier();
    pump(500);
    ctx.expect(
        picked_tier(&tune) == crown.tier,
        "tune-next-tier",
        format!(
            "picked {}, Crown Main is {}",
            picked_tier(&tune),
            crown.tier
        ),
    );

    // With the accepted Pavilion Main next in line, Next Tier passes over it.
    tune.invoke_move_tier(crown.id.clone(), -1);
    pump(400);
    let after_crown = next_after(&tune, &crown.id);
    ctx.expect(
        after_crown != pavilion.tier && after_crown != crown.tier,
        "tune-next-skips-accepted",
        format!("picked {after_crown} after Crown Main"),
    );
    tune.invoke_move_tier(crown.id, 1);
    pump(400);

    driven_tier_is_not_tuned(ctx, &ui, &pavilion.name, &pavilion.code);
    ctx.check_health("tune editor rules");
}

/// The other pavilion tier is made to follow the Pavilion Main (called `main_name`, code
/// `main_code`): its row says so and picking it shows no tuning controls. A relation names a tier
/// by its name, in brackets where that has a space.
fn driven_tier_is_not_tuned(ctx: &mut Ctx<'_>, ui: &MainWindow, main_name: &str, main_code: &str) {
    let tune = ui.global::<TuneModel>();
    let other = || {
        let tiers = tune.get_tiers();
        (0..tiers.row_count())
            .filter_map(|i| tiers.row_data(i))
            .find(|row| row.code.starts_with('P') && row.code != main_code)
    };
    let Some(follower) = other() else {
        ctx.expect(
            false,
            "tune-second-pavilion-tier",
            format!("listed {:?}", listed_names(&tune)),
        );
        return;
    };
    tune.invoke_select_tier(follower.id.clone());
    pump(500);
    let answer = tune.invoke_commit_angle(follower.id, format!("=[{main_name}] + 1.5").into());
    ctx.expect(
        answer.is_empty(),
        "tune-relation-taken",
        format!("the commit answered {answer:?}"),
    );
    let driven = wait_until(Duration::from_secs(10), || {
        other().is_some_and(|row| !row.selectable && row.note.starts_with("follows"))
    });
    ctx.expect(
        driven,
        "tune-driven-tier",
        format!(
            "the row reads {:?}",
            other().map(|row| (row.selectable, row.note))
        ),
    );
    ctx.expect(
        !tune.get_has_selection(),
        "tune-driven-tier-has-no-controls",
        "a driven tier still shows tuning controls",
    );
}

/// An angle typed in the Tune box without Enter is entered by Accept (exactly that angle,
/// on the picked tier, and a trial is kept); an angle the box refuses accepts nothing, and
/// "Accept and Next" stays on the tier.
///
/// Fails when Accept keeps the design as it is and ticks the tier while the typed angle stays a
/// draft, or a refused angle still reports success, so "Accept and Next" moves on.
fn tune_accept_enters_the_typed_angle(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    ui.global::<EditorModel>().set_inspector_tab(2);
    let tune = ui.global::<TuneModel>();
    tune.set_active(true);
    pump(600);
    let Some(first) = tune.get_tiers().row_data(0) else {
        ctx.expect(false, "tune-tiers", "the Tune view lists no tier");
        return;
    };
    tune.invoke_select_tier(first.id.clone());
    pump(500);
    let Ok(shown) = tune.get_angle_text().parse::<f64>() else {
        ctx.expect(
            false,
            "tune-angle",
            format!("the box reads {:?}", tune.get_angle_text()),
        );
        return;
    };
    let kept_before = kept_trials(&ui);

    refused_angle_accepts_nothing(ctx, &ui, first.tier);

    // A valid angle typed without Enter is entered by the Accept button. It is off every
    // nudge step, so only the typed text can give it.
    let index = usize::try_from(first.tier).unwrap_or(0);
    let original = tier_angle(&ui, index);
    let others = other_free_angles(&ui, index);
    let typed = format!("{:.2}", shown + 0.37);
    let wanted: f64 = typed.parse().unwrap_or(f64::NAN);
    type_into(ctx, text_field("Tune Angle"), &typed);
    ctx.expect(
        press_exact(ctx.app, "Accept"),
        "accept-pressed",
        "no enabled Accept button",
    );
    let entered = wait_until(Duration::from_secs(10), || angle_is(&ui, index, wanted));
    ctx.expect(
        entered,
        "accept-enters-the-typed-angle",
        format!(
            "tier {index} reads {:?}, expected {typed}; the Angle field reads {:?}",
            tier_angle(&ui, index),
            driving::field_text(ctx.app, ANGLE_FIELD)
        ),
    );
    ctx.expect(
        other_free_angles(&ui, index) == others,
        "accept-writes-the-picked-tier-only",
        format!(
            "the other free tiers read {:?}, before {others:?}",
            other_free_angles(&ui, index)
        ),
    );
    let kept = kept_trials(&ui);
    ctx.expect(
        kept == kept_before + 1,
        "accept-keeps-a-trial",
        format!("{kept} trial(s) after Accept, {kept_before} before"),
    );
    tick_follows_rename_and_revert_is_exact(ctx, &ui, first.tier, &original);
    ctx.check_health("tune accept");
}
