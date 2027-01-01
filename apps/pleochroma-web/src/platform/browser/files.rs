//! The file picker (`rfd`'s, on `wasm32` a hidden `<input type="file">`) and the files it
//! or a drop hands over.

use wasm_bindgen_futures::JsFuture;

use super::js_text;
use crate::platform::{FileRequest, Reply};

/// Where a file's bytes come from.
enum Source {
    Picker(rfd::FileHandle),
    Dropped(web_sys::File),
}

/// A picked or dropped file, not yet read.
pub struct Picked {
    /// The file's name, without a directory.
    pub name: String,
    /// Its size in bytes, known before it is read.
    pub size: f64,
    source: Source,
}

impl Picked {
    fn from_picker(handle: rfd::FileHandle) -> Self {
        Self {
            name: handle.file_name(),
            size: handle.inner().size(),
            source: Source::Picker(handle),
        }
    }

    pub(super) fn dropped(file: web_sys::File) -> Self {
        Self {
            name: file.name(),
            size: file.size(),
            source: Source::Dropped(file),
        }
    }

    /// Reads the whole file.
    pub fn read(self) -> Reply<Vec<u8>> {
        Box::pin(async move {
            match self.source {
                Source::Picker(handle) => Ok(handle.read().await),
                Source::Dropped(file) => JsFuture::from(file.array_buffer())
                    .await
                    .map(|buffer| js_sys::Uint8Array::new(&buffer).to_vec())
                    .map_err(|e| js_text(&e)),
            }
        })
    }
}

/// Opens the picker when the reply is first polled; a dismissed picker gives no file. Poll
/// it within the click that asked for it.
pub fn pick(request: FileRequest) -> Reply<Vec<Picked>> {
    Box::pin(async move {
        let extensions: Vec<&str> = request.extensions.iter().map(String::as_str).collect();
        let dialog = rfd::AsyncFileDialog::new().add_filter(request.label, &extensions);
        let handles = if request.multiple {
            dialog.pick_files().await.unwrap_or_default()
        } else {
            dialog.pick_file().await.into_iter().collect()
        };
        Ok(handles.into_iter().map(Picked::from_picker).collect())
    })
}
