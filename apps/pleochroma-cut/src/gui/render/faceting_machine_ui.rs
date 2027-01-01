//! The Faceting Machine preference: the Preferences dialog's section (`FacetingMachineModel`).
//!
//! The machine decides the direction of the scratches a polished or ground facet shows
//! (`pleochroma::optics::raytracer::surface::sweep`). Cutters' machines differ, so it is a
//! per-user preference (`AppSettings::faceting_machine`), never part of a design. Every change
//! is saved through the settings persister and handed to the render context, which restarts the
//! render when the stone on screen has a surface finish. The batches read the settings when
//! they start.
//!
//! The section also draws the machine: the lap seen from above, the band the stone travels over,
//! the dop arm and the scratch direction at three radii of the band. The drawing, the angle
//! sentence and the sweep picker's rules are `pleochroma_editor::surface_finish::machine`,
//! shared with the browser; this module is the settings storage and the model wiring.

use std::sync::{Arc, Mutex};

use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_editor::surface_finish::{
    CUSTOM_PRESET, machine_angles_text, machine_figure, sweep_preset_index, sweep_range_of_preset,
};
use slint::ComponentHandle;

use crate::{
    FacetingMachineModel, MainWindow,
    bridge::render_thread::RenderContext,
    settings::{
        SettingsPersister,
        model::FacetingMachineSetting,
    },
};

/// The setting the model holds.
fn setting_of(ui: &MainWindow) -> FacetingMachineSetting {
    let model = ui.global::<FacetingMachineModel>();
    FacetingMachineSetting {
        arm_offset_deg: model.get_arm_offset_deg(),
        lap_radius_mm: model.get_lap_radius_mm(),
        mast_distance_mm: model.get_mast_distance_mm(),
        sweep_inner_mm: model.get_sweep_inner_mm(),
        sweep_outer_mm: model.get_sweep_outer_mm(),
    }
}

/// Writes `setting` into the numbers of the model.
fn put_setting(ui: &MainWindow, setting: &FacetingMachineSetting) {
    let model = ui.global::<FacetingMachineModel>();
    model.set_arm_offset_deg(setting.arm_offset_deg);
    model.set_lap_radius_mm(setting.lap_radius_mm);
    model.set_mast_distance_mm(setting.mast_distance_mm);
    model.set_sweep_inner_mm(setting.sweep_inner_mm);
    model.set_sweep_outer_mm(setting.sweep_outer_mm);
}

/// Shows numbers that were loaded or reset: a mast at zero is then the centered arm, whatever
/// pill was chosen before.
fn show_setting(ui: &MainWindow, setting: &FacetingMachineSetting) {
    put_setting(ui, setting);
    ui.global::<FacetingMachineModel>().set_mast_aside(false);
}

/// The numbers the section holds after a change: a named sweep follows the lap, and nothing
/// reaches beyond the rim. The order of a custom pair stays, or the slider under the hand would
/// jump.
fn fitted(mut setting: FacetingMachineSetting, preset: i32) -> FacetingMachineSetting {
    if let Some(range) = sweep_range_of_preset(preset, setting.lap_radius_mm) {
        setting.sweep_inner_mm = range.inner_mm;
        setting.sweep_outer_mm = range.outer_mm;
    }
    setting.within_lap()
}

/// Pushes the drawing and the angle sentence for `machine`.
fn publish_figure(ui: &MainWindow, machine: &FacetingMachine) {
    let model = ui.global::<FacetingMachineModel>();
    let drawing = machine_figure(machine);
    model.set_lap_commands(drawing.lap.into());
    model.set_band_commands(drawing.band.into());
    model.set_arm_commands(drawing.arm.into());
    model.set_scratch_commands(drawing.scratches.into());
    model.set_angles_text(machine_angles_text(machine).into());
}

/// Saves `setting`, hands it to the render context, restarts the render when it matters and
/// redraws the figure. The sweep radii the model holds are the user's, inside the lap; only the picker
/// follows them.
fn apply(
    ui: &MainWindow,
    setting: &FacetingMachineSetting,
    render_ctx: &Arc<Mutex<RenderContext>>,
    store: &SettingsPersister,
) {
    let saved = *setting;
    store.update(|file| file.settings.faceting_machine = saved);
    let machine = setting.to_machine();
    // The context guard restarts the picture only when the machine changes what is traced,
    // which takes a stone with a surface finish.
    RenderContext::lock(render_ctx).set_faceting_machine(machine);
    ui.global::<FacetingMachineModel>()
        .set_sweep_preset(sweep_preset_index(&machine));
    publish_figure(ui, &machine);
}

/// Seeds the model from the saved preference and wires its callbacks. Called once with the other
/// render callbacks.
pub fn setup_faceting_machine_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let saved = settings_store.snapshot().settings.faceting_machine;
    show_setting(ui, &saved.within_lap());
    let machine = saved.to_machine();
    ui.global::<FacetingMachineModel>()
        .set_sweep_preset(sweep_preset_index(&machine));
    publish_figure(ui, &machine);

    let model = ui.global::<FacetingMachineModel>();

    // A number changed by hand. While the sweep is a named preset it follows the lap radius. A
    // picked Custom stays Custom: another slider (Mast Position, Lap Radius) moved while the radii
    // still match a preset must not fold the Inner and Outer Radius sliders away.
    let (weak, ctx, store) = (
        ui.as_weak(),
        Arc::clone(render_ctx),
        Arc::clone(settings_store),
    );
    model.on_value_changed(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let preset = ui.global::<FacetingMachineModel>().get_sweep_preset();
        let setting = fitted(setting_of(&ui), preset);
        put_setting(&ui, &setting);
        apply(&ui, &setting, &ctx, &store);
        if preset == CUSTOM_PRESET {
            ui.global::<FacetingMachineModel>()
                .set_sweep_preset(CUSTOM_PRESET);
        }
    });

    // A sweep name was picked: Narrow, Typical and Wide set the radii, Custom keeps them.
    let (weak, ctx, store) = (
        ui.as_weak(),
        Arc::clone(render_ctx),
        Arc::clone(settings_store),
    );
    model.on_sweep_preset_chosen(move |preset: i32| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let setting = fitted(setting_of(&ui), preset);
        put_setting(&ui, &setting);
        apply(&ui, &setting, &ctx, &store);
        // `apply` shows the preset the radii match; a picked Custom stays Custom.
        ui.global::<FacetingMachineModel>().set_sweep_preset(preset);
    });

    // Back to the plain machine.
    let (weak, ctx, store) = (
        ui.as_weak(),
        Arc::clone(render_ctx),
        Arc::clone(settings_store),
    );
    model.on_reset_requested(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let setting = FacetingMachineSetting::default();
        show_setting(&ui, &setting);
        apply(&ui, &setting, &ctx, &store);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::faceting_machine_of;

    fn setting(lap: f32, mast: f32, inner: f32, outer: f32) -> FacetingMachineSetting {
        FacetingMachineSetting {
            arm_offset_deg: 12.0,
            lap_radius_mm: lap,
            mast_distance_mm: mast,
            sweep_inner_mm: inner,
            sweep_outer_mm: outer,
        }
    }

    #[test]
    fn a_reset_shows_the_centered_arm() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let model = ui.global::<FacetingMachineModel>();
            // A step of a slider keeps the choice of a side mast.
            model.set_mast_aside(true);
            put_setting(&ui, &FacetingMachineSetting::default());
            assert!(model.get_mast_aside());

            // Numbers that are loaded or reset end it.
            let wide = FacetingMachineSetting {
                lap_radius_mm: 150.0,
                mast_distance_mm: 0.0,
                ..FacetingMachineSetting::default()
            };
            show_setting(&ui, &wide);
            assert!(!model.get_mast_aside());
            assert_eq!(setting_of(&ui), wide);
        });
    }

    /// A settings file whose machine has an unusable lap opens the section with the machine of
    /// the drawing.
    #[test]
    fn the_dialog_opens_with_the_machine_of_the_drawing() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a temporary folder");
            let path = folder.path().join("settings.toml");
            std::fs::write(
                &path,
                "[settings.faceting_machine]\nlap_radius_mm = -3.0\n",
            )
            .expect("the settings file is written");
            let (store, _) = SettingsPersister::load(path).expect("the settings open");
            let store = Arc::new(store);
            let ui = MainWindow::new().expect("the window");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            setup_faceting_machine_callbacks(&ui, &ctx, &store);
            let model = ui.global::<FacetingMachineModel>();
            assert_eq!(
                model.get_lap_radius_mm(),
                FacetingMachine::DEFAULT.lap_radius_mm
            );
            assert_eq!(
                model.get_lap_commands(),
                slint::SharedString::from(machine_figure(&FacetingMachine::DEFAULT).lap)
            );
        });
    }

    /// A changed number reaches the settings and the render context; the picture restarts only
    /// with a surface finish on the stone.
    #[test]
    fn a_changed_machine_reaches_the_settings_and_the_render_context() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            for surfaces in [vec![5_u32], Vec::new()] {
                let has_surface = !surfaces.is_empty();
                let folder = tempfile::tempdir().expect("a temporary folder");
                let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
                    .expect("the settings open");
                let store = Arc::new(store);
                let ui = MainWindow::new().expect("the window");
                let ctx = Arc::new(Mutex::new(RenderContext::default()));
                ctx.lock().expect("the lock").scene_effects.facet_surfaces = surfaces;
                setup_faceting_machine_callbacks(&ui, &ctx, &store);
                // As after a first frame: an edit is then compared with the traced scene.
                ctx.lock().expect("the lock").scene_generation();
                ctx.lock().expect("the lock").dirty = false;
                let model = ui.global::<FacetingMachineModel>();
                model.set_arm_offset_deg(12.0);
                model.invoke_value_changed();
                assert_eq!(
                    store.snapshot().settings.faceting_machine.arm_offset_deg,
                    12.0
                );
                assert_eq!(faceting_machine_of(&ctx).arm_offset_deg, 12.0);
                assert_eq!(ctx.lock().expect("the lock").dirty, has_surface);
            }
        });
    }

    #[test]
    fn a_custom_sweep_follows_a_smaller_lap() {
        assert_eq!(
            fitted(setting(50.0, 80.0, 40.0, 80.0), CUSTOM_PRESET),
            setting(50.0, 50.0, 40.0, 50.0)
        );
        let typical = sweep_range_of_preset(1, 50.0).expect("a named sweep");
        assert_eq!(
            fitted(setting(50.0, 80.0, 40.0, 80.0), 1),
            setting(50.0, 50.0, typical.inner_mm, typical.outer_mm)
        );
        // A crossed pair is not swapped.
        assert_eq!(
            fitted(setting(50.0, 0.0, 45.0, 30.0), CUSTOM_PRESET),
            setting(50.0, 0.0, 45.0, 30.0)
        );
        assert_eq!(
            fitted(setting(100.0, 30.0, 40.0, 80.0), CUSTOM_PRESET),
            setting(100.0, 30.0, 40.0, 80.0)
        );
        assert_eq!(
            fitted(setting(50.0, 0.0, 40.0, 80.0), -1),
            setting(50.0, 0.0, 40.0, 50.0)
        );
    }
}
