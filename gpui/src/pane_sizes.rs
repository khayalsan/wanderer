//! Pure, bounded planning over a pane's exact public folder projection.
//!
//! A plan is a list of prospective names, **not** authority to read them.
//! No listing, child open, measurement, sorting, or UI originates here.
//! A future worker must independently check/hold the parent, decline OS
//! volume and mount roots, open children relative to that held parent
//! without following links or crossing mounts, and revalidate identities.
//! A single shared, cancellable group budget and worker slot (including
//! Details scans) are required before exposing this through the UI.

use crate::navigation::{Kind, Row};
use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    path::{Component, Path, PathBuf},
};

/// Applies to raw projected slots, including duplicates and nonfolders.
pub const MAX_VISIBLE_SLOTS: usize = 16_384;
/// Applies to distinct direct folders. No partial plan on overflow.
pub const MAX_FOLDERS: usize = 16;
const MAX_PARENT_BYTES: usize = 4_096;
const MAX_NAME_BYTES: usize = 1_024;
const MAX_TARGET_BYTES: usize = MAX_PARENT_BYTES + 1 + MAX_NAME_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejected {
    StaleProjection,
    InvalidParent,
    LexicalRoot,
    TooManyVisibleSlots,
    InvalidPublicSlot,
    InvalidFolderTarget,
    TooManyFolders,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    parent: PathBuf,
    children: Vec<OsString>,
}

impl Plan {
    pub fn parent_hint(&self) -> &Path {
        &self.parent
    }

    /// Single native components in the exact caller-supplied public
    /// order, keeping the first occurrence of a duplicate.
    pub fn child_hints(&self) -> impl ExactSizeIterator<Item = &OsStr> {
        self.children.iter().map(OsString::as_os_str)
    }
}

fn bounded_inert(value: &OsStr, cap: usize) -> bool {
    let bytes = value.as_encoded_bytes();
    !bytes.is_empty() && bytes.len() <= cap && !bytes.iter().any(u8::is_ascii_control)
}

fn valid_parent(parent: &Path) -> Result<(), Rejected> {
    if !bounded_inert(parent.as_os_str(), MAX_PARENT_BYTES)
        || !parent.is_absolute()
        || parent
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        // Path equality normalizes repeated separators and interior dots.
        // Require the exact component spelling, not a normalized alias.
        || parent.components().collect::<PathBuf>().as_os_str() != parent.as_os_str()
    {
        return Err(Rejected::InvalidParent);
    }
    if parent.parent().is_none() {
        return Err(Rejected::LexicalRoot);
    }
    Ok(())
}

/// The scope-checked Panes entry point supplies the immutable public
/// listing and order. Hidden display slots must not be silently ignored
/// if supplied as input by mistake.
pub(crate) fn project(
    parent: &Path,
    public_rows: &[Row],
    public_order: &[usize],
) -> Result<Plan, Rejected> {
    if public_order.len() > MAX_VISIBLE_SLOTS {
        return Err(Rejected::TooManyVisibleSlots);
    }
    valid_parent(parent)?;

    let mut children = Vec::new();
    let mut distinct = BTreeSet::new();
    for &slot in public_order {
        let row = public_rows.get(slot).ok_or(Rejected::InvalidPublicSlot)?;
        if row.kind != Kind::Folder {
            continue;
        }
        if row.path.as_os_str().as_encoded_bytes().len() > MAX_TARGET_BYTES {
            return Err(Rejected::InvalidFolderTarget);
        }
        let name = row.path.file_name().ok_or(Rejected::InvalidFolderTarget)?;
        if !bounded_inert(name, MAX_NAME_BYTES)
            || !matches!(
                (Path::new(name).components().next(), row.path.parent()),
                (Some(Component::Normal(_)), Some(base)) if base.as_os_str() == parent.as_os_str()
            )
            || parent.join(name).as_os_str() != row.path.as_os_str()
        {
            return Err(Rejected::InvalidFolderTarget);
        }
        if !distinct.insert(name) {
            continue;
        }
        if children.len() == MAX_FOLDERS {
            return Err(Rejected::TooManyFolders);
        }
        children.push(name.to_owned());
    }

    Ok(Plan {
        parent: parent.to_owned(),
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PathBuf {
        if cfg!(target_os = "windows") {
            PathBuf::from(r"C:\fixtures\sizes")
        } else {
            PathBuf::from("/fixtures/sizes")
        }
    }

    fn row(path: PathBuf, kind: Kind) -> Row {
        Row {
            name: String::new(), // The UI caption is never a target.
            path,
            kind,
            size: None,
            modified: None,
        }
    }

    #[test]
    fn plans_only_public_folders_keeps_order_and_deduplicates_exact_names() {
        let parent = base();
        let rows = [
            row(parent.join("Alpha"), Kind::Folder),
            row(parent.join("Daily file"), Kind::File),
            row(parent.join("Link"), Kind::Link),
            row(parent.join("June"), Kind::Folder),
            row(parent.join("Filtered out"), Kind::Folder),
            row(parent.join("Alpha"), Kind::Folder),
            row(parent.join("April Notes"), Kind::Folder),
        ];
        let plan = project(&parent, &rows, &[3, 2, 5, 1, 0, 3, 6]).unwrap();
        assert_eq!(plan.parent_hint(), parent);
        assert_eq!(
            plan.child_hints().collect::<Vec<_>>(),
            ["June", "Alpha", "April Notes"].map(OsStr::new)
        );
        let empty = project(&parent, &rows, &[1, 2]).unwrap();
        assert_eq!(empty.child_hints().len(), 0);
        assert_eq!(
            project(&parent, &rows, &[0, rows.len()]),
            Err(Rejected::InvalidPublicSlot)
        );
    }

    #[test]
    fn refuses_malformed_folder_targets_and_lexical_roots() {
        let parent = base();
        let good = row(parent.join("good"), Kind::Folder);
        for malformed in [
            parent.join("child").join("nested"),
            parent.join("child").join("..").join("alias"),
            parent.join(".").join("alias"),
            parent.with_file_name("sibling"),
            PathBuf::from("relative"),
            parent.join("control\nname"),
            parent.join("x".repeat(MAX_NAME_BYTES + 1)),
            parent.join("x".repeat(MAX_TARGET_BYTES + 1)),
            parent.clone(),
        ] {
            assert_eq!(
                project(
                    &parent,
                    &[good.clone(), row(malformed, Kind::Folder)],
                    &[0, 1]
                ),
                Err(Rejected::InvalidFolderTarget)
            );
        }
        assert_eq!(
            project(Path::new("relative"), &[], &[]),
            Err(Rejected::InvalidParent)
        );
        assert_eq!(
            project(&parent.join("..").join("alias"), &[], &[]),
            Err(Rejected::InvalidParent)
        );
        let root = if cfg!(target_os = "windows") {
            Path::new(r"C:\")
        } else {
            Path::new("/")
        };
        assert_eq!(project(root, &[], &[]), Err(Rejected::LexicalRoot));
    }

    #[test]
    fn rejects_whole_overflow_with_separate_raw_and_distinct_caps() {
        let parent = base();
        let rows: Vec<_> = (0..=MAX_FOLDERS)
            .map(|index| row(parent.join(format!("folder-{index}")), Kind::Folder))
            .collect();
        let at_limit = (0..MAX_FOLDERS).chain([0, 1]).collect::<Vec<_>>();
        assert_eq!(
            project(&parent, &rows, &at_limit)
                .unwrap()
                .child_hints()
                .len(),
            MAX_FOLDERS
        );
        assert_eq!(
            project(&parent, &rows, &(0..=MAX_FOLDERS).collect::<Vec<_>>()),
            Err(Rejected::TooManyFolders)
        );
        assert_eq!(
            project(&parent, &rows, &vec![0; MAX_VISIBLE_SLOTS])
                .unwrap()
                .child_hints()
                .len(),
            1
        );
        assert_eq!(
            project(&parent, &rows, &vec![0; MAX_VISIBLE_SLOTS + 1]),
            Err(Rejected::TooManyVisibleSlots)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn preserves_inert_native_bytes_without_following_a_lossy_display_name() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let parent = base();
        let component = OsString::from_vec(b"folder-\xff".to_vec());
        let rows = [row(parent.join(&component), Kind::Folder)];
        let plan = project(&parent, &rows, &[0]).unwrap();
        assert_eq!(
            plan.child_hints().next().unwrap().as_bytes(),
            b"folder-\xff"
        );
    }
}
