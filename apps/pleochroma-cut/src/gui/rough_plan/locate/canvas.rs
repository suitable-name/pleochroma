//! Turning the window-free drawing and report data of [`crate::locate_io`] into the Slint
//! models of the two windows, and showing one photo with its drawing on a canvas.

use super::{super::host::with_host, photo::Photo};
use crate::{
    CanvasMarker, CanvasPath, PhotoSlot, ReportRow,
    locate_io::{
        overlay::{Drawing, MarkerSpec, PATH_AXIS, PathSpec, path_commands},
        report::Row,
    },
};
use glam::DVec3;
use pleochroma_cut_core::rough_plan::{
    RoughBase,
    locate::{Rigid, ViewPose},
    shape::hull::{self, ScanLineage},
};
use slint::{Image, ModelRc, SharedString, VecModel};

/// The entries of a list of strings.
pub(super) fn strings(items: Vec<String>) -> Vec<SharedString> {
    items.into_iter().map(SharedString::from).collect()
}

/// A model of strings.
pub(super) fn strings_model(items: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(strings(items)))
}

/// The rows of a report's lines.
pub(super) fn report_rows(rows: Vec<Row>) -> Vec<ReportRow> {
    rows.into_iter()
        .map(|row| ReportRow {
            text: row.text.into(),
            warn: row.warn,
        })
        .collect()
}

/// A list without rows, which the push functions then change in place.
pub(super) fn empty_list<T: Clone + 'static>() -> ModelRc<T> {
    ModelRc::new(VecModel::default())
}

fn marker(spec: MarkerSpec) -> CanvasMarker {
    CanvasMarker {
        fx: spec.fraction[0],
        fy: spec.fraction[1],
        kind: spec.kind,
        label: spec.label.into(),
    }
}

fn path(spec: PathSpec) -> CanvasPath {
    CanvasPath {
        commands: spec.commands.into(),
        kind: spec.kind,
    }
}

/// One slot of a window's photo list. `problem` says why the photo cannot be used.
pub(super) fn slot(
    name: &str,
    photo: Option<&Photo>,
    status: String,
    active: bool,
    problem: Option<String>,
) -> PhotoSlot {
    PhotoSlot {
        name: name.into(),
        file: photo.map_or_default(Photo::file_name).into(),
        status: status.into(),
        active,
        loaded: photo.is_some(),
        problem: problem.unwrap_or_default().into(),
    }
}

/// The path of the rough's Crystal Axis in the photo of the camera `pose`: the line through
/// `centre` (the rough's centre, mesh frame, mm) along `direction`, `half_mm` to each side, moved
/// into the rig frame by `mesh_to_rig` and projected as the camera sees it, in pixels of the
/// camera's image size. `None` when an end is behind a pinhole camera.
#[must_use]
pub(super) fn axis_path(
    pose: &ViewPose,
    mesh_to_rig: &Rigid,
    centre: DVec3,
    direction: DVec3,
    half_mm: f64,
) -> Option<PathSpec> {
    let end = |sign: f64| pose.project(mesh_to_rig.to_rig(centre + direction * (sign * half_mm)));
    let (from, to) = (end(1.0)?, end(-1.0)?);
    Some(PathSpec {
        commands: path_commands(&[[from.x, from.y], [to.x, to.y]], false)?,
        kind: PATH_AXIS,
    })
}

/// Whether the crystal axis is among the paths of `drawing`.
#[must_use]
pub(super) fn axis_drawn(drawing: &Drawing) -> bool {
    drawing.1.iter().any(|path| path.kind == PATH_AXIS)
}

/// `drawing` with the rough's Crystal Axis added when the planner's rough has one, the mesh was
/// aligned to the rig (`alignment`: the transform and the scan it was fitted to, which must
/// have the surface of the planner's rough) and the camera of this view is known. Otherwise
/// `drawing` as it is.
#[must_use]
pub(super) fn with_axis_line(
    mut drawing: Drawing,
    pose: Option<&ViewPose>,
    alignment: Option<(Rigid, ScanLineage)>,
) -> Drawing {
    let (Some(pose), Some((transform, scan))) = (pose, alignment) else {
        return drawing;
    };
    let rough = with_host(|planner| {
        // A planner busy with its own edit shows no axis for now.
        let session = planner.session.try_borrow().ok()?;
        let base = session.history.model.base;
        let (RoughBase::Hull { id, .. }, Some(orientation)) =
            (base, session.history.model.orientation)
        else {
            return None;
        };
        let diagonal = DVec3::from_array(base.bounding_box_extents()).length();
        Some((
            id,
            base.bounding_box_centre(),
            orientation.axis.direction(),
            diagonal,
        ))
    })
    .flatten();
    if let Some((id, centre, direction, diagonal)) = rough
        && hull::scan_of(id).same_surface(scan)
        && let Some(path) = axis_path(pose, &transform, centre, direction, diagonal * 0.6)
    {
        drawing.1.push(path);
    }
    drawing
}

/// The properties of a canvas, set on whichever window shows it.
pub(super) struct CanvasView {
    /// The picture (empty without a photo).
    pub image: Image,
    /// The width of the pixel grid the paths are drawn in, 1 without a photo.
    pub width: i32,
    /// The height of the pixel grid the paths are drawn in, 1 without a photo.
    pub height: i32,
    /// Whether there is a photo.
    pub has_photo: bool,
    /// The markers over it.
    pub markers: Vec<CanvasMarker>,
    /// The paths over it.
    pub paths: Vec<CanvasPath>,
}

impl CanvasView {
    /// The canvas for `photo` (if any) with `drawing` over it, in a pixel grid of `size`.
    pub(super) fn new(photo: Option<&Photo>, size: [u32; 2], drawing: Drawing) -> Self {
        let (markers, paths) = drawing;
        Self {
            image: photo.map_or_default(|p| p.image.clone()),
            width: i32::try_from(size[0]).unwrap_or(i32::MAX),
            height: i32::try_from(size[1]).unwrap_or(i32::MAX),
            has_photo: photo.is_some(),
            markers: markers.into_iter().map(marker).collect(),
            paths: paths.into_iter().map(path).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locate_io::overlay::{PATH_EDGE, PATH_LINE, PATH_OUTLINE, PATH_PREDICTED};
    use pleochroma_cut_core::rough_plan::locate::Projection;

    fn camera() -> ViewPose {
        ViewPose::look_at(
            "front",
            DVec3::new(0.0, 0.0, 100.0),
            DVec3::ZERO,
            DVec3::Y,
            Projection::Orthographic { px_per_mm: 10.0 },
            [200, 200],
        )
    }

    #[test]
    fn a_photo_row_says_why_the_photo_cannot_be_used() {
        let photo = Photo::new(
            std::path::PathBuf::from("view.png"),
            super::super::photo::Decoded {
                buffer: slint::SharedPixelBuffer::new(4, 3),
                full_size: [4, 3],
            },
        );
        let row = slot("+X upper", Some(&photo), "mark".into(), true, Some("x".into()));
        assert_eq!(row.problem.as_str(), "x");
        assert_eq!(row.status.as_str(), "mark");
        let row = slot("+X upper", Some(&photo), "mark".into(), true, None);
        assert_eq!(row.problem.as_str(), "");
    }

    #[test]
    fn the_axis_is_a_line_through_the_rough_as_the_camera_sees_it() {
        let path = axis_path(&camera(), &Rigid::IDENTITY, DVec3::ZERO, DVec3::X, 5.0)
            .expect("both ends are in view");
        assert_eq!(path.commands, "M 150.00 100.00 L 50.00 100.00");
        assert_eq!(path.kind, PATH_AXIS);
        assert_eq!(
            [PATH_OUTLINE, PATH_LINE, PATH_EDGE, PATH_PREDICTED, PATH_AXIS],
            [0, 1, 2, 3, 4]
        );
    }

    /// The legend names the axis only while the finished drawing holds it.
    #[test]
    fn the_legend_names_the_axis_only_while_it_is_drawn() {
        let drawing = |kinds: &[i32]| -> Drawing {
            let paths = kinds
                .iter()
                .map(|&kind| PathSpec {
                    commands: String::new(),
                    kind,
                })
                .collect();
            (Vec::new(), paths)
        };
        let others = [PATH_OUTLINE, PATH_LINE, PATH_EDGE, PATH_PREDICTED];
        assert!(!axis_drawn(&drawing(&[])));
        assert!(!axis_drawn(&drawing(&others)));
        let mut all = others.to_vec();
        all.push(PATH_AXIS);
        assert!(axis_drawn(&drawing(&all)));
        assert!(!axis_drawn(&with_axis_line(drawing(&others), None, None)));
    }

    #[test]
    fn the_alignment_moves_the_rough_before_it_is_projected() {
        let shifted = Rigid {
            rotation: [0.0; 3],
            translation: [0.0, 2.0, 0.0],
        };
        let path = axis_path(&camera(), &shifted, DVec3::ZERO, DVec3::X, 5.0)
            .expect("both ends are in view");
        // 2 mm up is 20 pixels up the photo (y grows downwards).
        assert_eq!(path.commands, "M 150.00 80.00 L 50.00 80.00");
    }

    #[test]
    fn a_drawing_without_an_alignment_or_a_camera_is_left_as_it_is() {
        let drawing: Drawing = (Vec::new(), Vec::new());
        let same = with_axis_line(drawing.clone(), None, None);
        assert_eq!(same, drawing);
        let still = with_axis_line(drawing.clone(), Some(&camera()), None);
        assert_eq!(still, drawing);
    }

    /// The axis is drawn for every rough with the surface of the aligned scan, and only then.
    #[test]
    fn the_axis_line_stays_when_an_inclusion_was_added() {
        use crate::gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
            obj_import::{CUBE_OBJ, mesh_base_of},
        };
        use pleochroma_cut_core::{
            CrystalOrientation,
            rough_plan::{
                RoughModel,
                mesh_io::{InclusionKind, primitive_in_rough},
            },
        };

        pleochroma_cut_ui_units::on_ui_thread(|| {
            let first = mesh_base_of(CUBE_OBJ);
            let sphere = primitive_in_rough(
                InclusionKind::Sphere,
                ["2", "", ""],
                [Some(10.0); 3],
                &first,
            )
            .expect("a sphere");
            let second = hull::add_inclusion_mesh(&first, &sphere, 0.3).expect("it fits");
            let scaled = first.try_scaled(1.1).expect("scales");
            let scan_of_base = |base: RoughBase| match base {
                RoughBase::Hull { id, .. } => hull::scan_of(id),
                _ => panic!("not a mesh rough"),
            };
            let (_main, planner) = host_for_test(&memory_db());
            let axis = Some(CrystalOrientation::from_angles(30.0, 0.0, None));
            let hold = |base: RoughBase, orientation: Option<CrystalOrientation>| {
                let mut model = RoughModel::new(base, Vec::new());
                model.orientation = orientation;
                planner.session.borrow_mut().history.model = model;
            };
            let drawn = |aligned: ScanLineage| {
                with_axis_line(
                    (Vec::new(), Vec::new()),
                    Some(&camera()),
                    Some((Rigid::IDENTITY, aligned)),
                )
                .1
            };

            hold(second, axis);
            let paths = drawn(scan_of_base(first));
            assert_eq!(paths.len(), 1);
            assert_eq!(paths[0].kind, PATH_AXIS);
            assert_eq!(drawn(scan_of_base(scaled)).len(), 0, "another scale");

            hold(second, None);
            assert_eq!(drawn(scan_of_base(first)).len(), 0, "no axis");
            let block = RoughBase::Block {
                x_mm: 10.0,
                y_mm: 8.0,
                z_mm: 6.0,
            };
            hold(block, axis);
            assert_eq!(drawn(scan_of_base(first)).len(), 0, "no mesh rough");

            hold(second, axis);
            let busy = planner.session.borrow_mut();
            assert_eq!(drawn(scan_of_base(first)).len(), 0, "the planner is busy");
            drop(busy);

            drop(planner);
            close_planner_window();
            crate::gui::window_local::release_all();
        });
    }
}
