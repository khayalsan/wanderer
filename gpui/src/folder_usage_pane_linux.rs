//! Dormant, metadata-only Linux worker for exactly one pure pane size plan.
//!
//! The plan contains hints, not handles. Bind each name afresh under a held
//! checked pane folder, never infer listing-time identity, and never reopen a
//! child by concatenated pathname. No caller may publish this report without
//! rechecking its pane projection and owning the shared size-worker slot.

use super::{DEADLINE, DEPTH, ENTRIES, skip_internal};
use crate::{
    pane_sizes::Plan,
    search_linux::{checked_root, key, mount_id, open_item, read_names},
    workspace_paths_linux::checked_path,
};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io,
    path::{Component, Path},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupFailure {
    Cancelled,
    ParentUnavailable,
    ParentIsRoot,
    ParentChanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupLimit {
    Deadline,
    Entries,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unavailable {
    Missing,
    Changed,
    LinkedOrMounted,
    WrongKind,
    Unreadable,
    Internal,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PartialReasons {
    pub linked_or_mounted: u32,
    pub unreadable_or_changed: u32,
    pub special: u32,
    pub internal: u32,
    pub depth_limited: u32,
    pub group_limit: Option<GroupLimit>,
}

impl PartialReasons {
    pub fn complete(self) -> bool {
        self == Self::default()
    }

    fn merge(&mut self, other: Self) {
        self.linked_or_mounted += other.linked_or_mounted;
        self.unreadable_or_changed += other.unreadable_or_changed;
        self.special += other.special;
        self.internal += other.internal;
        self.depth_limited += other.depth_limited;
        self.group_limit = self.group_limit.or(other.group_limit);
    }

    fn skipped_open(&mut self, error: io::Error) {
        if open_failure(error) == Unavailable::LinkedOrMounted {
            self.linked_or_mounted += 1;
        } else {
            self.unreadable_or_changed += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChildMeasurement {
    Measured {
        bytes: u128,
        partial: PartialReasons,
    },
    Unavailable(Unavailable),
    NotAttempted(GroupLimit),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupMeasurement {
    /// Preserves plan order, including unavailable and unattempted targets.
    pub children: Vec<(OsString, ChildMeasurement)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Identity {
    file: (u64, u64, bool),
    mount: u64,
}

fn identity(file: &File) -> Option<Identity> {
    Some(Identity {
        file: key(file).ok()?,
        mount: mount_id(file).ok()?,
    })
}

fn exact_path(file: &File, path: &Path) -> bool {
    checked_path(file, path).is_ok_and(|checked| checked.as_os_str() == path.as_os_str())
}

fn only_name(name: &OsStr) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(part)) if part == name)
        && components.next().is_none()
}

fn same_child(
    directory: &File,
    name: &OsStr,
    held: &File,
    held_identity: Identity,
    path: &Path,
) -> bool {
    exact_path(held, path)
        && open_item(directory, name).is_ok_and(|current| {
            identity(&current) == Some(held_identity) && exact_path(&current, path)
        })
}

struct Parent<'a> {
    path: &'a Path,
    enclosing_path: &'a Path,
    name: &'a OsStr,
    directory: File,
    enclosing: File,
    identity: Identity,
    enclosing_identity: Identity,
}

impl<'a> Parent<'a> {
    fn open(path: &'a Path) -> Result<Self, GroupFailure> {
        let enclosing_path = path.parent().ok_or(GroupFailure::ParentIsRoot)?;
        let name = path
            .file_name()
            .filter(|name| only_name(name))
            .ok_or(GroupFailure::ParentUnavailable)?;
        let load = |path: &Path| {
            let text = path.to_str().ok_or(GroupFailure::ParentUnavailable)?;
            let (_, file) = checked_root(text).map_err(|_| GroupFailure::ParentUnavailable)?;
            let held_identity = identity(&file).ok_or(GroupFailure::ParentUnavailable)?;
            Ok((file, held_identity))
        };
        let (enclosing, enclosing_identity) = load(enclosing_path)?;
        let (directory, identity) = load(path)?;
        if identity.mount != enclosing_identity.mount {
            return Err(GroupFailure::ParentIsRoot);
        }
        let parent = Self {
            path,
            enclosing_path,
            name,
            directory,
            enclosing,
            identity,
            enclosing_identity,
        };
        parent.verify()?;
        Ok(parent)
    }

    fn verify(&self) -> Result<(), GroupFailure> {
        if !exact_path(&self.enclosing, self.enclosing_path)
            || identity(&self.enclosing) != Some(self.enclosing_identity)
            || !same_child(
                &self.enclosing,
                self.name,
                &self.directory,
                self.identity,
                self.path,
            )
        {
            return Err(GroupFailure::ParentChanged);
        }
        Ok(())
    }

    fn verify_namespace(&self) -> Result<(), GroupFailure> {
        self.verify()?;
        // A handle can retain the same /proc pathname even after a new
        // mount hides it. Reopen only the checked pane root through the
        // current namespace; child opens remain descriptor-relative.
        let path = self.path.to_str().ok_or(GroupFailure::ParentChanged)?;
        let (_, current) = checked_root(path).map_err(|_| GroupFailure::ParentChanged)?;
        if identity(&current) != Some(self.identity) || !exact_path(&current, self.path) {
            return Err(GroupFailure::ParentChanged);
        }
        Ok(())
    }
}

fn open_failure(error: io::Error) -> Unavailable {
    match error.raw_os_error() {
        Some(libc::EXDEV | libc::ELOOP) => Unavailable::LinkedOrMounted,
        Some(libc::ENOENT) => Unavailable::Missing,
        _ => Unavailable::Unreadable,
    }
}

#[derive(Clone, Copy)]
struct Limits {
    depth: usize,
    entries: u32,
    duration: Duration,
}

const LIMITS: Limits = Limits {
    depth: DEPTH,
    entries: ENTRIES,
    duration: DEADLINE,
};

struct GroupBudget<'a> {
    start: Instant,
    limits: Limits,
    taken: u32,
    cancelled: &'a AtomicBool,
}

impl GroupBudget<'_> {
    fn check_cancel(&self) -> Result<(), GroupFailure> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(GroupFailure::Cancelled);
        }
        Ok(())
    }

    fn limit(&self) -> Result<Option<GroupLimit>, GroupFailure> {
        self.check_cancel()?;
        Ok(if self.start.elapsed() >= self.limits.duration {
            Some(GroupLimit::Deadline)
        } else if self.taken >= self.limits.entries {
            Some(GroupLimit::Entries)
        } else {
            None
        })
    }

    fn charge(&mut self) -> Result<Option<GroupLimit>, GroupFailure> {
        let limit = self.limit()?;
        if limit.is_none() {
            self.taken += 1;
        }
        Ok(limit)
    }
}

#[derive(Default)]
struct Amount {
    bytes: u128,
    partial: PartialReasons,
}

fn bind_child(
    directory: &File,
    mount: u64,
    name: &OsStr,
    expected: &Path,
) -> Result<(File, Identity), Unavailable> {
    if !only_name(name) {
        return Err(Unavailable::Unreadable);
    }
    if name.to_str().is_some_and(skip_internal) {
        return Err(Unavailable::Internal);
    }
    let child = open_item(directory, name).map_err(open_failure)?;
    let identity = identity(&child).ok_or(Unavailable::Unreadable)?;
    if identity.mount != mount {
        return Err(Unavailable::LinkedOrMounted);
    }
    if !identity.file.2 {
        return Err(Unavailable::WrongKind);
    }
    if !exact_path(&child, expected) {
        return Err(Unavailable::Changed);
    }
    Ok((child, identity))
}

fn walk(
    path: &Path,
    directory: &File,
    mount: u64,
    depth: usize,
    budget: &mut GroupBudget<'_>,
) -> Result<Option<Amount>, GroupFailure> {
    let mut amount = Amount::default();
    if let Some(limit) = budget.limit()? {
        amount.partial.group_limit = Some(limit);
        return Ok(Some(amount));
    }
    let Ok(mut entries) = read_names(directory) else {
        return Ok(None);
    };
    loop {
        if let Some(limit) = budget.limit()? {
            amount.partial.group_limit = Some(limit);
            break;
        }
        let Some(entry) = entries.next() else {
            break;
        };
        if let Some(limit) = budget.charge()? {
            amount.partial.group_limit = Some(limit);
            break;
        }
        let Ok(entry) = entry else {
            amount.partial.unreadable_or_changed += 1;
            continue;
        };
        let name = entry.file_name();
        if name.to_str().is_some_and(skip_internal) {
            amount.partial.internal += 1;
            continue;
        }
        let child = match open_item(directory, &name) {
            Ok(child) => child,
            Err(error) => {
                amount.partial.skipped_open(error);
                continue;
            }
        };
        let Ok(metadata) = child.metadata() else {
            amount.partial.unreadable_or_changed += 1;
            continue;
        };
        if metadata.is_file() {
            amount.bytes += u128::from(metadata.len());
        } else if metadata.is_dir() {
            if depth >= budget.limits.depth {
                amount.partial.depth_limited += 1;
                continue;
            }
            let next = path.join(&name);
            let Some(child_identity) = identity(&child) else {
                amount.partial.unreadable_or_changed += 1;
                continue;
            };
            if child_identity.mount != mount {
                amount.partial.linked_or_mounted += 1;
                continue;
            }
            if !exact_path(&child, &next) {
                amount.partial.unreadable_or_changed += 1;
                continue;
            }
            match walk(&next, &child, mount, depth + 1, budget)? {
                Some(total) if same_child(directory, &name, &child, child_identity, &next) => {
                    amount.bytes += total.bytes;
                    amount.partial.merge(total.partial);
                }
                _ => amount.partial.unreadable_or_changed += 1,
            }
        } else {
            amount.partial.special += 1;
        }
    }
    Ok(Some(amount))
}

/// Measures checked local, direct subfolders serially in one cooperative
/// budget. It never writes, reads file contents or schedules another job.
pub fn measure_pane(plan: &Plan, cancelled: &AtomicBool) -> Result<GroupMeasurement, GroupFailure> {
    run(plan, cancelled, LIMITS, |_| {})
}

fn run(
    plan: &Plan,
    cancelled: &AtomicBool,
    limits: Limits,
    mut after_walk: impl FnMut(&OsStr),
) -> Result<GroupMeasurement, GroupFailure> {
    let mut budget = GroupBudget {
        start: Instant::now(),
        limits,
        taken: 0,
        cancelled,
    };
    budget.check_cancel()?;
    let mut measurements = Vec::new();
    if plan.child_hints().len() == 0 {
        return Ok(GroupMeasurement {
            children: measurements,
        });
    }
    if let Some(limit) = budget.limit()? {
        measurements.extend(
            plan.child_hints()
                .map(|name| (name.to_owned(), ChildMeasurement::NotAttempted(limit))),
        );
        return Ok(GroupMeasurement {
            children: measurements,
        });
    }
    let parent = Parent::open(plan.parent_hint());
    budget.check_cancel()?;
    let parent = parent?;
    // Retain at most one checked handle per planned child until the final
    // sweep. A previous child might change while a later child is measured.
    let mut held_children = Vec::new();
    for name in plan.child_hints() {
        let outcome = if let Some(limit) = budget.charge()? {
            ChildMeasurement::NotAttempted(limit)
        } else {
            parent.verify()?;
            let path = parent.path.join(name);
            match bind_child(&parent.directory, parent.identity.mount, name, &path) {
                Err(reason) => ChildMeasurement::Unavailable(reason),
                Ok((child, held)) => {
                    let total = walk(&path, &child, parent.identity.mount, 0, &mut budget)?;
                    after_walk(name);
                    budget.check_cancel()?;
                    parent.verify()?;
                    if !same_child(&parent.directory, name, &child, held, &path) {
                        ChildMeasurement::Unavailable(Unavailable::Changed)
                    } else if let Some(amount) = total {
                        held_children.push((measurements.len(), child, held));
                        ChildMeasurement::Measured {
                            bytes: amount.bytes,
                            partial: amount.partial,
                        }
                    } else {
                        ChildMeasurement::Unavailable(Unavailable::Unreadable)
                    }
                }
            }
        };
        measurements.push((name.to_owned(), outcome));
    }
    budget.check_cancel()?;
    parent.verify_namespace()?;
    for (index, child, held) in held_children {
        budget.check_cancel()?;
        let (name, outcome) = &mut measurements[index];
        if !same_child(
            &parent.directory,
            name,
            &child,
            held,
            &parent.path.join(&*name),
        ) {
            *outcome = ChildMeasurement::Unavailable(Unavailable::Changed);
        }
    }
    parent.verify_namespace()?;
    budget.check_cancel()?;
    Ok(GroupMeasurement {
        children: measurements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        navigation::{Kind, Row},
        pane_sizes,
    };
    use std::{fs, os::unix::fs::symlink};

    fn plan(path: &Path, names: &[&str]) -> Plan {
        let rows: Vec<_> = names
            .iter()
            .map(|name| Row {
                name: name.to_string(),
                path: path.join(name),
                kind: Kind::Folder,
                size: None,
                modified: None,
            })
            .collect();
        pane_sizes::project(path, &rows, &(0..rows.len()).collect::<Vec<_>>()).unwrap()
    }

    fn folder(parent: &Path, name: &str, contents: &[u8]) {
        let child = parent.join(name);
        fs::create_dir(&child).unwrap();
        fs::write(child.join("fixture"), contents).unwrap();
    }

    fn outcomes(result: GroupMeasurement) -> Vec<ChildMeasurement> {
        result
            .children
            .into_iter()
            .map(|(_, value)| value)
            .collect()
    }

    #[test]
    fn bounded_local_logical_sizes_omit_links_internal_and_unlisted_entries() {
        let fixture = tempfile::tempdir().unwrap();
        let parent = fixture.path().join("pane");
        fs::create_dir(&parent).unwrap();
        folder(&parent, "first", b"12345");
        folder(&parent, "second", b"123");
        folder(&parent, "not planned", b"outside budget");
        let outside = fixture.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("sentinel"), b"do not count this").unwrap();
        symlink(&outside, parent.join("direct link")).unwrap();
        symlink(&outside, parent.join("first/nested link")).unwrap();
        fs::write(parent.join("first/.wanderer-staging-temp"), b"excluded").unwrap();
        fs::write(parent.join("not a folder"), b"no").unwrap();

        let cancel = AtomicBool::new(false);
        let plans = plan(
            &parent,
            &["second", "direct link", "first", "not a folder", "missing"],
        );
        assert_eq!(
            measure_pane(&plans, &cancel).unwrap().children,
            vec![
                (
                    "second".into(),
                    ChildMeasurement::Measured {
                        bytes: 3,
                        partial: PartialReasons::default()
                    }
                ),
                (
                    "direct link".into(),
                    ChildMeasurement::Unavailable(Unavailable::LinkedOrMounted)
                ),
                (
                    "first".into(),
                    ChildMeasurement::Measured {
                        bytes: 5,
                        partial: PartialReasons {
                            linked_or_mounted: 1,
                            internal: 1,
                            ..Default::default()
                        }
                    }
                ),
                (
                    "not a folder".into(),
                    ChildMeasurement::Unavailable(Unavailable::WrongKind)
                ),
                (
                    "missing".into(),
                    ChildMeasurement::Unavailable(Unavailable::Missing)
                ),
            ]
        );
        // Linux NO_XDEV is verified in the shared open_item implementation.
        // No actual mount is created by this suite.
        assert_eq!(
            open_failure(io::Error::from_raw_os_error(libc::EXDEV)),
            Unavailable::LinkedOrMounted
        );
    }

    #[test]
    fn declines_root_system_and_linked_parent_before_traversal() {
        assert!(matches!(
            Parent::open(Path::new("/")),
            Err(GroupFailure::ParentIsRoot)
        ));
        assert!(matches!(
            Parent::open(Path::new("/proc/unused-dummy")),
            Err(GroupFailure::ParentUnavailable)
        ));
        let fixture = tempfile::tempdir().unwrap();
        folder(fixture.path(), "ordinary", b"one");
        let alias = fixture.path().join("alias");
        symlink(fixture.path().join("ordinary"), &alias).unwrap();
        assert!(matches!(
            Parent::open(&alias),
            Err(GroupFailure::ParentUnavailable)
        ));
    }

    #[test]
    fn stale_parent_discards_everything_and_child_replacement_refuses_only_that_child() {
        let fixture = tempfile::tempdir().unwrap();
        let parent = fixture.path().join("pane");
        fs::create_dir(&parent).unwrap();
        folder(&parent, "source", b"four");
        folder(&parent, "sibling", b"three");
        let plans = plan(&parent, &["source", "sibling"]);
        let cancel = AtomicBool::new(false);
        let result = run(&plans, &cancel, LIMITS, |name| {
            if name == "source" {
                fs::rename(parent.join(name), fixture.path().join("outdated child")).unwrap();
                folder(&parent, "source", b"new bytes not reported");
            }
        });
        assert_eq!(
            outcomes(result.unwrap()),
            [
                ChildMeasurement::Unavailable(Unavailable::Changed),
                ChildMeasurement::Measured {
                    bytes: 5,
                    partial: PartialReasons::default()
                },
            ]
        );

        let result = run(&plans, &cancel, LIMITS, |name| {
            if name == "sibling" {
                fs::rename(&parent, fixture.path().join("old pane")).unwrap();
                fs::create_dir(&parent).unwrap();
                folder(&parent, "sibling", b"wrong pane");
            }
        });
        assert_eq!(result, Err(GroupFailure::ParentChanged));
    }

    #[test]
    fn verifies_earlier_children_again_before_returning_the_group() {
        let fixture = tempfile::tempdir().unwrap();
        let parent = fixture.path().join("pane");
        fs::create_dir(&parent).unwrap();
        folder(&parent, "first", b"one");
        folder(&parent, "later", b"two");
        let plans = plan(&parent, &["first", "later"]);
        let stop = AtomicBool::new(false);
        let result = run(&plans, &stop, LIMITS, |name| {
            if name == "later" {
                fs::rename(
                    parent.join("first"),
                    fixture.path().join("earlier original"),
                )
                .unwrap();
                folder(&parent, "first", b"replacement");
            }
        });
        assert_eq!(
            outcomes(result.unwrap()),
            [
                ChildMeasurement::Unavailable(Unavailable::Changed),
                ChildMeasurement::Measured {
                    bytes: 3,
                    partial: PartialReasons::default()
                },
            ]
        );
    }

    #[test]
    fn shares_work_and_time_caps_and_cancels_without_late_totals() {
        let fixture = tempfile::tempdir().unwrap();
        folder(fixture.path(), "first", b"12");
        folder(fixture.path(), "second", b"456");
        let plans = plan(fixture.path(), &["first", "second"]);
        let stop = AtomicBool::new(false);
        let mut entered = Vec::new();
        let result = run(
            &plans,
            &stop,
            Limits {
                entries: 2,
                ..LIMITS
            },
            |name| entered.push(name.to_owned()),
        );
        assert_eq!(entered, [OsStr::new("first")]);
        assert_eq!(
            outcomes(result.unwrap()),
            [
                ChildMeasurement::Measured {
                    bytes: 2,
                    partial: PartialReasons {
                        group_limit: Some(GroupLimit::Entries),
                        ..Default::default()
                    },
                },
                ChildMeasurement::NotAttempted(GroupLimit::Entries)
            ]
        );
        let zero = run(
            &plans,
            &stop,
            Limits {
                duration: Duration::ZERO,
                ..LIMITS
            },
            |_| panic!("deadline entered a child"),
        );
        assert_eq!(
            outcomes(zero.unwrap()),
            [
                ChildMeasurement::NotAttempted(GroupLimit::Deadline),
                ChildMeasurement::NotAttempted(GroupLimit::Deadline),
            ]
        );

        let stopped = run(&plans, &stop, LIMITS, |_| {
            stop.store(true, Ordering::Relaxed)
        });
        assert_eq!(stopped, Err(GroupFailure::Cancelled));
        assert_eq!(measure_pane(&plans, &stop), Err(GroupFailure::Cancelled));
    }

    #[test]
    fn depth_limit_is_partial_for_descendants_not_for_other_group_folders() {
        let fixture = tempfile::tempdir().unwrap();
        folder(fixture.path(), "first", b"12");
        folder(&fixture.path().join("first"), "deep", b"blocked");
        folder(fixture.path(), "second", b"45");
        let plans = plan(fixture.path(), &["first", "second"]);
        let stop = AtomicBool::new(false);
        let result = run(&plans, &stop, Limits { depth: 0, ..LIMITS }, |_| {});
        assert_eq!(
            outcomes(result.unwrap()),
            [
                ChildMeasurement::Measured {
                    bytes: 2,
                    partial: PartialReasons {
                        depth_limited: 1,
                        ..Default::default()
                    }
                },
                ChildMeasurement::Measured {
                    bytes: 2,
                    partial: PartialReasons::default()
                },
            ]
        );
    }
}
