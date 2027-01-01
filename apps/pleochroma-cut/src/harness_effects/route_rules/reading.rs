//! What the routes of the reading steps decide from the values they read.

use pleochroma_editor::crystal_axis::SECOND_AXIS_NOTE;

/// How far from the lap center the mast may stand and still count as at it, in millimeters.
const AT_CENTER_MM: f32 = 0.5;
/// How far the Mast Position slider has to move the mast to count, in millimeters.
const SLID_MM: f32 = 1.0;
/// The sweep preset Wide.
const WIDE: i32 = 2;

/// How far, in radians, a drag has to turn the camera to count.
const TURNED_RAD: f32 = 0.01;

/// Whether the camera turned between two yaws, in radians: by more than 0.01.
#[must_use]
pub const fn turned(from: f32, to: f32) -> bool {
    (to - from).abs() > TURNED_RAD
}

/// Whether the figures over the picture followed the axis into the table plane: `axis` and
/// `doubling` are the two rows as they are read out now, `old` is the Doubling row from before.
#[must_use]
pub fn doubling_followed(old: &str, axis: &str, doubling: &str) -> bool {
    axis == "Axis 90\u{b0}" && doubling.starts_with("Doubling ") && doubling != old
}

/// Whether the section says that the color is approximate, in the words the lesson quotes.
#[must_use]
pub fn approximate_note(second_set: bool, note: &str) -> bool {
    !second_set && note == SECOND_AXIS_NOTE
}

/// What `FacetingMachineModel` holds after a press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MachineRead {
    /// The mast position in millimeters, from the lap center.
    pub mast_mm: f32,
    /// The Sweep Range preset.
    pub sweep: i32,
}

/// The presses of the Faceting Machine step, in their order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MachineStep {
    /// Before the first press.
    Start,
    /// After Mast to the Side.
    SideMast,
    /// After the Mast Position slider was dragged away from `from_mm`.
    Slid {
        /// The mast position before the drag.
        from_mm: f32,
    },
    /// After Arm Points at the Lap Center.
    CenterArm,
    /// After Wide.
    Wide,
    /// After Done.
    Done,
}

/// Why the machine does not stand as `step` leaves it; `None` when it does.
#[must_use]
pub fn machine_fault(step: MachineStep, read: MachineRead) -> Option<&'static str> {
    let centered = read.mast_mm.abs() < AT_CENTER_MM;
    let wide = read.sweep == WIDE;
    match step {
        MachineStep::Start => {
            (!centered).then_some("the mast stands to the side before the lesson moves it")
        }
        MachineStep::SideMast => centered.then_some("Mast to the Side did not move the mast"),
        MachineStep::Slid { from_mm } => ((read.mast_mm - from_mm).abs() < SLID_MM)
            .then_some("the Mast Position slider did not move the mast"),
        MachineStep::CenterArm => {
            (!centered).then_some("Arm Points at the Lap Center left the mast to the side")
        }
        MachineStep::Wide => (!wide).then_some("Wide did not become the Sweep Range"),
        MachineStep::Done => {
            (!(centered && wide)).then_some("the machine did not stay set after Done")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MachineRead, MachineStep, SECOND_AXIS_NOTE, approximate_note, doubling_followed,
        machine_fault, turned,
    };

    #[test]
    fn a_control_that_did_nothing_is_no_effect() {
        for (to, expected) in [(0.60, false), (0.605, false), (0.62, true), (0.40, true)] {
            assert_eq!(turned(0.60, to), expected, "{to}");
        }

        let old = "Doubling 3.5 arcmin";
        for (axis, doubling, expected) in [
            ("Axis 90\u{b0}", "Doubling 2.1 arcmin", true),
            ("Axis 90\u{b0}", "Doubling 3.5 arcmin", false),
            ("Axis 0\u{b0}", "Doubling 2.1 arcmin", false),
            ("Axis 90\u{b0}", "Doubling, not measured", false),
            ("Axis 90\u{b0}", "", false),
        ] {
            assert_eq!(
                doubling_followed(old, axis, doubling),
                expected,
                "{axis} {doubling}"
            );
        }

        for (second_set, note, expected) in [
            (false, SECOND_AXIS_NOTE, true),
            (true, SECOND_AXIS_NOTE, false),
            (false, "", false),
            (false, "Another note.", false),
        ] {
            assert_eq!(
                approximate_note(second_set, note),
                expected,
                "{second_set} {note}"
            );
        }
    }

    /// One reading and what is said about it.
    struct Case {
        step: MachineStep,
        mast_mm: f32,
        sweep: i32,
        fault: Option<&'static str>,
    }

    const fn case(
        step: MachineStep,
        mast_mm: f32,
        sweep: i32,
        fault: Option<&'static str>,
    ) -> Case {
        Case {
            step,
            mast_mm,
            sweep,
            fault,
        }
    }

    #[test]
    fn a_dead_control_of_the_machine_is_told_by_its_name() {
        let slid = MachineStep::Slid { from_mm: 30.0 };
        let aside = Some("the mast stands to the side before the lesson moves it");
        let unmoved = Some("Mast to the Side did not move the mast");
        let stuck = Some("the Mast Position slider did not move the mast");
        let left = Some("Arm Points at the Lap Center left the mast to the side");
        let narrow = Some("Wide did not become the Sweep Range");
        let lost = Some("the machine did not stay set after Done");
        for Case {
            step,
            mast_mm,
            sweep,
            fault,
        } in [
            case(MachineStep::Start, 0.0, 1, None),
            case(MachineStep::Start, 30.0, 1, aside),
            case(MachineStep::SideMast, 30.0, 1, None),
            case(MachineStep::SideMast, -30.0, 1, None),
            case(MachineStep::SideMast, 0.0, 1, unmoved),
            case(slid, 90.0, 1, None),
            case(slid, 31.0, 1, None),
            case(slid, 30.5, 1, stuck),
            case(MachineStep::CenterArm, 0.0, 1, None),
            case(MachineStep::CenterArm, 90.0, 1, left),
            case(MachineStep::Wide, 0.0, 2, None),
            case(MachineStep::Wide, 0.0, 1, narrow),
            case(MachineStep::Done, 0.0, 2, None),
            case(MachineStep::Done, 0.0, 1, lost),
            case(MachineStep::Done, 90.0, 2, lost),
        ] {
            let read = MachineRead { mast_mm, sweep };
            assert_eq!(machine_fault(step, read), fault, "{step:?} {read:?}");
        }
    }
}
