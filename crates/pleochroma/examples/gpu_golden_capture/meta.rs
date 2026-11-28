//! `meta.json` parsing and cross-capture sanity checks for `gpu_golden_capture compare`.
//!
//! The capture side writes the file by hand (no JSON dependency), so this reads it back
//! with a tiny key search. Two captures are only comparable when they were taken on the
//! same adapter and driver with the same scenes (names, materials, sizes, samples, bounces,
//! sample offsets and estimators); when both used the same pipeline their stage ends and shader
//! hashes must also agree (a different hash means the shaders changed between the captures, which the
//! owner needs to know before reading a TOL or EXACT verdict). The scene list a comparison
//! walks is the one in `meta.json`, not the one of the running binary.

use std::path::Path;

/// One scene of a capture, as its `meta.json` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneMeta {
    /// File stem of the scene's `.f32` file.
    pub name: String,
    /// Material name.
    pub material: String,
    /// Frame width in pixels, as written.
    pub width: String,
    /// Frame height in pixels, as written.
    pub height: String,
    /// Samples per pixel, as written.
    pub spp: String,
    /// Maximum bounces, as written.
    pub max_bounces: String,
    /// First sample index, as written.
    pub sample_offset: String,
    /// The estimator word (`branching` or `collect`); a capture that names none is branching.
    pub estimator: String,
}

impl SceneMeta {
    /// `(width, height, spp)` when all three parse.
    #[must_use]
    pub fn dimensions(&self) -> Option<(u32, u32, u32)> {
        Some((
            self.width.parse().ok()?,
            self.height.parse().ok()?,
            self.spp.parse().ok()?,
        ))
    }
}

/// The fields of one capture's `meta.json` that decide whether two captures compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureMeta {
    /// Adapter name, vendor id, device id and backend, joined for display.
    pub adapter: String,
    /// Driver name and driver info, joined for display.
    pub driver: String,
    /// `pleochroma::BUILD_ID` of the capturing binary (informational: it changes with every
    /// source change).
    pub build_id: String,
    /// `megakernel` (one dispatch), `staged` (the default staged split) or `event`.
    pub pipeline: String,
    /// The stage ends the frame renderer ran with, comma-joined (`8,16`; empty for one dispatch
    /// or a pipeline without stages).
    pub stage_ends: String,
    /// Shader hash text exactly as written (`0x...`).
    pub shader_hash: String,
    /// The scenes in file order.
    pub scenes: Vec<SceneMeta>,
}

/// `text` escaped for a JSON string literal; control characters become spaces.
#[must_use]
pub fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Every value of `"key":` in `json`, in file order (strings unquoted).
fn all_values(json: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = json[from..].find(&needle) {
        let after = from + rel + needle.len();
        from = after;
        let rest = json[after..].trim_start();
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        let rest = rest.trim_start();
        if let Some(quoted) = rest.strip_prefix('"') {
            if let Some(end) = quoted.find('"') {
                out.push(quoted[..end].to_string());
            }
        } else {
            let end = rest.find([',', '\n', '}']).unwrap_or(rest.len());
            out.push(rest[..end].trim().to_string());
        }
    }
    out
}

fn first(json: &str, key: &str) -> String {
    all_values(json, key)
        .into_iter()
        .next()
        .unwrap_or_else(|| "?".to_string())
}

/// Parses the text of a `meta.json` written by `gpu_golden_capture capture`.
#[must_use]
pub fn parse_meta(json: &str) -> CaptureMeta {
    let adapter = format!(
        "{} vendor={} device={} backend={}",
        first(json, "name"),
        first(json, "vendor"),
        first(json, "device"),
        first(json, "backend"),
    );
    let driver = format!("{} {}", first(json, "driver"), first(json, "driver_info"));
    // The first `name` is the adapter's; the scenes' names follow.
    let names: Vec<String> = all_values(json, "name").into_iter().skip(1).collect();
    let materials = all_values(json, "material");
    let widths = all_values(json, "width");
    let heights = all_values(json, "height");
    let spps = all_values(json, "spp");
    let bounces = all_values(json, "max_bounces");
    let offsets = all_values(json, "sample_offset");
    let estimators = all_values(json, "estimator");
    let scenes = (0..spps.len())
        .map(|i| {
            let get = |v: &Vec<String>| v.get(i).cloned().unwrap_or_else(|| "?".to_string());
            SceneMeta {
                name: get(&names),
                material: get(&materials),
                width: get(&widths),
                height: get(&heights),
                spp: get(&spps),
                max_bounces: get(&bounces),
                sample_offset: get(&offsets),
                estimator: estimators
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| "branching".to_string()),
            }
        })
        .collect();
    CaptureMeta {
        adapter,
        driver,
        build_id: first(json, "build_id"),
        pipeline: first(json, "pipeline"),
        stage_ends: first(json, "stage_ends"),
        shader_hash: first(json, "shader_src_fnv1a64"),
        scenes,
    }
}

/// Reads and parses `<dir>/meta.json`.
///
/// # Errors
///
/// A readable message when the file is missing or unreadable.
pub fn read_meta(dir: &Path) -> Result<CaptureMeta, String> {
    let path = dir.join("meta.json");
    std::fs::read_to_string(&path)
        .map(|text| parse_meta(&text))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// What kind of difference makes two captures unreliable to compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MismatchKind {
    /// A different adapter.
    Adapter,
    /// The same adapter with a different driver.
    Driver,
    /// Different scenes, sizes, samples, bounces, offsets or estimators. Never waived.
    Scenes,
    /// A different shader hash within one pipeline.
    ShaderHash,
    /// Different stage ends within one pipeline.
    StageEnds,
}

/// One reason two captures do not compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    /// The kind, which decides the flag that waives it.
    pub kind: MismatchKind,
    /// A human-readable line.
    pub text: String,
}

/// Which mismatches the command line accepts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Waivers {
    /// `--allow-shader-change`: the shaders or the stage ends differ between the captures, on
    /// purpose.
    pub shader_change: bool,
    /// `--allow-adapter-mismatch`: the adapter or the driver differs.
    pub adapter: bool,
}

impl Mismatch {
    /// Whether `waivers` accept this mismatch. Scene differences are never accepted.
    #[must_use]
    pub const fn waived_by(&self, waivers: Waivers) -> bool {
        match self.kind {
            MismatchKind::Adapter | MismatchKind::Driver => waivers.adapter,
            MismatchKind::ShaderHash | MismatchKind::StageEnds => waivers.shader_change,
            MismatchKind::Scenes => false,
        }
    }
}

/// Everything that makes a comparison of `a` against `b` unreliable. Empty means the captures
/// are comparable. Different pipelines legitimately have different shader hashes, so the hash
/// is only compared within one pipeline.
#[must_use]
pub fn mismatches(a: &CaptureMeta, b: &CaptureMeta) -> Vec<Mismatch> {
    let mut out = Vec::new();
    if a.adapter != b.adapter {
        out.push(Mismatch {
            kind: MismatchKind::Adapter,
            text: format!(
                "adapter differs:\n    a: {}\n    b: {}",
                a.adapter, b.adapter
            ),
        });
    } else if a.driver != b.driver {
        out.push(Mismatch {
            kind: MismatchKind::Driver,
            text: format!("driver differs:\n    a: {}\n    b: {}", a.driver, b.driver),
        });
    }
    if a.scenes != b.scenes {
        out.push(Mismatch {
            kind: MismatchKind::Scenes,
            text: "scenes (names, materials, size, spp, bounces, sample offset, estimator) differ"
                .to_string(),
        });
    }
    if a.pipeline == b.pipeline && a.shader_hash != b.shader_hash {
        out.push(Mismatch {
            kind: MismatchKind::ShaderHash,
            text: format!(
                "shader hash differs within pipeline '{}': a={} b={}",
                a.pipeline, a.shader_hash, b.shader_hash
            ),
        });
    }
    if a.pipeline == b.pipeline && a.stage_ends != b.stage_ends {
        out.push(Mismatch {
            kind: MismatchKind::StageEnds,
            text: format!(
                "stage ends differ within pipeline '{}': a=[{}] b=[{}]",
                a.pipeline, a.stage_ends, b.stage_ends
            ),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(adapter: &str, pipeline: &str, hash: &str, spp: u32) -> String {
        format!(
            "{{\n  \"adapter\": {{\n    \"name\": \"{adapter}\",\n    \"vendor\": 4318,\n    \"device\": 9,\n    \"device_type\": \"DiscreteGpu\",\n    \"backend\": \"Vulkan\",\n    \"driver\": \"d\",\n    \"driver_info\": \"i\"\n  }},\n  \"date\": \"x\",\n  \"pipeline\": \"{pipeline}\",\n  \"shader_src_fnv1a64\": \"{hash}\",\n  \"scenes\": [\n    {{\n      \"name\": \"s1\",\n      \"file\": \"s1.f32\",\n      \"description\": \"d\",\n      \"width\": 32,\n      \"height\": 32,\n      \"spp\": {spp},\n      \"max_bounces\": 8,\n      \"sample_offset\": 0,\n      \"material\": \"Spinel\"\n    }}\n  ]\n}}\n"
        )
    }

    #[test]
    fn parses_adapter_pipeline_hash_and_scene_params() {
        let m = parse_meta(&sample("RTX", "event", "0xabc", 4));
        assert!(
            m.adapter
                .starts_with("RTX vendor=4318 device=9 backend=Vulkan")
        );
        assert_eq!(m.pipeline, "event");
        assert_eq!(m.shader_hash, "0xabc");
        assert_eq!(m.driver, "d i");
        assert_eq!(m.scenes.len(), 1);
        assert_eq!(m.scenes[0].name, "s1");
        assert_eq!(m.scenes[0].material, "Spinel");
        assert_eq!(m.scenes[0].spp, "4");
        assert_eq!(m.scenes[0].dimensions(), Some((32, 32, 4)));
        // A capture that names no estimator is a branching capture.
        assert_eq!(m.scenes[0].estimator, "branching");
    }

    #[test]
    fn identical_captures_have_no_mismatch() {
        let a = parse_meta(&sample("RTX", "event", "0xabc", 4));
        assert_eq!(mismatches(&a, &a.clone()), [] as [Mismatch; 0]);
    }

    #[test]
    fn adapter_and_params_and_same_pipeline_hash_mismatch_are_reported() {
        let a = parse_meta(&sample("RTX", "event", "0xabc", 4));
        let other_adapter = parse_meta(&sample("Radeon", "event", "0xabc", 4));
        let other_spp = parse_meta(&sample("RTX", "event", "0xabc", 8));
        let other_hash = parse_meta(&sample("RTX", "event", "0xdef", 4));
        assert_eq!(mismatches(&a, &other_adapter).len(), 1);
        assert_eq!(mismatches(&a, &other_spp).len(), 1);
        assert_eq!(mismatches(&a, &other_hash).len(), 1);
    }

    #[test]
    fn scene_name_material_and_estimator_are_compared() {
        let a = parse_meta(&sample("RTX", "event", "0xabc", 4));
        let mut renamed = a.clone();
        renamed.scenes[0].name = "other".to_string();
        let mut other_material = a.clone();
        other_material.scenes[0].material = "Ruby".to_string();
        let mut collecting = a.clone();
        collecting.scenes[0].estimator = "collect".to_string();
        for changed in [renamed, other_material, collecting] {
            let found = mismatches(&a, &changed);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].kind, MismatchKind::Scenes);
        }
    }

    #[test]
    fn each_flag_waives_only_its_own_mismatches() {
        let shader = Mismatch {
            kind: MismatchKind::ShaderHash,
            text: String::new(),
        };
        let adapter = Mismatch {
            kind: MismatchKind::Adapter,
            text: String::new(),
        };
        let scenes = Mismatch {
            kind: MismatchKind::Scenes,
            text: String::new(),
        };
        let shader_flag = Waivers {
            shader_change: true,
            adapter: false,
        };
        let adapter_flag = Waivers {
            shader_change: false,
            adapter: true,
        };
        assert!(shader.waived_by(shader_flag));
        assert!(!adapter.waived_by(shader_flag));
        assert!(adapter.waived_by(adapter_flag));
        assert!(!shader.waived_by(adapter_flag));
        let both = Waivers {
            shader_change: true,
            adapter: true,
        };
        assert!(!scenes.waived_by(both));
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_escape("a\"b\\c\nd"), "a\\\"b\\\\c d");
    }

    #[test]
    fn stage_ends_are_compared_within_one_pipeline_only() {
        let staged = parse_meta(&sample("RTX", "staged", "0xabc", 4));
        let mut other_ends = staged.clone();
        other_ends.stage_ends = "8,16".to_string();
        let found = mismatches(&staged, &other_ends);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, MismatchKind::StageEnds);
        assert!(found[0].waived_by(Waivers {
            shader_change: true,
            adapter: false,
        }));
        let mut other_pipeline = other_ends;
        other_pipeline.pipeline = "megakernel".to_string();
        assert_eq!(mismatches(&staged, &other_pipeline), [] as [Mismatch; 0]);
    }

    #[test]
    fn different_pipelines_do_not_compare_shader_hashes() {
        let mega = parse_meta(&sample("RTX", "megakernel", "0x111", 4));
        let event = parse_meta(&sample("RTX", "event", "0x222", 4));
        assert!(mismatches(&mega, &event).is_empty());
    }
}
