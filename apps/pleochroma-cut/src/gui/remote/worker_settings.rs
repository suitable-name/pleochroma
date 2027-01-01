//! `WorkerItem` (the Slint-facing struct) <-> `settings::RemoteEndpoint` (the persisted
//! one) conversions, and pushing the configured endpoint to every UI surface that shows
//! or defaults from it ([`refresh_remote_ui`]).

use crate::{
    ConnectionTest, MainWindow, RemoteAvailabilityItem, RemoteWorkerModel, SettingsModel,
    WorkerItem,
    settings::{
        ExportTransfer, LiveTransfer, PreviewScale, RemoteEndpoint, WorkerSettings,
        model::RemoteAvailability,
    },
};
use pleochroma_net::messages::TransferMode;
use slint::ComponentHandle;
use std::path::Path;

const fn transfer_mode_index(mode: TransferMode) -> i32 {
    match mode {
        // `DisplayOnly` is asked for by single live requests and never stored; a file that
        // holds it is corrected when it is read.
        TransferMode::LiveProgressive | TransferMode::DisplayOnly => 0,
        TransferMode::FinalOnly => 1,
    }
}

const fn transfer_mode_from_index(idx: i32) -> TransferMode {
    if idx == 1 {
        TransferMode::FinalOnly
    } else {
        TransferMode::LiveProgressive
    }
}

/// The merged live transfer of an endpoint, as the form and the Render & Output tab show it.
///
/// `0` progressive full data, `1` full data when finished, `2` finished pictures. The final
/// picture wins over the stream mode (`transfer_mode`), which the live request then ignores.
const fn merged_live_transfer_index(endpoint: &RemoteEndpoint) -> i32 {
    match endpoint.live_transfer {
        LiveTransfer::FinalPicture => 2,
        LiveTransfer::FullData => transfer_mode_index(endpoint.connection.transfer_mode),
    }
}

const fn preview_scale_parts(scale: PreviewScale) -> (i32, i32) {
    match scale {
        PreviewScale::Full => (0, 50),
        PreviewScale::Half => (1, 50),
        PreviewScale::Quarter => (2, 50),
        PreviewScale::Custom(pct) => (3, pct.cast_signed()),
    }
}

fn preview_scale_from_parts(idx: i32, pct: i32) -> PreviewScale {
    match idx {
        1 => PreviewScale::Half,
        2 => PreviewScale::Quarter,
        3 => PreviewScale::Custom(pct.clamp(1, 100).cast_unsigned()),
        _ => PreviewScale::Full,
    }
}

pub(super) fn to_worker_item(endpoint: &RemoteEndpoint) -> WorkerItem {
    let w = &endpoint.connection;
    let (preview_scale_index, preview_scale_percent) = preview_scale_parts(w.preview_scale);
    WorkerItem {
        name: w.name.clone().into(),
        address: w.address.clone().into(),
        cert_dir: w.cert_dir.clone().into(),
        transfer_mode_index: merged_live_transfer_index(endpoint),
        cadence_ms: w.cadence_ms.cast_signed(),
        preview_scale_index,
        preview_scale_percent,
        export_transfer_index: endpoint.export_transfer.index(),
    }
}

/// The form's contents as an endpoint. The form's one live-transfer choice
/// (`transfer_mode_index`, see [`merged_live_transfer_index`]) sets both stored settings:
/// `2` is the final picture and keeps the endpoint's previous stream mode (it is ignored
/// while the final picture is chosen), `0` and `1` are full data in that stream mode.
/// `previous` is the endpoint saved now.
pub(super) fn from_worker_item(
    item: &WorkerItem,
    previous: Option<&RemoteEndpoint>,
) -> RemoteEndpoint {
    let (transfer_mode, live_transfer) = if item.transfer_mode_index == 2 {
        (
            previous.map_or(TransferMode::LiveProgressive, |p| {
                p.connection.transfer_mode
            }),
            LiveTransfer::FinalPicture,
        )
    } else {
        (
            transfer_mode_from_index(item.transfer_mode_index),
            LiveTransfer::FullData,
        )
    };
    // The address list, the enrollment port and the fixed-name mark belong to the address and
    // certificate folder they were saved with. Edit either by hand and the endpoint is a
    // hand-entered one again (one address, the dialed name verified).
    let keeps_route = previous.is_some_and(|p| {
        p.connection.address == item.address.as_str()
            && p.connection.cert_dir == item.cert_dir.as_str()
    });
    let (addresses, enroll_port, fixed_name) = match previous {
        Some(p) if keeps_route => (p.addresses.clone(), p.enroll_port, p.fixed_name),
        _ => (Vec::new(), 0, false),
    };
    RemoteEndpoint {
        connection: WorkerSettings {
            name: item.name.to_string(),
            address: item.address.to_string(),
            cert_dir: item.cert_dir.to_string(),
            transfer_mode,
            cadence_ms: item.cadence_ms.max(1).cast_unsigned(),
            preview_scale: preview_scale_from_parts(
                item.preview_scale_index,
                item.preview_scale_percent,
            ),
        },
        export_transfer: ExportTransfer::from_index(item.export_transfer_index),
        live_transfer,
        addresses,
        enroll_port,
        fixed_name,
    }
}

/// The form's edits on top of `current`: a field the cutter left as it was filled (`filled`)
/// takes the value saved now, a changed one stays.
#[must_use]
pub(super) fn rebased(form: &WorkerItem, filled: &WorkerItem, current: &WorkerItem) -> WorkerItem {
    fn edit_or_saved<T: PartialEq + Clone>(form: &T, filled: &T, current: &T) -> T {
        if form == filled {
            current.clone()
        } else {
            form.clone()
        }
    }
    WorkerItem {
        name: edit_or_saved(&form.name, &filled.name, &current.name),
        address: edit_or_saved(&form.address, &filled.address, &current.address),
        cert_dir: edit_or_saved(&form.cert_dir, &filled.cert_dir, &current.cert_dir),
        transfer_mode_index: edit_or_saved(
            &form.transfer_mode_index,
            &filled.transfer_mode_index,
            &current.transfer_mode_index,
        ),
        cadence_ms: edit_or_saved(&form.cadence_ms, &filled.cadence_ms, &current.cadence_ms),
        preview_scale_index: edit_or_saved(
            &form.preview_scale_index,
            &filled.preview_scale_index,
            &current.preview_scale_index,
        ),
        preview_scale_percent: edit_or_saved(
            &form.preview_scale_percent,
            &filled.preview_scale_percent,
            &current.preview_scale_percent,
        ),
        export_transfer_index: edit_or_saved(
            &form.export_transfer_index,
            &filled.export_transfer_index,
            &current.export_transfer_index,
        ),
    }
}

/// Whether both name the same coordinator. One that moved differs in its addresses only.
#[must_use]
pub(super) fn same_coordinator(a: Option<&RemoteEndpoint>, b: Option<&RemoteEndpoint>) -> bool {
    a.map(|a| a.moved_to(Vec::new())) == b.map(|b| b.moved_to(Vec::new()))
}

/// The endpoint a Save writes: the edits of the form on top of what is saved now. With nothing
/// saved now the form is used as it is. `bundle` is the folder of the certificates redeemed in it.
#[must_use]
pub(super) fn endpoint_to_save(
    form: &WorkerItem,
    filled: &WorkerItem,
    saved_now: Option<&RemoteEndpoint>,
    bundle: Option<&Path>,
) -> RemoteEndpoint {
    let mut item = saved_now.map_or_else(
        || form.clone(),
        |current| rebased(form, filled, &to_worker_item(current)),
    );
    if let Some(folder) = bundle {
        item.cert_dir = folder.to_string_lossy().as_ref().into();
    }
    from_worker_item(&item, saved_now)
}

/// One line for the dialog: the first saved address and how many more there are.
pub(super) fn address_summary(endpoint: &RemoteEndpoint) -> String {
    let all = endpoint.endpoint_addresses();
    match all.split_first() {
        None => String::new(),
        Some((first, [])) => first.clone(),
        Some((first, rest)) => format!("{first} (+{} more)", rest.len()),
    }
}

/// Publishes the one remote-availability value (`RemoteWorkerModel.availability`) and the
/// reason text for surfaces that do not probe.
pub(in crate::gui) fn publish_availability(ui: &MainWindow, availability: RemoteAvailability) {
    let model = ui.global::<RemoteWorkerModel>();
    model.set_availability(RemoteAvailabilityItem {
        configured: availability.configured,
        reachable_render_capable: availability.reachable_render_capable,
    });
    model.set_availability_reason(
        availability
            .disabled_reason()
            .unwrap_or_default()
            .into(),
    );
}

/// The availability currently published.
#[must_use]
pub(in crate::gui) fn current_availability(ui: &MainWindow) -> RemoteAvailability {
    let item = ui.global::<RemoteWorkerModel>().get_availability();
    RemoteAvailability {
        configured: item.configured,
        reachable_render_capable: item.reachable_render_capable,
    }
}

/// The largest cadence the dialog offers, as the Slint model holds it.
pub(in crate::gui) fn cadence_bound() -> i32 {
    i32::try_from(pleochroma_net::messages::MAX_STREAM_CADENCE_MS).unwrap_or(i32::MAX)
}

/// Gives the dialog its upper bound for the stream cadence: the one constant of `pleochroma-net`
/// the worker's emitter is tested at.
fn publish_cadence_bound(model: &RemoteWorkerModel<'_>) {
    model.set_max_cadence_ms(cadence_bound());
}

/// Pushes the configured remote endpoint (or its absence) to the "Remote coordinator"
/// form (`RemoteWorkerModel.configured`/`endpoint`), the one remote-availability value and
/// the read-only live transfer shown in the Render & Output tab. Called after startup load
/// and after every save/remove. Reachability is unknown again afterwards (the still export
/// dialog probes every time it opens); the tilt video's "Transfer" default is re-followed by
/// the caller that has the settings (`output_defaults::follow_remote_default_for_tilt`).
pub fn refresh_remote_ui(ui: &MainWindow, remote: Option<&RemoteEndpoint>) {
    let model = ui.global::<RemoteWorkerModel>();
    publish_cadence_bound(&model);
    model.set_configured(remote.is_some());
    model.set_endpoint(to_worker_item(&remote.cloned().unwrap_or_default()));
    model.set_rediscovery_status("".into());
    model.set_connection_test(ConnectionTest::default());
    ui.global::<crate::ExportModel>()
        .set_remote_unavailable_reason("".into());
    model.set_endpoint_name(remote.map_or_default(RemoteEndpoint::display_name).into());
    model.set_endpoint_paired(remote.is_some_and(|r| r.fixed_name));
    model.set_endpoint_address_summary(remote.map_or_default(address_summary).into());
    publish_availability(
        ui,
        if remote.is_some() {
            RemoteAvailability::configured_only()
        } else {
            RemoteAvailability::NONE
        },
    );
    ui.global::<SettingsModel>()
        .set_live_transfer_index(remote.map_or(0, merged_live_transfer_index));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::LiveTransfer;

    /// The dialog's upper bound is the one constant of `pleochroma-net` (the value the
    /// worker's emitter test runs at), and the dialog source writes no number of its own.
    #[test]
    fn the_cadence_dialog_takes_its_upper_bound_from_the_net_constant() {
        assert_eq!(
            u32::try_from(cadence_bound()),
            Ok(pleochroma_net::messages::MAX_STREAM_CADENCE_MS)
        );
        let dialog = include_str!("../../../ui/components/remote_worker_dialog.slint");
        assert!(dialog.contains("maximum: RemoteWorkerModel.max_cadence_ms;"));
        assert!(
            !dialog.contains("5000"),
            "the dialog writes its own upper bound"
        );
    }

    /// The form round-trips every field it shows, including the merged live transfer.
    #[test]
    fn a_form_round_trip_keeps_every_field_and_the_live_transfer() {
        let endpoint = RemoteEndpoint {
            connection: WorkerSettings {
                name: "Coordinator".to_string(),
                address: "coord.lan:7878".to_string(),
                cert_dir: "C:/certs/coord".to_string(),
                transfer_mode: TransferMode::FinalOnly,
                cadence_ms: 750,
                preview_scale: PreviewScale::Custom(40),
            },
            export_transfer: ExportTransfer::FinalPicture,
            live_transfer: LiveTransfer::FinalPicture,
            ..RemoteEndpoint::default()
        };
        let item = to_worker_item(&endpoint);
        assert_eq!(item.export_transfer_index, 1);
        // The final picture is the merged choice `2`.
        assert_eq!(item.transfer_mode_index, 2);
        assert_eq!(from_worker_item(&item, Some(&endpoint)), endpoint);
        // A brand-new endpoint keeps the final picture and starts the stream mode at its
        // default.
        let fresh = from_worker_item(&item, None);
        assert_eq!(fresh.live_transfer, LiveTransfer::FinalPicture);
        assert_eq!(
            fresh.connection.transfer_mode,
            TransferMode::LiveProgressive
        );
    }

    /// A paired endpoint keeps its address list and fixed-name mark when the form is saved
    /// unchanged, and becomes a hand-entered one when the address or folder is edited.
    #[test]
    fn saving_the_form_keeps_a_paired_route_until_the_address_is_edited() {
        let paired = RemoteEndpoint::default().paired(
            "Studio PC",
            vec!["192.168.1.20:7878".to_string(), "10.0.0.5:7878".to_string()],
            7879,
            "C:/certs/studio-pc",
        );
        let mut item = to_worker_item(&paired);
        item.cadence_ms = 900;
        let unchanged = from_worker_item(&item, Some(&paired));
        assert_eq!(unchanged.addresses, paired.addresses);
        assert_eq!(unchanged.enroll_port, 7879);
        assert!(unchanged.fixed_name);
        assert_eq!(unchanged.connection.cadence_ms, 900);

        item.address = "somewhere-else.lan:7878".into();
        let edited = from_worker_item(&item, Some(&paired));
        assert_eq!(edited.addresses, [] as [String; 0]);
        assert_eq!(edited.enroll_port, 0);
        assert!(!edited.fixed_name);
        assert_eq!(
            edited.endpoint_addresses(),
            vec!["somewhere-else.lan:7878".to_string()]
        );

        // A brand-new endpoint has no route to keep.
        assert!(!from_worker_item(&to_worker_item(&paired), None).fixed_name);
    }

    #[test]
    fn the_dialog_summarizes_the_address_list_in_one_line() {
        assert_eq!(address_summary(&RemoteEndpoint::default()), "");
        let one = RemoteEndpoint::default().moved_to(vec!["a:1".to_string()]);
        assert_eq!(address_summary(&one), "a:1");
        let three = RemoteEndpoint::default().moved_to(vec![
            "a:1".to_string(),
            "b:1".to_string(),
            "c:1".to_string(),
        ]);
        assert_eq!(address_summary(&three), "a:1 (+2 more)");
    }

    fn paired() -> RemoteEndpoint {
        RemoteEndpoint::default().paired(
            "Studio PC",
            vec!["192.168.1.20:7878".to_string(), "10.0.0.5:7878".to_string()],
            7879,
            "C:/certs/studio-pc",
        )
    }

    #[test]
    fn a_save_after_the_coordinator_moved_keeps_its_route_and_the_edit() {
        let paired = paired();
        let filled = to_worker_item(&paired);
        let moved = paired.moved_to(vec!["192.168.1.40:7878".to_string()]);

        let mut cadence = filled.clone();
        cadence.cadence_ms = 900;
        let mut expected = moved.clone();
        expected.connection.cadence_ms = 900;
        assert_eq!(
            endpoint_to_save(&cadence, &filled, Some(&moved), None),
            expected
        );

        assert_eq!(
            endpoint_to_save(&filled, &filled, Some(&moved), None),
            moved
        );

        let mut typed = filled.clone();
        typed.address = "typed.lan:7878".into();
        let saved = endpoint_to_save(&typed, &filled, Some(&moved), None);
        assert_eq!(saved.connection.address, "typed.lan:7878");
        assert_eq!(saved.addresses, [] as [String; 0]);
        assert_eq!(saved.enroll_port, 0);
        assert!(!saved.fixed_name);

        let folder = Path::new("C:/certs/v1-new");
        let saved = endpoint_to_save(&filled, &filled, Some(&moved), Some(folder));
        assert_eq!(saved.connection.address, "192.168.1.40:7878");
        assert_eq!(saved.connection.cert_dir, "C:/certs/v1-new");
        assert!(!saved.fixed_name);

        let saved = endpoint_to_save(&cadence, &filled, None, None);
        assert_eq!(saved.connection.address, "192.168.1.20:7878");
        assert_eq!(saved.connection.cadence_ms, 900);
        assert!(!saved.fixed_name);
    }

    fn item(text: [&str; 3], numbers: [i32; 5]) -> WorkerItem {
        WorkerItem {
            name: text[0].into(),
            address: text[1].into(),
            cert_dir: text[2].into(),
            transfer_mode_index: numbers[0],
            cadence_ms: numbers[1],
            preview_scale_index: numbers[2],
            preview_scale_percent: numbers[3],
            export_transfer_index: numbers[4],
        }
    }

    #[test]
    fn every_field_of_the_form_is_rebased_alone() {
        let filled = item(["a", "a:1", "ca"], [0, 500, 2, 50, 0]);
        let current = item(["b", "b:1", "cb"], [1, 600, 1, 60, 1]);
        let edited = item(["c", "c:1", "cc"], [2, 700, 3, 70, 2]);
        assert_eq!(rebased(&filled, &filled, &current), current);
        let edits: [fn(&mut WorkerItem, &WorkerItem); 8] = [
            |form, from| form.name = from.name.clone(),
            |form, from| form.address = from.address.clone(),
            |form, from| form.cert_dir = from.cert_dir.clone(),
            |form, from| form.transfer_mode_index = from.transfer_mode_index,
            |form, from| form.cadence_ms = from.cadence_ms,
            |form, from| form.preview_scale_index = from.preview_scale_index,
            |form, from| form.preview_scale_percent = from.preview_scale_percent,
            |form, from| form.export_transfer_index = from.export_transfer_index,
        ];
        for edit in edits {
            let mut form = filled.clone();
            edit(&mut form, &edited);
            let mut expected = current.clone();
            edit(&mut expected, &edited);
            assert_eq!(rebased(&form, &filled, &current), expected);
        }
        assert_eq!(rebased(&edited, &filled, &current), edited);
    }

    #[test]
    fn an_untouched_form_of_no_coordinator_equals_the_default_endpoint() {
        let shown = to_worker_item(&RemoteEndpoint::default());
        let dialog = pleochroma_cut_test_support::app_source::source(
            "ui/components/remote_worker_dialog.slint",
        );
        let code = pleochroma_rules::flat(&dialog.code_and_strings());
        let (_, open_form) = code
            .split_once("function open_form()")
            .expect("the dialog has open_form");
        let expected = [
            ("name", format!("\"{}\"", shown.name)),
            ("address", format!("\"{}\"", shown.address)),
            ("cert_dir", format!("\"{}\"", shown.cert_dir)),
            ("transfer_mode_index", shown.transfer_mode_index.to_string()),
            ("cadence_ms", shown.cadence_ms.to_string()),
            ("preview_scale_index", shown.preview_scale_index.to_string()),
            (
                "preview_scale_percent",
                shown.preview_scale_percent.to_string(),
            ),
            (
                "export_transfer_index",
                shown.export_transfer_index.to_string(),
            ),
        ];
        for (field, value) in expected {
            let marker = format!(
                "RemoteWorkerModel.configured ? RemoteWorkerModel.endpoint.{field} : "
            );
            let literal = open_form
                .split_once(&marker)
                .and_then(|(_, rest)| rest.split_once(';'))
                .map(|(literal, _)| literal);
            assert_eq!(literal, Some(value.as_str()), "{field}");
        }
        assert_eq!(shown, item(["", "", ""], [0, 500, 2, 50, 0]));
    }

    #[test]
    fn a_moved_coordinator_is_the_same_one() {
        let paired = paired();
        let moved = paired.moved_to(vec!["192.168.1.40:7878".to_string()]);
        let mut other_folder = paired.clone();
        other_folder.connection.cert_dir = "x".to_string();
        let mut other_name = paired.clone();
        other_name.connection.name = "Other".to_string();
        assert!(same_coordinator(None, None));
        assert!(same_coordinator(Some(&paired), Some(&moved)));
        assert!(same_coordinator(Some(&paired), Some(&paired)));
        assert!(!same_coordinator(None, Some(&paired)));
        assert!(!same_coordinator(Some(&paired), None));
        assert!(!same_coordinator(Some(&paired), Some(&other_folder)));
        assert!(!same_coordinator(Some(&paired), Some(&other_name)));
    }

    #[test]
    fn the_panel_names_the_coordinator_as_the_messages_do() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let endpoint = |name: &str| {
                RemoteEndpoint::new(WorkerSettings {
                    name: name.to_owned(),
                    address: "192.168.1.20:7878".to_owned(),
                    ..WorkerSettings::default()
                })
            };
            for (remote, wanted) in [
                (Some(endpoint(" Studio PC ")), "Studio PC"),
                (Some(endpoint("")), "192.168.1.20:7878"),
                (None, ""),
            ] {
                refresh_remote_ui(&ui, remote.as_ref());
                assert_eq!(ui.global::<RemoteWorkerModel>().get_endpoint_name(), wanted);
            }
        });
    }

    /// The two full-data choices set the stream mode and a full-data live transfer.
    #[test]
    fn the_full_data_choices_set_the_stream_mode() {
        let mut endpoint = RemoteEndpoint::default();
        let mut item = to_worker_item(&endpoint);
        assert_eq!(item.transfer_mode_index, 0);
        item.transfer_mode_index = 1;
        endpoint = from_worker_item(&item, Some(&endpoint));
        assert_eq!(endpoint.connection.transfer_mode, TransferMode::FinalOnly);
        assert_eq!(endpoint.live_transfer, LiveTransfer::FullData);
        assert_eq!(to_worker_item(&endpoint).transfer_mode_index, 1);
    }
}
