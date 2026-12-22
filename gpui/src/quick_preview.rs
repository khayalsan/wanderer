//! Offline, bounded previews. Reuse the 1.x format budgets and checked path readers.
use crate::{filesystem, image_preview};
use std::{fs::File, io::Read, path::Path};

mod browse;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod media_snapshot;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub use media_snapshot::{MediaContainer, MediaSnapshot, read_media_snapshot};
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod pdf_snapshot;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub use pdf_snapshot::{PdfSnapshot, read_pdf_snapshot};
#[cfg(target_os = "linux")]
#[allow(
    dead_code,
    reason = "Reserved for an explicit checked photo crop session"
)]
mod photo_source;
pub use browse::{neighbor_eligible, read_neighbor};
#[cfg(all(target_os = "linux", feature = "ui"))]
pub use photo_source::frame::opener::{
    CheckedCropFrame, CropRotation, CropRotationEpoch, CropRotationPresented,
    CropRotationReviewWork, CropRotationStep, CropRotationTicket, CropRotationWork,
    CropSaveOutcome, OpenerPhoto, ReviewedPhotoCrop, ReviewedRotation, RotationSavePermit,
    read_opener_photo, validate_crop_name,
};
#[cfg(all(target_os = "linux", feature = "ui", feature = "dev-crop-scene"))]
pub use photo_source::frame::opener::{
    DevCropPresented, DevCropReviewEpoch, DevCropReviewSummary, DevCropReviewWork, DevCropScene,
    DevCropSceneTicket, DevCropSceneWork,
};
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod details_photo;
#[cfg(all(target_os = "linux", feature = "ui"))]
pub mod thumbnail;
pub mod pdf_reply;
pub mod wav_waveform;

pub enum Data {
    Text { value: String, truncated: bool },
    Raster { bytes: Vec<u8>, png: bool },
    Archive(ArchiveListing),
    Unsupported,
}

pub struct ArchiveEntry {
    pub name: String,
    pub directory: bool,
    pub size: u64,
}

pub struct ArchiveListing {
    pub entries: Vec<ArchiveEntry>,
    #[cfg(target_os = "linux")]
    pub stamp: ArchiveStamp,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ArchiveStamp {
    length: u64,
    modified: std::time::SystemTime,
    #[cfg(target_os = "linux")]
    changed: (i64, i64, u64, u64),
}

pub(crate) fn zip_stamp(file: &File) -> Result<ArchiveStamp, String> {
    #[cfg(target_os = "linux")]
    use std::os::unix::fs::MetadataExt;
    let info = file.metadata().map_err(|_| "The archive is unavailable")?;
    let modified = info
        .modified()
        .map_err(|_| "Archive timestamps cannot be checked")?;
    Ok(ArchiveStamp {
        length: info.len(),
        modified,
        #[cfg(target_os = "linux")]
        changed: (info.ctime(), info.ctime_nsec(), info.dev(), info.ino()),
    })
}

fn read_archive(path: &Path) -> Result<Data, String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Choose a ZIP archive")?;
    with_file(path, |mut file| {
        let before = zip_stamp(&file)?;
        let parsed = crate::zip_directory::parse_reader(&mut file, name.to_owned(), before.length)?;
        if before != zip_stamp(&file)? {
            return Err("The archive changed while previewing it. Open it again.".into());
        }
        let entries = parsed
            .listing
            .members
            .into_iter()
            .map(|member| ArchiveEntry {
                name: member.name,
                directory: member.directory,
                size: member.size,
            })
            .collect();
        Ok(Data::Archive(ArchiveListing {
            entries,
            #[cfg(target_os = "linux")]
            stamp: before,
        }))
    })
}

pub fn read(path: &Path) -> Result<Data, String> {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return read_archive(path);
    }
    if !plain_type(path) {
        return Ok(Data::Unsupported);
    }
    with_file(path, |file| read_plain(path, file))
}

fn plain_type(path: &Path) -> bool {
    image_preview::format(path).is_some() || filesystem::text_preview_supported(path)
}

#[cfg(all(test, target_os = "linux", feature = "ui"))]
std::thread_local! {
    static RASTER_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn read_plain(path: &Path, file: File) -> Result<Data, String> {
    if let Some(format) = image_preview::format(path) {
        #[cfg(all(test, target_os = "linux", feature = "ui"))]
        RASTER_READS.with(|count| count.set(count.get() + 1));
        let mut bytes = Vec::new();
        file.take(image_preview::MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "This image could not be read")?;
        if bytes.len() as u64 > image_preview::MAX_BYTES {
            return Err("This image is too large to preview".into());
        }
        let checked = image_preview::inspect(bytes, format)?;
        return Ok(Data::Raster {
            bytes: checked.bytes,
            png: checked.mime == "image/png",
        });
    }
    if !filesystem::text_preview_supported(path) {
        return Ok(Data::Unsupported);
    }
    let result = filesystem::preview_from(path, || Ok(file))?;
    match result.text {
        Some(value) => Ok(Data::Text {
            value,
            truncated: result.status == "truncated",
        }),
        None => Ok(Data::Unsupported),
    }
}

#[cfg(target_os = "linux")]
fn with_file<T>(path: &Path, read: impl FnOnce(File) -> Result<T, String>) -> Result<T, String> {
    read(crate::workspace_paths_linux::regular_file(path)?)
}

#[cfg(target_os = "windows")]
fn with_file<T>(path: &Path, read: impl FnOnce(File) -> Result<T, String>) -> Result<T, String> {
    use crate::workspace_paths_windows::BoundWrite;
    use std::{
        fs::OpenOptions,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ,
        GetFileInformationByHandle, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
    };

    // Same held-volume, ancestor and final-handle policy as the Windows 1.x
    // image preview. Request read only; deny sharing for write or delete.
    let parent = path.parent().ok_or("Choose a local file")?;
    let bound = BoundWrite::new(&[parent], None)?;
    let checked = bound.child(0, path)?;
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&checked)
        .map_err(|_| "This file cannot be opened for preview")?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || info.nNumberOfLinks != 1
    {
        return Err("Choose a regular, unlinked file".into());
    }
    let mut name = [0u16; 32768];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            VOLUME_NAME_GUID,
        )
    } as usize;
    if len == 0 || len >= name.len() {
        return Err("File identity could not be checked".into());
    }
    let observed = String::from_utf16(&name[..len]).map_err(|_| "Invalid file path")?;
    let same = observed
        .split_once("}\\")
        .zip(checked.to_str().and_then(|path| path.split_once("}\\")))
        .is_some_and(|((av, ap), (bv, bp))| av.eq_ignore_ascii_case(bv) && ap == bp);
    if !same {
        return Err("The file moved while opening it".into());
    }
    let result = read(file);
    drop(bound);
    result
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn with_file<T>(_path: &Path, _read: impl FnOnce(File) -> Result<T, String>) -> Result<T, String> {
    Err("Quick Preview is unavailable on this platform".into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn bounded_text_is_inert_and_links_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let txt = tmp.path().join("example.html");
        fs::write(&txt, "<script>not executed</script>").unwrap();
        assert!(
            matches!(read(&txt), Ok(Data::Text { value, truncated:false }) if value.contains("<script>"))
        );
        fs::write(&txt, "a".repeat(70_000)).unwrap();
        assert!(
            matches!(read(&txt), Ok(Data::Text { value, truncated:true }) if value.len() == 65536)
        );
        let link = tmp.path().join("link.html");
        std::os::unix::fs::symlink(&txt, &link).unwrap();
        assert!(read(&link).is_err());
        assert!(matches!(
            read(&tmp.path().join("anything.exe")),
            Ok(Data::Unsupported)
        ));
    }

    #[test]
    fn reads_classic_zip_listing_but_not_member_payload() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("project.ZIP");
        // A small, ordinary stored fixture generated from Python zipfile.
        let bytes = [
            80u8, 75u8, 3u8, 4u8, 20u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 33u8, 0u8, 87u8, 2u8,
            196u8, 65u8, 9u8, 0u8, 0u8, 0u8, 9u8, 0u8, 0u8, 0u8, 9u8, 0u8, 0u8, 0u8, 110u8, 111u8,
            116u8, 101u8, 115u8, 46u8, 116u8, 120u8, 116u8, 115u8, 121u8, 110u8, 116u8, 104u8,
            101u8, 116u8, 105u8, 99u8, 80u8, 75u8, 1u8, 2u8, 20u8, 3u8, 20u8, 0u8, 0u8, 0u8, 0u8,
            0u8, 0u8, 0u8, 33u8, 0u8, 87u8, 2u8, 196u8, 65u8, 9u8, 0u8, 0u8, 0u8, 9u8, 0u8, 0u8,
            0u8, 9u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 128u8, 1u8, 0u8, 0u8,
            0u8, 0u8, 110u8, 111u8, 116u8, 101u8, 115u8, 46u8, 116u8, 120u8, 116u8, 80u8, 75u8,
            5u8, 6u8, 0u8, 0u8, 0u8, 0u8, 1u8, 0u8, 1u8, 0u8, 55u8, 0u8, 0u8, 0u8, 48u8, 0u8, 0u8,
            0u8, 0u8, 0u8,
        ];
        fs::write(&zip, bytes).unwrap();
        let Data::Archive(ArchiveListing { entries: files, .. }) = read(&zip).unwrap() else {
            panic!("ZIP metadata")
        };
        assert_eq!(files.len(), 1);
        assert_eq!(
            (files[0].name.as_str(), files[0].directory, files[0].size),
            ("notes.txt", false, 9)
        );
        assert!(!tmp.path().join("notes.txt").exists());
        fs::write(&zip, b"not an archive").unwrap();
        assert!(read(&zip).is_err());
    }

    #[test]
    fn checks_image_format_before_handing_it_to_decoder() {
        let tmp = tempfile::tempdir().unwrap();
        let jpg = tmp.path().join("fake.jpg");
        fs::write(&jpg, b"not a jpeg").unwrap();
        assert!(read(&jpg).is_err());
        let png = tmp.path().join("logo.png");
        fs::write(&png, include_bytes!("../../assets/wanderer-icon.png")).unwrap();
        assert!(matches!(read(&png), Ok(Data::Raster { bytes, png: true }) if !bytes.is_empty()));
    }
}
