//! Typed numeric limits shared by stored settings and interactive controls.

use super::{
    AppSettings, EXPOSURE_RANGE, FacetingMachineSetting, LightingPreset, PREVIEW_SAMPLES_RANGE,
    PREVIEW_SIZE_RANGE, PreviewScale, QualityValues, SettingsFile, WorkerSettings,
    app_settings::{
        DEFAULT_CAMERA_DISTANCE, DEFAULT_CAMERA_PITCH, DEFAULT_CAMERA_YAW,
        DEFAULT_EDITOR_DOCK_WIDTH, DEFAULT_EDITOR_INSPECTOR_HEIGHT, DEFAULT_EXPOSURE,
        STONE_FOLD_BITS, offered_thumbnail_backdrop,
    },
    clamp_camera_pan, clamp_path_cache_disk_limit_gb, lighting_values_from_app_settings,
    recent_files,
};
use pleochroma::render_setup::StonePose;
use pleochroma_net::messages::{MAX_STREAM_CADENCE_MS, TransferMode};
use pleochroma_solid::preview::{
    DEFAULT_MESH_BOUNDING_RADIUS,
    camera::{orbit_distance_bounds, wrap_angle},
};
use std::{
    f32::consts::PI,
    path::{Path, PathBuf},
};

/// The live view accepts up to a 4K frame's worth of pixels, including wide or tall frames.
const MAX_LIVE_PIXELS: u64 = 3840 * 2160;
const MAX_LIVE_AXIS: u32 = 8192;
const MIN_SAMPLES: u32 = 1 << super::LIVE_SAMPLES_EXPONENT_RANGE.0;
const MAX_SAMPLES: u32 = 1 << super::LIVE_SAMPLES_EXPONENT_RANGE.1;

pub fn live_sample_count(samples: u32) -> u32 {
    samples.clamp(MIN_SAMPLES, MAX_SAMPLES)
}

pub fn live_dimensions(width: u32, height: u32) -> (u32, u32) {
    let width = width.clamp(1, MAX_LIVE_AXIS);
    let height = height.clamp(1, MAX_LIVE_AXIS);
    let budget_height = u32::try_from(MAX_LIVE_PIXELS / u64::from(width)).unwrap_or(u32::MAX);
    (width, height.min(budget_height))
}

pub fn bounce_count(value: u32) -> u32 {
    value.clamp(super::MIN_EXPORT_BOUNCES, super::MAX_EXPORT_BOUNCES)
}

pub const fn finite_exposure(value: f32) -> f32 {
    finite_or(value, DEFAULT_EXPOSURE).clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1)
}

const fn finite_or(value: f32, default: f32) -> f32 {
    if value.is_finite() { value } else { default }
}

fn radians(value: f32) -> f32 {
    if (-PI..PI).contains(&value) {
        value
    } else {
        wrap_angle(value)
    }
}

/// What was changed while the settings were read.
#[derive(Default)]
pub struct Corrections {
    /// The places that could not be read, then the adjusted ones.
    names: Vec<String>,
    /// How many of `names` could not be read.
    unread: usize,
    /// The copy of the file as it was, made when something could not be read.
    original: Option<PathBuf>,
    /// Whole sentences for the cutter, about what is not a changed value.
    sentences: Vec<String>,
}

impl Corrections {
    /// The notes of a reading: `renamed` places count as adjusted.
    pub(crate) fn from_reading(
        unread: Vec<String>,
        renamed: Vec<String>,
        original: Option<PathBuf>,
    ) -> Self {
        let count = unread.len();
        let mut names = unread;
        names.extend(renamed);
        Self {
            names,
            unread: count,
            original,
            sentences: Vec::new(),
        }
    }

    /// Adds the adjusted names and the sentences of `other`, which has no unread names.
    pub(crate) fn append(&mut self, other: Self) {
        self.names.extend(other.names);
        self.sentences.extend(other.sentences);
    }

    /// The sentences for the cutter.
    pub(crate) fn sentences(&self) -> &[String] {
        &self.sentences
    }

    /// Adds a sentence for the cutter.
    pub(crate) fn tell(&mut self, sentence: String) {
        self.sentences.push(sentence);
    }

    /// Writes `effective` into `field` and notes the name when that changed the value. The two
    /// zeros are equal and are not noted, but the field then holds the positive one.
    pub(super) fn set<T: PartialEq>(
        &mut self,
        field: &mut T,
        effective: T,
        prefix: &str,
        name: &str,
    ) {
        let changed = *field != effective;
        *field = effective;
        if changed {
            self.names.push(format!("{prefix}{name}"));
        }
    }

    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    /// The places that could not be read and use their defaults.
    pub(crate) fn unread(&self) -> &[String] {
        &self.names[..self.unread]
    }

    /// The places that were read and then changed.
    pub(crate) fn adjusted(&self) -> &[String] {
        &self.names[self.unread..]
    }

    /// The copy of the file as it was.
    pub(crate) fn original(&self) -> Option<&Path> {
        self.original.as_deref()
    }
}

macro_rules! set {
    ($report:ident, $prefix:expr, $model:ident.$field:ident, $effective:expr) => {
        let effective = $effective;
        $report.set(&mut $model.$field, effective, $prefix, stringify!($field))
    };
}
pub(super) use set;

pub fn normalize(file: &mut SettingsFile) -> Corrections {
    let mut report = Corrections::default();
    normalize_app(&mut file.settings, &mut report);
    // The built-in marks are settled first: a record that is marked built-in but not shipped is
    // the user's and is checked.
    file.settle_built_in_marks();
    for (index, preset) in file
        .presets
        .iter_mut()
        .enumerate()
        .filter(|(_, preset)| !preset.flags.built_in)
    {
        let prefix = format!("presets[{index}].");
        normalize_preset(preset, &prefix, &mut report);
    }
    report
}

/// The values of one saved lighting: the shared lighting rule, plus the two rules that rule
/// does not have, for the camera angles and the camera distance.
fn normalize_preset(preset: &mut LightingPreset, prefix: &str, report: &mut Corrections) {
    let values = preset.values().sanitised();
    set!(report, prefix, preset.exposure, values.exposure);
    set!(report, prefix, preset.light_yaw_deg, values.light_yaw_deg);
    set!(report, prefix, preset.light_pitch_deg, values.light_pitch_deg);
    set!(report, prefix, preset.surface_glare, values.surface_glare);
    set!(report, prefix, preset.head_shadow_deg, values.head_shadow_deg);
    set!(report, prefix, preset.tray_reflection, values.tray_reflection);
    set!(report, prefix, preset.env_map_yaw_deg, values.env_map_yaw_deg);
    set!(report, prefix, preset.env_map_path, values.env_map_path);
    set!(report, prefix, preset.camera_pan, values.camera_pan);
    set!(report, prefix, preset.stone_pose, values.stone_pose);
    set!(
        report,
        prefix,
        preset.camera_yaw,
        preset.camera_yaw.filter(|v| v.is_finite()).map(radians)
    );
    set!(
        report,
        prefix,
        preset.camera_pitch,
        preset.camera_pitch.filter(|v| v.is_finite()).map(radians)
    );
    set!(
        report,
        prefix,
        preset.camera_roll,
        preset.camera_roll.filter(|v| v.is_finite()).map(radians)
    );
    // The live and export callers also limit zoom to the open stone's actual radius.
    let distance = preset.camera_distance;
    let distance = if distance > 0.0 && distance < f32::MAX.sqrt() {
        distance
    } else {
        DEFAULT_CAMERA_DISTANCE
    };
    set!(report, prefix, preset.camera_distance, distance);
}

/// `value` when it is a length a panel can have, else `default`. How large it may be depends
/// on the window, which limits that itself.
const fn usable_length(value: f32, default: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        default
    }
}

/// The stored values of the machine, the recent files, the path cache and the editor panels.
fn normalize_interface(s: &mut AppSettings, report: &mut Corrections) {
    let prefix = "settings.";
    set!(
        report,
        prefix,
        s.faceting_machine,
        FacetingMachineSetting::from_machine(&s.faceting_machine.to_machine())
    );
    set!(
        report,
        prefix,
        s.recent_native_files,
        recent_files::tidied(&s.recent_native_files)
    );
    set!(
        report,
        prefix,
        s.path_cache_disk_limit_gb,
        clamp_path_cache_disk_limit_gb(s.path_cache_disk_limit_gb)
    );
    set!(
        report,
        prefix,
        s.editor_dock_width,
        usable_length(s.editor_dock_width, DEFAULT_EDITOR_DOCK_WIDTH)
    );
    set!(
        report,
        prefix,
        s.editor_inspector_height,
        usable_length(s.editor_inspector_height, DEFAULT_EDITOR_INSPECTOR_HEIGHT)
    );
    // A bit of a card that does not exist changes nothing the cutter set: cleared unreported.
    s.stone_folds_open &= STONE_FOLD_BITS;
}

fn normalize_app(s: &mut AppSettings, report: &mut Corrections) {
    let (width, height) = live_dimensions(s.render_width, s.render_height);
    let prefix = "settings.";
    set!(report, prefix, s.render_width, width);
    set!(report, prefix, s.render_height, height);
    set!(
        report,
        prefix,
        s.target_samples,
        live_sample_count(s.target_samples)
    );
    set!(report, prefix, s.max_bounces, bounce_count(s.max_bounces));
    if let Some(q) = &mut s.custom_quality {
        let prefix = "settings.custom_quality.";
        let (width, height) = live_dimensions(q.width, q.height);
        set!(report, prefix, q.width, width);
        set!(report, prefix, q.height, height);
        set!(report, prefix, q.samples, live_sample_count(q.samples));
        set!(report, prefix, q.bounces, bounce_count(q.bounces));
    }
    set!(
        report,
        prefix,
        s.preview_size,
        s.preview_size
            .clamp(PREVIEW_SIZE_RANGE.0, PREVIEW_SIZE_RANGE.1)
    );
    set!(
        report,
        prefix,
        s.preview_spp,
        s.preview_spp
            .clamp(PREVIEW_SAMPLES_RANGE.0, PREVIEW_SAMPLES_RANGE.1)
    );
    set!(
        report,
        prefix,
        s.thumbnail_backdrop,
        offered_thumbnail_backdrop(s.thumbnail_backdrop)
    );
    set!(report, prefix, s.ray_trace, s.ray_trace.sanitized());
    normalize_camera(s, report);
    s.output.sanitise(report);
    if let Some(remote) = &mut s.remote {
        normalize_connection(&mut remote.connection, report);
    }
    normalize_interface(s, report);
}

/// The values of the connection to the coordinator that go to the network.
fn normalize_connection(connection: &mut WorkerSettings, report: &mut Corrections) {
    let prefix = "settings.remote.connection.";
    set!(
        report,
        prefix,
        connection.cadence_ms,
        connection.cadence_ms.clamp(1, MAX_STREAM_CADENCE_MS)
    );
    // `DisplayOnly` is asked for by single live requests only; stored, it means progressive.
    set!(
        report,
        prefix,
        connection.transfer_mode,
        match connection.transfer_mode {
            TransferMode::DisplayOnly => TransferMode::LiveProgressive,
            mode => mode,
        }
    );
    if let PreviewScale::Custom(_) = connection.preview_scale {
        set!(
            report,
            prefix,
            connection.preview_scale,
            PreviewScale::Custom(connection.preview_scale.percent())
        );
    }
}

fn normalize_camera(s: &mut AppSettings, report: &mut Corrections) {
    let prefix = "settings.";
    let distance = orbit_distance_bounds(DEFAULT_MESH_BOUNDING_RADIUS);
    let values = lighting_values_from_app_settings(s);
    set!(report, prefix, s.exposure, values.exposure);
    set!(report, prefix, s.light_yaw_deg, values.light_yaw_deg);
    set!(report, prefix, s.light_pitch_deg, values.light_pitch_deg);
    set!(
        report,
        prefix,
        s.camera_yaw,
        radians(finite_or(s.camera_yaw, DEFAULT_CAMERA_YAW))
    );
    set!(
        report,
        prefix,
        s.camera_pitch,
        radians(finite_or(s.camera_pitch, DEFAULT_CAMERA_PITCH))
    );
    set!(
        report,
        prefix,
        s.camera_roll,
        radians(finite_or(s.camera_roll, 0.0))
    );
    set!(report, prefix, s.camera_pan, clamp_camera_pan(s.camera_pan));
    set!(
        report,
        prefix,
        s.stone_pose,
        StonePose::from_array(s.stone_pose).to_array()
    );
    set!(
        report,
        prefix,
        s.camera_distance,
        finite_or(s.camera_distance, DEFAULT_CAMERA_DISTANCE).clamp(distance.0, distance.1)
    );
    set!(report, prefix, s.env_map_yaw_deg, values.env_map_yaw_deg);
    set!(
        report,
        prefix,
        s.env_map_path,
        values.env_map_path.unwrap_or_default()
    );
    set!(report, prefix, s.surface_glare, values.surface_glare);
    set!(report, prefix, s.head_shadow_deg, values.head_shadow_deg);
    set!(report, prefix, s.tray_reflection, values.tray_reflection);
}

impl QualityValues {
    pub(super) fn bounded(self) -> Self {
        let (width, height) = live_dimensions(self.width, self.height);
        Self {
            width,
            height,
            samples: live_sample_count(self.samples),
            bounces: bounce_count(self.bounces),
        }
    }
}

#[cfg(test)]
mod value_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{Backdrop, RemoteEndpoint};

    #[test]
    fn a_thumbnail_backdrop_the_screen_does_not_offer_reads_as_gray() {
        for (stored, read, named) in [
            (
                Backdrop::AsLit,
                Backdrop::Grey,
                &["settings.thumbnail_backdrop"][..],
            ),
            (Backdrop::Grey, Backdrop::Grey, &[][..]),
            (Backdrop::White, Backdrop::White, &[][..]),
            (Backdrop::Black, Backdrop::Black, &[][..]),
        ] {
            let mut file = SettingsFile::default();
            file.settings.thumbnail_backdrop = stored;
            file.settings.backdrop = Backdrop::AsLit;
            let report = normalize(&mut file);
            assert_eq!(file.settings.thumbnail_backdrop, read, "{stored:?}");
            assert_eq!(report.names(), named, "{stored:?}");
            assert_eq!(normalize(&mut file).names(), [] as [String; 0]);
            assert_eq!(file.settings.backdrop, Backdrop::AsLit);
        }
        let mut file = SettingsFile::default();
        file.settings.thumbnail_backdrop = Backdrop::AsLit;
        let text = toml::to_string(&file).expect("serialize");
        let read = toml::from_str::<SettingsFile>(&text);
        assert!(read.is_ok(), "{:?}", read.err());
    }

    #[test]
    fn rejects_nonfinite_values_and_caps_allocations_with_field_names() {
        let mut file = SettingsFile::default();
        file.settings.exposure = f32::NAN;
        file.settings.camera_yaw = f32::NEG_INFINITY;
        file.settings.camera_distance = f32::INFINITY;
        let mut preset = file.presets[0].clone();
        preset.name = "Faulty camera".into();
        preset.flags.built_in = false;
        preset.camera_distance = f32::MAX;
        let preset_index = file.presets.len();
        file.presets.push(preset);
        file.settings.render_width = u32::MAX;
        file.settings.render_height = u32::MAX;
        file.settings.preview_size = u32::MAX;
        file.settings.preview_spp = 0;
        file.settings.custom_quality = Some(QualityValues {
            width: 0,
            height: u32::MAX,
            samples: u32::MAX,
            bounces: 0,
        });
        let mut remote = RemoteEndpoint::default();
        remote.connection.preview_scale = PreviewScale::Custom(u32::MAX);
        file.settings.remote = Some(remote);
        let report = normalize(&mut file);
        for name in [
            "settings.exposure",
            "settings.camera_yaw",
            "settings.camera_distance",
            "settings.render_width",
            "settings.render_height",
            "settings.preview_size",
            "settings.preview_spp",
            "settings.custom_quality.bounces",
            "settings.custom_quality.samples",
            "settings.remote.connection.preview_scale",
        ] {
            assert!(report.names().iter().any(|field| field == name), "{name}");
        }
        assert!(
            report
                .names()
                .contains(&format!("presets[{preset_index}].camera_distance"))
        );
        let s = &file.settings;
        assert!(
            s.camera_yaw.is_finite() && s.camera_distance.is_finite() && s.exposure.is_finite()
        );
        assert!(u64::from(s.render_width) * u64::from(s.render_height) <= MAX_LIVE_PIXELS);
        assert_eq!(normalize(&mut file).names(), [] as [String; 0]);
    }

    #[test]
    fn preserves_custom_4k_twenty_bounces_and_non_power_of_two_samples() {
        let mut file = SettingsFile::default();
        let wanted = QualityValues {
            width: 3840,
            height: 2160,
            samples: 111,
            bounces: 20,
        };
        file.settings.custom_quality = Some(wanted);
        file.settings
            .select_quality_preset(super::super::QualityPreset::Custom);
        assert_eq!(normalize(&mut file).names(), [] as [String; 0]);
        assert_eq!(file.settings.custom_quality, Some(wanted));
    }

    #[test]
    fn still_and_video_apply_the_execution_dimension_limits() {
        let mut file = SettingsFile::default();
        file.settings.output.still.custom_width = u32::MAX;
        file.settings.output.still.custom_height = 0;
        file.settings.output.tilt_video.custom_width = 8192;
        file.settings.output.tilt_video.custom_height = 2161;
        let corrections = normalize(&mut file);
        let still = &file.settings.output.still;
        let video = &file.settings.output.tilt_video;
        assert_eq!((still.custom_width, still.custom_height), (8192, 16));
        assert_eq!((video.custom_width, video.custom_height), (8192, 2160));
        assert!(
            corrections
                .names()
                .iter()
                .any(|field| field == "settings.output.still.custom_width")
        );
        assert!(
            corrections
                .names()
                .iter()
                .any(|field| field == "settings.output.tilt_video.custom_height")
        );
    }

    /// The connection of a file with these `[settings.remote.connection]` lines, after the
    /// check, and the names of what was changed.
    fn read_connection(lines: &str) -> (WorkerSettings, Vec<String>) {
        let text = format!("[settings.remote.connection]\n{lines}\n");
        let mut file: SettingsFile = toml::from_str(&text).expect("parse");
        let report = normalize(&mut file);
        let connection = file.settings.remote.expect("remote").connection;
        (connection, report.names().to_vec())
    }

    /// The names a change of `key` gives, or none.
    fn named(changed: bool, key: &str) -> Vec<String> {
        if changed {
            vec![format!("settings.remote.connection.{key}")]
        } else {
            Vec::new()
        }
    }

    #[test]
    fn the_connection_values_are_limited_when_the_file_is_read() {
        assert_eq!(MAX_STREAM_CADENCE_MS, 5000);
        for (stored, read) in [
            (0_u32, 1_u32),
            (1, 1),
            (500, 500),
            (5000, 5000),
            (5001, 5000),
            (600_000, 5000),
            (u32::MAX, 5000),
        ] {
            let (connection, names) = read_connection(&format!("cadence_ms = {stored}"));
            assert_eq!(connection.cadence_ms, read, "{stored}");
            assert_eq!(names, named(stored != read, "cadence_ms"), "{stored}");
        }
        for (word, read, changed) in [
            ("DisplayOnly", TransferMode::LiveProgressive, true),
            ("LiveProgressive", TransferMode::LiveProgressive, false),
            ("FinalOnly", TransferMode::FinalOnly, false),
        ] {
            let (connection, names) = read_connection(&format!("transfer_mode = \"{word}\""));
            assert_eq!(connection.transfer_mode, read, "{word}");
            assert_eq!(names, named(changed, "transfer_mode"), "{word}");
        }
        for (stored, read, changed) in [
            ("{ Custom = 0 }", PreviewScale::Custom(1), true),
            ("{ Custom = 500 }", PreviewScale::Custom(100), true),
            ("\"Half\"", PreviewScale::Half, false),
        ] {
            let (connection, names) = read_connection(&format!("preview_scale = {stored}"));
            assert_eq!(connection.preview_scale, read, "{stored}");
            assert_eq!(names, named(changed, "preview_scale"), "{stored}");
        }
        let mut file: SettingsFile =
            toml::from_str("[settings]\nexposure = 1.0\n").expect("parse");
        assert_eq!(normalize(&mut file).names(), [] as [String; 0]);
        assert_eq!(file.settings.remote, None);
    }

    #[test]
    fn an_unturned_map_is_stored_as_positive_zero_and_left_out_of_the_file() {
        const USER: usize = 8;
        let mut file = SettingsFile::default();
        file.settings.env_map_yaw_deg = -0.0;
        file.settings.tray_reflection = -0.0;
        let mut preset = crate::settings::model::user_preset("Bench");
        preset.env_map_yaw_deg = -0.0;
        preset.tray_reflection = -0.0;
        file.presets.insert(USER, preset);

        let report = normalize(&mut file);

        assert_eq!(report.names(), [] as [String; 0]);
        let preset = &file.presets[USER];
        for value in [
            file.settings.env_map_yaw_deg,
            file.settings.tray_reflection,
            preset.env_map_yaw_deg,
            preset.tray_reflection,
        ] {
            assert_eq!(value.to_bits(), 0);
        }
        // The keys of the two tables themselves: the tilt video's table below `[settings]` has a
        // switch named `tray_reflection` of its own, which is written whatever it holds.
        for table in [
            toml::Table::try_from(&file.settings).expect("serialize"),
            toml::Table::try_from(preset).expect("serialize"),
        ] {
            for key in ["env_map_yaw_deg", "tray_reflection"] {
                assert!(!table.contains_key(key), "{key}: {table:?}");
            }
        }
    }

    #[test]
    fn a_checked_value_is_always_written_and_named_only_when_it_changed() {
        for (before, effective, named) in [
            (1.0_f32, 1.0_f32, 0),
            (1.0, 2.0, 1),
            (-0.0, 0.0, 0),
            (f32::NAN, 1.0, 1),
        ] {
            let mut report = Corrections::default();
            let mut field = before;
            report.set(&mut field, effective, "", "value");
            assert_eq!(report.names().len(), named, "{before} to {effective}");
            assert_eq!(field.to_bits(), effective.to_bits(), "{before}");
        }
        for (effective, named) in [(vec![1, 2], 0), (vec![3], 1)] {
            let mut report = Corrections::default();
            let mut field = vec![1, 2];
            report.set(&mut field, effective.clone(), "", "value");
            assert_eq!(report.names().len(), named, "{effective:?}");
            assert_eq!(field, effective);
        }
    }

    #[test]
    fn joined_corrections_keep_names_and_sentences() {
        let report = |name: &str, sentence: &str| {
            let mut report = Corrections::from_reading(Vec::new(), vec![name.to_owned()], None);
            report.tell(sentence.to_owned());
            report
        };
        let mut joined = report("a", "A.");
        joined.append(report("b", "B."));
        for _ in 0..2 {
            assert_eq!(joined.names(), ["a", "b"]);
            assert_eq!(joined.sentences(), ["A.", "B."]);
            joined.append(Corrections::default());
        }
    }

    #[test]
    fn preview_percent_scaling_widens_before_multiplying() {
        assert_eq!(
            PreviewScale::Full.resolve(u32::MAX, u32::MAX),
            (u32::MAX, u32::MAX)
        );
        assert_eq!(PreviewScale::Custom(0).resolve(0, 0), (1, 1));
        assert_eq!(PreviewScale::Custom(37).resolve(3840, 2160), (1420, 799));
    }
}
