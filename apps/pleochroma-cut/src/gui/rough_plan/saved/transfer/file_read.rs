//! Reads a picked plan from one open file within the rough-plan byte limit.

use super::super::dto::MAX_PAYLOAD_BYTES;
use std::{fs::File, io::Read, path::Path};

/// Reads and decodes the plan only after checking its full byte length.
pub(super) fn read_plan(path: &Path, name: &str) -> Result<String, String> {
    let unreadable = |error| format!("Could not read {name}: {error}");
    let file = File::open(path).map_err(unreadable)?;
    let stated = file.metadata().map_err(unreadable)?.len();
    let limit = u64::try_from(MAX_PAYLOAD_BYTES).unwrap_or(u64::MAX);
    read_text(file, name, stated, limit)
}

fn read_text(reader: impl Read, name: &str, stated: u64, limit: u64) -> Result<String, String> {
    let oversized = || format!("{name} is too large to be a rough plan.");
    if stated > limit {
        return Err(oversized());
    }

    // One byte beyond the limit distinguishes an exact fit from a file that has grown.
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read {name}: {error}"))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(oversized());
    }

    String::from_utf8(bytes)
        .map_err(|_| format!("Could not read {name}: stream did not contain valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::read_text;
    use std::io::{self, Cursor, Read};

    const LIMIT: u64 = 4;
    const FILE: &str = "sample.psrd";
    const OVERSIZED: &str = "sample.psrd is too large to be a rough plan.";

    #[test]
    fn the_plan_limit_counts_bytes_and_allows_an_exact_fit() {
        for text in ["é", "éé"] {
            let mut reader = Cursor::new(text.as_bytes());
            assert_eq!(
                read_text(&mut reader, FILE, LIMIT, LIMIT).as_deref(),
                Ok(text)
            );
            assert_eq!(
                reader.position(),
                u64::try_from(text.len()).expect("byte length")
            );
        }
    }

    #[test]
    fn too_large_plan_metadata_refuses_without_reading() {
        let mut reader = Cursor::new(b"data");
        assert_eq!(
            read_text(&mut reader, FILE, LIMIT + 1, LIMIT).unwrap_err(),
            OVERSIZED
        );
        assert_eq!(reader.position(), 0);
    }

    #[test]
    fn a_plan_that_outgrows_its_metadata_stops_at_the_first_excess_byte() {
        for bytes in [b"12345".as_slice(), b"123456789", b"\xff23456789"] {
            let mut reader = Cursor::new(bytes);
            assert_eq!(
                read_text(&mut reader, FILE, LIMIT, LIMIT).unwrap_err(),
                OVERSIZED
            );
            assert_eq!(reader.position(), LIMIT + 1);
        }
    }

    #[test]
    fn plan_file_decode_and_io_failures_name_the_file() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("fault after some bytes"))
            }
        }

        assert_eq!(
            read_text(&b"\xff"[..], FILE, 1, LIMIT).unwrap_err(),
            "Could not read sample.psrd: stream did not contain valid UTF-8"
        );
        let reader = Cursor::new(b"ok").chain(Broken);
        assert_eq!(
            read_text(reader, FILE, 2, LIMIT).unwrap_err(),
            "Could not read sample.psrd: fault after some bytes"
        );
    }
}
