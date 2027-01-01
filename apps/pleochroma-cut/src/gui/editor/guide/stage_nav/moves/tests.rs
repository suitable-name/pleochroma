//! Tests of the moves: what each stage asks of a window, the hint's sentence and the lessons
//! that rely on them.

use super::*;
use pleochroma_editor::guide::{GuideCatalog, Group, stage_for, welcome_tour_guide};

/// A window in which every part a stage can name is on screen.
fn all_open() -> Shown {
    Shown {
        design_place: true,
        picture: Picture::Editors,
        library_open: false,
        inspector: Some(InspectorTab::Tier),
        tier_table_open: true,
        panel: Some(PanelTab::Tiers),
        pane: None,
    }
}

/// The stage of step `index` of the welcome tour.
fn step(index: usize) -> Stage {
    stage_for(&welcome_tour_guide(), index)
}

#[test]
fn a_step_in_the_tiers_tab_asks_for_nothing_when_no_design_is_open() {
    let tour = welcome_tour_guide();
    let titles: Vec<&str> = (2..5)
        .map(|index| tour.steps[index].title.as_str())
        .collect();
    assert_eq!(titles, ["The command bar", "The tier table", "The inspector"]);

    for index in 2..5 {
        assert_eq!(moves(&step(index), false, None, &all_open()), [], "step {index}");
    }
    let folded_table = Shown {
        tier_table_open: false,
        ..all_open()
    };
    assert_eq!(
        moves(&step(3), false, None, &folded_table),
        [Move::UnfoldTierTable]
    );
    for inspector in [Some(InspectorTab::History), None] {
        let shown = Shown {
            inspector,
            ..all_open()
        };
        assert_eq!(
            moves(&step(4), false, None, &shown),
            [Move::OpenInspector(InspectorTab::Tier)],
            "{inspector:?}"
        );
    }
    let library = Shown {
        library_open: true,
        ..all_open()
    };
    assert_eq!(moves(&step(2), false, None, &library), [Move::FoldLibrary]);
    let stone = Shown {
        panel: Some(PanelTab::Stone),
        ..all_open()
    };
    assert_eq!(
        moves(&step(2), false, None, &stone),
        [Move::OpenPanel(PanelTab::Tiers)]
    );
    let elsewhere = Shown {
        design_place: false,
        ..all_open()
    };
    assert_eq!(moves(&step(2), false, None, &elsewhere), [Move::ShowDesignPlace]);
}

#[test]
fn the_picture_is_asked_back_only_from_another_stone_and_for_an_open_design() {
    assert_eq!(Picture::of(false, false), Picture::Editors);
    assert_eq!(Picture::of(false, true), Picture::Editors);
    assert_eq!(Picture::of(true, true), Picture::Lent);
    assert_eq!(Picture::of(true, false), Picture::Foreign);

    let on_history = |picture| Shown {
        inspector: Some(InspectorTab::History),
        picture,
        ..all_open()
    };
    let tier = Move::OpenInspector(InspectorTab::Tier);
    assert_eq!(
        moves(&step(4), false, None, &on_history(Picture::Editors)),
        [tier]
    );
    assert_eq!(
        moves(&step(4), false, None, &on_history(Picture::Lent)),
        [Move::GiveBackPicture, tier]
    );
    assert_eq!(moves(&step(4), false, None, &on_history(Picture::Foreign)), []);

    let foreign = Shown {
        picture: Picture::Foreign,
        inspector: None,
        tier_table_open: false,
        ..all_open()
    };
    assert_eq!(moves(&step(3), false, None, &foreign), []);
    let lent = Shown {
        picture: Picture::Lent,
        ..all_open()
    };
    assert_eq!(moves(&step(2), false, None, &lent), [Move::GiveBackPicture]);

    let catalog = GuideCatalog::new();
    let look = stage_for(
        catalog.get("viewing-live-render").expect("the lesson exists"),
        0,
    );
    assert_eq!(look.view, StageView::Look);
    let lent_look = Shown {
        picture: Picture::Lent,
        panel: Some(PanelTab::Stone),
        ..all_open()
    };
    assert_eq!(moves(&look, false, None, &lent_look), []);
}

/// A stage, the window it meets and the moves that follow.
type Row = (Stage, Shown, Vec<Move>);

/// A window on another place.
fn away() -> Shown {
    Shown {
        design_place: false,
        ..all_open()
    }
}

/// Stages that name a view or a parameters tab.
fn view_and_tab_rows() -> Vec<Row> {
    use Move::{OpenPanel, ShowDesignPlace};
    let view = |view| Stage {
        view,
        ..Stage::default()
    };
    let tab = |parameters_tab| Stage {
        parameters_tab: Some(parameters_tab),
        ..Stage::default()
    };
    let panel = |panel| Shown {
        panel,
        ..all_open()
    };
    vec![
        (
            Stage::default(),
            Shown {
                design_place: false,
                library_open: true,
                inspector: None,
                tier_table_open: false,
                panel: None,
                ..all_open()
            },
            vec![],
        ),
        (
            view(StageView::Look),
            away(),
            vec![ShowDesignPlace, OpenPanel(PanelTab::Stone)],
        ),
        (view(StageView::Look), panel(Some(PanelTab::Render)), vec![]),
        (
            view(StageView::Look),
            panel(None),
            vec![OpenPanel(PanelTab::Stone)],
        ),
        (
            tab("lighting"),
            Shown {
                panel: None,
                ..away()
            },
            vec![ShowDesignPlace, OpenPanel(PanelTab::Lighting)],
        ),
        (
            tab("render_output"),
            all_open(),
            vec![OpenPanel(PanelTab::Render)],
        ),
        (tab("stone"), all_open(), vec![OpenPanel(PanelTab::Stone)]),
        (tab("lighting"), panel(Some(PanelTab::Lighting)), vec![]),
    ]
}

/// Stages that say how the library list stands.
fn library_rows() -> Vec<Row> {
    use Move::{FoldLibrary, OpenLibrary};
    let library = |library| Stage {
        library,
        ..Stage::default()
    };
    let library_open = Shown {
        library_open: true,
        ..all_open()
    };
    vec![
        (library(LibraryPanel::Hidden), library_open, vec![FoldLibrary]),
        (library(LibraryPanel::Hidden), all_open(), vec![]),
        (library(LibraryPanel::Shown), all_open(), vec![OpenLibrary]),
        (library(LibraryPanel::Shown), library_open, vec![]),
        (library(LibraryPanel::Keep), all_open(), vec![]),
        (library(LibraryPanel::Keep), library_open, vec![]),
    ]
}

/// Stages that name parts of the tier editor, and one with everything wrong at once.
fn editor_rows() -> Vec<Row> {
    use Move::{
        FoldLibrary, GiveBackPicture, OpenInspector, OpenPanel, ShowDesignPlace,
        UnfoldTierTable,
    };
    let settings = Stage {
        expand_settings: true,
        ..Stage::default()
    };
    let named = Stage {
        inspector_tab: Some(InspectorTab::History),
        ..Stage::default()
    };
    let everything = Stage {
        view: StageView::Tiers,
        library: LibraryPanel::Hidden,
        inspector_tab: Some(InspectorTab::Preform),
        expand_tier_table: true,
        ..Stage::default()
    };
    vec![
        (
            settings.clone(),
            Shown {
                panel: Some(PanelTab::Stone),
                ..away()
            },
            vec![ShowDesignPlace, OpenPanel(PanelTab::Tiers)],
        ),
        (settings, all_open(), vec![]),
        (
            named,
            Shown {
                picture: Picture::Lent,
                ..all_open()
            },
            vec![GiveBackPicture, OpenInspector(InspectorTab::History)],
        ),
        (
            everything,
            Shown {
                design_place: false,
                picture: Picture::Lent,
                library_open: true,
                inspector: None,
                tier_table_open: false,
                panel: None,
                pane: None,
            },
            vec![
                ShowDesignPlace,
                GiveBackPicture,
                FoldLibrary,
                OpenInspector(InspectorTab::Preform),
                UnfoldTierTable,
                OpenPanel(PanelTab::Tiers),
            ],
        ),
    ]
}

#[test]
fn every_part_of_a_stage_makes_its_own_move() {
    let rows = view_and_tab_rows()
        .into_iter()
        .chain(library_rows())
        .chain(editor_rows());
    for (row, (stage, shown, expected)) in rows.enumerate() {
        assert_eq!(moves(&stage, false, None, &shown), expected, "row {row}");
    }
}

#[test]
fn the_hint_names_every_move_and_an_open_library_alone_shows_no_button() {
    use InspectorTab::{History, Optimize, Preform, Stone, Tier};
    use Move::{
        FoldLibrary, GiveBackPicture, OpenInspector, OpenLibrary, OpenPanel, ShowDesignPlace,
        UnfoldTierTable,
    };
    assert_eq!(hint(&[]), None);
    assert_eq!(hint(&[FoldLibrary]), None);
    let rows: [(&[Move], &str); 14] = [
        (&[ShowDesignPlace], "Go to the Design place"),
        (&[GiveBackPicture], "Show your own design"),
        (&[OpenLibrary], "Open the library list"),
        (&[UnfoldTierTable], "Unfold the tier table"),
        (
            &[FoldLibrary, UnfoldTierTable],
            "Fold the library list and unfold the tier table",
        ),
        (
            &[ShowDesignPlace, GiveBackPicture, OpenInspector(Tier)],
            "Go to the Design place, show your own design and open the inspector's Tier tab",
        ),
        (&[OpenInspector(Preform)], "Open the inspector's Preform tab"),
        (
            &[OpenInspector(Optimize)],
            "Open the inspector's Optimize tab",
        ),
        (&[OpenInspector(History)], "Open the inspector's History tab"),
        (&[OpenInspector(Stone)], "Open the inspector's Stone tab"),
        (
            &[OpenPanel(PanelTab::Tiers)],
            "Open the side panel's Tiers tab",
        ),
        (
            &[OpenPanel(PanelTab::Stone)],
            "Open the side panel's Stone tab",
        ),
        (
            &[OpenPanel(PanelTab::Lighting)],
            "Open the side panel's Lighting tab",
        ),
        (
            &[OpenPanel(PanelTab::Render)],
            "Open the side panel's Render tab",
        ),
    ];
    for (list, expected) in rows {
        assert_eq!(hint(list).as_deref(), Some(expected), "{list:?}");
    }
}

#[test]
fn the_stage_names_each_inspector() {
    let named = [0, 1, 2, 3, 4, 5, 9].map(|number| {
        InspectorTab::from_index(number).and_then(|tab| hint(&[Move::OpenInspector(tab)]))
    });
    let tab = |name: &str| Some(format!("Open the inspector's {name} tab"));
    assert_eq!(
        named,
        [
            tab("Tier"),
            tab("Preform"),
            tab("Optimize"),
            None,
            tab("History"),
            tab("Stone"),
            None,
        ]
    );
}

#[test]
fn every_look_step_goes_to_the_design_place() {
    let catalog = GuideCatalog::new();
    let (mut locked, mut open) = (0, 0);
    for guide in catalog.all() {
        for (index, step) in guide.steps.iter().enumerate() {
            let stage = stage_for(guide, index);
            if stage.view != StageView::Look {
                continue;
            }
            let away = Shown {
                design_place: false,
                ..all_open()
            };
            assert_eq!(
                moves(&stage, false, None, &away).first(),
                Some(&Move::ShowDesignPlace),
                "{} step {index}",
                guide.id
            );
            assert!(
                !moves(&stage, false, None, &all_open()).contains(&Move::ShowDesignPlace),
                "{} step {index}",
                guide.id
            );
            if step.allow.contains(&Group::ViewTabs) {
                open += 1;
            } else {
                locked += 1;
            }
        }
    }
    assert!(locked > 0 && open > 0, "{locked} locked, {open} open");
}

#[test]
fn a_step_that_waits_for_a_tab_does_not_ask_for_the_tab_before_it() {
    let catalog = GuideCatalog::new();
    let guide = catalog.get("solving-history").expect("the lesson exists");
    let any = guide.steps[0].goal.reads_inspector_tab();
    assert!(any);
    let stage = stage_for(guide, 0);
    assert_eq!(stage.inspector_tab, Some(InspectorTab::Tier));

    let on = |inspector| Shown {
        inspector,
        ..all_open()
    };
    for tab in [
        InspectorTab::Tier,
        InspectorTab::Preform,
        InspectorTab::Optimize,
        InspectorTab::History,
    ] {
        assert_eq!(moves(&stage, any, None, &on(Some(tab))), [], "{tab:?}");
    }
    assert_eq!(moves(&stage, any, None, &on(None)), [Move::UnfoldInspector]);
    let foreign = Shown {
        picture: Picture::Foreign,
        ..on(None)
    };
    assert_eq!(moves(&stage, any, None, &foreign), []);

    let preform = catalog.get("solving-preform").expect("the lesson exists");
    let preform_stage = stage_for(preform, 0);
    assert_eq!(preform_stage.inspector_tab, None);
    assert!(preform.steps[0].goal.reads_inspector_tab());
    assert_eq!(
        moves(&preform_stage, true, None, &on(None)),
        [Move::UnfoldInspector]
    );
    assert_eq!(
        hint(&[Move::UnfoldInspector]).as_deref(),
        Some("Unfold the inspector")
    );
    assert_eq!(
        moves(&stage, false, None, &on(Some(InspectorTab::History))),
        [Move::OpenInspector(InspectorTab::Tier)]
    );
}

#[test]
fn a_look_stage_leaves_a_folded_inspector_folded() {
    let catalog = GuideCatalog::new();
    let stage = stage_for(
        catalog.get("viewing-live-render").expect("the lesson exists"),
        0,
    );
    let shown = Shown {
        inspector: None,
        panel: Some(PanelTab::Stone),
        ..all_open()
    };
    assert_eq!(moves(&stage, false, None, &shown), []);
}

#[test]
fn show_me_where_offers_the_pane_of_the_control() {
    use pleochroma_editor::guide::SidePanelTab;
    for (place, without, with) in [
        (TargetPlace::Elsewhere, None, None),
        (TargetPlace::Picture, Some(0), Some(0)),
        (
            TargetPlace::SidePanel(SidePanelTab::Stone),
            Some(1),
            Some(1),
        ),
        (TargetPlace::StartCardsOrTiers, Some(0), Some(1)),
    ] {
        assert_eq!(pane_of(place, false), without, "{place:?}");
        assert_eq!(pane_of(place, true), with, "{place:?}");
    }

    let on = |pane| Shown { pane, ..all_open() };
    let rows: [(Option<i32>, Option<i32>, &[Move]); 6] = [
        (Some(1), Some(0), &[Move::ShowPane(0)]),
        (Some(0), Some(1), &[Move::ShowPane(1)]),
        (Some(0), Some(0), &[]),
        (Some(1), Some(1), &[]),
        (None, Some(0), &[]),
        (Some(1), None, &[]),
    ];
    for (current, target, expected) in rows {
        assert_eq!(
            moves(&Stage::default(), false, target, &on(current)),
            expected,
            "{current:?} {target:?}"
        );
    }
    assert_eq!(
        hint(&[Move::ShowPane(0)]).as_deref(),
        Some("Show the picture")
    );
    assert_eq!(
        hint(&[Move::ShowPane(1)]).as_deref(),
        Some("Show the side panel")
    );

    let table = Stage {
        expand_tier_table: true,
        ..Stage::default()
    };
    let folded = Shown {
        tier_table_open: false,
        ..on(Some(0))
    };
    let list = moves(&table, false, Some(1), &folded);
    assert_eq!(list, [Move::UnfoldTierTable, Move::ShowPane(1)]);
    assert_eq!(
        hint(&list).as_deref(),
        Some("Unfold the tier table and show the side panel")
    );
}

#[test]
fn a_stage_names_the_side_panel_tab_it_needs() {
    let exactly = PanelNeed::Exactly;
    // Tiers view, Look view, parameters tab, tier editor control.
    let rows = [
        (true, false, Some("lighting"), true, exactly(PanelTab::Lighting)),
        (false, true, Some("render_output"), false, exactly(PanelTab::Render)),
        (true, false, None, false, exactly(PanelTab::Tiers)),
        (false, false, None, true, exactly(PanelTab::Tiers)),
        (false, true, None, false, PanelNeed::AnyLookTab),
        (false, false, None, false, PanelNeed::Nothing),
    ];
    for (tiers, look, tab, editor, expected) in rows {
        assert_eq!(
            panel_need(tiers, look, tab, editor),
            expected,
            "{tiers} {look} {tab:?} {editor}"
        );
    }
    assert_eq!(look_tab("stone"), PanelTab::Stone);
}

#[test]
fn a_step_that_moves_on_shows_no_button() {
    let list = [Move::UnfoldTierTable];
    let text = Some("Unfold the tier table");
    let rows: [(bool, bool, &[Move], Option<&str>); 5] = [
        (false, false, &list, text),
        (true, false, &list, None),
        (true, true, &list, text),
        (false, true, &list, text),
        (false, false, &[], None),
    ];
    for (done, revisiting, moves, expected) in rows {
        assert_eq!(
            verdict(done, revisiting, moves).as_deref(),
            expected,
            "{done} {revisiting} {moves:?}"
        );
    }
}
