//! The texts about the optical figures: for each file a phrase of each text and the number
//! of units that hold it.

use super::FileEntries;

/// The desktop's interface and the sentences its code writes.
pub const APP: &[FileEntries] = &[
    (
        "ui/components/gem_viewport/live_figures.slint",
        &[
            ("Click to copy these figures.", 1),
            ("No light in this view to measure.", 2),
            ("THIS VIEW", 1),
            ("Table up under the grading tray", 1),
        ],
    ),
    (
        "ui/components/solid_viewport/edit_figures.slint",
        &[("Click to copy these figures.", 1)],
    ),
    (
        "ui/components/gem_viewport/figures_help.slint",
        &[
            ("How the Figures Are Measured", 2),
            ("grid of 48 by 48 spots", 1),
            ("The figures add up those lists.", 1),
            ("The tray is not rated:", 1),
            ("describe the cut as a clear stone", 1),
            ("comes from a lit direction your head does not hide.", 1),
            ("Light the first surface reflects to you.", 1),
            ("if your head were not in the way.", 1),
            ("through the stone and out of the pavilion.", 1),
            ("toward the dark half of the room.", 1),
            ("at least half the light leaks", 1),
            ("less light than middle gray", 1),
            ("able to show a spectral color under a small lamp.", 1),
            ("when the stone rocks by 3\u{b0}.", 1),
            ("this program's own measure", 1),
            ("heights above the plane across your line of sight.", 1),
            ("Lost is not an ASET zone.", 1),
            ("Dark: below that plane", 1),
            ("plane across your line of sight (0\u{b0})", 1),
            ("the same zones as the Contrast view", 1),
            ("The shares are the same under any lighting.", 1),
            ("For comparison", 1),
        ],
    ),
    (
        "ui/components/compare_metrics_strip.slint",
        &[
            ("Zones (ASET-style): the share of the stone's face", 1),
            ("Table up under the grading tray, head shadow 16\u{b0}", 1),
            ("The zones do not depend on the lighting.", 1),
        ],
    ),
    (
        "ui/components/performance_graph_dialog.slint",
        &[
            (
                "Scored under the Grading tray with a 16\u{b0} head shadow",
                1,
            ),
            ("its classes are scored like the curves.", 1),
            ("Face-Up Extinction (0\u{b0}, ", 1),
            ("a tenth of the face is see-through.", 2),
            ("Brilliance % (Light Returned)", 1),
            ("Windowing % (See-Through Area)", 1),
            ("Extinction % (Dark Area)", 1),
            (
                "the light that comes back through the stone to your eye.",
                1,
            ),
            ("Show or hide the windowing line", 1),
            ("Show or hide the extinction line", 1),
        ],
    ),
    (
        "ui/components/performance_graph/tilt_overlay_controls.slint",
        &[
            ("mirrors your head.", 1),
            ("keeps its light while you walk around it", 1),
            ("two skies have a hard-edged head", 1),
            ("for the table facet alone", 1),
            ("curves feed scores, filters and the verdict.", 1),
            ("a stone whose light stays with it.", 1),
        ],
    ),
    (
        "ui/components/tilt_batch_dialog.slint",
        &[("This takes much longer than making preview images", 1)],
    ),
    (
        "ui/components/gem_viewport/optical_panel.slint",
        &[
            ("Legend: cyan / windowing", 1),
            ("Shares of the picture's samples.", 1),
        ],
    ),
    (
        "ui/components/solid_viewport/overlays.slint",
        &[("less than a thousandth of its light is left", 1)],
    ),
    (
        "ui/components/retarget_dialog/parts.slint",
        &[("as the stone is tilted", 1)],
    ),
    (
        "ui/components/retarget_dialog/verdict_section.slint",
        &[("with the table facing up", 1)],
    ),
    (
        "ui/components/editor_inspector/candidate_row.slint",
        &[
            ("Tilt brilliance: the light that comes back", 1),
            ("Windowing: the part of the face that is see-through.", 1),
            ("Extinction: the part of the face that reads dark", 1),
        ],
    ),
    (
        "ui/components/parameters_panel/lighting_tab.slint",
        &[
            (
                "For the Grading tray that is no light from behind the stone",
                1,
            ),
            ("How much of the sky the viewer's head hides", 1),
            ("Put the head shadow back to 16 degrees", 1),
            ("One click for a product picture", 1),
            ("Design shows the posed stone too", 1),
            ("not with this light", 1),
        ],
    ),
    (
        "src/gui/library/clipboard.rs",
        &[
            ("Optical Metrics:", 1),
            ("Center Reflection:", 1),
            ("No light in this view to measure.", 1),
            ("No figures to copy.", 1),
        ],
    ),
    (
        "src/gui/render_jobs/tray_notice.rs",
        &[("the Grading tray does not take", 1)],
    ),
    (
        "src/gui/tilt/tilt_hover_preview.rs",
        &[("classes under the grading tray, head shadow 16\u{b0}", 1)],
    ),
];

/// The changed paragraphs, list entries and table rows of the manual.
pub const MANUAL: &[FileEntries] = &[
    (
        "docs/manual/02-catalogue-and-viewing.md",
        &[
            ("the on-screen metrics are Brilliance", 1),
            (
                "its title is **FACE-UP** while the camera looks straight down",
                1,
            ),
            ("an evenly lit half sky on your side of the stone.", 1),
            ("The zones stay with you as you turn the stone.", 1),
            ("under the Grading tray it is not available", 1),
            ("the Grading tray has no light from behind the stone", 1),
            (
                "your choice is kept and applies again under a studio light.",
                2,
            ),
            ("where the Tray Reflection cannot work", 1),
            ("the pose turns the stone in front of both", 1),
            ("16\u{b0} is a head about 30 cm away.", 1),
        ],
    ),
    (
        "docs/manual/33-the-side-panel.md",
        &[("it keeps only its last part", 1)],
    ),
    (
        "docs/manual/32-how-the-figures-are-measured.md",
        &[
            ("This chapter says which card shows what", 1),
            ("describes *this view in this light*", 1),
            (
                "through a grid of 48 by 48 spots laid over the stone's whole outline",
                1,
            ),
            ("This block shows where the light on the face ends up", 1),
            ("**Dark sky**: light that leaves through the crown", 1),
            ("**Unresolved**: light that is not followed further.", 1),
            ("compares each spot with a sheet of white paper", 1),
            ("**Lit:** the light that comes *through the stone*", 1),
            ("**Brilliance by distance.** A row of five figures", 1),
            (
                "the elevation of the direction in which light leaves the stone",
                1,
            ),
            ("| **Dark** | through the pavilion", 1),
            ("*Lost is not an ASET zone*", 1),
            ("The shares do not depend on the lighting.", 1),
            ("neither organization publishes a numeric formula", 1),
            (
                "**Fire** is the light that comes back able to show a spectral color",
                1,
            ),
            (
                "**Scintillation** is how much a spot of the face changes",
                1,
            ),
            ("| Spots across the grid | 48 by 48 |", 1),
            ("Take a flat plate", 1),
            ("its accessible name is \"Copy the Figures\"", 1),
            (
                "The card of the editor's design gives *Scored under the grading tray",
                1,
            ),
            (
                "Light-return figures of different programs are comparable only",
                1,
            ),
            ("**The head.** The row **Brilliance by distance**", 1),
            ("**Tilt.** A tilt curve also depends on what moves", 1),
            ("**Sampling.** Pleochroma traces one ray", 1),
            ("| The card on the picture of a library design |", 1),
            ("**Previews and library materials.**", 1),
            ("**Extinction % (Dark Area)**", 1),
            (
                "The curves are scored under the Grading tray with a head shadow of 16\u{b0}",
                1,
            ),
            ("A fourth badge, **Tilt to Window \u{2039}angle\u{203a}\u{b0}**", 1),
            ("**Head Shadow %** adds the light your head hides", 1),
            (
                "**Compare Skies** (Advanced interface) adds Brilliance with no head",
                1,
            ),
            ("so 721 views are measured.", 1),
            ("The sweep follows the stone's frosting", 1),
        ],
    ),
    (
        "docs/manual/05-solving.md",
        &[
            ("in the design's material under the Grading tray", 1),
            ("| Windowing (part of the face that is see-through) |", 1),
            ("| Extinction (part of the face that reads dark) |", 1),
            (
                "| Brilliance (light back through the stone to the eye, table up) |",
                1,
            ),
            (
                "The *figures card* lies over the picture of the design open",
                1,
            ),
            ("*The figures* are Brilliance, Fire", 1),
            ("**This is not the number on a library design's card.**", 1),
        ],
    ),
    (
        "docs/manual/06-materials-and-refractive-index.md",
        &[(
            "The material keeps its own dispersion: its index curve is moved",
            1,
        )],
    ),
    (
        "docs/manual/08-deep-solve-optimize-adopt.md",
        &[
            ("views near face-up count most", 1),
            ("Every optimization rates under the same light", 1),
            (
                "(721 views, all tilts to \u{b1}90\u{b0}), on the figures' grid",
                1,
            ),
        ],
    ),
    (
        "docs/manual/09-rendering-and-export.md",
        &[
            ("It has the Stone Shadow's scope", 1),
            ("These frames are noisier at the same samples.", 1),
            ("Start with one layer.", 1),
            ("*visible-area diagnostic shares*", 1),
            ("The classes follow the rules of the figures card", 1),
            ("**Fire (Dispersion Potential)** shows where", 1),
            ("Scintillation is a fifth, separate checkbox.", 1),
            (
                "Persistent notices name what the analytical model does not reproduce",
                1,
            ),
        ],
    ),
    (
        "docs/manual/12-troubleshooting-and-limitations.md",
        &[
            ("About 22 % of the face is a window", 1),
            ("| Fire is a small figure", 1),
        ],
    ),
    (
        "docs/manual/14-retarget-snapshot-compare-tilt-curves.md",
        &[
            (
                "under the **Grading tray** with a head shadow of 16\u{b0}",
                1,
            ),
            (
                "| **Brilliance** | The light that comes back through the stone",
                1,
            ),
            ("| **Windowing** |", 1),
            ("| **Extinction** |", 1),
            ("| **Fire** | The light that comes back able", 1),
            ("| **Scintillation** | How much a spot", 1),
            ("| **Contrast** | How strongly", 1),
            ("721 views for each stone", 1),
            ("**Zones (ASET-style).** Under the table", 1),
            ("The footnote of the window names the lighting", 1),
            ("Frosted facets scatter light", 1),
            ("They are scored under one standard", 1),
        ],
    ),
    (
        "docs/manual/17-preferences-and-accessibility.md",
        &[
            ("reads FACE-UP (THIS VIEW", 1),
            ("All of these only hide the control.", 1),
        ],
    ),
    (
        "docs/manual/21-angle-sweeps.md",
        &[
            ("adds three more figures to every angle", 1),
            ("**Brilliance %**, **Windowing %** and **Extinction %**", 1),
            ("**Contrast**, 0 to 100: how strongly", 1),
        ],
    ),
    (
        "docs/manual/23-render-jobs.md",
        &[
            ("The shadow requires a studio light and a backdrop.", 1),
            (
                "The Grading tray and the Contrast view take neither option.",
                1,
            ),
        ],
    ),
    (
        "docs/manual/29-custom-materials-and-color-patterns.md",
        &[(
            "moves the curve so that it reads the typed number at 589.3 nm",
            1,
        )],
    ),
    (
        "docs/manual/appendix-a-glossary.md",
        &[
            ("**Backdrop** \u{2014} ", 1),
            ("**Brightness** \u{2014} ", 1),
            ("**Brilliance** \u{2014} ", 1),
            ("**Contrast** \u{2014} ", 1),
            ("**Extinction** \u{2014} ", 1),
            ("**Fire** \u{2014} ", 1),
            ("**Glare** \u{2014} ", 1),
            ("**Head shadow** \u{2014} ", 1),
            ("**Leak** \u{2014} ", 1),
            ("**Light budget** \u{2014} ", 1),
            ("**Lost** \u{2014} ", 1),
            ("**Scintillation** \u{2014} ", 1),
            ("**Stone Pose** \u{2014} ", 1),
            ("**Stone Shadow** \u{2014} ", 1),
            ("**Tilt average** \u{2014} ", 1),
            ("**Tray Reflection** \u{2014} ", 1),
            ("**Windowing** \u{2014} ", 1),
            ("**Zones (ASET-style)** \u{2014} ", 1),
        ],
    ),
];
