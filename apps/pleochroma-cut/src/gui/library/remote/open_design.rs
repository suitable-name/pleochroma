//! Reads one entry of a remote library with its design files, as the record the loader of local
//! designs takes.

use super::{remote_refusal, transport_refusal};
use crate::gui::library::detail::{full_record, target::remote_revision};
use pleochroma_library_mirror::{
    LibraryTransport,
    browse::{self, BrowseError, BrowsedRecord},
};
use pleochroma_net::library::{DesignRecord, MAX_ATTACHMENT_CONTENT_BYTES};
use pleochroma_vault::{
    local::{DesignFileKind, is_native_design_name},
    model::{damaged::left_out_notice, entry::FullDiagramRecord, file::AttachedFile},
};
use std::fmt::Display;

/// What is said when the design on the remote is no longer the one that was asked for.
const CHANGED: &str = "The remote design changed. Select it again to refresh.";

/// The version of a design the window shows.
pub(in crate::gui) struct ShownVersion {
    /// The address of the shown record.
    pub url: String,
    /// The shown record's version, as the window holds it.
    pub revision: String,
}

/// Library entry `entry_id` of the remote with every design file attached to it, all of one
/// version. With `shown`, only the version the window shows is read. It blocks: call it on a
/// worker.
///
/// # Errors
///
/// A sentence for the cutter: the request failed or was refused, the design is gone, changed
/// or incomplete, or a design file is too large.
pub(in crate::gui) fn read_remote_entry<T: LibraryTransport>(
    transport: &T,
    entry_id: i64,
    shown: Option<&ShownVersion>,
) -> Result<FullDiagramRecord, String>
where
    T::Error: Display,
{
    let record = match browse::fetch_record(transport, entry_id) {
        Ok(BrowsedRecord::Complete(record)) => record,
        Ok(BrowsedRecord::Incomplete { left_out, .. }) => {
            return Err(left_out_notice(&left_out).unwrap_or_else(|| CHANGED.to_owned()));
        }
        Err(error) => return Err(remote_refusal(&error, transport_refusal::<T>)),
    };
    // A record without a version cannot be held on to.
    let is_shown = shown.is_none_or(|shown| {
        record.url == shown.url && remote_revision(&record.version) == shown.revision
    });
    if record.version == [0; 32] || !is_shown {
        return Err(CHANGED.to_owned());
    }
    let files = design_files(transport, &record)?;
    match browse::fetch_record(transport, entry_id) {
        Ok(BrowsedRecord::Complete(again))
            if again.version == record.version && again.url == record.url =>
        {
            Ok(full_record(&record, files))
        }
        Ok(_) => Err(CHANGED.to_owned()),
        Err(error) => Err(remote_refusal(&error, transport_refusal::<T>)),
    }
}

/// The design files attached to `record`, in the record's order; none for a record without one.
fn design_files<T: LibraryTransport>(
    transport: &T,
    record: &DesignRecord,
) -> Result<Vec<AttachedFile>, String>
where
    T::Error: Display,
{
    let limit = u64::try_from(MAX_ATTACHMENT_CONTENT_BYTES).unwrap_or(u64::MAX);
    record
        .attachments
        .iter()
        .filter(|meta| {
            is_native_design_name(&meta.name)
                || DesignFileKind::from_file_name(&meta.name).is_some()
        })
        .map(
            |meta| match browse::fetch_attachment(transport, meta, limit) {
                Ok(Some(file)) => Ok(file),
                Ok(None) => Err(format!(
                    "'{}' is too large to be read from the remote library.",
                    meta.name
                )),
                // The record named the file a moment ago.
                Err(BrowseError::NotFound) => Err(CHANGED.to_owned()),
                Err(error) => Err(remote_refusal(&error, transport_refusal::<T>)),
            },
        )
        .collect()
}

/// A remote library with the one entry 7, "Cut", and `files` attached to it under the ids 100,
/// 101 and so on.
#[cfg(test)]
pub(in crate::gui) fn fake_remote(
    files: &[(&str, Vec<u8>)],
) -> pleochroma_library_mirror::testing::FakeTransport {
    use pleochroma_library_mirror::testing::{FakeTransport, design_record};
    use pleochroma_net::library::AttachedFileMeta;

    let mut record = design_record(7, "Cut", "https://example.test/7", "1.0");
    record.attachments = (100_i64..)
        .zip(files)
        .map(|(id, (name, bytes))| AttachedFileMeta {
            id,
            name: (*name).to_owned(),
            url: String::new(),
            size: u64::try_from(bytes.len()).expect("fits"),
        })
        .collect();
    let mut transport = FakeTransport::new(Vec::new(), vec![record]).for_browse();
    for (id, (name, bytes)) in (100_i64..).zip(files) {
        transport = transport.with_attachment(id, name, bytes.clone());
    }
    transport
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_library_mirror::{
        Failure,
        testing::{FakeTransport, design_record},
    };
    use pleochroma_net::{
        client::ClientError,
        framing::FramingError,
        library::{AttachedFileMeta, LibraryRequest, LibraryResponse},
        messages::{ErrorMsg, NetError, error_codes},
    };
    use std::{cell::RefCell, collections::VecDeque, io, sync::atomic::Ordering};

    const LOST: &str = "Could not reach the remote library: ";
    const GONE: &str = "That design is no longer in the remote library.";

    /// A transport that answers with the replies of its list, one per request.
    struct Script {
        replies: RefCell<VecDeque<Result<LibraryResponse, ClientError>>>,
    }

    impl Script {
        fn new(replies: Vec<Result<LibraryResponse, ClientError>>) -> Self {
            Self {
                replies: RefCell::new(replies.into()),
            }
        }
    }

    impl LibraryTransport for Script {
        type Error = ClientError;

        fn request(&self, _: &LibraryRequest) -> Result<LibraryResponse, ClientError> {
            self.replies
                .borrow_mut()
                .pop_front()
                .expect("a scripted reply")
        }

        fn failure(error: &ClientError) -> Failure {
            match error {
                ClientError::Net(_) => Failure::Dropped,
                _ => Failure::Request,
            }
        }
    }

    fn record(version_byte: u8) -> DesignRecord {
        let mut record = design_record(7, "Cut", "https://example.test/7", "1.0");
        record.attachments = vec![AttachedFileMeta {
            id: 100,
            name: "cut.psdd".to_owned(),
            url: String::new(),
            size: 6,
        }];
        record.version = [version_byte; 32];
        record
    }

    fn design(record: DesignRecord) -> LibraryResponse {
        LibraryResponse::Design(Box::new(record))
    }

    fn file() -> LibraryResponse {
        LibraryResponse::Attachment {
            name: "cut.psdd".into(),
            content: b"native".to_vec(),
        }
    }

    fn incomplete(left_out: &[&str]) -> LibraryResponse {
        LibraryResponse::IncompleteDesign {
            record: Box::new(record(1)),
            left_out: left_out.iter().map(|text| (*text).to_owned()).collect(),
        }
    }

    fn dropped() -> ClientError {
        ClientError::Net(NetError::Framing(FramingError::Io(io::Error::new(
            io::ErrorKind::ConnectionReset,
            "reset",
        ))))
    }

    fn refused(text: &str) -> LibraryResponse {
        LibraryResponse::Error(ErrorMsg {
            code: error_codes::LIBRARY_FAILED,
            message: text.into(),
            request_id: None,
        })
    }

    fn error_of<T: LibraryTransport>(
        transport: &T,
        entry_id: i64,
        shown: Option<&ShownVersion>,
    ) -> Option<String>
    where
        T::Error: Display,
    {
        read_remote_entry(transport, entry_id, shown).err()
    }

    fn attached(full: &FullDiagramRecord) -> Vec<(&str, &[u8])> {
        full.attached_files
            .iter()
            .map(|file| (file.name.as_str(), file.content.as_slice()))
            .collect()
    }

    #[test]
    fn a_remote_entry_is_read_with_all_its_design_files() {
        let transport = fake_remote(&[
            ("cut.asc", b"asc".to_vec()),
            ("cut.psdd", b"native".to_vec()),
            ("cut.pdf", b"pdf".to_vec()),
        ]);
        let full = read_remote_entry(&transport, 7, None).expect("read");
        assert_eq!(full.entry_id, 7);
        assert_eq!(full.title, "Cut");
        assert_eq!(
            attached(&full),
            [
                ("cut.asc", b"asc".as_slice()),
                ("cut.psdd", b"native".as_slice()),
            ]
        );
        assert_eq!(transport.fetch_attachment_calls.load(Ordering::Relaxed), 2);
        assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn every_kind_of_design_file_is_read_and_a_design_without_one_keeps_its_angle_table() {
        for name in ["cut.psdd", "CUT.PSDD", "cut.asc", "cut.gem", "cut.gcs"] {
            let transport = fake_remote(&[(name, b"x".to_vec())]);
            let full = read_remote_entry(&transport, 7, None).expect(name);
            assert_eq!(full.attached_files.len(), 1, "{name}");
        }
        for files in [vec![("cut.pdf", b"x".to_vec())], Vec::new()] {
            let transport = fake_remote(&files);
            let full = read_remote_entry(&transport, 7, None).expect("read");
            assert_eq!(full.attached_files, [] as [AttachedFile; 0]);
            assert_eq!(transport.fetch_attachment_calls.load(Ordering::Relaxed), 0);
            assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 2);
            assert_eq!(full.angle_settings.len(), 1);
            assert_eq!(full.angle_settings[0].facet, "P1");
        }
    }

    #[test]
    fn only_the_version_on_screen_is_opened() {
        let shown = design_record(7, "Cut", "https://example.test/7", "1.0");
        let good = || ShownVersion {
            url: shown.url.clone(),
            revision: remote_revision(&shown.version),
        };
        let other_url = ShownVersion {
            url: "https://example.test/8".to_owned(),
            ..good()
        };
        let other_revision = ShownVersion {
            revision: "00".repeat(32),
            ..good()
        };
        let files = || fake_remote(&[("cut.asc", b"asc".to_vec())]);
        assert_eq!(error_of(&files(), 7, Some(&good())), None);
        assert_eq!(error_of(&files(), 7, None), None);

        let unversioned = || {
            let mut record = record(0);
            record.attachments[0].name = "cut.asc".to_owned();
            FakeTransport::new(Vec::new(), vec![record])
                .for_browse()
                .with_attachment(100, "cut.asc", b"asc".to_vec())
        };
        let zero = ShownVersion {
            url: shown.url.clone(),
            revision: remote_revision(&[0; 32]),
        };
        for (transport, version) in [
            (files(), Some(&other_url)),
            (files(), Some(&other_revision)),
            (unversioned(), Some(&zero)),
            (unversioned(), None),
        ] {
            assert_eq!(
                error_of(&transport, 7, version).as_deref(),
                Some(CHANGED)
            );
            assert_eq!(transport.fetch_attachment_calls.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn a_design_that_changes_while_it_is_read_is_refused() {
        let elsewhere = DesignRecord {
            url: "https://example.test/other".to_owned(),
            ..record(1)
        };
        let mut huge = record(1);
        huge.attachments[0].size =
            u64::try_from(MAX_ATTACHMENT_CONTENT_BYTES).expect("fits") + 1;
        let cases = [
            (
                vec![Ok(design(record(1))), Ok(file()), Ok(design(record(2)))],
                CHANGED,
            ),
            (
                vec![Ok(design(record(1))), Ok(file()), Ok(design(elsewhere))],
                CHANGED,
            ),
            (vec![Ok(design(record(1))), Ok(file()), Err(dropped())], LOST),
            (
                vec![
                    Ok(design(record(1))),
                    Ok(file()),
                    Ok(LibraryResponse::NotFound),
                ],
                GONE,
            ),
            (
                vec![
                    Ok(design(record(1))),
                    Ok(file()),
                    Ok(incomplete(&["angle row 3"])),
                ],
                CHANGED,
            ),
            (
                vec![Ok(design(record(1))), Ok(LibraryResponse::NotFound)],
                CHANGED,
            ),
            (vec![Ok(design(record(1))), Ok(refused("disk"))], "disk"),
            (
                vec![Ok(design(huge))],
                "'cut.psdd' is too large to be read from the remote library.",
            ),
        ];
        for (number, (replies, expected)) in cases.into_iter().enumerate() {
            let script = Script::new(replies);
            let error = error_of(&script, 7, None).expect("refused");
            if expected == LOST {
                assert!(error.starts_with(LOST), "case {number}: {error}");
            } else {
                assert_eq!(error, expected, "case {number}");
            }
            assert!(script.replies.borrow().is_empty(), "case {number}");
        }

        let script = Script::new(vec![
            Ok(design(record(1))),
            Ok(file()),
            Ok(design(record(1))),
        ]);
        let full = read_remote_entry(&script, 7, None).expect("unchanged");
        assert_eq!(full.attached_files.len(), 1);
        assert!(script.replies.borrow().is_empty());
    }

    #[test]
    fn a_failed_or_incomplete_first_answer_says_why() {
        assert_eq!(
            error_of(&fake_remote(&[]), 99, None).as_deref(),
            Some(GONE)
        );
        let locked = fake_remote(&[]).with_error_reply("library database is locked");
        assert_eq!(
            error_of(&locked, 7, None).as_deref(),
            Some("library database is locked")
        );
        let lost = fake_remote(&[]).with_fetch_design_failure(7);
        let error = error_of(&lost, 7, None).expect("lost");
        assert!(error.starts_with(LOST), "{error}");

        let damaged = Script::new(vec![Ok(incomplete(&["angle row 3"]))]);
        assert_eq!(
            error_of(&damaged, 7, None),
            Some(left_out_notice(&["angle row 3".to_owned()]).expect("a notice"))
        );
        let nothing_named = Script::new(vec![Ok(incomplete(&[]))]);
        assert_eq!(
            error_of(&nothing_named, 7, None).as_deref(),
            Some(CHANGED)
        );
    }
}
