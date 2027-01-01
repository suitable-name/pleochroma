//! Everything one press of Start Export or Add to Queue takes from the export dialog, read
//! once at the click. A change in the dialog or in the settings after that does not reach the
//! pictures of this press.

use super::queue::compute_target_from_index;
use crate::{
    ExportModel, LightingPresetItem, MainWindow, OpticalModel,
    bridge::{
        export_thread::{self, ComputeTarget, ExportParams, RemoteSelection},
        optical_overlay,
        render_thread::remote_allowed,
    },
    gui::{color_space_from_index, render::output_defaults},
    settings::{ExportTransfer, LightingPreset, SettingsPersister, model::AppSettings},
};
use pleochroma::{
    color::ColorSpace,
    renderer::{
        accel::PathCacheSettings, adaptive::AdaptiveSettings, optical_overlay::OpticalPresentation,
    },
};
use slint::{ComponentHandle, Model};

/// The six values the two buttons send from Slint.
#[derive(Debug, Clone, Copy)]
pub(in crate::gui) struct StillArgs {
    pub(in crate::gui) width: i32,
    pub(in crate::gui) height: i32,
    pub(in crate::gui) samples: i32,
    pub(in crate::gui) color_space_index: i32,
    pub(in crate::gui) compute_target_index: i32,
    pub(in crate::gui) max_bounces: i32,
}

/// Everything one press of Start Export or Add to Queue takes from the dialog.
pub(in crate::gui) struct StillRequest {
    pub(in crate::gui) params: ExportParams,
    /// The "Adaptive Sampling" choice, capped at the sample count; `None` is off.
    pub(in crate::gui) adaptive: Option<AdaptiveSettings>,
    /// The "Path Cache" choice; `None` is off.
    pub(in crate::gui) path_cache: Option<PathCacheSettings>,
    pub(in crate::gui) color_space: ColorSpace,
    pub(in crate::gui) remote: RemoteSelection,
    /// The ticked saved lightings, in the order of the list.
    pub(in crate::gui) presets: Vec<LightingPreset>,
    /// The file name template.
    pub(in crate::gui) template: String,
    /// "Include Optical Diagnostics"; `None` is off.
    pub(in crate::gui) diagnostics: Option<OpticalPresentation>,
}

impl StillRequest {
    /// Reads the dialog's values. The settings are copied once, so the remote endpoint, the
    /// template and the lightings are of one state.
    ///
    /// # Errors
    ///
    /// A sentence when the sizes are invalid or a ticked lighting is no longer offered.
    pub(in crate::gui) fn read(
        ui: &MainWindow,
        store: &SettingsPersister,
        args: StillArgs,
    ) -> Result<Self, String> {
        let mut params = export_thread::validate_export_params(
            args.width,
            args.height,
            args.samples,
            args.max_bounces,
        )?;
        params.engine = output_defaults::still_engine(ui);
        params.samples_per_pixel = params.engine.target_samples(params.samples_per_pixel);
        // "Adaptive Sampling": the samples above become the cap; `None` (box off, or the
        // Ray-Traced renderer) is the ordinary export, byte for byte.
        let adaptive =
            output_defaults::still_adaptive(ui, params.engine, params.samples_per_pixel);
        let path_cache = output_defaults::still_path_cache(ui, params.engine);
        let color_space = color_space_from_index(args.color_space_index);
        let compute_target = if remote_allowed(params.engine) {
            compute_target_from_index(args.compute_target_index)
        } else {
            ComputeTarget::LocalOnly
        };
        let file = store.snapshot();
        // The remote is probed again by the export itself, so nothing observed when the dialog
        // opened is trusted.
        let transfer =
            ExportTransfer::from_index(ui.global::<ExportModel>().get_transfer_index());
        let remote = remote_selection(&file.settings, compute_target, transfer);
        let rows: Vec<LightingPresetItem> = ui
            .global::<ExportModel>()
            .get_fanout_presets()
            .iter()
            .collect();
        let presets = ticked_presets(&rows, &file.presets)?;
        let diagnostics = (ui.global::<OpticalModel>().get_include_still()
            && !params.engine.is_ray())
        .then(|| optical_overlay::presentation(ui));
        Ok(Self {
            params,
            adaptive,
            path_cache,
            color_space,
            remote,
            presets,
            template: file.settings.export_filename_template,
            diagnostics,
        })
    }

    /// Whether this press sends work to the remote.
    #[must_use]
    pub(in crate::gui) const fn uses_remote(&self) -> bool {
        self.remote.worker.is_some()
            && !matches!(self.remote.compute_target, ComputeTarget::LocalOnly)
    }
}

/// The remote side of one press, all from one state of the settings.
fn remote_selection(
    settings: &AppSettings,
    compute_target: ComputeTarget,
    transfer: ExportTransfer,
) -> RemoteSelection {
    RemoteSelection {
        compute_target,
        worker: settings.remote_worker(),
        transfer,
        contribute_local: settings.remote_flags.contribute_to_final_picture,
    }
}

/// The lightings behind the ticked rows, in the order of the list.
///
/// # Errors
///
/// A sentence with the name of a ticked row whose lighting is gone or no longer marked for
/// export.
fn ticked_presets(
    rows: &[LightingPresetItem],
    presets: &[LightingPreset],
) -> Result<Vec<LightingPreset>, String> {
    rows.iter()
        .filter(|row| row.selected)
        .map(|row| {
            presets
                .iter()
                .find(|preset| preset.flags.export_usable && preset.key() == row.id.as_str())
                .cloned()
                .ok_or_else(|| {
                    format!(
                        "The saved lighting '{}' is no longer offered for export. Close and \
                         reopen this dialog, then choose again.",
                        row.name
                    )
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{
        RemoteEndpoint, SettingsFile, WorkerSettings, model::built_in_presets,
    };
    use pleochroma_cut_test_support::app_source;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ModelRc, VecModel};

    fn row(preset: &LightingPreset, selected: bool) -> LightingPresetItem {
        LightingPresetItem {
            id: preset.key().into(),
            name: preset.name.as_str().into(),
            selected,
            ..Default::default()
        }
    }

    fn grading_tray(identity: &str, exposure: f32) -> LightingPreset {
        let mut preset = built_in_presets()
            .into_iter()
            .find(|preset| preset.name == "Grading tray")
            .expect("the built-in tray");
        preset.settings_identity = Some(identity.to_owned());
        preset.exposure = exposure;
        preset.flags.export_usable = true;
        preset
    }

    fn exposures(presets: &[LightingPreset]) -> Vec<u32> {
        presets.iter().map(|p| p.exposure.to_bits()).collect()
    }

    #[test]
    fn a_ticked_row_renders_its_own_lighting_and_not_a_namesake() {
        let presets = [grading_tray("preset:a", 0.5), grading_tray("preset:b", 0.8)];
        for (ticks, expected) in [
            ([false, true], vec![0.8_f32]),
            ([true, true], vec![0.5, 0.8]),
            ([false, false], vec![]),
        ] {
            let rows = [row(&presets[0], ticks[0]), row(&presets[1], ticks[1])];
            let found = ticked_presets(&rows, &presets).expect("every ticked one is there");
            let expected: Vec<u32> = expected.iter().map(|value| value.to_bits()).collect();
            assert_eq!(exposures(&found), expected, "{ticks:?}");
        }
    }

    #[test]
    fn a_ticked_lighting_that_left_the_list_stops_the_start() {
        let mut mood = grading_tray("preset:m", 0.8);
        mood.name = "Mood".to_owned();
        let ticked = row(&mood, true);
        let gone = "The saved lighting 'Mood' is no longer offered for export. Close and reopen \
                    this dialog, then choose again.";
        let rows = [ticked];
        assert_eq!(ticked_presets(&rows, &[]).err().as_deref(), Some(gone));
        mood.flags.export_usable = false;
        assert_eq!(
            ticked_presets(&rows, std::slice::from_ref(&mood))
                .err()
                .as_deref(),
            Some(gone)
        );
        let unticked = [row(&mood, false)];
        assert_eq!(ticked_presets(&unticked, &[]).map(|p| p.len()), Ok(0));
    }

    #[test]
    fn both_twins_of_an_old_file_can_be_exported() {
        let mut file = SettingsFile::default();
        let mut twin = file
            .presets
            .iter()
            .find(|preset| preset.name == "Grading tray")
            .expect("the built-in tray")
            .clone();
        let built_in_exposure = twin.exposure;
        twin.flags.built_in = false;
        twin.settings_identity = None;
        twin.exposure = 0.5;
        file.presets.push(twin);
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, toml::to_string_pretty(&file).expect("serializes"))
            .expect("writes");

        let (mut loaded, _) = crate::settings::store::load_with_outcome(&path);
        let twins: Vec<usize> = (0..loaded.presets.len())
            .filter(|&i| loaded.presets[i].name.starts_with("Grading tray"))
            .collect();
        assert_eq!(twins.len(), 2);
        for &i in &twins {
            loaded.presets[i].flags.export_usable = true;
        }
        let first = &loaded.presets[twins[0]];
        let second = &loaded.presets[twins[1]];
        assert_eq!(first.name, "Grading tray");
        assert_eq!(second.name, "Grading tray (2)");
        assert_ne!(first.key(), second.key());
        let rows = [row(first, true), row(second, true)];
        let found = ticked_presets(&rows, &loaded.presets).expect("both are there");
        assert_eq!(
            exposures(&found),
            [built_in_exposure.to_bits(), 0.5_f32.to_bits()]
        );
    }

    #[test]
    fn the_remote_values_come_from_one_settings_state() {
        let plain = remote_selection(
            &AppSettings::default(),
            ComputeTarget::Both,
            ExportTransfer::FullData,
        );
        assert_eq!(plain.worker, None);
        assert!(plain.contribute_local);
        assert_eq!(plain.compute_target, ComputeTarget::Both);
        assert_eq!(plain.transfer, ExportTransfer::FullData);

        let mut settings = AppSettings {
            remote: Some(RemoteEndpoint::new(WorkerSettings {
                address: "10.0.0.2:7000".into(),
                ..Default::default()
            })),
            ..Default::default()
        };
        settings.remote_flags.contribute_to_final_picture = false;
        let remote = remote_selection(
            &settings,
            ComputeTarget::RemoteOnly,
            ExportTransfer::FinalPicture,
        );
        assert!(remote.worker.is_some());
        assert_eq!(remote.worker, settings.remote_worker());
        assert!(!remote.contribute_local);
        assert_eq!(remote.compute_target, ComputeTarget::RemoteOnly);
        assert_eq!(remote.transfer, ExportTransfer::FinalPicture);
    }

    #[test]
    fn one_press_reads_the_settings_once() {
        for (path, expected) in [
            ("src/gui/render/render_export/request.rs", 1),
            ("src/gui/render/render_export/wiring/start.rs", 0),
        ] {
            let code = app_source::source(path).code();
            let before_tests = code.split("mod tests").next().unwrap_or_default();
            assert_eq!(before_tests.matches(".snapshot()").count(), expected, "{path}");
        }
        let visibility = app_source::source("src/gui/render/render_visibility.rs");
        assert!(!visibility.code().contains("_preview_state"));
    }

    #[test]
    fn the_request_keeps_the_dialog_as_it_was_at_the_click() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let dir = tempfile::tempdir().expect("temp dir");
            let (store, _) = SettingsPersister::load(dir.path().join("settings.toml"))
                .expect("the settings open");
            let mut mood = grading_tray("preset:mood", 0.8);
            mood.name = "Mood".to_owned();
            mood.flags.built_in = false;
            store.update(|file| {
                file.settings.export_filename_template = "{design}-old".to_owned();
                file.presets.push(mood.clone());
            });
            let model = ui.global::<ExportModel>();
            let ticks = |selected| {
                model.set_fanout_presets(ModelRc::new(VecModel::from(vec![row(&mood, selected)])));
            };
            ticks(true);
            ui.global::<OpticalModel>().set_include_still(true);
            let args = StillArgs {
                width: 64,
                height: 32,
                samples: 16,
                color_space_index: 1,
                compute_target_index: 0,
                max_bounces: 8,
            };
            let read = |args| StillRequest::read(&ui, &store, args);

            let first = read(args).expect("a valid request");
            store.update(|file| file.settings.export_filename_template = "new".to_owned());
            ticks(false);
            ui.global::<OpticalModel>().set_include_still(false);
            assert_eq!(
                (first.params.width, first.params.height),
                (64, 32)
            );
            assert_eq!(first.params.samples_per_pixel, 16);
            assert_eq!(first.params.max_bounces, 8);
            assert_eq!(first.color_space, ColorSpace::DisplayP3);
            assert_eq!(first.remote.compute_target, ComputeTarget::LocalOnly);
            assert_eq!(first.template, "{design}-old");
            assert_eq!(first.presets.len(), 1);
            assert_eq!(first.presets[0].name, "Mood");
            assert!(first.diagnostics.is_some());
            assert!(!first.uses_remote());

            let second = read(args).expect("a valid request");
            assert_eq!(second.template, "new");
            assert_eq!(second.presets, [] as [LightingPreset; 0]);
            assert!(second.diagnostics.is_none());

            ui.global::<OpticalModel>().set_include_still(true);
            model.set_engine_index(1);
            let ray = read(args).expect("a valid request");
            assert!(ray.diagnostics.is_none());
            model.set_engine_index(0);

            assert_eq!(
                read(StillArgs { width: 0, ..args }).err().as_deref(),
                Some("Width, height, sample count, and max bounces must all be positive.")
            );

            ticks(true);
            store.update(|file| file.presets.retain(|preset| preset.name != "Mood"));
            assert_eq!(
                read(args).err().as_deref(),
                Some(
                    "The saved lighting 'Mood' is no longer offered for export. Close and reopen \
                     this dialog, then choose again."
                )
            );
        });
    }
}
