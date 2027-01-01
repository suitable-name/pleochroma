//! Screenshot harness for `pleochroma-cut` (custom `main`, `harness = false`): rewrites the UI
//! screenshots in the workspace's `assets` folder from the real application.
//!
//! It drives the real `MainWindow` with all its Rust wiring on Slint's testing backend with the
//! software renderer, inside a throw-away profile (the same isolation as the `ui_harness` target:
//! the settings file and the design library are in the profile, never the owner's), and saves one
//! PNG per scenario. One scenario is one screenshot and is named after the file stem; the app is
//! relaunched on a fresh copy of the library before each one.
//!
//! Run (the library is required: the shots photograph the owner's real catalogue; a snapshot
//! is taken into the throw-away profile; the file itself is opened read-only for it and never
//! written):
//!
//! ```text
//! PLEOCHROMA_HARNESS_LIBRARY=C:\path\to\facet_diagrams.sqlite cargo ui-screens
//! PLEOCHROMA_HARNESS_LIBRARY=... cargo ui-screens -- main cad   (only these shots)
//! ```
//!
//! To verify specific shots in isolation from a terminal in the workspace:
//!
//! ```sh
//! PLEOCHROMA_HARNESS_LIBRARY=/absolute/path/to/facet_diagrams.sqlite \
//!   cargo test -p pleochroma-cut --features=ui-harness,gpu --profile quick-release \
//!     --test ui_screens -- --verify main look_figures_card_640
//! ```
//!
//! Verification uses exact registered shot IDs, takes a private library snapshot and runs
//! each shot serially. A skipped or incomplete shot fails the run. Its pictures and reports go
//! into a fresh directory under `target/capture-verification/ui-screens`. Ordinary runs publish
//! to the configured screenshot destination.
//!
//! The alias builds with the `gpu` feature.
//!
//! Arguments that do not start with `-` select shots by name substring. Without the library the
//! run aborts. The run needs Slint debug info (the `cargo ui-screens` alias sets it).
//!
//! With `PLEOCHROMA_SCREENS_LOOK=1` the run takes the pictures of `look_shots::LOOK_SHOTS`
//! instead, surfaces to look at by eye, and writes them to the workspace's `work/screens/desktop`.
//!
//! Environment variables:
//!
//! - `PLEOCHROMA_HARNESS_LIBRARY`: the `facet_diagrams.sqlite` to photograph (required).
//! - `PLEOCHROMA_SCREENS_OUT`: the output folder (default `<manifest>/../../assets`, resolved
//!   before the profile moves the working directory).
//! - `PLEOCHROMA_SCREENS_SPP`: the sample count a live render must reach (default 1024, a power
//!   of two from 8 to 1024).
//! - `PLEOCHROMA_SCREENS_RENDER_TIMEOUT`: how many seconds long work (a render, a comparison,
//!   the pictures of the paths) may stand still, default 120. A shot whose state is not reached
//!   is refused: the old file stays, the report has a finding `shot` and the run fails.
//! - `PLEOCHROMA_SCREENS_REMOTE`: a `settings.toml` (the owner's own) whose `[settings.remote]`
//!   the live renders use, with Live Compute on Local + Remote. Only that table is copied, under
//!   the neutral label "Render Server"; the owner's label and the hosts of all saved addresses join
//!   the private words. The shots that show the remote choices themselves (`parameters_render`, `design_render`,
//!   `emerald_export_settings_4k`, `tilt_performance_export`, `remote_coordinator`) stay local.
//!   An unusable file, or a remote that does not accept a connection on any of them within three seconds, is
//!   said once and the run renders locally.
//!
//! Only the PNG files named below are written, and only when their shot succeeded: a shot whose
//! steps fail leaves the old file in place and reports a finding `shot` with the reason. No file
//! is ever deleted or renamed. Every written file is announced with the folder it was written
//! to, relative to the workspace. The report is in `target/ui-screens/report.md`.
//!
//! The shots are the entries of `SHOTS` below, one PNG each, named by the file stem.
//!
//! There is one place for the stone, the Design place, with one side panel of four tabs (Tiers,
//! Stone, Lighting, Render). A click on a library row opens that design for editing after a
//! short rest, so a shot of a selected library design shows it as the editor's design;
//! `nav::Sc::show_view_only` makes the picture show a library row instead (the open design holds
//! it back with unsaved changes).
//!
//! Not reproducible by the harness (left alone): `web_ui.png`, `web_ui_mobile.png` (the web app),
//! `hybrid_remote_rendering.png` (several machines), the cutting sheet's Orientation block (the
//! sheet is an exported HTML file, not a window), the Rough Color wizard (it needs a scanned
//! mesh rough and eight rig photos), `settings_1.png` and `settings_2.png` (the `parameters_*`
//! shots replace them), and the `retarget_dialog_2.png`, `retarget_dialog_3.png`,
//! `retarget_gear.png` and `retarget_gear_3.png` files, which no shot writes.
//!
//! Privacy: no shot may show a path with the user's name. The profile lives under the user's
//! temp folder, so the Export dialog's Output Location and the Preferences dialog's path cache
//! folder are set to neutral texts before their shots, and every shot's visible labels, values
//! and placeholders are scanned for the user's name and for profile path fragments; a hit fails
//! the shot instead of writing it. The copy of the library holds the designs with their pictures
//! and figures, and nothing the owner saved for himself: no jobs, plans, variants, materials,
//! tags or marks. They must not satisfy a wait, take a click or appear in a picture.
//!
//! Look: the software renderer draws with the system fonts and draws no window frame, so a shot
//! shows the window content only. Every window is captured at scale 2.0. The main window is
//! 1920 x 1152 logical pixels, 640 x 480 in the `_640` shots and 1440 x 900 in the `paths_*`
//! shots. The secondary windows have the size named in their shot file.

macro_rules! shot_list {
    ($(($name:literal, $callback:path $(,)?)),* $(,)?) => {
        [$(crate::ShotSpec::new($name, stringify!($callback), $callback)),*]
    };
}

mod axis_shots;
mod color_shots;
mod config;
mod design_shots;
mod dialog_shots;
mod editor_shots;
mod explore_shots;
mod frame;
mod job_shots;
mod kit;
mod library_shots;
mod look_paths;
mod look_shots;
mod manual_shots;
mod nav;
mod optical_poses;
mod paths_real;
mod physics_shots;
mod ri_shots;
mod verification;
mod window_shots;

use config::{Config, MISSING_LIBRARY};
use kit::Sc;
use pleochroma_cut::harness_kit as support;
use pleochroma_cut_test_support::{
    capture_verification::{Target, Verification},
    screens_gate,
};
use std::{
    cell::{Cell, RefCell},
    process::ExitCode,
    rc::Rc,
};
use support::{
    Ctx, HarnessApp, ScenarioEnd,
    privacy::{owner_homes, scrub_report},
    profile::print_shutdown_summary,
    run::{ScenarioSetup, run_scenario},
};
use uiprobe::{
    Harness, Jobs,
    backend::{Renderer, require_debug_info},
    profile::{Profile as HarnessProfile, request_abort},
    report::{Finding, Format},
    screenshot::Shot,
};

/// The app, shared by the scenario closures and the teardown (one UI thread).
type SharedApp = Rc<RefCell<HarnessApp>>;

/// A shot: drives the app (already on the library copy) to its state and captures it.
type ShotFn = fn(&mut Sc<'_, '_>) -> Result<Shot, String>;
type ShotSpec = verification::RegisteredShot<ShotFn>;

/// Every shot, in the order it is taken: the file stem and the function that makes it.
const SHOTS: &[ShotSpec] = &shot_list![
    ("main", library_shots::main_window),
    ("solid_rendering", library_shots::solid_rendering),
    ("cutting_instructions", library_shots::cutting_instructions),
    ("tilt_performance", library_shots::tilt_performance),
    (
        "tilt_performance_export",
        library_shots::tilt_performance_export,
    ),
    ("tilt_performance_cad", library_shots::tilt_performance_cad),
    (
        "emerald_export_settings_4k",
        library_shots::emerald_export_settings_4k,
    ),
    ("cad", editor_shots::cad),
    ("cad_solved_diagram", editor_shots::cad_solved_diagram),
    ("diagram_view", editor_shots::diagram_view),
    ("diagram_view_detail", editor_shots::diagram_view_detail),
    ("retarget_dialog", editor_shots::retarget_dialog),
    ("retarget_dialog_1", editor_shots::retarget_dialog_1),
    ("retarget_dialog_ray", editor_shots::retarget_dialog_ray),
    ("retarget_gear_2", editor_shots::retarget_gear_2),
    ("retarget_merge", editor_shots::retarget_merge),
    ("optimizer_1", editor_shots::optimizer_1),
    ("optimizer_2", editor_shots::optimizer_2),
    ("optimizer_tune", editor_shots::optimizer_tune),
    ("optimizer__compare_1", window_shots::compare_1),
    ("optimizer__compare_2", window_shots::compare_2),
    ("tutorial_from_design", library_shots::tutorial_from_design),
    (
        "tutorial_from_design_2",
        library_shots::tutorial_from_design_2,
    ),
    (
        "tutorial_from_design_3",
        library_shots::tutorial_from_design_3,
    ),
    ("rough_planner", window_shots::rough_planner),
    ("rough_planner_result", window_shots::rough_planner_result),
    (
        "rough_planner_narrow_photos",
        window_shots::rough_planner_narrow_photos,
    ),
    (
        "rough_planner_narrow_stones",
        window_shots::rough_planner_narrow_stones,
    ),
    ("parameters_stone", library_shots::parameters_stone),
    ("parameters_lighting", library_shots::parameters_lighting),
    ("parameters_render", library_shots::parameters_render),
    ("design_tiers", design_shots::tiers),
    ("design_stone", design_shots::stone),
    ("design_lighting", design_shots::lighting),
    ("design_render", design_shots::render),
    ("design_panel_folded", design_shots::folded),
    ("design_view_only", design_shots::view_only),
    ("new_design_dialog", dialog_shots::new_design_dialog),
    ("material_editor", dialog_shots::material_editor),
    ("material_zones", dialog_shots::material_zones),
    ("preferences", dialog_shots::preferences),
    ("command_palette", dialog_shots::command_palette),
    ("angle_sweep_two_tiers", dialog_shots::angle_sweep_two_tiers),
    ("remote_coordinator", dialog_shots::remote_coordinator),
    ("tier_form", manual_shots::tier_form),
    ("concave_tier_form", manual_shots::concave_tier_form),
    ("history_steps", manual_shots::history_steps),
    ("history_variants", manual_shots::history_variants),
    ("history_trials", editor_shots::history_trials),
    ("cutting_mode", manual_shots::cutting_mode),
    ("angle_sweep", manual_shots::angle_sweep),
    ("render_jobs", job_shots::render_jobs),
    ("crystal_axis_stone_tab", axis_shots::stone_tab_sapphire),
    ("crystal_axis_second_axis", axis_shots::stone_tab_tanzanite),
    ("crystal_axis_overlay", axis_shots::overlay_sapphire),
    ("crystal_axis_overlay_second", axis_shots::overlay_tanzanite),
    ("crystal_axis_planner_axis", axis_shots::planner_axis),
    ("crystal_axis_planner_stones", axis_shots::planner_stones),
    ("crystal_axis_planner_view", axis_shots::planner_view),
    ("crystal_axis_cutting_mode", axis_shots::cutting_mode_axis),
    ("physics_stone_inclusions", physics_shots::stone_inclusions),
    ("physics_stone_edges", physics_shots::stone_edges),
    (
        "physics_stone_play_of_color",
        physics_shots::stone_play_of_color,
    ),
    ("physics_stone_schiller", physics_shots::stone_schiller),
    (
        "physics_surface_inspector",
        physics_shots::surface_inspector,
    ),
    ("physics_surface_overlay", physics_shots::surface_overlay),
    ("physics_faceting_machine", physics_shots::faceting_machine),
    ("physics_material_curves", physics_shots::material_curves),
    (
        "physics_material_families",
        physics_shots::material_families,
    ),
    (
        "physics_material_structure",
        physics_shots::material_structure,
    ),
    ("color_variants_stone_sapphire", color_shots::stone_sapphire),
    ("color_variants_stone_diamond", color_shots::stone_diamond),
    (
        "color_variants_custom_sapphire",
        color_shots::custom_sapphire,
    ),
    (
        "color_variants_custom_tanzanite",
        color_shots::custom_tanzanite,
    ),
    ("color_variants_legacy", color_shots::legacy_color),
    ("color_variants_section", color_shots::variants_section),
    ("color_pattern_variant", color_shots::pattern_variant),
    ("color_variants_live_render", color_shots::live_render_popup),
    ("render_jobs_640", job_shots::render_jobs_640),
    (
        "render_jobs_640_row_menu",
        job_shots::render_jobs_640_row_menu,
    ),
    (
        "render_jobs_640_compute_menu",
        job_shots::render_jobs_640_compute_menu,
    ),
    (
        "render_jobs_640_menu_first_row",
        job_shots::render_jobs_640_menu_first_row,
    ),
    (
        "render_jobs_640_paused_ray_rows",
        job_shots::render_jobs_640_paused_ray_rows,
    ),
    ("render_job_edit", job_shots::render_job_edit),
    ("render_job_edit_640", job_shots::render_job_edit_640),
    ("render_job_edit_video", job_shots::render_job_edit_video),
    (
        "render_job_edit_video_640",
        job_shots::render_job_edit_video_640,
    ),
    (
        "render_job_copy_materials",
        job_shots::render_job_copy_materials,
    ),
    (
        "render_job_copy_materials_640",
        job_shots::render_job_copy_materials_640,
    ),
    ("render_job_view_banner", job_shots::render_job_view_banner),
    (
        "render_job_view_banner_640",
        job_shots::render_job_view_banner_640,
    ),
    ("stone_ri_hint", ri_shots::stone_ri_hint),
    ("stone_ri_hint_640", ri_shots::stone_ri_hint_640),
    ("stone_ri_traced", ri_shots::stone_ri_traced),
    ("stone_ri_traced_640", ri_shots::stone_ri_traced_640),
    (
        "design_settings_ri_range",
        ri_shots::design_settings_ri_range,
    ),
    (
        "design_settings_ri_range_640",
        ri_shots::design_settings_ri_range_640,
    ),
    ("ri_chart", ri_shots::ri_chart),
    ("ri_chart_640", ri_shots::ri_chart_640),
    (
        "material_reference_designs",
        ri_shots::material_reference_designs,
    ),
    (
        "material_reference_designs_640",
        ri_shots::material_reference_designs_640,
    ),
    ("ri_range_batch", ri_shots::ri_range_batch),
    ("ri_range_batch_640", ri_shots::ri_range_batch_640),
    ("compare_tilt", ri_shots::compare_tilt),
    ("compare_tilt_640", ri_shots::compare_tilt_640),
    ("baseline_tilt", ri_shots::baseline_tilt),
    ("baseline_tilt_640", ri_shots::baseline_tilt_640),
    ("compare_tilt_range_30", ri_shots::compare_tilt_range_30),
    (
        "compare_tilt_range_30_640",
        ri_shots::compare_tilt_range_30_640,
    ),
    ("baseline_tilt_range_30", ri_shots::baseline_tilt_range_30),
    (
        "baseline_tilt_range_30_640",
        ri_shots::baseline_tilt_range_30_640,
    ),
    ("preferences_figures", ri_shots::preferences_figures),
    ("preferences_figures_640", ri_shots::preferences_figures_640),
    ("paths_1_idle", explore_shots::paths_1_idle),
    ("paths_1_idle_640", explore_shots::paths_1_idle_640),
    ("paths_2_sensed", explore_shots::paths_2_sensed),
    ("paths_2_sensed_640", explore_shots::paths_2_sensed_640),
    ("paths_3_gallery", explore_shots::paths_3_gallery),
    ("paths_3_gallery_640", explore_shots::paths_3_gallery_640),
    ("paths_4_detail", explore_shots::paths_4_detail),
    ("paths_4_detail_640", explore_shots::paths_4_detail_640),
    ("paths_5_simple", explore_shots::paths_5_simple),
    ("paths_5_simple_640", explore_shots::paths_5_simple_640),
    ("paths_6_popout", explore_shots::paths_6_popout),
    ("paths_6_popout_640", explore_shots::paths_6_popout_640),
    ("paths_7_live_layers", explore_shots::paths_7_live_layers),
    (
        "paths_7_live_layers_640",
        explore_shots::paths_7_live_layers_640,
    ),
    (
        "paths_8_manual_commands",
        explore_shots::paths_8_manual_commands,
    ),
    (
        "paths_8_manual_commands_640",
        explore_shots::paths_8_manual_commands_640,
    ),
    ("paths_9_preview_bar", explore_shots::paths_9_preview_bar),
    (
        "paths_9_preview_bar_640",
        explore_shots::paths_9_preview_bar_640,
    ),
    ("optimize_lively", explore_shots::optimize_lively),
    ("optimize_lively_640", explore_shots::optimize_lively_640),
];

fn main() -> ExitCode {
    let registry = match verification::canonical_registry(SHOTS, &look_shots::LOOK_SHOTS) {
        Ok(registry) => registry,
        Err(reason) => {
            eprintln!("ui-screens: {reason}");
            return ExitCode::FAILURE;
        }
    };
    let registry = match verification::canonical_registry(&registry, optical_poses::OPTICAL_SHOTS) {
        Ok(registry) => registry,
        Err(reason) => {
            eprintln!("ui-screens: {reason}");
            return ExitCode::FAILURE;
        }
    };
    let registered: Vec<String> = registry.iter().map(|shot| shot.name.to_owned()).collect();
    let verification = match Verification::from_args(Target::Screens, &registered) {
        Ok(proof) => proof,
        Err(reason) => {
            eprintln!("ui-screens: {reason}");
            return ExitCode::FAILURE;
        }
    };
    // The app's stone estimator, set for the parent and each worker before taking any shot.
    pleochroma::optics::raytracer::set_default_estimator(
        pleochroma::optics::raytracer::Estimator::APP_DEFAULT,
    );
    // Read before the profile moves the working directory and redirects the user variables.
    run_screens(Config::from_env(verification), &registry)
}

fn selected_shots<'a>(
    config: &'a Config,
    registry: &'a [ShotSpec],
) -> impl Iterator<Item = (&'static str, ShotFn)> + 'a {
    let source = if config.verification.is_some() {
        registry
    } else if config.look {
        &look_shots::LOOK_SHOTS
    } else {
        SHOTS
    };
    source.iter()
        .filter(move |shot| {
            let name = shot.name;
            config.verification.as_ref().is_none_or(|proof| proof.includes(name))
        })
        .map(|shot| (shot.name, shot.run))
}

fn run_screens(config: Config, registry: &[ShotSpec]) -> ExitCode {
    let config = Rc::new(config);
    let homes = owner_homes();
    let report_dir = config.verification.as_ref().map_or_else(
        || uiprobe::target_dir!().join("ui-screens"),
        |proof| proof.dir().to_path_buf(),
    );
    if let Some(note) = &config.remote_note {
        println!("ui-screens: {note}");
    }
    let harness = Harness::new()
        .profile(
            HarnessProfile::isolated()
                .name_prefix("pleochroma-ui-screens")
                .guard_paths(|| {
                    vec![
                        pleochroma_cut::harness_support::settings_path(),
                        pleochroma_cut::harness_support::database_path(),
                    ]
                }),
        )
        .renderer(Renderer::Software)
        // Worker processes while cores are idle (each its own profile and library copy); the
        // shots are independent. `UIPROBE_JOBS=serial` runs them one after another.
        .jobs(if config.verification.is_some() { Jobs::Serial } else { Jobs::Auto })
        .report_dir(report_dir.clone())
        .formats([Format::Markdown]);

    let app: SharedApp = Rc::new(RefCell::new(HarnessApp::empty()));
    let checked = Rc::new(Cell::new(false));
    let mut harness = harness;
    for (name, shot) in selected_shots(&config, registry) {
        harness = register(harness, &app, &checked, &config, name, shot);
    }
    let teardown_app = Rc::clone(&app);
    let teardown_ok = Rc::new(Cell::new(false));
    let finished_teardown = Rc::clone(&teardown_ok);
    let harness = harness.teardown(move || {
        let mut app = teardown_app.borrow_mut();
        app.shutdown();
        let problems = app.take_shutdown_problems();
        finished_teardown.set(problems.is_empty());
        for problem in problems {
            eprintln!("ui-screens: shutdown problem: {problem}");
        }
        drop(app);
        print_shutdown_summary();
    });
    let status = if config.verification.is_some() {
        if harness.run_to_report().is_empty() && teardown_ok.get() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    } else {
        harness.run()
    };
    if let Err(why) = scrub_report(&report_dir, &homes) {
        eprintln!("ui-screens: could not clean the report: {why}");
        return ExitCode::FAILURE;
    }
    if status == ExitCode::SUCCESS
        && let Some(proof) = &config.verification
        && let Err(reason) = proof.finish()
    {
        eprintln!("ui-screens: {reason}");
        return ExitCode::FAILURE;
    }
    status
}

/// Saves the picture as `<out>/<name>.png` and announces it.
fn write_shot(config: &Config, name: &str, shot: &Shot) -> Result<(), String> {
    if let Some(proof) = &config.verification {
        verification::publish_verification_png(proof.dir(), name, (shot.width(), shot.height()), |stage| {
            shot.save_png(stage)
        })?;
        proof.passed(name)?;
    } else {
        let file = config.out_dir.join(format!("{name}.png"));
        shot.save_png(&file)?;
    }
    println!(
        "ui-screens: wrote {}/{name}.png ({} x {})",
        config.shown_out,
        shot.width(),
        shot.height()
    );
    Ok(())
}

/// Launches the app on the library copy and takes the shot; nothing is written yet
/// (the picture is staged until the health check has passed).
fn take_shot(
    ctx: &mut Ctx<'_>,
    config: &Config,
    shot: ShotFn,
    checked: &Cell<bool>,
) -> Result<Shot, String> {
    let mut sc = Sc {
        ctx,
        cfg: config,
        opening: std::cell::Cell::default(),
        quality_raised: std::cell::Cell::default(),
        first_resolution: std::cell::Cell::default(),
    };
    sc.prepare()?;
    if !checked.get() {
        checked.set(true);
        // The element API needs Slint debug info; without it every query returns nothing.
        if let Err(message) = require_debug_info(&sc.ctx.app.main_view().root) {
            request_abort(message.clone());
            return Err(message);
        }
    }
    shot(&mut sc)
}

/// Registers one shot as a scenario.
fn register(
    harness: Harness,
    app: &SharedApp,
    checked: &Rc<Cell<bool>>,
    config: &Rc<Config>,
    name: &'static str,
    shot: ShotFn,
) -> Harness {
    let app = Rc::clone(app);
    let checked = Rc::clone(checked);
    let config = Rc::clone(config);
    harness.scenario(name, move |cx| {
        if let Some(message) = &config.out_error {
            request_abort(message.clone());
            return Err(Finding::simple("launch", message.clone()));
        }
        if config.library.is_none() {
            let note = config.library_note.as_deref().unwrap_or_default();
            let message = format!("{MISSING_LIBRARY} ({note})");
            request_abort(message.clone());
            return Err(Finding::simple("launch", message));
        }
        let seed = config.seed_for(name);
        let mut guard = app.borrow_mut();
        // The toast readers serve the crate's own end-of-scenario `check_health`.
        let reader = Rc::clone(&app);
        let words = config.private_words.clone();
        cx.on_error_notice("MainWindow", move || {
            reader
                .try_borrow()
                .ok()
                .and_then(|a| a.error_notice(&words))
        });
        let clearer = Rc::clone(&app);
        cx.clear_notice_with(move || {
            if let Ok(a) = clearer.try_borrow() {
                a.clear_notice();
            }
        });
        let (report, profile) = cx.parts();
        let setup = ScenarioSetup { name, seed, part: None, private_words: &config.private_words };
        let mut staged = None;
        let end = run_scenario(
            report,
            profile,
            &mut guard,
            &setup,
            &mut |ctx| {
                staged = Some(take_shot(ctx, &config, shot, &checked));
                Ok(())
            },
            &mut |_, _| (),
        );
        match (staged, &end) {
            (_, ScenarioEnd::Skipped(_)) if config.verification.is_some() => {
                Err(Finding::simple("shot", format!("{name}: verification shot was skipped")))
            }
            (None, _) if config.verification.is_some() => {
                Err(Finding::simple("shot", format!("{name}: verification shot was not captured")))
            }
            (None, _) | (_, ScenarioEnd::Skipped(_)) => Ok(()),
            (Some(staged), _) => screens_gate::publishable(staged, end == ScenarioEnd::Passed)
                .and_then(|picture| write_shot(&config, name, &picture))
                .map_err(|reason| Finding::simple("shot", format!("{name}: {reason}"))),
        }
    })
}
