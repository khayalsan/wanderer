//! Checked private staging and one no-replace publication. Never cleans or retries by pathname.
use super::*;
use std::{collections::BTreeSet, fs, os::unix::ffi::OsStrExt};

const STAGE_CHANGED: &str = "The private extraction stage could not be verified.";

pub(crate) enum StageResult {
    Ready(StagedTree),
    MayHaveStaged { folder: PathBuf, reason: String },
}

struct StagedNode {
    file: File,
    identity: Identity,
    kind: OutputKind,
    length: u64,
    modification: (i64, i64),
    change: (i64, i64),
}

pub(crate) struct StagedTree {
    reviewed: PreparedPrivateStage,
    root: File,
    root_identity: Identity,
    nodes: BTreeMap<String, StagedNode>,
}

fn create_directory(parent: &File, name: &CString) -> Result<(), String> {
    // SAFETY: the held directory fd and single validated leaf stay live.
    let status = unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) };
    if status == 0 {
        Ok(())
    } else if io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST) {
        Err("A name for private staging is already occupied.".into())
    } else {
        Err("The private extraction folder could not be created.".into())
    }
}

fn checked_object(
    file: &File,
    absolute: &Path,
    kind: OutputKind,
    reviewed: &PreparedPrivateStage,
) -> Result<Identity, String> {
    let properties = file.metadata().map_err(|_| STAGE_CHANGED)?;
    let owner = reviewed.policy.owner;
    // SAFETY: the effective current identity is read without changing process state.
    let current_user = unsafe { libc::geteuid() };
    if properties.uid() != owner
        || current_user != owner
        || paths::checked_path(file, absolute)?.as_os_str() != absolute.as_os_str()
    {
        return Err(STAGE_CHANGED.into());
    }
    match kind {
        OutputKind::Directory if properties.is_dir() && properties.mode() & 0o7777 == 0o700 => {}
        OutputKind::File { .. }
            if properties.is_file()
                && properties.mode() & 0o7777 == 0o600
                && properties.nlink() == 1 => {}
        _ => return Err(STAGE_CHANGED.into()),
    }
    let identity = Identity::read(file)?;
    let expected = &reviewed.reviewed.parent.identity;
    if identity.device != expected.device || identity.mount != expected.mount {
        return Err(STAGE_CHANGED.into());
    }
    Ok(identity)
}

fn require_empty_directory(directory: &File) -> Result<(), String> {
    let fdpath = format!("/proc/self/fd/{}", directory.as_raw_fd());
    let mut names = fs::read_dir(fdpath).map_err(|_| STAGE_CHANGED)?;
    if names.next().is_some() {
        return Err(STAGE_CHANGED.into());
    }
    Ok(())
}

impl StagedNode {
    fn from_file(
        file: File,
        name: &Path,
        kind: OutputKind,
        prepared: &PreparedPrivateStage,
    ) -> Result<Self, String> {
        let identity = checked_object(&file, name, kind, prepared)?;
        let meta = file.metadata().map_err(|_| STAGE_CHANGED)?;
        if matches!(kind, OutputKind::File { size } if size != meta.len()) {
            return Err(STAGE_CHANGED.into());
        }
        Ok(Self {
            file,
            identity,
            kind,
            length: meta.len(),
            modification: (meta.mtime(), meta.mtime_nsec()),
            change: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    fn agrees(
        &self,
        name: &Path,
        current: &File,
        reviewed: &PreparedPrivateStage,
    ) -> Result<(), String> {
        if checked_object(&self.file, name, self.kind, reviewed)? != self.identity
            || checked_object(current, name, self.kind, reviewed)? != self.identity
        {
            return Err(STAGE_CHANGED.into());
        }
        if matches!(self.kind, OutputKind::File { .. }) {
            let meta = self.file.metadata().map_err(|_| STAGE_CHANGED)?;
            if meta.len() != self.length
                || (meta.mtime(), meta.mtime_nsec()) != self.modification
                || (meta.ctime(), meta.ctime_nsec()) != self.change
            {
                return Err(STAGE_CHANGED.into());
            }
        }
        Ok(())
    }
}

impl PreparedPrivateStage {
    /// No final output is ever written by this step. Once a private staging
    /// directory may exist, a failure names it without guessing about cleanup.
    pub(crate) fn stage(mut self) -> Result<StageResult, String> {
        self.recheck()?;
        self.reviewed.recheck_source_boundary()?;
        if self.policy != StagePolicy::read(&self.reviewed.parent)? || !self.names_are_separate() {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        create_directory(&self.reviewed.parent.directory, &self.staging_leaf)?;
        let possible_stage = self.staging_output.clone();
        Ok(match StagedTree::build(self) {
            Ok(tree) => StageResult::Ready(tree),
            Err(reason) => StageResult::MayHaveStaged {
                folder: possible_stage,
                reason,
            },
        })
    }
}

impl StagedTree {
    fn build(reviewed: PreparedPrivateStage) -> Result<Self, String> {
        if reviewed.policy != StagePolicy::read(&reviewed.reviewed.parent)? {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        let leaf = reviewed.staging_output.file_name().ok_or(STAGE_CHANGED)?;
        let root = open_beneath(
            &reviewed.reviewed.parent.directory,
            Path::new(leaf),
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
        )?;
        let root_identity = checked_object(
            &root,
            &reviewed.staging_output,
            OutputKind::Directory,
            &reviewed,
        )?;
        require_empty_directory(&root)?;
        let mut tree = Self {
            reviewed,
            root,
            root_identity,
            nodes: BTreeMap::new(),
        };
        for output in tree.reviewed.reviewed.plan.entries.clone() {
            tree.add(output)?;
        }
        tree.recheck()?;
        tree.root.sync_all().map_err(|_| STAGE_CHANGED)?;
        for node in tree
            .nodes
            .values()
            .filter(|node| node.kind == OutputKind::Directory)
        {
            node.file.sync_all().map_err(|_| STAGE_CHANGED)?;
        }
        tree.recheck()?;
        Ok(tree)
    }

    fn directory(&self, relative: &str) -> Option<&File> {
        if relative.is_empty() {
            Some(&self.root)
        } else {
            let entry = self.nodes.get(relative)?;
            (entry.kind == OutputKind::Directory).then_some(&entry.file)
        }
    }

    fn add(&mut self, output: PlannedOutput) -> Result<(), String> {
        let (parent_name, leaf) = output
            .relative_name
            .rsplit_once('/')
            .unwrap_or(("", &output.relative_name));
        let parent = self.directory(parent_name).ok_or(STAGE_CHANGED)?;
        let stage_path = if parent_name.is_empty() {
            self.reviewed.staging_output.clone()
        } else {
            self.reviewed.staging_output.join(parent_name)
        };
        checked_object(parent, &stage_path, OutputKind::Directory, &self.reviewed)?;
        let path = self.reviewed.staging_output.join(&output.relative_name);
        let file = match output.kind {
            OutputKind::Directory => {
                let leaf_c = output_leaf(leaf)?;
                create_directory(parent, &leaf_c)?;
                let directory = open_beneath(
                    parent,
                    Path::new(leaf),
                    libc::O_RDONLY | libc::O_DIRECTORY,
                    0,
                )?;
                checked_object(&directory, &path, OutputKind::Directory, &self.reviewed)?;
                require_empty_directory(&directory)?;
                directory
            }
            kind @ OutputKind::File { .. } => {
                let mut file = open_beneath(
                    parent,
                    Path::new(leaf),
                    libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
                    0o600,
                )?;
                checked_object(&file, &path, kind, &self.reviewed)?;
                let archive = &self.reviewed.reviewed;
                let (record, offset) = archive
                    .members
                    .iter()
                    .find(|(member, _)| !member.directory && member.name == output.relative_name)
                    .ok_or(STAGE_CHANGED)?;
                decode_checked(
                    &mut Cursor::new(archive.snapshot.as_slice()),
                    &mut file,
                    record,
                    *offset,
                )?;
                file.sync_all().map_err(|_| STAGE_CHANGED)?;
                file
            }
        };
        let node = StagedNode::from_file(file, &path, output.kind, &self.reviewed)?;
        if self.nodes.insert(output.relative_name, node).is_some() {
            return Err(STAGE_CHANGED.into());
        }
        Ok(())
    }

    pub(crate) fn path(&self) -> &Path {
        self.reviewed.staging_output()
    }

    pub(crate) fn recheck(&mut self) -> Result<(), String> {
        self.reviewed.reviewed.recheck()?;
        if self.reviewed.policy != StagePolicy::read(&self.reviewed.reviewed.parent)? {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        self.verify_tree_at(self.path())
    }

    fn verify_tree_at(&self, root_path: &Path) -> Result<(), String> {
        let rebound_root = open_beneath(
            &self.reviewed.reviewed.parent.directory,
            Path::new(root_path.file_name().ok_or(STAGE_CHANGED)?),
            libc::O_PATH | libc::O_DIRECTORY,
            0,
        )?;
        if checked_object(&self.root, root_path, OutputKind::Directory, &self.reviewed)?
            != self.root_identity
            || checked_object(
                &rebound_root,
                root_path,
                OutputKind::Directory,
                &self.reviewed,
            )? != self.root_identity
        {
            return Err(STAGE_CHANGED.into());
        }
        let mut expected_children: BTreeMap<&str, BTreeSet<&[u8]>> =
            BTreeMap::from([("", BTreeSet::new())]);
        for (relative, node) in &self.nodes {
            let (parent_name, leaf) = relative.rsplit_once('/').unwrap_or(("", relative));
            expected_children
                .entry(parent_name)
                .or_default()
                .insert(leaf.as_bytes());
            if node.kind == OutputKind::Directory {
                expected_children.entry(relative).or_default();
            }
            let parent = self.directory(parent_name).ok_or(STAGE_CHANGED)?;
            let visible = open_beneath(parent, Path::new(leaf), libc::O_PATH, 0)?;
            node.agrees(&root_path.join(relative), &visible, &self.reviewed)?;
        }
        for (relative, mut want) in expected_children {
            let directory = self.directory(relative).ok_or(STAGE_CHANGED)?;
            let fdpath = format!("/proc/self/fd/{}", directory.as_raw_fd());
            let mut names = fs::read_dir(fdpath).map_err(|_| STAGE_CHANGED)?;
            for name in &mut names {
                let entry = name.map_err(|_| STAGE_CHANGED)?;
                if !want.remove(entry.file_name().as_bytes()) {
                    return Err(STAGE_CHANGED.into());
                }
            }
            if !want.is_empty() {
                return Err(STAGE_CHANGED.into());
            }
        }
        if self.nodes.len() != self.reviewed.plan().entries().len() {
            return Err(STAGE_CHANGED.into());
        }
        Ok(())
    }

    pub(crate) fn publish(mut self) -> ExtractOutcome {
        let stage = self.path().to_owned();
        let final_path = self.reviewed.plan().output().to_owned();
        if let Err(reason) = self.recheck() {
            return ExtractOutcome::StagingMayRemain { stage, reason };
        }
        let parent = &self.reviewed.reviewed.parent;
        if let Err(reason) = leaf_is_vacant(parent, &self.reviewed.reviewed.leaf)
            .and_then(|()| self.verify_tree_at(&stage))
        {
            return ExtractOutcome::StagingMayRemain { stage, reason };
        }
        if StagePolicy::read(parent).ok().as_ref() != Some(&self.reviewed.policy) {
            return ExtractOutcome::StagingMayRemain {
                stage,
                reason: PRIVATE_PARENT_REQUIRED.into(),
            };
        }
        if !self.reviewed.names_are_separate() {
            return ExtractOutcome::StagingMayRemain {
                stage,
                reason: STAGE_CHANGED.into(),
            };
        }
        if let Err(reason) = self.reviewed.reviewed.recheck_source_boundary() {
            return ExtractOutcome::StagingMayRemain { stage, reason };
        }
        // SAFETY: both names are validated single, fixed C-string leaves in
        // the same held, checked parent. The complete private tree was verified
        // immediately before this call. This is not a source-inode CAS against
        // arbitrary same-UID mutation; the kernel does enforce no replacement
        // of the final name. No weaker fallback is attempted.
        let result = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                parent.directory.as_raw_fd(),
                self.reviewed.staging_leaf.as_ptr(),
                parent.directory.as_raw_fd(),
                self.reviewed.reviewed.leaf.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result != 0 {
            let reason = match io::Error::last_os_error().raw_os_error() {
                Some(libc::EEXIST | libc::ENOTEMPTY) => OUTPUT_OCCUPIED,
                _ => "The completed tree could not be published without replacing a name.",
            }
            .into();
            return ExtractOutcome::StagingMayRemain { stage, reason };
        }
        if parent.directory.sync_all().is_ok()
            && self.verify_tree_at(&final_path).is_ok()
            && StagePolicy::read(parent).ok().as_ref() == Some(&self.reviewed.policy)
        {
            ExtractOutcome::Created(final_path)
        } else {
            ExtractOutcome::MayHavePublished { folder: final_path }
        }
    }
}
