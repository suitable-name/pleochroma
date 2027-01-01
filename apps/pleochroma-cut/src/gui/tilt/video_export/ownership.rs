//! A video destination has one stable owner and one exclusive writer. A generation is never
//! changed into another picture. When a newer one is there, the older one's own frames are
//! removed by the next run; a file of somebody else is never touched.
//!
//! A render job ([`VideoFolder::acquire`], [`VideoFolder::acquire_unique`]) can be continued
//! later, so it keeps on disk: the marker with its owner token, one manifest for the generation
//! and one for the revision of the frames, and a receipt with length and hash beside every frame
//! it wrote (the numbered copies of repeated pictures too, see `lay_out`). A video of the dialog
//! ([`VideoFolder::for_one_run`]) can never be continued: it has only the marker while it runs,
//! remembers its files in memory, and leaves no bookkeeping behind.

use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use crate::publish::{StagedFile, link_or_copy_new, move_new, stage_beside};
use pleochroma::{color::ColorSpace, render_setup::encode_png_with_icc};
use pleochroma_net::atomic_write::{Published, is_stage_name};
use pleochroma_render_jobs::paths::{FRAME_MARKER_FILE, marker_text, reserve_unique_folder};
use serde::{Deserialize, Serialize};

use super::{frames::frame_path, params::FramePlan};
use one_run::Keeping;
use records::{
    FrameRecord, frame_hash_of, matches_record, read_json, record_path, write_json,
};

mod cleanup;
mod lay_out;
mod one_run;
mod records;
mod release;

const VERSION: u32 = 1;
const GENERATION_FILE: &str = ".video-generation.json";
const REVISION_FILE: &str = ".video-revision.json";
const GENERATION_PREFIX: &str = "frames-generation-";
/// How long a resume waits for a holder that closes its descriptor momentarily, such as a
/// child process that inherited the lock between fork and exec, before reporting it in use.
const RESUME_LOCK_WAIT: Duration = Duration::from_millis(500);

/// One finished frame as it goes to disk.
pub(in crate::gui) struct FramePicture<'a> {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels, four bytes each.
    pub rgba: &'a [u8],
    /// The color space of the pixels.
    pub color_space: ColorSpace,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    version: u32,
    token: String,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Generation {
    owner: Owner,
    number: u64,
}

pub(in crate::gui) struct VideoFolder {
    root: PathBuf,
    owner: Owner,
    legacy: bool,
    keeping: Keeping,
    // OS locks release on process exit and unwinding. The file is never replaced, and only its
    // owner removes it, together with the folder.
    _lock: File,
}

impl VideoFolder {
    pub(in crate::gui) fn acquire(root: &Path, token: &str) -> io::Result<Self> {
        make_parent(root)?;
        match fs::create_dir(root) {
            Ok(()) => Self::claim(root, token, Keeping::ForLater),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                require_directory(root)?;
                let marker = root.join(FRAME_MARKER_FILE);
                match fs::symlink_metadata(&marker) {
                    Ok(meta) if meta.is_file() => Self::resume(root, token),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        // Explicitly selected empty directories are also safe to claim.
                        if fs::read_dir(root)?.next().is_some() {
                            return Err(foreign_folder(root));
                        }
                        Self::claim(root, token, Keeping::ForLater)
                    }
                    _ => Err(foreign_folder(root)),
                }
            }
            Err(error) => Err(error),
        }
    }

    pub(in crate::gui) fn acquire_unique(
        candidate: &Path,
        token: &str,
        reserved: &[PathBuf],
    ) -> io::Result<Self> {
        let root = Self::create_unique(candidate, reserved)?;
        Self::claim(&root, token, Keeping::ForLater)
    }

    /// Creates the folder at the first free name after `candidate` that is not `reserved`.
    fn create_unique(candidate: &Path, reserved: &[PathBuf]) -> io::Result<PathBuf> {
        make_parent(candidate)?;
        let mut claimed_roots = reserved.to_vec();
        loop {
            let root = reserve_unique_folder(candidate, &claimed_roots, &|path| {
                fs::symlink_metadata(path).is_ok()
            });
            match fs::create_dir(&root) {
                Ok(()) => return Ok(root),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    claimed_roots.push(root);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn claim(root: &Path, token: &str, keeping: Keeping) -> io::Result<Self> {
        let marker = root.join(FRAME_MARKER_FILE);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(marker)?;
        // A racer opening the just-created, empty marker will refuse the incomplete owner.
        file.lock()?;
        let owner = Owner {
            version: VERSION,
            token: token.to_owned(),
        };
        serde_json::to_writer(&mut file, &owner)?;
        file.flush()?;
        if matches!(keeping, Keeping::ForLater) {
            file.sync_all()?;
        }
        Ok(Self {
            root: root.to_path_buf(),
            owner,
            legacy: false,
            keeping,
            _lock: file,
        })
    }

    fn resume(root: &Path, token: &str) -> io::Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join(FRAME_MARKER_FILE))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(error)) => return Err(error),
                Err(TryLockError::WouldBlock) if start.elapsed() >= RESUME_LOCK_WAIT => {
                    return Err(io::Error::other(format!(
                        "The video folder {} is in use: lock acquisition failed because another owner holds it",
                        root.display()
                    )));
                }
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
            }
        }
        let mut bytes = Vec::new();
        (&mut file).take(4097).read_to_end(&mut bytes)?;
        let owner = Owner {
            version: VERSION,
            token: token.to_owned(),
        };
        let legacy = bytes == marker_text(token).as_bytes();
        if bytes.len() > 4096
            || (!legacy && serde_json::from_slice::<Owner>(&bytes).ok().as_ref() != Some(&owner))
        {
            return Err(foreign_folder(root));
        }
        Ok(Self {
            root: root.to_path_buf(),
            owner,
            legacy,
            keeping: Keeping::ForLater,
            _lock: file,
        })
    }

    pub(in crate::gui) fn root(&self) -> &Path {
        &self.root
    }

    /// The next run starts without frames. The new generation gets its revision from the run
    /// that uses it, so a restart needs no knowledge of how a job is prepared.
    pub(in crate::gui) fn restart(&self) -> io::Result<()> {
        let latest = self.latest()?;
        if let Some((dir, _)) = &latest {
            // A generation without a revision holds no frame yet. A damaged revision counts.
            match fs::symlink_metadata(dir.join(REVISION_FILE)) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error),
            }
        }
        let previous = latest.map_or(0, |(_, number)| number);
        let (dir, number) = self.new_generation_dir(previous)?;
        self.write_generation(&dir.join(GENERATION_FILE), number)
    }

    /// The receipt that names `frame` as this job's own frame of `generation`, of any revision.
    /// A file that does not read as a receipt is none.
    fn own_receipt(&self, frame: &Path, generation: u64) -> io::Result<Option<FrameRecord>> {
        let record = match read_json::<FrameRecord>(&record_path(frame)?) {
            Ok(record) => record,
            Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(record.filter(|record| {
            record.version == VERSION
                && record.owner == self.owner.token
                && record.generation == generation
                && frame.file_name().and_then(|name| name.to_str()) == Some(record.frame.as_str())
        }))
    }

    /// The frames of `revision` that `plan` asks for, and for every frame whether its picture
    /// is there already. A folder of one run holds nothing yet and writes no manifest.
    pub(in crate::gui) fn frames(
        &self,
        revision: &str,
        plan: &FramePlan,
    ) -> io::Result<(OwnedFrames<'_>, Vec<bool>)> {
        if matches!(self.keeping, Keeping::ThisRun(_)) {
            let owned = OwnedFrames {
                dir: self.root.clone(),
                number: 0,
                revision: revision.to_owned(),
                folder: self,
            };
            return Ok((owned, vec![false; plan.total()]));
        }
        let (dir, number) = match self.latest()? {
            Some((dir, number)) => {
                let key = dir.join(REVISION_FILE);
                match read_json::<String>(&key)? {
                    Some(found) if found == revision => {
                        let recovered = self.recover(
                            OwnedFrames {
                                dir,
                                number,
                                revision: revision.to_owned(),
                                folder: self,
                            },
                            plan,
                        )?;
                        self.remove_stages();
                        return Ok(recovered);
                    }
                    Some(found) => {
                        check_estimator(&found, revision)?;
                        self.create_generation(Some(number))?
                    }
                    // A generation that a restart opened.
                    None => (dir, number),
                }
            }
            None => self.create_generation(None)?,
        };
        write_json(&dir.join(REVISION_FILE), &revision)?;
        let recovered = self.recover(
            OwnedFrames {
                dir,
                number,
                revision: revision.to_owned(),
                folder: self,
            },
            plan,
        )?;
        // Only now: the recovery may still have finished a frame from its staged file.
        self.remove_stages();
        Ok(recovered)
    }

    /// Removes the staged files that a crash or a power cut left in the video folder and in
    /// its generations. The lock of this folder proves that no other writer is at work. What
    /// cannot be read or removed is logged and stays.
    fn remove_stages(&self) {
        let mut folders = vec![self.root.clone()];
        match self.numbered() {
            Ok(found) => folders.extend(
                found
                    .into_iter()
                    .filter(|(dir, number)| {
                        *number > 0
                            && self.matches_generation(dir, *number).unwrap_or_else(|error| {
                                tracing::warn!("Could not read {}: {error}", dir.display());
                                false
                            })
                    })
                    .map(|(dir, _)| dir),
            ),
            Err(error) => tracing::warn!("Could not read {}: {error}", self.root.display()),
        }
        for folder in folders {
            remove_stages_in(&folder);
        }
    }

    /// Looks at the picture of every pose, and at the numbered copies an earlier run left.
    fn recover<'a>(
        &'a self,
        old: OwnedFrames<'a>,
        plan: &FramePlan,
    ) -> io::Result<(OwnedFrames<'a>, Vec<bool>)> {
        let total = plan.total();
        let mut verified = Vec::with_capacity(total);
        let mut collision = false;
        for index in 0..total {
            let path = frame_path(&old.dir, index, total);
            if plan.is_repeat(index) {
                let picture = plan.picture_of(index);
                collision |= !old.copy_matches(&path, &frame_path(&old.dir, picture, total))?;
                // The picture came before its repeats.
                let there = verified.get(picture).copied().unwrap_or(false);
                verified.push(there);
                continue;
            }
            let state = old.recover_frame(&path)?;
            collision |= state == FrameState::Foreign;
            verified.push(state == FrameState::Verified);
        }
        if !collision {
            return Ok((old, verified));
        }
        // An altered or unrecorded frame stays byte-for-byte as found. Commit a new
        // generation only after carrying forward every verified frame from this one.
        let (dir, number) = self.new_generation_dir(old.number)?;
        write_json(&dir.join(REVISION_FILE), &old.revision)?;
        let new = OwnedFrames {
            dir,
            number,
            revision: old.revision.clone(),
            folder: self,
        };
        // The pictures only: the numbered copies are made again at the end.
        for (index, &exists) in verified.iter().enumerate() {
            if exists && !plan.is_repeat(index) {
                let source = frame_path(&old.dir, index, total);
                let target = frame_path(&new.dir, index, total);
                let receipt = old
                    .receipt(&source)?
                    .ok_or_else(|| io::Error::other("A frame receipt disappeared"))?;
                new.write_receipt(&target, receipt.len, receipt.hash, None, true)?;
                link_or_copy_new(&source, &target)?;
            }
        }
        self.write_generation(&new.dir.join(GENERATION_FILE), number)?;
        Ok((new, verified))
    }

    /// The folders that can hold a generation: the root as number 0 and every real folder with
    /// a generation's name, the highest number first.
    fn numbered(&self) -> io::Result<Vec<(PathBuf, u64)>> {
        let mut found = Vec::new();
        if !self.legacy {
            found.push((self.root.clone(), 0));
        }
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(number) = name.to_str().and_then(generation_number) else {
                continue;
            };
            // A link is not a folder here.
            if entry.file_type()?.is_dir() {
                found.push((entry.path(), number));
            }
        }
        found.sort_by_key(|&(_, number)| std::cmp::Reverse(number));
        Ok(found)
    }

    fn latest(&self) -> io::Result<Option<(PathBuf, u64)>> {
        for (dir, number) in self.numbered()? {
            if self.matches_generation(&dir, number)? {
                return Ok(Some((dir, number)));
            }
        }
        Ok(None)
    }

    fn matches_generation(&self, dir: &Path, number: u64) -> io::Result<bool> {
        Ok(read_json::<Generation>(&dir.join(GENERATION_FILE))?
            .is_some_and(|manifest| manifest.owner == self.owner && manifest.number == number))
    }

    fn create_generation(&self, previous: Option<u64>) -> io::Result<(PathBuf, u64)> {
        if previous.is_none()
            && !self.legacy
            && self.root.join(GENERATION_FILE).symlink_metadata().is_err()
        {
            let marker = self.root.join(GENERATION_FILE);
            match self.write_generation(&marker, 0) {
                Ok(()) => return Ok((self.root.clone(), 0)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        let (dir, number) = self.new_generation_dir(previous.unwrap_or(0))?;
        self.write_generation(&dir.join(GENERATION_FILE), number)?;
        Ok((dir, number))
    }

    fn new_generation_dir(&self, previous: u64) -> io::Result<(PathBuf, u64)> {
        let first = previous
            .checked_add(1)
            .ok_or_else(|| io::Error::other("No video frame generation is available"))?;
        for number in first..=u64::MAX {
            let dir = self.root.join(format!("{GENERATION_PREFIX}{number}"));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok((dir, number)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other("No video frame generation is available"))
    }

    fn write_generation(&self, marker: &Path, number: u64) -> io::Result<()> {
        write_json(
            marker,
            &Generation {
                owner: Owner {
                    version: VERSION,
                    token: self.owner.token.clone(),
                },
                number,
            },
        )
    }
}

/// A verified set of frame files bound to one live lock and one effective render revision.
pub(in crate::gui) struct OwnedFrames<'a> {
    dir: PathBuf,
    number: u64,
    revision: String,
    folder: &'a VideoFolder,
}

#[derive(Eq, PartialEq)]
enum FrameState {
    Missing,
    Verified,
    Foreign,
}

impl OwnedFrames<'_> {
    pub(in crate::gui) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The number of this generation; 0 is the video folder itself.
    pub(in crate::gui) const fn number(&self) -> u64 {
        self.number
    }

    /// How many frames of `plan` have their picture on disk. Each picture is read once.
    pub(in crate::gui) fn verified_count(&self, plan: &FramePlan) -> usize {
        let total = plan.total();
        let mut verified: Vec<bool> = Vec::with_capacity(total);
        for index in 0..total {
            let there = if plan.is_repeat(index) {
                verified.get(plan.picture_of(index)).copied().unwrap_or(false)
            } else {
                self.verify(&frame_path(&self.dir, index, total))
                    .unwrap_or_default()
            };
            verified.push(there);
        }
        verified.into_iter().filter(|&there| there).count()
    }

    /// Whether the numbered copy at `copy` of the picture at `picture` may stay: there is
    /// none, or it has the length and hash of the picture's receipt.
    fn copy_matches(&self, copy: &Path, picture: &Path) -> io::Result<bool> {
        match fs::symlink_metadata(copy) {
            Ok(_) => self
                .receipt(picture)?
                .map_or(Ok(false), |record| matches_record(copy, &record)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(error),
        }
    }

    fn verify(&self, dst: &Path) -> io::Result<bool> {
        let Some(record) = self.receipt(dst)? else {
            return Ok(false);
        };
        matches_record(dst, &record)
    }

    fn recover_frame(&self, dst: &Path) -> io::Result<FrameState> {
        let record = self.receipt(dst)?;
        match fs::symlink_metadata(dst) {
            Ok(_) => match record {
                Some(record) if matches_record(dst, &record)? => Ok(FrameState::Verified),
                _ => Ok(FrameState::Foreign),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let proof = record_path(dst)?;
                let Some(record) = record else {
                    return match fs::symlink_metadata(&proof) {
                        Ok(_) => Ok(FrameState::Foreign),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            Ok(FrameState::Missing)
                        }
                        Err(error) => Err(error),
                    };
                };
                if let Some(name) = &record.staged
                    && is_stage_name(name)
                    && matches_record(&self.dir.join(name), &record)?
                {
                    let staged = self.dir.join(name);
                    move_new(&staged, dst)?;
                    return Ok(FrameState::Verified);
                }
                // The receipt belongs to this generation but there is no complete frame left.
                fs::remove_file(proof)?;
                Ok(FrameState::Missing)
            }
            Err(error) => Err(error),
        }
    }

    fn receipt(&self, dst: &Path) -> io::Result<Option<FrameRecord>> {
        // An invalid receipt is foreign. Never rewrite or delete it.
        Ok(self
            .folder
            .own_receipt(dst, self.number)?
            .filter(|record| record.revision == self.revision))
    }

    pub(in crate::gui) fn publish_png(
        &self,
        dst: &Path,
        picture: &FramePicture<'_>,
    ) -> io::Result<()> {
        let bytes = encode_png_with_icc(
            picture.rgba,
            picture.width,
            picture.height,
            picture.color_space,
        )
        .map_err(io::Error::other)?;
        let mut stage = self.stage(dst)?;
        stage.write_all(&bytes)?;
        stage.finish()?;
        match &self.folder.keeping {
            Keeping::ForLater => {
                self.write_receipt(
                    dst,
                    bytes.len() as u64,
                    frame_hash_of(&bytes),
                    stage.path().file_name().and_then(|name| name.to_str()),
                    true,
                )?;
                Self::place(stage, dst).map(drop)
            }
            Keeping::ThisRun(written) => {
                let published = Self::place(stage, dst)?;
                written.borrow_mut().push(published);
                Ok(())
            }
        }
    }

    /// The staged file of the frame at `dst`, without a disk sync for a video of one run.
    fn stage(&self, dst: &Path) -> io::Result<StagedFile> {
        let stage = stage_beside(dst)?;
        Ok(match self.folder.keeping {
            Keeping::ForLater => stage,
            Keeping::ThisRun(_) => stage.unsynced(),
        })
    }

    /// Puts the finished stage at `dst`, never over a file.
    fn place(stage: StagedFile, dst: &Path) -> io::Result<Published> {
        stage.publish_new(dst).map_err(io::Error::from)
    }

    fn write_receipt(
        &self,
        dst: &Path,
        len: u64,
        hash: String,
        staged: Option<&str>,
        synced: bool,
    ) -> io::Result<()> {
        match fs::symlink_metadata(dst) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    dst.display().to_string(),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let frame = dst
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| io::Error::other("The video frame name is not valid Unicode"))?;
        let record = FrameRecord {
            version: VERSION,
            owner: self.folder.owner.token.clone(),
            generation: self.number,
            revision: self.revision.clone(),
            frame: frame.to_owned(),
            len,
            hash,
            staged: staged.map(str::to_owned),
        };
        if synced {
            return write_json(&record_path(dst)?, &record);
        }
        let proof = record_path(dst)?;
        let mut stage = stage_beside(&proof)?.unsynced();
        stage.write_all(&serde_json::to_vec(&record)?)?;
        stage.publish_new(&proof).map(drop).map_err(io::Error::from)
    }

    /// Removes the frames among `paths` that are this folder's own. A path without a file is
    /// skipped, so a path may come twice.
    pub(in crate::gui) fn discard(&self, paths: &[PathBuf]) -> io::Result<()> {
        if let Keeping::ThisRun(written) = &self.folder.keeping {
            let wanted: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
            for file in written.borrow().iter() {
                if wanted.contains(file.path()) {
                    file.withdraw()?;
                }
            }
            return Ok(());
        }
        for path in paths {
            let Some(record) = self.receipt(path)? else {
                continue;
            };
            match remove_proven(path, &record, &Published::withdraw) {
                Ok(true) => fs::remove_file(record_path(path)?)?,
                Ok(false) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// Removes the regular files of `folder` that carry the name of a staged file. No link is
/// followed.
fn remove_stages_in(folder: &Path) {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!("Could not read {}: {error}", folder.display());
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!("Could not read {}: {error}", folder.display());
                continue;
            }
        };
        let staged = entry.file_name().to_str().is_some_and(is_stage_name)
            && entry.file_type().is_ok_and(|kind| kind.is_file());
        if staged && let Err(error) = fs::remove_file(entry.path()) {
            tracing::warn!("Could not remove {}: {error}", entry.path().display());
        }
    }
}

/// Removes `frame` when it is the file that `record` describes. `false`: another file is there,
/// or one came while the hash was read; it stays.
fn remove_proven(
    frame: &Path,
    record: &FrameRecord,
    remove: &dyn Fn(&Published) -> io::Result<bool>,
) -> io::Result<bool> {
    if !fs::symlink_metadata(frame)?.is_file() {
        return Ok(false);
    }
    // Seen before the hash is read, so that a file put there meanwhile has another version.
    let seen = Published::observe(frame.to_path_buf())?;
    if !matches_record(frame, record)? {
        return Ok(false);
    }
    remove(&seen)
}

/// The number in the name of a generation's folder; a leading zero or a sign makes it none.
fn generation_number(name: &str) -> Option<u64> {
    let number = name.strip_prefix(GENERATION_PREFIX)?.parse::<u64>().ok()?;
    (number > 0 && name == format!("{GENERATION_PREFIX}{number}")).then_some(number)
}

fn make_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn require_directory(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err(foreign_folder(path))
    }
}

fn check_estimator(previous: &str, effective: &str) -> io::Result<()> {
    let path_estimator = |revision: &str| match revision.split_once(':') {
        Some(("branching", _)) => Some("branching"),
        Some(("collect", _)) => Some("collect"),
        _ => None,
    };
    if let (Some(recorded), Some(now)) = (path_estimator(previous), path_estimator(effective))
        && recorded != now
    {
        let options = if recorded == "collect" {
            " To continue these frames, run without the --path-cache and --persist-cache flags."
        } else {
            ""
        };
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "The video frames used the {recorded} estimator. This run uses {now}.{options} Use --restart or Restart in the app to render this generation again."
            ),
        ));
    }
    Ok(())
}

fn foreign_folder(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "The folder {} belongs to another render job or already holds frames from another export.",
            path.display()
        ),
    )
}

#[cfg(test)]
mod tests;
