//! Browser cutting sheet downloads. The page supplies the browser, message and lesson hooks.

use pleochroma_editor::{cut_sheet::SheetPdf, guide::viewing_events::SHEET_EXPORTED};

/// The message to show after the browser accepts a PDF.
#[derive(Debug, PartialEq, Eq)]
pub enum SheetMessage {
    /// All characters can be printed.
    Success(String),
    /// The PDF was downloaded, but some characters print as boxes.
    Warning(String),
}

/// Hand the complete PDF to the browser. The delivery hook reports its own errors.
/// Only a successful handoff gets a download message and counts toward a lesson.
pub fn deliver_sheet_pdf(
    name: &str,
    pdf: &SheetPdf,
    deliver: impl FnOnce(&str, &[u8]) -> bool,
    show: impl FnOnce(SheetMessage),
    raise: impl FnOnce(&'static str),
) {
    if !deliver(name, &pdf.bytes) {
        return;
    }
    show(pdf.notice().map_or_else(
        || SheetMessage::Success(format!("Downloaded {name}.")),
        |notice| SheetMessage::Warning(format!("Downloaded {name}. {notice}")),
    ));
    raise(SHEET_EXPORTED);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    use pleochroma_editor::cut_sheet::{
        SheetDetails, SheetMaterials, cutting_sheet_pdf_with_default,
    };

    fn sheet(title: &str) -> SheetPdf {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.meta.headers = vec![title.to_owned()];
        let solved = design.solve().expect("the round brilliant solves");
        cutting_sheet_pdf_with_default(
            &design,
            &solved,
            SheetMaterials::default(),
            None,
            &SheetDetails::from_design(&design),
        )
        .expect("the round brilliant closes")
    }

    fn download(pdf: &SheetPdf, accepted: bool) -> (Option<SheetMessage>, Option<&'static str>) {
        let mut attempted = false;
        let mut message = None;
        let mut event = None;
        deliver_sheet_pdf(
            "round_cutting_sheet.pdf",
            pdf,
            |name, bytes| {
                attempted = true;
                assert_eq!(name, "round_cutting_sheet.pdf");
                assert!(bytes.starts_with(b"%PDF-"));
                assert_eq!(bytes, pdf.bytes.as_slice());
                accepted
            },
            |shown| message = Some(shown),
            |raised| event = Some(raised),
        );
        assert!(attempted);
        (message, event)
    }

    #[test]
    fn missing_characters_warn_after_download_and_count_for_the_lesson() {
        let pdf = sheet("Round 漢");
        let notice = pdf.notice().expect("the font lacks the title character");
        assert!(notice.contains('漢'));
        let (message, event) = download(&pdf, true);
        assert_eq!(
            message,
            Some(SheetMessage::Warning(format!(
                "Downloaded round_cutting_sheet.pdf. {notice}"
            )))
        );
        assert_eq!(event, Some(SHEET_EXPORTED));
    }

    #[test]
    fn supported_characters_keep_the_success_message_and_count_for_the_lesson() {
        let (message, event) = download(&sheet("Round"), true);
        assert_eq!(
            message,
            Some(SheetMessage::Success(
                "Downloaded round_cutting_sheet.pdf.".to_owned()
            ))
        );
        assert_eq!(event, Some(SHEET_EXPORTED));
    }

    #[test]
    fn failed_delivery_leaves_the_error_visible_and_does_not_count_for_the_lesson() {
        assert_eq!(download(&sheet("Round 漢"), false), (None, None));
    }
}
