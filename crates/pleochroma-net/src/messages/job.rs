//! Durable server jobs (`render` feature only): a still picture the server renders on its
//! own schedule.
//!
//! The server keeps the finished picture for the client to fetch later, from this connection
//! or any later one, even after the client was disconnected or killed.
//!
//! A `FINAL_IMAGE_REQUEST` ties a render to its connection: if the client drops, the work is
//! cancelled and the result is gone. A job does not. The client submits the scene once, the
//! server stores it durably (one `*.job.json` file per job, the same file shape the
//! desktop render queue uses -- see `pleochroma-render-jobs`), renders it, and keeps the
//! PNG until its retention ends. The client reconnects at any time and asks.
//!
//! ```text
//! -> Job(Submit  { client_token, label, scene, samples, color_space })
//! <- JobResponse::Accepted(info)                       -- stored; `info.job_id` is the durable id
//! <- JobResponse::NeedAsset { content_hash }           -- the scene's HDR map is not on the server:
//! -> Job(PutAsset(header)) + one raw frame             --   upload it (same bounds and hash check
//! <- JobResponse::AssetStored { content_hash }         --   as `ASSET`), then submit again
//! -> Job(Status { job_id })      <- JobResponse::Info(info)
//! -> Job(Fetch  { job_id })      <- JobResponse::Result(info) + one raw PNG frame   (phase Done)
//! -> Job(Cancel { job_id })      <- JobResponse::Info(info)
//! -> Job(Delete { job_id })      <- JobResponse::Deleted { job_id }
//! -> Job(List)                   <- JobResponse::List(infos)
//! <- JobResponse::Error(ErrorMsg)                      -- any request; the connection stays usable
//! ```
//!
//! # Identity and ownership
//!
//! The durable id is NOT chosen by the client. The server derives it from the owner (the
//! client-certificate fingerprint of the authenticated connection) and the client's random
//! `client_token`: `SHA-256("pleochroma-job-v1" | owner | client_token)`, first 16 bytes.
//! Re-submitting the same token as the same owner therefore finds the same job (so a
//! `Submit` whose answer was lost is safe to repeat), no owner can address another owner's
//! job whatever id it sends, and an id leaks nothing about the token.
//!
//! The owner is persisted next to the job and checked on every request. A request for a
//! job that does not exist for this owner is answered [`error_codes::JOB_UNKNOWN`] whether
//! the job is missing or belongs to someone else.
//!
//! # Lifecycle
//!
//! `Queued` -> `Running` -> `Done` | `Failed` | `Cancelled`. A server restart turns a
//! job that was `Running` back into `Queued` (its picture is re-rendered from sample 0; the
//! render is deterministic) and leaves terminal jobs as they were. A finished job is kept for
//! the server's retention (default 7 days) after it ended; [`JobInfo::expires_unix`] says
//! when. A job past its retention is deleted and answers `JOB_UNKNOWN`.
//!
//! A scene with color zones (`GemMaterial::zoning`) travels beside the scene and is not part
//! of a job; [`JobSubmit::check_shape`] refuses to send one.

use super::{ErrorMsg, WireColorSpace, asset::AssetHeader};
use crate::{framing, scene::SceneState};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The identity of a job: 16 bytes, shown as 32 lowercase hexadecimal characters.
pub type JobId = [u8; 16];

/// The most samples per pixel one job may ask for.
pub const MAX_JOB_SAMPLES: u32 = 32_768;
/// The most characters of a job's label.
pub const MAX_JOB_LABEL_CHARS: usize = 120;
/// The most jobs one [`JobResponse::List`] carries.
pub const MAX_JOB_LIST: usize = 64;
/// The largest result PNG a client accepts (64 MiB).
pub const MAX_JOB_RESULT_LEN: u32 = 64 * 1024 * 1024;

/// How far a job has come. Variant order is wire-load-bearing; append only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobPhase {
    /// Stored, waiting for the render lane.
    Queued,
    /// Rendering now.
    Running,
    /// Finished; the PNG can be fetched until the job expires.
    Done,
    /// Stopped by an error; [`JobInfo::note`] says which.
    Failed,
    /// Stopped by the owner.
    Cancelled,
}

impl JobPhase {
    /// Whether the job will not change any more.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }

    /// The word shown to people.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Running => "Running",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

/// What the server tells a client about one job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobInfo {
    /// The durable id.
    pub job_id: JobId,
    /// How far the job has come.
    pub phase: JobPhase,
    /// Samples per pixel traced so far (rounded down to whole render steps).
    pub samples_done: u32,
    /// Samples per pixel the job asks for.
    pub samples_total: u32,
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// The label the client gave it.
    pub label: String,
    /// When the server stored it, in unix seconds.
    pub created_unix: i64,
    /// When it reached a terminal phase, in unix seconds.
    pub finished_unix: Option<i64>,
    /// When a terminal job will be deleted, in unix seconds.
    pub expires_unix: Option<i64>,
    /// The PNG's size in bytes, once the job is `Done`.
    pub result_len: Option<u32>,
    /// Why the job failed, that a restart re-queued it, or what a finished Ray-Traced picture
    /// leaves out. Empty when there is nothing to say.
    pub note: String,
}

/// `-> Job(Submit)`: the scene and render settings of a new job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobSubmit {
    /// 16 random bytes the client keeps; submitting the same token again returns the same job.
    pub client_token: [u8; 16],
    /// A short name for the job list.
    pub label: String,
    /// The fully resolved scene; its `width` x `height` is the picture size.
    pub scene: SceneState,
    /// Samples per pixel, from sample 0.
    pub samples: u32,
    /// The color space the PNG is tone-mapped into.
    pub color_space: WireColorSpace,
}

impl JobSubmit {
    /// Checks the parts of the submission that need no scene knowledge.
    ///
    /// # Errors
    ///
    /// A sentence naming the first broken rule.
    pub fn check_shape(&self) -> Result<(), String> {
        if self.samples == 0 || self.samples > MAX_JOB_SAMPLES {
            return Err(format!(
                "a job must ask for between 1 and {MAX_JOB_SAMPLES} samples per pixel (got {})",
                self.samples
            ));
        }
        if self.scene.engine.is_ray()
            && (!pleochroma::renderer::engine::AA_TAP_CHOICES
                .contains(&self.scene.engine.ray.aa_taps)
                || self.samples != u32::from(self.scene.engine.ray.aa_taps))
        {
            return Err(
                "a Ray-Traced job must request exactly its 1, 4, 8 or 16 AA taps".to_owned(),
            );
        }
        if self.label.chars().count() > MAX_JOB_LABEL_CHARS {
            return Err(format!(
                "a job label is at most {MAX_JOB_LABEL_CHARS} characters"
            ));
        }
        if self.scene.width == 0 || self.scene.height == 0 {
            return Err("a job's picture size must be positive".to_owned());
        }
        if self.scene.material.zoning.is_some() {
            return Err("a job cannot carry a scene with color zones".to_owned());
        }
        Ok(())
    }
}

/// The request half of the job family, wrapped in `ClientMessage::Job`. Variant order is
/// wire-load-bearing; append only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JobRequest {
    /// Store a new job (or find the one this token already made).
    Submit(Box<JobSubmit>),
    /// Upload the HDR asset a [`JobResponse::NeedAsset`] asked for; one raw frame of
    /// `header.len` bytes follows.
    PutAsset(AssetHeader),
    /// Ask how a job stands.
    Status {
        /// The job.
        job_id: JobId,
    },
    /// Fetch a `Done` job's PNG.
    Fetch {
        /// The job.
        job_id: JobId,
    },
    /// Stop a queued or running job.
    Cancel {
        /// The job.
        job_id: JobId,
    },
    /// Delete a job and its result now.
    Delete {
        /// The job.
        job_id: JobId,
    },
    /// List this owner's jobs, newest first.
    List,
}

/// The server's single reply to a [`JobRequest`] -- see the module doc comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobResponse {
    /// The job is stored (new, or already there for this token).
    Accepted(Box<JobInfo>),
    /// The scene's HDR map is not on the server; upload it with `PutAsset`, then submit again.
    NeedAsset {
        /// The map's content hash.
        content_hash: super::ContentHash,
    },
    /// The `PutAsset` bytes were verified and stored.
    AssetStored {
        /// The stored asset's content hash.
        content_hash: super::ContentHash,
    },
    /// How a job stands.
    Info(Box<JobInfo>),
    /// A `Done` job's PNG follows as one raw frame of `info.result_len` bytes.
    Result(Box<JobInfo>),
    /// This owner's jobs, newest first, at most [`MAX_JOB_LIST`].
    List(Vec<JobInfo>),
    /// The job was deleted.
    Deleted {
        /// The job.
        job_id: JobId,
    },
    /// The request failed; the connection stays usable.
    Error(ErrorMsg),
}

/// `job_id` as 32 lowercase hexadecimal characters.
#[must_use]
pub fn job_id_hex(job_id: &JobId) -> String {
    crate::hex::encode(job_id)
}

/// Reads 32 lowercase hexadecimal characters back into a [`JobId`]; upper case is refused,
/// so an id has one spelling.
#[must_use]
pub fn parse_job_id_hex(text: &str) -> Option<JobId> {
    if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return None;
    }
    crate::hex::decode_array::<16>(text)
}

/// The durable id of the job `client_token` makes for `owner`; see the module doc comment.
#[must_use]
pub fn derive_job_id(owner: &str, client_token: &[u8; 16]) -> JobId {
    let mut hasher = Sha256::new();
    hasher.update(b"pleochroma-job-v1");
    hasher.update((owner.len() as u64).to_le_bytes());
    hasher.update(owner.as_bytes());
    hasher.update(client_token);
    let digest: [u8; 32] = hasher.finalize().into();
    let mut id = [0_u8; 16];
    id.copy_from_slice(&digest[..16]);
    id
}

/// The `postcard` index of `ClientMessage::Job`.
const JOB_MESSAGE_INDEX: u8 = 10;
/// The `postcard` index of `JobResponse::Result`.
const JOB_RESULT_INDEX: u8 = 4;

/// The encoding of a single-field tuple variant: its `index`, then `value`'s encoding. That is
/// what a `Box<T>` field of an enum variant encodes to, without boxing a clone of `value`.
fn tagged<T: Serialize>(index: u8, value: &T) -> Result<Vec<u8>, super::NetError> {
    let body = postcard::to_allocvec(value)?;
    let mut bytes = Vec::with_capacity(body.len() + 1);
    bytes.push(index);
    bytes.extend_from_slice(&body);
    Ok(bytes)
}

/// Writes `request` as a tagged `ClientMessage::Job` frame.
///
/// # Errors
///
/// [`super::NetError`] if encoding or writing fails, including `FrameTooLarge` (before
/// anything is written) when the encoding is over the control-frame bound every reader
/// applies.
pub fn write_job_request<W: std::io::Write>(
    writer: &mut W,
    request: &JobRequest,
) -> Result<(), super::NetError> {
    let bytes = tagged(JOB_MESSAGE_INDEX, request)?;
    super::codec::write_control_frame(writer, &bytes)
}

/// Writes a `PutAsset` request: the tagged header, then `bytes` as one raw frame.
///
/// # Errors
///
/// [`super::NetError`] with `FrameTooLarge` when `bytes` exceeds [`super::MAX_ASSET_LEN`],
/// else whatever writing fails with.
pub fn write_job_asset<W: std::io::Write>(
    writer: &mut W,
    bytes: &[u8],
) -> Result<(), super::NetError> {
    write_job_asset_with_hash(writer, bytes, &super::content_hash(bytes))
}

/// [`write_job_asset`] for a caller that already holds the asset's content hash (the name
/// the asset is cached under), so the bytes are not hashed a second time.
///
/// `hash` must be `content_hash(bytes)`: the server verifies it and refuses the asset
/// otherwise.
///
/// # Errors
///
/// As [`write_job_asset`].
pub fn write_job_asset_with_hash<W: std::io::Write>(
    writer: &mut W,
    bytes: &[u8],
    hash: &super::ContentHash,
) -> Result<(), super::NetError> {
    let len = framing::checked_frame_len(bytes.len(), super::MAX_ASSET_LEN)?;
    let header = AssetHeader {
        content_hash: *hash,
        len,
    };
    write_job_request(writer, &JobRequest::PutAsset(header))?;
    framing::write_frame(writer, bytes)?;
    Ok(())
}

/// Writes `response` as one frame that starts with the job family tag
/// ([`super::ReplyTag::Job`]).
///
/// # Errors
///
/// [`super::NetError`] if encoding or writing fails.
pub fn write_job_response<W: std::io::Write>(
    writer: &mut W,
    response: &JobResponse,
) -> Result<(), super::NetError> {
    super::write_single_reply(writer, response)
}

/// Writes a `Result` response for `info` followed by the PNG as one raw frame.
///
/// `png.len()` must equal `info.result_len`.
///
/// # Errors
///
/// [`super::NetError`] if writing fails, or `FrameTooLarge` when the PNG exceeds
/// [`MAX_JOB_RESULT_LEN`].
pub fn write_job_result<W: std::io::Write>(
    writer: &mut W,
    info: &JobInfo,
    png: &[u8],
) -> Result<(), super::NetError> {
    framing::checked_frame_len(png.len(), MAX_JOB_RESULT_LEN)?;
    let mut bytes = tagged(JOB_RESULT_INDEX, info)?;
    bytes.insert(0, super::ReplyTag::Job.byte());
    super::codec::write_control_frame(writer, &bytes)?;
    framing::write_frame(writer, png)?;
    Ok(())
}

/// Reads one [`JobResponse`]: a frame that starts with the job family tag. A stream event is
/// [`super::NetError::StrayStreamEvent`], a reply of another family
/// [`super::NetError::WrongReplyFamily`].
///
/// # Errors
///
/// [`super::NetError`] if reading or decoding fails, or the frame is not a job reply.
pub fn read_job_response<R: std::io::Read>(reader: &mut R) -> Result<JobResponse, super::NetError> {
    super::read_single_reply_frame::<R, JobResponse>(reader)?.into_reply()
}

/// Why the PNG frame of a [`JobResponse::Result`] could not be used. Each variant says
/// whether the frame was consumed.
#[derive(Debug)]
#[non_exhaustive]
pub enum JobResultError {
    /// The response promises no result (`result_len` is `None`). Nothing was read; the stream
    /// is in sync.
    NoResult,
    /// The promised length is over [`MAX_JOB_RESULT_LEN`]. Nothing was read, so the frame is
    /// still on the stream: the connection must be dropped.
    TooLarge,
    /// The frame carried `actual` bytes where `promised` were promised, and was shorter. The
    /// whole frame was consumed; the stream is in sync.
    LengthMismatch {
        /// The promised length.
        promised: u32,
        /// The frame's length.
        actual: usize,
    },
    /// Reading the frame failed (including a frame longer than promised, refused from its
    /// length prefix): the stream is not in sync and the connection must be dropped.
    Framing(framing::FramingError),
}

impl std::fmt::Display for JobResultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoResult => write!(f, "the job response carries no result"),
            Self::TooLarge => write!(f, "the job result exceeds the client's size limit"),
            Self::LengthMismatch { .. } => write!(
                f,
                "the job result differs in length from what the server promised"
            ),
            Self::Framing(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for JobResultError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Framing(e) => Some(e),
            Self::NoResult | Self::TooLarge | Self::LengthMismatch { .. } => None,
        }
    }
}

/// Reads the PNG frame that follows a [`JobResponse::Result`], checking it against `info`.
///
/// The length is bounded by [`MAX_JOB_RESULT_LEN`] and by `info.result_len` before anything
/// is allocated.
///
/// # Errors
///
/// See [`JobResultError`], which also says whether the stream is still in sync.
pub fn read_job_result_checked<R: std::io::Read>(
    reader: &mut R,
    info: &JobInfo,
) -> Result<Vec<u8>, JobResultError> {
    let promised = info.result_len.ok_or(JobResultError::NoResult)?;
    if promised > MAX_JOB_RESULT_LEN {
        return Err(JobResultError::TooLarge);
    }
    let bytes = framing::read_frame_bounded(reader, promised).map_err(JobResultError::Framing)?;
    if u32::try_from(bytes.len()).ok() != Some(promised) {
        return Err(JobResultError::LengthMismatch {
            promised,
            actual: bytes.len(),
        });
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{ClientMessage, codec::write_message, read_message};

    fn scene() -> SceneState {
        crate::messages::test_scene::scene(8, 6)
    }

    fn submit() -> JobSubmit {
        JobSubmit {
            client_token: [7; 16],
            label: "Round brilliant".to_owned(),
            scene: scene(),
            samples: 64,
            color_space: WireColorSpace::DisplayP3,
        }
    }

    fn info(phase: JobPhase) -> JobInfo {
        JobInfo {
            job_id: [9; 16],
            phase,
            samples_done: 32,
            samples_total: 64,
            width: 8,
            height: 6,
            label: "Round brilliant".to_owned(),
            created_unix: 1_791_302_580,
            finished_unix: phase.is_terminal().then_some(1_791_302_700),
            expires_unix: phase.is_terminal().then_some(1_791_907_500),
            result_len: (phase == JobPhase::Done).then_some(4),
            note: String::new(),
        }
    }

    #[test]
    fn ray_job_submissions_require_the_complete_fixed_tap_set() {
        let mut submission = submit();
        submission.scene.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
        for taps in pleochroma::renderer::engine::AA_TAP_CHOICES {
            submission.scene.engine.ray.aa_taps = taps;
            submission.samples = u32::from(taps);
            assert!(submission.check_shape().is_ok());
            submission.samples += 1;
            assert!(submission.check_shape().is_err());
            submission.samples = u32::from(taps).saturating_sub(1);
            assert!(submission.check_shape().is_err());
        }
        submission.scene.engine.ray.aa_taps = 3;
        submission.samples = 3;
        assert!(submission.check_shape().is_err());
    }

    #[test]
    fn every_request_round_trips_inside_the_client_message_envelope() {
        let requests = vec![
            JobRequest::Submit(Box::new(submit())),
            JobRequest::PutAsset(AssetHeader {
                content_hash: [3; 32],
                len: 12,
            }),
            JobRequest::Status { job_id: [1; 16] },
            JobRequest::Fetch { job_id: [2; 16] },
            JobRequest::Cancel { job_id: [3; 16] },
            JobRequest::Delete { job_id: [4; 16] },
            JobRequest::List,
        ];
        for request in requests {
            let mut wire = Vec::new();
            write_job_request(&mut wire, &request).unwrap();
            let decoded: ClientMessage = read_message(&mut std::io::Cursor::new(wire)).unwrap();
            assert_eq!(decoded, ClientMessage::Job(Box::new(request)));
        }
    }

    /// Appended after `ZoningPayload` (index 9): older indices do not move.
    #[test]
    fn the_job_variant_is_appended_at_index_ten() {
        let tagged =
            postcard::to_allocvec(&ClientMessage::Job(Box::new(JobRequest::List))).unwrap();
        assert_eq!(tagged[0], 10);
        assert_eq!(
            postcard::to_allocvec(&ClientMessage::Ping { nonce: 1 }).unwrap()[0],
            4
        );
    }

    #[test]
    fn every_response_round_trips() {
        let responses = vec![
            JobResponse::Accepted(Box::new(info(JobPhase::Queued))),
            JobResponse::NeedAsset {
                content_hash: [5; 32],
            },
            JobResponse::AssetStored {
                content_hash: [6; 32],
            },
            JobResponse::Info(Box::new(info(JobPhase::Running))),
            JobResponse::Result(Box::new(info(JobPhase::Done))),
            JobResponse::List(vec![info(JobPhase::Done), info(JobPhase::Failed)]),
            JobResponse::Deleted { job_id: [8; 16] },
            JobResponse::Error(ErrorMsg {
                code: crate::messages::error_codes::JOB_UNKNOWN,
                message: "no such job".to_owned(),
                request_id: None,
            }),
        ];
        for response in responses {
            let mut wire = Vec::new();
            write_job_response(&mut wire, &response).unwrap();
            assert_eq!(wire[4], crate::messages::ReplyTag::Job.byte());
            let decoded = read_job_response(&mut std::io::Cursor::new(wire)).unwrap();
            assert_eq!(decoded, response);
        }
    }

    #[test]
    fn a_result_is_followed_by_exactly_its_png_frame() {
        let png = vec![0x89, b'P', b'N', b'G'];
        let done = info(JobPhase::Done);
        let mut wire = Vec::new();
        write_job_result(&mut wire, &done, &png).unwrap();
        let mut cursor = std::io::Cursor::new(wire);
        let JobResponse::Result(read_info) = read_job_response(&mut cursor).unwrap() else {
            panic!("expected a Result response");
        };
        assert_eq!(*read_info, done);
        assert_eq!(
            read_job_result_checked(&mut cursor, &read_info).unwrap(),
            png
        );

        // A frame longer than the promise is refused from the frame header alone.
        let mut lying = done.clone();
        lying.result_len = Some(2);
        let mut wire = Vec::new();
        framing::write_frame(&mut wire, &png).unwrap();
        assert!(read_job_result_checked(&mut std::io::Cursor::new(wire), &lying).is_err());
        // A job that is not done promises nothing.
        assert!(
            read_job_result_checked(
                &mut std::io::Cursor::new(Vec::new()),
                &info(JobPhase::Queued)
            )
            .is_err()
        );
    }

    #[test]
    fn put_asset_sends_a_verified_header_then_the_bytes() {
        let bytes = b"IXENVMAP and more".to_vec();
        let mut wire = Vec::new();
        write_job_asset(&mut wire, &bytes).unwrap();
        let mut cursor = std::io::Cursor::new(wire);
        let ClientMessage::Job(request) = read_message(&mut cursor).unwrap() else {
            panic!("expected a Job message");
        };
        let JobRequest::PutAsset(header) = *request else {
            panic!("expected PutAsset");
        };
        assert_eq!(header.content_hash, crate::messages::content_hash(&bytes));
        assert_eq!(
            crate::messages::read_asset_payload(&mut cursor, &header).unwrap(),
            bytes
        );
    }

    /// the known-hash job upload carries the given hash as is; a marker that is not the
    /// content hash shows the bytes were not hashed again.
    #[test]
    fn the_known_hash_job_upload_does_not_rehash() {
        let bytes = b"IXENVMAP and more".to_vec();
        let marker = [0x5Au8; 32];
        let mut wire = Vec::new();
        write_job_asset_with_hash(&mut wire, &bytes, &marker).unwrap();
        let ClientMessage::Job(request) = read_message(&mut std::io::Cursor::new(wire)).unwrap()
        else {
            panic!("expected a Job message");
        };
        let JobRequest::PutAsset(header) = *request else {
            panic!("expected PutAsset");
        };
        assert_eq!(header.content_hash, marker);
    }

    #[test]
    fn job_ids_are_owner_scoped_stable_and_hex_round_trips() {
        let token = [0x42; 16];
        let id = derive_job_id("certificate:aa", &token);
        assert_eq!(id, derive_job_id("certificate:aa", &token));
        assert_ne!(id, derive_job_id("certificate:bb", &token));
        assert_ne!(id, derive_job_id("certificate:aa", &[0x43; 16]));
        // The owner is length-framed, so a token cannot be shifted into the owner.
        assert_ne!(
            derive_job_id("a", &[b'b'; 16]),
            derive_job_id("ab", &[b'b'; 16])
        );
        let hex = job_id_hex(&id);
        assert_eq!(hex.len(), 32);
        assert!(
            hex.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert_eq!(parse_job_id_hex(&hex), Some(id));
        let shorter = &hex[..31];
        let uppercase = hex.to_uppercase();
        let longer = format!("{hex}0");
        for bad in ["", "zz", shorter, uppercase.as_str(), longer.as_str()] {
            assert_eq!(parse_job_id_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn submissions_are_checked_for_shape() {
        assert!(submit().check_shape().is_ok());
        let mut zero = submit();
        zero.samples = 0;
        assert!(zero.check_shape().is_err());
        let mut many = submit();
        many.samples = MAX_JOB_SAMPLES + 1;
        assert!(many.check_shape().is_err());
        let mut long = submit();
        long.label = "x".repeat(MAX_JOB_LABEL_CHARS + 1);
        assert!(long.check_shape().is_err());
        let mut empty = submit();
        empty.scene.width = 0;
        assert!(empty.check_shape().is_err());
    }

    /// the sending side's shape check owns the "no zoned job scene" rule.
    #[test]
    fn a_zoned_scene_is_refused_by_the_shape_check() {
        use pleochroma::optics::{
            absorption::AbsorptionTensor,
            zoning::{ZoneAbsorption, ZonedAbsorption},
        };
        let mut zoned = submit();
        zoned.scene.material =
            zoned
                .scene
                .material
                .with_zoning(ZonedAbsorption::new(ZoneAbsorption::per_mm(
                    AbsorptionTensor::isotropic(vec![]),
                )));
        assert!(zoned.check_shape().is_err());
    }

    /// the writers take a borrow and serialize straight from it (no clone to box the
    /// request or the info); they write the bytes the tagged message encodes to.
    #[test]
    fn the_unboxed_writers_match_the_tagged_encoding() {
        let request = JobRequest::Submit(Box::new(submit()));
        let mut direct = Vec::new();
        write_job_request(&mut direct, &request).unwrap();
        let mut boxed = Vec::new();
        write_message(&mut boxed, &ClientMessage::Job(Box::new(request))).unwrap();
        assert_eq!(direct, boxed);

        let done = info(JobPhase::Done);
        let png = vec![1, 2, 3, 4];
        let mut direct = Vec::new();
        write_job_result(&mut direct, &done, &png).unwrap();
        let mut boxed = Vec::new();
        write_job_response(&mut boxed, &JobResponse::Result(Box::new(done))).unwrap();
        framing::write_frame(&mut boxed, &png).unwrap();
        assert_eq!(direct, boxed);
    }

    /// a result error says whether the PNG frame was consumed.
    #[test]
    fn a_result_error_says_whether_the_frame_was_consumed() {
        let png = vec![0x89, b'P', b'N', b'G'];
        let mut promised = info(JobPhase::Done);
        promised.result_len = Some(8);
        let mut wire = Vec::new();
        framing::write_frame(&mut wire, &png).unwrap();
        let mut cursor = std::io::Cursor::new(wire);
        let err = read_job_result_checked(&mut cursor, &promised).unwrap_err();
        assert!(
            matches!(
                err,
                JobResultError::LengthMismatch {
                    promised: 8,
                    actual: 4
                }
            ),
            "{err:?}"
        );
        assert_eq!(
            usize::try_from(cursor.position()).unwrap(),
            cursor.get_ref().len(),
            "a shorter frame is consumed whole"
        );
        assert!(matches!(
            read_job_result_checked(
                &mut std::io::Cursor::new(Vec::new()),
                &info(JobPhase::Queued)
            ),
            Err(JobResultError::NoResult)
        ));
    }

    mod index_tests;
}
