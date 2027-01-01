//! Opening a command's window: the request, the worker that reads the stone and the first stone
//! back on the UI thread.

use crate::gui::messages::MessageKind;
use std::sync::{Arc, atomic::Ordering};

use super::{
    opening::run_open,
    types::{
        BUSY_TEXT, CONCAVE_TIER_TEXT, Command, Found, NO_TIER_TEXT, OpenResult, Outcome,
        STALE_TEXT, STATUS_OPENING, STATUS_REFUSED, UNREADABLE_TEXT, Verdict,
    },
    window::{
        BaseKey, OpenDesign, SERIAL, SESSION, Services, Session, base_key, cached_base,
        close_session, design_is, gravity_of, held_masts, keep_base, material_of, open_design,
        push_outcome, services, strings,
    },
};
use crate::{
    EditorModel, MainWindow, PathBuilderModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Lost, run_in_background},
        commands::PANE_3D,
        editor::stone_preview::{self, PreviewRequest},
        show_toast,
    },
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{HistoryDesignId, stone_preview::PreviewOwner};
use slint::ComponentHandle;

/// What a request to open a window carries to its continuation.
#[derive(Clone)]
pub(super) struct OpenRequest {
    pub(super) command: Command,
    pub(super) tier: usize,
    pub(super) design_id: HistoryDesignId,
}

/// The flat tier of the table row `tier`, or the sentence that says why Split and Merge cannot
/// act on that row.
pub(super) fn builder_row(design: &Design, tier: i32) -> Result<usize, &'static str> {
    let flat = design.tiers.len();
    match usize::try_from(tier) {
        Ok(row) if row < flat => Ok(row),
        Ok(row) if row < flat + design.concave_tiers.len() => Err(CONCAVE_TIER_TEXT),
        _ => Err(NO_TIER_TEXT),
    }
}

/// Shows the window of `command` while the stone is read, with the picture brought up for the
/// visit (only the one-pane layout acts on that).
pub(super) fn show_opening(ui: &MainWindow, command: Command) {
    let model = ui.global::<PathBuilderModel>();
    model.set_builder_kind(command.code());
    model.set_builder_status(STATUS_OPENING);
    model.set_builder_title(command.title(None).as_str().into());
    ui.global::<EditorModel>().invoke_request_pane_temporary(PANE_3D);
}

/// Shows the window of `command` with the reason why its stone cannot be cut.
fn show_refusal(ui: &MainWindow, command: Command, sentence: &str) {
    let model = ui.global::<PathBuilderModel>();
    model.set_builder_kind(command.code());
    model.set_builder_status(STATUS_REFUSED);
    model.set_builder_title(command.title(None).as_str().into());
    model.set_builder_refusal(sentence.into());
}

/// Opens `command`'s window for the tier row `tier` (-1 for the Add menu's commands).
pub(super) fn start_open(ui: &MainWindow, command: Command, tier: i32) {
    let Some(services) = services() else {
        return;
    };
    close_session(ui, true);
    let Some(OpenDesign {
        design,
        generation,
        id,
    }) = open_design(&services)
    else {
        show_toast(ui, BUSY_TEXT, MessageKind::Info);
        return;
    };
    let tier = if command.needs_tier() {
        match builder_row(&design, tier) {
            Ok(row) => row,
            Err(sentence) => {
                show_toast(ui, sentence, MessageKind::Info);
                return;
            }
        }
    } else {
        0
    };
    show_opening(ui, command);
    let request = OpenRequest {
        command,
        tier,
        design_id: id,
    };
    let serial = SERIAL.fetch_add(1, Ordering::SeqCst) + 1;
    let masts = held_masts(&services, generation, &design);
    let material = match material_of(&design, &RenderContext::custom_catalog(&services.render_ctx), masts.as_deref()) {
        Ok(material) => material,
        Err(sentence) => {
            refuse_material(ui, &request, &sentence);
            return;
        }
    };
    let key = base_key(&services, generation, &material);
    let cached = cached_base(key.as_ref());
    let gravity = gravity_of(&services, &design);
    run_in_background(
        "manual-paths-open",
        ui,
        move || run_open(&design, &material, gravity, cached, command, tier),
        move |ui, answer| match open_answer(SERIAL.load(Ordering::SeqCst), serial, answer) {
            OpenAnswer::Stale => {}
            OpenAnswer::Lost(sentence) => {
                close_session(ui, false);
                show_toast(ui, &sentence, MessageKind::Error);
            }
            OpenAnswer::Ready(result) => finish_open(ui, request, key.as_ref(), result),
        },
    );
}

/// Refuses the window because the design's material cannot be resolved (B3 lead rule: no
/// silent fallback to another material).
pub(super) fn refuse_material(ui: &MainWindow, request: &OpenRequest, sentence: &str) {
    close_session(ui, false);
    show_refusal(ui, request.command, sentence);
}

/// Whether the design is still the one the window was made for; says so and closes if not.
pub(super) fn design_unchanged(
    ui: &MainWindow,
    services: &Services,
    id: &HistoryDesignId,
) -> bool {
    let same = design_is(services, id);
    if !same {
        close_session(ui, true);
        show_toast(ui, STALE_TEXT, MessageKind::Info);
    }
    same
}

pub(super) enum OpenAnswer {
    Stale,
    Lost(String),
    Ready(OpenResult),
}

pub(super) fn open_answer(newest: u64, serial: u64, answer: Result<OpenResult, Lost>) -> OpenAnswer {
    if newest != serial {
        return OpenAnswer::Stale;
    }
    match answer {
        Ok(result) => OpenAnswer::Ready(result),
        Err(lost) => OpenAnswer::Lost(lost.sentence("The command could not start")),
    }
}

/// A worker's first stone, back on the UI thread.
pub(super) fn finish_open(
    ui: &MainWindow,
    request: OpenRequest,
    key: Option<&BaseKey>,
    result: OpenResult,
) {
    let Some(services) = services() else {
        return;
    };
    if !design_unchanged(ui, &services, &request.design_id) {
        return;
    }
    let OpenResult::Opened(found) = result else {
        close_session(ui, false);
        show_refusal(ui, request.command, UNREADABLE_TEXT);
        return;
    };
    let Found {
        base,
        opened,
        outcome,
    } = *found;
    keep_base(key, &base);
    let model = ui.global::<PathBuilderModel>();
    model.set_builder_title(opened.statics.title.as_str().into());
    model.set_builder_intro(opened.statics.intro.as_str().into());
    model.set_builder_partners(strings(&opened.statics.partners));
    model.set_builder_teeth(opened.inputs.teeth);
    model.set_builder_partner(0);
    push_outcome(&model, &outcome);
    let mut session = Session {
        command: request.command,
        tier: request.tier,
        design_id: request.design_id,
        base,
        choices: Arc::new(opened.choices),
        shown: outcome.inputs.clone(),
        ready: None,
        wants_apply: None,
        worker: None,
    };
    install_verdict(ui, &mut session, outcome);
    SESSION.set(Some(session));
}

/// Keeps the stone of `outcome` in `session` and shows or takes off its preview.
pub(super) fn install_verdict(ui: &MainWindow, session: &mut Session, outcome: Outcome) {
    match outcome.verdict {
        Verdict::Ready(ready) => {
            // The service says itself why it shows nothing.
            let _ = stone_preview::show(
                ui,
                PreviewRequest {
                    owner: PreviewOwner::TierCommand,
                    design: ready.design.clone(),
                    reveal: false,
                },
            );
            session.ready = Some((outcome.inputs, *ready));
        }
        Verdict::Refused(_) => {
            // Cleared first: a preview ended by the window itself is not a lost one.
            session.ready = None;
            stone_preview::end(ui, &PreviewOwner::TierCommand);
        }
    }
}
