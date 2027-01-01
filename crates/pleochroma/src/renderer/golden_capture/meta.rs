//! `meta.json` parsing and cross-capture sanity checks for `gpu_golden_capture compare`.
//!
//! The capture side writes the file by hand (no JSON dependency), so this reads it back
//! with the strict reader of [`super::json`] (unique keys, required fields). Two captures are only comparable when they were taken on the
//! same adapter and driver with the same scenes (names, materials, sizes, samples, bounces,
//! sample offsets and estimators); when both used the same pipeline their stage ends and shader
//! hashes must also agree (a different hash means the shaders changed between the captures, which the
//! owner needs to know before reading a TOL or EXACT verdict). The scene list a comparison
//! walks is the one in `meta.json`, not the one of the running binary.

use std::path::Path;

use super::json::{self, Json};

/// One scene of a capture, as its `meta.json` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneMeta {
    /// The scene's name.
    pub name: String,
    /// The scene's `.f32` file name, as `meta.json` lists it.
    pub file: String,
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

/// The `meta_version` this reader decodes. A file without the key is a version-0 capture (before
/// the key and the scene `file` existed): it still loads, each scene's file being `<name>.f32`.
pub const META_VERSION: u32 = 1;

/// The text of the string or number member `key` of `object`.
fn required<'a>(object: &'a Json, key: &str, owner: &str) -> Result<&'a str, String> {
    object
        .get(key)
        .and_then(Json::scalar_text)
        .ok_or_else(|| format!("meta.json: {owner} has no `{key}`"))
}

/// A scene file name: one plain name that ends in `.f32`, never a path.
fn is_plain_scene_file(file: &str) -> bool {
    file.len() > ".f32".len()
        && file.as_bytes().ends_with(b".f32")
        && !file.contains(['/', '\\', ':'])
        && !file.starts_with('.')
}

/// One scene of the `scenes` array.
fn scene_from(entry: &Json, index: usize, legacy: bool) -> Result<SceneMeta, String> {
    let owner = format!("scene {index}");
    let text = |key: &str| required(entry, key, &owner).map(str::to_owned);
    // A version-0 manifest (written before `file` existed) has no `file`: the old writer and the
    // old comparison named every scene's buffer `<name>.f32`, so that is the file it means.
    let file = if legacy && entry.get("file").is_none() {
        format!("{}.f32", text("name")?)
    } else {
        text("file")?
    };
    if !is_plain_scene_file(&file) {
        return Err(format!(
            "meta.json: {owner} names the file `{file}`, not a plain .f32 file name"
        ));
    }
    Ok(SceneMeta {
        name: text("name")?,
        file,
        material: text("material")?,
        width: text("width")?,
        height: text("height")?,
        spp: text("spp")?,
        max_bounces: text("max_bounces")?,
        sample_offset: text("sample_offset")?,
        // A capture that names no estimator is a branching capture.
        estimator: entry
            .get("estimator")
            .and_then(Json::scalar_text)
            .unwrap_or("branching")
            .to_owned(),
    })
}

/// The scenes of a capture: at least one, with unique names and unique files.
fn scenes_from(root: &Json, legacy: bool) -> Result<Vec<SceneMeta>, String> {
    let entries = root
        .get("scenes")
        .and_then(Json::items)
        .ok_or("meta.json: no `scenes` array")?;
    let scenes = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| scene_from(entry, index, legacy))
        .collect::<Result<Vec<_>, _>>()?;
    if scenes.is_empty() {
        return Err("meta.json: the scene list is empty".to_owned());
    }
    for (index, scene) in scenes.iter().enumerate() {
        for other in &scenes[..index] {
            if other.name == scene.name {
                return Err(format!(
                    "meta.json: the scene name `{}` appears twice",
                    scene.name
                ));
            }
            if other.file == scene.file {
                return Err(format!(
                    "meta.json: the file `{}` appears twice",
                    scene.file
                ));
            }
        }
    }
    Ok(scenes)
}

/// Parses the text of a `meta.json` written by `gpu_golden_capture capture`.
///
/// The text is decoded as JSON with unique keys. The adapter (name, vendor, device, backend,
/// driver, driver info), the pipeline, the shader hash and every scene field are required; a
/// capture of before `build_id` or `stage_ends` existed reads them as `?`.
///
/// # Errors
///
/// A one-line message for malformed JSON, an unknown `meta_version`, a missing required field,
/// a scene file that is not a plain file name, or a duplicate scene name or file.
pub fn parse_meta(json: &str) -> Result<CaptureMeta, String> {
    let root = json::parse(json).map_err(|e| format!("meta.json: {e}"))?;
    let legacy = root.get("meta_version").is_none();
    let version_ok = root.get("meta_version").is_none_or(|version| {
        version
            .scalar_text()
            .and_then(|text| text.parse::<u32>().ok())
            == Some(META_VERSION)
    });
    if !version_ok {
        return Err(format!("meta.json: meta_version is not {META_VERSION}"));
    }
    let adapter = root
        .get("adapter")
        .ok_or("meta.json: no `adapter` object")?;
    let field = |key: &str| required(adapter, key, "the adapter");
    let optional = |key: &str| {
        root.get(key)
            .and_then(Json::scalar_text)
            .unwrap_or("?")
            .to_owned()
    };
    Ok(CaptureMeta {
        adapter: format!(
            "{} vendor={} device={} backend={}",
            field("name")?,
            field("vendor")?,
            field("device")?,
            field("backend")?,
        ),
        driver: format!("{} {}", field("driver")?, field("driver_info")?),
        build_id: optional("build_id"),
        pipeline: required(&root, "pipeline", "the capture")?.to_owned(),
        stage_ends: optional("stage_ends"),
        shader_hash: required(&root, "shader_src_fnv1a64", "the capture")?.to_owned(),
        scenes: scenes_from(&root, legacy)?,
    })
}

/// Reads and parses `<dir>/meta.json`.
///
/// # Errors
///
/// A readable message when the file is missing, unreadable or not a valid `meta.json`.
pub fn read_meta(dir: &Path) -> Result<CaptureMeta, String> {
    let path = dir.join("meta.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    parse_meta(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The scene a bare `.f32` file stands for, found through the `meta.json` of the directory the
/// file lies in: the scene whose `file` is the file's name.
///
/// # Errors
///
/// A message when the file's name is not listed, so identical bytes of an unlisted file are
/// never compared as a scene.
pub fn scene_of_file<'a>(meta: &'a CaptureMeta, file: &Path) -> Result<&'a SceneMeta, String> {
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no file name", file.display()))?;
    meta.scenes
        .iter()
        .find(|scene| scene.file == name)
        .ok_or_else(|| format!("{name} is not listed in the meta.json beside it"))
}

/// Whether `dir` exists and holds anything. A capture only goes into a missing or empty
/// directory: files of an earlier or half-finished capture beside the new `meta.json` would pass
/// for one capture.
#[must_use]
pub fn directory_is_occupied(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

/// The sibling directory a capture into `out` is written to first (`<out>.partial`). It becomes
/// `out` only when every scene and `meta.json` are written, so `out` never holds a capture that
/// died midway.
#[must_use]
pub fn staging_directory(out: &Path) -> std::path::PathBuf {
    let mut name = out
        .file_name()
        .map_or_else(std::ffi::OsString::new, std::ffi::OsString::from);
    name.push(".partial");
    out.with_file_name(name)
}

/// Moves a finished capture from `staging` to `out`, which must be missing or empty.
///
/// # Errors
///
/// [`std::io::ErrorKind::AlreadyExists`] when `out` holds anything, or the I/O error of the move.
pub fn publish_capture(staging: &Path, out: &Path) -> std::io::Result<()> {
    if directory_is_occupied(out) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} is not empty", out.display()),
        ));
    }
    match std::fs::remove_dir(out) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::rename(staging, out)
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

/// How a `stage_ends` value reads in a mismatch line: a `meta.json` written before the
/// key existed parses as `?`, and the line says so, so the difference reads as "re-capture", not as
/// two different runs.
fn stage_ends_label(value: &str) -> String {
    if value == "?" {
        "not recorded: the capture predates stage_ends, re-capture it".to_string()
    } else {
        value.to_string()
    }
}

/// One line per difference of two scene lists, scenes paired by name.
///
/// A differing field is named with both values; a scene only one list has is named with that
/// list; lists that differ in order only say so.
fn scene_differences(a: &[SceneMeta], b: &[SceneMeta]) -> Vec<String> {
    let mut lines = Vec::new();
    for left in a {
        let Some(right) = b.iter().find(|scene| scene.name == left.name) else {
            lines.push(format!("scene {} is listed in <a> only", left.name));
            continue;
        };
        let fields = [
            ("file", &left.file, &right.file),
            ("material", &left.material, &right.material),
            ("width", &left.width, &right.width),
            ("height", &left.height, &right.height),
            ("spp", &left.spp, &right.spp),
            ("max_bounces", &left.max_bounces, &right.max_bounces),
            ("sample_offset", &left.sample_offset, &right.sample_offset),
            ("estimator", &left.estimator, &right.estimator),
        ];
        lines.extend(
            fields
                .into_iter()
                .filter(|(_, x, y)| x != y)
                .map(|(field, x, y)| format!("scene {}: {field} a={x} b={y}", left.name)),
        );
    }
    lines.extend(
        b.iter()
            .filter(|right| a.iter().all(|left| left.name != right.name))
            .map(|right| format!("scene {} is listed in <b> only", right.name)),
    );
    if lines.is_empty() {
        lines.push("the same scenes are listed in a different order".to_owned());
    }
    lines
}

/// Everything that makes a comparison of `a` against `b` unreliable.
///
/// Empty means the captures are comparable. Different pipelines legitimately have different shader hashes, so the hash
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
            text: format!(
                "scenes differ:\n    {}",
                scene_differences(&a.scenes, &b.scenes).join("\n    ")
            ),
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
                a.pipeline,
                stage_ends_label(&a.stage_ends),
                stage_ends_label(&b.stage_ends)
            ),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample documents are well-formed, so a parse failure here is a test bug.
    fn parse_meta(json: &str) -> CaptureMeta {
        super::parse_meta(json).expect("the sample parses")
    }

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

    /// Scene name, material and estimator differences are scene mismatches.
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

    /// `--allow-shader-change` never waives an adapter difference and the reverse;
    /// scene differences are never waived.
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

    /// A capture directory that holds files of an earlier or half-finished capture is
    /// refused; a missing or empty one is accepted.
    #[test]
    fn capture_directory_must_be_missing_or_empty() {
        let dir = std::env::temp_dir().join("gpu_golden_capture_fresh_directory_test");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!directory_is_occupied(&dir), "missing directory");
        std::fs::create_dir_all(&dir).expect("the temp directory can be created");
        assert!(!directory_is_occupied(&dir), "empty directory");
        std::fs::write(dir.join("scene01.f32"), b"x").expect("a file can be written");
        let occupied = directory_is_occupied(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(occupied, "a directory with a leftover file");
    }

    /// A capture is written to `<out>.partial` and appears under `out` only when
    /// published; an unpublished capture leaves `out` missing, and `out` is never overwritten.
    #[test]
    fn a_capture_appears_under_its_name_only_when_published() {
        let root = std::env::temp_dir().join("gpu_golden_capture_publish_test");
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("baseline");
        let staging = staging_directory(&out);
        assert_eq!(staging, root.join("baseline.partial"));
        std::fs::create_dir_all(&staging).expect("the staging directory can be created");
        std::fs::write(staging.join("scene01.f32"), b"x").expect("a file can be written");
        assert!(!out.exists(), "a capture in progress is not under its name");
        publish_capture(&staging, &out).expect("a finished capture is published");
        let published = out.join("scene01.f32").exists() && !staging.exists();
        std::fs::create_dir_all(&staging).expect("a second staging directory");
        let refused = publish_capture(&staging, &out).expect_err("an occupied out is refused");
        let _ = std::fs::remove_dir_all(&root);
        assert!(published, "files moved, staging gone");
        assert_eq!(refused.kind(), std::io::ErrorKind::AlreadyExists);
    }

    /// Quotes, backslashes and control characters of adapter names and dates cannot
    /// break the `meta.json` string literals.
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

    /// A `meta.json` with no `stage_ends` key parses as `?`, differs from a new capture
    /// of the same pipeline (waived only by `--allow-shader-change`), and the line names the cause.
    #[test]
    fn an_old_meta_without_stage_ends_is_reported_as_not_recorded() {
        let new = parse_meta(&sample("RTX", "staged", "0xabc", 4).replace(
            "\"pipeline\": \"staged\",",
            "\"pipeline\": \"staged\",\n  \"stage_ends\": \"5,12\",",
        ));
        assert_eq!(new.stage_ends, "5,12");
        let old = parse_meta(&sample("RTX", "staged", "0xabc", 4));
        assert_eq!(old.stage_ends, "?", "an old capture has no recorded ends");
        let found = mismatches(&old, &new);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, MismatchKind::StageEnds);
        assert!(found[0].text.contains("not recorded"), "{}", found[0].text);
        assert!(found[0].text.contains("b=[5,12]"), "{}", found[0].text);
    }

    #[test]
    fn different_pipelines_do_not_compare_shader_hashes() {
        let mega = parse_meta(&sample("RTX", "megakernel", "0x111", 4));
        let event = parse_meta(&sample("RTX", "event", "0x222", 4));
        assert_eq!(mismatches(&mega, &event), [] as [Mismatch; 0]);
    }
}
