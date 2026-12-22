//! Dormant checked PDF snapshot. No parser, renderer, document action, or preview dispatch.
//! Like the checked neighboring reader, this binds the first checked open, not listing-time
//! file identity: equal listing metadata alone cannot detect replacement before that open.

use super::browse::{CHANGED, read_checked};
use crate::navigation::{Kind, Row};
use std::{
    fs::File,
    io::{self, Read},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const HEADER_BYTES: usize = 1024;
const CANCELLED: &str = "PDF preview was cancelled.";
const TOO_LARGE: &str = "PDF previews are limited to 16 MiB.";
const UNREADABLE: &str = "This PDF could not be read.";
const NOT_PDF: &str = "This file does not have a PDF header.";
const WRONG_ROW: &str = "Choose a checked local PDF file.";

#[must_use]
pub struct PdfSnapshot(Vec<u8>);

impl PdfSnapshot {
    /// A byte-only result: it contains no pathname, handle, or authority to open anything.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

/// The caller nominates an ordinary row from its exact current projection and must
/// separately validate that UI scope before publishing any later result. The shared
/// file gate checks local/no-follow/single-link rules and revalidates the held object
/// and live path before returning bytes. Cancellation is cooperative, not a way to
/// interrupt a blocked filesystem read.
pub fn read_pdf_snapshot(row: &Row, cancel: &AtomicBool) -> Result<PdfSnapshot, String> {
    read_pdf_with(row, cancel, snapshot_bytes)
}

fn read_pdf_with(
    row: &Row,
    cancel: &AtomicBool,
    load: impl FnOnce(File, usize, &AtomicBool) -> Result<PdfSnapshot, String>,
) -> Result<PdfSnapshot, String> {
    check_cancel(cancel)?;
    if row.kind != Kind::File
        || !row.path.is_absolute()
        || row.path.file_name().and_then(|name| name.to_str()) != Some(row.name.as_str())
        || row.modified.is_none()
        || !row
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    {
        return Err(WRONG_ROW.into());
    }
    let expected = row.size.ok_or(WRONG_ROW)?;
    if expected > MAX_BYTES as u64 {
        return Err(TOO_LARGE.into());
    }
    let result = read_checked(row, |_, file| load(file, expected as usize, cancel));
    check_cancel(cancel)?;
    result
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

fn read_chunk(
    input: &mut impl Read,
    into: &mut [u8],
    cancel: &AtomicBool,
) -> Result<usize, String> {
    loop {
        check_cancel(cancel)?;
        let result = input.read(into);
        check_cancel(cancel)?;
        match result {
            Ok(count) => return Ok(count),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(UNREADABLE.into()),
        }
    }
}

fn snapshot_bytes(
    mut input: impl Read,
    expected: usize,
    cancel: &AtomicBool,
) -> Result<PdfSnapshot, String> {
    check_cancel(cancel)?;
    if expected > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(expected).map_err(|_| UNREADABLE)?;
    let mut chunk = [0; 16 * 1024];
    while bytes.len() < expected {
        let remaining = (expected - bytes.len()).min(chunk.len());
        let count = read_chunk(&mut input, &mut chunk[..remaining], cancel)?;
        if count == 0 {
            return Err(CHANGED.into());
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    // The checked size is exact, so probe just one more byte; never allocate or
    // read beyond that. An unexpectedly longer file within the cap still changed.
    if read_chunk(&mut input, &mut [0; 1], cancel)? != 0 {
        return Err(if expected == MAX_BYTES {
            TOO_LARGE.into()
        } else {
            CHANGED.into()
        });
    }
    // Keep 1.5's exact early identification rule. This is not format validation.
    if !bytes[..bytes.len().min(HEADER_BYTES)]
        .windows(5)
        .any(|marker| marker == b"%PDF-")
    {
        return Err(NOT_PDF.into());
    }
    check_cancel(cancel)?;
    Ok(PdfSnapshot(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn header_rule_requires_complete_marker_within_first_1024_bytes_not_a_parsed_document() {
        let cancel = AtomicBool::new(false);
        let mut input = vec![b' '; HEADER_BYTES + 8];
        let end = HEADER_BYTES - 5;
        input[end..HEADER_BYTES].copy_from_slice(b"%PDF-");
        let snapshot = snapshot_bytes(Cursor::new(&input), input.len(), &cancel).unwrap();
        assert_eq!(snapshot.into_bytes(), input);

        input[end..HEADER_BYTES + 1].copy_from_slice(b" %PDF-");
        assert_eq!(
            snapshot_bytes(Cursor::new(&input), input.len(), &cancel)
                .err()
                .as_deref(),
            Some(NOT_PDF)
        );
        assert_eq!(
            snapshot_bytes(Cursor::new(b"%PD"), 3, &cancel)
                .err()
                .as_deref(),
            Some(NOT_PDF)
        );
    }

    #[test]
    fn exact_limit_is_allowed_but_one_extra_byte_is_read_and_never_returned() {
        let cancel = AtomicBool::new(false);
        fn input() -> impl Read {
            b"%PDF-".as_slice().chain(io::repeat(b' '))
        }
        let contents = snapshot_bytes(input().take(MAX_BYTES as u64), MAX_BYTES, &cancel)
            .unwrap()
            .into_bytes();
        assert_eq!(contents.len(), MAX_BYTES);
        assert!(contents.starts_with(b"%PDF-"));
        drop(contents);

        struct Counted<R>(R, usize);
        impl<R: Read> Read for Counted<R> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let read = self.0.read(buffer)?;
                self.1 += read;
                Ok(read)
            }
        }

        let mut counted = Counted(input(), 0);
        assert_eq!(
            snapshot_bytes(&mut counted, MAX_BYTES, &cancel)
                .err()
                .as_deref(),
            Some(TOO_LARGE)
        );
        assert_eq!(counted.1, MAX_BYTES + 1);
        assert_eq!(
            snapshot_bytes(Cursor::new(b"%PDF-X"), 5, &cancel)
                .err()
                .as_deref(),
            Some(CHANGED)
        );
        assert_eq!(
            snapshot_bytes(Cursor::new(b"%PDF-X"), 7, &cancel)
                .err()
                .as_deref(),
            Some(CHANGED)
        );
    }

    #[test]
    fn cancellation_before_or_during_a_chunk_releases_no_snapshot() {
        struct Cancels<'a> {
            input: Cursor<Vec<u8>>,
            cancel: &'a AtomicBool,
            reads: usize,
        }

        impl Read for Cancels<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let read = self.input.read(buffer)?;
                self.reads += 1;
                if self.reads == 2 {
                    self.cancel.store(true, Ordering::Relaxed);
                }
                Ok(read)
            }
        }

        let cancel = AtomicBool::new(true);
        let expected = 40 * 1024;
        let mut input = vec![b' '; expected];
        input[..5].copy_from_slice(b"%PDF-");
        let mut reader = Cancels {
            input: Cursor::new(input),
            cancel: &cancel,
            reads: 0,
        };
        assert_eq!(
            snapshot_bytes(&mut reader, expected, &cancel)
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
        assert_eq!(reader.reads, 0);

        cancel.store(false, Ordering::Relaxed);
        assert_eq!(
            snapshot_bytes(&mut reader, expected, &cancel)
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
        assert_eq!(reader.reads, 2);
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;
        use std::{
            fs::{self, FileTimes},
            path::Path,
            time::{Duration, UNIX_EPOCH},
        };

        const BYTES: &[u8] = b"%PDF-1.7\nSynthetic header fixture only.";

        fn row(path: &Path) -> Row {
            let info = fs::metadata(path).unwrap();
            Row {
                name: path.file_name().unwrap().to_string_lossy().into_owned(),
                path: path.into(),
                kind: Kind::File,
                size: Some(info.len()),
                modified: Some(
                    info.modified()
                        .unwrap()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_secs(),
                ),
            }
        }

        fn identical_fixture(path: &Path) {
            fs::write(path, BYTES).unwrap();
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(
                    FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
                )
                .unwrap();
        }

        #[test]
        fn accepts_checked_ordinary_row_only_and_stays_dormant_in_normal_preview() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("fixture.PdF");
            identical_fixture(&path);
            let valid = row(&path);
            assert_eq!(
                read_pdf_snapshot(&valid, &AtomicBool::new(false))
                    .unwrap()
                    .into_bytes(),
                BYTES
            );
            assert!(matches!(
                super::super::super::read(&path),
                Ok(super::super::super::Data::Unsupported)
            ));
            assert!(!super::super::super::neighbor_eligible(&valid));
            let mut wrong_row = valid;
            wrong_row.name = "different.pdf".into();
            assert_eq!(
                read_pdf_snapshot(&wrong_row, &AtomicBool::new(false))
                    .err()
                    .as_deref(),
                Some(WRONG_ROW)
            );
        }

        #[test]
        fn same_byte_same_size_same_listing_timestamp_replacement_is_refused_during_hold() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("fixture.pdf");
            identical_fixture(&path);
            let original = row(&path);
            let cancelled = AtomicBool::new(false);
            let result = read_pdf_with(&original, &cancelled, |file, expected, cancel| {
                let snapshot = snapshot_bytes(file, expected, cancel)?;
                fs::rename(&path, tmp.path().join("held-retired.pdf")).unwrap();
                identical_fixture(&path);
                assert_eq!(row(&path), original);
                assert_eq!(fs::read(&path).unwrap(), BYTES);
                Ok(snapshot)
            });
            assert_eq!(result.err().as_deref(), Some(CHANGED));
        }

        #[test]
        fn refuses_oversize_symlink_and_hardlink_paths_and_late_cancellation() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("fixture.pdf");
            identical_fixture(&path);
            let cancel = AtomicBool::new(false);

            let too_large = tmp.path().join("oversize.pdf");
            identical_fixture(&too_large);
            File::options()
                .write(true)
                .open(&too_large)
                .unwrap()
                .set_len(MAX_BYTES as u64 + 1)
                .unwrap();
            assert_eq!(
                read_pdf_snapshot(&row(&too_large), &cancel)
                    .err()
                    .as_deref(),
                Some(TOO_LARGE)
            );

            let symlink = tmp.path().join("symlink.pdf");
            std::os::unix::fs::symlink(&path, &symlink).unwrap();
            // Fabricate Kind::File to check the native gate, not just row classification.
            assert!(read_pdf_snapshot(&row(&symlink), &cancel).is_err());
            let hardlink = tmp.path().join("hardlink.pdf");
            fs::hard_link(&path, &hardlink).unwrap();
            assert!(read_pdf_snapshot(&row(&hardlink), &cancel).is_err());
            assert!(read_pdf_snapshot(&row(&path), &cancel).is_err());
            fs::remove_file(hardlink).unwrap();

            let result = read_pdf_with(&row(&path), &cancel, |file, expected, cancel| {
                let snapshot = snapshot_bytes(file, expected, cancel)?;
                cancel.store(true, Ordering::Relaxed);
                Ok(snapshot)
            });
            assert_eq!(result.err().as_deref(), Some(CANCELLED));
        }
    }
}
