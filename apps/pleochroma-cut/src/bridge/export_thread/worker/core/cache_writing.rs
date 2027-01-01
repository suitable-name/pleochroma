//! The thread that writes a kept cache beside the render, and what it says at the end.

use crate::{
    bridge::export_thread::cache_run::{self, Kept, Persist},
    gui::{
        background::guarded,
        thread_start::{refusal_sentence, start_scoped},
    },
};
use pleochroma::renderer::path_cache::PathCacheFrame;
use std::{sync::atomic::AtomicBool, thread};

/// Runs `render`, beside the thread that writes the cache of `work` when there is one.
///
/// The writer is joined before this returns. `end` then receives what the cutter reads about a
/// cache that was not kept whole, and stays as it was otherwise.
pub(super) fn while_writing_cache<R>(
    work: Option<(Persist, &PathCacheFrame<'_, '_>)>,
    cancel: &AtomicBool,
    end: &mut Option<String>,
    render: impl FnOnce() -> R,
) -> R {
    let Some((persist, frame)) = work else {
        return render();
    };
    let claim = persist.new_claim();
    thread::scope(|scope| {
        let writer = start_scoped("path-cache-write", scope, move || {
            guarded("the path cache writer", || {
                cache_run::write_cache(frame, persist, cancel)
            })
        });
        // An unfinished folder looks like another writer's work for a while, so no later render
        // could keep its cache.
        if writer.is_err()
            && let Some(folder) = claim
        {
            folder.delete();
        }
        let rendered = render();
        *end = match writer {
            Ok(writer) => writer_end(writer.join()).sentence(),
            Err(error) => Some(refusal_sentence("The path cache is not kept", &error)),
        };
        rendered
    })
}

/// What a joined writer says became of the cache; a panic, caught or not, kept nothing.
pub(super) fn writer_end(joined: thread::Result<Result<Kept, String>>) -> Kept {
    match joined {
        Ok(Ok(kept)) => kept,
        Ok(Err(_)) | Err(_) => Kept::No("the writer stopped unexpectedly".to_owned()),
    }
}
