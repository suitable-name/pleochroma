//! The Color Pattern window on one session, without threads, for the unit tests of this folder.

use super::{
    actions,
    colors::SolveWorker,
    preview::PreviewWorker,
    session::{Deps, Handles, Host, HostSlot, Inbox, Session},
    wiring::create_with,
};
use crate::{
    ColorPatternModel, MainWindow, bridge::render_thread::RenderContext,
    gui::optics::draft_session::DraftSession,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::pattern::{
    ColorPattern, OwnColor, PatternAxis, PatternColor, TemplateId, ZoneColor, template,
};
use pleochroma_editor::color_pattern::{edit::add_zone, zone_rows::ShapeKind};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

/// The window on one session. Only inside `pleochroma_cut_ui_units::on_ui_thread`.
pub(super) struct TestHost {
    pub host: Rc<Host>,
    main: MainWindow,
    drafts: DraftSession,
}

/// Workers that take no job; an in-memory library; `RenderContext::default()`.
pub(super) fn open(session: Session) -> TestHost {
    open_with(session, |_| {
        (
            SolveWorker::without_thread(),
            PreviewWorker::without_threads(),
        )
    })
}

/// The same with the workers the test brings.
pub(super) fn open_with(
    session: Session,
    workers: impl FnOnce(&Inbox) -> (SolveWorker, PreviewWorker),
) -> TestHost {
    let main = MainWindow::new().expect("the main window is built");
    let drafts = DraftSession::default();
    let handles = Handles {
        db: Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("in-memory vault"),
        )),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
    };
    HostSlot::of(&drafts).set_handles(handles.clone());
    let deps = Deps {
        db: handles.db,
        render_ctx: handles.render_ctx,
        drafts: drafts.clone(),
    };
    let host = create_with(&main, &deps, workers).expect("the Color Pattern window is built");
    *host.session.borrow_mut() = Some(session);
    actions::refresh_all(&host);
    TestHost {
        host,
        main,
        drafts,
    }
}

impl TestHost {
    /// The main window behind the Color Pattern window.
    pub(super) const fn main(&self) -> &MainWindow {
        &self.main
    }

    /// What a second open of this main window gets.
    pub(super) fn deps(&self) -> Deps {
        HostSlot::of(&self.drafts)
            .deps()
            .expect("the handles are set")
    }

    pub(super) fn model(&self) -> ColorPatternModel<'_> {
        self.host.window.global::<ColorPatternModel>()
    }

    /// The id of the layer in list row `row`, as the window shows it now.
    pub(super) fn layer_id(&self, row: usize) -> i32 {
        self.model()
            .get_zone_rows()
            .row_data(row)
            .expect("a layer row")
            .id
    }

    pub(super) fn read<R>(&self, f: impl FnOnce(&Session) -> R) -> R {
        let session = self.host.session.borrow();
        f(session.as_ref().expect("an open session"))
    }
}

/// A watermelon and two more slabs, every color solved: three layers besides the base.
pub(super) fn solved_pattern() -> ColorPattern {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for _ in 0..2 {
        pattern = add_zone(&pattern, ShapeKind::Slab, 7.0).expect("room").0;
    }
    let solved =
        |lch| PatternColor::Single(ZoneColor::solved(lch, vec![[600.0, 40.0, 0.5]]));
    pattern.base.color = solved([55.0, 35.0, 140.0]);
    for (zone, hue) in pattern.zones.iter_mut().zip([0.0, 120.0, 240.0]) {
        zone.color = solved([60.0, 35.0, hue]);
    }
    pattern
}

/// `Session::blank` on [`solved_pattern`], a sapphire and a single own color.
pub(super) fn solved_session() -> Session {
    Session::blank(
        solved_pattern(),
        GemMaterial::sapphire(),
        OwnColor::single([50.0, 30.0, 100.0]),
    )
}
