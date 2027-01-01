//! The pictures of the color picker and of the "Start From..." gallery, off the window thread:
//! the color plane, the hue strip and the tiles.
//!
//! The gallery and the picker are never open together, so they share one worker on which the
//! newest request wins. It hands over finished pixel buffers; the window thread wraps them and
//! puts them where they belong ([`land`]).

use super::{
    actions,
    colors::SwatchStone,
    picker::hue_degree,
    preview::pixel_buffer,
    session::{Host, with_session},
};
use crate::{
    ColorPatternModel,
    bridge::pixel_buffer::rgba_image,
    gui::{latest_worker::LatestWorker, messages::MessageKind, thread_start::refusal_sentence},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_editor::color_pattern::{
    lch::{hue_strip, picker_plane},
    thumbs::pattern_thumbnail,
};
use slint::{ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer};
use std::sync::Arc;

/// The color plane's picture size in pixels.
const PLANE_SIZE: (usize, usize) = (280, 150);
/// The hue strip's picture size in pixels.
const STRIP_SIZE: (usize, usize) = (280, 16);
/// The edge of a thumbnail, pixels.
const THUMB_PX: usize = 96;

/// What the worker is asked to draw.
pub(super) enum PictureJob {
    /// The picker's color plane at a whole hue degree, with the hue strip when it is missing.
    Plane {
        session: u64,
        degree: i32,
        strip: bool,
    },
    /// The gallery's tiles that have no picture.
    Tiles {
        session: u64,
        tiles: Vec<TileJob>,
        host: Arc<GemMaterial>,
        path_mm: f64,
        width_mm: f64,
    },
}

/// One tile to draw.
pub(super) struct TileJob {
    /// The tile's id over all sections.
    pub id: String,
    /// The key of the picture it wants.
    pub key: u64,
    pub pattern: ColorPattern,
}

/// What a delivered picture is.
pub(super) enum Picture {
    /// The color plane of a hue degree.
    Plane { degree: i32 },
    /// The hue strip.
    Strip,
    /// The thumbnail of a gallery tile.
    Tile { id: String, key: u64 },
}

/// Posts a finished picture of a session to the UI thread.
pub(super) type PostPicture =
    Arc<dyn Fn(u64, Picture, SharedPixelBuffer<Rgba8Pixel>) + Send + Sync>;

/// Posts that the pictures of a session will not come.
pub(super) type PostFailure = Arc<dyn Fn(u64) + Send + Sync>;

/// The session a job is for.
const fn session_of(job: &PictureJob) -> u64 {
    match job {
        PictureJob::Plane { session, .. } | PictureJob::Tiles { session, .. } => *session,
    }
}

/// Draws `job`: the strip before the plane; the tiles one by one until `superseded` says, before
/// any tile but the first, that a newer job waits. A picture too large for the window is left
/// out.
pub(super) fn work(
    job: &PictureJob,
    superseded: &dyn Fn() -> bool,
    post: &mut dyn FnMut(u64, Picture, SharedPixelBuffer<Rgba8Pixel>),
) {
    match job {
        PictureJob::Plane {
            session,
            degree,
            strip,
        } => {
            if *strip
                && let Some(pixels) = pixel_buffer(&hue_strip(STRIP_SIZE.0, STRIP_SIZE.1))
            {
                post(*session, Picture::Strip, pixels);
            }
            let plane = picker_plane(f64::from(*degree), PLANE_SIZE.0, PLANE_SIZE.1);
            if let Some(pixels) = pixel_buffer(&plane) {
                post(*session, Picture::Plane { degree: *degree }, pixels);
            }
        }
        PictureJob::Tiles {
            session,
            tiles,
            host,
            path_mm,
            width_mm,
        } => {
            let stone = SwatchStone {
                path_mm: *path_mm,
                width_mm: *width_mm,
                host: Some(host),
            };
            for (at, tile) in tiles.iter().enumerate() {
                if at > 0 && superseded() {
                    return;
                }
                let thumbnail = pattern_thumbnail(&tile.pattern, &stone, THUMB_PX);
                if let Some(pixels) = pixel_buffer(&thumbnail) {
                    let picture = Picture::Tile {
                        id: tile.id.clone(),
                        key: tile.key,
                    };
                    post(*session, picture, pixels);
                }
            }
        }
    }
}

/// The thread that draws the pictures of the gallery and the picker.
pub(super) struct PictureWorker {
    worker: LatestWorker<PictureJob>,
    /// How many jobs were asked for.
    #[cfg(test)]
    pub(super) asked: std::cell::Cell<u32>,
}

impl PictureWorker {
    /// The worker; `post` and `post_failure` are called ON THE WORKER THREAD.
    pub(super) fn new(post: PostPicture, post_failure: PostFailure) -> Self {
        Self::of(LatestWorker::new(
            "color-pattern-pictures",
            session_of,
            move |job: PictureJob, turn| {
                work(
                    &job,
                    &|| turn.superseded(),
                    &mut |session, picture, pixels| post(session, picture, pixels),
                );
            },
            move |session, _| post_failure(session),
        ))
    }

    const fn of(worker: LatestWorker<PictureJob>) -> Self {
        Self {
            worker,
            #[cfg(test)]
            asked: std::cell::Cell::new(0),
        }
    }

    /// A worker whose thread is always refused.
    #[cfg(test)]
    pub(super) fn without_thread() -> Self {
        Self::of(LatestWorker::without_thread())
    }

    /// A worker that takes every job and never answers.
    #[cfg(test)]
    pub(super) fn idle() -> Self {
        Self::of(LatestWorker::new(
            "color-pattern-pictures",
            session_of,
            |_, _| {},
            |_, _| {},
        ))
    }

    /// Queues `job`, replacing a waiting one.
    ///
    /// # Errors
    ///
    /// The sentence for a thread that cannot start.
    pub(super) fn submit(&self, job: PictureJob) -> Result<(), String> {
        #[cfg(test)]
        self.asked.set(self.asked.get() + 1);
        match self.worker.submit(job) {
            Ok(_) => Ok(()),
            Err(refused) => {
                tracing::warn!(error = %refused.error, "Could not start the color pattern picture worker.");
                Err(refusal_sentence(
                    "The pictures of the gallery and the color picker could not be drawn",
                    &refused.error,
                ))
            }
        }
    }
}

/// Writes `image` into the gallery row of the tile `id`.
fn set_tile_image(model: &ColorPatternModel<'_>, id: &str, image: &Image) {
    for list in [
        model.get_typical_tiles(),
        model.get_template_tiles(),
        model.get_preset_tiles(),
    ] {
        let found = (0..list.row_count())
            .filter_map(|at| list.row_data(at).map(|row| (at, row)))
            .find(|(_, row)| row.id.as_str() == id);
        if let Some((at, mut row)) = found {
            row.image = image.clone();
            list.set_row_data(at, row);
            return;
        }
    }
}

/// A picture of `session` arrives on the UI thread: it is kept, and shown where it is still
/// wanted. Nothing happens for another session.
pub(super) fn land(
    host: &Host,
    session: u64,
    picture: Picture,
    pixels: SharedPixelBuffer<Rgba8Pixel>,
) {
    let model = host.window.global::<ColorPatternModel>();
    let image = rgba_image(pixels);
    with_session(host, |open| {
        if open.id != session {
            return;
        }
        match picture {
            Picture::Plane { degree } => {
                open.planes.put(degree, image.clone());
                if open.plane_asked == Some(degree) {
                    open.plane_asked = None;
                }
                if open
                    .picker
                    .as_ref()
                    .is_some_and(|state| hue_degree(state.lch[2]) == degree)
                {
                    model.set_picker_plane(image);
                }
            }
            Picture::Strip => {
                open.hue_strip = Some(image.clone());
                if open.picker.is_some() {
                    model.set_picker_hue_strip(image);
                }
            }
            Picture::Tile { id, key } => {
                if open.thumb_keys.get(&id) == Some(&key) {
                    set_tile_image(&model, &id, &image);
                    open.thumbs.keep(id, key, image);
                }
            }
        }
    });
}

/// The pictures of `session` will not come: says why, and lets the next hue ask again. Nothing
/// happens for another session.
pub(super) fn not_drawn(host: &Host, session: u64, sentence: &str) {
    let ours = with_session(host, |open| {
        if open.id != session {
            return false;
        }
        open.plane_asked = None;
        true
    });
    if ours == Some(true) {
        actions::notify(host, sentence, MessageKind::Error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MessageModel,
        gui::color_pattern::{preview::PreviewWorker, test_host},
        harness_support::refuse_next_thread,
    };
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::{cell::Cell, sync::mpsc, time::Duration};

    fn drawn(job: &PictureJob, superseded: &dyn Fn() -> bool) -> Vec<(String, u32, u32, Vec<u8>)> {
        let mut seen = Vec::new();
        work(job, superseded, &mut |_, picture, pixels| {
            let name = match picture {
                Picture::Plane { degree } => format!("plane {degree}"),
                Picture::Strip => "strip".to_owned(),
                Picture::Tile { id, .. } => id,
            };
            seen.push((
                name,
                pixels.width(),
                pixels.height(),
                pixels.as_bytes().to_vec(),
            ));
        });
        seen
    }

    fn tiles(ids: &[&str]) -> PictureJob {
        PictureJob::Tiles {
            session: 1,
            tiles: ids
                .iter()
                .map(|id| TileJob {
                    id: (*id).to_owned(),
                    key: 1,
                    pattern: template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL),
                })
                .collect(),
            host: Arc::new(GemMaterial::sapphire()),
            path_mm: 7.0,
            width_mm: 7.0,
        }
    }

    #[test]
    fn the_picture_worker_makes_planes_and_tiles_until_it_is_overtaken() {
        let never = || false;
        let both = drawn(
            &PictureJob::Plane {
                session: 1,
                degree: 30,
                strip: true,
            },
            &never,
        );
        let strip = pixel_buffer(&hue_strip(280, 16)).expect("fits");
        let plane = pixel_buffer(&picker_plane(30.0, 280, 150)).expect("fits");
        assert_eq!(both.len(), 2);
        assert_eq!((both[0].0.as_str(), both[0].1, both[0].2), ("strip", 280, 16));
        assert_eq!(both[0].3, strip.as_bytes());
        assert_eq!(
            (both[1].0.as_str(), both[1].1, both[1].2),
            ("plane 30", 280, 150)
        );
        assert_eq!(both[1].3, plane.as_bytes());

        let alone = drawn(
            &PictureJob::Plane {
                session: 1,
                degree: 30,
                strip: false,
            },
            &never,
        );
        assert_eq!(alone.len(), 1);

        let questions = Cell::new(0);
        let overtaken = drawn(&tiles(&["a", "b", "c"]), &|| {
            questions.set(questions.get() + 1);
            true
        });
        assert_eq!(overtaken.len(), 1);
        assert_eq!((overtaken[0].1, overtaken[0].2), (96, 96));
        assert_eq!(questions.get(), 1, "no question before the first tile");

        assert_eq!(drawn(&tiles(&[]), &never), [] as [(std::string::String, u32, u32, std::vec::Vec<u8>); 0]);
    }

    #[test]
    fn a_refused_thread_is_asked_for_again_by_the_next_request() {
        let (sender, answers) = mpsc::channel();
        let worker = PictureWorker::new(
            Arc::new(move |session, _, _| {
                let _ = sender.send(session);
            }),
            Arc::new(|_| {}),
        );
        let job = || PictureJob::Plane {
            session: 3,
            degree: 10,
            strip: false,
        };
        let fault = refuse_next_thread("color-pattern-pictures");
        assert!(worker.submit(job()).is_err());
        assert!(fault.reached());
        assert!(worker.submit(job()).is_ok());
        assert_eq!(answers.recv_timeout(Duration::from_secs(60)), Ok(3));
    }

    #[test]
    fn a_refused_gallery_picture_is_told_once_and_asked_again() {
        on_ui_thread(|| {
            const SENTENCE: &str =
                "The pictures of the gallery and the color picker could not be drawn";
            let t = test_host::open(test_host::solved_session());
            let message = t.host.window.global::<MessageModel>();
            let m = t.model();
            m.invoke_open_gallery();
            assert!(message.get_text().starts_with(&format!("{SENTENCE}: ")));
            assert!(m.get_gallery_open());
            assert!(m.get_template_tiles().row_count() > 0);
            m.invoke_close_gallery();

            m.invoke_open_picker(0);
            m.invoke_picker_lch_changed(50.0, 30.0, 30.0);
            assert_eq!(t.read(|s| s.plane_asked), None);
            let asked = t.host.preview.pictures.asked.get();
            m.invoke_picker_lch_changed(50.0, 30.0, 31.0);
            assert_eq!(t.host.preview.pictures.asked.get(), asked + 1);
            assert_eq!(t.read(|s| s.plane_asked), None);

            let t = test_host::open_with(test_host::solved_session(), |_| {
                (
                    crate::gui::color_pattern::colors::SolveWorker::without_thread(),
                    PreviewWorker::with_idle_pictures(),
                )
            });
            let message = t.host.window.global::<MessageModel>();
            let id = t.read(|s| s.id);
            let sentence = format!("{SENTENCE}.");
            not_drawn(&t.host, id + 1, &sentence);
            assert_eq!(message.get_text(), "");
            not_drawn(&t.host, id, &sentence);
            assert_eq!(message.get_text(), sentence.as_str());
        });
    }
}
