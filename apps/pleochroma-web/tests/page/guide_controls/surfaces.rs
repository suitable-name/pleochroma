//! The surfaces of the page, and each step's names read on the surfaces that draw their place.
//!
//! Surfaces that show their controls only once they hold something live in the modules below;
//! each fills its own page and fails when the page does not show what it was filled for. The
//! files a surface draws are in `files`; `places::file_of` says which file a step's name means.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_editor::guide::{Goal, Guide, GuideStep, viewing_events::INTERFACE_MODE_CHANGED};
use pleochroma_web::{
    AppModel, AxisCardModel, ColorPatternModel, DesignSettingsModel, GalleryModel, GlossaryModel,
    GuideModel, LibraryModel, MaterialEditorModel, MaterialReferenceModel, OptimizeModel,
    PreferencesModel, RawTextModel, RenderModel, RetargetModel, RoughPlanModel, ShortcutsModel,
    StoneModel, SweepModel, TiltModel, TutorialsModel, UserGuideModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

mod data;
mod files;
mod inspector;
mod labels;
mod material;
mod planner;
mod queue;
mod screens;
mod stone;

use super::{is_manual, menu, named, offered, places};
use crate::designs::{center_points, open};

/// The file of the menu bar, whose entries `menu` reads.
const MENU_FILE: &str = "apps/pleochroma-web/ui/app.slint";

/// One place of the page, and how the app gets there.
pub(super) struct Surface {
    name: &'static str,
    open: fn(&Page),
    close: fn(&Page),
    /// `open` clicks controls, which a step may lock: it runs before the step is entered.
    unfolds: bool,
}

/// Surfaces that share one page: how that page is filled, and whether they cover the window.
pub(super) struct Group {
    setup: fn(&Page),
    covers: bool,
    surfaces: &'static [Surface],
}

const fn group(setup: fn(&Page), covers: bool, surfaces: &'static [Surface]) -> Group {
    Group {
        setup,
        covers,
        surfaces,
    }
}

/// A surface whose `open` only navigates, so it also works while a step is entered.
const fn surface(name: &'static str, open: fn(&Page), close: fn(&Page)) -> Surface {
    Surface {
        name,
        open,
        close,
        unfolds: false,
    }
}

/// A surface whose `open` clicks controls.
const fn unfolded(name: &'static str, open: fn(&Page), close: fn(&Page)) -> Surface {
    Surface {
        name,
        open,
        close,
        unfolds: true,
    }
}

fn show_tab(page: &Page, tab: i32) {
    page.show_inspector_tab(tab);
}

fn show_view(page: &Page, tab: i32) {
    let app = page.ui().global::<AppModel>();
    app.set_view_tab(tab);
    app.invoke_view_tab_changed(tab);
}

fn leave_optimize_view(page: &Page) {
    page.ui().global::<OptimizeModel>().invoke_view_picked(0);
}

const fn nothing(_: &Page) {}

/// The inspector's six tabs.
const TABS: &[Surface] = &[
    surface("Tier tab", |page| show_tab(page, 0), nothing),
    surface("Preform tab", |page| show_tab(page, 1), nothing),
    surface("Optimize tab", |page| show_tab(page, 2), nothing),
    surface("Cutting Instructions tab", |page| show_tab(page, 3), nothing),
    surface("History tab", |page| show_tab(page, 4), nothing),
    surface("Stone tab", |page| show_tab(page, 5), nothing),
    surface(
        "Tune view",
        |page| {
            show_tab(page, 2);
            page.ui().global::<OptimizeModel>().invoke_view_picked(1);
        },
        leave_optimize_view,
    ),
    surface(
        "Paths view",
        |page| {
            show_tab(page, 2);
            page.ui().global::<OptimizeModel>().invoke_view_picked(2);
        },
        leave_optimize_view,
    ),
];

/// The three view tabs with their toolbars, the header and the dock around them.
const VIEWS: &[Surface] = &[
    surface("Render view", |page| show_view(page, 0), nothing),
    surface("Solid view", |page| show_view(page, 1), nothing),
    surface("Diagram view", |page| show_view(page, 2), nothing),
    surface(
        "Render Settings panel",
        |page| {
            show_view(page, 0);
            page.ui().global::<RenderModel>().set_panel_open(true);
        },
        |page| page.ui().global::<RenderModel>().set_panel_open(false),
    ),
];

const DIALOGS: &[Surface] = &[
    surface(
        "New Design dialog",
        |page| page.ui().global::<GalleryModel>().set_open(true),
        |page| page.ui().global::<GalleryModel>().set_open(false),
    ),
    surface(
        "Design Settings",
        |page| page.ui().global::<DesignSettingsModel>().set_open(true),
        |page| page.ui().global::<DesignSettingsModel>().set_open(false),
    ),
    surface(
        "Preferences",
        |page| page.ui().global::<PreferencesModel>().set_dialog_open(true),
        |page| {
            page.ui()
                .global::<PreferencesModel>()
                .set_dialog_open(false);
        },
    ),
    surface(
        "Keyboard Shortcuts",
        |page| page.ui().global::<ShortcutsModel>().set_open(true),
        |page| page.ui().global::<ShortcutsModel>().set_open(false),
    ),
    surface(
        "User Guide",
        |page| page.ui().global::<UserGuideModel>().set_open(true),
        |page| page.ui().global::<UserGuideModel>().set_open(false),
    ),
    surface(
        "Glossary",
        |page| {
            let glossary = page.ui().global::<GlossaryModel>();
            glossary.set_open(true);
            glossary.invoke_opened();
        },
        |page| page.ui().global::<GlossaryModel>().set_open(false),
    ),
    surface(
        "Tutorials",
        |page| page.ui().global::<TutorialsModel>().invoke_open_browser(),
        |page| page.ui().global::<TutorialsModel>().set_browser_open(false),
    ),
    surface(
        "Command Palette",
        |page| page.press("Ctrl+K"),
        |page| page.press("Escape"),
    ),
    surface(
        "Retarget dialog",
        |page| page.ui().global::<RetargetModel>().invoke_open(),
        |page| page.ui().global::<RetargetModel>().set_is_open(false),
    ),
    surface(
        "Angle Sweep",
        |page| page.ui().global::<SweepModel>().invoke_open_dialog(),
        |page| page.ui().global::<SweepModel>().set_dialog_open(false),
    ),
    surface(
        "Tilt Chart",
        |page| page.ui().global::<TiltModel>().set_open(true),
        |page| page.ui().global::<TiltModel>().set_open(false),
    ),
    surface(
        "Edit as Text",
        |page| page.ui().global::<RawTextModel>().invoke_open(),
        // The model's own close: hiding the dialog alone would leave the page holding it
        // open, and it would not open again.
        |page| page.ui().global::<RawTextModel>().invoke_close(),
    ),
    surface(
        "Material Reference",
        |page| page.ui().global::<MaterialReferenceModel>().invoke_open(),
        |page| {
            page.ui()
                .global::<MaterialReferenceModel>()
                .set_is_open(false);
        },
    ),
    surface(
        "Picture export",
        |page| page.ui().global::<RenderModel>().set_export_open(true),
        |page| page.ui().global::<RenderModel>().set_export_open(false),
    ),
    surface(
        "Material Editor",
        |page| {
            page.ui()
                .global::<MaterialEditorModel>()
                .invoke_open_for_selection();
        },
        |page| page.ui().global::<MaterialEditorModel>().set_open(false),
    ),
    surface(
        "Color Pattern window",
        |page| page.ui().global::<ColorPatternModel>().set_open(true),
        |page| page.ui().global::<ColorPatternModel>().set_open(false),
    ),
];

/// The screens that cover the window.
const SCREENS: &[Surface] = &[
    surface(
        "Library",
        |page| page.ui().global::<LibraryModel>().invoke_open_library(),
        |page| page.ui().global::<LibraryModel>().set_open(false),
    ),
    surface(
        "Rough Planner",
        |page| page.ui().global::<RoughPlanModel>().invoke_open_planner(),
        |page| page.ui().global::<RoughPlanModel>().set_open(false),
    ),
    surface(
        "Cutting Mode",
        |page| page.press("Alt+C"),
        |page| page.press("Escape"),
    ),
];

/// The surfaces of a page that only has a design open.
const PAGE_GROUPS: &[Group] = &[
    group(prepare, false, TABS),
    group(prepare, false, VIEWS),
    group(prepare, true, DIALOGS),
    group(prepare, true, SCREENS),
];

/// Every group: the surfaces of a page with a design, then the filled ones.
fn groups() -> impl Iterator<Item = &'static Group> {
    std::iter::once(&PAGE_GROUPS)
        .chain(data::GROUPS)
        .flat_map(|groups| groups.iter())
}

/// The label of the control a step outlines, for the outlines that carry one. The other
/// outlined controls are guarded by the source scan of `guide_targets.rs` in web-core.
fn outline_label(target: &str) -> Option<&'static str> {
    match target {
        "inspector_tier" => Some("Tier"),
        "preform_tab" => Some("Preform"),
        "stone_tab" => Some("Stone"),
        "optimize_tab" => Some("Optimize"),
        "history_tab" => Some("History"),
        "solve_button" => Some("Solve"),
        "paths_mode" => Some("Paths"),
        "paths_explore_button" => Some("Explore Paths"),
        "deep_solve_button" => Some("Deep Solve"),
        "keep_trial_button" => Some("Keep as Trial"),
        "tune_accept_button" => Some("Accept"),
        "slice_pill" => Some("Slice"),
        "snap_pill" => Some("Snap"),
        "live_render_tab" => Some("Render"),
        "load_button" => Some("Open Design"),
        "library_import" => Some("Import Designs..."),
        "sweep_two_tiers" => Some("Two Tiers"),
        "pattern_add_button" => Some("Add Pattern..."),
        _ => None,
    }
}

/// The names a step's lines mark, and the control it outlines.
fn used(step: &GuideStep) -> BTreeSet<&str> {
    let mut names = named(step);
    names.extend(outline_label(&step.highlight_target));
    names
}

/// Whether the learner has the Simple interface at step `index`: a first start is Simple, and
/// every earlier step that waits for a switch of the interface has turned it over once.
fn simple_at(guide: &Guide, index: usize) -> bool {
    guide.steps[..index]
        .iter()
        .filter(|step| matches!(&step.goal, Goal::Event(name) if name == INTERFACE_MODE_CHANGED))
        .count()
        % 2
        == 0
}

/// A design open, the Advanced interface and every card unfolded, so that the controls are on
/// the page.
fn prepare(page: &Page) {
    open(page, &center_points(41.0));
    page.ui()
        .global::<PreferencesModel>()
        .set_simple_mode(false);
    let stone = page.ui().global::<StoneModel>();
    stone.set_menu_open(true);
    stone.set_ri_open(true);
    stone.set_edges_folded(false);
    stone.set_clarity_folded(false);
    page.ui().global::<AxisCardModel>().set_axis_folded(false);
    page.settle();
}

/// What the window holds of `names` before a surface that covers it opens; nothing for a
/// surface that is a part of the window.
fn behind(page: &Page, surface: &Surface, covers: bool, names: &[&str]) -> Vec<(usize, usize)> {
    if covers {
        labels::counts(page, surface.name, names)
    } else {
        vec![(0, 0); names.len()]
    }
}

/// For each name whether a control that the open `surface` adds accepts input: `None` when it
/// adds none.
fn read_open(
    page: &Page,
    surface: &Surface,
    behind: &[(usize, usize)],
    names: &[&str],
) -> Vec<Option<bool>> {
    labels::counts(page, surface.name, names)
        .into_iter()
        .zip(behind)
        .map(|((all, enabled), &(all_behind, enabled_behind))| {
            (all > all_behind).then_some(enabled > enabled_behind)
        })
        .collect()
}

/// [`read_open`] with no lesson entered.
fn enabled_on(page: &Page, surface: &Surface, covers: bool, names: &[&str]) -> Vec<Option<bool>> {
    let behind = behind(page, surface, covers, names);
    (surface.open)(page);
    page.settle();
    let enabled = read_open(page, surface, &behind, names);
    (surface.close)(page);
    page.settle();
    enabled
}

/// Enters step `index` of `guide`, then gives the page the interface the learner has there. In
/// this order: Simple with no lesson open puts the History tab back on its steps, which a step
/// that allows the Advanced tools never does to a learner.
fn enter(page: &Page, guide: &Guide, index: usize) {
    page.enter_lesson_index(guide, index);
    page.ui()
        .global::<PreferencesModel>()
        .set_simple_mode(simple_at(guide, index));
    page.settle();
}

/// Undoes [`enter`], the interface first for the same reason.
fn leave(page: &Page) {
    page.ui()
        .global::<PreferencesModel>()
        .set_simple_mode(false);
    page.settle();
    page.ui().global::<GuideModel>().set_open(false);
    page.settle();
}

/// [`read_open`] while step `index` of `guide` is entered, in the interface the learner has
/// there.
fn enabled_in_step(
    page: &Page,
    guide: &Guide,
    index: usize,
    surface: &Surface,
    covers: bool,
    names: &[&str],
) -> Vec<Option<bool>> {
    let behind = if covers {
        enter(page, guide, index);
        let counts = behind(page, surface, covers, names);
        leave(page);
        counts
    } else {
        behind(page, surface, covers, names)
    };
    if surface.unfolds {
        (surface.open)(page);
        page.settle();
    }
    enter(page, guide, index);
    if !surface.unfolds {
        (surface.open)(page);
        page.settle();
    }
    let enabled = read_open(page, surface, &behind, names);
    leave(page);
    (surface.close)(page);
    page.settle();
    enabled
}

/// The names each surface shows usable with no lesson entered.
fn shown<'a>(page: &Page, group: &Group, wanted: &[&'a str]) -> Vec<Vec<&'a str>> {
    group
        .surfaces
        .iter()
        .map(|surface| {
            wanted
                .iter()
                .zip(enabled_on(page, surface, group.covers, wanted))
                .filter(|&(_, enabled)| enabled == Some(true))
                .map(|(name, _)| *name)
                .collect()
        })
        .collect()
}

/// A step's name: the step as `(guide, step)` indices, and the name.
type Asked<'a> = (usize, usize, &'a str);

/// What the surfaces of a place said about one name during its step.
#[derive(Default)]
struct Verdict {
    accepted: bool,
    locked: Vec<&'static str>,
    hidden: Vec<&'static str>,
}

/// Reads each step's names on the surfaces of `group` that draw their place.
fn read_steps<'a>(
    page: &Page,
    group: &Group,
    guides: &[Guide],
    wanted: &[&'a str],
    verdicts: &mut BTreeMap<Asked<'a>, Verdict>,
) {
    let shown = shown(page, group, wanted);
    assert!(
        shown.iter().any(|names| !names.is_empty()),
        "the surfaces from {:?} on show none of the names",
        group.surfaces.first().map(|surface| surface.name)
    );
    let menus: BTreeSet<&str> = menu::names().collect();
    for (at, guide) in guides.iter().enumerate() {
        for (index, step) in guide.steps.iter().enumerate() {
            let names = used(step);
            for (surface, shown) in group.surfaces.iter().zip(&shown) {
                let here: Vec<&str> = shown
                    .iter()
                    .copied()
                    .filter(|&name| {
                        names.contains(name)
                            && places::file_of(name, &guide.id, &step.title).is_some_and(|file| {
                                !(file == MENU_FILE && menus.contains(name))
                                    && files::drawn_by(surface.name).any(|drawn| drawn == file)
                            })
                    })
                    .collect();
                if here.is_empty() {
                    continue;
                }
                let during = enabled_in_step(page, guide, index, surface, group.covers, &here);
                for (name, during) in here.into_iter().zip(during) {
                    let verdict = verdicts.entry((at, index, name)).or_default();
                    match during {
                        Some(true) => verdict.accepted = true,
                        Some(false) => verdict.locked.push(surface.name),
                        None => verdict.hidden.push(surface.name),
                    }
                }
            }
        }
    }
}

/// Commands a step names while the learner already has what they switch to, so the palette
/// lists them as not available for that reason and not for the guide's:
/// `(lesson, step title, name)`. The learner is in Simple at the step (see [`simple_at`]).
const ALREADY_SO: &[(&str, &str, &str)] = &[(
    "prefs-interface-mode",
    "What Simple hides",
    "Use the Simple Interface",
)];

/// Fails when a name of a step is shown locked on a surface of its place in `groups`, or is
/// accepted on none of those that show it with no lesson.
fn check(groups: &[Group]) {
    let guides = offered();
    let wanted: BTreeSet<&str> = guides
        .iter()
        .flat_map(|guide| guide.steps.iter())
        .flat_map(used)
        .collect();
    let wanted: Vec<&str> = wanted.into_iter().collect();
    let mut verdicts = BTreeMap::new();
    for group in groups {
        Browser::new().page(|page| {
            (group.setup)(page);
            read_steps(page, group, &guides, &wanted, &mut verdicts);
        });
    }
    let locked: Vec<String> = verdicts
        .iter()
        .filter(|(_, verdict)| !verdict.accepted || !verdict.locked.is_empty())
        .filter_map(|(&(at, index, name), verdict)| {
            let guide = &guides[at];
            let step = &guide.steps[index];
            let already = ALREADY_SO.contains(&(guide.id.as_str(), step.title.as_str(), name))
                && simple_at(guide, index)
                && verdict.locked.is_empty();
            (!already && !is_manual(&guide.id, &step.title, name)).then(|| {
                format!(
                    "{} / {:?}: [[{name}]] locked on {:?}, hidden on {:?}",
                    guide.id, step.title, verdict.locked, verdict.hidden
                )
            })
        })
        .collect();
    assert!(
        locked.is_empty(),
        "these steps name a control they lock or hide:\n{}",
        locked.join("\n")
    );
}

/// Every `(file, name)` of `wanted` that a surface drawing the file shows usable with no lesson
/// entered: what the tests below read during the steps.
pub(super) fn read_anywhere<'a>(wanted: &[&'a str]) -> BTreeSet<(&'static str, &'a str)> {
    let mut read = BTreeSet::new();
    for group in groups() {
        Browser::new().page(|page| {
            (group.setup)(page);
            for surface in group.surfaces {
                let enabled = enabled_on(page, surface, group.covers, wanted);
                for (name, enabled) in wanted.iter().zip(enabled) {
                    if enabled == Some(true) {
                        read.extend(files::drawn_by(surface.name).map(|file| (file, *name)));
                    }
                }
            }
        });
    }
    read
}

/// Fails when a step names a button of the guide panel that the panel does not offer usable
/// while the step is entered.
#[test]
fn the_guide_panel_controls_accept_input_during_their_steps() {
    let guides = offered();
    let mut unusable = Vec::new();
    let mut read = 0;
    Browser::new().page(|page| {
        prepare(page);
        for guide in &guides {
            for (index, step) in guide.steps.iter().enumerate() {
                let names: Vec<&str> = named(step)
                    .into_iter()
                    .filter(|&name| {
                        places::file_of(name, &guide.id, &step.title)
                            .is_some_and(|file| file.ends_with("components/guide_panel.slint"))
                    })
                    .collect();
                if names.is_empty() {
                    continue;
                }
                enter(page, guide, index);
                // A lesson is entered folded to its pill; the buttons are on the open panel.
                page.ui().global::<GuideModel>().set_collapsed(false);
                page.settle();
                for (name, enabled) in names.iter().zip(page.controls_enabled(&names)) {
                    read += 1;
                    if enabled != Some(true) {
                        unusable.push(format!("{} / {:?}: [[{name}]]", guide.id, step.title));
                    }
                }
                leave(page);
            }
        }
    });
    assert!(
        read > 0 && unusable.is_empty(),
        "of {read} guide panel names these are not usable:\n{}",
        unusable.join("\n")
    );
}

#[test]
fn the_controls_of_the_plain_page_accept_input_during_their_steps() {
    check(PAGE_GROUPS);
}

#[test]
fn the_planner_controls_accept_input_during_their_steps() {
    check(planner::GROUPS);
}

#[test]
fn the_material_controls_accept_input_during_their_steps() {
    check(material::GROUPS);
}

#[test]
fn the_inspector_controls_accept_input_during_their_steps() {
    check(inspector::GROUPS);
}

#[test]
fn the_stone_controls_accept_input_during_their_steps() {
    check(stone::GROUPS);
}

#[test]
fn the_screen_controls_accept_input_during_their_steps() {
    check(screens::GROUPS);
}

#[test]
fn the_render_queue_controls_accept_input_during_their_steps() {
    check(queue::GROUPS);
}
