//! What the test holds of the browser around the page: the Workers, the storage, what was
//! sent out, the file picker and the window.

use pleochroma_web_core::{
    host::native::{
        console,
        workers::{self, HeldReply, WorkerId, WorkerView},
    },
    jobs::{JobKey, Lane},
    protocol::{FromWorker, ToWorker, WorkerRole},
};
use slint::{ComponentHandle, PhysicalSize};

use super::{Download, FileRequest, Page, database};
use crate::platform::{
    Key, Value,
    native::{console as native_console, files, net, out, page, small},
};

/// Longer than the pause of the app's polls, which bring an answer to the screen.
const POLL_MS: u64 = 120;

/// The page's Workers. Each runs the real Worker code when the test says so; a rating the
/// process has computed already is replayed (web-core's native Worker double has the rules).
pub struct Workers<'page> {
    page: &'page Page,
}

impl Workers<'_> {
    /// The Workers not terminated, oldest first.
    #[must_use]
    pub fn alive(&self) -> Vec<WorkerView> {
        workers::alive()
    }

    /// The terminated Workers, in order.
    #[must_use]
    pub fn terminated(&self) -> Vec<WorkerId> {
        workers::terminated()
    }

    /// The messages posted to `id` and not handled yet.
    #[must_use]
    pub fn inbox(&self, id: WorkerId) -> Vec<ToWorker> {
        workers::inbox(id)
    }

    /// Loads every new Worker and lets it take its role; how many messages that took.
    #[must_use]
    pub fn boot(&self) -> usize {
        let ran = workers::boot();
        self.page.settle();
        ran
    }

    /// Lets every Worker of `role` handle its messages; how many it handled.
    #[must_use]
    pub fn run_role(&self, role: WorkerRole) -> usize {
        let ran = workers::run_role(role);
        self.page.settle();
        ran
    }

    /// Lets `id` handle its oldest message and delivers the reply; `false` when it had
    /// nothing to do.
    #[must_use]
    pub fn run_next(&self, id: WorkerId) -> bool {
        let ran = workers::run_next(id);
        self.page.settle();
        ran
    }

    /// Lets `id` compute its oldest message and holds the reply back.
    #[must_use]
    pub fn compute_next(&self, id: WorkerId) -> Option<HeldReply> {
        workers::compute_next(id)
    }

    /// Delivers a held reply to the page.
    pub fn deliver(&self, reply: HeldReply) {
        reply.deliver();
        self.page.settle();
    }

    /// Answers for `id` with `message`, without running its code.
    pub fn answer(&self, id: WorkerId, message: FromWorker) {
        workers::answer(id, message);
        self.page.settle();
    }

    /// Makes `id` die with `text`.
    pub fn crash(&self, id: WorkerId, text: &str) {
        workers::crash(id, text);
        self.page.settle();
    }

    /// Every later start of a Worker fails with `reason` (`None`: succeeds again).
    pub fn refuse_spawns(&self, reason: Option<&str>) {
        workers::refuse_spawns(reason);
    }

    /// Every later message posted to `id` fails with `reason` (`None`: is taken again).
    pub fn refuse_posts(&self, id: WorkerId, reason: Option<&str>) {
        workers::refuse_posts(id, reason);
    }

    /// The next message posted to `id` alone fails with `reason`.
    pub fn refuse_next_post(&self, id: WorkerId, reason: &str) {
        workers::refuse_next_post(id, reason);
    }

    /// Cancels, once, when a computing Worker reports progress containing `fragment`.
    pub fn cancel_on_progress(&self, fragment: &str) {
        workers::cancel_on_progress(fragment);
    }

    /// Runs every Worker until none has a message left, and lets the page show the answers.
    pub fn finish_all(&self) {
        loop {
            let mut ran = self.boot();
            for worker in self.alive() {
                ran += usize::from(self.run_next(worker.id));
            }
            if ran == 0 {
                break;
            }
        }
        self.page.wait_ms(POLL_MS);
    }

    /// Runs the solve-role Workers (those of every job lane) until none has a message left,
    /// and lets the page show the answers. The render Workers are left alone.
    pub fn finish_solves(&self) {
        while self.boot() + self.run_role(WorkerRole::Solve) > 0 {}
        self.page.wait_ms(POLL_MS);
    }
}

/// The page's storage: the small storage and the database.
pub struct Storage<'page> {
    page: &'page Page,
}

impl Storage<'_> {
    /// Writes the `localStorage` entry `key`, as an earlier visit would have left it.
    ///
    /// # Panics
    ///
    /// When `localStorage` does not take the entry.
    pub fn set_local(&self, key: &str, value: &str) {
        assert!(
            small::set(crate::platform::Area::Local, key, value),
            "localStorage takes {key}"
        );
    }

    /// Removes the `localStorage` entry `key`.
    pub fn remove_local(&self, key: &str) {
        small::remove(crate::platform::Area::Local, key);
    }

    /// The `localStorage` entry `key`.
    #[must_use]
    pub fn local(&self, key: &str) -> Option<String> {
        small::get(crate::platform::Area::Local, key)
    }

    /// The `sessionStorage` entry `key`.
    #[must_use]
    pub fn session(&self, key: &str) -> Option<String> {
        small::get(crate::platform::Area::Session, key)
    }

    /// The committed records of the database's `store`.
    #[must_use]
    pub fn records(&self, store: &str) -> Vec<(Key, Value)> {
        database::records(store)
    }

    /// Holds database work back until it is released.
    pub fn hold(&self, hold: database::Hold) {
        database::hold(hold);
    }

    /// Releases the oldest held action; `false` when nothing is held.
    #[must_use]
    pub fn release_one(&self) -> bool {
        let released = database::release_one();
        self.page.settle();
        released
    }

    /// Releases one action of the newest held transaction over `store`, before older held
    /// ones ([`database::release_newest_of`]); `false` when there is none.
    #[must_use]
    pub fn release_newest_of(&self, store: &str) -> bool {
        let released = database::release_newest_of(store);
        self.page.settle();
        released
    }

    /// Releases everything held.
    pub fn release_all(&self) {
        database::release_all();
        self.page.settle();
    }

    /// Holds back the answer of one more of the coming storage estimates.
    pub fn hold_next_estimate(&self) {
        crate::platform::native::quota::hold_next_estimate();
    }

    /// Lets the oldest held storage estimate answer; `false` when none is held.
    #[must_use]
    pub fn release_estimate(&self) -> bool {
        let released = crate::platform::native::quota::release_estimate();
        self.page.settle();
        released
    }

    /// Makes `localStorage` refuse every write (`false` ends it).
    pub fn refuse_local_writes(&self, refuse: bool) {
        crate::platform::native::small::refuse_local_writes(refuse);
    }

    /// Makes `fault` happen once, with the error `text`.
    pub fn fail_next(&self, fault: database::Fault, text: &str) {
        database::fail_next(fault, text);
    }
}

impl Page {
    /// The Workers.
    #[must_use]
    pub const fn workers(&self) -> Workers<'_> {
        Workers { page: self }
    }

    /// Whether a borrower holds the render pool (an export or the still pictures).
    #[must_use]
    pub fn render_pool_leased(&self) -> bool {
        crate::render::stills::pool_leased()
    }

    /// Another tab takes the tab lock `name` (`navigator.locks`); it keeps it across reloads.
    pub fn hold_lock_elsewhere(&self, name: &str) {
        crate::platform::native::locks::hold_elsewhere(name);
        self.settle();
    }

    /// The other tab gives the tab lock `name` back.
    pub fn release_lock_elsewhere(&self, name: &str) {
        crate::platform::native::locks::release_elsewhere(name);
        self.settle();
    }

    /// The key of the job running on `lane` of the page's Worker pool, as it was submitted.
    #[must_use]
    pub fn running_job(&self, lane: Lane) -> Option<JobKey> {
        crate::workers::existing().and_then(|pool| pool.job_running(lane))
    }

    /// Runs `act` while the app state is lent out mutably, as while a handler of the app holds
    /// it. `act` must not settle the page: the app's timers borrow the state.
    pub fn with_state_lent<R>(&self, act: impl FnOnce() -> R) -> R {
        let _held = self.ctx.state.borrow_mut();
        act()
    }

    /// The storage.
    #[must_use]
    pub const fn storage(&self) -> Storage<'_> {
        Storage { page: self }
    }

    /// Every file downloaded in this browser.
    #[must_use]
    pub fn downloads(&self) -> Vec<Download> {
        out::sent().downloads
    }

    /// Makes the browser refuse the next download, with `reason`.
    pub fn refuse_next_download(&self, reason: &str) {
        out::refuse_download(0, reason);
    }

    /// Makes the browser take one more download and refuse the one after it, with `reason`.
    pub fn refuse_second_download(&self, reason: &str) {
        out::refuse_download(1, reason);
    }

    /// Makes the browser refuse the next new tab, with `reason`.
    pub fn refuse_next_tab(&self, reason: &str) {
        out::refuse_tab(reason);
    }

    /// What the clipboard holds.
    #[must_use]
    pub fn clipboard(&self) -> Option<String> {
        out::sent().clipboard
    }

    /// The addresses opened in new tabs.
    #[must_use]
    pub fn opened_tabs(&self) -> Vec<String> {
        out::sent().tabs
    }

    /// Every warning on the console, the app's and the Worker pool's.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        native_console::warnings()
    }

    /// Every error on the console.
    #[must_use]
    pub fn errors(&self) -> Vec<String> {
        console::errors()
    }

    /// The lesson events reported since the open lesson's current step began, oldest first,
    /// each once. The app reports none while no lesson is open.
    #[must_use]
    pub fn lesson_events(&self) -> Vec<String> {
        crate::editor::guide::reported_events()
    }

    /// Opens the offered lesson `lesson` on the design that is open, without arranging the
    /// design the lesson starts from, at the step titled `title`, with the panel folded to its
    /// pill. The controls are then locked as that step locks them.
    ///
    /// # Panics
    ///
    /// When the browser does not offer the lesson or the lesson has no such step.
    pub fn enter_lesson_step(&self, lesson: &str, title: &str) {
        let guide = crate::editor::guide::web_guide(lesson)
            .unwrap_or_else(|| panic!("the browser offers no lesson {lesson:?}"));
        let index = guide
            .steps
            .iter()
            .position(|step| step.title == title)
            .unwrap_or_else(|| panic!("{lesson:?} has no step {title:?}"));
        self.enter_lesson_index(&guide, index);
    }

    /// [`Self::enter_lesson_step`] for step number `index` of the web view `guide`.
    ///
    /// A later step finds the inspector as it stands, as it does for a learner who comes from the
    /// step before: opening the lesson runs its first step, which puts the History and Optimize
    /// tabs on their first views.
    ///
    /// # Panics
    ///
    /// When `index` does not fit the panel's step number.
    pub fn enter_lesson_index(&self, guide: &pleochroma_editor::guide::Guide, index: usize) {
        let inspector = self.ui().global::<crate::InspectorModel>();
        let tune = self.ui().global::<crate::TuneModel>();
        let paths = self.ui().global::<crate::PathsModel>();
        let (tab, collapsed, history_view) = (
            inspector.get_tab(),
            inspector.get_collapsed(),
            inspector.get_history_view(),
        );
        let (tuning, exploring) = (tune.get_active(), paths.get_active());
        crate::editor::guide::open_guide(self.ui(), guide);
        if index > 0 {
            inspector.set_tab(tab);
            inspector.set_collapsed(collapsed);
            inspector.set_history_view(history_view);
            tune.set_active(tuning);
            paths.set_active(exploring);
        }
        let model = self.ui().global::<crate::GuideModel>();
        model.set_collapsed(true);
        model.set_step_index(i32::try_from(index).expect("a step number"));
        model.invoke_step_entered();
        self.settle();
    }

    /// Serves `text` at `url`.
    pub fn serve(&self, url: &str, text: &str) {
        net::serve(url, text);
    }

    /// Holds every later request until [`Self::release_fetch`] answers it.
    pub fn hold_fetches(&self) {
        net::hold();
    }

    /// Answers the oldest held request with a text or a failure; `false` when none is held.
    #[must_use]
    pub fn release_fetch(&self, answer: Result<&str, &str>) -> bool {
        let released = net::release(answer.map(str::to_owned).map_err(str::to_owned));
        self.settle();
        released
    }

    /// The addresses requested on this page, oldest first.
    #[must_use]
    pub fn requested(&self) -> Vec<String> {
        net::requested()
    }

    /// How often the lessons the browser offers were built on this page.
    #[must_use]
    pub fn offer_projections(&self) -> usize {
        crate::editor::guide::with_offers(pleochroma_web_core::guide_runner::Offers::projections)
    }

    /// The file pickers opened on this page.
    #[must_use]
    pub fn picker_requests(&self) -> Vec<FileRequest> {
        files::requests()
    }

    /// Queues the file the next picker answers with.
    pub fn pick_file(&self, name: &str, bytes: Vec<u8>) {
        files::answer_next(vec![files::Picked::new(name, bytes)]);
    }

    /// Opens a design file's text as File > Open does (Ctrl+O). Unsaved changes make the
    /// app ask first.
    pub fn open_design(&self, text: &str) {
        self.pick_file("design.psdd", text.as_bytes().to_vec());
        self.press("Ctrl+O");
    }

    /// Creates a design from the template card `name` through the New Design dialog.
    ///
    /// # Panics
    ///
    /// When the dialog has no such card.
    pub fn open_template(&self, name: &str) {
        if self.has("New Design...") {
            self.click("New Design...");
        } else {
            self.press("Alt+N");
        }
        self.scroll_into_view(name);
        self.click(name);
        self.click("Create");
    }

    /// Drops one file on the window.
    pub fn drop_file(&self, name: &str, bytes: Vec<u8>) {
        self.drop_files(vec![(name, bytes)]);
    }

    /// Drops several files on the window together: their names and bytes.
    pub fn drop_files(&self, dropped: Vec<(&str, Vec<u8>)>) {
        let picked: Vec<files::Picked> = dropped
            .into_iter()
            .map(|(name, bytes)| files::Picked::new(name, bytes))
            .collect();
        page::drop_files(&picked);
        self.settle();
    }

    /// Resizes the window.
    pub fn resize(&self, width: u32, height: u32) {
        self.ui()
            .window()
            .set_size(PhysicalSize::new(width, height));
        page::resize(width, height);
        self.settle();
    }

    /// Fires `pagehide`.
    pub fn hide(&self) {
        page::hide();
        self.settle();
    }

    /// Fires `pageshow`; `persisted` says the page came from the back/forward cache.
    pub fn show_again(&self, persisted: bool) {
        page::show(persisted);
        self.settle();
    }

    /// Every info line on the console.
    #[must_use]
    pub fn console_lines(&self) -> Vec<String> {
        native_console::lines()
    }

    /// Tries to leave the page: the message the user would have to confirm.
    #[must_use]
    pub fn try_to_leave(&self) -> Option<&'static str> {
        page::ask_unload()
    }
}
