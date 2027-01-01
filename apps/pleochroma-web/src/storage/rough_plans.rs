//! The saved Rough Planner plans in `IndexedDB`, the browser counterpart of the desktop
//! vault's `saved_rough_plans` table.
//!
//! Two object stores, both keyed by the plan's number (see [`super::idb`]): `rough_plans`
//! holds one JSON record per plan, and `plan_heads` holds what the list shows of it
//! (`plan_heads::PlanHead`). The record of a plan is:
//!
//! | field | value |
//! |---|---|
//! | `id` | the plan's number (also the store key), from the `rough_plans` counter |
//! | `name` | the plan's name; the payload carries the same name |
//! | `created_at` | Unix seconds, as the payload states |
//! | `payload` | the `.psrd` TOML text, unchanged |
//!
//! A plan and its head are written, renamed and deleted in one transaction over both
//! stores, so they cannot differ. The head keeps the facts of the summary line and not the
//! sentence, so new words reach stored plans. A plan without a head (stored by an older
//! schema) gets one at the first listing, one plan per transaction, and no record of a plan
//! is rewritten for it. So the list reads no plan text. Every function
//! is callback-style: it runs its async block with `spawn_local`, resolves when its
//! transaction has completed, and hands the outcome to `done`. List rows are ordered newest
//! first (`created_at` descending, then the higher number first), as the desktop list is.
//! Nothing here touches the autosave or the library stores.
//!
//! No import and no rename gives a plan the name of another one (`plan_names`); the store
//! decides that inside its write transaction, since two tabs share it. Plans that already
//! share a name stay as they are. A save replaces a plan of its name only when the plans of
//! that name are still those the question spoke of.

use super::{
    LocalFuture,
    idb::{STORE_META, STORE_PLAN_HEADS, STORE_ROUGH_PLANS},
    library::{StoreResult, next_counter, with_store},
    library_record::StoreError,
};
use crate::platform::{self, Key, KeyRange, Mode, Value, db::Store};
use pleochroma_cut_core::rough_plan::saved::format::{
    PlanFacts, checked_payload_with_name, parse_and_validate_plan,
};
use pleochroma_web_core::{
    plan_heads::{PlanHead, match_heads, sort_newest_first},
    plan_names::{NamedPlan, import_name, rename_refusal, replaced_by},
};
use serde::{Deserialize, Serialize};

/// The counter that numbers saved plans.
const COUNTER_ROUGH_PLANS: &str = "rough_plans";

/// One row of the Saved Plans list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPlanRow {
    /// The plan's number in the store.
    pub id: u32,
    /// The plan's name.
    pub name: String,
    /// When the plan was saved, Unix seconds.
    pub created_at: i64,
    /// The one-line description of the plan ("Pebble · Aquamarine · 3 layouts").
    pub summary: String,
}

/// One stored plan as it sits in the `rough_plans` store.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredPlan {
    /// The plan's number (the store key).
    id: u32,
    /// The plan's name.
    name: String,
    /// When the plan was saved, Unix seconds.
    created_at: i64,
    /// The `.psrd` TOML text.
    payload: String,
}

/// The store key of plan `id`.
fn plan_key(id: u32) -> Key {
    Key::Number(f64::from(id))
}

/// The plan in a stored JSON record; `Err` names what is wrong.
fn read_plan_record(value: &Value) -> StoreResult<StoredPlan> {
    let text = value
        .as_text()
        .ok_or_else(|| StoreError::corrupt("a saved rough plan record is not text"))?;
    serde_json::from_str(text).map_err(|error| {
        StoreError::corrupt(format!("a saved rough plan record is unreadable: {error}"))
    })
}

/// The Saved Plans list and how many stored plans could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanList {
    /// The plans, newest first.
    pub rows: Vec<SavedPlanRow>,
    /// The stored plans that cannot be read; they are kept as they are.
    pub unreadable: usize,
}

/// The number a key of the plan stores names.
fn plan_number(key: &Key) -> Option<u32> {
    match key {
        Key::Number(number) => u32::try_from(pleochroma::cast::f64_to_i64(*number)).ok(),
        Key::Text(_) => None,
    }
}

/// The head in a stored JSON record; `None` for one that does not decode.
fn read_head(value: &Value) -> Option<PlanHead> {
    serde_json::from_str(value.as_text()?).ok()
}

/// Stores `head` under its plan's number.
fn put_head(heads: &Store, head: &PlanHead) -> StoreResult<()> {
    let json =
        serde_json::to_string(head).map_err(|error| StoreError::invalid(error.to_string()))?;
    heads.put(Value::Text(json), &plan_key(head.id))?;
    Ok(())
}

/// The heads of the stored plans, newest first, and the plans that have none. A head that
/// does not decode counts as missing.
fn heads_in<'a>(
    plans: &'a Store,
    heads: &'a Store,
) -> LocalFuture<'a, StoreResult<(Vec<PlanHead>, Vec<u32>)>> {
    Box::pin(async move {
        let keys = plans.get_all_keys(None);
        let values = heads.get_all(None);
        let ids: Vec<u32> = keys.await?.iter().filter_map(plan_number).collect();
        let stored = values.await?.iter().filter_map(read_head).collect();
        Ok(match_heads(&ids, stored))
    })
}

/// Makes and stores the head of plan `id` from its record; `None` when the plan is gone.
/// For a write transaction over both stores.
fn fill_head<'a>(
    plans: &'a Store,
    heads: &'a Store,
    id: u32,
) -> LocalFuture<'a, StoreResult<Option<PlanHead>>> {
    Box::pin(async move {
        let Some(value) = plans.get(&plan_key(id)).await? else {
            return Ok(None);
        };
        let record = read_plan_record(&value)?;
        let head = PlanHead {
            id,
            name: record.name,
            created_at: record.created_at,
            facts: PlanFacts::of_text(&record.payload),
        };
        put_head(heads, &head)?;
        Ok(Some(head))
    })
}

/// The heads and the plans without one, read in one transaction.
fn read_heads() -> LocalFuture<'static, StoreResult<(Vec<PlanHead>, Vec<u32>)>> {
    with_store(|db| async move {
        let tx = db.transaction(&[STORE_ROUGH_PLANS, STORE_PLAN_HEADS], Mode::Read)?;
        let plans = tx.store(STORE_ROUGH_PLANS)?;
        let heads = tx.store(STORE_PLAN_HEADS)?;
        heads_in(&plans, &heads).await
    })
}

/// Stores the head of plan `id` in a transaction of its own. The head is handed back even when
/// it cannot be stored, so the list shows the plan all the same.
fn make_head(id: u32) -> LocalFuture<'static, Option<PlanHead>> {
    Box::pin(async move {
        let made = with_store(|db| async move {
            let tx = db.transaction(&[STORE_ROUGH_PLANS, STORE_PLAN_HEADS], Mode::Write)?;
            let plans = tx.store(STORE_ROUGH_PLANS)?;
            let heads = tx.store(STORE_PLAN_HEADS)?;
            let head = fill_head(&plans, &heads, id).await?;
            Ok((head, tx.done().await))
        })
        .await;
        match made {
            Ok((head, committed)) => {
                if let Err(error) = committed {
                    tracing::warn!("The head of a saved plan was not stored: {error}");
                }
                head
            }
            Err(error) => {
                tracing::warn!("A saved plan has no head: {}", error.user_text());
                None
            }
        }
    })
}

/// The list: from the heads, after the plans without one got theirs.
fn listing() -> LocalFuture<'static, StoreResult<PlanList>> {
    Box::pin(async move {
        let (mut found, missing) = read_heads().await?;
        let mut unreadable = 0;
        if !missing.is_empty() {
            let mut made = Vec::new();
            for id in missing {
                made.extend(make_head(id).await);
            }
            let (stored, without) = read_heads().await?;
            found = stored;
            for id in without {
                match made.iter().find(|head| head.id == id) {
                    Some(head) => found.push(head.clone()),
                    None => unreadable += 1,
                }
            }
            sort_newest_first(&mut found);
        }
        let rows = found
            .into_iter()
            .map(|head| SavedPlanRow {
                summary: head.summary(),
                id: head.id,
                name: head.name,
                created_at: head.created_at,
            })
            .collect();
        Ok(PlanList { rows, unreadable })
    })
}

/// Every stored plan, newest first, with its one-line summary.
pub fn list_plans(done: impl FnOnce(StoreResult<PlanList>) + 'static) {
    platform::spawn_local(async move { done(listing().await) });
}

/// How a rename ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameEnd {
    /// The plan has the new name.
    Renamed,
    /// There is no such plan.
    Gone,
    /// Another plan has the name: the finished sentence.
    Taken(String),
}

/// The names of every stored plan, newest first, from their heads. A plan without a head gets
/// one here; a record that cannot be read is logged and has no name. For the write
/// transaction over both stores that is open.
fn stored_names<'a>(
    plans: &'a Store,
    heads: &'a Store,
) -> LocalFuture<'a, StoreResult<Vec<NamedPlan>>> {
    Box::pin(async move {
        let (mut found, missing) = heads_in(plans, heads).await?;
        for id in missing {
            match fill_head(plans, heads, id).await {
                Ok(head) => found.extend(head),
                Err(error) => {
                    tracing::warn!("A saved plan has no name to compare: {}", error.user_text());
                }
            }
        }
        sort_newest_first(&mut found);
        Ok(found.iter().map(NamedPlan::from).collect())
    })
}

/// The next free plan number.
fn next_number(meta: &Store) -> LocalFuture<'_, StoreResult<u32>> {
    Box::pin(async move {
        let next = next_counter(meta, COUNTER_ROUGH_PLANS).await?;
        u32::try_from(next)
            .map_err(|_| StoreError::invalid("The saved rough plan counter is out of range."))
    })
}

/// Stores the `.psrd` text of an imported file as a new plan and hands back its number. A name
/// another plan has gets a number, in the record and in the text.
///
/// The name and creation time the list shows are read from the plan text itself; a text that
/// does not load as a plan is refused with [`StoreErrorKind::Invalid`] and nothing is stored.
///
/// [`StoreErrorKind::Invalid`]: super::library_record::StoreErrorKind::Invalid
pub fn import_plan(text: String, done: impl FnOnce(StoreResult<u32>) + 'static) {
    let parsed = parse_and_validate_plan(&text);
    platform::spawn_local(async move {
        let result = match parsed {
            Err(error) => Err(StoreError::invalid(error)),
            Ok(plan) => {
                let facts = plan.facts();
                let name = plan.name;
                let created_at = plan.created_at;
                with_store(|db| async move {
                    let tx = db.transaction(
                        &[STORE_ROUGH_PLANS, STORE_PLAN_HEADS, STORE_META],
                        Mode::Write,
                    )?;
                    let id = next_number(&tx.store(STORE_META)?).await?;
                    let plans = tx.store(STORE_ROUGH_PLANS)?;
                    let heads = tx.store(STORE_PLAN_HEADS)?;
                    let mut payload = text;
                    let mut stored_as = name;
                    let free = import_name(&stored_names(&plans, &heads).await?, &stored_as);
                    if free != stored_as {
                        payload = checked_payload_with_name(&payload, &free)
                            .map_err(StoreError::invalid)?;
                        stored_as = free;
                    }
                    let record = StoredPlan {
                        id,
                        name: stored_as,
                        created_at,
                        payload,
                    };
                    let json = serde_json::to_string(&record)
                        .map_err(|error| StoreError::invalid(error.to_string()))?;
                    plans.put(Value::Text(json), &plan_key(id))?;
                    put_head(
                        &heads,
                        &PlanHead {
                            id,
                            name: record.name,
                            created_at,
                            facts: Some(facts),
                        },
                    )?;
                    tx.done().await?;
                    Ok(id)
                })
                .await
            }
        };
        done(result);
    });
}

/// What a save was asked over: the plans of its name, and the one it replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveOver {
    /// The plans of the name, as [`plans_named`] handed them out.
    pub named: Vec<NamedPlan>,
    /// The plan the save replaces; `None` stores a new one.
    pub replace: Option<u32>,
}

/// How a save ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveEnd {
    /// The plan is stored under this number.
    Stored(u32),
    /// The plans of the name are not those the save was asked over: nothing was written.
    NamesChanged,
}

/// The plans called `name`, newest first, and the text of the one a save under that name
/// replaces (`source` is the opened plan the layouts came from). No other text is read.
pub fn plans_named(
    name: String,
    source: Option<u32>,
    done: impl FnOnce(StoreResult<(Vec<NamedPlan>, Option<String>)>) + 'static,
) {
    platform::spawn_local(async move { done(named_now(name, source).await) });
}

/// The answer of [`plans_named`]. It is read without a write, except when a plan has no head
/// yet and gets one here.
fn named_now(
    name: String,
    source: Option<u32>,
) -> LocalFuture<'static, StoreResult<(Vec<NamedPlan>, Option<String>)>> {
    Box::pin(async move {
        let mode = if read_heads().await?.1.is_empty() {
            Mode::Read
        } else {
            Mode::Write
        };
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_ROUGH_PLANS, STORE_PLAN_HEADS], mode)?;
            let plans = tx.store(STORE_ROUGH_PLANS)?;
            let heads = tx.store(STORE_PLAN_HEADS)?;
            let mut named = stored_names(&plans, &heads).await?;
            named.retain(|plan| plan.name == name);
            let stored = match replaced_by(&named, &name, source) {
                Some(replaced) => plans.get(&plan_key(replaced.id)).await?,
                None => None,
            };
            let text = stored
                .and_then(|value| read_plan_record(&value).ok())
                .map(|record| record.payload);
            tx.done().await?;
            Ok((named, text))
        })
        .await
    })
}

/// Stores the `.psrd` text `text` under the name it carries, when the plans of that name are
/// still `expected.named`: over plan `expected.replace`, or as a new plan.
///
/// A text that does not load as a plan is refused and nothing is stored.
pub fn save_plan(
    text: String,
    expected: SaveOver,
    done: impl FnOnce(StoreResult<SaveEnd>) + 'static,
) {
    let parsed = parse_and_validate_plan(&text);
    platform::spawn_local(async move {
        let result = match parsed {
            Err(error) => Err(StoreError::invalid(error)),
            Ok(plan) => {
                let facts = plan.facts();
                let name = plan.name;
                let created_at = plan.created_at;
                with_store(|db| async move {
                    let tx = db.transaction(
                        &[STORE_ROUGH_PLANS, STORE_PLAN_HEADS, STORE_META],
                        Mode::Write,
                    )?;
                    let plans = tx.store(STORE_ROUGH_PLANS)?;
                    let heads = tx.store(STORE_PLAN_HEADS)?;
                    let mut named = stored_names(&plans, &heads).await?;
                    named.retain(|stored| stored.name == name);
                    if named != expected.named {
                        return Ok(SaveEnd::NamesChanged);
                    }
                    let id = match expected.replace {
                        Some(id) => id,
                        None => next_number(&tx.store(STORE_META)?).await?,
                    };
                    let record = StoredPlan {
                        id,
                        name,
                        created_at,
                        payload: text,
                    };
                    let json = serde_json::to_string(&record)
                        .map_err(|error| StoreError::invalid(error.to_string()))?;
                    plans.put(Value::Text(json), &plan_key(id))?;
                    put_head(
                        &heads,
                        &PlanHead {
                            id,
                            name: record.name,
                            created_at,
                            facts: Some(facts),
                        },
                    )?;
                    tx.done().await?;
                    Ok(SaveEnd::Stored(id))
                })
                .await
            }
        };
        done(result);
    });
}

/// The `.psrd` text of plan `id`, `Ok(None)` when there is no such plan.
pub fn get_plan(id: u32, done: impl FnOnce(StoreResult<Option<String>>) + 'static) {
    platform::spawn_local(async move {
        let result = with_store(|db| async move {
            let tx = db.transaction(&[STORE_ROUGH_PLANS], Mode::Read)?;
            let Some(value) = tx.store(STORE_ROUGH_PLANS)?.get(&plan_key(id)).await? else {
                return Ok(None);
            };
            Ok(Some(read_plan_record(&value)?.payload))
        })
        .await;
        done(result);
    });
}

/// Renames plan `id`: the stored name and the name inside the payload change together, so an
/// export always carries the current name. A name another plan has is not taken, and nothing
/// is written; a name that would leave an invalid plan is refused and the stored plan stays as
/// it was.
pub fn rename_plan(id: u32, name: String, done: impl FnOnce(StoreResult<RenameEnd>) + 'static) {
    platform::spawn_local(async move {
        let result = with_store(|db| async move {
            let tx = db.transaction(&[STORE_ROUGH_PLANS, STORE_PLAN_HEADS], Mode::Write)?;
            let plans = tx.store(STORE_ROUGH_PLANS)?;
            let heads = tx.store(STORE_PLAN_HEADS)?;
            let Some(value) = plans.get(&plan_key(id)).await? else {
                return Ok(RenameEnd::Gone);
            };
            let mut record = read_plan_record(&value)?;
            let stored_facts = heads
                .get(&plan_key(id))
                .await?
                .and_then(|value| read_head(&value))
                .and_then(|head| head.facts);
            let names = stored_names(&plans, &heads).await?;
            if let Some(sentence) = rename_refusal(&names, id, &name) {
                return Ok(RenameEnd::Taken(sentence));
            }
            let payload = match checked_payload_with_name(&record.payload, &name) {
                Ok(payload) => payload,
                Err(error) => return Err(StoreError::invalid(error)),
            };
            record.payload = payload;
            record.name = name;
            let json = serde_json::to_string(&record)
                .map_err(|error| StoreError::invalid(error.to_string()))?;
            plans.put(Value::Text(json), &plan_key(id))?;
            let facts = stored_facts.or_else(|| PlanFacts::of_text(&record.payload));
            put_head(
                &heads,
                &PlanHead {
                    id,
                    name: record.name,
                    created_at: record.created_at,
                    facts,
                },
            )?;
            tx.done().await?;
            Ok(RenameEnd::Renamed)
        })
        .await;
        done(result);
    });
}

/// Deletes plan `id`; `Ok(false)` when there is no such plan.
pub fn delete_plan(id: u32, done: impl FnOnce(StoreResult<bool>) + 'static) {
    platform::spawn_local(async move {
        let result = with_store(|db| async move {
            let tx = db.transaction(&[STORE_ROUGH_PLANS, STORE_PLAN_HEADS], Mode::Write)?;
            let plans = tx.store(STORE_ROUGH_PLANS)?;
            let key = plan_key(id);
            // Whether the plan is there is asked without reading its text.
            let only = KeyRange {
                lower: Some(key.clone()),
                upper: Some(key.clone()),
                ..KeyRange::default()
            };
            if plans.get_all_keys(Some(&only)).await?.is_empty() {
                return Ok(false);
            }
            plans.delete(&key)?;
            tx.store(STORE_PLAN_HEADS)?.delete(&key)?;
            tx.done().await?;
            Ok(true)
        })
        .await;
        done(result);
    });
}
