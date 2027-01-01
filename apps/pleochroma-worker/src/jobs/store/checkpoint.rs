//! The checkpoint of a rendering job: the sum of the samples traced so far, saved so a stop or a
//! crash costs the slices since the last save and not the whole picture.
//!
//! # File layout
//!
//! `<id>.acc`, all numbers little-endian:
//!
//! | bytes | content |
//! |---|---|
//! | 0..4 | `PCK2` |
//! | 4..8 | width (`u32`) |
//! | 8..12 | height (`u32`) |
//! | 12..16 | samples per pixel done (`u32`) |
//! | 16..20 | [`RENDER_RECIPE_VERSION`] (`u32`) |
//! | 20..52 | the [`RenderIdentity`] of the job (SHA-256) |
//! | 52.. | `width * height` pixels of three `f32` |
//!
//! The file is written all or nothing (`write_atomic_with`), so a reader sees the old checkpoint
//! or the new one, never half of one.
//!
//! # What a sum belongs to
//!
//! A saved sum goes on only under the render it was traced by: the same recipe and the same
//! inputs. One reader ([`read`]) decides that, with the size, the sample count, the exact length
//! and finite numbers. Start-up recovery ([`inspect`]), the executor when it takes a job and the
//! render itself ([`load`]) all use it, so a job is never reported as resumable from a file its
//! render would refuse. A file that does not match is discarded: the job renders from the start.
//! A file of a later layout (`PCK3` to `PCK9`: a layout after this one takes the next digit) is
//! neither used nor touched. A file that cannot be read is an error, not a mismatch.

use crate::blocks::atomic_write::write_atomic_with;
use glam::Vec3;
use pleochroma_render_jobs::RenderJobFile;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fmt,
    fs::File,
    io::{self, BufReader, BufWriter, Read, Write},
    path::Path,
};

/// The version of the render's meaning: the same inputs under the same number add up to the same
/// samples.
///
/// It must rise in the same change as anything that makes one job file sum differently: the
/// sample sequence, a tracer or an estimator, a material or a lighting model, the camera or the
/// stone pose built from the scene, the light's turn about the camera, the Stone Shadow or the
/// Tray Reflection built from the scene, or a default a job file leaves out. It is not the
/// program's release number: two builds that render alike share their checkpoints.
pub(super) const RENDER_RECIPE_VERSION: u32 = 1;

const MAGIC: [u8; 4] = *b"PCK2";
/// The layout that says neither what was rendered nor how: its sums cannot be verified.
const UNVERIFIABLE_MAGIC: [u8; 4] = *b"PCK1";
/// Magic, width, height, samples done, recipe, identity.
const HEADER_BYTES: usize = 52;
/// Bytes of one pixel: three `f32`.
const PIXEL_BYTES: usize = 12;
/// Separates the digest of a job's inputs from every other digest of the same bytes.
const IDENTITY_DOMAIN: &[u8] = b"pleochroma-worker/checkpoint-inputs\0";

/// The digest of everything of a job that decides its samples.
///
/// It is the scene as the job file reads (after what reading switches off), in the canonical JSON
/// form of the scene: camera, lighting, material, planes and tools by value, the HDR map by its
/// content hash, and the sampling settings. The label, the color space (applied to the finished
/// sum) and the sample count (a later sample does not change an earlier one) are not part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderIdentity([u8; 32]);

impl RenderIdentity {
    /// The identity of `job`.
    ///
    /// # Errors
    ///
    /// The scene cannot be written as JSON.
    pub fn of(job: &RenderJobFile) -> Result<Self, serde_json::Error> {
        let scene = serde_json::to_vec(&job.scene)?;
        let mut hash = Sha256::new();
        hash.update(IDENTITY_DOMAIN);
        hash.update(&scene);
        Ok(Self(hash.finalize().into()))
    }
}

/// What a checkpoint must belong to, to be gone on from.
#[derive(Debug, Clone, Copy)]
pub(super) struct Resume {
    /// The inputs of the job now.
    pub(super) inputs: RenderIdentity,
    /// The size of its picture.
    pub(super) size: (u32, u32),
    /// Its samples per pixel.
    pub(super) samples_total: u32,
}

/// A job's picture so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    /// Samples per pixel the sum holds.
    pub done: u32,
    /// The sum of those samples per pixel.
    pub sum: Vec<Vec3>,
    /// The pixels that sum is missing light in because a field solve failed. They are kept in
    /// the state file, not in the checkpoint file: [`load`] leaves the set empty and
    /// `JobStore::load_checkpoint` fills it.
    pub lost: BTreeSet<u32>,
}

/// What the checkpoint of a job turned out to be.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Found<T> {
    /// There is no file.
    Absent,
    /// The contents are not a checkpoint of this job, for this reason.
    Invalid(&'static str),
    /// A layout this build does not know: the file is left as it is.
    LaterFormat,
    /// Every pixel was read and checked.
    Valid(T),
}

/// The error of a load that met a checkpoint of a later layout.
#[derive(Debug)]
struct LaterFormat;

impl fmt::Display for LaterFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the saved progress is in a format this server cannot read")
    }
}

impl std::error::Error for LaterFormat {}

/// The [`io::Error`] that carries a later layout through a load.
pub(super) fn later_format_error() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, LaterFormat)
}

/// Whether `error` is [`later_format_error`], and not a failure of the disk.
pub fn is_later_format(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync>::is::<LaterFormat>)
}

/// The pixels of a `size` picture, `None` when its checkpoint length does not fit the machine.
fn pixels_of(size: (u32, u32)) -> Option<usize> {
    let pixels = usize::try_from(u64::from(size.0) * u64::from(size.1)).ok()?;
    pixels.checked_mul(PIXEL_BYTES)?.checked_add(HEADER_BYTES)?;
    Some(pixels)
}

/// Writes the checkpoint of a `size` picture of the job `inputs` identifies, holding `done`
/// samples per pixel in `sum`.
///
/// # Errors
///
/// The I/O error of writing, or [`io::ErrorKind::InvalidData`] for a sum the reader would
/// refuse (not the job's size, or not finite); the old checkpoint is then untouched. An error
/// of the folder sync leaves the new file visible but not known to be durable.
pub(super) fn save(
    path: &Path,
    inputs: &RenderIdentity,
    size: (u32, u32),
    done: u32,
    sum: &[Vec3],
) -> io::Result<()> {
    if pixels_of(size) != Some(sum.len()) || !sum.iter().all(|pixel| pixel.is_finite()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the sum is not a finite picture of the job's size",
        ));
    }
    write_atomic_with(path, |file| {
        let mut out = BufWriter::new(file);
        out.write_all(&MAGIC)?;
        for number in [size.0, size.1, done, RENDER_RECIPE_VERSION] {
            out.write_all(&number.to_le_bytes())?;
        }
        out.write_all(&inputs.0)?;
        for pixel in sum {
            for lane in pixel.to_array() {
                out.write_all(&lane.to_le_bytes())?;
            }
        }
        out.flush()
    })
}

/// Fills `raw` from `source`; `false` when the source ends first.
fn fill(source: &mut impl Read, raw: &mut [u8]) -> io::Result<bool> {
    match source.read_exact(raw) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// The verdict on the magic of a file, `None` when it is the layout [`save`] writes.
const fn judge_magic(magic: [u8; 4]) -> Option<Found<u32>> {
    match magic {
        MAGIC => None,
        UNVERIFIABLE_MAGIC => Some(Found::Invalid("it does not say what was rendered")),
        [b'P', b'C', b'K', b'3'..=b'9'] => Some(Found::LaterFormat),
        _ => Some(Found::Invalid("it is not a checkpoint file")),
    }
}

/// Reads a whole checkpoint against `wanted`, handing each checked pixel to `keep`; the samples
/// done. This is the one decision whether a saved sum may be gone on from.
///
/// The pixels handed over count for nothing unless the answer is [`Found::Valid`].
///
/// # Errors
///
/// The error of `source`: the file may still be good.
pub(super) fn read(
    source: &mut impl Read,
    wanted: &Resume,
    mut keep: impl FnMut(Vec3),
) -> io::Result<Found<u32>> {
    // The magic first: a later layout may have a header of another length.
    let mut magic = [0_u8; 4];
    if !fill(source, &mut magic)? {
        return Ok(Found::Invalid("its header is cut off"));
    }
    if let Some(verdict) = judge_magic(magic) {
        return Ok(verdict);
    }
    let mut header = [0_u8; HEADER_BYTES - 4];
    if !fill(source, &mut header)? {
        return Ok(Found::Invalid("its header is cut off"));
    }
    let number = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let (width, height, done, recipe) = (number(0), number(4), number(8), number(12));
    if (width, height) != wanted.size {
        return Ok(Found::Invalid("it is of another picture size"));
    }
    if done == 0 || done > wanted.samples_total {
        return Ok(Found::Invalid("its sample count is out of range"));
    }
    if recipe != RENDER_RECIPE_VERSION {
        return Ok(Found::Invalid("it was rendered by another recipe"));
    }
    if header[16..] != wanted.inputs.0 {
        return Ok(Found::Invalid("it was rendered from other inputs"));
    }
    let Some(pixels) = pixels_of(wanted.size) else {
        return Ok(Found::Invalid("its picture is too large"));
    };
    let mut raw = [0_u8; PIXEL_BYTES];
    for _ in 0..pixels {
        if !fill(source, &mut raw)? {
            return Ok(Found::Invalid("its pixels are cut off"));
        }
        let lane = |at: usize| f32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]);
        let pixel = Vec3::new(lane(0), lane(4), lane(8));
        if !pixel.is_finite() {
            return Ok(Found::Invalid("it holds a number that is not finite"));
        }
        keep(pixel);
    }
    if fill(source, &mut [0_u8; 1])? {
        return Ok(Found::Invalid("bytes follow its last pixel"));
    }
    Ok(Found::Valid(done))
}

/// The file at `path` behind a bounded buffer, `None` when there is none.
fn open(path: &Path) -> io::Result<Option<BufReader<File>>> {
    match File::open(path) {
        Ok(file) => Ok(Some(BufReader::new(file))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The samples done in the checkpoint at `path`, checked like [`load`] without keeping the sum.
///
/// # Errors
///
/// The error of opening or reading the file.
pub(super) fn inspect(path: &Path, wanted: &Resume) -> io::Result<Found<u32>> {
    open(path)?.map_or(Ok(Found::Absent), |mut source| {
        read(&mut source, wanted, |_| {})
    })
}

/// The checkpoint at `path`, if it may be gone on from under `wanted`.
///
/// # Errors
///
/// The error of opening or reading the file.
pub(super) fn load(path: &Path, wanted: &Resume) -> io::Result<Found<Checkpoint>> {
    let Some(mut source) = open(path)? else {
        return Ok(Found::Absent);
    };
    let mut sum = Vec::with_capacity(pixels_of(wanted.size).unwrap_or(0));
    let found = read(&mut source, wanted, |pixel| sum.push(pixel))?;
    Ok(match found {
        Found::Absent => Found::Absent,
        Found::Invalid(why) => Found::Invalid(why),
        Found::LaterFormat => Found::LaterFormat,
        Found::Valid(done) => Found::Valid(Checkpoint {
            done,
            sum,
            lost: BTreeSet::new(),
        }),
    })
}
