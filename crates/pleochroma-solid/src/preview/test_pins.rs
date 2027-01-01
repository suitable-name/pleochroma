//! The one set of frame pins of the preview pipeline, and the fixture they are recorded from.
//!
//! Compiled for this crate's own tests and, behind the `test-support` feature, for the tests
//! of the apps that run the pipeline (the desktop checks that its own frame path produces the
//! pinned frame). It is never part of a release build of the crate.
//!
//! A frame holds the bits of the platform math library (the rasterizer's `tan`, `sin` and
//! `cos`, the diagram's `sin_cos`), which round some arguments differently on another
//! target, so a boundary pixel can move. The pins are therefore those of x86_64 Linux with
//! glibc and are compared there only ([`PINNED_PLATFORM`]). A failed pin prints the values
//! it computed.

use crate::{
    diagram2d::PanelKind,
    preview::{CameraPose, FacetOverlay, PlanJob, ViewMode, ViewSerial, view::ReplanBasis},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use std::{fmt::Debug, sync::Arc};

/// Whether this build runs on the platform the frame pins are recorded on.
pub const PINNED_PLATFORM: bool = cfg!(all(
    target_os = "linux",
    target_env = "gnu",
    target_arch = "x86_64"
));

/// Records a test that finished comparing its reference on the pinned target.
///
/// # Panics
///
/// Panics if the runner requested a receipt and it cannot be written.
pub fn report_linux_pin_reached() {
    use std::{fs::OpenOptions, io::Write as _};
    if !PINNED_PLATFORM {
        return;
    }
    let Some(path) = std::env::var_os("PLEOCHROMA_SIGNOFF_REACHED_RECORD") else {
        return;
    };
    let thread = std::thread::current();
    let test = thread.name().expect("libtest names the pin test thread");
    let mut receipt = OpenOptions::new().append(true).open(path).expect("pin receipt");
    receipt
        .write_all(format!("{test}\n").as_bytes())
        .expect("record the completed Linux pin");
}

/// Why `computed` is not the `pinned` set, or `None` when it is.
///
/// The message names `what` and holds the computed values to record.
#[must_use]
pub fn mismatch<T: Debug + PartialEq>(what: &str, pinned: &T, computed: &T) -> Option<String> {
    (pinned != computed).then(|| {
        format!(
            "{what}: differs from the pins of x86_64 Linux with glibc; pinned {pinned:#x?}, the \
             computed values to record are {computed:#x?}"
        )
    })
}

/// Asserts that `computed` is the `pinned` set.
///
/// # Panics
///
/// When `computed` differs; the message holds the computed values to record ([`mismatch`]).
pub fn assert_matches<T: Debug + PartialEq>(what: &str, pinned: &T, computed: &T) {
    if let Some(message) = mismatch(what, pinned, computed) {
        panic!("{message}");
    }
}

/// A pinned tier: its mast is `mast` whatever the other tiers are.
#[must_use]
pub fn rbc_tier(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The fixture the pinned frame hashes are recorded from: a round brilliant of eight pinned
/// tiers in a 2 x 1 x 2 block.
#[must_use]
pub fn pin_design() -> Design {
    const GIRDLE: [f64; 16] = [
        0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0, 84.0,
        90.0,
    ];
    const BREAK: [f64; 16] = [
        95.0, 1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0, 83.0,
        85.0,
    ];
    const MAIN: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    const STAR: [f64; 8] = [6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gemcad_version: "GemCad 5.0".to_string(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 8,
            mirror: true,
            refractive_index: 1.54,
            headers: Vec::new(),
            footnotes: Vec::new(),
        },
        vec![
            rbc_tier("Table", 0.0, &[], 0.32),
            rbc_tier("Star", 15.0, &STAR, 0.45),
            rbc_tier("Crown Main", 34.5, &MAIN, 0.59),
            rbc_tier("Upper Girdle", 41.0, &BREAK, 0.67),
            rbc_tier("Girdle", 90.0, &GIRDLE, 1.0),
            rbc_tier("Pavilion Main", -41.0, &MAIN, 0.67),
            rbc_tier("Lower Girdle", -42.5, &BREAK, 0.68),
            rbc_tier("Culet", -0.0, &[], 0.88),
        ],
    )
}

/// The camera every pinned frame is drawn with.
pub const PIN_CAMERA: CameraPose = CameraPose {
    roll: 0.0,
    pan: [0.0, 0.0],
    yaw: 0.6,
    pitch: 0.45,
    distance: 2.4,
};

/// The highlight the pinned frames carry: a hover, a clicked facet and a multi-selection.
#[must_use]
pub fn pin_overlay() -> FacetOverlay {
    FacetOverlay {
        hovered: Some(20),
        selected_facet: Some(21),
        multi_selected: vec![30, 31],
        provisional: Vec::new(),
        moved: Vec::new(),
        numbering: None,
    }
}

/// The job of a pinned frame, as the desktop's `submit_preview_replan_for` builds it: a full
/// solve of [`pin_design`], tier 2 selected, generation 3, the preform shown.
#[must_use]
pub fn pin_plan_job(
    view_mode: ViewMode,
    size: (u32, u32),
    enlarged_panel: Option<PanelKind>,
) -> PlanJob {
    let design = pin_design();
    let n_d = design.effective_refractive_index();
    PlanJob {
        design: Arc::new(design),
        basis: ReplanBasis::FullSolve,
        camera: PIN_CAMERA,
        size,
        selected_tier: Some(2),
        n_d,
        view_mode,
        view_serial: ViewSerial::next(),
        generation: 3,
        tint_preform: true,
        enlarged_panel,
        cut_steps: None,
    }
}

/// One pinned frame: the view it is drawn in and the hashes of its buffers.
///
/// The hashes are FNV-1a (`mesh_cache::fnv1a_64`) over the exact bytes of `[solid image,
/// solid pick, edges image, diagram image, diagram pick, tooth buffer]`, `0` where the frame
/// has none. The blank solid slots in Diagram mode are expanded by [`FramePin::solid_hashes`].
/// Each job gets one planned request followed by an overlay update with
/// [`pin_overlay`]. The diagram slots also depend on the label text.
pub struct FramePin {
    /// A name for the failure message.
    pub name: &'static str,
    /// The view mode of the planned request.
    pub view_mode: ViewMode,
    /// The raster size of the planned request.
    pub size: (u32, u32),
    /// The enlarged diagram panel of the planned request.
    pub enlarged_panel: Option<PanelKind>,
    /// The recorded hashes.
    pub pins: [u64; 6],
}

/// A wholly transparent unallocated Diagram-mode layer at its logical viewport size.
/// Check storage before projecting it, including the empty pick lookup at every pixel.
pub(super) fn diagram_solid_hashes(
    size: (u32, u32),
    image: &[u8],
    pick: &crate::pick::PickBuffer,
) -> [u64; 2] {
    use crate::mesh_cache::fnv1a_64;

    assert_eq!(image, &[0; 4], "the initial solid raster must be untouched");
    assert_eq!((pick.width(), pick.height()), (0, 0));
    assert!(pick.pick().is_empty(), "a diagram has no solid picks");
    let (width, height) = size;
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    [
        fnv1a_64(pixels.clone().flat_map(|_| image.iter().copied())),
        fnv1a_64(pixels.flat_map(|(x, y)| {
            pick.facet_at(x, y)
                .map_or(0, |facet| facet + 1)
                .to_le_bytes()
        })),
    ]
}

impl FramePin {
    /// Hash the solid layers at the pinned viewport size. Diagram jobs leave the initial
    /// transparent pixel untouched and return an empty pick buffer. The recorded frame
    /// represents those same layers at full size, so sample the pixel and the pick lookup
    /// across the viewport without allocating a solid frame.
    ///
    /// # Panics
    ///
    /// If a Diagram job wrote a solid pixel, resized the raster or retained solid picks.
    #[must_use]
    pub fn solid_hashes(&self, image: &[u8], pick: &crate::pick::PickBuffer) -> [u64; 2] {
        use crate::mesh_cache::fnv1a_64;

        if !self.view_mode.is_diagram() {
            return [
                fnv1a_64(image.iter().copied()),
                fnv1a_64(pick.pick().iter().flat_map(|value| value.to_le_bytes())),
            ];
        }
        diagram_solid_hashes(self.size, image, pick)
    }

    /// The job of this frame ([`pin_plan_job`]).
    #[must_use]
    pub fn job(&self) -> PlanJob {
        pin_plan_job(self.view_mode, self.size, self.enlarged_panel)
    }
}

/// The hashes of the Solid frame.
const SOLID: [u64; 6] = [0xd3e2_c9f2_6779_e87f, 0xae54_7f96_c39d_a897, 0, 0, 0, 0];
/// The hashes of the Both frame (Solid with the edges layer).
const BOTH: [u64; 6] = [
    0xd3e2_c9f2_6779_e87f,
    0xae54_7f96_c39d_a897,
    0x6b2d_567b_77f2_59f1,
    0,
    0,
    0,
];
/// The hashes of the three-panel Diagram frame.
const DIAGRAM: [u64; 6] = [
    0x0fef_85e8_61d9_fd25,
    0x0fef_85e8_61d9_fd25,
    0,
    0x3030_add1_9125_fcec,
    0xd407_d274_4074_6de9,
    0x0062_587b_d0a3_1ffc,
];
/// The hashes of the Diagram frame with one enlarged panel.
const SINGLE_PANEL: [u64; 6] = [
    0x326e_0739_b4ae_7325,
    0x326e_0739_b4ae_7325,
    0,
    0x189d_57c1_ffd1_3f58,
    0x6e38_30b8_b9f6_10f0,
    0x2544_11cd_a157_1551,
];

/// Asserts that `computed` holds the pinned hashes of every frame of [`FRAME_PINS`], in order,
/// as drawn by `path`.
///
/// # Panics
///
/// When any frame differs from its pins. The message names every such frame with the values
/// it computed, so one run gives the whole set to record.
pub fn assert_frame_pins(path: &str, computed: &[[u64; 6]; 4]) {
    let failures: Vec<String> = FRAME_PINS
        .iter()
        .zip(computed)
        .filter_map(|(pin, hashes)| mismatch(&format!("{}, {path}", pin.name), &pin.pins, hashes))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The four pinned frames.
pub static FRAME_PINS: [FramePin; 4] = [
    FramePin {
        name: "solid",
        view_mode: ViewMode::Solid,
        size: (160, 120),
        enlarged_panel: None,
        pins: SOLID,
    },
    FramePin {
        name: "both",
        view_mode: ViewMode::Both,
        size: (160, 120),
        enlarged_panel: None,
        pins: BOTH,
    },
    FramePin {
        name: "diagram",
        view_mode: ViewMode::Diagram,
        size: (360, 180),
        enlarged_panel: None,
        pins: DIAGRAM,
    },
    FramePin {
        name: "single panel diagram",
        view_mode: ViewMode::Diagram,
        size: (240, 240),
        enlarged_panel: Some(PanelKind::Pavilion),
        pins: SINGLE_PANEL,
    },
];

#[cfg(test)]
mod tests {
    use super::{FRAME_PINS, assert_frame_pins, mismatch};

    /// A set that matches gives no message; a set that differs gives the computed values to
    /// record.
    #[test]
    fn a_mismatch_holds_the_computed_values() {
        assert_eq!(mismatch("x", &1_u64, &1), None);
        let differs = mismatch("x", &1_u64, &0xab).expect("another value is a mismatch");
        assert!(differs.starts_with("x: differs"), "{differs}");
        assert!(differs.contains("0xab"), "{differs}");
    }

    /// When every frame differs, one failure names every frame, so one run gives the whole set
    /// to record.
    #[test]
    fn one_failure_names_every_differing_frame() {
        let failure = std::panic::catch_unwind(|| assert_frame_pins("test path", &[[0; 6]; 4]))
            .expect_err("frames of zeros are not the pins");
        let message = failure
            .downcast_ref::<String>()
            .expect("a formatted panic message");
        for pin in &FRAME_PINS {
            let head = format!("{}, test path:", pin.name);
            assert!(
                message.lines().any(|line| line.starts_with(&head)),
                "{head} is missing from {message}"
            );
        }
    }
}
