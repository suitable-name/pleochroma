//! The browser's command table: every action the palette can run.
//!
//! **Adding a command is one entry in [`WEB_COMMANDS`]**, with a matching [`WebAction`]. Give
//! it a unique `id`, the name the menu or control shows, a few search keywords, its key
//! combination if the browser has one (it must also be a row of
//! `ui/components/shortcut_overlay.slint`), the checks that decide when it is available (the
//! `enabled:` of the menu item it stands for), and the action the page runs.
//!
//! Every menu item of `ui/app.slint`'s menu bar has an entry here: the lessons tell the
//! learner they can press Ctrl+K and type a command's name, so each menu item must be
//! reachable from the palette. A new menu item adds its row in the same change.
//!
//! Put the guide's lock first in `requires`, so a locked command always says "Locked by the
//! guide".

use super::WebAction;
use pleochroma_editor::{
    commands::{
        registry::{Category, Command, command},
        rules::Check,
        state::GuideGroup,
    },
    guide::{
        CMD_ADOPT_ALL, CMD_COMPARE, CMD_DELETE, CMD_DUPLICATE, CMD_MOVE_DOWN, CMD_MOVE_UP,
        CMD_SNAPSHOT, CMD_SOLVE, CMD_UNDO,
    },
    long_jobs::LongJob,
};

// The requirement lists that several commands share: the guide's lock first, then the menu
// item's own `enabled:` conditions.
const NEW_DESIGN: &[Check] = &[Check::Guide(GuideGroup::NewDesign)];
const FILE_OPS: &[Check] = &[Check::Guide(GuideGroup::FileOps)];
const FILE_OPS_DESIGN: &[Check] = &[Check::Guide(GuideGroup::FileOps), Check::Design];
const UNDO: &[Check] = &[Check::Guide(GuideGroup::History), Check::CanUndo];
const REDO: &[Check] = &[Check::Guide(GuideGroup::History), Check::CanRedo];
const ADVANCED: &[Check] = &[Check::Guide(GuideGroup::Advanced)];
const TO_SIMPLE: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::AdvancedInterfaceOn,
];
const TO_ADVANCED: &[Check] = &[Check::Guide(GuideGroup::Advanced), Check::SimpleInterfaceOn];
// The browser's view tabs are never locked by a lesson, so `Guide(ViewTabs)` always holds
// there; it stays in the list so the command reads like its desktop twin.
const TAB_RENDER: &[Check] = &[Check::Guide(GuideGroup::ViewTabs), Check::Design];
const DESIGN: &[Check] = &[Check::Design];
const SLICE: &[Check] = &[Check::Design, Check::SolidTab];
const SNAP: &[Check] = &[Check::SolidTab];
const TIER_ACTION: &[Check] = &[
    Check::Guide(GuideGroup::TierTable),
    Check::Design,
    Check::TierSelected,
];
const TIER_TABLE: &[Check] = &[Check::Guide(GuideGroup::TierTable), Check::Design];
const SOLVE: &[Check] = &[
    Check::Guide(GuideGroup::Solve),
    Check::Design,
    Check::CanStart(LongJob::Solve),
];
const ADVANCED_DESIGN: &[Check] = &[Check::Guide(GuideGroup::Advanced), Check::Design];
const COMPARE: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::Design,
    Check::BaselineSet,
];
const DESIGN_SETTINGS: &[Check] = &[Check::Guide(GuideGroup::DesignSettings), Check::Design];
const LIBRARY_SELECTED: &[Check] = &[Check::LibrarySelected];

/// Every browser palette command, in the order equal search scores keep.
pub static WEB_COMMANDS: &[Command<WebAction>] = &[
    // --- File -------------------------------------------------------------------------
    command(
        "file.new",
        "New Design...",
        Category::File,
        "create start blank empty template",
        Some("Alt+N"),
        NEW_DESIGN,
        WebAction::FileNew,
    ),
    command(
        "file.open",
        "Open...",
        Category::File,
        "load design file",
        Some("Ctrl+O"),
        FILE_OPS,
        WebAction::FileOpen,
    ),
    command(
        "file.library",
        "Library...",
        Category::File,
        "design library saved in this browser catalog list",
        Some("Alt+L"),
        FILE_OPS,
        WebAction::FileLibrary,
    ),
    command(
        "file.save_asc",
        "Save .asc",
        Category::File,
        "gemcad asc save download",
        Some("Ctrl+Shift+S"),
        FILE_OPS_DESIGN,
        WebAction::FileSaveAsc,
    ),
    command(
        "file.save",
        "Save Design (.psdd)",
        Category::File,
        "psdd save download keep",
        Some("Ctrl+S"),
        FILE_OPS_DESIGN,
        WebAction::FileSave,
    ),
    command(
        "file.save_library",
        "Save to Library",
        Category::File,
        "library keep store current design",
        None,
        FILE_OPS_DESIGN,
        WebAction::FileSaveLibrary,
    ),
    command(
        "file.export_gcs",
        "Export .gcs",
        Category::File,
        "gem cut studio export download",
        None,
        FILE_OPS_DESIGN,
        WebAction::FileExportGcs,
    ),
    command(
        "file.sheet_html",
        "Download Cutting Sheet (HTML)",
        Category::File,
        "cutting sheet instructions html download print",
        None,
        FILE_OPS_DESIGN,
        WebAction::FileSheetHtml,
    ),
    command(
        "file.sheet_pdf",
        "Download Cutting Sheet (PDF)",
        Category::File,
        "cutting sheet instructions pdf download print",
        None,
        FILE_OPS_DESIGN,
        WebAction::FileSheetPdf,
    ),
    command(
        "file.diagram_png",
        "Download Diagram PNG",
        Category::File,
        "diagram png picture image download",
        None,
        FILE_OPS_DESIGN,
        WebAction::FileDiagramPng,
    ),
    command(
        "file.export_png",
        "Export PNG...",
        Category::File,
        "render picture image png dialog",
        None,
        FILE_OPS_DESIGN,
        WebAction::FileExportPng,
    ),
    command(
        "file.render_jobs",
        "Render Jobs...",
        Category::File,
        "queue jobs render later pictures list",
        None,
        FILE_OPS,
        WebAction::FileRenderJobs,
    ),
    // --- Edit -------------------------------------------------------------------------
    command(
        CMD_UNDO,
        "Undo",
        Category::Edit,
        "revert back history",
        Some("Ctrl+Z"),
        UNDO,
        WebAction::EditUndo,
    ),
    command(
        "edit.redo",
        "Redo",
        Category::Edit,
        "again forward history",
        Some("Ctrl+Y"),
        REDO,
        WebAction::EditRedo,
    ),
    command(
        "edit.edit_as_text",
        "Edit as Text...",
        Category::Edit,
        "raw asc text cutting instructions lines type write compare",
        None,
        ADVANCED_DESIGN,
        WebAction::EditAsText,
    ),
    command(
        "edit.preferences",
        "Preferences...",
        Category::Edit,
        "settings options",
        Some("Ctrl+,"),
        ADVANCED,
        WebAction::EditPreferences,
    ),
    command(
        "edit.simple_interface",
        "Use the Simple Interface",
        Category::Edit,
        "simple basic fewer controls mode",
        None,
        TO_SIMPLE,
        WebAction::EditSimpleInterface,
    ),
    command(
        "edit.advanced_interface",
        "Use the Advanced Interface",
        Category::Edit,
        "advanced all controls mode",
        None,
        TO_ADVANCED,
        WebAction::EditAdvancedInterface,
    ),
    // --- View -------------------------------------------------------------------------
    command(
        "view.tab_render",
        "Render Tab",
        Category::View,
        "render tab switch show picture",
        Some("Alt+1"),
        TAB_RENDER,
        WebAction::ViewTabRender,
    ),
    command(
        "view.tab_solid",
        "Solid Tab",
        Category::View,
        "solid tab switch show shaded raster",
        Some("Alt+2"),
        DESIGN,
        WebAction::ViewTabSolid,
    ),
    command(
        "view.tab_diagram",
        "Diagram Tab",
        Category::View,
        "diagram tab cutting drawing plan gemcad 2d switch show",
        Some("Alt+3"),
        DESIGN,
        WebAction::ViewTabDiagram,
    ),
    command(
        "view.slice",
        "Toggle Slice Mode",
        Category::View,
        "cut facet mouse line draw solid tool",
        Some("S"),
        SLICE,
        WebAction::ViewSlice,
    ),
    command(
        "view.snap",
        "Toggle Snap for Angle and Depth",
        Category::View,
        "snapping gear steps handles angle depth solid tool",
        None,
        SNAP,
        WebAction::ViewSnap,
    ),
    command(
        "view.tilt_curve",
        "Tilt Chart",
        Category::View,
        "tilt performance chart curve graph brilliance windowing extinction",
        None,
        DESIGN,
        WebAction::ViewTiltCurve,
    ),
    // --- Tiers ------------------------------------------------------------------------
    command(
        CMD_DUPLICATE,
        "Duplicate Selected Tier",
        Category::Tiers,
        "copy clone",
        None,
        TIER_ACTION,
        WebAction::TierDuplicate,
    ),
    command(
        CMD_DELETE,
        "Delete Selected Tier",
        Category::Tiers,
        "remove",
        None,
        TIER_ACTION,
        WebAction::TierDelete,
    ),
    command(
        CMD_MOVE_UP,
        "Move Selected Tier Earlier",
        Category::Tiers,
        "reorder up cutting order",
        None,
        TIER_ACTION,
        WebAction::TierMoveUp,
    ),
    command(
        CMD_MOVE_DOWN,
        "Move Selected Tier Later",
        Category::Tiers,
        "reorder down cutting order",
        None,
        TIER_ACTION,
        WebAction::TierMoveDown,
    ),
    command(
        CMD_ADOPT_ALL,
        "Adopt All Imported Meets",
        Category::Tiers,
        "adopt convert meet imported",
        None,
        TIER_TABLE,
        WebAction::TierAdoptAll,
    ),
    // --- Solve ------------------------------------------------------------------------
    command(
        CMD_SOLVE,
        "Solve",
        Category::Solve,
        "calculate depths validate check",
        Some("F5"),
        SOLVE,
        WebAction::SolveRun,
    ),
    command(
        "solve.deep",
        "Deep Solve",
        Category::Solve,
        "verify printed proportions repair slow",
        None,
        ADVANCED_DESIGN,
        WebAction::SolveDeep,
    ),
    command(
        "solve.optimize",
        "Optimize Angles...",
        Category::Solve,
        "improve optics search free tiers optimize",
        None,
        ADVANCED_DESIGN,
        WebAction::SolveOptimize,
    ),
    command(
        "solve.retarget",
        "Retarget for Material...",
        Category::Solve,
        "material angles refractive index change",
        None,
        ADVANCED_DESIGN,
        WebAction::SolveRetarget,
    ),
    command(
        CMD_SNAPSHOT,
        "Set as Baseline",
        Category::Solve,
        "capture remember state compare later snapshot",
        None,
        ADVANCED_DESIGN,
        WebAction::SolveSnapshot,
    ),
    command(
        CMD_COMPARE,
        "Compare to Baseline",
        Category::Solve,
        "diff differences changes snapshot",
        None,
        COMPARE,
        WebAction::SolveCompare,
    ),
    // --- Tools ------------------------------------------------------------------------
    command(
        "tools.design_settings",
        "Design Settings...",
        Category::Tools,
        "design settings material gear symmetry proportions printed",
        None,
        DESIGN_SETTINGS,
        WebAction::ToolsDesignSettings,
    ),
    command(
        "tools.material_reference",
        "Material Reference...",
        Category::Tools,
        "materials table gem data hardness toughness refractive index",
        None,
        &[],
        WebAction::ToolsMaterialReference,
    ),
    command(
        "tools.angle_sweep",
        "Angle Sweep...",
        Category::Tools,
        "vary angle range step table chart csv metrics compare try tier",
        None,
        ADVANCED_DESIGN,
        WebAction::ToolsAngleSweep,
    ),
    command(
        "tools.cutting_mode",
        "Cutting Mode...",
        Category::Tools,
        "cut cutting steps step by step walk through done progress mark",
        Some("Alt+C"),
        ADVANCED,
        WebAction::ToolsCuttingMode,
    ),
    command(
        "library.plan_rough",
        "Plan Rough...",
        Category::Tools,
        "rough planner plan stone layout yield",
        None,
        &[],
        WebAction::LibraryPlanRough,
    ),
    command(
        "library.planner_excluded",
        "Exclude from or Include in Planner",
        Category::Tools,
        "planner exclude include candidates library",
        None,
        LIBRARY_SELECTED,
        WebAction::LibraryPlannerExcluded,
    ),
    // --- Help -------------------------------------------------------------------------
    command(
        "help.walkthrough",
        "Guided Walkthrough",
        Category::Help,
        "guide tutorial worked example learn new design",
        None,
        &[],
        WebAction::HelpWalkthrough,
    ),
    command(
        "help.tutorials",
        "Tutorials...",
        Category::Help,
        "tutorial guide lesson learn how to browse",
        None,
        &[],
        WebAction::HelpTutorials,
    ),
    command(
        "help.manual",
        "User Guide",
        Category::Help,
        "documentation help read",
        None,
        &[],
        WebAction::HelpManual,
    ),
    command(
        "help.context",
        "Help for This Screen",
        Category::Help,
        "manual page this panel context f1 what is this",
        None,
        &[],
        WebAction::HelpContext,
    ),
    command(
        "help.glossary",
        "Glossary",
        Category::Help,
        "words terms definitions optics",
        None,
        &[],
        WebAction::HelpGlossary,
    ),
    command(
        "help.shortcuts",
        "Keyboard Shortcuts",
        Category::Help,
        "keys keybindings hotkeys",
        Some("?"),
        &[],
        WebAction::HelpShortcuts,
    ),
    command(
        "help.licenses",
        "Licenses",
        Category::Help,
        "font license",
        None,
        &[],
        WebAction::HelpLicenses,
    ),
];

#[cfg(test)]
mod tests {
    use super::WEB_COMMANDS;

    #[test]
    fn the_snap_command_is_named_for_what_it_snaps() {
        let snap = WEB_COMMANDS
            .iter()
            .find(|command| command.id == "view.snap")
            .expect("the palette has view.snap");
        assert_eq!(snap.title, "Toggle Snap for Angle and Depth");
        assert!(snap.keywords.contains("gear steps"), "{}", snap.keywords);
    }
}
