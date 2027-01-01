//! One control of every lockable group is operated during a step that leaves the group open,
//! and again during a step that locks it, where it must do nothing.

use pleochroma_editor::guide::{Group, Guide};
use pleochroma_web::{
    DesignSettingsModel, GalleryModel, InspectorModel, PreferencesModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use super::offered;
use crate::designs::{center_points, open, rows};

/// What one operation needs and what it changes.
struct Operation {
    group: Group,
    /// Brings the page into the state the operation starts from.
    before: fn(&Page),
    act: fn(&Page),
    /// What the operation changes, as a number that differs once it took effect.
    state: fn(&Page) -> usize,
}

fn menu(page: &Page, title: &str, entry: &str) {
    page.click(title);
    page.click(entry);
    page.settle();
    // A dimmed entry leaves its menu open, which Escape closes. An entry that ran has closed it,
    // and Escape would close the dialog it opened.
    if page.has(entry) {
        page.press("Escape");
    }
}

const OPERATIONS: &[Operation] = &[
    Operation {
        group: Group::NewDesign,
        before: |page| page.ui().global::<GalleryModel>().set_open(false),
        act: |page| menu(page, "File", "New Design... (Alt+N)"),
        state: |page| usize::from(page.ui().global::<GalleryModel>().get_open()),
    },
    Operation {
        group: Group::DesignSettings,
        before: |page| page.ui().global::<DesignSettingsModel>().set_open(false),
        act: |page| menu(page, "Design", "Design Settings..."),
        state: |page| usize::from(page.ui().global::<DesignSettingsModel>().get_open()),
    },
    Operation {
        group: Group::Advanced,
        before: |page| {
            page.ui()
                .global::<PreferencesModel>()
                .set_dialog_open(false);
        },
        act: |page| menu(page, "Edit", "Preferences... (Ctrl+,)"),
        state: |page| usize::from(page.ui().global::<PreferencesModel>().get_dialog_open()),
    },
    Operation {
        group: Group::FileOps,
        before: |_| {},
        act: |page| page.press("Ctrl+O"),
        state: |page| page.picker_requests().len(),
    },
    Operation {
        group: Group::PreformTab,
        before: |page| page.ui().global::<InspectorModel>().set_tab(0),
        act: |page| page.click("Preform"),
        state: |page| usize::from(page.ui().global::<InspectorModel>().get_tab() == 1),
    },
    Operation {
        group: Group::TierForm,
        before: |page| page.ui().global::<InspectorModel>().set_tab(3),
        act: |page| page.click("+ Add Tier"),
        state: |page| usize::from(page.ui().global::<InspectorModel>().get_tab() == 0),
    },
    Operation {
        group: Group::TierTable,
        before: |page| page.ui().global::<TierTableModel>().invoke_select_tier(0),
        act: |page| page.click("Delete"),
        state: |page| rows(page).len(),
    },
    Operation {
        group: Group::History,
        before: |page| {
            page.ui()
                .global::<TierTableModel>()
                .invoke_duplicate_tier(0);
        },
        act: |page| page.click("Undo"),
        state: |page| rows(page).len(),
    },
    Operation {
        group: Group::Solve,
        before: |page| {
            let tiers = page.ui().global::<TierTableModel>();
            tiers.invoke_set_auto_solve_budget_ms(0);
            tiers.invoke_duplicate_tier(0);
        },
        act: |page| {
            page.click("Solve");
            page.workers().finish_solves();
        },
        state: |page| {
            usize::from(page.ui().global::<TierTableModel>().get_status_kind() != "stale")
        },
    },
];

/// The first offered step that does (or does not) leave `group` open.
fn step_with(guides: &[Guide], group: Group, allowed: bool) -> Option<(&Guide, usize)> {
    guides.iter().find_map(|guide| {
        guide
            .steps
            .iter()
            .position(|step| step.allow.contains(&group) == allowed)
            .map(|index| (guide, index))
    })
}

/// Whether `operation` takes effect during step `index` of `guide`. Each run has its own page:
/// a lesson left open, or a design with unsaved changes, would keep the next run's design
/// from opening.
fn run(operation: &Operation, guide: &Guide, index: usize) -> bool {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        (operation.before)(page);
        page.enter_lesson_index(guide, index);
        page.ui()
            .global::<PreferencesModel>()
            .set_simple_mode(false);
        page.settle();
        // Entering a step may solve on its own: that must not count as the control's work.
        page.wait_ms(500);
        page.workers().finish_solves();
        page.wait_ms(500);
        if matches!(operation.group, Group::Solve) {
            // The button itself says the lock, whatever the status does.
            let allowed = guide.steps[index].allow.contains(&Group::Solve);
            assert_eq!(page.control_enabled("Solve"), Some(allowed), "{}", guide.id);
        }
        let before = (operation.state)(page);
        (operation.act)(page);
        // Undo's replan and the table's rows follow timers, so settling alone reads too early.
        page.wait_ms(500);
        (operation.state)(page) != before
    })
}

#[test]
fn each_lockable_group_is_operated_in_an_open_step_and_refused_in_a_locked_one() {
    let guides = offered();
    for operation in OPERATIONS {
        let group = operation.group;
        let (guide, index) = step_with(&guides, group, true)
            .unwrap_or_else(|| panic!("no offered step leaves {group:?} open"));
        assert!(
            run(operation, guide, index),
            "{group:?}: nothing happened in {} / {:?}",
            guide.id,
            guide.steps[index].title
        );
        let (guide, index) = step_with(&guides, group, false)
            .unwrap_or_else(|| panic!("no offered step locks {group:?}"));
        assert!(
            !run(operation, guide, index),
            "{group:?}: the control worked in {} / {:?}, which locks it",
            guide.id,
            guide.steps[index].title
        );
    }
}
