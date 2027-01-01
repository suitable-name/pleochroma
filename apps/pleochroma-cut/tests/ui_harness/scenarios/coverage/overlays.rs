//! Click-through passes over the overlays, panels and secondary windows that no other scenario
//! reaches (`coverage` gate: elements).
//!
//! Proves: in each state of `overlay_states.rs` (and in the Help, Compare, Rough Planner, Locate,
//! Rig and Rough Color windows) every enabled button, tab and check box inside the overlay is
//! pressed once by the smoke engine, and every text field, slider, number box and combo box is
//! touched: a field is set to the value it holds, a slider is stepped up and back, a combo box to
//! its next entry and back, which fires the real change callbacks. Opening a state and touching
//! its fields may not panic, open a file dialog or show a warning or error; a state lists the
//! messages it shows on purpose (`State.expects`). A press may not panic or show an error other
//! than those. A press that opens a file dialog is
//! cancelled and noted. `coverage_export_menu` presses the File menu's four export items with a queued
//! picker answer and looks for the file each one writes; `coverage_export_toolbar_menu` presses the
//! rows of the picture toolbar's Export menu and checks the window, panel or file each one
//! reaches.
//!
//! The engine is [`smoke::run`] with a host limited to the overlay's component: a restore
//! relaunches the app, rebuilds the base (library, template design, edited design) and reopens the
//! overlay, so a press that closes it costs one relaunch.

use super::{
    super::{
        Piece, dialogs,
        editor::{Card, template_design, try_template},
        existing_install, first_run,
    },
    overlay_states::{
        Base, Scope, State, design_dialog_states, design_panel_states, edit_tab,
        library_states, open_with, startup_states, welcome_states,
    },
    state_pieces,
};
use crate::support::{
    Control, Ctx, HarnessApp, Leftovers, Profile, SecondaryWindow, SettingsSeed,
    SweepOptions, WindowView,
    app::{pump, wait_until},
    driving, library_designs, reach, relaunch_on_designs,
    smoke::{self, DenyField, DenyMatch, DenyRule, SmokeHost, pleochroma_smoke},
    sweep_options,
    waits::WORKER,
};
use pleochroma_cut::{
    BodyColorEditorModel, ExportModel, LibraryModel, RenderJobsModel, RetargetModel,
    RoughPlanModel, TiltModel, ViewportModel, harness_routes::control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use uiprobe::{AccessibleRole, report::Report};

pub(super) mod passes;

/// Logical size of the main window during the overlay passes. Slint's `is_visible` is clip-aware:
/// a control scrolled out of a `ScrollView` (an inspector tab, a dialog) is not enumerated, so
/// the window is made tall enough that dialogs and panels show their whole content. The testing
/// backend has no screen to exceed.
pub(super) const TALL: (u32, u32) = (1366, 3200);
/// Height given to the secondary windows for the same reason (their width stays at the default).
pub(super) const TALL_HEIGHT: f32 = 3000.0;

/// The pieces of this file: one `overlay:<group>:<state>` piece per overlay state, the Export
/// menu, and one `window:<name>` piece per secondary-window pass.
pub fn pieces() -> Vec<Piece> {
    let mut all = Vec::new();
    all.extend(state_pieces("app", existing_install, startup_states));
    all.extend(state_pieces("library", existing_install, library_states));
    all.extend(state_pieces(
        "design-dialogs",
        existing_install,
        design_dialog_states,
    ));
    all.extend(state_pieces(
        "design-panels",
        existing_install,
        design_panel_states,
    ));
    all.extend(state_pieces("welcome", first_run, welcome_states));
    all.push(Piece::new(
        "coverage_export_menu",
        existing_install,
        export_menu,
    ));
    all.push(Piece::new(
        "coverage_export_toolbar_menu",
        existing_install,
        export_toolbar_menu,
    ));
    // One piece per secondary-window pass.
    let passes: [super::Pass; 6] = [
        ("help", passes::help_pass),
        ("help-after-back", passes::help_back_pass),
        ("compare", passes::compare_pass),
        ("planner", passes::planner_pass),
        ("locate", passes::locate_pass),
        ("rig", passes::rig_pass),
    ];
    for (name, pass) in passes {
        all.push(Piece::new(format!("window:{name}"), existing_install, pass));
    }
    all.push(Piece::new(
        "coverage_rough_colour_window",
        existing_install,
        passes::rough_colour_window,
    ));
    all
}

// ---------------------------------------------------------------------------------------------
// Fields
// ---------------------------------------------------------------------------------------------

/// Touches enabled fields in the current overlay or secondary window.
pub(super) fn touch_fields(
    scope: &dyn Fn() -> Option<WindowView>,
    whole: &WindowView,
    window: &slint::Window,
    deny: &[DenyRule],
    admit: &dyn Fn(&Control) -> bool,
) -> (usize, Vec<String>) {
    touch_fields_with_deferred(scope, whole, window, deny, admit, None)
}

fn touch_fields_with_deferred(
    scope: &dyn Fn() -> Option<WindowView>,
    whole: &WindowView,
    window: &slint::Window,
    deny: &[DenyRule],
    admit: &dyn Fn(&Control) -> bool,
    deferred_key: Option<&str>,
) -> (usize, Vec<String>) {
    let outcome = driving::touch_scoped_fields(
        whole,
        window,
        scope,
        &|control| {
            admit(control) && (control.role != AccessibleRole::Combobox || !left_alone(deny, control))
        },
        deferred_key,
    );
    pump(150);
    outcome
}

/// Whether a rule names `control`, compared as the smoke engine compares.
pub(super) fn left_alone(rules: &[DenyRule], control: &Control) -> bool {
    rules.iter().any(|rule| {
        let text = match rule.field {
            DenyField::Label => &control.label,
            DenyField::Id => &control.id,
        }
        .to_lowercase();
        let pattern = rule.pattern.to_lowercase();
        match rule.mode {
            DenyMatch::Exact => text == pattern,
            DenyMatch::StartsWith => text.starts_with(&pattern),
            DenyMatch::Contains => text.contains(&pattern),
        }
    })
}

// ---------------------------------------------------------------------------------------------
// The main-window host
// ---------------------------------------------------------------------------------------------

/// Builds the state's base on a freshly relaunched app.
pub(super) fn launch_base(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
    base: Base,
) -> Result<(), String> {
    if base == Base::Library {
        return launch_library(app, profile, seed);
    }
    app.relaunch(profile, seed)?;
    if matches!(base, Base::Design | Base::Edited) {
        try_template(app, Card::First)
            .map_err(|why| format!("no template design could be created: {why}"))?;
        if base == Base::Edited && !dialogs::nudge_first_tier(app.ui()) {
            return Err("tier 0 could not be edited".to_owned());
        }
        // A design that lands in the editor shows the Design place on its Tiers tab (one
        // event-loop turn after Create). The states are written against that page, so the base
        // settles there whatever the app showed before; a state that wants another tab asks for
        // it itself.
        pump(100);
        edit_tab(app);
    }
    Ok(())
}

/// Waits for real catalogue measurements with room for every filter's keyboard step.
pub(super) fn live_filter_ranges(app: &HarnessApp) -> Result<(), String> {
    let model = app.ui().global::<LibraryModel>();
    reach("the library publishes nondegenerate filter ranges", WORKER, || {
        model.get_diagram_list().row_count() >= 2
            && !model.get_searching()
            && model.get_ri_bounds_max() - model.get_ri_bounds_min() > 0.01
            && model.get_lw_bounds_max() - model.get_lw_bounds_min() > 0.01
            && model.get_volume_bounds_max() - model.get_volume_bounds_min() > 0.001
            && model.get_facets_bounds_max() - model.get_facets_bounds_min() > 1.0
    })
}

/// The library with the fixture designs, the first one selected and open.
///
/// What the shutdown before it found wrong is reported by the next health check.
pub(super) fn launch_library(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
) -> Result<(), String> {
    relaunch_on_designs(app, profile, seed, &library_designs())?;
    let ui = app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let first = library
        .get_diagram_list()
        .row_data(0)
        .ok_or("the library lists no design")?
        .id;
    library.invoke_select_diagram(first);
    reach("the first design is selected", WORKER, || {
        library.get_selected_entry_id() == first
    })?;
    // A selection that rests opens its design for editing: the state settles after it landed.
    super::setups::wait_click_open(&ui)?;
    dialogs::close_preview_offer(app)
}

/// The subtree view of the component `name` (the element that IS it or INHERITS it: an inlined
/// component reports its root's base type first and its own name among the bases, so an exact
/// type-name match misses it), when it is showing and holds controls. `None` for a component that
/// lives in a `PopupWindow` (the popup's content is a separate item tree with no element the
/// query can root at) and for one that is not open.
pub(super) fn find_scope(app: &HarnessApp, name: &str) -> Option<WindowView> {
    let full = app.main_view();
    let root = full
        .root
        .query_descendants()
        .match_inherits(name)
        .find_first()?;
    let view = WindowView::subtree(&format!("MainWindow/{name}"), root, full.size);
    (!view.controls().is_empty()).then_some(view)
}

/// How many controls of each key the main window shows.
fn key_counts(view: &WindowView) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for control in view.controls() {
        *counts.entry(control.key()).or_insert(0) += 1;
    }
    counts
}

/// Waits until the background work that touching a field starts has ended: the engine reads the
/// controls' enabled state right after it.
fn field_work_ended(app: &HarnessApp) -> Result<(), String> {
    // A touched color slider starts a background match; "Apply Color" is disabled while it runs.
    let colour = app.ui().global::<BodyColorEditorModel>();
    reach(
        "the color match after the field visit has ended",
        Duration::from_secs(30),
        || !colour.get_busy(),
    )?;
    // Likewise a touched Retarget field restarts the change's check (validity 1 while it runs,
    // plus a 120 ms debounce before it starts), and Apply is dimmed until it ends.
    let retarget = app.ui().global::<RetargetModel>();
    if retarget.get_is_open() {
        pump(250);
        reach(
            "the Retarget check after the field visit has ended",
            Duration::from_secs(20),
            || retarget.get_validity_state() != 1 && !retarget.get_is_busy(),
        )?;
    }
    pump(100);
    Ok(())
}

/// [`SmokeHost`] for one overlay state: restore = relaunch, base, open route, fields (once).
///
/// The difference-based overlay scopes restrict the main window by the controls
/// the opener added. An explicit menu uses only the top native popup's subtree.
struct OverlayHost<'a> {
    app: &'a mut HarnessApp,
    profile: &'a Profile,
    seed: &'a SettingsSeed,
    state: &'a State,
    report: &'a mut Report,
    leftovers: Leftovers,
    fields_done: bool,
    admitted: Option<HashSet<String>>,
}

impl OverlayHost<'_> {
    fn admits_control(&self, control: &Control) -> bool {
        self.admitted
            .as_ref()
            .is_none_or(|keys| keys.contains(&control.key()))
    }

    fn open_state(&mut self) -> Result<(), String> {
        self.leftovers.begin();
        let launched = launch_base(self.app, self.profile, self.seed, self.state.base);
        self.leftovers
            .report(self.app, self.report, "before the state was opened");
        launched?;
        self.app.set_size(TALL.0, TALL.1);
        let before = key_counts(&self.app.main_view());
        let opened = (self.state.open)(self.app)
            .map_err(|why| format!("the state {:?} was not reached: {why}", self.state.name));
        pump(300);
        self.leftovers.report(self.app, self.report, "opening");
        opened?;
        self.admitted = None;
        if let Scope::Menu(title) = self.state.scope {
            self.menu_view(title)?;
            return Ok(());
        }
        let shown = matches!(
            self.state.scope,
            Scope::Component(name) if find_scope(self.app, name).is_some()
        );
        let added: HashSet<String> = key_counts(&self.app.main_view())
            .into_iter()
            .filter(|(key, count)| *count > before.get(key).copied().unwrap_or(0))
            .map(|(key, _)| key)
            .collect();
        if let Some(why) = self
            .state
            .scope
            .problem(self.state.name, shown, added.len())
        {
            return Err(why);
        }
        if matches!(self.state.scope, Scope::Popup(_)) {
            self.admitted = Some(added);
        }
        Ok(())
    }

    fn menu_view(&self, title: &str) -> Result<WindowView, String> {
        driving::top_menu_scope(&self.app.main_view(), self.app.ui().window(), title)
            .map_err(|why| format!("the state {:?}: {why}", self.state.name))
    }

    fn touch_overlay_fields(&mut self, deferred_key: Option<&str>) -> Result<(), String> {
        let whole = self.app.main_view();
        let (touched, problems) = touch_fields_with_deferred(
            &|| self.views().into_iter().next(),
            &whole,
            self.app.ui().window(),
            self.state.deny,
            &|c| self.admits_control(c),
            deferred_key,
        );
        println!(
            "ui-harness:   overlay {}: {touched} field(s) touched",
            self.state.name
        );
        let label = self.state.name;
        crate::support::effects::report_field_problems(self.report, label, problems);
        let settled = field_work_ended(self.app);
        // Read after the waits, so what the background work of a touched field says counts.
        self.leftovers
            .report(self.app, self.report, "touching the fields");
        settled
    }

    fn material_template_key(&self) -> Result<Option<String>, String> {
        if !matches!(self.state.scope, Scope::Component("MaterialEditorDialog")) {
            return Ok(None);
        }
        let view = self.views().into_iter().next().ok_or("the material editor scope is absent")?;
        let selector = control::Control::named("Preset Template")
            .role(AccessibleRole::Combobox)
            .inside_component("MaterialTemplateSelector");
        let matches = selector.find_all(&view);
        let controls = view.controls();
        match matches.as_slice() {
            [] if controls.iter().any(|control| {
                control.enabled && control.role == AccessibleRole::Combobox
                    && control.label == selector.label()
            }) => Err("the enabled material template field has no identifiable selector scope".to_owned()),
            [] => Ok(None),
            [handle] => {
                let key = Control::from_handle(handle.clone())
                    .ok_or("the material template does not expose a field")?.key();
                if controls.iter().filter(|control| control.key() == key).count() != 1 {
                    return Err("the material template field key is ambiguous in its editor".to_owned());
                }
                Ok(Some(key))
            }
            _ => Err("more than one material template selector is mounted".to_owned()),
        }
    }
}

impl SmokeHost for OverlayHost<'_> {
    fn restore(&mut self) -> Result<Vec<WindowView>, String> {
        self.open_state()?;
        if !self.fields_done {
            self.fields_done = true;
            let deferred_key = self.material_template_key()?;
            self.touch_overlay_fields(deferred_key.as_deref())?;
            if deferred_key.is_some() {
                // Template picks overwrite the draft. Returning the selector to Custom keeps
                // those optics, so rebuild the prescribed state before pressing its buttons.
                self.open_state()?;
            }
        }
        if let Scope::Menu(title) = self.state.scope {
            return self.menu_view(title).map(|view| vec![view]);
        }
        Ok(self.views())
    }

    fn views(&self) -> Vec<WindowView> {
        match self.state.scope {
            // A component that a press closed has no view: the engine restores.
            Scope::Component(name) => find_scope(self.app, name).into_iter().collect(),
            Scope::Window | Scope::Popup(_) => vec![self.app.main_view()],
            Scope::Menu(title) => self.menu_view(title).into_iter().collect(),
        }
    }

    fn admits(&self, control: &Control) -> bool {
        smoke::engine_presses(control) && self.admits_control(control)
    }

    fn notice(&mut self) -> Option<(String, String)> {
        let told = self.app.error_notice(&[])?;
        // What the state shows on purpose also answers a press made in it.
        if self.state.expects.iter().any(|start| told.1.starts_with(start)) {
            self.app.clear_notice();
            return None;
        }
        Some(told)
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

/// One pass per state.
pub(in crate::scenarios) fn run_states(ctx: &mut Ctx<'_>, states: &[State]) -> usize {
    let mut activated = 0;
    for state in states {
        let mut config = pleochroma_smoke(format!("overlay: {}", state.name));
        config.deny = smoke::deny_rules(smoke::COMMON_DENY);
        config.extra_deny = state.deny.to_vec();
        // A pass over one component presses what its scope or its popup holds; the popup's own
        // surface must not hide it.
        config.skip_blocked = matches!(state.scope, Scope::Window);
        config.scope_may_close = true;
        let before = ctx.report.len();
        let outcome = {
            let mut host = OverlayHost {
                app: &mut *ctx.app,
                profile: ctx.profile,
                seed: &ctx.seed,
                state,
                report: &mut *ctx.report,
                leftovers: Leftovers::new(state.name, state.expects, &ctx.private_words),
                fields_done: false,
                admitted: None,
            };
            smoke::run(&mut host, &config)
        };
        smoke::finish_pass(ctx, &config.state, &outcome, before);
        activated += outcome.activated;
        if ctx.app.is_open() {
            ctx.check_health(&config.state);
        } else {
            ctx.check_process(&config.state);
        }
    }
    activated
}

// ---------------------------------------------------------------------------------------------
// The Export split button
// ---------------------------------------------------------------------------------------------

/// Exports run a save-time solve, the HTML sheet's four 1600 x 1257 renderings and the
/// catalogue measurement; under coverage instrumentation that can exceed ten seconds.
const EXPORT_WRITE_WAIT: Duration = Duration::from_secs(60);

/// Waits for the export at `path` and reads it back as a file of its kind. A missing, empty or
/// malformed output is a finding, not a note. An export is published in one step, so a file that
/// can be seen is complete. `false` with the finding.
fn export_written(
    ctx: &mut Ctx<'_>,
    scenario: &str,
    label: &str,
    extension: &str,
    path: &std::path::Path,
) -> bool {
    let written = wait_until(EXPORT_WRITE_WAIT, || {
        std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0)
    });
    let problem = if written {
        std::fs::read(path).map_or_else(
            |e| Some(format!("the file cannot be read: {e}")),
            |bytes| crate::support::effects::export_problem(extension, &bytes),
        )
    } else {
        Some(format!("no non-empty file at {}", path.display()))
    };
    if let Some(problem) = &problem {
        crate::support::effects::failure(&format!("{scenario}: {label} export"));
        ctx.report.add_simple(
            "MainWindow",
            "export-output",
            format!("{scenario}: {label}: {problem}"),
        );
    }
    problem.is_none()
}

/// Opens the File menu of the editor's command bar and presses its four export items, each with a
/// queued answer for the file dialog (a path in the profile's scratch folder). Proves the menu
/// opens and each item reaches its writer, and that the chosen file holds a parsable export (a
/// missing or malformed file is an `export-output` finding).
///
/// The picture toolbar's Export menu is `coverage_export_toolbar_menu`, below.
fn export_menu(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    edit_tab(ctx.app);
    let items = [
        ("Export Cutting Sheet (HTML)...", "html"),
        ("Export Cutting Sheet (PDF)...", "pdf"),
        ("Export Diagram (PNG)...", "png"),
        ("Export as Gem Cut Studio (.gcs)...", "gcs"),
    ];
    for (label, extension) in items {
        let path = ctx.scratch_file(&format!("harness_export.{extension}"));
        let _ = std::fs::remove_file(&path);
        harness_support::queue_picker_path(path.clone());
        // A menu row is a `KitMenuItem`, the button a `BarButton`.
        let pressed = open_with(ctx.app, control::Control::named("File").kind("BarButton"), label)
            .and_then(|()| driving::press(ctx.app, control::Control::named(label).kind("KitMenuItem")));
        match pressed {
            Ok(credit) => {
                let written =
                    export_written(ctx, "coverage_export_menu", label, extension, &path);
                credit.judge(written);
            }
            Err(why) => {
                ctx.expect(false, "export-menu-item", format!("{label:?}: {why}"));
            }
        }
        harness_support::clear_picker_answers();
        ctx.check_health(label);
    }
}

/// Opens the picture toolbar's Export menu with the Export button and waits until it shows.
fn open_toolbar_export_menu(app: &HarnessApp) -> Result<(), String> {
    let button = control::Control::named("Export");
    let credit = driving::press(app, button.kind("ExportButton"))
        .or_else(|_| driving::press(app, button))?;
    let shown = reach("the Export menu is open", WORKER, || {
        app.main_view().has("Export Menu")
    });
    credit.judge(shown.is_ok());
    shown
}

/// The picture toolbar's Export menu: the Export button opens it, and each of its four rows
/// ("Picture...", "Tilt Video...", "Cutting Sheet (PDF)...", "Render Jobs...") reaches what the
/// Files & Downloads buttons and the File menu reach. The Cutting Sheet row gets a queued answer
/// for the file dialog like the File menu's items in [`export_menu`]; the others open a window or
/// a panel, which the piece closes again.
fn export_toolbar_menu(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    // The cutting sheet row is enabled only while the editor's own design is on the picture.
    let owned = wait_until(Duration::from_secs(30), || {
        ui.global::<ViewportModel>().get_view_owner() == 1
    });
    ctx.expect(
        owned,
        "export-toolbar-menu-owner",
        "the template design did not become the picture's owner (ViewportModel.view_owner 1)",
    );
    let export = ui.global::<ExportModel>();
    let tilt = ui.global::<TiltModel>();
    let jobs = ui.global::<RenderJobsModel>();
    let rows = [
        "Picture...",
        "Tilt Video...",
        "Cutting Sheet (PDF)...",
        "Render Jobs...",
    ];
    for label in rows {
        if let Err(why) = open_toolbar_export_menu(ctx.app) {
            ctx.expect(false, "export-toolbar-menu-opens", why);
            break;
        }
        let path = ctx.scratch_file("harness_toolbar_cutting_sheet.pdf");
        if label.starts_with("Cutting Sheet") {
            let _ = std::fs::remove_file(&path);
            harness_support::queue_picker_path(path.clone());
        }
        let credit = match driving::press(ctx.app, control::Control::named(label)) {
            Ok(credit) => credit,
            Err(why) => {
                ctx.expect(false, "export-toolbar-menu-row", why);
                continue;
            }
        };
        let reached = match label {
            "Picture..." => {
                let on = wait_until(Duration::from_secs(5), || export.get_is_open());
                export.set_is_open(false);
                on
            }
            "Tilt Video..." => {
                let on = wait_until(Duration::from_secs(5), || tilt.get_dialog_open());
                if tilt.get_dialog_open() {
                    tilt.invoke_toggle_dialog();
                }
                on
            }
            "Render Jobs..." => {
                let on = wait_until(Duration::from_secs(5), || jobs.get_panel_open());
                jobs.set_panel_open(false);
                on
            }
            _ => {
                // The sheet is written beside the chosen name when the item names its own file.
                export_written(ctx, "coverage_export_toolbar_menu", label, "pdf", &path)
            }
        };
        credit.judge(reached);
        ctx.expect(
            reached,
            "export-toolbar-menu-effect",
            format!("the Export Menu row {label:?} did not reach its window or panel"),
        );
        pump(100);
        harness_support::clear_picker_answers();
        ctx.check_health(label);
    }
}

// ---------------------------------------------------------------------------------------------
// Secondary windows
// ---------------------------------------------------------------------------------------------

/// The view of `which` when it is open.
pub(super) fn secondary_view(which: SecondaryWindow) -> Option<WindowView> {
    which.shown_window().map(|shown| shown.view)
}

/// Waits (real time, 10 s) until `which` is open.
pub(super) fn wait_open(which: SecondaryWindow) -> bool {
    wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(which)
    })
}

/// Makes `which` tall (default width kept) so its scroll areas show all their content, then lets
/// the layout settle. Does nothing when the window is not open.
pub(in crate::scenarios) fn grow(which: SecondaryWindow) {
    if let Some(shown) = which.shown_window() {
        let window = shown.window();
        let width = window.size().width as f32 / window.scale_factor().max(1.0);
        window.set_size(slint::LogicalSize::new(width, TALL_HEIGHT));
    }
    pump(100);
}

/// Opens the Rough Planner from the main window and waits until it shows.
pub(in crate::scenarios) fn open_planner(app: &HarnessApp) -> Result<(), String> {
    app.ui().global::<RoughPlanModel>().invoke_open();
    if wait_open(SecondaryWindow::RoughPlanner) {
        Ok(())
    } else {
        Err("the Rough Planner did not open".to_owned())
    }
}

// The secondary-window passes (Help, Compare, Rough Planner, Locate, Rig, Rough Color wizard) are in `passes`.
