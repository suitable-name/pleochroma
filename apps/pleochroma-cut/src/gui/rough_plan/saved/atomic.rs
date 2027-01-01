//! Revision-checked publication of saved plans and their dependent rows.

#[cfg(test)]
pub(super) mod tests;

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{saved_rough_plan::SavedRoughPlan, zoning::StoneChoiceRow},
};
use rusqlite::{Connection, OptionalExtension, Transaction, params, types::ValueRef};
use sha2::{Digest, Sha256};

use crate::gui::vault_write::{VaultWriter, check_table};

use super::{
    clock::current_unix_time,
    dto::PoseChoiceDto,
    positions::remap_pose_choices,
    stone_choices::{StoneChoices, load_stone_choices},
};

const PLAN: &str = "CREATE TABLE saved_rough_plans (
    plan_id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL, payload_version INTEGER NOT NULL, summary TEXT,
    payload TEXT NOT NULL)";
const LEGACY_PLAN: &str = "CREATE TABLE saved_rough_plans (
    plan_id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL, payload_version INTEGER NOT NULL, payload TEXT NOT NULL,
    summary TEXT)";
const COLOR: &str = "CREATE TABLE rough_colour (
    plan_id INTEGER PRIMARY KEY, version INTEGER NOT NULL, created INTEGER NOT NULL,
    zoned_json TEXT NOT NULL, fit_json TEXT NOT NULL)";
const PHOTOS: &str = "CREATE TABLE rough_colour_photo (
    plan_id INTEGER NOT NULL, view INTEGER NOT NULL, kind TEXT NOT NULL, width INTEGER NOT NULL,
    height INTEGER NOT NULL, encoding TEXT NOT NULL, data_blob BLOB NOT NULL,
    PRIMARY KEY (plan_id, view, kind))";
const CHOICES: &str = "CREATE TABLE stone_pose_choice (
    plan_id INTEGER NOT NULL, layout_index INTEGER NOT NULL, stone_index INTEGER NOT NULL,
    pose INTEGER NOT NULL, free_pose_json TEXT, locked INTEGER, reason TEXT,
    wizard_pose INTEGER,
    PRIMARY KEY (plan_id, layout_index, stone_index))";
const BEST_COLOR: &str = "CREATE TABLE best_color_plan (plan_id INTEGER PRIMARY KEY)";

/// What a stored plan is. The summary column and the update time are left out: a list refresh
/// may fill in the summary, and a rename moves the update time; neither changes the plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanRow {
    pub id: i64,
    pub name: String,
    pub created: i64,
    pub version: u32,
    pub payload: String,
}

impl From<SavedRoughPlan> for PlanRow {
    fn from(plan: SavedRoughPlan) -> Self {
        Self {
            id: plan.meta.plan_id,
            name: plan.meta.name,
            created: plan.meta.created_at,
            version: plan.payload_version,
            payload: plan.payload,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RowsRevision {
    hash: [u8; 32],
    count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanRevision {
    pub(super) plan: PlanRow,
    color: RowsRevision,
    photos: RowsRevision,
    choices: RowsRevision,
    /// The row of the Stone Orientation "Best Color".
    best_color: RowsRevision,
    /// The stones that have a choice of the planner: a pose, free pose, lock or Reason.
    pub(super) planner_choices: usize,
    /// The stones that have an orientation of the Rough Color window.
    pub(super) wizard_poses: usize,
}

impl PlanRevision {
    pub(super) const fn has_color_or_photos(&self) -> bool {
        self.color.count != 0 || self.photos.count != 0
    }

    pub(super) const fn has_planner_choices(&self) -> bool {
        self.planner_choices != 0
    }

    pub(super) const fn has_wizard_poses(&self) -> bool {
        self.wizard_poses != 0
    }

    /// The revision of the stored row `plan` without color, photos or choices.
    #[cfg(test)]
    pub(super) fn for_test(plan: PlanRow) -> Self {
        Self {
            plan,
            color: RowsRevision::default(),
            photos: RowsRevision::default(),
            choices: RowsRevision::default(),
            best_color: RowsRevision::default(),
            planner_choices: 0,
            wizard_poses: 0,
        }
    }
}

pub(super) fn check_schema(connection: &Connection) -> Result<()> {
    check_table(connection, "saved_rough_plans", PLAN)
        .or_else(|_| check_table(connection, "saved_rough_plans", LEGACY_PLAN))?;
    check_table(connection, "rough_colour", COLOR)?;
    check_table(connection, "rough_colour_photo", PHOTOS)?;
    check_table(connection, "stone_pose_choice", CHOICES)?;
    check_table(connection, "best_color_plan", BEST_COLOR)?;
    let extra_index: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'index' AND sql IS NOT NULL
         AND tbl_name IN ('saved_rough_plans', 'rough_colour', 'rough_colour_photo',
                          'stone_pose_choice', 'best_color_plan'))",
        [],
        |row| row.get(0),
    )?;
    if extra_index {
        bail!(
            "This version cannot save plans in this library: another program added an index to its plan tables"
        );
    }
    Ok(())
}

/// Insert an imported document and every side section in one transaction. `None`, with nothing
/// written, when a plan already has `name`.
pub(super) fn import(
    db: &Database,
    name: &str,
    publication: &Publication<'_>,
    color: Option<&super::dto::RoughColourDto>,
    wizard_poses: &[PoseChoiceDto],
    best_color: bool,
) -> Result<Option<i64>> {
    let mut writer = VaultWriter::bind(db)?;
    writer.write(db, |tx| {
        check_schema(tx)?;
        if !named_ids(tx, name)?.is_empty() {
            return Ok(None);
        }
        let id = write_parent(tx, None, name, publication, current_unix_time())?;
        if let Some(color) = color {
            tx.execute(
                "INSERT INTO rough_colour (plan_id, version, created, zoned_json, fit_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id,
                    color.version,
                    color.created,
                    color.zoned_json,
                    color.fit_json
                ],
            )?;
        }
        for choice in publication.choices {
            write_choice(tx, id, choice)?;
        }
        restore_wizard_poses(tx, id, wizard_poses)?;
        set_best_color(tx, id, best_color)?;
        Ok(Some(id))
    })
}

/// The names of all saved plans.
pub(super) fn plan_names(connection: &Connection) -> Result<BTreeSet<String>> {
    let mut statement = connection.prepare("SELECT name FROM saved_rough_plans")?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The rows of `stone_pose_choice` of plan `id` that hold a choice of the planner, and those
/// that hold an orientation of the Rough Color window; one row may count for both. A row with
/// `wizard_pose` NULL holds the window's pose in `pose`, as `Database::stone_choices` in the
/// vault's `stone_choice_store` reads it.
fn choice_counts(connection: &Connection, id: i64) -> Result<(usize, usize)> {
    let (planner, wizard): (i64, i64) = connection.query_row(
        "SELECT COALESCE(SUM(free_pose_json IS NOT NULL OR locked IS NOT NULL
                             OR reason IS NOT NULL
                             OR (pose <> 0 AND wizard_pose IS NOT NULL)), 0),
                COALESCE(SUM(COALESCE(wizard_pose, pose) <> 0), 0)
         FROM stone_pose_choice WHERE plan_id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((usize::try_from(planner)?, usize::try_from(wizard)?))
}

pub(super) fn plan_row(connection: &Connection, id: i64) -> Result<Option<PlanRow>> {
    Ok(connection
        .query_row(
            "SELECT name, created_at, payload_version, payload
             FROM saved_rough_plans WHERE plan_id = ?1",
            [id],
            |row| {
                Ok(PlanRow {
                    id,
                    name: row.get(0)?,
                    created: row.get(1)?,
                    version: row.get(2)?,
                    payload: row.get(3)?,
                })
            },
        )
        .optional()?)
}

fn hash_value(hash: &mut Sha256, value: ValueRef<'_>) {
    let (tag, bytes) = match value {
        ValueRef::Null => (0_u8, &[][..]),
        ValueRef::Integer(number) => {
            hash.update([1]);
            hash.update(number.to_le_bytes());
            return;
        }
        ValueRef::Real(number) => {
            hash.update([2]);
            hash.update(number.to_bits().to_le_bytes());
            return;
        }
        ValueRef::Text(bytes) => (3, bytes),
        ValueRef::Blob(bytes) => (4, bytes),
    };
    hash.update([tag]);
    hash.update(bytes.len().to_le_bytes());
    hash.update(bytes);
}

fn rows(connection: &Connection, id: i64, select: &str) -> Result<RowsRevision> {
    let mut statement = connection.prepare(select)?;
    let columns = statement.column_count();
    let mut rows = statement.query([id])?;
    let mut hash = Sha256::new();
    hash.update(b"pleochroma-plan-revision:");
    hash.update(select.as_bytes());
    let mut count = 0;
    while let Some(row) = rows.next()? {
        count += 1;
        hash.update([u8::MAX]);
        for column in 0..columns {
            hash_value(&mut hash, row.get_ref(column)?);
        }
    }
    Ok(RowsRevision {
        hash: hash.finalize().into(),
        count,
    })
}

fn check_revision_sizes(connection: &Connection, id: i64) -> Result<()> {
    let too_large: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM saved_rough_plans
                       WHERE plan_id = ?1 AND length(CAST(payload AS BLOB)) > 16777216)
             OR EXISTS(SELECT 1 FROM rough_colour WHERE plan_id = ?1 AND
                       (length(CAST(zoned_json AS BLOB)) > 16777216 OR
                        length(CAST(fit_json AS BLOB)) > 16777216))
             OR EXISTS(SELECT 1 FROM rough_colour_photo
                       WHERE plan_id = ?1 AND length(data_blob) > 67108864)",
        [id],
        |row| row.get(0),
    )?;
    if too_large {
        bail!("A saved plan, its color fit, or a cached photo exceeds its storage limit");
    }
    Ok(())
}

pub(super) fn read_revision(connection: &Connection, id: i64) -> Result<PlanRevision> {
    check_revision_sizes(connection, id)?;
    let plan = plan_row(connection, id)?.context("The saved plan was removed")?;
    let color = rows(
        connection,
        id,
        "SELECT version, created, zoned_json, fit_json FROM rough_colour WHERE plan_id = ?1",
    )?;
    let photos = rows(
        connection,
        id,
        "SELECT view, kind, width, height, encoding, data_blob
         FROM rough_colour_photo WHERE plan_id = ?1 ORDER BY view, kind",
    )?;
    let choices = rows(
        connection,
        id,
        "SELECT layout_index, stone_index, pose, free_pose_json, locked, reason, wizard_pose
         FROM stone_pose_choice WHERE plan_id = ?1 ORDER BY layout_index, stone_index",
    )?;
    let best_color = rows(
        connection,
        id,
        "SELECT plan_id FROM best_color_plan WHERE plan_id = ?1",
    )?;
    let (planner_choices, wizard_poses) = choice_counts(connection, id)?;
    Ok(PlanRevision {
        plan,
        color,
        photos,
        choices,
        best_color,
        planner_choices,
        wizard_poses,
    })
}

fn validate_source_color(connection: &Connection, db: &Database, id: i64) -> Result<()> {
    let source = crate::gui::rough_colour::store::load_rough_colour(db, id)?;
    if let Some(color) = source
        && !color.fit_json.is_empty()
    {
        serde_json::from_str::<serde_json::Value>(&color.fit_json)
            .context("The saved color fit could not be read")?;
    }
    let invalid_photo: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM rough_colour_photo WHERE plan_id = ?1
         AND (typeof(data_blob) != 'blob' OR width < 1 OR height < 1 OR view < 0))",
        [id],
        |row| row.get(0),
    )?;
    if invalid_photo {
        bail!("A cached rough photo has invalid dimensions or data");
    }
    Ok(())
}

pub(super) fn named_ids(connection: &Connection, name: &str) -> Result<Vec<i64>> {
    let mut statement = connection
        .prepare("SELECT plan_id FROM saved_rough_plans WHERE name = ?1 ORDER BY plan_id")?;
    Ok(statement
        .query_map([name], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A save proposal holds the exact rows seen before the overwrite decision.
pub(super) struct Claim {
    writer: VaultWriter,
    name: String,
    source: Option<PlanRevision>,
    /// The ids of all plans that had the name at `bind`, ascending.
    named: Vec<i64>,
    /// The plan the save replaces when that is not the source: the newest other plan of the
    /// name.
    other: Option<PlanRevision>,
    pub source_choices: StoneChoices,
}

impl Claim {
    /// Reads the rows a save under `name` would touch. `source_id` is the stored plan the
    /// layouts belong to; when its row is gone the claim has no source. Nothing is compared
    /// with what the session holds: the caller does that with the library unlocked.
    pub(super) fn bind(db: &Database, name: &str, source_id: Option<i64>) -> Result<Self> {
        let writer = VaultWriter::bind(db)?;
        let (source, named, other, source_choices) = writer.read(db, |tx| {
            check_schema(tx)?;
            let source = match source_id {
                Some(id) if plan_row(tx, id)?.is_some() => {
                    let stored = read_revision(tx, id)?;
                    if stored.has_color_or_photos() {
                        validate_source_color(tx, db, stored.plan.id)?;
                    }
                    Some(stored)
                }
                _ => None,
            };
            let named = named_ids(tx, name)?;
            let source_has_name = source
                .as_ref()
                .is_some_and(|source| source.plan.name == name);
            let other = if source_has_name || named.is_empty() {
                None
            } else {
                // The order of the Saved Plans list.
                let newest: i64 = tx.query_row(
                    "SELECT plan_id FROM saved_rough_plans WHERE name = ?1
                     ORDER BY created_at DESC, plan_id DESC LIMIT 1",
                    [name],
                    |row| row.get(0),
                )?;
                Some(read_revision(tx, newest)?)
            };
            let source_choices = source
                .as_ref()
                .map(|source| load_stone_choices(db, source.plan.id).map_err(anyhow::Error::msg))
                .transpose()?
                .unwrap_or_default();
            Ok((source, named, other, source_choices))
        })?;
        Ok(Self {
            writer,
            name: name.to_owned(),
            source,
            named,
            other,
            source_choices,
        })
    }

    pub(super) fn identity(&self) -> std::sync::Arc<crate::gui::vault_write::VaultIdentity> {
        self.writer.identity()
    }

    pub(super) const fn source(&self) -> Option<&PlanRevision> {
        self.source.as_ref()
    }

    /// Gives up the source and its stone choices: a save under another name does not depend
    /// on it.
    pub(super) fn release_source(&mut self) -> Option<PlanRevision> {
        self.source_choices.clear();
        self.source.take()
    }

    /// The plan the save replaces: the source when it has the name, else the newest other one.
    pub(super) fn replaced(&self) -> Option<&PlanRevision> {
        self.source
            .as_ref()
            .filter(|source| source.plan.name == self.name)
            .or(self.other.as_ref())
    }

    /// How many other plans have the name of the replaced one.
    pub(super) fn namesakes(&self) -> usize {
        self.replaced()
            .map_or(0, |_| self.named.len().saturating_sub(1))
    }

    pub(super) fn commit(
        &mut self,
        db: &Database,
        publication: &Publication<'_>,
    ) -> Result<PlanRevision> {
        self.commit_with(db, publication, write_choice)
    }

    fn commit_with(
        &mut self,
        db: &Database,
        publication: &Publication<'_>,
        mut insert_choice: impl FnMut(&Transaction<'_>, i64, &StoneChoiceRow) -> Result<()>,
    ) -> Result<PlanRevision> {
        let name = &self.name;
        let source = self.source.as_ref();
        let named = &self.named;
        let other = self.other.as_ref();
        let now = current_unix_time();
        let carry = publication.carry.as_ref();
        self.writer.write(db, |tx| {
            check_schema(tx)?;
            let replace = check_revisions(tx, name, source, named, other)?;
            let id = write_parent(tx, replace, name, publication, now)?;
            replace_color(tx, id, source.filter(|_| carry.is_some()))?;
            // The Rough Color window's poses belong to the color that is kept; they move with the
            // layouts the save stores.
            let wizard = match (source, carry) {
                (Some(source), Some(carry)) => valid_wizard_poses(
                    remap_pose_choices(&wizard_poses_of(tx, source.plan.id)?, carry.ranks),
                    carry.stone_counts,
                ),
                _ => Vec::new(),
            };
            // The Stone Orientation goes with the color too; it belongs to the whole plan.
            let best_color = match (source, carry) {
                (Some(source), Some(_)) => best_color_of(tx, source.plan.id)?,
                _ => false,
            };
            tx.execute("DELETE FROM stone_pose_choice WHERE plan_id = ?1", [id])?;
            for choice in publication.choices {
                insert_choice(tx, id, choice)?;
            }
            restore_wizard_poses(tx, id, &wizard)?;
            set_best_color(tx, id, best_color)?;
            read_revision(tx, id).context("The newly saved plan could not be read")
        })
    }
}

/// Fully validated payload and normalized choice rows prepared before the transaction.
pub(super) struct Publication<'a> {
    pub payload: &'a str,
    pub version: u32,
    /// The list description of the plan in `payload`.
    pub summary: &'a str,
    pub choices: &'a [StoneChoiceRow],
    pub carry: Option<Carried<'a>>,
}

/// The source's color, photos and wizard poses go with the save.
pub(super) struct Carried<'a> {
    /// The rank each saved layout had on screen, in file order.
    pub ranks: &'a [usize],
    /// How many stones each saved layout has.
    pub stone_counts: &'a [usize],
}

fn check_revisions(
    tx: &Transaction<'_>,
    name: &str,
    source: Option<&PlanRevision>,
    named: &[i64],
    other: Option<&PlanRevision>,
) -> Result<Option<i64>> {
    if named_ids(tx, name)? != named {
        bail!("The saved plans with this name changed. Review the replacement again");
    }
    for expected in other.into_iter().chain(source) {
        if read_revision(tx, expected.plan.id)? != *expected {
            bail!(
                "A saved plan or its color, photos or stone choices changed. Review the save again"
            );
        }
    }
    Ok(source
        .filter(|source| source.plan.name == name)
        .or(other)
        .map(|revision| revision.plan.id))
}

fn write_parent(
    tx: &Transaction<'_>,
    replace: Option<i64>,
    name: &str,
    publication: &Publication<'_>,
    now: i64,
) -> Result<i64> {
    let Publication {
        payload,
        version,
        summary,
        ..
    } = publication;
    if let Some(id) = replace {
        let changed = tx.execute(
            "UPDATE saved_rough_plans SET created_at = ?1, updated_at = ?1, payload_version = ?2,
             summary = ?3, payload = ?4 WHERE plan_id = ?5",
            params![now, version, summary, payload, id],
        )?;
        if changed != 1 {
            bail!("The approved plan could not be replaced");
        }
        Ok(id)
    } else {
        tx.execute(
            "INSERT INTO saved_rough_plans
             (name, created_at, updated_at, payload_version, summary, payload)
             VALUES (?1, ?2, ?2, ?3, ?4, ?5)",
            params![name, now, version, summary, payload],
        )?;
        Ok(tx.last_insert_rowid())
    }
}

fn delete_color(tx: &Transaction<'_>, id: i64) -> Result<()> {
    tx.execute("DELETE FROM rough_colour_photo WHERE plan_id = ?1", [id])?;
    tx.execute("DELETE FROM rough_colour WHERE plan_id = ?1", [id])?;
    Ok(())
}

fn replace_color(tx: &Transaction<'_>, id: i64, source: Option<&PlanRevision>) -> Result<()> {
    if source.is_some_and(|source| source.plan.id == id) {
        return Ok(());
    }
    delete_color(tx, id)?;
    if let Some(source) = source {
        tx.execute(
            "INSERT INTO rough_colour (plan_id, version, created, zoned_json, fit_json)
             SELECT ?1, version, created, zoned_json, fit_json FROM rough_colour WHERE plan_id = ?2",
            params![id, source.plan.id],
        )?;
        tx.execute(
            "INSERT INTO rough_colour_photo (plan_id, view, kind, width, height, encoding, data_blob)
             SELECT ?1, view, kind, width, height, encoding, data_blob FROM rough_colour_photo
             WHERE plan_id = ?2",
            params![id, source.plan.id],
        )?;
    }
    Ok(())
}

/// The color wizard's poses of plan `plan_id`: one entry for every stone whose wizard slot
/// holds a pose (a row without a wizard slot counts through its one pose). A row whose numbers
/// do not fit the types is damaged and left out.
pub(super) fn wizard_poses_of(tx: &Transaction<'_>, plan_id: i64) -> Result<Vec<PoseChoiceDto>> {
    let mut statement = tx.prepare(
        "SELECT layout_index, stone_index, COALESCE(wizard_pose, pose) FROM stone_pose_choice
         WHERE plan_id = ?1 AND COALESCE(wizard_pose, pose) <> 0
         ORDER BY layout_index, stone_index",
    )?;
    let rows = statement
        .query_map([plan_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(layout, stone, pose)| {
            Some(PoseChoiceDto {
                layout: u32::try_from(layout).ok()?,
                stone: u32::try_from(stone).ok()?,
                pose: u8::try_from(pose).ok()?,
            })
        })
        .collect())
}

/// Whether plan `plan_id` has the Stone Orientation "Best Color": its row is there, or the Rough
/// Color window stored poses for it (the rule of `Database::plan_best_color`).
fn best_color_of(tx: &Transaction<'_>, plan_id: i64) -> Result<bool> {
    let row: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM best_color_plan WHERE plan_id = ?1)",
        [plan_id],
        |row| row.get(0),
    )?;
    Ok(row || !wizard_poses_of(tx, plan_id)?.is_empty())
}

/// Makes the Stone Orientation of plan `plan_id` "Best Color" (`chosen`) or "Planner Pose".
fn set_best_color(tx: &Transaction<'_>, plan_id: i64, chosen: bool) -> Result<()> {
    tx.execute("DELETE FROM best_color_plan WHERE plan_id = ?1", [plan_id])?;
    if chosen {
        tx.execute(
            "INSERT INTO best_color_plan (plan_id) VALUES (?1)",
            [plan_id],
        )?;
    }
    Ok(())
}

/// The wizard `poses` that still name a stone of the new plan (`stone_counts` per layout) with a
/// pose that exists: a carried pose must not outlive the layout or stone it was chosen for.
pub(super) fn valid_wizard_poses(
    poses: Vec<PoseChoiceDto>,
    stone_counts: &[usize],
) -> Vec<PoseChoiceDto> {
    poses
        .into_iter()
        .filter(|choice| {
            let stones = usize::try_from(choice.layout)
                .ok()
                .and_then(|index| stone_counts.get(index));
            stones.is_some_and(|&count| {
                usize::try_from(choice.stone).is_ok_and(|stone| stone < count)
            }) && (1..pleochroma_cut_core::rough_plan::POSE_COUNT).contains(&choice.pose)
        })
        .collect()
}

/// Puts the color wizard's `poses` into plan `plan_id`, beside the planner's choices.
pub(super) fn restore_wizard_poses(
    tx: &Transaction<'_>,
    plan_id: i64,
    poses: &[PoseChoiceDto],
) -> Result<()> {
    for choice in poses {
        tx.execute(
            "INSERT INTO stone_pose_choice (plan_id, layout_index, stone_index, pose, wizard_pose)
             VALUES (?1, ?2, ?3, 0, ?4)
             ON CONFLICT(plan_id, layout_index, stone_index)
             DO UPDATE SET wizard_pose = excluded.wizard_pose",
            params![plan_id, choice.layout, choice.stone, choice.pose],
        )?;
    }
    Ok(())
}

fn write_choice(tx: &Transaction<'_>, plan_id: i64, choice: &StoneChoiceRow) -> Result<()> {
    tx.execute(
        "INSERT INTO stone_pose_choice
         (plan_id, layout_index, stone_index, pose, free_pose_json, locked, reason, wizard_pose)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
        params![
            plan_id,
            choice.layout_index,
            choice.stone_index,
            choice.pose,
            choice.free_pose_json,
            choice.locked.then_some(1_i64),
            (!choice.reason.is_empty()).then_some(choice.reason.as_str()),
        ],
    )?;
    Ok(())
}
