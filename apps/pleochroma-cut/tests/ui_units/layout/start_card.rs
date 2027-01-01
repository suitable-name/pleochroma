//! The start cards: the rows of "Open Recent", each opening the file under the pointer, and
//! "Import a Folder" with its reasons.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, EmptyStateUnit, GuideModel, GuideStepData, LibraryModel,
    RecentDesign, RecentDesignsModel, click, exists, find, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

const EMPTY: &str = "No recent files yet.";
const HINT: &str = "Open this design file in the editor.\n";

fn row(path: &str, name: &str, folder: &str) -> RecentDesign {
    RecentDesign {
        path: path.into(),
        name: name.into(),
        folder: folder.into(),
    }
}

/// The unit with `rows` on the card, and the paths its rows ask to open.
fn card(rows: Vec<RecentDesign>) -> (EmptyStateUnit, Calls<SharedString>) {
    let ui = EmptyStateUnit::new().expect("the unit is built");
    let calls = Calls::<SharedString>::default();
    ui.on_opened(calls.sink());
    ui.global::<RecentDesignsModel>()
        .set_shown(ModelRc::new(VecModel::from(rows)));
    pump(0);
    (ui, calls)
}

#[test]
fn the_import_card_of_the_start_page_is_greyed_with_the_reason() {
    on_ui_thread(|| {
        const RUNNING: &str = "Disabled while the import is running.";
        let ui = EmptyStateUnit::new().expect("the unit is built");
        let library = ui.global::<LibraryModel>();
        let calls = Calls::<bool>::default();
        library.on_pick_asc_folder(calls.sink());
        let guide = ui.global::<GuideModel>();
        guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData::default()])));
        for blocked in ["", RUNNING] {
            for open in [false, true] {
                library.set_import_blocked(blocked.into());
                guide.set_open(open);
                pump(0);
                let card = find(&ui, AccessibleRole::Button, "Import a Folder");
                let free = blocked.is_empty() && !open;
                assert_eq!(card.accessible_enabled(), Some(free), "{blocked:?} {open}");
                if open {
                    assert_eq!(card.accessible_description(), Some(guide.get_locked_hint()));
                } else if !free {
                    assert_eq!(card.accessible_description(), Some(RUNNING.into()));
                }
                click(&card);
                pump(600);
                let expected: &[bool] = if free { &[false] } else { &[] };
                assert_eq!(calls.take(), expected, "{blocked:?} {open}");
            }
        }
    });
}

#[test]
fn four_recent_files_do_not_overlap() {
    on_ui_thread(|| {
        let long = "x".repeat(200);
        let names = ["a.psdd", "b.psdd", long.as_str(), "d.psdd"];
        let rows = names
            .iter()
            .map(|name| row(&format!("designs/{name}"), name, "designs"))
            .collect();
        let (ui, calls) = card(rows);

        let group = find(&ui, AccessibleRole::Groupbox, "Open Recent");
        let title = find(&ui, AccessibleRole::Text, "Open Recent");
        assert!((group.size().height - 100.0).abs() < 0.1);
        let top = group.absolute_position().y;
        let bottom = top + group.size().height;
        let mut above = title.absolute_position().y + title.size().height;
        for name in names {
            let button = find(&ui, AccessibleRole::Button, &format!("{name}, designs"));
            let size = button.size();
            let y = button.absolute_position().y;
            assert!((size.height - 16.0).abs() < 0.1, "{size:?}");
            assert!(size.width >= 300.0, "{size:?}");
            assert!(y >= above - 0.1, "{name} starts at {y}, above ends at {above}");
            assert!(y >= top && y + size.height <= bottom, "{name} is inside the card");
            above = y + size.height;
        }

        let third = find(&ui, AccessibleRole::Button, &format!("{long}, designs"));
        let shown: Vec<ElementHandle> =
            ElementHandle::find_by_element_id(&ui, "EmptyState::name-text").collect();
        assert_eq!(shown.len(), 4);
        assert!(shown[2].size().width <= f32::mul_add(third.size().width, 0.7, 0.1));

        for name in names {
            click(&find(
                &ui,
                AccessibleRole::Button,
                &format!("{name}, designs"),
            ));
            pump(600);
        }
        let wanted: Vec<SharedString> = names
            .iter()
            .map(|name| format!("designs/{name}").into())
            .collect();
        assert_eq!(calls.take(), wanted);
    });
}

#[test]
fn the_start_card_says_when_it_is_empty_or_locked() {
    on_ui_thread(|| {
        let (ui, calls) = card(Vec::new());
        assert!(exists(&ui, EMPTY));

        ui.global::<RecentDesignsModel>()
            .set_shown(ModelRc::new(VecModel::from(vec![
                row("designs/a.psdd", "a.psdd", "designs"),
                row("x.psdd", "x.psdd", ""),
            ])));
        let guide = ui.global::<GuideModel>();
        // A default step allows nothing, file actions among it.
        guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData::default()])));
        guide.set_open(true);
        pump(0);
        assert!(!exists(&ui, EMPTY));
        for label in ["a.psdd, designs", "x.psdd"] {
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(false), "{label}");
            assert_eq!(
                button.accessible_description(),
                Some(guide.get_locked_hint()),
                "{label}"
            );
            click(&button);
            pump(600);
        }
        assert_eq!(calls.take(), [] as [slint::SharedString; 0]);

        guide.set_open(false);
        pump(0);
        let first = find(&ui, AccessibleRole::Button, "a.psdd, designs");
        assert_eq!(first.accessible_enabled(), Some(true));
        assert_eq!(
            first.accessible_description(),
            Some(format!("{HINT}designs/a.psdd").into())
        );
        let second = find(&ui, AccessibleRole::Button, "x.psdd");
        click(&second);
        assert_eq!(calls.take(), vec![SharedString::from("x.psdd")]);
    });
}
