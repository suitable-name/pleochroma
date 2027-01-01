//! Two scans with the same bounds are two scans: what the view holds, what is saved and what the
//! editor's preform is made of follow the file and unit actually read.

use super::*;
use crate::gui::rough_plan::obj_import::{C_SHAPE_OBJ, CUBE_OBJ, parse_obj_mesh, scan_from_file};
use pleochroma_cut_core::rough_plan::{
    DesignPlacement, PlacedStone, RoughCut, RoughModel,
    fit::StonePose,
    mesh_io::ScanImport,
    saved::convert::{rough_from_dto, rough_to_dto},
    shape::hull::{add_inclusion_points, inclusion_list},
};
use pleochroma_editor::rough_planner::{
    hand_off::{
        DesignInfo, PickedStone, StoneTarget, outline_only_of, planned_preform, rough_halfspaces,
    },
    history::ModelHistory,
    scan_reports::{Followed, Subject},
};

/// The C-shaped scan with a deeper notch (to x = 5 instead of 10, so 5000 instead of 6000 cubic
/// units) and one face fanned around its centre: the same bounds, another interior and two
/// triangles more.
pub(super) fn deeper_notch() -> String {
    C_SHAPE_OBJ
        .replace("v 10 ", "v 5 ")
        .replace("v 0 20 20\n", "v 0 20 20\nv 0 10 10\n")
        .replace("f 8 1 9 16", "f 8 1 17\nf 1 9 17\nf 9 16 17\nf 16 8 17")
}

fn read(path: &Path, unit: MeshUnit) -> ScanImport {
    scan_from_file(path, unit, &ReadProgress::default()).expect("the scan imports")
}

/// Installs `scan`, read in `unit`, as the view does and makes its base the rough's, as one
/// undo step.
fn import(
    state: &mut ScanState,
    history: &mut ModelHistory,
    path: &Path,
    unit: MeshUnit,
    scan: ScanImport,
) {
    state.install(path.to_path_buf(), unit, scan.report, scan.layers);
    history.replace_base(scan.base);
}

fn volume(model: &RoughModel) -> f64 {
    model.mesh().expect("the notch keeps its mesh").volume()
}

fn triangles(state: &ScanState, base: &RoughBase) -> Option<usize> {
    state.record_of(base).map(|record| record.report.triangles)
}

/// Whether the record of `base` is that of `other` too.
fn same_scan(state: &ScanState, base: &RoughBase, other: &RoughBase) -> bool {
    state
        .record_of(base)
        .is_some_and(|record| record.layers.scale_for(other).is_some())
}

fn path_of(state: &ScanState, base: &RoughBase) -> Option<PathBuf> {
    state.record_of(base).and_then(|record| record.file.clone())
}

#[test]
fn a_refused_file_keeps_the_report_of_the_scan_that_is_the_rough() {
    let folder = tempfile::tempdir().expect("a folder");
    let first_path = folder.path().join("first.obj");
    std::fs::write(&first_path, C_SHAPE_OBJ).expect("written");
    let mut state = ScanState::default();
    let mut history = ModelHistory::default();
    let scan = read(&first_path, MeshUnit::Millimetre);
    let id = scan.layers.scan;
    import(
        &mut state,
        &mut history,
        &first_path,
        MeshUnit::Millimetre,
        scan,
    );
    let base = history.model.base;
    let both = Followed {
        scan: true,
        file: true,
    };
    let file_only = Followed {
        scan: false,
        file: true,
    };
    assert_eq!(state.follow(&history.model), both);

    state.refuse(
        "b.obj".into(),
        MeshUnit::Inch,
        "The file is too large.".to_owned(),
        history.model.clone(),
    );
    assert_eq!(state.follow(&history.model), file_only);
    assert_eq!(path_of(&state, &base), Some(first_path.clone()));
    assert_eq!(triangles(&state, &base), Some(28));
    assert_eq!(state.file(&base), Some(PathBuf::from("b.obj")));
    assert_eq!(state.unit_shown(&base), Some(MeshUnit::Inch));
    assert_eq!(
        state.refusal(),
        Some((Path::new("b.obj"), "The file is too large."))
    );
    assert_eq!(state.reports.subject(), Subject::Refused);

    history.model.cuts.push(RoughCut::Face {
        normal: [1.0, 0.0, 0.0],
        depth_mm: 1.0,
    });
    assert_eq!(state.follow(&history.model), file_only);
    assert!(state.refusal().is_none());
    assert_eq!(state.file(&base), Some(first_path.clone()));
    assert_eq!(state.unit_shown(&base), Some(MeshUnit::Millimetre));
    assert_eq!(state.reports.subject(), Subject::Scan(id));
    let nothing = Followed {
        scan: false,
        file: false,
    };
    assert_eq!(state.follow(&history.model), nothing);
}

#[test]
fn undo_and_redo_show_the_report_of_the_scan_they_lead_to() {
    let folder = tempfile::tempdir().expect("a folder");
    let first_path = folder.path().join("first.obj");
    let second_path = folder.path().join("second.obj");
    std::fs::write(&first_path, C_SHAPE_OBJ).expect("written");
    std::fs::write(&second_path, deeper_notch()).expect("written");
    let mut state = ScanState::default();
    let mut history = ModelHistory::default();
    for path in [&first_path, &second_path] {
        let scan = read(path, MeshUnit::Millimetre);
        import(
            &mut state,
            &mut history,
            path,
            MeshUnit::Millimetre,
            scan,
        );
        assert!(state.follow(&history.model).scan);
    }

    assert!(history.undo_step());
    assert!(state.follow(&history.model).scan);
    let base = history.model.base;
    assert_eq!(triangles(&state, &base), Some(28));
    assert_eq!(path_of(&state, &base), Some(first_path));
    assert_eq!(state.ask_report(&base), None);

    assert!(history.redo_step());
    assert!(state.follow(&history.model).scan);
    let base = history.model.base;
    assert_eq!(triangles(&state, &base), Some(30));
    assert_eq!(path_of(&state, &base), Some(second_path));
    assert_eq!(state.ask_report(&base), None);

    let block = RoughBase::Block {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    state.follow(&RoughModel::new(block, Vec::new()));
    assert!(state.record_of(&block).is_none());
    assert_eq!(state.file(&block), None);
    assert_eq!(state.unit_shown(&block), None);
    assert_eq!(state.reports.subject(), Subject::Nothing);
}

/// The preform of a stone whose piece is the whole bounding box of `model`: its offsets along
/// +x and +y from the stone's centre, and where it says it came from.
fn preform_of_whole_rough(model: &RoughModel, side: f64) -> (f64, f64, String) {
    let pose = StonePose {
        center_mm: [side / 2.0; 3],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        mm_per_unit: 1.0,
    };
    let stone = PlacedStone {
        entry_id: 1,
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [side; 3],
        stone_size_mm: [1.0; 3],
        table_axis: pleochroma_cut_core::rough_plan::Axis::Y,
        carat: 0.1,
        volume_mm3: 1.0,
        pose,
    };
    let target = StoneTarget {
        picked: PickedStone {
            layout_index: 0,
            stone_index: 0,
            entry_id: 1,
            title: "Oval".to_string(),
            plan_name: None,
            rescale: false,
            layout: pleochroma_cut_core::rough_plan::RoughLayout {
                cut_order: pleochroma_cut_core::rough_plan::CutOrder::Xyz,
                stones: vec![stone],
                cut_plan: pleochroma_cut_core::rough_plan::CutPlan { slabs: Vec::new() },
                total_carat: 0.1,
                total_volume_mm3: 1.0,
                yield_fraction: 0.1,
                exact_fit: false,
            },
            stone_reason: String::new(),
            rules: pleochroma_cut_core::rough_plan::orientation::PlanSettingsOverrides::default(),
        },
        info: DesignInfo {
            placement: DesignPlacement::IDENTITY,
            width_units: 1.0,
        },
        pose,
    };
    let planes = rough_halfspaces(model).expect("the rough has planes");
    let preform = planned_preform(&planes, &target, outline_only_of(Some(model)))
        .expect("the piece is a solid");
    let offset = |axis: DVec3| {
        preform
            .planes()
            .iter()
            .filter(|(normal, _)| normal.dot(axis) > 0.999)
            .map(|&(_, offset)| offset)
            .fold(f64::INFINITY, f64::min)
    };
    let source = preform
        .source()
        .expect("a preform from the rough")
        .to_string();
    (offset(DVec3::X), offset(DVec3::Y), source)
}

/// Fails when the path, report or layers of the first file stay in use for the
/// second because their bounds agree, when a rescan or a unit change keeps the earlier clips,
/// inclusions or size, or when saving and reopening changes them.
#[test]
fn equal_bounds_never_keep_the_other_files_scan_data() {
    let folder = tempfile::tempdir().expect("a folder");
    let first_path = folder.path().join("first.obj");
    let second_path = folder.path().join("second.obj");
    std::fs::write(&first_path, C_SHAPE_OBJ).expect("written");
    std::fs::write(&second_path, deeper_notch()).expect("written");
    let mut state = ScanState::default();
    let mut history = ModelHistory::default();

    let first = read(&first_path, MeshUnit::Millimetre);
    let first_base = first.base;
    import(
        &mut state,
        &mut history,
        &first_path,
        MeshUnit::Millimetre,
        first,
    );
    assert_eq!(triangles(&state, &first_base), Some(28));
    history.model.cuts.push(RoughCut::Face {
        normal: [1.0, 0.0, 0.0],
        depth_mm: 1.0,
    });
    history.commit();

    let second = read(&second_path, MeshUnit::Millimetre);
    let second_base = second.base;
    assert_eq!(
        second_base.bounding_box_extents(),
        first_base.bounding_box_extents(),
        "the two files have the same bounds"
    );
    import(
        &mut state,
        &mut history,
        &second_path,
        MeshUnit::Millimetre,
        second,
    );
    assert_eq!(path_of(&state, &second_base), Some(second_path.clone()));
    assert_eq!(triangles(&state, &second_base), Some(30));
    assert!(same_scan(&state, &second_base, &second_base));
    assert!(
        !same_scan(&state, &second_base, &first_base),
        "equal bounds are not one scan"
    );
    assert!(
        history.model.cuts.is_empty(),
        "the first file's clip is gone"
    );
    assert!((volume(&history.model) - 5000.0).abs() < 1e-6);

    // Read the remembered file again: the same scan.
    let remembered = state.file(&second_base).expect("a file");
    let again = read(&remembered, MeshUnit::Millimetre);
    assert_eq!(again.base, second_base);
    import(
        &mut state,
        &mut history,
        &remembered,
        MeshUnit::Millimetre,
        again,
    );
    assert!((volume(&history.model) - 5000.0).abs() < 1e-6);

    // The same file in centimeters: ten times the size, and another scan.
    let remembered = state.file(&second_base).expect("a file");
    let large = read(&remembered, MeshUnit::Centimetre);
    let large_base = large.base;
    import(
        &mut state,
        &mut history,
        &remembered,
        MeshUnit::Centimetre,
        large,
    );
    assert_eq!(path_of(&state, &large_base), Some(second_path));
    for side in large_base.bounding_box_extents() {
        assert!((side - 200.0).abs() < 1e-9, "{side}");
    }
    assert!(!same_scan(&state, &large_base, &second_base));
    assert!((volume(&history.model) - 5_000_000.0).abs() < 1e-2);

    assert_saved_and_reopened(&mut state, &mut history, first_base);
}

/// Clips and marks an inclusion in the rough just read, then checks what a save and reopen
/// keeps and what the editor's preform is made of.
fn assert_saved_and_reopened(
    state: &mut ScanState,
    history: &mut ModelHistory,
    other_base: RoughBase,
) {
    // A 1 mm inclusion at (20..21) and a clip 10 mm in from +x.
    let (points, tris) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    let points: Vec<DVec3> = points
        .iter()
        .map(|&p| p / 20.0 + DVec3::splat(20.0))
        .collect();
    history.model.base =
        add_inclusion_points(&history.model.base, &points, &tris, 0.0).expect("it fits");
    let clip = RoughCut::Face {
        normal: [1.0, 0.0, 0.0],
        depth_mm: 10.0,
    };
    history.model.cuts.push(clip.clone());
    history.commit();
    assert!(
        state.record_of(&history.model.base).is_some(),
        "an edit of the same scan"
    );

    let dto = rough_to_dto(&history.model, "Quartz", 2.65, None);
    let reopened = rough_from_dto(&dto).expect("the saved rough reopens");
    assert_eq!(reopened.cuts, vec![clip]);
    for side in reopened.base.bounding_box_extents() {
        assert!((side - 200.0).abs() < 1e-9, "{side}");
    }
    let RoughBase::Hull { id, .. } = reopened.base else {
        panic!("a mesh rough");
    };
    let inclusions = inclusion_list(id);
    assert_eq!(inclusions.len(), 1);
    assert!((inclusions[0].centre_mm - DVec3::splat(20.5)).length() < 1e-6);

    // Asking for the report of a scan never read drops nothing.
    let unread = RoughBase::Hull {
        id: u64::MAX,
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    let ticket = state.ask_report(&unread).expect("another rough");
    assert!(state.record_of(&history.model.base).is_some());
    assert_eq!(state.ask_report(&unread), None, "already asked");
    state.report_failed(ticket);
    let (_, layers) = saved_report(reopened.base, id);
    assert_eq!(layers.scale_for(&reopened.base), Some(1.0));
    assert!(layers.scale_for(&other_base).is_none());

    // The editor preform is in the units last read, clipped, and says it is the outline.
    let (x, y, source) = preform_of_whole_rough(&reopened, 200.0);
    assert!((x - 90.0).abs() < 1e-6, "clipped at x = 190: {x}");
    assert!((y - 100.0).abs() < 1e-6, "{y}");
    assert!(
        source.ends_with("(convex outline of the rough)"),
        "{source}"
    );
}
