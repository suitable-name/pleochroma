//! The menu bar. A menu entry reports no enabled state, so each one a step names is clicked
//! during the step and read by its effect.

use std::collections::BTreeMap;

use pleochroma_web::{
    AppModel, CommandPaletteModel, CuttingModeModel, DesignSettingsModel, GalleryModel,
    GlossaryModel, GuideModel, InspectorModel, LibraryModel, MaterialReferenceModel,
    PreferencesModel, RawTextModel, RenderModel, RetargetModel, RoughPlanModel, ShortcutsModel,
    StillJobsModel, SweepModel, TierTableModel, TutorialsModel, UserGuideModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use super::{is_manual, named, offered};
use crate::designs::{center_points, open, rows};

/// The names the menus read: the entries and the menus' own titles.
pub(super) fn names() -> impl Iterator<Item = &'static str> {
    ENTRIES.iter().flat_map(|&(name, menu, _)| [name, menu])
}

/// `(name a lesson marks, menu, entry)`.
const ENTRIES: &[(&str, &str, &str)] = &[
    ("New Design...", "File", "New Design... (Alt+N)"),
    ("Open...", "File", "Open... (Ctrl+O)"),
    ("Open... (Ctrl+O)", "File", "Open... (Ctrl+O)"),
    ("Library...", "File", "Library... (Alt+L)"),
    ("Library... (Alt+L)", "File", "Library... (Alt+L)"),
    ("Save .asc", "File", "Save .asc (Ctrl+Shift+S)"),
    (
        "Save Design (.psdd)",
        "File",
        "Save Design (.psdd) (Ctrl+S)",
    ),
    (
        "Download Cutting Sheet (HTML)",
        "File",
        "Download Cutting Sheet (HTML)",
    ),
    (
        "Download Cutting Sheet (PDF)",
        "File",
        "Download Cutting Sheet (PDF)",
    ),
    ("Download Diagram PNG", "File", "Download Diagram PNG"),
    ("Export PNG...", "File", "Export PNG..."),
    ("Render Jobs...", "File", "Render Jobs..."),
    ("Export .gcs", "File", "Export .gcs"),
    ("Angle Sweep...", "Edit", "Angle Sweep..."),
    ("Edit as Text...", "Edit", "Edit as Text..."),
    ("Preferences...", "Edit", "Preferences... (Ctrl+,)"),
    ("Preferences... (Ctrl+,)", "Edit", "Preferences... (Ctrl+,)"),
    ("Command Palette...", "Edit", "Command Palette... (Ctrl+K)"),
    ("Design Settings...", "Design", "Design Settings..."),
    ("Optimize Angles...", "Design", "Optimize Angles..."),
    (
        "Retarget for Material...",
        "Design",
        "Retarget for Material...",
    ),
    ("Material Reference...", "Design", "Material Reference..."),
    ("Plan Rough...", "Library", "Plan Rough..."),
    ("Save to Library", "File", "Save to Library"),
    ("Undo", "Edit", "Undo (Ctrl+Z)"),
    ("Redo", "Edit", "Redo (Ctrl+Y)"),
    ("Cutting Mode...", "Design", "Cutting Mode... (Alt+C)"),
    ("Guided Walkthrough", "Help", "Guided Walkthrough"),
    ("Licenses", "Help", "Licenses"),
    ("Tutorials...", "Help", "Tutorials..."),
    ("User Guide", "Help", "User Guide"),
    ("Glossary", "Help", "Glossary"),
    ("Keyboard Shortcuts", "Help", "Keyboard Shortcuts (?)"),
];

/// Which windows are open, the inspector's tab and the walkthrough's step, how many
/// downloads, pickers, new tabs and messages there are, and the tiers.
type State = (Vec<bool>, [i32; 2], [usize; 4], Vec<(String, String)>);

/// Everything a menu entry can change.
fn state(page: &Page) -> State {
    let ui = page.ui();
    let open = vec![
        ui.global::<GalleryModel>().get_open(),
        ui.global::<DesignSettingsModel>().get_open(),
        ui.global::<PreferencesModel>().get_dialog_open(),
        ui.global::<TutorialsModel>().get_browser_open(),
        ui.global::<UserGuideModel>().get_open(),
        ui.global::<GlossaryModel>().get_open(),
        ui.global::<ShortcutsModel>().get_open(),
        ui.global::<CommandPaletteModel>().get_open(),
        ui.global::<LibraryModel>().get_open(),
        ui.global::<RoughPlanModel>().get_open(),
        ui.global::<CuttingModeModel>().get_open(),
        ui.global::<RetargetModel>().get_is_open(),
        ui.global::<SweepModel>().get_dialog_open(),
        ui.global::<RawTextModel>().get_is_open(),
        ui.global::<MaterialReferenceModel>().get_is_open(),
        ui.global::<RenderModel>().get_export_open(),
        ui.global::<GuideModel>().get_open(),
        ui.global::<StillJobsModel>().get_open(),
    ];
    (
        open,
        [
            ui.global::<InspectorModel>().get_tab(),
            ui.global::<GuideModel>().get_step_index(),
        ],
        [
            page.downloads().len(),
            page.picker_requests().len(),
            page.opened_tabs().len(),
            page.toasts().len(),
        ],
        rows(page),
    )
}

/// The page as it was before any entry was used.
fn reset(page: &Page) {
    let ui = page.ui();
    ui.global::<GalleryModel>().set_open(false);
    ui.global::<DesignSettingsModel>().set_open(false);
    ui.global::<PreferencesModel>().set_dialog_open(false);
    ui.global::<TutorialsModel>().set_browser_open(false);
    ui.global::<UserGuideModel>().set_open(false);
    ui.global::<GlossaryModel>().set_open(false);
    ui.global::<ShortcutsModel>().set_open(false);
    ui.global::<CommandPaletteModel>().set_open(false);
    ui.global::<LibraryModel>().set_open(false);
    ui.global::<RoughPlanModel>().set_open(false);
    ui.global::<CuttingModeModel>().set_open(false);
    ui.global::<RetargetModel>().set_is_open(false);
    ui.global::<SweepModel>().set_dialog_open(false);
    ui.global::<RawTextModel>().invoke_close();
    ui.global::<MaterialReferenceModel>().set_is_open(false);
    ui.global::<RenderModel>().set_export_open(false);
    ui.global::<StillJobsModel>().set_open(false);
    ui.global::<InspectorModel>().set_tab(0);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    page.settle();
}

/// Whether clicking `entry` of `menu` did anything.
fn works(page: &Page, menu: &str, entry: &str) -> bool {
    if menu == "Edit" && (entry.starts_with("Undo") || entry.starts_with("Redo")) {
        arm_history(page);
    }
    let before = state(page);
    page.open_menu(menu);
    // A Simple step leaves the Advanced entries out of the menu.
    let shown = page.has(entry);
    if shown {
        page.click(entry);
        page.workers().finish_solves();
        page.settle();
    }
    let changed = shown && state(page) != before;
    page.press("Escape");
    reset(page);
    changed
}

/// Two tiers added and the last taken back, so that Undo and Redo both have work.
fn arm_history(page: &Page) {
    let tiers = page.ui().global::<TierTableModel>();
    tiers.invoke_duplicate_tier(0);
    tiers.invoke_duplicate_tier(0);
    page.settle();
    page.ui().global::<AppModel>().invoke_undo();
    page.settle();
}

#[test]
fn the_menu_entries_a_step_names_work_during_that_step() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        reset(page);
        let guides = offered();
        let mut locked = Vec::new();
        let mut used = 0_usize;
        // What each entry does with the guide closed, read once.
        let mut without = BTreeMap::new();
        let mut idle = Vec::new();
        for guide in &guides {
            for (index, step) in guide.steps.iter().enumerate() {
                let names = named(step);
                for &(name, menu, entry) in ENTRIES.iter().filter(|row| names.contains(row.0)) {
                    used += 1;
                    page.enter_lesson_index(guide, index);
                    let during = works(page, menu, entry);
                    page.ui().global::<GuideModel>().set_open(false);
                    page.settle();
                    if during {
                        continue;
                    }
                    let works_closed = *without
                        .entry(entry)
                        .or_insert_with(|| works(page, menu, entry));
                    let message = format!("{} / {:?}: [[{name}]]", guide.id, step.title);
                    if !works_closed {
                        idle.push(message);
                    } else if !is_manual(&guide.id, &step.title, name) {
                        locked.push(message);
                    }
                }
            }
        }
        assert!(used > 0, "no offered step names a menu entry");
        assert!(
            idle.is_empty(),
            "these menu entries do nothing even with the guide closed (fix the fixture):\n{}",
            idle.join("\n")
        );
        assert!(
            locked.is_empty(),
            "these steps name a menu entry they leave locked:\n{}",
            locked.join("\n")
        );
    });
}
