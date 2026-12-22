//! Checked whole-archive extraction. Review never writes; an explicitly
//! consumed staging receipt can publish one fully verified private tree.
use super::*;
use std::{collections::BTreeMap, mem::MaybeUninit};

pub(crate) mod stage;

const MAX_NODES: usize = 512;
const MAX_DEPTH: usize = 16;
const MAX_EXPANDED: u64 = 64 * 1024 * 1024;
const OUTPUT_OCCUPIED: &str = "An item with the reviewed folder name already exists.";
const COLLISION: &str = "The ZIP contains colliding file or folder names.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    Directory,
    File { size: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedOutput {
    relative_name: String,
    kind: OutputKind,
}

impl PlannedOutput {
    pub fn relative_name(&self) -> &str {
        &self.relative_name
    }

    pub fn kind(&self) -> OutputKind {
        self.kind
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ArchivePlan {
    archive: PathBuf,
    output: PathBuf,
    entries: Vec<PlannedOutput>,
    decoded_bytes: u64,
}

impl ArchivePlan {
    pub fn archive(&self) -> &Path {
        &self.archive
    }

    pub fn output(&self) -> &Path {
        &self.output
    }

    pub fn entries(&self) -> &[PlannedOutput] {
        &self.entries
    }

    pub fn decoded_bytes(&self) -> u64 {
        self.decoded_bytes
    }
}

/// A read-only receipt. It binds the exact current archive and checked
/// containing folder; only the output plan and its recheck are exposed.
pub struct ReviewedArchive {
    plan: ArchivePlan,
    archive: File,
    stamp: ArchiveStamp,
    digest: [u8; 32],
    snapshot: Vec<u8>,
    members: Vec<(MemberRecord, u64)>,
    parent: CheckedDestination,
    leaf: CString,
    reviewed_at: Instant,
}

#[derive(Clone, Copy)]
enum NodeType {
    Directory { listed: bool },
    File { size: u64 },
}

struct Node {
    spelling: String,
    kind: NodeType,
}

fn include_node(
    nodes: &mut BTreeMap<String, Node>,
    spelling: &str,
    kind: NodeType,
) -> Result<(), String> {
    let key = spelling.to_lowercase();
    if let Some(previous) = nodes.get_mut(&key) {
        if previous.spelling != spelling {
            return Err(COLLISION.into());
        }
        match (&mut previous.kind, kind) {
            (NodeType::Directory { listed: before }, NodeType::Directory { listed: now })
                if !*before || !now =>
            {
                *before |= now;
            }
            _ => return Err(COLLISION.into()),
        }
        return Ok(());
    }
    if nodes.len() == MAX_NODES {
        return Err("The ZIP expands into more than 512 files and folders.".into());
    }
    nodes.insert(
        key,
        Node {
            spelling: spelling.to_owned(),
            kind,
        },
    );
    Ok(())
}

fn output_list(records: &[MemberRecord]) -> Result<(Vec<PlannedOutput>, u64), String> {
    if records.is_empty() || records.len() > MAX_NODES {
        return Err("Extract All reviews 1 to 512 ZIP entries.".into());
    }
    let mut nodes = BTreeMap::new();
    let mut bytes = 0u64;
    for record in records {
        let original = if record.directory {
            format!("{}/", record.name)
        } else {
            record.name.clone()
        };
        if safe_member(original.as_bytes(), record.directory)?.as_str() != record.name {
            return Err("The ZIP contains an unsupported member name.".into());
        }
        if record.size > MAX_OUTPUT || record.compressed > MAX_COMPRESSED {
            return Err(
                "A ZIP member exceeds the 16 MiB output or 20 MiB compressed limit.".into(),
            );
        }
        if record.directory && (record.size != 0 || record.compressed != 0) {
            return Err("A ZIP directory entry has unexpected file data.".into());
        }
        bytes = bytes
            .checked_add(record.size)
            .filter(|bytes| *bytes <= MAX_EXPANDED)
            .ok_or("Extract All reviews up to 64 MiB of decoded files.")?;

        let mut parts = record.name.split('/').peekable();
        let mut prefix = String::new();
        let mut depth = 0;
        while let Some(part) = parts.next() {
            depth += 1;
            if depth > MAX_DEPTH || part.len() > 200 {
                return Err(
                    "A ZIP member is nested too deeply or has a long path component.".into(),
                );
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            let last = parts.peek().is_none();
            let kind = if last && !record.directory {
                NodeType::File { size: record.size }
            } else {
                NodeType::Directory { listed: last }
            };
            include_node(&mut nodes, &prefix, kind)?;
        }
    }

    // Portable case-insensitive order is deterministic; each folder sorts
    // before its descendants. Display refers to the original literal names.
    let entries = nodes
        .into_values()
        .map(|node| PlannedOutput {
            relative_name: node.spelling,
            kind: match node.kind {
                NodeType::Directory { .. } => OutputKind::Directory,
                NodeType::File { size } => OutputKind::File { size },
            },
        })
        .collect();
    Ok((entries, bytes))
}

fn leaf_is_vacant(parent: &CheckedDestination, leaf: &CString) -> Result<(), String> {
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    // SAFETY: the directory and literal C name stay live throughout fstatat,
    // and no uninitialized stat bytes are observed.
    let result = unsafe {
        libc::fstatat(
            parent.directory.as_raw_fd(),
            leaf.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if result == 0 {
        return Err(OUTPUT_OCCUPIED.into());
    }
    if io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
        Ok(())
    } else {
        Err("The new output folder name could not be checked.".into())
    }
}

/// Decode all payloads against an immutable bounded snapshot to a sink so
/// an invalid member fails the entire review. The only destination is one
/// literal new folder name next to the checked ZIP. Neither this step nor
/// a later verification mounts, opens or changes any archive output.
pub fn review(archive_path: &Path, output_name: &str) -> Result<ReviewedArchive, String> {
    if output_name.starts_with('.') {
        return Err("Choose a visible new folder name that does not start with a dot.".into());
    }
    let leaf = output_leaf(output_name).map_err(|_| "Choose one safe new folder name.")?;
    let name = archive_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Choose a ZIP archive.")?;
    if !archive_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Err("Choose a ZIP archive.".into());
    }
    if name.eq_ignore_ascii_case(output_name) {
        return Err("The output folder must have a different name from the ZIP.".into());
    }

    let folder = archive_path
        .parent()
        .ok_or("The ZIP has no parent folder.")?;
    if folder.join(name).as_os_str() != archive_path.as_os_str() {
        return Err("Use the exact checked archive path.".into());
    }
    let parent = CheckedDestination::open(folder)?;
    leaf_is_vacant(&parent, &leaf)?;
    let mut archive = paths::regular_file(archive_path)?;
    let stamp = ArchiveStamp::read(&archive)?;
    if stamp.identity.device != parent.identity.device
        || stamp.identity.mount != parent.identity.mount
    {
        return Err("The ZIP must be on the same local filesystem as its folder.".into());
    }
    if stamp.length > MAX_ARCHIVE {
        return Err("Extract All reviews ZIPs up to 64 MiB.".into());
    }
    let snapshot = read_snapshot(&mut archive, &stamp)?;
    let digest = Sha256::digest(&snapshot).into();
    let mut cursor = Cursor::new(snapshot.as_slice());
    let parsed = parse_reader(&mut cursor, name.to_owned(), stamp.length)?;
    let (entries, decoded_bytes) = output_list(&parsed.records)?;
    let offsets = validate_headers(&mut cursor, &parsed)?;
    let members: Vec<_> = parsed.records.into_iter().zip(offsets).collect();
    for (member, offset) in &members {
        decode_checked(&mut cursor, &mut io::sink(), member, *offset)?;
    }
    stamp.rebind(&archive, archive_path)?;
    parent.check()?;
    leaf_is_vacant(&parent, &leaf)?;
    parent.check()?;

    Ok(ReviewedArchive {
        plan: ArchivePlan {
            archive: archive_path.to_owned(),
            output: parent.path.join(output_name),
            entries,
            decoded_bytes,
        },
        archive,
        stamp,
        digest,
        snapshot,
        members,
        parent,
        leaf,
        reviewed_at: Instant::now(),
    })
}

impl ReviewedArchive {
    pub fn plan(&self) -> &ArchivePlan {
        &self.plan
    }

    pub fn matches_preview(&self, stamp: &crate::quick_preview::ArchiveStamp) -> bool {
        self.stamp
            .rebind(&self.archive, self.plan.archive())
            .is_ok()
            && crate::quick_preview::zip_stamp(&self.archive).ok().as_ref() == Some(stamp)
    }

    /// Recheck the current source identity, exact bytes, parent and vacancy.
    /// A positive result still doesn't authorize this module to write.
    fn recheck_source_boundary(&self) -> Result<(), String> {
        if self.reviewed_at.elapsed() > REVIEW_TTL {
            return Err("The Extract All review expired. Start a new review.".into());
        }
        self.stamp.rebind(&self.archive, self.plan.archive())
    }

    pub fn recheck(&mut self) -> Result<(), String> {
        self.recheck_source_boundary()?;
        self.parent.check()?;
        self.stamp.rebind(&self.archive, self.plan.archive())?;
        if digest_current(&mut self.archive, self.stamp.length)? != self.digest {
            return Err(ARCHIVE_STALE.into());
        }
        self.stamp.rebind(&self.archive, self.plan.archive())?;
        leaf_is_vacant(&self.parent, &self.leaf)?;
        self.parent.check()
    }
}

const PRIVATE_PARENT_REQUIRED: &str = "The checked folder is not eligible for private ZIP staging.";

#[derive(PartialEq, Eq)]
struct StagePolicy {
    owner: u32,
    group: u32,
    mode: u32,
    filesystem: u32,
}

impl StagePolicy {
    fn read(parent: &CheckedDestination) -> Result<Self, String> {
        parent.check()?;
        let directory = &parent.directory;
        if paths::checked_path(directory, &parent.path)?.as_os_str() != parent.path.as_os_str() {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        let meta = directory.metadata().map_err(|_| PRIVATE_PARENT_REQUIRED)?;
        // SAFETY: geteuid takes no arguments and has no side effects.
        let owner = unsafe { libc::geteuid() };
        if !meta.is_dir() || meta.uid() != owner || meta.mode() & 0o7022 != 0 {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        let mut fs = MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: the directory fd and writable output remain live.
        if unsafe { libc::fstatfs(directory.as_raw_fd(), fs.as_mut_ptr()) } != 0 {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        // SAFETY: successful fstatfs initialized the structure.
        let filesystem = unsafe { fs.assume_init() }.f_type as u32;
        if !matches!(
            filesystem,
            0xEF53 | 0x9123683E | 0x58465342 | 0xF2F52010 | 0x794C7630 | 0x01021994
        ) {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        // Refuse access or inherited ACLs; don't infer private semantics
        // from an unavailable ACL query or an unsupported filesystem.
        for acl in [c"system.posix_acl_access", c"system.posix_acl_default"] {
            // SAFETY: get the value length only (a null buffer with size 0).
            let result = unsafe {
                libc::fgetxattr(directory.as_raw_fd(), acl.as_ptr(), std::ptr::null_mut(), 0)
            };
            if result >= 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ENODATA) {
                return Err(PRIVATE_PARENT_REQUIRED.into());
            }
        }
        let after = directory.metadata().map_err(|_| PRIVATE_PARENT_REQUIRED)?;
        if after.uid() != meta.uid()
            || after.gid() != meta.gid()
            || after.mode() != meta.mode()
            || after.dev() != meta.dev()
            || after.ino() != meta.ino()
            || (after.ctime(), after.ctime_nsec()) != (meta.ctime(), meta.ctime_nsec())
        {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        parent.check()?;
        Ok(Self {
            owner,
            group: meta.gid(),
            mode: meta.mode(),
            filesystem,
        })
    }
}

/// Apply can use only this reviewed immutable archive and exact parent.
/// Preparing the ticket itself is read-only.
#[derive(Debug, PartialEq, Eq)]
pub enum ExtractOutcome {
    Created(PathBuf),
    StagingMayRemain { stage: PathBuf, reason: String },
    MayHavePublished { folder: PathBuf },
}

pub struct PreparedPrivateStage {
    reviewed: ReviewedArchive,
    policy: StagePolicy,
    staging_output: PathBuf,
    staging_leaf: CString,
}

fn private_stage_leaf() -> Result<String, String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0u8; 12];
    // SAFETY: getrandom writes at most the length of the initialized local buffer.
    let count =
        unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), libc::GRND_NONBLOCK) };
    if count != bytes.len() as isize {
        return Err("A private staging name could not be created.".into());
    }
    let mut name = String::from(".wanderer-zip-");
    for byte in bytes {
        name.push(HEX[usize::from(byte >> 4)] as char);
        name.push(HEX[usize::from(byte & 15)] as char);
    }
    Ok(name)
}

impl ReviewedArchive {
    pub fn prepare_private_stage(mut self) -> Result<PreparedPrivateStage, String> {
        self.recheck()?;
        let policy = StagePolicy::read(&self.parent)?;
        let staging_name = private_stage_leaf()?;
        let staging_leaf = output_leaf(&staging_name)?;
        if staging_leaf
            .as_bytes()
            .eq_ignore_ascii_case(self.leaf.as_bytes())
        {
            return Err("The private staging name overlaps the output folder.".into());
        }
        leaf_is_vacant(&self.parent, &staging_leaf)?;
        let staging_output = self.parent.path.join(staging_name);
        Ok(PreparedPrivateStage {
            reviewed: self,
            policy,
            staging_output,
            staging_leaf,
        })
    }
}

impl PreparedPrivateStage {
    pub fn plan(&self) -> &ArchivePlan {
        self.reviewed.plan()
    }

    pub fn staging_output(&self) -> &Path {
        &self.staging_output
    }

    /// Consume the exact output/staging plan. An Err means the private
    /// staging name was not made; after that boundary all failures retain
    /// a distinct outcome and must not trigger automatic cleanup or retry.
    pub fn extract(self) -> Result<ExtractOutcome, String> {
        Ok(match self.stage()? {
            stage::StageResult::Ready(staged) => staged.publish(),
            stage::StageResult::MayHaveStaged { folder, reason } => {
                ExtractOutcome::StagingMayRemain {
                    stage: folder,
                    reason,
                }
            }
        })
    }

    fn names_are_separate(&self) -> bool {
        self.staging_leaf.as_bytes().first() == Some(&b'.')
            && self.reviewed.leaf.as_bytes().first() != Some(&b'.')
            && !self
                .staging_leaf
                .as_bytes()
                .eq_ignore_ascii_case(self.reviewed.leaf.as_bytes())
    }

    pub fn recheck(&mut self) -> Result<(), String> {
        if !self.names_are_separate()
            || self.reviewed.snapshot.len() as u64 != self.reviewed.stamp.length
            || self.reviewed.members.is_empty()
            || self.policy != StagePolicy::read(&self.reviewed.parent)?
        {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        self.reviewed.recheck()?;
        leaf_is_vacant(&self.reviewed.parent, &self.staging_leaf)?;
        if self.policy != StagePolicy::read(&self.reviewed.parent)? {
            return Err(PRIVATE_PARENT_REQUIRED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_writer::{self, Input};
    use std::{fs, os::unix::fs::symlink};

    fn record(name: &str, directory: bool, size: u64) -> MemberRecord {
        MemberRecord {
            name: name.into(),
            directory,
            size,
            compressed: size,
            method: 0,
            flags: 0x800,
            crc: 0,
            local: 0,
        }
    }

    #[test]
    fn plan_includes_implicit_and_empty_folders_with_exact_names() {
        let (plan, bytes) = output_list(&[
            record("notes/Today.txt", false, 4),
            record("notes", true, 0),
            record("empty", true, 0),
            record("notes/another/next.txt", false, 8),
        ])
        .unwrap();
        assert_eq!(bytes, 12);
        assert_eq!(
            plan.iter()
                .map(|entry| (entry.relative_name(), entry.kind()))
                .collect::<Vec<_>>(),
            [
                ("empty", OutputKind::Directory),
                ("notes", OutputKind::Directory),
                ("notes/another", OutputKind::Directory),
                ("notes/another/next.txt", OutputKind::File { size: 8 }),
                ("notes/Today.txt", OutputKind::File { size: 4 }),
            ]
        );
    }

    #[test]
    fn plan_refuses_aliases_prefix_collisions_and_limit_violations_without_subsets() {
        for records in [
            vec![
                record("Notes/one.txt", false, 1),
                record("notes/two.txt", false, 2),
            ],
            vec![record("notes/one.txt", false, 1), record("notes", false, 2)],
            vec![record("notes", false, 2), record("notes/one.txt", false, 1)],
            vec![record("notes.txt", false, MAX_OUTPUT + 1)],
            (0..5)
                .map(|n| record(&format!("{n}.txt"), false, MAX_OUTPUT))
                .collect(),
            (0..MAX_NODES)
                .map(|n| record(&format!("one/{n}.txt"), false, 1))
                .collect(),
        ] {
            assert!(output_list(&records).is_err());
        }
    }

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let here = fs::canonicalize(root.path()).unwrap();
        let archive = here.join("Archive.zip");
        zip_writer::write_zip(
            &mut File::create(&archive).unwrap(),
            vec![
                Input {
                    name: "notes/one.txt".into(),
                    bytes: b"one".to_vec(),
                },
                Input {
                    name: "two.txt".into(),
                    bytes: b"two".to_vec(),
                },
            ],
        )
        .unwrap();
        (root, archive)
    }

    #[test]
    fn review_reads_exact_archive_without_creating_any_output() {
        let (_root, archive) = fixture();
        let before = fs::read(&archive).unwrap();
        let stamp =
            crate::quick_preview::zip_stamp(&paths::regular_file(&archive).unwrap()).unwrap();
        let mut review = review(&archive, "Ready").unwrap();
        assert!(review.matches_preview(&stamp));
        assert_eq!(review.plan().decoded_bytes(), 6);
        assert_eq!(review.plan().entries().len(), 3);
        assert_eq!(review.plan().archive(), archive);
        assert!(!review.plan().output().exists());
        review.recheck().unwrap();
        assert_eq!(fs::read(&archive).unwrap(), before);
        assert_eq!(fs::read_dir(archive.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn existing_name_never_becomes_an_output_or_a_second_review() {
        let (_root, archive) = fixture();
        let mut held = review(&archive, "Ready").unwrap();
        let output = held.plan().output().to_owned();
        symlink("unrelated", &output).unwrap();
        assert!(review(&archive, "Ready").is_err());
        assert!(held.recheck().is_err());
        assert_eq!(fs::read_link(&output).unwrap(), PathBuf::from("unrelated"));
        assert!(!archive.parent().unwrap().join("unrelated").exists());
    }
    #[test]
    fn a_damaged_member_refuses_the_whole_read_only_review() {
        let (_root, archive) = fixture();
        let valid = fs::read(&archive).unwrap();
        let mut bytes = valid.clone();
        let mut raw = Cursor::new(valid.as_slice());
        let parsed = parse_reader(&mut raw, "Archive.zip".into(), valid.len() as u64).unwrap();
        let offsets = validate_headers(&mut raw, &parsed).unwrap();
        let last = parsed.records.len() - 1;
        assert!(parsed.records[last].compressed > 0);
        bytes[offsets[last] as usize] ^= 0x80;
        fs::write(&archive, &bytes).unwrap();

        // The metadata parser still recognizes every entry. No output can
        // be reviewed just because the valid first member decoded.
        assert!(
            parse_reader(
                &mut Cursor::new(&bytes),
                "Archive.zip".into(),
                bytes.len() as u64
            )
            .is_ok()
        );
        assert!(review(&archive, "Ready").is_err());
        assert!(!archive.parent().unwrap().join("Ready").exists());
        assert_eq!(fs::read(&archive).unwrap(), bytes);
    }

    #[test]
    fn a_new_revision_does_not_inherit_an_existing_full_review() {
        let (_root, archive) = fixture();
        let mut checked = review(&archive, "Ready").unwrap();
        let parent = archive.parent().unwrap();
        let separate = parent.join("Replacement.zip");
        zip_writer::write_zip(
            &mut File::create(&separate).unwrap(),
            vec![
                Input {
                    name: "notes/one.txt".into(),
                    bytes: b"new".to_vec(),
                },
                Input {
                    name: "two.txt".into(),
                    bytes: b"two".to_vec(),
                },
            ],
        )
        .unwrap();
        fs::rename(&separate, &archive).unwrap();
        assert!(checked.recheck().is_err());
        assert!(review(&archive, "Ready").is_ok());
        assert!(!parent.join("Ready").exists());
    }
    #[test]
    fn staging_eligibility_is_read_only_and_fences_both_reviewed_names() {
        let (_root, archive) = fixture();
        let mut prepared = review(&archive, "Ready")
            .unwrap()
            .prepare_private_stage()
            .unwrap();
        let staging = prepared.staging_output().to_owned();
        assert_eq!(staging.parent(), archive.parent());
        assert!(!staging.exists() && !prepared.plan().output().exists());
        prepared.recheck().unwrap();
        fs::write(&staging, b"unrelated same-name file").unwrap();
        assert!(prepared.recheck().is_err());
        assert_eq!(fs::read(staging).unwrap(), b"unrelated same-name file");
        assert!(!prepared.plan().output().exists());
    }

    #[test]
    fn broadly_writable_parent_is_rejected_for_staging_but_not_read_only_plan() {
        use std::os::unix::fs::PermissionsExt;
        let (_root, archive) = fixture();
        let parent = archive.parent().unwrap();
        fs::set_permissions(parent, fs::Permissions::from_mode(0o770)).unwrap();
        assert!(
            review(&archive, "Ready")
                .unwrap()
                .prepare_private_stage()
                .is_err()
        );
        assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
    }
    #[test]
    fn checked_stage_holds_complete_private_tree_without_publishing() {
        use super::stage::StageResult;
        let (_root, archive) = fixture();
        let parent = archive.parent().unwrap();
        let original = fs::read(&archive).unwrap();
        let prepared = review(&archive, "Ready")
            .unwrap()
            .prepare_private_stage()
            .unwrap();
        let side = prepared.staging_output().to_owned();
        let mut tree = match prepared.stage().unwrap() {
            StageResult::Ready(tree) => tree,
            StageResult::MayHaveStaged { folder, reason } => {
                assert_eq!(folder, side);
                panic!("{reason}");
            }
        };
        assert_eq!(tree.path(), side);
        tree.recheck().unwrap();
        assert!(!parent.join("Ready").exists());
        assert_eq!(fs::metadata(&side).unwrap().mode() & 0o7777, 0o700);
        assert_eq!(
            fs::metadata(side.join("notes")).unwrap().mode() & 0o7777,
            0o700
        );
        assert_eq!(
            fs::metadata(side.join("notes/one.txt")).unwrap().mode() & 0o7777,
            0o600
        );
        assert_eq!(fs::read(side.join("notes/one.txt")).unwrap(), b"one");
        assert_eq!(fs::read(side.join("two.txt")).unwrap(), b"two");
        assert_eq!(fs::read(&archive).unwrap(), original);
    }

    #[test]
    fn a_preexisting_staging_name_is_never_opened_for_write_or_reused() {
        let (_root, archive) = fixture();
        let parent = archive.parent().unwrap();
        let prepared = review(&archive, "Ready")
            .unwrap()
            .prepare_private_stage()
            .unwrap();
        let side = prepared.staging_output().to_owned();
        fs::create_dir(&side).unwrap();
        fs::write(side.join("unrelated.txt"), b"keep").unwrap();
        assert!(prepared.stage().is_err());
        assert_eq!(fs::read(side.join("unrelated.txt")).unwrap(), b"keep");
        assert!(!side.join("two.txt").exists());
        assert!(!parent.join("Ready").exists());
    }
    #[test]
    fn complete_tree_is_published_once_from_the_exact_private_stage() {
        let (_root, archive) = fixture();
        let before = fs::read(&archive).unwrap();
        let prepared = review(&archive, "Ready")
            .unwrap()
            .prepare_private_stage()
            .unwrap();
        let stage = prepared.staging_output().to_owned();
        let output = prepared.plan().output().to_owned();
        assert!(!output.exists() && !stage.exists());
        assert_eq!(
            prepared.extract().unwrap(),
            ExtractOutcome::Created(output.clone())
        );
        assert!(!stage.exists());
        assert_eq!(fs::read(output.join("notes/one.txt")).unwrap(), b"one");
        assert_eq!(fs::read(output.join("two.txt")).unwrap(), b"two");
        assert_eq!(fs::metadata(&output).unwrap().mode() & 0o7777, 0o700);
        assert_eq!(fs::read(&archive).unwrap(), before);
        assert!(review(&archive, "Ready").is_err());
    }

    #[test]
    fn occupied_final_name_after_completed_stage_never_gets_touched() {
        let (_root, archive) = fixture();
        let prepared = review(&archive, "Ready")
            .unwrap()
            .prepare_private_stage()
            .unwrap();
        let output = prepared.plan().output().to_owned();
        let stage = prepared.staging_output().to_owned();
        let stage::StageResult::Ready(staged) = prepared.stage().unwrap() else {
            panic!("private stage did not complete");
        };
        fs::write(&output, b"ordinary unrelated existing output").unwrap();
        let original_inode = fs::metadata(&output).unwrap().ino();
        assert!(
            matches!(staged.publish(), ExtractOutcome::StagingMayRemain { stage: path, .. } if path == stage)
        );
        assert_eq!(fs::metadata(&output).unwrap().ino(), original_inode);
        assert_eq!(
            fs::read(&output).unwrap(),
            b"ordinary unrelated existing output"
        );
        assert_eq!(fs::read(stage.join("notes/one.txt")).unwrap(), b"one");
    }
    #[test]
    fn output_name_cannot_use_the_hidden_staging_namespace() {
        let (_root, archive) = fixture();
        let parent = archive.parent().unwrap();
        for name in [
            ".wanderer-zip-00112233445566778899AABB",
            ".WANDERER-ZIP-example",
            ".other",
        ] {
            assert!(review(&archive, name).is_err());
            assert!(!parent.join(name).exists());
        }
        assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
    }
}
