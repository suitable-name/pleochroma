//! The Remote Coordinator panel: the open form follows a moved address, a Test Connection
//! result shows only for the address and folder it was run for, Simple mode announces a
//! hidden preview request size and a chosen lane count, and every way of closing the panel
//! gives up the pairing.

use crate::holder::answer_holder;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ConnectionTest, ElementHandle, HiddenRemoteValues, KeyboardHolder,
    KeyboardModel, LibraryModel, PreferencesModel, RemoteWorkerDialogUnit, RemoteWorkerModel,
    WorkerItem, click,
    click_at, exists, find, find_id, focus_path, keyboard_is_held, keys, on_ui_thread, pump,
    type_text,
};
use slint::{ComponentHandle as _, Model as _};

const ADDRESS_FIELD: &str = "Address of the Remote Coordinator";
const PENCIL: &str = "Edit this remote coordinator";
const LINE: &str = "Compatible: CPU, 8 threads (protocol v1)";
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
const REQUEST_SIZE: &str = "Pictures per Preview Request";

fn endpoint(address: &str, cert_dir: &str) -> WorkerItem {
    WorkerItem {
        address: address.into(),
        cert_dir: cert_dir.into(),
        ..WorkerItem::default()
    }
}

fn configured(address: &str) -> RemoteWorkerDialogUnit {
    let ui = RemoteWorkerDialogUnit::new().expect("the unit is built");
    let model = ui.global::<RemoteWorkerModel>();
    model.set_configured(true);
    model.set_endpoint(endpoint(address, "C:/a"));
    ui
}

fn field(ui: &RemoteWorkerDialogUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, ADDRESS_FIELD)
}

fn shown(ui: &RemoteWorkerDialogUnit) -> String {
    field(ui)
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

#[test]
fn the_open_form_follows_a_moved_address() {
    on_ui_thread(|| {
        let ui = configured("192.168.1.20:7878");
        let model = ui.global::<RemoteWorkerModel>();
        let opened = Calls::<&'static str>::default();
        let sink = opened.sink();
        model.on_form_opened(move || sink("form_opened"));
        let sink = opened.sink();
        model.on_cancel_pairing(move || sink("cancel_pairing"));
        let pencil = || click(&find(&ui, AccessibleRole::Button, PENCIL));
        let move_to = |address: &str, wait: u64| {
            model.set_endpoint(endpoint(address, "C:/a"));
            pump(wait);
        };

        ui.invoke_open();
        pump(0);
        pencil();
        assert_eq!(opened.take(), ["cancel_pairing", "form_opened"]);
        assert_eq!(shown(&ui), "192.168.1.20:7878");

        move_to("192.168.1.40:7878", 0);
        assert_eq!(shown(&ui), "192.168.1.40:7878");

        click(&field(&ui));
        keys(&ui, "Ctrl+A");
        type_text(&ui, "typed.lan:7878");
        move_to("192.168.1.50:7878", 0);
        assert_eq!(shown(&ui), "typed.lan:7878");

        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        move_to("192.168.1.60:7878", 600);
        opened.clear();
        pencil();
        assert_eq!(opened.take(), ["cancel_pairing", "form_opened"]);
        assert_eq!(shown(&ui), "192.168.1.60:7878");
    });
}

fn result(address: &str, text: &str) -> ConnectionTest {
    ConnectionTest {
        address: address.into(),
        cert_dir: "C:/a".into(),
        running: false,
        is_error: false,
        text: text.into(),
    }
}

#[test]
fn a_test_result_shows_only_for_the_address_it_was_made_for() {
    on_ui_thread(|| {
        let ui = configured("a.lan:7878");
        let model = ui.global::<RemoteWorkerModel>();
        model.set_connection_test(result("a.lan:7878", LINE));
        ui.invoke_open();
        pump(0);
        assert!(exists(&ui, LINE), "the card");

        click(&find(&ui, AccessibleRole::Button, PENCIL));
        assert!(exists(&ui, LINE), "the form");

        click(&field(&ui));
        keys(&ui, "End");
        type_text(&ui, "x");
        pump(0);
        assert!(!exists(&ui, LINE), "another address");
        keys(&ui, "Backspace");
        pump(0);
        assert!(exists(&ui, LINE), "the tested address again");

        click(&find(&ui, AccessibleRole::TextInput, "Certificate Folder"));
        keys(&ui, "End");
        type_text(&ui, "x");
        pump(0);
        assert!(!exists(&ui, LINE), "another folder");

        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        model.set_connection_test(result("b.lan:7878", LINE));
        pump(0);
        assert!(!exists(&ui, LINE), "a test of another address");

        model.set_connection_test(result("a.lan:7878", ""));
        pump(0);
        assert!(!exists(&ui, LINE), "no text");
    });
}

#[test]
fn a_hidden_request_size_is_announced_in_simple() {
    on_ui_thread(|| {
        let ui = configured("a.lan:7878");
        let model = ui.global::<RemoteWorkerModel>();
        model.on_advanced_in_use(|hidden: HiddenRemoteValues| hidden.preview_batch_size != 10);
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_simple_mode(true);
        ui.invoke_open();
        pump(0);

        for (simple, size, noted) in [
            (true, 10, false),
            (true, 32, true),
            (true, 10, false),
            (false, 32, false),
        ] {
            preferences.set_simple_mode(simple);
            model.set_remote_preview_batch_size(size);
            pump(0);
            assert_eq!(exists(&ui, NOTE), noted, "simple {simple}, size {size}");
            assert_eq!(
                exists(&ui, REQUEST_SIZE),
                !simple,
                "simple {simple}, size {size}"
            );
        }
    });
}

#[test]
fn a_chosen_lane_count_is_announced_in_simple_even_when_it_is_the_usual_number() {
    on_ui_thread(|| {
        let ui = RemoteWorkerDialogUnit::new().expect("the unit is built");
        let model = ui.global::<RemoteWorkerModel>();
        let handed = Calls::<(i32, bool)>::default();
        let sink = handed.sink();
        model.on_advanced_in_use(move |values: HiddenRemoteValues| {
            sink((values.preview_batch_size, values.batch_lanes_chosen));
            values.batch_lanes_chosen
        });
        model.set_remote_batch_lanes(4);
        model.set_remote_preview_batch_size(32);
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_simple_mode(true);
        model.set_remote_batch_lanes_chosen(false);
        ui.invoke_open();
        pump(0);
        assert!(!exists(&ui, NOTE), "no count was chosen");

        model.set_remote_batch_lanes_chosen(true);
        pump(0);
        assert!(exists(&ui, NOTE), "the card");

        click(&find(&ui, AccessibleRole::Button, "Set Up Remote Coordinator"));
        pump(0);
        assert!(exists(&ui, NOTE), "the form");

        preferences.set_simple_mode(false);
        pump(0);
        assert!(!exists(&ui, NOTE), "Advanced");
        assert_eq!(handed.take().last(), Some(&(32, true)));
    });
}

const PANEL: &str = "Remote Coordinator";
const CROSS: &str = "Close this panel";
const LINK: &str = "Pairing Link";
const SET_UP: &str = "Set Up Remote Coordinator";

/// A unit whose `cancel_pairing` is counted and resets the stage, as Rust does.
fn counted() -> (RemoteWorkerDialogUnit, Calls<()>) {
    let ui = RemoteWorkerDialogUnit::new().expect("the unit is built");
    answer_holder!(ui);
    let cancels = Calls::<()>::default();
    let sink = cancels.sink();
    let weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>().on_cancel_pairing(move || {
        sink(());
        if let Some(ui) = weak.upgrade() {
            ui.global::<RemoteWorkerModel>().set_pair_stage(0);
        }
    });
    (ui, cancels)
}

fn press(ui: &RemoteWorkerDialogUnit, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
}

fn open(ui: &RemoteWorkerDialogUnit) -> bool {
    ui.global::<RemoteWorkerModel>().get_dialog_open()
}

fn click_beside(ui: &RemoteWorkerDialogUnit) {
    click_at(ui, 5.0, 5.0);
    pump(0);
}

/// The keyboard has had the time to find its way home.
fn home() {
    pump(100);
    pump(100);
}

fn open_the_form_and_type(ui: &RemoteWorkerDialogUnit) {
    press(ui, SET_UP);
    click(&field(ui));
    type_text(ui, "a.lan:7878");
}

fn type_a_link(ui: &RemoteWorkerDialogUnit) {
    click(&find(ui, AccessibleRole::TextInput, LINK));
    type_text(ui, "link");
}

#[test]
fn escape_closes_the_remote_coordinator_after_every_step() {
    on_ui_thread(|| {
        for row in ["at once", "cancelled form", "saved form", "reviewed link"] {
            let (ui, cancels) = counted();
            let model = ui.global::<RemoteWorkerModel>();
            let weak = ui.as_weak();
            model.on_read_pairing_link(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<RemoteWorkerModel>().set_pair_stage(1);
                }
            });
            ui.invoke_open();
            pump(0);
            match row {
                "cancelled form" => {
                    open_the_form_and_type(&ui);
                    press(&ui, "Cancel");
                    home();
                }
                "saved form" => {
                    open_the_form_and_type(&ui);
                    model.set_saved_form(!model.get_saved_form());
                    home();
                }
                "reviewed link" => {
                    type_a_link(&ui);
                    press(&ui, "Review");
                    home();
                }
                _ => {}
            }
            if row.ends_with("form") {
                assert!(!exists(&ui, ADDRESS_FIELD), "{row}");
            }
            cancels.clear();
            keys(&ui, "Escape");
            pump(0);
            assert!(!open(&ui), "{row}");
            assert!(!exists(&ui, PANEL), "{row}");
            assert_eq!(cancels.take().len(), 1, "{row}");
        }
    });
}

#[test]
fn the_form_takes_a_picked_folder_and_redeems_with_two_values() {
    on_ui_thread(|| {
        let (ui, _) = counted();
        let model = ui.global::<RemoteWorkerModel>();
        let picks = Calls::<String>::default();
        let sink = picks.sink();
        model.on_pick_cert_dir(move |current| sink(current.to_string()));
        let claims = Calls::<(String, String)>::default();
        let sink = claims.sink();
        model.on_claim_token(move |address, token| {
            sink((address.to_string(), token.to_string()));
        });
        let input = |label: &str| find(&ui, AccessibleRole::TextInput, label);
        let typed = |label: &str, text: &str| {
            click(&input(label));
            type_text(&ui, text);
        };
        let folder = || {
            input("Certificate Folder")
                .accessible_value()
                .map_or_default(|value| value.to_string())
        };

        ui.invoke_open();
        pump(0);
        press(&ui, SET_UP);
        typed("Certificate Folder", "C:/typed");
        press(&ui, "Browse...");
        assert_eq!(picks.take(), ["C:/typed"]);

        model.set_picked_cert_dir("".into());
        pump(0);
        assert_eq!(folder(), "C:/typed");
        model.set_picked_cert_dir("C:/new".into());
        pump(0);
        assert_eq!(folder(), "C:/new");

        typed("Name of the Remote Coordinator", "Office");
        typed("Enrollment Address", "a.lan:7879");
        typed("Enrollment Token", "GW1-x");
        press(&ui, "Redeem");
        assert_eq!(
            claims.take(),
            [("a.lan:7879".to_owned(), "GW1-x".to_owned())]
        );
    });
}

#[test]
fn a_stray_click_and_a_running_save_keep_the_panel() {
    on_ui_thread(|| {
        let opened = || {
            let (ui, _) = counted();
            ui.invoke_open();
            pump(0);
            ui
        };

        let ui = opened();
        click_beside(&ui);
        assert!(!open(&ui), "nothing typed");

        let ui = opened();
        open_the_form_and_type(&ui);
        click_beside(&ui);
        assert!(open(&ui), "the form is open");
        assert_eq!(shown(&ui), "a.lan:7878");
        press(&ui, "Cancel");
        pump(600);
        click_beside(&ui);
        assert!(!open(&ui), "the form was left");

        let ui = opened();
        type_a_link(&ui);
        click_beside(&ui);
        assert!(open(&ui), "a link is typed");
        let review = find(&ui, AccessibleRole::Button, "Review");
        assert_eq!(review.accessible_enabled(), Some(true), "the link stays");

        let ui = opened();
        ui.global::<RemoteWorkerModel>().set_pair_stage(1);
        pump(0);
        click_beside(&ui);
        assert!(open(&ui), "a link was read");

        let ui = opened();
        let model = ui.global::<RemoteWorkerModel>();
        model.set_saving_remote(true);
        pump(0);
        click_beside(&ui);
        keys(&ui, "Escape");
        press(&ui, CROSS);
        pump(0);
        assert!(open(&ui), "a save runs");
        let cross = find(&ui, AccessibleRole::Button, CROSS);
        assert_eq!(cross.accessible_enabled(), Some(false));
        assert_eq!(
            cross.accessible_description().as_deref(),
            Some("The coordinator is being saved.")
        );
        model.set_saving_remote(false);
        pump(600);
        press(&ui, CROSS);
        pump(0);
        assert!(!open(&ui), "the save has ended");
    });
}

#[test]
fn the_card_fits_a_small_window() {
    on_ui_thread(|| {
        let (ui, _) = counted();
        ui.invoke_open();
        pump(0);
        let card = || find_id(&ui, "RemoteWorkerDialog::card");
        assert!((card().size().width - 420.0).abs() < 0.5);
        assert!((card().absolute_position().x - 240.0).abs() < 0.5);

        pleochroma_cut_ui_units::resize!(ui, 400.0, 480.0);
        pump(0);
        assert!((card().size().width - 376.0).abs() < 0.5);
        assert!((card().absolute_position().x - 12.0).abs() < 0.5);
        assert!(card().size().height <= 440.0);
    });
}

/// The way a row of the closing test leaves the panel.
#[derive(Clone, Copy, Debug)]
enum Leave {
    Escape,
    Cross,
    Beside,
}

#[test]
fn closing_the_panel_by_any_way_gives_up_the_pairing() {
    on_ui_thread(|| {
        let rows = [1, 2, 3]
            .into_iter()
            .flat_map(|stage| [(stage, Leave::Escape), (stage, Leave::Cross)])
            .chain([(0, Leave::Beside)]);
        for (stage, leave) in rows {
            let (ui, cancels) = counted();
            let model = ui.global::<RemoteWorkerModel>();
            ui.invoke_open();
            model.set_pair_name("Studio PC".into());
            model.set_pair_stage(stage);
            pump(0);
            cancels.clear();
            match leave {
                Leave::Escape => keys(&ui, "Escape"),
                Leave::Cross => press(&ui, CROSS),
                Leave::Beside => click_beside(&ui),
            }
            pump(0);
            assert!(!open(&ui), "stage {stage}, {leave:?}");
            assert_eq!(cancels.take().len(), 1, "stage {stage}, {leave:?}");

            ui.invoke_open();
            pump(0);
            assert!(exists(&ui, LINK), "stage {stage}, {leave:?}");
            assert!(
                !exists(&ui, "Pair with Studio PC?"),
                "stage {stage}, {leave:?}"
            );
        }
    });
}

#[test]
fn a_test_result_does_not_outlive_its_address_in_a_new_opening() {
    on_ui_thread(|| {
        let ui = configured("a.lan:7878");
        let model = ui.global::<RemoteWorkerModel>();
        model.set_connection_test(result("b.lan:7878", "RESULT"));
        ui.invoke_open();
        pump(0);
        assert!(!exists(&ui, "RESULT"), "another address");

        model.invoke_close_dialog();
        pump(0);
        ui.invoke_open();
        pump(0);
        assert!(!exists(&ui, "RESULT"), "a new opening");

        model.set_connection_test(result("a.lan:7878", "RESULT"));
        pump(0);
        assert!(exists(&ui, "RESULT"), "the saved address");
    });
}

#[test]
fn a_transfer_has_the_same_name_in_the_list_and_on_the_card() {
    const NAMES: [&str; 3] = [
        "Progressive (Full Data)",
        "Full Data, When Finished",
        "Final Picture (Denoised)",
    ];
    const EXPORT: [&str; 2] = ["Full Data", "Final Picture Only"];
    on_ui_thread(|| {
        for (live, export) in [(0_usize, 0_usize), (1, 1), (2, 0)] {
            let ui = configured("a.lan:7878");
            let model = ui.global::<RemoteWorkerModel>();
            let preferences = ui.global::<PreferencesModel>();
            preferences.set_simple_mode(false);
            model.set_endpoint(WorkerItem {
                transfer_mode_index: i32::try_from(live).expect("a small index"),
                export_transfer_index: i32::try_from(export).expect("a small index"),
                cadence_ms: 500,
                ..endpoint("a.lan:7878", "C:/a")
            });
            ui.invoke_open();
            pump(0);
            let line = format!(
                "{} \u{b7} every 500 ms \u{b7} Export Transfer: {}",
                NAMES[live], EXPORT[export]
            );
            assert!(exists(&ui, &line), "{line}");

            press(&ui, PENCIL);
            pump(0);
            for (label, name) in [
                ("Live Transfer", NAMES[live]),
                ("Export Transfer", EXPORT[export]),
            ] {
                let list = find(&ui, AccessibleRole::Combobox, label);
                assert_eq!(list.accessible_value().as_deref(), Some(name), "{label}");
            }
            let entries: Vec<_> = model.get_live_transfer_names().iter().collect();
            assert_eq!(entries, NAMES);
            let entries: Vec<_> = model.get_export_transfer_names().iter().collect();
            assert_eq!(entries, EXPORT);

            if live == 2 {
                press(&ui, "Cancel");
                preferences.set_simple_mode(true);
                pump(0);
                assert!(!exists(&ui, &line), "Simple shows no such line");
            }
        }
    });
}

const REMOVE_CROSS: &str = "Remove this remote coordinator. Renders stay on this computer.";
const QUESTION: &str = "Remove Remote Coordinator";
const MESSAGE: &str = "Remove Studio PC? This computer forgets its address, its settings and the \
                       certificates it received for it, and renders alone. To connect again you \
                       need a new pairing link or token.";

#[test]
fn the_remote_pill_shows_its_probe() {
    const CONNECTING: &str = "Connecting...";
    on_ui_thread(|| {
        let ui = configured("a.lan:7878");
        let model = ui.global::<RemoteWorkerModel>();
        let library = ui.global::<LibraryModel>();
        let picks = Calls::<i32>::default();
        model.on_switch_library_source(picks.sink());
        let pill = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        ui.invoke_open();
        pump(0);
        assert_eq!(pill("Remote").accessible_enabled(), Some(true));

        library.set_source_probe_busy(true);
        pump(0);
        assert_eq!(pill(CONNECTING).accessible_enabled(), Some(false));
        assert_eq!(
            pill(CONNECTING).accessible_description().as_deref(),
            Some("Waiting for the remote library to answer.")
        );
        assert_eq!(pill("Local").accessible_enabled(), Some(true));
        click(&pill("Local"));
        assert_eq!(picks.take(), [-1]);

        library.set_source_probe_busy(false);
        model.set_configured(false);
        pump(0);
        assert_eq!(pill("Remote").accessible_enabled(), Some(false));
        assert_eq!(
            pill("Remote").accessible_description().as_deref(),
            Some("Set up a remote coordinator first.")
        );
    });
}

#[test]
fn the_cross_of_a_coordinator_asks_before_it_removes() {
    on_ui_thread(|| {
        let (ui, _) = counted();
        let model = ui.global::<RemoteWorkerModel>();
        model.set_configured(true);
        model.set_endpoint(endpoint("a.lan:7878", "C:/a"));
        model.set_endpoint_name("Studio PC".into());
        let removed = Calls::<()>::default();
        let sink = removed.sink();
        model.on_remove_remote(move || sink(()));
        let ask = |when: &str| {
            pump(600);
            assert!(exists(&ui, REMOVE_CROSS), "{when}: the cross is shown");
            press(&ui, REMOVE_CROSS);
            pump(0);
        };
        let kept = |how: &str| {
            pump(0);
            assert!(!exists(&ui, QUESTION), "{how}");
            assert!(open(&ui), "{how}");
        };
        ui.invoke_open();
        pump(0);

        ask("first");
        assert!(exists(&ui, QUESTION));
        assert!(exists(&ui, MESSAGE));
        assert_eq!(removed.take(), [] as [(); 0]);

        keys(&ui, "Escape");
        kept("Escape");
        assert_eq!(removed.take(), [] as [(); 0]);

        ask("after Escape");
        press(&ui, "Cancel");
        kept("Cancel");
        assert_eq!(removed.take(), [] as [(); 0]);

        ask("after Cancel");
        press(&ui, "Remove");
        kept("Remove");
        assert_eq!(removed.take().len(), 1);

        model.set_saving_remote(true);
        ask("while a save runs");
        assert!(!exists(&ui, QUESTION), "a save runs");
        assert_eq!(removed.take(), [] as [(); 0]);
    });
}

#[test]
fn a_test_of_another_address_may_start_while_one_runs() {
    on_ui_thread(|| {
        let ui = configured("a.lan:7878");
        let model = ui.global::<RemoteWorkerModel>();
        model.set_connection_test(ConnectionTest {
            running: true,
            ..result("a.lan:7878", "")
        });
        let tested = Calls::default();
        let sink = tested.sink();
        model.on_test_worker_connection(move |address, cert_dir| {
            sink((address.to_string(), cert_dir.to_string()));
        });
        let off = |label: &str| {
            assert_eq!(
                find(&ui, AccessibleRole::Button, label).accessible_enabled(),
                Some(false),
                "{label}"
            );
        };
        ui.invoke_open();
        pump(0);
        off("Testing...");
        assert!(!exists(&ui, "Test Connection"), "the card");

        click(&find(&ui, AccessibleRole::Button, PENCIL));
        off("Testing...");
        assert!(!exists(&ui, "Test Connection"), "the form");

        click(&field(&ui));
        keys(&ui, "End");
        type_text(&ui, "x");
        pump(0);
        let button = find(&ui, AccessibleRole::Button, "Test Connection");
        assert_eq!(button.accessible_enabled(), Some(true));
        click(&button);
        assert_eq!(
            tested.take(),
            [("a.lan:7878x".to_owned(), "C:/a".to_owned())]
        );

        click(&field(&ui));
        keys(&ui, "Ctrl+A");
        keys(&ui, "Backspace");
        pump(0);
        off("Test Connection");
    });
}
