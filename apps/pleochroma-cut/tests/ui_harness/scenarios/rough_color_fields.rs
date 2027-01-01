//! Scenario: the number fields of the Rough Color wizard in the wired window.

use super::{
    Scenario, existing_install,
    rough_color_fit::{open_seeded_plan, open_wizard, relaunch_with_samples, wizard_with_a_fit},
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::pump,
    driving::{self, stroke, type_text},
    effects::Credit,
};
use pleochroma_cut::{
    ImportSlot, RoughColourWindow, harness_routes::control::Control, harness_support,
    harness_support::rough_color,
};
use slint::{
    ComponentHandle as _, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{path::{Path, PathBuf}, time::Duration};
use uiprobe::{AccessibleRole, ElementHandle, view::WindowView};

/// The Fit step of the wizard's step strip.
const FIT_STEP: i32 = 5;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "rough_color_clear_white_and_dark_keep_the_other_files",
            seed: existing_install,
            run: clear_white_and_dark_keep_the_other_files,
        },
        Scenario {
            name: "rough_color_softness_field_follows_undo_and_a_restored_plan",
            seed: existing_install,
            run: the_softness_field_follows_undo_and_a_restored_plan,
        },
        Scenario {
            name: "rough_color_another_rig_waits_for_the_answer",
            seed: existing_install,
            run: another_rig_waits_for_the_answer,
        },
    ]
}

const FILE_WAIT: Duration = Duration::from_secs(10);

fn find_wizard_control(
    wizard: &RoughColourWindow,
    find: impl Fn(&WindowView) -> Option<ElementHandle>,
) -> Result<(WindowView, ElementHandle, (f32, f32)), String> {
    for _ in 0..14 {
        let view = WindowView::of(stringify!(RoughColourWindow), wizard);
        let element = find(&view).ok_or("the enabled control is not mounted in the wizard step")?;
        if let Some(at) = view.spot(&element).click_point() {
            return Ok((view, element, at));
        }
        let scroll = view.root.query_descendants().match_inherits("ScrollView")
            .find_first().ok_or("the wizard's step scroller is missing")?;
        let origin = scroll.absolute_position();
        let size = scroll.size();
        let position = LogicalPosition::new(
            origin.x + size.width - 6.0_f32.min(size.width / 2.0),
            origin.y + size.height / 2.0,
        );
        let delta_y = if element.absolute_position().y < origin.y {
            160.0
        } else {
            -160.0
        };
        wizard.window().dispatch_event(WindowEvent::PointerMoved { position });
        wizard.window().dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        });
        pump(50);
    }
    Err("the control did not come into view within the wizard step".to_owned())
}

pub(super) fn press_wizard_control(
    wizard: &RoughColourWindow,
    find: impl Fn(&WindowView) -> Option<ElementHandle>,
) -> Result<Credit, String> {
    let (view, element, at) = find_wizard_control(wizard, find)?;
    let credit = Credit::pressed(&view.root, &element);
    driving::click_at(wizard.window(), at.0, at.1);
    Ok(credit)
}

pub(super) fn choose_wizard_combo(
    wizard: &RoughColourWindow,
    label: &str,
    name: &str,
    from: i32,
    to: i32,
) -> Result<Credit, String> {
    let combo = Control::named(label).role(AccessibleRole::Combobox);
    let locate = |view: &WindowView| combo.find_all(view).into_iter().next();
    let (view, element, at) = find_wizard_control(wizard, locate)?;
    let credit = Credit::touched(&view.root, &element);
    driving::click_at(wizard.window(), at.0, at.1);
    let expanded = element.accessible_expanded() == Some(true)
        && view.root.query_descendants().match_accessible_role(AccessibleRole::ListItem)
            .match_accessible_label(name).find_first().is_some();
    stroke(wizard.window(), Key::Escape);
    if !expanded || !harness_support::focus_is_in(wizard.window(), &element) {
        credit.failed();
        return Err(format!("{label} did not open a list offering {name:?} and return its focus"));
    }
    for _ in 0..from.abs_diff(to) {
        stroke(wizard.window(), if from < to { Key::DownArrow } else { Key::UpArrow });
    }
    let chosen = element.accessible_value().is_some_and(|value| value == name);
    if chosen {
        Ok(credit)
    } else {
        credit.failed();
        Err(format!("{label} did not select {name:?}"))
    }
}

fn first_photo_row(view: &WindowView, label: &str) -> Option<ElementHandle> {
    let row = Control::component("PhotoFilesRow").find_all(view).into_iter().next()?;
    row.query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .match_accessible_label(label)
        .match_predicate(|button| button.accessible_enabled() == Some(true))
        .find_first()
}

fn file_slots(wizard: &RoughColourWindow) -> Vec<ImportSlot> {
    wizard.get_slots().iter().collect()
}

fn clear_frames(
    ctx: &mut Ctx<'_>,
    wizard: &RoughColourWindow,
    label: &str,
    expected: &[ImportSlot],
) -> bool {
    let credit = match press_wizard_control(wizard, |view| first_photo_row(view, label)) {
        Ok(credit) => credit.drives(concat!(stringify!(RoughColourWindow), ".clear_frames")),
        Err(why) => return ctx.expect(false, "rough-clear-frames", format!("{label}: {why}")),
    };
    let changed = ctx.wait_for(label, FILE_WAIT, || {
        let shown = file_slots(wizard);
        shown.len() == expected.len() && shown.iter().zip(expected).all(|(shown, want)| {
            shown.name == want.name && shown.stone == want.stone
                && shown.white == want.white && shown.white_count == want.white_count
                && shown.dark == want.dark && shown.dark_count == want.dark_count
                && shown.second == want.second
        })
    });
    credit.judge(changed);
    changed
}

fn write_photo(path: &Path, level: u8) -> Result<(), String> {
    image::RgbImage::from_pixel(80, 60, image::Rgb([level; 3]))
        .save(path).map_err(|error| error.to_string())
}

fn install_optional_frames(wizard: &RoughColourWindow, dir: &Path, view: i32) -> Result<(), String> {
    for (kind, name, level) in [(2, "dark", 4), (3, "short", 60)] {
        let filename = format!("view-{view}-{name}.png");
        let path = dir.join(&filename);
        write_photo(&path, level)?;
        queue_photo(wizard, view, kind, path, |row| {
            if kind == 2 { row.dark == filename } else { row.second == filename }
        })?;
    }
    Ok(())
}

fn queue_photo(
    wizard: &RoughColourWindow,
    view: i32,
    kind: i32,
    path: PathBuf,
    landed: impl Fn(&ImportSlot) -> bool,
) -> Result<(), String> {
    let index = usize::try_from(view).map_err(|error| error.to_string())?;
    if harness_support::pending_picker_answers() != 0 {
        return Err("an older photo picker answer is still queued".to_owned());
    }
    harness_support::queue_picker_path(path);
    wizard.invoke_load_file(view, kind);
    crate::support::reach("the wizard takes the exact chosen photo", FILE_WAIT, || {
        harness_support::pending_picker_answers() == 0
            && wizard.get_slots().row_data(index).as_ref().is_some_and(&landed)
    })
}

fn clear_white_and_dark_keep_the_other_files(ctx: &mut Ctx<'_>) {
    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(wizard) = open_seeded_plan(ctx).and_then(|planner| open_wizard(ctx, &planner)) else {
        return;
    };
    let photo_dir = ctx.scratch_file("rough-color-cleared-frames");
    let prepared = (|| {
        std::fs::create_dir_all(&photo_dir).map_err(|error| error.to_string())?;
        let photos: Vec<_> = (0..2).map(|view| {
            (photo_dir.join(format!("view-{view}-stone.png")), photo_dir.join(format!("view-{view}-white.png")))
        }).collect();
        for (stone, white) in &photos {
            write_photo(stone, 95)?;
            write_photo(white, 220)?;
        }
        harness_support::prime_rough_color_wizard(&photos)?;
        wizard.invoke_go_step(1);
        for view in 0..2 {
            install_optional_frames(&wizard, &photo_dir, view)?;
        }
        let extra = photo_dir.join("view-0-extra-white.png");
        write_photo(&extra, 230)?;
        queue_photo(&wizard, 0, 1, extra, |row| row.white_count == 2)?;
        Ok::<_, String>(photos)
    })();
    let photos = match prepared {
        Ok(photos) => photos,
        Err(why) => {
            ctx.expect(false, "rough-photo-fixture", why);
            return;
        }
    };
    if !ctx.wait_for("both photo rows have their files", FILE_WAIT, || {
        let slots = file_slots(&wizard);
        wizard.get_step() == 1 && slots.len() >= 2 && slots[..2].iter().enumerate().all(|(at, row)| {
            !row.name.is_empty() && row.stone == format!("view-{at}-stone.png")
                && row.second == format!("view-{at}-short.png")
                && row.dark == format!("view-{at}-dark.png") && row.dark_count == 1
                && if at == 0 {
                    row.white_count == 2 && row.white == "view-0-white.png, view-0-extra-white.png"
                } else {
                    row.white_count == 1 && row.white == "view-1-white.png"
                }
        })
    }) {
        return;
    }
    let mut expected = file_slots(&wizard);
    let Some(first) = expected.first_mut() else {
        ctx.expect(false, "rough-photo-fixture", "the first photo row is missing");
        return;
    };
    first.white = "".into();
    first.white_count = 0;
    if !clear_frames(ctx, &wizard, "Clear White", &expected) {
        return;
    }
    if let Err(why) = queue_photo(&wizard, 0, 1, photos[0].1.clone(), |row| {
        row.white_count == 1 && row.white == "view-0-white.png"
    }) {
        ctx.expect(false, "rough-photo-fixture", why);
        return;
    }
    let mut expected = file_slots(&wizard);
    let Some(first) = expected.first_mut() else {
        ctx.expect(false, "rough-photo-fixture", "the first photo row is missing");
        return;
    };
    first.dark = "".into();
    first.dark_count = 0;
    clear_frames(ctx, &wizard, "Clear Dark", &expected);
    ctx.check_health("clearing one kind of Rough Color frames");
}

/// Presses the button `label` of the wizard; a missing button is a finding.
fn press(ctx: &mut Ctx<'_>, label: &str) -> bool {
    let button = Ctx::secondary_view(SecondaryWindow::RoughColor)
        .and_then(|view| view.by_label(label).into_iter().next());
    let Some(button) = button else {
        ctx.expect(false, "question-button", format!("no button {label:?}"));
        return false;
    };
    button.invoke_accessible_default_action();
    pump(200);
    true
}

/// Another rig than the one in use asks first: Enter answers nothing, Cancel keeps the fit and
/// "Change Rig" drops it.
fn another_rig_waits_for_the_answer(ctx: &mut Ctx<'_>) {
    let Some(wizard) = wizard_with_a_fit(ctx) else {
        return;
    };
    let added = harness_support::add_rough_color_rig("Second Rig");
    ctx.expect(
        added.is_ok(),
        "rig-added",
        format!("the rig could not be added: {added:?}"),
    );
    if added.is_err() {
        return;
    }
    let fit_shown = || rough_color::read().is_some_and(|r| r.fit_shown());
    wizard.invoke_rig_selected(1);
    pump(150);
    stroke(wizard.window(), Key::Return);
    pump(150);
    ctx.expect(
        wizard.get_question_open() && fit_shown(),
        "enter-answers-nothing",
        "Enter answered the rig question",
    );
    if !press(ctx, "Cancel") {
        return;
    }
    ctx.expect(
        !wizard.get_question_open() && fit_shown(),
        "cancel-keeps-fit",
        "Cancel did not close the question and keep the fit",
    );
    wizard.invoke_rig_selected(1);
    pump(150);
    if !press(ctx, "Change Rig") {
        return;
    }
    ctx.expect(
        !wizard.get_question_open() && !fit_shown(),
        "change-drops-fit",
        "Change Rig did not drop the fit",
    );
}

/// The wizard on the seeded plan with its stored color, and the steps before the fit open. No
/// photo is read, so the file names are not real files.
fn primed_wizard(ctx: &mut Ctx<'_>) -> Option<RoughColourWindow> {
    if !relaunch_with_samples(ctx) {
        return None;
    }
    let planner = open_seeded_plan(ctx)?;
    let wizard = open_wizard(ctx, &planner)?;
    let photos: Vec<(PathBuf, PathBuf)> = (0..2)
        .map(|view| {
            (
                PathBuf::from(format!("stone-{view}.png")),
                PathBuf::from(format!("white-{view}.png")),
            )
        })
        .collect();
    let primed = harness_support::prime_rough_color_wizard(&photos);
    ctx.expect(
        primed.is_ok(),
        "wizard-primed",
        format!("the wizard could not be primed: {primed:?}"),
    );
    primed.ok().map(|()| wizard)
}

/// A left click in the middle of `element`, which gives a text field the keyboard.
fn click(wizard: &RoughColourWindow, element: &ElementHandle) {
    let at = element.absolute_position();
    let size = element.size();
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    ] {
        wizard.window().dispatch_event(event);
    }
    pump(150);
}

/// A softness typed and entered is taken back by Undo Zone Edit, and the field says so.
fn the_softness_field_follows_undo_and_a_restored_plan(ctx: &mut Ctx<'_>) {
    let Some(wizard) = primed_wizard(ctx) else {
        return;
    };
    wizard.invoke_go_step(FIT_STEP);
    pump(200);
    let before = wizard.get_softness_text();
    // The caption carries the same label as its field.
    let field = Ctx::secondary_view(SecondaryWindow::RoughColor).and_then(|view| {
        view.by_label("Softness (mm)")
            .into_iter()
            .find(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
    });
    let Some(field) = field else {
        ctx.expect(false, "softness-field", "the Fit step shows no softness field");
        return;
    };
    click(&wizard, &field);
    field.set_accessible_value("");
    pump(60);
    type_text(wizard.window(), "0.5");
    stroke(wizard.window(), Key::Return);
    let undo = Ctx::secondary_view(SecondaryWindow::RoughColor)
        .and_then(|view| view.by_label("Undo Zone Edit").into_iter().next());
    let Some(undo) = undo else {
        ctx.expect(false, "undo-pill", "the Fit step shows no Undo Zone Edit");
        return;
    };
    undo.invoke_accessible_default_action();
    pump(200);
    let shown = wizard.get_softness_text();
    ctx.expect(
        shown == before,
        "softness-follows-undo",
        format!("the field shows {shown:?}, before the entry it showed {before:?}"),
    );
}
