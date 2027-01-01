//! "Locate HDR Map" in the edit dialog: the file picker, the background hash check and the
//! verdict it lands as.

use super::{
    hdr_ticket::{HdrStamp, HdrVerdict, hdr_verdict, row_current},
    load::job_of_row,
    seed::{SESSION, Seed},
    wiring::refresh,
};
use crate::{
    MainWindow,
    bridge::remote::hdr_asset::{MapUse, load_verified_hdr_file, queue_hdr_work},
    gui::{
        background::Asked,
        pickers::{PickerFilter, PickerKind, PickerRequest, pick},
        vault_desk::{self, Vault},
    },
};
use pleochroma_render_jobs::RenderJobFile;
use slint::ComponentHandle as _;
use std::path::{Path, PathBuf};

/// The text under the dialog's buttons while a picked map is checked.
pub(super) const HDR_CHECKING_TEXT: &str = "Checking the HDR map...";

/// The dialog a check was started for, and whether that check is still the newest.
#[derive(Clone)]
pub(super) struct HdrTicket {
    pub(super) stamp: HdrStamp,
    pub(super) asked: Asked,
}

/// The stamp of the dialog that `seed` belongs to.
const fn stamp_of(seed: &Seed) -> HdrStamp {
    HdrStamp {
        id: seed.id,
        generation: seed.generation,
    }
}

impl Seed {
    /// A picked file is checked now: older checks are no longer wanted, an older failure goes.
    pub(super) fn begin_hdr_check(&mut self) -> Asked {
        self.message.clear();
        self.hdr_checking = true;
        self.hdr_question.ask()
    }

    /// Applies the answer of a check. `false` for [`HdrVerdict::Ignore`]: nothing changed.
    pub(super) fn land_hdr(
        &mut self,
        verdict: HdrVerdict,
        result: Result<PathBuf, String>,
    ) -> bool {
        if verdict == HdrVerdict::Ignore {
            return false;
        }
        self.hdr_checking = false;
        match (verdict, result) {
            (HdrVerdict::RowChanged, _) => {
                self.refused = Some("This job changed while you were editing.".to_string());
            }
            (HdrVerdict::RowUnread, _) => {
                self.message =
                    "The job could not be read. Try locating the HDR map again.".to_string();
            }
            (HdrVerdict::Accept, Ok(path)) => {
                self.hdr_path = Some(path);
                self.message.clear();
            }
            (_, Err(error)) => self.message = error,
            (_, Ok(_)) => {}
        }
        true
    }
}

impl HdrTicket {
    /// Whether the answer still belongs to the open dialog and no newer file was picked.
    pub(super) fn matches(&self, seed: &Seed) -> bool {
        self.asked.still_wanted() && self.stamp.is_current(&stamp_of(seed))
    }
}

/// The job that row `id` holds now; `None` for a job that is gone.
fn read_row(vault: Option<Vault>, id: i64) -> Result<Option<RenderJobFile>, String> {
    let vault = vault.ok_or_else(|| "The job list is not available.".to_owned())?;
    vault.read(|db| {
        let row = db
            .get_render_job(id)
            .map_err(|error| format!("The job could not be read: {error}"))?;
        row.map(|row| job_of_row(db, &row)).transpose()
    })
}

/// What the worker of a check found: the job of the row, then the verified file.
type Checked = (
    Result<Option<RenderJobFile>, String>,
    Result<PathBuf, String>,
);

/// Locate HDR Map: a new place is accepted only when the file has the job's hash.
pub(super) fn locate_hdr(ui: &MainWindow) {
    let source = SESSION.with(|slot| {
        let seed = slot.as_ref()?;
        let source = seed.job.hdr.as_ref()?;
        let base = Path::new(&seed.job.output)
            .parent()
            .unwrap_or_else(|| Path::new(""));
        let folder = seed
            .job
            .hdr_path(base)
            .and_then(|path| path.parent().map(Path::to_path_buf));
        Some((stamp_of(seed), folder, source.sha256_hex.clone()))
    });
    let Some((stamp, folder, hash)) = source else {
        return;
    };
    let request = PickerRequest {
        kind: PickerKind::OpenFile,
        title: Some("Locate HDR Map".to_string()),
        filters: vec![PickerFilter {
            label: "HDR map".to_string(),
            extensions: vec!["hdr".to_string()],
        }],
        default_file_name: None,
        start_at: folder,
    };
    pick(ui, request, move |ui, picked| {
        if let Some(path) = picked {
            check_picked_hdr(ui, stamp, path, hash);
        }
    });
}

/// Checks the picked file, when the dialog that asked for it is still the open one.
fn check_picked_hdr(ui: &MainWindow, stamp: HdrStamp, path: PathBuf, hash: String) {
    let ticket = SESSION.with_mut(|slot| {
        let seed = slot
            .as_mut()
            .filter(|seed| stamp.is_current(&stamp_of(seed)))?;
        let asked = seed.begin_hdr_check();
        Some(HdrTicket { stamp, asked })
    });
    let Some(ticket) = ticket else {
        return;
    };
    refresh(ui);
    let weak = ui.as_weak();
    let completion = ticket.clone();
    let vault = vault_desk::vault();
    let id = ticket.stamp.id;
    let queued = queue_hdr_work(
        MapUse::JobCheck,
        move || {
            let file = load_verified_hdr_file(&path, Some(&hash)).map(|_| path);
            Ok((read_row(vault, id), file))
        },
        move |result| {
            let _ = weak.upgrade_in_event_loop(move |ui| hdr_checked(&ui, &completion, result));
        },
    );
    if let Err(refusal) = queued {
        hdr_checked(ui, &ticket, Err(refusal));
    }
}

fn hdr_checked(ui: &MainWindow, ticket: &HdrTicket, result: Result<Checked, String>) {
    let current = SESSION.with_mut(|slot| {
        slot.as_mut().is_some_and(|seed| {
            let is_current = ticket.matches(seed);
            let (unchanged, file) = match result {
                Ok((row, file)) => (row_current(&row, &seed.job), file),
                // Work that did not run or stopped read no row: its sentence is shown, and a
                // later save still checks the row.
                Err(sentence) => (Some(true), Err(sentence)),
            };
            let verdict = hdr_verdict(is_current, unchanged, file.is_ok());
            seed.land_hdr(verdict, file)
        })
    });
    if current {
        refresh(ui);
    }
}
