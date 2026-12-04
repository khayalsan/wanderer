//! Development-gated Windows Extract As: one checked regular member becomes
//! one new file in a Home directory. The archive handle stays open and denies new
//! writers/deleters throughout validation, decoding, and publication.
use std::path::{Path, PathBuf};
use crate::{zip_browser, zip_extract_checked::{validate_headers, write_checked}, zip_publish_windows};

pub fn extract_as(home: &Path, archive_path: &Path, member_name: &str, output_name: &str, shown_revision: &str, destination_folder: Option<&Path>) -> Result<PathBuf, String> {
    if output_name.len() > 200 || output_name.contains('/') || zip_browser::safe_member(output_name.as_bytes(), false)? != output_name {
        return Err("Choose one safe output file name".into());
    }
    let (mut archive, _held_ancestors, parsed) = zip_browser::opened_locked(home, archive_path)?;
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
            zip_browser::require_revision(&mut archive, shown_revision)
        })
}
