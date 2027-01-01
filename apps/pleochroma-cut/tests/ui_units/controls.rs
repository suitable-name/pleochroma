mod color;
mod command_bar;
mod details;
mod steps_panel;
mod stone;
mod tier_tools;

use pleochroma_cut_ui_units::{
    AccessibleLiveness, AccessibleRole, Calls, CommandGateUnit, CommandModel, EditorModel,
    LiveTextUnit, MessageModel, MessageRow, MessageStackUnit, WrapTextUnit, click, exists, find,
    on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

mod inline_names;
mod library;
mod inspector_pills;
mod library_batch;
mod optimize_tab;
mod press_area;
mod shared_controls;
mod parts;
mod path_cards;
mod paths_view;
mod render_settings;
mod retarget;
mod rough;
mod status_strip;

fn row(id: i32, kind: &str, text: &str) -> MessageRow {
    MessageRow { id, kind: kind.into(), text: text.into() }
}

/// A binding that asks `CommandModel` before Rust answers is read again once `ready` is set, and
/// follows a property Rust reads inside the callback.
#[test]
fn an_enabled_binding_follows_the_fact_it_was_read_from() {
    on_ui_thread(|| {
        let ui = CommandGateUnit::new().expect("the unit is built");
        let state = || {
            let button = find(&ui, AccessibleRole::Button, "Undo");
            (
                button.accessible_enabled(),
                button.accessible_description().map(|text| text.to_string()),
            )
        };
        assert_eq!(
            state(),
            (Some(false), Some("The library is not open yet.".to_owned()))
        );

        let model = ui.global::<CommandModel>();
        let weak = ui.as_weak();
        model.on_reason(move |_| {
            if weak.unwrap().global::<EditorModel>().get_can_undo() {
                "".into()
            } else {
                "Nothing to undo.".into()
            }
        });
        model.set_ready(true);
        pump(0);
        assert_eq!(state(), (Some(false), Some("Nothing to undo.".to_owned())));

        ui.global::<EditorModel>().set_can_undo(true);
        pump(0);
        assert_eq!(state().0, Some(true));

        ui.global::<EditorModel>().set_can_undo(false);
        pump(0);
        assert_eq!(state().0, Some(false));
    });
}

#[test]
fn every_card_shows_its_text_and_dismisses_itself() {
    on_ui_thread(|| {
        let ui = MessageStackUnit::new().expect("the message stack unit is built");
        let model = ui.global::<MessageModel>();
        let shown = Calls::default();
        let gone = Calls::default();
        model.on_drawn(shown.sink());
        model.on_dismiss(gone.sink());
        model.set_visible(true);

        let saved = row(5, "info", "Saved");
        model.set_rows(ModelRc::new(VecModel::from(vec![row(7, "error", "Disk full"), saved.clone()])));
        pump(0);
        assert!(exists(&ui, "Error: Disk full"));
        assert!(exists(&ui, "Saved"));
        let mut ids = shown.take();
        ids.sort_unstable();
        assert_eq!(ids, [5, 7]);
        pump(0);
        assert_eq!(shown.take(), [] as [i32; 0]);

        model.set_rows(ModelRc::new(VecModel::from(vec![saved])));
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Dismiss this message"));
        assert_eq!(gone.take(), [5]);

        model.set_more(1);
        pump(0);
        assert!(exists(&ui, "1 more message"));
        model.set_more(2);
        pump(0);
        assert!(exists(&ui, "2 more messages"));
        assert!(!exists(&ui, "1 more message"));
        model.set_more(0);
        pump(0);
        assert!(!exists(&ui, "1 more message"));
        assert!(!exists(&ui, "2 more messages"));

        model.set_visible(false);
        pump(0);
        assert!(!exists(&ui, "Saved"));
        model.set_rows(ModelRc::default());
        model.set_visible(true);
        pump(0);
        assert!(!exists(&ui, "Saved"));
        assert!(!exists(&ui, "Dismiss this message"));
    });
}

#[test]
fn a_warning_and_an_error_say_so_in_words() {
    on_ui_thread(|| {
        let ui = MessageStackUnit::new().expect("the message stack unit is built");
        let model = ui.global::<MessageModel>();
        model.set_visible(true);
        for (kind, label, liveness) in [
            ("error", "Error: x", AccessibleLiveness::Assertive),
            ("warning", "Warning: x", AccessibleLiveness::Assertive),
            ("success", "x", AccessibleLiveness::Polite),
            ("info", "x", AccessibleLiveness::Polite),
        ] {
            model.set_rows(ModelRc::new(VecModel::from(vec![row(1, kind, "x")])));
            pump(0);
            let text = find(&ui, AccessibleRole::Text, label);
            assert_eq!(text.accessible_live_region(), Some(liveness));
        }
    });
}

#[test]
fn a_live_text_reads_as_plain_text() {
    on_ui_thread(|| {
        let ui = LiveTextUnit::new().expect("the live text unit is built");
        ui.set_message("Planning...".into());
        pump(0);
        let text = find(&ui, AccessibleRole::Text, "Planning...");
        assert_eq!(text.accessible_live_region(), Some(AccessibleLiveness::Polite));

        ui.set_urgent(true);
        ui.set_message("The mesh has a hole.".into());
        pump(0);
        let text = find(&ui, AccessibleRole::Text, "The mesh has a hole.");
        assert_eq!(text.accessible_live_region(), Some(AccessibleLiveness::Assertive));
        assert!(!exists(&ui, "Planning..."));
    });
}

#[test]
fn a_wrapped_note_says_how_live_it_is() {
    on_ui_thread(|| {
        let ui = WrapTextUnit::new().expect("the wrapped text unit is built");
        for (live, urgent, liveness) in [
            (false, false, AccessibleLiveness::Off),
            (true, false, AccessibleLiveness::Polite),
            (true, true, AccessibleLiveness::Assertive),
            (false, true, AccessibleLiveness::Off),
        ] {
            ui.set_live(live);
            ui.set_urgent(urgent);
            pump(0);
            let text = find(&ui, AccessibleRole::Text, "Status");
            assert_eq!(text.accessible_live_region(), Some(liveness));
        }
    });
}
