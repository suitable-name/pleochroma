//! The pictures of the overlay, painted off the window thread. The map and the rock layers have
//! one painter each.

use super::worker::Answer;
use crate::gui::{
    latest_worker::{LatestWorker, Turn},
    thread_start::refusal_sentence,
};
use pleochroma::{
    color::metrics::OpticalImage,
    renderer::optical_overlay::{OpticalPresentation, optical_rgba_with_extent},
};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::Arc;

/// A finished picture.
pub(super) type Pixels = SharedPixelBuffer<Rgba8Pixel>;
/// What a painting worker leaves for its key.
type Painted<K> = (K, Result<Pixels, String>);

/// One picture of the overlay, painted off the window thread. The key says what is on it.
pub(super) struct Painter<K: Send + 'static, J: Send + 'static> {
    worker: LatestWorker<(K, J)>,
    answer: Answer<Painted<K>>,
    /// The key last asked for.
    asked: Option<K>,
    /// Why the key last asked for has no picture.
    failed: Option<String>,
    /// The newest picture and its key.
    held: Option<(K, Pixels)>,
}

impl<K: Clone + PartialEq + Send + 'static, J: Send + 'static> Painter<K, J> {
    /// A painter around the worker that `build` makes; the worker answers into the slot it gets.
    pub(super) fn new(build: impl FnOnce(Answer<Painted<K>>) -> LatestWorker<(K, J)>) -> Self {
        let answer = Answer::default();
        Self {
            worker: build(answer.clone()),
            answer,
            asked: None,
            failed: None,
            held: None,
        }
    }

    /// The picture for `key` when it is ready, `None` while it is painted. Asks for a key once.
    ///
    /// # Errors
    ///
    /// Why there is no picture for `key`: a refused thread or a painting that panicked.
    pub(super) fn want(
        &mut self,
        key: &K,
        job: impl FnOnce() -> J,
    ) -> Result<Option<Pixels>, String> {
        self.take_answer();
        if let Some((held, pixels)) = &self.held
            && held == key
        {
            return Ok(Some(pixels.clone()));
        }
        if self.asked.as_ref() == Some(key) {
            return self.failed.clone().map_or(Ok(None), Err);
        }
        self.asked = Some(key.clone());
        self.failed = None;
        match self.worker.submit((key.clone(), job())) {
            Ok(_) => Ok(None),
            Err(refused) => {
                let sentence = refusal_sentence(
                    "The diagnostic picture could not be painted",
                    &refused.error,
                );
                self.failed = Some(sentence.clone());
                Err(sentence)
            }
        }
    }

    /// Takes the worker's answer; one for another key than the asked one is dropped.
    fn take_answer(&mut self) {
        let Some((key, result)) = self.answer.take() else {
            return;
        };
        if self.asked.as_ref() != Some(&key) {
            return;
        }
        match result {
            Ok(pixels) => self.held = Some((key, pixels)),
            Err(text) => self.failed = Some(text),
        }
    }

    /// Drops the picture, the request and whatever runs for it.
    pub(super) fn forget(&mut self) {
        drop(self.worker.cancel());
        self.answer.clear();
        self.asked = None;
        self.failed = None;
        self.held = None;
    }

    /// Waits for the answer of the worker and leaves it for the next [`Self::want`].
    #[cfg(test)]
    pub(super) fn settle(&self) {
        let answer = self.answer.wait();
        self.answer.put(answer);
    }
}

/// The handler of a painting worker: paints, and delivers unless a newer request came.
pub(super) fn painting<K: Send + 'static, J: 'static>(
    answer: Answer<Painted<K>>,
    mut paint: impl FnMut(&K, &J) -> Pixels + Send + 'static,
) -> impl FnMut((K, J), &Turn) + Send + 'static {
    move |(key, job): (K, J), turn: &Turn| {
        let pixels = paint(&key, &job);
        if !turn.superseded() {
            answer.put((key, Ok(pixels)));
        }
    }
}

/// The answer of a painting worker for a request whose handling panicked.
pub(super) fn unpainted<K: Send + 'static>(
    answer: Answer<Painted<K>>,
) -> impl FnMut(K, &str) + Send + 'static {
    move |key: K, _text: &str| {
        answer.put((
            key,
            Err("the painting stopped because of an internal error".to_owned()),
        ));
    }
}

/// What is on the picture of the map.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct MapKey {
    /// The request the map was traced for.
    pub serial: u64,
    /// Whether it is the refined pass.
    pub refined: bool,
    /// How the map is colored.
    pub style: OpticalPresentation,
    /// The size of the beauty frame the patterns are laid out on.
    pub extent: [u32; 2],
}

/// What a painting of the map reads.
pub(super) struct MapPaint {
    /// The traced map.
    pub map: Arc<OpticalImage>,
}

/// The painter of the diagnostic map.
pub(super) fn map_painter() -> Painter<MapKey, MapPaint> {
    Painter::new(|answer| {
        LatestWorker::new(
            "optical-paint",
            |job: &(MapKey, MapPaint)| job.0,
            painting(answer.clone(), paint_overlay),
            unpainted(answer),
        )
    })
}

fn paint_overlay(key: &MapKey, job: &MapPaint) -> Pixels {
    Pixels::clone_from_slice(
        &optical_rgba_with_extent(&job.map, key.style, key.extent),
        job.map.width,
        job.map.height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::color::metrics::OpticalPixel;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    /// A painter of pictures for numbers.
    fn painter(paint: impl FnMut(&u32, &u32) -> Pixels + Send + 'static) -> Painter<u32, u32> {
        Painter::new(|answer| {
            LatestWorker::new(
                "optical-test-paint",
                |job: &(u32, u32)| job.0,
                painting(answer.clone(), paint),
                unpainted(answer),
            )
        })
    }

    /// The width of a picture that is there.
    fn width(wanted: Result<Option<Pixels>, String>) -> Option<u32> {
        wanted.expect("no failure").map(|pixels| pixels.width())
    }

    #[test]
    fn a_painter_paints_a_key_once_and_shows_the_last_picture_meanwhile() {
        let (open, gate) = mpsc::channel::<()>();
        let paint_count = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&paint_count);
        let mut painter = painter(move |key, _| {
            let _ = gate.recv();
            counted.fetch_add(1, Ordering::SeqCst);
            Pixels::new(*key, 1)
        });
        assert_eq!(width(painter.want(&1, || 10)), None);
        assert_eq!(width(painter.want(&1, || panic!("asked twice"))), None);

        open.send(()).expect("the painting waits");
        painter.settle();
        assert_eq!(width(painter.want(&1, || panic!("asked twice"))), Some(1));
        assert_eq!(paint_count.load(Ordering::SeqCst), 1);

        assert_eq!(width(painter.want(&2, || 0)), None);
        assert_eq!(width(painter.want(&1, || panic!("held"))), Some(1));
        assert_eq!(width(painter.want(&3, || 0)), None);

        open.send(()).expect("the painting waits");
        open.send(()).expect("the painting waits");
        painter.settle();
        assert_eq!(width(painter.want(&3, || panic!("asked twice"))), Some(3));

        painter.answer.put((9, Ok(Pixels::new(9, 1))));
        assert_eq!(width(painter.want(&3, || panic!("asked twice"))), Some(3));

        painter.forget();
        assert_eq!(width(painter.want(&3, || 0)), None);
    }

    #[test]
    fn a_refused_map_painter_is_told_once_per_key() {
        let pixel = OpticalPixel {
            hits: 1,
            ..OpticalPixel::default()
        };
        let map = Arc::new(OpticalImage {
            width: 1,
            height: 1,
            samples: 1,
            fire_computed: false,
            scint_computed: false,
            energy_computed: true,
            origin: [0, 0],
            pixels: vec![pixel],
            total: pixel,
        });
        let key = MapKey {
            serial: 1,
            refined: false,
            style: OpticalPresentation::default(),
            extent: [1, 1],
        };
        let mut next = key;
        next.style.opacity = 0.5;
        let job = || MapPaint {
            map: Arc::clone(&map),
        };
        let fault = crate::harness_support::refuse_next_thread("optical-paint");
        let mut painter = map_painter();
        let text = painter
            .want(&key, job)
            .expect_err("the thread is refused");
        assert!(
            text.starts_with(
                "The diagnostic picture could not be painted: the worker thread could not be created ("
            ),
            "{text}"
        );
        assert!(fault.reached());
        assert_eq!(painter.want(&key, job).err(), Some(text));
        assert_eq!(painter.want(&next, job).map(|p| p.is_none()), Ok(true));
    }

    #[test]
    fn a_panicking_painter_says_so_and_paints_the_next_key() {
        let sevens = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&sevens);
        let mut painter = painter(move |key, _| {
            if *key == 7 {
                counted.fetch_add(1, Ordering::SeqCst);
                panic!("boom");
            }
            Pixels::new(*key, 1)
        });
        assert_eq!(width(painter.want(&7, || 0)), None);
        painter.settle();
        for _ in 0..2 {
            assert_eq!(
                painter.want(&7, || panic!("asked twice")).err().as_deref(),
                Some("the painting stopped because of an internal error")
            );
        }
        assert_eq!(sevens.load(Ordering::SeqCst), 1);
        assert_eq!(width(painter.want(&8, || 0)), None);
        painter.settle();
        assert_eq!(width(painter.want(&8, || panic!("asked twice"))), Some(8));
    }
}
