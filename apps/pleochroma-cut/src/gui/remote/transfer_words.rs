//! The Transfer texts of the export dialog, the tilt video section and Edit Render Job.

use crate::{
    MainWindow, RemoteWorkerModel, TransferWords,
    bridge::export_thread::{ComputeTarget, LocalPart},
    gui::render::render_export::queue::compute_target_from_index,
    settings::ExportTransfer,
};
use slint::ComponentHandle;

/// The label of the switch in the Render tab, as `live_compute_picker.slint` draws it.
const SHARE_SWITCH: &str = "Final-Picture Exports: This Machine Renders a Share Too";

/// The four texts for `compute`, the switch `share` and a video or a still.
fn transfer_words(compute: ComputeTarget, share: bool, video: bool) -> TransferWords {
    let full = if compute.local_part(ExportTransfer::FullData, share) == LocalPart::Nothing {
        "The coordinator sends its raw light samples. This computer only puts the picture \
         together."
    } else {
        "The coordinator sends its raw light samples. They are merged with the ones traced here."
    };

    let part = compute.local_part(ExportTransfer::FinalPicture, share);
    let sent = if video {
        "The coordinator finishes the picture and sends one PNG file per frame, which is far \
         less data."
    } else {
        "The coordinator finishes the picture and sends one PNG file, which is far less data."
    };
    let traced = match part {
        LocalPart::Share => " This computer traces a share of the samples too.",
        LocalPart::Nothing => " This computer traces nothing.",
        LocalPart::Samples => "",
    };
    let picture = format!("{sent}{traced}");

    let switch = match part {
        LocalPart::Share => format!(
            " To keep this computer free, choose Remote Only or switch off \"{SHARE_SWITCH}\" \
             in the Render tab."
        ),
        LocalPart::Nothing if compute == ComputeTarget::Both => {
            format!(" \"{SHARE_SWITCH}\" is off in the Render tab.")
        }
        LocalPart::Nothing | LocalPart::Samples => String::new(),
    };
    let note = format!(
        "{picture}{switch} A single worker in place of a coordinator cannot finish a picture; \
         the export uses Full Data then."
    );

    TransferWords {
        full_data: full.into(),
        final_picture: picture.into(),
        full_data_note: full.into(),
        final_picture_note: note.into(),
    }
}

/// Answers `RemoteWorkerModel.transfer_words`.
pub(super) fn setup_transfer_words_callback(ui: &MainWindow) {
    ui.global::<RemoteWorkerModel>()
        .on_transfer_words(|compute, share, video| {
            transfer_words(compute_target_from_index(compute), share, video)
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPUTES: [ComputeTarget; 3] = [
        ComputeTarget::LocalOnly,
        ComputeTarget::RemoteOnly,
        ComputeTarget::Both,
    ];

    #[test]
    fn the_transfer_words_follow_what_the_export_traces_here() {
        for compute in COMPUTES {
            for share in [false, true] {
                for video in [false, true] {
                    let words = transfer_words(compute, share, video);
                    let fin = compute.local_part(ExportTransfer::FinalPicture, share);
                    let full = compute.local_part(ExportTransfer::FullData, share);
                    let case = format!("{compute:?} {share} {video}");
                    assert_eq!(
                        words
                            .final_picture
                            .contains("This computer traces a share of the samples too."),
                        fin == LocalPart::Share,
                        "{case}"
                    );
                    assert_eq!(
                        words
                            .final_picture
                            .contains("This computer traces nothing."),
                        fin == LocalPart::Nothing,
                        "{case}"
                    );
                    assert_eq!(
                        words.full_data.contains("merged with the ones traced here"),
                        full == LocalPart::Samples,
                        "{case}"
                    );
                    assert_eq!(
                        words.full_data.contains("only puts the picture together"),
                        full == LocalPart::Nothing,
                        "{case}"
                    );
                    assert_eq!(words.full_data_note, words.full_data, "{case}");
                    assert!(
                        words
                            .final_picture_note
                            .starts_with(words.final_picture.as_str()),
                        "{case}"
                    );
                    assert_eq!(
                        words.final_picture.contains("one PNG file per frame"),
                        video,
                        "{case}"
                    );
                    for text in [
                        &words.full_data,
                        &words.final_picture,
                        &words.full_data_note,
                        &words.final_picture_note,
                    ] {
                        for wrong in ["does not help", "do not help", "the remote"] {
                            assert!(!text.contains(wrong), "{case}: {text}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_transfer_texts_word_for_word() {
        const FULL_MERGED: &str = "The coordinator sends its raw light samples. They are merged \
                                   with the ones traced here.";
        const FULL_ALONE: &str = "The coordinator sends its raw light samples. This computer \
                                  only puts the picture together.";
        const PICTURE: &str = "The coordinator finishes the picture and sends one PNG file, \
                               which is far less data.";
        const FRAMES: &str = "The coordinator finishes the picture and sends one PNG file per \
                              frame, which is far less data.";
        const SHARE: &str = " This computer traces a share of the samples too.";
        const NOTHING: &str = " This computer traces nothing.";
        const KEEP_FREE: &str = " To keep this computer free, choose Remote Only or switch off \
                                 \"Final-Picture Exports: This Machine Renders a Share Too\" in \
                                 the Render tab.";
        const IS_OFF: &str = " \"Final-Picture Exports: This Machine Renders a Share Too\" is \
                              off in the Render tab.";
        const SINGLE: &str = " A single worker in place of a coordinator cannot finish a \
                              picture; the export uses Full Data then.";
        use ComputeTarget::{Both, LocalOnly, RemoteOnly};

        let rows = [
            (
                (Both, true, false),
                FULL_MERGED,
                format!("{PICTURE}{SHARE}"),
                format!("{PICTURE}{SHARE}{KEEP_FREE}{SINGLE}"),
            ),
            (
                (Both, false, false),
                FULL_MERGED,
                format!("{PICTURE}{NOTHING}"),
                format!("{PICTURE}{NOTHING}{IS_OFF}{SINGLE}"),
            ),
            (
                (RemoteOnly, true, false),
                FULL_ALONE,
                format!("{PICTURE}{NOTHING}"),
                format!("{PICTURE}{NOTHING}{SINGLE}"),
            ),
            (
                (RemoteOnly, false, false),
                FULL_ALONE,
                format!("{PICTURE}{NOTHING}"),
                format!("{PICTURE}{NOTHING}{SINGLE}"),
            ),
            (
                (Both, true, true),
                FULL_MERGED,
                format!("{FRAMES}{SHARE}"),
                format!("{FRAMES}{SHARE}{KEEP_FREE}{SINGLE}"),
            ),
            (
                (RemoteOnly, false, true),
                FULL_ALONE,
                format!("{FRAMES}{NOTHING}"),
                format!("{FRAMES}{NOTHING}{SINGLE}"),
            ),
            (
                (LocalOnly, true, false),
                FULL_MERGED,
                PICTURE.to_owned(),
                format!("{PICTURE}{SINGLE}"),
            ),
        ];
        for ((compute, share, video), full, picture, note) in rows {
            let words = transfer_words(compute, share, video);
            let case = format!("{compute:?} {share} {video}");
            assert_eq!(words.full_data.as_str(), full, "{case}");
            assert_eq!(words.full_data_note.as_str(), full, "{case}");
            assert_eq!(words.final_picture.as_str(), picture.as_str(), "{case}");
            assert_eq!(words.final_picture_note.as_str(), note.as_str(), "{case}");
        }
    }

    #[test]
    fn the_named_switch_is_the_one_on_screen() {
        let source = pleochroma_rules::SourceText::new(
            "ui/components/settings_dialog/live_compute_picker.slint",
            include_str!("../../../ui/components/settings_dialog/live_compute_picker.slint"),
        )
        .expect("a Slint file");
        let tree = pleochroma_rules::SlintTree::new(&source);
        let found: Vec<usize> = (0..tree.blocks().len())
            .filter(|&id| {
                tree.bindings(id).iter().any(|binding| {
                    binding.name == "checked"
                        && binding.value == "SettingsModel.contribute_to_final_picture"
                })
            })
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        let label = tree
            .bindings(found[0])
            .into_iter()
            .find(|binding| binding.name == "text")
            .map(|binding| binding.value);
        assert_eq!(label, Some(format!("\"{SHARE_SWITCH}\"")));
    }

    #[test]
    fn the_callback_answers_with_the_words_of_the_rule() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_transfer_words_callback(&ui);
            let model = ui.global::<RemoteWorkerModel>();

            let both = model.invoke_transfer_words(2, true, false);
            assert!(both.final_picture.contains("traces a share"));
            assert_eq!(both, transfer_words(ComputeTarget::Both, true, false));
            assert_eq!(
                model.invoke_transfer_words(1, false, true),
                transfer_words(ComputeTarget::RemoteOnly, false, true)
            );
            assert_eq!(
                model.invoke_transfer_words(0, true, false),
                transfer_words(ComputeTarget::LocalOnly, true, false)
            );
            assert_eq!(
                model.invoke_transfer_words(7, false, false),
                transfer_words(ComputeTarget::Both, false, false)
            );
        });
    }
}
