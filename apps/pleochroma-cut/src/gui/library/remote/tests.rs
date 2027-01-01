//! Tests of the remote library's replies and of what the window says about a mirror sync.

mod wording;

mod choice_tests {
    use super::super::{apply_shape_gear_options, show_remote_options};
    use crate::{LibraryModel, MainWindow, gui::library::diagram_list::choices::Filters};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_net::library::AttributeRangesWire;
    use slint::{ComponentHandle, Model, ModelRc, SharedString};

    fn listed(model: &ModelRc<SharedString>) -> Vec<String> {
        model.iter().map(|text| text.to_string()).collect()
    }

    /// The reply of a damaged remote library does not end the program.
    #[test]
    fn a_bad_reply_of_a_remote_library_keeps_its_shapes_and_gears() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let ranges = AttributeRangesWire {
                ri: (f64::NAN, 1.8),
                lw_ratio: (1.0, 2.0),
                volume: (2.0, 1.0),
                facets: (10, 90),
            };
            let left_out = ["design 9, the volume value".to_owned()];

            for filters in [Filters::Reset, Filters::Kept] {
                library.set_range_notice("".into());
                let _ = show_remote_options(
                    &ui,
                    vec!["Oval".to_owned()],
                    vec!["96".to_owned()],
                    &ranges,
                    &left_out,
                    filters,
                );

                assert_eq!(listed(&library.get_shape_options()), ["All Shapes", "Oval"]);
                assert_eq!(listed(&library.get_gear_options()), ["All Gears", "96"]);
                let notice = library.get_range_notice();
                for sentence in [
                    "Incomplete: 1 damaged row is left out (design 9, the volume value).",
                    "No usable range for Refractive Index, Volume: the old scale stays.",
                ] {
                    assert!(notice.contains(sentence), "{notice}");
                }
            }
        });
    }

    #[test]
    fn a_remote_library_shows_its_choices_from_the_first_entry() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let shapes = ["Oval".to_string()];
            let gears = ["96".to_string()];

            apply_shape_gear_options(&ui, &shapes, &gears);
            assert_eq!(listed(&library.get_shape_options()), ["All Shapes", "Oval"]);
            assert_eq!(listed(&library.get_gear_options()), ["All Gears", "96"]);
            library.set_selected_shape_index(1);
            library.set_selected_gear_index(1);
            let shape_model = library.get_shape_options();
            let gear_model = library.get_gear_options();

            apply_shape_gear_options(&ui, &shapes, &gears);
            assert_eq!(library.get_shape_options(), shape_model);
            assert_eq!(library.get_gear_options(), gear_model);
            assert_eq!(library.get_selected_shape_index(), 0);
            assert_eq!(library.get_selected_gear_index(), 0);

            apply_shape_gear_options(&ui, &[], &[]);
            assert_eq!(listed(&library.get_shape_options()), ["All Shapes"]);
            assert_eq!(listed(&library.get_gear_options()), ["All Gears"]);
            assert_eq!(library.get_selected_shape_index(), 0);
            assert_eq!(library.get_selected_gear_index(), 0);
        });
    }
}

mod switch_tests {
    use super::super::{
        browse_local, is_shown, may_start_sync, remote_choices, remote_filters, retire_source,
        setup_library_source_callbacks, setup_mirror_sync_callbacks,
    };
    use crate::{
        LibraryModel, MainWindow, MessageModel, RemoteWorkerModel,
        bridge::{export_thread::RemoteUnavailable, library::source::LibrarySource},
        gui::{
            library::{
                diagram_list::choices::{self, Filters},
                search::FilterSnapshot,
                status::{self, ListState, StatusOwner},
            },
            window_local,
        },
        harness_support::refuse_next_thread,
        settings::{RemoteEndpoint, SettingsFile, SettingsPersister, WorkerSettings},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_net::library::AttributeRangesWire;
    use pleochroma_vault::db::sqlite::Database;
    use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
    use std::{
        path::Path,
        sync::{Arc, Mutex, PoisonError},
    };

    fn worker(address: &str) -> WorkerSettings {
        WorkerSettings {
            address: address.into(),
            ..WorkerSettings::default()
        }
    }

    fn store(folder: &Path, remote: Option<WorkerSettings>) -> Arc<SettingsPersister> {
        let mut file = SettingsFile::default();
        file.settings.remote = remote.map(RemoteEndpoint::new);
        Arc::new(SettingsPersister::spawn(folder.join("settings.toml"), file))
    }

    struct Wired {
        ui: MainWindow,
        db: Arc<Mutex<Database>>,
        source: Arc<Mutex<LibrarySource>>,
    }

    fn wired(settings: &Arc<SettingsPersister>) -> Wired {
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory library"),
        ));
        let source = Arc::new(Mutex::new(LibrarySource::Local));
        let ui = MainWindow::new().expect("the window is built");
        setup_library_source_callbacks(&ui, &db, &source, settings);
        Wired { ui, db, source }
    }

    fn set_source(source: &Mutex<LibrarySource>, wanted: LibrarySource) {
        *source.lock().unwrap_or_else(PoisonError::into_inner) = wanted;
    }

    #[test]
    fn the_shown_library_is_known_by_its_connection() {
        let w = worker("a.lan:7878");
        let other_address = worker("b.lan:7878");
        let other_port = worker("a.lan:7879");
        let remote = || LibrarySource::Remote(w.clone());
        for (shown, wanted, expected) in [
            (LibrarySource::Local, LibrarySource::Local, true),
            (remote(), remote(), true),
            (remote(), LibrarySource::Remote(other_address), false),
            (remote(), LibrarySource::Remote(other_port), false),
            (LibrarySource::Local, remote(), false),
            (remote(), LibrarySource::Local, false),
        ] {
            let shown = Mutex::new(shown);
            assert_eq!(is_shown(&shown, &wanted), expected, "{wanted:?}");
        }
    }

    #[test]
    fn the_selected_library_pill_changes_nothing() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let w = worker("127.0.0.1:1");
            let settings = store(folder.path(), Some(w.clone()));
            let Wired { ui, source, .. } = wired(&settings);
            let library = ui.global::<LibraryModel>();
            let remote = ui.global::<RemoteWorkerModel>();
            library.set_search_text("oval".into());
            library.set_selected_entry_id(3);
            library.set_source_probe_busy(true);
            let epoch = library.get_source_epoch();
            let probe = library.get_source_probe_request();

            remote.invoke_switch_library_source(-1);
            assert_eq!(library.get_source_epoch(), epoch);
            assert_eq!(library.get_search_text(), "oval");
            assert_eq!(library.get_selected_entry_id(), 3);
            assert!(!library.get_source_probe_busy());
            assert_eq!(library.get_source_probe_request(), probe + 1);
            assert!(!ui.get_toast_visible());

            set_source(&source, LibrarySource::Remote(w));
            remote.invoke_switch_library_source(0);
            assert_eq!(library.get_source_epoch(), epoch);
            assert!(!library.get_source_probe_busy());

            remote.invoke_switch_library_source(-1);
            assert_eq!(library.get_source_epoch(), epoch + 1);
            assert_eq!(library.get_search_text(), "");
            assert_eq!(ui.get_toast_message(), "Switched to the local library.");
            window_local::release_all();
        });
    }

    #[test]
    fn a_remote_library_without_a_coordinator_is_told() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let settings = store(folder.path(), None);
            let Wired { ui, .. } = wired(&settings);
            let library = ui.global::<LibraryModel>();
            let epoch = library.get_source_epoch();
            ui.global::<RemoteWorkerModel>()
                .invoke_switch_library_source(0);
            assert_eq!(
                ui.get_toast_message().as_str(),
                RemoteUnavailable::NoWorkerConfigured.message()
            );
            assert_eq!(library.get_source_epoch(), epoch);
            window_local::release_all();
        });
    }

    #[test]
    fn a_remote_library_has_no_tag_filter() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let library = ui.global::<LibraryModel>();
            library.set_all_tags(ModelRc::new(VecModel::from(vec![SharedString::from(
                "Mine",
            )])));
            library.set_active_tag_filter_name("Mine".into());
            retire_source(&ui);
            assert_eq!(library.get_all_tags().row_count(), 0);
            assert_eq!(library.get_active_tag_filter_name(), "");
            assert_eq!(FilterSnapshot::capture(&ui).tag_filter_name, None);
            window_local::release_all();
        });
    }

    #[test]
    fn entering_the_local_library_retires_the_remote_one() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let settings = store(folder.path(), None);
            let Wired { ui, db, source } = wired(&settings);
            let library = ui.global::<LibraryModel>();
            library.set_total_count(12);
            status::set(&ui, StatusOwner::Detail, "gone");
            status::set_list(&ui, &ListState::Searching);
            retire_source(&ui);
            assert_eq!(library.get_total_count(), -1);
            assert!(!library.get_searching());
            assert_eq!(library.get_list_status(), "");
            assert_eq!(library.get_detail_status(), "");

            set_source(&source, LibrarySource::Remote(worker("a.lan:1")));
            browse_local(&ui, &db, &source);
            assert!(is_shown(&source, &LibrarySource::Local));
            assert!(library.get_searching());
            window_local::release_all();
        });
    }

    #[test]
    fn a_second_sync_is_refused_and_the_first_can_be_cancelled() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let settings = store(folder.path(), Some(worker("127.0.0.1:1")));
            let Wired { ui, db, source } = wired(&settings);
            let remote = ui.global::<RemoteWorkerModel>();
            remote.set_mirror_in_progress(false);
            assert!(may_start_sync(&ui));
            assert!(!ui.get_toast_visible());
            remote.set_mirror_in_progress(true);
            assert!(!may_start_sync(&ui));
            assert_eq!(
                ui.get_toast_message(),
                "The remote library is being copied already."
            );
            assert_eq!(ui.global::<MessageModel>().get_kind(), "info");

            setup_mirror_sync_callbacks(&ui, &db, &source, &settings);
            remote.set_mirror_status_text("12 of 40".into());
            let fault = refuse_next_thread("mirror-sync");
            remote.invoke_start_mirror_sync();
            assert_eq!(remote.get_mirror_status_text(), "12 of 40");
            assert!(!fault.reached());
            assert!(fault.withdraw());
            window_local::release_all();
        });
    }

    #[test]
    fn reload_library_keeps_the_search_and_asks_for_the_list_again() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let settings = store(folder.path(), None);
            let Wired { ui, source, .. } = wired(&settings);
            let library = ui.global::<LibraryModel>();
            let shapes: Vec<SharedString> = vec!["All Shapes".into(), "Oval".into()];
            library.set_shape_options(ModelRc::new(VecModel::from(shapes)));
            library.set_search_text("oval".into());
            library.set_selected_shape_index(1);
            library.set_recent_import_filter(ModelRc::new(VecModel::from(vec![4])));
            let kept = || {
                assert_eq!(library.get_search_text(), "oval");
                assert_eq!(library.get_selected_shape_index(), 1);
                assert_eq!(library.get_recent_import_filter().row_count(), 1);
            };
            let epoch = library.get_source_epoch();
            let request = library.get_local_search_request();

            library.invoke_reload();
            assert_eq!(library.get_local_search_request(), request + 1);
            assert_eq!(library.get_source_epoch(), epoch);
            kept();

            set_source(&source, LibrarySource::Remote(worker("127.0.0.1:1")));
            let options = library.get_filter_options_request();
            let fault = refuse_next_thread("library-request");
            library.invoke_reload();
            assert!(fault.reached());
            assert_eq!(library.get_filter_options_request(), options + 1);
            assert_eq!(library.get_source_epoch(), epoch);
            kept();
            window_local::release_all();
        });
    }

    #[test]
    fn a_remote_reload_keeps_the_chosen_filters_and_a_first_load_opens_them() {
        assert!(matches!(remote_filters(true, false), Filters::Reset));
        for (first_list, keep_filters) in [(true, true), (false, false), (false, true)] {
            assert!(matches!(
                remote_filters(first_list, keep_filters),
                Filters::Kept
            ));
        }
        on_ui_thread(|| {
            let wire = AttributeRangesWire {
                ri: (1.4, 2.4),
                lw_ratio: (0.8, 3.0),
                volume: (0.4, 0.9),
                facets: (8, 120),
            };
            let offered = |shapes: &[&str]| {
                remote_choices(
                    shapes.iter().map(|&shape| shape.to_owned()).collect(),
                    vec!["96".into()],
                    &wire,
                )
            };
            let first = offered(&["Heart", "Oval"]);
            assert!(first.shapes.is_some() && first.gears.is_some());
            assert!(first.tags.is_none() && first.designs.is_none());
            assert!(
                first
                    .ranges
                    .as_ref()
                    .is_some_and(|ranges| ranges.left_out.is_empty())
            );

            let ui = MainWindow::new().expect("the window is built");
            let library = ui.global::<LibraryModel>();
            let shapes: Vec<SharedString> = vec!["All Shapes".into(), "Oval".into()];
            library.set_shape_options(ModelRc::new(VecModel::from(shapes)));
            library.set_selected_shape_index(1);
            library.set_ri_bounds_min(1.5);
            library.set_ri_filter_min(1.6);

            assert!(!choices::show(&ui, &first, Filters::Kept));
            assert_eq!(library.get_selected_shape_index(), 2);
            assert_eq!(library.get_ri_filter_min(), 1.6);
            assert_eq!(library.get_ri_bounds_min(), 1.4);

            assert!(!choices::show(&ui, &first, Filters::Reset));
            assert_eq!(library.get_ri_filter_min(), 1.4);

            assert!(choices::show(&ui, &offered(&["Heart"]), Filters::Kept));
            assert_eq!(library.get_selected_shape_index(), 0);
            assert_eq!(
                ui.get_toast_message(),
                "No design has the shape Oval any more. The Shape filter is off again."
            );
            assert_eq!(ui.global::<MessageModel>().get_kind(), "info");
        });
    }
}

mod filter_reply_tests {
    use std::{cell::RefCell, collections::VecDeque};

    use super::super::{land_filter_options, retire_source};
    use crate::{
        LibraryModel, MainWindow,
        gui::{
            background::Lost,
            library::search::{SearchRequest, bump_search_seq, options_request},
            window_local,
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_library_mirror::{
        Failure, LibraryTransport,
        browse::{self, RemoteFilterOptions},
    };
    use pleochroma_net::{
        client::ClientError,
        library::{AttributeRangesWire, LibraryRequest, LibraryResponse},
    };
    use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

    const LEFT_OUT: &str = "design 5, the volume value";

    /// A transport that answers each request for the options with the next reply of its list.
    struct Replies(RefCell<VecDeque<LibraryResponse>>);

    impl LibraryTransport for Replies {
        type Error = ClientError;

        fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, ClientError> {
            assert_eq!(*req, LibraryRequest::FilterOptions);
            Ok(self.0.borrow_mut().pop_front().expect("a scripted reply"))
        }

        fn failure(_: &ClientError) -> Failure {
            Failure::Request
        }
    }

    fn ranges() -> AttributeRangesWire {
        AttributeRangesWire {
            ri: (1.4, 2.4),
            lw_ratio: (0.8, 3.0),
            volume: (0.4, 0.9),
            facets: (8, 120),
        }
    }

    #[test]
    fn an_incomplete_filter_reply_names_what_is_missing() {
        let transport = Replies(RefCell::new(
            [
                LibraryResponse::IncompleteFilterOptions {
                    shapes: vec!["Oval".into()],
                    gears: vec!["96".into()],
                    ranges: ranges(),
                    left_out: vec![LEFT_OUT.into()],
                },
                LibraryResponse::FilterOptions {
                    shapes: vec!["Oval".into()],
                    gears: vec!["96".into()],
                    ranges: ranges(),
                },
            ]
            .into(),
        ));
        for left_out in [vec![LEFT_OUT.to_owned()], Vec::new()] {
            let options = browse::filter_options(&transport).expect("an answer");
            assert_eq!(options.left_out, left_out);
            assert_eq!(options.shapes, ["Oval"]);
            assert_eq!(options.gears, ["96"]);
        }
    }

    fn offered(shape: &str, left_out: &[&str]) -> RemoteFilterOptions {
        RemoteFilterOptions {
            shapes: vec![shape.to_owned()],
            gears: vec!["96".to_owned()],
            ranges: ranges(),
            left_out: left_out.iter().map(|&text| text.to_owned()).collect(),
        }
    }

    fn listed(model: &ModelRc<SharedString>) -> Vec<String> {
        model.iter().map(|text| text.to_string()).collect()
    }

    /// A window that shows the remote library of epoch 2, with the fourth request for its
    /// options out.
    fn waiting() -> (MainWindow, SearchRequest) {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibraryModel>();
        model.set_source_epoch(2);
        model.set_filter_options_request(4);
        let request = bump_search_seq(&ui);
        (ui, request)
    }

    #[test]
    fn remote_filter_options_land_once_and_only_when_wanted() {
        const NOTICE: &str =
            "Incomplete: 1 damaged row is left out (design 5, the volume value).";
        const NOT_LOADED: &str = "The filter options of the remote library could not be loaded";
        on_ui_thread(|| {
            for (left_out, notice) in [(&[LEFT_OUT][..], NOTICE), (&[], "")] {
                let (ui, request) = waiting();
                let model = ui.global::<LibraryModel>();
                let found = Ok(Ok(offered("Oval", left_out)));
                assert!(land_filter_options(&ui, &request, 4, false, found));
                assert_eq!(listed(&model.get_shape_options()), ["All Shapes", "Oval"]);
                assert_eq!(listed(&model.get_gear_options()), ["All Gears", "96"]);
                assert_eq!(model.get_range_notice().as_str(), notice);
            }

            let (ui, request) = waiting();
            let locked = Ok(Err("locked".to_owned()));
            assert!(land_filter_options(&ui, &request, 4, false, locked));
            assert_eq!(ui.get_toast_message().as_str(), "locked");

            let (ui, request) = waiting();
            assert!(land_filter_options(&ui, &request, 4, false, Err(Lost::Closed)));
            assert_eq!(
                ui.get_toast_message().as_str(),
                Lost::Closed.sentence(NOT_LOADED)
            );
            assert_eq!(ui.get_toast_type().as_str(), "error");

            let (ui, request) = waiting();
            let _newer = bump_search_seq(&ui);
            let found = Ok(Ok(offered("Oval", &[])));
            assert!(!land_filter_options(&ui, &request, 4, false, found));
            let model = ui.global::<LibraryModel>();
            assert_eq!(listed(&model.get_shape_options()), ["All Shapes", "Oval"]);

            let (ui, request) = waiting();
            let model = ui.global::<LibraryModel>();
            let shapes: Vec<SharedString> = vec!["All Shapes".into(), "Oval".into()];
            model.set_shape_options(ModelRc::new(VecModel::from(shapes)));
            model.set_selected_shape_index(1);
            let _newer = bump_search_seq(&ui);
            let found = Ok(Ok(offered("Heart", &[])));
            assert!(land_filter_options(&ui, &request, 4, false, found));
            assert_eq!(model.get_selected_shape_index(), 0);
            assert_eq!(
                ui.get_toast_message().as_str(),
                "No design has the shape Oval any more. The Shape filter is off again."
            );

            for (epoch, options_request) in [(2, 3), (3, 4)] {
                let (ui, request) = waiting();
                let model = ui.global::<LibraryModel>();
                model.set_source_epoch(epoch);
                let found = Ok(Ok(offered("Oval", &[LEFT_OUT])));
                assert!(!land_filter_options(
                    &ui,
                    &request,
                    options_request,
                    false,
                    found
                ));
                // A new window already offers "All Shapes"; a refused reply adds nothing.
                assert_eq!(listed(&model.get_shape_options()), ["All Shapes"]);
                assert_eq!(model.get_range_notice(), "");
                assert_eq!(ui.get_toast_message(), "");
            }
            window_local::release_all();
        });
    }

    #[test]
    fn leaving_a_library_ends_the_request_for_its_options() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let asked = options_request();
            retire_source(&ui);
            assert!(asked.is_cancelled());
            window_local::release_all();
        });
    }
}

mod refusal_tests {
    use super::super::{client_refusal, remote_refusal};
    use crate::bridge::{
        library::client::LibraryClientError,
        remote::remote_render::RemoteError,
    };
    use pleochroma_library_mirror::browse::BrowseError;
    use pleochroma_net::{framing::FramingError, messages::NetError};

    #[test]
    fn a_refusal_of_the_worker_is_not_called_a_lost_connection() {
        const LOST: &str = "Could not reach the remote library: ";
        let word = |error| remote_refusal(&error, client_refusal);
        let io = || RemoteError::Io(std::io::Error::other("no route"));

        let refused = LibraryClientError::WorkerError("this file is 70000000 bytes".into());
        assert_eq!(
            word(BrowseError::Transport(refused)),
            "this file is 70000000 bytes"
        );
        assert_eq!(
            word(BrowseError::Transport(LibraryClientError::Connect(io()))),
            format!("{LOST}{}", io())
        );
        assert_eq!(
            word(BrowseError::Transport(LibraryClientError::NoLibraryCapacity)),
            "Could not reach the remote library: the coordinator shares no design library"
        );
        let dropped =
            LibraryClientError::from(NetError::Framing(FramingError::TruncatedFrame));
        let lost = format!("{LOST}{dropped}");
        assert_eq!(client_refusal(&dropped), lost);
        assert_eq!(word(BrowseError::Transport(dropped)), lost);
        assert_eq!(
            client_refusal(&LibraryClientError::Cancelled),
            "The remote library request was cancelled."
        );

        assert_eq!(
            word(BrowseError::Worker("library database is locked".into())),
            "library database is locked"
        );
        assert_eq!(
            word(BrowseError::NotFound),
            "That design is no longer in the remote library."
        );
        assert_eq!(
            word(BrowseError::NoDesignFile),
            "the design has no design file to open"
        );
        assert_eq!(
            word(BrowseError::Unexpected("Search")),
            "the remote library replied to Search with an unexpected message"
        );
    }
}

mod mirror_tests {
    use super::super::{cancel_mirror, outcome_text, refreshes_list, wrote_designs};
    use crate::{
        MainWindow, RemoteWorkerModel,
        bridge::library::{
            mirror::{MirrorEnd, MirrorHandle, MirrorOutcome},
            source::LibrarySource,
        },
        gui::messages::MessageKind,
        settings::WorkerSettings,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_library_mirror::MirrorCounts;
    use slint::ComponentHandle;

    #[test]
    fn a_lost_connection_is_worded_with_its_counts() {
        let counts = MirrorCounts {
            total_found: 5_000,
            new_count: 990,
            updated_count: 11,
            ..MirrorCounts::default()
        };
        let lost = |not_reached: usize, reason: &str| MirrorOutcome::Interrupted {
            counts,
            not_reached,
            reason: reason.to_owned(),
        };
        assert_eq!(
            outcome_text(&lost(3_999, "framing I/O error: x.")),
            (
                "Mirror stopped: the connection to the coordinator was lost (framing I/O \
                 error: x). 990 new and 11 updated designs were saved. 3999 designs were not \
                 reached; start it again to continue."
                    .to_owned(),
                true,
                MessageKind::Error,
            )
        );
        assert_eq!(
            outcome_text(&lost(1, "x")).0,
            "Mirror stopped: the connection to the coordinator was lost (x). 990 new and 11 \
             updated designs were saved. 1 design was not reached; start it again to continue."
        );

        let completed = |failed: usize| {
            let (_, is_error, kind) = outcome_text(&MirrorOutcome::Completed(MirrorCounts {
                failed,
                ..counts
            }));
            (is_error, kind)
        };
        assert_eq!(completed(0), (false, MessageKind::Success));
        assert_eq!(completed(1), (true, MessageKind::Error));
        let (_, is_error, kind) = outcome_text(&MirrorOutcome::Cancelled(counts));
        assert_eq!((is_error, kind), (false, MessageKind::Info));
        assert_eq!(
            outcome_text(&MirrorOutcome::Failed("x".to_owned())),
            ("Mirror failed: x".to_owned(), true, MessageKind::Error)
        );
    }

    fn end(outcome: MirrorOutcome, written: &[i64]) -> MirrorEnd {
        MirrorEnd {
            outcome,
            written: written.to_vec(),
        }
    }

    #[test]
    fn only_a_sync_that_wrote_designs_refreshes_the_library() {
        let counts = MirrorCounts::default();
        for outcome in [
            MirrorOutcome::Completed(counts),
            MirrorOutcome::Cancelled(counts),
            MirrorOutcome::Interrupted {
                counts,
                not_reached: 9,
                reason: "gone".into(),
            },
            MirrorOutcome::Failed("x".into()),
        ] {
            assert!(!wrote_designs(&end(outcome.clone(), &[])), "{outcome:?}");
            assert!(wrote_designs(&end(outcome.clone(), &[7])), "{outcome:?}");
        }
    }

    #[test]
    fn the_list_is_refreshed_only_for_a_local_library_that_got_designs() {
        let remote = LibrarySource::Remote(WorkerSettings::default());
        let local = LibrarySource::Local;
        let completed = || MirrorOutcome::Completed(MirrorCounts::default());
        let cancelled = MirrorOutcome::Cancelled(MirrorCounts::default());
        let failed = MirrorOutcome::Failed("x".into());
        for (ended, shown, expected) in [
            (end(completed(), &[1]), &local, true),
            (end(cancelled, &[1, 2]), &local, true),
            (end(completed(), &[]), &local, false),
            (end(failed, &[]), &local, false),
            (end(completed(), &[1]), &remote, false),
        ] {
            assert_eq!(refreshes_list(&ended, shown), expected, "{ended:?}");
        }
    }

    #[test]
    fn cancel_is_answered_at_once() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<RemoteWorkerModel>();
            let show = |running: bool| {
                model.set_mirror_in_progress(running);
                model.set_mirror_status_text("1/5 -- x".into());
            };

            let running = MirrorHandle::new();
            show(true);
            cancel_mirror(&ui, Some(&running));
            assert_eq!(model.get_mirror_status_text(), "Stopping...");
            assert!(running.is_cancelled());

            let finished = MirrorHandle::new();
            show(false);
            cancel_mirror(&ui, Some(&finished));
            assert_eq!(model.get_mirror_status_text(), "1/5 -- x");
            assert!(finished.is_cancelled());

            show(true);
            cancel_mirror(&ui, None);
            assert_eq!(model.get_mirror_status_text(), "1/5 -- x");
        });
    }
}
