//! The still queue in `IndexedDB`: reading the stores, and one readwrite transaction per
//! [`Commit`].
//!
//! The rules and the record shapes are `pleochroma_web_core::still_queue`'s. A commit reads
//! the records it names inside its own transaction, checks them ([`Commit::check`]) and only
//! then writes; a caller hears success after the transaction has completed.

use std::collections::BTreeMap;

use pleochroma_web_core::still_queue::{
    commit::{Commit, StoredRow},
    queue::Stored,
    record::NEXT_ID_KEY,
};

use super::{
    LocalFuture,
    idb::{STORE_STILL_IDS, STORE_STILL_JOBS, STORE_STILL_MAPS, STORE_STILL_SCENES, with_db},
};
use crate::platform::{Key, Mode, Value};

/// The stores one commit may touch.
const STORES: [&str; 4] = [
    STORE_STILL_JOBS,
    STORE_STILL_SCENES,
    STORE_STILL_MAPS,
    STORE_STILL_IDS,
];

/// Why a commit was not run. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitFailure {
    /// The stores changed since the commit was planned.
    Conflict,
    /// The database failed; the text says how.
    Failed(String),
}

/// The key of job `id`.
fn job_key(id: i64) -> Result<Key, String> {
    u32::try_from(id)
        .map(|id| Key::Number(f64::from(id)))
        .map_err(|_| format!("The job number {id} cannot be stored."))
}

/// The job id of a stored key.
fn id_of(key: &Key) -> Option<i64> {
    match key {
        Key::Number(number) => whole(*number),
        Key::Text(_) => None,
    }
}

/// `number` as a whole number from 0 to `u32::MAX`, else `None`.
fn whole(number: f64) -> Option<i64> {
    if number.fract() != 0.0 || !(0.0..=f64::from(u32::MAX)).contains(&number) {
        return None;
    }
    // A whole number of this size is written without a point or an exponent.
    format!("{number:.0}").parse().ok()
}

/// Everything the stores hold that a load reads.
pub fn load() -> LocalFuture<'static, Result<Stored, String>> {
    with_db(|db| async move {
        let tx = db.transaction(&STORES, Mode::Read)?;
        let jobs = tx.store(STORE_STILL_JOBS)?;
        let keys = jobs.get_all_keys(None);
        let values = jobs.get_all(None);
        let maps = tx.store(STORE_STILL_MAPS)?.get_all_keys(None);
        let next = tx
            .store(STORE_STILL_IDS)?
            .get(&Key::Text(NEXT_ID_KEY.to_owned()));
        let (keys, values, maps, next) = (keys.await?, values.await?, maps.await?, next.await?);
        Ok(Stored {
            jobs: keys
                .iter()
                .zip(&values)
                .filter_map(|(key, value)| {
                    // A value that is no text reads as a damaged record.
                    let text = value.as_text().unwrap_or_default().to_owned();
                    id_of(key).map(|id| (id, text))
                })
                .collect(),
            maps: maps
                .into_iter()
                .filter_map(|key| match key {
                    Key::Text(sha) => Some(sha),
                    Key::Number(_) => None,
                })
                .collect(),
            next_id: next.as_ref().and_then(Value::as_number).and_then(whole),
        })
    })
}

/// The scene record of job `id`, as stored.
pub fn read_scene(id: i64) -> LocalFuture<'static, Result<Option<String>, String>> {
    with_db(move |db| async move {
        let tx = db.transaction(&[STORE_STILL_SCENES], Mode::Read)?;
        let value = tx.store(STORE_STILL_SCENES)?.get(&job_key(id)?).await?;
        Ok(value.map(|value| value.as_text().unwrap_or_default().to_owned()))
    })
}

/// The bytes of the HDR map stored under `sha`.
pub fn read_map(sha: String) -> LocalFuture<'static, Result<Option<Vec<u8>>, String>> {
    with_db(move |db| async move {
        let tx = db.transaction(&[STORE_STILL_MAPS], Mode::Read)?;
        let value = tx.store(STORE_STILL_MAPS)?.get(&Key::Text(sha)).await?;
        Ok(value.and_then(|value| value.as_bytes().map(<[u8]>::to_vec)))
    })
}

/// Runs `commit` in one transaction.
pub fn run(commit: Commit) -> LocalFuture<'static, Result<(), CommitFailure>> {
    Box::pin(async move {
        match transaction(commit).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(CommitFailure::Conflict),
            Err(reason) => Err(CommitFailure::Failed(reason)),
        }
    })
}

/// `false` when the stores no longer hold what `commit` was planned on.
fn transaction(commit: Commit) -> LocalFuture<'static, Result<bool, String>> {
    with_db(move |db| async move {
        let tx = db.transaction(&STORES, Mode::Write)?;
        let jobs = tx.store(STORE_STILL_JOBS)?;
        let scenes = tx.store(STORE_STILL_SCENES)?;
        let maps = tx.store(STORE_STILL_MAPS)?;
        let ids = tx.store(STORE_STILL_IDS)?;
        let next_key = Key::Text(NEXT_ID_KEY.to_owned());

        let next = ids.get(&next_key).await?;
        let next = next.as_ref().and_then(Value::as_number).and_then(whole);
        let named = commit
            .put_metas
            .iter()
            .map(|put| put.meta.id)
            .chain(commit.delete_rows.iter().map(|delete| delete.id))
            .chain(commit.unchanged.iter().map(|&(id, _)| id));
        let mut rows = BTreeMap::new();
        for id in named {
            let value = jobs.get(&job_key(id)?).await?;
            let text = value
                .as_ref()
                .map(|value| value.as_text().unwrap_or_default());
            rows.insert(id, StoredRow::of(text));
        }
        let holds = commit.check(next, |id| {
            rows.get(&id).copied().unwrap_or(StoredRow::Absent)
        });
        if holds.is_err() {
            return Ok(false);
        }
        // Every read comes before the first write, so a failed read writes nothing.
        let mut copies = Vec::with_capacity(commit.copy_scenes.len());
        for copy in &commit.copy_scenes {
            let scene = scenes
                .get(&job_key(copy.from)?)
                .await?
                .ok_or_else(|| "The job's scene is missing.".to_owned())?;
            copies.push((copy.to, scene));
        }

        for (id, scene) in copies {
            scenes.put(scene, &job_key(id)?)?;
        }
        for (id, text) in commit.put_scenes {
            scenes.put(Value::Text(text), &job_key(id)?)?;
        }
        for (sha, bytes) in commit.put_maps {
            maps.put(Value::Bytes(bytes), &Key::Text(sha))?;
        }
        for put in commit.put_metas {
            jobs.put(Value::Text(put.text), &job_key(put.meta.id)?)?;
        }
        for delete in commit.delete_rows {
            let key = job_key(delete.id)?;
            jobs.delete(&key)?;
            scenes.delete(&key)?;
        }
        for sha in commit.delete_maps {
            maps.delete(&Key::Text(sha))?;
        }
        if let Some(next_id) = commit.next_id {
            let number = u32::try_from(next_id)
                .map_err(|_| "The job counter is out of range.".to_owned())?;
            ids.put(Value::Number(f64::from(number)), &next_key)?;
        }
        tx.done().await?;
        Ok(true)
    })
}
