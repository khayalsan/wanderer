//! Offline, bounded previews. Reuse the 1.x format budgets and checked path readers.
use crate::{filesystem, image_preview};
use std::{fs::File, io::Read, path::Path};

pub enum Data {
    Text { value: String, truncated: bool },
    Raster { bytes: Vec<u8>, png: bool },
    Unsupported,
}

pub fn read(path: &Path) -> Result<Data, String> {
    if let Some(format) = image_preview::format(path) {
        return with_file(path, |file| {
            let mut bytes = Vec::new();
            file.take(image_preview::MAX_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "This image could not be read")?;
            if bytes.len() as u64 > image_preview::MAX_BYTES {
                return Err("This image is too large to preview".into());
            }
            let checked = image_preview::inspect(bytes, format)?;
            Ok(Data::Raster {
                bytes: checked.bytes,
                png: checked.mime == "image/png",
            })
        });
    }
    if !filesystem::text_preview_supported(path) {
        return Ok(Data::Unsupported);
    }
    with_file(path, |file| {
        let result = filesystem::preview_from(path, || Ok(file))?;
        match result.text {
            Some(value) => Ok(Data::Text {
                value,
                truncated: result.status == "truncated",
            }),
            None => Ok(Data::Unsupported),
        }
    })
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
