//! Web overlays for the output section of the learning path: saving and opening a design
//! file, the .asc and .gcs exports, the cutting sheet and the diagram picture. On the web a
//! file is a browser download and a toast is a browser message.

use super::super::overlay::{GuideOverlay, StepOverlay};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![
        output_save(),
        output_open(),
        export_asc(),
        export_gcs(),
        cutting_sheet(),
        diagram_png(),
    ]
}

/// The "look for" line of a finished download: the web reports `Downloaded` and the file name.
const DOWNLOADED: &str = "A message says Downloaded, followed by the file name.";

/// The action line of a finished Save dialog on the desktop.
const SAVE_DIALOG: &str = "In the Save dialog choose a folder and a name, then click Save.";

fn output_save() -> GuideOverlay {
    GuideOverlay::new("output-save")
        .step(StepOverlay::of("Make a change").line(
            "The row reads 35.0, the window title starts with an asterisk and the status strip shows an amber UNSAVED badge.",
            "The row reads 35.0 and an amber UNSAVED chip shows in the dock.",
        ))
        .step(
            StepOverlay::of("Save the design")
                .line(
                    "Choose File > Save in the command bar (or press Ctrl+S).",
                    "Choose [[File]] > [[Save Design (.psdd)]] in the menu bar (or press Ctrl+S).",
                )
                .line(
                    "The first time, a Save As dialog offers a name; choose a folder and click Save.",
                    "Your browser downloads the file, usually into your Downloads folder.",
                )
                .line(
                    "A toast names the file, and the UNSAVED badge and the asterisk go away.",
                    "A message says Downloaded, followed by the file name, and the UNSAVED chip goes away.",
                )
                .sub(
                    " Save also adds or updates the design's entry in your library.",
                    "",
                ),
        )
        .step(
            StepOverlay::of("Save again, and Save As")
                .retitle("Save again")
                .line(
                    "After the first Save, the file belongs to the design.",
                    "Every Save writes the whole design again.",
                )
                .line(
                    "Save now writes straight to the same file, and keeps the previous version beside it as a .bak, one generation back.",
                    "Each Save downloads a new .psdd file; your browser may number it, for example design (1).psdd.",
                )
                .line(
                    "Save As (File menu, or Ctrl+Shift+S) always asks for a file, and the design belongs to the new file from then on.",
                    "Save .asc (File menu, or Ctrl+Shift+S) writes only the cutting instructions, as an .asc file.",
                ),
        )
        .step(
            StepOverlay::of("If the program closes first")
                .retitle("If the page closes first")
                .line(
                    "While there are unsaved changes the program writes an autosave every two minutes, to its own folder, never over your design.",
                    "While there are unsaved changes the page keeps an autosave in this browser, never over a file of yours.",
                )
                .drop_line("After an unclean exit, the next start asks Recover Unsaved Work? with Recover, Not Now and Delete.")
                .drop_line("A recovered design is never written back by Save: the first Save asks for a file name."),
        )
}

fn output_open() -> GuideOverlay {
    GuideOverlay::new("output-open")
        .step(
            StepOverlay::of("Save the design first")
                .line(
                    "Choose File > Save in the command bar.",
                    "Choose [[File]] > [[Save Design (.psdd)]] in the menu bar.",
                )
                .line(
                    "Choose a folder, keep the name offered and click Save.",
                    "Your browser downloads the file; note where it goes.",
                )
                .line(
                    "A toast names the file you saved.",
                    "A message says Downloaded, followed by the file name.",
                ),
        )
        .step(
            StepOverlay::of("Open it")
                .line(
                    "Choose File > Open in the command bar (or press Ctrl+O).",
                    "Choose [[File]] > [[Open...]] in the menu bar (or press Ctrl+O).",
                )
                .line(
                    "The window title names the file, and the design is as you saved it.",
                    "The design is as you saved it.",
                ),
        )
        .step(
            StepOverlay::of("More ways to open")
                .drop_line("File, Open Recent lists the designs you opened or saved lately.")
                .sub(
                    "and Save writes a new .psdd beside it, never over your file",
                    "and [[Save Design (.psdd)]] downloads a new .psdd file",
                ),
        )
}

fn export_asc() -> GuideOverlay {
    GuideOverlay::new("output-export-asc")
        .step(
            StepOverlay::of("The .asc file")
                .line(
                    "Export Edited .asc... in the command bar's File menu writes the design as you edited it, wherever you choose.",
                    "Save .asc in the File menu writes the design as you edited it, as an .asc download.",
                )
                .line(
                    "It does not add anything to your library. Save writes the whole .psdd design file instead.",
                    "Save Design (.psdd) writes the whole design file instead.",
                )
                .drop_line("Copy Cutting Instructions, in the same menu, puts the cut order on the clipboard as text instead."),
        )
        .step(
            StepOverlay::of("Export it")
                .line(
                    "Choose File > Export Edited .asc... in the command bar or in the menu at the top of the window.",
                    "Choose [[File]] > [[Save .asc]] (Ctrl+Shift+S).",
                )
                .line(SAVE_DIALOG, "Your browser downloads the .asc file.")
                .line(
                    "A toast says Exported the edited design to the path you chose.",
                    DOWNLOADED,
                )
                .line(
                    "If the design does not solve to a closed solid you are asked first; Export Anyway stamps a warning into the file's header, and Cancel writes nothing.",
                    "If the design does not solve to a closed solid the file is still written, with a warning stamped into its header, and the message says so.",
                ),
        )
}

fn export_gcs() -> GuideOverlay {
    GuideOverlay::new("output-export-gcs")
        .step(
            StepOverlay::of("Gem Cut Studio files").sub("as Export Edited .asc", "as Save .asc"),
        )
        .step(
            StepOverlay::of("Export it")
                .line(
                    "The export sits in the command bar's File menu and in the File menu at the top of the window.",
                    "The export sits in the File menu at the top of the window.",
                )
                .line(
                    "Click File in the command bar, then Export as Gem Cut Studio (.gcs)...",
                    "Choose [[File]] > [[Export .gcs]].",
                )
                .line(SAVE_DIALOG, "Your browser downloads the .gcs file.")
                .line(
                    "A toast says Exported the edited design to the path you chose.",
                    DOWNLOADED,
                ),
        )
}

fn cutting_sheet() -> GuideOverlay {
    GuideOverlay::new("output-cutting-sheet")
        .step(StepOverlay::of("A sheet to print").highlight("schedule_cutting_sheet"))
        .step(
            StepOverlay::of("Export it")
                .highlight("schedule_cutting_sheet")
                .line(
                    "The sheet is in the File menu of the command bar.",
                    "The sheet is in the Cutting Instructions tab and in the File menu.",
                )
                .line(
                    "Click File in the command bar, then Export Cutting Sheet (HTML)...",
                    "Open the [[Cutting Instructions]] tab in the inspector, then click [[Cutting Sheet (HTML)]] (or choose [[File]] > [[Download Cutting Sheet (HTML)]]).",
                )
                .line(SAVE_DIALOG, "Your browser downloads the sheet.")
                .line(
                    "A toast says Wrote cutting sheet to the path you chose.",
                    DOWNLOADED,
                ),
        )
        .step(StepOverlay::of("Open and print").line(
            "For the standard template alone, as a PDF ready to print, choose Export Cutting Sheet (PDF)... in the same File menu.",
            "For the standard template alone, as a PDF ready to print, click [[Cutting Sheet (PDF)]] in the [[Cutting Instructions]] tab (or choose [[File]] > [[Download Cutting Sheet (PDF)]]).",
        ))
}

fn diagram_png() -> GuideOverlay {
    GuideOverlay::new("output-diagram-png")
        .step(StepOverlay::of("The diagram as a picture").highlight("schedule_diagram"))
        .step(
            StepOverlay::of("Export it")
                .highlight("schedule_diagram")
                .line(
                    "The diagram is in the File menu of the command bar.",
                    "The diagram is in the Cutting Instructions tab and in the File menu.",
                )
                .line(
                    "Click File in the command bar, then Export Diagram (PNG)...",
                    "Open the [[Cutting Instructions]] tab in the inspector, then click [[Diagram (PNG)]] (or choose [[File]] > [[Download Diagram PNG]]).",
                )
                .line(SAVE_DIALOG, "Your browser downloads the picture.")
                .line(
                    "A toast says Wrote diagram to the path you chose.",
                    DOWNLOADED,
                ),
        )
}
