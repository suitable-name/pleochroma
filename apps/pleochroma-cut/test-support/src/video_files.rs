//! Gives the videos on disk the names of today's upload order.
//!
//! A lesson added in the middle of the tutorial browser shifts every number after it. A rename
//! changes no content, so the files of every lesson get their new names before filming. When a
//! file already has the new name, the one under the old number is the older copy; it goes to
//! `superseded/`, since the folder belongs to the owner and nothing in it is deleted.

use crate::{
    recording_publish::RECORDING_FILES,
    video_numbering::{Numbered, stem_in},
};
use pleochroma_net::atomic_write::move_new;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The files of one video: those of one stem in one section folder.
struct VideoSet {
    folder: String,
    stem: String,
    id: String,
    extensions: Vec<&'static str>,
    /// The latest modification time of its files.
    modified: SystemTime,
}

impl VideoSet {
    /// The path of the files relative to the output folder, without extension.
    fn path(&self) -> PathBuf {
        Path::new(&self.folder).join(&self.stem)
    }

    /// `folder/stem`, as a message writes it.
    fn label(&self) -> String {
        format!("{}/{}", self.folder, self.stem)
    }
}

/// Whether `name` is the folder of a section: two digits, a dash and at least one more
/// character.
pub(crate) const fn is_section_folder(name: &str) -> bool {
    matches!(
        name.as_bytes(),
        [first, second, b'-', _, ..] if first.is_ascii_digit() && second.is_ascii_digit()
    )
}

/// The stem, the id and the extension of a video file named `<digits>-<id>.<extension>`.
///
/// `None` for every other name, also for `045-x.new.mp4`: a finished video that waits for the
/// owner.
pub(crate) fn video_file(name: &str) -> Option<(&str, &str, &'static str)> {
    let (stem, extension) = name.split_once('.')?;
    let extension = RECORDING_FILES
        .iter()
        .copied()
        .find(|known| *known == extension)?;
    let (number, id) = stem.split_once('-')?;
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) && !id.is_empty())
        .then_some((stem, id, extension))
}

/// Gives the files in `out` the numbers of `order`; one sentence for each set it moved, set aside
/// or could not name.
///
/// # Errors
///
/// `out` or one of its section folders cannot be read. A missing `out` holds no files.
pub fn renumber(out: &Path, order: &[Numbered]) -> io::Result<Vec<String>> {
    let mut misnamed: Vec<VideoSet> = video_sets(out)?
        .into_iter()
        .filter(|set| stem_in(order, &set.id).is_none_or(|wanted| wanted != set.path()))
        .collect();
    // The newest first: it is the one that takes the name.
    misnamed.sort_by(|a, b| (b.modified, &b.stem).cmp(&(a.modified, &a.stem)));
    let mut sentences = Vec::new();
    for set in &misnamed {
        let old = set.label();
        let Some(wanted) = stem_in(order, &set.id) else {
            sentences.push(format!("{old} belongs to no tutorial"));
            continue;
        };
        sentences.push(match settle_set(out, set, &wanted) {
            Ok(sentence) => sentence,
            Err(error) => format!("{old} keeps its number: {error}"),
        });
    }
    for set in &misnamed {
        // Only an emptied folder goes; the error of any other one is expected.
        let _ = fs::remove_dir(out.join(&set.folder));
    }
    Ok(sentences)
}

/// The video sets of the section folders of `out`.
fn video_sets(out: &Path) -> io::Result<Vec<VideoSet>> {
    let entries = match fs::read_dir(out) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut sets: BTreeMap<(String, String), VideoSet> = BTreeMap::new();
    for entry in entries {
        let entry = entry?;
        let folder = entry.file_name().to_string_lossy().into_owned();
        if !is_section_folder(&folder) || !entry.file_type()?.is_dir() {
            continue;
        }
        for file in fs::read_dir(entry.path())? {
            let file = file?;
            if !file.file_type()?.is_file() {
                continue;
            }
            let name = file.file_name();
            let Some((stem, id, extension)) = name.to_str().and_then(video_file) else {
                continue;
            };
            let modified = file.metadata()?.modified()?;
            let set = sets
                .entry((folder.clone(), stem.to_owned()))
                .or_insert_with(|| VideoSet {
                    folder: folder.clone(),
                    stem: stem.to_owned(),
                    id: id.to_owned(),
                    extensions: Vec::new(),
                    modified,
                });
            set.extensions.push(extension);
            set.modified = set.modified.max(modified);
        }
    }
    Ok(sets.into_values().collect())
}

/// Whether any file of a recording has the path `stem`.
fn is_taken(out: &Path, stem: &Path) -> bool {
    RECORDING_FILES
        .iter()
        .any(|extension| out.join(stem).with_extension(extension).exists())
}

/// Moves `set` to `wanted`, or into `superseded/` when a file has that name already; the sentence
/// that says which.
fn settle_set(out: &Path, set: &VideoSet, wanted: &Path) -> io::Result<String> {
    let old = set.label();
    let (target, sentence) = if is_taken(out, wanted) {
        let aside = Path::new("superseded");
        let mut name = set.stem.clone();
        let mut number = 2_u32;
        while is_taken(out, &aside.join(&name)) {
            name = format!("{}-{number}", set.stem);
            number += 1;
        }
        let sentence = format!("{old} is an older copy; it lies in superseded/{name} now");
        (aside.join(name), sentence)
    } else {
        let new = wanted.to_string_lossy().replace('\\', "/");
        (wanted.to_path_buf(), format!("{old} is {new} now"))
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(out.join(parent))?;
    }
    let source = out.join(set.path());
    let target = out.join(target);
    let moves: Vec<(PathBuf, PathBuf)> = set
        .extensions
        .iter()
        .map(|extension| {
            (
                source.with_extension(extension),
                target.with_extension(extension),
            )
        })
        .collect();
    move_all(&moves)?;
    Ok(sentence)
}

/// Moves every file of `moves`, or none: after a failure the files moved so far go back.
pub(crate) fn move_all(moves: &[(PathBuf, PathBuf)]) -> io::Result<()> {
    for (done, (from, to)) in moves.iter().enumerate() {
        if let Err(error) = move_new(from, to) {
            for (from, to) in &moves[..done] {
                // The first failure is the one to tell.
                let _ = move_new(to, from);
            }
            return Err(error);
        }
    }
    Ok(())
}
