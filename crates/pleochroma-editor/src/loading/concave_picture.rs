//! The picture "Tool on the stone" of the concave tier form.
//!
//! Two views of the tool where the stone would get it, made with the same frame functions that
//! place the tools in the stone ([`pleochroma_cut_core::design::concave_frame`]): one from the
//! side (angle, Z and X) and one onto the facet (X, Y and the turn). The tool is drawn at rest,
//! without its stroke. The outlines are path commands in a box of 100 by 100 around the point
//! the tool is pressed to, with a girdle width of 1.

use super::{ConcaveTierFormFields, parse_concave_tier_form};
use core::fmt::Write as _;
use glam::DVec3;
use pleochroma::geometry::tool::{ToolKind, ToolPrimitive};
use pleochroma_cut_core::design::concave_frame::{
    DopFrame, primitive_for, tool_axis, tool_centre, try_dop_frame,
};

/// Half the width of each view, in girdle widths, around the point the tool is pressed to.
const HALF_VIEW: f64 = 0.75;
/// Points of the outline circle of a ball.
const BALL_POINTS: u32 = 64;
/// Points of each ring of a tool with an axis.
const RING_POINTS: u32 = 48;
/// The stone's side reaches this far from the contact point, in girdle widths.
const STONE_REACH: f64 = 3.0;

/// The outlines as path commands in a box of 100 by 100, or why there is no tool.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolPicture {
    /// The stone's side in the side view.
    pub side_stone: String,
    /// The tool's outline in the side view.
    pub side_tool: String,
    /// The tool's outline in the view onto the facet.
    pub face_tool: String,
    /// Why there is no tool; empty when the paths are drawn.
    pub note: String,
}

impl ToolPicture {
    fn refused(note: impl Into<String>) -> Self {
        Self {
            note: note.into(),
            ..Self::default()
        }
    }
}

/// The picture of the tool the concave form's `fields` describe, on a gear of `gear_teeth`.
///
/// The name and the index positions are not read. A value that cannot be read, or a tool that
/// lies outside both views, gives a picture with no paths and the reason in [`ToolPicture::note`].
#[must_use]
pub fn concave_tool_picture(fields: &ConcaveTierFormFields, gear_teeth: i32) -> ToolPicture {
    let drawn = ConcaveTierFormFields {
        name: String::new(),
        indices: "0".to_owned(),
        ..fields.clone()
    };
    let tier = match parse_concave_tier_form(&drawn, gear_teeth) {
        Ok(tier) => tier,
        Err(error) => return ToolPicture::refused(error.message),
    };
    let frame: DopFrame = match try_dop_frame(tier.angle_deg, 0.0, 0.0, gear_teeth) {
        Ok(frame) => frame,
        Err(error) => return ToolPicture::refused(error.to_string()),
    };
    let (u, v, n) = frame;
    let centre = tool_centre(DVec3::ZERO, 1.0, frame, tier.displacement);
    let axis = tool_axis(&tier, frame);
    let tool = primitive_for(&tier, centre, axis, 1.0);

    let side = (DVec3::new(n.x, 0.0, n.z).normalize_or(DVec3::X), DVec3::Y);
    let face = (v, -u);
    let [side_points, face_points] = tool_points(&tool, side, face);
    let side_outline = hull(project(&side_points, side.0, side.1));
    let face_outline = hull(project(&face_points, face.0, face.1));
    if !meets_box(&side_outline) && !meets_box(&face_outline) {
        return ToolPicture::refused("The tool lies outside this picture.");
    }

    let reach = u * STONE_REACH;
    let depth = n * STONE_REACH;
    let stone = project(
        &[-reach, reach, reach - depth, -reach - depth],
        side.0,
        side.1,
    );
    ToolPicture {
        side_stone: path(&stone),
        side_tool: path(&side_outline),
        face_tool: path(&face_outline),
        note: String::new(),
    }
}

/// `count` directions around the circle spanned by the unit vectors `first` and `second`.
fn circle(first: DVec3, second: DVec3, count: u32) -> impl Iterator<Item = DVec3> {
    (0..count).map(move |step| {
        let turn = f64::from(step) / f64::from(count) * core::f64::consts::TAU;
        let (sin, cos) = turn.sin_cos();
        first * cos + second * sin
    })
}

/// The first three components of a primitive's lane.
fn xyz(lane: [f32; 4]) -> DVec3 {
    DVec3::new(f64::from(lane[0]), f64::from(lane[1]), f64::from(lane[2]))
}

/// Surface points of `tool` for the side view and the face view, each given as `(right, up)`.
///
/// A ball is a circle in the plane of each view. The other tools are three rings around the
/// axis, the same for both views; a ring starts in the plane of the face view, so that the
/// widths there come out exact.
fn tool_points(
    tool: &ToolPrimitive,
    side: (DVec3, DVec3),
    face: (DVec3, DVec3),
) -> [Vec<DVec3>; 2] {
    let centre = xyz(tool.origin);
    let radius = f64::from(tool.origin[3]);
    if ToolKind::try_from(tool.kind) == Ok(ToolKind::Ball) {
        return [side, face].map(|(right, up)| {
            circle(right, up, BALL_POINTS)
                .map(|direction| centre + direction * radius)
                .collect()
        });
    }
    let axis = xyz(tool.axis).normalize_or(DVec3::Y);
    let half_length = f64::from(tool.axis[3]);
    let out = face.0.cross(face.1);
    let across = out.cross(axis);
    let first = if across.length() > 1e-6 {
        across.normalize()
    } else {
        -face.1
    };
    let second = axis.cross(first);
    let rings = [
        (-half_length, f64::from(tool.profile[0])),
        (0.0, radius),
        (half_length, f64::from(tool.profile[1])),
    ];
    let points: Vec<DVec3> = rings
        .iter()
        .flat_map(|&(along, ring_radius)| {
            let middle = centre + axis * along;
            circle(first, second, RING_POINTS)
                .map(move |direction| middle + direction * ring_radius)
        })
        .collect();
    [points.clone(), points]
}

/// `points` in the box of a view whose right and up directions are `right` and `up`.
fn project(points: &[DVec3], right: DVec3, up: DVec3) -> Vec<[f64; 2]> {
    points
        .iter()
        .map(|point| {
            [
                (point.dot(right) / HALF_VIEW).mul_add(50.0, 50.0),
                (point.dot(up) / HALF_VIEW).mul_add(-50.0, 50.0),
            ]
        })
        .collect()
}

/// Twice the signed area of the triangle `origin`, `first`, `second`.
fn turn(origin: [f64; 2], first: [f64; 2], second: [f64; 2]) -> f64 {
    let [ax, ay] = [first[0] - origin[0], first[1] - origin[1]];
    let [bx, by] = [second[0] - origin[0], second[1] - origin[1]];
    ax.mul_add(by, -(ay * bx))
}

/// Andrew's monotone chain: the convex hull in one direction of turning, without equal points
/// and without points on a side.
fn hull(mut points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let back: Vec<[f64; 2]> = points.iter().rev().copied().collect();
    let mut outline: Vec<[f64; 2]> = Vec::with_capacity(points.len() + 1);
    for chain in [&points, &back] {
        let start = outline.len();
        for &point in chain {
            while outline.len() >= start + 2
                && turn(outline[outline.len() - 2], outline[outline.len() - 1], point) <= 0.0
            {
                outline.pop();
            }
            outline.push(point);
        }
        // The end of one chain is the start of the other.
        outline.pop();
    }
    outline
}

/// Whether the extent of `outline` has a point inside the box.
fn meets_box(outline: &[[f64; 2]]) -> bool {
    [0, 1].iter().all(|&axis| {
        outline.iter().any(|point| point[axis] >= 0.0)
            && outline.iter().any(|point| point[axis] <= 100.0)
    })
}

/// "M x y L x y ... Z" with one decimal; "" for no points.
fn path(points: &[[f64; 2]]) -> String {
    let mut commands = String::new();
    for (position, [x, y]) in points.iter().enumerate() {
        let verb = if position == 0 { "M" } else { " L" };
        // Writing into a `String` cannot fail.
        let _ = write!(commands, "{verb} {x:.1} {y:.1}");
    }
    if !commands.is_empty() {
        commands.push_str(" Z");
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(path: &str) -> Vec<(f64, f64)> {
        let numbers: Vec<f64> = path
            .split_whitespace()
            .filter_map(|word| word.parse().ok())
            .collect();
        numbers.chunks(2).map(|pair| (pair[0], pair[1])).collect()
    }

    /// Left, top, right, bottom.
    fn extent(path: &str) -> [f64; 4] {
        points(path).iter().fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[left, top, right, bottom], &(x, y)| {
                [left.min(x), top.min(y), right.max(x), bottom.max(y)]
            },
        )
    }

    #[track_caller]
    fn near(path: &str, expected: [f64; 4]) {
        let got = extent(path);
        assert!(
            got.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.2),
            "extent {got:?}, expected {expected:?}"
        );
    }

    fn ball() -> ConcaveTierFormFields {
        ConcaveTierFormFields {
            tool: "SPH".into(),
            angle_deg: "-42".into(),
            diameter_ratio: "0.3".into(),
            ..ConcaveTierFormFields::default()
        }
    }

    fn tool(code: &str, turn: &str, tool_angle: &str, reciprocating: bool) -> ConcaveTierFormFields {
        ConcaveTierFormFields {
            tool: code.into(),
            angle_deg: "-42".into(),
            diameter_ratio: "0.2".into(),
            tool_azimuth_deg: turn.into(),
            tool_angle_deg: tool_angle.into(),
            reciprocating,
            ..ConcaveTierFormFields::default()
        }
    }

    fn width_height(path: &str) -> (f64, f64) {
        let [left, top, right, bottom] = extent(path);
        (right - left, bottom - top)
    }

    #[test]
    fn a_ball_is_drawn_where_its_values_put_it() {
        let centred = concave_tool_picture(&ball(), 96);
        assert_eq!(centred.note, "");
        near(&centred.face_tool, [40.0, 40.0, 60.0, 60.0]);
        near(&centred.side_tool, [40.0, 40.0, 60.0, 60.0]);

        let mut fields = ball();
        fields.x = "0.15".into();
        near(&concave_tool_picture(&fields, 96).face_tool, [40.0, 50.0, 60.0, 70.0]);

        let mut fields = ball();
        fields.y = "0.15".into();
        let along_y = concave_tool_picture(&fields, 96);
        near(&along_y.face_tool, [50.0, 40.0, 70.0, 60.0]);
        assert_eq!(along_y.side_tool, centred.side_tool);

        let mut fields = ball();
        fields.z = "0.15".into();
        let along_z = concave_tool_picture(&fields, 96);
        assert_eq!(along_z.face_tool, centred.face_tool);
        near(&along_z.side_tool, [33.3, 32.6, 53.3, 52.6]);

        let mut fields = ball();
        fields.tool_azimuth_deg = "90".into();
        assert_eq!(concave_tool_picture(&fields, 96), centred);
    }

    #[test]
    fn turn_and_shape_change_the_outline() {
        let cylinder = concave_tool_picture(&tool("CYL", "0", "", false), 96);
        let (width, height) = width_height(&cylinder.face_tool);
        assert!((width - 13.3).abs() < 0.2 && height > 100.0, "{width} {height}");
        let turned = concave_tool_picture(&tool("CYL", "90", "", false), 96);
        let (width, height) = width_height(&turned.face_tool);
        assert!((height - 13.3).abs() < 0.2 && width > 100.0, "{width} {height}");

        let circle = concave_tool_picture(&tool("CIR", "0", "", false), 96);
        let (width, height) = width_height(&circle.face_tool);
        assert!((width - 13.3).abs() < 0.2 && (height - 1.33).abs() < 0.2);

        let disc = concave_tool_picture(&tool("DSC", "0", "60", false), 96);
        let (width, height) = width_height(&disc.face_tool);
        assert!((width - 13.3).abs() < 0.2 && (height - 7.7).abs() < 0.2);

        // Into the stone is along -n, up and to the left of the screen here.
        let plunged = concave_tool_picture(&tool("CON", "0", "60", false), 96);
        let (sin, cos) = 42.0_f64.to_radians().sin_cos();
        let deepest = points(&plunged.side_tool)
            .into_iter()
            .max_by(|a, b| {
                let depth = |&(x, y): &(f64, f64)| (-sin).mul_add(x, -(cos * y));
                depth(a).total_cmp(&depth(b))
            })
            .expect("the cone has an outline");
        assert!((deepest.0 - 50.0).abs() < 0.2 && (deepest.1 - 50.0).abs() < 0.2);

        let stroked = concave_tool_picture(&tool("CON", "0", "60", true), 96);
        let (width, height) = width_height(&stroked.face_tool);
        assert!((width - 13.3).abs() < 0.2 && (height - 11.5).abs() < 0.2);
        assert!((extent(&stroked.face_tool)[3] - 50.0).abs() < 0.2);

        for (code, angle) in [("CYL", ""), ("CIR", ""), ("DSC", "60")] {
            assert_eq!(
                concave_tool_picture(&tool(code, "0", angle, false), 96),
                concave_tool_picture(&tool(code, "0", angle, true), 96),
                "{code} draws no stroke"
            );
        }

        let outlines = [
            cylinder.face_tool,
            circle.face_tool,
            disc.face_tool,
            plunged.face_tool,
            stroked.face_tool,
        ];
        for (position, outline) in outlines.iter().enumerate() {
            assert!(!outlines[position + 1..].contains(outline), "{outline}");
        }
    }

    #[test]
    fn the_side_view_has_the_facets_angle() {
        for angle in ["42", "-42", "89.9", "0.1"] {
            let mut fields = ball();
            fields.angle_deg = angle.into();
            let corners = points(&concave_tool_picture(&fields, 96).side_stone);
            assert_eq!(corners.len(), 4, "{angle}");
            let [(x0, y0), (x1, y1)] = [corners[0], corners[1]];
            let typed: f64 = angle.parse().expect("a number");
            let drawn = (y1 - y0).abs().atan2((x1 - x0).abs()).to_degrees();
            assert!((drawn - typed.abs()).abs() < 0.03, "{angle}: {drawn}");
            assert!((f64::midpoint(x0, x1) - 50.0).abs() < 0.2, "{angle}");
            assert!((f64::midpoint(y0, y1) - 50.0).abs() < 0.2, "{angle}");
            if typed.abs() > 40.0 && typed.abs() < 45.0 {
                for &(x, y) in &corners[2..] {
                    let edge = (x - x0).mul_add((y1 - y0) / (x1 - x0), y0);
                    assert_eq!(y > edge, typed > 0.0, "{angle}: ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn the_picture_says_why_there_is_no_tool() {
        let with = |change: fn(&mut ConcaveTierFormFields)| {
            let mut fields = ball();
            change(&mut fields);
            concave_tool_picture(&fields, 96)
        };
        let refused = |note: &str| ToolPicture::refused(note);

        assert_eq!(
            with(|f| f.diameter_ratio = String::new()),
            refused("D/W is required.")
        );
        assert_eq!(
            with(|f| f.angle_deg = String::new()),
            refused("Angle is required.")
        );
        let mut cone = ball();
        cone.tool = "CON".into();
        let mut parsed = cone.clone();
        parsed.indices = "0".into();
        let sentence = parse_concave_tier_form(&parsed, 96)
            .expect_err("a cone needs an angle")
            .message;
        assert_eq!(concave_tool_picture(&cone, 96), ToolPicture::refused(sentence));
        assert_eq!(
            with(|f| f.x = "5".into()),
            refused("The tool lies outside this picture.")
        );

        let off_the_face = with(|f| f.x = "1.05".into());
        assert_eq!(off_the_face.note, "");
        assert!(extent(&off_the_face.face_tool)[1] > 100.0);
        assert!(!off_the_face.side_tool.is_empty() && !off_the_face.side_stone.is_empty());

        assert_eq!(ball().name, "");
        assert_eq!(ball().indices, "");
        assert_eq!(with(|_| {}).note, "");
        assert_eq!(with(|f| f.name = "Table".into()).note, "");

        let no_gear = concave_tool_picture(&ball(), 0);
        assert_ne!(no_gear.note, "");
        assert!(no_gear.side_tool.is_empty() && no_gear.face_tool.is_empty());
    }

    #[test]
    fn the_outline_is_the_convex_hull() {
        let square = vec![
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 2.0],
            [0.0, 2.0],
            [1.0, 1.0],
            [1.0, 0.0],
        ];
        let corners = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        assert_eq!(hull(square.clone()), corners);
        assert_eq!(hull([square.clone(), square].concat()), corners);
        let line = vec![[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]];
        assert_eq!(hull(line), vec![[0.0, 0.0], [2.0, 2.0]]);
        let two = vec![[0.0, 0.0], [1.0, 0.0]];
        assert_eq!(hull(two.clone()), two);
        assert_eq!(hull(vec![[3.0, 4.0]]), vec![[3.0, 4.0]]);
        assert_eq!(hull(Vec::new()), Vec::<[f64; 2]>::new());
        assert_eq!(path(&hull(Vec::new())), "");
    }
}
