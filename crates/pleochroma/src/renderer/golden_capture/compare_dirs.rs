//! The comparison of two capture directories: every scene the `meta.json` lists, from both.
//!
//! The scene list is the same for both captures (the cross-capture checks of [`super::meta`] have
//! refused a different one), so a scene whose file is missing from either directory is reported as
//! missing beside the compared ones, never skipped: a missing file would otherwise shrink the
//! comparison silently. A comparison with a missing scene does not pass.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use super::{
    compare::{ComparisonResult, compare_buffers, read_f32_buffer},
    meta::{CaptureMeta, scene_of_file},
};

/// Which of the two captures of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capture {
    /// The first directory.
    A,
    /// The second directory.
    B,
}

impl Capture {
    /// The label the tool prints for the capture.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::A => "<a>",
            Self::B => "<b>",
        }
    }
}

/// Why two capture directories do not compare.
#[derive(Debug)]
pub enum CompareDirsError {
    /// A scene's width, height or sample count in `meta.json` is not a number.
    UnreadableSize {
        /// The scene's name.
        scene: String,
    },
    /// A scene's file does not exist in a capture directory.
    MissingFile {
        /// The capture that lacks it.
        capture: Capture,
        /// The scene's file.
        path: PathBuf,
    },
    /// A bare file is not a scene its own directory's `meta.json` lists.
    NotListed {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },
    /// Two bare files stand for different scenes (name, material, size, samples, bounces,
    /// offset or estimator differ), so their bytes are not two captures of one scene.
    DifferentScenes {
        /// The scene of the first file.
        a: String,
        /// The scene of the second file.
        b: String,
    },
    /// A scene's file exists but cannot be read as a sum buffer of the listed size.
    Unreadable {
        /// The scene's file.
        path: PathBuf,
        /// The read failure.
        source: std::io::Error,
    },
}

impl fmt::Display for CompareDirsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnreadableSize { scene } => write!(
                f,
                "scene {scene} has an unreadable size or sample count in meta.json"
            ),
            Self::MissingFile { capture, path } => {
                write!(f, "missing file in {}: {}", capture.label(), path.display())
            }
            Self::NotListed { path, reason } => {
                write!(f, "{} is not a listed scene: {reason}", path.display())
            }
            Self::DifferentScenes { a, b } => {
                write!(f, "the two files are different scenes: <a> {a}, <b> {b}")
            }
            Self::Unreadable { path, source } => {
                write!(f, "cannot read {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for CompareDirsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unreadable { source, .. } => Some(source),
            Self::UnreadableSize { .. }
            | Self::MissingFile { .. }
            | Self::NotListed { .. }
            | Self::DifferentScenes { .. } => None,
        }
    }
}

/// `file` when it exists, else the error that names the capture it is missing from.
fn require_file(file: PathBuf, capture: Capture) -> Result<PathBuf, CompareDirsError> {
    if file.exists() {
        Ok(file)
    } else {
        Err(CompareDirsError::MissingFile {
            capture,
            path: file,
        })
    }
}

/// A listed scene for which at least one capture has no file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingScene {
    /// The scene's name.
    pub scene: String,
    /// The missing files, the first capture's before the second's.
    pub files: Vec<(Capture, PathBuf)>,
}

/// The outcome of a directory comparison: every listed scene is either compared or missing.
#[derive(Debug)]
pub struct DirectoryComparison {
    /// The number of scenes `meta.json` lists.
    pub listed: usize,
    /// The compared scenes, in list order.
    pub results: Vec<ComparisonResult>,
    /// The scenes that lack a file, in list order.
    pub missing: Vec<MissingScene>,
}

/// Compares every scene `meta` lists, from the two capture directories.
///
/// # Errors
///
/// A scene whose size does not parse, or whose existing file cannot be read, ends the
/// comparison with that error. A scene with a missing file is listed in
/// [`DirectoryComparison::missing`] and the other scenes are still compared.
pub fn compare_directories(
    path_a: &Path,
    path_b: &Path,
    meta: &CaptureMeta,
) -> Result<DirectoryComparison, CompareDirsError> {
    let mut results = Vec::new();
    let mut missing = Vec::new();
    for scene in &meta.scenes {
        let Some((width, height, spp)) = scene.dimensions() else {
            return Err(CompareDirsError::UnreadableSize {
                scene: scene.name.clone(),
            });
        };
        let file_a = path_a.join(&scene.file);
        let file_b = path_b.join(&scene.file);
        let files: Vec<_> = [(Capture::A, &file_a), (Capture::B, &file_b)]
            .into_iter()
            .filter(|(_, file)| !file.exists())
            .map(|(capture, file)| (capture, file.clone()))
            .collect();
        if !files.is_empty() {
            missing.push(MissingScene {
                scene: scene.name.clone(),
                files,
            });
            continue;
        }
        let num_pixels = (width * height) as usize;
        let read = |path: &PathBuf| {
            read_f32_buffer(path, num_pixels).map_err(|source| CompareDirsError::Unreadable {
                path: path.clone(),
                source,
            })
        };
        let buf_a = read(&file_a)?;
        let buf_b = read(&file_b)?;
        results.push(compare_buffers(
            &scene.name,
            &buf_a,
            &buf_b,
            width,
            height,
            spp,
        ));
    }
    Ok(DirectoryComparison {
        listed: meta.scenes.len(),
        results,
        missing,
    })
}

/// Compares two bare `.f32` files as one scene.
///
/// Each file is looked up in the `meta.json` of its own directory (`meta_a` for `path_a`,
/// `meta_b` for `path_b`), both entries must be the same scene, and the buffers are read with
/// that scene's own size and sample count, not a default.
///
/// # Errors
///
/// A file no manifest lists, two files of different scenes, an unreadable size, or a file that
/// is missing or has another byte length than the listed size.
pub fn compare_listed_files(
    (path_a, meta_a): (&Path, &CaptureMeta),
    (path_b, meta_b): (&Path, &CaptureMeta),
) -> Result<ComparisonResult, CompareDirsError> {
    let not_listed = |path: &Path, reason: String| CompareDirsError::NotListed {
        path: path.to_path_buf(),
        reason,
    };
    let scene_a = scene_of_file(meta_a, path_a).map_err(|reason| not_listed(path_a, reason))?;
    let scene_b = scene_of_file(meta_b, path_b).map_err(|reason| not_listed(path_b, reason))?;
    if scene_a != scene_b {
        return Err(CompareDirsError::DifferentScenes {
            a: scene_a.name.clone(),
            b: scene_b.name.clone(),
        });
    }
    let Some((width, height, spp)) = scene_a.dimensions() else {
        return Err(CompareDirsError::UnreadableSize {
            scene: scene_a.name.clone(),
        });
    };
    let num_pixels = (width * height) as usize;
    let read = |path: &Path, capture: Capture| {
        require_file(path.to_path_buf(), capture)?;
        read_f32_buffer(path, num_pixels).map_err(|source| CompareDirsError::Unreadable {
            path: path.to_path_buf(),
            source,
        })
    };
    let buf_a = read(path_a, Capture::A)?;
    let buf_b = read(path_b, Capture::B)?;
    Ok(compare_buffers(
        &scene_a.name,
        &buf_a,
        &buf_b,
        width,
        height,
        spp,
    ))
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::{Capture, CompareDirsError, compare_directories};
    use crate::renderer::golden_capture::{
        compare::{Verdict, write_f32_buffer},
        meta::{CaptureMeta, SceneMeta},
    };

    fn scene(name: &str, width: &str) -> SceneMeta {
        SceneMeta {
            name: name.to_owned(),
            file: format!("{name}.f32"),
            material: "Diamond".to_owned(),
            width: width.to_owned(),
            height: "2".to_owned(),
            spp: "4".to_owned(),
            max_bounces: "10".to_owned(),
            sample_offset: "0".to_owned(),
            estimator: "branching".to_owned(),
        }
    }

    fn meta(scenes: Vec<SceneMeta>) -> CaptureMeta {
        CaptureMeta {
            adapter: String::new(),
            driver: String::new(),
            build_id: String::new(),
            pipeline: "megakernel".to_owned(),
            stage_ends: String::new(),
            shader_hash: "0x0".to_owned(),
            scenes,
        }
    }

    /// A fresh pair of capture directories holding a file for each `(scene, in_a, in_b)`.
    fn directories(
        case: &str,
        files: &[(&str, bool, bool)],
    ) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "pleochroma_compare_dirs_{case}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let (dir_a, dir_b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&dir_a).expect("directory a");
        std::fs::create_dir_all(&dir_b).expect("directory b");
        let buffer = vec![Vec3::new(1.0, 2.0, 3.0); 4];
        for (name, in_a, in_b) in files {
            for (present, dir) in [(in_a, &dir_a), (in_b, &dir_b)] {
                if *present {
                    write_f32_buffer(&dir.join(format!("{name}.f32")), &buffer).expect("file");
                }
            }
        }
        (dir_a, dir_b)
    }

    /// A scene's name with whether it exists in capture A and in capture B.
    type SceneFiles<'a> = Vec<(&'a str, bool, bool)>;

    /// A case name, its scene files and the missing files the comparison names per scene.
    type MissingCase<'a> = (&'a str, SceneFiles<'a>, Vec<(&'a str, Vec<Capture>)>);

    /// A scene that `meta.json` lists but a capture lacks is reported missing with the
    /// capture it is missing from, wherever it sits in the list, and the other scene is still
    /// compared; a scene whose size is not a number or whose file is shorter than its size fails;
    /// a complete pair compares.
    #[test]
    fn a_scene_missing_from_a_capture_fails_the_directory_comparison() {
        let two = || meta(vec![scene("first", "2"), scene("second", "2")]);
        // (case, files, expected missing scenes)
        let cases: Vec<MissingCase<'_>> = vec![
            (
                "second_missing_in_a",
                vec![("first", true, true), ("second", false, true)],
                vec![("second", vec![Capture::A])],
            ),
            (
                "second_missing_in_b",
                vec![("first", true, true), ("second", true, false)],
                vec![("second", vec![Capture::B])],
            ),
            (
                "first_missing_in_a",
                vec![("first", false, true), ("second", true, true)],
                vec![("first", vec![Capture::A])],
            ),
            (
                "first_missing_in_b",
                vec![("first", true, false), ("second", true, true)],
                vec![("first", vec![Capture::B])],
            ),
            (
                "both_missing_names_both",
                vec![("first", false, false), ("second", true, true)],
                vec![("first", vec![Capture::A, Capture::B])],
            ),
            (
                "no_scene_missing",
                vec![("first", true, true), ("second", true, true)],
                Vec::new(),
            ),
        ];
        for (case, files, expected) in cases {
            let (dir_a, dir_b) = directories(case, &files);
            let comparison = compare_directories(&dir_a, &dir_b, &two()).expect(case);
            let missing: Vec<(&str, Vec<Capture>)> = comparison
                .missing
                .iter()
                .map(|scene| {
                    for (_, path) in &scene.files {
                        assert!(
                            path.ends_with(format!("{}.f32", scene.scene)),
                            "{case}: {path:?}"
                        );
                    }
                    let captures = scene.files.iter().map(|(capture, _)| *capture).collect();
                    (scene.scene.as_str(), captures)
                })
                .collect();
            assert_eq!(missing, expected, "{case}");
            assert_eq!(comparison.listed, 2, "{case}");
            assert_eq!(comparison.results.len(), 2 - expected.len(), "{case}");
            assert!(
                comparison
                    .results
                    .iter()
                    .all(|r| r.verdict == Verdict::Exact),
                "{case}"
            );
        }

        let (dir_a, dir_b) = directories("size", &[("first", true, true)]);
        let bad_size = meta(vec![scene("first", "wide")]);
        assert!(matches!(
            compare_directories(&dir_a, &dir_b, &bad_size),
            Err(CompareDirsError::UnreadableSize { scene }) if scene == "first"
        ));

        let (dir_a, dir_b) = directories("short", &[("first", true, true)]);
        let too_large = meta(vec![scene("first", "4")]);
        assert!(matches!(
            compare_directories(&dir_a, &dir_b, &too_large),
            Err(CompareDirsError::Unreadable { .. })
        ));
    }
}
