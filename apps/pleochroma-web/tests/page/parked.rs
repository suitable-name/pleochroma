//! The controls Simple parks (`PARKED_FILES`), read on the running page in Simple, in a lesson
//! that allows the advanced group, after leaving it and in Advanced.
//!
//! [`CONTROLS`] has one row for every entry of `PARKED_FILES`: the surface that draws the
//! control, the label it is read under, and the label of the element that reports whether it
//! accepts input. A row without such a label reports no enabled state: menu items, the dock's
//! and the table's buttons and the pills (`guide_controls` reads their state), rows read by
//! the caption over a field, slider or spin box, the Mirror switch, and the Cheater Offset
//! heading, which is read by its caption.
//!
//! The lesson is `app-command-palette`, step 1: it allows the advanced group and History and
//! locks the design settings, the tier form and the tier table. So a parked control of a
//! locked group is shown there and does not accept input.

use std::collections::BTreeSet;

use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::ExternalProportions};
use pleochroma_cut_core::{
    design::{ConcaveTier, ConcaveTool, ConstraintTier, Design, TierTarget, ToolMotion},
    native::{DesignExtras, design_to_string},
};
use pleochroma_editor::guide::{GuideCatalog, PARKED_FILES, WebLibrary};
use pleochroma_web::{
    DesignSettingsModel, GuideModel, MaterialEditorModel, PreferencesModel, RenderModel,
    RetargetModel, StoneModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, center_points_design, design_text, file_text, open};

const LESSON: &str = "app-command-palette";

/// The row of [`rig`]'s crown main, which the file stated another meet for.
const C1_ROW: i32 = 3;
/// The row of [`rig`]'s upper girdle tier, whose orbit lacks one facet.
const C2_ROW: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Surface {
    FileMenu,
    EditMenu,
    Dock,
    SelectedRows,
    SolidView,
    RenderView,
    PathTracedPanel,
    RayTracedPanel,
    GpuNotTested,
    GpuFailed,
    OptimizeTab,
    TierTab,
    ConcaveTab,
    PreformTab,
    StoneMenu,
    DesignSettings,
    Retarget,
    MaterialEditor,
}

/// The surfaces each test below reads; together they are all of them.
const MENUS_AND_DOCK: &[Surface] = &[
    Surface::FileMenu,
    Surface::EditMenu,
    Surface::Dock,
    Surface::SelectedRows,
];
const VIEWS: &[Surface] = &[
    Surface::SolidView,
    Surface::RenderView,
    Surface::PathTracedPanel,
    Surface::RayTracedPanel,
    Surface::GpuNotTested,
    Surface::GpuFailed,
];
const INSPECTOR: &[Surface] = &[
    Surface::OptimizeTab,
    Surface::TierTab,
    Surface::PreformTab,
    Surface::StoneMenu,
];
const DIALOGS: &[Surface] = &[
    Surface::DesignSettings,
    Surface::Retarget,
    Surface::MaterialEditor,
];
const CONCAVE: &[Surface] = &[Surface::ConcaveTab];

/// What on the page shows that a parked control is there.
#[derive(Clone, Copy)]
enum Read {
    /// Elements with exactly this label.
    Label(&'static str),
    /// Labels that begin with this (the rest is the design's value).
    Prefix(&'static str),
}

struct Control {
    /// The `PARKED_FILES` entry.
    parked: (&'static str, &'static str),
    surface: Surface,
    read: Read,
    /// The label of the element that reports the enabled state, and that state in the lesson.
    reports: Option<(&'static str, bool)>,
}

impl Control {
    const fn new(label: &'static str, file: &'static str, surface: Surface) -> Self {
        Self {
            parked: (label, file),
            surface,
            read: Read::Label(label),
            reports: None,
        }
    }

    const fn read(mut self, read: Read) -> Self {
        self.read = read;
        self
    }

    const fn reports(mut self, label: &'static str, in_lesson: bool) -> Self {
        self.reports = Some((label, in_lesson));
        self
    }

    fn count(&self, page: &Page) -> usize {
        match self.read {
            Read::Label(label) => page.count(label),
            Read::Prefix(prefix) => page
                .labels()
                .iter()
                .filter(|label| label.starts_with(prefix))
                .count(),
        }
    }
}

const APP: &str = "ui/app.slint";
const COMMANDS: &str = "ui/editor/tier_table_commands.slint";
const ROW: &str = "ui/editor/tier_table_row.slint";
const TOOLBAR: &str = "ui/editor/tier_table_toolbar.slint";
const OPTIMIZE: &str = "ui/editor/optimize_tab.slint";
const TIER: &str = "ui/editor/inspector_tier.slint";
const PREFORM: &str = "ui/editor/inspector_preform.slint";
const SETTINGS: &str = "ui/editor/design_settings.slint";
const RETARGET: &str = "ui/editor/retarget_dialog.slint";
const PANEL: &str = "ui/components/render_settings_panel.slint";
const PER_AXIS: &str = "ui/editor/material_editor/per_axis_curves.slint";
const FILTER: &str = "Filter tiers by name, index, block or strategy...";
const Y_OFFSET: &str = "Girdle Y-Offset (mm; positive moves the girdle plane toward the crown)";
const SG: &str = "SG (carat estimate only)";
const VARY: &str = "Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)";

use Surface::{
    ConcaveTab, DesignSettings, Dock, EditMenu, FileMenu, GpuFailed, GpuNotTested, MaterialEditor,
    OptimizeTab, PathTracedPanel, PreformTab, RayTracedPanel, RenderView, Retarget, SelectedRows,
    SolidView, StoneMenu, TierTab,
};

/// One row per `PARKED_FILES` entry. The second "Complete Orbit" (the table's orbit cell) has
/// no label of its own and is read by clicking it, see [`check_orbit_cell`].
const CONTROLS: &[Control] = &[
    Control::new("Export .gcs", APP, FileMenu),
    Control::new("Angle Sweep...", APP, EditMenu),
    Control::new("Edit as Text...", APP, EditMenu),
    Control::new("Baseline", COMMANDS, Dock),
    Control::new("Complete Orbit", COMMANDS, Dock),
    Control::new("Complete Orbit", ROW, Dock),
    Control::new(FILTER, TOOLBAR, Dock).reports(FILTER, true),
    Control::new("Adopt All", TOOLBAR, Dock),
    Control::new("Steps / Mirror", TOOLBAR, Dock),
    Control::new("Adopt", ROW, Dock),
    Control::new("Pin", ROW, Dock),
    Control::new("Detach", ROW, Dock),
    Control::new("Reattach", ROW, Dock),
    Control::new("Adopt Sel.", TOOLBAR, SelectedRows),
    Control::new("Tilt Chart", "ui/components/solid_toolbar.slint", SolidView)
        .reports("Tilt Chart", true),
    Control::new("Tilt Chart", "ui/views/render.slint", RenderView).reports("Tilt Chart", true),
    Control::new("Head Shadow", PANEL, PathTracedPanel),
    Control::new("Surface Glare", PANEL, PathTracedPanel),
    Control::new("Bounces", PANEL, PathTracedPanel),
    Control::new("GPU Rendering", PANEL, PathTracedPanel).reports("GPU Rendering", true),
    Control::new("Anti-Aliasing", PANEL, RayTracedPanel),
    Control::new("Fire", PANEL, RayTracedPanel).reports("Fire", true),
    Control::new("Test GPU", PANEL, GpuNotTested).reports("Test GPU", true),
    Control::new("Forget GPU Test Result", PANEL, GpuFailed)
        .reports("Forget GPU Test Result", true),
    Control::new("Evaluation Budget / Seed", OPTIMIZE, OptimizeTab).reports("budget", true),
    Control::new("Polish", OPTIMIZE, OptimizeTab).reports("Polish", true),
    Control::new("Only Selected Tiers", OPTIMIZE, OptimizeTab).reports("Only Selected Tiers", true),
    Control::new("Vary Anchored Tiers", OPTIMIZE, OptimizeTab)
        .read(Read::Label(VARY))
        .reports(VARY, true),
    Control::new("Deep Solve", OPTIMIZE, OptimizeTab).reports("Deep Solve", true),
    Control::new("Rotate <", TIER, TierTab).reports("Rotate <", false),
    Control::new("Rotate >", TIER, TierTab).reports("Rotate >", false),
    Control::new("Cheater Offset (deg)", TIER, TierTab).read(Read::Prefix("Cheater Offset (deg)")),
    Control::new("Strategy", TIER, TierTab).read(Read::Prefix("Strategy: ")),
    Control::new("Orbit", TIER, TierTab).read(Read::Prefix("Orbit: ")),
    Control::new("File says this tier", TIER, TierTab).read(Read::Prefix("File says this tier ")),
    Control::new("Orbit", "ui/editor/inspector_concave.slint", ConcaveTab)
        .read(Read::Prefix("Orbit: ")),
    Control::new(Y_OFFSET, PREFORM, PreformTab),
    Control::new("Eff. RI", PREFORM, PreformTab).read(Read::Prefix("Eff. RI ")),
    Control::new(SG, PREFORM, PreformTab).reports("use material default", true),
    Control::new("Specific Gravity Used", PREFORM, PreformTab)
        .read(Read::Prefix("Specific Gravity Used: ")),
    Control::new("RI Override", "ui/editor/stone_tab.slint", StoneMenu)
        .reports("RI Override", false),
    Control::new("Symmetry order", SETTINGS, DesignSettings),
    Control::new("Mirror", SETTINGS, DesignSettings),
    Control::new("Apply Symmetry", SETTINGS, DesignSettings).reports("Apply Symmetry", false),
    Control::new("Extra Header Lines", SETTINGS, DesignSettings)
        .read(Read::Label("Extra Header Lines (join with \";\")")),
    Control::new("Footnotes", SETTINGS, DesignSettings)
        .read(Read::Label("Footnotes (join with \";\")")),
    Control::new("Index offset (teeth)", SETTINGS, DesignSettings),
    Control::new(
        "Printed Proportions",
        "ui/editor/printed_proportions.slint",
        DesignSettings,
    ),
    Control::new("Mode", RETARGET, Retarget),
    Control::new("Crown Follows the Pavilion", RETARGET, Retarget)
        .reports("Crown Follows the Pavilion", true),
    Control::new("Scale Crown by Ratio", RETARGET, Retarget).reports("Scale Crown by Ratio", true),
    Control::new(
        "Coefficients",
        "ui/editor/material_editor/rindex_curve.slint",
        MaterialEditor,
    ),
    Control::new("Per-Axis Curves", PER_AXIS, MaterialEditor).read(Read::Label("Per-Axis Curves:")),
    Control::new("Curves", PER_AXIS, MaterialEditor),
];

impl Surface {
    /// Whether the surface is opened over the page, so that labels of the same words may
    /// already be there while it is closed.
    const fn is_overlay(self) -> bool {
        matches!(
            self,
            FileMenu
                | EditMenu
                | PathTracedPanel
                | RayTracedPanel
                | GpuNotTested
                | GpuFailed
                | DesignSettings
                | Retarget
                | MaterialEditor
        )
    }

    fn open(self, page: &Page) {
        match self {
            FileMenu => page.click("File"),
            EditMenu => page.click("Edit"),
            // The Solid view's figures card has controls of its own.
            Dock => page.click("Diagram"),
            SelectedRows => {
                let table = page.ui().global::<TierTableModel>();
                table.invoke_select_tier(1);
                table.invoke_select_range(2);
            }
            SolidView => page.click("Solid"),
            RenderView => page.click("Render"),
            PathTracedPanel => open_panel(page, 0, None),
            RayTracedPanel => open_panel(page, 1, None),
            GpuNotTested => open_panel(page, 0, Some(1)),
            GpuFailed => open_panel(page, 0, Some(4)),
            OptimizeTab => page.show_inspector_tab(2),
            TierTab => {
                page.ui()
                    .global::<TierTableModel>()
                    .invoke_select_tier(C1_ROW);
                page.show_inspector_tab(0);
            }
            ConcaveTab => {
                let table = page.ui().global::<TierTableModel>();
                // The concave rows follow the flat ones.
                let last = i32::try_from(table.get_rows().row_count()).expect("a row count") - 1;
                table.invoke_select_tier(last);
                page.show_inspector_tab(0);
            }
            PreformTab => page.show_inspector_tab(1),
            StoneMenu => {
                page.show_inspector_tab(5);
                page.ui().global::<StoneModel>().set_menu_open(true);
            }
            DesignSettings => page.ui().global::<DesignSettingsModel>().set_open(true),
            Retarget => {
                page.ui().global::<RetargetModel>().invoke_open();
                // The dialog checks its proposal in a Worker and its boxes wait for it.
                page.wait_ms(500);
                page.workers().finish_solves();
                page.wait_ms(300);
            }
            MaterialEditor => {
                let editor = page.ui().global::<MaterialEditorModel>();
                editor.invoke_open_for_selection();
                page.settle();
                // Uniaxial: the per-axis curves belong to an anisotropic material.
                editor.set_optical_character_index(1);
            }
        }
        page.settle();
    }

    fn close(self, page: &Page) {
        match self {
            FileMenu | EditMenu => page.press("Escape"),
            SelectedRows => page.ui().global::<TierTableModel>().invoke_clear_multi(),
            PathTracedPanel | RayTracedPanel | GpuNotTested | GpuFailed => {
                page.ui().global::<RenderModel>().set_panel_open(false);
            }
            StoneMenu => page.ui().global::<StoneModel>().set_menu_open(false),
            DesignSettings => page.ui().global::<DesignSettingsModel>().set_open(false),
            Retarget => page.ui().global::<RetargetModel>().invoke_close(),
            MaterialEditor => page.ui().global::<MaterialEditorModel>().set_open(false),
            Dock | SolidView | RenderView | OptimizeTab | TierTab | ConcaveTab | PreformTab => {}
        }
        page.settle();
    }
}

/// Shows the Render view's settings panel with `engine`; `gpu` puts the GPU test's state
/// (`RenderModel.gpu-state`) in place, with a result that can be forgotten.
fn open_panel(page: &Page, engine: i32, gpu: Option<i32>) {
    page.click("Render");
    let render = page.ui().global::<RenderModel>();
    render.set_engine(engine);
    if let Some(state) = gpu {
        render.set_gpu_state(state);
        render.set_gpu_can_forget(true);
    }
    render.set_panel_open(true);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Simple,
    Lesson,
    After,
    Advanced,
}

impl Mode {
    const fn shows(self) -> bool {
        matches!(self, Self::Lesson | Self::Advanced)
    }
}

/// Runs `check` on the open design in Simple, in the lesson, after leaving it and in Advanced.
fn each_mode(page: &Page, check: impl Fn(&Page, Mode)) {
    let simple = || page.ui().global::<PreferencesModel>().get_simple_mode();
    assert!(simple(), "a first start is Simple");
    check(page, Mode::Simple);

    let guide = GuideCatalog::new()
        .web_guides(WebLibrary::Available)
        .into_iter()
        .find(|guide| guide.id == LESSON)
        .expect("the palette lesson is offered");
    page.enter_lesson_index(&guide, 0);
    check(page, Mode::Lesson);
    assert!(simple(), "the lesson keeps the mode");

    page.ui().global::<GuideModel>().invoke_close();
    page.settle();
    assert!(simple());
    check(page, Mode::After);

    page.click("Advanced Interface");
    assert!(!simple());
    check(page, Mode::Advanced);
}

fn check_surface(page: &Page, surface: Surface, mode: Mode) {
    let rows: Vec<&Control> = CONTROLS
        .iter()
        .filter(|control| control.surface == surface && control.parked != ("Complete Orbit", ROW))
        .collect();
    let closed: Vec<usize> = rows
        .iter()
        .map(|control| {
            if surface.is_overlay() {
                control.count(page)
            } else {
                0
            }
        })
        .collect();
    surface.open(page);
    for (control, closed) in rows.iter().zip(closed) {
        let what = format!("{mode:?}, {surface:?}: {:?}", control.parked);
        // A scroll view (the render settings are 560px high at most) hides its lower rows.
        if mode.shows()
            && let Read::Label(label) = control.read
        {
            page.scroll_into_view(label);
        }
        let shown = control.count(page) > closed;
        assert_eq!(shown, mode.shows(), "{what} shown");
        if shown && let Some((label, in_lesson)) = control.reports {
            let enabled = mode != Mode::Lesson || in_lesson;
            assert_eq!(page.control_enabled(label), Some(enabled), "{what} enabled");
        }
    }
    if surface == Dock {
        check_orbit_cell(page, mode);
    }
    if surface == DesignSettings {
        // Never parked, and locked with its group.
        assert_eq!(page.count("Apply Gear"), 1, "{mode:?}");
        let enabled = mode != Mode::Lesson;
        assert_eq!(
            page.is_enabled("Apply Gear"),
            enabled,
            "{mode:?}: Apply Gear"
        );
    }
    surface.close(page);
}

/// The orbit cell completes the orbit on a click: only in Advanced here, for Simple has no
/// click there and the lesson locks the tier table.
fn check_orbit_cell(page: &Page, mode: Mode) {
    let status = page
        .ui()
        .global::<TierTableModel>()
        .get_rows()
        .row_data(C2_ROW)
        .expect("the upper girdle row")
        .orbit_status
        .to_string();
    assert!(!status.is_empty(), "the tier lacks a facet of its orbit");
    let before = design_text(page);
    page.scroll_into_view(&status);
    page.click(&status);
    page.workers().finish_solves();
    let completed = design_text(page) != before;
    assert_eq!(
        completed,
        mode == Mode::Advanced,
        "{mode:?}: the orbit cell"
    );
    if completed {
        page.press("Ctrl+Z");
        page.workers().finish_solves();
        assert_eq!(design_text(page), before, "Undo takes the orbit back");
    }
}

/// The center-point design with what the table's and the Tier tab's parked controls need: a
/// detached facet (G1), a meet the file stated (C1) and a tier with a named meet and an
/// incomplete orbit (C2, row [`C2_ROW`]).
pub fn rig() -> Design {
    let base = center_points_design(41.0);
    let mut tiers = base.tiers.clone();
    tiers[0].detached = vec![0.0];
    tiers[3].imported_meet = Some(MeetConstraint::MeetExisting);
    tiers.insert(
        C2_ROW,
        ConstraintTier {
            angle_deg: 40.0,
            name: "C2".to_owned(),
            indices: [6u8, 18, 30, 42, 54, 66, 78].map(f64::from).to_vec(),
            constraint: MeetConstraint::MeetNamed(vec!["G1".to_owned(), "C1".to_owned()]),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        },
    );
    let mut design = Design::new(base.preform, base.meta, tiers);
    design.material = base.material;
    for at in [1, 2] {
        design
            .tier_targets
            .insert(design.tier_ids[at], TierTarget::CenterPoint);
    }
    design
}

fn read_surfaces(design: &str, surfaces: &[Surface]) {
    Browser::new().page(|page| {
        // What a narrow or low window scrolls out of view is not among the page's elements: the
        // table's orbit column, the lower rows of the render settings.
        page.resize(2400, 2000);
        open(page, design);
        each_mode(page, |page, mode| {
            for &surface in surfaces {
                check_surface(page, surface, mode);
            }
        });
    });
}

/// Fails when `PARKED_FILES` gains a control without a row here, keeps a row for one it
/// lost, or a row lies on a surface no test reads.
#[test]
fn every_parked_control_has_a_row_that_a_test_reads() {
    let listed: BTreeSet<_> = PARKED_FILES.iter().copied().collect();
    let rows: BTreeSet<_> = CONTROLS.iter().map(|control| control.parked).collect();
    assert_eq!(rows, listed);
    assert_eq!(CONTROLS.len(), PARKED_FILES.len(), "one row each");
    let read = [MENUS_AND_DOCK, VIEWS, INSPECTOR, DIALOGS, CONCAVE].concat();
    for control in CONTROLS {
        assert!(read.contains(&control.surface), "{:?}", control.parked);
    }
}

/// Fails when a parked menu item or table control shows in Simple, is missing in the
/// lesson or in Advanced, or stays after the lesson.
#[test]
fn parked_menu_items_and_table_controls_follow_the_mode_and_the_lesson() {
    read_surfaces(&file_text(&rig()), MENUS_AND_DOCK);
}

/// The same for the Solid and Render views and the render settings panel.
#[test]
fn parked_view_controls_follow_the_mode_and_the_lesson() {
    read_surfaces(&file_text(&rig()), VIEWS);
}

/// The same for the inspector's tabs; also fails when a parked control of a group the
/// lesson locks accepts input there.
#[test]
fn parked_inspector_controls_follow_the_mode_and_the_lesson() {
    // Deep Solve accepts input only for a design with printed proportions.
    let printed = ExternalProportions {
        lw: Some(1.0),
        ..ExternalProportions::default()
    };
    let text = design_to_string(&rig(), Some(&printed), &DesignExtras::default())
        .expect("the design saves");
    read_surfaces(&text, INSPECTOR);
}

/// The same for Design Settings, Retarget and the Material Editor.
#[test]
fn parked_dialog_controls_follow_the_mode_and_the_lesson() {
    read_surfaces(&file_text(&rig()), DIALOGS);
}

/// The same for the concave form's orbit line.
#[test]
fn the_concave_forms_parked_line_follows_the_mode_and_the_lesson() {
    let mut design = center_points_design(41.0);
    design.concave_tiers.push(ConcaveTier {
        name: "Dimple".to_owned(),
        angle_deg: 45.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Sphere,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.4,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    });
    design.ensure_concave_tier_ids();
    read_surfaces(&file_text(&design), CONCAVE);
}

/// The History tab's controls only Advanced shows (not in `PARKED_FILES`).
const PARKED_HISTORY: [&str; 4] = ["Trials", "Variants", "Save as Variant", "Keep as Trial"];

/// Fails when a history control shows in Simple, is missing in the lesson or in
/// Advanced, or the steps are parked with them.
#[test]
fn the_history_tabs_advanced_controls_follow_the_mode_and_the_lesson() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        // The Solid view's figures card has its own Keep as Trial.
        page.click("Diagram");
        each_mode(page, |page, mode| {
            page.show_inspector_tab(4);
            page.wait_ms(400);
            for label in PARKED_HISTORY {
                assert_eq!(
                    page.count(label),
                    usize::from(mode.shows()),
                    "{mode:?}: {label}"
                );
            }
            if mode.shows() {
                assert!(page.is_enabled("Save as Variant"), "{mode:?}");
                assert!(page.is_enabled("Keep as Trial"), "{mode:?}");
            }
            assert!(page.has("Start"), "{mode:?}: the steps are never parked");
        });
    });
}
