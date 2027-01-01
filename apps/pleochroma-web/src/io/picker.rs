//! The file pickers (`platform::files`; in the browser a hidden `<input type="file">`).
//!
//! - [`pick_and_open`]: File > Open (designs and `.hdr` maps).
//! - [`pick_design_files`]: the design library's Import (design files only); the files go to
//!   the caller instead of being opened.
//! - [`pick_bytes`]: one file of any filter, handed to the caller as its name and bytes (the
//!   Rough Planner's mesh files).

use super::{IncomingFile, open_files, oversize_message};
use crate::{
    app::{
        Ctx,
        diagnostics::console_warn,
        push::{MessageKind, show_message},
    },
    platform::{self, FileRequest, files::Picked},
    storage::LocalFuture,
};
use pleochroma_web_core::open_route::OPEN_EXTENSIONS;

/// The filter label: the design file first, then the other formats still read.
const FILTER_LABEL: &str = "Designs (.psdd, .asc, .gem, .gcs) and .hdr Maps";

/// The design library's filter label (no environment maps).
const LIBRARY_FILTER_LABEL: &str = "Designs (.psdd, .asc, .gem, .gcs)";

/// The extensions the library imports: [`OPEN_EXTENSIONS`] without the last one (`hdr`).
const LIBRARY_EXTENSIONS: [&str; 4] = [
    OPEN_EXTENSIONS[0],
    OPEN_EXTENSIONS[1],
    OPEN_EXTENSIONS[2],
    OPEN_EXTENSIONS[3],
];

/// Shows the picker for one file with the filter `label` over `extensions` and hands the
/// chosen file's name and bytes to `done`, or `None` when the picker is dismissed or the file
/// is over the page's size limit (which is reported).
pub fn pick_bytes(
    ctx: &Ctx,
    label: &str,
    extensions: &[&str],
    done: impl FnOnce(Option<(String, Vec<u8>)>) + 'static,
) {
    let ctx = ctx.clone();
    let label = label.to_string();
    let extensions: Vec<String> = extensions.iter().copied().map(str::to_owned).collect();
    platform::spawn_local(async move {
        let request = FileRequest {
            label,
            extensions,
            multiple: false,
        };
        let Some(file) = pick(request).await.into_iter().next() else {
            done(None);
            return;
        };
        if let Some(message) = oversize_message(&file.name, file.size) {
            show_message(&ctx, MessageKind::Error, &message);
            done(None);
            return;
        }
        done(read(&ctx, file).await.map(|file| (file.name, file.bytes)));
    });
}

/// The files the user chose; none for a dismissed picker, or one that failed (which goes to
/// the console).
fn pick(request: FileRequest) -> LocalFuture<'static, Vec<Picked>> {
    let picked = platform::files::pick(request);
    Box::pin(async move {
        picked.await.unwrap_or_else(|error| {
            console_warn(&format!("the file picker failed: {error}"));
            Vec::new()
        })
    })
}

/// Reads a chosen file; a failure is shown and gives `None`.
fn read(ctx: &Ctx, file: Picked) -> LocalFuture<'_, Option<IncomingFile>> {
    let name = file.name.clone();
    let bytes = file.read();
    Box::pin(async move {
        if let Ok(bytes) = bytes.await {
            Some(IncomingFile { name, bytes })
        } else {
            show_message(
                ctx,
                MessageKind::Error,
                &format!("Could not read the file \"{name}\"."),
            );
            None
        }
    })
}

/// Shows the picker for several files with the filter `label` over `extensions`, reads the
/// chosen ones and hands them to `then`. A dismissed picker gives an empty list and says
/// nothing. Each file's `File.size` is checked against the page's limits before its bytes
/// are read, and an oversize file is named and skipped.
fn pick_many(
    ctx: &Ctx,
    label: &str,
    extensions: &[&str],
    then: impl FnOnce(Vec<IncomingFile>) + 'static,
) {
    let ctx = ctx.clone();
    let label = label.to_string();
    let extensions: Vec<String> = extensions.iter().copied().map(str::to_owned).collect();
    platform::spawn_local(async move {
        let request = FileRequest {
            label,
            extensions,
            multiple: true,
        };
        let picked = pick(request).await;
        let mut files = Vec::with_capacity(picked.len());
        for file in picked {
            if let Some(message) = oversize_message(&file.name, file.size) {
                show_message(&ctx, MessageKind::Error, &message);
                continue;
            }
            files.extend(read(&ctx, file).await);
        }
        then(files);
    });
}

/// Shows the picker and opens whatever the user chose; a dismissed picker is not
/// an error and says nothing.
pub fn pick_and_open(ctx: &Ctx) {
    let c = ctx.clone();
    let asked = crate::render::design_lighting::opening_mark();
    pick_many(ctx, FILTER_LABEL, &OPEN_EXTENSIONS, move |files| {
        if !files.is_empty() {
            open_files(&c, files, asked);
        }
    });
}

/// Shows the picker for design files and hands the chosen ones to `then` (not called when the
/// picker is dismissed or every file was oversize).
pub fn pick_design_files(ctx: &Ctx, then: impl FnOnce(Vec<IncomingFile>) + 'static) {
    pick_many(
        ctx,
        LIBRARY_FILTER_LABEL,
        &LIBRARY_EXTENSIONS,
        move |files| {
            if !files.is_empty() {
                then(files);
            }
        },
    );
}
