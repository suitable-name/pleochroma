//! Unit tests of [`crate::screens_gate`].

use crate::{
    screens_gate::{
        Landing, Opening, StudioFigureState, StudioLook, StudioOwner, check_studio_figure_values,
        design_landed, displayed_brilliance, editor_card_measured, exact_name, feed_until_held,
        output_folder_error, publishable, refuse_private, shown_folder, texts_to_check,
        without_gravity,
    },
    test_root::TestRoot,
};
use std::cell::Cell;

/// A finder that flags the word `secretname`, as the harness' privacy finder does for the name.
fn finder(text: &str, place: &str) -> Option<String> {
    text.contains("secretname")
        .then(|| format!("private text in {place}"))
}

/// A private string that only a popup's model holds (here the toast
/// message) is read for the main window and refused; the same model of another window is not
/// read at all.
#[test]
fn a_private_string_from_a_popup_model_is_refused_for_the_main_window() {
    let read = Cell::new(false);
    let texts = texts_to_check("MainWindow", vec!["Library".into()], || {
        read.set(true);
        vec!["Saved to C:/Users/secretname/a.pdd".into(), "  ".into()]
    });
    assert!(read.get());
    assert_eq!(
        texts.len(),
        2,
        "the blank model string is dropped: {texts:?}"
    );
    let refused = refuse_private("MainWindow", &texts, finder).unwrap_err();
    assert_eq!(refused, "private text in the MainWindow window");
    assert!(!refused.contains("secretname"));

    let read = Cell::new(false);
    let other = texts_to_check("HelpWindow", vec!["Help".into()], || {
        read.set(true);
        vec!["secretname".into()]
    });
    assert!(!read.get() && other == ["Help"]);
    assert!(refuse_private("HelpWindow", &other, finder).is_ok());
}

/// The file is written only for a taken shot of a healthy app.
#[test]
fn an_unhealthy_check_does_not_publish_a_staged_shot() {
    assert_eq!(publishable(Ok(7), true), Ok(7));
    assert!(
        publishable(Ok(7), false)
            .unwrap_err()
            .contains("existing asset is unchanged")
    );
    assert_eq!(
        publishable::<i32>(Err("no shot".into()), true),
        Err("no shot".into())
    );
    assert_eq!(
        publishable::<i32>(Err("no shot".into()), false),
        Err("no shot".into())
    );
}

#[test]
fn the_editor_figure_capture_refuses_pending_stale_and_placeholder_brilliance() {
    let copy = "Scored under the grading tray\nBrilliance 0.0 %";
    assert!(editor_card_measured(true, false, true, "0.0 %", copy));
    assert!(!editor_card_measured(false, false, true, "0.0 %", copy));
    assert!(!editor_card_measured(true, true, true, "0.0 %", copy));
    assert!(!editor_card_measured(true, false, false, "0.0 %", copy));
    for blank in ["", "\u{2014}", "NaN %"] {
        assert!(
            !editor_card_measured(true, false, true, blank, copy),
            "{blank:?}"
        );
    }
    assert!(!editor_card_measured(true, false, true, "41.2 %", copy));
    assert!(!editor_card_measured(
        true,
        false,
        true,
        "0.0 %",
        "Tilt Brilliance 0.0 %"
    ));
}

#[test]
fn the_editor_figure_capture_requires_the_measured_value_in_the_drawn_row() {
    assert!(displayed_brilliance("0.0 %", "Brilliance 0.0 %"));
    assert!(displayed_brilliance(
        "0.0 %",
        "Brilliance 0.0 %, change -0.5"
    ));
    for other in [
        "Brilliance, not measured",
        "Brilliance 50.0 %",
        "Tilt Brilliance 0.0 %",
        "Brilliance 0.0 %0",
    ] {
        assert!(!displayed_brilliance("0.0 %", other), "{other}");
    }
}

const OPENING: Opening = Opening {
    epoch_before: Some(3),
    frames_before: 10,
    id: 5,
    reopens: true,
};

fn now(entry: i32, epoch: Option<u64>, frames: usize) -> Landing {
    Landing {
        selected_entry: entry,
        design_epoch: epoch,
        traces: true,
        frames,
        requested_generation: Some(4),
        delivered_generation: 4,
    }
}

/// A click that replaces the design has landed only with the clicked
/// entry, another design epoch and a frame traced after the click; the old design's settled
/// state is not enough.
#[test]
fn a_replacing_click_lands_only_with_the_new_epoch_entry_and_a_new_frame() {
    assert!(design_landed(true, Some(OPENING), now(5, Some(4), 11)));
    assert!(
        !design_landed(true, Some(OPENING), now(5, Some(3), 11)),
        "same epoch"
    );
    assert!(
        !design_landed(true, Some(OPENING), now(5, None, 11)),
        "no design open"
    );
    assert!(
        !design_landed(true, Some(OPENING), now(6, Some(4), 11)),
        "other entry"
    );
    assert!(
        !design_landed(true, Some(OPENING), now(5, Some(4), 10)),
        "no new frame"
    );
    assert!(
        !design_landed(false, Some(OPENING), now(5, Some(4), 11)),
        "not settled"
    );
    assert!(design_landed(true, None, now(0, None, 0)));
}

/// The app starts in the Solid view, which traces nothing: a wait for a traced frame would never
/// end there. The clicked entry and another design epoch are still asked for.
#[test]
fn a_replacing_click_lands_without_a_frame_in_a_view_that_traces_nothing() {
    let solid = |entry, epoch| Landing {
        traces: false,
        ..now(entry, epoch, OPENING.frames_before)
    };
    assert!(design_landed(true, Some(OPENING), solid(5, Some(4))));
    assert!(
        !design_landed(true, Some(OPENING), solid(5, Some(3))),
        "same epoch"
    );
    assert!(
        !design_landed(true, Some(OPENING), solid(6, Some(4))),
        "other entry"
    );
    assert!(
        !design_landed(false, Some(OPENING), solid(5, Some(4))),
        "not settled"
    );
}

/// Re-selecting the entry that is already selected needs no new frame
/// (nothing reopens); it has landed when the epoch is unchanged and no render is outstanding,
/// and not while a render of a newer design generation is still due.
#[test]
fn a_reselection_lands_without_a_new_frame_once_no_render_is_outstanding() {
    let again = Opening {
        reopens: false,
        epoch_before: Some(3),
        ..OPENING
    };
    assert!(
        design_landed(true, Some(again), now(5, Some(3), 10)),
        "no render outstanding"
    );
    let outstanding = Landing {
        requested_generation: Some(5),
        ..now(5, Some(3), 10)
    };
    assert!(
        !design_landed(true, Some(again), outstanding),
        "a render is still due"
    );
    assert!(
        !design_landed(true, Some(again), now(5, Some(4), 10)),
        "another design epoch"
    );
    assert!(
        !design_landed(true, Some(again), now(6, Some(3), 10)),
        "another entry"
    );
}

/// Written rows are retried a fixed number of times; rows that never
/// stay are an error, not a shot of whatever the app held.
#[test]
fn rows_that_never_stay_are_refused_after_the_last_write() {
    let writes = Cell::new(0);
    let refused = feed_until_held(3, || {
        writes.set(writes.get() + 1);
        false
    });
    assert_eq!(writes.get(), 3);
    assert!(refused.unwrap_err().contains("after 3 writes"));
    let writes = Cell::new(0);
    assert!(
        feed_until_held(3, || {
            writes.set(writes.get() + 1);
            writes.get() == 2
        })
        .is_ok()
    );
    assert_eq!(writes.get(), 2);
}

/// An output folder that cannot be made is an error of the run.
#[test]
fn an_output_folder_that_cannot_be_made_is_reported() {
    let root = TestRoot::new();
    assert_eq!(output_folder_error(&root.path().join("shots")), None);
    let file = root.path().join("not-a-folder");
    std::fs::write(&file, b"x").unwrap();
    let error = output_folder_error(&file.join("below")).expect("a path below a file fails");
    assert!(error.starts_with("cannot use the output folder"), "{error}");
}

#[test]
fn a_similar_name_is_never_taken() {
    let owned =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() };
    let both = owned(&["Blue Sapphire", "Sapphire"]);
    assert_eq!(exact_name("material", &both, "sapphire"), Ok(1));
    let near = owned(&["Blue Sapphire", "Emerald"]);
    let refused = exact_name("material", &near, "Sapphire").unwrap_err();
    for part in ["material", "\"Sapphire\"", "Blue Sapphire"] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
    assert!(!refused.contains("Emerald"), "{refused}");
    for names in [owned(&["Emerald"]), Vec::new()] {
        let none = exact_name("material", &names, "Sapphire").unwrap_err();
        assert!(!none.contains('['), "{none}");
    }
    let seven: Vec<String> = (1..=7).map(|n| format!("Sapphire {n}")).collect();
    let many = exact_name("material", &seven, "Sapphire").unwrap_err();
    assert!(many.contains("Sapphire 5"), "{many}");
    assert!(!many.contains("Sapphire 6"), "{many}");
}

#[test]
fn the_studio_picture_requires_its_owner_and_actual_full_material_and_light_names() {
    const GARNET: &str = "Grossular Garnet (Tsavorite)";
    const LIGHT: &str = "Ring Lights";
    let view = StudioLook {
        owner: 1,
        view_material: GARNET,
        design_material: GARNET,
        lighting: Some(LIGHT),
    };
    let check = |look: StudioLook<'_>| look.check(StudioOwner::Editor, GARNET, LIGHT);
    assert_eq!(check(view), Ok(()));
    assert_eq!(
        StudioLook {
            owner: 2,
            design_material: "Spinel",
            ..view
        }
        .check(StudioOwner::Library, GARNET, LIGHT),
        Ok(())
    );
    for (state, expected) in [
        (
            StudioLook { owner: 2, ..view },
            "expected owner Editor, got Library",
        ),
        (StudioLook { owner: 3, ..view }, "got owner 3"),
        (
            StudioLook {
                design_material: "Spinel",
                ..view
            },
            "editor design material: expected \"Grossular Garnet (Tsavorite)\", got \"Spinel\"",
        ),
        (
            StudioLook {
                view_material: "Grossular Garnet",
                ..view
            },
            "viewport material: expected \"Grossular Garnet (Tsavorite)\", got \"Grossular Garnet\"",
        ),
        (
            StudioLook {
                lighting: Some("Ring Lights (other)"),
                ..view
            },
            "selected lighting rig: expected \"Ring Lights\", got \"Ring Lights (other)\"",
        ),
        (
            StudioLook {
                lighting: None,
                ..view
            },
            "selected lighting rig: expected \"Ring Lights\", no selection",
        ),
    ] {
        let reason = check(state).expect_err("the studio look differs");
        assert!(reason.contains(expected), "{reason}");
    }

    assert!(exact_name("material", &["Grossular Garnet".into()], GARNET).is_err());
    assert_eq!(exact_name("material", &[GARNET.into()], GARNET), Ok(0));
}

#[test]
fn studio_editor_figures_require_the_selected_current_completed_rating() {
    for (entry, at_rest, stale, rated, ready) in [
        (Some(23), true, false, true, true),
        (Some(24), true, false, true, false),
        (None, true, false, true, false),
        (Some(23), false, false, true, false),
        (Some(23), true, true, true, false),
        (Some(23), true, false, false, false),
    ] {
        let state = StudioFigureState::Editor {
            entry,
            at_rest,
            stale,
            rated,
        };
        assert_eq!(state.check(23).is_ok(), ready, "{state:?}");
    }
}

#[test]
fn studio_library_figures_require_a_matching_successful_view_measurement() {
    for (entry, held, measured_stone, measured, no_light, failure, matching_view, ready) in [
        (Some(23), "stone-a", "stone-a", true, false, "", true, true),
        (Some(24), "stone-a", "stone-a", true, false, "", true, false),
        (Some(23), "stone-a", "stone-b", true, false, "", true, false),
        (Some(23), "", "", true, false, "", true, false),
        (
            Some(23),
            "stone-a",
            "stone-a",
            false,
            false,
            "",
            true,
            false,
        ),
        (Some(23), "stone-a", "stone-a", true, true, "", true, false),
        (
            Some(23),
            "stone-a",
            "stone-a",
            true,
            false,
            "trace failed",
            true,
            false,
        ),
        (
            Some(23),
            "stone-a",
            "stone-a",
            true,
            false,
            "",
            false,
            false,
        ),
    ] {
        let state = StudioFigureState::Library {
            entry,
            held,
            measured_stone,
            measured,
            no_light,
            failure,
            matching_view,
        };
        assert_eq!(state.check(23).is_ok(), ready, "{state:?}");
    }
}

#[test]
fn folded_studio_card_rejects_dashes_and_preserves_measured_zero() {
    let measured = [("Bril", "48.2 %"), ("Wind", "0.0 %"), ("Ext", "8.0 %")]
        .map(|(name, value)| (name, value.to_owned()));
    for (labels, ready) in [
        (["Bril 48.2 %", "Wind 0.0 %", "Ext 8.0 %"], true),
        (
            [
                "Bril, not measured",
                "Wind, not measured",
                "Ext, not measured",
            ],
            false,
        ),
        (["Bril —", "Wind 0.0 %", "Ext 8.0 %"], false),
        (["Bril 48.2 %", "Wind 0.0 %", "Ext 9.0 %"], false),
        (["Bril 48.2 %", "Wind 0.0 %", "Bril 48.2 %"], false),
    ] {
        assert_eq!(
            check_studio_figure_values(&measured, &labels.map(str::to_owned), true).is_ok(),
            ready,
            "{labels:?}"
        );
    }

    for value in ["", "—", "NaN %", "inf %", "-0.1 %"] {
        let invalid = [("Wind", value.to_owned())];
        assert!(
            check_studio_figure_values(&invalid, &[format!("Wind {value}")], true).is_err(),
            "{value:?}"
        );
    }
}

#[test]
fn open_studio_card_requires_each_current_row_and_accepts_comparison_deltas() {
    let measured = [
        ("Brilliance", "48.2 %"),
        ("Windowing", "0.0 %"),
        ("Extinction", "8.0 %"),
        ("Fire", "0.0 %"),
        ("Scintillation", "12.0 %"),
    ]
    .map(|(name, value)| (name, value.to_owned()));
    let labels = [
        "Brilliance 48.2 %, change —",
        "Windowing 0.0 %",
        "Extinction 8.0 %",
        "Fire 0.0 %",
        "Scintillation 12.0 %",
    ]
    .map(str::to_owned);
    assert!(check_studio_figure_values(&measured, &labels, false).is_ok());
    assert!(check_studio_figure_values(&measured, &labels[..4], false).is_err());
    assert!(check_studio_figure_values(&measured, &labels, true).is_err());
    let mut duplicates = labels.to_vec();
    duplicates.push("Fire, not measured".to_owned());
    assert!(check_studio_figure_values(&measured, &duplicates, false).is_err());
}

#[test]
fn the_planners_names_are_compared_without_the_gravity() {
    for (entry, name) in [
        ("Sapphire (SG 4.00)", "Sapphire"),
        ("Opal (White)", "Opal (White)"),
        ("Opal (White) (SG 2.10)", "Opal (White)"),
        ("Glass (SG 2.50) x", "Glass (SG 2.50) x"),
        ("", ""),
    ] {
        assert_eq!(without_gravity(entry), name, "{entry}");
    }
}

#[test]
fn the_log_names_the_folder_that_was_written() {
    let root = TestRoot::new();
    let made = |name: &str| {
        let folder = root.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::canonicalize(folder).unwrap()
    };
    let workspace = made("ws");
    let variable = "PLEOCHROMA_SCREENS_OUT";
    let outside = "<PLEOCHROMA_SCREENS_OUT>";
    for (folder, shown) in [
        ("ws/assets", "assets"),
        ("ws/work/screens/desktop", "work/screens/desktop"),
        ("ws2", outside),
        ("other-secretname", outside),
        ("ws", "."),
    ] {
        let said = shown_folder(&made(folder), &workspace, variable);
        assert_eq!(said, shown, "{folder}");
    }
}
