//! Drag-and-drop onto the page (`platform::page::on_drop`).
//!
//! A drop's files are read one after the other -- each only after its size is checked
//! against the page's limits, so an oversize file is never copied into memory -- and
//! handed to [`open_files`] together, exactly like a multi-file pick.

use super::{IncomingFile, open_files, oversize_message};
use crate::{
    app::{
        Ctx,
        diagnostics::console_warn,
        push::{MessageKind, show_message},
    },
    platform::{self, files::Picked, page},
};

/// Reads every file of a drop, then opens them together.
fn handle_drop(ctx: &Ctx, files: Vec<Picked>) {
    if files.is_empty() {
        return;
    }
    let ctx = ctx.clone();
    let asked = crate::render::design_lighting::opening_mark();
    platform::spawn_local(async move {
        let mut incoming = Vec::with_capacity(files.len());
        for file in files {
            let name = file.name.clone();
            if let Some(message) = oversize_message(&name, file.size) {
                show_message(&ctx, MessageKind::Error, &message);
                continue;
            }
            match file.read().await {
                Ok(bytes) => incoming.push(IncomingFile { name, bytes }),
                Err(_) => show_message(
                    &ctx,
                    MessageKind::Error,
                    &format!("Could not read the dropped file \"{name}\"."),
                ),
            }
        }
        if !incoming.is_empty() {
            open_files(&ctx, incoming, asked);
        }
    });
}

/// Makes the page's canvas a drop target. Without the canvas there is none.
pub fn install_drop_target(ctx: &Ctx) {
    let drop_ctx = ctx.clone();
    if let Err(error) = page::on_drop(move |files| handle_drop(&drop_ctx, files)) {
        console_warn(&error);
    }
}
