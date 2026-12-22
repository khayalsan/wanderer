//! Dormant checked media bytes. Only the existing 1.5 extension/marker checks;
//! no demuxer, decoder, file URL, playback, or normal preview dispatch.

use super::browse::read_checked;
use crate::navigation::{Kind, Row};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const CANCELLED: &str = "Media preview was cancelled.";
const TOO_LARGE: &str = "Media previews are limited to 32 MiB.";
const CHANGED: &str = "The file changed while preparing the media snapshot.";
const UNREADABLE: &str = "This media file could not be read.";
const WRONG_ROW: &str = "Choose a checked local media file.";
const UNSUPPORTED: &str = "This media format is not supported for preview.";
const MISMATCH: &str = "The file does not match its media extension.";

/// Candidate container based on the name and initial bytes, not a codec,
/// playable stream, or proof that the remaining file is valid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaContainer {
    Mp3,
    Wave,
    Flac,
    Ogg,
    IsoMedia,
    Webm,
}

impl MediaContainer {
    fn for_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "mp3" => Some(Self::Mp3),
            "wav" => Some(Self::Wave),
            "flac" => Some(Self::Flac),
            "ogg" | "oga" | "opus" | "ogv" => Some(Self::Ogg),
            "m4a" | "mp4" | "m4v" => Some(Self::IsoMedia),
            "webm" => Some(Self::Webm),
            _ => None,
        }
    }

    fn matches(self, bytes: &[u8]) -> bool {
        // The same shallow predicates as 1.5's native reader. In particular,
        // EBML and ISO markers do not prove track kind, codec, or support.
        match self {
            Self::Wave => {
                (bytes.starts_with(b"RIFF") || bytes.starts_with(b"RF64"))
                    && bytes.get(8..12) == Some(&b"WAVE"[..])
            }
            Self::Flac => bytes.starts_with(b"fLaC"),
            Self::Ogg => bytes.starts_with(b"OggS\x00"),
            Self::IsoMedia => bytes.len() >= 16 && bytes.get(4..8) == Some(&b"ftyp"[..]),
            Self::Webm => bytes.starts_with(b"\x1a\x45\xdf\xa3"),
            Self::Mp3 => {
                bytes.len() >= 10
                    && (bytes.starts_with(b"ID3")
                        || (bytes[0] == 0xff
                            && bytes[1] & 0xe6 == 0xe2
                            && bytes[1] & 0x18 != 0x08
                            && bytes[2] & 0xf0 != 0xf0
                            && bytes[2] & 0x0c != 0x0c))
            }
        }
    }
}

#[must_use]
pub struct MediaSnapshot {
    container: MediaContainer,
    bytes: Vec<u8>,
}

impl MediaSnapshot {
    /// No source path, native descriptor, or permission to reopen the file.
    pub fn into_parts(self) -> (MediaContainer, Vec<u8>) {
        (self.container, self.bytes)
    }
}

/// The caller supplies the current ordinary, visible row and must guard any
/// later UI publication. The shared held-file policy verifies the object and
/// the exact live path after reading; matching listing metadata cannot prove
/// same identity before first open. Cancellation is cooperative only.
pub fn read_media_snapshot(row: &Row, cancel: &AtomicBool) -> Result<MediaSnapshot, String> {
    read_media_with(row, cancel, media_bytes)
}

fn read_media_with(
    row: &Row,
    cancel: &AtomicBool,
    load: impl FnOnce(File, usize, MediaContainer, &AtomicBool) -> Result<MediaSnapshot, String>,
) -> Result<MediaSnapshot, String> {
    check_cancel(cancel)?;
    if row.kind != Kind::File
        || !row.path.is_absolute()
        || row.path.file_name().and_then(|name| name.to_str()) != Some(row.name.as_str())
        || row.modified.is_none()
    {
        return Err(WRONG_ROW.into());
    }
    let container = MediaContainer::for_path(&row.path).ok_or(UNSUPPORTED)?;
    let expected = row.size.ok_or(WRONG_ROW)?;
    if expected > MAX_BYTES as u64 {
        return Err(TOO_LARGE.into());
    }
    let result = read_checked(row, |_, file| {
        load(file, expected as usize, container, cancel)
    });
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

fn read_exact_bytes(
    mut input: impl Read,
    expected: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    check_cancel(cancel)?;
    if expected > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }

    // 1.5 admitted the observed length and then probed exactly one byte.
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(expected).map_err(|_| UNREADABLE)?;
    bytes.resize(expected, 0);
    for chunk in bytes.chunks_mut(16 * 1024) {
        let mut filled = 0;
        while filled < chunk.len() {
            let read = read_chunk(&mut input, &mut chunk[filled..], cancel)?;
            if read == 0 {
                return Err(CHANGED.into());
            }
            filled += read;
        }
    }
    if read_chunk(&mut input, &mut [0; 1], cancel)? != 0 {
        return Err(CHANGED.into());
    }
    Ok(bytes)
}

fn read_chunk(
    input: &mut impl Read,
    buffer: &mut [u8],
    cancel: &AtomicBool,
) -> Result<usize, String> {
    loop {
        check_cancel(cancel)?;
        let result = input.read(buffer);
        check_cancel(cancel)?;
        match result {
            Ok(count) => return Ok(count),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(UNREADABLE.into()),
        }
    }
}

fn media_bytes(
    input: impl Read,
    expected: usize,
    container: MediaContainer,
    cancel: &AtomicBool,
) -> Result<MediaSnapshot, String> {
    let bytes = read_exact_bytes(input, expected, cancel)?;
    if !container.matches(&bytes) {
        return Err(MISMATCH.into());
    }
    check_cancel(cancel)?;
    Ok(MediaSnapshot { container, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    // Deliberately incomplete marker-only bytes, not playable media.
    const WAVE: &[u8] = b"RIFF\0\0\0\0WAVE";
    const ISO: &[u8] = b"\0\0\0\x10ftyp\0\0\0\0\0\0\0\0";

    #[test]
    fn synthetic_markers_match_the_legacy_native_alias_matrix() {
        use MediaContainer::*;

        let cancel = AtomicBool::new(false);
        let examples: [(MediaContainer, &[&str], &[u8]); 6] = [
            (Mp3, &["mp3"], b"ID3\0\0\0\0\0\0\0"),
            (Wave, &["wav"], WAVE),
            (Flac, &["flac"], b"fLaC"),
            (Ogg, &["ogg", "oga", "opus", "ogv"], b"OggS\0"),
            (IsoMedia, &["m4a", "mp4", "m4v"], ISO),
            (Webm, &["webm"], b"\x1a\x45\xdf\xa3"),
        ];
        for (container, aliases, marker) in examples {
            for alias in aliases {
                let name = format!("sample.{}", alias.to_ascii_uppercase());
                assert_eq!(MediaContainer::for_path(Path::new(&name)), Some(container));
            }
            let snapshot = media_bytes(Cursor::new(marker), marker.len(), container, &cancel)
                .unwrap()
                .into_parts();
            assert_eq!((snapshot.0, snapshot.1.as_slice()), (container, marker));
        }
        let mp3_sync = [0xff, 0xfb, 0x90, 0, 0, 0, 0, 0, 0, 0];
        let invalid_sync = [0xff, 0xeb, 0x90, 0, 0, 0, 0, 0, 0, 0];
        assert!(Mp3.matches(&mp3_sync));
        assert!(!Mp3.matches(&invalid_sync));
        assert!(!Mp3.matches(b"ID3"));
        assert!(Wave.matches(b"RF64\0\0\0\0WAVE"));
        assert!(!Wave.matches(b"RIFF\0\0\0\0AVI "));
        assert!(!Ogg.matches(b"OggS\x01"));
        assert!(!IsoMedia.matches(&ISO[..15]));
        assert!(!Webm.matches(b"\x1a\x45\xdf"));
        assert!(MediaContainer::for_path(Path::new("sample.mkv")).is_none());
        assert_eq!(
            media_bytes(Cursor::new(WAVE), WAVE.len(), Flac, &cancel)
                .err()
                .as_deref(),
            Some(MISMATCH)
        );
    }

    #[test]
    fn exact_32_mib_cap_keeps_legacy_one_byte_growth_probe() {
        struct Counted<R>(R, usize);
        impl<R: Read> Read for Counted<R> {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                let count = self.0.read(out)?;
                self.1 += count;
                Ok(count)
            }
        }
        let cancel = AtomicBool::new(false);
        let input = || WAVE.chain(io::repeat(0));
        let snapshot = media_bytes(
            input().take(MAX_BYTES as u64),
            MAX_BYTES,
            MediaContainer::Wave,
            &cancel,
        )
        .unwrap();
        let (_, bytes) = snapshot.into_parts();
        assert_eq!(bytes.len(), MAX_BYTES);
        assert!(bytes.starts_with(WAVE));
        drop(bytes);

        let mut counted = Counted(input(), 0);
        assert_eq!(
            read_exact_bytes(&mut counted, MAX_BYTES + 1, &cancel)
                .err()
                .as_deref(),
            Some(TOO_LARGE)
        );
        assert_eq!(counted.1, 0);
        assert_eq!(
            read_exact_bytes(&mut counted, MAX_BYTES, &cancel)
                .err()
                .as_deref(),
            Some(CHANGED)
        );
        assert_eq!(counted.1, MAX_BYTES + 1);
        assert_eq!(
            read_exact_bytes(Cursor::new(WAVE), WAVE.len() + 1, &cancel)
                .err()
                .as_deref(),
            Some(CHANGED)
        );
    }

    #[test]
    fn cooperative_cancellation_during_an_interrupted_read_returns_nothing() {
        struct Stops<'a>(&'a AtomicBool);
        impl Read for Stops<'_> {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                self.0.store(true, Ordering::Relaxed);
                Err(io::ErrorKind::Interrupted.into())
            }
        }

        let cancel = AtomicBool::new(false);
        assert_eq!(
            read_exact_bytes(Stops(&cancel), WAVE.len(), &cancel)
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;
        use std::{
            fs::{self, FileTimes},
            time::{Duration, UNIX_EPOCH},
        };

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

        fn fixture_file(path: &Path) {
            fs::write(path, WAVE).unwrap();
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
        fn checked_file_succeeds_but_is_unsupported_by_ordinary_preview() {
            use crate::quick_preview::{Data, neighbor_eligible, read};

            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("fixture.WAV");
            fixture_file(&path);
            let cancel = AtomicBool::new(false);
            let current = row(&path);
            assert_eq!(
                read_media_snapshot(&current, &cancel).unwrap().into_parts(),
                (MediaContainer::Wave, WAVE.to_vec())
            );
            assert!(matches!(read(&path), Ok(Data::Unsupported)));
            assert!(!neighbor_eligible(&current));

            let unsupported = tmp.path().join("fixture.avi");
            fixture_file(&unsupported);
            assert_eq!(
                read_media_snapshot(&row(&unsupported), &cancel)
                    .err()
                    .as_deref(),
                Some(UNSUPPORTED)
            );
            let mislabeled = tmp.path().join("fixture.flac");
            fixture_file(&mislabeled);
            assert_eq!(
                read_media_snapshot(&row(&mislabeled), &cancel)
                    .err()
                    .as_deref(),
                Some(MISMATCH)
            );
        }

        #[test]
        fn rejects_identical_bytes_and_listing_metadata_at_a_replaced_path() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("fixture.wav");
            fixture_file(&path);
            let current = row(&path);
            let cancel = AtomicBool::new(false);
            let result = read_media_with(&current, &cancel, |file, expected, container, cancel| {
                let snapshot = media_bytes(file, expected, container, cancel)?;
                fs::rename(&path, tmp.path().join("retired.wav")).unwrap();
                fixture_file(&path);
                assert_eq!(current, row(&path));
                assert_eq!(fs::read(&path).unwrap(), WAVE);
                Ok(snapshot)
            });
            assert_eq!(
                result.err().as_deref(),
                Some(super::super::super::browse::CHANGED)
            );
        }

        #[test]
        fn rejects_linked_path_oversize_metadata_and_cancel_after_checked_bytes() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("fixture.wav");
            let cancel = AtomicBool::new(false);
            fixture_file(&path);
            let symlink = tmp.path().join("indirect.wav");
            std::os::unix::fs::symlink(&path, &symlink).unwrap();
            assert!(read_media_snapshot(&row(&symlink), &cancel).is_err());
            let hardlink = tmp.path().join("hard.wav");
            fs::hard_link(&path, &hardlink).unwrap();
            assert!(read_media_snapshot(&row(&hardlink), &cancel).is_err());
            fs::remove_file(hardlink).unwrap();

            let oversized = tmp.path().join("large.wav");
            fixture_file(&oversized);
            File::options()
                .write(true)
                .open(&oversized)
                .unwrap()
                .set_len(MAX_BYTES as u64 + 1)
                .unwrap();
            assert_eq!(
                read_media_snapshot(&row(&oversized), &cancel)
                    .err()
                    .as_deref(),
                Some(TOO_LARGE)
            );

            let result = read_media_with(&row(&path), &cancel, |file, expected, kind, cancel| {
                let snapshot = media_bytes(file, expected, kind, cancel)?;
                cancel.store(true, Ordering::Relaxed);
                Ok(snapshot)
            });
            assert_eq!(result.err().as_deref(), Some(CANCELLED));
        }
    }
}
