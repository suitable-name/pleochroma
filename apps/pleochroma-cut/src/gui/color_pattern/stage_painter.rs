//! The per-pixel work of the two pictures of the stage, off the window thread.
//!
//! The stage has two places, the main picture and the inset. A drag asks for a new picture many
//! times a second, and every picture visits every pixel (zone lookup, outline test, strokes), so
//! the window thread only submits a job and shows the picture that comes back. Each place has a
//! worker of its own on which the newest request wins, so a drag that asks only for the main
//! picture does not throw away a waiting inset picture. Every job carries a [`PaintKey`]: a
//! picture is shown only when its key is the newest one of its place in the open session, so a
//! slow picture of an old pattern, an old drag position or a closed editor never replaces a newer
//! one.

use super::{
    colors::SwatchStone,
    preview::{OutlineMm, pixel_buffer},
};
use crate::gui::{
    latest_worker::{LatestWorker, Turn},
    thread_start::refusal_sentence,
};
use glam::Vec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_editor::color_pattern::cross_section::{
    SliceStyle, render_rod, render_slice_styled, scene, scene_oriented,
};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// What a picture that could not be made says.
const NOT_DRAWN: &str = "The picture could not be drawn.";

/// Where a finished picture goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaintTarget {
    /// The main picture.
    Main,
    /// The inset.
    Inset,
}

/// What a picture was asked for: its session, its place in the request order and its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PaintKey {
    /// The session that asked (a picture for a closed editor is refused).
    pub session: u64,
    /// The request's number at its place; only the newest is shown.
    pub ticket: u64,
    /// Where the picture is shown.
    pub target: PaintTarget,
}

/// Which picture a job draws.
pub(super) enum Drawing {
    /// The slice through the stone.
    Slice {
        /// The stone's Crystal Axis, for a pattern that follows it.
        c_axis: Option<Vec3>,
        /// The position along the pattern axis.
        position: f64,
        /// The selected zone's index among the drawn zones.
        selected: Option<usize>,
        /// The stone's outline.
        outline: OutlineMm,
    },
    /// The Crystal rod.
    Rod,
}

/// One picture to make: everything it reads, owned.
pub(super) struct PaintJob {
    pub key: PaintKey,
    /// The pattern as the picture shows it (hidden zones left out).
    pub pattern: Arc<ColorPattern>,
    /// The material variant swatches are read against.
    pub host: Arc<GemMaterial>,
    pub path_mm: f64,
    pub width_mm: f64,
    pub size: (usize, usize),
    pub drawing: Drawing,
}

/// A finished picture, or why there is none.
pub(super) type Painted = Result<SharedPixelBuffer<Rgba8Pixel>, String>;

/// Posts a finished picture to the UI thread (it must hop there itself).
pub(super) type PostPainted = Arc<dyn Fn(PaintKey, Painted) + Send + Sync>;

/// The picture of `job`: what the workers make.
pub(super) fn draw(job: &PaintJob) -> Painted {
    let stone = SwatchStone {
        path_mm: job.path_mm,
        width_mm: job.width_mm,
        host: Some(&job.host),
    };
    let rgba = match &job.drawing {
        Drawing::Slice {
            c_axis,
            position,
            selected,
            outline,
        } => render_slice_styled(
            &scene_oriented(&job.pattern, &stone, *c_axis),
            *position,
            job.size.0,
            job.size.1,
            &SliceStyle {
                selected: *selected,
                outline: outline.as_deref(),
            },
        ),
        Drawing::Rod => render_rod(&scene(&job.pattern, &stone), job.size.0, job.size.1),
    };
    pixel_buffer(&rgba).ok_or_else(|| NOT_DRAWN.to_owned())
}

/// What the worker of one place does with a job.
fn handler(
    post: PostPainted,
    draw: impl Fn(&PaintJob) -> Painted + Send + 'static,
) -> impl FnMut(PaintJob, &Turn) + Send + 'static {
    move |job, _| post(job.key, draw(&job))
}

/// What the worker of one place says for a job whose drawing panicked.
fn failure(post: PostPainted) -> impl FnMut(PaintKey, &str) + Send + 'static {
    move |key, _| post(key, Err(NOT_DRAWN.to_owned()))
}

/// The two threads that make the pictures of the stage.
pub(super) struct StagePainter {
    main: LatestWorker<PaintJob>,
    inset: LatestWorker<PaintJob>,
    main_ticket: AtomicU64,
    inset_ticket: AtomicU64,
    /// The session of the newest request of each place (main, inset).
    #[cfg(test)]
    sessions: [std::cell::Cell<u64>; 2],
}

impl StagePainter {
    /// The painter; `post` is called ON A WORKER THREAD with each finished picture.
    pub(super) fn new(post: PostPainted) -> Self {
        Self::with_draw(post, draw)
    }

    fn with_draw(
        post: PostPainted,
        draw: impl Fn(&PaintJob) -> Painted + Clone + Send + 'static,
    ) -> Self {
        let main = LatestWorker::new(
            "color-pattern-slice",
            |job: &PaintJob| job.key,
            handler(Arc::clone(&post), draw.clone()),
            failure(Arc::clone(&post)),
        );
        let inset = LatestWorker::new(
            "color-pattern-inset",
            |job: &PaintJob| job.key,
            handler(Arc::clone(&post), draw),
            failure(post),
        );
        Self::of(main, inset)
    }

    const fn of(main: LatestWorker<PaintJob>, inset: LatestWorker<PaintJob>) -> Self {
        Self {
            main,
            inset,
            main_ticket: AtomicU64::new(0),
            inset_ticket: AtomicU64::new(0),
            #[cfg(test)]
            sessions: [const { std::cell::Cell::new(0) }; 2],
        }
    }

    /// A painter whose threads are always refused, so no picture is drawn.
    #[cfg(test)]
    pub(super) fn without_thread() -> Self {
        Self::of(
            LatestWorker::without_thread(),
            LatestWorker::without_thread(),
        )
    }

    const fn counter(&self, target: PaintTarget) -> &AtomicU64 {
        match target {
            PaintTarget::Main => &self.main_ticket,
            PaintTarget::Inset => &self.inset_ticket,
        }
    }

    /// The key of the next request for `target`: it makes every earlier one of this place
    /// stale.
    pub(super) fn next_key(&self, session: u64, target: PaintTarget) -> PaintKey {
        #[cfg(test)]
        self.sessions[usize::from(target == PaintTarget::Inset)].set(session);
        PaintKey {
            session,
            ticket: self.counter(target).fetch_add(1, Ordering::SeqCst) + 1,
            target,
        }
    }

    /// The key asked for last at `target`.
    #[cfg(test)]
    pub(super) fn newest(&self, target: PaintTarget) -> PaintKey {
        PaintKey {
            session: self.sessions[usize::from(target == PaintTarget::Inset)].get(),
            ticket: self.counter(target).load(Ordering::SeqCst),
            target,
        }
    }

    /// Queues `job` on the worker of its place.
    ///
    /// # Errors
    ///
    /// The sentence for a thread that cannot start.
    pub(super) fn submit(&self, job: PaintJob) -> Result<(), String> {
        let worker = match job.key.target {
            PaintTarget::Main => &self.main,
            PaintTarget::Inset => &self.inset,
        };
        match worker.submit(job) {
            Ok(_) => Ok(()),
            Err(refused) => {
                tracing::warn!(error = %refused.error, "Could not start a color pattern picture worker.");
                Err(refusal_sentence(
                    "The picture could not be drawn",
                    &refused.error,
                ))
            }
        }
    }

    /// Whether a picture made for `key` is still the one `session` wants: the newest request of
    /// its place, made by that session.
    pub(super) fn accepts(&self, key: PaintKey, session: u64) -> bool {
        key.session == session && key.ticket == self.counter(key.target).load(Ordering::SeqCst)
    }

    /// Makes a picture on its way to `target` stale: the place shows something else now.
    pub(super) fn withdraw(&self, target: PaintTarget) {
        self.counter(target).fetch_add(1, Ordering::SeqCst);
    }

    /// Makes every picture still in flight stale (the editor closed).
    pub(super) fn cancel(&self) {
        self.withdraw(PaintTarget::Main);
        self.withdraw(PaintTarget::Inset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        color_pattern::colors::pattern_swatches, rough_colour::wizard::raster::Rgba,
    };
    use crate::harness_support::refuse_next_thread;
    use pleochroma_cut_core::material::pattern::{
        PatternAxis, PatternColor, TemplateId, ZoneColor, template,
    };
    use std::{sync::mpsc, time::Duration};

    const WAIT: Duration = Duration::from_secs(10);

    fn pattern() -> ColorPattern {
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        pattern.base.color = PatternColor::Single(ZoneColor::unsolved([55.0, 35.0, 140.0]));
        pattern.zones[0].color = PatternColor::Single(ZoneColor::unsolved([60.0, 35.0, 0.0]));
        pattern
    }

    fn job(key: PaintKey, drawing: Drawing) -> PaintJob {
        PaintJob {
            key,
            pattern: Arc::new(pattern()),
            host: Arc::new(GemMaterial::diamond()),
            path_mm: 7.0,
            width_mm: 7.0,
            size: (24, 18),
            drawing,
        }
    }

    fn slice() -> Drawing {
        Drawing::Slice {
            c_axis: None,
            position: 0.5,
            selected: Some(1),
            outline: None,
        }
    }

    #[test]
    fn the_painter_draws_the_pictures_the_window_drew() {
        let painter = StagePainter::without_thread();
        let key = painter.next_key(1, PaintTarget::Main);
        let sliced = job(key, slice());
        let stone = SwatchStone {
            path_mm: 7.0,
            width_mm: 7.0,
            host: Some(&sliced.host),
        };
        let direct = render_slice_styled(
            &scene_oriented(&sliced.pattern, &stone, None),
            0.5,
            24,
            18,
            &SliceStyle {
                selected: Some(1),
                outline: None,
            },
        );
        let drawn = draw(&sliced).expect("a slice");
        assert_eq!((drawn.width(), drawn.height()), (24, 18));
        assert_eq!(drawn.as_bytes(), direct.data.as_slice());
        // The swatch of the core is what the middle pixel shows (dimmed zones keep the hue).
        let core = pattern_swatches(&sliced.pattern, &stone)[1].blend;
        let middle = (9 * 24 + 12) * 4;
        assert_eq!(&drawn.as_bytes()[middle..middle + 3], &core[..]);

        let rod = draw(&job(key, Drawing::Rod)).expect("a rod");
        let expected = pixel_buffer(&render_rod(&scene(&sliced.pattern, &stone), 24, 18))
            .expect("fits");
        assert_eq!(rod.as_bytes(), expected.as_bytes());
        let huge = Rgba {
            width: usize::MAX,
            height: 1,
            data: Vec::new(),
        };
        assert!(pixel_buffer(&huge).is_none());
    }

    #[test]
    fn each_place_of_the_stage_has_its_own_newest_picture() {
        let painter = StagePainter::without_thread();
        let old = painter.next_key(7, PaintTarget::Main);
        let inset = painter.next_key(7, PaintTarget::Inset);
        let new = painter.next_key(7, PaintTarget::Main);
        assert!(!painter.accepts(old, 7), "a newer request made it stale");
        assert!(painter.accepts(new, 7));
        assert!(painter.accepts(inset, 7), "the other place does not disturb it");
        assert!(!painter.accepts(new, 8), "another session's window");
        painter.withdraw(PaintTarget::Inset);
        assert!(!painter.accepts(inset, 7));
        assert!(painter.accepts(new, 7));
        painter.cancel();
        assert!(!painter.accepts(new, 7), "closing makes it stale");
        assert!(!painter.accepts(inset, 7));
    }

    type Sent = (PaintKey, Result<u32, String>);

    fn posting() -> (PostPainted, mpsc::Receiver<Sent>) {
        let (sender, answers) = mpsc::channel();
        let post: PostPainted = Arc::new(move |key, painted: Painted| {
            let _ = sender.send((key, painted.map(|picture| picture.width())));
        });
        (post, answers)
    }

    #[test]
    fn a_refused_thread_is_asked_for_again_by_the_next_request() {
        for (name, target) in [
            ("color-pattern-slice", PaintTarget::Main),
            ("color-pattern-inset", PaintTarget::Inset),
        ] {
            let (post, answers) = posting();
            let painter = StagePainter::with_draw(post, |_| Ok(SharedPixelBuffer::new(1, 1)));
            let fault = refuse_next_thread(name);
            let first = painter.next_key(7, target);
            assert!(painter.submit(job(first, slice())).is_err(), "{name}");
            assert!(fault.reached(), "{name}");
            let next = painter.next_key(7, target);
            assert!(painter.submit(job(next, slice())).is_ok(), "{name}");
            assert_eq!(answers.recv_timeout(WAIT), Ok((next, Ok(1))), "{name}");
        }

        let (post, answers) = posting();
        let painter = StagePainter::with_draw(post, |_: &PaintJob| -> Painted { panic!("boom") });
        for target in [PaintTarget::Main, PaintTarget::Inset] {
            let key = painter.next_key(7, target);
            assert!(painter.submit(job(key, slice())).is_ok());
            assert_eq!(
                answers.recv_timeout(WAIT),
                Ok((key, Err(NOT_DRAWN.to_owned())))
            );
        }
    }
}
