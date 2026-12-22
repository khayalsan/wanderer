use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Folder,
    File,
    Link,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub size: Option<u64>,
    pub modified: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Location {
    pub name: String,
    /// Human-facing path supplied by the platform's checked resolver.
    pub display_path: String,
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub crumbs: Vec<(String, PathBuf)>,
    /// Public children only. Context, Compare, tree and search reveal use this lane.
    pub rows: Vec<Row>,
    /// Display-only children from the same checked listing; never action targets.
    #[cfg(target_os = "linux")]
    pub hidden_rows: Vec<Row>,
}

impl Location {
    /// Reads a projected file-pane index. The second value is display-only;
    /// operation callers must use the public `rows` lane instead.
    pub fn display_entry(&self, index: usize) -> (&Row, bool) {
        if let Some(row) = self.rows.get(index) {
            return (row, false);
        }
        #[cfg(target_os = "linux")]
        return (&self.hidden_rows[index - self.rows.len()], true);
        #[cfg(not(target_os = "linux"))]
        unreachable!("display order only contains public rows");
    }
}

pub fn home_path() -> Result<PathBuf, String> {
    crate::filesystem::home()
}

/// No WebView or IPC; the same checked handles, link policy and drive identity
/// that 1.x uses remain authoritative.
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub fn read_location(home: &Path, path: &Path) -> Result<Location, String> {
    read_location_with(home, path, |target| {
        #[cfg(target_os = "linux")]
        {
            crate::workspace_paths_linux::list_folder(home, target)
        }
        #[cfg(target_os = "windows")]
        {
            crate::workspace_paths_windows::list_folder(target)
        }
    })
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn read_location_with(
    home: &Path,
    path: &Path,
    list: impl FnOnce(&Path) -> Result<crate::filesystem::Folder, String>,
) -> Result<Location, String> {
    let input = path.to_str().ok_or("Invalid folder path")?;
    read_location_input_with(home, home, input, list)
}

/// Resolve typed paths relative to the confirmed folder, using the same
/// native policy as breadcrumbs and regular folder navigation.
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub fn read_path_edit(home: &Path, base: &Path, input: &str) -> Result<Location, String> {
    read_location_input_with(home, base, input, |target| {
        #[cfg(target_os = "linux")]
        {
            crate::workspace_paths_linux::list_folder(home, target)
        }
        #[cfg(target_os = "windows")]
        {
            crate::workspace_paths_windows::list_folder(target)
        }
    })
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn row_from_entry(entry: crate::filesystem::Entry) -> (Row, bool) {
    (
        Row {
            name: entry.name,
            path: PathBuf::from(entry.path),
            kind: match entry.kind {
                "folder" => Kind::Folder,
                "file" => Kind::File,
                _ => Kind::Link,
            },
            size: entry.size,
            modified: entry.modified,
        },
        entry.hidden,
    )
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn read_location_input_with(
    home: &Path,
    base: &Path,
    input: &str,
    list: impl FnOnce(&Path) -> Result<crate::filesystem::Folder, String>,
) -> Result<Location, String> {
    #[cfg(target_os = "linux")]
    let target = crate::workspace_paths_linux::resolve(home, base, input)?;
    #[cfg(target_os = "windows")]
    let target = crate::workspace_paths_windows::resolve_folder_path(home, base, input)?;
    let listing = list(&target.identity)?;
    if Path::new(&listing.path) != target.identity {
        return Err("The folder changed while opening it".into());
    }
    let mut rows = Vec::new();
    #[cfg(target_os = "linux")]
    let mut hidden_rows = Vec::new();
    for entry in listing.entries {
        let (row, hidden) = row_from_entry(entry);
        if hidden {
            #[cfg(target_os = "linux")]
            hidden_rows.push(row);
        } else {
            rows.push(row);
        }
    }
    Ok(Location {
        name: listing.name,
        display_path: target.display_path,
        path: target.identity,
        parent: listing.parent.map(PathBuf::from),
        crumbs: target
            .ancestors
            .into_iter()
            .map(|item| (item.label, item.path))
            .collect(),
        rows,
        #[cfg(target_os = "linux")]
        hidden_rows,
    })
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn read_location(_home: &Path, _path: &Path) -> Result<Location, String> {
    Err("The GPUI migration currently supports Linux and Windows builds".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn read_path_edit(_home: &Path, _base: &Path, _input: &str) -> Result<Location, String> {
    Err("The GPUI migration currently supports Linux and Windows builds".into())
}

// Pure fixture only: the booleans describe already-classified native entries.
// This is not a test of Windows file attributes, reparse points, or HWND behavior.
#[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
mod hidden_projection_tests {
    use super::*;
    use crate::{
        filesystem::Entry,
        folder_types::FolderTypes,
        folder_view::{Filter, FolderView, Layout, Sort},
        workspace::{SelectionEdit, Workspace},
    };
    use std::sync::Arc;

    #[test]
    fn preclassified_hidden_rows_project_without_public_action_authority() {
        #[cfg(target_os = "windows")]
        let root = PathBuf::from(r"C:\Wanderer Synthetic Only");
        #[cfg(target_os = "linux")]
        let root = PathBuf::from("/wanderer-synthetic-only");
        let entry = |name: &str, kind: &'static str, hidden: bool, modified: u64| Entry {
            name: name.into(),
            path: root.join(name).to_str().unwrap().into(),
            kind,
            size: (kind == "file").then_some(modified),
            modified: Some(modified),
            hidden,
        };
        // The non-dot names represent preclassified HIDDEN-only entries, not
        // actual Windows attributes. Cover both classifications for each kind.
        let inputs = [
            (entry("Public10.txt", "file", false, 30), Kind::File),
            (entry("Public2.txt", "file", false, 10), Kind::File),
            (entry("PublicFolder", "folder", false, 20), Kind::Folder),
            (entry("PublicJump", "link", false, 11), Kind::Link),
            (entry("Hidden.txt", "file", true, 25), Kind::File),
            (entry(".Hidden.pdf", "file", true, 15), Kind::File),
            (entry("HiddenFolder", "folder", true, 31), Kind::Folder),
            (entry(".HiddenFolder", "folder", true, 4), Kind::Folder),
            (entry("HiddenJump", "link", true, 32), Kind::Link),
            (entry(".HiddenJump", "link", true, 5), Kind::Link),
        ];
        let mut public = Vec::new();
        let mut extra = Vec::new();
        for (entry, expected_kind) in inputs {
            let expected = (
                entry.name.clone(),
                entry.path.clone(),
                entry.size,
                entry.modified,
                entry.hidden,
            );
            let (row, hidden) = row_from_entry(entry);
            assert_eq!(
                (&row.name, row.path.to_str().unwrap()),
                (&expected.0, expected.1.as_str())
            );
            assert_eq!(
                (row.kind, row.size, row.modified, hidden),
                (expected_kind, expected.2, expected.3, expected.4)
            );
            if hidden {
                extra.push(row);
            } else {
                public.push(row);
            }
        }
        assert_eq!((public.len(), extra.len()), (4, 6));

        let types = FolderTypes::checked(true, [".txt"]).unwrap();
        let all_types = FolderTypes::default();
        let raw_row = |raw: usize| {
            public.get(raw).unwrap_or_else(|| &extra[raw - public.len()])
        };
        for layout in [Layout::List, Layout::Grid] {
            for sort in Sort::ALL {
                for descending in [false, true] {
                    for filter in [Filter::All, Filter::Files, Filter::Folders] {
                        let view = FolderView {
                            layout,
                            sort,
                            descending,
                            filter,
                        };
                        for query in ["", "  hIdDeN  ", " pUbLiC2 "] {
                            for types in [&all_types, &types] {
                                let display: Vec<_> = view
                                    .project_with_display_only(&public, &extra, query)
                                    .into_iter()
                                    .filter(|&raw| {
                                        let row = raw_row(raw);
                                        types.matches(row.kind, &row.name)
                                    })
                                    .collect();
                                let expected_public: Vec<_> = view
                                    .project(&public, query)
                                    .into_iter()
                                    .filter(|&raw| types.matches(public[raw].kind, &public[raw].name))
                                    .collect();
                                assert_eq!(
                                    display
                                        .iter()
                                        .copied()
                                        .filter(|&raw| raw < public.len())
                                        .collect::<Vec<_>>(),
                                    expected_public
                                );
                            }
                        }
                    }
                }
            }
        }
        let view = FolderView::default();
        assert_eq!(
            view.project_with_display_only(&public, &extra, "hidden"),
            [7, 6, 5, 9, 4, 8]
        );
        let typed_hidden: Vec<_> = view
            .project_with_display_only(&public, &extra, "hidden")
            .into_iter()
            .filter(|&raw| {
                let row = raw_row(raw);
                types.matches(row.kind, &row.name)
            })
            .collect();
        assert_eq!(typed_hidden, [7, 6, 4]);

        // A Windows Tab still receives a public-only Location. Give the
        // existing action guards hidden-only paths and mixed raw display slots
        // from the detached projector; do not add a Windows display route.
        let display = view.project_with_display_only(&public, &extra, "");
        let public_slot = display.iter().position(|&raw| raw == 0).unwrap();
        let hidden_slot = display.iter().position(|&raw| raw >= public.len()).unwrap();
        let public_path = public[0].path.clone();
        let mut workspace = Workspace::new();
        let tab = workspace.tab_mut();
        tab.set_location(Some(Arc::new(Location {
            name: "fixture".into(),
            display_path: root.to_str().unwrap().into(),
            path: root,
            parent: None,
            crumbs: vec![],
            rows: public,
            #[cfg(target_os = "linux")]
            hidden_rows: vec![],
        })));
        assert!(tab.choose_visible_single(&public_path));
        for row in &extra {
            assert!(!tab.choose_visible_single(&row.path));
            assert!(!tab.edit_visual_selection(&row.path, SelectionEdit::Toggle));
            assert_eq!(tab.show_search_reveal(&row.path), None);
            assert!(!tab.visual_selected(&row.path));
        }
        assert!(!tab.replace_from_marquee(&display, &[public_slot, hidden_slot]));
        assert_eq!(
            tab.actionable_single().map(|row| &row.path),
            Some(&public_path)
        );
        assert!(tab.select_all_visible());
        assert_eq!(tab.visual_selection_count(), 4);
        assert!(tab.actionable_single().is_none());
        assert!(extra.iter().all(|row| !tab.visual_selected(&row.path)));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn typed_paths_use_the_checked_base_home_and_display() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let base = root.join("Folder With Spaces");
        let child = base.join("子");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::write(base.join("File"), b"fixture").unwrap();
        std::os::unix::fs::symlink(&child, base.join("Link")).unwrap();
        assert_eq!(read_path_edit(root, &base, "子").unwrap().path, child);
        assert_eq!(
            read_path_edit(root, &base, child.to_str().unwrap())
                .unwrap()
                .display_path,
            child.to_str().unwrap(),
        );
        assert_eq!(read_path_edit(root, &base, "~").unwrap().path, root);
        assert!(read_path_edit(root, &base, "Link").is_err());
        assert!(read_path_edit(root, &base, "File").is_err());
        assert!(read_path_edit(root, &base, "Missing").is_err());
    }

    #[test]
    fn checked_listing_keeps_link_as_a_non_navigable_entry() {
        let root = std::env::temp_dir().join(format!("wanderer-gpui-nav-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _root = Cleanup(root.clone());
        let folder = root.join("Real Folder");
        std::fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&folder, root.join("Link")).unwrap();
        std::fs::write(root.join(".hidden"), b"fixture").unwrap();
        let location = read_location(&root, &root).unwrap();
        assert_eq!(
            location.rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            [Kind::Folder, Kind::Link]
        );
        assert!(read_location(&root, &root.join("Link")).is_err());
        assert_eq!(read_location(&root, &folder).unwrap().parent, Some(root));
    }
}
