//! A separate, stricter static raster budget for user-requested Details photos.
use super::{
    File, Read,
    browse::{CHANGED, read_checked},
    image_preview,
};
use crate::navigation::{Kind, Row};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const MAX_SIDE: u32 = 2048;
pub(super) const MAX_PIXELS: u64 = 4_000_000;
const HIDE: &str = "Photo preview stopped.";
const UNSUPPORTED: &str = "This is not a supported PNG or JPEG.";
const TOO_LARGE: &str = "This photo is too large for Details. Try Quick Preview.";

pub fn candidate(row: &Row) -> bool {
    row.kind == Kind::File
        && row.path.file_name().and_then(|leaf| leaf.to_str()) == Some(row.name.as_str())
        && row.modified.is_some()
        && row
            .size
            .is_some_and(|n| n != 0 && n <= image_preview::MAX_BYTES)
        && image_preview::format(&row.path).is_some()
}

fn checkpoint(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(HIDE.into())
    } else {
        Ok(())
    }
}

// The locked GPUI decoder exposes no caller PNG limits. Its static image
// pixel bound doesn't cover ancillary decompression. Leave files carrying
// compressed text or an ICC profile to the existing explicit Quick Preview;
// plain metadata and orientation (eXIf) do not require such decompression.
pub(super) fn cheap_png_metadata(bytes: &[u8], cancel: &AtomicBool) -> Result<(), String> {
    let mut at = 33;
    while at < bytes.len() {
        checkpoint(cancel)?;
        let header = bytes.get(at..at + 8).ok_or(UNSUPPORTED)?;
        let size = u32::from_be_bytes(header[..4].try_into().map_err(|_| UNSUPPORTED)?) as usize;
        // The shared static PNG probe has already checked the framing.
        let next = at
            .checked_add(12)
            .and_then(|n| n.checked_add(size))
            .ok_or(UNSUPPORTED)?;
        let data = bytes.get(at + 8..next - 4).ok_or(UNSUPPORTED)?;
        match &header[4..8] {
            b"iCCP" | b"zTXt" => {
                return Err("This photo uses metadata unsupported in Details.".into());
            }
            b"iTXt" => {
                let tag_end = data.iter().position(|&b| b == 0).ok_or(UNSUPPORTED)?;
                if data.get(tag_end + 1..tag_end + 3) != Some(&[0, 0]) {
                    return Err("This photo uses metadata unsupported in Details.".into());
                }
            }
            _ => {}
        }
        at = next;
    }
    Ok(())
}

pub(super) fn checked_bytes(
    mut read: impl Read,
    expected: usize,
    format: image_preview::Format,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(expected);
    let mut block = [0_u8; 32 * 1024];
    while bytes.len() < expected {
        checkpoint(cancel)?;
        let len = block.len().min(expected - bytes.len());
        let count = read
            .read(&mut block[..len])
            .map_err(|_| "This photo could not be read.")?;
        if count == 0 {
            return Err("This photo changed while reading it.".into());
        }
        bytes.extend_from_slice(&block[..count]);
    }
    checkpoint(cancel)?;
    if read
        .read(&mut block[..1])
        .map_err(|_| "This photo could not be read.")?
        != 0
    {
        return Err("This photo changed while reading it.".into());
    }
    let (width, height) = (format.1)(&bytes).ok_or(UNSUPPORTED)?;
    if width == 0 || height == 0 {
        return Err(UNSUPPORTED.into());
    }
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(TOO_LARGE.into());
    }
    if format.0 == "image/png" {
        cheap_png_metadata(&bytes, cancel)?;
    }
    Ok(bytes)
}

/// Read one exact checked file in bounded chunks, then validate its held
/// identity AND its visible path again after the caller's inert decode.
/// This does not claim listing-time identity for a same-size/time replacement.
pub fn load<T>(
    row: &Row,
    cancel: &AtomicBool,
    decode: impl FnOnce(Vec<u8>, bool) -> Result<T, String>,
) -> Result<T, String> {
    checkpoint(cancel)?;
    if !candidate(row) {
        return Err(UNSUPPORTED.into());
    }
    let format = image_preview::format(&row.path).ok_or(UNSUPPORTED)?;
    let expected = row.size.ok_or(UNSUPPORTED)? as usize;
    read_checked(row, |_path, held: File| {
        let bytes = checked_bytes(held, expected, format, cancel)?;
        checkpoint(cancel)?;
        let frame = decode(bytes, format.0 == "image/png")?;
        checkpoint(cancel)?;
        Ok(frame)
    })
    .map_err(|error| {
        if error == CHANGED {
            "This photo changed. Refresh the folder and try again.".into()
        } else {
            error
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Cursor, path::Path};

    fn inert_dimensions(width: u32, height: u32) -> Vec<u8> {
        // Minimal structurally parseable dimensions; no decoder use in this
        // budget test. A real raster is exercised separately.
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        bytes.extend(b"\0\0\0\0IDAT\0\0\0\0\0\0\0\0IEND\0\0\0\0");
        bytes
    }

    #[test]
    fn details_has_stricter_pixel_side_byte_and_exact_length_budgets() {
        let format = image_preview::format(Path::new("photo.png")).unwrap();
        let cancel = AtomicBool::new(false);
        for (w, h, eligible) in [
            (2048, 100, true),
            (2049, 100, false),
            (2000, 2000, true),
            (2000, 2001, false),
        ] {
            let data = inert_dimensions(w, h);
            let result = checked_bytes(Cursor::new(&data), data.len(), format, &cancel);
            assert_eq!(result.is_ok(), eligible, "{w} x {h}");
        }
        let data = inert_dimensions(30, 30);
        assert!(checked_bytes(Cursor::new(&data), data.len() - 1, format, &cancel).is_err());
        assert!(checked_bytes(Cursor::new(&data), data.len() + 1, format, &cancel).is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(checked_bytes(Cursor::new(&data), data.len(), format, &cancel).is_err());
    }

    #[test]
    fn details_png_allows_plain_metadata_and_orientation_but_not_compressed_metadata() {
        let format = image_preview::format(Path::new("photo.png")).unwrap();
        let cancel = AtomicBool::new(false);
        for (tag, payload, allowed) in [
            (b"eXIf", b"orientation".as_slice(), true),
            (b"iTXt", b"title\0\0\0\0\0plain".as_slice(), true),
            (b"iTXt", b"title\0\x01\0\0\0".as_slice(), false),
            (b"zTXt", b"title\0\0".as_slice(), false),
            (b"iCCP", b"profile\0\0".as_slice(), false),
        ] {
            let mut data = inert_dimensions(30, 30);
            let mut chunk = (payload.len() as u32).to_be_bytes().to_vec();
            chunk.extend(tag);
            chunk.extend(payload);
            chunk.extend([0; 4]);
            data.splice(33..33, chunk);
            assert_eq!(
                checked_bytes(Cursor::new(&data), data.len(), format, &cancel).is_ok(),
                allowed
            );
        }
    }

    #[test]
    fn never_nominates_links_nonphotos_weird_names_or_unknown_revisions() {
        let mut row = Row {
            name: "picture.JPEG".into(),
            path: "photos/picture.JPEG".into(),
            kind: Kind::File,
            size: Some(image_preview::MAX_BYTES),
            modified: Some(100),
        };
        assert!(candidate(&row));
        row.size = Some(image_preview::MAX_BYTES + 1);
        assert!(!candidate(&row));
        row.size = Some(1);
        row.kind = Kind::Link;
        assert!(!candidate(&row));
        row.kind = Kind::File;
        row.name = "different.JPEG".into();
        assert!(!candidate(&row));
        row.name = "picture.JPEG".into();
        row.modified = None;
        assert!(!candidate(&row));
        row.modified = Some(100);
        row.name = "picture.pdf".into();
        row.path = "photos/picture.pdf".into();
        assert!(!candidate(&row));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn checked_path_revalidates_after_decode_and_rejects_cancelled_work() {
        use std::{fs, time::UNIX_EPOCH};
        let tmp = tempfile::tempdir().unwrap();
        let photo = tmp.path().join("raster.PNG");
        let input = include_bytes!("../../../assets/wanderer-icon.png");
        fs::write(&photo, input).unwrap();
        let row = Row {
            name: "raster.PNG".into(),
            path: photo.clone(),
            kind: Kind::File,
            size: Some(input.len() as u64),
            modified: Some(
                fs::metadata(&photo)
                    .unwrap()
                    .modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        };
        let cancel = AtomicBool::new(false);
        assert_eq!(
            load(&row, &cancel, |bytes, png| {
                assert!(png);
                assert_eq!(bytes, input);
                Ok("exact")
            }),
            Ok("exact")
        );
        assert_eq!(
            load(&row, &cancel, |_, _| {
                cancel.store(true, Ordering::Relaxed);
                Ok(())
            }),
            Err(HIDE.into())
        );
        cancel.store(false, Ordering::Relaxed);
        let result = load(&row, &cancel, |_, _| {
            fs::rename(&photo, tmp.path().join("original.PNG")).unwrap();
            fs::write(&photo, input).unwrap();
            Ok(())
        });
        assert!(result.unwrap_err().contains("changed"));
    }
}
