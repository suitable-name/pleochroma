//! Importing a mesh file (Wavefront OBJ, STL or PLY) as the rough: a closed mesh becomes the
//! (possibly non-convex) rough; anything else falls back to the convex hull of its vertices,
//! with a note. The file's numbers are read in the unit chosen in the window and scaled to
//! millimetres.
//!
//! The parsers and the size check live in [`pleochroma_cut_core::rough_plan::mesh_io`], which
//! needs no window. Their tests stand there too. This module reads the file, picks the unit,
//! runs that check and installs the result.
//!
//! The file is read, parsed and turned into a rough (the convex hull, the mesh checks and
//! the search tree) on a worker thread ([`mesh_task::spawn`]): a large scan takes seconds,
//! and the window must stay alive meanwhile. A file larger than [`MAX_MESH_FILE_BYTES`] is
//! refused from its size alone, before any of it is read.

use super::{
    editing::install_imported_base,
    host::{Host, on_host},
    mesh_task::{self, JobEnd},
    saved::show_error,
    settle::settle_or_answer,
    view,
};
use crate::{
    RoughPlanModel,
    gui::pickers::{PickerFilter, PickerKind, PickerRequest, pick},
};
#[cfg(test)]
use pleochroma_cut_core::rough_plan::RoughBase;
#[cfg(test)]
use pleochroma_cut_core::rough_plan::import_mesh;
use pleochroma_cut_core::rough_plan::mesh_io::{
    MeshUnit, ReadProgress, ScanImport, import_scan, parse_mesh_progress, size_refusal,
};
#[cfg(test)]
pub(super) use pleochroma_cut_core::rough_plan::mesh_io::{
    fixtures::{C_SHAPE_OBJ, CUBE_OBJ},
    parse_obj_mesh,
};
use pleochroma_editor::rough_planner::cuts::fmt_num;
use slint::ComponentHandle;
use std::{
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// The largest mesh file the planner reads, in bytes (64 MB).
///
/// A mesh at the triangle limit (`MAX_MESH_TRIANGLES`) is roughly 20 MB as OBJ text (about
/// 100 bytes per triangle with texture and normal indices on every corner), so the cap leaves
/// room for about three times that.
/// A larger file has far more triangles than the planner keeps, or much more than geometry,
/// and reading it whole would only fill the memory.
pub(super) const MAX_MESH_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// `bytes` megabytes as the text the messages use ("64 MB", "120.5 MB").
fn megabytes(bytes: u64) -> String {
    fmt_num(bytes as f64 / (1024.0 * 1024.0), 1)
}

/// Fails when a file of `len` bytes is more than `max_bytes`.
///
/// # Errors
///
/// Returns the message for the file being too large, naming both sizes.
fn check_file_size(len: u64, max_bytes: u64) -> Result<(), String> {
    if len > max_bytes {
        Err(format!(
            "the file is {} MB, and the planner reads mesh files up to {} MB. \
             Reduce the number of triangles in a mesh tool first.",
            megabytes(len),
            megabytes(max_bytes)
        ))
    } else {
        Ok(())
    }
}

/// The bytes of the file at `path`, reading at most `max_bytes + 1` of them: a file that
/// grew since its size was looked at cannot fill the memory either.
fn read_bounded(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The bytes of the mesh file at `path`, read with `read` (given the path and the cap) only
/// after the file's size, from its metadata, was found to be within `max_bytes`: an
/// oversized file is refused without one byte of it being read.
///
/// # Errors
///
/// Returns the message for a file that cannot be read or is too large.
fn read_bytes_with(
    path: &Path,
    max_bytes: u64,
    read: impl FnOnce(&Path, u64) -> std::io::Result<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("could not read the file: {e}"))?
        .len();
    check_file_size(len, max_bytes)?;
    let bytes = read(path, max_bytes).map_err(|e| format!("could not read the file: {e}"))?;
    // The file may have grown after its size was looked at.
    check_file_size(u64::try_from(bytes.len()).unwrap_or(u64::MAX), max_bytes)?;
    Ok(bytes)
}

/// The bytes of the mesh file at `path`, within the planner's file size cap (see
/// [`read_bytes_with`]); for the inclusion files, which are read like a rough's.
///
/// # Errors
///
/// Returns the message for a file that cannot be read or is too large.
pub(super) fn read_mesh_file(path: &Path) -> Result<Vec<u8>, String> {
    read_bytes_with(path, MAX_MESH_FILE_BYTES, read_bounded)
}

/// The scan in the mesh file at `path` (OBJ, STL or PLY, its numbers in `unit`): the rough
/// base, the note to show when the closed mesh could not be used and the base is the convex
/// hull of its vertices instead, the structured import report and the geometry the view draws
/// for it. The triangles read are counted into `progress`. Everything slow happens in here, so
/// it runs on a worker thread.
///
/// # Errors
///
/// Returns the message for a file that is too large, cannot be read or parsed, has no volume
/// or whose size is not believable in `unit`.
pub(super) fn scan_from_file(
    path: &Path,
    unit: MeshUnit,
    progress: &ReadProgress,
) -> Result<ScanImport, String> {
    let bytes = read_bytes_with(path, MAX_MESH_FILE_BYTES, read_bounded)?;
    let extension = path.extension().and_then(|e| e.to_str());
    let (mut points, triangles, split_note) = parse_mesh_progress(&bytes, extension, progress)?;
    drop(bytes);
    if unit != MeshUnit::Millimetre {
        let factor = unit.factor_to_mm();
        for point in &mut points {
            *point *= factor;
        }
    }
    import_scan(&points, &triangles, split_note, |base| {
        size_refusal(base, unit)
    })
}

/// The rough base of the mesh file at `path` and the note to show for it (see
/// [`scan_from_file`]).
///
/// # Errors
///
/// As [`scan_from_file`].
#[cfg(test)]
fn base_from_file(path: &Path, unit: MeshUnit) -> Result<(RoughBase, Option<String>), String> {
    scan_from_file(path, unit, &ReadProgress::default()).map(|scan| (scan.base, scan.note))
}

/// Reads the mesh file at `path` (its numbers in `unit`) on a worker thread and, when it is
/// ready, makes its mesh (or, failing that, its convex hull) the rough, as one undo step. The
/// path and the unit are remembered, so the file can be read again in another unit
/// ([`rescan`]); a refused file is remembered the same way, which is what lets the unit be
/// corrected.
pub(super) fn import_file(host: &Rc<Host>, path: PathBuf, unit: MeshUnit) {
    show_error(host, "");
    let progress = Arc::new(ReadProgress::default());
    let worker_progress = Arc::clone(&progress);
    let remembered = path.clone();
    let started = mesh_task::spawn(
        host,
        "Reading the mesh file...",
        move || scan_from_file(&path, unit, &worker_progress),
        move |host, result| land_import(host, remembered, unit, result),
    );
    if let Err(refusal) = started {
        show_error(host, &refusal);
        return;
    }
    view::scan_read_started(host, progress);
}

/// Takes the end of the read of the mesh file at `path` (its numbers in `unit`): the scan
/// becomes the rough, or the refusal is shown, or nothing happens when the rough was replaced.
pub(super) fn land_import(
    host: &Rc<Host>,
    path: PathBuf,
    unit: MeshUnit,
    result: Result<ScanImport, JobEnd>,
) {
    match result {
        Ok(scan) => {
            let ScanImport {
                base,
                note,
                report,
                layers,
            } = scan;
            view::scan_installed(host, path, unit, report, layers);
            install_imported_base(host, base, note.as_deref());
            view::scan_push(host);
        }
        Err(JobEnd::Failed(message)) => {
            view::scan_refused(host, path, unit, &message);
            show_error(host, &format!("Mesh import failed: {message}"));
        }
        Err(JobEnd::RoughReplaced) => {}
    }
}

/// Reads the remembered scan file again, its numbers in the unit at position `unit_index` of
/// the File units box (`mesh_io::MeshUnit::ALL`), as one undo step like an import.
pub(super) fn rescan(host: &Rc<Host>, unit_index: i32) {
    if !settle_or_answer(host) {
        return;
    }
    let unit = MeshUnit::from_index(unit_index);
    let path = {
        let session = host.session.borrow();
        session.view.scan_path(&session.history.model.base)
    };
    let Some(path) = path else {
        show_error(
            host,
            "There is no scan file to read again. Choose Replace Scan to pick one.",
        );
        return;
    };
    host.window
        .global::<RoughPlanModel>()
        .set_mesh_unit_index(view::unit_position(unit));
    import_file(host, path, unit);
}

/// Asks for an OBJ, STL or PLY file and, on a pick, makes its mesh (or, failing that, its
/// convex hull) the rough, reading its numbers in the unit chosen in the window. The file is
/// read in the background (see [`import_file`]).
pub(super) fn start(host: &Rc<Host>) {
    if !settle_or_answer(host) {
        return;
    }
    // Read now, before the dialog: the choice is the one the user made for this import.
    let unit = MeshUnit::from_index(host.window.global::<RoughPlanModel>().get_mesh_unit_index());
    let request = PickerRequest {
        kind: PickerKind::OpenFile,
        title: Some("Import Rough from a Mesh File".to_string()),
        filters: vec![PickerFilter {
            label: "Mesh (OBJ, STL, PLY)".to_string(),
            extensions: ["obj", "stl", "ply"].map(str::to_string).to_vec(),
        }],
        default_file_name: None,
        start_at: None,
    };
    pick(&host.window, request, move |_, path| {
        let Some(path) = path else {
            return;
        };
        on_host(move |host| import_file(host, path, unit));
    });
}

/// The base of the OBJ text `obj`, imported as a mesh; panics on a note or an error.
#[cfg(test)]
pub(super) fn mesh_base_of(obj: &str) -> RoughBase {
    let (points, triangles) = parse_obj_mesh(obj).expect("the fixture parses");
    let (base, note) = import_mesh(&points, &triangles).expect("the fixture imports");
    assert_eq!(note, None);
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;
    use pleochroma_cut_core::rough_plan::{MAX_MESH_TRIANGLES, RoughModel};

    /// A fresh empty directory for a test, named after the test and the process.
    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-obj-import-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test directory is created");
        dir
    }

    #[test]
    fn a_file_over_the_cap_is_refused_before_any_of_it_is_read() {
        let dir = scratch_dir("cap");
        let path = dir.join("big.obj");
        std::fs::write(&path, [b'#'; 40]).expect("the test file is written");
        let reader_ran = std::cell::Cell::new(false);
        let message = read_bytes_with(&path, 16, |_, _| {
            reader_ran.set(true);
            Ok(Vec::new())
        })
        .expect_err("40 bytes are over a cap of 16");
        assert!(!reader_ran.get(), "the size alone refused the file");
        assert!(
            message.contains("Reduce the number of triangles"),
            "{message}"
        );
        // A file at the cap is read, whole.
        let text = read_bytes_with(&path, 40, read_bounded).expect("40 bytes are within 40");
        assert_eq!(text.len(), 40);
        std::fs::remove_dir_all(&dir).expect("the test directory is removed");
    }

    #[test]
    fn the_cap_message_names_both_sizes_in_megabytes() {
        assert_eq!(
            check_file_size(MAX_MESH_FILE_BYTES, MAX_MESH_FILE_BYTES),
            Ok(())
        );
        let message = check_file_size(MAX_MESH_FILE_BYTES + 1, MAX_MESH_FILE_BYTES).unwrap_err();
        assert!(message.contains("up to 64 MB"), "{message}");
        let message = check_file_size(126_353_408, MAX_MESH_FILE_BYTES).unwrap_err();
        assert!(message.starts_with("the file is 120.5 MB"), "{message}");
    }

    #[test]
    fn a_file_that_grew_after_its_size_was_looked_at_is_still_bounded() {
        let dir = scratch_dir("bounded");
        let path = dir.join("grown.obj");
        std::fs::write(&path, [b'#'; 10]).expect("the test file is written");
        // The reader stops one byte past the cap, however long the file is.
        assert_eq!(read_bounded(&path, 4).expect("readable").len(), 5);
        // A reader that returns more than the cap (the file grew after its size was looked
        // at: 10 bytes are within the cap of 10) is refused as well.
        let message = read_bytes_with(&path, 10, |_, _| Ok(vec![b'#'; 20]))
            .expect_err("20 bytes are over a cap of 10");
        assert!(message.contains("the file is"), "{message}");
        std::fs::remove_dir_all(&dir).expect("the test directory is removed");
    }

    #[test]
    fn a_missing_or_foreign_file_gives_a_plain_message_or_its_readable_part() {
        let dir = scratch_dir("missing");
        let message = read_bytes_with(&dir.join("none.obj"), MAX_MESH_FILE_BYTES, read_bounded)
            .expect_err("there is no such file");
        assert!(message.starts_with("could not read the file"), "{message}");
        // Bytes that are not UTF-8 are replaced, not refused.
        let path = dir.join("latin.obj");
        std::fs::write(&path, b"# caf\xe9\nv 0 0 0\n").expect("the test file is written");
        let text = read_bytes_with(&path, MAX_MESH_FILE_BYTES, read_bounded).expect("readable");
        assert!(String::from_utf8_lossy(&text).contains("v 0 0 0"));
        std::fs::remove_dir_all(&dir).expect("the test directory is removed");
    }

    #[test]
    fn a_whole_file_goes_through_the_worker_job() {
        let dir = scratch_dir("job");
        let cube = dir.join("cube.obj");
        std::fs::write(&cube, CUBE_OBJ).expect("the test file is written");
        let (base, note) = base_from_file(&cube, MeshUnit::Millimetre).expect("a cube imports");
        assert_eq!(note, None);
        for side in base.bounding_box_extents() {
            assert!((side - 20.0).abs() < 1e-9, "{side}");
        }

        let c_shape = dir.join("c.obj");
        std::fs::write(&c_shape, C_SHAPE_OBJ).expect("the test file is written");
        let (base, note) =
            base_from_file(&c_shape, MeshUnit::Millimetre).expect("the C-shape imports");
        assert_eq!(note, None);
        assert!(RoughModel::new(base, Vec::new()).mesh().is_some());

        let no_faces = dir.join("points.obj");
        std::fs::write(&no_faces, "v 0 0 0\nv 9 0 0\nv 0 9 0\nv 0 0 9\n").expect("written");
        let (_, note) =
            base_from_file(&no_faces, MeshUnit::Millimetre).expect("a point cloud imports");
        assert!(note.expect("a note").contains("no faces"));

        let many = dir.join("many.obj");
        let mut heavy = String::from("v 0 0 0\nv 9 0 0\nv 0 9 0\nv 0 0 9\n");
        heavy.push_str(&"f 1 2 3\n".repeat(MAX_MESH_TRIANGLES + 1));
        std::fs::write(&many, heavy).expect("the test file is written");
        let (_, note) = base_from_file(&many, MeshUnit::Millimetre)
            .expect("too many triangles falls back to the hull");
        assert!(note.expect("a note").contains("convex outline"));
        std::fs::remove_dir_all(&dir).expect("the test directory is removed");
    }

    #[test]
    fn an_imported_file_of_the_wrong_size_never_becomes_the_rough() {
        let dir = scratch_dir("units");
        let path = dir.join("metres.obj");
        let metres = CUBE_OBJ
            .lines()
            .map(|line| {
                line.strip_prefix("v ").map_or_else(
                    || line.to_string(),
                    |rest| {
                        let scaled: Vec<String> = rest
                            .split_whitespace()
                            .map(|word| {
                                format!("{}", word.parse::<f64>().expect("a number") / 1000.0)
                            })
                            .collect();
                        format!("v {}", scaled.join(" "))
                    },
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&path, metres).expect("the test file is written");
        let message = base_from_file(&path, MeshUnit::Millimetre).expect_err("0.02 mm is refused");
        assert!(
            message.contains("read as meters that is 20 mm"),
            "{message}"
        );
        assert!(
            message.contains("Choose m in File units on the scan card"),
            "{message}"
        );
        assert!(message.ends_with("read again."), "{message}");
        // The suggestion is only shown: choosing the unit is what imports it.
        let (base, note) = base_from_file(&path, MeshUnit::Metre).expect("read as meters");
        assert_eq!(note, None);
        for side in base.bounding_box_extents() {
            assert!((side - 20.0).abs() < 1e-9, "{side}");
        }
        std::fs::remove_dir_all(&dir).expect("the test directory is removed");
    }

    #[test]
    fn a_refused_read_is_shown_and_keeps_the_running_one() {
        use crate::gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
            mesh_task::BUSY_MESSAGE,
        };
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            let model = host.window.global::<RoughPlanModel>();
            host.session.borrow_mut().mesh_jobs.begin().expect("free");
            model.set_scan_progress(0.4);
            model.set_error_text("".into());

            import_file(&host, "second.obj".into(), MeshUnit::Millimetre);
            assert_eq!(model.get_error_text(), BUSY_MESSAGE);
            assert!((model.get_scan_progress() - 0.4).abs() < f32::EPSILON);
            {
                let session = host.session.borrow();
                assert_eq!(session.view.scan_path(&session.history.model.base), None);
            }
            close_planner_window();
        });
    }

    #[test]
    fn every_format_and_unit_goes_through_the_worker_job() {
        use pleochroma_cut_core::rough_plan::mesh_io::fixtures::{
            ascii_stl_of, binary_stl_of, ply_of,
        };
        let dir = scratch_dir("formats");
        let (points, triangles) = parse_obj_mesh(C_SHAPE_OBJ).expect("parses");
        let faces: Vec<Vec<u32>> = triangles.iter().map(|t| Vec::from(*t)).collect();
        // The C-shape in centimetres (2 x 2 x 2 cm) as each format.
        let cm: Vec<DVec3> = points.iter().map(|&p| p / 10.0).collect();
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("c.stl", ascii_stl_of(&cm, &triangles).into_bytes()),
            ("cb.STL", binary_stl_of("solid", &cm, &triangles)),
            ("c.ply", ply_of("binary_little_endian", &cm, &faces)),
            ("cbe.ply", ply_of("binary_big_endian", &cm, &faces)),
            ("ca.ply", ply_of("ascii", &cm, &faces)),
        ];
        for (name, bytes) in files {
            let path = dir.join(name);
            std::fs::write(&path, bytes).expect("the test file is written");
            let (base, note) = base_from_file(&path, MeshUnit::Centimetre).expect(name);
            assert_eq!(note, None, "{name}");
            for side in base.bounding_box_extents() {
                assert!((side - 20.0).abs() < 1e-4, "{name}: {side}");
            }
            let model = RoughModel::new(base, Vec::new());
            let mesh = model
                .mesh()
                .unwrap_or_else(|| panic!("{name} keeps its mesh"));
            assert!(
                (mesh.volume() - 6000.0).abs() < 1e-2,
                "{name}: {}",
                mesh.volume()
            );
            // Read as millimetres the same file is 2 mm across: believable, and 1000 times
            // too small a volume. Only the unit choice tells them apart.
            let (base, _) = base_from_file(&path, MeshUnit::Millimetre).expect(name);
            assert!(
                base.bounding_box_extents()
                    .iter()
                    .all(|&s| (s - 2.0).abs() < 1e-4)
            );
        }
        std::fs::remove_dir_all(&dir).expect("the test directory is removed");
    }
}
