//! The hand-written JSON of the run record: the build and driver identity keys and the
//! per-record objects of the furnace, ULP and image comparisons. Split out of `summary.rs`
//! unchanged; the recorder in the parent module assembles them into the report.

use pleochroma::renderer::{
    gpu::estimator_check::FurnaceComponents,
    harness_summary::{json_number, json_string, unit_digests_array_json},
};

use super::{FurnaceRecord, ImageRecord, RunHeader, UlpRecord};

/// The keys that tie a record to the build and the driver it was made on: the crate
/// version, the source hash, the digest of every WGSL unit, the adapter's driver, its driver info
/// and feature set, and the cargo features of the harness build.
pub(super) fn identity_json(header: &RunHeader<'_>) -> String {
    let digests = unit_digests_array_json(pleochroma::SHADER_UNIT_DIGESTS.iter().copied());
    let quoted = |names: &[&str]| {
        names
            .iter()
            .map(|name| json_string(name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let adapter_features: Vec<&str> = header.features.iter().map(String::as_str).collect();
    let mut enabled = vec!["gpu"];
    if cfg!(feature = "gpu-self-test") {
        enabled.push("gpu-self-test");
    }
    if cfg!(feature = "stone-shadow") {
        enabled.push("stone-shadow");
    }
    format!(
        "  \"version\": {},\n  \"source_hash\": {},\n  \"shader_unit_digests\": {},\n  \
         \"adapter_driver\": {},\n  \"adapter_driver_info\": {},\n  \"adapter_features\": [{}],\n  \
         \"enabled_features\": [{}],\n",
        json_string(pleochroma::VERSION),
        json_string(pleochroma::SOURCE_HASH),
        digests,
        json_string(header.driver),
        json_string(header.driver_info),
        quoted(&adapter_features),
        quoted(&enabled),
    )
}

impl FurnaceRecord {
    /// The record as one indented JSON object of the `furnace` array.
    pub(super) fn to_json(&self) -> String {
        let r = &self.result;
        let components = r
            .gpu_components
            .as_ref()
            .map_or_else(|| "null".to_owned(), components_json);
        format!(
            "    {{ \"label\": {}, \"passed\": {}, \"analytic_target\": {}, \"cpu_mean\": {}, \
             \"gpu_mean\": {}, \"cpu_relative_error\": {}, \"gpu_relative_error\": {}, \
             \"cpu_gpu_z\": [{}, {}, {}], \"decomposition\": {} }}",
            json_string(&self.label),
            self.passed,
            xyz_json(r.analytic_target.to_array()),
            xyz_json(r.cpu_mean.to_array()),
            xyz_json(r.gpu_mean.to_array()),
            json_number(f64::from(r.cpu_relative_error)),
            json_number(f64::from(r.gpu_relative_error)),
            json_number(r.cpu_gpu_z[0]),
            json_number(r.cpu_gpu_z[1]),
            json_number(r.cpu_gpu_z[2]),
            components,
        )
    }
}

/// A color triple as a JSON array.
fn xyz_json(xyz: [f32; 3]) -> String {
    format!(
        "[{}, {}, {}]",
        json_number(f64::from(xyz[0])),
        json_number(f64::from(xyz[1])),
        json_number(f64::from(xyz[2]))
    )
}

/// The diagnostic decomposition of a furnace result as a JSON object.
fn components_json(c: &FurnaceComponents) -> String {
    let samples: Vec<String> = c.samples.iter().map(|sample| {
        let continuation = sample.continuation_xyz.map_or_else(|| "null".to_owned(), |v| xyz_json(v.to_array()));
        let residual = sample.residual_xyz.map_or_else(|| "null".to_owned(), |v| xyz_json(v.to_array()));
        format!("{{ \"reason\": {}, \"pixel\": {}, \"sample\": {}, \"final_xyz\": {}, \"continuation_xyz\": {}, \"residual_xyz\": {} }}",
            json_string(sample.reason), sample.pixel, sample.sample, xyz_json(sample.final_xyz.to_array()), continuation, residual)
    }).collect();
    format!(
        "{{ \"diagnostic_only\": true, \"residual_includes_integration_roundoff\": true, \
         \"continuation_includes_surface_nee\": true, \"residual_estimates\": \"hg_scatter_nee\", \
         \"expected_samples\": {}, \"valid_samples\": {}, \"malformed_buffers\": {}, \
         \"non_finite_samples\": {}, \"malformed_compat_samples\": {}, \"negative_residual_samples\": {}, \
         \"final_mean\": {}, \"continuation_mean\": {}, \"residual_mean\": {}, \
         \"residual_abs_floor\": {}, \"residual_rel_floor\": {}, \"samples\": [{}] }}",
        c.expected_samples,
        c.valid_samples,
        c.malformed_buffers,
        c.non_finite_samples,
        c.malformed_compat_samples,
        c.negative_residual_samples,
        xyz_json(c.final_mean.to_array()),
        xyz_json(c.continuation_mean.to_array()),
        xyz_json(c.residual_mean.to_array()),
        json_number(f64::from(c.residual_abs_floor)),
        json_number(f64::from(c.residual_rel_floor)),
        samples.join(", "),
    )
}

impl UlpRecord {
    /// The record as one indented JSON object of the `ulp` array.
    pub(super) fn to_json(&self) -> String {
        let budget = self
            .budget
            .map_or_else(|| "null".to_owned(), |b| b.to_string());
        format!(
            "    {{ \"tier\": {}, \"label\": {}, \"comparisons\": {}, \"max_genuine_ulp\": {}, \
             \"max_raw_ulp\": {}, \"exempted\": {}, \"budget\": {budget}, \"passed\": {} }}",
            json_string(self.tier.label()),
            json_string(&self.label),
            self.comparisons,
            self.max_genuine_ulp,
            self.max_raw_ulp,
            self.exempted,
            self.passed
        )
    }
}

impl ImageRecord {
    /// The record as one indented JSON object of the `images` array.
    pub(super) fn to_json(&self) -> String {
        let failing = self
            .failing_channels
            .iter()
            .map(|&channel| json_string(["X", "Y", "Z"].get(channel).copied().unwrap_or("?")))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "    {{ \"label\": {}, \"width\": {}, \"height\": {}, \"total_pixels\": {}, \
             \"cpu_samples_per_pixel\": {}, \"gpu_samples_per_pixel\": {}, \"mean_z\": {}, \
             \"over_3_sigma_count\": {}, \"over_3_sigma_expected_fraction\": {}, \
             \"max_abs_z\": {}, \"largest_cluster\": {}, \"failing_channels\": [{failing}], \
             \"passed\": {} }}",
            json_string(&self.label),
            self.width,
            self.height,
            self.total_pixels,
            self.cpu_samples_per_pixel,
            self.gpu_samples_per_pixel,
            json_number(self.mean_z),
            self.over_3_sigma_count,
            json_number(self.over_3_sigma_expected_fraction),
            json_number(self.max_abs_z),
            self.largest_cluster,
            self.passed
        )
    }
}
