//! Weight selection takes place on the worker. The UI receives only the eligibility result.

use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::PathBuf,
};

use pleochroma_ai::{env::OBS_LAYOUT_VERSION, model::Checkpoint};

use super::{RunRequest, Worker, WorkerEvent};

const STALE: &str =
    "The run changed while the checkpoint was being selected. Choose the file again.";

pub(super) struct PreparedCheckpoint {
    request: RunRequest,
    path: PathBuf,
    bytes: Vec<u8>,
    checkpoint: Checkpoint,
}

impl PreparedCheckpoint {
    // Re-read in bounded chunks and compare against the original bytes instead of using a
    // timestamp or digest as identity. Installation still uses the original decoded object.
    fn verify_source(&self) -> Result<(), String> {
        let open_error = |error| format!("Could not recheck {}: {error}", self.path.display());
        let mut reader = BufReader::new(File::open(&self.path).map_err(open_error)?);
        let mut expected = self.bytes.as_slice();
        loop {
            let actual = reader.fill_buf().map_err(open_error)?;
            if actual.is_empty() && expected.is_empty() {
                return Ok(());
            }
            if actual.is_empty() {
                break;
            }
            let Some(rest) = expected.strip_prefix(actual) else {
                break;
            };
            expected = rest;
            let len = actual.len();
            reader.consume(len);
        }
        Err(format!(
            "The checkpoint file {} changed. Choose it again.",
            self.path.display()
        ))
    }
}

impl Worker<'_> {
    pub(super) fn prepare_weights(&mut self, request: RunRequest, path: PathBuf) {
        if self
            .checkpoint_pending
            .as_ref()
            .is_some_and(|pending| pending.request == request)
        {
            self.checkpoint_pending = None;
            let _ = self.events.send(WorkerEvent::WeightsPrepared {
                request,
                result: Err("This checkpoint request was repeated. Choose the file again.".into()),
            });
            return;
        }
        let result = if request.generation == Some(self.run_generation) {
            self.invalidate_checkpoint();
            self.read_checkpoint(request, path)
                .map(|prepared| self.checkpoint_pending = Some(prepared))
        } else {
            Err(STALE.into())
        };
        let _ = self
            .events
            .send(WorkerEvent::WeightsPrepared { request, result });
    }

    fn read_checkpoint(
        &self,
        request: RunRequest,
        path: PathBuf,
    ) -> Result<PreparedCheckpoint, String> {
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        let checkpoint = Checkpoint::load_bytes(&bytes, OBS_LAYOUT_VERSION)
            .map_err(|error| error.to_string())?;
        self.runner
            .validate_checkpoint(&checkpoint)
            .map_err(|error| error.to_string())?;
        Ok(PreparedCheckpoint {
            request,
            path,
            bytes,
            checkpoint,
        })
    }

    pub(super) fn resolve_weights(&mut self, request: RunRequest, load: bool) {
        let pending = self
            .checkpoint_pending
            .take_if(|pending| pending.request == request);
        if !load {
            return;
        }
        let result = match pending {
            Some(pending) if request.generation == Some(self.run_generation) => self
                .busy("Loading weights…", |worker| {
                    worker.install_selected_checkpoint(pending)
                }),
            _ => Err(STALE.into()),
        };
        let _ = self
            .events
            .send(WorkerEvent::WeightsLoaded { request, result });
        self.flush_warnings();
        self.send_snapshot();
    }

    fn install_selected_checkpoint(
        &mut self,
        pending: PreparedCheckpoint,
    ) -> Result<PathBuf, String> {
        pending.verify_source()?;
        if self.signal.is_shutdown() {
            return Err("The worker is stopping.".into());
        }
        let PreparedCheckpoint {
            path,
            bytes,
            checkpoint,
            ..
        } = pending;
        drop(bytes);
        self.runner
            .install_checkpoint(checkpoint)
            .map_err(|error| error.to_string())?;
        self.restart_bookkeeping();
        self.weights_dirty = false;
        self.log(
            "CHECKPOINT",
            format!(
                "Loaded weights from {}; run statistics restarted",
                path.display()
            ),
        );
        Ok(path)
    }

    pub(super) fn invalidate_checkpoint(&mut self) {
        if let Some(pending) = self.checkpoint_pending.take() {
            let _ = self.events.send(WorkerEvent::WeightsPrepared {
                request: pending.request,
                result: Err(STALE.into()),
            });
        }
    }
}
