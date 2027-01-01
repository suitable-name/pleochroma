//! One clipboard holder: every page copies through `gui/util/clipboard_thread.rs`, the only
//! file that opens the system clipboard.

use pleochroma_rules::code_view;

use super::walked;

const HOLDER: &str = "src/gui/util/clipboard_thread.rs";

/// Fails when a page opens a clipboard of its own beside the holder.
#[test]
fn only_the_clipboard_thread_opens_the_clipboard() {
    let openers: Vec<String> = walked()
        .iter()
        .filter(|file| file.path.starts_with("src/"))
        .filter(|file| {
            file.text()
                .is_some_and(|text| code_view(&file.path, text).contains("Clipboard::new("))
        })
        .map(|file| file.path.clone())
        .collect();
    assert_eq!(openers, [HOLDER]);
}
