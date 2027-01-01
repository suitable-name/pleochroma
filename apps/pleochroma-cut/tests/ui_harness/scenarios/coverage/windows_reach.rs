//! Secondary-window states of the Rough Planner and the Rough Color wizard.
//!
//! Proves: in each state every enabled control of the window is pressed once and every field
//! touched (the overlay engine with `smoke::COMMON_DENY`), without a panic, an unexpected file dialog
//! or an error toast.
//!
//! Why some controls need a special route, by state:
//!
//! * the excluded list fills only after Rust pushes the exclusion, and the losses fields sit in a
//!   disclosure that must be opened;
//! * "Save 1 Starred Layout" needs a ticked result, "Re-Plan" an opened saved plan, the pose pills and
//!   "Use Color" a stored rough color (`Zoning.colour_available`), "Fit to Weight" the weight
//!   check the shape worker pushes after the weighed carat is committed;
//! * the wizard's Calibration and Fit steps use a saved mesh with a stored color. The camera
//!   file, LED and frosted-skin controls need their combo or pill choice made.

mod host_species;

use super::{
    super::{
        Piece, existing_install,
        planner_runs::{PlanRequest, open_ready_planner, save_plan_as, set_block},
        rough_color_fields::{choose_wizard_combo, press_wizard_control},
    },
    overlay_states::deny,
    overlays,
};
use crate::support::{
    Ctx, HarnessApp, Leftovers, Profile, SecondaryWindow, SettingsSeed, SweepOptions, WindowView,
    app::pump,
    driving, library_designs, reach, seed_library,
    smoke::{self, DenyMatch, DenyRule, SmokeHost, pleochroma_smoke},
    sweep_options,
};
use pleochroma_cut::{
    LibraryModel, RoughColourWindow, RoughPlanModel, RoughPlannerWindow, Zoning,
    harness_kit::rough_color_seed, harness_routes::control::Control,
    harness_support::{self, rough_color},
};
use slint::{ComponentHandle, Model};
use std::{path::PathBuf, time::Duration};
use uiprobe::report::Report;

/// The refusal of a plan asked for while one runs.
const ALREADY_RUNNING: &str = "the block planned no layout: a run was already in progress";

/// The pieces of this file: one `window:reach-planner:<state>` piece per planner state and one
/// piece per state of the Rough Color wizard.
pub fn pieces() -> Vec<Piece> {
    let mut all = Vec::new();
    for (index, label) in PLANNER_STATES.iter().enumerate() {
        all.push(Piece::new(
            format!("window:reach-planner:{label}"),
            existing_install,
            move |ctx| planner_pass(ctx, index),
        ));
    }
    for state in WIZARD_STATES {
        all.push(Piece::new(
            format!("window:{}:{}", state.piece, state.label),
            existing_install,
            move |ctx| rough_color_pass(ctx, state),
        ));
    }
    all
}

// ---------------------------------------------------------------------------------------------
// The host (the overlay deny list over one secondary window)
// ---------------------------------------------------------------------------------------------

/// The controls a secondary-window pass owns.
#[derive(Clone, Copy)]
pub(super) enum WindowScope {
    Window,
    Component(&'static str),
    Menu(&'static str),
}

/// [`SmokeHost`] for one secondary window: restore = relaunch + `prepare`; the window must be
/// open afterwards. Its fields are touched once, on the first restore. `relaunch` is false when
/// `prepare` shuts the app down and launches it again itself (the planner states, through
/// `overlays::launch_library`): a relaunch before it would launch the app twice per restore.
struct WindowHost<'a> {
    which: SecondaryWindow,
    label: &'static str,
    relaunch: bool,
    app: &'a mut HarnessApp,
    profile: &'a Profile,
    seed: &'a SettingsSeed,
    prepare: &'a mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    report: &'a mut Report,
    leftovers: Leftovers,
    fields_done: bool,
    deny: &'static [DenyRule],
    scope: WindowScope,
}

impl WindowHost<'_> {
    /// The window's view, named `<Window>/<state>` so a press that closes it is expected.
    fn view(&self) -> Result<WindowView, String> {
        let shown = self.which.shown_window().ok_or_else(|| {
            format!("the window of the state {:?} is not open after its prepare step", self.label)
        })?;
        let mut view = shown.view.clone();
        view.name = format!("{}/{}", view.name, self.label);
        match self.scope {
            WindowScope::Window => Ok(view),
            WindowScope::Component(component) => {
                let root = view.root.query_descendants().match_inherits(component).find_first()
                    .ok_or_else(|| format!("the state {:?} does not show {component}", self.label))?;
                Ok(WindowView::subtree(&view.name, root, view.size))
            }
            WindowScope::Menu(title) => driving::top_menu_scope(&view, shown.window(), title)
                .map_err(|why| format!("the state {:?}: {why}", self.label)),
        }
    }
}

impl SmokeHost for WindowHost<'_> {
    /// A setup that did not reach its state is this state's own finding, not a pass over an
    /// empty window.
    fn restore(&mut self) -> Result<Vec<WindowView>, String> {
        self.leftovers.begin();
        if self.relaunch {
            let launched = self.app.relaunch(self.profile, self.seed);
            self.leftovers
                .report(self.app, self.report, "before the state was opened");
            launched?;
        }
        // A setup that did not reach its state is this state's own failure, named, instead of a
        // window that happens to be open.
        let opened = (self.prepare)(self.app)
            .map_err(|message| format!("the state {:?} was not reached: {message}", self.label));
        overlays::grow(self.which);
        pump(100);
        self.leftovers.report(self.app, self.report, "opening");
        opened?;
        self.view()?;
        if !self.fields_done
            && let Some(shown) = self.which.shown_window()
        {
            self.fields_done = true;
            let (touched, problems) = overlays::touch_fields(
                &|| self.view().ok(),
                &shown.view,
                shown.window(),
                self.deny,
                &|_| true,
            );
            println!(
                "ui-harness:   window {}: {touched} field(s) touched",
                self.label
            );
            crate::support::effects::report_field_problems(self.report, self.label, problems);
            self.leftovers
                .report(self.app, self.report, "touching the fields");
        }
        self.view().map(|view| vec![view])
    }

    fn views(&self) -> Vec<WindowView> {
        self.view().into_iter().collect()
    }

    fn admits(&self, control: &uiprobe::view::Control) -> bool {
        smoke::engine_presses(control)
    }

    fn notice(&mut self) -> Option<(String, String)> {
        self.app.error_notice(&[])
    }

    fn clear_notice(&mut self) {
        self.app.clear_notice();
    }

    fn main_alive(&self) -> bool {
        self.app.is_open()
    }

    fn report(&mut self) -> &mut Report {
        &mut *self.report
    }

    fn sweep_options(&self) -> SweepOptions {
        sweep_options()
    }
}

/// One pass over `which` in the state `prepare` builds. The single host of every secondary-window
/// pass (`windows_more.rs` uses it too): `prepare` returns the reason it failed to reach its state.
/// A pass that finds or presses no control is the finding `empty-pass`.
pub(super) fn run_window(
    ctx: &mut Ctx<'_>,
    which: SecondaryWindow,
    label: &'static str,
    relaunch: bool,
    extra_deny: &'static [DenyRule],
    prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
) {
    run_window_scoped(ctx, which, label, relaunch, extra_deny, WindowScope::Window, prepare);
}

/// Runs the pass over the declared window, component or mounted menu.
pub(super) fn run_window_scoped(
    ctx: &mut Ctx<'_>,
    which: SecondaryWindow,
    label: &'static str,
    relaunch: bool,
    extra_deny: &'static [DenyRule],
    scope: WindowScope,
    prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
) {
    let mut config = pleochroma_smoke(format!("window: {label}"));
    config.deny = smoke::deny_rules(smoke::COMMON_DENY);
    config.extra_deny = extra_deny.to_vec();
    config.scope_may_close = true;
    if matches!(scope, WindowScope::Menu(_)) {
        config.skip_blocked = false;
    }
    let before = ctx.report.len();
    let stats = {
        let mut host = WindowHost {
            which,
            label,
            relaunch,
            app: &mut *ctx.app,
            profile: ctx.profile,
            seed: &ctx.seed,
            prepare,
            report: &mut *ctx.report,
            leftovers: Leftovers::new(label, &[], &ctx.private_words),
            fields_done: false,
            deny: extra_deny,
            scope,
        };
        smoke::run(&mut host, &config)
    };
    smoke::finish_pass(ctx, &config.state, &stats, before);
    if ctx.app.is_open() {
        ctx.check_health(&config.state);
    } else {
        ctx.check_process(&config.state);
    }
}

// ---------------------------------------------------------------------------------------------
// Rough Planner
// ---------------------------------------------------------------------------------------------

/// The planner states, by step number (see [`planner_prepare`]).
const PLANNER_STATES: [&str; 6] = [
    "excluded designs and losses open",
    "a kept result with a stored rough color",
    "a saved plan opened",
    "cylinder weighed",
    "a crystal axis set with its rule",
    "a planned layout with a locked stone",
];

/// Presses `button` in `which` and waits until the control `then` is on screen.
///
/// The window is made tall first: a press does not reach a control that is scrolled out of its
/// list, and the host grows the window only after `prepare`.
pub(in crate::scenarios) fn press_to_show(
    app: &HarnessApp,
    which: SecondaryWindow,
    button: Control<'_>,
    then: &str,
) -> Result<(), String> {
    overlays::grow(which);
    let credit = driving::press(app, button.in_window(which))?;
    let shown = reach(
        &format!("{then:?} after {:?}", button.label()),
        Duration::from_secs(5),
        || overlays::secondary_view(which).is_some_and(|view| view.has(then)),
    );
    if shown.is_ok() {
        credit.verified();
    } else {
        credit.failed();
    }
    shown
}

/// Plans the 40 x 30 x 25 mm block over `max_designs` designs.
pub(in crate::scenarios) fn plan_block(max_designs: i32) -> Result<(), String> {
    plan_sized(max_designs, ["40", "30", "25"])
}

/// Plans a block of `size_mm` over `max_designs` designs.
///
/// The one implementation both secondary-window hosts (`windows_more.rs` and this file's
/// states) wait with, through [`PlanRequest`].
pub(super) fn plan_sized(max_designs: i32, size_mm: [&str; 3]) -> Result<(), String> {
    let window = harness_support::rough_planner_window()
        .ok_or_else(|| "the Rough Planner window is not there".to_owned())?;
    let model = window.global::<RoughPlanModel>();
    if model.get_running() {
        return Err(ALREADY_RUNNING.to_owned());
    }
    set_block(&window, size_mm);
    model.set_max_designs(max_designs);
    run_plan(&model)
}

/// Starts a plan of the rough as it is and waits for the end of this run.
pub(super) fn run_plan(model: &RoughPlanModel<'_>) -> Result<(), String> {
    if model.get_running() {
        return Err(ALREADY_RUNNING.to_owned());
    }
    let window = harness_support::rough_planner_window()
        .ok_or_else(|| "the Rough Planner window is not there".to_owned())?;
    PlanRequest::send(&window, || model.invoke_plan()).finish()
}

/// Saves every planner result under the suggested name.
pub(super) fn save_plan() -> Result<(), String> {
    save_plan_as(None).map(|_| ())
}

/// The library, then the planner, then what `step` needs:
///
/// * 0: the first design excluded from planning through the library (its "Exclude from
///   Planner"), the planner's Plan Settings step with its Excluded list and Losses disclosure open
///   once Rust listed it;
/// * 1: a plan with result 0 selected and ticked, and a stored rough color;
/// * 2: a plan saved and opened again from the saved list (the "Re-Plan" banner);
/// * 3: a cylinder with a weighed carat, once the shape worker pushed its weight check;
/// * 4: a sapphire block with its crystal axis set (`planner_axis::axis_set`);
/// * 5: that block planned, the best layout selected and its first stone locked
///   (`planner_axis::stone_locked`).
fn planner_prepare(app: &mut HarnessApp, profile: &Profile, step: u8) -> Result<(), String> {
    let seed = SettingsSeed::ExistingInstall;
    overlays::launch_library(app, profile, &seed)?;
    if step == 0 {
        let library = app.ui().global::<LibraryModel>();
        let row = library
            .get_diagram_list()
            .row_data(0)
            .ok_or("the library lists no design to exclude")?;
        library.invoke_toggle_planner_excluded(row.id);
        reach(
            "the library marks the design as excluded",
            Duration::from_secs(8),
            || {
                library
                    .get_diagram_list()
                    .row_data(0)
                    .is_some_and(|row| row.planner_excluded)
            },
        )?;
    }
    let window = open_ready_planner(app)?;
    let model = window.global::<RoughPlanModel>();
    match step {
        0 => {
            reach(
                "the planner lists the excluded design",
                Duration::from_secs(10),
                || model.get_excluded_count() > 0,
            )?;
            // The excluded designs and the losses are in the Plan Settings step.
            model.set_open_step(3);
            model.set_excluded_open(true);
            model.set_losses_open(true);
        }
        1 => {
            plan_block(2)?;
            model.invoke_select_result(0);
            model.invoke_toggle_keep(0);
            reach("the ticked result is counted", Duration::from_secs(5), || {
                model.get_keep_count() > 0
            })?;
            window
                .global::<pleochroma_cut::Zoning>()
                .set_colour_available(true);
        }
        2 => {
            plan_block(2)?;
            save_plan()?;
            // The list is read back from the library on a worker after the save.
            reach(
                "the saved plans list shows the plan",
                Duration::from_secs(10),
                || model.get_saved_plans().row_count() > 0,
            )?;
            let row = model
                .get_saved_plans()
                .row_data(0)
                .ok_or("the saved plans list is empty after the save")?;
            // `open_saved` takes the plan's database id, not its row.
            model.invoke_open_saved(row.id);
            reach(
                "the opened plan shows its banner",
                Duration::from_secs(15),
                || !model.get_loaded_banner().is_empty(),
            )?;
        }
        3 => {
            model.invoke_set_base(1);
            model.set_cyl_diameter("12".into());
            model.set_cyl_length("20".into());
            model.set_weighed_ct("2.5".into());
            model.invoke_base_field_committed();
            reach(
                "the weight check of the cylinder arrives",
                Duration::from_secs(10),
                || model.get_weight_check_level() != 0,
            )?;
            // Fit to Weight and the weighed carat are in the Rough step.
            model.set_open_step(0);
        }
        4 => super::planner_axis::axis_set(&model)?,
        5 => super::planner_axis::stone_locked(app, &model)?,
        _ => {}
    }
    pump(300);
    Ok(())
}

/// The pass of `PLANNER_STATES[index]`.
fn planner_pass(ctx: &mut Ctx<'_>, index: usize) {
    let profile: &Profile = ctx.profile;
    let step = u8::try_from(index).expect("the state list is far shorter than 256 entries");
    let mut prepare = |app: &mut HarnessApp| planner_prepare(app, profile, step);
    run_window(
        ctx,
        SecondaryWindow::RoughPlanner,
        PLANNER_STATES[index],
        false,
        &[],
        &mut prepare,
    );
}

// ---------------------------------------------------------------------------------------------
// Rough Color wizard
// ---------------------------------------------------------------------------------------------

/// The long jobs of the wizard, which no click pass starts.
pub(super) const DENY_ROUGH_COLOUR: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "prepare photos",
        "long job: loads and aligns eight backlit photos",
    ),
    deny(
        DenyMatch::Contains,
        "start fit",
        "long job: traces light through the stone for every view",
    ),
    deny(
        DenyMatch::Contains,
        "refine geometry",
        "long job: repeats the fit",
    ),
    deny(
        DenyMatch::Contains,
        "fit zone",
        "long job: fits a primitive to the marks",
    ),
    deny(
        DenyMatch::Contains,
        "suggest from the photos",
        "long job: looks for color boundaries in the photos",
    ),
    deny(
        DenyMatch::Contains,
        "export report",
        "writes a report and pictures to a folder",
    ),
];

/// Which hidden controls of a wizard step the state shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reveal {
    Nothing,
    /// A camera with a curves file and an LED backlight.
    CameraFileAndLed,
    /// A frosted skin with a fixed roughness.
    FrostedSkin,
    /// The prism primitive picked.
    PrismZone,
}

/// One state of the Rough Color wizard: its step (0-based) and what is shown on it.
#[derive(Clone, Copy)]
pub(super) struct WizardState {
    /// The piece prefix, which follows `window:`.
    pub piece: &'static str,
    pub label: &'static str,
    pub step: i32,
    pub reveal: Reveal,
    /// Whether a step is running, so the Cancel pill shows.
    pub busy: bool,
}

/// A state of the eight steps, none of them running.
const fn shown(label: &'static str, step: i32) -> WizardState {
    WizardState {
        piece: "rough-color",
        label,
        step,
        reveal: Reveal::Nothing,
        busy: false,
    }
}

/// A state that shows the hidden controls of a step.
const fn revealed(label: &'static str, step: i32, reveal: Reveal) -> WizardState {
    WizardState {
        piece: "reach-rough-color",
        label,
        step,
        reveal,
        busy: false,
    }
}

/// The wizard states, in the order their pieces are made.
const WIZARD_STATES: [WizardState; 12] = [
    shown("step 1, checklist", 0),
    shown("step 2, photos", 1),
    shown("step 3, calibration", 2),
    shown("step 4, masks", 3),
    shown("step 5, surfaces", 4),
    shown("step 6, fit with a zone", 5),
    shown("step 7, compare", 6),
    shown("step 8, accept", 7),
    WizardState {
        busy: true,
        ..shown("a step running", 0)
    },
    revealed(
        "calibration, camera file and LED backlight",
        2,
        Reveal::CameraFileAndLed,
    ),
    revealed("surfaces, frosted skin", 4, Reveal::FrostedSkin),
    revealed("fit, a zone selected", 5, Reveal::PrismZone),
];

/// Opens the wizard for the checklist or an isolated page of the click-through pass.
/// The calibration and fit states instead restore a photographed plan and use normal navigation.
fn rough_color_prepare(app: &HarnessApp, state: WizardState) -> Result<(), String> {
    use pleochroma_cut::ViewRow;
    use slint::{ModelRc, SharedString, VecModel};
    let strings = |items: &[&str]| -> ModelRc<SharedString> {
        ModelRc::new(VecModel::from(
            items
                .iter()
                .map(|item| SharedString::from(*item))
                .collect::<Vec<_>>(),
        ))
    };
    overlays::open_planner(app)?;
    pump(300);
    let planner =
        harness_support::rough_planner_window().ok_or("the Rough Planner window is not there")?;
    let w = if state.step == 0 && !state.busy {
        let name = put_two_camera_rigs(&planner)?;
        let wizard = open_rough_color(&planner)?;
        select_required_rig(&wizard, name)?;
        wizard
    } else {
        open_rough_color(&planner)?
    };
    rough_color::show_isolated_step(state.step)?;
    w.set_step_titles(strings(&[
        "Checklist",
        "Photos",
        "Calibration",
        "Masks",
        "Surfaces",
        "Fit",
        "Compare",
        "Accept",
    ]));
    w.set_step_ok(ModelRc::new(VecModel::from(vec![true; 8])));
    w.set_host_names(strings(&["Unknown", "Quartz"]));
    w.set_show_host_picker(true);
    w.set_shape_names(strings(&["Plane", "Sphere", "Box", "Prism"]));
    w.set_view_rows(ModelRc::new(VecModel::from(vec![
        ViewRow {
            name: "+X".into(),
            status: "found".into(),
            active: true,
        },
        ViewRow {
            name: "-X".into(),
            status: "found".into(),
            active: false,
        },
    ])));
    harness_support::queue_picker_cancel();
    harness_support::queue_picker_cancel();
    if state.reveal == Reveal::FrostedSkin {
        w.invoke_surface_selected(1);
    }
    if state.busy {
        w.set_busy(true);
        w.set_busy_text("Working...".into());
    }
    pump(300);
    Ok(())
}

/// The ready checklist needs a real saved rig. Other states open without this setup.
fn select_required_rig(wizard: &RoughColourWindow, name: &str) -> Result<(), String> {
    reach("both saved camera rigs appear in the wizard", Duration::from_secs(10), || {
        wizard.get_rig_names().row_count() >= 2
    })?;
    let index = wizard
        .get_rig_names()
        .iter()
        .position(|row| row.as_str() == name)
        .and_then(|index| i32::try_from(index).ok())
        .ok_or("the saved camera rig is missing")?;
    wizard.invoke_rig_selected(index);
    reach("the saved camera rig is selected", Duration::from_secs(10), || {
        wizard.get_rig_index() == index
    })
}

fn open_rough_color(planner: &RoughPlannerWindow) -> Result<RoughColourWindow, String> {
    planner.global::<Zoning>().invoke_open_rough_colour();
    if !overlays::wait_open(SecondaryWindow::RoughColor) {
        return Err("the Rough Color wizard did not open".to_owned());
    }
    harness_support::rough_color_window().ok_or_else(|| "the Rough Color wizard window is not there".to_owned())
}

/// Saves two real camera rigs before opening the checklist's rig control.
fn put_two_camera_rigs(planner: &RoughPlannerWindow) -> Result<&'static str, String> {
    const RIGS: [&str; 2] = ["Coverage Bench", "Coverage Side Bench"];
    planner.global::<RoughPlanModel>().invoke_locate_inclusion();
    if !overlays::wait_open(SecondaryWindow::Locate) {
        return Err("the Locate window did not open".to_owned());
    }
    let locate = harness_support::locate_window().ok_or("the Locate window is gone")?;
    locate.invoke_edit_rigs();
    if !overlays::wait_open(SecondaryWindow::Rig) {
        return Err("the Camera Rigs window did not open".to_owned());
    }
    let rig = harness_support::rig_window().ok_or("the Camera Rigs window is gone")?;
    for name in RIGS {
        if rig.get_rig_names().iter().any(|row| row.as_str() == name) {
            continue;
        }
        rig.invoke_new_rig();
        rig.set_name_text(name.into());
        rig.invoke_save_rig();
        reach("the new camera rig was saved", Duration::from_secs(10), || {
            rig.get_rig_names().iter().any(|row| row.as_str() == name)
        })?;
    }
    rig.invoke_close_window();
    locate.invoke_close_window();
    Ok(RIGS[0])
}

fn open_saved_color_sweep(app: &HarnessApp) -> Result<RoughColourWindow, String> {
    overlays::open_planner(app)?;
    let planner = harness_support::rough_planner_window().ok_or("the Rough Planner is gone")?;
    let model = planner.global::<RoughPlanModel>();
    reach("the color fixture plan is listed", Duration::from_secs(20), || {
        model.get_saved_plans().iter().any(|row| row.name.as_str() == rough_color_seed::plan_name())
    })?;
    let plan = model.get_saved_plans().iter()
        .find(|row| row.name.as_str() == rough_color_seed::plan_name())
        .ok_or("the color fixture plan disappeared")?;
    model.invoke_open_saved(plan.id);
    reach("the saved mesh and its rough color", Duration::from_secs(60), || {
        planner.global::<Zoning>().get_colour_available() && !model.get_mesh_busy() && model.get_locate_possible()
    })?;
    let wizard = open_rough_color(&planner)?;
    reach("the wizard has restored the prepared photos and fit", Duration::from_secs(60), || {
        rough_color::read().is_some_and(|reading| reading.fit_shown() && !reading.busy)
    })?;
    Ok(wizard)
}

fn calibration_or_zone_sweep(
    app: &HarnessApp,
    state: WizardState,
    photos: &[(PathBuf, PathBuf)],
) -> Result<(), String> {
    let wizard = open_saved_color_sweep(app)?;
    harness_support::prime_rough_color_wizard(photos)?;
    wizard.invoke_go_step(state.step);
    reach("the wizard opens the requested working step", Duration::from_secs(10), || {
        wizard.get_step() == state.step
    })?;
    match state.reveal {
        Reveal::CameraFileAndLed => {
            wizard.invoke_camera_selected(1);
            wizard.invoke_backlight_selected(1);
            reach("the camera file and LED controls are enabled", Duration::from_secs(10), || {
                wizard.get_step() == state.step
                    && wizard.get_camera_index() == 1
                    && wizard.get_backlight_index() == 1
                    && wizard.get_led_names().row_count() > 1
            })?;
        }
        Reveal::PrismZone => prepare_prism_zone(&wizard)?,
        Reveal::Nothing if state.step == 5 => host_species::check(&wizard)?,
        Reveal::Nothing | Reveal::FrostedSkin => {}
    }
    harness_support::queue_picker_cancel();
    harness_support::queue_picker_cancel();
    Ok(())
}

fn prepare_prism_zone(wizard: &RoughColourWindow) -> Result<(), String> {
    let before = rough_color::zone_count().ok_or("the wizard closed before adding a prism")?;
    let add = Control::named("Prism").inside_component("ZoneEditor");
    let press = press_wizard_control(wizard, |view| add.find_all(view).into_iter().next())?
        .drives(concat!(stringify!(RoughColourWindow), ".add_zone"));
    let row = format!("Zone {before}: Prism");
    let added = reach("the wizard adds and selects a real prism", Duration::from_secs(10), || {
        rough_color::zone_count() == Some(before + 1)
            && wizard.get_zone_rows().row_data(before).is_some_and(|item| item.selected && item.title == row)
            && wizard.get_param_rows().iter().any(|param| param.name == "Sides" && param.value == "3")
    });
    press.judge(added.is_ok());
    added?;
    let primitive = choose_wizard_combo(
        wizard, "Primitive to Fit", "Prism", wizard.get_mark_kind_index(), 3,
    )?;
    let exposed = reach("the prism-side field is mounted", Duration::from_secs(10), || {
        wizard.get_mark_kind_index() == 3 && wizard.get_prism_sides_index() == 0
    });
    primitive.judge(exposed.is_ok());
    exposed
}

fn prepared_step_pass(ctx: &mut Ctx<'_>, state: WizardState) {
    let photos: Vec<_> = (0..2).map(|view| {
        (ctx.scratch_file(&format!("coverage-stone-{view}.png")),
         ctx.scratch_file(&format!("coverage-white-{view}.png")))
    }).collect();
    for (stone, white) in &photos {
        let written = image::RgbImage::from_pixel(80, 60, image::Rgb([80, 60, 90])).save(stone)
            .and_then(|()| image::RgbImage::from_pixel(80, 60, image::Rgb([200, 200, 200])).save(white));
        if let Err(why) = written {
            ctx.expect(false, "wizard-source-photos", why.to_string());
            return;
        }
    }
    let profile = ctx.profile;
    let seed = ctx.seed.clone();
    let mut prepare = |app: &mut HarnessApp| {
        app.relaunch_with(profile, &seed, |profile| {
            seed_library(profile, &library_designs())?;
            rough_color_seed::seed(profile).map(|_| ())
        })?;
        calibration_or_zone_sweep(app, state, &photos)
    };
    run_window(ctx, SecondaryWindow::RoughColor, state.label, false,
        DENY_ROUGH_COLOUR, &mut prepare);
}

/// The pass of one wizard state.
pub(super) fn rough_color_pass(ctx: &mut Ctx<'_>, state: WizardState) {
    if matches!(state.step, 2 | 5) {
        prepared_step_pass(ctx, state);
        return;
    }
    let mut prepare = |app: &mut HarnessApp| rough_color_prepare(app, state);
    run_window(
        ctx,
        SecondaryWindow::RoughColor,
        state.label,
        true,
        DENY_ROUGH_COLOUR,
        &mut prepare,
    );
}
