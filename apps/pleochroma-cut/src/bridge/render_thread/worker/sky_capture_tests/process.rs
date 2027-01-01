//! Runs each estimator in a clean libtest process and publishes only completed evidence.

use super::{FileSet, Light, SIDE, Stone, capture_app, capture_parent, engine_spec, reference};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::{Estimator, default_estimator, set_default_estimator},
    renderer::engine::RenderEngine,
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const MODE: &str = "PLEOCHROMA_SKY_CAPTURE_CHILD";
const DIRECTORY: &str = "PLEOCHROMA_SKY_CAPTURE_DIRECTORY";
const CAPTURE: &str = "capture_the_integrated_viewer_lighting";
const FRAME_COUNT: usize = 64;
const PIXEL_BYTES: usize = 3 * size_of::<f32>();

#[derive(Clone, Copy)]
enum Role {
    Branching,
    App,
}

impl Role {
    const fn name(self) -> &'static str {
        match self {
            Self::Branching => "legacy-branching",
            Self::App => "desktop-app",
        }
    }

    fn from_env(mode: &str) -> Result<Self, String> {
        match mode {
            "legacy-branching" => Ok(Self::Branching),
            "desktop-app" => Ok(Self::App),
            _ => Err("unknown viewer-lighting child mode".into()),
        }
    }

    const fn estimator(self) -> Estimator {
        match self {
            Self::Branching => Estimator::Branching,
            Self::App => Estimator::APP_DEFAULT,
        }
    }

    fn marker(self, stage: &str) -> String {
        format!("{}-{stage}", self.name())
    }
}

fn invocation() -> [String; 5] {
    // Rust's module path includes the crate name, which libtest's exact filter omits.
    let (_, module) = module_path!().split_once("::").expect("the test is in a library module");
    let module = module.strip_suffix("::process").expect("the test lives in the parent module");
    [
        "--exact".into(),
        format!("{module}::{CAPTURE}"),
        "--ignored".into(),
        "--test-threads=1".into(),
        "--nocapture".into(),
    ]
}

fn same_marker(files: &FileSet, role: Role, stage: &str) -> Result<(), String> {
    let path = files.dir.join(role.marker(stage));
    let bytes = fs::read(path).map_err(|why| format!("{} {stage} handshake missing: {why}", role.name()))?;
    if bytes == role.name().as_bytes() {
        Ok(())
    } else {
        Err(format!("{} {stage} handshake did not match", role.name()))
    }
}

fn run_child(files: &FileSet, role: Role) -> Result<(), String> {
    files.write(&role.marker("requested"), role.name().as_bytes());
    let exe = env::current_exe().map_err(|why| format!("could not locate the graphics test executable: {why}"))?;
    let status = Command::new(exe)
        .args(invocation())
        .env(MODE, role.name())
        .env(DIRECTORY, &files.dir)
        .stdin(Stdio::null())
        .status()
        .map_err(|why| format!("failed to launch {}: {why}", role.name()))?;
    if !status.success() {
        return Err(format!("{} failed before a usable capture receipt: {status}", role.name()));
    }
    same_marker(files, role, "started")?;
    same_marker(files, role, "finished")
}

fn exact_invocation(args: impl Iterator<Item = OsString>) -> bool {
    args.eq(invocation().map(OsString::from))
}

fn request(dir: PathBuf, args: impl Iterator<Item = OsString>) -> Result<FileSet, String> {
    if !exact_invocation(args) {
        return Err("a viewer-lighting child must be an exact, single-test invocation".into());
    }
    let valid_name = dir.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
        name.strip_prefix("run-").is_some_and(|suffix| !suffix.is_empty()
            && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric()))
    });
    if !valid_name || dir.parent() != Some(capture_parent().as_path())
        || !dir.is_dir() || dir.canonicalize().ok().as_ref() != Some(&dir)
    {
        return Err("the child must use its reserved viewer-lighting directory".into());
    }
    Ok(FileSet::at(dir))
}

fn child(mode: &str, dir: PathBuf) -> Result<(), String> {
    let role = Role::from_env(mode)?;
    let files = request(dir, env::args_os().skip(1))?;
    same_marker(&files, role, "requested")?;
    files.write(&role.marker("started"), role.name().as_bytes());
    // Each separately started test process sets its mode exactly once, before making even
    // the reference stone. The parent test process never changes the library global.
    set_default_estimator(role.estimator());
    match role {
        Role::Branching => write_legacy(&files),
        Role::App => {
            let legacy = LegacyControls::load(&files)?;
            capture_app(FileSet::at(files.dir.clone()), &legacy)?;
        }
    }
    assert_eq!(default_estimator(), role.estimator(), "the capture process changed estimator");
    files.write(&role.marker("finished"), role.name().as_bytes());
    Ok(())
}

pub(super) fn capture() -> Result<(), String> {
    match (env::var_os(MODE), env::var_os(DIRECTORY)) {
        (Some(mode), Some(dir)) => {
            let mode = mode.to_str().ok_or("the viewer-lighting mode is not UTF-8")?;
            child(mode, dir.into())
        }
        (None, None) => {
            let files = FileSet::new();
            run_child(&files, Role::Branching)?;
            run_child(&files, Role::App)?;
            publish(&files.dir)?;
            println!("Viewer lighting verification: {}", files.dir.display());
            Ok(())
        }
        _ => Err("incomplete viewer-lighting child request".into()),
    }
}

fn publish(dir: &Path) -> Result<(), String> {
    let candidate = dir.join("candidate-receipt.json");
    let bytes = fs::read(&candidate).map_err(|why| format!("the child left no receipt: {why}"))?;
    let proof: Value = serde_json::from_slice(&bytes).map_err(|why| format!("invalid child receipt: {why}"))?;
    let frames = proof["frames"].as_array().ok_or("child receipt lacks frames")?;
    let controls = proof["estimator_controls"].as_array().ok_or("child receipt lacks estimator controls")?;
    let paths = frames.iter().map(|frame| frame["png"].as_str()).collect::<Option<BTreeSet<_>>>()
        .ok_or("a child frame lacks its PNG")?;
    if proof["result"] != "pass" || proof["app_path_estimator"] != Estimator::APP_DEFAULT.cli_word()
        || frames.len() != FRAME_COUNT || paths.len() != FRAME_COUNT || controls.len() != 4
        || !paths.iter().all(|name| {
            Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-.".contains(&byte))
                && fs::symlink_metadata(dir.join(name)).is_ok_and(|info| info.is_file() && info.len() > 33)
        })
    {
        return Err("unverified child evidence cannot be published".into());
    }
    fs::hard_link(candidate, dir.join("receipt.json")).map_err(|why| format!("could not publish new receipt: {why}"))
}

const LEGACY_FRAMES: [(Light, &str); 2] = [
    (Light::Grading, "branching-grading-warm.xyz"),
    (Light::Hdr, "branching-hdr-warm.xyz"),
];

fn write_legacy(files: &FileSet) {
    let stone = Stone::new();
    let spec = engine_spec(RenderEngine::PathTraced);
    for (light, name) in LEGACY_FRAMES {
        let picture = reference::warm(&stone, spec, light);
        let bytes: Vec<_> = picture.iter().flat_map(|pixel| pixel.to_array().into_iter()
            .flat_map(f32::to_le_bytes)).collect();
        files.write(name, &bytes);
    }
}

fn load_legacy(files: &FileSet, name: &str) -> Result<Vec<Vec3>, String> {
    let path = files.dir.join(name);
    let expected = (SIDE * SIDE) as usize * PIXEL_BYTES;
    let metadata = fs::symlink_metadata(&path).map_err(|why| format!("missing {name}: {why}"))?;
    if !metadata.is_file() || metadata.len() != expected as u64 {
        return Err(format!("unverified Branching frame {name}"));
    }
    let bytes = fs::read(path).map_err(|why| format!("unreadable {name}: {why}"))?;
    if bytes.len() != expected {
        return Err(format!("truncated Branching frame {name}"));
    }
    let pixels = bytes.as_chunks::<PIXEL_BYTES>().0.iter().map(|pixel| {
        let channel = |start| f32::from_le_bytes(pixel[start..start + 4].try_into().expect("one XYZ word"));
        Vec3::new(channel(0), channel(4), channel(8))
    }).collect::<Vec<_>>();
    reference::validate_picture(&pixels);
    Ok(pixels)
}

#[test]
fn the_child_filter_cannot_fall_back_to_zero_or_multiple_tests() {
    let args = invocation();
    assert_eq!(args[1], "bridge::render_thread::worker::sky_capture_tests::capture_the_integrated_viewer_lighting");
    assert!(exact_invocation(args.clone().map(OsString::from).into_iter()));
    for (field, wrong) in [(0, "--include-ignored"), (1, "wrong_name"), (3, "--test-threads=2")] {
        let mut changed = args.clone();
        changed[field] = wrong.into();
        assert!(!exact_invocation(changed.map(OsString::from).into_iter()));
    }
}

pub(super) struct LegacyControls {
    grading: Vec<Vec3>,
    hdr: Vec<Vec3>,
}

impl LegacyControls {
    fn load(files: &FileSet) -> Result<Self, String> {
        let [(_, grading), (_, hdr)] = LEGACY_FRAMES;
        Ok(Self { grading: load_legacy(files, grading)?, hdr: load_legacy(files, hdr)? })
    }

    pub(super) const fn for_light(&self, light: Light) -> Option<&[Vec3]> {
        match light {
            Light::Grading => Some(self.grading.as_slice()),
            Light::Hdr => Some(self.hdr.as_slice()),
            Light::Contrast | Light::Tent => None,
        }
    }
}
