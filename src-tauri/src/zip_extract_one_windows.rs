//! Windows Extract As: one checked regular member becomes one new file in a
//! checked directory. The archive handle stays open and denies new
//! writers/deleters throughout validation, decoding, and publication.
use std::path::{Path, PathBuf};
use crate::{zip_browser, zip_extract_checked::{validate_headers, write_checked}, zip_publish_windows};

pub fn extract_as(home: &Path, archive_path: &Path, member_name: &str, output_name: &str, shown_revision: &str, destination_folder: Option<&Path>) -> Result<PathBuf, String> {
    if output_name.len() > 200 || output_name.contains('/') || zip_browser::safe_member(output_name.as_bytes(), false)? != output_name {
        return Err("Choose one safe output file name".into());
    }
    let (mut archive, _held_ancestors, parsed) = zip_browser::opened_locked(home, archive_path)?;
    zip_browser::require_extractable_archive(&archive)?;
    zip_browser::require_revision(&mut archive, shown_revision)?;
    // Preflight every local header, descriptor, range, encoding, and method
    // before a staging file is created. The held archive handle is not reopened.
    let starts = validate_headers(&mut archive, &parsed)?;
    let matches: Vec<_> = parsed.records.iter().enumerate()
        .filter(|(_, record)| record.name == member_name && !record.directory).collect();
    if matches.len() != 1 { return Err("Choose one regular ZIP member".into()); }
    let (index, record) = matches[0];
    if archive_path.file_name().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(output_name)) {
        return Err("Choose a name different from the archive".into());
    }
    let destination = destination_folder.or_else(|| archive_path.parent()).ok_or("The ZIP has no parent folder")?;
    zip_publish_windows::publish_new_file(home, destination, output_name,
        |stage| {
            write_checked(&mut archive, stage, record, starts[index])?;
            // The writer may have had an existing mapped view before our
            // share-denying open. Reject a changed source before publication.
            zip_browser::require_revision(&mut archive, shown_revision)?;
            zip_browser::require_extractable_archive(&archive)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{windows_streams::supports_named_streams, zip_extract_all_windows::extract_all,
        zip_writer::{Input, write_zip}};
    use std::{fs::{self, File}, time::{SystemTime, UNIX_EPOCH}};

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn protects_download_metadata_without_blocking_ordinary_zips() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("wanderer-zip-test-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let fixture = Fixture(fs::canonicalize(path).unwrap());
        let archive = fixture.0.join("sample.zip");
        let mut file = File::create_new(&archive).unwrap();
        write_zip(&mut file, vec![Input { name: "sample.txt".into(), bytes: b"fixture".to_vec() }]).unwrap();
        drop(file);
        let rev = zip_browser::browse(&fixture.0, &archive).unwrap().revision.unwrap();
        let one = extract_as(&fixture.0, &archive, "sample.txt", "single.txt", &rev, None).unwrap();
        let all = extract_all(&fixture.0, &archive, None, "result", &rev).unwrap();
        assert_eq!(fs::read(one).unwrap().as_slice(), b"fixture");
        assert_eq!(fs::read(all.join("sample.txt")).unwrap().as_slice(), b"fixture");
        if !supports_named_streams(&File::open(&archive).unwrap()).unwrap() { return; }
        let mut stream = archive.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        fs::write(PathBuf::from(stream), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let rev = zip_browser::browse(&fixture.0, &archive).unwrap().revision.unwrap();
        let one = extract_as(&fixture.0, &archive, "sample.txt", "blocked.txt", &rev, None).unwrap_err();
        let all = extract_all(&fixture.0, &archive, None, "blocked-tree", &rev).unwrap_err();
        assert!(one.contains("Windows file protections"));
        assert!(all.contains("Windows file protections"));
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 3);
    }
}
