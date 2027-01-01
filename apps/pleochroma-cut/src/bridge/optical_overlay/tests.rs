use super::*;
use crate::{GuideModel, bridge::render_thread::PlanesOwner};
use pleochroma::optics::{materials::GemMaterial, raytracer::LightingPreset};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use std::{cell::RefCell, rc::Rc};

mod line;

fn window_context() -> RenderContext {
    RenderContext {
        planes_owner: PlanesOwner::Editor { generation: 1 },
        ..RenderContext::default()
    }
}

/// A failed pass is remembered with its reason (shown in place of the scene's limitations)
/// until the next request or a reset drops it.
#[test]
fn a_failed_pass_is_remembered_with_its_reason_until_the_next_request() {
    let mut c = Controller::new();
    record_failure(
        &mut c,
        &pleochroma::color::metrics::OpticalImageError::InvalidInput,
    );
    let text = c.failure.as_deref().expect("a failure");
    assert!(text.starts_with("Diagnostic Pass: "), "{text}");
    c.reset();
    assert_eq!(c.failure, None, "a reset drops the failure");
}

/// The desktop's capture words what the pass leaves out as the
/// browser does: a scattering stone without emission names only scattering. Fails when the
/// desktop keeps its own notices, which also named a glow under the stone's own emission.
#[test]
fn a_scattering_stone_names_only_scattering() {
    let mut milky = pleochroma::optics::materials::GemMaterial::sapphire();
    milky.scattering_sigma_s = 0.5;
    let mut ctx = RenderContext {
        material_override: Some(milky),
        ..RenderContext::default()
    };
    let text = OpticalSnapshot::capture(&mut ctx)
        .expect("a scene")
        .limitations;
    assert!(text.contains("Scattering is not included."), "{text}");
    assert!(!text.contains("its own emission"), "{text}");
}

/// The one-pixel map the hover and painting tests use.
fn one_pixel() -> OpticalImage {
    let pixel = pleochroma::color::metrics::OpticalPixel {
        hits: 1,
        ..Default::default()
    };
    OpticalImage {
        width: 1,
        height: 1,
        samples: 1,
        fire_computed: false,
        scint_computed: false,
        energy_computed: true,
        origin: [0, 0],
        pixels: vec![pixel],
        total: pixel,
    }
}

/// Two pixels side by side: the left one all windowing, the right one all brilliance.
fn two_pixels() -> OpticalImage {
    let pixel = |classes| pleochroma::color::metrics::OpticalPixel {
        hits: 1,
        classes,
        ..Default::default()
    };
    let (left, right) = (pixel([1, 0, 0, 0]), pixel([0, 0, 1, 0]));
    OpticalImage {
        width: 2,
        height: 1,
        samples: 1,
        fire_computed: false,
        scint_computed: false,
        energy_computed: false,
        origin: [0, 0],
        pixels: vec![left, right],
        total: left,
    }
}

/// The pointer read-out takes `u` as across and `v` as down, and is silent without a map and
/// outside of it.
#[test]
fn the_pointer_reads_the_pixel_under_it() {
    const LEFT: &str = "W 100.0% \u{b7} E 0.0% \u{b7} B 0.0%";
    const RIGHT: &str = "W 0.0% \u{b7} E 0.0% \u{b7} B 100.0%";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        // Without a controller nothing is stored.
        seed_map(&ctx, two_pixels());
        setup(&ui, &ctx);
        let optical = ui.global::<OpticalModel>();
        let read = |u: f32| {
            optical.invoke_hover(u, 0.5);
            optical.get_hover_text().to_string()
        };
        optical.set_ready(true);
        assert_eq!(read(0.25), "", "no map");

        seed_map(&ctx, two_pixels());
        let left = read(0.25);
        assert!(left.starts_with(LEFT), "{left}");
        let right = read(0.75);
        assert!(right.starts_with(RIGHT), "{right}");
        assert_eq!(read(1.5), "", "outside");

        let kept = read(0.25);
        optical.set_ready(false);
        assert_eq!(read(0.75), kept, "a map that is not ready is not read");
        crate::gui::window_local::release_all();
    });
}

/// The hover read-out names facets and concave tool surfaces of the traced scene
/// through the shared rule; without a scene the facets are numbered only. Fails when the
/// desktop hands the rule the wrong names or plane count.
#[test]
fn the_hover_read_out_names_facets_and_tool_surfaces_of_its_scene() {
    use pleochroma::color::metrics::{ExtinctionReason, OpticalPixel, RayDetail};
    let mut ctx = RenderContext::default();
    let mut scene = OpticalSnapshot::capture(&mut ctx).expect("a scene");
    let pixel = OpticalPixel {
        hits: 1,
        classes: [0, 0, 1, 0],
        centre: RayDetail {
            entry_facet: Some(0),
            exit_facet: Some(scene.stone.planes.len()),
            bounces: 2,
            reason: ExtinctionReason::BounceBudget,
        },
        ..OpticalPixel::default()
    };
    let map = OpticalImage {
        pixels: vec![pixel],
        total: pixel,
        ..one_pixel()
    };
    let unnamed = hover_read_out(&map, Some(&scene), 0.5, 0.5);
    assert!(
        unnamed.contains("Facet 1 (Tier Label Unavailable) (Center Ray)"),
        "{unnamed}"
    );
    assert!(
        unnamed.contains("Exit Concave Tool Surface 1 (Tier Label Unavailable)"),
        "{unnamed}"
    );
    scene.labels = Some(Arc::new(vec!["Table".to_owned()]));
    let named = hover_read_out(&map, Some(&scene), 0.5, 0.5);
    assert!(named.contains("Table (Center Ray)"), "{named}");
    let bare = hover_read_out(&map, None, 0.5, 0.5);
    assert!(bare.contains("Facet 1 (Center Ray)"), "{bare}");
}

/// A controller that asked, as request 2, for a 321 by 163 frame of generation 4.
fn asked() -> Controller {
    let mut ctx = RenderContext::default();
    let scene = Arc::new(OpticalSnapshot::capture(&mut ctx).expect("a scene"));
    let mut controller = Controller::new();
    controller.serial = 2;
    controller.requested = Some(Requested {
        scene,
        stamp: frame(4, 321, 163),
        channels: Channels::default(),
    });
    controller
}

const fn frame(generation: u64, width: u32, height: u32) -> Displayed {
    Displayed {
        generation,
        width,
        height,
    }
}

/// The worker's answer to request `serial`: a refined pass of 8 hits, 1 windowed, 3 extinct
/// and 4 brilliant.
fn answer(serial: u64) -> worker::Completed {
    let pixel = pleochroma::color::metrics::OpticalPixel {
        hits: 8,
        classes: [1, 3, 4, 0],
        // 8 hits: a quarter of the light returned through the stone, an eighth as glare.
        energy_brilliance: 2.0,
        energy_glare: 1.0,
        ..Default::default()
    };
    worker::Completed {
        serial,
        result: Ok(Arc::new(OpticalImage {
            width: 320,
            height: 162,
            samples: 4,
            fire_computed: false,
            scint_computed: false,
            energy_computed: true,
            origin: [0, 0],
            pixels: vec![pixel],
            total: pixel,
        })),
        refined: true,
    }
}

/// What the controller traces from request `serial`'s answer over the frame `shown`.
fn taken(serial: u64, shown: Displayed, generation: u64) -> Option<TracedMap> {
    let mut controller = asked();
    controller.displayed = Some(shown);
    controller.worker.hand(answer(serial));
    assert_eq!(take_pass(&mut controller, shown, generation), None);
    controller.traced
}

/// The answer of the current request over its own nonsquare frame is traced with the exact
/// shares and pass line, also under a newer generation of the same input. A failed one is
/// returned as its text.
#[test]
fn the_controller_takes_a_matching_answer_with_its_exact_shares() {
    for generation in [4, 5] {
        let shown = frame(generation, 321, 163);
        let map = taken(2, shown, generation).expect("a traced map");
        assert_eq!(
            summary_text(&map.map, false),
            "Visible-Area Shares: W\u{a0}12.5% \u{b7} E\u{a0}37.5% \u{b7} B\u{a0}50.0% \
             \u{b7} Unknown\u{a0}0.0% \u{b7} Brilliance\u{a0}Energy\u{a0}25.0% \
             \u{b7} Glare\u{a0}Energy\u{a0}12.5%"
        );
        assert!(map.refined);
        assert_eq!(map.serial, 2);
        assert_eq!(pass_detail(&map.map), "320 x 162 - 4 Samples/Pixel");
        assert_eq!(map.beauty, frame(4, 321, 163));
    }
    let mut c = asked();
    let shown = frame(4, 321, 163);
    c.displayed = Some(shown);
    c.worker.hand(worker::Completed {
        serial: 2,
        result: Err("Resource Limit".to_owned()),
        refined: false,
    });
    assert_eq!(
        take_pass(&mut c, shown, 4).as_deref(),
        Some("Resource Limit")
    );
    assert!(c.traced.is_none());
}

/// An answer of an older request, or one over a frame of another size or of a generation that
/// is no longer current, traces nothing.
#[test]
fn the_controller_refuses_a_stale_serial_and_a_changed_display_size() {
    assert!(taken(1, frame(4, 321, 163), 4).is_none(), "stale serial");
    assert!(taken(2, frame(4, 320, 163), 4).is_none(), "changed width");
    assert!(taken(2, frame(4, 321, 200), 4).is_none(), "changed height");
    assert!(taken(2, frame(3, 321, 163), 4).is_none(), "old frame");
}

#[test]
fn a_refused_map_is_not_asked_for_again_until_the_input_changes() {
    let mut ctx = RenderContext::default();
    let scene = Arc::new(OpticalSnapshot::capture(&mut ctx).expect("a scene"));
    let mut c = Controller::new();
    let at = frame(1, 16, 12);
    let plain = Channels::default();

    c.settled = Instant::now() + Duration::from_secs(3600);
    c.failure = Some("old".to_owned());
    assert_eq!(
        request_if_needed(&mut c, &scene, at, plain),
        Asked::Settling
    );
    assert!(c.failure.is_none());
    assert!(c.requested.is_none());

    c.settled = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .expect("the clock has run a second");
    let fault = crate::harness_support::refuse_next_thread("optical-map");
    assert_eq!(request_if_needed(&mut c, &scene, at, plain), Asked::Refused);
    assert!(fault.reached());
    let failure = c.failure.clone().expect("the refusal is kept");
    assert!(
        failure.starts_with("The diagnostic map could not be traced: "),
        "{failure}"
    );
    assert!(c.requested.is_some());

    let serial = c.serial;
    assert_eq!(request_if_needed(&mut c, &scene, at, plain), Asked::Current);
    assert_eq!(c.failure.as_deref(), Some(failure.as_str()));
    assert_eq!(c.serial, serial);

    ctx.exposure *= 2.0;
    let again = Arc::new(OpticalSnapshot::capture(&mut ctx).expect("a scene"));
    assert_eq!(request_if_needed(&mut c, &again, at, plain), Asked::Current);
    let kept = c.requested.as_ref().expect("a request");
    assert!(Arc::ptr_eq(&kept.scene, &again));

    c.reset();
    assert_eq!(request_if_needed(&mut c, &again, at, plain), Asked::Sent);
    assert!(c.failure.is_none());
    assert!(c.traced.is_none());
    assert!(c.paint_failure.is_none());

    let fire = Channels {
        fire: true,
        ..plain
    };
    let both = Channels {
        fire: true,
        scintillation: true,
    };
    let larger = frame(1, 20, 16);
    for (shown, channels) in [
        (frame(1, 20, 12), plain),
        (larger, plain),
        (larger, fire),
        (larger, both),
    ] {
        assert_eq!(
            request_if_needed(&mut c, &again, shown, channels),
            Asked::Sent
        );
        assert!(c.traced.is_none());
        assert!(c.paint_failure.is_none());
    }
    assert_eq!(
        request_if_needed(&mut c, &again, larger, plain),
        Asked::Current
    );
}

/// Lets the next beat of `c` see a settled input on a 16 by 12 frame of the current scene.
fn shown(c: &mut Controller, ctx: &Mutex<RenderContext>) {
    let generation = RenderContext::lock(ctx).scene_generation();
    c.displayed = Some(frame(generation, 16, 12));
    c.settled = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .expect("the clock has run a second");
}

#[test]
fn a_failure_stays_unavailable_after_a_new_picture_of_the_same_scene() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let optical = ui.global::<OpticalModel>();
        optical.set_enabled(true);
        ui.global::<SolidPreviewModel>().set_view_mode(1);
        let unavailable = || {
            assert_eq!(optical.get_status().as_str(), "Unavailable");
            assert!(!optical.get_ready());
        };
        let refused = || {
            unavailable();
            let reason = optical.get_limitations();
            assert!(
                reason.starts_with("The diagnostic map could not be traced: "),
                "{reason}"
            );
        };

        let mut c = Controller::new();
        let fault = crate::harness_support::refuse_next_thread("optical-map");
        shown(&mut c, &ctx);
        tick_controller(&ui, &mut c, &ctx);
        assert!(fault.reached());
        refused();
        RenderContext::lock(&ctx).exposure *= 2.0;
        shown(&mut c, &ctx);
        tick_controller(&ui, &mut c, &ctx);
        refused();

        let mut c = Controller::new();
        shown(&mut c, &ctx);
        let stamp = c.displayed.expect("a frame");
        let scene = Arc::new(
            OpticalSnapshot::capture(&mut RenderContext::lock(&ctx)).expect("a scene"),
        );
        c.serial = 1;
        c.requested = Some(Requested {
            scene,
            stamp,
            channels: Channels::default(),
        });
        c.traced = Some(TracedMap {
            map: Arc::new(one_pixel()),
            refined: false,
            beauty: stamp,
            serial: 1,
        });
        c.worker.hand(worker::Completed {
            serial: 1,
            result: Err("Resource Limit".to_owned()),
            refined: true,
        });
        for _ in 0..2 {
            tick_controller(&ui, &mut c, &ctx);
            unavailable();
            assert_eq!(
                optical.get_limitations().as_str(),
                "Diagnostic Pass: Resource Limit"
            );
        }
    });
}

#[test]
fn an_opacity_step_keeps_the_old_map_until_the_new_one_is_painted() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        let traced = || TracedMap {
            map: Arc::new(one_pixel()),
            refined: false,
            beauty: frame(1, 1, 1),
            serial: 1,
        };
        let opacity = |c: &Controller| c.shown.map(|key| key.style.opacity.to_bits());
        let mut c = Controller::new();
        c.traced = Some(traced());

        assert_eq!(show_map(&ui, &mut c), Ok(()));
        assert!(!optical.get_ready());
        c.painter.settle();
        assert_eq!(show_map(&ui, &mut c), Ok(()));
        assert!(optical.get_ready());
        assert_eq!(
            optical.get_status().as_str(),
            "Draft / Refining - 1 x 1 - 1 Samples/Pixel"
        );
        c.style.opacity = 0.9;
        assert_eq!(show_map(&ui, &mut c), Ok(()));
        assert!(optical.get_ready());
        assert_eq!(opacity(&c), Some(0.45_f32.to_bits()));
        c.painter.settle();
        assert_eq!(show_map(&ui, &mut c), Ok(()));
        assert_eq!(opacity(&c), Some(0.9_f32.to_bits()));
        clear(&ui, &mut c, Status::Updating, "");
        assert_eq!(show_map(&ui, &mut c), Ok(()));
        assert!(optical.get_ready());

        let mut empty = Controller::new();
        assert_eq!(show_map(&ui, &mut empty), Ok(()));

        let mut refused = Controller::new();
        refused.traced = Some(traced());
        let fault = crate::harness_support::refuse_next_thread("optical-paint");
        let text = show_map(&ui, &mut refused).expect_err("the thread is refused");
        assert!(fault.reached());
        assert!(
            text.starts_with("The diagnostic picture could not be painted: "),
            "{text}"
        );
        assert!(refused.traced.is_some());
    });
}

/// The controller lives in the window's render context, which the render
/// thread shares, so the controller and its handle must be `Send` (and the handle `Sync`). A field
/// that is not (an `Rc`, a `RefCell` borrowed across threads) fails to compile here.
#[test]
fn the_controller_and_its_handle_cross_threads() {
    fn send<T: Send>() {}
    fn send_sync<T: Send + Sync>() {}
    send::<Controller>();
    send_sync::<OverlayHandle>();
    send::<OverlayState>();
}

/// The facet names registered in one window are never read by another,
/// even when both windows hold the very same geometry, which a thread-local record shared by
/// every window of the thread would not keep apart.
#[test]
fn two_windows_keep_separate_facet_names() {
    let mut first = window_context();
    let mut second = window_context();
    second.active_planes = Arc::clone(&first.active_planes);
    second.active_tools = Arc::clone(&first.active_tools);
    let names = Arc::new(vec!["a".to_string()]);
    labels::facet_labels(&mut first, 1, Arc::clone(&names));
    let seen = labels::captured_labels(&first).expect("the names of the first window");
    assert!(Arc::ptr_eq(&seen, &names));
    assert!(
        labels::captured_labels(&second).is_none(),
        "the second window registered none"
    );
}

/// Names registered for a stone stay while it is the same stone with the same geometry.
#[test]
fn the_facet_names_survive_an_edit_that_moves_no_plane() {
    let mut ctx = window_context();
    let names = Arc::new(vec!["Table".to_string()]);
    labels::facet_labels(&mut ctx, 1, Arc::clone(&names));
    ctx.restamp_editor_generation(2);
    let seen = labels::captured_labels(&ctx).expect("the names survive the re-stamp");
    assert!(Arc::ptr_eq(&seen, &names));
    labels::facet_labels(&mut ctx, 1, Arc::new(vec!["Other".to_string()]));
    let seen = labels::captured_labels(&ctx).expect("a late registration is refused");
    assert!(Arc::ptr_eq(&seen, &names));
    ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
    assert!(labels::captured_labels(&ctx).is_none());
    ctx.planes_owner = PlanesOwner::Editor { generation: 2 };
    ctx.active_planes = Arc::new(ctx.active_planes.as_ref().clone());
    assert!(labels::captured_labels(&ctx).is_none());
}

/// Every window has its own controller; a frame stamp recorded for one
/// window changes nothing of the other.
#[test]
fn two_windows_keep_separate_overlay_controllers() {
    let first = window_context();
    let second = window_context();
    let (a, b) = (first.optical_overlay.handle, second.optical_overlay.handle);
    assert!(!Arc::ptr_eq(&a.0, &b.0), "one controller per window");
    *a.lock() = Some(Controller::new());
    *b.lock() = Some(Controller::new());
    let stamp = |generation| Displayed {
        generation,
        width: 640,
        height: 480,
    };
    let note = |handle: &OverlayHandle, stamp| {
        handle
            .lock()
            .as_mut()
            .is_some_and(|c| record_displayed(&mut c.displayed, stamp))
    };
    assert!(note(&a, stamp(1)));
    assert!(!note(&a, stamp(1)), "the same stamp is no change");
    assert!(note(&b, stamp(7)), "the other window had no stamp");
    assert_eq!(a.lock().as_ref().and_then(|c| c.displayed), Some(stamp(1)));
    assert_eq!(b.lock().as_ref().and_then(|c| c.displayed), Some(stamp(7)));
}

/// A beat that finds its window gone drops the controller (its worker
/// closes with it) and tells the timer to stop; a window that never set up has nothing to drop.
#[test]
fn a_beat_without_a_window_drops_the_controller_and_stops_the_timer() {
    let ctx = Arc::new(Mutex::new(window_context()));
    let handle = RenderContext::lock(&ctx).optical_overlay.handle.clone();
    *handle.lock() = Some(Controller::new());
    assert_eq!(beat(None, &handle, &ctx), Beat::Stop);
    assert!(handle.lock().is_none(), "the controller is gone");
    assert_eq!(beat(None, &handle, &ctx), Beat::Stop, "and stays gone");
}

#[test]
fn the_stone_of_a_generation_is_captured_once_and_kept_while_it_is_the_same() {
    let mut c = Controller::new();
    let mut ctx = RenderContext::default();
    let a = current_stone(&mut c, &ctx, 1).expect("a stone");
    ctx.material_override = Some(GemMaterial::sapphire());
    let kept = current_stone(&mut c, &ctx, 1).expect("a stone");
    assert!(Arc::ptr_eq(&a, &kept), "the same generation is not captured again");
    let b = current_stone(&mut c, &ctx, 2).expect("a stone");
    assert!(!Arc::ptr_eq(&a, &b));
    assert!(!a.same_stone(&b));
    ctx.exposure *= 2.0;
    let same = current_stone(&mut c, &ctx, 3).expect("a stone");
    assert!(Arc::ptr_eq(&b, &same), "the same stone keeps its handle");
    ctx.active_planes = Arc::new(Vec::new());
    for _ in 0..2 {
        let refused = current_stone(&mut c, &ctx, 4).err();
        assert_eq!(refused.as_deref(), Some(NOTE_NO_STONE));
    }
    let mut ctx = RenderContext {
        material_name: "No Such Stone".to_owned(),
        ..RenderContext::default()
    };
    let refused = current_scene(&mut c, &mut ctx, 5).err();
    assert_eq!(refused.as_deref(), Some("Material cannot be resolved"));
}

#[test]
fn a_stale_trace_has_no_stone_to_look_at() {
    let mut c = Controller::new();
    let ctx = RenderContext::default();
    let stale = stone_now(&mut c, &ctx, 1, true).err();
    assert_eq!(
        stale.as_deref(),
        Some("There is no solved stone to look at. Solve the design first.")
    );
    assert!(c.stone.is_none(), "nothing is captured");
    assert!(stone_now(&mut c, &ctx, 1, false).is_ok());
    assert!(matches!(c.stone, Some((1, Ok(_)))));
}

#[test]
fn the_beat_rests_only_when_nothing_is_shown_and_no_look_runs() {
    assert_eq!(after_beat(false, false), Beat::Rest);
    assert_eq!(after_beat(false, true), Beat::Continue);
    assert_eq!(after_beat(true, false), Beat::Continue);
    assert_eq!(after_beat(true, true), Beat::Continue);
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        assert_eq!(tick(&ui, &OverlayHandle::default(), &ctx), Beat::Rest);
    });
}

#[test]
fn another_invalidate_handler_does_not_end_the_beat() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &ctx);
        ui.global::<SolidPreviewModel>().set_view_mode(1);
        let optical = ui.global::<OpticalModel>();
        optical.set_enabled(true);
        pump(50);
        pump(50);
        optical.on_invalidate(|| {});
        let generation = {
            let mut ctx = RenderContext::lock(&ctx);
            ctx.lighting_preset = LightingPreset::Aset;
            ctx.scene_generation()
        };
        displayed(&ui, &ctx, generation, 16, 12);
        pump(50);
        assert!(beat_runs());
        assert_eq!(optical.get_status().as_str(), "Unavailable", "a beat has run");
        setup(&ui, &ctx);
        pump(50);
        assert!(beat_runs());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn switching_the_diagnostics_on_reports_it_to_an_open_lesson() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &ctx);
        let guide = ui.global::<GuideModel>();
        guide.set_open(true);
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&seen);
        guide.on_event(move |name| sink.borrow_mut().push(name.to_string()));
        let optical = ui.global::<OpticalModel>();
        let wanted = [viewing_events::OPTICAL_DIAGNOSTICS_ENABLED];
        optical.set_enabled(true);
        pump(0);
        assert_eq!(*seen.borrow(), wanted);
        optical.set_enabled(false);
        pump(0);
        guide.set_open(false);
        optical.set_enabled(true);
        pump(0);
        assert_eq!(*seen.borrow(), wanted);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_beat_ends_with_its_window_and_keeps_no_scene_alive() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &ctx);
        let scene = Arc::downgrade(&ctx);
        drop(ui);
        drop(ctx);
        assert!(scene.upgrade().is_none());
        assert!(beat_runs());
        pump(50);
        assert!(!beat_runs());
        crate::gui::window_local::release_all();
    });
}
