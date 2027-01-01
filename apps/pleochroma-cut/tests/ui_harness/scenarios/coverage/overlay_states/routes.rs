//! The routes that reach the overlay and panel states (`overlay_states.rs`): pressing a control,
//! the tabs and panels, and the waits a state needs before it is read.

use crate::{
    scenarios::main_window,
    support::{
        HarnessApp,
        app::pump,
        driving, effects::Credit,
        reach,
        waits::WORKER,
    },
};
use pleochroma_cut::{
    CuttingModeModel, EditorModel, GuideModel, ParametersModel, PreferencesModel,
    RenderEffectsModel, RenderJobsModel, RetargetModel, harness_effects::judges::states,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use uiprobe::AccessibleRole;
use std::time::Duration;

/// The text field labelled `label`, as a mark or a target.
pub const fn field(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::TextInput)
}

/// The slider labelled `label`.
pub const fn slider(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::Slider)
}

/// The static text that reads `label`.
pub const fn text_mark(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::Text)
}

/// Whether `mark` is on screen, enabled and with a size.
pub fn shows(app: &HarnessApp, mark: Control<'_>) -> bool {
    mark.find_all(&app.main_view()).iter().any(|element| {
        let size = element.size();
        size.width > 0.0 && size.height > 0.0
    })
}

/// `mark` is on screen within `WORKER`.
///
/// # Errors
///
/// It did not show.
pub fn seen(app: &HarnessApp, mark: Control<'_>) -> Result<(), String> {
    reach(&format!("{:?} is on screen", mark.label()), WORKER, || {
        shows(app, mark)
    })
}

/// Runs `steps`; `mark`, which must not show before them, is on screen afterwards.
///
/// # Errors
///
/// The mark shows before, a step failed, or the mark did not show.
pub fn to_mark(
    app: &HarnessApp,
    mark: Control<'_>,
    steps: impl FnOnce(&HarnessApp) -> Result<(), String>,
) -> Result<(), String> {
    states::to_mark(
        mark.label(),
        || shows(app, mark),
        || steps(app),
        || seen(app, mark),
    )
}

/// Presses `button` and waits for the fact `reached`, which `what` puts into words.
///
/// # Errors
///
/// No such control, or the fact was not reached.
pub fn press_until(
    app: &HarnessApp,
    button: Control<'_>,
    what: &str,
    reached: impl FnMut() -> bool,
) -> Result<(), String> {
    press_within(app, button, what, WORKER, reached)
}

/// [`press_until`] with a limit of its own.
///
/// # Errors
///
/// As [`press_until`].
pub fn press_within(
    app: &HarnessApp,
    button: Control<'_>,
    what: &str,
    limit: Duration,
    reached: impl FnMut() -> bool,
) -> Result<(), String> {
    states::press_ends(
        driving::press(app, button),
        || reach(what, limit, reached),
        Credit::judge,
    )
}

/// Presses `opener`, then scrolls `component` until `mark` is there.
///
/// # Errors
///
/// No such control, or the mark was not reached.
pub fn press_and_scroll(
    app: &HarnessApp,
    opener: Control<'_>,
    component: &str,
    mark: Control<'_>,
) -> Result<(), String> {
    states::press_ends(
        driving::press(app, opener),
        || driving::scroll_to(app, component, mark),
        Credit::judge,
    )
}

/// Types `text` into the enabled text field labelled `label`.
///
/// # Errors
///
/// No such field, or it did not keep the text.
pub fn type_text(app: &HarnessApp, label: &str, text: &str) -> Result<(), String> {
    driving::type_into(app, field(label), text)?.verified();
    Ok(())
}

/// Waits until no solve runs, then lets the late refresh land.
///
/// # Errors
///
/// The solve did not end.
pub fn wait_solved(app: &HarnessApp) -> Result<(), String> {
    let editor = app.ui().global::<EditorModel>();
    reach("no solve runs", WORKER, || !editor.get_solve_running())?;
    pump(400);
    Ok(())
}

/// Presses `opener` and waits until the main window shows more controls than before.
///
/// # Errors
///
/// No such control, or no control was added.
pub fn open_popup(app: &HarnessApp, opener: Control<'_>) -> Result<(), String> {
    let before = app.main_view().controls().len();
    let credit = driving::press(app, opener)?;
    let added = reach(
        &format!("{:?} adds controls to the window", opener.label()),
        WORKER,
        || app.main_view().controls().len() > before,
    );
    credit.judge(added.is_ok());
    added
}

/// Presses `opener` and waits until a control labelled `then` is on screen.
///
/// # Errors
///
/// No such control, or `then` did not appear.
pub fn open_with(app: &HarnessApp, opener: Control<'_>, then: &str) -> Result<(), String> {
    let credit = driving::press(app, opener)?;
    let shown = reach(
        &format!("{then:?} after {:?}", opener.label()),
        WORKER,
        || !Control::named(then).find_all(&app.main_view()).is_empty(),
    );
    credit.judge(shown.is_ok());
    shown
}

/// A Slint model of `items`.
pub fn list_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A Slint model of texts.
pub fn strings(items: &[&str]) -> ModelRc<SharedString> {
    list_of(items.iter().copied().map(SharedString::from).collect())
}

/// Switches to the Simple interface as the header's switch does, and waits until it is on.
///
/// # Errors
///
/// The interface did not change.
pub fn simple_interface(app: &HarnessApp) -> Result<(), String> {
    let prefs = app.ui().global::<PreferencesModel>();
    prefs.set_simple_mode(true);
    prefs.invoke_simple_mode_changed(true);
    pump(300);
    let guide = app.ui().global::<GuideModel>();
    reach("the Simple interface is on", WORKER, || {
        !guide.invoke_shows_advanced()
    })
}

/// Top tab 3D, the Design place, with the side panel as it is.
pub fn design_tab(app: &HarnessApp) {
    main_window::select_top_tab_model(app, 0);
}

/// The Design place with the side panel on its Tiers tab (the editor's design and its dock).
pub fn edit_tab(app: &HarnessApp) {
    design_tab(app);
    show_panel(app, 0);
}

/// Shows side panel tab `tab` (0 Tiers, 1 Stone, 2 Lighting, 3 Render) the way the segment bar and
/// the rail buttons do (`ParametersModel.show_panel`, which also unfolds the panel).
pub fn show_panel(app: &HarnessApp, tab: i32) {
    app.ui().global::<ParametersModel>().invoke_show_panel(tab);
    pump(150);
}

/// Folds the side panel to its rail (`ParametersModel.collapse`, the fold button's call).
pub fn fold_panel(app: &HarnessApp) {
    app.ui().global::<ParametersModel>().invoke_collapse();
    pump(150);
}

/// The Tiers tab with the inspector on `tab` and tier 0 selected.
pub fn inspector(app: &HarnessApp, tab: i32) -> Result<(), String> {
    edit_tab(app);
    let editor = app.ui().global::<EditorModel>();
    editor.set_selected_tier_index(0);
    editor.set_inspector_tab(tab);
    // The stored inspector height is also its maximum: raise it so the tab body (a ScrollView
    // whose scrolled-out controls are not enumerated) shows whole in the tall window.
    editor.set_inspector_height(2400.0);
    // The design solves after every launch; Optimize, like Deep Solve, is off while a solve runs
    // (`busy_action`), so it is pressed once the solve is done.
    reach("no solve runs", Duration::from_secs(10), || {
        editor.get_busy_action().is_empty() && !editor.get_solve_running()
    })?;
    pump(250);
    Ok(())
}

/// The Design place with the side panel open on look tab `tab` (0 Stone, 1 Lighting, 2 Render).
pub fn parameters(app: &HarnessApp, tab: i32) {
    design_tab(app);
    show_panel(app, tab + 1);
    pump(100);
}

/// The Stone tab's folding cards, one bit each: Crystal Axis, Girdle & Edges, Clarity, Structure.
const STONE_CARDS: i32 = 0b1111;

/// The titles of the cards the Stone tab has for the open design.
fn stone_card_titles(app: &HarnessApp) -> Vec<String> {
    let effects = app.ui().global::<RenderEffectsModel>();
    let mut titles: Vec<String> = ["Crystal Axis", "Girdle & Edges", "Clarity"]
        .map(String::from)
        .into();
    if effects.get_structure_available() {
        titles.push(effects.get_structure_title().to_string());
    } else if effects.get_structure_own() {
        titles.push("Play-of-Color".to_owned());
    }
    titles
}

/// Whether the card header `title` of the Stone tab is open; `None` when it is not on screen.
fn header_open(app: &HarnessApp, title: &str) -> Option<bool> {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("StoneTab")
        .find_first()?
        .query_descendants()
        .find_all()
        .into_iter()
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .filter(|element| element.accessible_label().is_some_and(|label| label.as_str() == title))
        .find_map(|element| element.accessible_expanded())
}

/// The first card of the Stone tab that is on screen and folded, or not there although it must be.
pub fn folded_stone_card(app: &HarnessApp) -> Option<String> {
    stone_card_titles(app).into_iter().find(|title| {
        // A header below the clip is not enumerated, so the tab is scrolled to it.
        let header = Control::named(title)
            .role(AccessibleRole::Button)
            .inside_component("StoneTab");
        driving::scroll_to(app, "ParametersPanel", header).is_err()
            || header_open(app, title) != Some(true)
    })
}

/// The Design place with the Stone tab showing and every folding card of it open: Crystal Axis,
/// Girdle & Edges, Clarity and, for a material that has it, Structure (Play-of-Color). The tab
/// reads `ParametersModel.stone_folds` when it mounts, so the bits are set first and the tab is
/// mounted again through another tab.
pub fn parameters_stone_open(app: &HarnessApp) -> Result<(), String> {
    app.ui()
        .global::<ParametersModel>()
        .set_stone_folds(STONE_CARDS);
    parameters(app, 2);
    parameters(app, 0);
    let folded = folded_stone_card(app);
    // The look for the headers scrolled the tab: mounting it again puts it back at its top.
    parameters(app, 2);
    parameters(app, 0);
    folded.map_or(Ok(()), |title| {
        Err(format!("the Stone tab's card {title:?} is not open"))
    })
}

/// Adds two still-render jobs to the real queue and opens the Render Jobs panel.
///
/// The first add may choose the export folder, which the app keeps for the second. Each add
/// waits for one distinct persisted row to appear before the next one starts.
pub fn jobs_with_rows(app: &HarnessApp) -> Result<(), String> {
    jobs_with_row_ids(app).map(|_| ())
}

/// Adds two stills and returns their persisted IDs in insertion order.
pub fn jobs_with_row_ids(app: &HarnessApp) -> Result<[i32; 2], String> {
    let jobs = app.ui().global::<RenderJobsModel>();
    if harness_support::pending_picker_answers() != 0 {
        return Err("a picker's answer was already pending before adding still jobs".to_owned());
    }
    let dir = std::env::current_dir()
        .map_err(|why| format!("cannot find the working directory: {why}"))?
        .join("harness_queue_exports");
    std::fs::create_dir_all(&dir).map_err(|why| format!("cannot make {}: {why}", dir.display()))?;
    harness_support::queue_picker_path(dir);
    let first = add_queued_still(&jobs, 1920, 1080, 64);
    // The app may already have the export folder, in which case it did not need this answer.
    harness_support::clear_picker_answers();
    let first = first?;
    let second = add_queued_still(&jobs, 1280, 720, 32)?;
    jobs.set_panel_open(true);
    reach("the two stills are on the open Jobs panel", WORKER, || {
        let queued = |id| jobs.get_rows().iter().any(|row| row.id == id && row.state_word == "queued");
        queued(first)
            && queued(second)
            && jobs.get_can_start_queue()
            && shows(app, Control::named("Compute").inside_component("RenderJobsPanel"))
    })?;
    Ok([first, second])
}

/// Identifies the new queued row through its real published ID.
fn add_queued_still(jobs: &RenderJobsModel<'_>, width: i32, height: i32, samples: i32) -> Result<i32, String> {
    let before: std::collections::BTreeSet<_> = jobs.get_rows().iter().map(|row| row.id).collect();
    let new_rows = || {
        jobs.get_rows().iter().filter(|row| !before.contains(&row.id)).collect::<Vec<_>>()
    };
    jobs.invoke_add_still_jobs(width, height, samples, 0, 0, 2);
    reach("exactly one new still is waiting", Duration::from_secs(20), || {
        matches!(new_rows().as_slice(), [row] if row.id > 0 && row.state_word == "queued")
    })
    .map_err(|why| {
        let states: Vec<_> = new_rows().into_iter().map(|row| (row.id, row.state_word)).collect();
        format!("{why}; new job states {states:?}")
    })?;
    new_rows().into_iter().next().map(|row| row.id).ok_or_else(|| {
        "the new still disappeared from the queue".to_owned()
    })
}

/// Waits (real time, up to 8 s) until the Retarget dialog's validity check has an answer. The
/// check runs on a worker thread, and Apply and Compare... stay disabled while it runs.
/// `validity_state` is 0 until a verdict (2 to 4) exists. The wait also ends on the Optimize
/// mode, which has no verdict until an option is picked.
pub fn wait_retarget_checked(app: &HarnessApp) -> Result<(), String> {
    let model = app.ui().global::<RetargetModel>();
    // The rebuild is queued and the check starts after a 120 ms debounce; the pump lets both
    // begin before the wait reads the state.
    pump(250);
    reach("the Retarget check answers", Duration::from_secs(8), || {
        !model.get_is_busy()
            && (model.get_validity_state() >= 2
                || model.get_mode_index() == 1)
    })?;
    pump(150);
    Ok(())
}

/// Opens cutting mode and waits (real time, up to 10 s) until Rust has the first page ready: the
/// steps are built on a worker, and the page's buttons and chips only exist after that.
pub fn open_cutting_mode(app: &HarnessApp) -> Result<(), String> {
    let cutting = app.ui().global::<CuttingModeModel>();
    cutting.invoke_open_cutting_mode();
    reach("cutting mode has its first page", Duration::from_secs(10), || {
        !cutting.get_busy() && (cutting.get_step_count() > 0 || !cutting.get_error().is_empty())
    })?;
    let error = cutting.get_error();
    if !error.is_empty() {
        return Err(format!("cutting mode says: {error}"));
    }
    pump(200);
    Ok(())
}

/// The Tiers tab with tiers 0 and 1 in the multi-select group and the toolbar's collapsed parts
/// open.
pub fn two_tiers_selected(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    let editor = a.ui().global::<EditorModel>();
    // The base design's own solve is over first, so the state is read at rest.
    wait_solved(a)?;
    // The form's Mirror acts on the table's keyboard cursor, which follows a selection made
    // outside the table (EditorView's selection mirror): select a row (through -1, so the write
    // is a change) to put the cursor on it. This comes first: a changed selection clears the
    // multi-select group (the "N selected" Clear / Delete / Adopt Sel. / Offset row shows only
    // while the group holds two tiers).
    editor.set_selected_tier_index(-1);
    pump(100);
    editor.set_selected_tier_index(0);
    pump(250);
    editor.invoke_toggle_multi_select(0);
    editor.invoke_toggle_multi_select(1);
    reach("two tiers are selected", Duration::from_secs(10), || {
        editor.get_multi_selected_count() > 1
    })?;
    // The toolbar's collapsed parts: the Steps / Mirror form, the tick box column, and the
    // filter's clear button.
    editor.set_tier_filter_text("1".into());
    open_with(a, Control::named("Steps / Mirror"), "Generate")?;
    // "Select" is an item of the Tier Table Menu: open the menu, then press the item.
    open_with(a, Control::named("Tier Table Menu"), "Select")?;
    open_with(a, Control::named("Select"), "Add Tier 1 to the selection")
}
